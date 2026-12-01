//! Headless wgpu: clear/readback + lean PBR + density FPS + Intent Weave.
//!
//! Agent-oriented GPU paths — Cook–Torrance GGX MR + GPU instances, 5k unlit
//! density bench, and Intent Weave authored-motion presents (not DLSS/FSR FG).
//! **Not** IBL / SSR / Lumen / Nanite. Stub fallback when no adapter.
//! MSRV: rustc ≥1.87 (`docs/msrv.md`).

mod density;
mod pbr;
mod weave;

pub use density::{default_instance_count, DensityMeasure, DensityScene};

pub use pbr::{neon_grid, Camera, Light, MeshInstance, MAX_INSTANCES};
pub use weave::{
    demo_intent_grid, IntentSample, IntentWeaver, WeaveConfig, WeaveStats,
};

use bytemuck::{cast_slice, Pod};
use pbr::{
    instance_layout, unit_cube, vertex_layout, FrameUniforms, InstanceGpu, Vertex, PBR_WGSL,
};

/// Which path produced the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Stub,
    Wgpu,
}

/// Linear clear color (sRGB target; values are written as float clear).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClearColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl ClearColor {
    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// Aether neon accent — easy to spot in capture smoke.
    pub const NEON: Self = Self {
        r: 0.06,
        g: 0.07,
        b: 0.09,
        a: 1.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameStats {
    pub backend: RenderBackend,
    pub width: u32,
    pub height: u32,
    /// True only when a GPU command buffer was submitted.
    pub gpu: bool,
    /// Instances drawn this frame (0 = clear-only).
    pub instances: u32,
    /// Mesh triangles drawn (instances × cube tris).
    pub triangles: u32,
}

#[derive(Debug)]
pub enum RenderError {
    NoAdapter,
    RequestDevice(String),
    MapAsync(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no wgpu adapter"),
            Self::RequestDevice(e) => write!(f, "request_device: {e}"),
            Self::MapAsync(e) => write!(f, "map_async: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

struct PbrGpu {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    vertex_count: u32,
    instance_buf: wgpu::Buffer,
    instance_capacity: u32,
    depth_view: wgpu::TextureView,
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
    pbr: PbrGpu,
}

/// Offscreen renderer: wgpu when possible, CPU stub otherwise.
pub struct Renderer {
    backend: RenderBackend,
    width: u32,
    height: u32,
    clear: ClearColor,
    camera: Camera,
    light: Light,
    instances: Vec<MeshInstance>,
    gpu: Option<GpuState>,
    /// Stub path keeps a CPU framebuffer so capture still works for agent verify.
    stub_rgba: Option<Vec<u8>>,
}

/// Backward-compatible name from the P0 stub era.
pub type RenderStub = Renderer;

impl Renderer {
    /// CPU-only path — always available.
    pub fn stub(width: u32, height: u32) -> Self {
        let n = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            backend: RenderBackend::Stub,
            width,
            height,
            clear: ClearColor::BLACK,
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            gpu: None,
            stub_rgba: Some(vec![0; n]),
        }
    }

    /// Alias used by `aether-host` during P0.
    pub fn new(width: u32, height: u32) -> Self {
        Self::stub(width, height)
    }

    /// Try real wgpu (headless texture + PBR pipeline). Prefer `force_fallback` on CI with lavapipe.
    pub async fn try_wgpu(
        width: u32,
        height: u32,
        force_fallback: bool,
    ) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);

        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::VULKAN
            | wgpu::Backends::METAL
            | wgpu::Backends::DX12
            | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(instance_desc);

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: force_fallback,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-render"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let bytes_per_row = aligned_bytes_per_row(width);
        let buffer_size = u64::from(bytes_per_row) * u64::from(height);

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-offscreen"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-pbr"),
            source: wgpu::ShaderSource::Wgsl(PBR_WGSL.into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-frame-uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-pbr-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-pbr-bg"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-pbr-pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-pbr-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout()), Some(instance_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let mesh = unit_cube();
        let vertex_count = mesh.len() as u32;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cube-vb"),
            size: (mesh.len() * std::mem::size_of::<Vertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertex_buf, 0, cast_slice(&mesh));

        let instance_capacity = 1024u32;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-instance-vb"),
            size: u64::from(instance_capacity) * std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            clear: ClearColor::NEON,
            camera: Camera::default(),
            light: Light::default(),
            instances: Vec::new(),
            gpu: Some(GpuState {
                device,
                queue,
                texture,
                view,
                readback,
                bytes_per_row,
                pbr: PbrGpu {
                    pipeline,
                    bind_group,
                    uniform_buf,
                    vertex_buf,
                    vertex_count,
                    instance_buf,
                    instance_capacity,
                    depth_view,
                },
            }),
            stub_rgba: None,
        })
    }

    /// Prefer wgpu; fall back to stub. `force_fallback` helps lavapipe / CI.
    pub async fn open(width: u32, height: u32, force_fallback: bool) -> Self {
        match Self::try_wgpu(width, height, force_fallback).await {
            Ok(r) => r,
            Err(_) if !force_fallback => match Self::try_wgpu(width, height, true).await {
                Ok(r) => r,
                Err(_) => Self::stub(width, height),
            },
            Err(_) => Self::stub(width, height),
        }
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn set_clear(&mut self, clear: ClearColor) {
        self.clear = clear;
    }

    pub fn set_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    pub fn set_light(&mut self, light: Light) {
        self.light = light;
    }

    pub fn set_instances(&mut self, instances: &[MeshInstance]) {
        let n = instances.len().min(MAX_INSTANCES as usize);
        self.instances.clear();
        self.instances.extend_from_slice(&instances[..n]);
    }

    pub fn instance_count(&self) -> u32 {
        self.instances.len() as u32
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        if self.backend == RenderBackend::Stub {
            let n = (width as usize) * (height as usize) * 4;
            self.stub_rgba = Some(vec![0; n]);
        } else {
            // Drop GPU path to stub-sized honesty: caller should re-`open` for wgpu resize.
            *self = Self::stub(width, height);
        }
    }

    /// Clear / draw. Returns whether a GPU submit happened.
    pub fn frame(&mut self) -> bool {
        self.frame_stats().gpu
    }

    pub fn frame_stats(&mut self) -> FrameStats {
        let n = self.instances.len() as u32;
        let tris = n * 12; // unit cube
        match self.backend {
            RenderBackend::Stub => {
                if let Some(buf) = self.stub_rgba.as_mut() {
                    fill_rgba(buf, self.clear);
                }
                FrameStats {
                    backend: RenderBackend::Stub,
                    width: self.width,
                    height: self.height,
                    gpu: false,
                    instances: n,
                    triangles: tris,
                }
            }
            RenderBackend::Wgpu => {
                self.upload_and_draw();
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                    instances: n,
                    triangles: tris,
                }
            }
        }
    }

    fn upload_and_draw(&mut self) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (vp, eye) = self.camera.view_proj(aspect);
        let dir = {
            let d = glam::Vec3::from_array(self.light.direction).normalize_or_zero();
            if d.length_squared() < 1e-6 {
                glam::Vec3::new(0.0, 1.0, 0.0)
            } else {
                d
            }
        };
        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [dir.x, dir.y, dir.z, self.light.intensity],
            light_color: [
                self.light.color[0],
                self.light.color[1],
                self.light.color[2],
                1.0,
            ],
        };

        let gpu = self.gpu.as_mut().expect("wgpu backend without GpuState");
        gpu.queue
            .write_buffer(&gpu.pbr.uniform_buf, 0, bytes_of(&uniforms));

        let count = self.instances.len() as u32;
        if count > gpu.pbr.instance_capacity {
            let cap = count.next_power_of_two().min(MAX_INSTANCES).max(count);
            gpu.pbr.instance_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-instance-vb"),
                size: u64::from(cap) * std::mem::size_of::<InstanceGpu>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.pbr.instance_capacity = cap;
        }

        if count > 0 {
            let gpu_inst: Vec<InstanceGpu> = self.instances.iter().map(InstanceGpu::from).collect();
            gpu.queue
                .write_buffer(&gpu.pbr.instance_buf, 0, cast_slice(&gpu_inst));
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-pbr-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &gpu.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: self.clear.r,
                            g: self.clear.g,
                            b: self.clear.b,
                            a: self.clear.a,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.pbr.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            if count > 0 {
                pass.set_pipeline(&gpu.pbr.pipeline);
                pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
                pass.set_vertex_buffer(0, gpu.pbr.vertex_buf.slice(..));
                pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                pass.draw(0..gpu.pbr.vertex_count, 0..count);
            }
        }
        gpu.queue.submit(Some(encoder.finish()));
    }

    /// Packed RGBA8 (tight rows, no padding). Stub fills CPU buffer; wgpu copies from texture.
    pub async fn capture_rgba(&mut self) -> Result<Vec<u8>, RenderError> {
        match self.backend {
            RenderBackend::Stub => {
                let buf = self.stub_rgba.clone().unwrap_or_default();
                Ok(buf)
            }
            RenderBackend::Wgpu => {
                let gpu = self.gpu.as_ref().expect("wgpu backend without GpuState");
                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-copy"),
                    });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &gpu.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &gpu.readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(gpu.bytes_per_row),
                            rows_per_image: Some(self.height),
                        },
                    },
                    wgpu::Extent3d {
                        width: self.width,
                        height: self.height,
                        depth_or_array_layers: 1,
                    },
                );
                gpu.queue.submit(Some(encoder.finish()));

                let slice = gpu.readback.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                gpu.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                rx.recv()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;

                let data = slice
                    .get_mapped_range()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                let tight = pack_tight_rgba(&data, self.width, self.height, gpu.bytes_per_row);
                drop(data);
                gpu.readback.unmap();
                Ok(tight)
            }
        }
    }

    /// Adapter info string for smoke logs (empty on stub).
    pub fn adapter_info_hint() -> &'static str {
        "wgpu Instance → PBR GGX mesh instancing + offscreen Rgba8UnormSrgb (no Lumen/Nanite)"
    }
}

fn bytes_of<T: Pod>(t: &T) -> &[u8] {
    cast_slice(std::slice::from_ref(t))
}

pub(crate) fn aligned_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (unpadded + align - 1) / align * align
}

fn fill_rgba(buf: &mut [u8], c: ClearColor) {
    let r = (c.r.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0) as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0) as u8;
    let a = (c.a.clamp(0.0, 1.0) * 255.0) as u8;
    for px in buf.chunks_exact_mut(4) {
        px[0] = r;
        px[1] = g;
        px[2] = b;
        px[3] = a;
    }
}

fn pack_tight_rgba(padded: &[u8], width: u32, height: u32, bytes_per_row: u32) -> Vec<u8> {
    let row_bytes = (width * 4) as usize;
    let mut out = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * bytes_per_row as usize;
        let row: &[u8] = cast_slice(&padded[start..start + row_bytes]);
        out.extend_from_slice(row);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_frame_and_capture() {
        let mut r = Renderer::stub(4, 2);
        r.set_clear(ClearColor {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        });
        let stats = r.frame_stats();
        assert!(!stats.gpu);
        assert_eq!(stats.backend, RenderBackend::Stub);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 4 * 2 * 4);
        assert_eq!(&px[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn wgpu_or_stub_open_smoke() {
        let mut r = pollster::block_on(Renderer::open(64, 64, false));
        let stats = r.frame_stats();
        assert_eq!(stats.width, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 64 * 64 * 4);
        if stats.gpu {
            assert_eq!(r.backend(), RenderBackend::Wgpu);
        } else {
            assert_eq!(r.backend(), RenderBackend::Stub);
        }
    }

    #[test]
    fn wgpu_pbr_instanced_or_stub() {
        let mut r = pollster::block_on(Renderer::open(128, 128, false));
        r.set_instances(&neon_grid(64));
        r.set_camera(Camera {
            eye: [10.0, 8.0, 12.0],
            target: [0.0, 0.5, 0.0],
            ..Camera::default()
        });
        let stats = r.frame_stats();
        assert_eq!(stats.instances, 64);
        assert_eq!(stats.triangles, 64 * 12);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 128 * 128 * 4);
        if stats.gpu {
            // Lit cubes should produce non-uniform pixels (not a flat clear).
            let mut uniq = std::collections::HashSet::new();
            for chunk in px.chunks_exact(4).step_by(17) {
                uniq.insert([chunk[0], chunk[1], chunk[2]]);
                if uniq.len() > 3 {
                    break;
                }
            }
            assert!(
                uniq.len() > 1,
                "expected shaded variation on GPU PBR frame, got {uniq:?}"
            );
        }
    }
}
