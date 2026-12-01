//! Threshold then a 5-tap separable blur. Not a bloom volume panel.
use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const TAPS: u32 = 5;
pub const THRESHOLD: f32 = 0.65;

const SCENE_WGSL: &str = r#"
struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@vertex
fn vs(@location(0) p: vec4<f32>, @location(1) color: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.clip = vec4<f32>(p.xy, 0.0, 1.0);
    o.color = color;
    return o;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(i.color, 1.0);
}
"#;

const THRESH_WGSL: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    switch vi {
        case 0u: { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
        case 1u: { return vec4<f32>(3.0, -1.0, 0.0, 1.0); }
        default: { return vec4<f32>(-1.0, 3.0, 0.0, 1.0); }
    }
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(src, vec2<i32>(pos.xy * 2.0), 0).rgb;
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    let keep = select(vec3<f32>(0.0), c, luma > 0.65);
    return vec4<f32>(keep, 1.0);
}
"#;

const BLUR_WGSL: &str = r#"
struct U {
    axis: vec4<f32>,
}
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: U;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    switch vi {
        case 0u: { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
        case 1u: { return vec4<f32>(3.0, -1.0, 0.0, 1.0); }
        default: { return vec4<f32>(-1.0, 3.0, 0.0, 1.0); }
    }
}

fn tap(p: vec2<i32>) -> vec3<f32> {
    let q = clamp(p, vec2<i32>(0), vec2<i32>(639, 359));
    return textureLoad(src, q, 0).rgb;
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(pos.xy);
    let o = vec2<i32>(u.axis.xy);
    let c = tap(px) * 0.40
        + (tap(px + o) + tap(px - o)) * 0.20
        + (tap(px + o * 2) + tap(px - o * 2)) * 0.10;
    return vec4<f32>(c, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Quad {
    pos: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Axis {
    axis: [f32; 4],
}

pub struct BloomFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_pipe: wgpu::RenderPipeline,
    thresh_pipe: wgpu::RenderPipeline,
    blur_pipe: wgpu::RenderPipeline,
    scene_verts: wgpu::Buffer,
    scene_view: wgpu::TextureView,
    bloom_a: wgpu::TextureView,
    bloom_b: wgpu::TextureView,
    thresh_bg: wgpu::BindGroup,
    blur_h: wgpu::BindGroup,
    blur_v: wgpu::BindGroup,
    pub adapter_name: String,
    pub taps: u32,
    pub threshold: f32,
}

impl BloomFrame {
    pub async fn open(width: u32, height: u32) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);
        let bw = (width / 2).max(1);
        let bh = (height / 2).max(1);
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN
            | wgpu::Backends::METAL
            | wgpu::Backends::DX12
            | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(desc);
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;
        let info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", info.name, info.backend);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-bloom-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let scene_verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-bloom-scene"),
            contents: bytemuck::cast_slice(&scene_quads()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let scene = target(&device, width, height, "aether-bloom-scene-color");
        let a = target(&device, bw, bh, "aether-bloom-a");
        let b = target(&device, bw, bh, "aether-bloom-b");
        let scene_view = scene.create_view(&Default::default());
        let bloom_a = a.create_view(&Default::default());
        let bloom_b = b.create_view(&Default::default());

        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-bloom-tex"),
            entries: &[tex_entry(0)],
        });
        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-bloom-blur"),
            entries: &[
                tex_entry(0),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let axis_h = uniform_buf(&device, &queue, [1.0, 0.0, 0.0, 0.0]);
        let axis_v = uniform_buf(&device, &queue, [0.0, 1.0, 0.0, 0.0]);
        let thresh_bg = tex_bind(&device, &tex_bgl, &scene_view);
        let blur_h = blur_bind(&device, &blur_bgl, &bloom_a, &axis_h);
        let blur_v = blur_bind(&device, &blur_bgl, &bloom_b, &axis_v);

        let scene_shader = shader(&device, "aether-bloom-scene", SCENE_WGSL);
        let thresh_shader = shader(&device, "aether-bloom-thresh", THRESH_WGSL);
        let blur_shader = shader(&device, "aether-bloom-blur", BLUR_WGSL);
        let empty = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-bloom-scene"),
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let thresh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-bloom-thresh"),
            bind_group_layouts: &[Some(&tex_bgl)],
            immediate_size: 0,
        });
        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-bloom-blur"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });
        let scene_pipe = color_pipe(
            &device,
            &empty,
            &scene_shader,
            &[Some(wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 16,
                        shader_location: 1,
                    },
                ],
            })],
        );
        let thresh_pipe = color_pipe(&device, &thresh_layout, &thresh_shader, &[]);
        let blur_pipe = color_pipe(&device, &blur_layout, &blur_shader, &[]);

        Ok(Self {
            device,
            queue,
            scene_pipe,
            thresh_pipe,
            blur_pipe,
            scene_verts,
            scene_view,
            bloom_a,
            bloom_b,
            thresh_bg,
            blur_h,
            blur_v,
            adapter_name,
            taps: TAPS,
            threshold: THRESHOLD,
        })
    }

    pub fn draw(&self) {
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-bloom-frame"),
            });
        self.scene_pass(&mut enc);
        self.full_pass(&mut enc, &self.thresh_pipe, &self.thresh_bg, &self.bloom_a);
        self.full_pass(&mut enc, &self.blur_pipe, &self.blur_h, &self.bloom_b);
        self.full_pass(&mut enc, &self.blur_pipe, &self.blur_v, &self.bloom_a);
        self.queue.submit([enc.finish()]);
    }

    fn scene_pass(&self, enc: &mut wgpu::CommandEncoder) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-bloom-scene"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.scene_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_pipeline(&self.scene_pipe);
        pass.set_vertex_buffer(0, self.scene_verts.slice(..));
        pass.draw(0..24, 0..1);
    }

    fn full_pass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        pipe: &wgpu::RenderPipeline,
        bg: &wgpu::BindGroup,
        view: &wgpu::TextureView,
    ) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-bloom"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Drains the queue every 16 frames and at the end.
    pub fn measure_ms(&self, warmup: u32, frames: u32) -> f64 {
        for _ in 0..warmup {
            self.draw();
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let frames = frames.max(1);
        let t0 = std::time::Instant::now();
        for i in 0..frames {
            self.draw();
            if (i + 1) % 16 == 0 {
                let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
            }
        }
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        t0.elapsed().as_secs_f64() * 1000.0 / f64::from(frames)
    }
}

fn shader(device: &wgpu::Device, label: &str, source: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn color_pipe(
    device: &wgpu::Device,
    layout: &wgpu::PipelineLayout,
    module: &wgpu::ShaderModule,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("aether-bloom"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers,
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn target(device: &wgpu::Device, width: u32, height: u32, label: &str) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn tex_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: false },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn tex_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-bloom-tex"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(view),
        }],
    })
}

fn uniform_buf(device: &wgpu::Device, queue: &wgpu::Queue, axis: [f32; 4]) -> wgpu::Buffer {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("aether-bloom-axis"),
        size: std::mem::size_of::<Axis>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&buf, 0, bytemuck::bytes_of(&Axis { axis }));
    buf
}

fn blur_bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    axis: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-bloom-blur"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: axis.as_entire_binding(),
            },
        ],
    })
}

fn scene_quads() -> Vec<Quad> {
    let mut out = Vec::new();
    push_quad(&mut out, [-1.0, -1.0, 1.0, 1.0], [0.05, 0.06, 0.08]);
    push_quad(&mut out, [-0.2, -0.2, 0.55, 0.7], [1.4, 1.2, 0.7]);
    push_quad(&mut out, [0.15, -0.55, 0.45, 0.15], [0.2, 0.9, 1.3]);
    push_quad(&mut out, [-0.7, 0.2, -0.15, 0.75], [1.1, 0.35, 0.2]);
    out
}

fn push_quad(out: &mut Vec<Quad>, rect: [f32; 4], color: [f32; 3]) {
    let [x0, y0, x1, y1] = rect;
    let c = [color[0], color[1], color[2], 1.0];
    let tri = [[x0, y0], [x1, y0], [x1, y1], [x0, y0], [x1, y1], [x0, y1]];
    for p in tri {
        out.push(Quad {
            pos: [p[0], p[1], 0.0, 1.0],
            color: c,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threshold_then_five_tap_blur() {
        assert_eq!(TAPS, 5);
        assert_eq!(THRESHOLD, 0.65);
        assert_eq!(BLUR_WGSL.matches("textureLoad").count(), 1);
        assert!(BLUR_WGSL.contains("o * 2"));
        assert!(THRESH_WGSL.contains("luma > 0.65"));
        assert_eq!(scene_quads().len(), 24);
    }
}
