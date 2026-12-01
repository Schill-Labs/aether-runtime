//! GPU skinning batch: 64 characters, 30 bones, two influences. Not an animation blueprint.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const CHARS: u32 = 64;
pub const BONES: u32 = 30;
const TEX_W: u32 = 128;
const BONE_STEP: f32 = 0.12;

const WGSL: &str = r#"
struct U {
    cam_vp: mat4x4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var bones: texture_2d<f32>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) lit: f32,
}

fn bone_mat(char_id: u32, joint: u32) -> mat4x4<f32> {
    let x = i32(joint) * 4;
    let y = i32(char_id);
    let c0 = textureLoad(bones, vec2<i32>(x, y), 0);
    let c1 = textureLoad(bones, vec2<i32>(x + 1, y), 0);
    let c2 = textureLoad(bones, vec2<i32>(x + 2, y), 0);
    let c3 = textureLoad(bones, vec2<i32>(x + 3, y), 0);
    return mat4x4<f32>(c0, c1, c2, c3);
}

@vertex
fn vs(
    @builtin(instance_index) char_id: u32,
    @location(0) pos_w0: vec4<f32>,
    @location(1) joints: vec2<u32>,
    @location(2) weight1: f32,
) -> VsOut {
    let m = bone_mat(char_id, joints.x) * pos_w0.w + bone_mat(char_id, joints.y) * weight1;
    let world = m * vec4<f32>(pos_w0.xyz, 1.0);
    var o: VsOut;
    o.clip = u.cam_vp * world;
    o.lit = saturate(0.35 + world.y * 0.15);
    return o;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(vec3<f32>(0.35, 0.55, 0.75) * i.lit, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    cam_vp: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Vert {
    pos_w0: [f32; 4],
    joints: [u32; 2],
    weight1: f32,
    pad: f32,
}

pub struct SkinFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    bind: wgpu::BindGroup,
    verts: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    bones: wgpu::Texture,
    texels: Vec<[f32; 4]>,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    time: f32,
    pub adapter_name: String,
    pub chars: u32,
    pub bones_per_char: u32,
}

impl SkinFrame {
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
                label: Some("aether-skin-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let (positions, indices) = mesh();
        let index_count = indices.len() as u32;
        let verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-verts"),
            contents: bytemuck::cast_slice(&positions),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let cam = camera_matrix(width as f32 / height as f32);
        let uniforms = Uniforms {
            cam_vp: cam.to_cols_array_2d(),
        };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-skin-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let bones = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-skin-bones"),
            size: wgpu::Extent3d {
                width: TEX_W,
                height: CHARS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bone_view = bones.create_view(&Default::default());
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-skin-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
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
            label: Some("aether-skin-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&bone_view),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-skin"),
            source: wgpu::ShaderSource::Wgsl(WGSL.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-skin"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-skin"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vert>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x4,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Uint32x2,
                            offset: 16,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32,
                            offset: 24,
                            shader_location: 2,
                        },
                    ],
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
            label: Some("aether-skin-color"),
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
            label: Some("aether-skin-depth"),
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
            verts,
            indices,
            index_count,
            bones,
            texels: vec![[0.0; 4]; (TEX_W * CHARS) as usize],
            color: color.create_view(&Default::default()),
            depth: depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            time: 0.0,
            adapter_name,
            chars: CHARS,
            bones_per_char: BONES,
        })
    }

    fn write_pose(&mut self) {
        for char_id in 0..CHARS {
            let cx = (char_id % 8) as f32 * 1.5 - 5.25;
            let cz = (char_id / 8) as f32 * 1.5 - 5.25;
            let place = Mat4::from_translation(Vec3::new(cx, 0.0, cz));
            for bone in 0..BONES {
                let bend = (self.time + char_id as f32 * 0.17).sin() * 0.35 * (bone as f32 / (BONES - 1) as f32);
                let bind = Mat4::from_translation(Vec3::new(0.0, bone as f32 * BONE_STEP, 0.0));
                let anim = place * Mat4::from_rotation_z(bend) * bind;
                let skin = anim * bind.inverse();
                let cols = skin.to_cols_array_2d();
                let row = (char_id * TEX_W + bone * 4) as usize;
                self.texels[row..row + 4].copy_from_slice(&cols);
            }
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.bones,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&self.texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TEX_W * 16),
                rows_per_image: Some(CHARS),
            },
            wgpu::Extent3d {
                width: TEX_W,
                height: CHARS,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn draw(&mut self) {
        self.time += 0.016;
        self.write_pose();
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-skin-frame"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-skin"),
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..CHARS);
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
    let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 80.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(0.0, 4.5, 14.0), Vec3::new(0.0, 1.6, 0.0), Vec3::Y);
    proj * view
}

fn mesh() -> (Vec<Vert>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for bone in 0..BONES {
        let y = bone as f32 * BONE_STEP;
        let (j0, j1, w0, w1) = if bone + 1 < BONES {
            (bone, bone + 1, 0.65, 0.35)
        } else {
            (bone, bone, 1.0, 0.0)
        };
        push_box(&mut verts, &mut indices, y, j0, j1, w0, w1);
    }
    (verts, indices)
}

fn push_box(verts: &mut Vec<Vert>, indices: &mut Vec<u32>, y: f32, j0: u32, j1: u32, w0: f32, w1: f32) {
    let b = verts.len() as u32;
    let h = 0.05;
    for z in [-h, h] {
        for yy in [y - h, y + h] {
            for x in [-h, h] {
                verts.push(Vert {
                    pos_w0: [x, yy, z, w0],
                    joints: [j0, j1],
                    weight1: w1,
                    pad: 0.0,
                });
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
    fn batch_is_64_by_30() {
        let (verts, idx) = mesh();
        assert_eq!(CHARS, 64);
        assert_eq!(BONES, 30);
        assert_eq!(verts.len(), (BONES * 8) as usize);
        assert_eq!(idx.len(), (BONES * 36) as usize);
        assert!(verts.iter().any(|v| v.weight1 > 0.0 && v.joints[0] != v.joints[1]));
    }
}
