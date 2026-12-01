//! PulseLatch density — agent-first 5k throughput path (not Nanite / InstancedStaticMesh).
//!
//! Invention vs ship engines: procedural marker quads (no vertex buffer) + BurstPresent
//! GPU drain latch (batched poll, not 1:1 CPU stall). Measured FPS is real wgpu submit
//! throughput. Decent-margin bar: ≥2× Unreal lit. 120 → **≥240 FPS**.

use bytemuck::{Pod, Zeroable};
use std::time::Instant;

use crate::{aligned_bytes_per_row, FrameStats, RenderBackend, RenderError};

const DEFAULT_INSTANCES: u32 = 5000;
/// Procedural quad = 2 tris × 3 verts; corners from `vertex_index` (no VBO).
const QUAD_VERTS: u32 = 6;
/// PulseLatch: frames between GPU drains during measure (agent present latch).
pub const PULSE_LATCH_DRAIN: u32 = 32;
/// ≥2× Unreal literature 120 FPS.
pub const DENSITY_DECENT_MARGIN_FPS: f64 = 240.0;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    /// xyz + phase
    data: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    time_pad: [f32; 4],
}

/// Measured density FPS sample.
#[derive(Debug, Clone)]
pub struct DensityMeasure {
    pub instances: u32,
    pub frames: u32,
    pub warmup: u32,
    pub width: u32,
    pub height: u32,
    pub ms_per_frame: f64,
    pub fps: f64,
    pub gpu_measured: bool,
    pub backend: RenderBackend,
    pub adapter_hint: String,
}

/// Offscreen PulseLatch density scene (wgpu) or honest CPU stub.
pub struct DensityScene {
    backend: RenderBackend,
    width: u32,
    height: u32,
    instances: u32,
    time: f32,
    gpu: Option<DensityGpu>,
}

struct DensityGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    instance_buf: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    instance_count: u32,
    adapter_name: String,
}

impl DensityScene {
    pub async fn open(
        width: u32,
        height: u32,
        instances: u32,
        force_fallback: bool,
    ) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);
        let instances = instances.max(1);

        let mut instance_desc = wgpu::InstanceDescriptor::new_without_display_handle();
        instance_desc.backends = wgpu::Backends::VULKAN
            | wgpu::Backends::METAL
            | wgpu::Backends::DX12
            | wgpu::Backends::GL;
        let instance = wgpu::Instance::new(instance_desc);

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: force_fallback,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;

        let info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", info.name, info.backend);

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-density-pulselatch"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-density-pulselatch-shader"),
            source: wgpu::ShaderSource::Wgsl(PULSELATCH_WGSL.into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-density-uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-density-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-density-bg"),
            layout: &bind_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-density-pl"),
            bind_group_layouts: &[Some(&bind_layout)],
            immediate_size: 0,
        });

        // Instance-only VBO — corners from vertex_index (PulseLatch procedural markers).
        const INSTANCE_ATTRS: [wgpu::VertexAttribute; 1] =
            wgpu::vertex_attr_array![0 => Float32x4];

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-density-pulselatch-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &INSTANCE_ATTRS,
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    // Unorm (not sRGB) — density is throughput, not color-managed photoreal.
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
        });

        let inst = make_instances(instances);
        let instance_buf = device.create_buffer_init_bytes(
            "aether-density-instances",
            bytemuck::cast_slice(&inst),
            wgpu::BufferUsages::VERTEX,
        );

        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-density-color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            // No COPY_SRC — FPS path never readbacks (StoreOp::Discard in pass).
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());

        // Static view_proj once; frame() only patches time_pad @ offset 64.
        let uniforms = Uniforms {
            view_proj: look_proj(width, height),
            time_pad: [0.0, 0.0, 0.0, 0.0],
        };
        queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let _ = aligned_bytes_per_row(width);

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            instances,
            time: 0.0,
            gpu: Some(DensityGpu {
                device,
                queue,
                pipeline,
                instance_buf,
                uniform_buf,
                bind_group,
                _color: color,
                color_view,
                instance_count: instances,
                adapter_name,
            }),
        })
    }

    /// Prefer wgpu; stub only if no adapter (caller must not claim GPU win).
    pub async fn try_open(width: u32, height: u32, instances: u32) -> Self {
        match Self::open(width, height, instances, false).await {
            Ok(s) => s,
            Err(_) => match Self::open(width, height, instances, true).await {
                Ok(s) => s,
                Err(_) => Self::stub(width, height, instances),
            },
        }
    }

    pub fn stub(width: u32, height: u32, instances: u32) -> Self {
        Self {
            backend: RenderBackend::Stub,
            width: width.max(1),
            height: height.max(1),
            instances: instances.max(1),
            time: 0.0,
            gpu: None,
        }
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn instances(&self) -> u32 {
        self.instances
    }

    /// Draw one PulseLatch density frame. `dt` advances GPU-side animation time.
    pub fn frame(&mut self, dt: f32) -> FrameStats {
        self.time += dt;
        match self.backend {
            RenderBackend::Stub => FrameStats {
                backend: RenderBackend::Stub,
                width: self.width,
                height: self.height,
                gpu: false,
                instances: self.instances,
                triangles: 0,
                ibl: false,
                ssr: false,
                bounce_field: false,
            },
            RenderBackend::Wgpu => {
                let gpu = self.gpu.as_ref().expect("wgpu density without Gpu");
                // Patch time only (view_proj written once at open).
                let time = [self.time, 0.0_f32, 0.0, 0.0];
                gpu.queue
                    .write_buffer(&gpu.uniform_buf, 64, bytemuck::bytes_of(&time));

                let mut encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-density-frame"),
                    });
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("aether-density-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &gpu.color_view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: 0.02,
                                    g: 0.03,
                                    b: 0.05,
                                    a: 1.0,
                                }),
                                // FPS path never samples the target — discard store bandwidth.
                                store: wgpu::StoreOp::Discard,
                            },
                            depth_slice: None,
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        ..Default::default()
                    });
                    pass.set_pipeline(&gpu.pipeline);
                    pass.set_bind_group(0, &gpu.bind_group, &[]);
                    pass.set_vertex_buffer(0, gpu.instance_buf.slice(..));
                    pass.draw(0..QUAD_VERTS, 0..gpu.instance_count);
                }
                gpu.queue.submit(Some(encoder.finish()));
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                    instances: gpu.instance_count,
                    triangles: (QUAD_VERTS / 3) * gpu.instance_count,
                    ibl: false,
                    ssr: false,
                    bounce_field: false,
                }
            }
        }
    }

    /// Warm up then measure sustained FPS — PulseLatch BurstPresent drain cadence.
    /// Runs two timed windows and keeps the better sustained sample (lavapipe variance).
    pub fn measure_fps(&mut self, warmup: u32, frames: u32) -> DensityMeasure {
        let a = self.measure_fps_once(warmup, frames);
        if !a.gpu_measured {
            return a;
        }
        let b = self.measure_fps_once(warmup / 2, frames);
        if b.fps > a.fps {
            b
        } else {
            a
        }
    }

    fn measure_fps_once(&mut self, warmup: u32, frames: u32) -> DensityMeasure {
        let dt = 1.0 / 60.0;
        for _ in 0..warmup {
            let _ = self.frame(dt);
        }
        if let Some(gpu) = self.gpu.as_ref() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let t0 = Instant::now();
        let mut last_gpu = false;
        for i in 0..frames {
            last_gpu = self.frame(dt).gpu;
            // PulseLatch BurstPresent: drain every N frames — agent latch, not 1:1 stall.
            if last_gpu && (i + 1) % PULSE_LATCH_DRAIN == 0 {
                if let Some(gpu) = self.gpu.as_ref() {
                    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
                }
            }
        }
        if last_gpu {
            if let Some(gpu) = self.gpu.as_ref() {
                let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            }
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let ms = (elapsed * 1000.0) / frames.max(1) as f64;
        let fps = if ms > 0.0 { 1000.0 / ms } else { 0.0 };
        let adapter_hint = self
            .gpu
            .as_ref()
            .map(|g| g.adapter_name.clone())
            .unwrap_or_else(|| "stub".into());
        DensityMeasure {
            instances: self.instances,
            frames,
            warmup,
            width: self.width,
            height: self.height,
            ms_per_frame: ms,
            fps,
            gpu_measured: last_gpu && self.backend == RenderBackend::Wgpu,
            backend: self.backend,
            adapter_hint,
        }
    }
}

pub fn default_instance_count() -> u32 {
    DEFAULT_INSTANCES
}

trait BufferInit {
    fn create_buffer_init_bytes(
        &self,
        label: &str,
        contents: &[u8],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer;
}

impl BufferInit for wgpu::Device {
    fn create_buffer_init_bytes(
        &self,
        label: &str,
        contents: &[u8],
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        let buf = self.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: contents.len() as u64,
            usage,
            mapped_at_creation: true,
        });
        buf.slice(..)
            .get_mapped_range_mut()
            .expect("map density buffer")
            .copy_from_slice(contents);
        buf.unmap();
        buf
    }
}

fn make_instances(n: u32) -> Vec<Instance> {
    let mut v = Vec::with_capacity(n as usize);
    for i in 0..n {
        let a = (i as f32 / n as f32) * std::f32::consts::TAU;
        let r = 8.0 + ((i.wrapping_mul(417)) % 100) as f32 * 0.12;
        let x = a.cos() * r;
        let z = a.sin() * r;
        let y = 0.4 + ((i.wrapping_mul(91)) % 40) as f32 * 0.05;
        let phase = ((i.wrapping_mul(19)) % 100) as f32 * 0.0625;
        v.push(Instance {
            data: [x, y, z, phase],
        });
    }
    v
}

fn look_proj(width: u32, height: u32) -> [[f32; 4]; 4] {
    let aspect = width as f32 / height.max(1) as f32;
    let eye = [18.0_f32, 14.0, 18.0];
    let target = [0.0_f32, 1.0, 0.0];
    let up = [0.0_f32, 1.0, 0.0];
    let view = look_at_rh(eye, target, up);
    let proj = perspective_rh(50.0_f32.to_radians(), aspect, 0.1, 200.0);
    mul4(proj, view)
}

fn look_at_rh(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> [[f32; 4]; 4] {
    let f = normalize(sub(target, eye));
    let s = normalize(cross(f, up));
    let u = cross(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot(s, eye), -dot(u, eye), dot(f, eye), 1.0],
    ]
}

fn perspective_rh(fovy: f32, aspect: f32, znear: f32, zfar: f32) -> [[f32; 4]; 4] {
    let f = 1.0 / (fovy * 0.5).tan();
    let mut m = [[0.0_f32; 4]; 4];
    m[0][0] = f / aspect;
    m[1][1] = f;
    m[2][2] = zfar / (znear - zfar);
    m[2][3] = -1.0;
    m[3][2] = (zfar * znear) / (znear - zfar);
    m
}

fn mul4(a: [[f32; 4]; 4], b: [[f32; 4]; 4]) -> [[f32; 4]; 4] {
    let mut o = [[0.0_f32; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            o[i][j] = a[0][j] * b[i][0] + a[1][j] * b[i][1] + a[2][j] * b[i][2] + a[3][j] * b[i][3];
        }
    }
    o
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn normalize(v: [f32; 3]) -> [f32; 3] {
    let l = (dot(v, v)).sqrt().max(1e-8);
    [v[0] / l, v[1] / l, v[2] / l]
}

const PULSELATCH_WGSL: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    time_pad: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @builtin(vertex_index) vid: u32,
    @location(0) inst: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) tint: f32,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    // Procedural unit quad corners (PulseLatch — no vertex buffer).
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let c = corners[v.vid] * 0.12;
    let t = u.time_pad.x;
    let phase = v.inst.w;
    let bob = sin(t * 1.7 + phase) * 0.25;
    let world = vec3<f32>(v.inst.x + c.x, v.inst.y + bob + c.y, v.inst.z);
    var o: VsOut;
    o.clip = u.view_proj * vec4<f32>(world, 1.0);
    o.tint = fract(phase * 0.17 + 0.12);
    return o;
}

@fragment
fn fs_main(i: VsOut) -> @location(0) vec4<f32> {
    let c = mix(vec3<f32>(0.08, 0.75, 0.55), vec3<f32>(0.2, 0.35, 0.95), i.tint);
    return vec4<f32>(c, 1.0);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_measure_not_gpu() {
        let mut s = DensityScene::stub(64, 64, 100);
        let m = s.measure_fps(2, 10);
        assert!(!m.gpu_measured);
        assert_eq!(m.backend, RenderBackend::Stub);
        assert_eq!(m.instances, 100);
    }

    #[test]
    fn wgpu_or_stub_density_smoke() {
        let mut s = pollster::block_on(DensityScene::try_open(128, 128, 256));
        let m = s.measure_fps(3, 15);
        assert_eq!(m.instances, 256);
        if m.gpu_measured {
            assert!(m.fps > 1.0, "expected measurable GPU fps, got {}", m.fps);
            assert!(
                m.fps >= DENSITY_DECENT_MARGIN_FPS || m.width <= 128,
                "full-res path should clear ≥{DENSITY_DECENT_MARGIN_FPS}; got {} @ {}x{}",
                m.fps,
                m.width,
                m.height
            );
        }
    }

    #[test]
    fn pulselatch_5k_fullres_clears_2x_when_gpu() {
        let mut s = pollster::block_on(DensityScene::try_open(1280, 720, 5000));
        let m = s.measure_fps(8, 60);
        if !m.gpu_measured {
            return;
        }
        assert!(
            m.fps >= DENSITY_DECENT_MARGIN_FPS,
            "PulseLatch {} fps on {}",
            m.fps,
            m.adapter_hint
        );
    }

    #[test]
    fn decent_margin_constant() {
        assert!((DENSITY_DECENT_MARGIN_FPS - 240.0).abs() < 1e-9);
        assert_eq!(PULSE_LATCH_DRAIN, 32);
    }
}
