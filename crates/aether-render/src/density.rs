//! Lean 5k-instance density path — one draw call, GPU time anim, unlit.
//! Agent-first: not PBR / Lumen / Nanite. Measures real GPU submit FPS.

use bytemuck::{Pod, Zeroable};
use std::time::Instant;

use crate::{aligned_bytes_per_row, FrameStats, RenderBackend, RenderError};

const DEFAULT_INSTANCES: u32 = 5000;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 3],
}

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

/// Offscreen instanced density scene (wgpu) or honest CPU stub.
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
    vertex_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    _color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth: wgpu::TextureView,
    instance_count: u32,
    vertex_count: u32,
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
                label: Some("aether-density"),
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
            label: Some("aether-density-shader"),
            source: wgpu::ShaderSource::Wgsl(DENSITY_WGSL.into()),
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

        const VERTEX_ATTRS: [wgpu::VertexAttribute; 1] =
            wgpu::vertex_attr_array![0 => Float32x3];
        const INSTANCE_ATTRS: [wgpu::VertexAttribute; 1] =
            wgpu::vertex_attr_array![1 => Float32x4];

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-density-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &VERTEX_ATTRS,
                    }),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &INSTANCE_ATTRS,
                    }),
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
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

        let verts = unit_quad_vertices();
        let vertex_buf = device.create_buffer_init_bytes(
            "aether-density-verts",
            bytemuck::cast_slice(&verts),
            wgpu::BufferUsages::VERTEX,
        );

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
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-density-depth"),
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
        let depth = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

        // Touch aligned_bytes_per_row so resize/capture helpers stay linked for agents.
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
                vertex_buf,
                instance_buf,
                uniform_buf,
                bind_group,
                _color: color,
                color_view,
                depth,
                instance_count: instances,
                vertex_count: verts.len() as u32,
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

    /// Draw one density frame. `dt` advances GPU-side animation uniform.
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
                let uniforms = Uniforms {
                    view_proj: look_proj(self.width, self.height),
                    time_pad: [self.time, 0.0, 0.0, 0.0],
                };
                gpu.queue
                    .write_buffer(&gpu.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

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
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &gpu.depth,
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
                    pass.set_pipeline(&gpu.pipeline);
                    pass.set_bind_group(0, &gpu.bind_group, &[]);
                    pass.set_vertex_buffer(0, gpu.vertex_buf.slice(..));
                    pass.set_vertex_buffer(1, gpu.instance_buf.slice(..));
                    pass.draw(0..gpu.vertex_count, 0..gpu.instance_count);
                }
                gpu.queue.submit(Some(encoder.finish()));
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                    instances: gpu.instance_count,
                    triangles: (gpu.vertex_count / 3) * gpu.instance_count,
                    ibl: false,
                    ssr: false,
                    bounce_field: false,
                }
            }
        }
    }

    /// Warm up then measure sustained FPS for `frames` draws.
    pub fn measure_fps(&mut self, warmup: u32, frames: u32) -> DensityMeasure {
        let dt = 1.0 / 60.0;
        for _ in 0..warmup {
            let _ = self.frame(dt);
        }
        let t0 = Instant::now();
        let mut last_gpu = false;
        for i in 0..frames {
            last_gpu = self.frame(dt).gpu;
            // Pipeline ~3 frames then drain — realistic sustained present, not 1:1 CPU stall.
            if last_gpu && (i + 1) % 3 == 0 {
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

fn unit_quad_vertices() -> Vec<Vertex> {
    // Agent-first density markers: axis-aligned quads (2 tris), not PBR meshes.
    const S: f32 = 0.22;
    let q = [
        [-S, -S, 0.0],
        [S, -S, 0.0],
        [S, S, 0.0],
        [-S, S, 0.0],
    ];
    let mut out = Vec::with_capacity(6);
    for tri in [[0usize, 1, 2], [0, 2, 3]] {
        for &i in &tri {
            out.push(Vertex { pos: q[i] });
        }
    }
    out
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

const DENSITY_WGSL: &str = r#"
struct Uniforms {
    view_proj: mat4x4<f32>,
    time_pad: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) inst: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) tint: f32,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    let t = u.time_pad.x;
    let phase = v.inst.w;
    let bob = sin(t * 1.7 + phase) * 0.25;
    let world = vec3<f32>(v.inst.x, v.inst.y + bob, v.inst.z) + v.pos;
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
        }
    }
}
