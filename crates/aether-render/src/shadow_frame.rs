//! 9-tap PCF depth shadow. Not VSM, PCSS, or ray-traced shadows.
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::RenderError;

pub const MAP: u32 = 2048;
pub const TAPS: u32 = 9;
const BOXES: u32 = 64;

const SHADOW_WGSL: &str = r#"
struct U {
    light_vp: mat4x4<f32>,
    cam_vp: mat4x4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;

@vertex
fn vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> {
    return u.light_vp * vec4<f32>(p, 1.0);
}
"#;

const COLOR_WGSL: &str = r#"
struct U {
    light_vp: mat4x4<f32>,
    cam_vp: mat4x4<f32>,
}
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var shadow_tex: texture_depth_2d;
@group(0) @binding(2) var shadow_samp: sampler_comparison;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
}

@vertex
fn vs(@location(0) p: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.world = p;
    o.clip = u.cam_vp * vec4<f32>(p, 1.0);
    return o;
}

fn pcf(uv: vec2<f32>, z: f32) -> f32 {
    let texel = 1.0 / 2048.0;
    var acc = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let o = vec2<f32>(f32(x), f32(y)) * texel;
            acc += textureSampleCompare(shadow_tex, shadow_samp, uv + o, z);
        }
    }
    return acc / 9.0;
}

@fragment
fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let lc = u.light_vp * vec4<f32>(i.world, 1.0);
    let ndc = lc.xyz / lc.w;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5, 0.5);
    let lit = pcf(uv, ndc.z - 0.0015);
    return vec4<f32>(vec3<f32>(0.18, 0.22, 0.28) * (0.25 + lit), 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Uniforms {
    light_vp: [[f32; 4]; 4],
    cam_vp: [[f32; 4]; 4],
}

pub struct ShadowFrame {
    device: wgpu::Device,
    queue: wgpu::Queue,
    shadow_pipe: wgpu::RenderPipeline,
    color_pipe: wgpu::RenderPipeline,
    shadow_bind: wgpu::BindGroup,
    color_bind: wgpu::BindGroup,
    verts: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    shadow_view: wgpu::TextureView,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    pub adapter_name: String,
    pub map: u32,
    pub taps: u32,
}

impl ShadowFrame {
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
                label: Some("aether-shadow-frame"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::default(),
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))?;

        let (positions, indices) = scene_mesh();
        let index_count = indices.len() as u32;
        assert_eq!(index_count, BOXES * 36 + 6);
        let verts = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-shadow-verts"),
            contents: bytemuck::cast_slice(&positions),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-shadow-indices"),
            contents: bytemuck::cast_slice(&indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        let light_vp = light_matrix();
        let cam_vp = camera_matrix(width as f32 / height as f32);
        let uniforms = Uniforms {
            light_vp: light_vp.to_cols_array_2d(),
            cam_vp: cam_vp.to_cols_array_2d(),
        };
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-shadow-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let shadow_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-shadow-map"),
            size: wgpu::Extent3d {
                width: MAP,
                height: MAP,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor {
            aspect: wgpu::TextureAspect::DepthOnly,
            ..Default::default()
        });
        let samp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-shadow-pcf"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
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
        let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-shadow-depth-bgl"),
            entries: &[uniform_entry],
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-shadow-bgl"),
            entries: &[
                uniform_entry,
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
            ],
        });
        let shadow_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-shadow-depth-bg"),
            layout: &shadow_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
        });
        let color_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-shadow-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&samp),
                },
            ],
        });

        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-shadow-depth"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL.into()),
        });
        let color_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-shadow-pcf"),
            source: wgpu::ShaderSource::Wgsl(COLOR_WGSL.into()),
        });
        let shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-shadow-depth"),
            bind_group_layouts: &[Some(&shadow_bgl)],
            immediate_size: 0,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-shadow"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 12,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            }],
        })];
        let shadow_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-shadow-depth"),
            layout: Some(&shadow_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &buffers,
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
        let color_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-shadow-pcf"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &color_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &color_shader,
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
            depth_stencil: Some(depth_state()),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-shadow-color"),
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
            label: Some("aether-shadow-cam-depth"),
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
            shadow_pipe,
            color_pipe,
            shadow_bind,
            color_bind,
            verts,
            indices,
            index_count,
            shadow_view,
            color_view: color.create_view(&Default::default()),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor {
                aspect: wgpu::TextureAspect::DepthOnly,
                ..Default::default()
            }),
            adapter_name,
            map: MAP,
            taps: TAPS,
        })
    }

    pub fn draw(&self) {
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-shadow-frame"),
            });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-shadow-map"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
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
            pass.set_pipeline(&self.shadow_pipe);
            pass.set_bind_group(0, &self.shadow_bind, &[]);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-shadow-pcf"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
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
            pass.set_pipeline(&self.color_pipe);
            pass.set_bind_group(0, &self.color_bind, &[]);
            pass.set_vertex_buffer(0, self.verts.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.index_count, 0, 0..1);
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

fn light_matrix() -> Mat4 {
    let proj = ortho_wgpu(-14.0, 14.0, -14.0, 14.0, 0.1, 48.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(10.0, 16.0, 8.0), Vec3::ZERO, Vec3::Y);
    proj * view
}

fn camera_matrix(aspect: f32) -> Mat4 {
    #[allow(deprecated)]
    let proj = Mat4::perspective_rh(45.0_f32.to_radians(), aspect, 0.1, 80.0);
    #[allow(deprecated)]
    let view = Mat4::look_at_rh(Vec3::new(8.0, 10.0, 12.0), Vec3::new(0.0, 0.4, 0.0), Vec3::Y);
    proj * view
}

/// wgpu clip z is 0..1. Eye looks down -Z.
fn ortho_wgpu(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let rml = right - left;
    let tmb = top - bottom;
    let fmn = far - near;
    Mat4::from_cols(
        Vec4::new(2.0 / rml, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 / tmb, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -1.0 / fmn, 0.0),
        Vec4::new(
            -(right + left) / rml,
            -(top + bottom) / tmb,
            -near / fmn,
            1.0,
        ),
    )
}

fn scene_mesh() -> (Vec<[f32; 3]>, Vec<u32>) {
    let mut verts = Vec::new();
    let mut indices = Vec::new();
    for z in 0..8 {
        for x in 0..8 {
            push_box(
                &mut verts,
                &mut indices,
                [x as f32 * 1.6 - 5.6, 0.35, z as f32 * 1.6 - 5.6],
                0.28,
            );
        }
    }
    let b = verts.len() as u32;
    verts.extend([
        [-12.0, 0.0, -12.0],
        [12.0, 0.0, -12.0],
        [12.0, 0.0, 12.0],
        [-12.0, 0.0, 12.0],
    ]);
    indices.extend([b, b + 2, b + 1, b, b + 3, b + 2]);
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
    fn scene_is_64_boxes_and_ground() {
        let (_, idx) = scene_mesh();
        assert_eq!(idx.len() as u32, BOXES * 36 + 6);
        assert_eq!(TAPS, 9);
        assert_eq!(MAP, 2048);
    }
}
