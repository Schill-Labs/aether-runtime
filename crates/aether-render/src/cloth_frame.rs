//! Soft cloth strip. Top row is pinned. Not a cloth editor panel.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::RenderError;

pub const COLS: u32 = 64;
pub const ROWS: u32 = 12;
pub const COUNT: u32 = COLS * ROWS;
const SPACING: f32 = 0.04;

const SIM_WGSL: &str = r#"
struct P {
    pos: vec4<f32>,
    prev: vec4<f32>,
}
@group(0) @binding(0) var<storage, read> src: array<P>;
@group(0) @binding(1) var<storage, read_write> dst: array<P>;

const COLS: u32 = 64u;
const ROWS: u32 = 12u;
const REST: f32 = 0.04;

fn at(x: u32, y: u32) -> vec3<f32> {
    return src[y * COLS + x].pos.xyz;
}

fn pull(pos: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let d = other - pos;
    let len = max(length(d), 1e-4);
    return d * (1.0 - REST / len) * 0.5;
}

@compute @workgroup_size(64)
fn integrate(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= COLS * ROWS) { return; }
    let p = src[i];
    if (p.pos.w == 0.0) {
        dst[i] = p;
        return;
    }
    let vel = (p.pos.xyz - p.prev.xyz) * 0.98;
    let next = p.pos.xyz + vel + vec3<f32>(0.35, -2.4, 0.15) * 0.0004;
    dst[i].prev = p.pos;
    dst[i].pos = vec4<f32>(next, p.pos.w);
}

@compute @workgroup_size(64)
fn constrain(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= COLS * ROWS) { return; }
    let p = src[i];
    if (p.pos.w == 0.0) {
        dst[i] = p;
        return;
    }
    let x = i % COLS;
    let y = i / COLS;
    var pos = p.pos.xyz;
    if (x > 0u) { pos += pull(pos, at(x - 1u, y)); }
    if (x + 1u < COLS) { pos += pull(pos, at(x + 1u, y)); }
    if (y > 0u) { pos += pull(pos, at(x, y - 1u)); }
    if (y + 1u < ROWS) { pos += pull(pos, at(x, y + 1u)); }
    dst[i].prev = p.prev;
    dst[i].pos = vec4<f32>(pos, p.pos.w);
}
"#;

const DRAW_WGSL: &str = r#"
struct P {
    pos: vec4<f32>,
    prev: vec4<f32>,
}
struct U {
    cam_vp: mat4x4<f32>,
}
@group(0) @binding(0) var<storage, read> cloth: array<P>;
@group(0) @binding(1) var<uniform> u: U;

const COLS: u32 = 64u;

fn corner(i: u32) -> vec2<u32> {
    switch i {
        case 0u: { return vec2<u32>(0u, 0u); }
        case 1u: { return vec2<u32>(1u, 0u); }
        case 2u: { return vec2<u32>(1u, 1u); }
        case 3u: { return vec2<u32>(0u, 0u); }
        case 4u: { return vec2<u32>(1u, 1u); }
        default: { return vec2<u32>(0u, 1u); }
    }
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) shade: f32,
}

@vertex
fn vs(@builtin(vertex_index) vi: u32) -> VsOut {
    let cell = vi / 6u;
    let c = corner(vi % 6u);
    let x = cell % (COLS - 1u) + c.x;
    let y = cell / (COLS - 1u) + c.y;
    let p = cloth[y * COLS + x].pos;
    var o: VsOut;
    o.clip = u.cam_vp * vec4<f32>(p.xyz, 1.0);
    o.shade = saturate(0.35 + p.y);
    return o;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(vec3<f32>(0.55, 0.62, 0.78) * i.shade, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Particle {
    pos: [f32; 4],
    prev: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cam_vp: [[f32; 4]; 4],
}

pub struct ClothFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    integrate: wgpu::ComputePipeline,
    constrain: wgpu::ComputePipeline,
    draw_pipe: wgpu::RenderPipeline,
    to_b: wgpu::BindGroup,
    to_a: wgpu::BindGroup,
    draw_bg: wgpu::BindGroup,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    pub adapter_name: String,
    pub cols: u32,
    pub rows: u32,
    pub pins: u32,
}

impl ClothFrame {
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
        let info = adapter.get_info();
        let adapter_name = format!("{} ({:?})", info.name, info.backend);
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-cloth-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let init = initial_particles();
        let bytes = bytemuck::cast_slice(&init);
        let usage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let buf_a = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cloth-a"),
            size: bytes.len() as u64,
            usage,
            mapped_at_creation: false,
        });
        let buf_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cloth-b"),
            size: bytes.len() as u64,
            usage,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buf_a, 0, bytes);
        queue.write_buffer(&buf_b, 0, bytes);

        let cam = camera_matrix(width as f32 / height as f32);
        let uniforms = Uniforms {
            cam_vp: cam.to_cols_array_2d(),
        };
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cloth-cam"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let sim_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cloth-sim"),
            entries: &[storage_entry(0, true), storage_entry(1, false)],
        });
        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-cloth-draw"),
            entries: &[
                storage_entry(0, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let to_b = bind_pair(&device, &sim_bgl, &buf_a, &buf_b);
        let to_a = bind_pair(&device, &sim_bgl, &buf_b, &buf_a);
        let draw_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-cloth-draw"),
            layout: &draw_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buf_b.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform_buf.as_entire_binding(),
                },
            ],
        });

        let sim = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cloth-sim"),
            source: wgpu::ShaderSource::Wgsl(SIM_WGSL.into()),
        });
        let draw = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-cloth-draw"),
            source: wgpu::ShaderSource::Wgsl(DRAW_WGSL.into()),
        });
        let sim_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cloth-sim"),
            bind_group_layouts: &[Some(&sim_bgl)],
            immediate_size: 0,
        });
        let draw_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-cloth-draw"),
            bind_group_layouts: &[Some(&draw_bgl)],
            immediate_size: 0,
        });
        let integrate = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-cloth-integrate"),
            layout: Some(&sim_layout),
            module: &sim,
            entry_point: Some("integrate"),
            compilation_options: Default::default(),
            cache: None,
        });
        let constrain = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("aether-cloth-constrain"),
            layout: Some(&sim_layout),
            module: &sim,
            entry_point: Some("constrain"),
            compilation_options: Default::default(),
            cache: None,
        });
        let draw_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-cloth-draw"),
            layout: Some(&draw_layout),
            vertex: wgpu::VertexState {
                module: &draw,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &draw,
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

        let color = device.create_texture(&color_tex(width, height));
        let depth = device.create_texture(&depth_tex(width, height));
        Ok(Self {
            device,
            queue,
            integrate,
            constrain,
            draw_pipe,
            to_b,
            to_a,
            draw_bg,
            color: color.create_view(&Default::default()),
            depth: depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            adapter_name,
            cols: COLS,
            rows: ROWS,
            pins: COLS,
        })
    }

    pub fn draw(&self) {
        let groups = (COUNT + 63) / 64;
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-cloth-frame"),
            });
        self.dispatch(&mut enc, &self.integrate, &self.to_b, groups);
        self.dispatch(&mut enc, &self.constrain, &self.to_a, groups);
        self.dispatch(&mut enc, &self.constrain, &self.to_b, groups);
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-cloth"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.draw_pipe);
            pass.set_bind_group(0, &self.draw_bg, &[]);
            let verts = (COLS - 1) * (ROWS - 1) * 6;
            pass.draw(0..verts, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    fn dispatch(
        &self,
        enc: &mut wgpu::CommandEncoder,
        pipe: &wgpu::ComputePipeline,
        bg: &wgpu::BindGroup,
        groups: u32,
    ) {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("aether-cloth"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipe);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups(groups, 1, 1);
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

fn storage_entry(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: if read_only {
            wgpu::ShaderStages::COMPUTE | wgpu::ShaderStages::VERTEX
        } else {
            wgpu::ShaderStages::COMPUTE
        },
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bind_pair(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src: &wgpu::Buffer,
    dst: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-cloth-pair"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: src.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: dst.as_entire_binding(),
            },
        ],
    })
}

fn color_tex(width: u32, height: u32) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("aether-cloth-color"),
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
    }
}

fn depth_tex(width: u32, height: u32) -> wgpu::TextureDescriptor<'static> {
    wgpu::TextureDescriptor {
        label: Some("aether-cloth-depth"),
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
    }
}

fn camera_matrix(aspect: f32) -> Mat4 {
    #[allow(deprecated)]
    let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.05, 40.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(0.0, 0.8, 2.4), Vec3::new(0.0, 0.9, 0.0), Vec3::Y);
    proj * view
}

fn initial_particles() -> Vec<Particle> {
    let mut out = Vec::with_capacity(COUNT as usize);
    for y in 0..ROWS {
        for x in 0..COLS {
            let px = (x as f32 - (COLS as f32 - 1.0) * 0.5) * SPACING;
            let py = 1.4 - y as f32 * SPACING;
            let pinned = if y == 0 { 0.0 } else { 1.0 };
            let pos = [px, py, 0.0, pinned];
            out.push(Particle { pos, prev: pos });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_row_is_pinned() {
        let parts = initial_particles();
        assert_eq!(parts.len() as u32, COUNT);
        assert_eq!(parts.iter().filter(|p| p.pos[3] == 0.0).count() as u32, COLS);
        assert!(parts.iter().any(|p| p.pos[3] == 1.0));
    }
}
