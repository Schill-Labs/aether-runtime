use crate::{
    environment::EnvironmentGpu,
    pbr::{vertex_layout, Camera, DrawVertex, InstanceGpu, Light, PointLight, Vertex},
    post::{LocalFogVolume, ProjectedDecal, VolumetricCloudsConfig},
    ray_shadows::{RayShadows, SUN_VISIBILITY},
    restir::DynamicLightGpu,
    temporal::{HDR_FORMAT, MOTION_FORMAT},
    texture::{pack_material_uniforms, upload_rgba_texture_view, MaterialExtras, MaterialGpu},
    RenderError,
};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use std::{
    collections::{hash_map::DefaultHasher, BTreeSet, HashMap, HashSet},
    hash::{Hash, Hasher},
    num::NonZeroU32,
    ops::Range,
    sync::Arc,
};
use wgpu::util::DeviceExt;

pub const MAX_BINDLESS_TEXTURES: u32 = 1024;

pub type RenderEntityId = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RenderMeshHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RenderTextureHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct RenderMaterialHandle(pub u32);

#[derive(Clone, Debug)]
pub struct RenderMeshAsset {
    pub handle: RenderMeshHandle,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub texcoords: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub emission: [f32; 3],
    pub generation: u64,
}

#[derive(Clone, Debug)]
pub struct RenderTextureAsset {
    pub handle: RenderTextureHandle,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub srgb: bool,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderMaterialDesc {
    pub handle: RenderMaterialHandle,
    pub base_color_factor: [f32; 4],
    pub emissive_factor: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub normal_scale: f32,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub base_color_tex: Option<RenderTextureHandle>,
    pub metallic_roughness_tex: Option<RenderTextureHandle>,
    pub emissive_tex: Option<RenderTextureHandle>,
    pub normal_tex: Option<RenderTextureHandle>,
    pub extras: MaterialExtras,
    pub generation: u64,
}

impl Default for RenderMaterialDesc {
    fn default() -> Self {
        Self {
            handle: RenderMaterialHandle(0),
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            emissive_factor: [0.0, 0.0, 0.0],
            metallic: 0.0,
            roughness: 0.5,
            normal_scale: 1.0,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
            base_color_tex: None,
            metallic_roughness_tex: None,
            emissive_tex: None,
            normal_tex: None,
            extras: MaterialExtras::default(),
            generation: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderEntityDesc {
    pub id: RenderEntityId,
    pub transform: [[f32; 4]; 4],
    pub prev_transform: Option<[[f32; 4]; 4]>,
    pub mesh: RenderMeshHandle,
    pub material: RenderMaterialHandle,
    pub visible: bool,
    pub cast_shadows: bool,
    pub generation: u64,
}

impl Default for RenderEntityDesc {
    fn default() -> Self {
        Self {
            id: 1,
            transform: glam::Mat4::IDENTITY.to_cols_array_2d(),
            prev_transform: None,
            mesh: RenderMeshHandle(0),
            material: RenderMaterialHandle(0),
            visible: true,
            cast_shadows: true,
            generation: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderCameraDef {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fovy_deg: f32,
    pub znear: f32,
    pub zfar: f32,
}

impl Default for RenderCameraDef {
    fn default() -> Self {
        Camera::default().into()
    }
}

impl From<Camera> for RenderCameraDef {
    fn from(c: Camera) -> Self {
        Self {
            eye: c.eye,
            target: c.target,
            up: c.up,
            fovy_deg: c.fovy_deg,
            znear: c.znear,
            zfar: c.zfar,
        }
    }
}

impl From<RenderCameraDef> for Camera {
    fn from(c: RenderCameraDef) -> Self {
        Self {
            eye: c.eye,
            target: c.target,
            up: c.up,
            fovy_deg: c.fovy_deg,
            znear: c.znear,
            zfar: c.zfar,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderWeatherDesc {
    pub time_s: f32,
    pub wetness: f32,
    pub snow_coverage: f32,
    pub wind_strength: f32,
    pub fog_density: f32,
    pub fog_height_falloff: f32,
    pub fog_color: [f32; 3],
    pub bloom_intensity: f32,
    pub godray_strength: f32,
    pub clouds: VolumetricCloudsConfig,
}

impl Default for RenderWeatherDesc {
    fn default() -> Self {
        Self {
            time_s: 0.0,
            wetness: 0.0,
            snow_coverage: 0.0,
            wind_strength: 0.0,
            fog_density: 0.0,
            fog_height_falloff: 0.15,
            fog_color: [0.68, 0.76, 0.86],
            bloom_intensity: 0.0,
            godray_strength: 0.0,
            clouds: VolumetricCloudsConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderWaterVolumeDesc {
    pub entity_id: RenderEntityId,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub wave_scale: f32,
    pub wave_speed: f32,
    pub absorption: f32,
    pub ior: f32,
    pub color_tint: [f32; 3],
}

impl Default for RenderWaterVolumeDesc {
    fn default() -> Self {
        Self {
            entity_id: 0,
            bounds_min: [-5.0, -0.5, -5.0],
            bounds_max: [5.0, 0.0, 5.0],
            wave_scale: 3.2,
            wave_speed: 1.4,
            absorption: 0.55,
            ior: 1.333,
            color_tint: [0.16, 0.45, 0.58],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RenderSceneSnapshot {
    pub scene_generation: u64,
    pub camera: Option<RenderCameraDef>,
    pub directional_light: Option<Light>,
    pub point_lights: Vec<PointLight>,
    pub dynamic_lights: Vec<DynamicLightGpu>,
    pub meshes: Vec<RenderMeshAsset>,
    pub textures: Vec<RenderTextureAsset>,
    pub materials: Vec<RenderMaterialDesc>,
    pub entities: Vec<RenderEntityDesc>,
    pub weather: Option<RenderWeatherDesc>,
    pub decals: Vec<ProjectedDecal>,
    pub fog_volumes: Vec<LocalFogVolume>,
    pub water_volumes: Vec<RenderWaterVolumeDesc>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BindlessSyncStats {
    pub bindless_active: bool,
    pub entity_count: u32,
    pub material_count: u32,
    pub texture_count: u32,
    pub updated_entities: u32,
    pub updated_materials: u32,
    pub uploaded_textures: u32,
    pub rebuilt_geometry: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BindlessMaterialGpu {
    pub base_color_metallic: [f32; 4],
    pub emissive_roughness: [f32; 4],
    pub normal_alpha_flags: [f32; 4],
    pub tex_indices: [u32; 4],
    pub sss_color_strength: [f32; 4],
    pub coat_ior_aniso: [f32; 4],
    pub hair_params: [f32; 4],
    pub water_params: [f32; 4],
}

impl Default for BindlessMaterialGpu {
    fn default() -> Self {
        Self {
            base_color_metallic: [1.0, 1.0, 1.0, 0.0],
            emissive_roughness: [0.0, 0.0, 0.0, 0.5],
            normal_alpha_flags: [1.0, 0.0, 0.0, 0.0],
            tex_indices: [0, 0, 0, 1],
            sss_color_strength: [1.0, 0.28, 0.14, 0.0],
            coat_ior_aniso: [0.0, 0.08, 0.0, 0.5],
            hair_params: [0.0, 0.0, 0.0, 0.0],
            water_params: [0.0, 2.5, 1.2, 0.45],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct BindlessInstanceGpu {
    pub model: [[f32; 4]; 4],
    pub prev_model: [[f32; 4]; 4],
    pub entity_lo_hi_mat_flags: [u32; 4],
    pub emission_pad: [f32; 4],
    // WEATHER HOOK: per-object [wetness, corrosion, frost, dirt] in [0, 1].
    pub weathering: [f32; 4],
}

#[derive(Clone)]
pub(crate) struct MeshSlotRange {
    pub base_vertex: i32,
    pub indices: Range<u32>,
    pub emission: [f32; 3],
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
}

#[derive(Clone)]
pub(crate) struct BindlessDrawItem {
    pub entity_id: RenderEntityId,
    pub transform: [[f32; 4]; 4],
    pub base_vertex: i32,
    pub indices: Range<u32>,
    pub instance_slot: u32,
    pub material_slot: u32,
    pub material_handle: u32,
    pub base_color_slot: u32,
    pub alpha_cutoff: f32,
    pub visible: bool,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
    pub emission: [f32; 3],
}

#[derive(Clone)]
struct FallbackMaterialCache {
    bind_group: Arc<wgpu::BindGroup>,
}

#[derive(Clone)]
struct MaterialMeta {
    slot: u32,
    generation: u64,
    double_sided: bool,
    alpha_blend: bool,
    alpha_cutoff: f32,
    base_color_factor: [f32; 3],
    emissive_factor: [f32; 3],
    metallic: f32,
    roughness: f32,
    tex_slots: [u32; 4],
}

#[derive(Default)]
pub(crate) struct BindlessCpuMirror {
    mesh_gens: HashMap<u32, u64>,
    tex_gens: HashMap<u32, u64>,
    mat_gens: HashMap<u32, u64>,
    entity_gens: HashMap<RenderEntityId, u64>,
    water_hash: u64,
    entity_count: u32,
    triangle_count: u32,
}

impl BindlessCpuMirror {
    pub fn sync(&mut self, snapshot: &RenderSceneSnapshot) -> BindlessSyncStats {
        let water_hash = compute_water_hash(&snapshot.water_volumes);
        let mut rebuilt_geometry =
            self.mesh_gens.len() != snapshot.meshes.len() || self.water_hash != water_hash;
        if !rebuilt_geometry {
            for m in &snapshot.meshes {
                if self.mesh_gens.get(&m.handle.0) != Some(&m.generation) {
                    rebuilt_geometry = true;
                    break;
                }
            }
        }
        if rebuilt_geometry {
            self.mesh_gens.clear();
            for m in &snapshot.meshes {
                self.mesh_gens.insert(m.handle.0, m.generation);
            }
            self.water_hash = water_hash;
        }

        let active_tex: HashSet<u32> = snapshot.textures.iter().map(|t| t.handle.0).collect();
        self.tex_gens.retain(|h, _| active_tex.contains(h));
        let mut uploaded_textures = 0u32;
        for t in &snapshot.textures {
            if self.tex_gens.get(&t.handle.0) != Some(&t.generation) {
                self.tex_gens.insert(t.handle.0, t.generation);
                uploaded_textures += 1;
            }
        }

        let active_mat: HashSet<u32> = snapshot.materials.iter().map(|m| m.handle.0).collect();
        self.mat_gens.retain(|h, _| active_mat.contains(h));
        let mut updated_materials = 0u32;
        for m in &snapshot.materials {
            if self.mat_gens.get(&m.handle.0) != Some(&m.generation) {
                self.mat_gens.insert(m.handle.0, m.generation);
                updated_materials += 1;
            }
        }

        let active_ent: HashSet<RenderEntityId> = snapshot.entities.iter().map(|e| e.id).collect();
        self.entity_gens.retain(|id, _| active_ent.contains(id));
        let mut updated_entities = 0u32;
        let mut visible_count = 0u32;
        let mut tri_count = 0u32;
        let mesh_tris: HashMap<u32, u32> = snapshot
            .meshes
            .iter()
            .map(|m| (m.handle.0, (m.indices.len() / 3) as u32))
            .collect();
        for e in &snapshot.entities {
            if self.entity_gens.get(&e.id) != Some(&e.generation) {
                self.entity_gens.insert(e.id, e.generation);
                updated_entities += 1;
            }
            if e.visible {
                visible_count += 1;
                tri_count += mesh_tris.get(&e.mesh.0).copied().unwrap_or(0);
            }
        }
        visible_count += snapshot.water_volumes.len() as u32;
        tri_count += (snapshot.water_volumes.len() as u32) * 2;
        self.entity_count = visible_count;
        self.triangle_count = tri_count;

        BindlessSyncStats {
            bindless_active: false,
            entity_count: snapshot.entities.len() as u32,
            material_count: snapshot.materials.len() as u32,
            texture_count: snapshot.textures.len() as u32,
            updated_entities,
            updated_materials,
            uploaded_textures,
            rebuilt_geometry,
        }
    }

    pub fn visible_counts(&self) -> (u32, u32) {
        (self.entity_count, self.triangle_count)
    }

    pub fn update_entity_visibility(&mut self, was_visible: bool, now_visible: bool, tris: u32) {
        if was_visible == now_visible {
            return;
        }
        if now_visible {
            self.entity_count = self.entity_count.saturating_add(1);
            self.triangle_count = self.triangle_count.saturating_add(tris);
        } else {
            self.entity_count = self.entity_count.saturating_sub(1);
            self.triangle_count = self.triangle_count.saturating_sub(tris);
        }
    }
}

struct BindlessPipelines {
    pipeline: wgpu::RenderPipeline,
    pipeline_double_sided: wgpu::RenderPipeline,
    pipeline_blend: wgpu::RenderPipeline,
}

pub(crate) struct BindlessSceneGpu {
    hardware_bindless: bool,
    bind_group_layout: Option<wgpu::BindGroupLayout>,
    pipeline_layout: Option<wgpu::PipelineLayout>,
    shader: Option<wgpu::ShaderModule>,
    pipelines: Option<BindlessPipelines>,
    mrt_pipelines: Option<BindlessPipelines>,
    bind_group: Option<wgpu::BindGroup>,

    texture_views: Vec<wgpu::TextureView>,
    texture_slots: HashMap<u32, (u32, u64)>,
    free_texture_slots: BTreeSet<u32>,

    materials_buf: wgpu::Buffer,
    material_capacity: u32,
    material_slots: HashMap<u32, MaterialMeta>,
    free_material_slots: BTreeSet<u32>,
    next_material_slot: u32,
    fallback_materials: HashMap<u32, FallbackMaterialCache>,
    fallback_default_material: Option<Arc<wgpu::BindGroup>>,

    instances_buf: wgpu::Buffer,
    instance_capacity: u32,
    fallback_instance_buf: wgpu::Buffer,
    fallback_prior_buf: wgpu::Buffer,

    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    vertex_bytes: u64,
    index_bytes: u64,
    cpu_vertices: Vec<DrawVertex>,
    cpu_indices: Vec<u32>,

    cached_mesh_keys: Vec<(u32, u64)>,
    water_hash: u64,
    mesh_slots: HashMap<u32, MeshSlotRange>,
    water_mesh_ranges: HashMap<RenderEntityId, MeshSlotRange>,

    last_entity_ids: Vec<RenderEntityId>,
    entity_slot_map: HashMap<RenderEntityId, usize>,
    entity_generations: HashMap<RenderEntityId, u64>,
    entity_prev_models: HashMap<RenderEntityId, [[f32; 4]; 4]>,
    entity_gpu_prev_models: HashMap<RenderEntityId, [[f32; 4]; 4]>,
    pending_motion_settle: HashSet<RenderEntityId>,
    // WEATHER HOOK: per-object [wetness, corrosion, frost, dirt] + O(1) slot lookup + roof cache key.
    entity_weathering: HashMap<RenderEntityId, [f32; 4]>,
    entity_draw_slots: HashMap<RenderEntityId, Vec<u32>>,
    draws_generation: u64,
    draws: Vec<BindlessDrawItem>,
    gpu_instances_scratch: Vec<BindlessInstanceGpu>,
    fallback_instances_scratch: Vec<InstanceGpu>,
    fallback_prior_scratch: Vec<FallbackPriorInstance>,
    water_count: usize,
    last_water_mat_base: u32,
    last_water_mat_range: Range<u32>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FallbackPriorInstance {
    model: [[f32; 4]; 4],
    valid: f32,
}

pub(crate) fn bindless_supported(device: &wgpu::Device) -> bool {
    let f = device.features();
    let l = device.limits();
    f.contains(
        wgpu::Features::TEXTURE_BINDING_ARRAY
            | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING,
    ) && l.max_binding_array_elements_per_shader_stage >= MAX_BINDLESS_TEXTURES
        && l.max_sampled_textures_per_shader_stage >= MAX_BINDLESS_TEXTURES
}

impl BindlessSceneGpu {
    pub fn new(
        device: &wgpu::Device,
        frame_bgl: &wgpu::BindGroupLayout,
        material: &MaterialGpu,
        environment: &EnvironmentGpu,
        ray_shadows: Option<&RayShadows>,
        temporal: bool,
        force_fallback: bool,
    ) -> Self {
        let hardware_bindless = !force_fallback && bindless_supported(device);

        let initial_mat_cap = 64u32;
        let initial_inst_cap = 256u32;

        let default_mat = BindlessMaterialGpu::default();
        let mut init_mats = vec![default_mat; initial_mat_cap as usize];
        init_mats[0] = default_mat;
        let materials_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-bindless-materials"),
            contents: cast_slice(&init_mats),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-bindless-instances"),
            size: u64::from(initial_inst_cap) * std::mem::size_of::<BindlessInstanceGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let fallback_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-bindless-fallback-instances"),
            size: u64::from(initial_inst_cap) * std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let fallback_prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-bindless-fallback-prior"),
            size: u64::from(initial_inst_cap)
                * std::mem::size_of::<FallbackPriorInstance>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let dummy_vert = DrawVertex::from(Vertex {
            position: [0.0; 3],
            normal: [0.0, 1.0, 0.0],
        });
        let vertex_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-bindless-vertices"),
            contents: bytes_of(&dummy_vert),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let dummy_indices = [0u32, 0, 0];
        let index_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-bindless-indices"),
            contents: cast_slice(&dummy_indices),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        });

        let texture_views = vec![
            material.white_view().clone(),
            material.neutral_normal().clone(),
        ];

        let (bind_group_layout, pipeline_layout, shader, pipelines, bind_group) =
            if hardware_bindless {
                let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("aether-bindless-bgl"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: NonZeroU32::new(MAX_BINDLESS_TEXTURES),
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 2,
                            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Storage { read_only: true },
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                    ],
                });

                let mut bindings = vec![
                    Some(frame_bgl),
                    Some(&bgl),
                    Some(&environment.layout),
                ];
                if let Some(rs) = ray_shadows {
                    bindings.push(Some(&rs.layout));
                }
                let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("aether-bindless-pl"),
                    bind_group_layouts: &bindings,
                    immediate_size: 0,
                });

                let source = if ray_shadows.is_some() {
                    format!(
                        "enable wgpu_ray_query;\nenable wgpu_binding_array;\n{BINDLESS_PBR_WGSL}{}",
                        crate::ray_shadows::traced_sun_visibility_source(true)
                    )
                } else {
                    format!("enable wgpu_binding_array;\n{BINDLESS_PBR_WGSL}{SUN_VISIBILITY}")
                };
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("aether-bindless-pbr"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
                let pipes = Self::create_pipelines(device, &pl, &shader, temporal, false);
                let bg = Self::create_bind_group(
                    device,
                    &bgl,
                    &texture_views,
                    material.white_view(),
                    material.sampler(),
                    &materials_buf,
                    &instances_buf,
                );
                (Some(bgl), Some(pl), Some(shader), Some(pipes), Some(bg))
            } else {
                (None, None, None, None, None)
            };

        Self {
            hardware_bindless,
            bind_group_layout,
            pipeline_layout,
            shader,
            pipelines,
            mrt_pipelines: None,
            bind_group,
            texture_views,
            texture_slots: HashMap::new(),
            free_texture_slots: BTreeSet::new(),
            materials_buf,
            material_capacity: initial_mat_cap,
            material_slots: HashMap::new(),
            free_material_slots: BTreeSet::new(),
            next_material_slot: 1,
            fallback_materials: HashMap::new(),
            fallback_default_material: None,
            instances_buf,
            instance_capacity: initial_inst_cap,
            fallback_instance_buf,
            fallback_prior_buf,
            vertex_buf,
            index_buf,
            vertex_bytes: std::mem::size_of::<DrawVertex>() as u64,
            index_bytes: std::mem::size_of_val(&dummy_indices) as u64,
            cpu_vertices: Vec::new(),
            cpu_indices: Vec::new(),
            cached_mesh_keys: Vec::new(),
            water_hash: 0,
            mesh_slots: HashMap::new(),
            water_mesh_ranges: HashMap::new(),
            last_entity_ids: Vec::new(),
            entity_slot_map: HashMap::new(),
            entity_generations: HashMap::new(),
            entity_prev_models: HashMap::new(),
            entity_gpu_prev_models: HashMap::new(),
            pending_motion_settle: HashSet::new(),
            entity_weathering: HashMap::new(),
            entity_draw_slots: HashMap::new(),
            draws_generation: 0,
            draws: Vec::new(),
            gpu_instances_scratch: Vec::new(),
            fallback_instances_scratch: Vec::new(),
            fallback_prior_scratch: Vec::new(),
            water_count: 0,
            last_water_mat_base: 0,
            last_water_mat_range: 0..0,
        }
    }

    pub fn is_hardware_bindless(&self) -> bool {
        self.hardware_bindless
    }

    pub fn base_color_view(&self, base_color_slot: u32) -> Option<&wgpu::TextureView> {
        self.texture_views.get(base_color_slot as usize)
    }

    pub fn texture_view_for_handle(&self, handle: u32) -> Option<&wgpu::TextureView> {
        let &(slot, _) = self.texture_slots.get(&handle)?;
        self.texture_views.get(slot as usize)
    }

    pub fn draws(&self) -> &[BindlessDrawItem] {
        &self.draws
    }

    pub fn draws_generation(&self) -> u64 {
        self.draws_generation
    }

    // WEATHER HOOK: update per-entity [wetness, corrosion, frost, dirt] in-place on GPU only when changed.
    pub fn set_entity_weathering(
        &mut self,
        queue: &wgpu::Queue,
        entity_id: RenderEntityId,
        weathering: [f32; 4],
    ) {
        if self.entity_weathering.get(&entity_id).copied() == Some(weathering) {
            return;
        }
        self.entity_weathering.insert(entity_id, weathering);
        if let Some(slots) = self.entity_draw_slots.get(&entity_id) {
            let stride = std::mem::size_of::<BindlessInstanceGpu>() as u64;
            let field_off = stride - 16;
            for &slot in slots {
                let byte_off = u64::from(slot) * stride + field_off;
                queue.write_buffer(&self.instances_buf, byte_off, bytes_of(&weathering));
            }
        }
    }

    pub fn visible_counts(&self) -> (u32, u32) {
        let mut count = 0u32;
        let mut tris = 0u32;
        for d in &self.draws {
            if d.visible && !d.indices.is_empty() {
                count += 1;
                tris += (d.indices.end - d.indices.start) / 3;
            }
        }
        (count, tris)
    }

    pub fn vertex_buf(&self) -> &wgpu::Buffer {
        &self.vertex_buf
    }

    pub fn index_buf(&self) -> &wgpu::Buffer {
        &self.index_buf
    }

    pub fn cpu_indices(&self) -> &[u32] {
        &self.cpu_indices
    }

    pub fn fallback_material<'a>(
        &'a self,
        material_slot: u32,
        material: &'a MaterialGpu,
    ) -> &'a wgpu::BindGroup {
        self.fallback_materials
            .get(&material_slot)
            .map(|m| m.bind_group.as_ref())
            .or(self.fallback_default_material.as_deref())
            .unwrap_or(&material.white)
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        let mut total = self.vertex_bytes + self.index_bytes;
        total += u64::from(self.material_capacity)
            * std::mem::size_of::<BindlessMaterialGpu>() as u64;
        total += u64::from(self.instance_capacity)
            * (std::mem::size_of::<BindlessInstanceGpu>()
                + std::mem::size_of::<InstanceGpu>()
                + std::mem::size_of::<FallbackPriorInstance>()) as u64;
        total
    }

    pub fn ensure_mrt_pipelines(&mut self, device: &wgpu::Device, temporal: bool) {
        if !self.hardware_bindless || self.mrt_pipelines.is_some() {
            return;
        }
        if let (Some(pl), Some(shader)) = (&self.pipeline_layout, &self.shader) {
            self.mrt_pipelines = Some(Self::create_pipelines(device, pl, shader, temporal, true));
        }
    }

    /// Safely rebuild bindless PBR pipelines from validated WGSL source.
    /// If wgpu reports a validation error, the active shader and pipelines remain unchanged.
    pub fn reload_wgsl_pipelines(
        &mut self,
        device: &wgpu::Device,
        wgsl_source: &str,
        temporal: bool,
    ) -> Result<bool, String> {
        if !self.hardware_bindless {
            return Ok(false);
        }
        let Some(pl) = &self.pipeline_layout else {
            return Ok(false);
        };
        let had_mrt = self.mrt_pipelines.is_some();
        let errors = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let new_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-bindless-pbr-reloaded"),
            source: wgpu::ShaderSource::Wgsl(wgsl_source.into()),
        });
        let new_pipes = Self::create_pipelines(device, pl, &new_shader, temporal, false);
        let new_mrt = if had_mrt {
            Some(Self::create_pipelines(device, pl, &new_shader, temporal, true))
        } else {
            None
        };
        if let Some(err) = pollster::block_on(errors.pop()) {
            return Err(format!("bindless WGSL pipeline validation failed: {err}"));
        }
        self.shader = Some(new_shader);
        self.pipelines = Some(new_pipes);
        if had_mrt {
            self.mrt_pipelines = new_mrt;
        }
        Ok(true)
    }

    fn create_pipelines(
        device: &wgpu::Device,
        pipeline_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        temporal: bool,
        mrt_albedo: bool,
    ) -> BindlessPipelines {
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let mut color_targets = vec![
            target(wgpu::TextureFormat::Rgba8UnormSrgb),
            target(wgpu::TextureFormat::Rgba8Unorm),
        ];
        if temporal {
            color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
        }
        if mrt_albedo {
            color_targets.push(target(HDR_FORMAT));
        }
        let vertex_buffers = [Some(vertex_layout())];
        let fs_entry = match (temporal, mrt_albedo) {
            (false, false) => "fs_main",
            (true, false) => "fs_temporal",
            (false, true) => "fs_main_restir",
            (true, true) => "fs_temporal_restir",
        };
        let alpha_rgb_preserve_a = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
            let mut targets = color_targets.clone();
            if blend {
                if let Some(Some(t0)) = targets.get_mut(0) {
                    t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                }
                if temporal {
                    if let Some(Some(t2)) = targets.get_mut(2) {
                        t2.blend = Some(alpha_rgb_preserve_a);
                    }
                    if let Some(Some(t3)) = targets.get_mut(3) {
                        t3.write_mask = wgpu::ColorWrites::empty();
                    }
                    if mrt_albedo {
                        if let Some(Some(t4)) = targets.get_mut(4) {
                            t4.write_mask = wgpu::ColorWrites::empty();
                        }
                    }
                }
            }
            let pipe_fs_entry = match (temporal, mrt_albedo, blend) {
                (true, false, true) => "fs_temporal_blend",
                (true, true, true) => "fs_temporal_restir_blend",
                _ => fs_entry,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &vertex_buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(pipe_fs_entry),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!blend),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        BindlessPipelines {
            pipeline: make_pipe("aether-bindless-pipe", Some(wgpu::Face::Back), false),
            pipeline_double_sided: make_pipe("aether-bindless-pipe-ds", None, false),
            pipeline_blend: make_pipe("aether-bindless-pipe-blend", None, true),
        }
    }

    fn create_bind_group(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        views: &[wgpu::TextureView],
        pad_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        materials_buf: &wgpu::Buffer,
        instances_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let mut refs: Vec<&wgpu::TextureView> =
            Vec::with_capacity(MAX_BINDLESS_TEXTURES as usize);
        let used = views.len().min(MAX_BINDLESS_TEXTURES as usize);
        for v in &views[..used] {
            refs.push(v);
        }
        while refs.len() < MAX_BINDLESS_TEXTURES as usize {
            refs.push(pad_view);
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-bindless-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureViewArray(&refs),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: materials_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: instances_buf.as_entire_binding(),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material_gpu: &MaterialGpu,
        snapshot: &RenderSceneSnapshot,
    ) -> Result<BindlessSyncStats, RenderError> {
        self.sync_filtered(device, queue, material_gpu, snapshot, &HashSet::new(), true)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_filtered(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        material_gpu: &MaterialGpu,
        snapshot: &RenderSceneSnapshot,
        hidden_entities: &HashSet<RenderEntityId>,
        include_water_volumes: bool,
    ) -> Result<BindlessSyncStats, RenderError> {
        let water_volumes: &[RenderWaterVolumeDesc] = if include_water_volumes {
            &snapshot.water_volumes
        } else {
            &[]
        };
        let mut bind_group_dirty = false;
        let max_dim = device.limits().max_texture_dimension_2d;

        // 1. Incremental textures (reclaim removed handles first)
        let active_tex_handles: HashSet<u32> =
            snapshot.textures.iter().map(|t| t.handle.0).collect();
        let mut removed_tex_slots = Vec::new();
        self.texture_slots.retain(|handle, &mut (slot, _)| {
            if active_tex_handles.contains(handle) {
                true
            } else {
                removed_tex_slots.push(slot);
                false
            }
        });
        if !removed_tex_slots.is_empty() {
            let still_used_slots: HashSet<u32> =
                self.texture_slots.values().map(|&(s, _)| s).collect();
            for slot in removed_tex_slots {
                if slot >= 2 && !still_used_slots.contains(&slot) {
                    self.texture_views[slot as usize] = material_gpu.white_view().clone();
                    self.free_texture_slots.insert(slot);
                    bind_group_dirty = true;
                }
            }
        }

        let mut uploaded_textures = 0u32;
        let mut changed_tex_slots = Vec::new();
        for tex in &snapshot.textures {
            if tex.width == 0
                || tex.height == 0
                || tex.width > max_dim
                || tex.height > max_dim
                || (tex.width as usize)
                    .checked_mul(tex.height as usize)
                    .and_then(|p| p.checked_mul(4))
                    != Some(tex.rgba.len())
            {
                return Err(RenderError::Geometry("invalid snapshot texture dimensions or RGBA length"));
            }
            let existing = self.texture_slots.get(&tex.handle.0).copied();
            if existing.is_some_and(|(_, gen_val)| gen_val == tex.generation) {
                continue;
            }
            let format = if tex.srgb {
                wgpu::TextureFormat::Rgba8UnormSrgb
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            };
            let mip_lock = if tex.srgb {
                material_gpu.srgb_mips()
            } else {
                material_gpu.linear_mips()
            };
            let view = upload_rgba_texture_view(
                device,
                queue,
                mip_lock,
                crate::RgbaMap {
                    width: tex.width,
                    height: tex.height,
                    rgba: &tex.rgba,
                },
                format,
            );
            let slot = if let Some((old_slot, _)) = existing {
                self.texture_views[old_slot as usize] = view;
                old_slot
            } else if let Some(free_slot) = self.free_texture_slots.pop_first() {
                self.texture_views[free_slot as usize] = view;
                free_slot
            } else if (self.texture_views.len() as u32) < MAX_BINDLESS_TEXTURES {
                let s = self.texture_views.len() as u32;
                self.texture_views.push(view);
                s
            } else {
                // Clamp gracefully into last slot if >1022 simultaneously active
                let s = MAX_BINDLESS_TEXTURES - 1;
                self.texture_views[s as usize] = view;
                s
            };
            self.texture_slots.insert(tex.handle.0, (slot, tex.generation));
            changed_tex_slots.push(slot);
            uploaded_textures += 1;
            bind_group_dirty = true;
        }

        // 2. Incremental meshes (+ water volume procedural quads)
        let water_hash = compute_water_hash(water_volumes);
        let mesh_keys: Vec<(u32, u64)> = snapshot
            .meshes
            .iter()
            .map(|m| (m.handle.0, m.generation))
            .collect();
        let rebuilt_geometry =
            mesh_keys != self.cached_mesh_keys || water_hash != self.water_hash;
        if rebuilt_geometry {
            self.cpu_vertices.clear();
            self.cpu_indices.clear();
            self.mesh_slots.clear();
            self.water_mesh_ranges.clear();

            for m in &snapshot.meshes {
                if m.indices.is_empty()
                    || m.indices.len() % 3 != 0
                    || m.indices.iter().any(|&i| i as usize >= m.vertices.len())
                {
                    return Err(RenderError::Geometry("invalid snapshot mesh indices"));
                }
                let base_vertex = self.cpu_vertices.len() as i32;
                let idx_start = self.cpu_indices.len() as u32;
                let (center, radius) = compute_sphere(&m.vertices);
                for (vi, v) in m.vertices.iter().enumerate() {
                    let uv = m.texcoords.get(vi).copied().unwrap_or([0.0, 0.0]);
                    let tangent = m.tangents.get(vi).copied().unwrap_or([0.0; 4]);
                    self.cpu_vertices.push(DrawVertex {
                        vertex: *v,
                        uv,
                        tangent,
                    });
                }
                self.cpu_indices.extend_from_slice(&m.indices);
                let idx_end = self.cpu_indices.len() as u32;
                self.mesh_slots.insert(
                    m.handle.0,
                    MeshSlotRange {
                        base_vertex,
                        indices: idx_start..idx_end,
                        emission: m.emission,
                        bounds_center: center,
                        bounds_radius: radius,
                    },
                );
            }

            // Append water volume surface quads
            for w in water_volumes {
                let y = w.bounds_max[1];
                let x0 = w.bounds_min[0];
                let x1 = w.bounds_max[0];
                let z0 = w.bounds_min[2];
                let z1 = w.bounds_max[2];
                let n = [0.0, 1.0, 0.0];
                let verts = [
                    Vertex { position: [x0, y, z0], normal: n },
                    Vertex { position: [x0, y, z1], normal: n },
                    Vertex { position: [x1, y, z1], normal: n },
                    Vertex { position: [x1, y, z0], normal: n },
                ];
                let base_vertex = self.cpu_vertices.len() as i32;
                let idx_start = self.cpu_indices.len() as u32;
                let (center, radius) = compute_sphere(&verts);
                let uvs = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
                for (v, uv) in verts.into_iter().zip(uvs) {
                    self.cpu_vertices.push(DrawVertex {
                        vertex: v,
                        uv,
                        tangent: [1.0, 0.0, 0.0, 1.0],
                    });
                }
                self.cpu_indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                let idx_end = self.cpu_indices.len() as u32;
                self.water_mesh_ranges.insert(
                    w.entity_id,
                    MeshSlotRange {
                        base_vertex,
                        indices: idx_start..idx_end,
                        emission: [0.0; 3],
                        bounds_center: center,
                        bounds_radius: radius,
                    },
                );
            }

            if !self.cpu_vertices.is_empty() && !self.cpu_indices.is_empty() {
                let v_bytes = cast_slice::<DrawVertex, u8>(&self.cpu_vertices);
                let i_bytes = cast_slice::<u32, u8>(&self.cpu_indices);
                if v_bytes.len() as u64 > self.vertex_bytes {
                    self.vertex_buf =
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("aether-bindless-vertices"),
                            contents: v_bytes,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        });
                    self.vertex_bytes = v_bytes.len() as u64;
                } else {
                    queue.write_buffer(&self.vertex_buf, 0, v_bytes);
                }
                if i_bytes.len() as u64 > self.index_bytes {
                    self.index_buf =
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("aether-bindless-indices"),
                            contents: i_bytes,
                            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        });
                    self.index_bytes = i_bytes.len() as u64;
                } else {
                    queue.write_buffer(&self.index_buf, 0, i_bytes);
                }
            }
            self.cached_mesh_keys = mesh_keys;
            self.water_hash = water_hash;
        }

        // 3. Incremental materials (+ synthetic water volume materials)
        let active_mat_handles: HashSet<u32> =
            snapshot.materials.iter().map(|m| m.handle.0).collect();
        self.material_slots.retain(|handle, meta| {
            if active_mat_handles.contains(handle) {
                true
            } else {
                self.fallback_materials.remove(&meta.slot);
                self.free_material_slots.insert(meta.slot);
                false
            }
        });
        while self.next_material_slot > 1
            && self.free_material_slots.remove(&(self.next_material_slot - 1))
        {
            self.next_material_slot -= 1;
        }

        let mut seen_new_mats = HashSet::new();
        for mat in &snapshot.materials {
            if !self.material_slots.contains_key(&mat.handle.0) {
                seen_new_mats.insert(mat.handle.0);
            }
        }
        let new_mat_count = seen_new_mats.len();
        let reused_from_free = new_mat_count.min(self.free_material_slots.len());
        let appended_mats = new_mat_count - reused_from_free;
        let needed_mats =
            self.next_material_slot as usize + appended_mats + water_volumes.len();

        let mut materials_reallocated = false;
        if needed_mats > self.material_capacity as usize {
            let new_cap = (needed_mats as u32).next_power_of_two().max(64);
            let new_buf_data = vec![BindlessMaterialGpu::default(); new_cap as usize];
            self.materials_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-bindless-materials"),
                contents: cast_slice(&new_buf_data),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            });
            self.material_capacity = new_cap;
            bind_group_dirty = true;
            materials_reallocated = true;
        }

        let mut updated_materials = 0u32;
        for mat in &snapshot.materials {
            let base_slot = mat
                .base_color_tex
                .and_then(|h| self.texture_slots.get(&h.0).map(|&(s, _)| s))
                .unwrap_or(0);
            let mr_slot = mat
                .metallic_roughness_tex
                .and_then(|h| self.texture_slots.get(&h.0).map(|&(s, _)| s))
                .unwrap_or(0);
            let em_slot = mat
                .emissive_tex
                .and_then(|h| self.texture_slots.get(&h.0).map(|&(s, _)| s))
                .unwrap_or(0);
            let norm_slot = mat
                .normal_tex
                .and_then(|h| self.texture_slots.get(&h.0).map(|&(s, _)| s))
                .unwrap_or(1);
            let tex_slots = [base_slot, mr_slot, em_slot, norm_slot];

            let existing = self.material_slots.get(&mat.handle.0).cloned();
            let same = !materials_reallocated
                && existing.as_ref().is_some_and(|e| {
                    e.generation == mat.generation
                        && e.tex_slots == tex_slots
                        && !changed_tex_slots.iter().any(|s| tex_slots.contains(s))
                });
            if same {
                continue;
            }
            let slot = if let Some(e) = existing {
                e.slot
            } else if let Some(free_slot) = self.free_material_slots.pop_first() {
                free_slot
            } else {
                let s = self.next_material_slot;
                self.next_material_slot += 1;
                s
            };
            let packed_u = pack_material_uniforms(
                mat.normal_scale,
                mat.alpha_cutoff,
                mat.double_sided,
                mat.alpha_blend,
                mat.extras,
            );
            let gpu_mat = BindlessMaterialGpu {
                base_color_metallic: [
                    mat.base_color_factor[0],
                    mat.base_color_factor[1],
                    mat.base_color_factor[2],
                    mat.metallic.clamp(0.0, 1.0),
                ],
                emissive_roughness: [
                    mat.emissive_factor[0],
                    mat.emissive_factor[1],
                    mat.emissive_factor[2],
                    mat.roughness.clamp(0.04, 1.0),
                ],
                normal_alpha_flags: packed_u.normal_alpha,
                tex_indices: tex_slots,
                sss_color_strength: packed_u.sss_color_strength,
                coat_ior_aniso: packed_u.coat_ior_aniso,
                hair_params: packed_u.hair_params,
                water_params: packed_u.water_params,
            };
            let offset = u64::from(slot) * std::mem::size_of::<BindlessMaterialGpu>() as u64;
            queue.write_buffer(&self.materials_buf, offset, bytes_of(&gpu_mat));

            if !self.hardware_bindless {
                let views = [
                    &self.texture_views[base_slot as usize],
                    &self.texture_views[mr_slot as usize],
                    &self.texture_views[em_slot as usize],
                    &self.texture_views[norm_slot as usize],
                ];
                let bg = Arc::new(material_gpu.bind_views_with_uniforms(device, views, &packed_u));
                self.fallback_materials.insert(
                    slot,
                    FallbackMaterialCache { bind_group: bg },
                );
            }

            self.material_slots.insert(
                mat.handle.0,
                MaterialMeta {
                    slot,
                    generation: mat.generation,
                    double_sided: mat.double_sided,
                    alpha_blend: mat.alpha_blend,
                    alpha_cutoff: mat.alpha_cutoff,
                    base_color_factor: [
                        mat.base_color_factor[0],
                        mat.base_color_factor[1],
                        mat.base_color_factor[2],
                    ],
                    emissive_factor: mat.emissive_factor,
                    metallic: mat.metallic.clamp(0.0, 1.0),
                    roughness: mat.roughness.clamp(0.04, 1.0),
                    tex_slots,
                },
            );
            updated_materials += 1;
        }

        // Handle synthetic water materials strictly after all regular material slots
        let water_mat_base_slot = self.next_material_slot;
        let new_water_range =
            water_mat_base_slot..(water_mat_base_slot + water_volumes.len() as u32);
        let water_mat_slot_shifted =
            !water_volumes.is_empty() && self.last_water_mat_base != water_mat_base_slot;
        let old_water_range = self.last_water_mat_range.clone();
        if !water_volumes.is_empty() {
            if rebuilt_geometry
                || materials_reallocated
                || self.last_water_mat_base != water_mat_base_slot
            {
                for (wi, w) in water_volumes.iter().enumerate() {
                    let slot = water_mat_base_slot + wi as u32;
                    let extras = MaterialExtras {
                        ior: w.ior.max(1.0),
                        clearcoat: 0.85,
                        clearcoat_roughness: 0.03,
                        water_strength: 1.0,
                        water_wave_scale: w.wave_scale,
                        water_wave_speed: w.wave_speed,
                        water_absorption: w.absorption,
                        ..MaterialExtras::default()
                    };
                    let packed_u = pack_material_uniforms(1.0, 0.0, true, true, extras);
                    let gpu_mat = BindlessMaterialGpu {
                        base_color_metallic: [w.color_tint[0], w.color_tint[1], w.color_tint[2], 0.0],
                        emissive_roughness: [0.0, 0.0, 0.0, 0.05],
                        normal_alpha_flags: packed_u.normal_alpha,
                        tex_indices: [0, 0, 0, 1],
                        sss_color_strength: packed_u.sss_color_strength,
                        coat_ior_aniso: packed_u.coat_ior_aniso,
                        hair_params: packed_u.hair_params,
                        water_params: packed_u.water_params,
                    };
                    let offset = u64::from(slot) * std::mem::size_of::<BindlessMaterialGpu>() as u64;
                    queue.write_buffer(&self.materials_buf, offset, bytes_of(&gpu_mat));
                    if !self.hardware_bindless {
                        let bg = Arc::new(material_gpu.bind_views_with_uniforms(
                            device,
                            [
                                &self.texture_views[0],
                                &self.texture_views[0],
                                &self.texture_views[0],
                                &self.texture_views[1],
                            ],
                            &packed_u,
                        ));
                        self.fallback_materials.insert(
                            slot,
                            FallbackMaterialCache { bind_group: bg },
                        );
                    }
                }
            }
            self.last_water_mat_base = water_mat_base_slot;
            self.last_water_mat_range = new_water_range.clone();
        } else {
            self.last_water_mat_base = 0;
            self.last_water_mat_range = 0..0;
        }
        for s in old_water_range {
            if s >= new_water_range.end {
                self.fallback_materials.remove(&s);
            }
        }

        // 4. Incremental entities
        let total_entities = snapshot.entities.len() + water_volumes.len();
        if total_entities > self.instance_capacity as usize {
            let new_cap = (total_entities as u32).next_power_of_two().max(256);
            self.instances_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-bindless-instances"),
                size: u64::from(new_cap) * std::mem::size_of::<BindlessInstanceGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.fallback_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-bindless-fallback-instances"),
                size: u64::from(new_cap) * std::mem::size_of::<InstanceGpu>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.fallback_prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-bindless-fallback-prior"),
                size: u64::from(new_cap) * std::mem::size_of::<FallbackPriorInstance>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.instance_capacity = new_cap;
            bind_group_dirty = true;
            // Force rewrite all entity slots into new buffers
            self.last_entity_ids.clear();
            self.entity_slot_map.clear();
        }

        let same_entity_order = !rebuilt_geometry
            && water_volumes.len() == self.water_count
            && snapshot.entities.len() == self.last_entity_ids.len()
            && snapshot
                .entities
                .iter()
                .zip(&self.last_entity_ids)
                .all(|(e, &id)| e.id == id);

        let mut updated_entities = 0u32;
        if same_entity_order {
            for (slot_idx, ent) in snapshot.entities.iter().enumerate() {
                let effective_visible = ent.visible && !hidden_entities.contains(&ent.id);
                let slot = slot_idx as u32;
                let prev_gen = self.entity_generations.get(&ent.id).copied();
                let mut mat_slot = 0u32;
                let mut mat_base_color_slot = 0u32;
                let mut mat_alpha_cutoff = 0.0f32;
                let mut mat_double_sided = false;
                let mut mat_alpha_blend = false;
                let mut mat_base = [1.0f32; 3];
                let mut mat_emissive = [0.0f32; 3];
                let mut mat_metallic = 0.0f32;
                let mut mat_roughness = 0.5f32;
                if let Some(meta) = self.material_slots.get(&ent.material.0) {
                    mat_slot = meta.slot;
                    mat_base_color_slot = meta.tex_slots[0];
                    mat_alpha_cutoff = meta.alpha_cutoff;
                    mat_double_sided = meta.double_sided;
                    mat_alpha_blend = meta.alpha_blend;
                    mat_base = meta.base_color_factor;
                    mat_emissive = meta.emissive_factor;
                    mat_metallic = meta.metallic;
                    mat_roughness = meta.roughness;
                }
                let mesh_range = self.mesh_slots.get(&ent.mesh.0).cloned();
                let (expected_bv, expected_indices) = mesh_range
                    .as_ref()
                    .map_or((0, 0..0), |m| (m.base_vertex, m.indices.clone()));
                let draw_changed = self.draws.get(slot_idx).is_none_or(|d| {
                    d.material_slot != mat_slot
                        || d.material_handle != ent.material.0
                        || d.base_color_slot != mat_base_color_slot
                        || (d.alpha_cutoff - mat_alpha_cutoff).abs() > 1e-6
                        || d.visible != effective_visible
                        || d.double_sided != mat_double_sided
                        || d.alpha_blend != mat_alpha_blend
                        || d.base_vertex != expected_bv
                        || d.indices != expected_indices
                        || bytes_of(&d.transform) != bytes_of(&ent.transform)
                        || updated_materials > 0
                });
                let prev_recorded = self.entity_prev_models.get(&ent.id).copied();
                let gpu_prev = self.entity_gpu_prev_models.get(&ent.id).copied();
                let needs_history_settle = gpu_prev
                    .is_some_and(|gp| bytes_of(&gp) != bytes_of(&ent.transform))
                    && ent.prev_transform.is_none();

                if prev_gen == Some(ent.generation)
                    && !draw_changed
                    && !needs_history_settle
                    && ent.prev_transform.is_none()
                {
                    continue;
                }

                let (prev_model, history_valid) = if let Some(p) = ent.prev_transform {
                    (p, 1u32)
                } else if let Some(p) = prev_recorded {
                    (p, 1u32)
                } else {
                    (ent.transform, 0u32)
                };
                let lo = ent.id as u32;
                let hi = (ent.id >> 32) as u32;
                let emission = mesh_range.as_ref().map_or([0.0; 3], |m| m.emission);
                let gpu_inst = BindlessInstanceGpu {
                    model: ent.transform,
                    prev_model,
                    entity_lo_hi_mat_flags: [lo, hi, mat_slot, history_valid],
                    emission_pad: [emission[0], emission[1], emission[2], 0.0],
                    weathering: self.entity_weathering.get(&ent.id).copied().unwrap_or([-1.0, 0.0, 0.0, 0.0]),
                };
                let byte_off =
                    u64::from(slot) * std::mem::size_of::<BindlessInstanceGpu>() as u64;
                queue.write_buffer(&self.instances_buf, byte_off, bytes_of(&gpu_inst));

                if !self.hardware_bindless {
                    let fb_inst = InstanceGpu {
                        model: ent.transform,
                        albedo_metallic: [mat_base[0], mat_base[1], mat_base[2], mat_metallic],
                        roughness_pad: [
                            mat_roughness,
                            emission[0] + mat_emissive[0],
                            emission[1] + mat_emissive[1],
                            emission[2] + mat_emissive[2],
                        ],
                    };
                    let fb_off = u64::from(slot) * std::mem::size_of::<InstanceGpu>() as u64;
                    queue.write_buffer(&self.fallback_instance_buf, fb_off, bytes_of(&fb_inst));
                    let fb_prior = FallbackPriorInstance {
                        model: prev_model,
                        valid: if history_valid != 0 { 1.0 } else { 0.0 },
                    };
                    let fp_off =
                        u64::from(slot) * std::mem::size_of::<FallbackPriorInstance>() as u64;
                    queue.write_buffer(&self.fallback_prior_buf, fp_off, bytes_of(&fb_prior));
                }

                if let Some(d) = self.draws.get_mut(slot_idx) {
                    // Moved or shown/hidden draws invalidate caches keyed on draws_generation
                    // (e.g. weather roof occlusion), not only full rebuilds.
                    if d.transform != ent.transform || d.visible != effective_visible {
                        self.draws_generation = self.draws_generation.wrapping_add(1);
                    }
                    d.transform = ent.transform;
                    if let Some(m_range) = mesh_range {
                        d.base_vertex = m_range.base_vertex;
                        d.indices = m_range.indices;
                        d.bounds_center = m_range.bounds_center;
                        d.bounds_radius = m_range.bounds_radius;
                        d.emission = m_range.emission;
                    } else {
                        d.base_vertex = 0;
                        d.indices = 0..0;
                        d.bounds_center = [0.0; 3];
                        d.bounds_radius = 0.0;
                        d.emission = [0.0; 3];
                    }
                    d.material_slot = mat_slot;
                    d.material_handle = ent.material.0;
                    d.base_color_slot = mat_base_color_slot;
                    d.alpha_cutoff = mat_alpha_cutoff;
                    d.visible = effective_visible;
                    d.double_sided = mat_double_sided;
                    d.alpha_blend = mat_alpha_blend;
                }
                self.pending_motion_settle.remove(&ent.id);
                self.entity_generations.insert(ent.id, ent.generation);
                self.entity_prev_models.insert(ent.id, ent.transform);
                self.entity_gpu_prev_models.insert(ent.id, prev_model);
                updated_entities += 1;
            }
            if water_mat_slot_shifted {
                for (wi, w) in water_volumes.iter().enumerate() {
                    let slot = (snapshot.entities.len() + wi) as u32;
                    let mat_slot = water_mat_base_slot + wi as u32;
                    if let Some(d) = self.draws.get_mut(slot as usize) {
                        if d.material_slot != mat_slot {
                            d.material_slot = mat_slot;
                            let lo = w.entity_id as u32;
                            let hi = (w.entity_id >> 32) as u32;
                            let gpu_inst = BindlessInstanceGpu {
                                model: d.transform,
                                prev_model: d.transform,
                                entity_lo_hi_mat_flags: [lo, hi, mat_slot, 0],
                                emission_pad: [0.0; 4],
                                weathering: [-1.0, 0.0, 0.0, 0.0],
                            };
                            let byte_off =
                                u64::from(slot) * std::mem::size_of::<BindlessInstanceGpu>() as u64;
                            queue.write_buffer(&self.instances_buf, byte_off, bytes_of(&gpu_inst));
                        }
                    }
                }
            }
        } else {
            let active_entity_ids: HashSet<RenderEntityId> =
                snapshot.entities.iter().map(|e| e.id).collect();
            self.entity_generations
                .retain(|id, _| active_entity_ids.contains(id));
            self.entity_prev_models
                .retain(|id, _| active_entity_ids.contains(id));
            self.entity_gpu_prev_models
                .retain(|id, _| active_entity_ids.contains(id));
            self.entity_weathering
                .retain(|id, _| active_entity_ids.contains(id));
            self.draws.clear();
            self.entity_draw_slots.clear();
            self.entity_slot_map.clear();
            self.pending_motion_settle.clear();
            self.draws_generation = self.draws_generation.wrapping_add(1);
            self.gpu_instances_scratch.clear();
            self.fallback_instances_scratch.clear();
            self.fallback_prior_scratch.clear();
            self.last_entity_ids.clear();

            for (slot_idx, ent) in snapshot.entities.iter().enumerate() {
                let effective_visible = ent.visible && !hidden_entities.contains(&ent.id);
                let slot = slot_idx as u32;
                let mut mat_slot = 0u32;
                let mut mat_base_color_slot = 0u32;
                let mut mat_alpha_cutoff = 0.0f32;
                let mut mat_double_sided = false;
                let mut mat_alpha_blend = false;
                let mut mat_base = [1.0f32; 3];
                let mut mat_emissive = [0.0f32; 3];
                let mut mat_metallic = 0.0f32;
                let mut mat_roughness = 0.5f32;
                if let Some(meta) = self.material_slots.get(&ent.material.0) {
                    mat_slot = meta.slot;
                    mat_base_color_slot = meta.tex_slots[0];
                    mat_alpha_cutoff = meta.alpha_cutoff;
                    mat_double_sided = meta.double_sided;
                    mat_alpha_blend = meta.alpha_blend;
                    mat_base = meta.base_color_factor;
                    mat_emissive = meta.emissive_factor;
                    mat_metallic = meta.metallic;
                    mat_roughness = meta.roughness;
                }
                let mesh_range = self.mesh_slots.get(&ent.mesh.0).cloned();
                let (prev_model, history_valid) = if let Some(p) = ent.prev_transform {
                    (p, 1u32)
                } else if let Some(&p) = self.entity_prev_models.get(&ent.id) {
                    (p, 1u32)
                } else {
                    (ent.transform, 0u32)
                };
                let lo = ent.id as u32;
                let hi = (ent.id >> 32) as u32;
                let emission = mesh_range.as_ref().map_or([0.0; 3], |m| m.emission);
                self.gpu_instances_scratch.push(BindlessInstanceGpu {
                    model: ent.transform,
                    prev_model,
                    entity_lo_hi_mat_flags: [lo, hi, mat_slot, history_valid],
                    emission_pad: [emission[0], emission[1], emission[2], 0.0],
                    weathering: self.entity_weathering.get(&ent.id).copied().unwrap_or([-1.0, 0.0, 0.0, 0.0]),
                });
                if !self.hardware_bindless {
                    self.fallback_instances_scratch.push(InstanceGpu {
                        model: ent.transform,
                        albedo_metallic: [mat_base[0], mat_base[1], mat_base[2], mat_metallic],
                        roughness_pad: [
                            mat_roughness,
                            emission[0] + mat_emissive[0],
                            emission[1] + mat_emissive[1],
                            emission[2] + mat_emissive[2],
                        ],
                    });
                    self.fallback_prior_scratch.push(FallbackPriorInstance {
                        model: prev_model,
                        valid: if history_valid != 0 { 1.0 } else { 0.0 },
                    });
                }
                let (base_vertex, indices, bounds_center, bounds_radius) =
                    if let Some(m_range) = mesh_range {
                        (
                            m_range.base_vertex,
                            m_range.indices,
                            m_range.bounds_center,
                            m_range.bounds_radius,
                        )
                    } else {
                        (0, 0..0, [0.0; 3], 0.0)
                    };
                self.draws.push(BindlessDrawItem {
                    entity_id: ent.id,
                    transform: ent.transform,
                    base_vertex,
                    indices,
                    instance_slot: slot,
                    material_slot: mat_slot,
                    material_handle: ent.material.0,
                    base_color_slot: mat_base_color_slot,
                    alpha_cutoff: mat_alpha_cutoff,
                    visible: effective_visible,
                    double_sided: mat_double_sided,
                    alpha_blend: mat_alpha_blend,
                    bounds_center,
                    bounds_radius,
                    emission,
                });
                self.entity_draw_slots.entry(ent.id).or_default().push(slot);
                self.entity_slot_map.insert(ent.id, slot_idx);
                self.last_entity_ids.push(ent.id);
                self.entity_generations.insert(ent.id, ent.generation);
                self.entity_prev_models.insert(ent.id, ent.transform);
                self.entity_gpu_prev_models.insert(ent.id, prev_model);
                updated_entities += 1;
            }

            // Append water volumes as draws
            for (wi, w) in water_volumes.iter().enumerate() {
                let slot = (snapshot.entities.len() + wi) as u32;
                let mat_slot = water_mat_base_slot + wi as u32;
                let ident = glam::Mat4::IDENTITY.to_cols_array_2d();
                let lo = w.entity_id as u32;
                let hi = (w.entity_id >> 32) as u32;
                self.gpu_instances_scratch.push(BindlessInstanceGpu {
                    model: ident,
                    prev_model: ident,
                    entity_lo_hi_mat_flags: [lo, hi, mat_slot, 0],
                    emission_pad: [0.0; 4],
                    weathering: [-1.0, 0.0, 0.0, 0.0],
                });
                if !self.hardware_bindless {
                    self.fallback_instances_scratch.push(InstanceGpu {
                        model: ident,
                        albedo_metallic: [w.color_tint[0], w.color_tint[1], w.color_tint[2], 0.0],
                        roughness_pad: [0.05, 0.0, 0.0, 0.0],
                    });
                    self.fallback_prior_scratch.push(FallbackPriorInstance {
                        model: ident,
                        valid: 0.0,
                    });
                }
                if let Some(m_range) = self.water_mesh_ranges.get(&w.entity_id).cloned() {
                    self.draws.push(BindlessDrawItem {
                        entity_id: w.entity_id,
                        transform: ident,
                        base_vertex: m_range.base_vertex,
                        indices: m_range.indices,
                        instance_slot: slot,
                        material_slot: mat_slot,
                        material_handle: 0,
                        base_color_slot: 0,
                        alpha_cutoff: 0.0,
                        visible: true,
                        double_sided: true,
                        alpha_blend: true,
                        bounds_center: m_range.bounds_center,
                        bounds_radius: m_range.bounds_radius,
                        emission: [0.0; 3],
                    });
                }
            }
            self.water_count = water_volumes.len();

            if !self.gpu_instances_scratch.is_empty() {
                queue.write_buffer(
                    &self.instances_buf,
                    0,
                    cast_slice(&self.gpu_instances_scratch),
                );
                if !self.hardware_bindless {
                    queue.write_buffer(
                        &self.fallback_instance_buf,
                        0,
                        cast_slice(&self.fallback_instances_scratch),
                    );
                    queue.write_buffer(
                        &self.fallback_prior_buf,
                        0,
                        cast_slice(&self.fallback_prior_scratch),
                    );
                }
            }
        }

        if self.hardware_bindless && bind_group_dirty {
            if let Some(bgl) = &self.bind_group_layout {
                self.bind_group = Some(Self::create_bind_group(
                    device,
                    bgl,
                    &self.texture_views,
                    material_gpu.white_view(),
                    material_gpu.sampler(),
                    &self.materials_buf,
                    &self.instances_buf,
                ));
            }
        }

        Ok(BindlessSyncStats {
            bindless_active: self.hardware_bindless,
            entity_count: snapshot.entities.len() as u32,
            material_count: snapshot.materials.len() as u32,
            texture_count: snapshot.textures.len() as u32,
            updated_entities,
            updated_materials,
            uploaded_textures,
            rebuilt_geometry,
        })
    }

    fn write_entity_slot_gpu(
        &self,
        queue: &wgpu::Queue,
        draw: &BindlessDrawItem,
        entity_id: RenderEntityId,
        transform: [[f32; 4]; 4],
        prev_model: [[f32; 4]; 4],
        history_valid: u32,
    ) {
        let slot = draw.instance_slot;
        let mat_slot = draw.material_slot;
        let lo = entity_id as u32;
        let hi = (entity_id >> 32) as u32;
        let emission = draw.emission;
        let weathering = self
            .entity_weathering
            .get(&entity_id)
            .copied()
            .unwrap_or([-1.0, 0.0, 0.0, 0.0]);
        let gpu_inst = BindlessInstanceGpu {
            model: transform,
            prev_model,
            entity_lo_hi_mat_flags: [lo, hi, mat_slot, history_valid],
            emission_pad: [emission[0], emission[1], emission[2], 0.0],
            weathering,
        };
        let byte_off = u64::from(slot) * std::mem::size_of::<BindlessInstanceGpu>() as u64;
        queue.write_buffer(&self.instances_buf, byte_off, bytes_of(&gpu_inst));

        if !self.hardware_bindless {
            let (mat_base, mat_emissive, mat_metallic, mat_roughness) = self
                .material_slots
                .get(&draw.material_handle)
                .map_or(([1.0; 3], [0.0; 3], 0.0, 0.5), |m| {
                    (
                        m.base_color_factor,
                        m.emissive_factor,
                        m.metallic,
                        m.roughness,
                    )
                });
            let fb_inst = InstanceGpu {
                model: transform,
                albedo_metallic: [mat_base[0], mat_base[1], mat_base[2], mat_metallic],
                roughness_pad: [
                    mat_roughness,
                    emission[0] + mat_emissive[0],
                    emission[1] + mat_emissive[1],
                    emission[2] + mat_emissive[2],
                ],
            };
            let fb_off = u64::from(slot) * std::mem::size_of::<InstanceGpu>() as u64;
            queue.write_buffer(&self.fallback_instance_buf, fb_off, bytes_of(&fb_inst));
            let fb_prior = FallbackPriorInstance {
                model: prev_model,
                valid: if history_valid != 0 { 1.0 } else { 0.0 },
            };
            let fp_off = u64::from(slot) * std::mem::size_of::<FallbackPriorInstance>() as u64;
            queue.write_buffer(&self.fallback_prior_buf, fp_off, bytes_of(&fb_prior));
        }
    }

    /// Update a single entity's world transform and visibility in place in O(1) without
    /// rebuilding static geometry or scanning the scene snapshot.
    ///
    /// Multiple calls for the same entity before the next frame submit preserve the
    /// last-rendered model matrix as `prev_model` so TAA motion vectors reflect the full
    /// inter-frame delta rather than being clobbered by intermediate updates.
    pub fn update_entity_transform(
        &mut self,
        queue: &wgpu::Queue,
        entity_id: RenderEntityId,
        transform: [[f32; 4]; 4],
        visible: bool,
        hidden: bool,
    ) -> bool {
        let Some(&slot_idx) = self.entity_slot_map.get(&entity_id) else {
            return false;
        };
        let Some(draw) = self.draws.get(slot_idx) else {
            return false;
        };
        // `entity_prev_models` always stores the last-rendered model matrix (updated only
        // on full sync or inside `settle_motion_history` after frame submit).
        let (prev_model, history_valid) =
            if let Some(&prev) = self.entity_prev_models.get(&entity_id) {
                (prev, 1u32)
            } else {
                (transform, 0u32)
            };
        self.write_entity_slot_gpu(queue, draw, entity_id, transform, prev_model, history_valid);

        let effective_visible = visible && !hidden;
        if let Some(draw_mut) = self.draws.get_mut(slot_idx) {
            if draw_mut.transform != transform || draw_mut.visible != effective_visible {
                self.draws_generation = self.draws_generation.wrapping_add(1);
            }
            draw_mut.transform = transform;
            draw_mut.visible = effective_visible;
        }
        // Invalidate cached snapshot generation for this entity so a subsequent
        // `sync_filtered` with an older generation never skips updating this slot.
        self.entity_generations.remove(&entity_id);
        self.entity_gpu_prev_models.insert(entity_id, prev_model);
        if bytes_of(&prev_model) != bytes_of(&transform) {
            self.pending_motion_settle.insert(entity_id);
        } else {
            self.pending_motion_settle.remove(&entity_id);
        }
        true
    }

    /// Settle GPU `prev_model` history to `model` for entities moved via `update_entity_transform`
    /// once the frame that consumed their motion vector has been submitted.
    pub fn settle_motion_history(&mut self, queue: &wgpu::Queue) {
        if self.pending_motion_settle.is_empty() {
            return;
        }
        let dirty = std::mem::take(&mut self.pending_motion_settle);
        for entity_id in dirty {
            let Some(&slot_idx) = self.entity_slot_map.get(&entity_id) else {
                continue;
            };
            let Some(draw) = self.draws.get(slot_idx) else {
                continue;
            };
            let cur = draw.transform;
            self.entity_prev_models.insert(entity_id, cur);
            if self
                .entity_gpu_prev_models
                .get(&entity_id)
                .is_some_and(|gp| bytes_of(gp) == bytes_of(&cur))
            {
                continue;
            }
            self.write_entity_slot_gpu(queue, draw, entity_id, cur, cur, 1);
            self.entity_gpu_prev_models.insert(entity_id, cur);
        }
    }

    #[cfg(test)]
    pub(crate) fn debug_entity_transform(&self, entity_id: RenderEntityId) -> Option<[[f32; 4]; 4]> {
        let &slot_idx = self.entity_slot_map.get(&entity_id)?;
        self.draws.get(slot_idx).map(|d| d.transform)
    }

    #[cfg(test)]
    pub(crate) fn debug_entity_gpu_prev_model(&self, entity_id: RenderEntityId) -> Option<[[f32; 4]; 4]> {
        self.entity_gpu_prev_models.get(&entity_id).copied()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_bindless_pass<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        frame_bg: &'a wgpu::BindGroup,
        env_bg: &'a wgpu::BindGroup,
        ray_shadows_bg: Option<&'a wgpu::BindGroup>,
        use_mrt: bool,
    ) {
        if !self.hardware_bindless || self.draws.is_empty() {
            return;
        }
        let Some(bg) = &self.bind_group else {
            return;
        };
        let pipes = if use_mrt {
            self.mrt_pipelines.as_ref().or(self.pipelines.as_ref())
        } else {
            self.pipelines.as_ref()
        };
        let Some(pipes) = pipes else {
            return;
        };

        // Bind @group(0..3) ONCE for the entire pass — zero per-draw material bind group churn!
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, bg, &[]);
        pass.set_bind_group(2, env_bg, &[]);
        if let Some(rs_bg) = ray_shadows_bg {
            pass.set_bind_group(3, rs_bg, &[]);
        }
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);

        // Bucket 1: opaque front-culled
        let mut bound_pipe = false;
        let mut has_ds = false;
        let mut has_blend = false;
        for d in &self.draws {
            if !d.visible || d.indices.is_empty() {
                continue;
            }
            if d.alpha_blend {
                has_blend = true;
                continue;
            }
            if d.double_sided {
                has_ds = true;
                continue;
            }
            if !bound_pipe {
                pass.set_pipeline(&pipes.pipeline);
                bound_pipe = true;
            }
            pass.draw_indexed(
                d.indices.clone(),
                d.base_vertex,
                d.instance_slot..d.instance_slot + 1,
            );
        }
        // Bucket 2: opaque double-sided
        if has_ds {
            pass.set_pipeline(&pipes.pipeline_double_sided);
            for d in &self.draws {
                if !d.visible || d.indices.is_empty() || d.alpha_blend || !d.double_sided {
                    continue;
                }
                pass.draw_indexed(
                    d.indices.clone(),
                    d.base_vertex,
                    d.instance_slot..d.instance_slot + 1,
                );
            }
        }
        // Bucket 3: alpha-blended
        if has_blend {
            pass.set_pipeline(&pipes.pipeline_blend);
            for d in &self.draws {
                if !d.visible || d.indices.is_empty() || !d.alpha_blend {
                    continue;
                }
                pass.draw_indexed(
                    d.indices.clone(),
                    d.base_vertex,
                    d.instance_slot..d.instance_slot + 1,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_fallback_pass<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        material_gpu: &'a MaterialGpu,
        pipe_main: &'a wgpu::RenderPipeline,
        pipe_ds: &'a wgpu::RenderPipeline,
        pipe_blend: &'a wgpu::RenderPipeline,
        temporal: bool,
    ) {
        if self.draws.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.set_vertex_buffer(1, self.fallback_instance_buf.slice(..));
        if temporal {
            pass.set_vertex_buffer(2, self.fallback_prior_buf.slice(..));
        }
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);

        let mut current_ds: Option<bool> = None;
        let mut last_mat: Option<u32> = None;
        let mut has_blend = false;
        for d in &self.draws {
            if !d.visible || d.indices.is_empty() {
                continue;
            }
            if d.alpha_blend {
                has_blend = true;
                continue;
            }
            if current_ds != Some(d.double_sided) {
                pass.set_pipeline(if d.double_sided { pipe_ds } else { pipe_main });
                current_ds = Some(d.double_sided);
            }
            if last_mat != Some(d.material_slot) {
                pass.set_bind_group(1, self.fallback_material(d.material_slot, material_gpu), &[]);
                last_mat = Some(d.material_slot);
            }
            pass.draw_indexed(
                d.indices.clone(),
                d.base_vertex,
                d.instance_slot..d.instance_slot + 1,
            );
        }
        if has_blend {
            pass.set_pipeline(pipe_blend);
            for d in &self.draws {
                if !d.visible || d.indices.is_empty() || !d.alpha_blend {
                    continue;
                }
                if last_mat != Some(d.material_slot) {
                    pass.set_bind_group(
                        1,
                        self.fallback_material(d.material_slot, material_gpu),
                        &[],
                    );
                    last_mat = Some(d.material_slot);
                }
                pass.draw_indexed(
                    d.indices.clone(),
                    d.base_vertex,
                    d.instance_slot..d.instance_slot + 1,
                );
            }
        }
    }

    pub fn get_texture_view(&self, handle: RenderTextureHandle) -> Option<wgpu::TextureView> {
        let (slot, _) = self.texture_slots.get(&handle.0).copied()?;
        self.texture_views.get(slot as usize).cloned()
    }
}

fn compute_water_hash(water_volumes: &[RenderWaterVolumeDesc]) -> u64 {
    let mut water_hasher = DefaultHasher::new();
    water_volumes.len().hash(&mut water_hasher);
    for w in water_volumes {
        w.entity_id.hash(&mut water_hasher);
        for f in w.bounds_min.iter().chain(w.bounds_max.iter()) {
            f.to_bits().hash(&mut water_hasher);
        }
        w.wave_scale.to_bits().hash(&mut water_hasher);
        w.wave_speed.to_bits().hash(&mut water_hasher);
        w.absorption.to_bits().hash(&mut water_hasher);
        w.ior.to_bits().hash(&mut water_hasher);
        for f in &w.color_tint {
            f.to_bits().hash(&mut water_hasher);
        }
    }
    water_hasher.finish()
}

fn compute_sphere(vertices: &[Vertex]) -> ([f32; 3], f32) {
    if vertices.is_empty() {
        return ([0.0; 3], 0.0);
    }
    let mut mn = glam::Vec3::splat(f32::INFINITY);
    let mut mx = glam::Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        let p = glam::Vec3::from_array(v.position);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    let center = (mn + mx) * 0.5;
    let mut max_r2 = 0.0f32;
    for v in vertices {
        max_r2 = max_r2.max(glam::Vec3::from_array(v.position).distance_squared(center));
    }
    (center.to_array(), max_r2.sqrt())
}

const BINDLESS_PBR_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

struct PointLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct PointLightBlock {
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
};

struct BindlessMaterialGpu {
    base_color_metallic: vec4<f32>,
    emissive_roughness: vec4<f32>,
    normal_alpha_flags: vec4<f32>,
    tex_indices: vec4<u32>,
    sss_color_strength: vec4<f32>,
    coat_ior_aniso: vec4<f32>,
    hair_params: vec4<f32>,
    water_params: vec4<f32>,
};

struct BindlessInstanceGpu {
    model: mat4x4<f32>,
    prev_model: mat4x4<f32>,
    entity_lo_hi_mat_flags: vec4<u32>,
    emission_pad: vec4<f32>,
    weathering: vec4<f32>,
};

struct EnvLightGpu {
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
};

struct EnvLightBlock {
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var bindless_textures: binding_array<texture_2d<f32>, 1024>;
@group(1) @binding(1) var bindless_sampler: sampler;
@group(1) @binding(2) var<storage, read> bindless_materials: array<BindlessMaterialGpu>;
@group(1) @binding(3) var<storage, read> bindless_instances: array<BindlessInstanceGpu>;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo_metallic: vec4<f32>,
    @location(3) roughness: f32,
    @location(4) previous_clip: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: f32,
    @location(6) @interpolate(flat) emission: vec3<f32>,
    @location(7) uv: vec2<f32>,
    @location(8) tangent: vec3<f32>,
    @location(9) @interpolate(flat) tangent_sign: f32,
    @location(10) @interpolate(flat) mat_idx: u32,
    @location(11) @interpolate(flat) weathering: vec4<f32>,
};

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct TemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

struct RestirFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) albedo_metallic: vec4<f32>,
};

struct RestirTemporalOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
    @location(4) albedo_metallic: vec4<f32>,
};

struct ShadeCoreOut {
    color: vec4<f32>,
    aux: vec4<f32>,
    hdr: vec4<f32>,
    motion: vec2<f32>,
    albedo_metallic: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance_idx: u32) -> VsOut {
    let inst = bindless_instances[instance_idx];
    let mat_idx = inst.entity_lo_hi_mat_flags.z;
    let mat = bindless_materials[mat_idx];
    let world = inst.model * vec4<f32>(in.position, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normalize((inst.model * vec4<f32>(in.normal, 0.0)).xyz);
    out.albedo_metallic = mat.base_color_metallic;
    out.roughness = mat.emissive_roughness.w;
    out.emission = inst.emission_pad.xyz + mat.emissive_roughness.rgb;
    out.uv = in.uv;
    out.tangent = (inst.model * vec4<f32>(in.tangent.xyz, 0.0)).xyz;
    out.tangent_sign = in.tangent.w;
    if in.tangent.w != 0.0 {
        let handedness = dot(cross(inst.model[0].xyz, inst.model[1].xyz), inst.model[2].xyz);
        out.tangent_sign *= sign(handedness);
    }
    out.previous_clip = frame.previous_view_proj * (inst.prev_model * vec4<f32>(in.position, 1.0));
    out.history_valid = select(0.0, 1.0, (inst.entity_lo_hi_mat_flags.w & 1u) != 0u);
    out.mat_idx = mat_idx;
    out.weathering = inst.weathering;
    return out;
}

const PI: f32 = 3.14159265359;

fn D_GGX(NoH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1e-7);
}

fn V_SmithGGXCorrelated(NoV: f32, NoL: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let ggx_v = NoL * sqrt(NoV * NoV * (1.0 - a2) + a2);
    let ggx_l = NoV * sqrt(NoL * NoL * (1.0 - a2) + a2);
    return 0.5 / max(ggx_v + ggx_l, 1e-7);
}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
}

fn panorama_direction(dir: vec3f) -> vec3f {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3f(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn world_from_panorama(dir: vec3f) -> vec3f {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3f(c * dir.x + s * dir.z, dir.y, -s * dir.x + c * dir.z);
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        let a = 2.51;
        let b = 0.03;
        let d = 2.43;
        let e = 0.59;
        let f = 0.14;
        return clamp((c * (a * c + b)) / (c * (d * c + e) + f), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

fn env_radiance(position: vec3f, geometric: vec3f, n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32, screen_xy: vec2f) -> vec3<f32> {
    let NoV = clamp(dot(n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(roughness, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let Ess = dfg.x + dfg.y;
    let Ems = max(1.0 - Ess, 0.0);
    let Favg = f0 + (vec3<f32>(1.0) - f0) / 21.0;
    let FmsEms = Ems * FssEss * Favg / max(vec3<f32>(1.0) - Favg * Ems, vec3<f32>(1.0e-4));
    let spec_brdf = FssEss + FmsEms;
    let kd = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - spec_brdf, vec3<f32>(0.0));

    if frame.environment.w != 0.0 {
        let irradiance = textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb;
        let refl_dir = reflect(-v, n);
        let smoothness = clamp(1.0 - roughness, 0.0, 1.0);
        let dom_dir = normalize(mix(n, refl_dir, smoothness * (sqrt(smoothness) + roughness)));
        let env_spec = textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(dom_dir), roughness * frame.environment.z).rgb;
        let sky = skylight_visibility(position, geometric, n, screen_xy);
        let spec_vis = specular_visibility(position, geometric, n, v, roughness, screen_xy);
        return (kd * irradiance * sky + spec_brdf * env_spec * spec_vis) * frame.ibl_sky.w;
    }

    let up = frame.ibl_sky.xyz;
    let down = frame.ibl_ground.xyz;
    let hemi = mix(down, up, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let spec_env = mix(down, up, r.y * 0.5 + 0.5);
    let spec_rad = spec_env * frame.ibl_sky.w * (1.0 - roughness * 0.85) * mix(0.35, 1.0, metallic);
    let diffuse_ibl = kd * hemi * frame.ibl_sky.w * skylight_visibility(position, geometric, n, screen_xy);
    let specular_ibl = spec_brdf * spec_rad * specular_visibility(position, geometric, n, v, roughness, screen_xy);
    return diffuse_ibl + specular_ibl;
}

fn eval_sss_contrib(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    sss_color: vec3<f32>,
    sss_strength: f32,
    wrap: f32,
) -> vec3<f32> {
    let w = clamp(wrap, 0.05, 0.95);
    let ndl_wrap = clamp((dot(n, l) + w) / ((1.0 + w) * (1.0 + w)), 0.0, 1.0);
    let scatter_wrap = sss_color * albedo * (ndl_wrap * 0.45 / PI);
    let h_back = normalize(l + n * (0.35 + 0.45 * w));
    let v_dot_back = pow(clamp(dot(v, -h_back), 0.0, 1.0), 3.0);
    let back_trans = sss_color * (v_dot_back * 0.65);
    return (scatter_wrap + back_trans) * sss_strength;
}

fn water_wave_height(xz: vec2<f32>, t: f32) -> f32 {
    let w1 = sin(xz.x * 1.9 + t * 1.7 + cos(xz.y * 1.4 - t * 1.2)) * 0.5;
    let w2 = sin(xz.y * 3.1 - t * 2.3 + sin(xz.x * 2.7 + t * 1.6)) * 0.3;
    let w3 = cos((xz.x + xz.y) * 5.2 + t * 3.1) * 0.15;
    return w1 + w2 + w3;
}

fn shade_core(
    in: VsOut,
    mat: BindlessMaterialGpu,
    front_facing: bool,
    base_sample: vec4<f32>,
    uv_dx: vec2<f32>,
    uv_dy: vec2<f32>,
) -> ShadeCoreOut {
    let mr = textureSampleGrad(bindless_textures[mat.tex_indices.y], bindless_sampler, in.uv, uv_dx, uv_dy);
    let emissive_sample = textureSampleGrad(bindless_textures[mat.tex_indices.z], bindless_sampler, in.uv, uv_dx, uv_dy);
    let encoded_normal = textureSampleGrad(bindless_textures[mat.tex_indices.w], bindless_sampler, in.uv, uv_dx, uv_dy).xyz;

    var geometric = normalize(in.normal);
    if !front_facing {
        geometric = -geometric;
    }
    var n = geometric;
    if in.tangent_sign != 0.0 {
        let t = in.tangent - geometric * dot(in.tangent, geometric);
        if dot(t, t) > 1.0e-12 {
            let tangent = normalize(t);
            let bitangent = cross(geometric, tangent) * in.tangent_sign;
            let local = encoded_normal * 2.0 - vec3f(1.0);
            let scale = mat.normal_alpha_flags.x;
            let divisor = max(1.0, abs(scale));
            let mapped = (tangent * local.x + bitangent * local.y) * (scale / divisor)
                + geometric * (local.z / divisor);
            if dot(mapped, mapped) > 1.0e-12 {
                n = normalize(mapped);
            }
        }
    }

    let water_str = mat.water_params.x;
    if water_str > 0.001 {
        let w_scale = mat.water_params.y;
        let w_t = frame.weather_params.x * mat.water_params.z;
        let p_xz = in.world_pos.xz * w_scale;
        let eps = 0.06;
        let h0 = water_wave_height(p_xz, w_t);
        let hx = water_wave_height(p_xz + vec2<f32>(eps, 0.0), w_t);
        let hz = water_wave_height(p_xz + vec2<f32>(0.0, eps), w_t);
        let ripple_n = normalize(vec3<f32>((h0 - hx) * 0.45, 1.0, (h0 - hz) * 0.45));
        n = normalize(mix(n, ripple_n, water_str * 0.85));
    }

    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 0.0);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);

    var albedo = in.albedo_metallic.xyz * base_sample.rgb;
    var metallic = clamp(in.albedo_metallic.w * mr.b, 0.0, 1.0);
    let base_roughness = max(in.roughness * mr.g, 0.04);
    var roughness = base_roughness;

    // WEATHER HOOK: regional + per-object wetness (negative weathering.x inherits global wetness; >=0 overrides for sheltered/exposed entities).
    let wetness = clamp(select(in.weathering.x, frame.weather_params.y, in.weathering.x < 0.0), 0.0, 1.0);
    let obj_corrosion = clamp(in.weathering.y, 0.0, 1.0);
    let obj_frost = clamp(in.weathering.z, 0.0, 1.0);
    let obj_dirt = clamp(in.weathering.w, 0.0, 1.0);
    var coat_strength = mat.coat_ior_aniso.x;
    var coat_roughness = max(mat.coat_ior_aniso.y, 0.02);
    if wetness > 0.001 {
        let up_wet = smoothstep(0.25, 0.82, n.y);
        let porous = 1.0 - metallic;
        // Porous surfaces darken when soaked; non-porous surfaces form a smooth specular film.
        albedo *= mix(1.0, mix(0.68, 0.54, up_wet), wetness * porous);
        let wet_target_r = mix(0.06, mix(0.22, 0.12, up_wet), porous);
        roughness = mix(roughness, wet_target_r, wetness * 0.85);
        // Subtle vertical rain streaks on side faces.
        let side_mask = (1.0 - abs(n.y)) * wetness;
        let streak = 0.5 + 0.5 * sin(in.world_pos.x * 11.0 + in.world_pos.z * 9.0) * sin(in.world_pos.y * 2.5 - frame.weather_params.x * 4.0);
        roughness = mix(roughness, 0.06, side_mask * streak * 0.45);
        coat_strength = max(coat_strength, wetness * mix(0.45, 0.90, up_wet));
        coat_roughness = min(coat_roughness, 0.03);

        // Low-spot puddle formation + concentric raindrop ripples on upward faces.
        if n.y > 0.65 && wetness > 0.35 {
            let up_p = smoothstep(0.65, 0.90, n.y);
            let pool_n = 0.5 + 0.5 * sin(in.world_pos.x * 0.65 + cos(in.world_pos.z * 0.55))
                * cos(in.world_pos.z * 0.72 - sin(in.world_pos.x * 0.45));
            let puddle_cov = clamp((wetness - 0.35) * 1.54, 0.0, 1.0);
            let p_thresh = mix(0.92, 0.05, puddle_cov);
            let puddle_mask = smoothstep(p_thresh - 0.12, p_thresh + 0.12, pool_n * 0.45 + puddle_cov * 0.85) * up_p;
            if puddle_mask > 0.005 {
                let w_t = frame.weather_params.x;
                let cell = in.world_pos.xz * 2.4;
                let d1 = fract(cell) - vec2<f32>(0.5);
                let dist1 = length(d1);
                let age1 = fract(w_t * 1.5 + fract(dot(floor(cell), vec2<f32>(0.3183, 0.7113))));
                let ring = cos((dist1 - age1 * 0.48) * 28.0) * exp(-abs(dist1 - age1 * 0.48) * 11.0) * (1.0 - age1);
                let g1 = (d1 / max(dist1, 1.0e-4)) * ring;
                n = normalize(mix(n, vec3<f32>(g1.x * 0.22, 1.0, g1.y * 0.22), puddle_mask * 0.85));
                roughness = mix(roughness, 0.03, puddle_mask);
                coat_strength = max(coat_strength, puddle_mask * 0.95);
            }
        }
    }
    if obj_corrosion > 0.001 {
        let rust_n = 0.55 + 0.45 * sin(in.world_pos.x * 6.3 + in.world_pos.y * 4.1) * cos(in.world_pos.z * 5.7);
        let c_mask = clamp(obj_corrosion * (0.65 + 0.55 * rust_n), 0.0, 1.0);
        albedo = mix(albedo, vec3<f32>(0.42, 0.22, 0.11), c_mask * 0.78);
        metallic = mix(metallic, 0.08, c_mask * 0.85);
        roughness = mix(roughness, 0.86, c_mask * 0.85);
    }
    if obj_dirt > 0.001 {
        albedo = mix(albedo, vec3<f32>(0.18, 0.14, 0.10), obj_dirt * 0.65);
        roughness = mix(roughness, 0.88, obj_dirt * 0.70);
    }
    let snow_cov = clamp(max(frame.weather_params.z, obj_frost), 0.0, 1.0);
    if snow_cov > 0.001 {
        let snow_mask = max(smoothstep(0.52, 0.86, n.y) * frame.weather_params.z, obj_frost * 0.85);
        albedo = mix(albedo, vec3<f32>(0.86, 0.89, 0.93), snow_mask);
        metallic = mix(metallic, 0.0, snow_mask);
        roughness = mix(roughness, 0.42, snow_mask);
    }

    let custom_ior = mat.coat_ior_aniso.z;
    var f0_dielectric = 0.04;
    if custom_ior > 1.0 {
        let r0 = (custom_ior - 1.0) / (custom_ior + 1.0);
        f0_dielectric = clamp(r0 * r0, 0.005, 0.5);
    }
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let D = D_GGX(NoH, roughness);
    let V = V_SmithGGXCorrelated(NoV, NoL, roughness);
    let F = F_Schlick(VoH, f0);
    let spec = D * V * F;
    let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic);
    let diffuse = kd * albedo / PI;
    let radiance = frame.light_color.xyz * frame.light_dir.w;
    let sss_str = mat.sss_color_strength.w;
    var direct = vec3f(0.0);
    if frame.light_dir.w != 0.0 {
        let sun_vis = select(0.0, sun_visibility(in.world_pos, geometric, l, in.clip.xy), NoL > 0.0 || sss_str > 0.001);
        if NoL > 0.0 {
            var base_brdf = diffuse + spec;
            if coat_strength > 0.001 {
                let D_c = D_GGX(NoH, coat_roughness);
                let V_c = V_SmithGGXCorrelated(NoV, NoL, coat_roughness);
                let F_c = F_Schlick(VoH, vec3<f32>(0.04)).x * coat_strength;
                base_brdf = base_brdf * (1.0 - F_c) + vec3<f32>(D_c * V_c * F_c);
            }
            direct = base_brdf * radiance * NoL * sun_vis;
        }
        if sss_str > 0.001 {
            direct += eval_sss_contrib(n, v, l, albedo, mat.sss_color_strength.rgb, sss_str, mat.coat_ior_aniso.w) * radiance * max(sun_vis, 0.25);
        }
    }

    let light_count = min(point_lights.count_flags.x, 128u);
    for (var li = 0u; li < light_count; li += 1u) {
        let pl = point_lights.lights[li];
        let to_light = pl.position_radius.xyz - in.world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_p = to_light / dist;
        let NoL_p = max(dot(n, l_p), 0.0);
        if NoL_p <= 0.0 && sss_str <= 0.001 {
            continue;
        }
        var cone_atten = 1.0;
        let outer_cos = pl.direction_cone.w;
        if outer_cos > -0.999 {
            let cos_theta = dot(-l_p, normalize(pl.direction_cone.xyz));
            if cos_theta <= outer_cos {
                continue;
            }
            cone_atten = smoothstep(outer_cos, min(outer_cos + 0.12, 0.999), cos_theta);
        }
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        let atten = (window * window) / max(dist_sq, 0.001) * cone_atten;
        let rad_p = pl.color_intensity.rgb * pl.color_intensity.w * atten;
        if NoL_p > 0.0 {
            let h_p = normalize(v + l_p);
            let NoH_p = max(dot(n, h_p), 0.0);
            let VoH_p = max(dot(v, h_p), 0.0);
            let D_p = D_GGX(NoH_p, roughness);
            let V_p = V_SmithGGXCorrelated(NoV, NoL_p, roughness);
            let F_p = F_Schlick(VoH_p, f0);
            let spec_p = D_p * V_p * F_p;
            let kd_p = (vec3<f32>(1.0) - F_p) * (1.0 - metallic);
            direct += (kd_p * albedo / PI + spec_p) * rad_p * NoL_p;
        }
    }

    var ibl = env_radiance(in.world_pos, geometric, n, v, albedo, metallic, roughness, in.clip.xy);
    let emission = in.emission * emissive_sample.rgb;
    let color = direct + ibl + emission;
    var out_alpha = 1.0;
    if mat.normal_alpha_flags.w > 0.5 {
        let fresnel_a = pow(clamp(1.0 - NoV, 0.0, 1.0), 5.0);
        out_alpha = clamp(mix(base_sample.a, 1.0, fresnel_a * 0.85), 0.08, 1.0);
    }
    let mapped = tone_map(color, frame.ibl_ground.w);

    var out: ShadeCoreOut;
    out.color = vec4<f32>(mapped, out_alpha);
    // Keep vertical wet walls at base roughness in aux.w so MirrorDepth SSR reflects upward
    // puddles without creating grazing-angle horizontal screen-space stripes on vertical walls.
    let ssr_roughness = mix(base_roughness, roughness, smoothstep(0.55, 0.85, n.y));
    out.aux = vec4<f32>(n * 0.5 + 0.5, ssr_roughness);
    out.hdr = vec4<f32>(color, out_alpha);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(metallic, 0.0, 1.0));
    return out;
}

fn finish_temporal(in: VsOut, shaded: ShadeCoreOut) -> ShadeCoreOut {
    var out = shaded;
    if (in.history_valid > 0.5 && in.previous_clip.w > 1e-4) {
        let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
        let previous_px = (previous_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let current_px = in.clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(previous_px - current_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(in.previous_clip.w, 0.0, 65504.0);
    } else {
        out.hdr.a = 0.0;
    }
    return out;
}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> FsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy);
    return FsOut(shaded.color, shaded.aux);
}

@fragment
fn fs_temporal(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = finish_temporal(in, shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy));
    return TemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion);
}

@fragment
fn fs_temporal_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy);
    return TemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion);
}

@fragment
fn fs_main_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirFsOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy);
    return RestirFsOut(shaded.color, shaded.aux, shaded.albedo_metallic);
}

@fragment
fn fs_temporal_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = finish_temporal(in, shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy));
    return RestirTemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion, shaded.albedo_metallic);
}

@fragment
fn fs_temporal_restir_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {
    let uv_dx = dpdx(in.uv);
    let uv_dy = dpdy(in.uv);
    let mat = bindless_materials[in.mat_idx];
    let base_sample = textureSampleGrad(bindless_textures[mat.tex_indices.x], bindless_sampler, in.uv, uv_dx, uv_dy);
    if mat.normal_alpha_flags.y > 0.0 && base_sample.a < mat.normal_alpha_flags.y {
        discard;
    }
    let shaded = shade_core(in, mat, front_facing, base_sample, uv_dx, uv_dy);
    return RestirTemporalOut(shaded.color, shaded.aux, shaded.hdr, shaded.motion, shaded.albedo_metallic);
}
"#;
