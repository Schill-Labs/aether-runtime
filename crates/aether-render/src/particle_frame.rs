//! 50k soft billboards that rest on a depth buffer. Not Niagara or VFX Graph.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const COUNT: u32 = 50_000;
const COLS: u32 = 250;
const ROWS: u32 = 200;

const DEPTH_WGSL: &str = r#"
struct U {
    cam_vp: mat4x4<f32>,
    viewport: vec4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;

@vertex
fn vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {
    return u.cam_vp * vec4<f32>(p, 1.0);
}
"#;

const PARTICLE_WGSL: &str = r#"
struct U {
    cam_vp: mat4x4<f32>,
    viewport: vec4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var scene_depth: texture_depth_2d;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) contact: f32,
}

fn corner(vi: u32) -> vec2<f32> {
    switch vi {
        case 0u: { return vec2<f32>(-1.0, -1.0); }
        case 1u: { return vec2<f32>(1.0, -1.0); }
        case 2u: { return vec2<f32>(-1.0, 1.0); }
        case 3u: { return vec2<f32>(-1.0, 1.0); }
        case 4u: { return vec2<f32>(1.0, -1.0); }
        default: { return vec2<f32>(1.0, 1.0); }
    }
}

@vertex
fn vs(@builtin(vertex_index) vi: u32, @location(0) p: vec4<f32>) -> VsOut {
    var clip = u.cam_vp * vec4<f32>(p.xyz, 1.0);
    let ndc = clip.xyz / max(clip.w, 1e-4);
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, -ndc.y * 0.5 + 0.5);
    let dims = vec2<i32>(u.viewport.xy);
    let px = clamp(vec2<i32>(uv * u.viewport.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let scene_z = textureLoad(scene_depth, px, 0);
    var contact = 0.0;
    if (clip.w > 0.0 && ndc.z > scene_z) {
        clip.z = (scene_z - 0.002) * clip.w;
        contact = min((ndc.z - scene_z) * 8.0, 1.0);
    }
    let c = corner(vi);
    clip.x += c.x * p.w * u.viewport.z;
    clip.y += c.y * p.w * u.viewport.w;
    var o: VsOut;
    o.clip = clip;
    o.uv = c;
    o.contact = contact;
    return o;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let px = clamp(vec2<i32>(i.clip.xy), vec2<i32>(0), vec2<i32>(u.viewport.xy) - vec2<i32>(1));
    let scene_z = textureLoad(scene_depth, px, 0);
    let gap = scene_z - i.clip.z;
    let soft = saturate(gap * 48.0);
    let disc = saturate(1.0 - length(i.uv));
    let alpha = disc * soft * (1.0 - 0.45 * i.contact);
    return vec4<f32>(0.45, 0.75, 0.95, alpha);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cam_vp: [[f32; 4]; 4],
    viewport: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Particle([f32; 4]);

pub struct ParticleFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    depth_pipe: wgpu::RenderPipeline,
    particle_pipe: wgpu::RenderPipeline,
    depth_bind: wgpu::BindGroup,
    particle_bind: wgpu::BindGroup,
    occluder_verts: wgpu::Buffer,
    occluder_indices: wgpu::Buffer,
    occluder_index_count: u32,
    particles: wgpu::Buffer,
    depth_view: wgpu::TextureView,
    color_view: wgpu::TextureView,
    pub adapter_name: String,
    pub count: u32,
}

impl ParticleFrame {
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
                label: Some("aether-particle-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let particles = particle_buffer();
        assert_eq!(particles.len() as u32, COUNT);
        let particle_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-particles"),
            contents: bytemuck::cast_slice(&particles),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let (occ_v, occ_i) = occluders();
        let occluder_index_count = occ_i.len() as u32;
        let occluder_verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-particle-occluders"),
            contents: bytemuck::cast_slice(&occ_v),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let occluder_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-particle-occluder-idx"),
            contents: bytemuck::cast_slice(&occ_i),
            usage: wgpu::BufferUsages::INDEX,
        });

        let cam = camera_matrix(width as f32 / height as f32);
        let uniforms = Uniforms {
            cam_vp: cam.to_cols_array_2d(),
            viewport: [
                width as f32,
                height as f32,
                2.0 / width as f32,
                2.0 / height as f32,
            ],
        };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-particle-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-particle-scene-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });

        let uniform_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let depth_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-particle-depth-bgl"),
            entries: &[uniform_entry],
        });
        let particle_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-particle-bgl"),
            entries: &[
                uniform_entry,
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let depth_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-particle-depth-bg"),
            layout: &depth_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let particle_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-particle-bg"),
            layout: &particle_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
            ],
        });

        let depth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-particle-depth"),
            source: wgpu::ShaderSource::Wgsl(DEPTH_WGSL.into()),
        });
        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-particle-soft"),
            source: wgpu::ShaderSource::Wgsl(PARTICLE_WGSL.into()),
        });
        let depth_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-particle-depth"),
            bind_group_layouts: &[Some(&depth_bgl)],
            immediate_size: 0,
        });
        let particle_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-particle"),
            bind_group_layouts: &[Some(&particle_bgl)],
            immediate_size: 0,
        });
        let pos_buf = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            }],
        })];
        let depth_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-particle-depth"),
            layout: Some(&depth_layout),
            vertex: wgpu::VertexState {
                module: &depth_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &pos_buf,
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(depth_state()),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let particle_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-particle-soft"),
            layout: Some(&particle_layout),
            vertex: wgpu::VertexState {
                module: &particle_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &[wgpu::VertexAttribute {
                        format: wgpu::VertexFormat::Float32x4,
                        offset: 0,
                        shader_location: 0,
                    }],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &particle_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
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

        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-particle-color"),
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

        Ok(Self {
            device,
            queue,
            depth_pipe,
            particle_pipe,
            depth_bind,
            particle_bind,
            occluder_verts,
            occluder_indices,
            occluder_index_count,
            particles: particle_buf,
            depth_view,
            color_view: color.create_view(&Default::default()),
            adapter_name,
            count: COUNT,
        })
    }

    pub fn draw(&self) {
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-particle-frame"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-particle-depth"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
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
            pass.set_pipeline(&self.depth_pipe);
            pass.set_bind_group(0, &self.depth_bind, &[]);
            pass.set_vertex_buffer(0, self.occluder_verts.slice(..));
            pass.set_index_buffer(self.occluder_indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.occluder_index_count, 0, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-particle-soft"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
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
            pass.set_pipeline(&self.particle_pipe);
            pass.set_bind_group(0, &self.particle_bind, &[]);
            pass.set_vertex_buffer(0, self.particles.slice(..));
            pass.draw(0..6, 0..COUNT);
        }
        self.queue.submit([enc.finish()]);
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

fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth32Float,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

fn camera_matrix(aspect: f32) -> Mat4 {
    #[allow(deprecated)]
    let proj = Mat4::perspective_rh(50.0_f32.to_radians(), aspect, 0.1, 80.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(0.0, 8.0, 16.0), Vec3::new(0.0, 1.0, 0.0), Vec3::Y);
    proj * view
}

fn particle_buffer() -> Vec<Particle> {
    let mut out = Vec::with_capacity(COUNT as usize);
    for z in 0..ROWS {
        for x in 0..COLS {
            let i = z * COLS + x;
            let y = ((i * 17) % 80) as f32 * 0.05 - 0.5;
            out.push(Particle([
                x as f32 * 0.08 - 10.0,
                y,
                z as f32 * 0.08 - 8.0,
                5.0,
            ]));
        }
    }
    out
}

fn occluders() -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut verts = vec![
        [-14.0, 0.0, -12.0],
        [14.0, 0.0, -12.0],
        [14.0, 0.0, 12.0],
        [-14.0, 0.0, 12.0],
    ];
    let mut indices = vec![0, 2, 1, 0, 3, 2];
    push_box(&mut verts, &mut indices, [0.0, 1.0, 0.0], 1.2);
    (verts, indices)
}

fn push_box(verts: &mut Vec<[f32; 3]>, indices: &mut Vec<u32>, c: [f32; 3], h: f32) {
    let b = verts.len() as u32;
    for z in [-h, h] {
        for y in [-h, h] {
            for x in [-h, h] {
                verts.push([c[0] + x, c[1] + y, c[2] + z]);
            }
        }
    }
    let faces = [
        [0, 1, 3, 2],
        [4, 6, 7, 5],
        [0, 4, 5, 1],
        [2, 3, 7, 6],
        [0, 2, 6, 4],
        [1, 5, 7, 3],
    ];
    for face in faces {
        let i = face.map(|k| b + k);
        indices.extend([i[0], i[1], i[2], i[0], i[2], i[3]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fifty_thousand_particles() {
        assert_eq!(particle_buffer().len() as u32, COUNT);
        assert_eq!(COLS * ROWS, COUNT);
    }
}
