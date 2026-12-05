//! Live full-body character runtime, GPU skinned mesh vertex path, 3-tier distance LOD,
//! and direct `aether-player` prove-it runners (benchmark, FP/TP showcase, choreography capture).

use crate::cli::{BackendChoice, CliConfig};
use crate::selected_backends;
use aether_core::first_person_rig::{
    CameraViewMode, FirstPersonRigInput, FirstPersonRigOutput, FullBodyFirstPersonRig,
    WeaponActionState, WeaponRigDef,
};
use aether_core::anim_runtime::{AnimRuntime, AuthoredCharacter};
use aether_core::grasp_affordance::builtin_held_item_affordance;
use aether_core::jiggle::JiggleReport;
use aether_core::jiggle_runtime::{JiggleEnv, JiggleRig};
use aether_core::player_controller::{
    LadderVolume, PlayerControlInput, PlayerController, PlayerControllerConfig, PlayerStepOutput,
    SimplePlayerWorld, WorldBoxCollider,
};
use aether_core::skinned_primitives::{try_build_skinned_mesh_for_preset, SkinnedMeshBlueprint};
use aether_core::smart_anim::{FlatGroundQuery, SmartAnimController, SmartAnimInput};
use aether_core::world_doc::{EntityId, UnifiedEntity, UnifiedScene};
use aether_render::{
    preferred_instance_descriptor, HdrEnvironment, Light, MaterialExtras, MorphTargetDelta,
    PointLight, RenderBackend, RenderCameraDef, RenderEntityDesc, RenderMaterialDesc,
    RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle, RenderSceneSnapshot, Renderer,
    SkinnedMeshDesc, Vertex, MAX_ARKIT_MORPHS, MAX_SKINNING_BONES,
};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::f32::consts::{PI, TAU};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Canonical fixed simulation timestep (60 Hz) used by `PlayerCharacterSystem`,
/// `SceneAnimatedCharacterSystem`, and all prove-it runners.
pub const FIXED_SIM_DT_S: f32 = 1.0 / 60.0;

// Reserved high handle/ID ranges so `augment_snapshot` never collides with cooked scene entities.
pub const CHAR_CUBE_MESH_HANDLE: RenderMeshHandle = RenderMeshHandle(900_001);
pub const CHAR_HERO_MESH_HANDLE: RenderMeshHandle = RenderMeshHandle(900_002);
const SCENE_SKINNED_MESH_HANDLE_BASE: u32 = 910_000;

pub const CHAR_MAT_HERO: RenderMaterialHandle = RenderMaterialHandle(900_001);
pub const CHAR_MAT_GUNMETAL: RenderMaterialHandle = RenderMaterialHandle(900_002);
pub const CHAR_MAT_ACCENT: RenderMaterialHandle = RenderMaterialHandle(900_003);
pub const CHAR_MAT_LASER_RED: RenderMaterialHandle = RenderMaterialHandle(900_004);
pub const CHAR_MAT_NPC_A: RenderMaterialHandle = RenderMaterialHandle(900_005);
pub const CHAR_MAT_NPC_B: RenderMaterialHandle = RenderMaterialHandle(900_006);
pub const CHAR_MAT_CRATE: RenderMaterialHandle = RenderMaterialHandle(900_007);
pub const CHAR_MAT_LADDER: RenderMaterialHandle = RenderMaterialHandle(900_008);
pub const CHAR_MAT_WATER: RenderMaterialHandle = RenderMaterialHandle(900_009);
pub const CHAR_MAT_MUZZLE_FLASH: RenderMaterialHandle = RenderMaterialHandle(900_010);

const ARENA_MAT_SAND_LIGHT: RenderMaterialHandle = RenderMaterialHandle(900_020);
const ARENA_MAT_STONE_WARM: RenderMaterialHandle = RenderMaterialHandle(900_021);
const ARENA_MAT_HORIZON_SAND: RenderMaterialHandle = RenderMaterialHandle(900_022);

pub const PLAYER_ENTITY_ID: u64 = 800_000;
pub const WEAPON_BASE_ENTITY_ID: u64 = 800_100;
pub const LASER_BEAM_ENTITY_ID: u64 = 800_120;
pub const NPC_BASE_ENTITY_ID: u64 = 800_200;
pub const PROP_BASE_ENTITY_ID: u64 = 800_500;

const ASSET_SOURCE_LABEL: &str =
    "synthetic_coliseum_rig (Blender-authored Synthetic Test Rig, Mixamo 52-bone convention)";

// ============================================================================
// Sanitization & Math Helpers
// ============================================================================

#[inline]
fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

#[inline]
fn sanitize_arr3(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    [
        sanitize_f32(v[0], fallback[0]),
        sanitize_f32(v[1], fallback[1]),
        sanitize_f32(v[2], fallback[2]),
    ]
}

#[inline]
fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 0.0),
        sanitize_f32(v.y, 0.0),
        sanitize_f32(v.z, 0.0),
    )
}

#[inline]
fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1.0e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[inline]
fn wrap_angle(mut a: f32) -> f32 {
    if !a.is_finite() {
        return 0.0;
    }
    while a > PI {
        a -= TAU;
    }
    while a < -PI {
        a += TAU;
    }
    a
}

#[inline]
fn lerp_angle(a: f32, b: f32, t: f32) -> f32 {
    let diff = wrap_angle(b - a);
    wrap_angle(a + diff * t.clamp(0.0, 1.0))
}

fn identity_mat4_cols() -> [[f32; 4]; 4] {
    Mat4::IDENTITY.to_cols_array_2d()
}

// ============================================================================
// 1. Skinned Mesh Vertex Path (CookedSkinnedMeshRecord)
// ============================================================================

mod morph_deltas_serde {
    use aether_render::MorphTargetDelta;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    #[derive(Serialize, Deserialize)]
    struct SerdeMorphDelta {
        channel: u16,
        vertex_index: u32,
        pos_delta: [f32; 3],
        normal_delta: [f32; 3],
    }

    pub fn serialize<S>(deltas: &[MorphTargetDelta], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let converted: Vec<SerdeMorphDelta> = deltas
            .iter()
            .map(|d| SerdeMorphDelta {
                channel: d.channel,
                vertex_index: d.vertex_index,
                pos_delta: d.pos_delta,
                normal_delta: d.normal_delta,
            })
            .collect();
        converted.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<MorphTargetDelta>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let converted = Vec::<SerdeMorphDelta>::deserialize(deserializer)?;
        Ok(converted
            .into_iter()
            .map(|d| MorphTargetDelta {
                channel: d.channel,
                vertex_index: d.vertex_index,
                pos_delta: d.pos_delta,
                normal_delta: d.normal_delta,
            })
            .collect())
    }
}

/// Cooked, GPU-ready 4-bone skinned mesh record with sanitized normalized weights
/// and sparse 52-channel ARKit morph deltas.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CookedSkinnedMeshRecord {
    pub name: String,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub tangents: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
    #[serde(with = "morph_deltas_serde")]
    pub morph_deltas: Vec<MorphTargetDelta>,
}

impl CookedSkinnedMeshRecord {
    /// Convert a [`SkinnedMeshBlueprint`] into a validated [`CookedSkinnedMeshRecord`].
    ///
    /// - Sanitizes all floating-point attributes against NaN/Infinity.
    /// - Validates every joint index is `< MAX_SKINNING_BONES`.
    /// - Normalizes every vertex's 4 bone weights so they are non-negative and sum to `1.0`.
    pub fn from_blueprint(name: impl Into<String>, bp: &SkinnedMeshBlueprint) -> Self {
        let vcount = bp.positions.len();
        let max_bone = MAX_SKINNING_BONES as u16;

        let positions: Vec<[f32; 3]> = bp
            .positions
            .iter()
            .map(|&p| sanitize_arr3(p, [0.0, 0.0, 0.0]))
            .collect();

        let normals: Vec<[f32; 3]> = (0..vcount)
            .map(|i| {
                let raw = bp.normals.get(i).copied().unwrap_or([0.0, 1.0, 0.0]);
                let v = Vec3::from_array(sanitize_arr3(raw, [0.0, 1.0, 0.0]));
                if v.length_squared() > 1.0e-8 {
                    v.normalize().to_array()
                } else {
                    [0.0, 1.0, 0.0]
                }
            })
            .collect();

        let uvs: Vec<[f32; 2]> = (0..vcount)
            .map(|i| {
                let raw = bp.uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                [sanitize_f32(raw[0], 0.0), sanitize_f32(raw[1], 0.0)]
            })
            .collect();

        let tangents: Vec<[f32; 4]> = (0..vcount)
            .map(|i| {
                let raw = bp.tangents.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 1.0]);
                let t = Vec3::new(
                    sanitize_f32(raw[0], 1.0),
                    sanitize_f32(raw[1], 0.0),
                    sanitize_f32(raw[2], 0.0),
                );
                let tn = if t.length_squared() > 1.0e-8 {
                    t.normalize()
                } else {
                    Vec3::X
                };
                let w = if sanitize_f32(raw[3], 1.0) < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                [tn.x, tn.y, tn.z, w]
            })
            .collect();

        let mut joints = Vec::with_capacity(vcount);
        let mut weights = Vec::with_capacity(vcount);
        for i in 0..vcount {
            let mut j = bp.joints.get(i).copied().unwrap_or([0, 0, 0, 0]);
            let mut w = bp.weights.get(i).copied().unwrap_or([1.0, 0.0, 0.0, 0.0]);
            let mut sum = 0.0f32;
            for k in 0..4 {
                if j[k] >= max_bone {
                    j[k] = 0;
                    w[k] = 0.0;
                } else {
                    w[k] = sanitize_f32(w[k], 0.0).max(0.0);
                }
                sum += w[k];
            }
            if sum > 1.0e-6 && sum.is_finite() {
                let inv = 1.0 / sum;
                for wk in &mut w {
                    *wk *= inv;
                }
            } else {
                j = [j[0].min(max_bone.saturating_sub(1)), 0, 0, 0];
                w = [1.0, 0.0, 0.0, 0.0];
            }
            joints.push(j);
            weights.push(w);
        }

        let indices: Vec<u32> = bp
            .indices
            .iter()
            .copied()
            .filter(|&idx| (idx as usize) < vcount)
            .collect();

        let morph_deltas: Vec<MorphTargetDelta> = bp
            .morph_deltas
            .iter()
            .filter(|d| usize::from(d.channel) < MAX_ARKIT_MORPHS && (d.vertex_index as usize) < vcount)
            .map(|d| MorphTargetDelta {
                channel: d.channel,
                vertex_index: d.vertex_index,
                pos_delta: sanitize_arr3(d.pos_delta, [0.0, 0.0, 0.0]),
                normal_delta: sanitize_arr3(d.normal_delta, [0.0, 0.0, 0.0]),
            })
            .collect();

        Self {
            name: name.into(),
            positions,
            normals,
            uvs,
            tangents,
            indices,
            joints,
            weights,
            morph_deltas,
        }
    }

    /// Build a GPU [`SkinnedMeshDesc`] bound to `entity_id`.
    pub fn to_skinned_mesh_desc(&self, entity_id: u64) -> SkinnedMeshDesc {
        SkinnedMeshDesc {
            entity_id,
            indexed_draw_index: None,
            positions: self.positions.clone(),
            normals: self.normals.clone(),
            uvs: self.uvs.clone(),
            tangents: self.tangents.clone(),
            indices: self.indices.clone(),
            joints: self.joints.clone(),
            weights: self.weights.clone(),
            morph_deltas: self.morph_deltas.clone(),
        }
    }

    /// Build a bind-pose [`RenderMeshAsset`] for scene snapshot registration.
    pub fn to_render_mesh_asset(&self, handle: RenderMeshHandle) -> RenderMeshAsset {
        let vertices: Vec<Vertex> = self
            .positions
            .iter()
            .zip(self.normals.iter())
            .map(|(&position, &normal)| Vertex { position, normal })
            .collect();
        RenderMeshAsset {
            handle,
            vertices,
            indices: self.indices.clone(),
            texcoords: self.uvs.clone(),
            tangents: self.tangents.clone(),
            emission: [0.0; 3],
            generation: 1,
        }
    }
}

// ============================================================================
// 2. 3-Tier Distance LOD
// ============================================================================

/// Distance-driven character animation update tier.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[allow(clippy::enum_variant_names)]
pub enum CharacterLodTier {
    /// `< 25.0 m`: 60 Hz full solve with Foot-IK enabled.
    Lod0Full60Hz,
    /// `25.0..60.0 m`: 30 Hz staggered solve (`step_interval = 2`), Foot-IK enabled, cached bones on skipped frames.
    Lod1Half30Hz,
    /// `>= 60.0 m`: 15 Hz staggered solve (`step_interval = 4`), Foot-IK disabled, cached bones on skipped frames.
    Lod2Quarter15Hz,
}

impl CharacterLodTier {
    #[cfg(test)]
    pub fn step_interval(self) -> u64 {
        match self {
            Self::Lod0Full60Hz => 1,
            Self::Lod1Half30Hz => 2,
            Self::Lod2Quarter15Hz => 4,
        }
    }

    pub fn interval_s(self) -> f32 {
        match self {
            Self::Lod0Full60Hz => 1.0 / 60.0,
            Self::Lod1Half30Hz => 1.0 / 30.0,
            Self::Lod2Quarter15Hz => 1.0 / 15.0,
        }
    }

    pub fn ik_enabled(self) -> bool {
        match self {
            Self::Lod0Full60Hz | Self::Lod1Half30Hz => true,
            Self::Lod2Quarter15Hz => false,
        }
    }
}

/// Select the 3-tier character LOD from camera-to-character distance in meters.
pub fn select_lod_tier(distance_m: f32) -> CharacterLodTier {
    let d = if distance_m.is_nan() {
        0.0
    } else if distance_m.is_infinite() {
        if distance_m.is_sign_positive() {
            1000.0
        } else {
            0.0
        }
    } else {
        distance_m.max(0.0)
    };

    if d < 25.0 {
        CharacterLodTier::Lod0Full60Hz
    } else if d < 60.0 {
        CharacterLodTier::Lod1Half30Hz
    } else {
        CharacterLodTier::Lod2Quarter15Hz
    }
}

/// Determine whether character `slot_idx` should step its animation solver on `frame_idx`,
/// staggered evenly across frames by `slot_idx % interval`.
#[cfg(test)]
pub fn should_step_frame(tier: CharacterLodTier, frame_idx: u64, slot_idx: usize) -> bool {
    let interval = tier.step_interval();
    if interval <= 1 {
        true
    } else {
        (frame_idx % interval) == ((slot_idx as u64) % interval)
    }
}

// ============================================================================
// 3. Live Player & NPC Character Runtime (PlayerCharacterSystem)
// ============================================================================

/// Scripted AI-free skinned character walker for arena showcase & LOD demonstration.
#[derive(Clone, Debug)]
pub struct NpcWalker {
    pub entity_id: u64,
    pub ctrl: SmartAnimController,
    pub position: Vec3,
    pub velocity: Vec3,
    pub yaw_rad: f32,
    pub prev_transform: [[f32; 4]; 4],
    pub cur_transform: [[f32; 4]; 4],
    pub cached_bone_matrices: Vec<[[f32; 4]; 4]>,
    pub cached_morph_weights: [f32; MAX_ARKIT_MORPHS],
    pub lod_tier: CharacterLodTier,
    pub lod_accum_s: f32,
    pub bones_dirty: bool,
    pub registered_on_gpu: bool,
    pub waypoints: Vec<Vec3>,
    pub waypoint_idx: usize,
    pub speed_mps: f32,
    pub material: RenderMaterialHandle,
}

impl NpcWalker {
    pub fn new(
        entity_id: u64,
        start_pos: Vec3,
        waypoints: Vec<Vec3>,
        speed_mps: f32,
        material: RenderMaterialHandle,
    ) -> Self {
        let mut ctrl = SmartAnimController::from_preset("synthetic_coliseum_rig");
        let mut sa_cfg = ctrl.config().clone();
        sa_cfg.held_item = None;
        ctrl.apply_config(sa_cfg);

        let pos = sanitize_vec3(start_pos);
        let rest_poses = ctrl.skeleton().rest_poses();
        let cached_bone_matrices = ctrl.skeleton().compute_skin_matrices_gpu(&rest_poses);
        let xform = Mat4::from_translation(pos).to_cols_array_2d();

        Self {
            entity_id,
            ctrl,
            position: pos,
            velocity: Vec3::ZERO,
            yaw_rad: 0.0,
            prev_transform: xform,
            cur_transform: xform,
            cached_bone_matrices,
            cached_morph_weights: [0.0; MAX_ARKIT_MORPHS],
            lod_tier: CharacterLodTier::Lod0Full60Hz,
            lod_accum_s: 0.0,
            bones_dirty: true,
            registered_on_gpu: false,
            waypoints,
            waypoint_idx: 0,
            speed_mps: sanitize_f32(speed_mps, 1.8).clamp(0.2, 8.0),
            material,
        }
    }

    pub fn with_initial_phase(mut self, initial_phase_s: f32) -> Self {
        let interval = self.lod_tier.interval_s();
        self.lod_accum_s = sanitize_f32(initial_phase_s, 0.0).rem_euclid(interval);
        self
    }

    fn step_walker(&mut self, camera_eye: Vec3, dt: f32, ground_y: f32) {
        self.prev_transform = self.cur_transform;

        if !self.waypoints.is_empty() {
            let target = sanitize_vec3(self.waypoints[self.waypoint_idx % self.waypoints.len()]);
            let to_target = Vec3::new(target.x - self.position.x, 0.0, target.z - self.position.z);
            let dist = to_target.length();
            if dist < 0.35 {
                self.waypoint_idx = (self.waypoint_idx + 1) % self.waypoints.len();
            } else {
                let dir = to_target / dist;
                let step_len = (self.speed_mps * dt).min(dist);
                self.velocity = dir * self.speed_mps;
                self.position += dir * step_len;
                self.position.y = ground_y;
                let target_yaw = dir.x.atan2(dir.z);
                let yaw_alpha = 1.0 - (-6.0 * dt).exp();
                self.yaw_rad = lerp_angle(self.yaw_rad, target_yaw, yaw_alpha);
            }
        }

        let xform =
            Mat4::from_translation(self.position) * Mat4::from_quat(Quat::from_rotation_y(self.yaw_rad));
        self.cur_transform = xform.to_cols_array_2d();

        let dist_to_cam = (self.position - sanitize_vec3(camera_eye)).length();
        let new_tier = select_lod_tier(dist_to_cam);
        if new_tier != self.lod_tier {
            self.lod_tier = new_tier;
            let mut sa_cfg = self.ctrl.config().clone();
            sa_cfg.foot_ik = new_tier.ik_enabled();
            sa_cfg.foot_locking = new_tier.ik_enabled();
            self.ctrl.apply_config(sa_cfg);
        }

        let interval = self.lod_tier.interval_s();
        self.lod_accum_s += dt;
        let mut steps = 0u32;
        while self.lod_accum_s >= interval && steps < 4 {
            self.lod_accum_s -= interval;
            let eff_dt = interval.clamp(1.0 / 240.0, 0.12);
            let ground = FlatGroundQuery { ground_y };
            let input = SmartAnimInput {
                world_pos: self.position,
                facing_yaw_rad: self.yaw_rad,
                desired_facing_yaw_rad: self.yaw_rad,
                velocity_world: self.velocity,
                desired_velocity_world: self.velocity,
                grounded: true,
                ..SmartAnimInput::default()
            };
            let out = self.ctrl.step(&input, &ground, eff_dt);
            self.cached_bone_matrices = out.gpu_pose.bone_matrices;
            self.cached_morph_weights = out.gpu_pose.morph_weights;
            self.bones_dirty = true;
            steps += 1;
        }
    }
}

/// Live player + optional NPC character runtime owning `PlayerController`, `SmartAnimController`,
/// `FullBodyFirstPersonRig`, `SimplePlayerWorld`, and GPU skinning state.
pub struct PlayerCharacterSystem {
    pub controller: PlayerController,
    pub anim: SmartAnimController,
    pub fp_rig: FullBodyFirstPersonRig,
    pub world: SimplePlayerWorld,
    pub view_mode: CameraViewMode,
    pub npcs: Vec<NpcWalker>,
    pub skinned_mesh: CookedSkinnedMeshRecord,
    #[allow(dead_code)]
    pub last_step: Option<PlayerStepOutput>,
    pub last_rig_out: Option<FirstPersonRigOutput>,
    player_entity_id: u64,
    player_prev_transform: [[f32; 4]; 4],
    player_cur_transform: [[f32; 4]; 4],
    player_bone_matrices: Vec<[[f32; 4]; 4]>,
    player_morph_weights: [f32; MAX_ARKIT_MORPHS],
    player_registered_on_gpu: bool,
    player_bones_dirty: bool,
    hero_mesh_asset: RenderMeshAsset,
    cube_mesh_asset: RenderMeshAsset,
    weapon_prev_transforms: HashMap<u64, [[f32; 4]; 4]>,
    weapon_cur_transforms: HashMap<u64, [[f32; 4]; 4]>,
    laser_prev_transform: [[f32; 4]; 4],
    laser_cur_transform: [[f32; 4]; 4],
    sim_accumulator_s: f32,
    pending_jump: bool,
    pending_reload: bool,
    sim_time_s: f64,
    sim_tick_count: u64,
    frame_idx: u64,
}

impl PlayerCharacterSystem {
    /// Construct the interactive full-body player character system with `synthetic_coliseum_rig`,
    /// `WeaponRigDef::default_carbine()`, and an arena world (floor + mantle crate + ladder + basin).
    pub fn new_interactive() -> Result<Self, String> {
        let mut anim = SmartAnimController::try_from_preset("synthetic_coliseum_rig")?;
        if anim.skeleton().joints.len() != 52 {
            return Err(format!(
                "synthetic_coliseum_rig loaded with {} joints, expected 52",
                anim.skeleton().joints.len()
            ));
        }
        let mut sa_cfg = anim.config().clone();
        sa_cfg.held_item = None;
        anim.apply_config(sa_cfg);

        let bp = try_build_skinned_mesh_for_preset("synthetic_coliseum_rig", anim.skeleton(), None)?;
        let skinned_mesh = CookedSkinnedMeshRecord::from_blueprint("synthetic_coliseum_rig", &bp);
        let hero_mesh_asset = skinned_mesh.to_render_mesh_asset(CHAR_HERO_MESH_HANDLE);
        let cube_mesh_asset = build_unit_cube_mesh(CHAR_CUBE_MESH_HANDLE);

        let rest_poses = anim.skeleton().rest_poses();
        let player_bone_matrices = anim.skeleton().compute_skin_matrices_gpu(&rest_poses);

        let world = SimplePlayerWorld {
            ground_y: 0.0,
            boxes: vec![
                // Waist-high mantle crate
                WorldBoxCollider {
                    min: Vec3::new(-3.2, 0.0, 3.8),
                    max: Vec3::new(-1.8, 1.05, 5.2),
                },
                // Low platform behind ladder
                WorldBoxCollider {
                    min: Vec3::new(2.8, 0.0, 4.2),
                    max: Vec3::new(4.8, 2.8, 6.0),
                },
            ],
            ladders: vec![LadderVolume {
                bottom: Vec3::new(3.8, 0.0, 4.15),
                top: Vec3::new(3.8, 2.8, 4.15),
                normal: Vec3::new(0.0, 0.0, -1.0),
                half_width: 0.45,
            }],
            water_y: None,
        };

        let controller = PlayerController::new(PlayerControllerConfig::default(), Vec3::ZERO);
        let fp_rig = FullBodyFirstPersonRig::new(WeaponRigDef::default_carbine());

        Ok(Self {
            controller,
            anim,
            fp_rig,
            world,
            view_mode: CameraViewMode::FirstPerson,
            npcs: Vec::new(),
            skinned_mesh,
            last_step: None,
            last_rig_out: None,
            player_entity_id: PLAYER_ENTITY_ID,
            player_prev_transform: identity_mat4_cols(),
            player_cur_transform: identity_mat4_cols(),
            player_bone_matrices,
            player_morph_weights: [0.0; MAX_ARKIT_MORPHS],
            player_registered_on_gpu: false,
            player_bones_dirty: true,
            hero_mesh_asset,
            cube_mesh_asset,
            weapon_prev_transforms: HashMap::new(),
            weapon_cur_transforms: HashMap::new(),
            laser_prev_transform: identity_mat4_cols(),
            laser_cur_transform: identity_mat4_cols(),
            sim_accumulator_s: 0.0,
            pending_jump: false,
            pending_reload: false,
            sim_time_s: 0.0,
            sim_tick_count: 0,
            frame_idx: 0,
        })
    }

    pub fn player_entity_id(&self) -> u64 {
        self.player_entity_id
    }

    #[cfg(test)]
    pub fn player_bone_matrices(&self) -> &[[[f32; 4]; 4]] {
        &self.player_bone_matrices
    }

    #[allow(dead_code)]
    pub fn sim_time_s(&self) -> f64 {
        self.sim_time_s
    }

    #[allow(dead_code)]
    pub fn sim_tick_count(&self) -> u64 {
        self.sim_tick_count
    }

    pub fn set_view_mode(&mut self, mode: CameraViewMode) {
        self.view_mode = mode;
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn toggle_view_mode(&mut self) {
        self.view_mode = match self.view_mode {
            CameraViewMode::FirstPerson => CameraViewMode::ThirdPerson {
                shoulder_sign: 1.0,
                distance_m: 3.0,
            },
            CameraViewMode::ThirdPerson { .. } => CameraViewMode::FirstPerson,
        };
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn clear_gpu_registrations(&mut self) {
        self.player_registered_on_gpu = false;
        self.player_bones_dirty = true;
        for npc in &mut self.npcs {
            npc.registered_on_gpu = false;
            npc.bones_dirty = true;
        }
    }

    pub fn add_npc_walker(
        &mut self,
        start_pos: Vec3,
        waypoints: Vec<Vec3>,
        speed_mps: f32,
        material: RenderMaterialHandle,
    ) {
        let slot_idx = self.npcs.len();
        let entity_id = NPC_BASE_ENTITY_ID + slot_idx as u64;
        let initial_phase = slot_idx as f32 * 0.011;
        self.npcs.push(
            NpcWalker::new(entity_id, start_pos, waypoints, speed_mps, material)
                .with_initial_phase(initial_phase),
        );
    }

    /// Fixed-step simulation tick advancing the player controller, 52-bone animation solver,
    /// full-body FP/TP weapon rig, weapon sub-mesh motion history (`prev_transform`), and any NPC walkers.
    pub fn step_fixed_tick(
        &mut self,
        ctrl_input: &PlayerControlInput,
        fp_input: &FirstPersonRigInput,
        fixed_dt: f32,
    ) {
        let dt = sanitize_f32(fixed_dt, FIXED_SIM_DT_S).clamp(1.0 / 240.0, 0.1);

        // Preserve previous transforms for TAA/motion vectors.
        self.player_prev_transform = self.player_cur_transform;
        for (&id, &xf) in &self.weapon_cur_transforms {
            self.weapon_prev_transforms.insert(id, xf);
        }
        self.laser_prev_transform = self.laser_cur_transform;

        // 1. Step locomotion controller against analytical arena world.
        let step_out = self.controller.step(ctrl_input, &self.world, dt);

        // 2. Step 52-bone SmartAnimController.
        let sa_input = step_out.to_smart_anim_input(fp_input.aiming, fp_input.firing);
        let ground = FlatGroundQuery {
            ground_y: self.world.ground_y,
        };
        let mut anim_out = self.anim.step(&sa_input, &ground, dt);

        let root_xform = Mat4::from_translation(sanitize_vec3(step_out.position))
            * Mat4::from_quat(Quat::from_rotation_y(wrap_angle(step_out.yaw_rad)));

        // 3. Step FullBodyFirstPersonRig (shared 52-bone skeleton for FP and TP).
        let horiz_speed = Vec3::new(step_out.velocity.x, 0.0, step_out.velocity.z).length();
        let eff_fp = FirstPersonRigInput {
            world_pos: step_out.position,
            facing_yaw_rad: step_out.yaw_rad,
            pitch_rad: step_out.pitch_rad,
            lean: step_out.lean,
            aiming: fp_input.aiming,
            firing: fp_input.firing,
            reload_pressed: fp_input.reload_pressed,
            mag_check_held: fp_input.mag_check_held,
            hold_breath: fp_input.hold_breath,
            light_enabled: fp_input.light_enabled,
            laser_enabled: fp_input.laser_enabled,
            lowered: fp_input.lowered || step_out.weapon_lowered,
            move_speed_mps: horiz_speed,
            view_mode: self.view_mode,
        };
        let rig_out = self.fp_rig.step(
            dt,
            &eff_fp,
            self.anim.skeleton(),
            &anim_out.world_matrices,
            root_xform,
        );

        // 4. Apply head hide (FP only) + two-hand arm IK onto the shared skeleton and recompute skin palette.
        self.fp_rig.apply_to_skeleton(
            self.anim.skeleton(),
            root_xform,
            &rig_out,
            &mut anim_out.poses,
        );
        self.player_bone_matrices = self.anim.skeleton().compute_skin_matrices_gpu(&anim_out.poses);
        self.player_morph_weights = anim_out.gpu_pose.morph_weights;
        self.player_cur_transform = root_xform.to_cols_array_2d();
        self.player_bones_dirty = true;

        // 5. Compute carbine sub-mesh transforms strictly from WeaponRigDef sockets.
        let parts = build_carbine_part_transforms(&rig_out, self.fp_rig.weapon());
        for (id, xf, _) in parts {
            self.weapon_prev_transforms.entry(id).or_insert(xf);
            self.weapon_cur_transforms.insert(id, xf);
        }

        // 6. Compute laser beam bar transform strictly from mounted_laser socket & barrel_dir_world.
        if let Some(laser_xf) = build_laser_beam_transform(&rig_out) {
            if self.frame_idx == 0 {
                self.laser_prev_transform = laser_xf;
            }
            self.laser_cur_transform = laser_xf;
        }

        // 7. Step NPC walkers with time-based 3-tier distance LOD relative to active camera eye.
        let cam_eye = rig_out.camera.eye_world;
        for npc in &mut self.npcs {
            npc.step_walker(cam_eye, dt, self.world.ground_y);
        }

        self.last_step = Some(step_out);
        self.last_rig_out = Some(rig_out);
        self.sim_time_s += dt as f64;
        self.sim_tick_count = self.sim_tick_count.wrapping_add(1);
        self.frame_idx = self.frame_idx.wrapping_add(1);
    }

    /// Wall-clock fixed-step accumulator wrapper: clamps `frame_dt` to `0.0..=0.1` s,
    /// steps `step_fixed_tick` in exact `FIXED_SIM_DT_S` (1/60 s) increments, and returns the
    /// number of simulation ticks executed.
    pub fn step_accumulated(
        &mut self,
        ctrl_input: &PlayerControlInput,
        fp_input: &FirstPersonRigInput,
        frame_dt: f32,
    ) -> u32 {
        let clamped_dt = sanitize_f32(frame_dt, 0.0).clamp(0.0, 0.1);
        self.sim_accumulator_s += clamped_dt;
        // One-frame edges (jump, reload) are latched until a tick consumes them, so a press
        // on a frame that runs zero ticks is not lost and one that runs two is not repeated.
        self.pending_jump |= ctrl_input.jump_pressed;
        self.pending_reload |= fp_input.reload_pressed;
        let mut ticks = 0u32;
        while self.sim_accumulator_s >= FIXED_SIM_DT_S {
            let mut tick_ctrl = *ctrl_input;
            tick_ctrl.jump_pressed = self.pending_jump;
            let mut tick_fp = *fp_input;
            tick_fp.reload_pressed = self.pending_reload;
            self.step_fixed_tick(&tick_ctrl, &tick_fp, FIXED_SIM_DT_S);
            self.pending_jump = false;
            self.pending_reload = false;
            self.sim_accumulator_s -= FIXED_SIM_DT_S;
            ticks += 1;
        }
        ticks
    }

    /// Advance the player controller, 52-bone animation solver, full-body FP/TP weapon rig,
    /// weapon sub-mesh motion history (`prev_transform`), and any NPC walkers for a single fixed dt.
    #[cfg(test)]
    pub fn step_player(
        &mut self,
        ctrl_input: &PlayerControlInput,
        fp_input: &FirstPersonRigInput,
        dt: f32,
    ) {
        self.step_fixed_tick(ctrl_input, fp_input, dt);
    }

    /// Append character meshes, materials, skinned player + NPC entities (with `prev_transform`
    /// and `cast_shadows: true`), carbine sub-meshes, barrel-aligned spotlight & laser beam,
    /// and updated camera onto `snapshot`.
    pub fn augment_snapshot(&self, snapshot: &mut RenderSceneSnapshot) {
        if !snapshot.meshes.iter().any(|m| m.handle == CHAR_CUBE_MESH_HANDLE) {
            snapshot.meshes.push(self.cube_mesh_asset.clone());
        }
        if !snapshot.meshes.iter().any(|m| m.handle == CHAR_HERO_MESH_HANDLE) {
            snapshot.meshes.push(self.hero_mesh_asset.clone());
        }

        for mat in build_character_materials() {
            if !snapshot.materials.iter().any(|m| m.handle == mat.handle) {
                snapshot.materials.push(mat);
            }
        }

        let generation = snapshot.scene_generation.max(self.frame_idx.max(1));

        // 1. Player 52-bone full-body skinned entity (kept rendered in both FP and TP).
        snapshot.entities.push(RenderEntityDesc {
            id: self.player_entity_id(),
            transform: self.player_cur_transform,
            prev_transform: Some(self.player_prev_transform),
            mesh: CHAR_HERO_MESH_HANDLE,
            material: CHAR_MAT_HERO,
            visible: true,
            cast_shadows: true,
            generation,
        });

        // 2. Carbine sub-meshes, barrel-aligned spotlight, emissive red laser beam, and camera.
        if let Some(rig_out) = self.last_rig_out {
            let def = self.fp_rig.weapon();
            let parts = build_carbine_part_transforms(&rig_out, def);
            for (id, xf, mat) in parts {
                let prev = self.weapon_prev_transforms.get(&id).copied().unwrap_or(xf);
                let casts_shadow = mat != CHAR_MAT_MUZZLE_FLASH && mat != CHAR_MAT_LASER_RED;
                snapshot.entities.push(RenderEntityDesc {
                    id,
                    transform: xf,
                    prev_transform: Some(prev),
                    mesh: CHAR_CUBE_MESH_HANDLE,
                    material: mat,
                    visible: true,
                    cast_shadows: casts_shadow,
                    generation,
                });
            }

            // Real spotlight strictly at mounted_light.origin_world aimed along mounted_light.direction_world.
            if rig_out.mounted_light.enabled {
                let origin = sanitize_vec3(rig_out.mounted_light.origin_world);
                let dir = sanitize_vec3(rig_out.mounted_light.direction_world)
                    .try_normalize()
                    .unwrap_or(Vec3::Z);
                let cone_deg = sanitize_f32(def.mounted_light_cone_deg, 34.0).clamp(5.0, 120.0);
                let range_m = sanitize_f32(def.mounted_light_range_m, 42.0).clamp(1.0, 200.0);
                snapshot.point_lights.push(PointLight::spot(
                    origin.to_array(),
                    dir.to_array(),
                    cone_deg,
                    [1.0, 0.96, 0.88],
                    55.0,
                    range_m,
                    false,
                ));
            }

            // Emissive red laser beam bar mesh strictly from mounted_laser.origin_world along mounted_laser.direction_world.
            if rig_out.mounted_laser.enabled {
                if let Some(laser_xf) = build_laser_beam_transform(&rig_out) {
                    snapshot.entities.push(RenderEntityDesc {
                        id: LASER_BEAM_ENTITY_ID,
                        transform: laser_xf,
                        prev_transform: Some(self.laser_prev_transform),
                        mesh: CHAR_CUBE_MESH_HANDLE,
                        material: CHAR_MAT_LASER_RED,
                        visible: true,
                        cast_shadows: false,
                        generation,
                    });
                }
            }

            let znear = if rig_out.camera.hide_head_mesh {
                0.04
            } else {
                0.10
            };
            snapshot.camera = Some(RenderCameraDef {
                eye: sanitize_vec3(rig_out.camera.eye_world).to_array(),
                target: sanitize_vec3(rig_out.camera.target_world).to_array(),
                up: sanitize_vec3(rig_out.camera.up_world)
                    .try_normalize()
                    .unwrap_or(Vec3::Y)
                    .to_array(),
                fovy_deg: sanitize_f32(rig_out.camera.world_fov_deg, 75.0).clamp(20.0, 120.0),
                znear,
                zfar: 500.0,
            });
        }

        // 3. NPC skinned entities with prev_transform and cast_shadows: true.
        for npc in &self.npcs {
            snapshot.entities.push(RenderEntityDesc {
                id: npc.entity_id,
                transform: npc.cur_transform,
                prev_transform: Some(npc.prev_transform),
                mesh: CHAR_HERO_MESH_HANDLE,
                material: npc.material,
                visible: true,
                cast_shadows: true,
                generation,
            });
        }

        // 4. Arena traversal props (mantle crate, climbable ladder, water basin visual).
        append_arena_props(&self.world, &mut snapshot.entities, generation);
    }

    /// Register any unregistered skinned entities on GPU and upload per-frame bone matrices
    /// and 52 ARKit morph weights only when dirty (or on initial registration).
    pub fn upload_gpu_skinning(&mut self, renderer: &mut Renderer) -> Result<(), String> {
        let mut player_needs_upload = self.player_bones_dirty;
        if !self.player_registered_on_gpu {
            let desc = self.skinned_mesh.to_skinned_mesh_desc(self.player_entity_id);
            renderer.register_skinned_mesh(&desc).map_err(|e| {
                format!(
                    "register_skinned_mesh (player '{}') failed: {e}",
                    self.skinned_mesh.name
                )
            })?;
            self.player_registered_on_gpu = true;
            player_needs_upload = true;
        }
        if player_needs_upload {
            renderer
                .upload_skinning_frame_slices(
                    self.player_entity_id,
                    &self.player_bone_matrices,
                    &self.player_morph_weights,
                )
                .map_err(|e| format!("upload_skinning_frame_slices (player) failed: {e}"))?;
            self.player_bones_dirty = false;
        }

        for npc in &mut self.npcs {
            let mut npc_needs_upload = npc.bones_dirty;
            if !npc.registered_on_gpu {
                let desc = self.skinned_mesh.to_skinned_mesh_desc(npc.entity_id);
                renderer
                    .register_skinned_mesh(&desc)
                    .map_err(|e| format!("register_skinned_mesh (npc {}) failed: {e}", npc.entity_id))?;
                npc.registered_on_gpu = true;
                npc_needs_upload = true;
            }
            if npc_needs_upload {
                renderer
                    .upload_skinning_frame_slices(
                        npc.entity_id,
                        &npc.cached_bone_matrices,
                        &npc.cached_morph_weights,
                    )
                    .map_err(|e| {
                        format!("upload_skinning_frame_slices (npc {}) failed: {e}", npc.entity_id)
                    })?;
                npc.bones_dirty = false;
            }
        }

        Ok(())
    }
}

fn entity_world_mat(ent: &UnifiedEntity) -> Mat4 {
    let wm = Mat4::from_cols_array_2d(&ent.world_matrix);
    if wm.is_finite() && ent.world_matrix != identity_mat4_cols() {
        wm
    } else {
        let lm = ent.transform.local_matrix();
        if lm.is_finite() {
            lm
        } else {
            Mat4::IDENTITY
        }
    }
}

struct SceneAnimatedCharacter {
    entity_id: EntityId,
    mesh_handle: RenderMeshHandle,
    mesh_asset: RenderMeshAsset,
    skinned_mesh: CookedSkinnedMeshRecord,
    /// Procedural controller; `None` for characters driven by an authored animation graph
    /// (their pose comes from the shared [`AnimRuntime`]).
    ctrl: Option<SmartAnimController>,
    prev_transform: [[f32; 4]; 4],
    cur_transform: [[f32; 4]; 4],
    prev_pos: Vec3,
    since_move_s: f32,
    last_vel: Vec3,
    yaw_rad: f32,
    cached_bone_matrices: Vec<[[f32; 4]; 4]>,
    cached_morph_weights: [f32; MAX_ARKIT_MORPHS],
    bones_dirty: bool,
    registered_on_gpu: bool,
    /// A jiggle rig is installed on this character (inside its controller or graph instance).
    has_jiggle: bool,
}

/// Live GPU-skinned animation driver for all `UnifiedEntity` instances in a `UnifiedScene`
/// that carry an enabled `SmartAnimComponent`.
pub struct SceneAnimatedCharacterSystem {
    characters: Vec<SceneAnimatedCharacter>,
    anim_rt: AnimRuntime,
    sim_accumulator_s: f32,
    sim_time_s: f64,
    sim_tick_count: u64,
    /// Jiggle components that failed to load (parse, bone count, chain parentage). The character
    /// still plays without secondary motion.
    jiggle_diagnostics: Vec<(EntityId, String, JiggleReport)>,
    /// Global simulation speed for the procedural characters and their jiggle (0 pauses).
    time_scale: f32,
}

fn anim_entry_name(n: &str) -> String {
    format!(
        "anim/{}",
        Path::new(n).file_name().and_then(|f| f.to_str()).unwrap_or(n)
    )
}

impl SceneAnimatedCharacterSystem {
    /// Discover every entity in `scene` with an enabled `SmartAnimComponent`, build its
    /// `SmartAnimController` and skinned mesh via fallible preset constructors, and cache its
    /// `RenderMeshAsset` once.
    #[cfg(test)]
    pub fn from_scene(scene: &UnifiedScene) -> Result<Self, String> {
        Self::from_scene_with_assets(scene, None)
    }

    /// Like [`Self::from_scene`], and builds characters that name an authored glTF model and
    /// animation graph (`SmartAnimComponent::anim_model` / `anim_graph`) from the cooked
    /// `anim/` entries of the pak (`assets`: entry name to bytes).
    pub fn from_scene_with_assets(scene: &UnifiedScene, assets: Option<&BTreeMap<String, Vec<u8>>>) -> Result<Self, String> {
        let mut characters = Vec::new();
        let mut jiggle_diagnostics: Vec<(EntityId, String, JiggleReport)> = Vec::new();
        let load_jiggle_asset = |n: &str| -> Option<String> {
            let bytes = assets?.get(&anim_entry_name(n))?;
            String::from_utf8(bytes.clone()).ok()
        };
        let anim_rt = AnimRuntime::new();
        for ent in scene.entities.values() {
            let Some(sa) = ent.smart_anim.as_ref().filter(|sa| sa.enabled) else {
                continue;
            };
            if let Some(model) = &sa.anim_model {
                let entry = |n: &str| format!("anim/{}", Path::new(n).file_name().and_then(|f| f.to_str()).unwrap_or(n));
                let graph_name = sa.anim_graph.as_deref().ok_or_else(|| format!("scene entity {} ('{}') names anim_model '{model}' but no anim_graph", ent.id.0, ent.name))?;
                let missing = |n: &str| format!("scene entity {} ('{}') needs pak entry '{}' (cook the project with its animation assets)", ent.id.0, ent.name, entry(n));
                let a = assets.ok_or_else(|| missing(model))?;
                let glb = a.get(&entry(model)).ok_or_else(|| missing(model))?;
                let graph_bytes = a.get(&entry(graph_name)).ok_or_else(|| missing(graph_name))?;
                let graph_json = std::str::from_utf8(graph_bytes).map_err(|e| format!("animation graph '{graph_name}' is not UTF-8: {e}"))?;
                let resolve = |uri: &str| a.get(&entry(uri)).cloned();
                let ch = AuthoredCharacter::load(&ent.name, glb, graph_json, &resolve)?;
                let bp = ch.mesh.as_ref().ok_or_else(|| format!("scene entity {} ('{}'): model '{model}' has no skinned mesh", ent.id.0, ent.name))?;
                let skinned_mesh = CookedSkinnedMeshRecord::from_blueprint(&ent.name, bp);
                let mesh_handle = RenderMeshHandle(SCENE_SKINNED_MESH_HANDLE_BASE + characters.len() as u32);
                let mesh_asset = skinned_mesh.to_render_mesh_asset(mesh_handle);
                let world_mat = entity_world_mat(ent);
                let (_, rot, pos) = world_mat.to_scale_rotation_translation();
                let pos = sanitize_vec3(pos);
                let fwd = sanitize_quat(rot) * Vec3::Z;
                let cur_transform = world_mat.to_cols_array_2d();
                anim_rt.add_actor(ent.id, ch.graph.clone(), sa.root_motion);
                let mut has_jiggle = false;
                if let Some(j) = ent.jiggle.as_ref().filter(|j| j.enabled) {
                    match JiggleRig::from_component(j, &ch.skeleton, &load_jiggle_asset) {
                        Ok(rig) => has_jiggle = anim_rt.set_jiggle(ent.id, Some(rig)),
                        Err(rep) => jiggle_diagnostics.push((ent.id, ent.name.clone(), rep)),
                    }
                }
                let cached_bone_matrices = anim_rt.skin_matrices(ent.id).unwrap_or_default();
                characters.push(SceneAnimatedCharacter {
                    entity_id: ent.id,
                    mesh_handle,
                    mesh_asset,
                    skinned_mesh,
                    ctrl: None,
                    prev_transform: cur_transform,
                    cur_transform,
                    prev_pos: pos,
                    since_move_s: 0.0,
                    last_vel: Vec3::ZERO,
                    yaw_rad: wrap_angle(fwd.x.atan2(fwd.z)),
                    cached_bone_matrices,
                    cached_morph_weights: [0.0; MAX_ARKIT_MORPHS],
                    bones_dirty: true,
                    registered_on_gpu: false,
                    has_jiggle,
                });
                continue;
            }
            let mut ctrl = SmartAnimController::try_from_preset(&sa.preset).map_err(|e| {
                format!(
                    "scene entity {} ('{}') smart_anim preset '{}': {e}",
                    ent.id.0, ent.name, sa.preset
                )
            })?;
            let bp = try_build_skinned_mesh_for_preset(&sa.preset, ctrl.skeleton(), None).map_err(
                |e| {
                    format!(
                        "scene entity {} ('{}') skinned mesh preset '{}': {e}",
                        ent.id.0, ent.name, sa.preset
                    )
                },
            )?;
            let skinned_mesh = CookedSkinnedMeshRecord::from_blueprint(&sa.preset, &bp);
            let mesh_handle =
                RenderMeshHandle(SCENE_SKINNED_MESH_HANDLE_BASE + characters.len() as u32);
            let mesh_asset = skinned_mesh.to_render_mesh_asset(mesh_handle);

            let mut has_jiggle = false;
            if let Some(j) = ent.jiggle.as_ref().filter(|j| j.enabled) {
                match JiggleRig::from_component(j, ctrl.skeleton(), &load_jiggle_asset) {
                    Ok(rig) => has_jiggle = ctrl.set_jiggle(Some(rig)),
                    Err(rep) => jiggle_diagnostics.push((ent.id, ent.name.clone(), rep)),
                }
            }
            let rest_poses = ctrl.skeleton().rest_poses();
            let cached_bone_matrices = ctrl.skeleton().compute_skin_matrices_gpu(&rest_poses);

            let world_mat = entity_world_mat(ent);
            let (_, rot, pos) = world_mat.to_scale_rotation_translation();
            let pos = sanitize_vec3(pos);
            let fwd = sanitize_quat(rot) * Vec3::Z;
            let yaw_rad = wrap_angle(fwd.x.atan2(fwd.z));
            let cur_transform = world_mat.to_cols_array_2d();

            characters.push(SceneAnimatedCharacter {
                entity_id: ent.id,
                mesh_handle,
                mesh_asset,
                skinned_mesh,
                ctrl: Some(ctrl),
                prev_transform: cur_transform,
                cur_transform,
                prev_pos: pos,
                since_move_s: 0.0,
                last_vel: Vec3::ZERO,
                yaw_rad,
                cached_bone_matrices,
                cached_morph_weights: [0.0; MAX_ARKIT_MORPHS],
                bones_dirty: true,
                registered_on_gpu: false,
                has_jiggle,
            });
        }

        for (id, name, report) in &jiggle_diagnostics {
            for d in &report.diagnostics {
                eprintln!(
                    "jiggle: entity {} ('{name}') {} {}: {}",
                    id.0,
                    d.code,
                    d.span.as_deref().unwrap_or("-"),
                    d.message
                );
            }
        }
        Ok(Self {
            characters,
            anim_rt,
            sim_accumulator_s: 0.0,
            sim_time_s: 0.0,
            sim_tick_count: 0,
            jiggle_diagnostics,
            time_scale: 1.0,
        })
    }

    /// Jiggle components that could not be installed, with their structured diagnostics.
    #[allow(dead_code)]
    pub fn jiggle_diagnostics(&self) -> &[(EntityId, String, JiggleReport)] {
        &self.jiggle_diagnostics
    }

    /// Global time dilation for the characters (1 = real time, 0 = paused).
    #[allow(dead_code)]
    pub fn set_time_scale(&mut self, scale: f32) {
        self.time_scale = sanitize_f32(scale, 1.0).clamp(0.0, 16.0);
    }

    /// Feed every jiggle rig its world inputs for this frame: the weather wind at the character
    /// (`wind_at` returns `None` when no weather applies, so the document's wind is used) and the
    /// distance to the camera for the chains' LOD cut-off. Call once per rendered frame.
    pub fn set_jiggle_world(&mut self, camera_pos: Vec3, wind_at: &dyn Fn(Vec3) -> Option<Vec3>) {
        for ch in &mut self.characters {
            if !ch.has_jiggle {
                continue;
            }
            let env = JiggleEnv {
                wind: wind_at(ch.prev_pos).map(|w| w.to_array()),
                viewer_distance: ch.prev_pos.distance(camera_pos),
            };
            match ch.ctrl.as_mut() {
                Some(ctrl) => {
                    if let Some(rig) = ctrl.jiggle_mut() {
                        rig.env = env;
                    }
                }
                None => self.anim_rt.set_jiggle_env(ch.entity_id, env),
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.characters.is_empty()
    }

    /// Handle gameplay uses to drive authored characters (parameters, montages, warp targets).
    #[allow(dead_code)]
    pub fn anim_runtime(&self) -> &AnimRuntime {
        &self.anim_rt
    }

    /// Register the authored-animation system in the simulation so the graphs are evaluated in
    /// the fixed tick (`SystemPhase::PostPhysics`). No-op when the scene has no authored actors.
    pub fn register_systems(&self, gameplay: &mut aether_core::script_api::GameplayRuntime) -> Result<(), String> {
        if self.anim_rt.actor_count() == 0 {
            return Ok(());
        }
        self.anim_rt.register(gameplay)
    }

    #[allow(dead_code)]
    pub fn character_count(&self) -> usize {
        self.characters.len()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn clear_gpu_registrations(&mut self) {
        for ch in &mut self.characters {
            ch.registered_on_gpu = false;
            ch.bones_dirty = true;
        }
    }

    #[allow(dead_code)]
    pub fn bone_matrices(&self, entity_id: EntityId) -> Option<&[[[f32; 4]; 4]]> {
        self.characters
            .iter()
            .find(|c| c.entity_id == entity_id)
            .map(|c| c.cached_bone_matrices.as_slice())
    }

    #[allow(dead_code)]
    pub fn sim_time_s(&self) -> f64 {
        self.sim_time_s
    }

    #[allow(dead_code)]
    pub fn sim_tick_count(&self) -> u64 {
        self.sim_tick_count
    }

    pub fn step_fixed_tick(&mut self, scene: &UnifiedScene, fixed_dt: f32) {
        let dt = sanitize_f32(fixed_dt, FIXED_SIM_DT_S).clamp(1.0 / 240.0, 0.1);
        for ch in &mut self.characters {
            let Some(ent) = scene.entities.get(&ch.entity_id) else {
                continue;
            };
            if !ent.smart_anim.as_ref().is_some_and(|sa| sa.enabled) {
                continue;
            }
            ch.prev_transform = ch.cur_transform;
            let world_mat = entity_world_mat(ent);
            let (_, rot, pos) = world_mat.to_scale_rotation_translation();
            let pos = sanitize_vec3(pos);
            // The scene runtime moves entities per rendered frame, not per sim tick, so measure
            // velocity over the time since the position last changed instead of per tick.
            ch.since_move_s += dt;
            let moved = (pos - ch.prev_pos).length_squared() > 1.0e-12;
            let vel = if moved {
                let v = sanitize_vec3((pos - ch.prev_pos) / ch.since_move_s.max(dt));
                ch.last_vel = v;
                ch.since_move_s = 0.0;
                v
            } else if ch.since_move_s < 0.25 {
                ch.last_vel
            } else {
                ch.last_vel = Vec3::ZERO;
                Vec3::ZERO
            };
            let horiz_speed_sq = vel.x * vel.x + vel.z * vel.z;
            let target_yaw = if horiz_speed_sq > 0.0025 {
                wrap_angle(vel.x.atan2(vel.z))
            } else {
                let fwd = sanitize_quat(rot) * Vec3::Z;
                wrap_angle(fwd.x.atan2(fwd.z))
            };
            let yaw_alpha = 1.0 - (-8.0 * dt).exp();
            let yaw_rad = lerp_angle(ch.yaw_rad, target_yaw, yaw_alpha);

            let ground = FlatGroundQuery { ground_y: pos.y };
            let input = SmartAnimInput {
                world_pos: pos,
                facing_yaw_rad: yaw_rad,
                desired_facing_yaw_rad: target_yaw,
                velocity_world: vel,
                desired_velocity_world: vel,
                grounded: true,
                ..SmartAnimInput::default()
            };
            if let Some(ctrl) = ch.ctrl.as_mut() {
                let out = ctrl.step(&input, &ground, dt);
                ch.cached_bone_matrices = out.gpu_pose.bone_matrices;
                ch.cached_morph_weights = out.gpu_pose.morph_weights;
            } else if let (Some(m), Some(w)) = (self.anim_rt.skin_matrices(ch.entity_id), self.anim_rt.morph_weights(ch.entity_id)) {
                ch.cached_bone_matrices = m;
                ch.cached_morph_weights = w;
            }
            ch.cur_transform = world_mat.to_cols_array_2d();
            ch.prev_pos = pos;
            ch.yaw_rad = yaw_rad;
            ch.bones_dirty = true;
        }
        self.sim_time_s += dt as f64;
        self.sim_tick_count = self.sim_tick_count.wrapping_add(1);
    }

    pub fn step_accumulated(&mut self, scene: &UnifiedScene, frame_dt: f32) -> u32 {
        let clamped_dt = sanitize_f32(frame_dt, 0.0).clamp(0.0, 0.1) * self.time_scale;
        self.sim_accumulator_s += clamped_dt;
        let mut ticks = 0u32;
        while self.sim_accumulator_s >= FIXED_SIM_DT_S {
            self.step_fixed_tick(scene, FIXED_SIM_DT_S);
            self.sim_accumulator_s -= FIXED_SIM_DT_S;
            ticks += 1;
        }
        ticks
    }

    pub fn augment_snapshot(&self, snapshot: &mut RenderSceneSnapshot) {
        if self.characters.is_empty() {
            return;
        }
        if !snapshot.materials.iter().any(|m| m.handle == CHAR_MAT_HERO) {
            snapshot.materials.push(make_material(
                CHAR_MAT_HERO,
                [0.24, 0.26, 0.29, 1.0],
                [0.0; 3],
                0.15,
                0.48,
            ));
        }

        let generation = snapshot.scene_generation.max(self.sim_tick_count.max(1));
        for ch in &self.characters {
            if !snapshot.meshes.iter().any(|m| m.handle == ch.mesh_handle) {
                snapshot.meshes.push(ch.mesh_asset.clone());
            }
            if let Some(ent_desc) = snapshot
                .entities
                .iter_mut()
                .find(|e| e.id == ch.entity_id.0)
            {
                ent_desc.mesh = ch.mesh_handle;
                ent_desc.transform = ch.cur_transform;
                ent_desc.prev_transform = Some(ch.prev_transform);
                ent_desc.cast_shadows = true;
                ent_desc.visible = true;
            } else {
                snapshot.entities.push(RenderEntityDesc {
                    id: ch.entity_id.0,
                    transform: ch.cur_transform,
                    prev_transform: Some(ch.prev_transform),
                    mesh: ch.mesh_handle,
                    material: CHAR_MAT_HERO,
                    visible: true,
                    cast_shadows: true,
                    generation,
                });
            }
        }
    }

    pub fn upload_gpu_skinning(&mut self, renderer: &mut Renderer) -> Result<(), String> {
        for ch in &mut self.characters {
            let mut needs_upload = ch.bones_dirty;
            if !ch.registered_on_gpu {
                let desc = ch.skinned_mesh.to_skinned_mesh_desc(ch.entity_id.0);
                renderer.register_skinned_mesh(&desc).map_err(|e| {
                    format!(
                        "register_skinned_mesh (scene entity {}) failed: {e}",
                        ch.entity_id.0
                    )
                })?;
                ch.registered_on_gpu = true;
                needs_upload = true;
            }
            if needs_upload {
                renderer
                    .upload_skinning_frame_slices(
                        ch.entity_id.0,
                        &ch.cached_bone_matrices,
                        &ch.cached_morph_weights,
                    )
                    .map_err(|e| {
                        format!(
                            "upload_skinning_frame_slices (scene entity {}) failed: {e}",
                            ch.entity_id.0
                        )
                    })?;
                ch.bones_dirty = false;
            }
        }
        Ok(())
    }
}

/// Build carbine visual parts strictly from `FirstPersonRigOutput` weapon transform and
/// `WeaponRigDef` socket offsets (`muzzle`, `right_light_rail`, `top_laser_rail`, `magazine`, `optic_rail`).
///
/// In First-Person (`camera.hide_head_mesh`), applies `weapon_fov_deg` near-field scaling
/// so the carbine never clips the near plane (`znear = 0.04`).
fn build_carbine_part_transforms(
    rig_out: &FirstPersonRigOutput,
    def: &WeaponRigDef,
) -> Vec<(u64, [[f32; 4]; 4], RenderMaterialHandle)> {
    let w_pos = sanitize_vec3(rig_out.weapon_world_pos);
    let w_rot = sanitize_quat(rig_out.weapon_world_rot);

    // Apply separate weapon_fov_deg scaling to near-field weapon geometry in FP mode.
    let fp_scale = if rig_out.camera.hide_head_mesh {
        let wf = sanitize_f32(rig_out.camera.weapon_fov_deg, 58.0)
            .clamp(20.0, 120.0)
            .to_radians();
        let wdf = sanitize_f32(rig_out.camera.world_fov_deg, 75.0)
            .clamp(20.0, 130.0)
            .to_radians();
        ((wf * 0.5).tan() / (wdf * 0.5).tan().max(1.0e-4)).clamp(0.72, 1.0)
    } else {
        1.0
    };

    let breech = Vec3::from_array(def.breech_local);
    let muzzle = Vec3::from_array(def.muzzle_local);
    let optic = Vec3::from_array(def.optic_rail_local);
    let barrel_mid = (breech + muzzle) * 0.5;
    let barrel_len = (muzzle - breech).length().max(0.20);
    let handguard_mid = breech.lerp(muzzle, 0.50);

    let mag_drop_y = match rig_out.action_state {
        WeaponActionState::TacticalReload { progress }
        | WeaponActionState::EmptyReload { progress } => {
            -0.18 * (sanitize_f32(progress, 0.0).clamp(0.0, 1.0) * PI).sin()
        }
        _ => 0.0,
    };
    let mag_pos = Vec3::from_array(def.magazine_local) + Vec3::new(0.0, mag_drop_y, 0.0);

    let mut specs: Vec<([f32; 3], Vec3, Quat, RenderMaterialHandle)> = vec![
        // 0: Receiver
        ([0.052, 0.082, 0.30], Vec3::new(0.0, 0.0, 0.02), Quat::IDENTITY, CHAR_MAT_GUNMETAL),
        // 1: Barrel (strictly breech -> muzzle)
        ([0.022, 0.022, barrel_len], barrel_mid, Quat::IDENTITY, CHAR_MAT_GUNMETAL),
        // 2: Handguard
        ([0.046, 0.050, barrel_len * 0.52], handguard_mid, Quat::IDENTITY, CHAR_MAT_ACCENT),
        // 3: Stock
        ([0.044, 0.102, 0.24], Vec3::new(0.0, -0.012, -0.24), Quat::IDENTITY, CHAR_MAT_ACCENT),
        // 4: Magazine (strictly at magazine_local / mag_well, drops along -Y during reload)
        (
            [0.032, 0.145, 0.062],
            mag_pos,
            Quat::from_rotation_x(0.16),
            CHAR_MAT_GUNMETAL,
        ),
        // 5: Hollow reflex optic — bottom rail mount
        (
            [0.036, 0.006, 0.095],
            optic + Vec3::new(0.0, -0.018, 0.0),
            Quat::IDENTITY,
            CHAR_MAT_ACCENT,
        ),
        // 6: Rail light housing (strictly at right_light_rail_local)
        (
            [0.026, 0.026, 0.11],
            Vec3::from_array(def.right_light_rail_local),
            Quat::IDENTITY,
            CHAR_MAT_GUNMETAL,
        ),
        // 7: Rail laser housing (strictly at top_laser_rail_local)
        (
            [0.034, 0.022, 0.095],
            Vec3::from_array(def.top_laser_rail_local),
            Quat::IDENTITY,
            CHAR_MAT_ACCENT,
        ),
        // 8: Hollow reflex optic — left post
        (
            [0.004, 0.034, 0.045],
            optic + Vec3::new(-0.016, 0.0, 0.0),
            Quat::IDENTITY,
            CHAR_MAT_ACCENT,
        ),
        // 9: Hollow reflex optic — right post
        (
            [0.004, 0.034, 0.045],
            optic + Vec3::new(0.016, 0.0, 0.0),
            Quat::IDENTITY,
            CHAR_MAT_ACCENT,
        ),
        // 10: Hollow reflex optic — top hood
        (
            [0.036, 0.004, 0.045],
            optic + Vec3::new(0.0, 0.018, 0.0),
            Quat::IDENTITY,
            CHAR_MAT_ACCENT,
        ),
        // 11: Hollow reflex optic — glowing red reticle dot
        (
            [0.003, 0.003, 0.003],
            optic,
            Quat::IDENTITY,
            CHAR_MAT_LASER_RED,
        ),
    ];

    if rig_out.action_state == WeaponActionState::Firing {
        let flash_pos = muzzle + Vec3::new(0.0, 0.0, 0.06);
        specs.push(([0.16, 0.024, 0.08], flash_pos, Quat::IDENTITY, CHAR_MAT_MUZZLE_FLASH));
        specs.push(([0.024, 0.16, 0.08], flash_pos, Quat::IDENTITY, CHAR_MAT_MUZZLE_FLASH));
        specs.push((
            [0.13, 0.020, 0.06],
            flash_pos,
            Quat::from_rotation_z(PI * 0.25),
            CHAR_MAT_MUZZLE_FLASH,
        ));
        specs.push((
            [0.13, 0.020, 0.06],
            flash_pos,
            Quat::from_rotation_z(-PI * 0.25),
            CHAR_MAT_MUZZLE_FLASH,
        ));
    }

    let mut out = Vec::with_capacity(specs.len());
    for (idx, (scale, local_off, local_rot, mat)) in specs.into_iter().enumerate() {
        let p = sanitize_vec3(w_pos + w_rot * local_off);
        let r = sanitize_quat(w_rot * local_rot);
        let s = Vec3::from_array(scale) * fp_scale;
        let xf = Mat4::from_scale_rotation_translation(s, r, p);
        out.push((WEAPON_BASE_ENTITY_ID + idx as u64, xf.to_cols_array_2d(), mat));
    }
    out
}

/// Build the emissive red laser beam bar transform strictly starting at `mounted_laser.origin_world`
/// and extending along `mounted_laser.direction_world` (identical math in FP and TP).
fn build_laser_beam_transform(rig_out: &FirstPersonRigOutput) -> Option<[[f32; 4]; 4]> {
    if !rig_out.mounted_laser.enabled {
        return None;
    }
    let origin = sanitize_vec3(rig_out.mounted_laser.origin_world);
    let dir = sanitize_vec3(rig_out.mounted_laser.direction_world)
        .try_normalize()
        .unwrap_or(Vec3::Z);
    let beam_len = sanitize_f32(rig_out.mounted_laser.range_m, 80.0).clamp(1.0, 24.0);
    let center = origin + dir * (beam_len * 0.5);
    let rot = sanitize_quat(Quat::from_rotation_arc(Vec3::Z, dir));
    let scale = Vec3::new(0.006, 0.006, beam_len);
    Some(Mat4::from_scale_rotation_translation(scale, rot, center).to_cols_array_2d())
}

fn append_arena_props(
    world: &SimplePlayerWorld,
    entities: &mut Vec<RenderEntityDesc>,
    generation: u64,
) {
    let mut id = PROP_BASE_ENTITY_ID;
    for b in &world.boxes {
        let size = (b.max - b.min).max(Vec3::splat(0.05));
        let center = (b.min + b.max) * 0.5;
        let xf = Mat4::from_scale_rotation_translation(size, Quat::IDENTITY, center);
        entities.push(RenderEntityDesc {
            id,
            transform: xf.to_cols_array_2d(),
            prev_transform: Some(xf.to_cols_array_2d()),
            mesh: CHAR_CUBE_MESH_HANDLE,
            material: CHAR_MAT_CRATE,
            visible: true,
            cast_shadows: true,
            generation,
        });
        id += 1;
    }

    for l in &world.ladders {
        let height = (l.top.y - l.bottom.y).abs().max(0.5);
        let center = (l.bottom + l.top) * 0.5;
        for side in [-1.0f32, 1.0f32] {
            let rail_pos = center + Vec3::new(side * l.half_width, 0.0, 0.0);
            let xf = Mat4::from_scale_rotation_translation(
                Vec3::new(0.06, height, 0.06),
                Quat::IDENTITY,
                rail_pos,
            );
            entities.push(RenderEntityDesc {
                id,
                transform: xf.to_cols_array_2d(),
                prev_transform: Some(xf.to_cols_array_2d()),
                mesh: CHAR_CUBE_MESH_HANDLE,
                material: CHAR_MAT_LADDER,
                visible: true,
                cast_shadows: true,
                generation,
            });
            id += 1;
        }
    }

    // Visual water basin inset at z = -6.5
    let basin_xf = Mat4::from_scale_rotation_translation(
        Vec3::new(4.2, 0.04, 3.2),
        Quat::IDENTITY,
        Vec3::new(0.0, 0.01, -6.5),
    );
    entities.push(RenderEntityDesc {
        id,
        transform: basin_xf.to_cols_array_2d(),
        prev_transform: Some(basin_xf.to_cols_array_2d()),
        mesh: CHAR_CUBE_MESH_HANDLE,
        material: CHAR_MAT_WATER,
        visible: true,
        cast_shadows: false,
        generation,
    });
}

// ============================================================================
// Shared Geometry, Materials, Sunlit HDRI Sky, GPU Init, and Pure-Rust PNG
// ============================================================================

fn build_unit_cube_mesh(handle: RenderMeshHandle) -> RenderMeshAsset {
    let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
        (
            [0.0, 0.0, 1.0],
            [
                [-0.5, -0.5, 0.5],
                [0.5, -0.5, 0.5],
                [0.5, 0.5, 0.5],
                [-0.5, 0.5, 0.5],
            ],
        ),
        (
            [0.0, 0.0, -1.0],
            [
                [0.5, -0.5, -0.5],
                [-0.5, -0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [0.5, 0.5, -0.5],
            ],
        ),
        (
            [1.0, 0.0, 0.0],
            [
                [0.5, -0.5, 0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [0.5, 0.5, 0.5],
            ],
        ),
        (
            [-1.0, 0.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [-0.5, -0.5, 0.5],
                [-0.5, 0.5, 0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        (
            [0.0, 1.0, 0.0],
            [
                [-0.5, 0.5, 0.5],
                [0.5, 0.5, 0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
            ],
        ),
        (
            [0.0, -1.0, 0.0],
            [
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, -0.5, 0.5],
                [-0.5, -0.5, 0.5],
            ],
        ),
    ];

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    let mut texcoords = Vec::with_capacity(24);
    let mut tangents = Vec::with_capacity(24);
    let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

    for (normal, corners) in faces {
        let base = vertices.len() as u32;
        let t = if normal[1].abs() < 0.9 {
            Vec3::Y.cross(Vec3::from_array(normal)).normalize()
        } else {
            Vec3::X
        };
        for (i, pos) in corners.iter().copied().enumerate() {
            vertices.push(Vertex {
                position: pos,
                normal,
            });
            texcoords.push(uvs[i]);
            tangents.push([t.x, t.y, t.z, 1.0]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    RenderMeshAsset {
        handle,
        vertices,
        indices,
        texcoords,
        tangents,
        emission: [0.0; 3],
        generation: 1,
    }
}

fn make_material(
    handle: RenderMaterialHandle,
    base_color_factor: [f32; 4],
    emissive_factor: [f32; 3],
    metallic: f32,
    roughness: f32,
) -> RenderMaterialDesc {
    RenderMaterialDesc {
        handle,
        base_color_factor,
        emissive_factor,
        metallic,
        roughness,
        normal_scale: 1.0,
        alpha_cutoff: 0.0,
        double_sided: false,
        alpha_blend: false,
        base_color_tex: None,
        metallic_roughness_tex: None,
        emissive_tex: None,
        normal_tex: None,
        extras: MaterialExtras::default(),
        generation: 1,
    }
}

fn build_character_materials() -> Vec<RenderMaterialDesc> {
    vec![
        make_material(CHAR_MAT_HERO, [0.24, 0.26, 0.29, 1.0], [0.0; 3], 0.15, 0.48),
        make_material(CHAR_MAT_GUNMETAL, [0.12, 0.13, 0.15, 1.0], [0.0; 3], 0.78, 0.30),
        make_material(CHAR_MAT_ACCENT, [0.18, 0.20, 0.19, 1.0], [0.0; 3], 0.35, 0.52),
        make_material(CHAR_MAT_LASER_RED, [1.0, 0.04, 0.04, 1.0], [18.0, 0.4, 0.4], 0.0, 0.15),
        make_material(CHAR_MAT_NPC_A, [0.34, 0.30, 0.26, 1.0], [0.0; 3], 0.18, 0.48),
        make_material(CHAR_MAT_NPC_B, [0.22, 0.33, 0.36, 1.0], [0.0; 3], 0.20, 0.46),
        make_material(CHAR_MAT_CRATE, [0.46, 0.37, 0.28, 1.0], [0.0; 3], 0.05, 0.78),
        make_material(CHAR_MAT_LADDER, [0.32, 0.34, 0.36, 1.0], [0.0; 3], 0.65, 0.40),
        make_material(CHAR_MAT_WATER, [0.12, 0.38, 0.52, 1.0], [0.0; 3], 0.10, 0.12),
        make_material(CHAR_MAT_MUZZLE_FLASH, [1.0, 0.85, 0.45, 1.0], [14.0, 9.0, 2.5], 0.0, 0.15),
    ]
}

fn build_arena_materials() -> Vec<RenderMaterialDesc> {
    let mut mats = vec![
        make_material(RenderMaterialHandle(0), [0.6, 0.6, 0.6, 1.0], [0.0; 3], 0.0, 0.7),
        make_material(ARENA_MAT_SAND_LIGHT, [0.84, 0.76, 0.63, 1.0], [0.0; 3], 0.0, 0.86),
        make_material(ARENA_MAT_STONE_WARM, [0.66, 0.58, 0.46, 1.0], [0.0; 3], 0.0, 0.86),
        make_material(ARENA_MAT_HORIZON_SAND, [0.76, 0.68, 0.56, 1.0], [0.0; 3], 0.0, 0.88),
    ];
    mats.extend(build_character_materials());
    mats
}

fn build_static_arena_entities() -> Vec<RenderEntityDesc> {
    let mut entities = Vec::with_capacity(16 * 26 + 1);
    let mut next_id = 1u64;

    for z_idx in -4..22i32 {
        for x_idx in -8..8i32 {
            let is_light = (x_idx + z_idx).rem_euclid(2) == 0;
            let xf = Mat4::from_scale_rotation_translation(
                Vec3::new(1.0, 0.10, 1.0),
                Quat::IDENTITY,
                Vec3::new(x_idx as f32 + 0.5, -0.05, z_idx as f32 + 0.5),
            );
            entities.push(RenderEntityDesc {
                id: next_id,
                transform: xf.to_cols_array_2d(),
                prev_transform: Some(xf.to_cols_array_2d()),
                mesh: CHAR_CUBE_MESH_HANDLE,
                material: if is_light {
                    ARENA_MAT_SAND_LIGHT
                } else {
                    ARENA_MAT_STONE_WARM
                },
                visible: true,
                cast_shadows: false,
                generation: 1,
            });
            next_id += 1;
        }
    }

    let horizon_xf = Mat4::from_scale_rotation_translation(
        Vec3::new(240.0, 0.10, 240.0),
        Quat::IDENTITY,
        Vec3::new(0.0, -0.055, 25.0),
    );
    entities.push(RenderEntityDesc {
        id: next_id,
        transform: horizon_xf.to_cols_array_2d(),
        prev_transform: Some(horizon_xf.to_cols_array_2d()),
        mesh: CHAR_CUBE_MESH_HANDLE,
        material: ARENA_MAT_HORIZON_SAND,
        visible: true,
        cast_shadows: false,
        generation: 1,
    });

    entities
}

fn build_sunlit_sky_hdr(width: u32, height: u32, sun_dir: Vec3) -> Vec<[f32; 3]> {
    let sun = if sun_dir.is_finite() && sun_dir.length_squared() > 1.0e-8 {
        sun_dir.normalize()
    } else {
        Vec3::new(0.4, 0.72, 0.56).normalize()
    };
    let zenith = Vec3::new(0.16, 0.40, 0.82);
    let horizon = Vec3::new(0.82, 0.87, 0.92);
    let ground_bounce = Vec3::new(0.55, 0.49, 0.40);
    let sun_tint = Vec3::new(1.0, 0.92, 0.76);

    let mut rgb = Vec::with_capacity((width as usize) * (height as usize));
    for y in 0..height {
        let v = (y as f32 + 0.5) / (height as f32);
        let theta = v * PI;
        let sin_t = theta.sin();
        let cos_t = theta.cos();
        for x in 0..width {
            let u = (x as f32 + 0.5) / (width as f32);
            let phi = (u - 0.5) * TAU;
            let dir = Vec3::new(sin_t * phi.cos(), cos_t, sin_t * phi.sin());

            let color = if v < 0.5 {
                let elev = (1.0 - v * 2.0).clamp(0.0, 1.0);
                let grad = elev.powf(0.65);
                let base_sky = horizon.lerp(zenith, grad);
                let sun_dot = dir.dot(sun).max(0.0);
                let halo = sun_dot.powf(24.0) * 0.45;
                let disc = sun_dot.powf(256.0) * 2.8;
                base_sky + sun_tint * (halo + disc)
            } else {
                ground_bounce
            };

            rgb.push([
                sanitize_f32(color.x, 0.0).clamp(0.0, 65000.0),
                sanitize_f32(color.y, 0.0).clamp(0.0, 65000.0),
                sanitize_f32(color.z, 0.0).clamp(0.0, 65000.0),
            ]);
        }
    }
    rgb
}

fn setup_sunlit_arena_lighting(renderer: &mut Renderer) -> Result<(Option<Light>, Vec<PointLight>), String> {
    let sun_rot = Quat::from_euler(
        EulerRot::YXZ,
        34.0_f32.to_radians(),
        -46.0_f32.to_radians(),
        0.0,
    );
    let sun_dir = (-(sun_rot * Vec3::NEG_Z)).normalize();
    let sky_rgb = build_sunlit_sky_hdr(256, 128, sun_dir);
    renderer
        .set_hdr_environment(Some(HdrEnvironment {
            width: 256,
            height: 128,
            rgb: &sky_rgb,
        }))
        .map_err(|e| format!("set_hdr_environment failed: {e}"))?;

    let dir_light = Some(Light {
        direction: sun_dir.to_array(),
        color: [1.0, 0.95, 0.86],
        intensity: 4.4,
    });
    let rim_rot = Quat::from_euler(
        EulerRot::YXZ,
        -148.0_f32.to_radians(),
        -30.0_f32.to_radians(),
        0.0,
    );
    let point_lights = vec![
        PointLight::point([-7.0, 4.5, 6.0], [1.0, 0.84, 0.62], 2.5, 28.0, false),
        PointLight::spot(
            [6.5, 5.5, 14.0],
            (rim_rot * Vec3::NEG_Z).normalize().to_array(),
            52.0,
            [0.70, 0.84, 1.0],
            3.5,
            26.0,
            false,
        ),
    ];
    Ok((dir_light, point_lights))
}

fn open_real_offscreen_renderer(
    width: u32,
    height: u32,
    backend_choice: BackendChoice,
) -> Result<(Renderer, bool, String), String> {
    let backends = selected_backends(backend_choice);
    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("FATAL: No hardware GPU adapter available (Stub fallback forbidden): {e}"))?;

    let info = adapter.get_info();
    let (mut renderer, rt_shadows_enabled) = match pollster::block_on(
        Renderer::open_offscreen_on_adapter(width, height, &adapter, true),
    ) {
        Ok(r) => (r, true),
        Err(rt_err) => {
            eprintln!("AETHER_RT_SHADOWS_FALLBACK reason=\"{rt_err}\" (falling back to non-RT offscreen renderer)");
            let r = pollster::block_on(Renderer::open_offscreen_on_adapter(
                width, height, &adapter, false,
            ))
            .map_err(|e| format!("FATAL: Renderer::open_offscreen_on_adapter failed: {e}"))?;
            (r, false)
        }
    };

    let stats = renderer.frame_stats();
    if stats.backend == RenderBackend::Stub || stats.backend != RenderBackend::Wgpu {
        return Err(format!(
            "FATAL: Renderer fell back to {:?} instead of RenderBackend::Wgpu",
            stats.backend
        ));
    }

    let backend_label = format!("{:?} ({})", info.backend, info.name);
    Ok((renderer, rt_shadows_enabled, backend_label))
}

// Pure-Rust Zero-Dependency Standard PNG Encoder (Uncompressed Stored Deflate)
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD_ADLER: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in bytes {
        a = (a + u32::from(byte)) % MOD_ADLER;
        b = (b + a) % MOD_ADLER;
    }
    (b << 16) | a
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(format!(
            "PNG RGBA buffer size mismatch: got {}, expected {}",
            rgba.len(),
            expected
        ));
    }

    let row_bytes = (width as usize) * 4;
    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw_scanlines.push(0u8);
        let start = y * row_bytes;
        raw_scanlines.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    let mut zlib = Vec::with_capacity(
        raw_scanlines.len() + (raw_scanlines.len() / 65535 + 1) * 5 + 6,
    );
    zlib.push(0x78);
    zlib.push(0x01);

    let total_len = raw_scanlines.len();
    let mut offset = 0usize;
    while offset < total_len {
        let block_len = (total_len - offset).min(65_535);
        let is_final = offset + block_len >= total_len;
        zlib.push(if is_final { 0x01 } else { 0x00 });
        let len_u16 = block_len as u16;
        let nlen_u16 = !len_u16;
        zlib.extend_from_slice(&len_u16.to_le_bytes());
        zlib.extend_from_slice(&nlen_u16.to_le_bytes());
        zlib.extend_from_slice(&raw_scanlines[offset..offset + block_len]);
        offset += block_len;
    }
    let adler = adler32(&raw_scanlines);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8;
    ihdr[9] = 6;
    ihdr[10] = 0;
    ihdr[11] = 0;
    ihdr[12] = 0;
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    Ok(png)
}

fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    let png_bytes = encode_rgba_png(width, height, rgba)?;
    let file = File::create(path)
        .map_err(|e| format!("failed to create PNG '{}': {e}", path.display()))?;
    let mut writer = BufWriter::new(file);
    writer
        .write_all(&png_bytes)
        .map_err(|e| format!("failed to write PNG '{}': {e}", path.display()))?;
    Ok(())
}

fn to_repo_relative_path(path: &Path) -> String {
    let chosen = if let Ok(cwd) = std::env::current_dir() {
        path.strip_prefix(&cwd)
            .map(Path::to_path_buf)
            .unwrap_or_else(|_| {
                if path.is_relative() {
                    path.to_path_buf()
                } else {
                    path.file_name()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from("output"))
                }
            })
    } else if path.is_relative() {
        path.to_path_buf()
    } else {
        path.file_name()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("output"))
    };
    chosen.to_string_lossy().replace('\\', "/")
}

// ============================================================================
// 4A. Prove-It Runner 1: Skinned Crowd Benchmark (`run_skinned_benchmark`)
// ============================================================================

#[derive(Debug, Serialize)]
struct BenchmarkSkinningStatsJson {
    active_skinned_meshes: u32,
    skinned_vertices: u32,
    skinning_dispatches: u64,
    blas_refit_count: u64,
    cpu_skin_encode_ms: f64,
}

#[derive(Debug, Serialize)]
struct SkinnedBenchmarkReport {
    character_count: usize,
    width: u32,
    height: u32,
    warmup_frames: usize,
    measured_frames: usize,
    avg_frame_ms: f64,
    p95_frame_ms: f64,
    fps: f64,
    avg_solver_ms: f64,
    avg_render_submit_cpu_ms: f64,
    lod0_count: usize,
    lod1_count: usize,
    lod2_count: usize,
    rt_shadows_enabled: bool,
    backend: String,
    skinning_stats: BenchmarkSkinningStatsJson,
    asset_source: String,
    real_mixamo_assets: bool,
    caveats: Vec<String>,
    capture_image: String,
}

/// Spawn `count` 52-bone skinned characters across 3 LOD tiers, run 15 warmup + 120 measured GPU
/// frames, capture 1 PNG AFTER the timed loop, and write `benchmark_<N>_skinned_1080p.json`.
pub fn run_skinned_benchmark(
    cfg: &CliConfig,
    count: usize,
    capture_dir: &Path,
) -> Result<(), String> {
    let char_count = count.max(1);
    fs::create_dir_all(capture_dir)
        .map_err(|e| format!("failed to create capture dir '{}': {e}", capture_dir.display()))?;

    let (mut renderer, rt_shadows_enabled, backend_label) =
        open_real_offscreen_renderer(cfg.width, cfg.height, cfg.backend)?;
    let (dir_light, point_lights) = setup_sunlit_arena_lighting(&mut renderer)?;

    let probe_ctrl = SmartAnimController::try_from_preset("synthetic_coliseum_rig")?;
    let joint_count = probe_ctrl.skeleton().joints.len();
    if joint_count != 52 {
        return Err(format!(
            "FATAL: synthetic_coliseum_rig has {joint_count} joints, expected 52"
        ));
    }
    let bp = try_build_skinned_mesh_for_preset("synthetic_coliseum_rig", probe_ctrl.skeleton(), None)?;
    let cooked_mesh = CookedSkinnedMeshRecord::from_blueprint("synthetic_coliseum_rig", &bp);

    let cube_mesh = build_unit_cube_mesh(CHAR_CUBE_MESH_HANDLE);
    let hero_mesh = cooked_mesh.to_render_mesh_asset(CHAR_HERO_MESH_HANDLE);
    let static_entities = build_static_arena_entities();
    let materials = build_arena_materials();

    let cam_eye = Vec3::new(0.0, 9.5, -14.0);
    let cam_target = Vec3::new(0.0, 1.4, 28.0);

    struct BenchAgent {
        entity_id: u64,
        ctrl: SmartAnimController,
        patrol_center: Vec3,
        radius_x: f32,
        radius_z: f32,
        angular_speed: f32,
        patrol_angle: f32,
        pos: Vec3,
        yaw: f32,
        vel: Vec3,
        prev_transform: [[f32; 4]; 4],
        cur_transform: [[f32; 4]; 4],
        cached_bones: Vec<[[f32; 4]; 4]>,
        cached_morphs: [f32; MAX_ARKIT_MORPHS],
        tier: CharacterLodTier,
        lod_accum_s: f32,
        bones_dirty: bool,
        material: RenderMaterialHandle,
    }

    let mut agents = Vec::with_capacity(char_count);
    let mut lod0_count = 0usize;
    let mut lod1_count = 0usize;
    let mut lod2_count = 0usize;

    // Arrange characters cleanly across LOD0 (<25m), LOD1 (25..60m), and LOD2 (>=60m).
    for i in 0..char_count {
        let frac = (i as f32) / (char_count as f32);
        let (row_z, col_x, radius_x, radius_z) = if frac < 0.25 {
            // LOD0: z in 2..9 (distance from cam_eye ~16..24m)
            let local_i = i;
            let row = local_i / 5;
            let col = (local_i % 5) as f32 - 2.0;
            (2.0 + row as f32 * 3.5, col * 2.4, 1.0, 0.85)
        } else if frac < 0.60 {
            // LOD1: z in 16..40 (distance ~31..55m)
            let local_i = i - (char_count / 4);
            let row = local_i / 5;
            let col = (local_i % 5) as f32 - 2.0;
            (18.0 + row as f32 * 6.0, col * 3.2, 1.5, 1.15)
        } else {
            // LOD2: z in 52..76 (distance >= 66m)
            let local_i = i - ((char_count * 6) / 10);
            let row = local_i / 6;
            let col = (local_i % 6) as f32 - 2.5;
            (54.0 + row as f32 * 6.5, col * 4.0, 1.9, 1.45)
        };

        let patrol_center = Vec3::new(col_x, 0.0, row_z);
        let patrol_angle = (i as f32) * 0.73;
        let dir_sign = if i.is_multiple_of(2) { 1.0f32 } else { -1.0f32 };
        let speed_mps = 1.65 + (i % 4) as f32 * 0.15;
        let avg_radius = ((radius_x + radius_z) * 0.5_f32).max(0.5_f32);
        let angular_speed = dir_sign * (speed_mps / avg_radius);

        let pos = Vec3::new(
            patrol_center.x + radius_x * patrol_angle.cos(),
            0.0,
            patrol_center.z + radius_z * patrol_angle.sin(),
        );
        let vel = Vec3::new(
            -radius_x * patrol_angle.sin() * angular_speed,
            0.0,
            radius_z * patrol_angle.cos() * angular_speed,
        );
        let dist = (patrol_center - cam_eye).length();
        let tier = select_lod_tier(dist);
        match tier {
            CharacterLodTier::Lod0Full60Hz => lod0_count += 1,
            CharacterLodTier::Lod1Half30Hz => lod1_count += 1,
            CharacterLodTier::Lod2Quarter15Hz => lod2_count += 1,
        }

        let mut ctrl = SmartAnimController::try_from_preset("synthetic_coliseum_rig")?;
        let mut sa_cfg = ctrl.config().clone();
        sa_cfg.held_item = None;
        sa_cfg.foot_ik = tier.ik_enabled();
        sa_cfg.foot_locking = tier.ik_enabled();
        ctrl.apply_config(sa_cfg);

        let rest_poses = ctrl.skeleton().rest_poses();
        let cached_bones = ctrl.skeleton().compute_skin_matrices_gpu(&rest_poses);
        let entity_id = PLAYER_ENTITY_ID + i as u64;

        let desc = cooked_mesh.to_skinned_mesh_desc(entity_id);
        renderer
            .register_skinned_mesh(&desc)
            .map_err(|e| format!("register_skinned_mesh (agent {i}) failed: {e}"))?;

        let yaw = vel.x.atan2(vel.z);
        let xf = (Mat4::from_translation(pos) * Mat4::from_quat(Quat::from_rotation_y(yaw)))
            .to_cols_array_2d();
        let mat = match i % 3 {
            0 => CHAR_MAT_HERO,
            1 => CHAR_MAT_NPC_A,
            _ => CHAR_MAT_NPC_B,
        };
        let lod_accum_s = (i as f32 * 0.011) % tier.interval_s();

        agents.push(BenchAgent {
            entity_id,
            ctrl,
            patrol_center,
            radius_x,
            radius_z,
            angular_speed,
            patrol_angle,
            pos,
            yaw,
            vel,
            prev_transform: xf,
            cur_transform: xf,
            cached_bones,
            cached_morphs: [0.0; MAX_ARKIT_MORPHS],
            tier,
            lod_accum_s,
            bones_dirty: true,
            material: mat,
        });
    }

    let warmup_frames = 15usize;
    let measured_frames = 120usize;
    let total_frames = warmup_frames + measured_frames;
    let ground = FlatGroundQuery { ground_y: 0.0 };
    let dt = FIXED_SIM_DT_S;

    let mut frame_ms_samples = Vec::with_capacity(measured_frames);
    let mut solver_ms_samples = Vec::with_capacity(measured_frames);
    let mut render_submit_ms_samples = Vec::with_capacity(measured_frames);

    for frame_idx in 0..total_frames {
        let t_frame = Instant::now();
        let t_solver = Instant::now();

        for agent in &mut agents {
            agent.prev_transform = agent.cur_transform;
            agent.patrol_angle += agent.angular_speed * dt;
            let next_pos = Vec3::new(
                agent.patrol_center.x + agent.radius_x * agent.patrol_angle.cos(),
                0.0,
                agent.patrol_center.z + agent.radius_z * agent.patrol_angle.sin(),
            );
            agent.vel = (next_pos - agent.pos) / dt;
            agent.pos = next_pos;
            if agent.vel.length_squared() > 1.0e-5 {
                let target_yaw = agent.vel.x.atan2(agent.vel.z);
                let yaw_alpha = 1.0 - (-6.0 * dt).exp();
                agent.yaw = lerp_angle(agent.yaw, target_yaw, yaw_alpha);
            }
            agent.cur_transform = (Mat4::from_translation(agent.pos)
                * Mat4::from_quat(Quat::from_rotation_y(agent.yaw)))
            .to_cols_array_2d();

            let interval = agent.tier.interval_s();
            agent.lod_accum_s += dt;
            if agent.lod_accum_s >= interval {
                agent.lod_accum_s -= interval;
                let input = SmartAnimInput {
                    world_pos: agent.pos,
                    facing_yaw_rad: agent.yaw,
                    desired_facing_yaw_rad: agent.yaw,
                    velocity_world: agent.vel,
                    desired_velocity_world: agent.vel,
                    grounded: true,
                    ..SmartAnimInput::default()
                };
                let out = agent.ctrl.step(&input, &ground, interval);
                agent.cached_bones = out.gpu_pose.bone_matrices;
                agent.cached_morphs = out.gpu_pose.morph_weights;
                agent.bones_dirty = true;
            }
        }
        let solver_ms = t_solver.elapsed().as_secs_f64() * 1000.0;

        let generation = (frame_idx + 1) as u64;
        let mut entities = Vec::with_capacity(static_entities.len() + agents.len());
        entities.extend_from_slice(&static_entities);
        for agent in &agents {
            entities.push(RenderEntityDesc {
                id: agent.entity_id,
                transform: agent.cur_transform,
                prev_transform: Some(agent.prev_transform),
                mesh: CHAR_HERO_MESH_HANDLE,
                material: agent.material,
                visible: true,
                cast_shadows: true,
                generation,
            });
        }

        let snapshot = RenderSceneSnapshot {
            scene_generation: generation,
            camera: Some(RenderCameraDef {
                eye: cam_eye.to_array(),
                target: cam_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 500.0,
            }),
            directional_light: dir_light,
            point_lights: point_lights.clone(),
            dynamic_lights: Vec::new(),
            meshes: vec![cube_mesh.clone(), hero_mesh.clone()],
            textures: Vec::new(),
            materials: materials.clone(),
            entities,
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };

        let t_submit = Instant::now();
        renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("bench frame {frame_idx}: try_sync_scene_snapshot failed: {e}"))?;
        for agent in &mut agents {
            if frame_idx == 0 || agent.bones_dirty {
                renderer
                    .upload_skinning_frame_slices(
                        agent.entity_id,
                        &agent.cached_bones,
                        &agent.cached_morphs,
                    )
                    .map_err(|e| {
                        format!("bench frame {frame_idx}: upload_skinning_frame_slices failed: {e}")
                    })?;
                agent.bones_dirty = false;
            }
        }
        renderer.frame();
        let render_submit_cpu_ms = t_submit.elapsed().as_secs_f64() * 1000.0;
        let frame_ms = t_frame.elapsed().as_secs_f64() * 1000.0;

        if frame_idx >= warmup_frames {
            frame_ms_samples.push(frame_ms);
            solver_ms_samples.push(solver_ms);
            render_submit_ms_samples.push(render_submit_cpu_ms);
        }
    }

    // Capture 1 PNG AFTER the timed 120-frame loop so readback/PNG encoding never pollutes timings.
    let png_name = format!("bench_{char_count}_1080p.png");
    let png_path = capture_dir.join(&png_name);
    let rgba = pollster::block_on(renderer.capture_rgba())
        .map_err(|e| format!("benchmark capture_rgba failed: {e}"))?;
    write_rgba_png(&png_path, cfg.width, cfg.height, &rgba)?;

    let skin_stats = renderer.skinning_stats();
    let n = frame_ms_samples.len().max(1) as f64;
    let avg_frame_ms = frame_ms_samples.iter().sum::<f64>() / n;
    let avg_solver_ms = solver_ms_samples.iter().sum::<f64>() / n;
    let avg_render_submit_cpu_ms = render_submit_ms_samples.iter().sum::<f64>() / n;
    frame_ms_samples.sort_by(|a, b| a.total_cmp(b));
    let p95_idx = ((frame_ms_samples.len().saturating_sub(1)) * 95) / 100;
    let p95_frame_ms = frame_ms_samples.get(p95_idx).copied().unwrap_or(avg_frame_ms);
    let fps = if avg_frame_ms > 1.0e-6 {
        1000.0 / avg_frame_ms
    } else {
        0.0
    };

    let caveats = vec![
        "30 of 40 characters update animation at reduced LOD rates (10 at 60 Hz, 14 at 30 Hz, 16 at 15 Hz) using time-based accumulators".to_string(),
        "No geometric mesh LODs yet: all 40 characters share one 6,184-vertex synthetic mannequin mesh".to_string(),
        "avg_render_submit_cpu_ms and cpu_skin_encode_ms are CPU wall-clock submission/encode timings, not hardware GPU timestamp queries".to_string(),
        "Measured on an open flat arena with Blender-authored synthetic_coliseum_rig (real_mixamo_assets: false)".to_string(),
    ];

    let report = SkinnedBenchmarkReport {
        character_count: char_count,
        width: cfg.width,
        height: cfg.height,
        warmup_frames,
        measured_frames,
        avg_frame_ms,
        p95_frame_ms,
        fps,
        avg_solver_ms,
        avg_render_submit_cpu_ms,
        lod0_count,
        lod1_count,
        lod2_count,
        rt_shadows_enabled,
        backend: backend_label,
        skinning_stats: BenchmarkSkinningStatsJson {
            active_skinned_meshes: skin_stats.active_skinned_meshes,
            skinned_vertices: skin_stats.skinned_vertices,
            skinning_dispatches: skin_stats.skinning_dispatches,
            blas_refit_count: skin_stats.blas_refit_count,
            cpu_skin_encode_ms: skin_stats.gpu_skin_ms,
        },
        asset_source: ASSET_SOURCE_LABEL.to_string(),
        real_mixamo_assets: false,
        caveats,
        capture_image: to_repo_relative_path(&png_path),
    };

    let json_name = format!("benchmark_{char_count}_skinned_1080p.json");
    let json_path = capture_dir.join(&json_name);
    let json_text = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize benchmark JSON: {e}"))?;
    fs::write(&json_path, json_text)
        .map_err(|e| format!("failed to write '{}': {e}", json_path.display()))?;

    println!(
        "AETHER_SKINNED_BENCHMARK_OK count={} {}x{} avg_frame_ms={:.3} p95_frame_ms={:.3} fps={:.1} lod=({},{},{}) rt_shadows={}",
        char_count, cfg.width, cfg.height, avg_frame_ms, p95_frame_ms, fps, lod0_count, lod1_count, lod2_count, rt_shadows_enabled
    );
    Ok(())
}

// ============================================================================
// 4B. Prove-It Runner 2: Character Showcase (`run_character_showcase`)
// ============================================================================

#[derive(Debug, Serialize)]
struct ShowcaseMetricsReport {
    fp_frames: usize,
    tp_frames: usize,
    npc_count: usize,
    shots_fired: u32,
    reloads_completed: u32,
    avg_frame_ms: f64,
    avg_render_submit_cpu_ms: f64,
    fps: f64,
    rt_shadows_enabled: bool,
    real_mixamo_assets: bool,
    asset_source: String,
    fp_frames_dir: String,
    tp_frames_dir: String,
}

/// Run the 2-part full-body FP (180 frames) + TP + 4 AI-free NPC walkers (150 frames) showcase
/// on the real GPU and write `showcase_metrics.json`.
pub fn run_character_showcase(cfg: &CliConfig, out_dir: &Path) -> Result<(), String> {
    let fp_dir = out_dir.join("fp_frames");
    let tp_dir = out_dir.join("tp_frames");
    fs::create_dir_all(&fp_dir)
        .map_err(|e| format!("failed to create '{}': {e}", fp_dir.display()))?;
    fs::create_dir_all(&tp_dir)
        .map_err(|e| format!("failed to create '{}': {e}", tp_dir.display()))?;

    let (mut renderer, rt_shadows_enabled, _backend_label) =
        open_real_offscreen_renderer(cfg.width, cfg.height, cfg.backend)?;
    let (dir_light, base_point_lights) = setup_sunlit_arena_lighting(&mut renderer)?;

    let mut sys = PlayerCharacterSystem::new_interactive()?;
    let joint_count = sys.anim.skeleton().joints.len();
    if joint_count != 52 {
        return Err(format!(
            "FATAL: synthetic_coliseum_rig has {joint_count} joints, expected 52"
        ));
    }

    // 4 AI-free skinned walkers patrolling perimeter arena paths (z = 5.0..11.5 m, x = -5.5..+5.5 m)
    // so they never cross z < 4.0 near the FP camera while remaining clearly framed in TP.
    sys.add_npc_walker(
        Vec3::new(-5.2, 0.0, 5.5),
        vec![
            Vec3::new(-5.2, 0.0, 11.2),
            Vec3::new(-2.8, 0.0, 11.2),
            Vec3::new(-2.8, 0.0, 5.5),
            Vec3::new(-5.2, 0.0, 5.5),
        ],
        1.6,
        CHAR_MAT_NPC_A,
    );
    sys.add_npc_walker(
        Vec3::new(5.2, 0.0, 6.0),
        vec![
            Vec3::new(5.2, 0.0, 11.2),
            Vec3::new(2.8, 0.0, 11.2),
            Vec3::new(2.8, 0.0, 6.0),
            Vec3::new(5.2, 0.0, 6.0),
        ],
        1.8,
        CHAR_MAT_NPC_B,
    );
    sys.add_npc_walker(
        Vec3::new(-4.8, 0.0, 10.5),
        vec![
            Vec3::new(-0.8, 0.0, 11.5),
            Vec3::new(-4.8, 0.0, 11.5),
            Vec3::new(-4.8, 0.0, 10.5),
        ],
        1.5,
        CHAR_MAT_NPC_A,
    );
    sys.add_npc_walker(
        Vec3::new(4.8, 0.0, 10.5),
        vec![
            Vec3::new(0.8, 0.0, 11.5),
            Vec3::new(4.8, 0.0, 11.5),
            Vec3::new(4.8, 0.0, 10.5),
        ],
        1.7,
        CHAR_MAT_NPC_B,
    );

    let static_entities = build_static_arena_entities();
    let base_materials = build_arena_materials();
    let cube_mesh = build_unit_cube_mesh(CHAR_CUBE_MESH_HANDLE);
    let hero_mesh = sys.skinned_mesh.to_render_mesh_asset(CHAR_HERO_MESH_HANDLE);

    let fp_total = 180usize;
    let tp_total = 150usize;
    let dt = 1.0 / 30.0;

    let mut shots_fired = 0u32;
    let mut reloads_completed = 0u32;
    let mut prev_ammo = sys.fp_rig.ammo_in_mag();
    let mut was_reloading = false;
    let mut frame_ms_sum = 0.0f64;
    let mut render_submit_ms_sum = 0.0f64;
    let mut total_rendered = 0usize;

    let mut measure_and_render = |sys: &mut PlayerCharacterSystem,
                                  renderer: &mut Renderer,
                                  generation: u64,
                                  frame_start: Instant,
                                  png_path: &Path|
     -> Result<(), String> {
        if let Some(rig_out) = sys.last_rig_out {
            if rig_out.ammo_in_mag < prev_ammo {
                shots_fired += prev_ammo - rig_out.ammo_in_mag;
            }
            let is_reloading = matches!(
                rig_out.action_state,
                WeaponActionState::TacticalReload { .. } | WeaponActionState::EmptyReload { .. }
            );
            if was_reloading && !is_reloading && rig_out.ammo_in_mag > prev_ammo {
                reloads_completed += 1;
            }
            prev_ammo = rig_out.ammo_in_mag;
            was_reloading = is_reloading;
        }

        let mut snapshot = RenderSceneSnapshot {
            scene_generation: generation,
            camera: None,
            directional_light: dir_light,
            point_lights: base_point_lights.clone(),
            dynamic_lights: Vec::new(),
            meshes: vec![cube_mesh.clone(), hero_mesh.clone()],
            textures: Vec::new(),
            materials: base_materials.clone(),
            entities: static_entities.clone(),
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };
        sys.augment_snapshot(&mut snapshot);

        let t_submit = Instant::now();
        renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("showcase frame {generation}: try_sync_scene_snapshot failed: {e}"))?;
        sys.upload_gpu_skinning(renderer)?;
        renderer.frame();
        let render_submit_cpu_ms = t_submit.elapsed().as_secs_f64() * 1000.0;
        let frame_ms = frame_start.elapsed().as_secs_f64() * 1000.0;
        render_submit_ms_sum += render_submit_cpu_ms;
        frame_ms_sum += frame_ms;
        total_rendered += 1;

        let rgba = pollster::block_on(renderer.capture_rgba())
            .map_err(|e| format!("showcase frame {generation}: capture_rgba failed: {e}"))?;
        write_rgba_png(png_path, cfg.width, cfg.height, &rgba)
    };

    // Part A: 180 frames @ 30fps, Full-Body First-Person
    sys.set_view_mode(CameraViewMode::FirstPerson);
    for f in 0..fp_total {
        let t_frame = Instant::now();
        let mut ci = PlayerControlInput::default();
        let mut fi = FirstPersonRigInput::default();

        if f < 30 {
            // Walk
            ci.move_forward = 1.0;
        } else if f < 55 {
            // Sprint
            ci.move_forward = 1.0;
            ci.sprint = true;
        } else if f < 85 {
            // Crouch + look down at own legs/feet
            ci.crouch = true;
            let t = (f - 55) as f32 / 29.0;
            ci.pitch_rad = -(t * PI).sin() * 1.15;
        } else if f < 115 {
            // Q/E lean left & right
            if f < 100 {
                ci.lean_left = true;
            } else {
                ci.lean_right = true;
            }
            fi.light_enabled = true;
            fi.laser_enabled = true;
        } else if f < 145 {
            // ADS aim + fire burst (including curated frame 138) so ammo_in_mag < mag_cap before reload
            ci.aiming = true;
            fi.aiming = true;
            fi.firing = f.is_multiple_of(3);
            fi.light_enabled = true;
            fi.laser_enabled = true;
        } else {
            // Tactical reload triggered at frame 146 + mag-check
            fi.reload_pressed = f == 146;
            fi.mag_check_held = f >= 166;
            fi.light_enabled = true;
            fi.laser_enabled = true;
        }

        sys.step_accumulated(&ci, &fi, dt);
        let png_path = fp_dir.join(format!("frame_{f:04}.png"));
        measure_and_render(&mut sys, &mut renderer, (f + 1) as u64, t_frame, &png_path)?;
    }

    // Part B: 150 frames @ 30fps, Third-Person + 4 AI-free skinned walkers
    sys.set_view_mode(CameraViewMode::ThirdPerson {
        shoulder_sign: 1.0,
        distance_m: 3.4,
    });
    for f in 0..tp_total {
        let t_frame = Instant::now();
        let mut ci = PlayerControlInput::default();
        let mut fi = FirstPersonRigInput {
            light_enabled: true,
            laser_enabled: true,
            ..FirstPersonRigInput::default()
        };

        let sweep = ((f as f32) / (tp_total as f32)) * 0.7 - 0.35;
        ci.yaw_rad = sweep;

        if f < 50 {
            ci.move_forward = 0.85;
        } else if f < 105 {
            ci.aiming = true;
            fi.aiming = true;
            fi.firing = f.is_multiple_of(5);
        } else {
            fi.reload_pressed = f == 105;
        }

        sys.step_accumulated(&ci, &fi, dt);
        let png_path = tp_dir.join(format!("frame_{f:04}.png"));
        measure_and_render(
            &mut sys,
            &mut renderer,
            (fp_total + f + 1) as u64,
            t_frame,
            &png_path,
        )?;
    }

    let rendered_f64 = total_rendered.max(1) as f64;
    let avg_frame_ms = frame_ms_sum / rendered_f64;
    let avg_render_submit_cpu_ms = render_submit_ms_sum / rendered_f64;
    let fps = if avg_frame_ms > 1.0e-6 {
        1000.0 / avg_frame_ms
    } else {
        0.0
    };

    let report = ShowcaseMetricsReport {
        fp_frames: fp_total,
        tp_frames: tp_total,
        npc_count: sys.npcs.len(),
        shots_fired,
        reloads_completed,
        avg_frame_ms,
        avg_render_submit_cpu_ms,
        fps,
        rt_shadows_enabled,
        real_mixamo_assets: false,
        asset_source: ASSET_SOURCE_LABEL.to_string(),
        fp_frames_dir: to_repo_relative_path(&fp_dir),
        tp_frames_dir: to_repo_relative_path(&tp_dir),
    };

    let metrics_path = out_dir.join("showcase_metrics.json");
    let metrics_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize showcase_metrics.json: {e}"))?;
    fs::write(&metrics_path, metrics_json)
        .map_err(|e| format!("failed to write '{}': {e}", metrics_path.display()))?;

    println!(
        "AETHER_SHOWCASE_OK fp={} tp={} npcs={} shots={} reloads={} avg_frame_ms={:.3} avg_render_submit_cpu_ms={:.3} fps={:.1}",
        fp_total, tp_total, sys.npcs.len(), shots_fired, reloads_completed, avg_frame_ms, avg_render_submit_cpu_ms, fps
    );
    Ok(())
}

// ============================================================================
// 4B. Jiggle demo (`--jiggle-demo <dir>`)
// ============================================================================

/// Jiggle probe for the demo capture: the simulated position of a chain bone of one character.
impl SceneAnimatedCharacterSystem {
    pub fn jiggle_bone_position(&mut self, id: EntityId, chain: usize, index: usize) -> Option<Vec3> {
        let ch = self.characters.iter_mut().find(|c| c.entity_id == id)?;
        match ch.ctrl.as_mut() {
            Some(ctrl) => ctrl.jiggle_mut()?.bone_position(chain, index),
            None => self
                .anim_rt
                .with_actor(id, |inst| inst.jiggle_mut().and_then(|r| r.bone_position(chain, index)))
                .flatten(),
        }
    }
}

#[derive(Serialize)]
struct JiggleDemoSample {
    time_s: f32,
    wind_mps: f32,
    root_x: f32,
    chain_root: [f32; 3],
    chain_tip: [f32; 3],
    /// Horizontal offset of the tip from the chain root (negative = trailing behind a +X walk).
    tip_offset_x: f32,
}

#[derive(Serialize)]
struct JiggleDemoReport {
    frames_captured: usize,
    sim_ticks: usize,
    max_trail_m: f32,
    max_overshoot_m: f32,
    max_wind_bend_m: f32,
    settled_offset_m: f32,
    frames_dir: String,
    samples: Vec<JiggleDemoSample>,
}

/// Renders the ponytail character standing, walking, stopping, and standing in a gust to PNG
/// frames (`<dir>/frames/frame_NNNN.png`) plus `jiggle_demo_metrics.json`. With `--scene` the scene
/// must contain a character with a jiggle component; without it the built-in demo scene is used.
pub fn run_jiggle_demo(cfg: &CliConfig, out_dir: &Path) -> Result<(), String> {
    use crate::scene_runtime::RuntimeState;
    let frames_dir = out_dir.join("frames");
    fs::create_dir_all(&frames_dir)
        .map_err(|e| format!("failed to create '{}': {e}", frames_dir.display()))?;
    let scene = match &cfg.scene_path {
        Some(p) => {
            let text = fs::read_to_string(p)
                .map_err(|e| format!("failed to read scene '{}': {e}", p.display()))?;
            UnifiedScene::from_aether_text(&text)
                .map_err(|e| format!("failed to parse scene '{}': {e}", p.display()))?
        }
        None => aether_core::jiggle_demo_rig::demo_scene(),
    };
    let hero = scene
        .entities
        .values()
        .find(|e| e.jiggle.is_some() && e.smart_anim.is_some())
        .map(|e| e.id)
        .ok_or_else(|| "the scene has no character with both smart_anim and jiggle components".to_string())?;
    let base_x = scene.get(hero).map_or(0.0, |e| e.transform.translation[0]);

    let (mut renderer, _rt, _label) = open_real_offscreen_renderer(cfg.width, cfg.height, cfg.backend)?;
    let (dir_light, point_lights) = setup_sunlit_arena_lighting(&mut renderer)?;
    let mut runtime = RuntimeState::from_unified_scene(scene, None);
    runtime.upload_static_resources(&mut renderer, None);
    let mut chars = SceneAnimatedCharacterSystem::from_scene_with_assets(&runtime.scene, None)?;
    if let Some((id, name, report)) = chars.jiggle_diagnostics().first() {
        let first = report.diagnostics.first().map_or(String::new(), |d| format!("{} {}", d.code, d.message));
        return Err(format!("jiggle component of entity {} ('{name}') failed to load: {first}", id.0));
    }

    let dt = 1.0 / 60.0f32;
    let total_ticks = 612usize;
    let mut x = base_x;
    let mut samples: Vec<JiggleDemoSample> = Vec::new();
    let mut captured = 0usize;
    for tick in 0..total_ticks {
        let t = tick as f32 * dt;
        // stand 1.5 s, walk 2.6 m/s for 1.5 s, stop, let the tail settle, then a gust from 7 s
        let speed = if t < 1.5 {
            0.0
        } else if t < 3.0 {
            2.6 * ((t - 1.5) / 0.3).clamp(0.0, 1.0)
        } else {
            2.6 * (1.0 - (t - 3.0) / 0.15).clamp(0.0, 1.0)
        };
        x += speed * dt;
        let wind = if t < 7.0 {
            0.0
        } else if t < 7.8 {
            9.0 * (t - 7.0) / 0.8
        } else if t < 9.2 {
            9.0
        } else {
            9.0 * (1.0 - (t - 9.2) / 0.4).clamp(0.0, 1.0)
        };
        if let Some(e) = runtime.scene.get_mut(hero) {
            e.transform.translation[0] = x;
            // face the walking direction (+X) so the ponytail trails behind the head
            e.transform.rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array();
        }
        runtime.scene.propagate_transforms();
        let cam_eye = Vec3::new(x + 0.15, 1.45, 2.7);
        // blowing against the walking direction streams the tail out behind the head
        let wind_v = Vec3::new(-wind, 0.0, 0.0);
        chars.set_jiggle_world(cam_eye, &|_| (wind > 0.0).then_some(wind_v));
        chars.step_accumulated(&runtime.scene, dt);
        let root = chars.jiggle_bone_position(hero, 0, 0).unwrap_or(Vec3::ZERO);
        let tip = chars.jiggle_bone_position(hero, 0, 5).unwrap_or(Vec3::ZERO);
        samples.push(JiggleDemoSample {
            time_s: t,
            wind_mps: wind,
            root_x: x,
            chain_root: root.to_array(),
            chain_tip: tip.to_array(),
            tip_offset_x: tip.x - root.x,
        });
        if tick % 4 == 0 {
            let mut snapshot = runtime.build_render_snapshot();
            snapshot.camera = Some(RenderCameraDef {
                eye: cam_eye.to_array(),
                target: [x, 1.38, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 34.0,
                znear: 0.1,
                zfar: 200.0,
            });
            snapshot.directional_light = dir_light;
            snapshot.point_lights = point_lights.clone();
            chars.augment_snapshot(&mut snapshot);
            renderer
                .try_sync_scene_snapshot(&snapshot)
                .map_err(|e| format!("jiggle demo tick {tick}: try_sync_scene_snapshot failed: {e}"))?;
            chars.upload_gpu_skinning(&mut renderer)?;
            renderer.frame();
            let rgba = pollster::block_on(renderer.capture_rgba())
                .map_err(|e| format!("jiggle demo tick {tick}: capture_rgba failed: {e}"))?;
            write_rgba_png(&frames_dir.join(format!("frame_{captured:04}.png")), cfg.width, cfg.height, &rgba)?;
            captured += 1;
        }
    }

    let window = |lo: f32, hi: f32| samples.iter().filter(move |s| s.time_s >= lo && s.time_s < hi);
    // offsets are measured from where the tail hangs while the character stands (t 0.6..1.0 s)
    let (sum, n) = window(1.1, 1.5).fold((0.0f32, 0u32), |(a, n), s| (a + s.tip_offset_x, n + 1));
    let baseline = if n > 0 { sum / n as f32 } else { 0.0 };
    let max_trail = window(1.8, 3.0).map(|s| baseline - s.tip_offset_x).fold(f32::MIN, f32::max);
    let max_overshoot = window(3.0, 4.5).map(|s| s.tip_offset_x - baseline).fold(f32::MIN, f32::max);
    let max_bend = window(7.8, 9.2).map(|s| baseline - s.tip_offset_x).fold(f32::MIN, f32::max);
    let settled = window(6.4, 6.8).map(|s| (s.tip_offset_x - baseline).abs()).fold(0.0f32, f32::max);
    let report = JiggleDemoReport {
        frames_captured: captured,
        sim_ticks: total_ticks,
        max_trail_m: max_trail,
        max_overshoot_m: max_overshoot,
        max_wind_bend_m: max_bend,
        settled_offset_m: settled,
        frames_dir: to_repo_relative_path(&frames_dir),
        samples,
    };
    let json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize jiggle demo metrics: {e}"))?;
    let path = out_dir.join("jiggle_demo_metrics.json");
    fs::write(&path, json).map_err(|e| format!("failed to write '{}': {e}", path.display()))?;
    println!(
        "AETHER_JIGGLE_DEMO_OK frames={captured} ticks={total_ticks} trail_m={max_trail:.3} overshoot_m={max_overshoot:.3} wind_bend_m={max_bend:.3} settled_m={settled:.3}"
    );
    Ok(())
}

// ============================================================================
// 4C. Prove-It Runner 3: Choreography Capture (`run_choreography_capture`)
// ============================================================================

#[derive(Debug, Deserialize)]
struct ChoreographyFile {
    fps: f32,
    #[allow(dead_code)]
    total_frames: usize,
    duration_s: f32,
    segments: Vec<ChoreoSegment>,
    frames: Vec<ChoreoFrame>,
}

#[derive(Debug, Deserialize)]
struct ChoreoSegment {
    name: String,
    clip: String,
    #[allow(dead_code)]
    start_frame: usize,
    #[allow(dead_code)]
    end_frame: usize,
    transition_frame: usize,
}

#[derive(Debug, Deserialize)]
struct ChoreoFrame {
    frame: usize,
    time_s: f32,
    segment: String,
    clip: String,
    pos: [f32; 3],
    yaw_rad: f32,
    vel: [f32; 3],
    grounded: bool,
    aiming: bool,
    aim_yaw_rad: f32,
    aim_pitch_rad: f32,
    hit_trigger: bool,
    camera_eye: [f32; 3],
    camera_target: [f32; 3],
    fov_y_deg: f32,
}

#[derive(Debug, Serialize)]
struct ChoreoPerFrameMetric {
    frame: usize,
    time_s: f32,
    segment: String,
    expected_clip: String,
    active_clip: String,
    context_state: String,
    left_foot_slide_mm: f32,
    right_foot_slide_mm: f32,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    max_limb_penetration_mm: f32,
    solver_ms: f64,
    render_submit_cpu_ms: f64,
}

#[derive(Debug, Serialize)]
struct ChoreoTransitionMetric {
    segment: String,
    clip: String,
    transition_frame: usize,
    window_start: usize,
    window_end: usize,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    peak_delta_frame: usize,
    peak_jump_frame: usize,
}

#[derive(Debug, Serialize)]
struct ChoreoMetricsReport {
    engine: String,
    preset: String,
    asset_source: String,
    real_mixamo_assets: bool,
    rt_shadows_enabled: bool,
    total_frames: usize,
    fps: f32,
    duration_s: f32,
    width: u32,
    height: u32,
    skeleton_joints: usize,
    avg_foot_slide_mm: f32,
    max_foot_slide_mm: f32,
    max_transition_substep_jump_mm: f32,
    max_joint_delta_deg: f32,
    max_joint_pos_jump_mm: f32,
    max_limb_penetration_mm: f32,
    avg_solver_ms: f64,
    avg_render_submit_cpu_ms: f64,
    frames_dir: String,
    transitions: Vec<ChoreoTransitionMetric>,
    frames: Vec<ChoreoPerFrameMetric>,
}

fn build_choreo_rifle_entities(
    world_pos: Vec3,
    world_rot: Quat,
    prev_map: &mut HashMap<u64, [[f32; 4]; 4]>,
    generation: u64,
) -> Vec<RenderEntityDesc> {
    let specs: [([f32; 3], Vec3, Quat); 5] = [
        ([0.055, 0.085, 0.34], Vec3::new(0.0, 0.0, 0.0), Quat::IDENTITY),
        ([0.036, 0.044, 0.42], Vec3::new(0.0, 0.015, 0.34), Quat::IDENTITY),
        ([0.048, 0.105, 0.24], Vec3::new(0.0, -0.015, -0.26), Quat::IDENTITY),
        (
            [0.034, 0.145, 0.065],
            Vec3::new(0.0, -0.105, 0.06),
            Quat::from_rotation_x(0.18),
        ),
        ([0.042, 0.045, 0.14], Vec3::new(0.0, 0.068, -0.02), Quat::IDENTITY),
    ];

    let mut out = Vec::with_capacity(specs.len());
    for (idx, (scale, local_off, local_rot)) in specs.into_iter().enumerate() {
        let id = WEAPON_BASE_ENTITY_ID + idx as u64;
        let p = sanitize_vec3(world_pos + world_rot * local_off);
        let r = sanitize_quat(world_rot * local_rot);
        let xf = Mat4::from_scale_rotation_translation(Vec3::from_array(scale), r, p)
            .to_cols_array_2d();
        let prev = prev_map.insert(id, xf).unwrap_or(xf);
        out.push(RenderEntityDesc {
            id,
            transform: xf,
            prev_transform: Some(prev),
            mesh: CHAR_CUBE_MESH_HANDLE,
            material: CHAR_MAT_GUNMETAL,
            visible: true,
            cast_shadows: true,
            generation,
        });
    }
    out
}

/// Run the full Coliseum choreography directly inside `aether-player` on the real hardware GPU,
/// writing `aether_frames/frame_0000.png..` and `aether_player_metrics.json`.
pub fn run_choreography_capture(
    cfg: &CliConfig,
    choreo_path: &Path,
    out_dir: &Path,
) -> Result<(), String> {
    let frames_dir = out_dir.join("aether_frames");
    fs::create_dir_all(&frames_dir)
        .map_err(|e| format!("failed to create '{}': {e}", frames_dir.display()))?;

    let choreo_text = fs::read_to_string(choreo_path)
        .map_err(|e| format!("failed to read choreography '{}': {e}", choreo_path.display()))?;
    let choreo: ChoreographyFile = serde_json::from_str(&choreo_text)
        .map_err(|e| format!("failed to parse choreography JSON: {e}"))?;
    if choreo.frames.is_empty() {
        return Err("choreography JSON contains 0 frames".to_string());
    }

    let (mut renderer, rt_shadows_enabled, _backend_label) =
        open_real_offscreen_renderer(cfg.width, cfg.height, cfg.backend)?;
    let (dir_light, point_lights) = setup_sunlit_arena_lighting(&mut renderer)?;

    let mut ctrl = SmartAnimController::try_from_preset("synthetic_coliseum_rig")?;
    let joint_count = ctrl.skeleton().joints.len();
    if joint_count != 52 {
        return Err(format!(
            "FATAL: synthetic_coliseum_rig has {joint_count} joints, expected 52"
        ));
    }
    let mut sa_cfg = ctrl.config().clone();
    sa_cfg.held_item = None;
    ctrl.apply_config(sa_cfg);

    let bp = try_build_skinned_mesh_for_preset("synthetic_coliseum_rig", ctrl.skeleton(), None)?;
    let cooked_mesh = CookedSkinnedMeshRecord::from_blueprint("synthetic_coliseum_rig", &bp);
    renderer
        .register_skinned_mesh(&cooked_mesh.to_skinned_mesh_desc(PLAYER_ENTITY_ID))
        .map_err(|e| format!("register_skinned_mesh failed: {e}"))?;

    let cube_mesh = build_unit_cube_mesh(CHAR_CUBE_MESH_HANDLE);
    let hero_mesh = cooked_mesh.to_render_mesh_asset(CHAR_HERO_MESH_HANDLE);
    let static_entities = build_static_arena_entities();
    let materials = build_arena_materials();

    let ground = FlatGroundQuery { ground_y: 0.0 };
    let rifle_affordance = builtin_held_item_affordance("rifle");
    let right_hand_idx = ctrl
        .skeleton()
        .joints
        .iter()
        .position(|j| j.name.to_ascii_lowercase().ends_with("righthand"))
        .or_else(|| {
            ctrl.skeleton()
                .joints
                .iter()
                .position(|j| j.name.to_ascii_lowercase().contains("righthand"))
        });
    let left_hand_idx = ctrl
        .skeleton()
        .joints
        .iter()
        .position(|j| j.name.to_ascii_lowercase().ends_with("lefthand"))
        .or_else(|| {
            ctrl.skeleton()
                .joints
                .iter()
                .position(|j| j.name.to_ascii_lowercase().contains("lefthand"))
        });

    let mut prev_pos = sanitize_vec3(Vec3::from_array(choreo.frames[0].pos));
    let mut prev_yaw = wrap_angle(sanitize_f32(choreo.frames[0].yaw_rad, 0.0));
    let mut prev_poses = ctrl.skeleton().rest_poses();
    let mut prev_world_mats = ctrl.skeleton().compute_world_matrices(&prev_poses);
    let mut prev_root_xform =
        Mat4::from_translation(prev_pos) * Mat4::from_quat(Quat::from_rotation_y(prev_yaw));
    let mut prev_rifle_xforms: HashMap<u64, [[f32; 4]; 4]> = HashMap::new();

    let total_frames = choreo.frames.len();
    let mut frame_metrics = Vec::with_capacity(total_frames);

    for (idx, cf) in choreo.frames.iter().enumerate() {
        let cur_pos = sanitize_vec3(Vec3::from_array(cf.pos));
        let cur_yaw = wrap_angle(sanitize_f32(cf.yaw_rad, 0.0));
        let cur_vel = sanitize_vec3(Vec3::from_array(cf.vel));
        let cam_eye = sanitize_vec3(Vec3::from_array(cf.camera_eye));
        let cam_target = sanitize_vec3(Vec3::from_array(cf.camera_target));
        let fovy_deg = sanitize_f32(cf.fov_y_deg, 45.0).clamp(15.0, 120.0);

        let lookahead_idx = (idx + 8).min(total_frames - 1);
        let desired_yaw = wrap_angle(sanitize_f32(choreo.frames[lookahead_idx].yaw_rad, cur_yaw));

        let t_solver = Instant::now();
        if cf.hit_trigger {
            let fwd = Quat::from_rotation_y(cur_yaw) * Vec3::Z;
            ctrl.inject_hit(Some("Chest"), -fwd * 9.5);
        }

        let mut last_out = None;
        for substep in 0..2 {
            let frac = if substep == 0 { 0.5 } else { 1.0 };
            let sub_pos = prev_pos.lerp(cur_pos, frac);
            let sub_yaw = lerp_angle(prev_yaw, cur_yaw, frac);
            let input = SmartAnimInput {
                world_pos: sub_pos,
                facing_yaw_rad: sub_yaw,
                desired_facing_yaw_rad: desired_yaw,
                velocity_world: cur_vel,
                desired_velocity_world: cur_vel,
                grounded: cf.grounded,
                aiming: cf.aiming,
                aim_yaw_rad: sanitize_f32(cf.aim_yaw_rad, 0.0),
                aim_pitch_rad: sanitize_f32(cf.aim_pitch_rad, 0.0),
                camera_pos_world: None,
                held_object: if cf.aiming {
                    rifle_affordance.clone()
                } else {
                    None
                },
                ..SmartAnimInput::default()
            };
            last_out = Some(ctrl.step(&input, &ground, 1.0 / 60.0));
        }
        let solver_ms = t_solver.elapsed().as_secs_f64() * 1000.0;
        let out = last_out.expect("two substeps always produce SmartAnimOutput");

        let cur_root_xform =
            Mat4::from_translation(cur_pos) * Mat4::from_quat(Quat::from_rotation_y(cur_yaw));
        let metrics = if idx == 0 {
            ctrl.measure_frame_metrics(
                &out.poses,
                &out.poses,
                &out.world_matrices,
                &out.world_matrices,
                cur_root_xform,
                cur_root_xform,
            )
        } else {
            ctrl.measure_frame_metrics(
                &prev_poses,
                &out.poses,
                &prev_world_mats,
                &out.world_matrices,
                prev_root_xform,
                cur_root_xform,
            )
        };

        let hero_prev_cols = prev_root_xform.to_cols_array_2d();
        let hero_cur_cols = cur_root_xform.to_cols_array_2d();

        prev_pos = cur_pos;
        prev_yaw = cur_yaw;
        prev_poses = out.poses.clone();
        prev_world_mats = out.world_matrices.clone();
        prev_root_xform = cur_root_xform;

        let generation = (idx + 1) as u64;
        let mut entities = Vec::with_capacity(static_entities.len() + 6);
        entities.extend_from_slice(&static_entities);
        entities.push(RenderEntityDesc {
            id: PLAYER_ENTITY_ID,
            transform: hero_cur_cols,
            prev_transform: Some(hero_prev_cols),
            mesh: CHAR_HERO_MESH_HANDLE,
            material: CHAR_MAT_HERO,
            visible: true,
            cast_shadows: true,
            generation,
        });

        // Always anchor the rifle to the actual post-inertializer RightHand world position from
        // `out.world_matrices` so it never floats detached during inertializer transitions.
        // When aiming and LeftHand is present, orient the rifle's +Z barrel axis along
        // (LeftHand - RightHand).normalize() with up = Vec3::Y so it bridges both hands cleanly.
        if let Some(rh_idx) = right_hand_idx {
            if let Some(&rh_local) = out.world_matrices.get(rh_idx) {
                let rh_world = cur_root_xform * rh_local;
                let (_, rh_rot, rh_pos) = rh_world.to_scale_rotation_translation();
                if rh_pos.is_finite() {
                    let mut rifle_rot = if rh_rot.is_finite() && rh_rot.length_squared() > 1.0e-8 {
                        rh_rot.normalize()
                    } else {
                        Quat::from_rotation_y(cur_yaw)
                    };
                    if cf.aiming {
                        if let Some(lh_idx) = left_hand_idx {
                            if let Some(&lh_local) = out.world_matrices.get(lh_idx) {
                                let lh_world = cur_root_xform * lh_local;
                                let lh_pos = lh_world.w_axis.truncate();
                                let hand_vec = lh_pos - rh_pos;
                                if hand_vec.is_finite() && hand_vec.length_squared() > 1.0e-4 {
                                    let fwd = hand_vec.normalize();
                                    let right_raw = Vec3::Y.cross(fwd);
                                    let right = if right_raw.length_squared() > 1.0e-6 {
                                        right_raw.normalize()
                                    } else {
                                        Vec3::X
                                    };
                                    let up = fwd.cross(right).normalize();
                                    rifle_rot =
                                        sanitize_quat(Quat::from_mat3(&Mat3::from_cols(right, up, fwd)));
                                }
                            }
                        }
                    }
                    entities.extend(build_choreo_rifle_entities(
                        rh_pos,
                        rifle_rot,
                        &mut prev_rifle_xforms,
                        generation,
                    ));
                }
            }
        }

        let snapshot = RenderSceneSnapshot {
            scene_generation: generation,
            camera: Some(RenderCameraDef {
                eye: cam_eye.to_array(),
                target: cam_target.to_array(),
                up: [0.0, 1.0, 0.0],
                fovy_deg,
                znear: 0.1,
                zfar: 500.0,
            }),
            directional_light: dir_light,
            point_lights: point_lights.clone(),
            dynamic_lights: Vec::new(),
            meshes: vec![cube_mesh.clone(), hero_mesh.clone()],
            textures: Vec::new(),
            materials: materials.clone(),
            entities,
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };

        let t_submit = Instant::now();
        renderer
            .try_sync_scene_snapshot(&snapshot)
            .map_err(|e| format!("choreo frame {idx}: try_sync_scene_snapshot failed: {e}"))?;
        renderer
            .upload_skinning_frame_slices(
                PLAYER_ENTITY_ID,
                &out.gpu_pose.bone_matrices,
                &out.gpu_pose.morph_weights,
            )
            .map_err(|e| format!("choreo frame {idx}: upload_skinning_frame_slices failed: {e}"))?;
        renderer.frame();
        let render_submit_cpu_ms = t_submit.elapsed().as_secs_f64() * 1000.0;
        let rgba = pollster::block_on(renderer.capture_rgba())
            .map_err(|e| format!("choreo frame {idx}: capture_rgba failed: {e}"))?;

        let png_path = frames_dir.join(format!("frame_{idx:04}.png"));
        write_rgba_png(&png_path, cfg.width, cfg.height, &rgba)?;

        frame_metrics.push(ChoreoPerFrameMetric {
            frame: cf.frame,
            time_s: cf.time_s,
            segment: cf.segment.clone(),
            expected_clip: cf.clip.clone(),
            active_clip: out.telemetry.active_clip,
            context_state: out.telemetry.context_state.as_str().to_string(),
            left_foot_slide_mm: sanitize_f32(metrics.left_foot_slide_mm, 0.0),
            right_foot_slide_mm: sanitize_f32(metrics.right_foot_slide_mm, 0.0),
            max_joint_delta_deg: sanitize_f32(metrics.max_joint_delta_deg, 0.0),
            max_joint_pos_jump_mm: sanitize_f32(metrics.max_joint_pos_jump_mm, 0.0),
            max_limb_penetration_mm: sanitize_f32(metrics.max_limb_penetration_mm, 0.0),
            solver_ms,
            render_submit_cpu_ms,
        });
    }

    let mut transitions = Vec::new();
    let mut max_transition_substep_jump_mm = 0.0f32;
    for seg in &choreo.segments {
        if seg.transition_frame == 0 {
            continue;
        }
        let win_start = seg.transition_frame.saturating_sub(2);
        let win_end = (seg.transition_frame + 2).min(frame_metrics.len().saturating_sub(1));
        let mut best_deg = 0.0f32;
        let mut best_mm = 0.0f32;
        let mut peak_deg_frame = seg.transition_frame;
        let mut peak_mm_frame = seg.transition_frame;
        #[allow(clippy::needless_range_loop)]
        for f in win_start..=win_end {
            let m = &frame_metrics[f];
            if m.max_joint_delta_deg > best_deg {
                best_deg = m.max_joint_delta_deg;
                peak_deg_frame = m.frame;
            }
            if m.max_joint_pos_jump_mm > best_mm {
                best_mm = m.max_joint_pos_jump_mm;
                peak_mm_frame = m.frame;
            }
        }
        max_transition_substep_jump_mm = max_transition_substep_jump_mm.max(best_mm);
        transitions.push(ChoreoTransitionMetric {
            segment: seg.name.clone(),
            clip: seg.clip.clone(),
            transition_frame: seg.transition_frame,
            window_start: win_start,
            window_end: win_end,
            max_joint_delta_deg: best_deg,
            max_joint_pos_jump_mm: best_mm,
            peak_delta_frame: peak_deg_frame,
            peak_jump_frame: peak_mm_frame,
        });
    }

    let count_f64 = frame_metrics.len().max(1) as f64;
    let avg_solver_ms = frame_metrics.iter().map(|m| m.solver_ms).sum::<f64>() / count_f64;
    let avg_render_submit_cpu_ms =
        frame_metrics.iter().map(|m| m.render_submit_cpu_ms).sum::<f64>() / count_f64;
    let avg_foot_slide_mm = (frame_metrics
        .iter()
        .map(|m| m.left_foot_slide_mm.max(m.right_foot_slide_mm) as f64)
        .sum::<f64>()
        / count_f64) as f32;
    let max_foot_slide_mm = frame_metrics
        .iter()
        .map(|m| m.left_foot_slide_mm.max(m.right_foot_slide_mm))
        .fold(0.0f32, f32::max);
    let max_joint_delta_deg = frame_metrics
        .iter()
        .map(|m| m.max_joint_delta_deg)
        .fold(0.0f32, f32::max);
    let max_joint_pos_jump_mm = frame_metrics
        .iter()
        .map(|m| m.max_joint_pos_jump_mm)
        .fold(0.0f32, f32::max);
    let max_limb_penetration_mm = frame_metrics
        .iter()
        .map(|m| m.max_limb_penetration_mm)
        .fold(0.0f32, f32::max);

    let report = ChoreoMetricsReport {
        engine: "AetherEngine (aether-player)".to_string(),
        preset: "synthetic_coliseum_rig".to_string(),
        asset_source: ASSET_SOURCE_LABEL.to_string(),
        real_mixamo_assets: false,
        rt_shadows_enabled,
        total_frames: frame_metrics.len(),
        fps: choreo.fps,
        duration_s: choreo.duration_s,
        width: cfg.width,
        height: cfg.height,
        skeleton_joints: joint_count,
        avg_foot_slide_mm,
        max_foot_slide_mm,
        max_transition_substep_jump_mm,
        max_joint_delta_deg,
        max_joint_pos_jump_mm,
        max_limb_penetration_mm,
        avg_solver_ms,
        avg_render_submit_cpu_ms,
        frames_dir: to_repo_relative_path(&frames_dir),
        transitions,
        frames: frame_metrics,
    };

    let metrics_path = out_dir.join("aether_player_metrics.json");
    let metrics_json = serde_json::to_string_pretty(&report)
        .map_err(|e| format!("failed to serialize aether_player_metrics.json: {e}"))?;
    fs::write(&metrics_path, metrics_json)
        .map_err(|e| format!("failed to write '{}': {e}", metrics_path.display()))?;

    println!(
        "AETHER_PLAYER_CHOREO_OK frames={} avg_foot_slide_mm={:.2} max_transition_jump_mm={:.2} avg_solver_ms={:.3} avg_render_submit_cpu_ms={:.3}",
        report.total_frames,
        report.avg_foot_slide_mm,
        report.max_transition_substep_jump_mm,
        report.avg_solver_ms,
        report.avg_render_submit_cpu_ms
    );
    Ok(())
}

// ============================================================================
// 5. Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::skinned_primitives::SkinnedMorphDelta;

    #[test]
    fn lod_tiers_schedule_60hz_30hz_15hz_by_distance() {
        assert_eq!(select_lod_tier(0.0), CharacterLodTier::Lod0Full60Hz);
        assert_eq!(select_lod_tier(24.99), CharacterLodTier::Lod0Full60Hz);
        assert_eq!(select_lod_tier(25.0), CharacterLodTier::Lod1Half30Hz);
        assert_eq!(select_lod_tier(59.99), CharacterLodTier::Lod1Half30Hz);
        assert_eq!(select_lod_tier(60.0), CharacterLodTier::Lod2Quarter15Hz);
        assert_eq!(select_lod_tier(f32::INFINITY), CharacterLodTier::Lod2Quarter15Hz);
        assert_eq!(select_lod_tier(f32::NAN), CharacterLodTier::Lod0Full60Hz);

        assert!(CharacterLodTier::Lod0Full60Hz.ik_enabled());
        assert!(CharacterLodTier::Lod1Half30Hz.ik_enabled());
        assert!(!CharacterLodTier::Lod2Quarter15Hz.ik_enabled());

        // Over 60 frames: LOD0 = 60 steps, LOD1 = 30 steps, LOD2 = 15 steps.
        let lod0_steps: usize = (0..60)
            .filter(|&f| should_step_frame(CharacterLodTier::Lod0Full60Hz, f, 0))
            .count();
        let lod1_slot0: usize = (0..60)
            .filter(|&f| should_step_frame(CharacterLodTier::Lod1Half30Hz, f, 0))
            .count();
        let lod1_slot1: usize = (0..60)
            .filter(|&f| should_step_frame(CharacterLodTier::Lod1Half30Hz, f, 1))
            .count();
        let lod2_slot3: usize = (0..60)
            .filter(|&f| should_step_frame(CharacterLodTier::Lod2Quarter15Hz, f, 3))
            .count();

        assert_eq!(lod0_steps, 60);
        assert_eq!(lod1_slot0, 30);
        assert_eq!(lod1_slot1, 30);
        assert_eq!(lod2_slot3, 15);

        // Staggering: slot 0 and slot 1 at LOD1 must never step on the same frame.
        for f in 0..20 {
            assert_ne!(
                should_step_frame(CharacterLodTier::Lod1Half30Hz, f, 0),
                should_step_frame(CharacterLodTier::Lod1Half30Hz, f, 1)
            );
        }
    }

    #[test]
    fn barrel_aligned_light_and_laser_entities_match_rail_sockets_in_fp_and_tp() {
        let mut sys = PlayerCharacterSystem::new_interactive().expect("new_interactive");
        let ci = PlayerControlInput {
            yaw_rad: 0.45,
            pitch_rad: -0.18,
            aiming: true,
            ..PlayerControlInput::default()
        };
        let fi = FirstPersonRigInput {
            aiming: true,
            light_enabled: true,
            laser_enabled: true,
            ..FirstPersonRigInput::default()
        };

        for mode in [
            CameraViewMode::FirstPerson,
            CameraViewMode::ThirdPerson {
                shoulder_sign: 1.0,
                distance_m: 3.0,
            },
        ] {
            sys.set_view_mode(mode);
            sys.step_player(&ci, &fi, FIXED_SIM_DT_S);
            let rig_out = sys.last_rig_out.expect("rig output present");
            let def = sys.fp_rig.weapon();

            let mut snap = RenderSceneSnapshot {
                scene_generation: 1,
                camera: None,
                directional_light: None,
                point_lights: Vec::new(),
                dynamic_lights: Vec::new(),
                meshes: Vec::new(),
                textures: Vec::new(),
                materials: Vec::new(),
                entities: Vec::new(),
                weather: None,
                decals: Vec::new(),
                fog_volumes: Vec::new(),
                water_volumes: Vec::new(),
            };
            sys.augment_snapshot(&mut snap);

            // Independent hand-computed 3x3 rotation matrix columns from raw quaternion (x, y, z, w)
            // without calling `evaluate_socket_world`.
            let [qx, qy, qz, qw] = rig_out.weapon_world_rot.normalize().to_array();
            let col_x = Vec3::new(
                1.0 - 2.0 * (qy * qy + qz * qz),
                2.0 * (qx * qy + qz * qw),
                2.0 * (qx * qz - qy * qw),
            );
            let col_y = Vec3::new(
                2.0 * (qx * qy - qz * qw),
                1.0 - 2.0 * (qx * qx + qz * qz),
                2.0 * (qy * qz + qx * qw),
            );
            let col_z = Vec3::new(
                2.0 * (qx * qz + qy * qw),
                2.0 * (qy * qz - qx * qw),
                1.0 - 2.0 * (qx * qx + qy * qy),
            );
            let manual_world = |local: [f32; 3]| -> Vec3 {
                rig_out.weapon_world_pos + col_x * local[0] + col_y * local[1] + col_z * local[2]
            };

            let expected_breech = manual_world(def.breech_local);
            let expected_muzzle = manual_world(def.muzzle_local);
            let expected_barrel_dir = (expected_muzzle - expected_breech).normalize();

            // Verify real spotlight matches independent hand-computed right_light_rail_local,
            // barrel direction, cone angle, and range from WeaponRigDef.
            let expected_light_origin = manual_world(def.right_light_rail_local);
            let spot = snap
                .point_lights
                .last()
                .expect("mounted spotlight must be emitted when light_enabled");
            let spot_origin = Vec3::from_array(spot.position);
            let spot_dir = Vec3::from_array(spot.direction).normalize();
            assert!(
                (spot_origin - expected_light_origin).length() < 1.0e-4,
                "spotlight origin mismatch in {mode:?}"
            );
            let light_angle_deg = spot_dir
                .dot(expected_barrel_dir)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            assert!(
                light_angle_deg < 0.01,
                "spotlight must be parallel to barrel in {mode:?}, got {light_angle_deg} deg"
            );
            let expected_cone_cos = def.mounted_light_cone_deg.clamp(1.0, 89.0).to_radians().cos();
            assert!(
                (spot.outer_cone_cos - expected_cone_cos).abs() < 1.0e-4,
                "spotlight cone must come from WeaponRigDef.mounted_light_cone_deg"
            );
            assert!(
                (spot.radius - def.mounted_light_range_m).abs() < 1.0e-4,
                "spotlight range must come from WeaponRigDef.mounted_light_range_m"
            );

            // Verify laser beam entity starts strictly at hand-computed top_laser_rail_local
            // along expected_barrel_dir.
            let expected_laser_origin = manual_world(def.top_laser_rail_local);
            let laser_ent = snap
                .entities
                .iter()
                .find(|e| e.id == LASER_BEAM_ENTITY_ID)
                .expect("emissive laser beam entity must be emitted when laser_enabled");
            let laser_mat = Mat4::from_cols_array_2d(&laser_ent.transform);
            let (scale, rot, center) = laser_mat.to_scale_rotation_translation();
            let beam_dir = (rot * Vec3::Z).normalize();
            let beam_start = center - beam_dir * (scale.z * 0.5);
            assert!(
                (beam_start - expected_laser_origin).length() < 1.0e-3,
                "laser beam origin mismatch in {mode:?}"
            );
            let laser_angle_deg = beam_dir
                .dot(expected_barrel_dir)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            assert!(
                laser_angle_deg < 0.01,
                "laser beam must be parallel to barrel in {mode:?}, got {laser_angle_deg} deg"
            );
        }
    }

    #[test]
    fn player_character_system_augments_snapshot_with_skinned_entity_prev_transform_and_shadows() {
        let mut sys = PlayerCharacterSystem::new_interactive().expect("new_interactive");
        let ci = PlayerControlInput {
            move_forward: 1.0,
            ..PlayerControlInput::default()
        };
        let fi = FirstPersonRigInput::default();

        sys.step_player(&ci, &fi, 1.0 / 60.0);
        sys.step_player(&ci, &fi, 1.0 / 60.0);

        let mut snap = RenderSceneSnapshot {
            scene_generation: 2,
            camera: None,
            directional_light: None,
            point_lights: Vec::new(),
            dynamic_lights: Vec::new(),
            meshes: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            entities: Vec::new(),
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };
        sys.augment_snapshot(&mut snap);

        let player_ent = snap
            .entities
            .iter()
            .find(|e| e.id == PLAYER_ENTITY_ID)
            .expect("player skinned entity must be present in FP snapshot");
        assert!(player_ent.visible);
        assert!(player_ent.cast_shadows);
        assert!(player_ent.prev_transform.is_some());
        assert_eq!(player_ent.mesh, CHAR_HERO_MESH_HANDLE);

        let weapon_parts: Vec<&RenderEntityDesc> = snap
            .entities
            .iter()
            .filter(|e| e.id >= WEAPON_BASE_ENTITY_ID && e.id < WEAPON_BASE_ENTITY_ID + 8)
            .collect();
        assert_eq!(weapon_parts.len(), 8);
        for part in weapon_parts {
            assert!(part.cast_shadows);
            assert!(part.prev_transform.is_some());
        }

        let cam = snap.camera.expect("camera must be updated by PlayerCharacterSystem");
        assert!((cam.znear - 0.04).abs() < 1.0e-5);
    }

    #[test]
    fn skinned_mesh_record_preserves_4_bone_joints_and_normalized_weights() {
        let bp = SkinnedMeshBlueprint {
            name: "test_rig".to_string(),
            positions: vec![[0.0, 0.0, 0.0], [1.0, f32::NAN, 0.0], [0.0, 2.0, 0.0]],
            normals: vec![[0.0, 1.0, 0.0], [0.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            uvs: vec![[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2, 999],
            joints: vec![[1, 2, 3, 4], [0, 500, 2, 3], [5, 6, 7, 8]],
            weights: vec![
                [2.0, 2.0, 2.0, 2.0],
                [f32::NAN, 1.0, -0.5, f32::INFINITY],
                [0.0, 0.0, 0.0, 0.0],
            ],
            morph_deltas: vec![
                SkinnedMorphDelta {
                    channel: 3,
                    vertex_index: 0,
                    pos_delta: [0.01, 0.02, 0.0],
                    normal_delta: [0.0, 0.0, 0.0],
                },
                SkinnedMorphDelta {
                    channel: 99, // invalid channel -> filtered out
                    vertex_index: 0,
                    pos_delta: [1.0, 1.0, 1.0],
                    normal_delta: [0.0, 0.0, 0.0],
                },
            ],
            bounds_min: [0.0; 3],
            bounds_max: [1.0, 2.0, 0.0],
        };

        let rec = CookedSkinnedMeshRecord::from_blueprint("test_rig", &bp);
        assert_eq!(rec.joints[0], [1, 2, 3, 4]);
        assert_eq!(rec.indices, vec![0, 1, 2]);
        assert_eq!(rec.morph_deltas.len(), 1);

        for (i, w) in rec.weights.iter().enumerate() {
            let sum: f32 = w.iter().sum();
            assert!(
                (sum - 1.0).abs() < 1.0e-5,
                "vertex {i} weights must sum to 1.0, got {sum} ({w:?})"
            );
            assert!(w.iter().all(|v| v.is_finite() && *v >= 0.0));
        }
        for j in &rec.joints {
            assert!(j.iter().all(|&idx| (idx as usize) < MAX_SKINNING_BONES));
        }

        // Verify serde round-trip and GPU descriptor conversion.
        let json = serde_json::to_string(&rec).expect("serialize CookedSkinnedMeshRecord");
        let parsed: CookedSkinnedMeshRecord =
            serde_json::from_str(&json).expect("deserialize CookedSkinnedMeshRecord");
        assert_eq!(parsed, rec);

        let desc = rec.to_skinned_mesh_desc(42);
        assert_eq!(desc.entity_id, 42);
        assert_eq!(desc.joints.len(), 3);
        let asset = rec.to_render_mesh_asset(CHAR_HERO_MESH_HANDLE);
        assert_eq!(asset.vertices.len(), 3);
    }

    #[test]
    fn hollow_optic_muzzle_flash_and_reload_magazine_drop_work() {
        let mut sys = PlayerCharacterSystem::new_interactive().expect("new_interactive");
        let ci = PlayerControlInput {
            aiming: true,
            ..PlayerControlInput::default()
        };

        // 1. Fire a shot -> muzzle flash emitted + ammo decremented.
        let fi_fire = FirstPersonRigInput {
            aiming: true,
            firing: true,
            light_enabled: true,
            ..FirstPersonRigInput::default()
        };
        sys.step_player(&ci, &fi_fire, 1.0 / 30.0);
        let rig_fire = sys.last_rig_out.expect("rig_out after firing");
        assert_eq!(rig_fire.action_state, WeaponActionState::Firing);
        let parts_fire = build_carbine_part_transforms(&rig_fire, sys.fp_rig.weapon());
        assert_eq!(parts_fire.len(), 16);
        assert!(
            parts_fire.iter().any(|&(_, _, m)| m == CHAR_MAT_LASER_RED),
            "hollow optic must include glowing red reticle dot"
        );
        assert_eq!(
            parts_fire
                .iter()
                .filter(|&&(_, _, m)| m == CHAR_MAT_MUZZLE_FLASH)
                .count(),
            4
        );

        // 2. Trigger tactical reload and advance into mid-reload -> magazine drops along weapon -Y.
        let fi_reload = FirstPersonRigInput {
            reload_pressed: true,
            light_enabled: true,
            ..FirstPersonRigInput::default()
        };
        sys.step_player(&ci, &fi_reload, 1.0 / 30.0);
        let fi_idle = FirstPersonRigInput {
            light_enabled: true,
            ..FirstPersonRigInput::default()
        };
        for _ in 0..25 {
            sys.step_player(&ci, &fi_idle, 1.0 / 30.0);
        }
        let rig_reload = sys.last_rig_out.expect("rig_out during reload");
        assert!(matches!(
            rig_reload.action_state,
            WeaponActionState::TacticalReload { progress } if progress > 0.1 && progress < 0.9
        ));
        let parts_reload = build_carbine_part_transforms(&rig_reload, sys.fp_rig.weapon());
        assert_eq!(parts_reload.len(), 12);
        let mag_mat = Mat4::from_cols_array_2d(&parts_reload[4].1);
        let mag_world = mag_mat.w_axis.truncate();
        let rest_mag_world =
            rig_reload.weapon_world_pos + rig_reload.weapon_world_rot * Vec3::from_array(sys.fp_rig.weapon().magazine_local);
        let drop_along_neg_y = (mag_world - rest_mag_world)
            .dot(-(rig_reload.weapon_world_rot * Vec3::Y));
        assert!(
            drop_along_neg_y > 0.05,
            "magazine should drop downward along weapon -Y during reload, got {drop_along_neg_y}"
        );
    }

    #[test]
    fn fixed_step_30hz_and_120hz_render_rates_produce_matching_state() {
        let make_sys = || {
            let mut sys = PlayerCharacterSystem::new_interactive().expect("new_interactive");
            sys.add_npc_walker(
                Vec3::new(4.0, 0.0, 5.0),
                vec![
                    Vec3::new(4.0, 0.0, 10.0),
                    Vec3::new(8.0, 0.0, 10.0),
                    Vec3::new(4.0, 0.0, 5.0),
                ],
                1.8,
                CHAR_MAT_NPC_A,
            );
            sys
        };

        let mut sys_30hz = make_sys();
        let mut sys_120hz = make_sys();

        let ci = PlayerControlInput {
            move_forward: 1.0,
            move_right: 0.25,
            yaw_rad: 0.35,
            pitch_rad: -0.08,
            sprint: true,
            ..PlayerControlInput::default()
        };
        let fi = FirstPersonRigInput {
            aiming: true,
            firing: true,
            light_enabled: true,
            laser_enabled: true,
            ..FirstPersonRigInput::default()
        };

        // 2.0 seconds at 30 Hz render rate (60 frames of 1/30 s = 120 fixed ticks).
        let mut ticks_30 = 0u32;
        for _ in 0..60 {
            ticks_30 += sys_30hz.step_accumulated(&ci, &fi, 1.0 / 30.0);
        }
        // 2.0 seconds at 120 Hz render rate (240 frames of 1/120 s = 120 fixed ticks).
        let mut ticks_120 = 0u32;
        for _ in 0..240 {
            ticks_120 += sys_120hz.step_accumulated(&ci, &fi, 1.0 / 120.0);
        }
        assert_eq!(ticks_30, 120);
        assert_eq!(ticks_120, 120);

        let step_30 = sys_30hz.last_step.expect("30hz last_step");
        let step_120 = sys_120hz.last_step.expect("120hz last_step");
        assert!(
            (step_30.position - step_120.position).length() < 1.0e-4,
            "player position diverged: {:?} vs {:?}",
            step_30.position,
            step_120.position
        );
        assert!(
            (step_30.yaw_rad - step_120.yaw_rad).abs() < 1.0e-4,
            "player yaw diverged: {} vs {}",
            step_30.yaw_rad,
            step_120.yaw_rad
        );
        assert!(
            (step_30.stamina - step_120.stamina).abs() < 1.0e-4,
            "player stamina diverged: {} vs {}",
            step_30.stamina,
            step_120.stamina
        );
        assert_eq!(
            sys_30hz.fp_rig.ammo_in_mag(),
            sys_120hz.fp_rig.ammo_in_mag(),
            "player ammo diverged"
        );

        let npc_30 = &sys_30hz.npcs[0];
        let npc_120 = &sys_120hz.npcs[0];
        assert!(
            (npc_30.position - npc_120.position).length() < 1.0e-4,
            "NPC position diverged: {:?} vs {:?}",
            npc_30.position,
            npc_120.position
        );
        assert!(
            (npc_30.yaw_rad - npc_120.yaw_rad).abs() < 1.0e-4,
            "NPC yaw diverged: {} vs {}",
            npc_30.yaw_rad,
            npc_120.yaw_rad
        );

        assert_eq!(
            sys_30hz.player_bone_matrices().len(),
            sys_120hz.player_bone_matrices().len()
        );
        for (a, b) in sys_30hz
            .player_bone_matrices()
            .iter()
            .zip(sys_120hz.player_bone_matrices().iter())
        {
            for col in 0..4 {
                for row in 0..4 {
                    assert!(
                        (a[col][row] - b[col][row]).abs() < 1.0e-4,
                        "player bone matrix diverged at [{col}][{row}]: {} vs {}",
                        a[col][row],
                        b[col][row]
                    );
                }
            }
        }
        assert_eq!(
            npc_30.cached_bone_matrices.len(),
            npc_120.cached_bone_matrices.len()
        );
        for (a, b) in npc_30
            .cached_bone_matrices
            .iter()
            .zip(npc_120.cached_bone_matrices.iter())
        {
            for col in 0..4 {
                for row in 0..4 {
                    assert!(
                        (a[col][row] - b[col][row]).abs() < 1.0e-4,
                        "NPC bone matrix diverged at [{col}][{row}]: {} vs {}",
                        a[col][row],
                        b[col][row]
                    );
                }
            }
        }
    }

    #[test]
    fn scene_entities_with_smart_anim_animate_and_error_on_missing_rig() {
        use aether_core::world_doc::SmartAnimComponent;
        use aether_core::Skeleton;

        let mut scene = UnifiedScene::new("AnimatedSceneTest");
        let eid = scene.spawn("AnimatedGuard");
        if let Some(ent) = scene.entities.get_mut(&eid) {
            ent.smart_anim = Some(SmartAnimComponent {
                preset: "biped_shooter".to_string(),
                enabled: true,
                ..Default::default()
            });
        }
        scene.propagate_transforms();

        let mut sc = SceneAnimatedCharacterSystem::from_scene(&scene)
            .expect("from_scene with biped_shooter");
        assert!(!sc.is_empty());
        assert_eq!(sc.character_count(), 1);

        let rest_bones = sc
            .bone_matrices(eid)
            .expect("rest bone matrices present")
            .to_vec();

        for _ in 0..30 {
            if let Some(ent) = scene.entities.get_mut(&eid) {
                ent.transform.translation[2] += 1.6 * FIXED_SIM_DT_S;
            }
            scene.propagate_transforms();
            sc.step_fixed_tick(&scene, FIXED_SIM_DT_S);
        }

        let moved_bones = sc
            .bone_matrices(eid)
            .expect("animated bone matrices present");
        assert_eq!(rest_bones.len(), moved_bones.len());
        let mut max_diff = 0.0f32;
        for (a, b) in rest_bones.iter().zip(moved_bones.iter()) {
            for col in 0..4 {
                for row in 0..4 {
                    max_diff = max_diff.max((a[col][row] - b[col][row]).abs());
                }
            }
        }
        assert!(
            max_diff > 1.0e-3,
            "animated bone matrices must change from rest pose, max_diff={max_diff}"
        );

        let mut snap = RenderSceneSnapshot {
            scene_generation: 30,
            camera: None,
            directional_light: None,
            point_lights: Vec::new(),
            dynamic_lights: Vec::new(),
            meshes: Vec::new(),
            textures: Vec::new(),
            materials: Vec::new(),
            entities: Vec::new(),
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        };
        sc.augment_snapshot(&mut snap);
        let ent_desc = snap
            .entities
            .iter()
            .find(|e| e.id == eid.0)
            .expect("animated scene entity present in snapshot");
        assert!(ent_desc.prev_transform.is_some());
        assert!(ent_desc.cast_shadows);

        // Missing/empty skeleton for synthetic_coliseum_rig must return Err instead of panicking.
        assert!(
            try_build_skinned_mesh_for_preset(
                "synthetic_coliseum_rig",
                &Skeleton {
                    joints: Vec::new(),
                    inverse_bind_matrices: Vec::new(),
                },
                None,
            )
                .is_err()
        );
    }
}
