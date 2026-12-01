//! Water plane. Two normal-map taps. Not a water editor panel.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const TAPS: u32 = 2;
pub const MAP: u32 = 64;
const GRID: u32 = 48;

const WGSL: &str = r#"
struct U {
    cam_vp: mat4x4<f32>,
    scroll: vec4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var normals: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@location(0) p: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.clip = u.cam_vp * vec4<f32>(p, 1.0);
    o.uv = p.xz * 3.0;
    return o;
}

fn wrap(p: vec2<i32>) -> vec2<i32> {
    return vec2<i32>(p.x & 63, p.y & 63);
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let base = vec2<i32>(i.uv + u.scroll.xy);
    let a = textureLoad(normals, wrap(base), 0).xyz;
    let b = textureLoad(normals, wrap(base + vec2<i32>(3, 2)), 0).xyz;
    let n = normalize((a + b) * 2.0 - vec3<f32>(1.0));
    let lit = saturate(dot(n, normalize(vec3<f32>(0.35, 0.85, 0.25))));
    return vec4<f32>(vec3<f32>(0.04, 0.22, 0.38) + vec3<f32>(0.15, 0.35, 0.45) * lit, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cam_vp: [[f32; 4]; 4],
    scroll: [f32; 4],
}

pub struct WaterFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    verts: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    cam_vp: [[f32; 4]; 4],
    time: f32,
    pub adapter_name: String,
    pub taps: u32,
}

impl WaterFrame {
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
                label: Some("aether-water-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let (positions, indices) = plane();
        let index_count = indices.len() as u32;
        let verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-water-verts"),
            contents: bytemuck::cast_slice(&positions),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-water-indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let normals = device.create_texture_with_data(
            &queue,
            &wgpu::TextureDescriptor {
                label: Some("aether-water-normals"),
                size: wgpu::Extent3d {
                    width: MAP,
                    height: MAP,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &normal_rgba(),
        );
        let cam = camera_matrix(width as f32 / height as f32);
        let cam_vp = cam.to_cols_array_2d();
        let uniforms = Uniforms {
            cam_vp,
            scroll: [0.0; 4],
        };
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-water-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-water"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-water"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        &normals.create_view(&Default::default()),
                    ),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-water"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-water"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-water"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x3,
                        offset: 0,
                        shader_location: 0,
                    }],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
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
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-water-color"),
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
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-water-depth"),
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
        Ok(Self {
            device,
            queue,
            pipeline,
            bind,
            uniform,
            verts,
            indices,
            index_count,
            color: color.create_view(&Default::default()),
            depth: depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            cam_vp,
            time: 0.0,
            adapter_name,
            taps: TAPS,
        })
    }

    pub fn draw(&mut self) {
        self.time += 0.35;
        let uniforms = Uniforms {
            cam_vp: self.cam_vp,
            scroll: [self.time, self.time * 0.6, 0.0, 0.0],
        };
        self.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniforms));
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-water-frame"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-water"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.02,
                            g: 0.05,
                            b: 0.08,
                            a: 1.0,
                        }),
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        self.queue.submit([enc.finish()]);
    }

    /// Drains the queue every 16 frames and at the end.
    pub fn measure_ms(&mut self, warmup: u32, frames: u32) -> f64 {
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

fn camera_matrix(aspect: f32) -> Mat4 {
    #[allow(deprecated)]
    let proj = Mat4::perspective_rh(50.0_f32.to_radians(), aspect, 0.05, 80.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(0.0, 1.4, 4.2), Vec3::new(0.0, 0.0, 0.0), Vec3::Y);
    proj * view
}

fn plane() -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    let n = GRID + 1;
    for z in 0..n {
        for x in 0..n {
            let u = x as f32 / GRID as f32;
            let v = z as f32 / GRID as f32;
            verts.push([u * 16.0 - 8.0, 0.0, v * 16.0 - 8.0]);
        }
    }
    for z in 0..GRID {
        for x in 0..GRID {
            let i = z * n + x;
            indices.extend([i, i + n, i + 1, i + 1, i + n, i + n + 1]);
        }
    }
    (verts, indices)
}

fn normal_rgba() -> Vec<u8> {
    let mut out = Vec::with_capacity((MAP * MAP * 4) as usize);
    for y in 0..MAP {
        for x in 0..MAP {
            let dx = (x as f32 * 0.45).sin() * 0.45;
            let dz = (y as f32 * 0.37).cos() * 0.45;
            let len = (dx * dx + 1.0 + dz * dz).sqrt();
            let nx = dx / len;
            let ny = 1.0 / len;
            let nz = dz / len;
            out.push(((nx * 0.5 + 0.5) * 255.0) as u8);
            out.push(((ny * 0.5 + 0.5) * 255.0) as u8);
            out.push(((nz * 0.5 + 0.5) * 255.0) as u8);
            out.push(255);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_taps_and_a_plane() {
        assert_eq!(TAPS, 2);
        assert_eq!(WGSL.matches("textureLoad").count(), 2);
        let (verts, idx) = plane();
        assert_eq!(verts.len() as u32, (GRID + 1) * (GRID + 1));
        assert_eq!(idx.len() as u32, GRID * GRID * 6);
        assert_eq!(normal_rgba().len() as u32, MAP * MAP * 4);
    }
}
