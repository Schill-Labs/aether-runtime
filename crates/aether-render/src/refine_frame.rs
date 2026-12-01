//! Half-res 4-step binary refine of a reflection hit. Not the linear SSR march.
//! Bench: `cargo bench -p aether-render --bench refine_frame`
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const STEPS: u32 = 4;

const SCENE_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) z: f32,
}

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) depth: vec4<f32>,
}

@vertex
fn vs(@location(0) p: vec4<f32>, @location(1) color: vec4<f32>) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(p.xy, p.z, 1.0);
    o.color = color.rgb;
    o.z = color.a;
    return o;
}

@fragment
fn fs(in: VsOut) -> FsOut {
    var o: FsOut;
    o.color = vec4<f32>(in.color, 1.0);
    o.depth = vec4<f32>(in.z, 0.0, 0.0, 1.0);
    return o;
}
"#;

const REFINE_WGSL: &str = r#"
@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    switch vi {
        case 0u: { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
        case 1u: { return vec4<f32>(3.0, -1.0, 0.0, 1.0); }
        default: { return vec4<f32>(-1.0, 3.0, 0.0, 1.0); }
    }
}

fn tap(t: texture_2d<f32>, p: vec2<i32>) -> vec4<f32> {
    let q = clamp(p, vec2<i32>(0), vec2<i32>(1279, 719));
    return textureLoad(t, q, 0);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy) * 2;
    let z = tap(depth_tex, p).r;
    var lo = p;
    var hi = p + vec2<i32>(24, -48);
    for (var i: i32 = 0; i < 4; i = i + 1) {
        let mid = (lo + hi) / 2;
        let dz = tap(depth_tex, mid).r;
        let rz = z + 0.35 * (f32(i + 1) / 4.0);
        if (dz <= rz && dz > z) {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let base = tap(color_tex, p).rgb;
    let hit = tap(color_tex, hi).rgb;
    return vec4<f32>(mix(base, hit, 0.7), 1.0);
}
"#;

pub struct RefineFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_pipe: wgpu::RenderPipeline,
    refine_pipe: wgpu::RenderPipeline,
    verts: wgpu::Buffer,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    out_view: wgpu::TextureView,
    refine_bg: wgpu::BindGroup,
    pub steps: u32,
    pub adapter_name: String,
    pub backend: String,
}

impl RefineFrame {
    pub async fn open(width: u32, height: u32) -> Result<Self, RenderError> {
        let width = width.max(2);
        let height = height.max(2);
        let half_w = (width / 2).max(1);
        let half_h = (height / 2).max(1);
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
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-refine-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-refine-scene"),
            contents: bytemuck::cast_slice(&scene_quads()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let color = target(&device, "aether-refine-color", width, height);
        let depth = target(&device, "aether-refine-depth", width, height);
        let out = target(&device, "aether-refine-out", half_w, half_h);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let out_view = out.create_view(&Default::default());

        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-refine-scene-shader"),
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let refine_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-refine-shader"),
            source: wgpu::ShaderSource::Wgsl(REFINE_WGSL.into()),
        });
        let scene_pipe = pipe_scene(&device, &scene_shader);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-refine-bgl"),
            entries: &[tex_entry(0), tex_entry(1)],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-refine-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let refine_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-refine-pipe"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &refine_shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &refine_shader,
                entry_point: Some("fs"),
                targets: &[Some(color_target())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let refine_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-refine-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });
        Ok(Self {
            device,
            queue,
            scene_pipe,
            refine_pipe,
            verts,
            color_view,
            depth_view,
            out_view,
            refine_bg,
            steps: STEPS,
            adapter_name: info.name,
            backend: format!("{:?}", info.backend),
        })
    }

    pub fn draw(&self) {
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-refine-scene"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-refine-scene-pass"),
                color_attachments: &[
                    Some(attach(&self.color_view)),
                    Some(attach(&self.depth_view)),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.scene_pipe);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.draw(0..18, 0..1);
        }
        self.queue.submit([encoder.finish()]);

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-refine"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-refine-pass"),
                color_attachments: &[Some(attach(&self.out_view))],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.refine_pipe);
            pass.set_bind_group(0, &self.refine_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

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

fn pipe_scene(device: &wgpu::Device, shader: &wgpu::ShaderModule) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("aether-refine-scene-pipe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: 32,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &[
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    },
                    wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 16,
                        shader_location: 1,
                    },
                ],
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            targets: &[Some(color_target()), Some(color_target())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn color_target() -> wgpu::ColorTargetState {
    wgpu::ColorTargetState {
        format: wgpu::TextureFormat::Rgba8Unorm,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    }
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

fn attach(view: &wgpu::TextureView) -> wgpu::RenderPassColorAttachment<'_> {
    wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            store: wgpu::StoreOp::Store,
        },
        depth_slice: None,
    }
}

fn target(device: &wgpu::Device, label: &str, width: u32, height: u32) -> wgpu::Texture {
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

fn scene_quads() -> Vec<f32> {
    let mut out = Vec::new();
    push(&mut out, [-1.0, -1.0, 1.0, 1.0], [0.15, 0.4, 0.75], 0.28);
    push(&mut out, [-0.15, 0.1, 0.7, 0.85], [0.9, 0.75, 0.25], 0.55);
    push(&mut out, [0.2, -0.8, 0.85, -0.05], [0.8, 0.25, 0.22], 0.82);
    out
}

fn push(out: &mut Vec<f32>, rect: [f32; 4], color: [f32; 3], z: f32) {
    let [x0, y0, x1, y1] = rect;
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x0, y1), (x1, y0), (x1, y1)] {
        out.extend_from_slice(&[x, y, z, 1.0, color[0], color[1], color[2], z]);
    }
}
