use crate::pso::PsoDeviceExt;
use crate::{
    bindless::BindlessDrawItem,
    pbr::{vertex_layout, InstanceGpu},
    RenderError,
};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::Mat4;
use std::ops::Range;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct PickInstanceGpu {
    pub model: [[f32; 4]; 4],
    pub entity_id_pad: [u32; 4],
}

pub(crate) enum PickDrawGeometry<'a> {
    Indexed {
        vertex_buf: &'a wgpu::Buffer,
        index_buf: &'a wgpu::Buffer,
        draws: &'a [PickIndexedDraw],
    },
    NonIndexed {
        vertex_buf: &'a wgpu::Buffer,
        vertex_count: u32,
        instance_count: u32,
    },
}

pub(crate) struct PickIndexedDraw {
    pub indices: Range<u32>,
    pub base_vertex: i32,
    pub instance_slot: u32,
    pub double_sided: bool,
    pub alpha_cutoff: f32,
    pub base_color_view: Option<wgpu::TextureView>,
}

pub(crate) struct PickingGpu {
    id_tex: wgpu::Texture,
    id_view: wgpu::TextureView,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    readback_buf: wgpu::Buffer,
    camera_buf: wgpu::Buffer,
    instances_buf: wgpu::Buffer,
    instance_capacity: u32,
    bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    mat_bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    default_mat_bg: wgpu::BindGroup,
    pipeline_cull_back: wgpu::RenderPipeline,
    pipeline_double_sided: wgpu::RenderPipeline,
    render_width: u32,
    render_height: u32,
    scratch_instances: Vec<PickInstanceGpu>,
}

impl PickingGpu {
    pub fn new(
        device: &wgpu::Device,
        white_view: &wgpu::TextureView,
        render_width: u32,
        render_height: u32,
    ) -> Self {
        let render_width = render_width.max(1);
        let render_height = render_height.max(1);
        let (id_tex, id_view, depth_tex, depth_view) =
            Self::create_targets(device, render_width, render_height);

        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-picking-readback"),
            size: u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-picking-camera"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_capacity = 256u32;
        let instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-picking-instances"),
            size: u64::from(instance_capacity) * std::mem::size_of::<PickInstanceGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-picking-bgl"),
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
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = Self::create_bind_group(device, &bgl, &camera_buf, &instances_buf);

        let mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-picking-mat-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-picking-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let default_mat_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-picking-default-mat-bg"),
            layout: &mat_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(white_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-picking-pl"),
            bind_group_layouts: &[Some(&bgl), Some(&mat_bgl)],
            immediate_size: 0,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-picking-shader"),
            source: wgpu::ShaderSource::Wgsl(PICKING_WGSL.into()),
        });

        let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>| {
            device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rg32Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode,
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
            })
        };

        let pipeline_cull_back = make_pipe("aether-picking-pipe", Some(wgpu::Face::Back));
        let pipeline_double_sided = make_pipe("aether-picking-pipe-ds", None);

        Self {
            id_tex,
            id_view,
            depth_tex,
            depth_view,
            readback_buf,
            camera_buf,
            instances_buf,
            instance_capacity,
            bgl,
            bind_group,
            mat_bgl,
            sampler,
            default_mat_bg,
            pipeline_cull_back,
            pipeline_double_sided,
            render_width,
            render_height,
            scratch_instances: Vec::new(),
        }
    }

    fn create_targets(
        device: &wgpu::Device,
        render_width: u32,
        render_height: u32,
    ) -> (
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
    ) {
        let size = wgpu::Extent3d {
            width: render_width,
            height: render_height,
            depth_or_array_layers: 1,
        };
        let id_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-picking-id"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rg32Uint,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let id_view = id_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-picking-depth"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        (id_tex, id_view, depth_tex, depth_view)
    }

    fn create_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        camera_buf: &wgpu::Buffer,
        instances_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-picking-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instances_buf.as_entire_binding(),
                },
            ],
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, render_width: u32, render_height: u32) {
        let render_width = render_width.max(1);
        let render_height = render_height.max(1);
        if self.render_width == render_width && self.render_height == render_height {
            return;
        }
        let (id_tex, id_view, depth_tex, depth_view) =
            Self::create_targets(device, render_width, render_height);
        self.id_tex = id_tex;
        self.id_view = id_view;
        self.depth_tex = depth_tex;
        self.depth_view = depth_view;
        self.render_width = render_width;
        self.render_height = render_height;
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        let px = u64::from(self.render_width) * u64::from(self.render_height);
        // Rg32Uint (8B) + Depth32Float (4B) + buffers
        px * 12
            + u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            + u64::from(self.instance_capacity) * std::mem::size_of::<PickInstanceGpu>() as u64
    }

    pub fn prepare_bindless(
        &mut self,
        draws: &[BindlessDrawItem],
        mut resolve_view: impl FnMut(u32) -> Option<wgpu::TextureView>,
    ) -> Vec<PickIndexedDraw> {
        self.scratch_instances.clear();
        let mut out = Vec::with_capacity(draws.len());
        for d in draws {
            if !d.visible || d.indices.is_empty() {
                continue;
            }
            let slot = self.scratch_instances.len() as u32;
            let cutoff = if d.alpha_cutoff > 0.0 {
                d.alpha_cutoff
            } else {
                0.0
            };
            self.scratch_instances.push(PickInstanceGpu {
                model: d.transform,
                entity_id_pad: [
                    d.entity_id as u32,
                    (d.entity_id >> 32) as u32,
                    cutoff.to_bits(),
                    0,
                ],
            });
            let base_color_view = if cutoff > 0.0 {
                resolve_view(d.base_color_slot)
            } else {
                None
            };
            out.push(PickIndexedDraw {
                indices: d.indices.clone(),
                base_vertex: d.base_vertex,
                instance_slot: slot,
                double_sided: d.double_sided,
                alpha_cutoff: cutoff,
                base_color_view,
            });
        }
        out
    }

    pub fn prepare_instances(&mut self, instances: Vec<PickInstanceGpu>) {
        self.scratch_instances = instances;
    }

    pub fn prepare_legacy(&mut self, instances: &[InstanceGpu], object_ids: &[u64]) {
        self.prepare_legacy_with_cutoffs(instances, object_ids, &[]);
    }

    pub fn prepare_legacy_with_cutoffs(
        &mut self,
        instances: &[InstanceGpu],
        object_ids: &[u64],
        alpha_cutoffs: &[f32],
    ) {
        self.scratch_instances.clear();
        for (i, inst) in instances.iter().enumerate() {
            let id = object_ids.get(i).copied().unwrap_or((i + 1) as u64);
            let cutoff = alpha_cutoffs.get(i).copied().unwrap_or(0.0).max(0.0);
            self.scratch_instances.push(PickInstanceGpu {
                model: inst.model,
                entity_id_pad: [id as u32, (id >> 32) as u32, cutoff.to_bits(), 0],
            });
        }
    }

    pub fn render_pass(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        view_proj: Mat4,
        geom: PickDrawGeometry<'_>,
    ) {
        let vp = view_proj.to_cols_array_2d();
        queue.write_buffer(&self.camera_buf, 0, bytes_of(&vp));

        if self.scratch_instances.len() > self.instance_capacity as usize {
            let new_cap = (self.scratch_instances.len() as u32)
                .next_power_of_two()
                .max(256);
            self.instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-picking-instances"),
                size: u64::from(new_cap) * std::mem::size_of::<PickInstanceGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
            self.bind_group =
                Self::create_bind_group(device, &self.bgl, &self.camera_buf, &self.instances_buf);
        }
        if !self.scratch_instances.is_empty() {
            queue.write_buffer(
                &self.instances_buf,
                0,
                cast_slice(&self.scratch_instances),
            );
        }

        let mut custom_mat_bgs: Vec<wgpu::BindGroup> = Vec::new();
        let mut draw_bg_indices: Vec<Option<usize>> = Vec::new();
        if let PickDrawGeometry::Indexed { draws, .. } = &geom {
            draw_bg_indices.reserve(draws.len());
            for d in *draws {
                if d.alpha_cutoff > 0.0 {
                    if let Some(view) = &d.base_color_view {
                        let idx = custom_mat_bgs.len();
                        custom_mat_bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some("aether-picking-cutout-mat-bg"),
                            layout: &self.mat_bgl,
                            entries: &[
                                wgpu::BindGroupEntry {
                                    binding: 0,
                                    resource: wgpu::BindingResource::TextureView(view),
                                },
                                wgpu::BindGroupEntry {
                                    binding: 1,
                                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                                },
                            ],
                        }));
                        draw_bg_indices.push(Some(idx));
                        continue;
                    }
                }
                draw_bg_indices.push(None);
            }
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-object-id-pick"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.id_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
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

        if self.scratch_instances.is_empty() {
            return;
        }
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_bind_group(1, &self.default_mat_bg, &[]);
        match geom {
            PickDrawGeometry::Indexed {
                vertex_buf,
                index_buf,
                draws,
            } => {
                if draws.is_empty() {
                    return;
                }
                pass.set_vertex_buffer(0, vertex_buf.slice(..));
                pass.set_index_buffer(index_buf.slice(..), wgpu::IndexFormat::Uint32);
                let mut current_ds: Option<bool> = None;
                let mut current_bg: Option<usize> = None;
                for (di, d) in draws.iter().enumerate() {
                    if d.indices.is_empty() {
                        continue;
                    }
                    if current_ds != Some(d.double_sided) {
                        pass.set_pipeline(if d.double_sided {
                            &self.pipeline_double_sided
                        } else {
                            &self.pipeline_cull_back
                        });
                        current_ds = Some(d.double_sided);
                    }
                    let want_bg = draw_bg_indices.get(di).copied().flatten();
                    if current_bg != want_bg {
                        match want_bg {
                            Some(idx) => pass.set_bind_group(1, &custom_mat_bgs[idx], &[]),
                            None => pass.set_bind_group(1, &self.default_mat_bg, &[]),
                        }
                        current_bg = want_bg;
                    }
                    pass.draw_indexed(
                        d.indices.clone(),
                        d.base_vertex,
                        d.instance_slot..d.instance_slot + 1,
                    );
                }
            }
            PickDrawGeometry::NonIndexed {
                vertex_buf,
                vertex_count,
                instance_count,
            } => {
                if instance_count == 0 || vertex_count == 0 {
                    return;
                }
                pass.set_pipeline(&self.pipeline_cull_back);
                pass.set_vertex_buffer(0, vertex_buf.slice(..));
                pass.draw(0..vertex_count, 0..instance_count);
            }
        }
    }

    pub fn read_pixel(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut encoder: wgpu::CommandEncoder,
        px: u32,
        py: u32,
    ) -> Result<Option<u64>, RenderError> {
        let px = px.min(self.render_width - 1);
        let py = py.min(self.render_height - 1);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.id_tex,
                mip_level: 0,
                origin: wgpu::Origin3d { x: px, y: py, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = self.readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let lo = u32::from_le_bytes([mapped[0], mapped[1], mapped[2], mapped[3]]);
        let hi = u32::from_le_bytes([mapped[4], mapped[5], mapped[6], mapped[7]]);
        drop(mapped);
        self.readback_buf.unmap();

        let id = (u64::from(hi) << 32) | u64::from(lo);
        Ok(if id == 0 { None } else { Some(id) })
    }
}

const PICKING_WGSL: &str = r#"
struct PickCamera {
    view_proj: mat4x4<f32>,
};

struct PickInstance {
    model: mat4x4<f32>,
    entity_id_pad: vec4<u32>,
};

@group(0) @binding(0) var<uniform> cam: PickCamera;
@group(0) @binding(1) var<storage, read> instances: array<PickInstance>;
@group(1) @binding(0) var base_color_map: texture_2d<f32>;
@group(1) @binding(1) var base_sampler: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) entity_id: vec2<u32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) alpha_cutoff: f32,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance_idx: u32) -> VsOut {
    let inst = instances[instance_idx];
    var out: VsOut;
    out.clip = cam.view_proj * (inst.model * vec4<f32>(in.position, 1.0));
    out.entity_id = inst.entity_id_pad.xy;
    out.uv = in.uv;
    out.alpha_cutoff = bitcast<f32>(inst.entity_id_pad.z);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec2<u32> {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    if in.alpha_cutoff > 0.0 {
        let a = textureSampleGrad(base_color_map, base_sampler, in.uv, uv_dx, uv_dy).a;
        if a < in.alpha_cutoff {
            discard;
        }
    }
    return in.entity_id;
}
"#;
