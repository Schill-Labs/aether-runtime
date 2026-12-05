//! GPU side of the raster shadow maps: depth-only cascade and atlas-tile passes, the shadow
//! uniform block and the receiver bind group (group 3 of the PBR pipeline when ray queries are off).
//!
//! Re-render policy: a cascade or atlas tile is re-rendered only when its light matrix or the set
//! of casters it can see changed (signature compare), so a static scene costs zero shadow passes.
//! Casters are culled per cascade and per tile on the CPU and, for the unit-mesh path, compacted
//! into one shared instance buffer.

use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};

use crate::pbr::{instance_layout, vertex_layout, InstanceGpu, MeshInstance, PointLight};
use crate::pso::PsoDeviceExt;
use crate::shadow_maps::{
    compute_cascades, signature_of, AtlasTile, Cascade, ShadowAtlas, ShadowFilter, ShadowSettings, ShadowStats,
    MAX_CASCADES,
};
use crate::bindless::BindlessDrawItem;
use crate::{extract_frustum_planes, IndexedGeometry};

pub(crate) const SHADOW_CASTER_WGSL: &str = include_str!("shadow_maps.wgsl");
pub(crate) const SHADOW_SAMPLING_WGSL: &str = include_str!("shadow_sampling.wgsl");

const MAX_LOCAL_SLOTS: usize = 64;
const MAX_LIGHTS: usize = 128;
const PASS_STRIDE: u64 = 256;
const CONTACT_SLOT: usize = MAX_CASCADES + MAX_LOCAL_SLOTS;
const PASS_SLOTS: usize = CONTACT_SLOT + 1;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ShadowUniformsGpu {
    cascade_vp: [[[f32; 4]; 4]; MAX_CASCADES],
    cascade_info: [[f32; 4]; MAX_CASCADES],
    cam_fwd: [f32; 4],
    params: [f32; 4],
    bias: [f32; 4],
    contact: [f32; 4],
    atlas: [f32; 4],
    local_vp: [[[f32; 4]; 4]; MAX_LOCAL_SLOTS],
    local_rect: [[f32; 4]; MAX_LOCAL_SLOTS],
    local_map: [[u32; 4]; MAX_LIGHTS],
}

/// Everything the shadow system needs from the frame.
pub(crate) struct ShadowFrameInput<'a> {
    pub eye: Vec3,
    pub view: Mat4,
    pub fov_y: f32,
    pub aspect: f32,
    pub znear: f32,
    pub zfar: f32,
    pub sun_dir: Vec3,
    pub sun_on: bool,
    pub lights: &'a [PointLight],
    pub instances: &'a [MeshInstance],
    /// Camera view-projection used by the main pass (for the contact-shadow depth copy).
    pub view_proj: Mat4,
    pub render_size: (u32, u32),
    /// False when the frame draws casters this module cannot (snapshot, micromesh, open world).
    pub casters_supported: bool,
    pub vertex_buf: &'a wgpu::Buffer,
    pub vertex_count: u32,
    pub instance_buf: &'a wgpu::Buffer,
    pub indexed: Option<&'a IndexedGeometry>,
    pub indexed_skip: &'a dyn Fn(usize) -> bool,
    /// Scene-snapshot (editor) geometry; takes precedence over `instances` / `indexed`.
    pub snapshot: Option<SnapshotCasters<'a>>,
}

/// Snapshot geometry drawn through the bindless scene.
pub(crate) struct SnapshotCasters<'a> {
    pub vertex_buf: &'a wgpu::Buffer,
    pub index_buf: &'a wgpu::Buffer,
    pub draws: &'a [BindlessDrawItem],
}

/// One shadow caster: a bounding sphere plus a change hash of everything that moves it.
struct Caster {
    idx: usize,
    center: [f32; 3],
    radius: f32,
    hash: u64,
}

enum Target {
    Cascade(usize),
    Tile(AtlasTile),
    Contact,
}

struct Plan {
    target: Target,
    slot: usize,
    first: u32,
    count: u32,
    draws: Vec<u32>,
}

pub(crate) struct ShadowGpu {
    pub layout: wgpu::BindGroupLayout,
    pub bind_group: wgpu::BindGroup,
    settings: ShadowSettings,
    uniform_buf: wgpu::Buffer,
    pass_buf: wgpu::Buffer,
    pass_group: wgpu::BindGroup,
    caster_pipeline: wgpu::RenderPipeline,
    clear_pipeline: wgpu::RenderPipeline,
    sampler: wgpu::Sampler,
    _cascade_tex: wgpu::Texture,
    cascade_array_view: wgpu::TextureView,
    cascade_layers: Vec<wgpu::TextureView>,
    _atlas_tex: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    atlas: ShadowAtlas,
    _contact_tex: wgpu::Texture,
    contact_view: wgpu::TextureView,
    contact_size: (u32, u32),
    inst_buf: wgpu::Buffer,
    inst_capacity: u64,
    cascade_sig: [Option<u64>; MAX_CASCADES],
    contact_sig: Option<u64>,
    stats: ShadowStats,
}

struct Maps {
    cascade_tex: wgpu::Texture,
    cascade_array_view: wgpu::TextureView,
    cascade_layers: Vec<wgpu::TextureView>,
    atlas_tex: wgpu::Texture,
    atlas_view: wgpu::TextureView,
    atlas: ShadowAtlas,
}

fn depth_texture(device: &wgpu::Device, label: &str, w: u32, h: u32, layers: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: layers.max(1),
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
}

fn instances_signature(instances: &[MeshInstance], extra: u64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    fnv(&mut h, &extra.to_le_bytes());
    for i in instances {
        for v in [i.position[0], i.position[1], i.position[2], i.scale, i.yaw] {
            fnv(&mut h, &v.to_bits().to_le_bytes());
        }
    }
    h
}

fn sphere_visible(planes: &[[f32; 4]; 6], skip_near: bool, c: [f32; 3], r: f32) -> bool {
    for (i, p) in planes.iter().enumerate() {
        if skip_near && i == 4 {
            continue;
        }
        if p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3] < -r {
            return false;
        }
    }
    true
}

fn draw_world_sphere(inst: &MeshInstance, center: [f32; 3], radius: f32) -> ([f32; 3], f32) {
    let (sy, cy) = inst.yaw.sin_cos();
    let bx = center[0] * inst.scale;
    let by = center[1] * inst.scale;
    let bz = center[2] * inst.scale;
    (
        [
            inst.position[0] + cy * bx + sy * bz,
            inst.position[1] + by,
            inst.position[2] - sy * bx + cy * bz,
        ],
        radius * inst.scale.abs() + 0.05,
    )
}

impl ShadowGpu {
    pub(crate) fn new(device: &wgpu::Device, settings: ShadowSettings) -> Self {
        let tex_entry = |binding: u32, dim: wgpu::TextureViewDimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: dim,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-shadow-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex_entry(1, wgpu::TextureViewDimension::D2Array),
                tex_entry(2, wgpu::TextureViewDimension::D2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                tex_entry(4, wgpu::TextureViewDimension::D2),
            ],
        });
        let pass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-shadow-pass-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(64),
                },
                count: None,
            }],
        });
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-shadow-uniforms"),
            size: std::mem::size_of::<ShadowUniformsGpu>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pass_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-shadow-pass-uniforms"),
            size: PASS_STRIDE * PASS_SLOTS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pass_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-shadow-pass-bg"),
            layout: &pass_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &pass_buf,
                    offset: 0,
                    size: wgpu::BufferSize::new(64),
                }),
            }],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-shadow-caster"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_CASTER_WGSL.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-shadow-pl"),
            bind_group_layouts: &[Some(&pass_layout)],
            immediate_size: 0,
        });
        let caster_buffers = [Some(vertex_layout()), Some(instance_layout())];
        let depth_state = |compare: wgpu::CompareFunction, bias: wgpu::DepthBiasState| {
            Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(compare),
                stencil: wgpu::StencilState::default(),
                bias,
            })
        };
        let caster_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-shadow-caster-pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_caster"),
                compilation_options: Default::default(),
                buffers: &caster_buffers,
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: depth_state(
                wgpu::CompareFunction::Less,
                wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 1.5,
                    clamp: 0.0,
                },
            ),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let clear_pipeline = device.create_render_pipeline_cached(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-shadow-clear-pipeline"),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_clear"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: None,
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth_state(wgpu::CompareFunction::Always, wgpu::DepthBiasState::default()),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-shadow-cmp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let contact_tex = depth_texture(device, "aether-contact-depth", 1, 1, 1);
        let contact_view = contact_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let inst_capacity = 1024u64;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-shadow-instances"),
            size: inst_capacity * std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let maps = Self::make_maps(device, &settings);
        let bind_group = Self::make_bind_group(
            device,
            &layout,
            &uniform_buf,
            &maps.cascade_array_view,
            &maps.atlas_view,
            &sampler,
            &contact_view,
        );
        Self {
            layout,
            bind_group,
            settings,
            uniform_buf,
            pass_buf,
            pass_group,
            caster_pipeline,
            clear_pipeline,
            sampler,
            _cascade_tex: maps.cascade_tex,
            cascade_array_view: maps.cascade_array_view,
            cascade_layers: maps.cascade_layers,
            _atlas_tex: maps.atlas_tex,
            atlas_view: maps.atlas_view,
            atlas: maps.atlas,
            _contact_tex: contact_tex,
            contact_view,
            contact_size: (1, 1),
            inst_buf,
            inst_capacity,
            cascade_sig: [None; MAX_CASCADES],
            contact_sig: None,
            stats: ShadowStats::default(),
        }
    }

    fn make_maps(device: &wgpu::Device, s: &ShadowSettings) -> Maps {
        let (res, layers) = if s.enabled {
            (s.cascades.resolution, s.cascades.count.clamp(1, MAX_CASCADES) as u32)
        } else {
            (1, 1)
        };
        let cascade_tex = depth_texture(device, "aether-shadow-cascades", res, res, layers);
        let cascade_array_view = cascade_tex.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let cascade_layers = (0..layers)
            .map(|l| {
                cascade_tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: l,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let local_on = s.enabled && s.local_budget > 0;
        let atlas_size = if local_on { s.atlas_size } else { 4 };
        let atlas_tex = depth_texture(device, "aether-shadow-atlas", atlas_size, atlas_size, 1);
        let atlas_view = atlas_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let budget = if local_on { s.local_budget.min(MAX_LOCAL_SLOTS) } else { 0 };
        let atlas = ShadowAtlas::new(atlas_size, s.local_tile.clamp(1, atlas_size), budget);
        Maps {
            cascade_tex,
            cascade_array_view,
            cascade_layers,
            atlas_tex,
            atlas_view,
            atlas,
        }
    }

    fn make_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
        cascades: &wgpu::TextureView,
        atlas: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        contact: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-shadow-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(cascades),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(atlas),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(contact),
                },
            ],
        })
    }

    fn rebuild_bind_group(&mut self, device: &wgpu::Device) {
        self.bind_group = Self::make_bind_group(
            device,
            &self.layout,
            &self.uniform_buf,
            &self.cascade_array_view,
            &self.atlas_view,
            &self.sampler,
            &self.contact_view,
        );
    }

    pub(crate) fn settings(&self) -> ShadowSettings {
        self.settings
    }

    pub(crate) fn stats(&self) -> ShadowStats {
        self.stats
    }

    /// Apply new settings (recreates the shadow maps; pipelines are kept).
    pub(crate) fn reconfigure(&mut self, device: &wgpu::Device, settings: ShadowSettings) {
        if settings == self.settings {
            return;
        }
        let maps = Self::make_maps(device, &settings);
        self._cascade_tex = maps.cascade_tex;
        self.cascade_array_view = maps.cascade_array_view;
        self.cascade_layers = maps.cascade_layers;
        self._atlas_tex = maps.atlas_tex;
        self.atlas_view = maps.atlas_view;
        self.atlas = maps.atlas;
        self.cascade_sig = [None; MAX_CASCADES];
        self.contact_sig = None;
        self.settings = settings;
        self.contact_size = (0, 0);
        self.rebuild_bind_group(device);
    }

    fn ensure_contact(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        let want = if self.settings.enabled && self.settings.contact {
            (size.0.max(1), size.1.max(1))
        } else {
            (1, 1)
        };
        if self.contact_size != want {
            self._contact_tex = depth_texture(device, "aether-contact-depth", want.0, want.1, 1);
            self.contact_view = self._contact_tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.contact_size = want;
            self.contact_sig = None;
            self.rebuild_bind_group(device);
        }
    }

    fn write_disabled(&mut self, queue: &wgpu::Queue) {
        let mut u = ShadowUniformsGpu::zeroed();
        u.contact = [0.1, 100.0, 0.0, 0.0];
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));
        self.stats = ShadowStats::default();
    }

    /// Plan, upload and encode every shadow pass for the frame; writes the receiver uniforms.
    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        input: &ShadowFrameInput<'_>,
    ) {
        self.ensure_contact(device, input.render_size);
        let s = self.settings;
        if !s.enabled || !input.casters_supported {
            self.write_disabled(queue);
            return;
        }
        let mut u = ShadowUniformsGpu::zeroed();
        let mut stats = ShadowStats::default();
        let indexed = input.indexed;
        let snapshot = input.snapshot.as_ref();
        let mut casters: Vec<Caster> = Vec::new();
        let mut extra: u64 = u64::from(input.vertex_count) << 32;
        if let Some(sn) = snapshot {
            extra ^= sn.draws.len() as u64;
            for (i, d) in sn.draws.iter().enumerate() {
                if !d.visible || !d.cast_shadows || d.alpha_blend || d.indices.is_empty() {
                    continue;
                }
                let m = Mat4::from_cols_array_2d(&d.transform);
                let scale = m
                    .x_axis
                    .truncate()
                    .length()
                    .max(m.y_axis.truncate().length())
                    .max(m.z_axis.truncate().length());
                let c = m.transform_point3(Vec3::from_array(d.bounds_center));
                let mut h: u64 = 0xcbf2_9ce4_8422_2325;
                for v in m.to_cols_array() {
                    fnv(&mut h, &v.to_bits().to_le_bytes());
                }
                fnv(&mut h, &d.indices.start.to_le_bytes());
                casters.push(Caster {
                    idx: i,
                    center: c.to_array(),
                    radius: d.bounds_radius * scale + 0.05,
                    hash: h,
                });
            }
        } else if let Some(ix) = indexed {
            extra ^= ix.draws.len() as u64;
            for (i, draw) in ix.draws.iter().enumerate().take(input.instances.len()) {
                if draw.alpha_blend || (input.indexed_skip)(i) {
                    continue;
                }
                let inst = &input.instances[i];
                let (c, r) = draw_world_sphere(inst, draw.bounds_center, draw.bounds_radius);
                casters.push(Caster {
                    idx: i,
                    center: c,
                    radius: r,
                    hash: instances_signature(std::slice::from_ref(inst), 0),
                });
            }
        } else {
            for (i, inst) in input.instances.iter().enumerate() {
                casters.push(Caster {
                    idx: i,
                    center: inst.position,
                    radius: inst.scale.abs() * 0.87 + 0.02,
                    hash: instances_signature(std::slice::from_ref(inst), 0),
                });
            }
        }
        let mut scene_hash: u64 = 0xcbf2_9ce4_8422_2325;
        fnv(&mut scene_hash, &extra.to_le_bytes());
        for c in &casters {
            fnv(&mut scene_hash, &c.hash.to_le_bytes());
        }
        let scene_sig = scene_hash;
        let cube_gpu: Vec<InstanceGpu> = if indexed.is_none() && snapshot.is_none() {
            input.instances.iter().map(InstanceGpu::from).collect()
        } else {
            Vec::new()
        };

        let mut plans: Vec<Plan> = Vec::new();
        let mut packed: Vec<InstanceGpu> = Vec::new();
        let mut pass_data = vec![0u8; PASS_STRIDE as usize * PASS_SLOTS];
        let mut put_vp = |slot: usize, vp: &Mat4| {
            let off = slot * PASS_STRIDE as usize;
            pass_data[off..off + 64].copy_from_slice(cast_slice(&vp.to_cols_array()));
        };

        // Visible casters for a pass: compacted instances (unit mesh / snapshot) and a draw list.
        let gather = |planes: &[[f32; 4]; 6], skip_near: bool, packed: &mut Vec<InstanceGpu>| -> (u32, u32, Vec<u32>) {
            let first = packed.len() as u32;
            let mut draws = Vec::new();
            for c in &casters {
                if !sphere_visible(planes, skip_near, c.center, c.radius) {
                    continue;
                }
                if let Some(sn) = snapshot {
                    packed.push(InstanceGpu {
                        model: sn.draws[c.idx].transform,
                        albedo_metallic: [0.0; 4],
                        roughness_pad: [0.0; 4],
                    });
                    draws.push(c.idx as u32);
                } else if indexed.is_some() {
                    draws.push(c.idx as u32);
                } else {
                    packed.push(cube_gpu[c.idx]);
                }
            }
            (first, packed.len() as u32 - first, draws)
        };

        // Directional cascades.
        let sun_cascades: Vec<Cascade> = if input.sun_on {
            let mut cfg = s.cascades;
            cfg.max_distance = cfg.max_distance.min(input.zfar.max(input.znear + 1.0));
            compute_cascades(&cfg, input.view, input.fov_y, input.aspect, input.znear, input.sun_dir)
        } else {
            Vec::new()
        };
        let fwd = (-input.view.row(2).truncate()).normalize_or_zero();
        let shown_cascades = sun_cascades.len().min(self.cascade_layers.len());
        for (i, c) in sun_cascades.iter().enumerate().take(shown_cascades) {
            u.cascade_vp[i] = c.view_proj.to_cols_array_2d();
            u.cascade_info[i] = [c.split_far, c.texel_world, c.radius, 2.0 * c.radius + s.cascades.caster_margin];
            let sig = signature_of(&c.view_proj.to_cols_array(), &[scene_sig]);
            if self.cascade_sig[i] == Some(sig) {
                continue;
            }
            self.cascade_sig[i] = Some(sig);
            put_vp(i, &c.view_proj);
            let planes = extract_frustum_planes(c.view_proj);
            let (first, count, draws) = gather(&planes, true, &mut packed);
            plans.push(Plan {
                target: Target::Cascade(i),
                slot: i,
                first,
                count,
                draws,
            });
            stats.cascades_rendered += 1;
        }

        // Spot / point lights in the atlas, nearest first, within the tile budget.
        self.atlas.begin_frame();
        let mut order: Vec<usize> = input
            .lights
            .iter()
            .enumerate()
            .take(MAX_LIGHTS)
            .filter(|(_, l)| l.cast_shadows && l.radius > 0.05)
            .map(|(i, _)| i)
            .collect();
        let eye = input.eye;
        order.sort_by(|&a, &b| {
            let da = Vec3::from_array(input.lights[a].position).distance_squared(eye);
            let db = Vec3::from_array(input.lights[b].position).distance_squared(eye);
            da.total_cmp(&db)
        });
        let capacity = self.atlas.capacity();
        let mut tiles_used = 0usize;
        let mut slot_next = 0usize;
        let atlas_px = if capacity > 0 { s.atlas_size as f32 } else { 4.0 };
        u.atlas = [atlas_px, 0.0, s.local_tile as f32, 0.0];
        for li in order {
            let l = &input.lights[li];
            let omni = l.outer_cone_cos <= -0.999;
            let faces = if omni { 6 } else { 1 };
            if tiles_used + faces > capacity || slot_next + faces > MAX_LOCAL_SLOTS {
                continue;
            }
            let pos = Vec3::from_array(l.position);
            let radius = l.radius.max(0.1);
            // Casters that can touch this light's sphere, hashed by transform: tiles are dirty only
            // when one of them (or the light) changed.
            let vals: Vec<f32> = vec![
                pos.x,
                pos.y,
                pos.z,
                radius,
                l.direction[0],
                l.direction[1],
                l.direction[2],
                l.outer_cone_cos,
            ];
            let mut ids: Vec<u64> = vec![u64::from(indexed.is_some()) | (u64::from(snapshot.is_some()) << 1)];
            for c in &casters {
                let r = c.radius + radius;
                if Vec3::from_array(c.center).distance_squared(pos) <= r * r {
                    ids.push(c.hash);
                }
            }
            let dir = Vec3::from_array(l.direction).try_normalize().unwrap_or(Vec3::NEG_Y);
            let near = (radius * 0.004).max(0.03);
            let mut face_vps: Vec<Mat4> = Vec::with_capacity(faces);
            if omni {
                let fov = 2.0 * (1.0 + 8.0 / s.local_tile as f32).atan();
                let proj = glam::camera::rh::proj::directx::perspective(fov, 1.0, near, radius);
                for d in [Vec3::X, Vec3::NEG_X, Vec3::Y, Vec3::NEG_Y, Vec3::Z, Vec3::NEG_Z] {
                    let up = if d.y.abs() > 0.5 { Vec3::Z } else { Vec3::Y };
                    face_vps.push(proj * glam::camera::rh::view::look_at_mat4(pos, pos + d, up));
                }
            } else {
                let half = l.outer_cone_cos.clamp(-1.0, 1.0).acos().clamp(0.087, 1.40);
                let fov = (2.0 * half + 0.07).min(2.97);
                let up = if dir.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
                let proj = glam::camera::rh::proj::directx::perspective(fov, 1.0, near, radius);
                face_vps.push(proj * glam::camera::rh::view::look_at_mat4(pos, pos + dir, up));
            }
            // Request every face; if any is denied the light is left unshadowed this frame.
            let mut got: Vec<(AtlasTile, bool)> = Vec::with_capacity(faces);
            for (f, vp) in face_vps.iter().enumerate() {
                let mut v = vals.clone();
                v.push(f as f32);
                v.extend_from_slice(&vp.to_cols_array());
                let sig = signature_of(&v, &ids);
                match self.atlas.request(((li as u64) << 3) | f as u64, sig, false) {
                    Some(t) => got.push(t),
                    None => break,
                }
            }
            if got.len() != faces {
                continue;
            }
            tiles_used += faces;
            u.local_map[li] = [slot_next as u32, faces as u32, 0, 0];
            for (f, vp) in face_vps.iter().enumerate() {
                let (tile, dirty) = got[f];
                let slot = slot_next + f;
                u.local_vp[slot] = vp.to_cols_array_2d();
                u.local_rect[slot] = [
                    tile.x as f32 / atlas_px,
                    tile.y as f32 / atlas_px,
                    tile.size as f32 / atlas_px,
                    tile.size as f32 / atlas_px,
                ];
                if dirty {
                    put_vp(MAX_CASCADES + slot, vp);
                    let planes = extract_frustum_planes(*vp);
                    let (first, count, draws) = gather(&planes, false, &mut packed);
                    plans.push(Plan {
                        target: Target::Tile(tile),
                        slot: MAX_CASCADES + slot,
                        first,
                        count,
                        draws,
                    });
                    stats.local_tiles_rendered += 1;
                }
            }
            slot_next += faces;
            stats.local_lights_shadowed += 1;
        }
        stats.local_tiles_resident = self.atlas.resident() as u32;
        if slot_next > 0 {
            u.atlas[1] = 1.0;
        }

        // Camera depth copy for screen-space contact shadows.
        let contact_on = s.contact && input.sun_on;
        if contact_on {
            let size_key = (u64::from(input.render_size.0) << 32) | u64::from(input.render_size.1);
            let sig = signature_of(&input.view_proj.to_cols_array(), &[scene_sig, size_key]);
            if self.contact_sig != Some(sig) {
                self.contact_sig = Some(sig);
                put_vp(CONTACT_SLOT, &input.view_proj);
                let planes = extract_frustum_planes(input.view_proj);
                let (first, count, draws) = gather(&planes, false, &mut packed);
                plans.push(Plan {
                    target: Target::Contact,
                    slot: CONTACT_SLOT,
                    first,
                    count,
                    draws,
                });
            }
        }

        u.cam_fwd = [
            fwd.x,
            fwd.y,
            fwd.z,
            if input.sun_on && shown_cascades > 0 { 1.0 } else { 0.0 },
        ];
        let filter = match s.filter {
            ShadowFilter::Pcf8 => 0.0,
            ShadowFilter::Pcf16 => 1.0,
            ShadowFilter::Pcss => 2.0,
        };
        u.params = [
            shown_cascades as f32,
            s.cascades.blend_fraction,
            filter,
            if contact_on { 1.0 } else { 0.0 },
        ];
        u.bias = [1.5, 1.2, 0.8, s.sun_angular_tan];
        u.contact = [input.znear, input.zfar, 0.45, 0.30];

        // Upload shared data, then encode.
        queue.write_buffer(&self.uniform_buf, 0, bytes_of(&u));
        queue.write_buffer(&self.pass_buf, 0, &pass_data);
        if !packed.is_empty() {
            let need = packed.len() as u64;
            if need > self.inst_capacity {
                self.inst_capacity = need.next_power_of_two();
                self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-shadow-instances"),
                    size: self.inst_capacity * std::mem::size_of::<InstanceGpu>() as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(&self.inst_buf, 0, cast_slice(&packed));
        }
        for plan in &plans {
            stats.casters_drawn += plan.count + plan.draws.len() as u32;
            let (view, load, rect) = match plan.target {
                Target::Cascade(i) => (&self.cascade_layers[i], wgpu::LoadOp::Clear(1.0), None),
                Target::Tile(t) => (&self.atlas_view, wgpu::LoadOp::Load, Some(t)),
                Target::Contact => (&self.contact_view, wgpu::LoadOp::Clear(1.0), None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(match plan.target {
                    Target::Cascade(_) => "aether-shadow-cascade",
                    Target::Tile(_) => "aether-shadow-tile",
                    Target::Contact => "aether-contact-depth",
                }),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view,
                    depth_ops: Some(wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            let offset = (plan.slot as u64 * PASS_STRIDE) as u32;
            if let Some(t) = rect {
                pass.set_viewport(t.x as f32, t.y as f32, t.size as f32, t.size as f32, 0.0, 1.0);
                pass.set_scissor_rect(t.x, t.y, t.size, t.size);
                pass.set_pipeline(&self.clear_pipeline);
                pass.set_bind_group(0, &self.pass_group, &[offset]);
                pass.draw(0..3, 0..1);
            }
            pass.set_pipeline(&self.caster_pipeline);
            pass.set_bind_group(0, &self.pass_group, &[offset]);
            if let Some(sn) = snapshot {
                pass.set_vertex_buffer(0, sn.vertex_buf.slice(..));
                pass.set_vertex_buffer(1, self.inst_buf.slice(..));
                pass.set_index_buffer(sn.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for (k, &i) in plan.draws.iter().enumerate() {
                    let d = &sn.draws[i as usize];
                    let inst = plan.first + k as u32;
                    pass.draw_indexed(d.indices.clone(), d.base_vertex, inst..inst + 1);
                }
            } else if let Some(ix) = indexed {
                pass.set_vertex_buffer(0, ix.vertices.slice(..));
                pass.set_vertex_buffer(1, input.instance_buf.slice(..));
                pass.set_index_buffer(ix.indices.slice(..), wgpu::IndexFormat::Uint32);
                for &i in &plan.draws {
                    let draw = &ix.draws[i as usize];
                    pass.draw_indexed(draw.indices.clone(), draw.vertices.start as i32, i..i + 1);
                }
            } else if plan.count > 0 {
                pass.set_vertex_buffer(0, input.vertex_buf.slice(..));
                pass.set_vertex_buffer(1, self.inst_buf.slice(..));
                pass.draw(0..input.vertex_count, plan.first..plan.first + plan.count);
            }
        }
        self.stats = stats;
    }
}

/// PBR shader with the raster shadow receiver appended (the unshadowed stubs are renamed so the
/// shadowed `sun_visibility` / `local_shadow_visibility` replace them).
pub(crate) fn raster_pbr_source() -> String {
    raster_source(crate::pbr::PBR_WGSL)
}

/// Append the raster shadow receiver to a PBR-style shader body.
pub(crate) fn raster_source(base: &str) -> String {
    let stub = crate::ray_shadows::SUN_VISIBILITY
        .replace("fn sun_visibility(", "fn sun_visibility_unshadowed(")
        .replace("fn local_shadow_visibility(", "fn local_shadow_visibility_unshadowed(")
        .replace("fn local_shadow_ray_budget(", "fn local_shadow_ray_budget_unshadowed(");
    format!("{base}{stub}{SHADOW_SAMPLING_WGSL}")
}

impl crate::Renderer {
    /// Apply raster shadow quality (cascade count / resolution, filter, contact shadows, atlas).
    /// No effect when ray-traced shadows are active.
    pub fn set_shadow_settings(&mut self, settings: ShadowSettings) {
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(shadows) = gpu.pbr.shadows.as_mut() {
                shadows.reconfigure(&gpu.device, settings);
            }
        }
    }

    pub fn shadow_settings(&self) -> ShadowSettings {
        self.gpu
            .as_ref()
            .and_then(|g| g.pbr.shadows.as_ref())
            .map_or_else(ShadowSettings::disabled, ShadowGpu::settings)
    }

    /// What the shadow system rendered in the last frame.
    pub fn shadow_stats(&self) -> ShadowStats {
        self.gpu
            .as_ref()
            .and_then(|g| g.pbr.shadows.as_ref())
            .map_or_else(ShadowStats::default, ShadowGpu::stats)
    }
}
