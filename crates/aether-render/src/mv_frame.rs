//! Full-resolution motion vectors from current and previous clip positions.
//! Not a motion-blur panel and not DLSS.
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const TAPS: u32 = 2;

const MV_WGSL: &str = r#"
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) curr: vec2<f32>,
    @location(1) prev: vec2<f32>,
}

@vertex
fn vs(@location(0) p: vec4<f32>, @location(1) prev: vec2<f32>) -> VsOut {
    var o: VsOut;
    o.pos = vec4<f32>(p.xy, p.z, 1.0);
    o.curr = p.xy;
    o.prev = prev;
    return o;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    let v = (in.curr - in.prev) * 0.5 + vec2<f32>(0.5);
    return vec4<f32>(v, 0.0, 1.0);
}
"#;

pub struct MvFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::RenderPipeline,
    verts: wgpu::Buffer,
    view: wgpu::TextureView,
    pub taps: u32,
}

impl MvFrame {
    pub async fn open(width: u32, height: u32) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);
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
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-mv-frame"),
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
            label: Some("aether-mv-verts"),
            contents: bytemuck::cast_slice(&scene_quads()),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-mv-velocity"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-mv-shader"),
            source: wgpu::ShaderSource::Wgsl(MV_WGSL.into()),
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-mv-pipe"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 16,
                            shader_location: 1,
                        },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        Ok(Self {
            device,
            queue,
            pipe,
            verts,
            view: tex.create_view(&Default::default()),
            taps: TAPS,
        })
    }

    pub fn draw(&self) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-mv"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-mv-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.5,
                            g: 0.5,
                            b: 0.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.pipe);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.draw(0..18, 0..1);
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

fn scene_quads() -> Vec<f32> {
    let mut out = Vec::new();
    push(&mut out, [-0.8, -0.6, 0.1, 0.4], [-0.86, -0.66]);
    push(&mut out, [-0.1, -0.2, 0.45, 0.35], [-0.04, -0.28]);
    push(&mut out, [0.2, -0.7, 0.85, -0.1], [0.12, -0.78]);
    out
}

fn push(out: &mut Vec<f32>, rect: [f32; 4], prev: [f32; 2]) {
    let [x0, y0, x1, y1] = rect;
    let z = 0.3;
    for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x0, y1), (x1, y0), (x1, y1)] {
        let px = prev[0] + (x - x0);
        let py = prev[1] + (y - y0);
        out.extend_from_slice(&[x, y, z, 1.0, px, py]);
    }
}
