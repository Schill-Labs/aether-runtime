//! Full-resolution 5-tap unsharp. Not a sharpen panel.
use crate::RenderError;

pub const TAPS: u32 = 5;

const SHARP_WGSL: &str = r#"
@vertex
fn vs(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    switch vi {
        case 0u: { return vec4<f32>(-1.0, -1.0, 0.0, 1.0); }
        case 1u: { return vec4<f32>(3.0, -1.0, 0.0, 1.0); }
        default: { return vec4<f32>(-1.0, 3.0, 0.0, 1.0); }
    }
}

fn lum(p: vec2<f32>) -> f32 {
    let uv = p / vec2<f32>(1280.0, 720.0);
    return fract(sin(dot(uv, vec2<f32>(12.9898, 78.233))) * 43758.5453);
}

@fragment
fn fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = pos.xy;
    let c = lum(p);
    let n = lum(p + vec2<f32>(1.0, 0.0))
        + lum(p + vec2<f32>(-1.0, 0.0))
        + lum(p + vec2<f32>(0.0, 1.0))
        + lum(p + vec2<f32>(0.0, -1.0));
    let s = saturate(c * 1.6 - n * 0.15);
    return vec4<f32>(vec3<f32>(s), 1.0);
}
"#;

pub struct SharpFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipe: wgpu::RenderPipeline,
    view: wgpu::TextureView,
    pub taps: u32,
}

impl SharpFrame {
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
                label: Some("aether-sharp-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-sharp-color"),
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
            label: Some("aether-sharp-shader"),
            source: wgpu::ShaderSource::Wgsl(SHARP_WGSL.into()),
        });
        let pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-sharp-pipe"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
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
            view: tex.create_view(&Default::default()),
            taps: TAPS,
        })
    }

    pub fn draw(&self) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-sharp"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-sharp-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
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
            pass.set_pipeline(&self.pipe);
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
