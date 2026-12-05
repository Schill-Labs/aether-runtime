//! Order-Independent Transparency (McGuire-Bavoil Weighted Blended OIT)
//! & Snell Chromatic Glass Refraction pass.
//!
//! Renders arbitrary overlapping translucent & refractive glass surfaces in a single
//! geometry pass without CPU triangle sorting, then composites cleanly onto the HDR
//! or sRGB scene target before TAA / Post. Zero GPU cost when no transparent draws are active.

use crate::pso::PsoDeviceExt;
use crate::temporal::HDR_FORMAT;
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::Mat4;
use wgpu::util::DeviceExt;

const OIT_WGSL: &str = include_str!("oit.wgsl");

/// Vertex for OIT translucent & refractive glass meshes.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct OitVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// A single translucent or refractive glass draw submission.
#[derive(Clone, Debug)]
pub struct OitGlassDraw {
    pub vertices: Vec<OitVertex>,
    pub indices: Vec<u32>,
    /// Linear RGB tint + alpha opacity in `(0.0, 1.0)`.
    pub color: [f32; 4],
    /// Index of refraction (`1.0` = pure WBOIT transparency, `1.5` = crown glass, `1.333` = water, `2.42` = diamond).
    pub ior: f32,
    /// Surface roughness in `[0.02, 1.0]`.
    pub roughness: f32,
    /// Chromatic dispersion spread (e.g. `0.04` for prism/crystal glass).
    pub dispersion: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OitFrameUniformsGpu {
    view_proj: [[f32; 4]; 4],
    camera_pos_aspect: [f32; 4],
    light_dir_intensity: [f32; 4],
    viewport_inv: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct OitDrawUniformsGpu {
    color: [f32; 4],
    glass_params: [f32; 4],
}

struct UploadedOitDraw {
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    index_count: u32,
    _uniform_buf: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

/// GPU Weighted Blended OIT + Snell Chromatic Glass Refraction pass.
pub struct OitGlassPass {
    accum_pipeline: wgpu::RenderPipeline,
    comp_hdr_pipeline: wgpu::RenderPipeline,
    comp_srgb_pipeline: wgpu::RenderPipeline,
    frame_bgl: wgpu::BindGroupLayout,
    draw_bgl: wgpu::BindGroupLayout,
    comp_bgl: wgpu::BindGroupLayout,
    frame_uniform_buf: wgpu::Buffer,
    sampler: wgpu::Sampler,
    _accum_tex: wgpu::Texture,
    accum_view: wgpu::TextureView,
    _reveal_tex: wgpu::Texture,
    reveal_view: wgpu::TextureView,
    comp_bg: wgpu::BindGroup,
    draws: Vec<UploadedOitDraw>,
    width: u32,
    height: u32,
}

impl OitGlassPass {
    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-oit-wgsl"),
            source: wgpu::ShaderSource::Wgsl(OIT_WGSL.into()),
        });

        let frame_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-oit-frame-u"),
            size: std::mem::size_of::<OitFrameUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-oit-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-oit-frame-bgl"),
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-oit-draw-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let accum_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-oit-accum-pl"),
            bind_group_layouts: &[Some(&frame_bgl), Some(&draw_bgl)],
            immediate_size: 0,
        });

        let vtx_attrs = [
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
        ];

        // McGuire-Bavoil accum: ONE + ONE; reveal: ZERO + ONE_MINUS_SRC_COLOR (dst = dst * (1 - src))
        let accum_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let reveal_blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };

        let accum_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-oit-accum-pipe"),
            layout: Some(&accum_pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_oit"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OitVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &vtx_attrs,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_oit_accum"),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: HDR_FORMAT,
                        blend: Some(accum_blend),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R8Unorm,
                        blend: Some(reveal_blend),
                        write_mask: wgpu::ColorWrites::RED,
                    }),
                ],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let comp_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-oit-comp-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
        let comp_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-oit-comp-pl"),
            bind_group_layouts: &[Some(&comp_bgl)],
            immediate_size: 0,
        });
        let make_comp = |label: &str, format: wgpu::TextureFormat| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&comp_pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_oit_composite"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_oit_composite"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::COLOR,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let comp_hdr_pipeline = make_comp("aether-oit-comp-hdr", HDR_FORMAT);
        let comp_srgb_pipeline =
            make_comp("aether-oit-comp-srgb", wgpu::TextureFormat::Rgba8UnormSrgb);

        let (accum_tex, accum_view, reveal_tex, reveal_view, comp_bg) =
            Self::create_targets(device, &comp_bgl, w, h);

        Self {
            accum_pipeline,
            comp_hdr_pipeline,
            comp_srgb_pipeline,
            frame_bgl,
            draw_bgl,
            comp_bgl,
            frame_uniform_buf,
            sampler,
            _accum_tex: accum_tex,
            accum_view,
            _reveal_tex: reveal_tex,
            reveal_view,
            comp_bg,
            draws: Vec::new(),
            width: w,
            height: h,
        }
    }

    fn create_targets(
        device: &wgpu::Device,
        comp_bgl: &wgpu::BindGroupLayout,
        w: u32,
        h: u32,
    ) -> (
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::BindGroup,
    ) {
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let accum_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-oit-accum"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let accum_view = accum_tex.create_view(&Default::default());

        let reveal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-oit-reveal"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let reveal_view = reveal_tex.create_view(&Default::default());

        let comp_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-oit-comp-bg"),
            layout: comp_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&accum_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&reveal_view),
                },
            ],
        });
        (accum_tex, accum_view, reveal_tex, reveal_view, comp_bg)
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if w == self.width && h == self.height {
            return;
        }
        let (accum_tex, accum_view, reveal_tex, reveal_view, comp_bg) =
            Self::create_targets(device, &self.comp_bgl, w, h);
        self._accum_tex = accum_tex;
        self.accum_view = accum_view;
        self._reveal_tex = reveal_tex;
        self.reveal_view = reveal_view;
        self.comp_bg = comp_bg;
        self.width = w;
        self.height = h;
    }

    pub fn upload_draws(&mut self, device: &wgpu::Device, draws: &[OitGlassDraw]) {
        self.draws.clear();
        for d in draws {
            if d.vertices.is_empty() || d.indices.is_empty() {
                continue;
            }
            let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-oit-vb"),
                contents: cast_slice(&d.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
            let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-oit-ib"),
                contents: cast_slice(&d.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            let u = OitDrawUniformsGpu {
                color: d.color,
                glass_params: [d.ior, d.roughness, d.dispersion, 0.0],
            };
            let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-oit-draw-u"),
                contents: bytes_of(&u),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-oit-draw-bg"),
                layout: &self.draw_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                }],
            });
            self.draws.push(UploadedOitDraw {
                vb,
                ib,
                index_count: d.indices.len() as u32,
                _uniform_buf: uniform_buf,
                bind_group,
            });
        }
    }

    pub fn clear(&mut self) {
        self.draws.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_and_composite(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view_proj: Mat4,
        camera_pos: [f32; 3],
        light_dir: [f32; 3],
        light_intensity: f32,
        depth_view: &wgpu::TextureView,
        opaque_source_view: &wgpu::TextureView,
        hdr_target: Option<&wgpu::TextureView>,
        srgb_target: Option<&wgpu::TextureView>,
    ) {
        if self.draws.is_empty() {
            return;
        }
        let w = self.width as f32;
        let h = self.height as f32;
        let frame_u = OitFrameUniformsGpu {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos_aspect: [camera_pos[0], camera_pos[1], camera_pos[2], w / h.max(1.0)],
            light_dir_intensity: [light_dir[0], light_dir[1], light_dir[2], light_intensity],
            viewport_inv: [1.0 / w.max(1.0), 1.0 / h.max(1.0), w, h],
        };
        queue.write_buffer(&self.frame_uniform_buf, 0, bytes_of(&frame_u));

        let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-oit-frame-bg"),
            layout: &self.frame_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.frame_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(opaque_source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        // Pass 1: Accumulate weighted translucent & refractive glass layers.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-oit-accum-pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.accum_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &self.reveal_view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 1.0,
                                g: 0.0,
                                b: 0.0,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.accum_pipeline);
            pass.set_bind_group(0, &frame_bg, &[]);
            for draw in &self.draws {
                pass.set_bind_group(1, &draw.bind_group, &[]);
                pass.set_vertex_buffer(0, draw.vb.slice(..));
                pass.set_index_buffer(draw.ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..draw.index_count, 0, 0..1);
            }
        }

        // Pass 2: Composite onto HDR and/or sRGB target before TAA/Post.
        if let Some(hdr) = hdr_target {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-oit-comp-hdr"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: hdr,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.comp_hdr_pipeline);
            pass.set_bind_group(0, &self.comp_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        if let Some(srgb) = srgb_target {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-oit-comp-srgb"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: srgb,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.comp_srgb_pipeline);
            pass.set_bind_group(0, &self.comp_bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
