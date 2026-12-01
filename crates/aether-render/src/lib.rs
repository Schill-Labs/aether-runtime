//! Headless wgpu clear + RGBA readback.
//!
//! Not PBR / Lumen / Nanite — only a real GPU (or lavapipe) clear path plus an
//! honest CPU stub when no adapter is available. MSRV: rustc ≥1.87 (`docs/msrv.md`).

// bytemuck reserved for vertex/uniform casts as meshes land (MIT OR Apache-2.0 / Zlib).
use bytemuck::cast_slice;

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
        r: 0.1,
        g: 0.85,
        b: 0.55,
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

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
}

/// Offscreen renderer: wgpu when possible, CPU stub otherwise.
pub struct Renderer {
    backend: RenderBackend,
    width: u32,
    height: u32,
    clear: ClearColor,
    gpu: Option<GpuState>,
    /// Stub path keeps a CPU framebuffer so capture still works for agent verify.
    stub_rgba: Option<Vec<u8>>,
}

/// Backward-compatible name from the P0 stub era.
pub type RenderStub = Renderer;

impl Renderer {
    /// CPU-only path — always available.
    pub fn stub(width: u32, height: u32) -> Self {
        let n = (width as usize).saturating_mul(height as usize).saturating_mul(4);
        Self {
            backend: RenderBackend::Stub,
            width,
            height,
            clear: ClearColor::BLACK,
            gpu: None,
            stub_rgba: Some(vec![0; n]),
        }
    }

    /// Alias used by `aether-host` during P0.
    pub fn new(width: u32, height: u32) -> Self {
        Self::stub(width, height)
    }

    /// Try real wgpu (headless texture). Prefer `force_fallback` on CI with lavapipe.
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

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            clear: ClearColor::NEON,
            gpu: Some(GpuState {
                device,
                queue,
                texture,
                view,
                readback,
                bytes_per_row,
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

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        // Recreate GPU resources on next open — keep stub buffer in sync for now.
        if self.backend == RenderBackend::Stub {
            let n = (width as usize) * (height as usize) * 4;
            self.stub_rgba = Some(vec![0; n]);
        } else {
            // Drop GPU path to stub-sized honesty: caller should re-`open` for wgpu resize.
            // Avoid silent wrong-size GPU texture.
            *self = Self::stub(width, height);
        }
    }

    /// Clear the offscreen target. Returns whether a GPU submit happened.
    pub fn frame(&mut self) -> bool {
        self.frame_stats().gpu
    }

    pub fn frame_stats(&mut self) -> FrameStats {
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
                }
            }
            RenderBackend::Wgpu => {
                let gpu = self.gpu.as_ref().expect("wgpu backend without GpuState");
                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-frame"),
                    });
                {
                    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("aether-clear"),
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
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        ..Default::default()
                    });
                }
                gpu.queue.submit(Some(encoder.finish()));
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                }
            }
        }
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
        "wgpu Instance → request_adapter → offscreen Rgba8UnormSrgb clear"
    }
}

fn aligned_bytes_per_row(width: u32) -> u32 {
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
        // Prefer real adapter; fall back is still a valid honest result.
        let mut r = pollster::block_on(Renderer::open(64, 64, false));
        let stats = r.frame_stats();
        assert_eq!(stats.width, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 64 * 64 * 4);
        if stats.gpu {
            assert_eq!(r.backend(), RenderBackend::Wgpu);
            // Default clear is NEON — green channel high.
            assert!(px[1] > 100, "expected neon-ish green on GPU clear");
        } else {
            assert_eq!(r.backend(), RenderBackend::Stub);
        }
    }
}
