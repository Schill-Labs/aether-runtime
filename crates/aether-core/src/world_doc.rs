//! Canonical unified world document (`UnifiedScene`), transactional AI/editor edits,
//! deterministic `UndoStack`, `SceneGraph` interop, and lossless diffable `.aether` text codec.

use crate::asset_meta::{AssetId, AssetRegistry};
use crate::greybox::GreyboxBrush;
use crate::narrative::NarrativeState;
use crate::scene::{EntityNode, LogicGraph, SceneGraph};
use crate::weather::{WeatherPreset, WeatherSystem};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::str::FromStr;

/// Canonical 64-bit entity identifier in [`UnifiedScene`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EntityId(pub u64);

/// Canonical 64-bit material identifier in [`UnifiedScene`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MaterialId(pub u64);

/// Monotonic transaction identifier returned by [`UnifiedScene::begin_tx`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TxId(pub u64);

mod serde_f32_52 {
    use super::*;
    use serde::ser::SerializeTuple;

    pub fn serialize<S: Serializer>(arr: &[f32; 52], serializer: S) -> Result<S::Ok, S::Error> {
        let mut tup = serializer.serialize_tuple(52)?;
        for v in arr {
            tup.serialize_element(v)?;
        }
        tup.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[f32; 52], D::Error> {
        let vec = Vec::<f32>::deserialize(deserializer)?;
        if vec.len() != 52 {
            return Err(serde::de::Error::invalid_length(vec.len(), &"52 f32 values"));
        }
        let mut out = [0.0_f32; 52];
        out.copy_from_slice(&vec);
        Ok(out)
    }
}

/// Local TRS transform with `[x, y, z]` translation, `[x, y, z, w]` quaternion rotation, and scale.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        }
    }
}

impl Transform {
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        let q = rotation.normalize();
        Self {
            translation: translation.to_array(),
            rotation: q.to_array(),
            scale: scale.to_array(),
        }
    }

    pub fn from_mat4(m: Mat4) -> Self {
        let (scale, rotation, translation) = m.to_scale_rotation_translation();
        Self::from_trs(translation, rotation, scale)
    }

    pub fn local_matrix(&self) -> Mat4 {
        let q = Quat::from_array(self.rotation);
        let q = if q.length_squared() > 1e-12 {
            q.normalize()
        } else {
            Quat::IDENTITY
        };
        Mat4::from_scale_rotation_translation(
            Vec3::from_array(self.scale),
            q,
            Vec3::from_array(self.translation),
        )
    }
}

/// Reference to a primitive or asset mesh + submesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeshRef {
    pub asset_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    pub submesh_index: u32,
    pub lod_bias: f32,
    pub cast_shadows: bool,
    pub receive_shadows: bool,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
}

impl Default for MeshRef {
    fn default() -> Self {
        Self {
            asset_path: "primitive:cube".to_string(),
            asset_id: None,
            submesh_index: 0,
            lod_bias: 0.0,
            cast_shadows: true,
            receive_shadows: true,
            bounds_min: [-0.5, -0.5, -0.5],
            bounds_max: [0.5, 0.5, 0.5],
        }
    }
}

/// Shading model compiled from a [`MaterialGraphDef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum MaterialShaderModel {
    StandardPbr,
    SubsurfaceSkin,
    SubsurfaceFoliage,
    MarschnerHair,
    ClothSheen,
    Clearcoat,
    Water,
}

impl MaterialShaderModel {
    fn as_str(self) -> &'static str {
        match self {
            Self::StandardPbr => "StandardPbr",
            Self::SubsurfaceSkin => "SubsurfaceSkin",
            Self::SubsurfaceFoliage => "SubsurfaceFoliage",
            Self::MarschnerHair => "MarschnerHair",
            Self::ClothSheen => "ClothSheen",
            Self::Clearcoat => "Clearcoat",
            Self::Water => "Water",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "StandardPbr" => Some(Self::StandardPbr),
            "SubsurfaceSkin" => Some(Self::SubsurfaceSkin),
            "SubsurfaceFoliage" => Some(Self::SubsurfaceFoliage),
            "MarschnerHair" => Some(Self::MarschnerHair),
            "ClothSheen" => Some(Self::ClothSheen),
            "Clearcoat" => Some(Self::Clearcoat),
            "Water" => Some(Self::Water),
            _ => None,
        }
    }
}

/// Node in a procedural/PBR material graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialNodeDef {
    pub id: u32,
    pub kind: String,
    pub params: BTreeMap<String, f32>,
}

/// Directed slot edge in a [`MaterialGraphDef`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaterialEdgeDef {
    pub from_node: u32,
    pub from_slot: String,
    pub to_node: u32,
    pub to_slot: String,
}

/// Canonical PBR + advanced shader model + node-graph material definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialGraphDef {
    pub id: MaterialId,
    pub name: String,
    pub preset: String,
    pub shader_model: MaterialShaderModel,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub ior: f32,
    pub sss_color: [f32; 3],
    pub sss_strength: f32,
    pub sss_wrap: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub hair_strength: f32,
    pub hair_primary_shift: f32,
    pub hair_secondary_shift: f32,
    pub hair_scatter: f32,
    pub sheen_strength: f32,
    pub water_strength: f32,
    pub water_wave_scale: f32,
    pub water_wave_speed: f32,
    pub water_absorption: f32,
    pub detail_bump: f32,
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub textures: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub texture_asset_ids: BTreeMap<String, String>,
    pub graph_nodes: Vec<MaterialNodeDef>,
    pub graph_edges: Vec<MaterialEdgeDef>,
}

impl Default for MaterialGraphDef {
    fn default() -> Self {
        Self {
            id: MaterialId(1),
            name: "default".to_string(),
            preset: "default".to_string(),
            shader_model: MaterialShaderModel::StandardPbr,
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            ior: 1.5,
            sss_color: [1.0, 0.35, 0.25],
            sss_strength: 0.0,
            sss_wrap: 0.35,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
            hair_strength: 0.0,
            hair_primary_shift: -0.08,
            hair_secondary_shift: 0.12,
            hair_scatter: 0.35,
            sheen_strength: 0.0,
            water_strength: 0.0,
            water_wave_scale: 1.0,
            water_wave_speed: 1.0,
            water_absorption: 0.35,
            detail_bump: 0.0,
            alpha_cutoff: 0.5,
            double_sided: false,
            alpha_blend: false,
            textures: BTreeMap::new(),
            texture_asset_ids: BTreeMap::new(),
            graph_nodes: Vec::new(),
            graph_edges: Vec::new(),
        }
    }
}

/// Analytical light classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LightKind {
    Directional,
    Point,
    Spot,
    Area,
}

impl LightKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Directional => "Directional",
            Self::Point => "Point",
            Self::Spot => "Spot",
            Self::Area => "Area",
        }
    }

    fn from_str(s: &str) -> Option<Self> {
        match s {
            "Directional" => Some(Self::Directional),
            "Point" => Some(Self::Point),
            "Spot" => Some(Self::Spot),
            "Area" => Some(Self::Area),
            _ => None,
        }
    }
}

/// Light component definition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightDef {
    pub kind: LightKind,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    pub inner_cone_deg: f32,
    pub outer_cone_deg: f32,
    pub cast_shadows: bool,
    pub temperature_kelvin: f32,
    pub area_extent: [f32; 2],
}

impl Default for LightDef {
    fn default() -> Self {
        Self {
            kind: LightKind::Point,
            color: [1.0, 0.98, 0.95],
            intensity: 10.0,
            radius: 12.0,
            inner_cone_deg: 25.0,
            outer_cone_deg: 45.0,
            cast_shadows: true,
            temperature_kelvin: 6500.0,
            area_extent: [1.0, 1.0],
        }
    }
}

/// Camera component definition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraDef {
    pub fov_deg: f32,
    pub znear: f32,
    pub zfar: f32,
    pub aperture: f32,
    pub focus_distance: f32,
    pub exposure: f32,
    pub is_primary: bool,
}

impl Default for CameraDef {
    fn default() -> Self {
        Self {
            fov_deg: 55.0,
            znear: 0.1,
            zfar: 2000.0,
            aperture: 0.0,
            focus_distance: 10.0,
            exposure: 1.0,
            is_primary: false,
        }
    }
}

/// Live GPU skeletal skinning palette + 52 ARKit FACS facial morph weights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SkeletonPoseRef {
    pub skeleton_asset: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    pub bone_matrices: Vec<[[f32; 4]; 4]>,
    #[serde(with = "serde_f32_52")]
    pub morph_weights: [f32; 52],
    pub active_clip: Option<String>,
    pub clip_time: f32,
}

impl Default for SkeletonPoseRef {
    fn default() -> Self {
        Self {
            skeleton_asset: String::new(),
            asset_id: None,
            bone_matrices: Vec::new(),
            morph_weights: [0.0; 52],
            active_clip: None,
            clip_time: 0.0,
        }
    }
}

impl SkeletonPoseRef {
    pub fn from_skin_matrices_and_morphs(
        skeleton_asset: impl Into<String>,
        mats: &[Mat4],
        morphs: &[f32; 52],
    ) -> Self {
        Self {
            skeleton_asset: skeleton_asset.into(),
            asset_id: None,
            bone_matrices: mats.iter().map(Mat4::to_cols_array_2d).collect(),
            morph_weights: *morphs,
            active_clip: None,
            clip_time: 0.0,
        }
    }
}

/// Serializable scene-level physical weather and time-of-day state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherState {
    pub preset: String,
    pub time_of_day_hour: f32,
    pub latitude_deg: f32,
    pub day_of_year: u16,
    pub cloud_coverage: f32,
    pub cloud_density: f32,
    pub fog_density: f32,
    pub fog_height_falloff: f32,
    pub fog_color: [f32; 3],
    pub rain_intensity: f32,
    pub snow_intensity: f32,
    pub wind_direction_xz: [f32; 2],
    pub wind_speed: f32,
    pub gust_strength: f32,
    pub surface_wetness: f32,
    pub puddle_level: f32,
    pub snow_coverage: f32,
    pub temperature_c: f32,
    pub humidity: f32,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self::from_weather_system(&WeatherSystem::default())
    }
}

impl WeatherState {
    pub fn from_weather_system(ws: &WeatherSystem) -> Self {
        let preset_name = if ws.current.rain_intensity > 0.85 {
            "Thunderstorm"
        } else if ws.current.rain_intensity > 0.1 {
            "Rain"
        } else if ws.current.snow_intensity > 0.85 {
            "Blizzard"
        } else if ws.current.snow_intensity > 0.1 {
            "Snow"
        } else if ws.current.fog_density > 0.05 {
            "Fog"
        } else if ws.current.cloud_coverage > 0.75 {
            "Overcast"
        } else if ws.current.cloud_coverage > 0.3 {
            "PartlyCloudy"
        } else {
            "Clear"
        };
        Self {
            preset: preset_name.to_string(),
            time_of_day_hour: ws.time_of_day.hour,
            latitude_deg: ws.time_of_day.latitude_deg,
            day_of_year: ws.time_of_day.day_of_year,
            cloud_coverage: ws.current.cloud_coverage,
            cloud_density: ws.current.cloud_density,
            fog_density: ws.current.fog_density,
            fog_height_falloff: ws.current.fog_height_falloff,
            fog_color: ws.current.fog_color,
            rain_intensity: ws.current.rain_intensity,
            snow_intensity: ws.current.snow_intensity,
            wind_direction_xz: ws.wind.direction_xz,
            wind_speed: ws.wind.speed,
            gust_strength: ws.wind.gust_strength,
            surface_wetness: ws.surface_wetness,
            puddle_level: ws.puddle_level,
            snow_coverage: ws.snow_coverage,
            temperature_c: ws.current.temperature_c,
            humidity: ws.current.humidity,
        }
    }

    pub fn apply_to_weather_system(&self, ws: &mut WeatherSystem) {
        if let Some(p) = WeatherPreset::from_name(&self.preset) {
            ws.target = p.target_profile();
        }
        ws.time_of_day.hour = self.time_of_day_hour;
        ws.time_of_day.latitude_deg = self.latitude_deg;
        ws.time_of_day.day_of_year = self.day_of_year;
        ws.current.cloud_coverage = self.cloud_coverage;
        ws.current.cloud_density = self.cloud_density;
        ws.current.fog_density = self.fog_density;
        ws.current.fog_height_falloff = self.fog_height_falloff;
        ws.current.fog_color = self.fog_color;
        ws.current.rain_intensity = self.rain_intensity;
        ws.current.snow_intensity = self.snow_intensity;
        ws.current.wind_speed = self.wind_speed;
        ws.current.gust_strength = self.gust_strength;
        ws.current.temperature_c = self.temperature_c;
        ws.current.humidity = self.humidity;
        ws.wind.direction_xz = self.wind_direction_xz;
        ws.wind.speed = self.wind_speed;
        ws.wind.gust_strength = self.gust_strength;
        ws.surface_wetness = self.surface_wetness;
        ws.puddle_level = self.puddle_level;
        ws.snow_coverage = self.snow_coverage;
    }

    pub fn to_weather_system(&self) -> WeatherSystem {
        let mut ws = WeatherSystem::default();
        self.apply_to_weather_system(&mut ws);
        ws
    }
}

/// Deferred / projected decal component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DecalDef {
    pub radius: f32,
    pub normal: [f32; 3],
    pub opacity: f32,
    pub color: [f32; 3],
    pub emissive: f32,
    pub texture_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
}

impl Default for DecalDef {
    fn default() -> Self {
        Self {
            radius: 1.0,
            normal: [0.0, 1.0, 0.0],
            opacity: 1.0,
            color: [1.0, 1.0, 1.0],
            emissive: 0.0,
            texture_path: None,
            asset_id: None,
        }
    }
}

/// Volumetric water body component (refraction, absorption, caustics).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterVolumeDef {
    pub half_extents: [f32; 3],
    pub wave_scale: f32,
    pub wave_speed: f32,
    pub absorption: f32,
    pub ior: f32,
    pub caustic_strength: f32,
    pub fluid_density: f32,
}

impl Default for WaterVolumeDef {
    fn default() -> Self {
        Self {
            half_extents: [10.0, 1.0, 10.0],
            wave_scale: 1.0,
            wave_speed: 1.0,
            absorption: 0.35,
            ior: 1.333,
            caustic_strength: 0.6,
            fluid_density: 1000.0,
        }
    }
}

/// Rigid-body / collider attachment reference on an entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PhysicsComponentRef {
    pub body_type: String,
    pub collider_shape: String,
    pub half_extents: [f32; 3],
    pub radius: f32,
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub is_trigger: bool,
}

impl Default for PhysicsComponentRef {
    fn default() -> Self {
        Self {
            body_type: "Static".to_string(),
            collider_shape: "Box".to_string(),
            half_extents: [0.5, 0.5, 0.5],
            radius: 0.5,
            mass: 0.0,
            restitution: 0.2,
            friction: 0.6,
            is_trigger: false,
        }
    }
}

/// Navigation agent / dynamic carving attachment reference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavAgentRef {
    pub radius: f32,
    pub height: f32,
    pub max_speed: f32,
    pub carves_navmesh: bool,
    pub target: Option<[f32; 3]>,
}

impl Default for NavAgentRef {
    fn default() -> Self {
        Self {
            radius: 0.4,
            height: 1.8,
            max_speed: 5.0,
            carves_navmesh: false,
            target: None,
        }
    }
}

/// Spatial audio emitter attachment reference.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSourceRef {
    pub clip_or_preset: String,
    pub volume: f32,
    pub pitch: f32,
    pub min_dist: f32,
    pub max_dist: f32,
    pub looping: bool,
    pub spatialized: bool,
}

impl Default for AudioSourceRef {
    fn default() -> Self {
        Self {
            clip_or_preset: "ambience".to_string(),
            volume: 1.0,
            pitch: 1.0,
            min_dist: 1.0,
            max_dist: 35.0,
            looping: false,
            spatialized: true,
        }
    }
}

/// Attached script / blueprint module reference and persistent variable overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScriptComponentRef {
    pub script_id: String,
    pub source_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<String>,
    pub enabled: bool,
    pub vars: BTreeMap<String, f32>,
}

impl Default for ScriptComponentRef {
    fn default() -> Self {
        Self {
            script_id: String::new(),
            source_path: None,
            asset_id: None,
            enabled: true,
            vars: BTreeMap::new(),
        }
    }
}

/// Child template entry inside a [`PrefabDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefabEntitySpec {
    pub name: String,
    pub parent_index: Option<usize>,
    pub transform: Transform,
    pub tags: BTreeSet<String>,
    pub mesh: Option<MeshRef>,
    pub material: Option<MaterialId>,
    pub light: Option<LightDef>,
    pub physics: Option<PhysicsComponentRef>,
}

/// Reusable hierarchical prefab template in [`UnifiedScene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefabDef {
    pub name: String,
    pub entities: Vec<PrefabEntitySpec>,
}

/// Per-entity prefab instantiation metadata and overrides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrefabInstance {
    pub prefab_name: String,
    pub instance_index: u32,
    pub overrides: BTreeMap<String, String>,
}

/// Procedural smart animation component driving motion matching, warping, IK, and autonomy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SmartAnimComponent {
    pub enabled: bool,
    pub preset: String,
    pub archetype: String,
    pub motion_matching: bool,
    pub stride_warping: bool,
    pub orientation_warping: bool,
    pub foot_ik: bool,
    pub foot_locking: bool,
    pub pelvis_adjustment: bool,
    pub environmental_awareness: bool,
    pub living_autonomy: bool,
    pub physics_reactions: bool,
    pub responsiveness: f32,
    pub max_pelvis_drop: f32,
    pub gaze_target: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_item: Option<String>,
    /// glTF/GLB with the skinned mesh, skeleton and clips (file name; cooked as `anim/<name>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim_model: Option<String>,
    /// Authored animation graph JSON (file name; cooked as `anim/<name>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anim_graph: Option<String>,
    /// Let the graph's extracted root motion move the entity.
    #[serde(default)]
    pub root_motion: bool,
}

impl Default for SmartAnimComponent {
    fn default() -> Self {
        Self {
            enabled: true,
            preset: "biped_shooter".to_string(),
            archetype: "auto".to_string(),
            motion_matching: true,
            stride_warping: true,
            orientation_warping: true,
            foot_ik: true,
            foot_locking: true,
            pelvis_adjustment: true,
            environmental_awareness: true,
            living_autonomy: true,
            physics_reactions: true,
            responsiveness: 0.12,
            max_pelvis_drop: 0.38,
            gaze_target: None,
            held_item: None,
            anim_model: None,
            anim_graph: None,
            root_motion: false,
        }
    }
}

/// Network replication component attached to entities synchronized over multiplayer sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NetworkReplicationComponent {
    pub replicated: bool,
    pub owner_peer: u32,
    pub sync_transform: bool,
    pub sync_rate_hz: u16,
    pub interpolation_ms: f32,
}

impl Default for NetworkReplicationComponent {
    fn default() -> Self {
        Self {
            replicated: true,
            owner_peer: 0,
            sync_transform: true,
            sync_rate_hz: 60,
            interpolation_ms: 50.0,
        }
    }
}

/// Default horizontal player movement speed (m/s) persisted on [`UnifiedScene`].
pub const DEFAULT_SCENE_PLAYER_SPEED: f32 = 8.0;

fn default_player_speed() -> f32 {
    DEFAULT_SCENE_PLAYER_SPEED
}

fn default_ground_plane_y() -> Option<f32> {
    Some(0.0)
}

/// Persisted simulation runtime state for faithful mid-game `.aether` save/load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PersistedSimState {
    pub tick: u32,
    pub elapsed: f32,
    #[serde(default)]
    pub accumulator: f32,
    pub seed: u64,
    pub rng_state: u64,
    pub outcome: String,
    #[serde(default)]
    pub logic_begin_play_ran: bool,
    #[serde(default)]
    pub collected_pickups: BTreeSet<u64>,
    #[serde(default)]
    pub velocities: BTreeMap<u64, [f32; 3]>,
}

/// Persisted render camera framing override (`native_render_config { camera: ... }`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneCameraOverride {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fovy_deg: f32,
}

/// Typed gameplay variable value persisted in [`UnifiedScene::game_vars`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GameVarValue {
    Bool(bool),
    Number(f32),
    Str(String),
}

impl GameVarValue {
    pub fn as_f32(&self) -> f32 {
        match self {
            Self::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Self::Number(n) => *n,
            Self::Str(s) => s.parse::<f32>().unwrap_or(0.0),
        }
    }

    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0,
            Self::Str(s) => !s.is_empty() && !s.eq_ignore_ascii_case("false") && s != "0",
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Bool(b) => serde_json::Value::Bool(*b),
            Self::Number(n) => serde_json::json!(*n),
            Self::Str(s) => serde_json::Value::String(s.clone()),
        }
    }

    pub fn from_json(v: &serde_json::Value) -> Option<Self> {
        if let Some(b) = v.as_bool() {
            Some(Self::Bool(b))
        } else if let Some(n) = v.as_f64() {
            let f = n as f32;
            if f.is_finite() {
                Some(Self::Number(f))
            } else {
                None
            }
        } else {
            v.as_str().map(|s| Self::Str(s.to_string()))
        }
    }
}

/// Persistent script attached to a [`UnifiedScene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneScript {
    pub id: String,
    pub source: String,
    #[serde(default = "default_true_bool")]
    pub enabled: bool,
    #[serde(default)]
    pub vars: BTreeMap<String, f32>,
    #[serde(default)]
    pub begin_play_ran: bool,
}

fn default_true_bool() -> bool {
    true
}

/// Persistent point or spot light configured via `native_set_point_lights`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScenePointLight {
    pub position: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer_cone_deg: Option<f32>,
    pub color: [f32; 3],
    pub intensity: f32,
    pub radius: f32,
    #[serde(default)]
    pub cast_shadows: bool,
}

/// Persistent navmesh bake parameters so navmesh can be deterministically rebuilt on `.aether` load.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NavBakeRecord {
    pub agent_radius: f32,
    pub agent_height: f32,
    pub agent_climb: f32,
    pub max_slope_deg: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_size: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cell_height: Option<f32>,
}

/// Internal canonical payload serialized into `# aether_runtime_v1 <json>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct SceneRuntimePayloadV1 {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    scripts: Vec<SceneScript>,
    #[serde(default, skip_serializing_if = "LogicGraph::is_empty")]
    logic_graph: LogicGraph,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    game_vars: BTreeMap<String, GameVarValue>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    point_lights: Vec<ScenePointLight>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    greybox_brushes: Vec<GreyboxBrush>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    nav_bake_config: Option<NavBakeRecord>,
    #[serde(default = "default_player_speed")]
    player_speed: f32,
    #[serde(default = "default_ground_plane_y")]
    ground_plane_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    camera_override: Option<SceneCameraOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sim_state: Option<PersistedSimState>,
}

/// Unified entity owning hierarchy, transform, render, audio, physics, nav, and script components.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnifiedEntity {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    pub children: Vec<EntityId>,
    pub transform: Transform,
    pub world_matrix: [[f32; 4]; 4],
    pub visible: bool,
    pub tags: BTreeSet<String>,
    pub mesh: Option<MeshRef>,
    pub material: Option<MaterialId>,
    pub light: Option<LightDef>,
    pub camera: Option<CameraDef>,
    pub skeleton_pose: Option<SkeletonPoseRef>,
    pub decal: Option<DecalDef>,
    pub water_volume: Option<WaterVolumeDef>,
    pub prefab_instance: Option<PrefabInstance>,
    pub physics: Option<PhysicsComponentRef>,
    pub nav: Option<NavAgentRef>,
    pub audio: Option<AudioSourceRef>,
    pub script: Option<ScriptComponentRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub smart_anim: Option<SmartAnimComponent>,
    /// Secondary-motion (jiggle) document for the entity's skeleton.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jiggle: Option<crate::jiggle_runtime::JiggleComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkReplicationComponent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_health: Option<f32>,
}

impl UnifiedEntity {
    pub fn new(id: EntityId, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            parent: None,
            children: Vec::new(),
            transform: Transform::default(),
            world_matrix: Mat4::IDENTITY.to_cols_array_2d(),
            visible: true,
            tags: BTreeSet::new(),
            mesh: None,
            material: None,
            light: None,
            camera: None,
            skeleton_pose: None,
            decal: None,
            water_volume: None,
            prefab_instance: None,
            physics: None,
            nav: None,
            audio: None,
            script: None,
            smart_anim: None,
            jiggle: None,
            network: None,
            health: None,
            max_health: None,
        }
    }
}

impl Default for UnifiedEntity {
    fn default() -> Self {
        Self::new(EntityId(0), "")
    }
}

/// Serializable snapshot of canonical scene state used by transactions and [`UndoStack`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneSnapshot {
    pub name: String,
    pub entities: BTreeMap<EntityId, UnifiedEntity>,
    pub materials: BTreeMap<MaterialId, MaterialGraphDef>,
    pub prefabs: BTreeMap<String, PrefabDef>,
    pub weather: WeatherState,
    pub active_camera: Option<EntityId>,
    #[serde(default)]
    pub narrative: NarrativeState,
    #[serde(default)]
    pub scripts: Vec<SceneScript>,
    #[serde(default)]
    pub logic_graph: LogicGraph,
    #[serde(default)]
    pub game_vars: BTreeMap<String, GameVarValue>,
    #[serde(default)]
    pub point_lights: Vec<ScenePointLight>,
    #[serde(default)]
    pub greybox_brushes: Vec<GreyboxBrush>,
    #[serde(default)]
    pub nav_bake_config: Option<NavBakeRecord>,
    #[serde(default = "default_player_speed")]
    pub player_speed: f32,
    #[serde(default = "default_ground_plane_y")]
    pub ground_plane_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_override: Option<SceneCameraOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_state: Option<PersistedSimState>,
    pub next_entity_id: u64,
    pub next_material_id: u64,
}

/// Active transaction metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneTransaction {
    pub id: TxId,
    pub label: String,
    pub revision_before: u64,
    before: SceneSnapshot,
}

/// Errors returned by [`UnifiedScene::commit`] and [`UnifiedScene::rollback`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TxError {
    UnknownTx(TxId),
    NotTopmostTx { expected: TxId, got: TxId },
}

impl fmt::Display for TxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownTx(tx) => write!(f, "unknown or already closed transaction {}", tx.0),
            Self::NotTopmostTx { expected, got } => write!(
                f,
                "transaction {} is not topmost (expected {})",
                got.0, expected.0
            ),
        }
    }
}

impl std::error::Error for TxError {}

/// One deterministic undo/redo step capturing before/after snapshots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndoEntry {
    pub label: String,
    pub before: SceneSnapshot,
    pub after: SceneSnapshot,
}

/// Deterministic undo/redo stack for [`UnifiedScene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndoStack {
    undo_buf: Vec<UndoEntry>,
    redo_buf: Vec<UndoEntry>,
    max_depth: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new()
    }
}

impl UndoStack {
    pub fn new() -> Self {
        Self {
            undo_buf: Vec::new(),
            redo_buf: Vec::new(),
            max_depth: 256,
        }
    }

    pub fn with_max_depth(max_depth: usize) -> Self {
        Self {
            undo_buf: Vec::new(),
            redo_buf: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    pub fn push(&mut self, entry: UndoEntry) {
        if self.undo_buf.len() >= self.max_depth {
            self.undo_buf.remove(0);
        }
        self.undo_buf.push(entry);
        self.redo_buf.clear();
    }

    pub fn undo(&mut self, scene: &mut UnifiedScene) -> bool {
        let Some(entry) = self.undo_buf.pop() else {
            return false;
        };
        scene.restore_snapshot(&entry.before);
        self.redo_buf.push(entry);
        true
    }

    pub fn redo(&mut self, scene: &mut UnifiedScene) -> bool {
        let Some(entry) = self.redo_buf.pop() else {
            return false;
        };
        scene.restore_snapshot(&entry.after);
        self.undo_buf.push(entry);
        true
    }

    pub fn undo_len(&self) -> usize {
        self.undo_buf.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_buf.len()
    }

    pub fn last_label(&self) -> Option<&str> {
        self.undo_buf.last().map(|e| e.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo_buf.clear();
        self.redo_buf.clear();
    }
}

/// Error returned while parsing a `.aether` text scene document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AetherTextError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for AetherTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, ".aether parse error at line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for AetherTextError {}

/// Single authoritative, deterministic, transactional world scene graph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnifiedScene {
    pub name: String,
    pub entities: BTreeMap<EntityId, UnifiedEntity>,
    pub materials: BTreeMap<MaterialId, MaterialGraphDef>,
    pub prefabs: BTreeMap<String, PrefabDef>,
    pub weather: WeatherState,
    pub active_camera: Option<EntityId>,
    #[serde(default)]
    pub narrative: NarrativeState,
    #[serde(default)]
    pub scripts: Vec<SceneScript>,
    #[serde(default)]
    pub logic_graph: LogicGraph,
    #[serde(default)]
    pub game_vars: BTreeMap<String, GameVarValue>,
    #[serde(default)]
    pub point_lights: Vec<ScenePointLight>,
    #[serde(default)]
    pub greybox_brushes: Vec<GreyboxBrush>,
    #[serde(default)]
    pub nav_bake_config: Option<NavBakeRecord>,
    #[serde(default = "default_player_speed")]
    pub player_speed: f32,
    #[serde(default = "default_ground_plane_y")]
    pub ground_plane_y: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_override: Option<SceneCameraOverride>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sim_state: Option<PersistedSimState>,
    next_entity_id: u64,
    next_material_id: u64,
    next_tx_id: u64,
    revision: u64,
    dirty_entities: BTreeSet<EntityId>,
    tx_stack: Vec<SceneTransaction>,
    undo_stack: UndoStack,
}

impl Default for UnifiedScene {
    fn default() -> Self {
        Self::new("UntitledScene")
    }
}

impl UnifiedScene {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            entities: BTreeMap::new(),
            materials: BTreeMap::new(),
            prefabs: BTreeMap::new(),
            weather: WeatherState::default(),
            active_camera: None,
            narrative: NarrativeState::default(),
            scripts: Vec::new(),
            logic_graph: LogicGraph::default(),
            game_vars: BTreeMap::new(),
            point_lights: Vec::new(),
            greybox_brushes: Vec::new(),
            nav_bake_config: None,
            player_speed: DEFAULT_SCENE_PLAYER_SPEED,
            ground_plane_y: Some(0.0),
            camera_override: None,
            sim_state: None,
            next_entity_id: 1,
            next_material_id: 1,
            next_tx_id: 1,
            revision: 0,
            dirty_entities: BTreeSet::new(),
            tx_stack: Vec::new(),
            undo_stack: UndoStack::new(),
        }
    }

    pub fn next_entity_id(&self) -> u64 {
        self.next_entity_id
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn len(&self) -> usize {
        self.entities.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
    }

    pub fn get(&self, id: EntityId) -> Option<&UnifiedEntity> {
        self.entities.get(&id)
    }

    pub fn get_mut(&mut self, id: EntityId) -> Option<&mut UnifiedEntity> {
        if self.entities.contains_key(&id) {
            self.dirty_entities.insert(id);
            self.revision += 1;
        }
        self.entities.get_mut(&id)
    }

    pub fn mark_dirty(&mut self, id: EntityId) {
        if self.entities.contains_key(&id) {
            self.dirty_entities.insert(id);
        }
    }

    pub fn take_dirty_entities(&mut self) -> Vec<EntityId> {
        let out: Vec<EntityId> = self.dirty_entities.iter().copied().collect();
        self.dirty_entities.clear();
        out
    }

    pub fn spawn(&mut self, name: impl Into<String>) -> EntityId {
        let id = EntityId(self.next_entity_id);
        self.next_entity_id += 1;
        let entity = UnifiedEntity::new(id, name);
        self.entities.insert(id, entity);
        self.dirty_entities.insert(id);
        self.revision += 1;
        id
    }

    pub fn insert_entity(&mut self, mut entity: UnifiedEntity) -> EntityId {
        if entity.id.0 == 0 {
            entity.id = EntityId(self.next_entity_id);
            self.next_entity_id += 1;
        } else if entity.id.0 >= self.next_entity_id {
            self.next_entity_id = entity.id.0 + 1;
        }
        let id = entity.id;
        let parent = entity.parent;
        self.entities.insert(id, entity);
        if let Some(pid) = parent {
            if let Some(p) = self.entities.get_mut(&pid) {
                if !p.children.contains(&id) {
                    p.children.push(id);
                }
            }
        }
        self.dirty_entities.insert(id);
        self.revision += 1;
        id
    }

    pub fn delete(&mut self, id: EntityId) -> Option<UnifiedEntity> {
        let entity = self.entities.remove(&id)?;
        if let Some(pid) = entity.parent {
            if let Some(p) = self.entities.get_mut(&pid) {
                p.children.retain(|&c| c != id);
            }
        }
        for &cid in &entity.children {
            if let Some(c) = self.entities.get_mut(&cid) {
                c.parent = None;
                self.dirty_entities.insert(cid);
            }
        }
        if self.active_camera == Some(id) {
            self.active_camera = None;
        }
        self.dirty_entities.insert(id);
        self.revision += 1;
        Some(entity)
    }

    pub fn insert_material(&mut self, mut mat: MaterialGraphDef) -> MaterialId {
        if mat.id.0 == 0 {
            mat.id = MaterialId(self.next_material_id);
            self.next_material_id += 1;
        } else if mat.id.0 >= self.next_material_id {
            self.next_material_id = mat.id.0 + 1;
        }
        let id = mat.id;
        self.materials.insert(id, mat);
        self.revision += 1;
        id
    }

    pub fn alloc_material(&mut self, name: impl Into<String>) -> MaterialId {
        let id = MaterialId(self.next_material_id);
        self.next_material_id += 1;
        let name = name.into();
        let mat = MaterialGraphDef {
            id,
            name: name.clone(),
            preset: name,
            ..Default::default()
        };
        self.materials.insert(id, mat);
        self.revision += 1;
        id
    }

    /// Cycle-safe reparenting: rejects self-parenting or parenting under a descendant.
    pub fn reparent(&mut self, child: EntityId, new_parent: Option<EntityId>) -> bool {
        if !self.entities.contains_key(&child) {
            return false;
        }
        if let Some(np) = new_parent {
            if np == child || !self.entities.contains_key(&np) {
                return false;
            }
            let mut cur = Some(np);
            let mut visited = 0usize;
            while let Some(anc) = cur {
                if anc == child {
                    return false;
                }
                visited += 1;
                if visited > self.entities.len() {
                    return false;
                }
                cur = self.entities.get(&anc).and_then(|e| e.parent);
            }
        }

        let old_parent = self.entities.get(&child).and_then(|e| e.parent);
        if old_parent == new_parent {
            return true;
        }
        if let Some(op) = old_parent {
            if let Some(p) = self.entities.get_mut(&op) {
                p.children.retain(|&c| c != child);
            }
        }
        if let Some(c) = self.entities.get_mut(&child) {
            c.parent = new_parent;
        }
        if let Some(np) = new_parent {
            if let Some(p) = self.entities.get_mut(&np) {
                if !p.children.contains(&child) {
                    p.children.push(child);
                }
            }
        }
        self.dirty_entities.insert(child);
        self.revision += 1;
        true
    }

    /// Top-down deterministic world matrix propagation from all root entities.
    pub fn propagate_transforms(&mut self) {
        crate::profile_scope!("UnifiedScene::propagate_transforms", "scene");
        let roots: Vec<EntityId> = self
            .entities
            .values()
            .filter(|e| e.parent.is_none())
            .map(|e| e.id)
            .collect();
        let mut stack: Vec<(EntityId, Mat4)> =
            roots.into_iter().rev().map(|r| (r, Mat4::IDENTITY)).collect();
        let mut visited = BTreeSet::new();
        while let Some((id, parent_world)) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            let (world, children) = match self.entities.get_mut(&id) {
                Some(entity) => {
                    let w = parent_world * entity.transform.local_matrix();
                    entity.world_matrix = w.to_cols_array_2d();
                    (w, entity.children.clone())
                }
                None => continue,
            };
            for cid in children.into_iter().rev() {
                stack.push((cid, world));
            }
        }
    }

    /// Instantiate a registered prefab by name, returning spawned entity IDs.
    pub fn spawn_prefab(
        &mut self,
        prefab_name: &str,
        instance_index: u32,
        root_transform: Option<Transform>,
    ) -> Vec<EntityId> {
        let Some(prefab) = self.prefabs.get(prefab_name).cloned() else {
            return Vec::new();
        };
        let mut ids = Vec::with_capacity(prefab.entities.len());
        for (idx, spec) in prefab.entities.iter().enumerate() {
            let id = self.spawn(spec.name.clone());
            if let Some(ent) = self.entities.get_mut(&id) {
                ent.transform = if idx == 0 {
                    root_transform.unwrap_or(spec.transform)
                } else {
                    spec.transform
                };
                ent.tags = spec.tags.clone();
                ent.mesh = spec.mesh.clone();
                ent.material = spec.material;
                ent.light = spec.light;
                ent.physics = spec.physics.clone();
                ent.prefab_instance = Some(PrefabInstance {
                    prefab_name: prefab.name.clone(),
                    instance_index,
                    overrides: BTreeMap::new(),
                });
            }
            ids.push(id);
        }
        for (idx, spec) in prefab.entities.iter().enumerate() {
            if let Some(pidx) = spec.parent_index {
                if let (Some(&cid), Some(&pid)) = (ids.get(idx), ids.get(pidx)) {
                    self.reparent(cid, Some(pid));
                }
            }
        }
        self.propagate_transforms();
        ids
    }

    pub fn snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            name: self.name.clone(),
            entities: self.entities.clone(),
            materials: self.materials.clone(),
            prefabs: self.prefabs.clone(),
            weather: self.weather.clone(),
            active_camera: self.active_camera,
            narrative: self.narrative.clone(),
            scripts: self.scripts.clone(),
            logic_graph: self.logic_graph.clone(),
            game_vars: self.game_vars.clone(),
            point_lights: self.point_lights.clone(),
            greybox_brushes: self.greybox_brushes.clone(),
            nav_bake_config: self.nav_bake_config.clone(),
            player_speed: self.player_speed,
            ground_plane_y: self.ground_plane_y,
            camera_override: self.camera_override.clone(),
            sim_state: self.sim_state.clone(),
            next_entity_id: self.next_entity_id,
            next_material_id: self.next_material_id,
        }
    }

    pub fn restore_snapshot(&mut self, snap: &SceneSnapshot) {
        self.dirty_entities.extend(self.entities.keys().copied());
        self.name = snap.name.clone();
        self.entities = snap.entities.clone();
        self.materials = snap.materials.clone();
        self.prefabs = snap.prefabs.clone();
        self.weather = snap.weather.clone();
        self.active_camera = snap.active_camera;
        self.narrative = snap.narrative.clone();
        self.scripts = snap.scripts.clone();
        self.logic_graph = snap.logic_graph.clone();
        self.game_vars = snap.game_vars.clone();
        self.point_lights = snap.point_lights.clone();
        self.greybox_brushes = snap.greybox_brushes.clone();
        self.nav_bake_config = snap.nav_bake_config.clone();
        self.player_speed = snap.player_speed;
        self.ground_plane_y = snap.ground_plane_y;
        self.camera_override = snap.camera_override.clone();
        self.sim_state = snap.sim_state.clone();
        self.next_entity_id = snap.next_entity_id;
        self.next_material_id = snap.next_material_id;
        self.dirty_entities.extend(self.entities.keys().copied());
        self.revision += 1;
        self.propagate_transforms();
    }

    /// Begin a transactional edit (supports nested transactions / savepoints).
    pub fn begin_tx(&mut self, label: &str) -> TxId {
        let id = TxId(self.next_tx_id);
        self.next_tx_id += 1;
        let tx = SceneTransaction {
            id,
            label: label.to_string(),
            revision_before: self.revision,
            before: self.snapshot(),
        };
        self.tx_stack.push(tx);
        id
    }

    /// Commit the topmost transaction. Inner transactions merge into their parent transaction;
    /// committing the outermost transaction pushes an [`UndoEntry`] onto the scene's [`UndoStack`].
    pub fn commit(&mut self, tx: TxId) -> Result<(), TxError> {
        let Some(top) = self.tx_stack.last() else {
            return Err(TxError::UnknownTx(tx));
        };
        if top.id != tx {
            if self.tx_stack.iter().any(|t| t.id == tx) {
                return Err(TxError::NotTopmostTx {
                    expected: top.id,
                    got: tx,
                });
            }
            return Err(TxError::UnknownTx(tx));
        }
        let popped = self.tx_stack.pop().expect("checked non-empty");
        self.propagate_transforms();
        if self.tx_stack.is_empty() {
            let after = self.snapshot();
            if popped.before != after {
                self.undo_stack.push(UndoEntry {
                    label: popped.label,
                    before: popped.before,
                    after,
                });
            }
        }
        Ok(())
    }

    /// Roll back an open transaction, restoring the scene to the snapshot captured at `begin_tx`.
    /// Rolling back an outer transaction unwinds any nested inner transactions.
    pub fn rollback(&mut self, tx: TxId) -> Result<(), TxError> {
        let Some(pos) = self.tx_stack.iter().rposition(|t| t.id == tx) else {
            return Err(TxError::UnknownTx(tx));
        };
        let target = self.tx_stack.drain(pos..).next().expect("valid index");
        self.restore_snapshot(&target.before);
        Ok(())
    }

    pub fn active_tx_depth(&self) -> usize {
        self.tx_stack.len()
    }

    pub fn current_tx_id(&self) -> TxId {
        self.tx_stack
            .last()
            .map(|t| t.id)
            .unwrap_or_else(|| TxId(self.next_tx_id.saturating_sub(1)))
    }

    pub fn undo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.undo_buf.pop() else {
            return false;
        };
        self.restore_snapshot(&entry.before);
        self.undo_stack.redo_buf.push(entry);
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(entry) = self.undo_stack.redo_buf.pop() else {
            return false;
        };
        self.restore_snapshot(&entry.after);
        self.undo_stack.undo_buf.push(entry);
        true
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.undo_len()
    }

    pub fn redo_len(&self) -> usize {
        self.undo_stack.redo_len()
    }

    /// Convert a legacy [`SceneGraph`] into a canonical [`UnifiedScene`].
    pub fn from_scene_graph(sg: &SceneGraph) -> Self {
        let mut unified = Self::new("ImportedSceneGraph");
        unified.sync_from_scene_graph(sg);
        unified
    }

    /// Synchronize entities and materials in-place from a [`SceneGraph`].
    pub fn sync_from_scene_graph(&mut self, sg: &SceneGraph) {
        let mut incoming_ids = BTreeSet::new();
        let mut preset_to_mat: BTreeMap<String, MaterialId> = self
            .materials
            .values()
            .map(|m| (m.preset.clone(), m.id))
            .collect();

        let mut sorted_nodes: Vec<&EntityNode> = sg.nodes_iter().collect();
        sorted_nodes.sort_by_key(|n| n.id);

        for node in sorted_nodes {
            let eid = EntityId(u64::from(node.id));
            incoming_ids.insert(eid);

            let mat_id = if let Some(&existing) = preset_to_mat.get(&node.material_preset) {
                existing
            } else {
                let id = self.alloc_material(node.material_preset.clone());
                preset_to_mat.insert(node.material_preset.clone(), id);
                id
            };

            let mut ent = UnifiedEntity::new(eid, node.name.clone());
            ent.parent = node.parent.map(|p| EntityId(u64::from(p)));
            ent.children = node.children.iter().map(|&c| EntityId(u64::from(c))).collect();
            ent.transform = Transform::from_trs(node.local_pos, node.local_rot, node.local_scale);
            ent.world_matrix = node.world_matrix.to_cols_array_2d();
            ent.visible = node.visible;
            ent.tags = node.tags.iter().cloned().collect();
            ent.material = Some(mat_id);
            if let Some(src) = &node.prefab_source {
                ent.prefab_instance = Some(PrefabInstance {
                    prefab_name: src.clone(),
                    instance_index: 0,
                    overrides: BTreeMap::new(),
                });
            }
            if eid.0 >= self.next_entity_id {
                self.next_entity_id = eid.0 + 1;
            }
            self.entities.insert(eid, ent);
            self.dirty_entities.insert(eid);
        }

        let stale: Vec<EntityId> = self
            .entities
            .keys()
            .copied()
            .filter(|id| !incoming_ids.contains(id))
            .collect();
        for id in stale {
            self.entities.remove(&id);
            self.dirty_entities.insert(id);
        }
        self.propagate_transforms();
        self.revision += 1;
    }

    /// Export hierarchy and transforms back into a legacy [`SceneGraph`].
    pub fn to_scene_graph(&self) -> SceneGraph {
        let mut sg = SceneGraph::new();
        for ent in self.entities.values() {
            let id = u32::try_from(ent.id.0).unwrap_or(0);
            let mut node = EntityNode::new(id, ent.name.clone());
            node.parent = ent.parent.and_then(|p| u32::try_from(p.0).ok());
            node.children = ent
                .children
                .iter()
                .filter_map(|c| u32::try_from(c.0).ok())
                .collect();
            node.local_pos = Vec3::from_array(ent.transform.translation);
            node.local_rot = Quat::from_array(ent.transform.rotation).normalize();
            node.local_scale = Vec3::from_array(ent.transform.scale);
            node.world_matrix = Mat4::from_cols_array_2d(&ent.world_matrix);
            node.visible = ent.visible;
            node.tags = ent.tags.iter().cloned().collect();
            node.prefab_source = ent.prefab_instance.as_ref().map(|p| p.prefab_name.clone());
            node.material_preset = ent
                .material
                .and_then(|mid| self.materials.get(&mid))
                .map(|m| m.preset.clone())
                .unwrap_or_else(|| "default".to_string());
            sg.insert_node(node);
        }
        sg.propagate_transforms();
        sg
    }

    /// Serialize the entire scene deterministically into the diffable text-native `.aether` format.
    pub fn to_aether_text(&self) -> String {
        crate::profile_scope!("UnifiedScene::to_aether_text", "scene");
        let mut out = String::new();
        let cam_str = match self.active_camera {
            Some(id) => id.0.to_string(),
            None => "none".to_string(),
        };
        out.push_str(&format!(
            "aether_scene v1 {} next_entity_id={} next_material_id={} active_camera={}\n",
            escape_str(&self.name),
            self.next_entity_id,
            self.next_material_id,
            cam_str
        ));

        // Weather block
        out.push_str("weather {\n");
        out.push_str(&format!("  preset = {}\n", escape_str(&self.weather.preset)));
        out.push_str(&format!("  time_of_day_hour = {}\n", fmt_f32(self.weather.time_of_day_hour)));
        out.push_str(&format!("  latitude_deg = {}\n", fmt_f32(self.weather.latitude_deg)));
        out.push_str(&format!("  day_of_year = {}\n", self.weather.day_of_year));
        out.push_str(&format!("  cloud_coverage = {}\n", fmt_f32(self.weather.cloud_coverage)));
        out.push_str(&format!("  cloud_density = {}\n", fmt_f32(self.weather.cloud_density)));
        out.push_str(&format!("  fog_density = {}\n", fmt_f32(self.weather.fog_density)));
        out.push_str(&format!("  fog_height_falloff = {}\n", fmt_f32(self.weather.fog_height_falloff)));
        out.push_str(&format!("  fog_color = {}\n", fmt_vec3(self.weather.fog_color)));
        out.push_str(&format!("  rain_intensity = {}\n", fmt_f32(self.weather.rain_intensity)));
        out.push_str(&format!("  snow_intensity = {}\n", fmt_f32(self.weather.snow_intensity)));
        out.push_str(&format!("  wind_direction_xz = {}\n", fmt_vec2(self.weather.wind_direction_xz)));
        out.push_str(&format!("  wind_speed = {}\n", fmt_f32(self.weather.wind_speed)));
        out.push_str(&format!("  gust_strength = {}\n", fmt_f32(self.weather.gust_strength)));
        out.push_str(&format!("  surface_wetness = {}\n", fmt_f32(self.weather.surface_wetness)));
        out.push_str(&format!("  puddle_level = {}\n", fmt_f32(self.weather.puddle_level)));
        out.push_str(&format!("  snow_coverage = {}\n", fmt_f32(self.weather.snow_coverage)));
        out.push_str(&format!("  temperature_c = {}\n", fmt_f32(self.weather.temperature_c)));
        out.push_str(&format!("  humidity = {}\n", fmt_f32(self.weather.humidity)));
        out.push_str("}\n");

        // Materials (sorted by MaterialId)
        for mat in self.materials.values() {
            out.push_str(&format!("material {} {} {{\n", mat.id.0, escape_str(&mat.name)));
            out.push_str(&format!("  preset = {}\n", escape_str(&mat.preset)));
            out.push_str(&format!("  shader_model = {}\n", mat.shader_model.as_str()));
            out.push_str(&format!("  base_color = {}\n", fmt_vec4(mat.base_color)));
            out.push_str(&format!("  metallic = {}\n", fmt_f32(mat.metallic)));
            out.push_str(&format!("  roughness = {}\n", fmt_f32(mat.roughness)));
            out.push_str(&format!("  emissive = {}\n", fmt_vec3(mat.emissive)));
            out.push_str(&format!("  ior = {}\n", fmt_f32(mat.ior)));
            out.push_str(&format!("  sss_color = {}\n", fmt_vec3(mat.sss_color)));
            out.push_str(&format!("  sss_strength = {}\n", fmt_f32(mat.sss_strength)));
            out.push_str(&format!("  sss_wrap = {}\n", fmt_f32(mat.sss_wrap)));
            out.push_str(&format!("  clearcoat = {}\n", fmt_f32(mat.clearcoat)));
            out.push_str(&format!("  clearcoat_roughness = {}\n", fmt_f32(mat.clearcoat_roughness)));
            out.push_str(&format!("  hair_strength = {}\n", fmt_f32(mat.hair_strength)));
            out.push_str(&format!("  hair_primary_shift = {}\n", fmt_f32(mat.hair_primary_shift)));
            out.push_str(&format!("  hair_secondary_shift = {}\n", fmt_f32(mat.hair_secondary_shift)));
            out.push_str(&format!("  hair_scatter = {}\n", fmt_f32(mat.hair_scatter)));
            out.push_str(&format!("  sheen_strength = {}\n", fmt_f32(mat.sheen_strength)));
            out.push_str(&format!("  water_strength = {}\n", fmt_f32(mat.water_strength)));
            out.push_str(&format!("  water_wave_scale = {}\n", fmt_f32(mat.water_wave_scale)));
            out.push_str(&format!("  water_wave_speed = {}\n", fmt_f32(mat.water_wave_speed)));
            out.push_str(&format!("  water_absorption = {}\n", fmt_f32(mat.water_absorption)));
            out.push_str(&format!("  detail_bump = {}\n", fmt_f32(mat.detail_bump)));
            out.push_str(&format!("  alpha_cutoff = {}\n", fmt_f32(mat.alpha_cutoff)));
            out.push_str(&format!("  double_sided = {}\n", mat.double_sided));
            out.push_str(&format!("  alpha_blend = {}\n", mat.alpha_blend));
            for (slot, path) in &mat.textures {
                out.push_str(&format!("  texture {} = {}\n", escape_str(slot), escape_str(path)));
            }
            for (slot, aid) in &mat.texture_asset_ids {
                out.push_str(&format!(
                    "  texture_asset_id {} = {}\n",
                    escape_str(slot),
                    escape_str(aid)
                ));
            }
            for node in &mat.graph_nodes {
                out.push_str(&format!("  node {} {} {{\n", node.id, escape_str(&node.kind)));
                for (k, v) in &node.params {
                    out.push_str(&format!("    param {} = {}\n", escape_str(k), fmt_f32(*v)));
                }
                out.push_str("  }\n");
            }
            for edge in &mat.graph_edges {
                out.push_str(&format!(
                    "  edge {} {} -> {} {}\n",
                    edge.from_node,
                    escape_str(&edge.from_slot),
                    edge.to_node,
                    escape_str(&edge.to_slot)
                ));
            }
            out.push_str("}\n");
        }

        // Prefabs (sorted by name)
        for prefab in self.prefabs.values() {
            out.push_str(&format!("prefab {} {{\n", escape_str(&prefab.name)));
            for (idx, spec) in prefab.entities.iter().enumerate() {
                out.push_str(&format!("  node {} {} {{\n", idx, escape_str(&spec.name)));
                let p_str = match spec.parent_index {
                    Some(pi) => pi.to_string(),
                    None => "none".to_string(),
                };
                out.push_str(&format!("    parent_index = {}\n", p_str));
                out.push_str(&format!("    t = {}\n", fmt_vec3(spec.transform.translation)));
                out.push_str(&format!("    r = {}\n", fmt_vec4(spec.transform.rotation)));
                out.push_str(&format!("    s = {}\n", fmt_vec3(spec.transform.scale)));
                if !spec.tags.is_empty() {
                    let tags: Vec<String> = spec.tags.iter().map(|t| escape_str(t)).collect();
                    out.push_str(&format!("    tags = [{}]\n", tags.join(", ")));
                }
                if let Some(mid) = spec.material {
                    out.push_str(&format!("    material = {}\n", mid.0));
                }
                if let Some(m) = &spec.mesh {
                    write_mesh_block(&mut out, "    ", m);
                }
                if let Some(l) = &spec.light {
                    write_light_block(&mut out, "    ", l);
                }
                if let Some(p) = &spec.physics {
                    write_physics_block(&mut out, "    ", p);
                }
                out.push_str("  }\n");
            }
            out.push_str("}\n");
        }

        // Entities (sorted by EntityId)
        for ent in self.entities.values() {
            out.push_str(&format!("entity {} {} {{\n", ent.id.0, escape_str(&ent.name)));
            let p_str = match ent.parent {
                Some(pid) => pid.0.to_string(),
                None => "none".to_string(),
            };
            out.push_str(&format!("  parent = {}\n", p_str));
            out.push_str(&format!("  visible = {}\n", ent.visible));
            out.push_str(&format!("  t = {}\n", fmt_vec3(ent.transform.translation)));
            out.push_str(&format!("  r = {}\n", fmt_vec4(ent.transform.rotation)));
            out.push_str(&format!("  s = {}\n", fmt_vec3(ent.transform.scale)));
            if !ent.tags.is_empty() {
                let tags: Vec<String> = ent.tags.iter().map(|t| escape_str(t)).collect();
                out.push_str(&format!("  tags = [{}]\n", tags.join(", ")));
            }
            if let Some(mid) = ent.material {
                out.push_str(&format!("  material = {}\n", mid.0));
            }
            if let Some(hp) = ent.health {
                out.push_str(&format!("  health = {}\n", fmt_f32(hp)));
            }
            if let Some(mhp) = ent.max_health {
                out.push_str(&format!("  max_health = {}\n", fmt_f32(mhp)));
            }
            if let Some(m) = &ent.mesh {
                write_mesh_block(&mut out, "  ", m);
            }
            if let Some(l) = &ent.light {
                write_light_block(&mut out, "  ", l);
            }
            if let Some(c) = &ent.camera {
                out.push_str("  camera {\n");
                out.push_str(&format!("    fov_deg = {}\n", fmt_f32(c.fov_deg)));
                out.push_str(&format!("    znear = {}\n", fmt_f32(c.znear)));
                out.push_str(&format!("    zfar = {}\n", fmt_f32(c.zfar)));
                out.push_str(&format!("    aperture = {}\n", fmt_f32(c.aperture)));
                out.push_str(&format!("    focus_distance = {}\n", fmt_f32(c.focus_distance)));
                out.push_str(&format!("    exposure = {}\n", fmt_f32(c.exposure)));
                out.push_str(&format!("    is_primary = {}\n", c.is_primary));
                out.push_str("  }\n");
            }
            if let Some(sk) = &ent.skeleton_pose {
                out.push_str("  skeleton_pose {\n");
                out.push_str(&format!("    skeleton_asset = {}\n", escape_str(&sk.skeleton_asset)));
                if let Some(aid) = &sk.asset_id {
                    out.push_str(&format!("    asset_id = {}\n", escape_str(aid)));
                }
                if let Some(clip) = &sk.active_clip {
                    out.push_str(&format!("    active_clip = {}\n", escape_str(clip)));
                }
                out.push_str(&format!("    clip_time = {}\n", fmt_f32(sk.clip_time)));
                out.push_str(&format!("    bone_count = {}\n", sk.bone_matrices.len()));
                for (bi, bm) in sk.bone_matrices.iter().enumerate() {
                    out.push_str(&format!("    bone[{}] = {}\n", bi, fmt_mat4(bm)));
                }
                out.push_str(&format!("    morphs = {}\n", fmt_f32_slice(&sk.morph_weights)));
                out.push_str("  }\n");
            }
            if let Some(d) = &ent.decal {
                out.push_str("  decal {\n");
                out.push_str(&format!("    radius = {}\n", fmt_f32(d.radius)));
                out.push_str(&format!("    normal = {}\n", fmt_vec3(d.normal)));
                out.push_str(&format!("    opacity = {}\n", fmt_f32(d.opacity)));
                out.push_str(&format!("    color = {}\n", fmt_vec3(d.color)));
                out.push_str(&format!("    emissive = {}\n", fmt_f32(d.emissive)));
                if let Some(tp) = &d.texture_path {
                    out.push_str(&format!("    texture_path = {}\n", escape_str(tp)));
                }
                if let Some(aid) = &d.asset_id {
                    out.push_str(&format!("    asset_id = {}\n", escape_str(aid)));
                }
                out.push_str("  }\n");
            }
            if let Some(w) = &ent.water_volume {
                out.push_str("  water {\n");
                out.push_str(&format!("    half_extents = {}\n", fmt_vec3(w.half_extents)));
                out.push_str(&format!("    wave_scale = {}\n", fmt_f32(w.wave_scale)));
                out.push_str(&format!("    wave_speed = {}\n", fmt_f32(w.wave_speed)));
                out.push_str(&format!("    absorption = {}\n", fmt_f32(w.absorption)));
                out.push_str(&format!("    ior = {}\n", fmt_f32(w.ior)));
                out.push_str(&format!("    caustic_strength = {}\n", fmt_f32(w.caustic_strength)));
                out.push_str(&format!("    fluid_density = {}\n", fmt_f32(w.fluid_density)));
                out.push_str("  }\n");
            }
            if let Some(pi) = &ent.prefab_instance {
                out.push_str("  prefab_instance {\n");
                out.push_str(&format!("    prefab_name = {}\n", escape_str(&pi.prefab_name)));
                out.push_str(&format!("    instance_index = {}\n", pi.instance_index));
                for (k, v) in &pi.overrides {
                    out.push_str(&format!("    override {} = {}\n", escape_str(k), escape_str(v)));
                }
                out.push_str("  }\n");
            }
            if let Some(p) = &ent.physics {
                write_physics_block(&mut out, "  ", p);
            }
            if let Some(n) = &ent.nav {
                out.push_str("  nav {\n");
                out.push_str(&format!("    radius = {}\n", fmt_f32(n.radius)));
                out.push_str(&format!("    height = {}\n", fmt_f32(n.height)));
                out.push_str(&format!("    max_speed = {}\n", fmt_f32(n.max_speed)));
                out.push_str(&format!("    carves_navmesh = {}\n", n.carves_navmesh));
                if let Some(t) = n.target {
                    out.push_str(&format!("    target = {}\n", fmt_vec3(t)));
                }
                out.push_str("  }\n");
            }
            if let Some(a) = &ent.audio {
                out.push_str("  audio {\n");
                out.push_str(&format!("    clip_or_preset = {}\n", escape_str(&a.clip_or_preset)));
                out.push_str(&format!("    volume = {}\n", fmt_f32(a.volume)));
                out.push_str(&format!("    pitch = {}\n", fmt_f32(a.pitch)));
                out.push_str(&format!("    min_dist = {}\n", fmt_f32(a.min_dist)));
                out.push_str(&format!("    max_dist = {}\n", fmt_f32(a.max_dist)));
                out.push_str(&format!("    looping = {}\n", a.looping));
                out.push_str(&format!("    spatialized = {}\n", a.spatialized));
                out.push_str("  }\n");
            }
            if let Some(sc) = &ent.script {
                out.push_str("  script {\n");
                out.push_str(&format!("    script_id = {}\n", escape_str(&sc.script_id)));
                if let Some(sp) = &sc.source_path {
                    out.push_str(&format!("    source_path = {}\n", escape_str(sp)));
                }
                if let Some(aid) = &sc.asset_id {
                    out.push_str(&format!("    asset_id = {}\n", escape_str(aid)));
                }
                out.push_str(&format!("    enabled = {}\n", sc.enabled));
                for (k, v) in &sc.vars {
                    out.push_str(&format!("    var {} = {}\n", escape_str(k), fmt_f32(*v)));
                }
                out.push_str("  }\n");
            }
            if let Some(sa) = &ent.smart_anim {
                let responsiveness = if sa.responsiveness.is_finite() {
                    sa.responsiveness.clamp(0.04, 0.40)
                } else {
                    0.12
                };
                let max_pelvis_drop = if sa.max_pelvis_drop.is_finite() {
                    sa.max_pelvis_drop
                } else {
                    0.38
                };
                out.push_str("  smart_anim {\n");
                out.push_str(&format!("    enabled = {}\n", sa.enabled));
                out.push_str(&format!("    preset = {}\n", escape_str(&sa.preset)));
                out.push_str(&format!("    archetype = {}\n", escape_str(&sa.archetype)));
                out.push_str(&format!("    motion_matching = {}\n", sa.motion_matching));
                out.push_str(&format!("    stride_warping = {}\n", sa.stride_warping));
                out.push_str(&format!(
                    "    orientation_warping = {}\n",
                    sa.orientation_warping
                ));
                out.push_str(&format!("    foot_ik = {}\n", sa.foot_ik));
                out.push_str(&format!("    foot_locking = {}\n", sa.foot_locking));
                out.push_str(&format!(
                    "    pelvis_adjustment = {}\n",
                    sa.pelvis_adjustment
                ));
                out.push_str(&format!(
                    "    environmental_awareness = {}\n",
                    sa.environmental_awareness
                ));
                out.push_str(&format!("    living_autonomy = {}\n", sa.living_autonomy));
                out.push_str(&format!(
                    "    physics_reactions = {}\n",
                    sa.physics_reactions
                ));
                out.push_str(&format!(
                    "    responsiveness = {}\n",
                    fmt_f32(responsiveness)
                ));
                out.push_str(&format!(
                    "    max_pelvis_drop = {}\n",
                    fmt_f32(max_pelvis_drop)
                ));
                if let Some(gt) = sa.gaze_target {
                    let gt = [
                        if gt[0].is_finite() { gt[0] } else { 0.0 },
                        if gt[1].is_finite() { gt[1] } else { 0.0 },
                        if gt[2].is_finite() { gt[2] } else { 0.0 },
                    ];
                    out.push_str(&format!("    gaze_target = {}\n", fmt_vec3(gt)));
                }
                if let Some(item) = &sa.held_item {
                    out.push_str(&format!("    held_item = {}\n", escape_str(item)));
                }
                if let Some(m) = &sa.anim_model {
                    out.push_str(&format!("    anim_model = {}
", escape_str(m)));
                }
                if let Some(g) = &sa.anim_graph {
                    out.push_str(&format!("    anim_graph = {}
", escape_str(g)));
                }
                if sa.root_motion {
                    out.push_str("    root_motion = true
");
                }
                out.push_str("  }
");
            }
            if let Some(j) = &ent.jiggle {
                out.push_str("  jiggle {\n");
                out.push_str(&format!("    enabled = {}\n", j.enabled));
                out.push_str(&format!(
                    "    time_scale = {}\n",
                    fmt_f32(if j.time_scale.is_finite() { j.time_scale } else { 1.0 })
                ));
                out.push_str(&format!(
                    "    wind_scale = {}\n",
                    fmt_f32(if j.wind_scale.is_finite() { j.wind_scale } else { 1.0 })
                ));
                if let Some(a) = &j.asset {
                    out.push_str(&format!("    asset = {}\n", escape_str(a)));
                }
                if let Some(d) = &j.document {
                    out.push_str(&format!("    document = {}\n", escape_str(d)));
                }
                out.push_str("  }\n");
            }
            if let Some(n) = &ent.network {
                out.push_str("  network {\n");
                out.push_str(&format!("    replicated = {}\n", n.replicated));
                out.push_str(&format!("    owner_peer = {}\n", n.owner_peer));
                out.push_str(&format!("    sync_transform = {}\n", n.sync_transform));
                out.push_str(&format!("    sync_rate_hz = {}\n", n.sync_rate_hz));
                out.push_str(&format!("    interpolation_ms = {}\n", fmt_f32(n.interpolation_ms)));
                out.push_str("  }\n");
            }
            out.push_str("}\n");
        }

        if !self.narrative.is_empty() {
            if let Ok(json_str) = self.narrative.to_canonical_compact_json() {
                out.push_str("# aether_narrative_v1 ");
                out.push_str(&json_str);
                out.push('\n');
            }
        }

        let has_runtime_payload = !self.scripts.is_empty()
            || !self.logic_graph.is_empty()
            || !self.game_vars.is_empty()
            || !self.point_lights.is_empty()
            || !self.greybox_brushes.is_empty()
            || self.nav_bake_config.is_some()
            || (self.player_speed - DEFAULT_SCENE_PLAYER_SPEED).abs() > 1e-5
            || self.ground_plane_y != Some(0.0)
            || self.camera_override.is_some()
            || self.sim_state.is_some();
        if has_runtime_payload {
            let payload = SceneRuntimePayloadV1 {
                scripts: self.scripts.clone(),
                logic_graph: self.logic_graph.clone(),
                game_vars: self.game_vars.clone(),
                point_lights: self.point_lights.clone(),
                greybox_brushes: self.greybox_brushes.clone(),
                nav_bake_config: self.nav_bake_config.clone(),
                player_speed: self.player_speed,
                ground_plane_y: self.ground_plane_y,
                camera_override: self.camera_override.clone(),
                sim_state: self.sim_state.clone(),
            };
            if let Ok(json_str) = serde_json::to_string(&payload) {
                out.push_str("# aether_runtime_v1 ");
                out.push_str(&json_str);
                out.push('\n');
            }
        }

        out
    }

    /// Parse a `.aether` text scene document back into a [`UnifiedScene`].
    pub fn from_aether_text(input: &str) -> Result<Self, AetherTextError> {
        crate::profile_scope!("UnifiedScene::from_aether_text", "scene");
        let mut parser = AetherParser::new(input);
        parser.parse_scene()
    }

    /// Deterministic FNV-1a digest over `UnifiedScene` (entities, transforms, materials, and
    /// optional `asset_id`s when present — omitting `None` so legacy hashes remain identical).
    pub fn deterministic_world_hash(&self) -> String {
        crate::profile_scope!("UnifiedScene::deterministic_world_hash", "scene");
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&mut h, self.name.as_bytes());
        for ent in self.entities.values() {
            mix(&mut h, &ent.id.0.to_le_bytes());
            mix(&mut h, ent.name.as_bytes());
            mix(&mut h, &[u8::from(ent.visible)]);
            for f in ent
                .transform
                .translation
                .iter()
                .chain(ent.transform.rotation.iter())
                .chain(ent.transform.scale.iter())
            {
                let quantized = (f * 1000.0).round() as i32;
                mix(&mut h, &quantized.to_le_bytes());
            }
            if let Some(mid) = ent.material {
                mix(&mut h, &mid.0.to_le_bytes());
                if let Some(mat) = self.materials.get(&mid) {
                    mix(&mut h, mat.preset.as_bytes());
                    for (slot, aid) in &mat.texture_asset_ids {
                        mix(&mut h, b"tex_id:");
                        mix(&mut h, slot.as_bytes());
                        mix(&mut h, aid.as_bytes());
                    }
                }
            }
            if let Some(aid) = ent.mesh.as_ref().and_then(|m| m.asset_id.as_deref()) {
                mix(&mut h, b"mesh_id:");
                mix(&mut h, aid.as_bytes());
            }
            if let Some(aid) = ent.skeleton_pose.as_ref().and_then(|s| s.asset_id.as_deref()) {
                mix(&mut h, b"skel_id:");
                mix(&mut h, aid.as_bytes());
            }
            if let Some(aid) = ent.decal.as_ref().and_then(|d| d.asset_id.as_deref()) {
                mix(&mut h, b"decal_id:");
                mix(&mut h, aid.as_bytes());
            }
            if let Some(aid) = ent.script.as_ref().and_then(|s| s.asset_id.as_deref()) {
                mix(&mut h, b"script_id:");
                mix(&mut h, aid.as_bytes());
            }
            if !ent.tags.is_empty() {
                mix(&mut h, b"tags:");
                for t in &ent.tags {
                    mix(&mut h, t.as_bytes());
                    mix(&mut h, b",");
                }
            }
            if let Some(hp) = ent.health {
                mix(&mut h, b"hp:");
                mix(&mut h, &((hp * 1000.0).round() as i32).to_le_bytes());
            }
            if let Some(mhp) = ent.max_health {
                mix(&mut h, b"mhp:");
                mix(&mut h, &((mhp * 1000.0).round() as i32).to_le_bytes());
            }
            if let Some(p) = &ent.physics {
                mix(&mut h, b"phys:");
                mix(&mut h, p.body_type.as_bytes());
                mix(&mut h, p.collider_shape.as_bytes());
                mix(&mut h, &[u8::from(p.is_trigger)]);
                for f in p.half_extents.iter().chain([&p.radius, &p.mass]) {
                    mix(&mut h, &((f * 1000.0).round() as i32).to_le_bytes());
                }
            }
            if let Some(sa) = &ent.smart_anim {
                mix(&mut h, b"smart_anim:");
                mix(&mut h, &[u8::from(sa.enabled)]);
                mix(&mut h, sa.preset.as_bytes());
                mix(&mut h, b":");
                mix(&mut h, sa.archetype.as_bytes());
                mix(
                    &mut h,
                    &[
                        u8::from(sa.motion_matching),
                        u8::from(sa.stride_warping),
                        u8::from(sa.orientation_warping),
                        u8::from(sa.foot_ik),
                        u8::from(sa.foot_locking),
                        u8::from(sa.pelvis_adjustment),
                        u8::from(sa.environmental_awareness),
                        u8::from(sa.living_autonomy),
                        u8::from(sa.physics_reactions),
                    ],
                );
                let resp = if sa.responsiveness.is_finite() {
                    sa.responsiveness.clamp(0.04, 0.40)
                } else {
                    0.12
                };
                let drop = if sa.max_pelvis_drop.is_finite() {
                    sa.max_pelvis_drop
                } else {
                    0.38
                };
                mix(&mut h, &((resp * 1000.0).round() as i32).to_le_bytes());
                mix(&mut h, &((drop * 1000.0).round() as i32).to_le_bytes());
                if let Some(gt) = sa.gaze_target {
                    mix(&mut h, b"gaze:");
                    for f in gt {
                        let v = if f.is_finite() { f } else { 0.0 };
                        mix(&mut h, &((v * 1000.0).round() as i32).to_le_bytes());
                    }
                }
                if let Some(item) = &sa.held_item {
                    mix(&mut h, b"held_item:");
                    mix(&mut h, item.as_bytes());
                }
                if let Some(m) = &sa.anim_model {
                    mix(&mut h, b"anim_model:");
                    mix(&mut h, m.as_bytes());
                }
                if let Some(g) = &sa.anim_graph {
                    mix(&mut h, b"anim_graph:");
                    mix(&mut h, g.as_bytes());
                }
                if sa.root_motion {
                    mix(&mut h, b"anim_root_motion");
                }
            }
            if let Some(j) = &ent.jiggle {
                mix(&mut h, b"jiggle:");
                mix(&mut h, &[u8::from(j.enabled)]);
                mix(&mut h, &j.time_scale.to_bits().to_le_bytes());
                mix(&mut h, &j.wind_scale.to_bits().to_le_bytes());
                if let Some(a) = &j.asset {
                    mix(&mut h, b"asset:");
                    mix(&mut h, a.as_bytes());
                }
                if let Some(d) = &j.document {
                    mix(&mut h, b"doc:");
                    mix(&mut h, d.as_bytes());
                }
            }
        }
        if !self.narrative.is_empty() {
            mix(&mut h, b"narrative:");
            mix(&mut h, &self.narrative.deterministic_hash().to_le_bytes());
        }
        if !self.scripts.is_empty() {
            mix(&mut h, b"scripts:");
            for sc in &self.scripts {
                mix(&mut h, sc.id.as_bytes());
                mix(&mut h, sc.source.as_bytes());
                mix(&mut h, &[u8::from(sc.enabled), u8::from(sc.begin_play_ran)]);
                for (k, v) in &sc.vars {
                    mix(&mut h, k.as_bytes());
                    mix(&mut h, &((v * 1000.0).round() as i32).to_le_bytes());
                }
            }
        }
        if !self.logic_graph.is_empty() {
            if let Ok(lg_json) = serde_json::to_string(&self.logic_graph) {
                mix(&mut h, b"logic_graph:");
                mix(&mut h, lg_json.as_bytes());
            }
        }
        if !self.game_vars.is_empty() {
            mix(&mut h, b"game_vars:");
            for (k, v) in &self.game_vars {
                mix(&mut h, k.as_bytes());
                match v {
                    GameVarValue::Bool(b) => mix(&mut h, &[1, u8::from(*b)]),
                    GameVarValue::Number(n) => {
                        mix(&mut h, &[2]);
                        mix(&mut h, &((n * 1000.0).round() as i32).to_le_bytes());
                    }
                    GameVarValue::Str(s) => {
                        mix(&mut h, &[3]);
                        mix(&mut h, s.as_bytes());
                    }
                }
            }
        }
        if !self.point_lights.is_empty() {
            mix(&mut h, b"point_lights:");
            for pl in &self.point_lights {
                for f in pl
                    .position
                    .iter()
                    .chain(pl.color.iter())
                    .chain([&pl.intensity, &pl.radius])
                {
                    mix(&mut h, &((f * 1000.0).round() as i32).to_le_bytes());
                }
                mix(&mut h, &[u8::from(pl.cast_shadows)]);
                if let Some(dir) = pl.direction {
                    mix(&mut h, &[1]);
                    for f in dir {
                        mix(&mut h, &((f * 1000.0).round() as i32).to_le_bytes());
                    }
                } else {
                    mix(&mut h, &[0]);
                }
                if let Some(cone) = pl.outer_cone_deg {
                    mix(&mut h, &[1]);
                    mix(&mut h, &((cone * 1000.0).round() as i32).to_le_bytes());
                } else {
                    mix(&mut h, &[0]);
                }
            }
        }
        if !self.greybox_brushes.is_empty() {
            if let Ok(gb_json) = serde_json::to_string(&self.greybox_brushes) {
                mix(&mut h, b"greybox:");
                mix(&mut h, gb_json.as_bytes());
            }
        }
        if let Some(nav) = &self.nav_bake_config {
            if let Ok(nav_json) = serde_json::to_string(nav) {
                mix(&mut h, b"nav_bake:");
                mix(&mut h, nav_json.as_bytes());
            }
        }
        if (self.player_speed - DEFAULT_SCENE_PLAYER_SPEED).abs() > 1e-5 {
            mix(&mut h, b"player_speed:");
            mix(&mut h, &((self.player_speed * 1000.0).round() as i32).to_le_bytes());
        }
        if self.ground_plane_y != Some(0.0) {
            mix(&mut h, b"ground_plane_y:");
            match self.ground_plane_y {
                Some(y) => {
                    mix(&mut h, &[1]);
                    mix(&mut h, &((y * 1000.0).round() as i32).to_le_bytes());
                }
                None => mix(&mut h, &[0]),
            }
        }
        if let Some(cam) = &self.camera_override {
            mix(&mut h, b"camera_override:");
            for v in cam
                .eye
                .iter()
                .chain(cam.target.iter())
                .chain(cam.up.iter())
                .chain(std::iter::once(&cam.fovy_deg))
            {
                mix(&mut h, &((v * 1000.0).round() as i32).to_le_bytes());
            }
        }
        if let Some(ss) = &self.sim_state {
            mix(&mut h, b"sim_state:");
            mix(&mut h, &ss.tick.to_le_bytes());
            mix(&mut h, &((ss.elapsed * 1000.0).round() as i32).to_le_bytes());
            mix(&mut h, &((ss.accumulator * 10000.0).round() as i32).to_le_bytes());
            mix(&mut h, &ss.seed.to_le_bytes());
            mix(&mut h, &ss.rng_state.to_le_bytes());
            mix(&mut h, ss.outcome.as_bytes());
            mix(&mut h, &[u8::from(ss.logic_begin_play_ran)]);
            for pk in &ss.collected_pickups {
                mix(&mut h, &pk.to_le_bytes());
            }
            for (eid, vel) in &ss.velocities {
                mix(&mut h, &eid.to_le_bytes());
                for v in vel {
                    mix(&mut h, &((v * 1000.0).round() as i32).to_le_bytes());
                }
            }
        }
        format!("{h:016x}")
    }

    /// Rebind entity/material/prefab asset paths from an `AssetRegistry` using persisted `asset_id`s.
    /// Returns the number of asset path references updated.
    pub fn rebind_asset_paths_from_registry(&mut self, registry: &AssetRegistry) -> usize {
        let mut updated = 0usize;
        let resolve_str = |aid_str: &str| -> Option<String> {
            let aid = AssetId::from_str(aid_str).ok()?;
            let path = registry.get_path(aid)?;
            if path.exists() {
                Some(path.to_string_lossy().into_owned())
            } else {
                None
            }
        };

        for mat in self.materials.values_mut() {
            for (slot, aid_str) in &mat.texture_asset_ids {
                if let Some(new_path) = resolve_str(aid_str) {
                    if mat.textures.get(slot) != Some(&new_path) {
                        mat.textures.insert(slot.clone(), new_path);
                        updated += 1;
                    }
                }
            }
        }

        for prefab in self.prefabs.values_mut() {
            for spec in &mut prefab.entities {
                if let Some(mesh) = &mut spec.mesh {
                    if let Some(aid_str) = mesh.asset_id.as_deref() {
                        if let Some(new_path) = resolve_str(aid_str) {
                            if mesh.asset_path != new_path {
                                mesh.asset_path = new_path;
                                updated += 1;
                            }
                        }
                    }
                }
            }
        }

        let mut dirty_ids = Vec::new();
        for (&eid, ent) in &mut self.entities {
            let mut ent_changed = false;
            if let Some(mesh) = &mut ent.mesh {
                if let Some(aid_str) = mesh.asset_id.as_deref() {
                    if let Some(new_path) = resolve_str(aid_str) {
                        if mesh.asset_path != new_path {
                            mesh.asset_path = new_path;
                            updated += 1;
                            ent_changed = true;
                        }
                    }
                }
            }
            if let Some(sk) = &mut ent.skeleton_pose {
                if let Some(aid_str) = sk.asset_id.as_deref() {
                    if let Some(new_path) = resolve_str(aid_str) {
                        if sk.skeleton_asset != new_path {
                            sk.skeleton_asset = new_path;
                            updated += 1;
                            ent_changed = true;
                        }
                    }
                }
            }
            if let Some(decal) = &mut ent.decal {
                if let Some(aid_str) = decal.asset_id.as_deref() {
                    if let Some(new_path) = resolve_str(aid_str) {
                        if decal.texture_path.as_deref() != Some(new_path.as_str()) {
                            decal.texture_path = Some(new_path);
                            updated += 1;
                            ent_changed = true;
                        }
                    }
                }
            }
            if let Some(script) = &mut ent.script {
                if let Some(aid_str) = script.asset_id.as_deref() {
                    if let Some(new_path) = resolve_str(aid_str) {
                        if script.source_path.as_deref() != Some(new_path.as_str()) {
                            script.source_path = Some(new_path);
                            updated += 1;
                            ent_changed = true;
                        }
                    }
                }
            }
            if ent_changed {
                dirty_ids.push(eid);
            }
        }
        for eid in dirty_ids {
            self.dirty_entities.insert(eid);
        }
        if updated > 0 {
            self.revision += 1;
        }
        updated
    }
}

fn write_mesh_block(out: &mut String, indent: &str, m: &MeshRef) {
    out.push_str(&format!("{indent}mesh {{\n"));
    out.push_str(&format!("{indent}  asset_path = {}\n", escape_str(&m.asset_path)));
    if let Some(aid) = &m.asset_id {
        out.push_str(&format!("{indent}  asset_id = {}\n", escape_str(aid)));
    }
    out.push_str(&format!("{indent}  submesh_index = {}\n", m.submesh_index));
    out.push_str(&format!("{indent}  lod_bias = {}\n", fmt_f32(m.lod_bias)));
    out.push_str(&format!("{indent}  cast_shadows = {}\n", m.cast_shadows));
    out.push_str(&format!("{indent}  receive_shadows = {}\n", m.receive_shadows));
    out.push_str(&format!("{indent}  bounds_min = {}\n", fmt_vec3(m.bounds_min)));
    out.push_str(&format!("{indent}  bounds_max = {}\n", fmt_vec3(m.bounds_max)));
    out.push_str(&format!("{indent}}}\n"));
}

fn write_light_block(out: &mut String, indent: &str, l: &LightDef) {
    out.push_str(&format!("{indent}light {{\n"));
    out.push_str(&format!("{indent}  kind = {}\n", l.kind.as_str()));
    out.push_str(&format!("{indent}  color = {}\n", fmt_vec3(l.color)));
    out.push_str(&format!("{indent}  intensity = {}\n", fmt_f32(l.intensity)));
    out.push_str(&format!("{indent}  radius = {}\n", fmt_f32(l.radius)));
    out.push_str(&format!("{indent}  inner_cone_deg = {}\n", fmt_f32(l.inner_cone_deg)));
    out.push_str(&format!("{indent}  outer_cone_deg = {}\n", fmt_f32(l.outer_cone_deg)));
    out.push_str(&format!("{indent}  cast_shadows = {}\n", l.cast_shadows));
    out.push_str(&format!("{indent}  temperature_kelvin = {}\n", fmt_f32(l.temperature_kelvin)));
    out.push_str(&format!("{indent}  area_extent = {}\n", fmt_vec2(l.area_extent)));
    out.push_str(&format!("{indent}}}\n"));
}

fn write_physics_block(out: &mut String, indent: &str, p: &PhysicsComponentRef) {
    out.push_str(&format!("{indent}physics {{\n"));
    out.push_str(&format!("{indent}  body_type = {}\n", escape_str(&p.body_type)));
    out.push_str(&format!("{indent}  collider_shape = {}\n", escape_str(&p.collider_shape)));
    out.push_str(&format!("{indent}  half_extents = {}\n", fmt_vec3(p.half_extents)));
    out.push_str(&format!("{indent}  radius = {}\n", fmt_f32(p.radius)));
    out.push_str(&format!("{indent}  mass = {}\n", fmt_f32(p.mass)));
    out.push_str(&format!("{indent}  restitution = {}\n", fmt_f32(p.restitution)));
    out.push_str(&format!("{indent}  friction = {}\n", fmt_f32(p.friction)));
    out.push_str(&format!("{indent}  is_trigger = {}\n", p.is_trigger));
    out.push_str(&format!("{indent}}}\n"));
}

fn fmt_f32(v: f32) -> String {
    let v = if v == 0.0 { 0.0 } else { v };
    format!("{v}")
}

fn fmt_vec2(v: [f32; 2]) -> String {
    format!("[{}, {}]", fmt_f32(v[0]), fmt_f32(v[1]))
}

fn fmt_vec3(v: [f32; 3]) -> String {
    format!("[{}, {}, {}]", fmt_f32(v[0]), fmt_f32(v[1]), fmt_f32(v[2]))
}

fn fmt_vec4(v: [f32; 4]) -> String {
    format!(
        "[{}, {}, {}, {}]",
        fmt_f32(v[0]),
        fmt_f32(v[1]),
        fmt_f32(v[2]),
        fmt_f32(v[3])
    )
}

fn fmt_f32_slice(vals: &[f32]) -> String {
    let parts: Vec<String> = vals.iter().map(|&v| fmt_f32(v)).collect();
    format!("[{}]", parts.join(", "))
}

fn fmt_mat4(m: &[[f32; 4]; 4]) -> String {
    let mut flat = Vec::with_capacity(16);
    for col in m {
        for &v in col {
            flat.push(v);
        }
    }
    fmt_f32_slice(&flat)
}

fn escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct AetherParser<'a> {
    lines: Vec<(usize, &'a str)>,
    narrative_v1_lines: Vec<(usize, &'a str)>,
    runtime_v1_lines: Vec<(usize, &'a str)>,
    idx: usize,
}

impl<'a> AetherParser<'a> {
    fn new(input: &'a str) -> Self {
        let mut lines = Vec::new();
        let mut narrative_v1_lines = Vec::new();
        let mut runtime_v1_lines = Vec::new();
        for (i, raw) in input.lines().enumerate() {
            let lno = i + 1;
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("# aether_narrative_v1 ") {
                narrative_v1_lines.push((lno, rest.trim()));
                continue;
            }
            if let Some(rest) = trimmed.strip_prefix("# aether_runtime_v1 ") {
                runtime_v1_lines.push((lno, rest.trim()));
                continue;
            }
            if trimmed.starts_with('#') || trimmed.starts_with("//") {
                continue;
            }
            lines.push((lno, trimmed));
        }
        Self {
            lines,
            narrative_v1_lines,
            runtime_v1_lines,
            idx: 0,
        }
    }

    fn err(&self, line: usize, message: impl Into<String>) -> AetherTextError {
        AetherTextError {
            line,
            message: message.into(),
        }
    }

    fn next_line(&mut self) -> Option<(usize, &'a str)> {
        if self.idx < self.lines.len() {
            let item = self.lines[self.idx];
            self.idx += 1;
            Some(item)
        } else {
            None
        }
    }

    fn parse_scene(&mut self) -> Result<UnifiedScene, AetherTextError> {
        let (line_no, header) = self
            .next_line()
            .ok_or_else(|| self.err(1, "empty .aether document"))?;
        if header.starts_with("scene ") && header.ends_with('{') {
            return self.parse_legacy_scene(line_no, header);
        }
        if !header.starts_with("aether_scene ") {
            return Err(self.err(line_no, "expected 'aether_scene v1 ...' header"));
        }
        let rest = header.strip_prefix("aether_scene ").unwrap().trim();
        let (ver, after_ver) = split_token(rest, line_no)?;
        if ver != "v1" {
            return Err(self.err(line_no, format!("unsupported .aether version '{ver}'")));
        }
        let (name, after_name) = parse_quoted_prefix(after_ver, line_no)?;
        let mut scene = UnifiedScene::new(name);

        for kv in after_name.split_whitespace() {
            let Some((k, v)) = kv.split_once('=') else {
                return Err(self.err(line_no, format!("malformed header key-value '{kv}'")));
            };
            match k {
                "next_entity_id" => {
                    scene.next_entity_id = parse_u64(v, line_no)?;
                }
                "next_material_id" => {
                    scene.next_material_id = parse_u64(v, line_no)?;
                }
                "active_camera" => {
                    scene.active_camera = if v == "none" {
                        None
                    } else {
                        Some(EntityId(parse_u64(v, line_no)?))
                    };
                }
                other => {
                    return Err(self.err(line_no, format!("unknown header attribute '{other}'")));
                }
            }
        }

        while let Some((lno, line)) = self.next_line() {
            if line == "weather {" {
                scene.weather = self.parse_weather()?;
            } else if line == "narrative {" {
                scene.narrative = self.parse_narrative_block()?;
            } else if line.starts_with("material ") && line.ends_with('{') {
                let mat = self.parse_material(lno, line)?;
                if mat.id.0 >= scene.next_material_id {
                    scene.next_material_id = mat.id.0 + 1;
                }
                scene.materials.insert(mat.id, mat);
            } else if line.starts_with("prefab ") && line.ends_with('{') {
                let prefab = self.parse_prefab(lno, line)?;
                scene.prefabs.insert(prefab.name.clone(), prefab);
            } else if line.starts_with("entity ") && line.ends_with('{') {
                let ent = self.parse_entity(lno, line)?;
                if ent.id.0 >= scene.next_entity_id {
                    scene.next_entity_id = ent.id.0 + 1;
                }
                scene.entities.insert(ent.id, ent);
            } else {
                return Err(self.err(lno, format!("unexpected top-level line '{line}'")));
            }
        }

        for &(nlno, njson) in &self.narrative_v1_lines {
            scene.narrative = NarrativeState::from_json_str(njson)
                .map_err(|e| self.err(nlno, format!("invalid aether_narrative_v1 payload: {e}")))?;
        }
        for &(rlno, rjson) in &self.runtime_v1_lines {
            let payload: SceneRuntimePayloadV1 = serde_json::from_str(rjson)
                .map_err(|e| self.err(rlno, format!("invalid aether_runtime_v1 payload: {e}")))?;
            scene.scripts = payload.scripts;
            scene.logic_graph = payload.logic_graph;
            scene.game_vars = payload.game_vars;
            scene.point_lights = payload.point_lights;
            scene.greybox_brushes = payload.greybox_brushes;
            scene.nav_bake_config = payload.nav_bake_config;
            scene.player_speed = payload.player_speed;
            scene.ground_plane_y = payload.ground_plane_y;
            scene.camera_override = payload.camera_override;
            scene.sim_state = payload.sim_state;
        }

        // Rebuild consistent parent->children vectors if needed and propagate world matrices.
        let parent_links: Vec<(EntityId, EntityId)> = scene
            .entities
            .values()
            .filter_map(|e| e.parent.map(|p| (e.id, p)))
            .collect();
        for ent in scene.entities.values_mut() {
            ent.children.clear();
        }
        for (cid, pid) in parent_links {
            if let Some(parent) = scene.entities.get_mut(&pid) {
                if !parent.children.contains(&cid) {
                    parent.children.push(cid);
                }
            }
        }
        scene.propagate_transforms();
        Ok(scene)
    }

    fn parse_legacy_scene(
        &mut self,
        header_line: usize,
        header: &str,
    ) -> Result<UnifiedScene, AetherTextError> {
        let rest = header
            .strip_prefix("scene ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (name, trailing) = parse_quoted_prefix(rest, header_line)?;
        if !trailing.is_empty() {
            return Err(self.err(header_line, "unexpected trailing tokens on scene header"));
        }
        let mut scene = UnifiedScene::new(name);

        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                for &(nlno, njson) in &self.narrative_v1_lines {
                    scene.narrative = NarrativeState::from_json_str(njson).map_err(|e| {
                        self.err(nlno, format!("invalid aether_narrative_v1 payload: {e}"))
                    })?;
                }
                let parent_links: Vec<(EntityId, EntityId)> = scene
                    .entities
                    .values()
                    .filter_map(|e| e.parent.map(|p| (e.id, p)))
                    .collect();
                for ent in scene.entities.values_mut() {
                    ent.children.clear();
                }
                for (cid, pid) in parent_links {
                    if let Some(parent) = scene.entities.get_mut(&pid) {
                        if !parent.children.contains(&cid) {
                            parent.children.push(cid);
                        }
                    }
                }
                scene.propagate_transforms();
                return Ok(scene);
            }
            if line == "weather {" {
                scene.weather = self.parse_weather()?;
            } else if line == "narrative {" {
                scene.narrative = self.parse_narrative_block()?;
            } else if line.starts_with("material ") && line.ends_with('{') {
                let mat = self.parse_material(lno, line)?;
                if mat.id.0 >= scene.next_material_id {
                    scene.next_material_id = mat.id.0 + 1;
                }
                scene.materials.insert(mat.id, mat);
            } else if line.starts_with("prefab ") && line.ends_with('{') {
                let prefab = self.parse_prefab(lno, line)?;
                scene.prefabs.insert(prefab.name.clone(), prefab);
            } else if line.starts_with("entity ") && line.ends_with('{') {
                let ent = self.parse_legacy_entity(lno, line, &mut scene)?;
                if ent.id.0 >= scene.next_entity_id {
                    scene.next_entity_id = ent.id.0 + 1;
                }
                scene.entities.insert(ent.id, ent);
            } else if line.starts_with("light ") && line.ends_with('{') {
                let ent = self.parse_legacy_light(lno, line, &mut scene)?;
                if ent.id.0 >= scene.next_entity_id {
                    scene.next_entity_id = ent.id.0 + 1;
                }
                scene.entities.insert(ent.id, ent);
            } else if line == "camera {" {
                let cam = self.parse_camera()?;
                let id = EntityId(scene.next_entity_id);
                scene.next_entity_id += 1;
                let mut ent = UnifiedEntity::new(id, "MainCamera");
                ent.camera = Some(cam);
                scene.active_camera = Some(id);
                scene.entities.insert(id, ent);
            } else {
                return Err(self.err(lno, format!("unexpected statement inside scene block: '{line}'")));
            }
        }
        Err(self.err(self.last_line_no(), "unclosed scene block"))
    }

    fn parse_legacy_entity(
        &mut self,
        header_line: usize,
        header: &str,
        scene: &mut UnifiedScene,
    ) -> Result<UnifiedEntity, AetherTextError> {
        let rest = header
            .strip_prefix("entity ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (id, name) = if rest.starts_with('"') {
            let (name, trailing) = parse_quoted_prefix(rest, header_line)?;
            if !trailing.is_empty() {
                return Err(self.err(header_line, "unexpected tokens on entity header"));
            }
            let id = EntityId(scene.next_entity_id);
            scene.next_entity_id += 1;
            (id, name)
        } else {
            let (id_str, after_id) = split_token(rest, header_line)?;
            let id = EntityId(parse_u64(id_str, header_line)?);
            let (name, trailing) = parse_quoted_prefix(after_id, header_line)?;
            if !trailing.is_empty() {
                return Err(self.err(header_line, "unexpected tokens on entity header"));
            }
            (id, name)
        };
        let mut ent = UnifiedEntity::new(id, name);

        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(ent);
            }
            match line {
                "mesh {" => ent.mesh = Some(self.parse_mesh()?),
                "light {" => ent.light = Some(self.parse_light()?),
                "camera {" => ent.camera = Some(self.parse_camera()?),
                "skeleton_pose {" => ent.skeleton_pose = Some(self.parse_skeleton_pose()?),
                "decal {" => ent.decal = Some(self.parse_decal()?),
                "water {" => ent.water_volume = Some(self.parse_water()?),
                "prefab_instance {" => ent.prefab_instance = Some(self.parse_prefab_instance()?),
                "physics {" => ent.physics = Some(self.parse_physics()?),
                "nav {" => ent.nav = Some(self.parse_nav()?),
                "audio {" => ent.audio = Some(self.parse_audio()?),
                "script {" => ent.script = Some(self.parse_script_comp()?),
                "smart_anim {" => ent.smart_anim = Some(self.parse_smart_anim()?),
                "jiggle {" => ent.jiggle = Some(self.parse_jiggle()?),
                "network {" => ent.network = Some(self.parse_network()?),
                _ => {
                    let (k, v) = split_kv(line, lno)?;
                    match k {
                        "kind" => {
                            let kind_name = if v.starts_with('"') {
                                parse_quoted_exact(v, lno)?
                            } else {
                                v.to_string()
                            };
                            let m = ent.mesh.get_or_insert_with(MeshRef::default);
                            m.asset_path = format!("primitive:{kind_name}");
                        }
                        "transform" => {
                            ent.transform = parse_legacy_trs(v, lno)?;
                        }
                        "parent" => {
                            ent.parent = if v == "none" {
                                None
                            } else {
                                Some(EntityId(parse_u64(v, lno)?))
                            };
                        }
                        "visible" => ent.visible = parse_bool(v, lno)?,
                        "t" => ent.transform.translation = parse_vec3(v, lno)?,
                        "r" => ent.transform.rotation = parse_vec4(v, lno)?,
                        "s" => ent.transform.scale = parse_vec3(v, lno)?,
                        "tags" => ent.tags = parse_string_list(v, lno)?.into_iter().collect(),
                        "material" => {
                            if v.starts_with('"') {
                                let mat_name = parse_quoted_exact(v, lno)?;
                                let existing = scene
                                    .materials
                                    .values()
                                    .find(|m| m.name == mat_name)
                                    .map(|m| m.id);
                                let mid = if let Some(id) = existing {
                                    id
                                } else {
                                    let id = MaterialId(scene.next_material_id);
                                    scene.next_material_id += 1;
                                    scene.materials.insert(
                                        id,
                                        MaterialGraphDef {
                                            id,
                                            name: mat_name.clone(),
                                            preset: mat_name,
                                            ..Default::default()
                                        },
                                    );
                                    id
                                };
                                ent.material = Some(mid);
                            } else {
                                ent.material = Some(MaterialId(parse_u64(v, lno)?));
                            }
                        }
                        other => return Err(self.err(lno, format!("unknown entity key '{other}'"))),
                    }
                }
            }
        }
        Err(self.err(self.last_line_no(), "unclosed entity block"))
    }

    fn parse_legacy_light(
        &mut self,
        header_line: usize,
        header: &str,
        scene: &mut UnifiedScene,
    ) -> Result<UnifiedEntity, AetherTextError> {
        let rest = header
            .strip_prefix("light ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (name, trailing) = parse_quoted_prefix(rest, header_line)?;
        if !trailing.is_empty() {
            return Err(self.err(header_line, "unexpected tokens on light header"));
        }
        let id = EntityId(scene.next_entity_id);
        scene.next_entity_id += 1;
        let mut ent = UnifiedEntity::new(id, name);
        let mut light = LightDef::default();

        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                ent.light = Some(light);
                return Ok(ent);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "type" | "kind" => {
                    let s = if v.starts_with('"') {
                        parse_quoted_exact(v, lno)?
                    } else {
                        v.to_string()
                    };
                    light.kind = match s.to_ascii_lowercase().as_str() {
                        "directional" => LightKind::Directional,
                        "point" => LightKind::Point,
                        "spot" => LightKind::Spot,
                        "area" => LightKind::Area,
                        _ => return Err(self.err(lno, format!("unknown light kind '{s}'"))),
                    };
                }
                "direction" => {
                    let dir = Vec3::from_array(parse_vec3(v, lno)?);
                    if let Some(d) = dir.try_normalize() {
                        ent.transform.rotation = Quat::from_rotation_arc(Vec3::NEG_Z, d).to_array();
                    }
                }
                "color" => light.color = parse_vec3(v, lno)?,
                "intensity" => light.intensity = parse_f32(v, lno)?,
                "radius" => light.radius = parse_f32(v, lno)?,
                "inner_cone_deg" => light.inner_cone_deg = parse_f32(v, lno)?,
                "outer_cone_deg" => light.outer_cone_deg = parse_f32(v, lno)?,
                "cast_shadows" => light.cast_shadows = parse_bool(v, lno)?,
                "temperature_kelvin" => light.temperature_kelvin = parse_f32(v, lno)?,
                "area_extent" => light.area_extent = parse_vec2(v, lno)?,
                other => return Err(self.err(lno, format!("unknown light key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed light block"))
    }

    fn parse_narrative_block(&mut self) -> Result<NarrativeState, AetherTextError> {
        let mut parsed: Option<NarrativeState> = None;
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(parsed.unwrap_or_default());
            }
            if line.starts_with('{') {
                parsed = Some(
                    NarrativeState::from_json_str(line)
                        .map_err(|e| self.err(lno, format!("invalid narrative JSON: {e}")))?,
                );
                continue;
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "json" => {
                    let json_str = if v.starts_with('"') {
                        parse_quoted_exact(v, lno)?
                    } else {
                        v.to_string()
                    };
                    parsed = Some(
                        NarrativeState::from_json_str(&json_str)
                            .map_err(|e| self.err(lno, format!("invalid narrative json: {e}")))?,
                    );
                }
                other => return Err(self.err(lno, format!("unknown narrative key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed narrative block"))
    }

    fn parse_weather(&mut self) -> Result<WeatherState, AetherTextError> {
        let mut w = WeatherState::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(w);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "preset" => w.preset = parse_quoted_exact(v, lno)?,
                "time_of_day_hour" => w.time_of_day_hour = parse_f32(v, lno)?,
                "latitude_deg" => w.latitude_deg = parse_f32(v, lno)?,
                "day_of_year" => w.day_of_year = parse_u16(v, lno)?,
                "cloud_coverage" => w.cloud_coverage = parse_f32(v, lno)?,
                "cloud_density" => w.cloud_density = parse_f32(v, lno)?,
                "fog_density" => w.fog_density = parse_f32(v, lno)?,
                "fog_height_falloff" => w.fog_height_falloff = parse_f32(v, lno)?,
                "fog_color" => w.fog_color = parse_vec3(v, lno)?,
                "rain_intensity" => w.rain_intensity = parse_f32(v, lno)?,
                "snow_intensity" => w.snow_intensity = parse_f32(v, lno)?,
                "wind_direction_xz" => w.wind_direction_xz = parse_vec2(v, lno)?,
                "wind_speed" => w.wind_speed = parse_f32(v, lno)?,
                "gust_strength" => w.gust_strength = parse_f32(v, lno)?,
                "surface_wetness" => w.surface_wetness = parse_f32(v, lno)?,
                "puddle_level" => w.puddle_level = parse_f32(v, lno)?,
                "snow_coverage" => w.snow_coverage = parse_f32(v, lno)?,
                "temperature_c" => w.temperature_c = parse_f32(v, lno)?,
                "humidity" => w.humidity = parse_f32(v, lno)?,
                other => return Err(self.err(lno, format!("unknown weather key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed weather block"))
    }

    fn parse_material(
        &mut self,
        header_line: usize,
        header: &str,
    ) -> Result<MaterialGraphDef, AetherTextError> {
        let rest = header
            .strip_prefix("material ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (id_str, after_id) = split_token(rest, header_line)?;
        let id = MaterialId(parse_u64(id_str, header_line)?);
        let (name, trailing) = parse_quoted_prefix(after_id, header_line)?;
        if !trailing.is_empty() {
            return Err(self.err(header_line, "unexpected trailing tokens on material header"));
        }
        let mut mat = MaterialGraphDef {
            id,
            name,
            ..Default::default()
        };

        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(mat);
            }
            if line.starts_with("node ") && line.ends_with('{') {
                let nrest = line
                    .strip_prefix("node ")
                    .and_then(|s| s.strip_suffix('{'))
                    .unwrap()
                    .trim();
                let (nid_str, after_nid) = split_token(nrest, lno)?;
                let nid = parse_u32(nid_str, lno)?;
                let (kind, trail) = parse_quoted_prefix(after_nid, lno)?;
                if !trail.is_empty() {
                    return Err(self.err(lno, "unexpected tokens in material node header"));
                }
                let mut params = BTreeMap::new();
                loop {
                    let (plno, pline) = self
                        .next_line()
                        .ok_or_else(|| self.err(lno, "unclosed material node block"))?;
                    if pline == "}" {
                        break;
                    }
                    let (pk, pv) = split_kv(pline, plno)?;
                    if let Some(param_q) = pk.strip_prefix("param ") {
                        let pname = parse_quoted_exact(param_q.trim(), plno)?;
                        params.insert(pname, parse_f32(pv, plno)?);
                    } else {
                        return Err(self.err(plno, format!("unexpected material node line '{pline}'")));
                    }
                }
                mat.graph_nodes.push(MaterialNodeDef {
                    id: nid,
                    kind,
                    params,
                });
                continue;
            }
            if let Some(erest) = line.strip_prefix("edge ") {
                let Some(arrow_idx) = find_outside_quotes(erest, "->") else {
                    return Err(self.err(lno, "expected '->' in material edge"));
                };
                let lhs = &erest[..arrow_idx];
                let rhs = &erest[arrow_idx + 2..];
                let (from_s, from_slot_q) = split_token(lhs.trim(), lno)?;
                let (from_slot, trail_l) = parse_quoted_prefix(from_slot_q, lno)?;
                if !trail_l.is_empty() {
                    return Err(self.err(lno, "malformed material edge source"));
                }
                let (to_s, to_slot_q) = split_token(rhs.trim(), lno)?;
                let (to_slot, trail_r) = parse_quoted_prefix(to_slot_q, lno)?;
                if !trail_r.is_empty() {
                    return Err(self.err(lno, "malformed material edge target"));
                }
                mat.graph_edges.push(MaterialEdgeDef {
                    from_node: parse_u32(from_s, lno)?,
                    from_slot,
                    to_node: parse_u32(to_s, lno)?,
                    to_slot,
                });
                continue;
            }

            let (k, v) = split_kv(line, lno)?;
            if let Some(tex_q) = k.strip_prefix("texture ") {
                let slot = parse_quoted_exact(tex_q.trim(), lno)?;
                let path = parse_quoted_exact(v, lno)?;
                mat.textures.insert(slot, path);
                continue;
            }
            if let Some(tid_q) = k.strip_prefix("texture_asset_id ") {
                let slot = parse_quoted_exact(tid_q.trim(), lno)?;
                let aid = parse_quoted_exact(v, lno)?;
                mat.texture_asset_ids.insert(slot, aid);
                continue;
            }
            match k {
                "preset" => mat.preset = parse_quoted_exact(v, lno)?,
                "shader_model" => {
                    mat.shader_model = MaterialShaderModel::from_str(v)
                        .ok_or_else(|| self.err(lno, format!("unknown shader_model '{v}'")))?;
                }
                "base_color" => mat.base_color = parse_vec4(v, lno)?,
                "metallic" => mat.metallic = parse_f32(v, lno)?,
                "roughness" => mat.roughness = parse_f32(v, lno)?,
                "emissive" => mat.emissive = parse_vec3(v, lno)?,
                "ior" => mat.ior = parse_f32(v, lno)?,
                "sss_color" => mat.sss_color = parse_vec3(v, lno)?,
                "sss_strength" => mat.sss_strength = parse_f32(v, lno)?,
                "sss_wrap" => mat.sss_wrap = parse_f32(v, lno)?,
                "clearcoat" => mat.clearcoat = parse_f32(v, lno)?,
                "clearcoat_roughness" => mat.clearcoat_roughness = parse_f32(v, lno)?,
                "hair_strength" => mat.hair_strength = parse_f32(v, lno)?,
                "hair_primary_shift" => mat.hair_primary_shift = parse_f32(v, lno)?,
                "hair_secondary_shift" => mat.hair_secondary_shift = parse_f32(v, lno)?,
                "hair_scatter" => mat.hair_scatter = parse_f32(v, lno)?,
                "sheen_strength" => mat.sheen_strength = parse_f32(v, lno)?,
                "water_strength" => mat.water_strength = parse_f32(v, lno)?,
                "water_wave_scale" => mat.water_wave_scale = parse_f32(v, lno)?,
                "water_wave_speed" => mat.water_wave_speed = parse_f32(v, lno)?,
                "water_absorption" => mat.water_absorption = parse_f32(v, lno)?,
                "detail_bump" => mat.detail_bump = parse_f32(v, lno)?,
                "alpha_cutoff" => mat.alpha_cutoff = parse_f32(v, lno)?,
                "double_sided" => mat.double_sided = parse_bool(v, lno)?,
                "alpha_blend" => mat.alpha_blend = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown material key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed material block"))
    }

    fn parse_prefab(&mut self, header_line: usize, header: &str) -> Result<PrefabDef, AetherTextError> {
        let rest = header
            .strip_prefix("prefab ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (name, trailing) = parse_quoted_prefix(rest, header_line)?;
        if !trailing.is_empty() {
            return Err(self.err(header_line, "unexpected tokens on prefab header"));
        }
        let mut prefab = PrefabDef {
            name,
            entities: Vec::new(),
        };
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(prefab);
            }
            if line.starts_with("node ") && line.ends_with('{') {
                let nrest = line
                    .strip_prefix("node ")
                    .and_then(|s| s.strip_suffix('{'))
                    .unwrap()
                    .trim();
                let (_idx_str, after_idx) = split_token(nrest, lno)?;
                let (node_name, trail) = parse_quoted_prefix(after_idx, lno)?;
                if !trail.is_empty() {
                    return Err(self.err(lno, "unexpected tokens on prefab node header"));
                }
                let mut spec = PrefabEntitySpec {
                    name: node_name,
                    parent_index: None,
                    transform: Transform::default(),
                    tags: BTreeSet::new(),
                    mesh: None,
                    material: None,
                    light: None,
                    physics: None,
                };
                loop {
                    let (nlno, nline) = self
                        .next_line()
                        .ok_or_else(|| self.err(lno, "unclosed prefab node block"))?;
                    if nline == "}" {
                        break;
                    }
                    if nline == "mesh {" {
                        spec.mesh = Some(self.parse_mesh()?);
                        continue;
                    }
                    if nline == "light {" {
                        spec.light = Some(self.parse_light()?);
                        continue;
                    }
                    if nline == "physics {" {
                        spec.physics = Some(self.parse_physics()?);
                        continue;
                    }
                    let (k, v) = split_kv(nline, nlno)?;
                    match k {
                        "parent_index" => {
                            spec.parent_index = if v == "none" {
                                None
                            } else {
                                Some(parse_u64(v, nlno)? as usize)
                            };
                        }
                        "t" => spec.transform.translation = parse_vec3(v, nlno)?,
                        "r" => spec.transform.rotation = parse_vec4(v, nlno)?,
                        "s" => spec.transform.scale = parse_vec3(v, nlno)?,
                        "tags" => spec.tags = parse_string_list(v, nlno)?.into_iter().collect(),
                        "material" => spec.material = Some(MaterialId(parse_u64(v, nlno)?)),
                        other => return Err(self.err(nlno, format!("unknown prefab node key '{other}'"))),
                    }
                }
                prefab.entities.push(spec);
            } else {
                return Err(self.err(lno, format!("unexpected prefab line '{line}'")));
            }
        }
        Err(self.err(self.last_line_no(), "unclosed prefab block"))
    }

    fn parse_entity(
        &mut self,
        header_line: usize,
        header: &str,
    ) -> Result<UnifiedEntity, AetherTextError> {
        let rest = header
            .strip_prefix("entity ")
            .and_then(|s| s.strip_suffix('{'))
            .unwrap()
            .trim();
        let (id_str, after_id) = split_token(rest, header_line)?;
        let id = EntityId(parse_u64(id_str, header_line)?);
        let (name, trailing) = parse_quoted_prefix(after_id, header_line)?;
        if !trailing.is_empty() {
            return Err(self.err(header_line, "unexpected tokens on entity header"));
        }
        let mut ent = UnifiedEntity::new(id, name);

        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(ent);
            }
            match line {
                "mesh {" => ent.mesh = Some(self.parse_mesh()?),
                "light {" => ent.light = Some(self.parse_light()?),
                "camera {" => ent.camera = Some(self.parse_camera()?),
                "skeleton_pose {" => ent.skeleton_pose = Some(self.parse_skeleton_pose()?),
                "decal {" => ent.decal = Some(self.parse_decal()?),
                "water {" => ent.water_volume = Some(self.parse_water()?),
                "prefab_instance {" => ent.prefab_instance = Some(self.parse_prefab_instance()?),
                "physics {" => ent.physics = Some(self.parse_physics()?),
                "nav {" => ent.nav = Some(self.parse_nav()?),
                "audio {" => ent.audio = Some(self.parse_audio()?),
                "script {" => ent.script = Some(self.parse_script_comp()?),
                "smart_anim {" => ent.smart_anim = Some(self.parse_smart_anim()?),
                "jiggle {" => ent.jiggle = Some(self.parse_jiggle()?),
                "network {" => ent.network = Some(self.parse_network()?),
                _ => {
                    let (k, v) = split_kv(line, lno)?;
                    match k {
                        "parent" => {
                            ent.parent = if v == "none" {
                                None
                            } else {
                                Some(EntityId(parse_u64(v, lno)?))
                            };
                        }
                        "visible" => ent.visible = parse_bool(v, lno)?,
                        "t" => ent.transform.translation = parse_vec3(v, lno)?,
                        "r" => ent.transform.rotation = parse_vec4(v, lno)?,
                        "s" => ent.transform.scale = parse_vec3(v, lno)?,
                        "tags" => ent.tags = parse_string_list(v, lno)?.into_iter().collect(),
                        "material" => ent.material = Some(MaterialId(parse_u64(v, lno)?)),
                        "health" => ent.health = Some(parse_f32(v, lno)?),
                        "max_health" => ent.max_health = Some(parse_f32(v, lno)?),
                        other => return Err(self.err(lno, format!("unknown entity key '{other}'"))),
                    }
                }
            }
        }
        Err(self.err(self.last_line_no(), "unclosed entity block"))
    }

    fn parse_mesh(&mut self) -> Result<MeshRef, AetherTextError> {
        let mut m = MeshRef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(m);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "asset_path" => m.asset_path = parse_quoted_exact(v, lno)?,
                "asset_id" => m.asset_id = Some(parse_quoted_exact(v, lno)?),
                "submesh_index" => m.submesh_index = parse_u32(v, lno)?,
                "lod_bias" => m.lod_bias = parse_f32(v, lno)?,
                "cast_shadows" => m.cast_shadows = parse_bool(v, lno)?,
                "receive_shadows" => m.receive_shadows = parse_bool(v, lno)?,
                "bounds_min" => m.bounds_min = parse_vec3(v, lno)?,
                "bounds_max" => m.bounds_max = parse_vec3(v, lno)?,
                other => return Err(self.err(lno, format!("unknown mesh key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed mesh block"))
    }

    fn parse_light(&mut self) -> Result<LightDef, AetherTextError> {
        let mut l = LightDef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(l);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "kind" => {
                    l.kind = LightKind::from_str(v)
                        .ok_or_else(|| self.err(lno, format!("unknown light kind '{v}'")))?;
                }
                "color" => l.color = parse_vec3(v, lno)?,
                "intensity" => l.intensity = parse_f32(v, lno)?,
                "radius" => l.radius = parse_f32(v, lno)?,
                "inner_cone_deg" => l.inner_cone_deg = parse_f32(v, lno)?,
                "outer_cone_deg" => l.outer_cone_deg = parse_f32(v, lno)?,
                "cast_shadows" => l.cast_shadows = parse_bool(v, lno)?,
                "temperature_kelvin" => l.temperature_kelvin = parse_f32(v, lno)?,
                "area_extent" => l.area_extent = parse_vec2(v, lno)?,
                other => return Err(self.err(lno, format!("unknown light key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed light block"))
    }

    fn parse_camera(&mut self) -> Result<CameraDef, AetherTextError> {
        let mut c = CameraDef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(c);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "fov_deg" => c.fov_deg = parse_f32(v, lno)?,
                "znear" => c.znear = parse_f32(v, lno)?,
                "zfar" => c.zfar = parse_f32(v, lno)?,
                "aperture" => c.aperture = parse_f32(v, lno)?,
                "focus_distance" => c.focus_distance = parse_f32(v, lno)?,
                "exposure" => c.exposure = parse_f32(v, lno)?,
                "is_primary" => c.is_primary = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown camera key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed camera block"))
    }

    fn parse_skeleton_pose(&mut self) -> Result<SkeletonPoseRef, AetherTextError> {
        const MAX_SKELETON_BONES: usize = 4096;
        let mut sk = SkeletonPoseRef::default();
        let mut expected_bones: Option<usize> = None;
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                if let Some(n) = expected_bones {
                    if sk.bone_matrices.len() != n {
                        return Err(self.err(
                            lno,
                            format!("expected {n} bone matrices, found {}", sk.bone_matrices.len()),
                        ));
                    }
                }
                return Ok(sk);
            }
            let (k, v) = split_kv(line, lno)?;
            if k.starts_with("bone[") && k.ends_with(']') {
                let idx_s = &k[5..k.len() - 1];
                let idx = parse_u32(idx_s, lno)? as usize;
                if idx >= MAX_SKELETON_BONES {
                    return Err(self.err(
                        lno,
                        format!("bone index {idx} exceeds maximum {MAX_SKELETON_BONES}"),
                    ));
                }
                let mat = parse_mat4(v, lno)?;
                if idx >= sk.bone_matrices.len() {
                    sk.bone_matrices.resize(idx + 1, Mat4::IDENTITY.to_cols_array_2d());
                }
                sk.bone_matrices[idx] = mat;
                continue;
            }
            match k {
                "skeleton_asset" => sk.skeleton_asset = parse_quoted_exact(v, lno)?,
                "asset_id" => sk.asset_id = Some(parse_quoted_exact(v, lno)?),
                "active_clip" => sk.active_clip = Some(parse_quoted_exact(v, lno)?),
                "clip_time" => sk.clip_time = parse_f32(v, lno)?,
                "bone_count" => {
                    let count = parse_u32(v, lno)? as usize;
                    if count > MAX_SKELETON_BONES {
                        return Err(self.err(
                            lno,
                            format!("bone_count {count} exceeds maximum {MAX_SKELETON_BONES}"),
                        ));
                    }
                    expected_bones = Some(count);
                }
                "morphs" => {
                    let vals = parse_f32_list(v, lno)?;
                    if vals.len() != 52 {
                        return Err(self.err(
                            lno,
                            format!("expected 52 morph weights, found {}", vals.len()),
                        ));
                    }
                    sk.morph_weights.copy_from_slice(&vals);
                }
                other => return Err(self.err(lno, format!("unknown skeleton_pose key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed skeleton_pose block"))
    }

    fn parse_decal(&mut self) -> Result<DecalDef, AetherTextError> {
        let mut d = DecalDef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(d);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "radius" => d.radius = parse_f32(v, lno)?,
                "normal" => d.normal = parse_vec3(v, lno)?,
                "opacity" => d.opacity = parse_f32(v, lno)?,
                "color" => d.color = parse_vec3(v, lno)?,
                "emissive" => d.emissive = parse_f32(v, lno)?,
                "texture_path" => d.texture_path = Some(parse_quoted_exact(v, lno)?),
                "asset_id" => d.asset_id = Some(parse_quoted_exact(v, lno)?),
                other => return Err(self.err(lno, format!("unknown decal key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed decal block"))
    }

    fn parse_water(&mut self) -> Result<WaterVolumeDef, AetherTextError> {
        let mut w = WaterVolumeDef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(w);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "half_extents" => w.half_extents = parse_vec3(v, lno)?,
                "wave_scale" => w.wave_scale = parse_f32(v, lno)?,
                "wave_speed" => w.wave_speed = parse_f32(v, lno)?,
                "absorption" => w.absorption = parse_f32(v, lno)?,
                "ior" => w.ior = parse_f32(v, lno)?,
                "caustic_strength" => w.caustic_strength = parse_f32(v, lno)?,
                "fluid_density" => w.fluid_density = parse_f32(v, lno)?,
                other => return Err(self.err(lno, format!("unknown water key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed water block"))
    }

    fn parse_prefab_instance(&mut self) -> Result<PrefabInstance, AetherTextError> {
        let mut p = PrefabInstance {
            prefab_name: String::new(),
            instance_index: 0,
            overrides: BTreeMap::new(),
        };
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(p);
            }
            let (k, v) = split_kv(line, lno)?;
            if let Some(okey_q) = k.strip_prefix("override ") {
                let key = parse_quoted_exact(okey_q.trim(), lno)?;
                let val = parse_quoted_exact(v, lno)?;
                p.overrides.insert(key, val);
                continue;
            }
            match k {
                "prefab_name" => p.prefab_name = parse_quoted_exact(v, lno)?,
                "instance_index" => p.instance_index = parse_u32(v, lno)?,
                other => return Err(self.err(lno, format!("unknown prefab_instance key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed prefab_instance block"))
    }

    fn parse_physics(&mut self) -> Result<PhysicsComponentRef, AetherTextError> {
        let mut p = PhysicsComponentRef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(p);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "body_type" => p.body_type = parse_quoted_exact(v, lno)?,
                "collider_shape" => p.collider_shape = parse_quoted_exact(v, lno)?,
                "half_extents" => p.half_extents = parse_vec3(v, lno)?,
                "radius" => p.radius = parse_f32(v, lno)?,
                "mass" => p.mass = parse_f32(v, lno)?,
                "restitution" => p.restitution = parse_f32(v, lno)?,
                "friction" => p.friction = parse_f32(v, lno)?,
                "is_trigger" => p.is_trigger = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown physics key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed physics block"))
    }

    fn parse_nav(&mut self) -> Result<NavAgentRef, AetherTextError> {
        let mut n = NavAgentRef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(n);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "radius" => n.radius = parse_f32(v, lno)?,
                "height" => n.height = parse_f32(v, lno)?,
                "max_speed" => n.max_speed = parse_f32(v, lno)?,
                "carves_navmesh" => n.carves_navmesh = parse_bool(v, lno)?,
                "target" => n.target = Some(parse_vec3(v, lno)?),
                other => return Err(self.err(lno, format!("unknown nav key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed nav block"))
    }

    fn parse_audio(&mut self) -> Result<AudioSourceRef, AetherTextError> {
        let mut a = AudioSourceRef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(a);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "clip_or_preset" => a.clip_or_preset = parse_quoted_exact(v, lno)?,
                "volume" => a.volume = parse_f32(v, lno)?,
                "pitch" => a.pitch = parse_f32(v, lno)?,
                "min_dist" => a.min_dist = parse_f32(v, lno)?,
                "max_dist" => a.max_dist = parse_f32(v, lno)?,
                "looping" => a.looping = parse_bool(v, lno)?,
                "spatialized" => a.spatialized = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown audio key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed audio block"))
    }

    fn parse_script_comp(&mut self) -> Result<ScriptComponentRef, AetherTextError> {
        let mut sc = ScriptComponentRef::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(sc);
            }
            let (k, v) = split_kv(line, lno)?;
            if let Some(vkey_q) = k.strip_prefix("var ") {
                let vname = parse_quoted_exact(vkey_q.trim(), lno)?;
                sc.vars.insert(vname, parse_f32(v, lno)?);
                continue;
            }
            match k {
                "script_id" => sc.script_id = parse_quoted_exact(v, lno)?,
                "source_path" => sc.source_path = Some(parse_quoted_exact(v, lno)?),
                "asset_id" => sc.asset_id = Some(parse_quoted_exact(v, lno)?),
                "enabled" => sc.enabled = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown script key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed script block"))
    }

    fn parse_smart_anim(&mut self) -> Result<SmartAnimComponent, AetherTextError> {
        let mut sa = SmartAnimComponent::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(sa);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "enabled" => sa.enabled = parse_bool(v, lno)?,
                "preset" => sa.preset = parse_quoted_exact(v, lno)?,
                "archetype" => sa.archetype = parse_quoted_exact(v, lno)?,
                "motion_matching" => sa.motion_matching = parse_bool(v, lno)?,
                "stride_warping" => sa.stride_warping = parse_bool(v, lno)?,
                "orientation_warping" => sa.orientation_warping = parse_bool(v, lno)?,
                "foot_ik" => sa.foot_ik = parse_bool(v, lno)?,
                "foot_locking" => sa.foot_locking = parse_bool(v, lno)?,
                "pelvis_adjustment" => sa.pelvis_adjustment = parse_bool(v, lno)?,
                "environmental_awareness" => sa.environmental_awareness = parse_bool(v, lno)?,
                "living_autonomy" => sa.living_autonomy = parse_bool(v, lno)?,
                "physics_reactions" => sa.physics_reactions = parse_bool(v, lno)?,
                "responsiveness" => sa.responsiveness = parse_f32(v, lno)?.clamp(0.04, 0.40),
                "max_pelvis_drop" => sa.max_pelvis_drop = parse_f32(v, lno)?,
                "gaze_target" => sa.gaze_target = Some(parse_vec3(v, lno)?),
                "held_item" => sa.held_item = Some(parse_quoted_exact(v, lno)?),
                "anim_model" => sa.anim_model = Some(parse_quoted_exact(v, lno)?),
                "anim_graph" => sa.anim_graph = Some(parse_quoted_exact(v, lno)?),
                "root_motion" => sa.root_motion = parse_bool(v, lno)?,
                other => return Err(self.err(lno, format!("unknown smart_anim key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed smart_anim block"))
    }

    fn parse_jiggle(&mut self) -> Result<crate::jiggle_runtime::JiggleComponent, AetherTextError> {
        let mut j = crate::jiggle_runtime::JiggleComponent::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(j);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "enabled" => j.enabled = parse_bool(v, lno)?,
                "time_scale" => j.time_scale = parse_f32(v, lno)?,
                "wind_scale" => j.wind_scale = parse_f32(v, lno)?,
                "asset" => j.asset = Some(parse_quoted_exact(v, lno)?),
                "document" => j.document = Some(parse_quoted_exact(v, lno)?),
                other => return Err(self.err(lno, format!("unknown jiggle key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed jiggle block"))
    }

    fn parse_network(&mut self) -> Result<NetworkReplicationComponent, AetherTextError> {
        let mut n = NetworkReplicationComponent::default();
        while let Some((lno, line)) = self.next_line() {
            if line == "}" {
                return Ok(n);
            }
            let (k, v) = split_kv(line, lno)?;
            match k {
                "replicated" => n.replicated = parse_bool(v, lno)?,
                "owner_peer" => n.owner_peer = parse_u32(v, lno)?,
                "sync_transform" => n.sync_transform = parse_bool(v, lno)?,
                "sync_rate_hz" => {
                    n.sync_rate_hz = u16::try_from(parse_u32(v, lno)?)
                        .map_err(|_| self.err(lno, format!("sync_rate_hz out of range '{v}'")))?;
                }
                "interpolation_ms" => n.interpolation_ms = parse_f32(v, lno)?,
                other => return Err(self.err(lno, format!("unknown network key '{other}'"))),
            }
        }
        Err(self.err(self.last_line_no(), "unclosed network block"))
    }

    fn last_line_no(&self) -> usize {
        self.lines.last().map_or(1, |(l, _)| *l)
    }
}

fn split_token(s: &str, line: usize) -> Result<(&str, &str), AetherTextError> {
    let s = s.trim_start();
    if s.is_empty() {
        return Err(AetherTextError {
            line,
            message: "expected token".to_string(),
        });
    }
    match s.find(char::is_whitespace) {
        Some(idx) => Ok((&s[..idx], s[idx..].trim_start())),
        None => Ok((s, "")),
    }
}

fn find_outside_quotes(s: &str, pat: &str) -> Option<usize> {
    if pat.is_empty() {
        return Some(0);
    }
    let mut in_quotes = false;
    let mut chars = s.char_indices();
    while let Some((i, ch)) = chars.next() {
        if in_quotes {
            match ch {
                '\\' => {
                    let _ = chars.next();
                }
                '"' => {
                    in_quotes = false;
                }
                _ => {}
            }
        } else if ch == '"' {
            in_quotes = true;
        } else if s[i..].starts_with(pat) {
            return Some(i);
        }
    }
    None
}

fn split_kv(s: &str, line: usize) -> Result<(&str, &str), AetherTextError> {
    let Some(eq_idx) = find_outside_quotes(s, "=") else {
        return Err(AetherTextError {
            line,
            message: format!("expected 'key = value', got '{s}'"),
        });
    };
    Ok((s[..eq_idx].trim(), s[eq_idx + 1..].trim()))
}

fn parse_quoted_prefix(s: &str, line: usize) -> Result<(String, &str), AetherTextError> {
    let s = s.trim_start();
    if !s.starts_with('"') {
        return Err(AetherTextError {
            line,
            message: format!("expected quoted string near '{s}'"),
        });
    }
    let mut out = String::new();
    let mut chars = s[1..].char_indices();
    while let Some((i, ch)) = chars.next() {
        match ch {
            '"' => {
                let rest = s[1 + i + 1..].trim_start();
                return Ok((out, rest));
            }
            '\\' => {
                let Some((_, esc)) = chars.next() else {
                    return Err(AetherTextError {
                        line,
                        message: "unterminated escape in string".to_string(),
                    });
                };
                match esc {
                    '\\' => out.push('\\'),
                    '"' => out.push('"'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => {
                        return Err(AetherTextError {
                            line,
                            message: format!("unknown escape '\\{other}'"),
                        });
                    }
                }
            }
            c => out.push(c),
        }
    }
    Err(AetherTextError {
        line,
        message: "unterminated string literal".to_string(),
    })
}

fn parse_quoted_exact(s: &str, line: usize) -> Result<String, AetherTextError> {
    let (val, rest) = parse_quoted_prefix(s, line)?;
    if !rest.is_empty() {
        return Err(AetherTextError {
            line,
            message: format!("unexpected trailing characters '{rest}' after string"),
        });
    }
    Ok(val)
}

fn parse_string_list(s: &str, line: usize) -> Result<Vec<String>, AetherTextError> {
    let inner = s
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .ok_or_else(|| AetherTextError {
            line,
            message: format!("expected '[...]' list, got '{s}'"),
        })?
        .trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut cur = inner;
    while !cur.is_empty() {
        let (item, rest) = parse_quoted_prefix(cur, line)?;
        out.push(item);
        let rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        cur = rest.strip_prefix(',').ok_or_else(|| AetherTextError {
            line,
            message: format!("expected ',' in string list near '{rest}'"),
        })?.trim_start();
    }
    Ok(out)
}

fn parse_f32_list(s: &str, line: usize) -> Result<Vec<f32>, AetherTextError> {
    let inner = s
        .strip_prefix('[')
        .and_then(|x| x.strip_suffix(']'))
        .ok_or_else(|| AetherTextError {
            line,
            message: format!("expected '[...]' float array, got '{s}'"),
        })?
        .trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    inner
        .split(',')
        .map(|part| parse_f32(part.trim(), line))
        .collect()
}

fn parse_vec2(s: &str, line: usize) -> Result<[f32; 2], AetherTextError> {
    let v = parse_f32_list(s, line)?;
    if v.len() != 2 {
        return Err(AetherTextError {
            line,
            message: format!("expected 2 floats, got {}", v.len()),
        });
    }
    Ok([v[0], v[1]])
}

fn parse_vec3(s: &str, line: usize) -> Result<[f32; 3], AetherTextError> {
    let v = parse_f32_list(s, line)?;
    if v.len() != 3 {
        return Err(AetherTextError {
            line,
            message: format!("expected 3 floats, got {}", v.len()),
        });
    }
    Ok([v[0], v[1], v[2]])
}

fn parse_vec4(s: &str, line: usize) -> Result<[f32; 4], AetherTextError> {
    let v = parse_f32_list(s, line)?;
    if v.len() != 4 {
        return Err(AetherTextError {
            line,
            message: format!("expected 4 floats, got {}", v.len()),
        });
    }
    Ok([v[0], v[1], v[2], v[3]])
}

fn parse_mat4(s: &str, line: usize) -> Result<[[f32; 4]; 4], AetherTextError> {
    let v = parse_f32_list(s, line)?;
    if v.len() != 16 {
        return Err(AetherTextError {
            line,
            message: format!("expected 16 floats for mat4, got {}", v.len()),
        });
    }
    Ok([
        [v[0], v[1], v[2], v[3]],
        [v[4], v[5], v[6], v[7]],
        [v[8], v[9], v[10], v[11]],
        [v[12], v[13], v[14], v[15]],
    ])
}

fn parse_f32(s: &str, line: usize) -> Result<f32, AetherTextError> {
    let v = s.parse::<f32>().map_err(|_| AetherTextError {
        line,
        message: format!("invalid f32 '{s}'"),
    })?;
    if !v.is_finite() {
        return Err(AetherTextError {
            line,
            message: format!("non-finite f32 '{s}'"),
        });
    }
    Ok(v)
}

fn parse_u64(s: &str, line: usize) -> Result<u64, AetherTextError> {
    s.parse::<u64>().map_err(|_| AetherTextError {
        line,
        message: format!("invalid u64 '{s}'"),
    })
}

fn parse_u32(s: &str, line: usize) -> Result<u32, AetherTextError> {
    s.parse::<u32>().map_err(|_| AetherTextError {
        line,
        message: format!("invalid u32 '{s}'"),
    })
}

fn parse_u16(s: &str, line: usize) -> Result<u16, AetherTextError> {
    s.parse::<u16>().map_err(|_| AetherTextError {
        line,
        message: format!("invalid u16 '{s}'"),
    })
}

fn parse_legacy_trs(s: &str, line: usize) -> Result<Transform, AetherTextError> {
    let Some(rot_idx) = s.find(" rot ") else {
        return Err(AetherTextError {
            line,
            message: format!("expected '[tx,ty,tz] rot [rx,ry,rz] scale [sx,sy,sz]', got '{s}'"),
        });
    };
    let t_str = s[..rot_idx].trim();
    let after_rot = &s[rot_idx + 5..];
    let Some(scale_idx) = after_rot.find(" scale ") else {
        return Err(AetherTextError {
            line,
            message: format!("expected 'scale [sx,sy,sz]' in transform, got '{s}'"),
        });
    };
    let r_str = after_rot[..scale_idx].trim();
    let s_str = after_rot[scale_idx + 7..].trim();
    let translation = parse_vec3(t_str, line)?;
    let rot_deg = parse_vec3(r_str, line)?;
    let scale = parse_vec3(s_str, line)?;
    let rotation = if rot_deg == [0.0, 0.0, 0.0] {
        [0.0, 0.0, 0.0, 1.0]
    } else {
        Quat::from_euler(
            EulerRot::XYZ,
            rot_deg[0].to_radians(),
            rot_deg[1].to_radians(),
            rot_deg[2].to_radians(),
        )
        .to_array()
    };
    Ok(Transform {
        translation,
        rotation,
        scale,
    })
}

fn parse_bool(s: &str, line: usize) -> Result<bool, AetherTextError> {
    match s {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(AetherTextError {
            line,
            message: format!("invalid bool '{s}'"),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_cycle_guard_and_transform_propagation() {
        let mut scene = UnifiedScene::new("TestWorld");
        let root = scene.spawn("Root");
        let child = scene.spawn("Child");
        let grand = scene.spawn("Grand");
        assert!(scene.reparent(child, Some(root)));
        assert!(scene.reparent(grand, Some(child)));
        assert!(!scene.reparent(root, Some(grand)));
        assert!(!scene.reparent(child, Some(child)));

        scene.get_mut(root).unwrap().transform.translation = [10.0, 0.0, 0.0];
        scene.get_mut(child).unwrap().transform.translation = [0.0, 5.0, 0.0];
        scene.get_mut(grand).unwrap().transform.translation = [0.0, 0.0, -3.0];
        scene.propagate_transforms();

        let wm = Mat4::from_cols_array_2d(&scene.get(grand).unwrap().world_matrix);
        let p = wm.transform_point3(Vec3::ZERO);
        assert!((p - Vec3::new(10.0, 5.0, -3.0)).length() < 1e-5);
    }

    #[test]
    fn transactions_nested_rollback_commit_and_undo_redo() {
        let mut scene = UnifiedScene::new("TxScene");
        let e1 = scene.spawn("Hero");
        assert_eq!(scene.len(), 1);

        let tx_outer = scene.begin_tx("Move & Add Light");
        scene.get_mut(e1).unwrap().transform.translation = [4.0, 2.0, 1.0];

        let tx_inner = scene.begin_tx("Temporary Spike");
        let temp = scene.spawn("TempLight");
        assert_eq!(scene.len(), 2);
        scene.rollback(tx_inner).unwrap();
        assert_eq!(scene.len(), 1);
        assert!(scene.get(temp).is_none());

        // Outer tx still has Hero moved
        assert_eq!(scene.get(e1).unwrap().transform.translation, [4.0, 2.0, 1.0]);
        scene.commit(tx_outer).unwrap();
        assert_eq!(scene.undo_len(), 1);

        // Invalid or already closed tx returns error
        assert_eq!(scene.commit(tx_outer), Err(TxError::UnknownTx(tx_outer)));

        assert!(scene.undo());
        assert_eq!(scene.get(e1).unwrap().transform.translation, [0.0, 0.0, 0.0]);
        assert!(scene.redo());
        assert_eq!(scene.get(e1).unwrap().transform.translation, [4.0, 2.0, 1.0]);

        // Standalone UndoStack also works
        let mut ext_stack = UndoStack::new();
        let before = scene.snapshot();
        scene.get_mut(e1).unwrap().name = "HeroRenamed".to_string();
        let after = scene.snapshot();
        ext_stack.push(UndoEntry {
            label: "Rename".to_string(),
            before,
            after,
        });
        assert!(ext_stack.undo(&mut scene));
        assert_eq!(scene.get(e1).unwrap().name, "Hero");
        assert!(ext_stack.redo(&mut scene));
        assert_eq!(scene.get(e1).unwrap().name, "HeroRenamed");
    }

    #[test]
    fn lossless_aether_text_roundtrip_across_all_components() {
        let mut scene = UnifiedScene::new("Cyber \"Plaza\"");
        let mut mat = MaterialGraphDef {
            id: MaterialId(0),
            name: "SkinMat".to_string(),
            preset: "subsurface_skin".to_string(),
            shader_model: MaterialShaderModel::SubsurfaceSkin,
            sss_strength: 0.65,
            clearcoat: 0.25,
            ..Default::default()
        };
        mat.textures.insert("albedo".to_string(), "tex/skin_c.png".to_string());
        mat.textures.insert("normal".to_string(), "tex/skin_n.png".to_string());
        let mut node_params = BTreeMap::new();
        node_params.insert("gain".to_string(), 1.25);
        mat.graph_nodes.push(MaterialNodeDef {
            id: 1,
            kind: "TextureSample".to_string(),
            params: node_params,
        });
        mat.graph_edges.push(MaterialEdgeDef {
            from_node: 1,
            from_slot: "rgb".to_string(),
            to_node: 0,
            to_slot: "base_color".to_string(),
        });
        let mid = scene.insert_material(mat);

        let mut ws = WeatherSystem::from_preset(WeatherPreset::Thunderstorm);
        ws.time_of_day.hour = 19.75;
        ws.surface_wetness = 0.88;
        scene.weather = WeatherState::from_weather_system(&ws);

        scene.prefabs.insert(
            "CratePrefab".to_string(),
            PrefabDef {
                name: "CratePrefab".to_string(),
                entities: vec![PrefabEntitySpec {
                    name: "CrateRoot".to_string(),
                    parent_index: None,
                    transform: Transform::default(),
                    tags: ["prop".to_string()].into_iter().collect(),
                    mesh: Some(MeshRef::default()),
                    material: Some(mid),
                    light: None,
                    physics: Some(PhysicsComponentRef::default()),
                }],
            },
        );

        let cam_id = scene.spawn("MainCam");
        scene.active_camera = Some(cam_id);
        {
            let cam = scene.get_mut(cam_id).unwrap();
            cam.transform.translation = [0.0, 2.5, 8.0];
            cam.camera = Some(CameraDef {
                fov_deg: 60.0,
                is_primary: true,
                ..Default::default()
            });
        }

        let hero_id = scene.spawn("Hero");
        let mut morphs = [0.0_f32; 52];
        morphs[0] = 0.72;
        morphs[17] = 0.44;
        morphs[51] = 0.91;
        let bone_a = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)).to_cols_array_2d();
        let bone_b = Mat4::from_scale(Vec3::splat(1.25)).to_cols_array_2d();
        {
            let hero = scene.get_mut(hero_id).unwrap();
            hero.tags.insert("player".to_string());
            hero.tags.insert("hero".to_string());
            hero.mesh = Some(MeshRef {
                asset_path: "assets/hero.glb".to_string(),
                submesh_index: 2,
                ..Default::default()
            });
            hero.material = Some(mid);
            hero.light = Some(LightDef {
                kind: LightKind::Spot,
                intensity: 42.5,
                cast_shadows: true,
                ..Default::default()
            });
            hero.skeleton_pose = Some(SkeletonPoseRef {
                skeleton_asset: "assets/hero.skel".to_string(),
                asset_id: None,
                bone_matrices: vec![bone_a, bone_b],
                morph_weights: morphs,
                active_clip: Some("Idle".to_string()),
                clip_time: 1.35,
            });
            hero.decal = Some(DecalDef {
                radius: 2.2,
                texture_path: Some("tex/scorch.png".to_string()),
                ..Default::default()
            });
            hero.water_volume = Some(WaterVolumeDef {
                half_extents: [25.0, 2.0, 25.0],
                ..Default::default()
            });
            hero.physics = Some(PhysicsComponentRef {
                body_type: "Dynamic".to_string(),
                mass: 75.0,
                ..Default::default()
            });
            hero.nav = Some(NavAgentRef {
                carves_navmesh: true,
                target: Some([5.0, 0.0, -4.0]),
                ..Default::default()
            });
            hero.audio = Some(AudioSourceRef {
                clip_or_preset: "footstep_wet".to_string(),
                looping: true,
                ..Default::default()
            });
            let mut vars = BTreeMap::new();
            vars.insert("ammo".to_string(), 30.0);
            hero.script = Some(ScriptComponentRef {
                script_id: "hero_ctrl".to_string(),
                source_path: Some("scripts/hero.aeth".to_string()),
                asset_id: None,
                enabled: true,
                vars,
            });
        }
        let spawned = scene.spawn_prefab("CratePrefab", 3, None);
        assert_eq!(spawned.len(), 1);
        scene.reparent(spawned[0], Some(hero_id));
        scene.propagate_transforms();

        let text1 = scene.to_aether_text();
        let parsed = UnifiedScene::from_aether_text(&text1).expect("parse .aether");
        let text2 = parsed.to_aether_text();
        assert_eq!(text1, text2);
        assert_eq!(parsed.entities.len(), scene.entities.len());
        let parsed_hero = parsed.get(hero_id).unwrap();
        let sk = parsed_hero.skeleton_pose.as_ref().unwrap();
        assert_eq!(sk.bone_matrices.len(), 2);
        assert_eq!(sk.morph_weights[0], 0.72);
        assert_eq!(sk.morph_weights[17], 0.44);
        assert_eq!(sk.morph_weights[51], 0.91);
    }

    #[test]
    fn malformed_aether_text_returns_line_numbered_error() {
        let bad = "not_aether v1 \"Bad\"\n";
        let err = UnifiedScene::from_aether_text(bad).unwrap_err();
        assert_eq!(err.line, 1);

        let bad_morphs = "aether_scene v1 \"Test\" next_entity_id=2 next_material_id=1 active_camera=none\n\
            entity 1 \"E\" {\n  skeleton_pose {\n    morphs = [0.0, 1.0]\n  }\n}\n";
        let err2 = UnifiedScene::from_aether_text(bad_morphs).unwrap_err();
        assert_eq!(err2.line, 4);
    }

    #[test]
    fn scene_graph_interop_and_weather_roundtrip() {
        let mut sg = SceneGraph::new();
        let root = sg.spawn("Root");
        let child = sg.spawn("Child");
        assert!(sg.reparent(child, Some(root)));
        sg.set_local_transform(root, Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        sg.set_local_transform(child, Vec3::new(0.0, 3.0, 0.0), Quat::IDENTITY, Vec3::ONE);
        sg.get_mut(child).unwrap().material_preset = "copper".to_string();
        sg.propagate_transforms();

        let mut unified = UnifiedScene::from_scene_graph(&sg);
        assert_eq!(unified.len(), 2);
        let child_ent = unified.get(EntityId(u64::from(child))).unwrap();
        assert_eq!(child_ent.parent, Some(EntityId(u64::from(root))));

        let back = unified.to_scene_graph();
        assert_eq!(back.len(), 2);
        assert_eq!(back.get(child).unwrap().material_preset, "copper");
        let wp = back.get(child).unwrap().world_matrix.transform_point3(Vec3::ZERO);
        assert!((wp - Vec3::new(2.0, 3.0, 0.0)).length() < 1e-4);

        let ws = WeatherSystem::from_preset(WeatherPreset::Rain);
        unified.weather = WeatherState::from_weather_system(&ws);
        let ws2 = unified.weather.to_weather_system();
        assert!((ws2.surface_wetness - ws.surface_wetness).abs() < 1e-5);
    }

    #[test]
    fn aether_parser_rejects_huge_bone_index_and_non_finite_floats() {
        let huge_bone = "aether_scene v1 \"Test\" next_entity_id=2 next_material_id=1 active_camera=none\n\
            entity 1 \"E\" {\n  skeleton_pose {\n    bone[4294967295] = [1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]\n  }\n}\n";
        let err = UnifiedScene::from_aether_text(huge_bone).unwrap_err();
        assert_eq!(err.line, 4);

        let huge_count = "aether_scene v1 \"Test\" next_entity_id=2 next_material_id=1 active_camera=none\n\
            entity 1 \"E\" {\n  skeleton_pose {\n    bone_count = 5000\n  }\n}\n";
        let err_count = UnifiedScene::from_aether_text(huge_count).unwrap_err();
        assert_eq!(err_count.line, 4);

        for bad_float in ["NaN", "inf", "-inf"] {
            let txt = format!(
                "aether_scene v1 \"Test\" next_entity_id=2 next_material_id=1 active_camera=none\n\
                entity 1 \"E\" {{\n  t = [{bad_float}, 0, 0]\n}}\n"
            );
            assert!(
                UnifiedScene::from_aether_text(&txt).is_err(),
                "expected error for non-finite float '{bad_float}'"
            );
        }
    }

    #[test]
    fn aether_parser_quote_aware_eq_and_arrow_roundtrip() {
        let mut scene = UnifiedScene::new("Quotes=Test->Scene");
        let mut mat = MaterialGraphDef {
            id: MaterialId(0),
            name: "Mat=1->2".to_string(),
            ..Default::default()
        };
        mat.textures
            .insert("slot=1->a".to_string(), "tex/path=2->b.png".to_string());
        let mut params = BTreeMap::new();
        params.insert("k=v\"1".to_string(), 2.5);
        mat.graph_nodes.push(MaterialNodeDef {
            id: 1,
            kind: "Node=A->B".to_string(),
            params,
        });
        mat.graph_edges.push(MaterialEdgeDef {
            from_node: 1,
            from_slot: "out->rgb=1".to_string(),
            to_node: 0,
            to_slot: "in->base=2".to_string(),
        });
        let mid = scene.insert_material(mat);

        let eid = scene.spawn("Hero");
        let ent = scene.get_mut(eid).unwrap();
        ent.material = Some(mid);
        let mut overrides = BTreeMap::new();
        overrides.insert("k=v".to_string(), "val=1->2".to_string());
        ent.prefab_instance = Some(PrefabInstance {
            prefab_name: "P=1->2".to_string(),
            instance_index: 0,
            overrides,
        });
        let mut vars = BTreeMap::new();
        vars.insert("x=1->y".to_string(), 42.0);
        ent.script = Some(ScriptComponentRef {
            script_id: "s=1".to_string(),
            source_path: None,
            asset_id: None,
            enabled: true,
            vars,
        });

        let text = scene.to_aether_text();
        let parsed = UnifiedScene::from_aether_text(&text).expect("quote-aware roundtrip parse");
        assert_eq!(parsed.to_aether_text(), text);
        let p_mat = parsed.materials.get(&mid).unwrap();
        assert_eq!(
            p_mat.textures.get("slot=1->a").map(String::as_str),
            Some("tex/path=2->b.png")
        );
        assert_eq!(p_mat.graph_nodes[0].params.get("k=v\"1"), Some(&2.5));
        assert_eq!(p_mat.graph_edges[0].from_slot, "out->rgb=1");
        assert_eq!(p_mat.graph_edges[0].to_slot, "in->base=2");
        let p_ent = parsed.get(eid).unwrap();
        assert_eq!(
            p_ent.prefab_instance.as_ref().unwrap().overrides.get("k=v").map(String::as_str),
            Some("val=1->2")
        );
        assert_eq!(p_ent.script.as_ref().unwrap().vars.get("x=1->y"), Some(&42.0));
    }

    #[test]
    fn restore_snapshot_records_spawned_then_rolled_back_entities_dirty() {
        let mut scene = UnifiedScene::new("DirtyRollback");
        let tx = scene.begin_tx("spawn temp");
        let spawned = scene.spawn("TempEntity");
        // Simulate renderer draining dirty entities mid-transaction
        let drained = scene.take_dirty_entities();
        assert!(drained.contains(&spawned));
        scene.rollback(tx).unwrap();
        assert!(scene.get(spawned).is_none());
        let dirty_after = scene.take_dirty_entities();
        assert!(
            dirty_after.contains(&spawned),
            "spawned-then-rolled-back entity must be marked dirty on rollback"
        );
    }

    #[test]
    fn legacy_scene_text_v1_roundtrips_and_rejects_nan_or_unclosed() {
        let src = r#"# AetherEngine Text Scene v1
scene "BaselineAether" {
  entity "Floor" {
    kind = "plane"
    transform = [0.0, 0.0, 0.0] rot [0.0, 0.0, 0.0] scale [12.0, 1.0, 12.0]
    material = "concrete"
  }
  entity "HeroCrate" {
    kind = "cube"
    transform = [0.0, 0.5, -2.0] rot [0.0, 0.0, 0.0] scale [1.0, 1.0, 1.0]
    material = "brushed_metal"
    tags = ["prop", "cover"]
  }
  light "Sun" {
    type = "directional"
    direction = [-0.4, -0.85, -0.35]
    color = [1.0, 0.95, 0.88]
    intensity = 3.0
  }
}
"#;
        let scene = UnifiedScene::from_aether_text(src).expect("parse scene_text_v1");
        assert_eq!(scene.name, "BaselineAether");
        assert_eq!(scene.len(), 3);
        let saved = scene.to_aether_text();
        let reloaded = UnifiedScene::from_aether_text(&saved).expect("reload canonical text");
        assert_eq!(reloaded.to_aether_text(), saved);
        assert_eq!(reloaded, scene);

        let nan_src = "scene \"Nan\" {\n  entity \"Bad\" {\n    transform = [NaN, inf, -inf] rot [0,0,0] scale [1,1,1]\n  }\n}\n";
        assert!(UnifiedScene::from_aether_text(nan_src).is_err());

        let unclosed_src = "scene \"Broken\" {\n  entity \"X\" {\n";
        assert!(UnifiedScene::from_aether_text(unclosed_src).is_err());
    }

    #[test]
    fn asset_ids_roundtrip_aether_text_affect_world_hash_and_rebind_moved_paths() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target-test")
            });
        let root = base
            .join("world_doc_rebind_tests")
            .join(format!("t_{}_{}", std::process::id(), seq));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let mesh_old = root.join("crate.glb");
        let tex_old = root.join("crate_albedo.png");
        std::fs::write(&mesh_old, b"glb-data").unwrap();
        std::fs::write(&tex_old, b"png-data").unwrap();

        let mesh_meta =
            AssetRegistry::load_or_create_meta(&mesh_old, "mesh", None).expect("mesh meta");
        let tex_meta =
            AssetRegistry::load_or_create_meta(&tex_old, "texture", None).expect("tex meta");

        let mut scene = UnifiedScene::new("AssetIdentityScene");
        let mut mat = MaterialGraphDef {
            id: MaterialId(1),
            name: "CrateMat".to_string(),
            ..Default::default()
        };
        mat.textures
            .insert("albedo".to_string(), tex_old.to_string_lossy().into_owned());
        let mid = scene.insert_material(mat);

        let eid = scene.spawn("Crate");
        {
            let e = scene.get_mut(eid).unwrap();
            e.material = Some(mid);
            e.mesh = Some(MeshRef {
                asset_path: mesh_old.to_string_lossy().into_owned(),
                ..Default::default()
            });
            e.skeleton_pose = Some(SkeletonPoseRef {
                skeleton_asset: "skel/crate.skel".to_string(),
                ..Default::default()
            });
            e.decal = Some(DecalDef {
                texture_path: Some("tex/decal.png".to_string()),
                ..Default::default()
            });
            e.script = Some(ScriptComponentRef {
                script_id: "crate_ctrl".to_string(),
                source_path: Some("scripts/crate.aeth".to_string()),
                ..Default::default()
            });
        }

        // Hash without asset_ids must stay invariant and backward-compatible
        let hash_without_ids = scene.deterministic_world_hash();
        assert_eq!(hash_without_ids.len(), 16);

        // Attach asset_ids
        let mesh_id_str = mesh_meta.asset_id.to_string();
        let tex_id_str = tex_meta.asset_id.to_string();
        let skel_id_str = AssetId::new_v4().to_string();
        let decal_id_str = AssetId::new_v4().to_string();
        let script_id_str = AssetId::new_v4().to_string();
        scene
            .materials
            .get_mut(&mid)
            .unwrap()
            .texture_asset_ids
            .insert("albedo".to_string(), tex_id_str.clone());
        {
            let e = scene.get_mut(eid).unwrap();
            e.mesh.as_mut().unwrap().asset_id = Some(mesh_id_str.clone());
            e.skeleton_pose.as_mut().unwrap().asset_id = Some(skel_id_str.clone());
            e.decal.as_mut().unwrap().asset_id = Some(decal_id_str.clone());
            e.script.as_mut().unwrap().asset_id = Some(script_id_str.clone());
        }

        let hash_with_ids = scene.deterministic_world_hash();
        assert_ne!(hash_with_ids, hash_without_ids);

        // Round-trip through .aether text format
        let text = scene.to_aether_text();
        let mut parsed = UnifiedScene::from_aether_text(&text).expect("round-trip with asset_ids");
        assert_eq!(parsed.to_aether_text(), text);
        assert_eq!(parsed.deterministic_world_hash(), hash_with_ids);

        // Move both assets + sidecars into nested directories
        let moved_dir = root.join("props").join("level1");
        std::fs::create_dir_all(&moved_dir).unwrap();
        let mesh_new = moved_dir.join("crate_moved.glb");
        let tex_new = moved_dir.join("crate_albedo_moved.png");
        std::fs::rename(&mesh_old, &mesh_new).unwrap();
        std::fs::rename(
            AssetRegistry::sidecar_path(&mesh_old),
            AssetRegistry::sidecar_path(&mesh_new),
        )
        .unwrap();
        std::fs::rename(&tex_old, &tex_new).unwrap();
        std::fs::rename(
            AssetRegistry::sidecar_path(&tex_old),
            AssetRegistry::sidecar_path(&tex_new),
        )
        .unwrap();

        let mut reg = AssetRegistry::new();
        assert_eq!(reg.scan_root(&root).unwrap(), 2);

        let rebound = parsed.rebind_asset_paths_from_registry(&reg);
        assert_eq!(rebound, 2);
        assert_eq!(
            parsed.get(eid).unwrap().mesh.as_ref().unwrap().asset_path,
            mesh_new.to_string_lossy()
        );
        assert_eq!(
            parsed
                .materials
                .get(&mid)
                .unwrap()
                .textures
                .get("albedo")
                .map(String::as_str),
            Some(tex_new.to_string_lossy().as_ref())
        );

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn narrative_state_world_hash_aether_text_roundtrip_and_undo_rollback() {
        use crate::narrative::QuestStatus;

        let mut scene = UnifiedScene::new("NarrativeWorld");
        let e1 = scene.spawn("Quartermaster");
        let base_hash = scene.deterministic_world_hash();
        let base_text = scene.to_aether_text();
        assert!(!base_text.contains("aether_narrative_v1"));

        let ink_json = r##"{
          "inkVersion": 21,
          "root": [
            [{"^->": "start"}, "done"],
            "done",
            {
              "start": [
                "#speaker:Quartermaster",
                "#quest:q_intro:active",
                "^Vault gate sealed.",
                "\n",
                ["ev", "str", "^Inspect relay", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "inspect_relay"}, {"#f": 5}]}]
              ],
              "inspect_relay": [
                "#speaker:Quartermaster",
                "#quest:q_intro:completed",
                "^Relay online.",
                "\n",
                "done"
              ]
            }
          ]
        }"##;

        let tx = scene.begin_tx("load narrative");
        scene.narrative.load_ink_str(ink_json, Some("start")).unwrap();
        let loaded_hash = scene.deterministic_world_hash();
        assert_ne!(loaded_hash, base_hash);
        assert_eq!(
            scene.narrative.quests.quests.get("q_intro").map(|q| q.status),
            Some(QuestStatus::Active)
        );

        // Rollback restores empty narrative and original world hash
        scene.rollback(tx).unwrap();
        assert!(scene.narrative.is_empty());
        assert_eq!(scene.deterministic_world_hash(), base_hash);

        // Commit + choose + UndoStack undo/redo
        let tx2 = scene.begin_tx("commit narrative");
        scene.narrative.load_ink_str(ink_json, Some("start")).unwrap();
        scene.commit(tx2).unwrap();
        let tx3 = scene.begin_tx("choose relay");
        scene.narrative.choose(0).unwrap();
        scene.commit(tx3).unwrap();
        let after_choose_hash = scene.deterministic_world_hash();
        assert_eq!(
            scene.narrative.quests.quests.get("q_intro").map(|q| q.status),
            Some(QuestStatus::Completed)
        );

        // Deterministic .aether text round-trip (comment-prefixed # aether_narrative_v1)
        let text1 = scene.to_aether_text();
        assert!(text1.contains("# aether_narrative_v1 "));
        let parsed = UnifiedScene::from_aether_text(&text1).expect("parse .aether with narrative");
        assert_eq!(parsed.deterministic_world_hash(), after_choose_hash);
        assert_eq!(parsed.to_aether_text(), text1);
        assert_eq!(parsed.narrative, scene.narrative);

        // UndoStack undoes choice and restores Active quest state
        assert!(scene.undo());
        assert_eq!(scene.deterministic_world_hash(), loaded_hash);
        assert_eq!(
            scene.narrative.quests.quests.get("q_intro").map(|q| q.status),
            Some(QuestStatus::Active)
        );
        assert!(scene.redo());
        assert_eq!(scene.deterministic_world_hash(), after_choose_hash);

        // Tolerate `narrative { json = "..." }` block form as well
        let block_doc = format!(
            "aether_scene v1 \"BlockDoc\" next_entity_id=2 next_material_id=1 active_camera=none\n\
             entity 1 \"Quartermaster\" {{\n  visible = true\n}}\n\
             narrative {{\n  json = {}\n}}\n",
            escape_str(&scene.narrative.to_canonical_compact_json().unwrap())
        );
        let parsed_block = UnifiedScene::from_aether_text(&block_doc).expect("narrative block");
        assert_eq!(parsed_block.narrative, scene.narrative);
        let _ = e1;
    }

    #[test]
    fn smart_anim_component_roundtrips_aether_text_and_json() {
        let mut legacy_scene = UnifiedScene::new("SmartAnimTest");
        let eid = legacy_scene.spawn("BipedHero");
        let legacy_text = legacy_scene.to_aether_text();
        let legacy_hash = legacy_scene.deterministic_world_hash();
        let legacy_json = serde_json::to_string(&legacy_scene).expect("serialize legacy json");
        assert!(!legacy_text.contains("smart_anim"));
        assert!(!legacy_json.contains("smart_anim"));

        // Verify legacy scene round-trips identically without smart_anim block
        let legacy_parsed =
            UnifiedScene::from_aether_text(&legacy_text).expect("parse legacy .aether");
        assert_eq!(legacy_parsed.to_aether_text(), legacy_text);
        assert_eq!(legacy_parsed.deterministic_world_hash(), legacy_hash);
        assert!(legacy_parsed.get(eid).unwrap().smart_anim.is_none());

        // Verify default SmartAnimComponent fields
        let default_sa = SmartAnimComponent::default();
        assert!(default_sa.enabled);
        assert_eq!(default_sa.preset, "biped_shooter");
        assert_eq!(default_sa.archetype, "auto");
        assert!(default_sa.motion_matching);
        assert!(default_sa.stride_warping);
        assert!(default_sa.orientation_warping);
        assert!(default_sa.foot_ik);
        assert!(default_sa.foot_locking);
        assert!(default_sa.pelvis_adjustment);
        assert!(default_sa.environmental_awareness);
        assert!(default_sa.living_autonomy);
        assert!(default_sa.physics_reactions);
        assert_eq!(default_sa.responsiveness, 0.12);
        assert_eq!(default_sa.max_pelvis_drop, 0.38);
        assert_eq!(default_sa.gaze_target, None);
        assert_eq!(default_sa.held_item, None);

        // Attach custom SmartAnimComponent with gaze_target = Some(...) and held_item = Some(...)
        let custom_sa = SmartAnimComponent {
            enabled: false,
            preset: "mech_walker".to_string(),
            archetype: "mech".to_string(),
            motion_matching: true,
            stride_warping: false,
            orientation_warping: true,
            foot_ik: true,
            foot_locking: false,
            pelvis_adjustment: true,
            environmental_awareness: false,
            living_autonomy: false,
            physics_reactions: true,
            responsiveness: 0.25,
            max_pelvis_drop: 0.45,
            gaze_target: Some([1.5, 2.0, -3.25]),
            held_item: Some("assault_rifle".to_string()),
            anim_model: Some("hero.glb".to_string()),
            anim_graph: Some("hero.anim.json".to_string()),
            root_motion: true,
        };

        let mut scene = legacy_scene.clone();
        scene.get_mut(eid).unwrap().smart_anim = Some(custom_sa.clone());
        let with_sa_hash = scene.deterministic_world_hash();
        assert_ne!(with_sa_hash, legacy_hash);

        // .aether text round-trip
        let text1 = scene.to_aether_text();
        assert!(text1.contains("smart_anim {"));
        assert!(text1.contains("gaze_target = [1.5, 2, -3.25]"));
        assert!(text1.contains("held_item = \"assault_rifle\""));
        let parsed = UnifiedScene::from_aether_text(&text1).expect("parse .aether with smart_anim");
        assert_eq!(parsed.to_aether_text(), text1);
        assert_eq!(parsed.deterministic_world_hash(), with_sa_hash);
        assert_eq!(
            parsed.get(eid).unwrap().smart_anim.as_ref(),
            Some(&custom_sa)
        );

        // JSON round-trip
        let json = serde_json::to_string(&scene).expect("serialize json with smart_anim");
        let from_json: UnifiedScene =
            serde_json::from_str(&json).expect("deserialize json with smart_anim");
        assert_eq!(from_json.get(eid).unwrap().smart_anim.as_ref(), Some(&custom_sa));
        assert_eq!(from_json.deterministic_world_hash(), with_sa_hash);

        // Verify gaze_target = None omits gaze_target line and still round-trips
        scene.get_mut(eid).unwrap().smart_anim = Some(default_sa.clone());
        let default_text = scene.to_aether_text();
        assert!(default_text.contains("smart_anim {"));
        assert!(!default_text.contains("gaze_target"));
        let parsed_default =
            UnifiedScene::from_aether_text(&default_text).expect("parse default smart_anim");
        assert_eq!(
            parsed_default.get(eid).unwrap().smart_anim.as_ref(),
            Some(&default_sa)
        );
        assert_eq!(parsed_default.to_aether_text(), default_text);
    }
}
