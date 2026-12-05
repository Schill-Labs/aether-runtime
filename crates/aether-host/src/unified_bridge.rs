//! Canonical `UnifiedScene` bridge unifying `ToolRuntime::world`, `EditorState::scene`,
//! `ImportedScene`, and `StudioScene` onto a single authoritative `aether_core::world_doc::UnifiedScene`
//! synced 1:1 to `aether_render::Renderer::try_sync_scene_snapshot` & GPU skinning.

use crate::asset_import::{AudioAsset, ImportedPart, ImportedScene};
use crate::editor::EditorState;
use crate::studio::StudioScene;
use aether_agent::ToolRuntime;
use aether_core::asset_meta::{AssetId, AssetMeta, AssetRegistry};
use aether_core::world_doc::{
    CameraDef, EntityId, LightKind, MaterialGraphDef, MaterialId, MaterialShaderModel,
    MeshRef, PhysicsComponentRef, PrefabInstance, SceneTransaction, SkeletonPoseRef, Transform,
    TxId, UnifiedEntity, UnifiedScene, WeatherState,
};
use aether_render::{
    BindlessSyncStats, Camera, DynamicLightGpu, Light, MaterialCompileTarget, MaterialEdge,
    MaterialExtras, MaterialGraph, MaterialGraphHandle, MaterialNode, MaterialNodeKind,
    MaterialShadingModel, PointLight, ProceduralBuildingPart, ProceduralPbrTextureSet,
    ProjectedDecal, RenderCameraDef, RenderEntityDesc, RenderError, RenderMaterialDesc,
    RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle, RenderSceneSnapshot,
    RenderTextureAsset, RenderTextureHandle, RenderWaterVolumeDesc, RenderWeatherDesc, Renderer,
    SkinnedMeshDesc, TemporalInstance, Vertex, VolumetricCloudsConfig, WeatherShaderState,
    MAX_POINT_LIGHTS, MAX_PROJECTED_DECALS,
};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct MaterialPresetInfo {
    pub albedo: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for MaterialPresetInfo {
    fn default() -> Self {
        Self {
            albedo: [0.68, 0.70, 0.74],
            metallic: 0.1,
            roughness: 0.45,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneSourceMode {
    Unified,
    Studio,
    Imported,
}

pub type HdrPanoramaData = (u32, u32, Vec<[f32; 3]>);
pub type LegacyIndexedPayload = (
    Vec<ProceduralBuildingPart>,
    Vec<ProceduralPbrTextureSet>,
);

#[derive(Clone, Debug)]
pub struct ImportedAudioRecord {
    pub asset: AudioAsset,
    pub raw_bytes: Vec<u8>,
    pub pos: [f32; 3],
    pub gain: f32,
}

#[derive(Clone)]
pub struct AuxStateSnapshot {
    pub mode: SceneSourceMode,
    pub studio_mode: bool,
    pub camera_override: Option<Camera>,
    pub active_light: Light,
    pub ibl_intensity: f32,
    pub point_lights: Vec<PointLight>,
    pub dynamic_lights: Vec<DynamicLightGpu>,
    pub runtime_world_snap: Option<aether_agent::WorldSnap>,
    pub editor_selected_entity: Option<u32>,
    pub weather: aether_core::WeatherSystem,
    pub imported_scene: Option<Arc<(ImportedScene, Vec<TemporalInstance>)>>,
    pub runtime_to_unified: BTreeMap<i32, EntityId>,
    pub studio_entity_ids: Vec<EntityId>,
    pub imported_entity_ids: Vec<EntityId>,
    pub registered_skinned_entities: BTreeSet<u64>,
    pub last_reconciled_rt_pose: BTreeMap<i32, (f32, f32, f32, f32, f32)>,
    pub last_reconciled_rt_material: BTreeMap<i32, Option<String>>,
    pub selected_entity: Option<EntityId>,
    pub custom_hdr_env: Option<Option<HdrPanoramaData>>,
    pub audio_sources: Option<Vec<aether_core::AudioSource>>,
    pub imported_audio: Option<HashMap<String, ImportedAudioRecord>>,
    pub legacy_indexed_meshes_active: bool,
    pub legacy_indexed_payload: Option<Arc<LegacyIndexedPayload>>,
    pub aux_mutation_epoch: u64,
    pub atmosphere_config: aether_render::AtmosphereConfig,
    pub clouds: aether_render::VolumetricCloudsConfig,
    pub cinematic_post: aether_render::CinematicPostConfig,
    pub local_fog_volumes: Vec<aether_render::LocalFogVolume>,
    pub renderer_decals: Vec<aether_render::ProjectedDecal>,
    pub atmosphere_override: Option<aether_render::AtmosphereConfig>,
    pub post_local_fog_volumes: Vec<aether_render::LocalFogVolume>,
    pub post_decals: Vec<aether_render::ProjectedDecal>,
    pub particles: aether_render::ParticleSystem,
}

impl AuxStateSnapshot {
    fn differs_from(&self, other: &Self) -> bool {
        if self.aux_mutation_epoch != other.aux_mutation_epoch
            || self.legacy_indexed_meshes_active != other.legacy_indexed_meshes_active
            || self.mode != other.mode
            || self.studio_mode != other.studio_mode
            || self.ibl_intensity.to_bits() != other.ibl_intensity.to_bits()
            || self.editor_selected_entity != other.editor_selected_entity
            || self.selected_entity != other.selected_entity
            || self.imported_entity_ids != other.imported_entity_ids
            || self.studio_entity_ids != other.studio_entity_ids
            || self.runtime_to_unified != other.runtime_to_unified
            || self.registered_skinned_entities != other.registered_skinned_entities
        {
            return true;
        }
        if self.active_light.direction != other.active_light.direction
            || self.active_light.color != other.active_light.color
            || self.active_light.intensity.to_bits() != other.active_light.intensity.to_bits()
        {
            return true;
        }
        let cam_key = |c: Option<Camera>| {
            c.map(|cam| {
                (
                    cam.eye,
                    cam.target,
                    cam.up,
                    cam.fovy_deg.to_bits(),
                    cam.znear.to_bits(),
                    cam.zfar.to_bits(),
                )
            })
        };
        if cam_key(self.camera_override) != cam_key(other.camera_override) {
            return true;
        }
        if self.point_lights.len() != other.point_lights.len()
            || self.point_lights.iter().zip(&other.point_lights).any(|(a, b)| {
                a.position != b.position
                    || a.color != b.color
                    || a.intensity.to_bits() != b.intensity.to_bits()
                    || a.radius.to_bits() != b.radius.to_bits()
                    || a.cast_shadows != b.cast_shadows
                    || a.direction != b.direction
                    || a.outer_cone_cos.to_bits() != b.outer_cone_cos.to_bits()
            })
        {
            return true;
        }
        if bytemuck::cast_slice::<DynamicLightGpu, u8>(&self.dynamic_lights)
            != bytemuck::cast_slice::<DynamicLightGpu, u8>(&other.dynamic_lights)
        {
            return true;
        }
        if self.weather.time_s.to_bits() != other.weather.time_s.to_bits()
            || self.weather.surface_wetness.to_bits() != other.weather.surface_wetness.to_bits()
            || self.weather.snow_coverage.to_bits() != other.weather.snow_coverage.to_bits()
            || self.weather.time_of_day.hour.to_bits() != other.weather.time_of_day.hour.to_bits()
        {
            return true;
        }
        let hdr_sig = |h: &Option<Option<HdrPanoramaData>>| {
            h.as_ref().map(|o| o.as_ref().map(|(w, h, v)| (*w, *h, v.len())))
        };
        if hdr_sig(&self.custom_hdr_env) != hdr_sig(&other.custom_hdr_env) {
            return true;
        }
        let audio_sig = |a: &Option<Vec<aether_core::AudioSource>>| {
            a.as_ref()
                .map(|s| s.iter().map(|src| src.id).collect::<Vec<u32>>())
        };
        if audio_sig(&self.audio_sources) != audio_sig(&other.audio_sources) {
            return true;
        }
        if self.atmosphere_config != other.atmosphere_config
            || self.clouds != other.clouds
            || self.cinematic_post != other.cinematic_post
            || self.local_fog_volumes != other.local_fog_volumes
            || self.renderer_decals != other.renderer_decals
            || self.atmosphere_override != other.atmosphere_override
            || self.post_local_fog_volumes != other.post_local_fog_volumes
            || self.post_decals != other.post_decals
            || self.particles.len() != other.particles.len()
            || self.particles.gpu_particles().len() != other.particles.gpu_particles().len()
        {
            return true;
        }
        let imported_audio_sig = |ia: &Option<HashMap<String, ImportedAudioRecord>>| {
            ia.as_ref().map(|m| {
                let mut keys: Vec<(&str, &str)> = m
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.asset.source_path.as_str()))
                    .collect();
                keys.sort_unstable();
                keys.into_iter()
                    .map(|(k, p)| format!("{k}:{p}"))
                    .collect::<Vec<_>>()
            })
        };
        if imported_audio_sig(&self.imported_audio) != imported_audio_sig(&other.imported_audio) {
            return true;
        }
        false
    }
}

#[derive(Clone)]
struct AuxUndoEntry {
    tx_id: Option<u64>,
    scene_pushed: bool,
    scene_undo_len_after: usize,
    before: AuxStateSnapshot,
    after: AuxStateSnapshot,
}

#[derive(Clone)]
struct CachedMesh {
    handle: RenderMeshHandle,
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    texcoords: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    emission: [f32; 3],
    generation: u64,
}

#[derive(Clone)]
struct StashedSkinnedMesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    texcoords: Vec<[f32; 2]>,
    tangents: Vec<[f32; 4]>,
    emission: [f32; 3],
    joints: Vec<[u16; 4]>,
    weights: Vec<[f32; 4]>,
}

pub type SkinnedBindingSlices<'a> = (&'a [[u16; 4]], &'a [[f32; 4]]);

/// Canonical `UnifiedScene` bridge & GPU snapshot synchronizer.
pub struct UnifiedBridge {
    pub scene: UnifiedScene,
    pub root_entity_id: EntityId,
    pub selected_entity: Option<EntityId>,
    pub source_mode: SceneSourceMode,
    pub last_cpu_tick_ms: f64,

    material_presets: BTreeMap<String, MaterialPresetInfo>,
    tx_aux_snapshots: Vec<(TxId, u64, AuxStateSnapshot)>,
    aux_undo_buf: Vec<AuxUndoEntry>,
    aux_redo_buf: Vec<AuxUndoEntry>,
    pending_aux_restore: Option<AuxStateSnapshot>,

    runtime_to_unified: BTreeMap<i32, EntityId>,
    pending_runtime_despawns: Vec<i32>,
    last_reconciled_rt_pose: BTreeMap<i32, (f32, f32, f32, f32, f32)>,
    last_reconciled_rt_material: BTreeMap<i32, Option<String>>,
    studio_entity_ids: Vec<EntityId>,
    imported_entity_ids: Vec<EntityId>,
    import_batch_seq: u64,

    mesh_cache: BTreeMap<String, CachedMesh>,
    next_mesh_handle: u32,

    texture_cache: Vec<RenderTextureAsset>,
    texture_keys: BTreeMap<String, RenderTextureHandle>,
    next_tex_handle: u32,

    registered_skinned_entities: BTreeSet<u64>,
    skinned_asset_stash: BTreeMap<u64, StashedSkinnedMesh>,
    compiled_mat_graphs: BTreeMap<MaterialId, (u64, MaterialGraphHandle)>,
    entity_mat_graph_assigned: BTreeMap<u64, (MaterialId, MaterialGraphHandle)>,

    prev_world_matrices: BTreeMap<EntityId, [[f32; 4]; 4]>,
    entity_hashes: BTreeMap<EntityId, (u64, u64)>,
    material_hashes: BTreeMap<MaterialId, (u64, u64)>,
    scene_generation: u64,
    pub asset_registry: AssetRegistry,

    /// The editor's command, selection and undo state for `scene`.
    pub editor: aether_editor::EditorSession,
    /// The open project's content library.
    pub content: crate::content::ContentLibrary,
    /// The file the scene was opened from or last saved to.
    pub scene_path: Option<PathBuf>,
}

pub type UnifiedSession = UnifiedBridge;

pub struct MeshAssetView<'a> {
    pub vertices: &'a [Vertex],
    pub indices: &'a [u32],
    pub texcoords: &'a [[f32; 2]],
    pub tangents: &'a [[f32; 4]],
    pub emission: [f32; 3],
    pub generation: u64,
}

impl UnifiedBridge {
    pub fn new(material_presets: BTreeMap<String, MaterialPresetInfo>) -> Self {
        let mut scene = UnifiedScene::new("AetherWorld");
        let root_entity_id = scene.spawn("World");
        if let Some(root) = scene.get_mut(root_entity_id) {
            root.tags.insert("root".to_string());
        }
        scene.propagate_transforms();

        let mut bridge = Self {
            scene,
            root_entity_id,
            selected_entity: Some(root_entity_id),
            source_mode: SceneSourceMode::Unified,
            last_cpu_tick_ms: 0.0,
            material_presets,
            tx_aux_snapshots: Vec::new(),
            aux_undo_buf: Vec::new(),
            aux_redo_buf: Vec::new(),
            pending_aux_restore: None,
            runtime_to_unified: BTreeMap::new(),
            pending_runtime_despawns: Vec::new(),
            last_reconciled_rt_pose: BTreeMap::new(),
            last_reconciled_rt_material: BTreeMap::new(),
            studio_entity_ids: Vec::new(),
            imported_entity_ids: Vec::new(),
            import_batch_seq: 0,
            mesh_cache: BTreeMap::new(),
            next_mesh_handle: 1,
            texture_cache: Vec::new(),
            texture_keys: BTreeMap::new(),
            next_tex_handle: 1,
            registered_skinned_entities: BTreeSet::new(),
            skinned_asset_stash: BTreeMap::new(),
            compiled_mat_graphs: BTreeMap::new(),
            entity_mat_graph_assigned: BTreeMap::new(),
            prev_world_matrices: BTreeMap::new(),
            entity_hashes: BTreeMap::new(),
            material_hashes: BTreeMap::new(),
            scene_generation: 1,
            asset_registry: AssetRegistry::new(),
            editor: aether_editor::EditorSession::new(),
            content: Default::default(),
            scene_path: None,
        };
        bridge.seed_primitive_meshes();
        bridge
    }

    pub fn resolve_asset_id_for_path(&mut self, path: &Path) -> Option<AssetId> {
        if let Some(id) = self.asset_registry.get_by_path(path) {
            return Some(id);
        }
        let sidecar = AssetRegistry::sidecar_path(path);
        if sidecar.is_file() {
            if let Ok(meta) = AssetRegistry::validate_meta_file(&sidecar) {
                let id = meta.asset_id;
                self.asset_registry.register(path, meta);
                return Some(id);
            }
        }
        None
    }

    pub fn register_asset_meta(&mut self, path: &Path, meta: AssetMeta) {
        self.asset_registry.register(path, meta);
    }

    fn seed_primitive_meshes(&mut self) {
        let kinds = [
            "primitive:cube",
            "primitive:monolith",
            "primitive:crystal",
            "primitive:orb",
            "primitive:tower",
            "primitive:knot",
            "primitive:spire",
            "primitive:arch",
            "primitive:drone",
            "primitive:plane",
            "primitive:sphere",
        ];
        for k in kinds {
            let (vertices, indices, texcoords, tangents) = build_primitive_geometry(k);
            self.upsert_mesh_asset(k.to_string(), vertices, indices, texcoords, tangents, [0.0; 3]);
        }
    }

    pub(crate) fn upsert_mesh_asset(
        &mut self,
        key: String,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        texcoords: Vec<[f32; 2]>,
        tangents: Vec<[f32; 4]>,
        emission: [f32; 3],
    ) -> RenderMeshHandle {
        if let Some(existing) = self.mesh_cache.get_mut(&key) {
            existing.vertices = vertices;
            existing.indices = indices;
            existing.texcoords = texcoords;
            existing.tangents = tangents;
            existing.emission = emission;
            existing.generation += 1;
            return existing.handle;
        }
        let handle = RenderMeshHandle(self.next_mesh_handle);
        self.next_mesh_handle += 1;
        self.mesh_cache.insert(
            key,
            CachedMesh {
                handle,
                vertices,
                indices,
                texcoords,
                tangents,
                emission,
                generation: 1,
            },
        );
        handle
    }

    /// Upload or refresh a procedural [`aether_core::GreyboxMesh`] in `mesh_cache` under
    /// `greybox:<brush_id>` so both GPU rendering and `capture_frame`/`query_screen` see it.
    pub fn upsert_greybox_mesh(
        &mut self,
        brush_id: &str,
        mesh: &aether_core::GreyboxMesh,
    ) -> RenderMeshHandle {
        let mut vertices = Vec::with_capacity(mesh.positions.len());
        let mut texcoords = Vec::with_capacity(mesh.positions.len());
        let mut tangents = Vec::with_capacity(mesh.positions.len());
        for i in 0..mesh.positions.len() {
            let p = mesh.positions[i];
            let n = mesh.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
            let uv = mesh.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
            vertices.push(Vertex {
                position: p,
                normal: n,
            });
            texcoords.push(uv);
            tangents.push([1.0, 0.0, 0.0, 1.0]);
        }
        self.upsert_mesh_asset(
            format!("greybox:{brush_id}"),
            vertices,
            mesh.indices.clone(),
            texcoords,
            tangents,
            [0.0; 3],
        )
    }

    pub fn upsert_texture_asset(
        &mut self,
        key: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        srgb: bool,
    ) -> RenderTextureHandle {
        if let Some(&handle) = self.texture_keys.get(&key) {
            if let Some(tex) = self.texture_cache.iter_mut().find(|t| t.handle == handle) {
                tex.width = width;
                tex.height = height;
                tex.rgba = rgba;
                tex.srgb = srgb;
                tex.generation += 1;
            }
            return handle;
        }
        let handle = RenderTextureHandle(self.next_tex_handle);
        self.next_tex_handle += 1;
        self.texture_keys.insert(key, handle);
        self.texture_cache.push(RenderTextureAsset {
            handle,
            width,
            height,
            rgba,
            srgb,
            generation: 1,
        });
        handle
    }

    pub fn cached_texture(&self, key: &str) -> Option<&RenderTextureAsset> {
        let handle = self.texture_keys.get(key).copied()?;
        self.texture_cache.iter().find(|t| t.handle == handle)
    }

    pub fn imported_entity_ids(&self) -> &[EntityId] {
        &self.imported_entity_ids
    }

    pub(crate) fn ensure_material_for_preset(&mut self, preset: &str) -> MaterialId {
        if let Some((&id, _)) = self
            .scene
            .materials
            .iter()
            .find(|(_, m)| m.preset == preset)
        {
            return id;
        }
        let info = self
            .material_presets
            .get(preset)
            .copied()
            .or(match preset {
                "gold_polished" | "gold_emit" => Some(MaterialPresetInfo {
                    albedo: [0.95, 0.76, 0.30],
                    metallic: 0.95,
                    roughness: 0.2,
                }),
                "stone_moss" => Some(MaterialPresetInfo {
                    albedo: [0.36, 0.42, 0.34],
                    metallic: 0.0,
                    roughness: 0.85,
                }),
                "iron_forged" => Some(MaterialPresetInfo {
                    albedo: [0.32, 0.34, 0.38],
                    metallic: 0.88,
                    roughness: 0.42,
                }),
                "neon_cyan" => Some(MaterialPresetInfo {
                    albedo: [0.12, 0.90, 1.0],
                    metallic: 0.2,
                    roughness: 0.22,
                }),
                "snow_fresh" => Some(MaterialPresetInfo {
                    albedo: [0.92, 0.95, 0.99],
                    metallic: 0.0,
                    roughness: 0.55,
                }),
                "terracotta" => Some(MaterialPresetInfo {
                    albedo: [0.72, 0.38, 0.26],
                    metallic: 0.0,
                    roughness: 0.78,
                }),
                _ => None,
            })
            .unwrap_or_default();

        let id = self.scene.alloc_material(preset);
        if let Some(m) = self.scene.materials.get_mut(&id) {
            m.preset = preset.to_string();
            m.base_color = [info.albedo[0], info.albedo[1], info.albedo[2], 1.0];
            m.metallic = info.metallic;
            m.roughness = info.roughness;
            m.alpha_cutoff = 0.0;
            if preset.contains("emit") || preset == "neon_cyan" {
                m.emissive = [info.albedo[0] * 1.5, info.albedo[1] * 1.5, info.albedo[2] * 1.5];
            }
        }
        id
    }

    pub fn lookup_entity_by_name_or_id(&self, id: Option<u64>, actor: Option<&str>) -> Option<EntityId> {
        if let Some(raw) = id {
            if raw == self.root_entity_id.0 {
                if let Ok(rid) = i32::try_from(raw) {
                    if let Some(&mapped) = self.runtime_to_unified.get(&rid) {
                        if self.scene.get(mapped).is_some() {
                            return Some(mapped);
                        }
                    }
                }
            } else {
                let eid = EntityId(raw);
                if self.scene.get(eid).is_some() {
                    return Some(eid);
                }
                if let Ok(rid) = i32::try_from(raw) {
                    if let Some(&mapped) = self.runtime_to_unified.get(&rid) {
                        if self.scene.get(mapped).is_some() {
                            return Some(mapped);
                        }
                    }
                }
            }
        }
        if let Some(name) = actor {
            if let Some((&eid, _)) = self
                .scene
                .entities
                .iter()
                .find(|(_, e)| e.name == name || e.name.eq_ignore_ascii_case(name))
            {
                return Some(eid);
            }
            if let Some((&eid, _)) = self
                .scene
                .entities
                .iter()
                .find(|(_, e)| e.tags.iter().any(|t| t.eq_ignore_ascii_case(name)))
            {
                return Some(eid);
            }
        }
        None
    }

    pub fn active_camera_def(&self) -> Option<Camera> {
        let cam_ent = self
            .scene
            .active_camera
            .and_then(|id| self.scene.get(id))
            .or_else(|| self.scene.entities.values().find(|e| e.camera.is_some()))?;
        let cdef = cam_ent.camera.as_ref()?;
        let m = Mat4::from_cols_array_2d(&cam_ent.world_matrix);
        let eye = m.col(3).truncate();
        let (_, rot, _) = m.to_scale_rotation_translation();
        let fwd = (rot * Vec3::NEG_Z).normalize_or_zero();
        let up = (rot * Vec3::Y).normalize_or_zero();
        Some(Camera {
            eye: eye.to_array(),
            target: (eye + fwd * 5.0).to_array(),
            up: up.to_array(),
            fovy_deg: cdef.fov_deg,
            znear: cdef.znear,
            zfar: cdef.zfar,
        })
    }

    pub fn set_active_camera(&mut self, cam: Camera) {
        let eye = Vec3::from_array(cam.eye);
        let target = Vec3::from_array(cam.target);
        let up = Vec3::from_array(cam.up).try_normalize().unwrap_or(Vec3::Y);
        let fwd = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
        let right = fwd.cross(up).try_normalize().unwrap_or(Vec3::X);
        let cam_up = right.cross(fwd).normalize_or_zero();
        let rot = Quat::from_mat3(&glam::Mat3::from_cols(right, cam_up, -fwd)).normalize();

        let cam_id = self.scene.active_camera.unwrap_or_else(|| {
            if let Some((&id, _)) = self.scene.entities.iter().find(|(_, e)| e.camera.is_some()) {
                id
            } else {
                let id = self.scene.spawn("MainCamera");
                if let Some(e) = self.scene.get_mut(id) {
                    e.tags.insert("camera".into());
                }
                id
            }
        });
        self.scene.active_camera = Some(cam_id);
        if let Some(ent) = self.scene.get_mut(cam_id) {
            ent.transform = Transform::from_trs(eye, rot, Vec3::ONE);
            ent.camera = Some(CameraDef {
                fov_deg: cam.fovy_deg,
                znear: cam.znear,
                zfar: cam.zfar,
                is_primary: true,
                ..Default::default()
            });
        }
        self.scene.propagate_transforms();
    }

    /// Reverse lookup a `ToolRuntime::world` entity ID from a `UnifiedScene` `EntityId`.
    pub fn reverse_lookup_runtime_id(&self, unified_id: u64) -> Option<i32> {
        self.runtime_to_unified
            .iter()
            .find_map(|(&rt_id, &eid)| if eid.0 == unified_id { Some(rt_id) } else { None })
    }

    /// Remove prior `ToolRuntime`-mirrored entities (`tags.contains("runtime")`) so a fresh
    /// scene import (`native_port_project`) replaces previous runtime entities cleanly.
    pub fn clear_runtime_entities(&mut self, renderer: &mut Renderer) {
        let to_remove: Vec<EntityId> = self
            .scene
            .entities
            .iter()
            .filter(|(&id, e)| id != self.root_entity_id && e.tags.contains("runtime"))
            .map(|(&id, _)| id)
            .collect();
        for eid in to_remove {
            self.scene.delete(eid);
            if self.registered_skinned_entities.remove(&eid.0) {
                renderer.unregister_skinned_mesh(eid.0);
            }
            self.mesh_cache.remove(&format!("skinned:{}", eid.0));
            if self.entity_mat_graph_assigned.remove(&eid.0).is_some() {
                renderer.assign_entity_material_graph(eid.0, None);
            }
        }
        self.runtime_to_unified.clear();
        self.last_reconciled_rt_pose.clear();
        self.last_reconciled_rt_material.clear();
    }

    /// Forget runtime entities whose scene entity an editor command removed, and queue their
    /// despawn. Without this the next reconcile would spawn the deleted entity again.
    pub(crate) fn unmap_deleted_runtime(&mut self) {
        let gone: Vec<i32> = self
            .runtime_to_unified
            .iter()
            .filter(|(_, &eid)| self.scene.get(eid).is_none())
            .map(|(&rid, _)| rid)
            .collect();
        for rid in gone {
            self.runtime_to_unified.remove(&rid);
            self.last_reconciled_rt_pose.remove(&rid);
            self.last_reconciled_rt_material.remove(&rid);
            self.pending_runtime_despawns.push(rid);
        }
    }

    /// Reconcile `ToolRuntime::world` entities into `self.scene` without clobbering
    /// `native_scene_graph`, `StudioScene`, or `ImportedScene` entities.
    pub fn reconcile_runtime(&mut self, runtime: &ToolRuntime, renderer: &mut Renderer) {
        let implicit_tx = if self.scene.active_tx_depth() == 0 {
            let aux = self.capture_bridge_aux_fallback();
            Some(self.begin_tx("reconcile_runtime", aux))
        } else {
            None
        };

        let live_ids: BTreeSet<i32> = runtime.world.values().map(|e| e.id).collect();
        let stale: Vec<i32> = self
            .runtime_to_unified
            .keys()
            .copied()
            .filter(|id| !live_ids.contains(id))
            .collect();
        for rid in stale {
            self.last_reconciled_rt_pose.remove(&rid);
            self.last_reconciled_rt_material.remove(&rid);
            if let Some(eid) = self.runtime_to_unified.remove(&rid) {
                self.scene.delete(eid);
                if self.registered_skinned_entities.remove(&eid.0) {
                    renderer.unregister_skinned_mesh(eid.0);
                }
                self.mesh_cache.remove(&format!("skinned:{}", eid.0));
                if self.entity_mat_graph_assigned.remove(&eid.0).is_some() {
                    renderer.assign_entity_material_graph(eid.0, None);
                }
            }
        }

        for re in runtime.world.values() {
            let rt_mat = runtime.entity_material(re.id);
            let mat_name = rt_mat.unwrap_or("metal_dark");
            let kind_mesh = format!("primitive:{}", normalize_primitive_kind(&re.name));
            let (target_eid, is_new) = if let Some(&eid) = self.runtime_to_unified.get(&re.id) {
                if self.scene.get(eid).is_some() {
                    (eid, false)
                } else {
                    let nid = self.scene.spawn(re.name.clone());
                    self.runtime_to_unified.insert(re.id, nid);
                    (nid, true)
                }
            } else {
                let nid = self.scene.spawn(re.name.clone());
                self.runtime_to_unified.insert(re.id, nid);
                (nid, true)
            };

            let scale = re.scale.max(0.01);
            let pose_tuple = (re.x, re.y, re.z, re.yaw, scale);
            let pose_changed =
                is_new || self.last_reconciled_rt_pose.get(&re.id) != Some(&pose_tuple);
            let mat_changed = is_new
                || self
                    .last_reconciled_rt_material
                    .get(&re.id)
                    .map(|o| o.as_deref())
                    != Some(rt_mat);

            let mat_id = if mat_changed {
                Some(self.ensure_material_for_preset(mat_name))
            } else {
                None
            };

            if pose_changed || mat_changed {
                if let Some(ent) = self.scene.get_mut(target_eid) {
                    if pose_changed {
                        ent.name = re.name.clone();
                        ent.transform = Transform::from_trs(
                            Vec3::new(re.x, re.y, re.z),
                            Quat::from_rotation_y(re.yaw),
                            Vec3::splat(scale),
                        );
                        ent.visible = true;
                        ent.tags = re.tags.clone();
                        ent.tags.insert("runtime".to_string());
                        if ent.mesh.is_none() {
                            ent.mesh = Some(MeshRef {
                                asset_path: kind_mesh,
                                bounds_min: [-0.5, -0.5, -0.5],
                                bounds_max: [0.5, 0.5, 0.5],
                                ..Default::default()
                            });
                        }
                        let explicit_solid = re.tags.iter().any(|t| {
                            matches!(
                                t.to_ascii_lowercase().as_str(),
                                "solid"
                                    | "wall"
                                    | "door"
                                    | "gate"
                                    | "obstacle"
                                    | "blocker"
                                    | "barrier"
                                    | "pillar"
                                    | "crate"
                            )
                        });
                        let is_trigger_tag = !explicit_solid
                            && re.tags.iter().any(|t| {
                                matches!(
                                    t.to_ascii_lowercase().as_str(),
                                    "key"
                                        | "pickup"
                                        | "goal"
                                        | "exit"
                                        | "trigger"
                                        | "hazard"
                                        | "enemy"
                                        | "orb"
                                        | "crystal"
                                        | "arch"
                                        | "drone"
                                )
                            });
                        if ent.physics.is_none() {
                            ent.physics = Some(PhysicsComponentRef {
                                body_type: if re.tags.contains("player")
                                    || re.tags.contains("dynamic")
                                {
                                    "Dynamic".to_string()
                                } else {
                                    "Static".to_string()
                                },
                                half_extents: [0.5 * scale, 0.5 * scale, 0.5 * scale],
                                is_trigger: is_trigger_tag,
                                ..Default::default()
                            });
                        } else if let Some(phys) = &mut ent.physics {
                            phys.half_extents = [0.5 * scale, 0.5 * scale, 0.5 * scale];
                        }
                        self.last_reconciled_rt_pose.insert(re.id, pose_tuple);
                    }
                    if let Some(mid) = mat_id {
                        ent.material = Some(mid);
                        self.last_reconciled_rt_material
                            .insert(re.id, rt_mat.map(str::to_owned));
                    }
                }
            }
            if is_new
                || self
                    .scene
                    .get(target_eid)
                    .is_some_and(|e| e.parent.is_none())
            {
                self.scene.reparent(target_eid, Some(self.root_entity_id));
            }
        }
        self.scene.propagate_transforms();

        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_bridge_aux_fallback();
            let _ = self.commit_with_aux(tx, aux_after);
        }
    }

    pub fn clear_studio(&mut self, renderer: &mut Renderer) {
        for eid in self.studio_entity_ids.drain(..) {
            self.scene.delete(eid);
            if self.registered_skinned_entities.remove(&eid.0) {
                renderer.unregister_skinned_mesh(eid.0);
            }
            self.mesh_cache.remove(&format!("skinned:{}", eid.0));
            if self.entity_mat_graph_assigned.remove(&eid.0).is_some() {
                renderer.assign_entity_material_graph(eid.0, None);
            }
        }
        if self.source_mode == SceneSourceMode::Studio {
            self.source_mode = SceneSourceMode::Unified;
        }
    }

    pub fn clear_imported(&mut self, renderer: &mut Renderer) {
        for eid in self.imported_entity_ids.drain(..) {
            self.scene.delete(eid);
            if self.registered_skinned_entities.remove(&eid.0) {
                renderer.unregister_skinned_mesh(eid.0);
            }
            self.mesh_cache.remove(&format!("skinned:{}", eid.0));
            if self.entity_mat_graph_assigned.remove(&eid.0).is_some() {
                renderer.assign_entity_material_graph(eid.0, None);
            }
        }
        if self.source_mode == SceneSourceMode::Imported {
            self.source_mode = SceneSourceMode::Unified;
        }
    }

    /// Reconcile `StudioScene` (Lantern GLB + StudioFloor + HDRI) into `UnifiedScene` & caches.
    pub fn ingest_studio(&mut self, studio: &StudioScene, renderer: &mut Renderer) {
        let implicit_tx = if self.scene.active_tx_depth() == 0 {
            let aux = self.capture_bridge_aux_fallback();
            Some(self.begin_tx("ingest_studio", aux))
        } else {
            None
        };

        self.clear_studio(renderer);
        self.clear_imported(renderer);
        self.source_mode = SceneSourceMode::Studio;

        let use_baked = !renderer.ray_traced_skylight();

        // 1. Lantern mesh + textures + material
        let lantern_im = studio.indexed_material();
        let lantern_mesh_key = "studio:lantern".to_string();
        let lantern_tangents = lantern_im
            .normal_map
            .as_ref()
            .map(|n| n.tangents.to_vec())
            .unwrap_or_else(|| vec![[1.0, 0.0, 0.0, 1.0]; studio.geometry.vertices.len()]);
        self.upsert_mesh_asset(
            lantern_mesh_key.clone(),
            studio.geometry.vertices.clone(),
            studio.geometry.indices.clone(),
            lantern_im.textures.texcoords.to_vec(),
            lantern_tangents,
            studio.geometry.emission,
        );
        let base_tex = lantern_im.textures.base_color.map(|m| {
            self.upsert_texture_asset(
                "studio:lantern:base".into(),
                m.width,
                m.height,
                m.rgba.to_vec(),
                true,
            )
        });
        let mr_tex = lantern_im.textures.metallic_roughness.map(|m| {
            self.upsert_texture_asset(
                "studio:lantern:mr".into(),
                m.width,
                m.height,
                m.rgba.to_vec(),
                false,
            )
        });
        let em_tex = lantern_im.textures.emissive.map(|m| {
            self.upsert_texture_asset(
                "studio:lantern:em".into(),
                m.width,
                m.height,
                m.rgba.to_vec(),
                true,
            )
        });
        let norm_tex = lantern_im.normal_map.as_ref().map(|n| {
            self.upsert_texture_asset(
                "studio:lantern:norm".into(),
                n.map.width,
                n.map.height,
                n.map.rgba.to_vec(),
                false,
            )
        });
        let lantern_mat_id = self.scene.alloc_material("Studio_Lantern_Mat");
        if let Some(m) = self.scene.materials.get_mut(&lantern_mat_id) {
            let mi = studio.instance.mesh;
            m.preset = "studio:lantern".into();
            m.base_color = [mi.albedo[0], mi.albedo[1], mi.albedo[2], 1.0];
            m.metallic = mi.metallic;
            m.roughness = mi.roughness;
            m.emissive = studio.geometry.emission;
            m.alpha_cutoff = lantern_im.alpha_cutoff;
            m.double_sided = lantern_im.double_sided;
            m.alpha_blend = lantern_im.alpha_blend;
            if base_tex.is_some() {
                m.textures.insert("base_color".into(), "studio:lantern:base".into());
            }
            if mr_tex.is_some() {
                m.textures.insert("metallic_roughness".into(), "studio:lantern:mr".into());
            }
            if em_tex.is_some() {
                m.textures.insert("emissive".into(), "studio:lantern:em".into());
            }
            if norm_tex.is_some() {
                m.textures.insert("normal".into(), "studio:lantern:norm".into());
            }
        }
        let (lmin, lmax) = compute_bounds(&studio.geometry.vertices);
        let lantern_eid = self.scene.spawn("Studio_Lantern");
        if let Some(ent) = self.scene.get_mut(lantern_eid) {
            ent.tags.insert("studio".into());
            ent.material = Some(lantern_mat_id);
            ent.mesh = Some(MeshRef {
                asset_path: lantern_mesh_key,
                bounds_min: lmin,
                bounds_max: lmax,
                ..Default::default()
            });
        }
        self.scene.reparent(lantern_eid, Some(self.root_entity_id));
        self.studio_entity_ids.push(lantern_eid);

        // 2. StudioFloor mesh + optional baked visibility texture
        let floor_tex_set = studio.floor.material(use_baked);
        let floor_mesh_key = "studio:floor".to_string();
        self.upsert_mesh_asset(
            floor_mesh_key.clone(),
            studio.floor.geometry.vertices.clone(),
            studio.floor.geometry.indices.clone(),
            floor_tex_set.texcoords.to_vec(),
            vec![[0.0; 4]; studio.floor.geometry.vertices.len()],
            [0.0; 3],
        );
        let floor_base = floor_tex_set.base_color.map(|m| {
            self.upsert_texture_asset(
                "studio:floor:vis".into(),
                m.width,
                m.height,
                m.rgba.to_vec(),
                true,
            )
        });
        let floor_mat_id = self.scene.alloc_material("Studio_Floor_Mat");
        if let Some(m) = self.scene.materials.get_mut(&floor_mat_id) {
            let fi = studio.floor.instance.mesh;
            m.preset = "studio:floor".into();
            m.base_color = [fi.albedo[0], fi.albedo[1], fi.albedo[2], 1.0];
            m.metallic = fi.metallic;
            m.roughness = fi.roughness;
            m.alpha_cutoff = 0.0;
            if floor_base.is_some() {
                m.textures.insert("base_color".into(), "studio:floor:vis".into());
            }
        }
        let (fmin, fmax) = compute_bounds(&studio.floor.geometry.vertices);
        let floor_eid = self.scene.spawn("Studio_Floor");
        if let Some(ent) = self.scene.get_mut(floor_eid) {
            ent.tags.insert("studio".into());
            ent.tags.insert("floor".into());
            ent.material = Some(floor_mat_id);
            ent.mesh = Some(MeshRef {
                asset_path: floor_mesh_key,
                bounds_min: fmin,
                bounds_max: fmax,
                ..Default::default()
            });
        }
        self.scene.reparent(floor_eid, Some(self.root_entity_id));
        self.studio_entity_ids.push(floor_eid);

        self.set_active_camera(studio.camera);
        self.scene.propagate_transforms();

        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_bridge_aux_fallback();
            let _ = self.commit_with_aux(tx, aux_after);
        }
    }

    /// Reconcile `ImportedScene` parts, PBR textures, and skeletal skinning into `UnifiedScene` & GPU.
    pub fn ingest_imported(
        &mut self,
        imported: &ImportedScene,
        keep_camera: bool,
        renderer: &mut Renderer,
    ) {
        self.ingest_imported_with_mode(imported, keep_camera, false, renderer);
    }

    /// Reconcile `ImportedScene` parts, PBR textures, and skeletal skinning into `UnifiedScene` & GPU,
    /// optionally preserving previously imported entities, GPU skinned meshes, and texture keys (`additive = true`).
    pub fn ingest_imported_with_mode(
        &mut self,
        imported: &ImportedScene,
        keep_camera: bool,
        additive: bool,
        renderer: &mut Renderer,
    ) {
        let implicit_tx = if self.scene.active_tx_depth() == 0 {
            let aux = self.capture_bridge_aux_fallback();
            Some(self.begin_tx("ingest_imported", aux))
        } else {
            None
        };

        if !additive {
            self.clear_studio(renderer);
            self.clear_imported(renderer);
        }
        self.source_mode = SceneSourceMode::Imported;
        self.import_batch_seq = self.import_batch_seq.wrapping_add(1);
        let batch = self.import_batch_seq;
        let source_asset_id = self.resolve_asset_id_for_path(Path::new(&imported.source_path));
        let source_asset_id_str = source_asset_id.map(|id| id.to_string());

        // Upload decoded images by index with AssetId-stable or batch-isolated texture keys
        let mut srgb_tex_keys: BTreeMap<(usize, bool), String> = BTreeMap::new();
        let mut ensure_img_tex = |bridge: &mut Self, idx: usize, srgb: bool| -> String {
            if let Some(k) = srgb_tex_keys.get(&(idx, srgb)) {
                return k.clone();
            }
            let key = if let Some(aid) = source_asset_id {
                format!(
                    "imported:asset:{aid}:img:{idx}:{}",
                    if srgb { "srgb" } else { "lin" }
                )
            } else {
                format!(
                    "imported:batch:{batch}:img:{idx}:{}",
                    if srgb { "srgb" } else { "lin" }
                )
            };
            if let Some(img) = imported.images.get(idx) {
                bridge.upsert_texture_asset(key.clone(), img.width, img.height, img.rgba.clone(), srgb);
            }
            srgb_tex_keys.insert((idx, srgb), key.clone());
            key
        };

        for (pidx, part) in imported.parts.iter().enumerate() {
            let is_convcolonly = part_has_collider_suffix(part, "-convcolonly");
            let is_col = is_convcolonly || part_has_collider_suffix(part, "-col");
            let is_skinned = !is_convcolonly
                && !part.skin_joints.is_empty()
                && part.skin_joints.len() == part.bind_vertices.len()
                && part.skin_weights.len() == part.bind_vertices.len();

            let eid = self.scene.spawn(part.name.clone());
            // Distinct mesh handle per skinned entity (M2 BindlessSceneGpu invariant),
            // and persistent AssetId-keyed handle for static meshes so renames/reloads preserve GPU handles.
            let mesh_key = if is_skinned {
                format!("skinned:{}", eid.0)
            } else if let Some(aid) = source_asset_id {
                format!("asset:{aid}:part:{pidx}")
            } else {
                format!("imported:{}:part:{pidx}", imported.source_path)
            };

            let verts = if is_skinned {
                part.bind_vertices.clone()
            } else {
                part.mesh.vertices.clone()
            };
            let tangents = if is_skinned && part.tangents.len() != verts.len() {
                build_fallback_tangents(&verts)
            } else {
                part.tangents.clone()
            };
            let (bmin, bmax) = compute_bounds(&verts);

            if !is_convcolonly {
                self.upsert_mesh_asset(
                    mesh_key.clone(),
                    verts.clone(),
                    part.mesh.indices.clone(),
                    part.texcoords.clone(),
                    tangents.clone(),
                    part.mesh.emission,
                );
            }

            let mat_id = self.scene.alloc_material(format!("{}_Mat", part.name));
            let base_key = part.base_color.map(|i| ensure_img_tex(self, i, true));
            let mr_key = part
                .metallic_roughness
                .map(|i| ensure_img_tex(self, i, false));
            let em_key = part.emissive.map(|i| ensure_img_tex(self, i, true));
            let norm_key = part.normal.map(|i| ensure_img_tex(self, i, false));

            if let Some(m) = self.scene.materials.get_mut(&mat_id) {
                m.preset = format!("imported:{pidx}");
                m.base_color = [
                    part.base_color_factor[0],
                    part.base_color_factor[1],
                    part.base_color_factor[2],
                    1.0,
                ];
                m.metallic = part.metallic_factor;
                m.roughness = part.roughness_factor;
                m.emissive = part.mesh.emission;
                m.alpha_cutoff = part.alpha_cutoff;
                m.double_sided = part.double_sided;
                m.alpha_blend = part.alpha_blend;
                m.detail_bump = part.normal_scale;
                if let Some(k) = base_key {
                    m.textures.insert("base_color".into(), k);
                }
                if let Some(k) = mr_key {
                    m.textures.insert("metallic_roughness".into(), k);
                }
                if let Some(k) = em_key {
                    m.textures.insert("emissive".into(), k);
                }
                if let Some(k) = norm_key {
                    m.textures.insert("normal".into(), k);
                }
            }

            let skel_pose = if is_skinned {
                let bone_count = imported.skeleton_joints.len().max(1);
                self.skinned_asset_stash.insert(
                    eid.0,
                    StashedSkinnedMesh {
                        vertices: verts.clone(),
                        indices: part.mesh.indices.clone(),
                        texcoords: part.texcoords.clone(),
                        tangents: tangents.clone(),
                        emission: part.mesh.emission,
                        joints: part.skin_joints.clone(),
                        weights: part.skin_weights.clone(),
                    },
                );
                let desc = SkinnedMeshDesc {
                    entity_id: eid.0,
                    indexed_draw_index: None,
                    positions: verts.iter().map(|v| v.position).collect(),
                    normals: verts.iter().map(|v| v.normal).collect(),
                    uvs: part.texcoords.clone(),
                    tangents,
                    indices: part.mesh.indices.clone(),
                    joints: part.skin_joints.clone(),
                    weights: part.skin_weights.clone(),
                    morph_deltas: Vec::new(),
                };
                if renderer.register_skinned_mesh(&desc).is_ok() {
                    self.registered_skinned_entities.insert(eid.0);
                }
                Some(SkeletonPoseRef {
                    skeleton_asset: imported.source_path.clone(),
                    asset_id: source_asset_id_str.clone(),
                    bone_matrices: vec![Mat4::IDENTITY.to_cols_array_2d(); bone_count],
                    morph_weights: [0.0; 52],
                    active_clip: imported.animations.first().map(|a| a.name.clone()),
                    clip_time: 0.0,
                })
            } else {
                None
            };

            if let Some(ent) = self.scene.get_mut(eid) {
                ent.tags.insert("imported".into());
                if is_col {
                    ent.tags.insert("collision".into());
                    ent.physics = Some(PhysicsComponentRef {
                        body_type: "Static".to_string(),
                        collider_shape: "Mesh".to_string(),
                        half_extents: [
                            ((bmax[0] - bmin[0]) * 0.5).max(0.05),
                            ((bmax[1] - bmin[1]) * 0.5).max(0.05),
                            ((bmax[2] - bmin[2]) * 0.5).max(0.05),
                        ],
                        ..Default::default()
                    });
                }
                if is_convcolonly {
                    ent.tags.insert("collision_only".into());
                    ent.mesh = None;
                } else {
                    ent.material = Some(mat_id);
                    ent.mesh = Some(MeshRef {
                        asset_path: mesh_key,
                        asset_id: source_asset_id_str.clone(),
                        submesh_index: pidx as u32,
                        bounds_min: bmin,
                        bounds_max: bmax,
                        ..Default::default()
                    });
                }
                ent.skeleton_pose = skel_pose;
            }
            self.scene.reparent(eid, Some(self.root_entity_id));
            self.imported_entity_ids.push(eid);
        }

        if !keep_camera {
            self.set_active_camera(imported.suggested_camera());
        }
        self.scene.propagate_transforms();

        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_bridge_aux_fallback();
            let _ = self.commit_with_aux(tx, aux_after);
        }
    }

    /// Reconcile `EditorState::scene` (e.g. after `native_agent_build_game`) into `UnifiedScene`
    /// while preserving rich `MeshRef`/`MaterialGraphDef`/`SkeletonPoseRef` metadata.
    pub fn ingest_from_editor(&mut self, editor: &EditorState) {
        let mut incoming_ids = BTreeSet::new();
        let mut sorted: Vec<&aether_core::EntityNode> = editor.scene.nodes_iter().collect();
        sorted.sort_by_key(|n| n.id);

        for node in sorted {
            let eid = EntityId(u64::from(node.id));
            incoming_ids.insert(eid);
            let mat_id = self.ensure_material_for_preset(&node.material_preset);
            let existing = self.scene.entities.contains_key(&eid);
            let kind_guess = node
                .tags
                .iter()
                .find(|t| {
                    matches!(
                        t.as_str(),
                        "monolith"
                            | "crystal"
                            | "orb"
                            | "tower"
                            | "knot"
                            | "spire"
                            | "arch"
                            | "drone"
                            | "cube"
                            | "plane"
                            | "sphere"
                    )
                })
                .map(|s| format!("primitive:{s}"))
                .unwrap_or_else(|| "primitive:cube".to_string());

            if existing {
                if let Some(ent) = self.scene.get_mut(eid) {
                    ent.name = node.name.clone();
                    ent.parent = node.parent.map(|p| EntityId(u64::from(p)));
                    ent.children = node.children.iter().map(|&c| EntityId(u64::from(c))).collect();
                    ent.transform = Transform::from_trs(node.local_pos, node.local_rot, node.local_scale);
                    ent.world_matrix = node.world_matrix.to_cols_array_2d();
                    ent.visible = node.visible;
                    ent.tags = node.tags.iter().cloned().collect();
                    ent.material = Some(mat_id);
                    if eid != self.root_entity_id && ent.mesh.is_none() {
                        ent.mesh = Some(MeshRef {
                            asset_path: kind_guess,
                            bounds_min: [-0.5, -0.5, -0.5],
                            bounds_max: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                    }
                }
            } else {
                let mut ent = UnifiedEntity::new(eid, node.name.clone());
                ent.parent = node.parent.map(|p| EntityId(u64::from(p)));
                ent.children = node.children.iter().map(|&c| EntityId(u64::from(c))).collect();
                ent.transform = Transform::from_trs(node.local_pos, node.local_rot, node.local_scale);
                ent.world_matrix = node.world_matrix.to_cols_array_2d();
                ent.visible = node.visible;
                ent.tags = node.tags.iter().cloned().collect();
                ent.material = Some(mat_id);
                if eid != self.root_entity_id {
                    ent.mesh = Some(MeshRef {
                        asset_path: kind_guess,
                        bounds_min: [-0.5, -0.5, -0.5],
                        bounds_max: [0.5, 0.5, 0.5],
                        ..Default::default()
                    });
                }
                if let Some(src) = &node.prefab_source {
                    ent.prefab_instance = Some(PrefabInstance {
                        prefab_name: src.clone(),
                        instance_index: 0,
                        overrides: BTreeMap::new(),
                    });
                }
                self.scene.insert_entity(ent);
            }
        }
        self.scene.propagate_transforms();
    }

    /// Update `EditorState::scene` & `selected_entity` from canonical `UnifiedScene`.
    pub fn sync_editor_from_unified(&self, editor: &mut EditorState) {
        editor.scene = self.scene.to_scene_graph();
        editor.selected_entity = self
            .selected_entity
            .and_then(|id| u32::try_from(id.0).ok());
    }

    /// Project the authoritative `UnifiedScene` 1:1 into `ToolRuntime::world` so `observe`,
    /// `native_scene_graph`, the renderer, `query_screen`, and `playtest_run` all see the exact
    /// same non-root entities with identical IDs (`runtime_id == entity_id.0 as i32`).
    pub fn sync_runtime_from_unified(&mut self, runtime: &mut ToolRuntime) {
        self.pending_runtime_despawns.clear();
        self.runtime_to_unified.clear();
        self.last_reconciled_rt_pose.clear();
        self.last_reconciled_rt_material.clear();

        runtime.world.scene = self.scene.name.clone();
        runtime.player_speed = self.scene.player_speed;

        let mut keep_ids = BTreeSet::new();
        for ent in self.scene.entities.values() {
            if ent.id == self.root_entity_id || aether_core::sim::is_root_entity(ent) {
                continue;
            }
            let Ok(rid) = i32::try_from(ent.id.0) else {
                continue;
            };
            keep_ids.insert(rid);

            let pos = ent.transform.translation;
            let q = Quat::from_array(ent.transform.rotation).normalize();
            let fz = q * Vec3::Z;
            let yaw = fz.x.atan2(fz.z);
            let scale = ((ent.transform.scale[0].abs()
                + ent.transform.scale[1].abs()
                + ent.transform.scale[2].abs())
                / 3.0)
                .max(0.01);

            runtime.world.upsert_with_id(aether_agent::Entity {
                id: rid,
                name: ent.name.clone(),
                tags: ent.tags.clone(),
                x: pos[0],
                y: pos[1],
                z: pos[2],
                yaw,
                scale,
            });
            self.runtime_to_unified.insert(rid, ent.id);
            self.last_reconciled_rt_pose
                .insert(rid, (pos[0], pos[1], pos[2], yaw, scale));

            let unified_preset = ent
                .material
                .and_then(|mid| self.scene.materials.get(&mid))
                .map(|m| m.preset.as_str());
            if let Some(preset) = unified_preset {
                let rt_mat = map_preset_to_runtime_material(preset);
                if preset != "metal_dark" && preset != "default" {
                    runtime.set_entity_material_direct(rid, rt_mat);
                    self.last_reconciled_rt_material
                        .insert(rid, Some(rt_mat.to_string()));
                } else {
                    runtime.clear_entity_material_direct(rid);
                }
            } else {
                runtime.clear_entity_material_direct(rid);
            }
        }

        runtime.world.retain_ids(&keep_ids);
        if let Ok(next_i32) = i32::try_from(self.scene.next_entity_id()) {
            runtime.world.set_next_id(next_i32);
        }
    }

    /// Attach or update skeletal animation pose from `EditorState::anim_editor` onto matching hero/rigged entities.
    pub fn sync_anim_editor_pose(&mut self, editor: &mut EditorState) {
        let (frame, gpu_pose) = editor
            .anim_editor
            .evaluate_gpu_pose(editor.anim_editor.playback_time, 0.0);
        let bone_mats: Vec<[[f32; 4]; 4]> = if !gpu_pose.bone_matrices.is_empty() {
            gpu_pose.bone_matrices
        } else {
            frame
                .joints
                .iter()
                .map(|j| {
                    let rot = Quat::from_euler(
                        EulerRot::YXZ,
                        j.local_rot_deg[1].to_radians(),
                        j.local_rot_deg[0].to_radians(),
                        j.local_rot_deg[2].to_radians(),
                    );
                    Transform::from_trs(
                        Vec3::from_array(j.world_pos),
                        rot,
                        Vec3::from_array(j.local_scale),
                    )
                    .local_matrix()
                    .to_cols_array_2d()
                })
                .collect()
        };
        let mut morph_weights = [0.0f32; 52];
        for (i, &w) in gpu_pose.morph_weights.iter().take(52).enumerate() {
            morph_weights[i] = w;
        }
        for (i, &w) in editor.morph_rig.weights.iter().take(52).enumerate() {
            if w.abs() > 1e-6 {
                morph_weights[i] = w;
            }
        }
        for (name, w) in &frame.active_facs {
            if let Some(idx) = aether_core::MorphTargetRig::channel_index(name) {
                morph_weights[idx] = (*w).clamp(0.0, 1.0);
            }
        }

        let mut targets: Vec<EntityId> = self
            .scene
            .entities
            .iter()
            .filter(|(_, e)| {
                e.tags.contains("hero") || e.tags.contains("rigged") || e.name.contains("Hero")
            })
            .map(|(&id, _)| id)
            .collect();
        if targets.is_empty() {
            if let Some((&id, _)) = self
                .scene
                .entities
                .iter()
                .find(|(_, e)| e.skeleton_pose.is_some())
            {
                targets.push(id);
            }
        }
        if targets.is_empty() && !bone_mats.is_empty() {
            let hero_id = self.scene.spawn("Hero");
            let mat_id = self.ensure_material_for_preset("ember");
            if let Some(ent) = self.scene.get_mut(hero_id) {
                ent.transform = Transform::from_trs(
                    Vec3::new(-1.2, 2.0, 3.0),
                    Quat::IDENTITY,
                    Vec3::new(1.8, 2.6, 1.8),
                );
                ent.tags.insert("hero".to_string());
                ent.tags.insert("rigged".to_string());
                ent.material = Some(mat_id);
                ent.mesh = Some(MeshRef {
                    asset_path: "primitive:sphere".to_string(),
                    bounds_min: [-0.5, -0.5, -0.5],
                    bounds_max: [0.5, 0.5, 0.5],
                    ..Default::default()
                });
            }
            self.scene.reparent(hero_id, Some(self.root_entity_id));
            self.scene.propagate_transforms();
            targets.push(hero_id);
        }

        for eid in targets {
            if let Some(ent) = self.scene.get_mut(eid) {
                let prev_aid = ent.skeleton_pose.as_ref().and_then(|sp| sp.asset_id.clone());
                ent.skeleton_pose = Some(SkeletonPoseRef {
                    skeleton_asset: editor.anim_editor.preset_name.clone(),
                    asset_id: prev_aid,
                    bone_matrices: bone_mats.clone(),
                    morph_weights,
                    active_clip: Some(frame.active_clip.clone()),
                    clip_time: frame.time_s,
                });
            }
        }
    }

    /// Handle `native_scene_graph` directly against canonical `UnifiedScene` with deterministic `UndoStack`
    /// and transaction-aware grouping (mutations inside `begin_tx` do not push intermediate undo entries).
    pub fn handle_scene_graph(
        &mut self,
        args: &Value,
        editor: &mut EditorState,
    ) -> Result<Value, String> {
        let t0 = Instant::now();
        let action = args["action"].as_str().unwrap_or("inspect");
        let mut extra = json!({});

        let mutating = !matches!(action, "inspect" | "select" | "undo" | "redo");
        let implicit_tx = if mutating && self.scene.active_tx_depth() == 0 {
            let aux = self.capture_bridge_aux_fallback();
            Some(self.begin_tx(&format!("scene_graph:{action}"), aux))
        } else {
            None
        };

        let res: Result<(), String> = (|| {
            match action {
                "inspect" => {}
                "spawn" | "add" => {
                    let name = args["name"].as_str().unwrap_or("Actor");
                    let pos = read_vec3_any(args, &["pos", "position"]).unwrap_or([0.0, 0.0, 0.0]);
                    let rot = read_vec3_any(args, &["rot", "rotation"]).unwrap_or([0.0, 0.0, 0.0]);
                    let scale = read_vec3_any(args, &["scale"]).unwrap_or([1.0, 1.0, 1.0]);
                    let mat_preset = args["material_preset"]
                        .as_str()
                        .or_else(|| args["preset"].as_str())
                        .unwrap_or("default")
                        .to_string();
                    let mut tags: BTreeSet<String> = args["tags"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default();
                    if let Some(kind) = args["kind"].as_str() {
                        tags.insert(kind.to_string());
                    }
                    let parent = if args.get("parent").is_some_and(Value::is_null) {
                        None
                    } else {
                        parse_u64_id(args.get("parent"))
                            .map(EntityId)
                            .filter(|pid| self.scene.get(*pid).is_some())
                            .or(Some(self.root_entity_id))
                    };

                    let mat_id = self.ensure_material_for_preset(&mat_preset);
                    let kind_mesh = args["kind"]
                        .as_str()
                        .map(|k| format!("primitive:{}", normalize_primitive_kind(k)))
                        .unwrap_or_else(|| "primitive:cube".to_string());

                    let eid = self.scene.spawn(name);
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.transform = Transform::from_trs(
                            Vec3::from_array(pos),
                            euler_deg_to_quat(rot),
                            Vec3::from_array(scale),
                        );
                        ent.material = Some(mat_id);
                        ent.tags = tags;
                        ent.mesh = Some(MeshRef {
                            asset_path: kind_mesh,
                            bounds_min: [-0.5, -0.5, -0.5],
                            bounds_max: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                        let is_trigger_tag = ent.tags.iter().any(|t| {
                            matches!(
                                t.to_ascii_lowercase().as_str(),
                                "key" | "pickup" | "goal" | "exit" | "trigger" | "hazard" | "enemy"
                            )
                        });
                        ent.physics = Some(PhysicsComponentRef {
                            body_type: if ent.tags.iter().any(|t| t.eq_ignore_ascii_case("player")) {
                                "Dynamic".into()
                            } else {
                                "Static".into()
                            },
                            half_extents: [
                                0.5 * scale[0].abs().max(0.01),
                                0.5 * scale[1].abs().max(0.01),
                                0.5 * scale[2].abs().max(0.01),
                            ],
                            is_trigger: is_trigger_tag,
                            ..Default::default()
                        });
                    }
                    if let Some(pid) = parent {
                        self.scene.reparent(eid, Some(pid));
                    }
                    self.selected_entity = Some(eid);
                    extra = json!({ "spawned_id": eid.0 });
                }
                "transform" | "set_transform" => {
                    let id = parse_u64_id(args.get("id"))
                        .map(EntityId)
                        .or(self.selected_entity)
                        .ok_or_else(|| "missing entity id".to_string())?;
                    let ent = self
                        .scene
                        .get_mut(id)
                        .ok_or_else(|| format!("entity {} not found", id.0))?;
                    let old_pos = ent.transform.translation;
                    let old_rot = Quat::from_array(ent.transform.rotation).normalize();
                    let old_scale = ent.transform.scale;
                    let new_pos = read_vec3_any(args, &["pos", "position"]).unwrap_or(old_pos);
                    let new_rot = read_vec3_any(args, &["rot", "rotation"])
                        .map(euler_deg_to_quat)
                        .unwrap_or(old_rot);
                    let new_scale = read_vec3_any(args, &["scale"]).unwrap_or(old_scale);
                    ent.transform = Transform::from_trs(
                        Vec3::from_array(new_pos),
                        new_rot,
                        Vec3::from_array(new_scale),
                    );
                    if let Some(phys) = &mut ent.physics {
                        phys.half_extents = [
                            0.5 * new_scale[0].abs().max(0.01),
                            0.5 * new_scale[1].abs().max(0.01),
                            0.5 * new_scale[2].abs().max(0.01),
                        ];
                    }
                    extra = json!({ "transformed_id": id.0 });
                }
                "reparent" => {
                    let id = parse_u64_id(args.get("id"))
                        .map(EntityId)
                        .or(self.selected_entity)
                        .ok_or_else(|| "missing entity id".to_string())?;
                    if self.scene.get(id).is_none() {
                        return Err(format!("entity {} not found", id.0));
                    }
                    let new_parent = parse_u64_id(args.get("parent")).map(EntityId);
                    self.scene.reparent(id, new_parent);
                    extra = json!({ "reparented_id": id.0, "parent": new_parent.map(|p| p.0) });
                }
                "delete" | "remove" => {
                    let id = parse_u64_id(args.get("id"))
                        .map(EntityId)
                        .or(self.selected_entity)
                        .ok_or_else(|| "missing entity id".to_string())?;
                    if id == self.root_entity_id {
                        return Err("cannot delete root World node".to_string());
                    }
                    if self.scene.delete(id).is_none() {
                        return Err(format!("entity {} not found", id.0));
                    }
                    let removed_rids: Vec<i32> = self
                        .runtime_to_unified
                        .iter()
                        .filter(|(_, &v)| v == id)
                        .map(|(&k, _)| k)
                        .collect();
                    for rid in removed_rids {
                        self.runtime_to_unified.remove(&rid);
                        self.last_reconciled_rt_pose.remove(&rid);
                        self.last_reconciled_rt_material.remove(&rid);
                        self.pending_runtime_despawns.push(rid);
                    }
                    if self.selected_entity == Some(id) {
                        self.selected_entity = Some(self.root_entity_id);
                    }
                    extra = json!({ "deleted_id": id.0 });
                }
                "select" => {
                    let id = parse_u64_id(args.get("id")).map(EntityId);
                    if let Some(eid) = id {
                        if self.scene.get(eid).is_none() {
                            return Err(format!("entity {} not found", eid.0));
                        }
                    }
                    self.selected_entity = id;
                }
                "set_material_preset" => {
                    let id = parse_u64_id(args.get("id"))
                        .map(EntityId)
                        .or(self.selected_entity)
                        .ok_or_else(|| "missing entity id".to_string())?;
                    if self.scene.get(id).is_none() {
                        return Err(format!("entity {} not found", id.0));
                    }
                    let preset = args["preset"]
                        .as_str()
                        .or_else(|| args["material_preset"].as_str())
                        .unwrap_or("default")
                        .to_string();
                    let mat_id = self.ensure_material_for_preset(&preset);
                    if let Some(ent) = self.scene.get_mut(id) {
                        ent.material = Some(mat_id);
                    }
                    extra = json!({ "entity_id": id.0, "material_preset": preset });
                }
                "undo" => {
                    let step = self.undo_with_aux_step();
                    let undone = step.is_some();
                    if let Some((true, aux)) = step {
                        self.pending_aux_restore = Some(aux);
                    }
                    extra = json!({ "undone": undone });
                }
                "redo" => {
                    let step = self.redo_with_aux_step();
                    let redone = step.is_some();
                    if let Some((true, aux)) = step {
                        self.pending_aux_restore = Some(aux);
                    }
                    extra = json!({ "redone": redone });
                }
                "spawn_prefab" => {
                    let prefab_name = args["prefab"].as_str().unwrap_or("guard_tower");
                    let root_name = args["name"].as_str().unwrap_or(prefab_name);
                    let pos = read_vec3_any(args, &["pos", "position"]).unwrap_or([0.0, 0.0, 0.0]);
                    let base_mat = self.ensure_material_for_preset("stone_moss");
                    let beacon_mat = self.ensure_material_for_preset("gold_polished");

                    let root_id = self.scene.spawn(root_name);
                    if let Some(ent) = self.scene.get_mut(root_id) {
                        ent.transform = Transform::from_trs(Vec3::from_array(pos), Quat::IDENTITY, Vec3::ONE);
                        ent.material = Some(base_mat);
                        ent.tags.insert("prefab".into());
                        ent.tags.insert(prefab_name.into());
                        ent.prefab_instance = Some(PrefabInstance {
                            prefab_name: prefab_name.into(),
                            instance_index: 0,
                            overrides: BTreeMap::new(),
                        });
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:tower".into(),
                            bounds_min: [-0.5, -0.5, -0.5],
                            bounds_max: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                    }
                    self.scene.reparent(root_id, Some(self.root_entity_id));

                    let beacon_id = self.scene.spawn(format!("{root_name}_Beacon"));
                    if let Some(ent) = self.scene.get_mut(beacon_id) {
                        ent.transform = Transform::from_trs(
                            Vec3::new(0.0, 2.5, 0.0),
                            Quat::IDENTITY,
                            Vec3::splat(0.5),
                        );
                        ent.material = Some(beacon_mat);
                        ent.tags.insert("light".into());
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:crystal".into(),
                            bounds_min: [-0.5, -0.5, -0.5],
                            bounds_max: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                    }
                    self.scene.reparent(beacon_id, Some(root_id));
                    self.selected_entity = Some(root_id);
                    extra = json!({ "prefab": prefab_name, "spawned_ids": [root_id.0, beacon_id.0] });
                }
                other => {
                    return Err(format!("unknown native_scene_graph action '{other}'"));
                }
            }
            Ok(())
        })();

        match res {
            Ok(()) => {
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_bridge_aux_fallback();
                    let _ = self.commit_with_aux(tx, aux_after);
                }
            }
            Err(e) => {
                if let Some(tx) = implicit_tx {
                    let _ = self.rollback(tx);
                }
                return Err(e);
            }
        }

        self.scene.propagate_transforms();
        self.sync_editor_from_unified(editor);
        self.last_cpu_tick_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let nodes = self.scene_nodes_json();
        Ok(json!({
            "ok": true,
            "action": action,
            "selected_entity": self.selected_entity.map(|e| e.0),
            "entity_count": self.scene.len(),
            "player_speed": self.scene.player_speed,
            "undo_depth": self.scene.undo_len(),
            "redo_depth": self.scene.redo_len(),
            "extra": extra,
            "nodes": nodes,
        }))
    }

    pub fn scene_nodes_json(&self) -> Vec<Value> {
        let mut out = Vec::with_capacity(self.scene.entities.len());
        for ent in self.scene.entities.values() {
            let q = Quat::from_array(ent.transform.rotation).normalize();
            let (rx, ry, rz) = q.to_euler(EulerRot::YXZ);
            let rot_deg = [ry.to_degrees(), rx.to_degrees(), rz.to_degrees()];
            let pos = ent.transform.translation;
            let scale = ent.transform.scale;
            let world_pos = [
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            ];
            let kind = ent
                .tags
                .iter()
                .next()
                .cloned()
                .unwrap_or_else(|| "Actor".to_string());
            let mat_preset = ent
                .material
                .and_then(|mid| self.scene.materials.get(&mid))
                .map(|m| m.preset.clone())
                .unwrap_or_else(|| "default".to_string());
            let children: Vec<u64> = ent.children.iter().map(|c| c.0).collect();
            let tags: Vec<&str> = ent.tags.iter().map(String::as_str).collect();
            out.push(json!({
                "id": ent.id.0,
                "name": ent.name,
                "kind": kind,
                "parent": ent.parent.map(|p| p.0),
                "children": children,
                "pos": pos,
                "position": pos,
                "rot": rot_deg,
                "rotation": rot_deg,
                "scale": scale,
                "world_pos": world_pos,
                "material_preset": mat_preset,
                "tags": tags,
                "visible": ent.visible,
                "prefab_source": ent.prefab_instance.as_ref().map(|p| p.prefab_name.clone()),
            }));
        }
        out
    }

    /// Build 1:1 `RenderSceneSnapshot` from canonical `UnifiedScene` and sync to `Renderer`
    /// (plus GPU skinning frame uploads, weather state, and material graphs).
    #[allow(clippy::too_many_arguments)]
    pub fn sync_to_renderer(
        &mut self,
        renderer: &mut Renderer,
        camera_override: Option<Camera>,
        active_light: Light,
        point_lights_extra: &[PointLight],
        dynamic_lights: &[DynamicLightGpu],
        weather_sys: &aether_core::WeatherSystem,
    ) -> Result<BindlessSyncStats, RenderError> {
        self.scene.propagate_transforms();
        self.scene_generation += 1;

        // Sync weather into UnifiedScene.weather and Renderer::set_weather_state
        let ws = WeatherState::from_weather_system(weather_sys);
        self.scene.weather = ws.clone();
        renderer.set_weather_state(WeatherShaderState {
            time_sec: weather_sys.time_s,
            rain_intensity: ws.rain_intensity,
            wetness: ws.surface_wetness,
            puddle_coverage: ws.puddle_level,
            snow_accumulation: ws.snow_coverage,
            snow_height_min: -1.0e5,
            wind_strength: ws.wind_speed,
            wind_direction: ws.wind_direction_xz,
            gust_strength: ws.gust_strength,
            ripple_scale: 1.0,
        });

        let cam_def = camera_override
            .or_else(|| self.active_camera_def())
            .map(RenderCameraDef::from);

        // Build directional & point lights from UnifiedScene + session extras
        let mut dir_light = Some(active_light);
        let mut point_lights = point_lights_extra.to_vec();
        let mut decals: Vec<ProjectedDecal> = Vec::new();
        let mut water_volumes: Vec<RenderWaterVolumeDesc> = Vec::new();

        for ent in self.scene.entities.values() {
            if !ent.visible {
                continue;
            }
            let m = Mat4::from_cols_array_2d(&ent.world_matrix);
            let (_, rot, _) = m.to_scale_rotation_translation();
            let world_pos = [ent.world_matrix[3][0], ent.world_matrix[3][1], ent.world_matrix[3][2]];
            let world_fwd = (rot * Vec3::NEG_Z).normalize_or_zero().to_array();

            if let Some(l) = &ent.light {
                match l.kind {
                    LightKind::Directional => {
                        let toward = (-Vec3::from_array(world_fwd)).normalize_or_zero().to_array();
                        dir_light = Some(Light {
                            direction: toward,
                            color: l.color,
                            intensity: l.intensity,
                        });
                    }
                    LightKind::Point | LightKind::Area => {
                        if point_lights.len() < MAX_POINT_LIGHTS {
                            point_lights.push(PointLight::point(
                                world_pos,
                                l.color,
                                l.intensity,
                                l.radius,
                                l.cast_shadows,
                            ));
                        }
                    }
                    LightKind::Spot => {
                        if point_lights.len() < MAX_POINT_LIGHTS {
                            point_lights.push(PointLight::spot(
                                world_pos,
                                world_fwd,
                                l.outer_cone_deg,
                                l.color,
                                l.intensity,
                                l.radius,
                                l.cast_shadows,
                            ));
                        }
                    }
                }
            }
            if let Some(d) = &ent.decal {
                if decals.len() < MAX_PROJECTED_DECALS {
                    decals.push(ProjectedDecal {
                        center: world_pos,
                        radius: d.radius,
                        normal: d.normal,
                        opacity: d.opacity,
                        color: d.color,
                        emissive: d.emissive,
                    });
                }
            }
            if let Some(wv) = &ent.water_volume {
                let tint = ent
                    .material
                    .and_then(|mid| self.scene.materials.get(&mid))
                    .map(|mat| [mat.base_color[0], mat.base_color[1], mat.base_color[2]])
                    .unwrap_or([0.16, 0.45, 0.58]);
                water_volumes.push(RenderWaterVolumeDesc {
                    entity_id: ent.id.0,
                    bounds_min: [
                        world_pos[0] - wv.half_extents[0],
                        world_pos[1] - wv.half_extents[1],
                        world_pos[2] - wv.half_extents[2],
                    ],
                    bounds_max: [
                        world_pos[0] + wv.half_extents[0],
                        world_pos[1] + wv.half_extents[1],
                        world_pos[2] + wv.half_extents[2],
                    ],
                    wave_scale: wv.wave_scale,
                    wave_speed: wv.wave_speed,
                    absorption: wv.absorption,
                    ior: wv.ior,
                    color_tint: tint,
                });
            }
        }

        // Convert materials (+ compile material graphs if graph_nodes present)
        let mut materials: Vec<RenderMaterialDesc> = Vec::with_capacity(self.scene.materials.len() + 1);
        materials.push(RenderMaterialDesc {
            handle: RenderMaterialHandle(0),
            generation: 1,
            ..Default::default()
        });
        for mat in self.scene.materials.values() {
            let mat_hash = hash_material_def(mat);
            let gen_val = match self.material_hashes.get(&mat.id) {
                Some(&(prev_h, prev_g)) if prev_h == mat_hash => prev_g,
                Some(&(_, prev_g)) => {
                    let ng = prev_g + 1;
                    self.material_hashes.insert(mat.id, (mat_hash, ng));
                    ng
                }
                None => {
                    self.material_hashes.insert(mat.id, (mat_hash, 1));
                    1
                }
            };
            // Preserve MaterialExtras::is_active() fast-path for standard PBR
            let ior = if (mat.ior - 1.5).abs() < 1e-4
                && mat.water_strength == 0.0
                && mat.clearcoat == 0.0
            {
                0.0
            } else {
                mat.ior
            };
            let extras = MaterialExtras {
                sss_color: mat.sss_color,
                sss_strength: mat.sss_strength,
                sss_wrap: mat.sss_wrap,
                clearcoat: mat.clearcoat,
                clearcoat_roughness: mat.clearcoat_roughness,
                ior,
                hair_strength: mat.hair_strength,
                hair_primary_shift: mat.hair_primary_shift,
                hair_secondary_shift: mat.hair_secondary_shift,
                hair_scatter: mat.hair_scatter,
                water_strength: mat.water_strength,
                water_wave_scale: mat.water_wave_scale,
                water_wave_speed: mat.water_wave_speed,
                water_absorption: mat.water_absorption,
                sheen_strength: mat.sheen_strength,
                detail_bump: mat.detail_bump,
            };
            let tex_handle = |slot: &str| -> Option<RenderTextureHandle> {
                mat.textures
                    .get(slot)
                    .and_then(|k| self.texture_keys.get(k).copied())
            };
            let normal_scale = if mat.detail_bump > 0.0 {
                mat.detail_bump
            } else {
                1.0
            };
            materials.push(RenderMaterialDesc {
                handle: RenderMaterialHandle(mat.id.0 as u32),
                base_color_factor: mat.base_color,
                emissive_factor: mat.emissive,
                metallic: mat.metallic,
                roughness: mat.roughness,
                normal_scale,
                alpha_cutoff: if mat.textures.contains_key("base_color") || mat.base_color[3] < 0.999 {
                    mat.alpha_cutoff
                } else {
                    0.0
                },
                double_sided: mat.double_sided,
                alpha_blend: mat.alpha_blend,
                base_color_tex: tex_handle("base_color"),
                metallic_roughness_tex: tex_handle("metallic_roughness"),
                emissive_tex: tex_handle("emissive"),
                normal_tex: tex_handle("normal"),
                extras,
                generation: gen_val,
            });

            if !mat.graph_nodes.is_empty() {
                let graph_hash = hash_material_graph_def(mat);
                let needs_compile = self
                    .compiled_mat_graphs
                    .get(&mat.id)
                    .is_none_or(|&(h, _)| h != graph_hash);
                if needs_compile {
                    if let Some(graph) = lower_material_graph(mat) {
                        if let Ok(compiled) =
                            Renderer::compile_material_graph(&graph, &[MaterialCompileTarget::Wgsl])
                        {
                            if let Ok(handle) = renderer.register_material_graph(compiled) {
                                self.compiled_mat_graphs.insert(mat.id, (graph_hash, handle));
                            }
                        }
                    }
                }
            } else {
                self.compiled_mat_graphs.remove(&mat.id);
            }
        }

        // Convert entities + auto-register skinned meshes if skeleton_pose is present
        let mut render_entities: Vec<RenderEntityDesc> = Vec::new();
        let mut used_mesh_keys: BTreeSet<String> = BTreeSet::new();
        type SkinnedUpload = (u64, Vec<[[f32; 4]; 4]>, [f32; 52]);
        let mut skinned_uploads: Vec<SkinnedUpload> = Vec::new();

        // Collect first so we don't borrow self mutably while iterating self.scene.entities
        struct PendingEntity {
            id: EntityId,
            world_matrix: [[f32; 4]; 4],
            mesh_key: String,
            asset_id: Option<String>,
            submesh_index: u32,
            mat_id: Option<MaterialId>,
            visible: bool,
            cast_shadows: bool,
            skeleton_pose: Option<SkeletonPoseRef>,
        }
        let mut pending = Vec::new();
        for ent in self.scene.entities.values() {
            if ent.water_volume.is_some() {
                continue;
            }
            let Some(mref) = &ent.mesh else {
                continue;
            };
            let mesh_key = if ent.skeleton_pose.is_some() {
                let sk_key = format!("skinned:{}", ent.id.0);
                if self.mesh_cache.contains_key(&sk_key) {
                    sk_key
                } else {
                    mref.asset_path.clone()
                }
            } else {
                mref.asset_path.clone()
            };
            pending.push(PendingEntity {
                id: ent.id,
                world_matrix: ent.world_matrix,
                mesh_key,
                asset_id: mref.asset_id.clone(),
                submesh_index: mref.submesh_index,
                mat_id: ent.material,
                visible: ent.visible,
                cast_shadows: mref.cast_shadows,
                skeleton_pose: ent.skeleton_pose.clone(),
            });
        }

        for pe in pending {
            let mut mesh_key = pe.mesh_key;
            if !self.mesh_cache.contains_key(&mesh_key) {
                if let Some(aid) = pe.asset_id.as_deref() {
                    let by_id = format!("asset:{aid}:part:{}", pe.submesh_index);
                    if self.mesh_cache.contains_key(&by_id) {
                        mesh_key = by_id;
                    }
                }
            }
            if !self.mesh_cache.contains_key(&mesh_key) {
                mesh_key = "primitive:cube".to_string();
            }
            if let Some(sk) = &pe.skeleton_pose {
                // Ensure distinct mesh handle per skinned entity
                let distinct_key = format!("skinned:{}", pe.id.0);
                if !self.mesh_cache.contains_key(&distinct_key) {
                    if let Some(stashed) = self.skinned_asset_stash.get(&pe.id.0).cloned() {
                        self.upsert_mesh_asset(
                            distinct_key.clone(),
                            stashed.vertices,
                            stashed.indices,
                            stashed.texcoords,
                            stashed.tangents,
                            stashed.emission,
                        );
                    } else {
                        if !self.mesh_cache.contains_key(&mesh_key) {
                            mesh_key = "primitive:cube".to_string();
                        }
                        if let Some(src) = self.mesh_cache.get(&mesh_key).cloned() {
                            self.upsert_mesh_asset(
                                distinct_key.clone(),
                                src.vertices.clone(),
                                src.indices.clone(),
                                src.texcoords.clone(),
                                src.tangents.clone(),
                                src.emission,
                            );
                        }
                    }
                }
                if self.mesh_cache.contains_key(&distinct_key) {
                    mesh_key = distinct_key;
                }
                if !self.registered_skinned_entities.contains(&pe.id.0) {
                    if let Some(cm) = self.mesh_cache.get(&mesh_key) {
                        let tangents = if cm.tangents.len() == cm.vertices.len() {
                            cm.tangents.clone()
                        } else {
                            build_fallback_tangents(&cm.vertices)
                        };
                        let bone_count = sk.bone_matrices.len().max(1);
                        let (joints, weights) = self
                            .skinned_asset_stash
                            .get(&pe.id.0)
                            .filter(|s| {
                                s.joints.len() == cm.vertices.len()
                                    && s.weights.len() == cm.vertices.len()
                            })
                            .map(|s| (s.joints.clone(), s.weights.clone()))
                            .unwrap_or_else(|| {
                                let mut min_y = f32::INFINITY;
                                let mut max_y = f32::NEG_INFINITY;
                                for v in &cm.vertices {
                                    min_y = min_y.min(v.position[1]);
                                    max_y = max_y.max(v.position[1]);
                                }
                                let span_y = (max_y - min_y).max(1.0e-4);
                                let max_b = (bone_count.min(64) - 1) as f32;
                                let mut out_j = Vec::with_capacity(cm.vertices.len());
                                let mut out_w = Vec::with_capacity(cm.vertices.len());
                                for v in &cm.vertices {
                                    if bone_count <= 1 {
                                        out_j.push([0, 0, 0, 0]);
                                        out_w.push([1.0, 0.0, 0.0, 0.0]);
                                    } else {
                                        let t = ((v.position[1] - min_y) / span_y).clamp(0.0, 1.0);
                                        let bf = t * max_b;
                                        let b0 = (bf.floor() as usize).min(bone_count - 1);
                                        let b1 = (b0 + 1).min(bone_count - 1);
                                        let frac = (bf - b0 as f32).clamp(0.0, 1.0);
                                        out_j.push([b0 as u16, b1 as u16, 0, 0]);
                                        out_w.push([1.0 - frac, frac, 0.0, 0.0]);
                                    }
                                }
                                (out_j, out_w)
                            });
                        let morph_deltas: Vec<aether_render::MorphTargetDelta> = cm
                            .vertices
                            .iter()
                            .enumerate()
                            .map(|(vi, v)| {
                                let disp = 0.08 * (0.5 + v.position[1]);
                                aether_render::MorphTargetDelta {
                                    channel: 0,
                                    vertex_index: vi as u32,
                                    pos_delta: [v.normal[0] * disp, disp, v.normal[2] * disp],
                                    normal_delta: [0.0, 0.0, 0.0],
                                }
                            })
                            .collect();
                        let desc = SkinnedMeshDesc {
                            entity_id: pe.id.0,
                            indexed_draw_index: None,
                            positions: cm.vertices.iter().map(|v| v.position).collect(),
                            normals: cm.vertices.iter().map(|v| v.normal).collect(),
                            uvs: cm.texcoords.clone(),
                            tangents,
                            indices: cm.indices.clone(),
                            joints,
                            weights,
                            morph_deltas,
                        };
                        if renderer.register_skinned_mesh(&desc).is_ok() {
                            self.registered_skinned_entities.insert(pe.id.0);
                        }
                    }
                }
                if self.registered_skinned_entities.contains(&pe.id.0) {
                    skinned_uploads.push((pe.id.0, sk.bone_matrices.clone(), sk.morph_weights));
                }
            } else if !self.mesh_cache.contains_key(&mesh_key) {
                mesh_key = "primitive:cube".to_string();
            }

            let mesh_handle = self
                .mesh_cache
                .get(&mesh_key)
                .map(|m| m.handle)
                .unwrap_or(RenderMeshHandle(1));
            used_mesh_keys.insert(mesh_key);

            let mat_handle = pe
                .mat_id
                .map(|id| RenderMaterialHandle(id.0 as u32))
                .unwrap_or(RenderMaterialHandle(0));

            let h = hash_render_entity(
                &pe.world_matrix,
                mesh_handle.0,
                mat_handle.0,
                pe.visible,
                pe.cast_shadows,
            );
            let gen_val = match self.entity_hashes.get(&pe.id) {
                Some(&(ph, pg)) if ph == h => pg,
                Some(&(_, pg)) => {
                    let ng = pg + 1;
                    self.entity_hashes.insert(pe.id, (h, ng));
                    ng
                }
                None => {
                    self.entity_hashes.insert(pe.id, (h, 1));
                    1
                }
            };
            let prev_transform = self.prev_world_matrices.insert(pe.id, pe.world_matrix);

            render_entities.push(RenderEntityDesc {
                id: pe.id.0,
                transform: pe.world_matrix,
                prev_transform,
                mesh: mesh_handle,
                material: mat_handle,
                visible: pe.visible,
                cast_shadows: pe.cast_shadows,
                generation: gen_val,
            });

            if let Some((mid, mg_handle)) = pe
                .mat_id
                .and_then(|mid| self.compiled_mat_graphs.get(&mid).map(|&(_, h)| (mid, h)))
            {
                if self.entity_mat_graph_assigned.get(&pe.id.0) != Some(&(mid, mg_handle)) {
                    renderer.assign_entity_material_graph(pe.id.0, Some(mg_handle));
                    self.entity_mat_graph_assigned
                        .insert(pe.id.0, (mid, mg_handle));
                }
            } else if self.entity_mat_graph_assigned.remove(&pe.id.0).is_some() {
                renderer.assign_entity_material_graph(pe.id.0, None);
            }
        }

        let meshes: Vec<RenderMeshAsset> = self
            .mesh_cache
            .iter()
            .filter(|(k, _)| used_mesh_keys.contains(*k))
            .map(|(_, m)| RenderMeshAsset {
                handle: m.handle,
                vertices: m.vertices.clone(),
                indices: m.indices.clone(),
                texcoords: m.texcoords.clone(),
                tangents: m.tangents.clone(),
                emission: m.emission,
                generation: m.generation,
            })
            .collect();

        let render_weather = RenderWeatherDesc {
            time_s: weather_sys.time_s,
            wetness: ws.surface_wetness,
            snow_coverage: ws.snow_coverage,
            wind_strength: ws.wind_speed,
            fog_density: ws.fog_density,
            fog_height_falloff: ws.fog_height_falloff,
            fog_color: ws.fog_color,
            bloom_intensity: 0.20,
            godray_strength: 0.45,
            clouds: VolumetricCloudsConfig {
                coverage: ws.cloud_coverage,
                density: ws.cloud_density,
                altitude_m: 1400.0,
                time_s: weather_sys.time_s,
                wind_xz: [
                    ws.wind_direction_xz[0] * ws.wind_speed,
                    ws.wind_direction_xz[1] * ws.wind_speed,
                ],
                silver_lining: 0.9,
                steps: 24,
            },
        };

        let snapshot = RenderSceneSnapshot {
            scene_generation: self.scene_generation,
            camera: cam_def,
            directional_light: dir_light,
            point_lights,
            dynamic_lights: dynamic_lights.to_vec(),
            meshes,
            textures: self.texture_cache.clone(),
            materials,
            entities: render_entities,
            weather: Some(render_weather),
            decals,
            fog_volumes: Vec::new(),
            water_volumes,
        };

        let sync_stats = renderer.try_sync_scene_snapshot(&snapshot)?;

        for (eid, bones, morphs) in skinned_uploads {
            let _ = renderer.upload_skinning_frame_slices(eid, &bones, &morphs);
        }

        Ok(sync_stats)
    }

    pub fn take_pending_aux_restore(&mut self) -> Option<AuxStateSnapshot> {
        self.pending_aux_restore.take()
    }

    pub fn registered_skinned_snapshot(&self) -> BTreeSet<u64> {
        self.registered_skinned_entities.clone()
    }

    pub fn stashed_skinned_binding(&self, entity_id: u64) -> Option<SkinnedBindingSlices<'_>> {
        self.skinned_asset_stash
            .get(&entity_id)
            .map(|s| (s.joints.as_slice(), s.weights.as_slice()))
    }

    pub fn compiled_material_graph_entry(
        &self,
        id: MaterialId,
    ) -> Option<(u64, MaterialGraphHandle)> {
        self.compiled_mat_graphs.get(&id).copied()
    }

    pub fn entity_material_graph_assigned(
        &self,
        entity_id: u64,
    ) -> Option<(MaterialId, MaterialGraphHandle)> {
        self.entity_mat_graph_assigned.get(&entity_id).copied()
    }

    fn capture_bridge_aux_fallback(&self) -> AuxStateSnapshot {
        AuxStateSnapshot {
            mode: self.source_mode,
            studio_mode: self.source_mode == SceneSourceMode::Studio,
            camera_override: self.active_camera_def(),
            active_light: Light::default(),
            ibl_intensity: 1.15,
            point_lights: Vec::new(),
            dynamic_lights: Vec::new(),
            runtime_world_snap: None,
            editor_selected_entity: self.selected_entity.and_then(|id| u32::try_from(id.0).ok()),
            weather: self.scene.weather.to_weather_system(),
            imported_scene: None,
            runtime_to_unified: self.runtime_to_unified.clone(),
            studio_entity_ids: self.studio_entity_ids.clone(),
            imported_entity_ids: self.imported_entity_ids.clone(),
            registered_skinned_entities: self.registered_skinned_entities.clone(),
            last_reconciled_rt_pose: self.last_reconciled_rt_pose.clone(),
            last_reconciled_rt_material: self.last_reconciled_rt_material.clone(),
            selected_entity: self.selected_entity,
            custom_hdr_env: None,
            audio_sources: None,
            imported_audio: None,
            legacy_indexed_meshes_active: false,
            legacy_indexed_payload: None,
            aux_mutation_epoch: 0,
            atmosphere_config: aether_render::AtmosphereConfig::default(),
            clouds: aether_render::VolumetricCloudsConfig::default(),
            cinematic_post: aether_render::CinematicPostConfig::default(),
            local_fog_volumes: Vec::new(),
            renderer_decals: Vec::new(),
            atmosphere_override: None,
            post_local_fog_volumes: Vec::new(),
            post_decals: Vec::new(),
            particles: aether_render::ParticleSystem::new(),
        }
    }

    fn restore_bridge_aux(&mut self, aux: &AuxStateSnapshot) {
        self.runtime_to_unified = aux.runtime_to_unified.clone();
        self.studio_entity_ids = aux.studio_entity_ids.clone();
        self.imported_entity_ids = aux.imported_entity_ids.clone();
        self.source_mode = aux.mode;
        self.last_reconciled_rt_pose = aux.last_reconciled_rt_pose.clone();
        self.last_reconciled_rt_material = aux.last_reconciled_rt_material.clone();
        self.selected_entity = aux.selected_entity;
        self.pending_runtime_despawns.clear();
    }

    /// Clean up GPU skinning & material graph caches after rollback, undo, redo, or scene replacement.
    pub fn cleanup_gpu_caches_for_scene(
        &mut self,
        renderer: &mut Renderer,
        allowed_skinned: Option<&BTreeSet<u64>>,
    ) {
        let stale_skinned: Vec<u64> = self
            .registered_skinned_entities
            .iter()
            .copied()
            .filter(|&eid| {
                let alive_and_skinned = self
                    .scene
                    .entities
                    .get(&EntityId(eid))
                    .is_some_and(|e| e.skeleton_pose.is_some());
                let allowed = allowed_skinned.is_none_or(|set| set.contains(&eid));
                !alive_and_skinned || !allowed
            })
            .collect();
        for eid in stale_skinned {
            renderer.unregister_skinned_mesh(eid);
            self.registered_skinned_entities.remove(&eid);
            self.mesh_cache.remove(&format!("skinned:{eid}"));
        }

        self.compiled_mat_graphs.retain(|mid, &mut (cached_hash, _)| {
            self.scene.materials.get(mid).is_some_and(|m| {
                !m.graph_nodes.is_empty() && hash_material_graph_def(m) == cached_hash
            })
        });

        let stale_mat_assign: Vec<u64> = self
            .entity_mat_graph_assigned
            .iter()
            .filter(|&(&eid, &(mid, assigned_handle))| {
                self.scene
                    .entities
                    .get(&EntityId(eid))
                    .is_none_or(|e| e.material != Some(mid))
                    || self
                        .compiled_mat_graphs
                        .get(&mid)
                        .is_none_or(|&(_, h)| h != assigned_handle)
            })
            .map(|(&eid, _)| eid)
            .collect();
        for eid in stale_mat_assign {
            renderer.assign_entity_material_graph(eid, None);
            self.entity_mat_graph_assigned.remove(&eid);
        }
        self.entity_hashes
            .retain(|eid, _| self.scene.entities.contains_key(eid));
        self.prev_world_matrices
            .retain(|eid, _| self.scene.entities.contains_key(eid));
        self.material_hashes
            .retain(|mid, _| self.scene.materials.contains_key(mid));
    }

    fn clear_all_gpu_scene_caches(&mut self, renderer: &mut Renderer) {
        for eid in std::mem::take(&mut self.registered_skinned_entities) {
            renderer.unregister_skinned_mesh(eid);
        }
        let assigned_eids: Vec<u64> = self.entity_mat_graph_assigned.keys().copied().collect();
        for eid in assigned_eids {
            renderer.assign_entity_material_graph(eid, None);
        }
        self.entity_mat_graph_assigned.clear();
        self.compiled_mat_graphs.clear();
        self.mesh_cache.retain(|k, _| !k.starts_with("skinned:"));
        self.skinned_asset_stash.clear();
        self.entity_hashes.clear();
        self.material_hashes.clear();
        self.prev_world_matrices.clear();
        self.pending_runtime_despawns.clear();
        self.last_reconciled_rt_pose.clear();
        self.last_reconciled_rt_material.clear();
        self.tx_aux_snapshots.clear();
        self.aux_undo_buf.clear();
        self.aux_redo_buf.clear();
        self.pending_aux_restore = None;
    }

    /// Begin an atomic transaction capturing both `UnifiedScene` and auxiliary host state.
    pub fn begin_tx(&mut self, label: &str, aux: AuxStateSnapshot) -> u64 {
        let mut aux_full = aux;
        aux_full.runtime_to_unified = self.runtime_to_unified.clone();
        aux_full.studio_entity_ids = self.studio_entity_ids.clone();
        aux_full.imported_entity_ids = self.imported_entity_ids.clone();
        aux_full.registered_skinned_entities = self.registered_skinned_entities.clone();
        aux_full.last_reconciled_rt_pose = self.last_reconciled_rt_pose.clone();
        aux_full.last_reconciled_rt_material = self.last_reconciled_rt_material.clone();
        aux_full.selected_entity = self.selected_entity;
        let rev_before = self.scene.revision();
        let tx = self.scene.begin_tx(label);
        self.tx_aux_snapshots.push((tx, rev_before, aux_full));
        tx.0
    }

    pub fn commit(&mut self, tx_id: u64) -> Result<(usize, usize), String> {
        let aux_after = self.capture_bridge_aux_fallback();
        self.commit_with_aux(tx_id, aux_after)
    }

    pub fn commit_with_aux(
        &mut self,
        tx_id: u64,
        mut aux_after: AuxStateSnapshot,
    ) -> Result<(usize, usize), String> {
        let tx = TxId(tx_id);
        let prev_undo_len = self.scene.undo_len();
        self.scene.commit(tx).map_err(|e| format!("{e}"))?;
        if let Some(pos) = self.tx_aux_snapshots.iter().rposition(|(id, _, _)| *id == tx) {
            let (_, rev_before, aux_before) = self.tx_aux_snapshots.remove(pos);
            if self.scene.active_tx_depth() == 0 {
                let scene_pushed = self.scene.undo_len() > prev_undo_len
                    || (prev_undo_len >= 256 && self.scene.revision() != rev_before);
                aux_after.mode = self.source_mode;
                aux_after.runtime_to_unified = self.runtime_to_unified.clone();
                aux_after.studio_entity_ids = self.studio_entity_ids.clone();
                aux_after.imported_entity_ids = self.imported_entity_ids.clone();
                aux_after.registered_skinned_entities = self.registered_skinned_entities.clone();
                aux_after.last_reconciled_rt_pose = self.last_reconciled_rt_pose.clone();
                aux_after.last_reconciled_rt_material = self.last_reconciled_rt_material.clone();
                aux_after.selected_entity = self.selected_entity;
                if scene_pushed || aux_before.differs_from(&aux_after) {
                    if self.aux_undo_buf.len() >= 256 {
                        self.aux_undo_buf.remove(0);
                    }
                    self.aux_undo_buf.push(AuxUndoEntry {
                        tx_id: Some(tx_id),
                        scene_pushed,
                        scene_undo_len_after: self.scene.undo_len(),
                        before: aux_before,
                        after: aux_after,
                    });
                    self.aux_redo_buf.clear();
                }
            }
        }
        Ok((self.scene.active_tx_depth(), self.total_undo_len()))
    }

    pub fn total_undo_len(&self) -> usize {
        self.scene.undo_len()
            + self
                .aux_undo_buf
                .iter()
                .filter(|e| !e.scene_pushed)
                .count()
    }

    pub fn total_redo_len(&self) -> usize {
        self.scene.redo_len()
            + self
                .aux_redo_buf
                .iter()
                .filter(|e| !e.scene_pushed)
                .count()
    }

    pub fn top_undo_tx_id(&self) -> Option<u64> {
        if let Some(entry) = self.aux_undo_buf.last() {
            if self.scene.undo_len() > entry.scene_undo_len_after {
                return None;
            }
            if entry.scene_pushed && self.scene.undo_len() < entry.scene_undo_len_after {
                return None;
            }
            entry.tx_id
        } else {
            None
        }
    }

    pub fn rollback(&mut self, tx_id: u64) -> Result<(AuxStateSnapshot, usize), String> {
        let tx = TxId(tx_id);
        self.scene.rollback(tx).map_err(|e| format!("{e}"))?;
        let Some(pos) = self.tx_aux_snapshots.iter().rposition(|(id, _, _)| *id == tx) else {
            return Err(format!("unknown transaction {tx_id}"));
        };
        let (_, _, aux) = self.tx_aux_snapshots.drain(pos..).next().expect("valid idx");
        self.restore_bridge_aux(&aux);
        self.scene.propagate_transforms();
        Ok((aux, self.scene.active_tx_depth()))
    }

    pub fn undo_with_aux_step(&mut self) -> Option<(bool, AuxStateSnapshot)> {
        let has_newer_untracked_scene = self
            .aux_undo_buf
            .last()
            .is_some_and(|e| self.scene.undo_len() > e.scene_undo_len_after);
        if has_newer_untracked_scene || self.aux_undo_buf.is_empty() {
            if !self.scene.undo() {
                return None;
            }
            self.scene.propagate_transforms();
            return Some((false, self.capture_bridge_aux_fallback()));
        }
        let entry = self.aux_undo_buf.pop()?;
        if entry.scene_pushed && !self.scene.undo() {
            self.aux_undo_buf.push(entry);
            return None;
        }
        if entry.scene_pushed {
            self.scene.propagate_transforms();
        }
        self.restore_bridge_aux(&entry.before);
        let restored = entry.before.clone();
        self.aux_redo_buf.push(entry);
        Some((true, restored))
    }

    pub fn undo_with_aux(&mut self) -> Option<AuxStateSnapshot> {
        self.undo_with_aux_step().map(|(_, aux)| aux)
    }

    pub fn redo_with_aux_step(&mut self) -> Option<(bool, AuxStateSnapshot)> {
        let has_older_untracked_scene = self.aux_redo_buf.last().is_some_and(|e| {
            let expected_before = if e.scene_pushed {
                e.scene_undo_len_after.saturating_sub(1)
            } else {
                e.scene_undo_len_after
            };
            self.scene.undo_len() < expected_before && self.scene.redo_len() > 0
        });
        if has_older_untracked_scene || self.aux_redo_buf.is_empty() {
            if !self.scene.redo() {
                return None;
            }
            self.scene.propagate_transforms();
            return Some((false, self.capture_bridge_aux_fallback()));
        }
        let entry = self.aux_redo_buf.pop()?;
        if entry.scene_pushed && !self.scene.redo() {
            self.aux_redo_buf.push(entry);
            return None;
        }
        if entry.scene_pushed {
            self.scene.propagate_transforms();
        }
        self.restore_bridge_aux(&entry.after);
        let restored = entry.after.clone();
        self.aux_undo_buf.push(entry);
        Some((true, restored))
    }

    pub fn redo_with_aux(&mut self) -> Option<AuxStateSnapshot> {
        self.redo_with_aux_step().map(|(_, aux)| aux)
    }

    pub fn undo(&mut self) -> bool {
        self.undo_with_aux().is_some()
    }

    pub fn redo(&mut self) -> bool {
        self.redo_with_aux().is_some()
    }

    pub fn reset_to_empty(&mut self, renderer: &mut Renderer) {
        self.clear_studio(renderer);
        self.clear_imported(renderer);
        self.runtime_to_unified.clear();
        self.clear_all_gpu_scene_caches(renderer);
        self.source_mode = SceneSourceMode::Unified;
        let mut scene = UnifiedScene::new("AetherWorld");
        let root_entity_id = scene.spawn("World");
        if let Some(root) = scene.get_mut(root_entity_id) {
            root.tags.insert("root".to_string());
        }
        scene.propagate_transforms();
        self.scene = scene;
        self.root_entity_id = root_entity_id;
        self.selected_entity = Some(root_entity_id);
        self.editor.reset();
        self.scene_path = None;
    }

    /// Open the content library that belongs to the scene at `path` (if any) and load every asset
    /// the current scene refers to. Returns what could not be loaded and why.
    pub fn load_scene_content(&mut self, path: &Path) -> Vec<(String, String)> {
        let mut library = std::mem::take(&mut self.content);
        let mut failed = Vec::new();
        let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        if let Some(root) = crate::content::ContentLibrary::find_root(&absolute) {
            if library.root() != Some(root.as_path()) {
                if let Err(e) = library.open(&root) {
                    failed.push((root.display().to_string(), e));
                }
            }
        }
        failed.extend(library.rehydrate(self));
        self.content = library;
        failed
    }

    /// Reload everything the current scene refers to from the open project.
    pub fn content_reload(&mut self) -> Vec<(String, String)> {
        let mut library = std::mem::take(&mut self.content);
        let failed = library.rehydrate(self);
        self.content = library;
        failed
    }

    /// Read-only view of an uploaded mesh.
    pub fn mesh_asset(&self, key: &str) -> Option<MeshAssetView<'_>> {
        self.mesh_cache.get(key).map(|m| MeshAssetView {
            vertices: &m.vertices,
            indices: &m.indices,
            texcoords: &m.texcoords,
            tangents: &m.tangents,
            emission: m.emission,
            generation: m.generation,
        })
    }

    pub fn has_mesh_asset(&self, key: &str) -> bool {
        self.mesh_cache.contains_key(key)
    }

    pub fn save_aether_file(&self, path: &Path) -> Result<Value, String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let text = self.scene.to_aether_text();
        fs::write(path, &text).map_err(|e| format!("write .aether {}: {e}", path.display()))?;
        Ok(json!({
            "ok": true,
            "format": "aether_scene_v1",
            "path": path.display().to_string(),
            "bytes": text.len(),
            "entities": self.scene.len(),
            "world_hash": self.deterministic_scene_hash(),
        }))
    }

    /// Incrementally hot-reload an imported mesh/scene asset in place, preserving GPU handles
    /// via `upsert_mesh_asset` / `upsert_texture_asset` (`generation += 1` -> `BindlessSceneGpu::sync`).
    pub fn hot_reload_imported_scene(
        &mut self,
        asset_id: Option<AssetId>,
        asset_path: &Path,
        imported: &ImportedScene,
        renderer: &mut Renderer,
    ) -> usize {
        let mut updated_handles = 0usize;
        let aid_str = asset_id.map(|id| id.to_string());
        let src_str = asset_path.display().to_string();

        // Update textures in place if keyed by AssetId (or fallback path)
        for (idx, img) in imported.images.iter().enumerate() {
            if let Some(aid) = asset_id {
                for srgb in [true, false] {
                    let key = format!(
                        "imported:asset:{aid}:img:{idx}:{}",
                        if srgb { "srgb" } else { "lin" }
                    );
                    if self.texture_keys.contains_key(&key) {
                        self.upsert_texture_asset(
                            key,
                            img.width,
                            img.height,
                            img.rgba.clone(),
                            srgb,
                        );
                        updated_handles += 1;
                    }
                }
            }
        }

        // Update mesh parts in place by AssetId or path key
        for (pidx, part) in imported.parts.iter().enumerate() {
            let is_skinned = !part.skin_joints.is_empty()
                && part.skin_joints.len() == part.bind_vertices.len()
                && part.skin_weights.len() == part.bind_vertices.len();
            let verts = if is_skinned {
                part.bind_vertices.clone()
            } else {
                part.mesh.vertices.clone()
            };
            let (bmin, bmax) = compute_bounds(&verts);

            if let Some(aid) = asset_id {
                let aid_key = format!("asset:{aid}:part:{pidx}");
                self.upsert_mesh_asset(
                    aid_key.clone(),
                    verts.clone(),
                    part.mesh.indices.clone(),
                    part.texcoords.clone(),
                    part.tangents.clone(),
                    part.mesh.emission,
                );
                updated_handles += 1;
            }
            let path_key = format!("imported:{src_str}:part:{pidx}");
            if self.mesh_cache.contains_key(&path_key) {
                self.upsert_mesh_asset(
                    path_key,
                    verts.clone(),
                    part.mesh.indices.clone(),
                    part.texcoords.clone(),
                    part.tangents.clone(),
                    part.mesh.emission,
                );
                updated_handles += 1;
            }

            // Keep matching UnifiedScene entities' bounds & skeleton asset paths current
            let matching_eids: Vec<EntityId> = self
                .scene
                .entities
                .iter()
                .filter_map(|(&eid, ent)| {
                    let mesh_matches = ent.mesh.as_ref().is_some_and(|m| {
                        m.submesh_index == pidx as u32
                            && ((aid_str.is_some() && m.asset_id == aid_str)
                                || m.asset_path == src_str
                                || m.asset_path == format!("imported:{src_str}:part:{pidx}"))
                    });
                    mesh_matches.then_some(eid)
                })
                .collect();

            for eid in matching_eids {
                if is_skinned {
                    let sk_key = format!("skinned:{}", eid.0);
                    self.upsert_mesh_asset(
                        sk_key,
                        verts.clone(),
                        part.mesh.indices.clone(),
                        part.texcoords.clone(),
                        part.tangents.clone(),
                        part.mesh.emission,
                    );
                    if self.registered_skinned_entities.contains(&eid.0) {
                        renderer.unregister_skinned_mesh(eid.0);
                        self.registered_skinned_entities.remove(&eid.0);
                    }
                    let desc = SkinnedMeshDesc {
                        entity_id: eid.0,
                        indexed_draw_index: None,
                        positions: verts.iter().map(|v| v.position).collect(),
                        normals: verts.iter().map(|v| v.normal).collect(),
                        uvs: part.texcoords.clone(),
                        tangents: part.tangents.clone(),
                        indices: part.mesh.indices.clone(),
                        joints: part.skin_joints.clone(),
                        weights: part.skin_weights.clone(),
                        morph_deltas: Vec::new(),
                    };
                    if renderer.register_skinned_mesh(&desc).is_ok() {
                        self.registered_skinned_entities.insert(eid.0);
                    }
                }
                if let Some(ent) = self.scene.get_mut(eid) {
                    if let Some(mref) = &mut ent.mesh {
                        mref.bounds_min = bmin;
                        mref.bounds_max = bmax;
                        if mref.asset_id.is_none() {
                            mref.asset_id = aid_str.clone();
                        }
                    }
                    if let Some(sp) = &mut ent.skeleton_pose {
                        sp.skeleton_asset = src_str.clone();
                        if sp.asset_id.is_none() {
                            sp.asset_id = aid_str.clone();
                        }
                    }
                }
            }
        }
        updated_handles
    }

    /// Incrementally hot-reload a standalone texture file in place, preserving `RenderTextureHandle`.
    pub fn hot_reload_texture_asset(
        &mut self,
        asset_id: Option<AssetId>,
        asset_path: &Path,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) -> usize {
        let mut updated = 0usize;
        let path_str = asset_path.display().to_string();
        let mut keys_to_update: Vec<(String, bool)> = Vec::new();
        for (k, &handle) in &self.texture_keys {
            let matches_id = asset_id.is_some_and(|aid| k.contains(&aid.to_string()));
            let matches_path = k == &path_str || k.contains(&path_str);
            if matches_id || matches_path {
                let srgb = self
                    .texture_cache
                    .iter()
                    .find(|t| t.handle == handle)
                    .map_or(!k.ends_with(":lin"), |t| t.srgb);
                keys_to_update.push((k.clone(), srgb));
            }
        }
        if keys_to_update.is_empty() {
            let key = if let Some(aid) = asset_id {
                format!("texture:asset:{aid}")
            } else {
                format!("texture:{path_str}")
            };
            keys_to_update.push((key, true));
        }
        for (k, srgb) in keys_to_update {
            self.upsert_texture_asset(k, width, height, rgba.to_vec(), srgb);
            updated += 1;
        }
        updated
    }

    pub fn load_aether_file(&mut self, path: &Path, renderer: &mut Renderer) -> Result<Value, String> {
        let text = fs::read_to_string(path)
            .map_err(|e| format!("read .aether {}: {e}", path.display()))?;
        let mut loaded = UnifiedScene::from_aether_text(&text)
            .map_err(|e| format!("parse .aether {}: {e}", path.display()))?;
        if let Some(parent) = path.parent() {
            if parent.is_dir() {
                let _ = self.asset_registry.scan_root(parent);
            }
        }
        let rebound_count = loaded.rebind_asset_paths_from_registry(&self.asset_registry);
        loaded.propagate_transforms();

        // Pre-populate mesh_cache for any rebound/external mesh files on disk not yet cached.
        let mut disk_imports: Vec<(String, Option<String>)> = Vec::new();
        for ent in loaded.entities.values() {
            if let Some(mref) = &ent.mesh {
                if !mref.asset_path.starts_with("primitive:")
                    && !self.mesh_cache.contains_key(&mref.asset_path)
                    && Path::new(&mref.asset_path).is_file()
                {
                    disk_imports.push((mref.asset_path.clone(), mref.asset_id.clone()));
                }
            }
        }
        for (disk_path, aid_opt) in disk_imports {
            if let Ok(imp) =
                crate::asset_import::import_asset(Path::new(&disk_path), &crate::asset_import::ImportOptions::default())
            {
                for (pidx, part) in imp.parts.iter().enumerate() {
                    if let Some(aid) = aid_opt.as_deref() {
                        self.upsert_mesh_asset(
                            format!("asset:{aid}:part:{pidx}"),
                            part.mesh.vertices.clone(),
                            part.mesh.indices.clone(),
                            part.texcoords.clone(),
                            part.tangents.clone(),
                            part.mesh.emission,
                        );
                    }
                    if pidx == 0 {
                        self.upsert_mesh_asset(
                            disk_path.clone(),
                            part.mesh.vertices.clone(),
                            part.mesh.indices.clone(),
                            part.texcoords.clone(),
                            part.tangents.clone(),
                            part.mesh.emission,
                        );
                    }
                }
            }
        }

        self.clear_studio(renderer);
        self.clear_imported(renderer);
        self.runtime_to_unified.clear();
        self.clear_all_gpu_scene_caches(renderer);
        self.source_mode = SceneSourceMode::Unified;
        self.scene = loaded;

        // Ensure root entity tracking stays consistent
        self.root_entity_id = self
            .scene
            .entities
            .values()
            .find(|e| e.tags.contains("root") || e.name == "World")
            .map(|e| e.id)
            .unwrap_or_else(|| {
                let id = self.scene.spawn("World");
                if let Some(r) = self.scene.get_mut(id) {
                    r.tags.insert("root".into());
                }
                id
            });
        self.selected_entity = Some(self.root_entity_id);
        self.editor.reset();
        self.scene_path = std::path::absolute(path).ok();
        let missing = self.load_scene_content(path);
        Ok(json!({
            "ok": true,
            "format": "aether_scene_v1",
            "missing_assets": missing
                .iter()
                .map(|(id, why)| json!({"id": id, "error": why}))
                .collect::<Vec<_>>(),
            "scene_name": self.scene.name,
            "path": path.display().to_string(),
            "entities": self.scene.len(),
            "rebound_asset_paths": rebound_count,
            "world_hash": self.deterministic_scene_hash(),
        }))
    }

    /// Deterministic FNV-1a digest delegating directly to `UnifiedScene::deterministic_world_hash`.
    pub fn deterministic_scene_hash(&self) -> String {
        self.scene.deterministic_world_hash()
    }

    /// Snapshot currently active non-root scene graph entries count (excluding internal runtime entities if any).
    pub fn non_root_entity_count(&self) -> usize {
        self.scene
            .entities
            .keys()
            .filter(|&&id| id != self.root_entity_id)
            .count()
    }

    /// Collect visible entity geometry from `UnifiedScene` + `mesh_cache` + `greybox_brushes`
    /// for offscreen agent perception passes. Missing meshes are reported in `unrendered` rather
    /// than silently substituted with a fallback cube.
    pub(crate) fn collect_eyes_draws(
        &self,
        greybox_brushes: &[aether_core::GreyboxBrush],
    ) -> EyesDrawCollection {
        let mut draws = Vec::new();
        let mut unrendered = Vec::new();
        for ent in self.scene.entities.values() {
            if !ent.visible {
                continue;
            }
            if let Some(wv) = &ent.water_volume {
                let wp = [
                    ent.world_matrix[3][0],
                    ent.world_matrix[3][1],
                    ent.world_matrix[3][2],
                ];
                let x0 = wp[0] - wv.half_extents[0];
                let x1 = wp[0] + wv.half_extents[0];
                let y = wp[1] + wv.half_extents[1];
                let z0 = wp[2] - wv.half_extents[2];
                let z1 = wp[2] + wv.half_extents[2];
                let verts = vec![
                    [x0, y, z0, 0.0, 1.0, 0.0],
                    [x0, y, z1, 0.0, 1.0, 0.0],
                    [x1, y, z1, 0.0, 1.0, 0.0],
                    [x1, y, z0, 0.0, 1.0, 0.0],
                ];
                draws.push(EyesDrawSource {
                    entity_id: ent.id.0,
                    model: Mat4::IDENTITY.to_cols_array_2d(),
                    double_sided: true,
                    vertices: verts,
                    indices: vec![0, 1, 2, 0, 2, 3],
                });
                continue;
            }
            let Some(mref) = &ent.mesh else {
                continue;
            };
            let mut mesh_key = if ent.skeleton_pose.is_some() {
                let sk_key = format!("skinned:{}", ent.id.0);
                if self.mesh_cache.contains_key(&sk_key) {
                    sk_key
                } else {
                    mref.asset_path.clone()
                }
            } else {
                mref.asset_path.clone()
            };
            if !self.mesh_cache.contains_key(&mesh_key) {
                if let Some(aid) = mref.asset_id.as_deref() {
                    let by_id = format!("asset:{aid}:part:{}", mref.submesh_index);
                    if self.mesh_cache.contains_key(&by_id) {
                        mesh_key = by_id;
                    }
                }
            }
            let Some(cm) = self.mesh_cache.get(&mesh_key) else {
                unrendered.push(UnrenderedEntity {
                    entity_id: ent.id.0,
                    name: ent.name.clone(),
                    mesh_path: mref.asset_path.clone(),
                    reason: "mesh_not_in_cache".to_string(),
                });
                continue;
            };
            if cm.vertices.is_empty() || cm.indices.is_empty() {
                unrendered.push(UnrenderedEntity {
                    entity_id: ent.id.0,
                    name: ent.name.clone(),
                    mesh_path: mref.asset_path.clone(),
                    reason: "empty_mesh_geometry".to_string(),
                });
                continue;
            }
            let double_sided = ent
                .material
                .and_then(|mid| self.scene.materials.get(&mid))
                .is_some_and(|m| m.double_sided);
            let vertices: Vec<[f32; 6]> = cm
                .vertices
                .iter()
                .map(|v| {
                    [
                        v.position[0],
                        v.position[1],
                        v.position[2],
                        v.normal[0],
                        v.normal[1],
                        v.normal[2],
                    ]
                })
                .collect();
            draws.push(EyesDrawSource {
                entity_id: ent.id.0,
                model: ent.world_matrix,
                double_sided,
                vertices,
                indices: cm.indices.clone(),
            });
        }

        for (idx, brush) in greybox_brushes.iter().enumerate() {
            let matched = self
                .scene
                .entities
                .values()
                .find(|e| e.name == brush.id);
            if let Some(ent) = matched {
                if !ent.visible {
                    continue;
                }
            }
            let entity_id = matched
                .map(|e| e.id.0)
                .unwrap_or_else(|| 0x00ff_0000_0000_0001u64.wrapping_add(idx as u64));
            match aether_core::build_greybox_mesh(brush) {
                Ok(gm) => {
                    if gm.positions.is_empty() || gm.indices.is_empty() {
                        unrendered.push(UnrenderedEntity {
                            entity_id,
                            name: brush.id.clone(),
                            mesh_path: format!("greybox:{}", brush.id),
                            reason: "empty_greybox_geometry".to_string(),
                        });
                        continue;
                    }
                    let vertices: Vec<[f32; 6]> = gm
                        .positions
                        .iter()
                        .enumerate()
                        .map(|(vi, p)| {
                            let n = gm.normals.get(vi).copied().unwrap_or([0.0, 1.0, 0.0]);
                            [p[0], p[1], p[2], n[0], n[1], n[2]]
                        })
                        .collect();
                    draws.push(EyesDrawSource {
                        entity_id,
                        model: Mat4::IDENTITY.to_cols_array_2d(),
                        double_sided: false,
                        vertices,
                        indices: gm.indices,
                    });
                }
                Err(err) => {
                    unrendered.push(UnrenderedEntity {
                        entity_id,
                        name: brush.id.clone(),
                        mesh_path: format!("greybox:{}", brush.id),
                        reason: format!("greybox_build_failed: {err}"),
                    });
                }
            }
        }

        EyesDrawCollection { draws, unrendered }
    }

    /// Return structured material properties for an entity in `UnifiedScene`.
    pub(crate) fn entity_material_info(&self, entity_id: u64) -> Option<Value> {
        let ent = self.scene.entities.get(&EntityId(entity_id))?;
        let mid = ent.material?;
        let mat = self.scene.materials.get(&mid)?;
        Some(json!({
            "id": mat.id.0,
            "name": mat.name,
            "preset": mat.preset,
            "shader_model": format!("{:?}", mat.shader_model),
            "base_color": mat.base_color,
            "metallic": mat.metallic,
            "roughness": mat.roughness,
            "emissive": mat.emissive,
            "double_sided": mat.double_sided,
            "alpha_blend": mat.alpha_blend,
        }))
    }
}

/// Draw item extracted from `UnifiedBridge` for GPU perception buffer rendering.
#[derive(Clone, Debug)]
pub(crate) struct EyesDrawSource {
    pub entity_id: u64,
    pub model: [[f32; 4]; 4],
    pub double_sided: bool,
    pub vertices: Vec<[f32; 6]>,
    pub indices: Vec<u32>,
}

/// Visible entity that could not be rasterized into the perception G-buffer (missing/empty mesh).
#[derive(Clone, Debug)]
pub(crate) struct UnrenderedEntity {
    pub entity_id: u64,
    pub name: String,
    pub mesh_path: String,
    pub reason: String,
}

/// Output of [`UnifiedBridge::collect_eyes_draws`].
pub(crate) struct EyesDrawCollection {
    pub draws: Vec<EyesDrawSource>,
    pub unrendered: Vec<UnrenderedEntity>,
}

pub fn _assert_tx_types_compile(_: Option<SceneTransaction>) {}

fn lower_material_graph(mat: &MaterialGraphDef) -> Option<MaterialGraph> {
    let shading_model = match mat.shader_model {
        MaterialShaderModel::StandardPbr => MaterialShadingModel::StandardPbr,
        MaterialShaderModel::SubsurfaceSkin => MaterialShadingModel::SubsurfaceSkin,
        MaterialShaderModel::SubsurfaceFoliage => MaterialShadingModel::SubsurfaceFoliage,
        MaterialShaderModel::MarschnerHair => MaterialShadingModel::MarschnerHair,
        MaterialShaderModel::ClothSheen => MaterialShadingModel::ClothSheen,
        MaterialShaderModel::Clearcoat => MaterialShadingModel::Clearcoat,
        MaterialShaderModel::Water => MaterialShadingModel::Water,
    };
    let mut nodes = Vec::new();
    let mut node_ids = BTreeSet::new();
    let mut output_id: Option<u32> = None;
    for n in &mat.graph_nodes {
        if node_ids.contains(&n.id) {
            continue;
        }
        let kind = match n.kind.as_str() {
            "ConstFloat" | "float" => MaterialNodeKind::ConstFloat(
                n.params
                    .get("value")
                    .or_else(|| n.params.get("v"))
                    .copied()
                    .unwrap_or(0.5),
            ),
            "ConstVec2" | "vec2" => MaterialNodeKind::ConstVec2([
                n.params
                    .get("x")
                    .or_else(|| n.params.get("u"))
                    .copied()
                    .unwrap_or(0.0),
                n.params
                    .get("y")
                    .or_else(|| n.params.get("v"))
                    .copied()
                    .unwrap_or(0.0),
            ]),
            "ConstVec3" | "vec3" => MaterialNodeKind::ConstVec3([
                n.params
                    .get("x")
                    .or_else(|| n.params.get("r"))
                    .copied()
                    .unwrap_or(mat.base_color[0]),
                n.params
                    .get("y")
                    .or_else(|| n.params.get("g"))
                    .copied()
                    .unwrap_or(mat.base_color[1]),
                n.params
                    .get("z")
                    .or_else(|| n.params.get("b"))
                    .copied()
                    .unwrap_or(mat.base_color[2]),
            ]),
            "ConstVec4" | "vec4" => MaterialNodeKind::ConstVec4([
                n.params
                    .get("x")
                    .or_else(|| n.params.get("r"))
                    .copied()
                    .unwrap_or(mat.base_color[0]),
                n.params
                    .get("y")
                    .or_else(|| n.params.get("g"))
                    .copied()
                    .unwrap_or(mat.base_color[1]),
                n.params
                    .get("z")
                    .or_else(|| n.params.get("b"))
                    .copied()
                    .unwrap_or(mat.base_color[2]),
                n.params
                    .get("w")
                    .or_else(|| n.params.get("a"))
                    .copied()
                    .unwrap_or(mat.base_color[3]),
            ]),
            "InputUv" | "uv" => MaterialNodeKind::InputUv,
            "InputWorldPos" | "world_pos" => MaterialNodeKind::InputWorldPos,
            "InputWorldNormal" | "world_normal" => MaterialNodeKind::InputWorldNormal,
            "InputTangent" | "tangent" => MaterialNodeKind::InputTangent,
            "InputViewDir" | "view_dir" => MaterialNodeKind::InputViewDir,
            "InputTime" | "time" => MaterialNodeKind::InputTime,
            "Add" | "add" => MaterialNodeKind::Add,
            "Sub" | "sub" => MaterialNodeKind::Sub,
            "Mul" | "mul" => MaterialNodeKind::Mul,
            "Div" | "div" => MaterialNodeKind::Div,
            "Lerp" | "lerp" => MaterialNodeKind::Lerp,
            "Clamp" | "clamp" => MaterialNodeKind::Clamp {
                min: *n.params.get("min").unwrap_or(&0.0),
                max: *n.params.get("max").unwrap_or(&1.0),
            },
            "Fresnel" | "fresnel" => MaterialNodeKind::Fresnel {
                power: *n.params.get("power").unwrap_or(&5.0),
                f0: *n.params.get("f0").unwrap_or(&0.04),
            },
            "MaterialOutput" | "output" => {
                if output_id.is_some() {
                    continue;
                }
                output_id = Some(n.id);
                MaterialNodeKind::MaterialOutput { shading_model }
            }
            _ => continue,
        };
        node_ids.insert(n.id);
        nodes.push(MaterialNode { id: n.id, kind });
    }
    let resolved_output_id = match output_id {
        Some(id) => id,
        None => {
            let mut id = 9999_u32;
            while node_ids.contains(&id) {
                id = id.saturating_add(1);
            }
            node_ids.insert(id);
            nodes.push(MaterialNode {
                id,
                kind: MaterialNodeKind::MaterialOutput { shading_model },
            });
            id
        }
    };
    let mut edges: Vec<MaterialEdge> = mat
        .graph_edges
        .iter()
        .filter(|e| node_ids.contains(&e.from_node) && node_ids.contains(&e.to_node))
        .map(|e| MaterialEdge {
            from_node: e.from_node,
            from_pin: e.from_slot.clone(),
            to_node: e.to_node,
            to_pin: e.to_slot.clone(),
        })
        .collect();
    if mat.graph_edges.is_empty()
        && !edges
            .iter()
            .any(|e| e.to_node == resolved_output_id && e.to_pin == "base_color")
    {
        let mut synth_id = node_ids.iter().copied().max().unwrap_or(0).saturating_add(1);
        while node_ids.contains(&synth_id) {
            synth_id = synth_id.saturating_add(1);
        }
        node_ids.insert(synth_id);
        nodes.push(MaterialNode {
            id: synth_id,
            kind: MaterialNodeKind::ConstVec3([
                mat.base_color[0],
                mat.base_color[1],
                mat.base_color[2],
            ]),
        });
        edges.push(MaterialEdge {
            from_node: synth_id,
            from_pin: "value".to_string(),
            to_node: resolved_output_id,
            to_pin: "base_color".to_string(),
        });
    }
    Some(MaterialGraph {
        name: mat.name.clone(),
        shading_model,
        nodes,
        edges,
        double_sided: mat.double_sided,
        alpha_blend: mat.alpha_blend,
    })
}

fn hash_material_graph_def(mat: &MaterialGraphDef) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, mat.name.as_bytes());
    mix(&mut h, &[mat.shader_model as u8]);
    mix(&mut h, &[u8::from(mat.double_sided), u8::from(mat.alpha_blend)]);
    for f in mat.base_color {
        mix(&mut h, &f.to_bits().to_le_bytes());
    }
    mix(&mut h, &(mat.graph_nodes.len() as u64).to_le_bytes());
    for node in &mat.graph_nodes {
        mix(&mut h, &node.id.to_le_bytes());
        mix(&mut h, node.kind.as_bytes());
        mix(&mut h, &(node.params.len() as u64).to_le_bytes());
        for (k, v) in &node.params {
            mix(&mut h, k.as_bytes());
            mix(&mut h, &[0xff]);
            mix(&mut h, &v.to_bits().to_le_bytes());
        }
    }
    mix(&mut h, &(mat.graph_edges.len() as u64).to_le_bytes());
    for edge in &mat.graph_edges {
        mix(&mut h, &edge.from_node.to_le_bytes());
        mix(&mut h, edge.from_slot.as_bytes());
        mix(&mut h, &[0xfe]);
        mix(&mut h, &edge.to_node.to_le_bytes());
        mix(&mut h, edge.to_slot.as_bytes());
        mix(&mut h, &[0xfd]);
    }
    h
}

fn hash_material_def(mat: &MaterialGraphDef) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    mix(&mut h, mat.name.as_bytes());
    mix(&mut h, mat.preset.as_bytes());
    mix(&mut h, &[mat.shader_model as u8]);
    mix(&mut h, &[u8::from(mat.double_sided), u8::from(mat.alpha_blend)]);
    for f in mat
        .base_color
        .iter()
        .chain(mat.emissive.iter())
        .chain([&mat.metallic, &mat.roughness, &mat.ior, &mat.sss_strength, &mat.clearcoat])
    {
        mix(&mut h, &f.to_bits().to_le_bytes());
    }
    mix(&mut h, &hash_material_graph_def(mat).to_le_bytes());
    h
}

fn hash_render_entity(
    world_mat: &[[f32; 4]; 4],
    mesh: u32,
    mat: u32,
    visible: bool,
    cast_shadows: bool,
) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x100000001b3);
        }
    };
    for col in world_mat {
        for f in col {
            mix(&mut h, &f.to_bits().to_le_bytes());
        }
    }
    mix(&mut h, &mesh.to_le_bytes());
    mix(&mut h, &mat.to_le_bytes());
    mix(&mut h, &[u8::from(visible), u8::from(cast_shadows)]);
    h
}

fn build_fallback_tangents(verts: &[Vertex]) -> Vec<[f32; 4]> {
    verts
        .iter()
        .map(|v| {
            let n = Vec3::from_array(v.normal)
                .try_normalize()
                .unwrap_or(Vec3::Y);
            let up = if n.y.abs() < 0.99 { Vec3::Y } else { Vec3::X };
            let t = up.cross(n).try_normalize().unwrap_or(Vec3::X);
            [t.x, t.y, t.z, 1.0]
        })
        .collect()
}

fn compute_bounds(vertices: &[Vertex]) -> ([f32; 3], [f32; 3]) {
    if vertices.is_empty() {
        return ([-0.5; 3], [0.5; 3]);
    }
    let mut mn = Vec3::splat(f32::INFINITY);
    let mut mx = Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        let p = Vec3::from_array(v.position);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    (mn.to_array(), mx.to_array())
}

fn normalize_primitive_kind(raw: &str) -> &'static str {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("orb") || lower.contains("sphere") {
        "orb"
    } else if lower.contains("crystal") || lower.contains("gem") {
        "crystal"
    } else if lower.contains("tower") {
        "tower"
    } else if lower.contains("spire") {
        "spire"
    } else if lower.contains("arch") || lower.contains("gate") {
        "arch"
    } else if lower.contains("drone") {
        "drone"
    } else if lower.contains("knot") {
        "knot"
    } else if lower.contains("plane") || lower.contains("floor") {
        "plane"
    } else if lower.contains("monolith") {
        "monolith"
    } else {
        "cube"
    }
}

type PrimitiveMeshTuple = (Vec<Vertex>, Vec<u32>, Vec<[f32; 2]>, Vec<[f32; 4]>);

fn build_primitive_geometry(kind: &str) -> PrimitiveMeshTuple {
    match kind {
        "primitive:orb" | "primitive:sphere" => build_uv_sphere(16, 12, 0.5),
        "primitive:crystal" => build_scaled_box([0.36, 0.72, 0.36]),
        "primitive:monolith" => build_scaled_box([0.45, 1.0, 0.25]),
        "primitive:tower" => build_scaled_box([0.65, 1.4, 0.65]),
        "primitive:spire" => build_scaled_box([0.42, 1.6, 0.42]),
        "primitive:plane" => build_scaled_box([1.0, 0.04, 1.0]),
        _ => build_scaled_box([0.5, 0.5, 0.5]),
    }
}

fn build_scaled_box(he: [f32; 3]) -> PrimitiveMeshTuple {
    type BoxFaceDef = ([f32; 3], [f32; 4], [[f32; 3]; 4]);
    let [hx, hy, hz] = he;
    let faces: [BoxFaceDef; 6] = [
        (
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]],
        ),
        (
            [0.0, 0.0, -1.0],
            [-1.0, 0.0, 0.0, 1.0],
            [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]],
        ),
        (
            [1.0, 0.0, 0.0],
            [0.0, 0.0, -1.0, 1.0],
            [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 1.0],
            [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, 1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]],
        ),
        (
            [0.0, -1.0, 0.0],
            [1.0, 0.0, 0.0, 1.0],
            [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]],
        ),
    ];
    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let mut uvs = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    let face_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    for (fi, (n, t, corners)) in faces.into_iter().enumerate() {
        let base = (fi * 4) as u32;
        for (ci, pos) in corners.into_iter().enumerate() {
            vertices.push(Vertex { position: pos, normal: n });
            uvs.push(face_uvs[ci]);
            tangents.push(t);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (vertices, indices, uvs, tangents)
}

fn build_uv_sphere(sectors: u32, stacks: u32, radius: f32) -> PrimitiveMeshTuple {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut uvs = Vec::new();
    let mut tangents = Vec::new();
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * std::f32::consts::PI;
        for j in 0..=sectors {
            let u = j as f32 / sectors as f32;
            let theta = u * std::f32::consts::TAU;
            let nx = phi.sin() * theta.cos();
            let ny = phi.cos();
            let nz = phi.sin() * theta.sin();
            vertices.push(Vertex {
                position: [nx * radius, ny * radius, nz * radius],
                normal: [nx, ny, nz],
            });
            uvs.push([u, v]);
            tangents.push([-theta.sin(), 0.0, theta.cos(), 1.0]);
        }
    }
    let stride = sectors + 1;
    for i in 0..stacks {
        for j in 0..sectors {
            let a = i * stride + j;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    (vertices, indices, uvs, tangents)
}

fn parse_u64_id(val: Option<&Value>) -> Option<u64> {
    let v = val?;
    if let Some(n) = v.as_u64() {
        return Some(n);
    }
    if let Some(s) = v.as_str() {
        return s.parse::<u64>().ok();
    }
    None
}

fn read_vec3_any(args: &Value, keys: &[&str]) -> Option<[f32; 3]> {
    for &k in keys {
        if let Some(arr) = args.get(k).and_then(Value::as_array) {
            if arr.len() >= 3 {
                return Some([
                    arr[0].as_f64()? as f32,
                    arr[1].as_f64()? as f32,
                    arr[2].as_f64()? as f32,
                ]);
            }
        }
    }
    None
}

fn euler_deg_to_quat(rot_deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::YXZ,
        rot_deg[1].to_radians(),
        rot_deg[0].to_radians(),
        rot_deg[2].to_radians(),
    )
}

fn part_has_collider_suffix(part: &ImportedPart, suffix: &str) -> bool {
    if part.node_name.is_some() || part.mesh_name.is_some() {
        return part
            .node_name
            .as_deref()
            .is_some_and(|n| n.trim().to_ascii_lowercase().ends_with(suffix))
            || part
                .mesh_name
                .as_deref()
                .is_some_and(|m| m.trim().to_ascii_lowercase().ends_with(suffix));
    }
    let lc = part.name.trim().to_ascii_lowercase();
    let stripped = match lc.rsplit_once("_p") {
        Some((prefix, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => {
            prefix
        }
        _ => lc.as_str(),
    };
    if let Some(rest) = stripped.strip_prefix("node") {
        if let Some((node_digits, after_node)) = rest.split_once("_mesh") {
            if !node_digits.is_empty()
                && node_digits.bytes().all(|b| b.is_ascii_digit())
                && after_node
                    .split_once('_')
                    .is_some_and(|(mesh_digits, _)| {
                        !mesh_digits.is_empty() && mesh_digits.bytes().all(|b| b.is_ascii_digit())
                    })
            {
                return false;
            }
        }
    }
    stripped.ends_with(suffix)
}

fn map_preset_to_runtime_material(preset: &str) -> &'static str {
    let low = preset.trim().to_ascii_lowercase();
    match low.as_str() {
        "metal_dark" => "metal_dark",
        "gold_emit" => "gold_emit",
        "teal_glass" => "teal_glass",
        "ember" => "ember",
        "ice" => "ice",
        "ceramic" => "ceramic",
        _ if low.contains("gold") || low.contains("brass") || low.contains("bronze") => "gold_emit",
        _ if low.contains("teal") || low.contains("cyan") || low.contains("glass") || low.contains("emerald") => "teal_glass",
        _ if low.contains("ice") || low.contains("snow") || low.contains("frost") => "ice",
        _ if low.contains("ember") || low.contains("terracotta") || low.contains("fire") || low.contains("copper") || low.contains("crimson") => "ember",
        _ if low.contains("stone") || low.contains("wood") || low.contains("marble") || low.contains("concrete") => "ceramic",
        _ if low.contains("iron") || low.contains("steel") || low.contains("dark") || low.contains("obsidian") => "metal_dark",
        _ => "ceramic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::world_doc::{MaterialEdgeDef, MaterialNodeDef};

    #[test]
    fn lower_material_graph_preserves_valid_edges_and_filters_dangling() {
        let mut vec_params = BTreeMap::new();
        vec_params.insert("r".to_string(), 0.91);
        vec_params.insert("g".to_string(), 0.12);
        vec_params.insert("b".to_string(), 0.07);
        let mut float_params = BTreeMap::new();
        float_params.insert("v".to_string(), 0.22);

        let def = MaterialGraphDef {
            id: MaterialId(10),
            name: "EdgeTest".to_string(),
            preset: "edge_test".to_string(),
            shader_model: MaterialShaderModel::StandardPbr,
            base_color: [0.5, 0.5, 0.5, 1.0],
            graph_nodes: vec![
                MaterialNodeDef {
                    id: 1,
                    kind: "ConstVec3".to_string(),
                    params: vec_params,
                },
                MaterialNodeDef {
                    id: 2,
                    kind: "ConstFloat".to_string(),
                    params: float_params,
                },
                MaterialNodeDef {
                    id: 3,
                    kind: "MaterialOutput".to_string(),
                    params: BTreeMap::new(),
                },
            ],
            graph_edges: vec![
                MaterialEdgeDef {
                    from_node: 1,
                    from_slot: "value".to_string(),
                    to_node: 3,
                    to_slot: "base_color".to_string(),
                },
                MaterialEdgeDef {
                    from_node: 2,
                    from_slot: "value".to_string(),
                    to_node: 3,
                    to_slot: "roughness".to_string(),
                },
                MaterialEdgeDef {
                    from_node: 99,
                    from_slot: "value".to_string(),
                    to_node: 3,
                    to_slot: "metallic".to_string(),
                },
            ],
            ..Default::default()
        };

        let graph = lower_material_graph(&def).expect("lowered graph");
        assert_eq!(graph.edges.len(), 2);
        assert_eq!(graph.edges[0].from_node, 1);
        assert_eq!(graph.edges[0].from_pin, "value");
        assert_eq!(graph.edges[0].to_node, 3);
        assert_eq!(graph.edges[0].to_pin, "base_color");
        assert_eq!(graph.edges[1].from_node, 2);
        assert_eq!(graph.edges[1].to_pin, "roughness");
        assert!(matches!(
            graph.nodes[0].kind,
            MaterialNodeKind::ConstVec3([r, g, b])
                if (r - 0.91).abs() < 1e-6 && (g - 0.12).abs() < 1e-6 && (b - 0.07).abs() < 1e-6
        ));
        assert!(matches!(
            graph.nodes[1].kind,
            MaterialNodeKind::ConstFloat(v) if (v - 0.22).abs() < 1e-6
        ));
        let compiled = Renderer::compile_material_graph(&graph, &[MaterialCompileTarget::Wgsl])
            .expect("compile lowered graph");
        assert!(
            compiled.wgsl.contains("0.91"),
            "compiled WGSL should reference ConstVec3 red component"
        );
    }

    #[test]
    fn lower_material_graph_wires_synthetic_base_color_only_when_edges_empty() {
        let def = MaterialGraphDef {
            id: MaterialId(11),
            name: "NoEdgeFallback".to_string(),
            preset: "no_edge".to_string(),
            shader_model: MaterialShaderModel::StandardPbr,
            base_color: [0.15, 0.85, 0.25, 1.0],
            graph_nodes: vec![MaterialNodeDef {
                id: 5,
                kind: "MaterialOutput".to_string(),
                params: BTreeMap::new(),
            }],
            graph_edges: Vec::new(),
            ..Default::default()
        };
        let graph = lower_material_graph(&def).expect("lowered graph");
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].to_node, 5);
        assert_eq!(graph.edges[0].to_pin, "base_color");
        let compiled = Renderer::compile_material_graph(&graph, &[MaterialCompileTarget::Wgsl])
            .expect("compile fallback graph");
        assert!(compiled.wgsl.contains("0.85"));
    }

    #[test]
    fn hot_reload_texture_and_mesh_preserve_gpu_handles_by_asset_id() {
        let mut bridge = UnifiedBridge::new(BTreeMap::new());
        let aid = AssetId::from_uuid(uuid::Uuid::new_v4()).expect("valid uuid");
        let tex_key = format!("asset:{aid}:base_color:tex");
        let h1 = bridge.upsert_texture_asset(tex_key.clone(), 2, 2, vec![255; 16], true);
        let updated = bridge.hot_reload_texture_asset(
            Some(aid),
            Path::new("moved_dir/renamed_albedo.png"),
            2,
            2,
            &[64; 16],
        );
        assert_eq!(updated, 1);
        let h2 = bridge.texture_keys[&tex_key];
        assert_eq!(h1, h2, "RenderTextureHandle must stay identical across hot-reload");
        assert_eq!(
            bridge
                .texture_cache
                .iter()
                .find(|t| t.handle == h2)
                .expect("cached texture")
                .rgba,
            vec![64; 16]
        );

        let mesh_key = format!("asset:{aid}:part:0");
        let v1 = vec![
            aether_render::Vertex { position: [0.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
            aether_render::Vertex { position: [1.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
            aether_render::Vertex { position: [0.0, 1.0, 0.0], normal: [0.0, 1.0, 0.0] },
        ];
        let v2 = vec![
            aether_render::Vertex { position: [0.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
            aether_render::Vertex { position: [2.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
            aether_render::Vertex { position: [0.0, 2.0, 0.0], normal: [0.0, 1.0, 0.0] },
        ];
        let m1 = bridge.upsert_mesh_asset(
            mesh_key.clone(),
            v1,
            vec![0, 1, 2],
            vec![[0.0, 0.0]; 3],
            vec![[1.0, 0.0, 0.0, 1.0]; 3],
            [0.0; 3],
        );
        let m2 = bridge.upsert_mesh_asset(
            mesh_key.clone(),
            v2,
            vec![0, 1, 2],
            vec![[0.0, 0.0]; 3],
            vec![[1.0, 0.0, 0.0, 1.0]; 3],
            [0.0; 3],
        );
        assert_eq!(m1, m2, "RenderMeshHandle must stay identical across mesh upsert");
        assert_eq!(bridge.mesh_cache[&mesh_key].vertices[1].position[0], 2.0);
    }

    #[test]
    fn narrative_hash_changes_world_hash_only_when_non_empty() {
        let mut bridge = UnifiedBridge::new(BTreeMap::new());
        let h_empty = bridge.deterministic_scene_hash();
        assert!(bridge.scene.narrative.is_empty());
        bridge
            .scene
            .narrative
            .quests
            .add_quest("q1", "Test Quest", vec![], aether_core::narrative::QuestStatus::Active)
            .unwrap();
        let h_with_quest = bridge.deterministic_scene_hash();
        assert_ne!(h_empty, h_with_quest);
        bridge.scene.narrative = aether_core::narrative::NarrativeState::default();
        assert_eq!(bridge.deterministic_scene_hash(), h_empty);
    }

    #[test]
    fn sync_anim_editor_pose_maps_facs_by_channel_index() {
        let mut bridge = UnifiedBridge::new(BTreeMap::new());
        let hero = bridge.scene.spawn("Hero");
        if let Some(ent) = bridge.scene.get_mut(hero) {
            ent.tags.insert("hero".into());
        }
        let mut editor = EditorState::new();
        editor.anim_editor.set_facs("jawOpen", 0.77).unwrap();
        editor.anim_editor.set_facs("tongueOut", 0.44).unwrap();
        bridge.sync_anim_editor_pose(&mut editor);

        let sp = bridge
            .scene
            .get(hero)
            .and_then(|e| e.skeleton_pose.as_ref())
            .expect("hero skeleton_pose");
        let jaw_idx = aether_core::MorphTargetRig::channel_index("jawOpen").unwrap();
        let tongue_idx = aether_core::MorphTargetRig::channel_index("tongueOut").unwrap();
        assert!((sp.morph_weights[jaw_idx] - 0.77).abs() < 1e-4);
        assert!((sp.morph_weights[tongue_idx] - 0.44).abs() < 1e-4);
        assert_eq!(sp.morph_weights[0], 0.0, "browDownLeft index 0 must stay 0.0");
    }

    #[test]
    fn ingest_imported_parses_col_and_convcolonly_suffixes() {
        use crate::asset_import::{ChannelConvention, ImportedPart, ImportedScene};
        use aether_render::IndexedMesh;

        let mk_part = |name: &str| ImportedPart {
            name: name.to_string(),
            mesh: IndexedMesh {
                vertices: vec![
                    Vertex { position: [0.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
                    Vertex { position: [2.0, 0.0, 0.0], normal: [0.0, 1.0, 0.0] },
                    Vertex { position: [0.0, 2.0, 0.0], normal: [0.0, 1.0, 0.0] },
                ],
                indices: vec![0, 1, 2],
                emission: [0.0; 3],
            },
            texcoords: vec![[0.0, 0.0]; 3],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            base_color: None,
            metallic_roughness: None,
            emissive: None,
            normal: None,
            occlusion: None,
            normal_scale: 1.0,
            alpha_cutoff: 0.5,
            double_sided: false,
            alpha_blend: false,
            base_color_factor: [1.0; 3],
            metallic_factor: 0.0,
            roughness_factor: 0.5,
            skin_joints: Vec::new(),
            skin_weights: Vec::new(),
            bind_vertices: Vec::new(),
            node_name: None,
            mesh_name: None,
        };

        let imported = ImportedScene {
            source_path: "collision_test.glb".to_string(),
            format: "glb".to_string(),
            convention: ChannelConvention::Blender,
            images: Vec::new(),
            parts: vec![
                mk_part("Wall_Visual-COL"),
                mk_part("Hull_Proxy-convcolonly"),
                mk_part("node0_Floor-col_p0"),
                mk_part("node1_Hull-convcolonly_p0"),
                mk_part("node3_Brick-Column_p0"),
                mk_part("node1_Wall_Base-Color_p0"),
                mk_part("node2_Pipe-Collar_p0"),
            ],
            bounds_min: [0.0, 0.0, 0.0],
            bounds_max: [2.0, 2.0, 0.0],
            total_vertices: 21,
            total_triangles: 7,
            conversions_applied: Vec::new(),
            skeleton_joints: Vec::new(),
            animations: Vec::new(),
            morph_target_count: 0,
            morph_target_names: Vec::new(),
            morph_target_sets: Vec::new(),
        };

        let mut bridge = UnifiedBridge::new(BTreeMap::new());
        let mut renderer = Renderer::stub(64, 64);
        bridge.ingest_imported_with_mode(&imported, true, false, &mut renderer);

        let col_ent = bridge
            .scene
            .entities
            .values()
            .find(|e| e.name == "Wall_Visual-COL")
            .expect("Wall_Visual-COL entity");
        assert!(col_ent.tags.contains("collision"));
        assert!(!col_ent.tags.contains("collision_only"));
        assert!(col_ent.mesh.is_some());
        assert_eq!(
            col_ent.physics.as_ref().map(|p| p.collider_shape.as_str()),
            Some("Mesh")
        );

        let proxy_ent = bridge
            .scene
            .entities
            .values()
            .find(|e| e.name == "Hull_Proxy-convcolonly")
            .expect("Hull_Proxy-convcolonly entity");
        assert!(proxy_ent.tags.contains("collision"));
        assert!(proxy_ent.tags.contains("collision_only"));
        assert!(proxy_ent.mesh.is_none());
        assert_eq!(
            proxy_ent.physics.as_ref().map(|p| p.collider_shape.as_str()),
            Some("Mesh")
        );

        let gltf_col = bridge
            .scene
            .entities
            .values()
            .find(|e| e.name == "node0_Floor-col_p0")
            .expect("node0_Floor-col_p0 entity");
        assert!(gltf_col.tags.contains("collision"));
        assert!(!gltf_col.tags.contains("collision_only"));
        assert!(gltf_col.mesh.is_some());
        assert_eq!(
            gltf_col.physics.as_ref().map(|p| p.collider_shape.as_str()),
            Some("Mesh")
        );

        let gltf_conv = bridge
            .scene
            .entities
            .values()
            .find(|e| e.name == "node1_Hull-convcolonly_p0")
            .expect("node1_Hull-convcolonly_p0 entity");
        assert!(gltf_conv.tags.contains("collision"));
        assert!(gltf_conv.tags.contains("collision_only"));
        assert!(gltf_conv.mesh.is_none());
        assert_eq!(
            gltf_conv.physics.as_ref().map(|p| p.collider_shape.as_str()),
            Some("Mesh")
        );

        for visual_name in [
            "node3_Brick-Column_p0",
            "node1_Wall_Base-Color_p0",
            "node2_Pipe-Collar_p0",
        ] {
            let ent = bridge
                .scene
                .entities
                .values()
                .find(|e| e.name == visual_name)
                .expect(visual_name);
            assert!(ent.tags.contains("imported"), "{visual_name}");
            assert!(
                !ent.tags.contains("collision"),
                "{visual_name} must not be tagged collision"
            );
            assert!(
                !ent.tags.contains("collision_only"),
                "{visual_name} must not be tagged collision_only"
            );
            assert!(
                ent.physics.is_none(),
                "{visual_name} must not have physics collider"
            );
            assert!(ent.mesh.is_some(), "{visual_name} must retain visual mesh");
        }
    }

    #[test]
    fn ingest_imported_glb_9_challenger_collider_cases() {
        use crate::asset_import::{import_asset, ImportOptions};

        let mut bin = Vec::<u8>::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        // (node_name, mesh_name, material_name, expected_is_col, expected_is_convcolonly)
        type ColliderCase<'a> = (Option<&'a str>, Option<&'a str>, Option<&'a str>, bool, bool);
        let cases: Vec<ColliderCase<'_>> = vec![
            (Some("Brick-Column"), Some("Brick-Column"), None, false, false),
            (Some("Base-Color"), Some("Base-Color"), Some("Base-Color"), false, false),
            (Some("Pipe-Collar"), Some("Pipe-Collar"), None, false, false),
            (Some("Wall-col"), Some("Wall-col"), None, true, false),
            (Some("Hull-convcolonly"), Some("Hull-convcolonly"), None, true, true),
            (Some("Column-col"), Some("Column-col"), Some("StoneMat"), true, false),
            (Some("MyMesh-col_Extra"), Some("MyMesh-col_Extra"), None, false, false),
            (Some("VisualBox_MatCol"), Some("VisualBox_MatCol"), Some("Metal-col"), false, false),
            (Some("NodeOnly-col"), None, None, true, false),
            (None, None, Some("Metal-col"), false, false),
            (Some("VisualParent"), Some("MeshOnly-col"), None, true, false),
        ];

        // Node 0 is an empty root transform to verify node index lookup vs instance index.
        let mut nodes = vec![json!({
            "name": "SceneRoot",
            "children": (1..=cases.len()).collect::<Vec<_>>()
        })];
        let mut meshes = Vec::new();
        let mut materials = Vec::new();
        for (i, (node_n, mesh_n, mat_n, _, _)) in cases.iter().enumerate() {
            let mut node_obj = serde_json::Map::new();
            if let Some(n) = node_n {
                node_obj.insert("name".into(), json!(n));
            }
            node_obj.insert("mesh".into(), json!(i));
            nodes.push(Value::Object(node_obj));

            let mut prim = serde_json::Map::new();
            prim.insert("attributes".into(), json!({ "POSITION": 0 }));
            if let Some(mat) = mat_n {
                let mat_idx = materials.len();
                materials.push(json!({ "name": mat }));
                prim.insert("material".into(), json!(mat_idx));
            }
            let mut mesh_obj = serde_json::Map::new();
            if let Some(m) = mesh_n {
                mesh_obj.insert("name".into(), json!(m));
            }
            mesh_obj.insert("primitives".into(), json!([Value::Object(prim)]));
            meshes.push(Value::Object(mesh_obj));
        }

        let doc = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": materials,
            "buffers": [{ "byteLength": bin.len() }],
            "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin.len() }],
            "accessors": [{
                "bufferView": 0,
                "componentType": 5126,
                "count": 3,
                "type": "VEC3",
                "min": [0, 0, 0],
                "max": [1, 1, 0]
            }]
        });
        let mut json_chunk = serde_json::to_vec(&doc).unwrap();
        while !json_chunk.len().is_multiple_of(4) {
            json_chunk.push(b' ');
        }
        let total_len = 12 + 8 + json_chunk.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_chunk.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json_chunk);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);

        let dir = std::env::temp_dir().join(format!("aether_bridge_col9_{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let glb_path = dir.join("challenger_9_cases.glb");
        fs::write(&glb_path, &glb).unwrap();

        let imported = import_asset(&glb_path, &ImportOptions::default()).expect("import glb");
        let mut bridge = UnifiedBridge::new(BTreeMap::new());
        let mut renderer = Renderer::stub(64, 64);
        bridge.ingest_imported_with_mode(&imported, true, false, &mut renderer);

        assert_eq!(bridge.imported_entity_ids.len(), cases.len());
        for (idx, eid) in bridge.imported_entity_ids.iter().enumerate() {
            let ent = bridge.scene.get(*eid).expect("imported entity");
            let (node_n, mesh_n, mat_n, exp_col, exp_conv) = cases[idx];
            assert!(ent.tags.contains("imported"), "case {idx} ({:?}, {:?}, {:?})", node_n, mesh_n, mat_n);
            assert_eq!(
                ent.tags.contains("collision"),
                exp_col,
                "case {idx} ({:?}, {:?}, {:?}) part={} collision tag mismatch",
                node_n,
                mesh_n,
                mat_n,
                ent.name
            );
            assert_eq!(
                ent.tags.contains("collision_only"),
                exp_conv,
                "case {idx} ({:?}, {:?}, {:?}) part={} collision_only tag mismatch",
                node_n,
                mesh_n,
                mat_n,
                ent.name
            );
            if exp_col {
                assert_eq!(
                    ent.physics.as_ref().map(|p| p.collider_shape.as_str()),
                    Some("Mesh"),
                    "case {idx} must have static Mesh collider"
                );
            } else {
                assert!(
                    ent.physics.is_none(),
                    "case {idx} ({}) must not have physics collider",
                    ent.name
                );
            }
            if exp_conv {
                assert!(ent.mesh.is_none(), "case {idx} must strip visual mesh");
            } else {
                assert!(ent.mesh.is_some(), "case {idx} must retain visual mesh");
            }
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
