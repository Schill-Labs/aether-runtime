//! Four-level min-depth pyramid, then a half-res occlusion test.
//! Not screen-space AO and not a volume panel.
//! Bench: `cargo bench -p aether-render --bench hiz_frame`
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const LEVELS: u32 = 4;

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

fn min_wgsl(src_w: u32, src_h: u32) -> String {
    format!(
        r#"
@group(0) @binding(0) var src: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {{
    switch vi {{
        case 0u: {{ return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }}
        case 1u: {{ return vec4<f32>(3.0, -1.0, 0.0, 1.0); }}
        default: {{ return vec4<f32>(-1.0, 3.0, 0.0, 1.0); }}
    }}
}}

fn tap(p: vec2<i32>) -> f32 {{
    let q = clamp(p, vec2<i32>(0), vec2<i32>({sw}, {sh}));
    return textureLoad(src, q, 0).r;
}}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {{
    let q = vec2<i32>(pos.xy) * 2;
    let m = min(min(tap(q), tap(q + vec2<i32>(1, 0))), min(tap(q + vec2<i32>(0, 1)), tap(q + vec2<i32>(1, 1))));
    return vec4<f32>(m, 0.0, 0.0, 1.0);
}}
"#,
        sw = src_w.saturating_sub(1),
        sh = src_h.saturating_sub(1),
    )
}

const TEST_WGSL: &str = r#"
@group(0) @binding(0) var color_tex: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_2d<f32>;
@group(0) @binding(2) var hiz: texture_2d<f32>;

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
    let p = vec2<i32>(pos.xy);
    let full = clamp(p * 2, vec2<i32>(0), vec2<i32>(1279, 719));
    let coarse = clamp(p / 8, vec2<i32>(0), vec2<i32>(79, 44));
    let z = textureLoad(depth_tex, full, 0).r;
    let hz = textureLoad(hiz, coarse, 0).r;
    let vis = select(0.2, 1.0, z <= hz + 0.03);
    return vec4<f32>(textureLoad(color_tex, full, 0).rgb * vis, 1.0);
}
"#;

struct Level {
    pipe: wgpu::RenderPipeline,
    view: wgpu::TextureView,
    bg: wgpu::BindGroup,
}

pub struct HizFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_pipe: wgpu::RenderPipeline,
    verts: wgpu::Buffer,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    levels: Vec<Level>,
    test_pipe: wgpu::RenderPipeline,
    test_bg: wgpu::BindGroup,
    out_view: wgpu::TextureView,
    pub levels_n: u32,
    pub adapter_name: String,
    pub backend: String,
}

impl HizFrame {
    pub async fn open(width: u32, height: u32) -> Result<Self, RenderError> {
        let width = width.max(16);
        let height = height.max(16);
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
                label: Some("aether-hiz-frame"),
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
            label: Some("aether-hiz-scene"),
            contents: bytemuck::cast_slice(&scene_quads()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let color = target(&device, "aether-hiz-color", width, height);
        let depth = target(&device, "aether-hiz-depth", width, height);
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let scene_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-hiz-scene-shader"),
            source: wgpu::ShaderSource::Wgsl(SCENE_WGSL.into()),
        });
        let scene_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-hiz-scene-pipe"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &scene_shader,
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
                module: &scene_shader,
                entry_point: Some("fs"),
                targets: &[Some(rgba()), Some(rgba())],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let mut src_w = width;
        let mut src_h = height;
        let mut src_view = depth_view.clone();
        let mut levels = Vec::with_capacity(LEVELS as usize);
        for _ in 0..LEVELS {
            let dw = (src_w / 2).max(1);
            let dh = (src_h / 2).max(1);
            let tex = target(&device, "aether-hiz-level", dw, dh);
            let view = tex.create_view(&Default::default());
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("aether-hiz-min"),
                source: wgpu::ShaderSource::Wgsl(min_wgsl(src_w, src_h).into()),
            });
            let (pipe, bg) = one_tex(&device, &shader, &src_view);
            levels.push(Level { pipe, view: view.clone(), bg });
            src_view = view;
            src_w = dw;
            src_h = dh;
        }

        let half_w = (width / 2).max(1);
        let half_h = (height / 2).max(1);
        let out = target(&device, "aether-hiz-out", half_w, half_h);
        let out_view = out.create_view(&Default::default());
        let test_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-hiz-test"),
            source: wgpu::ShaderSource::Wgsl(TEST_WGSL.into()),
        });
        let (test_pipe, test_bg) = three_tex(&device, &test_shader, &color_view, &depth_view, &levels[3].view);
        Ok(Self {
            device,
            queue,
            scene_pipe,
            verts,
            color_view,
            depth_view,
            levels,
            test_pipe,
            test_bg,
            out_view,
            levels_n: LEVELS,
            adapter_name: info.name,
            backend: format!("{:?}", info.backend),
        })
    }

    pub fn draw(&self) {
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-hiz-scene"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-hiz-scene-pass"),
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

        for level in &self.levels {
            let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-hiz-min"),
            });
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-hiz-min-pass"),
                    color_attachments: &[Some(attach(&level.view))],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                pass.set_pipeline(&level.pipe);
                pass.set_bind_group(0, &level.bg, &[]);
                pass.draw(0..3, 0..1);
            }
            self.queue.submit([encoder.finish()]);
        }

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-hiz-test"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-hiz-test-pass"),
                color_attachments: &[Some(attach(&self.out_view))],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.test_pipe);
            pass.set_bind_group(0, &self.test_bg, &[]);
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

fn one_tex(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    src: &wgpu::TextureView,
) -> (wgpu::RenderPipeline, wgpu::BindGroup) {
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-hiz-bgl1"),
        entries: &[tex_entry(0)],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-hiz-pl1"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe = fs_pipe(device, shader, &layout);
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-hiz-bg1"),
        layout: &bgl,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(src),
        }],
    });
    (pipe, bg)
}

fn three_tex(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    hiz: &wgpu::TextureView,
) -> (wgpu::RenderPipeline, wgpu::BindGroup) {
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("aether-hiz-bgl3"),
        entries: &[tex_entry(0), tex_entry(1), tex_entry(2)],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-hiz-pl3"),
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe = fs_pipe(device, shader, &layout);
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-hiz-bg3"),
        layout: &bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(color),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(depth),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(hiz),
            },
        ],
    });
    (pipe, bg)
}

fn fs_pipe(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("aether-hiz-fs"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs"),
            targets: &[Some(rgba())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn rgba() -> wgpu::ColorTargetState {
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
    push(&mut out, [-1.0, -1.0, 1.0, 1.0], [0.25, 0.4, 0.7], 0.85);
    push(&mut out, [-0.35, -0.2, 0.4, 0.65], [0.85, 0.55, 0.2], 0.4);
    push(&mut out, [0.15, -0.75, 0.8, 0.05], [0.75, 0.25, 0.22], 0.22);
    out
}

fn push(out: &mut Vec<f32>, rect: [f32; 4], color: [f32; 3], z: f32) {
    let [x0, y0, x1, y1] = rect;
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x0, y1), (x1, y0), (x1, y1)] {
        out.extend_from_slice(&[x, y, z, 1.0, color[0], color[1], color[2], z]);
    }
}
