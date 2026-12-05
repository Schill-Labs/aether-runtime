//! Smart Motion Brain — Unified procedural + motion-matched animation controller for AetherEngine.
//!
//! Works across all 4 built-in rig archetypes (Humanoid, Quadruped, Mech, FPS Arms) as well as
//! custom imported glTF/Mixamo/UE5/Unity skeletons. Implements an 8-stage real-time pipeline:
//! 1. Strict NaN/Infinity input sanitization
//! 2. Spring-damped trajectory predictor (+0.2/+0.4/+0.6s) & turn/pivot analysis
//! 3. World-aware contextual decision engine (slopes, stairs, cover, mantle/vault, wall-tuck, airborne/landing)
//! 4. Filtered trajectory Motion Matching + critically-damped Inertialization on every cut
//! 5. Orientation warping & stride warping
//! 6. Momentum lean, banking & archetype-specific secondary dynamics
//! 7. Living autonomy, physiology (HR/breath/fatigue/shiver), gaze hierarchy & 52-channel ARKit FACS
//! 8. Multi-limb foot locking, terrain Foot-IK + pelvis drop + ankle alignment, contextual Hand-IK,
//!    physical hit reactions & ragdoll blend/recovery.

use crate::anim_editor::{AnimEditorState, AnimNotify, FacsCurveTrack};
use crate::animation::{
    AnimChannel, AnimationClip, ChannelValues, GpuPoseOutput, Interpolation, JointPose,
    RootMotionDelta, Skeleton,
};
use crate::character_ai::{MorphTargetRig, FACS_CHANNELS};
use crate::grasp_affordance::{
    apply_hand_grasp_to_skeleton, builtin_held_item_affordance, solve_hand_grasp,
    solve_held_item_pose, GraspStyle, GraspSurface, HandSide, HeldItemWorldPose,
    HeldObjectFeelState, ObjectAffordance, SolvedHandPose,
};
use crate::human_ai::{HumanAttention, HumanPhysiology, SoundStimulus, SoundStimulusKind};
use crate::mixamo::{
    classify_mixamo_clip, count_finger_bones, detect_footstep_notifies,
    find_synthetic_coliseum_rig_json, is_mixamo_skeleton, load_synthetic_baked_rig,
    map_mixamo_skeleton, retarget_mixamo_clip, MixamoIngestReport,
};
use crate::motion::{
    solve_hand_weapon_ik, solve_two_bone_ik, ClothGrid, HandWeaponIkTarget, Inertializer,
    MotionDatabase, MotionFeature, PhysicalHitReaction, VerletChain,
};
use crate::physics_ext::{CharacterCollisionWorld, RagdollMode, RagdollRig};
use crate::weather::WindField3D;
use crate::world_doc::SmartAnimComponent;
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};

// ============================================================================
// 1. Core Enums & Configuration
// ============================================================================

/// High-level skeletal rig archetype driving bone mapping, clip catalog, and secondary dynamics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RigArchetype {
    #[default]
    Humanoid,
    Quadruped,
    Mech,
    FpsArms,
}

impl RigArchetype {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Humanoid => "humanoid",
            Self::Quadruped => "quadruped",
            Self::Mech => "mech",
            Self::FpsArms => "fps_arms",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        let low = s.trim().to_ascii_lowercase();
        if low.contains("quad") || low.contains("creature") || low.contains("animal") {
            Self::Quadruped
        } else if low.contains("mech") || low.contains("walker") {
            Self::Mech
        } else if low.contains("fps") || low.contains("first_person") || low.contains("viewmodel") {
            Self::FpsArms
        } else {
            Self::Humanoid
        }
    }

    pub fn from_preset(preset: &str) -> Self {
        let low = preset.trim().to_ascii_lowercase();
        match low.as_str() {
            "quadruped_creature" => Self::Quadruped,
            "mech_biped" => Self::Mech,
            "fps_arms_weapon" => Self::FpsArms,
            "biped_shooter"
            | "action_rpg_hero"
            | "open_world_survival"
            | "synthetic_coliseum_rig" => Self::Humanoid,
            _ => Self::from_str_lossy(&low),
        }
    }
}

/// High-level contextual animation state chosen by the world-aware decision engine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SmartContextState {
    #[default]
    Idle,
    Locomotion,
    TurnInPlace,
    PivotBrake,
    Crouching,
    Airborne,
    Landing,
    CoverBrace,
    CoverPeek,
    Mantling,
    Vaulting,
    WeaponWallTuck,
    CombatAction,
    Staggering,
    Ragdoll,
    GettingUp,
}

impl SmartContextState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Locomotion => "locomotion",
            Self::TurnInPlace => "turn_in_place",
            Self::PivotBrake => "pivot_brake",
            Self::Crouching => "crouching",
            Self::Airborne => "airborne",
            Self::Landing => "landing",
            Self::CoverBrace => "cover_brace",
            Self::CoverPeek => "cover_peek",
            Self::Mantling => "mantling",
            Self::Vaulting => "vaulting",
            Self::WeaponWallTuck => "weapon_wall_tuck",
            Self::CombatAction => "combat_action",
            Self::Staggering => "staggering",
            Self::Ragdoll => "ragdoll",
            Self::GettingUp => "getting_up",
        }
    }
}

/// Runtime feature toggles & tuning parameters for [`SmartAnimController`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SmartAnimConfig {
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
}

impl Default for SmartAnimConfig {
    fn default() -> Self {
        Self {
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
        }
    }
}

impl SmartAnimConfig {
    pub fn from_component(c: &SmartAnimComponent) -> Self {
        Self {
            motion_matching: c.motion_matching,
            stride_warping: c.stride_warping,
            orientation_warping: c.orientation_warping,
            foot_ik: c.foot_ik,
            foot_locking: c.foot_locking,
            pelvis_adjustment: c.pelvis_adjustment,
            environmental_awareness: c.environmental_awareness,
            living_autonomy: c.living_autonomy,
            physics_reactions: c.physics_reactions,
            responsiveness: sanitize_f32(c.responsiveness, 0.12).clamp(0.03, 0.6),
            max_pelvis_drop: sanitize_f32(c.max_pelvis_drop, 0.38).clamp(0.0, 1.2),
            gaze_target: c.gaze_target.and_then(sanitize_arr3_opt),
            held_item: c.held_item.clone(),
        }
    }

    pub fn to_component(&self, preset: &str, archetype: RigArchetype) -> SmartAnimComponent {
        SmartAnimComponent {
            enabled: true,
            preset: preset.to_string(),
            archetype: archetype.as_str().to_string(),
            motion_matching: self.motion_matching,
            stride_warping: self.stride_warping,
            orientation_warping: self.orientation_warping,
            foot_ik: self.foot_ik,
            foot_locking: self.foot_locking,
            pelvis_adjustment: self.pelvis_adjustment,
            environmental_awareness: self.environmental_awareness,
            living_autonomy: self.living_autonomy,
            physics_reactions: self.physics_reactions,
            responsiveness: sanitize_f32(self.responsiveness, 0.12).clamp(0.03, 0.6),
            max_pelvis_drop: sanitize_f32(self.max_pelvis_drop, 0.38).clamp(0.0, 1.2),
            gaze_target: self.gaze_target.and_then(sanitize_arr3_opt),
            held_item: self.held_item.clone(),
            ..SmartAnimComponent::default()
        }
    }
}

// ============================================================================
// 2. World Query Abstraction
// ============================================================================

/// Ground surface hit returned by [`AnimWorldQuery::probe_ground`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub y: f32,
    pub normal: Vec3,
    pub surface_tag: &'static str,
}

/// Obstacle / wall / ledge hit returned by [`AnimWorldQuery::probe_obstacle`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObstacleSample {
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub top_y: Option<f32>,
    pub depth_m: f32,
}

/// Abstract environment probe interface decoupling animation from physics/terrain storage.
pub trait AnimWorldQuery {
    fn probe_ground(&self, pos_xz: [f32; 2], max_y: f32, min_y: f32) -> Option<SurfaceSample>;
    fn probe_obstacle(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<ObstacleSample>;
}

/// Trivial infinite flat floor query.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FlatGroundQuery {
    pub ground_y: f32,
}

impl AnimWorldQuery for FlatGroundQuery {
    fn probe_ground(&self, _pos_xz: [f32; 2], max_y: f32, min_y: f32) -> Option<SurfaceSample> {
        let gy = sanitize_f32(self.ground_y, 0.0);
        if gy <= max_y && gy >= min_y {
            Some(SurfaceSample {
                y: gy,
                normal: Vec3::Y,
                surface_tag: "flat",
            })
        } else {
            None
        }
    }

    fn probe_obstacle(&self, _origin: Vec3, _dir: Vec3, _max_dist: f32) -> Option<ObstacleSample> {
        None
    }
}

/// Procedural sandbox terrain profile for testing slopes, stairs, walls, and ledges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum SandboxTerrainKind {
    #[default]
    Flat,
    Slope {
        pitch_deg: f32,
    },
    Stairs {
        step_h: f32,
        step_depth: f32,
    },
}

/// Configurable analytical terrain & obstacle query for editor sandboxes and unit tests.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SandboxTerrainQuery {
    pub terrain: SandboxTerrainKind,
    pub base_y: f32,
    pub wall_dist_m: Option<f32>,
    pub ledge_height_m: Option<f32>,
    pub ledge_depth_m: f32,
}

impl Default for SandboxTerrainQuery {
    fn default() -> Self {
        Self {
            terrain: SandboxTerrainKind::Flat,
            base_y: 0.0,
            wall_dist_m: None,
            ledge_height_m: None,
            ledge_depth_m: 1.4,
        }
    }
}

impl AnimWorldQuery for SandboxTerrainQuery {
    fn probe_ground(&self, pos_xz: [f32; 2], max_y: f32, min_y: f32) -> Option<SurfaceSample> {
        let base = sanitize_f32(self.base_y, 0.0);
        let z = sanitize_f32(pos_xz[1], 0.0);
        let (y, normal, tag) = match self.terrain {
            SandboxTerrainKind::Flat => (base, Vec3::Y, "flat"),
            SandboxTerrainKind::Slope { pitch_deg } => {
                let rad = sanitize_f32(pitch_deg, 0.0).clamp(-55.0, 55.0).to_radians();
                let y = base + z * rad.tan();
                let n = Vec3::new(0.0, rad.cos(), -rad.sin()).normalize_or_zero();
                (y, if n.length_squared() > 0.5 { n } else { Vec3::Y }, "slope")
            }
            SandboxTerrainKind::Stairs { step_h, step_depth } => {
                let sh = sanitize_f32(step_h, 0.18).clamp(0.04, 0.45);
                let sd = sanitize_f32(step_depth, 0.35).max(0.12);
                let idx = (z / sd).floor().max(0.0);
                (base + idx * sh, Vec3::Y, "stairs")
            }
        };
        if y <= max_y && y >= min_y {
            Some(SurfaceSample {
                y,
                normal,
                surface_tag: tag,
            })
        } else {
            None
        }
    }

    fn probe_obstacle(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<ObstacleSample> {
        let rd = dir.try_normalize()?;
        let dist = match self.wall_dist_m {
            Some(d) if d.is_finite() && d > 0.0 => d,
            None if self.ledge_height_m.is_some() => 0.65,
            _ => return None,
        };
        if dist > max_dist {
            return None;
        }
        let base = sanitize_f32(self.base_y, 0.0);
        let top_y = self
            .ledge_height_m
            .filter(|h| h.is_finite() && *h > 0.0)
            .map(|h| base + h);
        Some(ObstacleSample {
            distance: dist,
            point: origin + rd * dist,
            normal: -rd,
            top_y,
            depth_m: sanitize_f32(self.ledge_depth_m, 1.4).max(0.1),
        })
    }
}

/// Adapter querying a live [`CharacterCollisionWorld`] (trimeshes, AABB obstacles, hulls, floor).
#[derive(Clone, Copy)]
pub struct CollisionWorldAnimQuery<'a> {
    pub world: &'a CharacterCollisionWorld<'a>,
}

impl<'a> CollisionWorldAnimQuery<'a> {
    fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<(f32, Vec3, Vec3, &'static str)> {
        let rd = dir.try_normalize()?;
        let mut best_t = max_dist.max(0.0);
        let mut best: Option<(f32, Vec3, Vec3, &'static str)> = None;

        for obs in self.world.obstacles {
            let mut tmin = 0.0f32;
            let mut tmax = best_t;
            let mut hit_n = Vec3::Y;
            let mut missed = false;
            for axis in 0..3 {
                let o = origin[axis];
                let d = rd[axis];
                if d.abs() < 1e-7 {
                    if o < obs.min[axis] || o > obs.max[axis] {
                        missed = true;
                        break;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut t1 = (obs.min[axis] - o) * inv;
                    let mut t2 = (obs.max[axis] - o) * inv;
                    let mut n = Vec3::ZERO;
                    n[axis] = -1.0;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                        n[axis] = 1.0;
                    }
                    if t1 > tmin {
                        tmin = t1;
                        hit_n = n;
                    }
                    tmax = tmax.min(t2);
                    if tmin > tmax {
                        missed = true;
                        break;
                    }
                }
            }
            if !missed && tmin >= 0.0 && tmin <= best_t {
                best_t = tmin;
                best = Some((tmin, origin + rd * tmin, hit_n, "obstacle"));
            }
        }

        for mesh in self.world.trimeshes {
            if let Some(hit) = mesh.raycast(origin, rd, best_t) {
                if hit.distance <= best_t {
                    best_t = hit.distance;
                    best = Some((hit.distance, hit.point, hit.normal, "trimesh"));
                }
            }
        }

        for hull in self.world.hulls {
            if let Some((t, n)) = hull.raycast(origin, rd, best_t) {
                if t <= best_t {
                    best_t = t;
                    best = Some((t, origin + rd * t, n, "hull"));
                }
            }
        }

        if let Some(fy) = self.world.floor_y {
            if rd.y < -1e-6 {
                let t = (fy - origin.y) / rd.y;
                if t >= 0.0 && t <= best_t {
                    best = Some((t, origin + rd * t, Vec3::Y, "floor"));
                }
            }
        }

        best
    }
}

impl<'a> AnimWorldQuery for CollisionWorldAnimQuery<'a> {
    fn probe_ground(&self, pos_xz: [f32; 2], max_y: f32, min_y: f32) -> Option<SurfaceSample> {
        let span = (max_y - min_y).max(0.01);
        let origin = Vec3::new(pos_xz[0], max_y, pos_xz[1]);
        let (_, pt, n, tag) = self.raycast(origin, Vec3::NEG_Y, span)?;
        Some(SurfaceSample {
            y: pt.y,
            normal: n.try_normalize().unwrap_or(Vec3::Y),
            surface_tag: tag,
        })
    }

    fn probe_obstacle(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<ObstacleSample> {
        let rd = dir.try_normalize()?;
        let (dist, pt, n, _) = self.raycast(origin, rd, max_dist)?;
        if n.y.abs() > 0.65 {
            return None;
        }
        let horiz = Vec3::new(rd.x, 0.0, rd.z).try_normalize().unwrap_or(Vec3::Z);
        let top_probe = Vec3::new(pt.x + horiz.x * 0.18, pt.y + 2.2, pt.z + horiz.z * 0.18);
        let top_y = self
            .raycast(top_probe, Vec3::NEG_Y, 2.6)
            .filter(|(_, _, tn, _)| tn.y > 0.5)
            .map(|(_, tp, _, _)| tp.y);

        // Estimate obstacle thickness by probing downward at +0.75m and +1.35m behind the wall face
        let mut depth_m = 1.6f32;
        if let Some(ty) = top_y {
            let far_near = Vec3::new(pt.x + horiz.x * 0.85, ty + 0.35, pt.z + horiz.z * 0.85);
            if let Some((_, fp, _, _)) = self.raycast(far_near, Vec3::NEG_Y, 2.8) {
                if fp.y < ty - 0.35 {
                    depth_m = 0.65;
                }
            }
        }
        Some(ObstacleSample {
            distance: dist,
            point: pt,
            normal: n.try_normalize().unwrap_or(-rd),
            top_y,
            depth_m,
        })
    }
}

// ============================================================================
// 3. Semantic Bone Role Mapping & Limb Chains
// ============================================================================

/// Semantic limb chain (leg or arm) used by Foot-IK, Foot-Locking, Stride Warping, and Hand-IK.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimbChain {
    pub name: String,
    pub root: usize,
    pub mid: usize,
    pub end: usize,
    pub toe: Option<usize>,
    pub is_front: bool,
    pub is_left: bool,
    pub reverse_knee: bool,
}

/// Auto-detected semantic bone indices working across Humanoid (22/24/Mixamo/UE5/Unity),
/// Quadruped (18-bone), Mech (14-bone), and FPS Arms (12-bone) skeletons.
#[derive(Clone, Debug, Default)]
pub struct BoneRoleMap {
    pub root: usize,
    pub pelvis: usize,
    pub spine: Vec<usize>,
    pub chest: Option<usize>,
    pub neck: Option<usize>,
    pub head: Option<usize>,
    pub jaw: Option<usize>,
    pub turret: Option<usize>,
    pub tail: Vec<usize>,
    pub legs: Vec<LimbChain>,
    pub left_arm: Option<LimbChain>,
    pub right_arm: Option<LimbChain>,
    pub weapon_root: Option<usize>,
    pub weapon_bolt: Option<usize>,
    pub weapon_mag: Option<usize>,
    pub weapon_muzzle: Option<usize>,
    pub camera_root: Option<usize>,
    pub left_cannon: Option<usize>,
    pub right_cannon: Option<usize>,
}

impl BoneRoleMap {
    pub fn detect(skeleton: &Skeleton, archetype: RigArchetype) -> Self {
        let names: Vec<String> = skeleton
            .joints
            .iter()
            .map(|j| j.name.to_ascii_lowercase())
            .collect();
        let find = |preds: &[&str]| -> Option<usize> {
            for p in preds {
                if let Some(idx) = names.iter().position(|n| n.contains(p)) {
                    return Some(idx);
                }
            }
            None
        };
        let find_all = |pred: &str| -> Vec<usize> {
            names
                .iter()
                .enumerate()
                .filter(|(_, n)| n.contains(pred))
                .map(|(i, _)| i)
                .collect()
        };

        let mut map = Self::default();
        if skeleton.joints.is_empty() {
            return map;
        }

        map.pelvis = find(&["hips", "pelvis", "camera_root", "cameraroot"]).unwrap_or(0);
        map.root = skeleton.joints[map.pelvis].parent.unwrap_or(map.pelvis);

        // Spine & chest
        for (i, n) in names.iter().enumerate() {
            if n.contains("spine") || n.contains("torso") || n.contains("chest") {
                map.spine.push(i);
            }
        }
        map.chest = find(&["upperchest", "chest", "spine2", "spine_03", "spine3", "torso"]);
        map.neck = find(&["neck"]);
        map.head = names
            .iter()
            .position(|n| n.contains("head") && !n.contains("end") && !n.contains("top"));
        map.jaw = find(&["jaw"]);
        map.turret = find(&["turret"]);
        map.tail = find_all("tail");
        map.camera_root = find(&["cameraroot", "camera_root"]);
        map.weapon_root = find(&["weaponroot", "weapon_root", "weaponsocket", "weapon_socket"]);
        map.weapon_bolt = find(&["weaponbolt", "weapon_bolt", "bolt"]);
        map.weapon_mag = find(&["weaponmag", "weapon_mag", "mag"]);
        map.weapon_muzzle = find(&["muzzle"]);
        map.left_cannon = find(&["leftcannon", "left_cannon"]);
        map.right_cannon = find(&["rightcannon", "right_cannon"]);

        match archetype {
            RigArchetype::Quadruped => {
                let leg_specs = [
                    ("FrontLeft", "frontleftupper", "frontleftlower", true, true),
                    ("FrontRight", "frontrightupper", "frontrightlower", true, false),
                    ("BackLeft", "backleftupper", "backleftlower", false, true),
                    ("BackRight", "backrightupper", "backrightlower", false, false),
                ];
                for (label, up, lo, is_front, is_left) in leg_specs {
                    if let (Some(u), Some(l)) = (find(&[up]), find(&[lo])) {
                        map.legs.push(LimbChain {
                            name: label.to_string(),
                            root: u,
                            mid: l,
                            end: l,
                            toe: None,
                            is_front,
                            is_left,
                            reverse_knee: false,
                        });
                    }
                }
            }
            RigArchetype::Mech => {
                if let (Some(lh), Some(lk), Some(la)) = (
                    find(&["lefthip", "left_hip"]),
                    find(&["leftknee", "left_knee"]),
                    find(&["leftankle", "left_ankle", "leftfoot"]),
                ) {
                    map.legs.push(LimbChain {
                        name: "LeftLeg".to_string(),
                        root: lh,
                        mid: lk,
                        end: la,
                        toe: find(&["leftfoot", "left_foot"]).filter(|&f| f != la),
                        is_front: false,
                        is_left: true,
                        reverse_knee: true,
                    });
                }
                if let (Some(rh), Some(rk), Some(ra)) = (
                    find(&["righthip", "right_hip"]),
                    find(&["rightknee", "right_knee"]),
                    find(&["rightankle", "right_ankle", "rightfoot"]),
                ) {
                    map.legs.push(LimbChain {
                        name: "RightLeg".to_string(),
                        root: rh,
                        mid: rk,
                        end: ra,
                        toe: find(&["rightfoot", "right_foot"]).filter(|&f| f != ra),
                        is_front: false,
                        is_left: false,
                        reverse_knee: true,
                    });
                }
            }
            RigArchetype::FpsArms => {
                // Arms only, no legs
                if let (Some(lu), Some(lf), Some(lh)) = (
                    find(&["leftupperarm", "left_upper_arm", "upperarm_l", "leftarm"]),
                    find(&["leftforearm", "left_forearm", "lowerarm_l"]),
                    find(&["lefthand", "left_hand", "hand_l"]),
                ) {
                    map.left_arm = Some(LimbChain {
                        name: "LeftArm".to_string(),
                        root: lu,
                        mid: lf,
                        end: lh,
                        toe: None,
                        is_front: true,
                        is_left: true,
                        reverse_knee: false,
                    });
                }
                if let (Some(ru), Some(rf), Some(rh)) = (
                    find(&["rightupperarm", "right_upper_arm", "upperarm_r", "rightarm"]),
                    find(&["rightforearm", "right_forearm", "lowerarm_r"]),
                    find(&["righthand", "right_hand", "hand_r"]),
                ) {
                    map.right_arm = Some(LimbChain {
                        name: "RightArm".to_string(),
                        root: ru,
                        mid: rf,
                        end: rh,
                        toe: None,
                        is_front: true,
                        is_left: false,
                        reverse_knee: false,
                    });
                }
            }
            RigArchetype::Humanoid => {
                // Left leg across 22-bone / MetaHuman / Mixamo / UE5 / Unity
                let lt = find(&["leftthigh", "leftupleg", "leftupperleg", "thigh_l", "left_thigh"]);
                let ls = find(&["leftshin", "leftcalf", "leftlowerleg", "calf_l", "left_shin"])
                    .or_else(|| {
                        names
                            .iter()
                            .position(|n| n.contains("leftleg") && !n.contains("up"))
                    });
                let lf = find(&["leftfoot", "foot_l", "left_foot"]);
                let ltoe = find(&["lefttoe", "lefttoebase", "ball_l", "left_toe"]);
                if let (Some(r), Some(m), Some(e)) = (lt, ls, lf) {
                    map.legs.push(LimbChain {
                        name: "LeftLeg".to_string(),
                        root: r,
                        mid: m,
                        end: e,
                        toe: ltoe,
                        is_front: false,
                        is_left: true,
                        reverse_knee: false,
                    });
                }

                let rt = find(&["rightthigh", "rightupleg", "rightupperleg", "thigh_r", "right_thigh"]);
                let rs = find(&["rightshin", "rightcalf", "rightlowerleg", "calf_r", "right_shin"])
                    .or_else(|| {
                        names
                            .iter()
                            .position(|n| n.contains("rightleg") && !n.contains("up"))
                    });
                let rf = find(&["rightfoot", "foot_r", "right_foot"]);
                let rtoe = find(&["righttoe", "righttoebase", "ball_r", "right_toe"]);
                if let (Some(r), Some(m), Some(e)) = (rt, rs, rf) {
                    map.legs.push(LimbChain {
                        name: "RightLeg".to_string(),
                        root: r,
                        mid: m,
                        end: e,
                        toe: rtoe,
                        is_front: false,
                        is_left: false,
                        reverse_knee: false,
                    });
                }

                // Arms
                let lu = find(&["leftupperarm", "upperarm_l", "left_upper_arm"]).or_else(|| {
                    names
                        .iter()
                        .position(|n| n.contains("leftarm") && !n.contains("fore"))
                });
                let lf_arm = find(&["leftforearm", "lowerarm_l", "left_forearm", "leftlowerarm"]);
                let lh = find(&["lefthand", "hand_l", "left_hand"]);
                if let (Some(r), Some(m), Some(e)) = (lu, lf_arm, lh) {
                    map.left_arm = Some(LimbChain {
                        name: "LeftArm".to_string(),
                        root: r,
                        mid: m,
                        end: e,
                        toe: None,
                        is_front: true,
                        is_left: true,
                        reverse_knee: false,
                    });
                }

                let ru = find(&["rightupperarm", "upperarm_r", "right_upper_arm"]).or_else(|| {
                    names
                        .iter()
                        .position(|n| n.contains("rightarm") && !n.contains("fore"))
                });
                let rf_arm = find(&["rightforearm", "lowerarm_r", "right_forearm", "rightlowerarm"]);
                let rh = find(&["righthand", "hand_r", "right_hand"]);
                if let (Some(r), Some(m), Some(e)) = (ru, rf_arm, rh) {
                    map.right_arm = Some(LimbChain {
                        name: "RightArm".to_string(),
                        root: r,
                        mid: m,
                        end: e,
                        toe: None,
                        is_front: true,
                        is_left: false,
                        reverse_knee: false,
                    });
                }
            }
        }

        map
    }
}

// ============================================================================
// 4. Rich Biomechanical Clip Catalog (All 4 Archetypes)
// ============================================================================

/// Indexed clip entry pairing an [`AnimationClip`] with its motion-matching metadata & notifies.
#[derive(Clone, Debug)]
pub struct SmartClipEntry {
    pub clip: AnimationClip,
    pub allowed_states: Vec<SmartContextState>,
    pub nominal_vel_local: Vec3,
    pub nominal_yaw_rate: f32,
    pub looping: bool,
    pub notifies: Vec<AnimNotify>,
}

fn make_notify(id: u32, time: f32, event: &str, payload: &str) -> AnimNotify {
    AnimNotify {
        id,
        time,
        event: event.to_string(),
        payload: payload.to_string(),
    }
}

fn rot_channel(joint_index: usize, times: Vec<f32>, rots: Vec<Quat>) -> AnimChannel {
    AnimChannel {
        joint_index,
        interpolation: Interpolation::Linear,
        times,
        values: ChannelValues::Rotation(rots),
    }
}

fn trans_channel(joint_index: usize, times: Vec<f32>, vals: Vec<Vec3>) -> AnimChannel {
    AnimChannel {
        joint_index,
        interpolation: Interpolation::Linear,
        times,
        values: ChannelValues::Translation(vals),
    }
}

fn sample_times(dur: f32, steps: usize) -> Vec<f32> {
    (0..=steps)
        .map(|i| dur * (i as f32 / steps as f32))
        .collect()
}

fn rest_t(skeleton: &Skeleton, idx: usize) -> Vec3 {
    skeleton
        .joints
        .get(idx)
        .map(|j| j.rest_translation)
        .unwrap_or(Vec3::ZERO)
}

/// Build a biomechanical clip catalog covering every locomotion tier and contextual action
/// for the given [`RigArchetype`].
pub fn build_smart_clip_catalog(
    archetype: RigArchetype,
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> Vec<SmartClipEntry> {
    match archetype {
        RigArchetype::Humanoid => build_humanoid_catalog(skeleton, roles),
        RigArchetype::Quadruped => build_quadruped_catalog(skeleton, roles),
        RigArchetype::Mech => build_mech_catalog(skeleton, roles),
        RigArchetype::FpsArms => build_fps_catalog(skeleton, roles),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_humanoid_gait(
    name: &str,
    dur: f32,
    hip_amp_deg: f32,
    knee_amp_deg: f32,
    arm_amp_deg: f32,
    bob_m: f32,
    lean_deg: f32,
    strafe_sign: f32,
    crouch_drop: f32,
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> AnimationClip {
    let steps = 24;
    let times = sample_times(dur, steps);
    let mut channels = Vec::new();
    let p_rest = rest_t(skeleton, roles.pelvis);

    let speed_factor = (hip_amp_deg.abs() / 48.0).clamp(0.0, 1.0);
    let is_back = hip_amp_deg < 0.0;
    let dir_sign = if is_back { -1.0 } else { 1.0 };
    let hip_amp = hip_amp_deg.abs().to_radians();
    let knee_amp = knee_amp_deg.to_radians();
    let arm_amp = arm_amp_deg.abs().to_radians();

    let mut pelvis_t = Vec::with_capacity(steps + 1);
    let mut pelvis_r = Vec::with_capacity(steps + 1);
    let mut spine_r = Vec::with_capacity(steps + 1);
    let mut chest_r = Vec::with_capacity(steps + 1);
    let mut head_r = Vec::with_capacity(steps + 1);

    for &t in &times {
        let ph = (t / dur) * TAU;
        // Smooth double-frequency bounce (no sharp |sin| cusps): lowest at heel-strike weight acceptance.
        let bob = (-((ph * 2.0) - 0.55).cos() * 0.5 + 0.5) * bob_m - bob_m * 0.35;
        let lat_sway = if strafe_sign.abs() > 0.1 {
            strafe_sign * ph.sin() * 0.032
        } else {
            ph.sin() * (0.022 - speed_factor * 0.008)
        };
        pelvis_t.push(p_rest + Vec3::new(lat_sway, bob - crouch_drop, 0.0));

        // Pelvic counter-rotation (yaw), Trendelenburg hip drop (roll), and forward pitch.
        let pelv_yaw = ph.sin() * (0.08 + speed_factor * 0.06) * dir_sign;
        let pelv_roll = ph.cos() * (0.045 - speed_factor * 0.012);
        let pelv_pitch = lean_deg.to_radians() * 0.22;
        pelvis_r.push(Quat::from_euler(EulerRot::YXZ, pelv_yaw, pelv_pitch, pelv_roll));

        // Lower spine & upper chest counter-rotate smoothly against the pelvis.
        let sp_yaw = -pelv_yaw * 0.55;
        let ch_yaw = -pelv_yaw * 0.65;
        let sp_pitch = lean_deg.to_radians() * 0.42 + (ph * 2.0).sin() * 0.018 * speed_factor;
        let ch_pitch = lean_deg.to_radians() * 0.36;
        spine_r.push(Quat::from_euler(EulerRot::YXZ, sp_yaw, sp_pitch, -pelv_roll * 0.45));
        chest_r.push(Quat::from_euler(EulerRot::YXZ, ch_yaw, ch_pitch, -pelv_roll * 0.35));

        // Subtle head horizon stabilization so eyes stay locked forward.
        head_r.push(Quat::from_euler(
            EulerRot::YXZ,
            -pelv_yaw * 0.15,
            -lean_deg.to_radians() * 0.55,
            -pelv_roll * 0.15,
        ));
    }

    channels.push(trans_channel(roles.pelvis, times.clone(), pelvis_t));
    channels.push(rot_channel(roles.pelvis, times.clone(), pelvis_r));
    if let Some(&sp) = roles.spine.first() {
        channels.push(rot_channel(sp, times.clone(), spine_r));
    }
    if let Some(ch) = roles.chest {
        channels.push(rot_channel(ch, times.clone(), chest_r));
    }
    if let Some(hd) = roles.head {
        channels.push(rot_channel(hd, times.clone(), head_r));
    }

    for leg in &roles.legs {
        let phase_off = if leg.is_left { 0.0 } else { PI };
        let mut hip_r = Vec::with_capacity(steps + 1);
        let mut knee_r = Vec::with_capacity(steps + 1);
        let mut foot_r = Vec::with_capacity(steps + 1);
        let mut toe_r = Vec::with_capacity(steps + 1);

        for &t in &times {
            let ph = ((t / dur) * TAU + phase_off).rem_euclid(TAU);
            let u = ph / TAU; // 0.0 = heel strike, 0.5 = toe-off, 0.75 = mid-swing

            // Asymmetric human thigh pitch: forward flexion peaks near late swing (u~0.92),
            // backward extension peaks cleanly at toe-off (u~0.48).
            let swing_wave = (ph + 0.35).cos();
            let hip_pitch = (-swing_wave * hip_amp * dir_sign)
                - (0.08 * speed_factor)
                - crouch_drop * 1.45;
            let hip_roll = strafe_sign * ph.sin() * 0.16;

            // Two-peak physiological knee curve:
            // 1) Weight-acceptance cushion bend right after heel-strike (u ~ 0.12)
            let stance_bump = (-(u - 0.12).powi(2) / 0.008).exp() * (0.16 + 0.16 * speed_factor);
            // 2) Swing-phase heel tuck clearance bend peaking at u ~ 0.68, extending before heel strike
            let swing_bump = (-(u - 0.68).powi(2) / 0.018).exp() * knee_amp;
            let knee_bend = (0.05 + stance_bump + swing_bump + crouch_drop * 2.2).clamp(0.03, 1.85);

            // Realistic ankle roll-through: heel-strike dorsiflexion -> flat -> toe-off plantarflexion
            let heel_strike = (-(u - 0.03).powi(2) / 0.004).exp() * (-0.18);
            let toe_off = (-(u - 0.46).powi(2) / 0.009).exp() * (0.34 + 0.14 * speed_factor);
            let swing_clear = (-(u - 0.72).powi(2) / 0.016).exp() * (-0.10);
            let ankle_pitch = (heel_strike + toe_off + swing_clear).clamp(-0.38, 0.55);
            let toe_pitch = (-toe_off * 0.85).clamp(-0.48, 0.15);

            hip_r.push(Quat::from_euler(EulerRot::XYZ, hip_pitch, 0.0, hip_roll));
            knee_r.push(Quat::from_rotation_x(knee_bend));
            foot_r.push(Quat::from_rotation_x(ankle_pitch));
            toe_r.push(Quat::from_rotation_x(toe_pitch));
        }

        channels.push(rot_channel(leg.root, times.clone(), hip_r));
        channels.push(rot_channel(leg.mid, times.clone(), knee_r));
        channels.push(rot_channel(leg.end, times.clone(), foot_r));
        if let Some(toe) = leg.toe {
            channels.push(rot_channel(toe, times.clone(), toe_r));
        }
    }

    // Athletic arm swing with natural inward adduction and dynamic elbow flexion
    for (arm_opt, phase_off, side_sign) in [(&roles.left_arm, PI, -1.0_f32), (&roles.right_arm, 0.0, 1.0_f32)] {
        if let Some(arm) = arm_opt {
            let mut sh_r = Vec::with_capacity(steps + 1);
            let mut el_r = Vec::with_capacity(steps + 1);
            let base_elbow = -(0.28 + speed_factor * 1.15); // ~16deg walk -> ~82deg sprint
            for &t in &times {
                let ph = (t / dur) * TAU + phase_off;
                let fwd = ph.cos() * dir_sign; // +1 on forward arm drive, -1 on back swing
                let sh_pitch = -fwd * arm_amp - speed_factor * 0.12;
                let sh_yaw = -side_sign * (0.08 + fwd.max(0.0) * 0.14 * speed_factor);
                let sh_roll = side_sign * (0.06 + speed_factor * 0.05);
                let el_bend = (base_elbow - fwd.max(0.0) * (0.18 + speed_factor * 0.25)).clamp(-2.05, -0.18);
                sh_r.push(Quat::from_euler(EulerRot::YXZ, sh_yaw, sh_pitch, sh_roll));
                el_r.push(Quat::from_rotation_x(el_bend));
            }
            channels.push(rot_channel(arm.root, times.clone(), sh_r));
            channels.push(rot_channel(arm.mid, times.clone(), el_r));
        }
    }

    AnimationClip {
        name: name.to_string(),
        duration: dur,
        channels,
    }
}

#[allow(clippy::too_many_arguments)]
fn make_humanoid_pose_clip(
    name: &str,
    dur: f32,
    pelvis_offset: Vec3,
    spine_euler: Vec3,
    arm_pitch_l: f32,
    arm_pitch_r: f32,
    knee_bend: f32,
    breathe_amp: f32,
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> AnimationClip {
    let steps = 12;
    let times = sample_times(dur, steps);
    let mut channels = Vec::new();
    let p_rest = rest_t(skeleton, roles.pelvis);

    let mut pt = Vec::with_capacity(steps + 1);
    let mut pr = Vec::with_capacity(steps + 1);
    let mut sr = Vec::with_capacity(steps + 1);
    for &t in &times {
        let ph = (t / dur) * TAU;
        let sway = ph.sin() * 0.018;
        pt.push(p_rest + pelvis_offset + Vec3::new(sway, ph.cos() * breathe_amp, 0.0));
        pr.push(Quat::from_euler(EulerRot::YXZ, sway * 0.8, 0.0, -sway * 0.6));
        sr.push(Quat::from_euler(
            EulerRot::YXZ,
            spine_euler.y - sway * 0.6,
            spine_euler.x + ph.sin() * breathe_amp * 1.4,
            spine_euler.z + sway * 0.4,
        ));
    }
    channels.push(trans_channel(roles.pelvis, times.clone(), pt));
    channels.push(rot_channel(roles.pelvis, times.clone(), pr));
    if let Some(&sp) = roles.spine.first() {
        channels.push(rot_channel(sp, times.clone(), sr));
    }
    let kb = knee_bend.max(0.07);
    for leg in &roles.legs {
        channels.push(rot_channel(
            leg.root,
            vec![0.0, dur],
            vec![Quat::from_rotation_x(-kb * 0.55); 2],
        ));
        channels.push(rot_channel(
            leg.mid,
            vec![0.0, dur],
            vec![Quat::from_rotation_x(kb); 2],
        ));
    }
    if let Some(la) = &roles.left_arm {
        channels.push(rot_channel(
            la.root,
            vec![0.0, dur],
            vec![Quat::from_euler(EulerRot::YXZ, 0.06, arm_pitch_l, -0.08); 2],
        ));
        channels.push(rot_channel(
            la.mid,
            vec![0.0, dur],
            vec![Quat::from_rotation_x(-0.32); 2],
        ));
    }
    if let Some(ra) = &roles.right_arm {
        channels.push(rot_channel(
            ra.root,
            vec![0.0, dur],
            vec![Quat::from_euler(EulerRot::YXZ, -0.06, arm_pitch_r, 0.08); 2],
        ));
        channels.push(rot_channel(
            ra.mid,
            vec![0.0, dur],
            vec![Quat::from_rotation_x(-0.32); 2],
        ));
    }
    AnimationClip {
        name: name.to_string(),
        duration: dur,
        channels,
    }
}

fn build_humanoid_catalog(skeleton: &Skeleton, roles: &BoneRoleMap) -> Vec<SmartClipEntry> {
    let mut entries = Vec::with_capacity(24);
    let mut nid = 1u32;
    let mut next_id = || {
        let id = nid;
        nid += 1;
        id
    };

    // 1. Idle
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "Idle",
            2.2,
            Vec3::ZERO,
            Vec3::ZERO,
            -0.12,
            -0.12,
            0.05,
            0.012,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Idle, SmartContextState::Locomotion],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });

    // 2. WalkFwd (1.7 m/s)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("WalkFwd", 1.0, 22.0, 42.0, 18.0, 0.026, 3.5, 0.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(0.0, 0.0, 1.7),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.25, "footstep", "left"),
            make_notify(next_id(), 0.75, "footstep", "right"),
        ],
    });

    // 3. WalkBack (-1.4 m/s)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("WalkBack", 1.05, -22.0, 26.0, -14.0, 0.022, -3.0, 0.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(0.0, 0.0, -1.4),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.26, "footstep", "left_back"),
            make_notify(next_id(), 0.78, "footstep", "right_back"),
        ],
    });

    // 4. StrafeLeft (-1.8 m/s X)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("StrafeLeft", 0.88, 18.0, 28.0, 14.0, 0.025, 3.0, -1.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(-1.8, 0.0, 0.0),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.22, "footstep", "left_strafe"),
            make_notify(next_id(), 0.66, "footstep", "right_strafe"),
        ],
    });

    // 5. StrafeRight (+1.8 m/s X)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("StrafeRight", 0.88, 18.0, 28.0, 14.0, 0.025, 3.0, 1.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(1.8, 0.0, 0.0),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.22, "footstep", "left_strafe"),
            make_notify(next_id(), 0.66, "footstep", "right_strafe"),
        ],
    });

    // 6. JogFwd (3.6 m/s)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("JogFwd", 0.78, 32.0, 62.0, 28.0, 0.042, 7.0, 0.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(0.0, 0.0, 3.6),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.19, "footstep", "left_jog"),
            make_notify(next_id(), 0.58, "footstep", "right_jog"),
        ],
    });

    // 7. RunFwd (5.4 m/s)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("RunFwd", 0.64, 40.0, 76.0, 36.0, 0.055, 11.0, 0.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(0.0, 0.0, 5.4),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.16, "footstep", "left_run"),
            make_notify(next_id(), 0.48, "footstep", "right_run"),
        ],
    });

    // 8. SprintFwd (7.5 m/s)
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("SprintFwd", 0.52, 48.0, 88.0, 44.0, 0.068, 16.0, 0.0, 0.0, skeleton, roles),
        allowed_states: vec![SmartContextState::Locomotion],
        nominal_vel_local: Vec3::new(0.0, 0.0, 7.5),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.12, "footstep", "left_sprint"),
            make_notify(next_id(), 0.37, "footstep", "right_sprint"),
        ],
    });

    // 9. TurnLeft / 10. TurnRight
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "TurnLeft",
            0.55,
            Vec3::new(0.0, -0.04, 0.0),
            Vec3::new(0.05, 0.32, 0.0),
            -0.18,
            -0.18,
            0.22,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::TurnInPlace],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 2.2,
        looping: true,
        notifies: vec![make_notify(next_id(), 0.25, "footstep", "pivot_left")],
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "TurnRight",
            0.55,
            Vec3::new(0.0, -0.04, 0.0),
            Vec3::new(0.05, -0.32, 0.0),
            -0.18,
            -0.18,
            0.22,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::TurnInPlace],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: -2.2,
        looping: true,
        notifies: vec![make_notify(next_id(), 0.25, "footstep", "pivot_right")],
    });

    // 11. StopPlant
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "StopPlant",
            0.42,
            Vec3::new(0.0, -0.10, 0.0),
            Vec3::new(-0.18, 0.0, 0.0),
            -0.30,
            -0.30,
            0.42,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::PivotBrake],
        nominal_vel_local: Vec3::new(0.0, 0.0, 0.35),
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.10, "footstep", "plant_brake")],
    });

    // 12. CrouchIdle / 13. CrouchWalk
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "CrouchIdle",
            1.8,
            Vec3::new(0.0, -0.32, 0.0),
            Vec3::new(0.24, 0.0, 0.0),
            -0.35,
            -0.35,
            0.95,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Crouching],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_gait("CrouchWalk", 0.95, 22.0, 34.0, 14.0, 0.02, 16.0, 0.0, 0.30, skeleton, roles),
        allowed_states: vec![SmartContextState::Crouching],
        nominal_vel_local: Vec3::new(0.0, 0.0, 1.4),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: vec![
            make_notify(next_id(), 0.24, "footstep", "left_crouch"),
            make_notify(next_id(), 0.72, "footstep", "right_crouch"),
        ],
    });

    // 14. JumpAir / 15. LandRecover
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "JumpAir",
            0.7,
            Vec3::new(0.0, 0.08, 0.0),
            Vec3::new(0.14, 0.0, 0.0),
            -0.65,
            -0.65,
            0.52,
            0.015,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Airborne],
        nominal_vel_local: Vec3::new(0.0, 0.0, 2.0),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "LandRecover",
            0.40,
            Vec3::new(0.0, -0.26, 0.0),
            Vec3::new(0.28, 0.0, 0.0),
            -0.45,
            -0.45,
            0.88,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Landing],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.04, "land_impact", "heavy")],
    });

    // 16. MantleClimb / 17. VaultOver
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "MantleClimb",
            0.75,
            Vec3::new(0.0, 0.14, 0.10),
            Vec3::new(0.32, 0.0, 0.0),
            -1.45,
            -1.45,
            0.78,
            0.02,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Mantling],
        nominal_vel_local: Vec3::new(0.0, 0.8, 1.0),
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.12, "hand_grab", "ledge")],
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "VaultOver",
            0.62,
            Vec3::new(0.0, 0.22, 0.18),
            Vec3::new(0.42, 0.0, 0.18),
            -1.25,
            -1.10,
            0.95,
            0.02,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Vaulting],
        nominal_vel_local: Vec3::new(0.0, 0.6, 2.8),
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.10, "hand_plant", "vault")],
    });

    // 18. CoverBrace / 19. CoverPeekLeft / 20. CoverPeekRight
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "CoverBrace",
            1.6,
            Vec3::new(0.0, -0.18, 0.0),
            Vec3::new(0.16, 0.12, 0.0),
            -0.85,
            -0.55,
            0.55,
            0.01,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CoverBrace],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "CoverPeekLeft",
            1.2,
            Vec3::new(-0.14, -0.14, 0.0),
            Vec3::new(0.14, 0.22, 0.24),
            -1.05,
            -1.05,
            0.48,
            0.008,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CoverPeek],
        nominal_vel_local: Vec3::new(-0.2, 0.0, 0.0),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "CoverPeekRight",
            1.2,
            Vec3::new(0.14, -0.14, 0.0),
            Vec3::new(0.14, -0.22, -0.24),
            -1.05,
            -1.05,
            0.48,
            0.008,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CoverPeek],
        nominal_vel_local: Vec3::new(0.2, 0.0, 0.0),
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });

    // 21. AimReady / 22. FireRecoil / 23. Reload / 24. StumbleBack
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "AimReady",
            1.4,
            Vec3::new(0.0, -0.05, 0.0),
            Vec3::new(0.08, -0.10, 0.0),
            -1.15,
            -1.18,
            0.18,
            0.006,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CombatAction],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: true,
        notifies: Vec::new(),
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "FireRecoil",
            0.28,
            Vec3::new(0.0, -0.06, -0.03),
            Vec3::new(-0.14, -0.10, 0.0),
            -1.28,
            -1.32,
            0.20,
            0.02,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CombatAction],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.02, "muzzle_flash", "rifle")],
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "Reload",
            1.5,
            Vec3::new(0.0, -0.04, 0.0),
            Vec3::new(0.12, 0.08, 0.0),
            -0.95,
            -0.88,
            0.16,
            0.015,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::CombatAction],
        nominal_vel_local: Vec3::ZERO,
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![
            make_notify(next_id(), 0.35, "mag_out", "empty"),
            make_notify(next_id(), 0.95, "mag_in", "fresh"),
        ],
    });
    entries.push(SmartClipEntry {
        clip: make_humanoid_pose_clip(
            "StumbleBack",
            0.55,
            Vec3::new(0.0, -0.08, -0.08),
            Vec3::new(-0.32, 0.14, 0.12),
            -0.45,
            -0.25,
            0.35,
            0.02,
            skeleton,
            roles,
        ),
        allowed_states: vec![SmartContextState::Staggering, SmartContextState::GettingUp],
        nominal_vel_local: Vec3::new(0.0, 0.0, -0.6),
        nominal_yaw_rate: 0.0,
        looping: false,
        notifies: vec![make_notify(next_id(), 0.15, "footstep", "stumble")],
    });

    entries
}

#[allow(clippy::too_many_arguments)]
fn make_quadruped_gait(
    name: &str,
    dur: f32,
    amp_deg: f32,
    spine_flex_deg: f32,
    bob_m: f32,
    gallop: bool,
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> AnimationClip {
    let steps = 24;
    let times = sample_times(dur, steps);
    let mut channels = Vec::new();
    let p_rest = rest_t(skeleton, roles.pelvis);

    let flex_rad = spine_flex_deg.to_radians();
    let amp_rad = amp_deg.to_radians();

    // Smooth pelvis bounce + rotary gallop pitch surge
    let mut pt = Vec::with_capacity(steps + 1);
    let mut pr = Vec::with_capacity(steps + 1);
    for &t in &times {
        let ph = (t / dur) * TAU;
        let bob = if gallop {
            // Single-frequency suspension arc with soft landing trough
            (0.5 - 0.5 * (ph - 0.4).cos()) * bob_m
        } else {
            // Smooth double-frequency trot bounce (no sharp |sin| cusps)
            (0.5 - 0.5 * (ph * 2.0 - 0.45).cos()) * bob_m
        };
        let pelv_pitch = if gallop {
            ph.sin() * flex_rad * 0.45
        } else {
            (ph * 2.0).sin() * flex_rad * 0.18
        };
        let pelv_roll = if gallop {
            (ph * 0.5).sin() * 0.03
        } else {
            ph.sin() * 0.045
        };
        pt.push(p_rest + Vec3::new(0.0, bob, 0.0));
        pr.push(Quat::from_euler(EulerRot::YXZ, 0.0, pelv_pitch, pelv_roll));
    }
    channels.push(trans_channel(roles.pelvis, times.clone(), pt));
    channels.push(rot_channel(roles.pelvis, times.clone(), pr));

    // Propagating spine flexion wave (especially expressive in rotary gallop)
    let spine_len = roles.spine.len().max(1) as f32;
    for (si, &sp) in roles.spine.iter().enumerate() {
        let mut sr = Vec::with_capacity(steps + 1);
        let phase_lag = si as f32 * if gallop { 0.28 } else { 0.14 };
        let seg_gain = if gallop { 1.15 / spine_len.sqrt() } else { 0.75 / spine_len.sqrt() };
        for &t in &times {
            let ph = (t / dur) * TAU - phase_lag;
            let pitch = ph.sin() * flex_rad * seg_gain;
            let yaw = if gallop {
                (ph * 0.5).cos() * 0.04
            } else {
                ph.cos() * 0.06
            };
            sr.push(Quat::from_euler(EulerRot::YXZ, yaw, pitch, 0.0));
        }
        channels.push(rot_channel(sp, times.clone(), sr));
    }

    // Head/neck bob stabilization: counter-pitch against spine flexion so eyes stay level
    if let Some(neck) = roles.neck {
        let mut nr = Vec::with_capacity(steps + 1);
        for &t in &times {
            let ph = (t / dur) * TAU;
            let counter_pitch = -ph.sin() * flex_rad * if gallop { 0.65 } else { 0.35 };
            nr.push(Quat::from_rotation_x(counter_pitch));
        }
        channels.push(rot_channel(neck, times.clone(), nr));
    }
    if let Some(head) = roles.head {
        let mut hr = Vec::with_capacity(steps + 1);
        for &t in &times {
            let ph = (t / dur) * TAU;
            let stab_pitch = -ph.sin() * flex_rad * if gallop { 0.55 } else { 0.25 }
                - (ph * 2.0).sin() * 0.03;
            hr.push(Quat::from_rotation_x(stab_pitch));
        }
        channels.push(rot_channel(head, times.clone(), hr));
    }

    for leg in &roles.legs {
        let ph_off = if gallop {
            // Rotary gallop sequence: FrontLeft -> FrontRight -> BackRight -> BackLeft
            match (leg.is_front, leg.is_left) {
                (true, true) => 0.0,
                (true, false) => 0.22 * TAU,
                (false, false) => 0.56 * TAU,
                (false, true) => 0.74 * TAU,
            }
        } else {
            // Diagonal trot pairing: (FrontLeft + BackRight) in phase vs (FrontRight + BackLeft) opposite
            match (leg.is_front, leg.is_left) {
                (true, true) => 0.0,
                (false, false) => 0.06,
                (true, false) => PI,
                (false, true) => PI + 0.06,
            }
        };
        let mut ur = Vec::with_capacity(steps + 1);
        let mut lr = Vec::with_capacity(steps + 1);
        for &t in &times {
            let ph = ((t / dur) * TAU + ph_off).rem_euclid(TAU);
            let u = ph / TAU;
            // Asymmetric paw reach & push-off drive
            let upper_pitch = ph.sin() * amp_rad;
            // Smooth swing tuck + stance shock-absorption cushion
            let swing_tuck = (-(u - 0.70).powi(2) / 0.022).exp() * amp_rad * 0.95;
            let stance_cushion = (-(u - 0.14).powi(2) / 0.012).exp() * amp_rad * 0.28;
            let lower_pitch = (swing_tuck + stance_cushion).clamp(0.0, 1.65);
            ur.push(Quat::from_rotation_x(upper_pitch));
            lr.push(Quat::from_rotation_x(lower_pitch));
        }
        channels.push(rot_channel(leg.root, times.clone(), ur));
        if leg.mid != leg.root {
            channels.push(rot_channel(leg.mid, times.clone(), lr));
        }
    }

    for (ti, &tb) in roles.tail.iter().enumerate() {
        let mut tr = Vec::with_capacity(steps + 1);
        for &t in &times {
            let ph = (t / dur) * TAU - ti as f32 * 0.5;
            tr.push(Quat::from_euler(EulerRot::YXZ, ph.sin() * 0.22, ph.cos() * 0.08, 0.0));
        }
        channels.push(rot_channel(tb, times.clone(), tr));
    }

    AnimationClip {
        name: name.to_string(),
        duration: dur,
        channels,
    }
}

fn build_quadruped_catalog(skeleton: &Skeleton, roles: &BoneRoleMap) -> Vec<SmartClipEntry> {
    let mut nid = 100u32;
    let mut next_id = || {
        let id = nid;
        nid += 1;
        id
    };
    vec![
        SmartClipEntry {
            clip: make_quadruped_gait("Idle", 2.0, 2.0, 2.0, 0.01, false, skeleton, roles),
            allowed_states: vec![SmartContextState::Idle, SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_quadruped_gait("WalkProwl", 1.1, 24.0, 4.0, 0.025, false, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::new(0.0, 0.0, 1.5),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.25, "footstep", "paw_fl"),
                make_notify(next_id(), 0.75, "footstep", "paw_fr"),
            ],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("TrotFwd", 0.72, 38.0, 7.0, 0.045, false, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion],
            nominal_vel_local: Vec3::new(0.0, 0.0, 3.4),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.18, "footstep", "trot_diag_a"),
                make_notify(next_id(), 0.54, "footstep", "trot_diag_b"),
            ],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("GallopFwd", 0.48, 56.0, 16.0, 0.085, true, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion],
            nominal_vel_local: Vec3::new(0.0, 0.0, 7.5),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.10, "footstep", "gallop_front"),
                make_notify(next_id(), 0.34, "footstep", "gallop_back"),
            ],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("TurnLeft", 0.60, 18.0, 5.0, 0.02, false, skeleton, roles),
            allowed_states: vec![SmartContextState::TurnInPlace, SmartContextState::PivotBrake],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 2.0,
            looping: true,
            notifies: vec![make_notify(next_id(), 0.25, "footstep", "turn_left")],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("TurnRight", 0.60, 18.0, 5.0, 0.02, false, skeleton, roles),
            allowed_states: vec![SmartContextState::TurnInPlace, SmartContextState::PivotBrake],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: -2.0,
            looping: true,
            notifies: vec![make_notify(next_id(), 0.25, "footstep", "turn_right")],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("JumpLeap", 0.65, 48.0, 22.0, 0.12, true, skeleton, roles),
            allowed_states: vec![SmartContextState::Airborne, SmartContextState::Mantling, SmartContextState::Vaulting],
            nominal_vel_local: Vec3::new(0.0, 0.0, 4.0),
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_quadruped_gait("LandRecover", 0.38, 16.0, 14.0, 0.06, false, skeleton, roles),
            allowed_states: vec![SmartContextState::Landing],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![make_notify(next_id(), 0.04, "land_impact", "quadruped")],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("Pounce", 0.55, 52.0, 24.0, 0.10, true, skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::new(0.0, 0.0, 5.5),
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![make_notify(next_id(), 0.18, "combat_strike", "pounce")],
        },
        SmartClipEntry {
            clip: make_quadruped_gait("StaggerBack", 0.52, 14.0, 12.0, 0.04, false, skeleton, roles),
            allowed_states: vec![SmartContextState::Staggering, SmartContextState::GettingUp],
            nominal_vel_local: Vec3::new(0.0, 0.0, -0.5),
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: Vec::new(),
        },
    ]
}

fn make_mech_gait(
    name: &str,
    dur: f32,
    stride_deg: f32,
    stomp_drop: f32,
    torso_twist_deg: f32,
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> AnimationClip {
    let steps = 24;
    let times = sample_times(dur, steps);
    let mut channels = Vec::new();
    let p_rest = rest_t(skeleton, roles.pelvis);
    let stride_rad = stride_deg.to_radians();
    let twist_rad = torso_twist_deg.to_radians();
    let is_salvo = name.eq_ignore_ascii_case("SalvoFire");

    // Heavy hydraulic stomp: sharp weight-acceptance drop on each foot plant (u ~ 0.14 & 0.64)
    // followed by a brief hydraulic recovery dwell.
    let mut pt = Vec::with_capacity(steps + 1);
    let mut pr = Vec::with_capacity(steps + 1);
    for &t in &times {
        let u = (t / dur).rem_euclid(1.0);
        let ph = u * TAU;
        let stomp_l = (-(u - 0.14).powi(2) / 0.008).exp();
        let stomp_r = (-(u - 0.64).powi(2) / 0.008).exp();
        let drop = -(stomp_l + stomp_r).min(1.15) * stomp_drop;
        let lat_shift = ph.sin() * (stomp_drop * 0.45);
        pt.push(p_rest + Vec3::new(lat_shift, drop, 0.0));
        pr.push(Quat::from_euler(
            EulerRot::YXZ,
            ph.sin() * twist_rad * 0.25,
            (stomp_l + stomp_r) * 0.045,
            ph.cos() * 0.035,
        ));
    }
    channels.push(trans_channel(roles.pelvis, times.clone(), pt));
    channels.push(rot_channel(roles.pelvis, times.clone(), pr));

    // Torso recoil sway: counter-twist + stomp pitch recoil + heavy lateral roll inertia
    if let Some(&torso) = roles.spine.first() {
        let mut tr = Vec::with_capacity(steps + 1);
        for &t in &times {
            let u = (t / dur).rem_euclid(1.0);
            let ph = u * TAU;
            let stomp_l = (-(u - 0.16).powi(2) / 0.010).exp();
            let stomp_r = (-(u - 0.66).powi(2) / 0.010).exp();
            let recoil_pitch = if is_salvo {
                let kick_l = (-(u - 0.12).powi(2) / 0.006).exp();
                let kick_r = (-(u - 0.38).powi(2) / 0.006).exp();
                -(kick_l + kick_r) * 0.14
            } else {
                (stomp_l + stomp_r) * 0.065 - 0.02
            };
            let yaw = ph.sin() * twist_rad;
            let roll = -ph.cos() * (0.04 + stomp_drop * 0.22);
            tr.push(Quat::from_euler(EulerRot::YXZ, yaw, recoil_pitch, roll));
        }
        channels.push(rot_channel(torso, times.clone(), tr));
    }

    // Optional cannon recoil kick during SalvoFire
    if is_salvo {
        for (cannon_opt, peak_u) in [(roles.left_cannon, 0.12_f32), (roles.right_cannon, 0.38_f32)] {
            if let Some(c_idx) = cannon_opt {
                let c_rest = rest_t(skeleton, c_idx);
                let mut ct = Vec::with_capacity(steps + 1);
                for &t in &times {
                    let u = (t / dur).rem_euclid(1.0);
                    let kick = (-(u - peak_u).powi(2) / 0.005).exp();
                    ct.push(c_rest + Vec3::new(0.0, 0.0, -kick * 0.16));
                }
                channels.push(trans_channel(c_idx, times.clone(), ct));
            }
        }
    }

    for leg in &roles.legs {
        let off = if leg.is_left { 0.0 } else { PI };
        let mut hr = Vec::with_capacity(steps + 1);
        let mut kr = Vec::with_capacity(steps + 1);
        let mut ar = Vec::with_capacity(steps + 1);
        for &t in &times {
            let ph = ((t / dur) * TAU + off).rem_euclid(TAU);
            let u = ph / TAU;
            // Brief foot-plant dwell: flatten stride curve during stance (u in 0.12..0.46)
            // so the heavy foot locks firmly before lifting.
            let raw_s = ph.sin();
            let dwell_s = if (0.12..=0.46).contains(&u) {
                let du = (u - 0.12) / 0.34;
                // Smoothly hold near planted angle then push back
                0.85 - du * 1.45
            } else {
                raw_s
            };
            let hip_pitch = -dwell_s.clamp(-1.0, 1.0) * stride_rad;

            // Reverse-knee hydraulic cushion: shock-absorber bend right at foot-plant (u ~ 0.14)
            // plus crisp swing lift clearance (u ~ 0.72)
            let plant_cushion = (-(u - 0.14).powi(2) / 0.007).exp() * (0.24 + stomp_drop * 1.4);
            let swing_lift = (-(u - 0.72).powi(2) / 0.018).exp() * stride_rad * 1.15;
            let knee_pitch = -(plant_cushion + swing_lift).clamp(0.0, 1.45);

            // Ankle counter-articulation keeps heavy footpad flat during dwell and cushion
            let ankle_pitch = ((plant_cushion * 0.65) + (swing_lift * 0.55)).clamp(0.0, 1.05);

            hr.push(Quat::from_rotation_x(hip_pitch));
            kr.push(Quat::from_rotation_x(knee_pitch));
            ar.push(Quat::from_rotation_x(ankle_pitch));
        }
        channels.push(rot_channel(leg.root, times.clone(), hr));
        channels.push(rot_channel(leg.mid, times.clone(), kr));
        channels.push(rot_channel(leg.end, times.clone(), ar));
    }

    AnimationClip {
        name: name.to_string(),
        duration: dur,
        channels,
    }
}

fn build_mech_catalog(skeleton: &Skeleton, roles: &BoneRoleMap) -> Vec<SmartClipEntry> {
    let mut nid = 200u32;
    let mut next_id = || {
        let id = nid;
        nid += 1;
        id
    };
    vec![
        SmartClipEntry {
            clip: make_mech_gait("Idle", 2.4, 1.5, 0.02, 2.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Idle, SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_mech_gait("StompWalk", 1.25, 24.0, 0.09, 6.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::new(0.0, 0.0, 2.2),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.31, "stomp", "mech_left"),
                make_notify(next_id(), 0.93, "stomp", "mech_right"),
            ],
        },
        SmartClipEntry {
            clip: make_mech_gait("HeavyRun", 0.82, 38.0, 0.14, 10.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion],
            nominal_vel_local: Vec3::new(0.0, 0.0, 4.6),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.20, "stomp", "mech_run_left"),
                make_notify(next_id(), 0.61, "stomp", "mech_run_right"),
            ],
        },
        SmartClipEntry {
            clip: make_mech_gait("BoostDash", 0.56, 46.0, 0.06, 4.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion, SmartContextState::Airborne],
            nominal_vel_local: Vec3::new(0.0, 0.0, 8.5),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![make_notify(next_id(), 0.05, "thruster_boost", "burn")],
        },
        SmartClipEntry {
            clip: make_mech_gait("TurnLeft", 0.85, 16.0, 0.05, 12.0, skeleton, roles),
            allowed_states: vec![SmartContextState::TurnInPlace, SmartContextState::PivotBrake],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 1.5,
            looping: true,
            notifies: vec![make_notify(next_id(), 0.42, "stomp", "turn_left")],
        },
        SmartClipEntry {
            clip: make_mech_gait("TurnRight", 0.85, 16.0, 0.05, -12.0, skeleton, roles),
            allowed_states: vec![SmartContextState::TurnInPlace, SmartContextState::PivotBrake],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: -1.5,
            looping: true,
            notifies: vec![make_notify(next_id(), 0.42, "stomp", "turn_right")],
        },
        SmartClipEntry {
            clip: make_mech_gait("LandImpact", 0.52, 12.0, 0.28, 3.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Landing],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![make_notify(next_id(), 0.05, "land_impact", "mech_heavy")],
        },
        SmartClipEntry {
            clip: make_mech_gait("SalvoFire", 0.45, 4.0, 0.06, 5.0, skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![
                make_notify(next_id(), 0.04, "muzzle_flash", "left_cannon"),
                make_notify(next_id(), 0.16, "muzzle_flash", "right_cannon"),
            ],
        },
        SmartClipEntry {
            clip: make_mech_gait("StaggerHeavy", 0.68, 10.0, 0.16, 14.0, skeleton, roles),
            allowed_states: vec![SmartContextState::Staggering, SmartContextState::GettingUp],
            nominal_vel_local: Vec3::new(0.0, 0.0, -0.4),
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![make_notify(next_id(), 0.25, "stomp", "stagger")],
        },
    ]
}

fn make_fps_clip(
    name: &str,
    dur: f32,
    weapon_offset: Vec3,
    weapon_euler: Vec3,
    bob_xy: [f32; 2],
    skeleton: &Skeleton,
    roles: &BoneRoleMap,
) -> AnimationClip {
    let steps = 24;
    let times = sample_times(dur, steps);
    let mut channels = Vec::new();
    let is_fire_kick = name.eq_ignore_ascii_case("FireKick");
    let is_ads = name.eq_ignore_ascii_case("AdsIn");

    if let Some(wr) = roles.weapon_root {
        let w_rest = rest_t(skeleton, wr);
        let mut wt = Vec::with_capacity(steps + 1);
        let mut wrs = Vec::with_capacity(steps + 1);
        for &t in &times {
            let u = (t / dur).rem_euclid(1.0);
            let ph = u * TAU;
            if is_fire_kick {
                // Crisp bolt-kick recoil: sharp impulse peak at u ~ 0.14 with critically-damped return
                let impulse = (-(u - 0.14).powi(2) / 0.012).exp();
                let settle = (-(u - 0.36).powi(2) / 0.035).exp() * -0.18;
                let kick_env = (impulse + settle).clamp(-0.2, 1.0);
                wt.push(
                    w_rest
                        + Vec3::new(
                            ph.sin() * bob_xy[0] * kick_env,
                            weapon_offset.y * kick_env,
                            weapon_offset.z * kick_env,
                        ),
                );
                wrs.push(Quat::from_euler(
                    EulerRot::YXZ,
                    weapon_euler.y * kick_env,
                    weapon_euler.x * kick_env,
                    weapon_euler.z + (u * PI).sin() * 0.035 * kick_env,
                ));
            } else {
                // Figure-8 Lissajous breathing sway (x = sin(ph), y = sin(2*ph)*0.65 + cos(ph)*0.25)
                let fig8_x = ph.sin() * bob_xy[0];
                let fig8_y = ((ph * 2.0).sin() * 0.65 + ph.cos() * 0.25) * bob_xy[1];
                let rot_gain = if is_ads { 0.45 } else { 1.35 };
                let roll_sway = if is_ads { 0.0 } else { ph.cos() * bob_xy[0] * 0.85 };
                wt.push(w_rest + weapon_offset + Vec3::new(fig8_x, fig8_y, 0.0));
                wrs.push(Quat::from_euler(
                    EulerRot::YXZ,
                    weapon_euler.y + fig8_x * rot_gain,
                    weapon_euler.x + fig8_y * rot_gain,
                    weapon_euler.z + roll_sway,
                ));
            }
        }
        channels.push(trans_channel(wr, times.clone(), wt));
        channels.push(rot_channel(wr, times.clone(), wrs));
    }

    // Crisp mechanical bolt reciprocation on FireKick
    if is_fire_kick {
        if let Some(bolt) = roles.weapon_bolt {
            let b_rest = rest_t(skeleton, bolt);
            let mut bt = Vec::with_capacity(steps + 1);
            for &t in &times {
                let u = (t / dur).rem_euclid(1.0);
                let bolt_snap = (-(u - 0.16).powi(2) / 0.008).exp();
                bt.push(b_rest + Vec3::new(0.0, 0.0, -bolt_snap * 0.055));
            }
            channels.push(trans_channel(bolt, times.clone(), bt));
        }
    }

    AnimationClip {
        name: name.to_string(),
        duration: dur,
        channels,
    }
}

fn build_fps_catalog(skeleton: &Skeleton, roles: &BoneRoleMap) -> Vec<SmartClipEntry> {
    let mut nid = 300u32;
    let mut next_id = || {
        let id = nid;
        nid += 1;
        id
    };
    vec![
        SmartClipEntry {
            clip: make_fps_clip("IdleSway", 2.8, Vec3::ZERO, Vec3::ZERO, [0.0065, 0.0048], skeleton, roles),
            allowed_states: vec![SmartContextState::Idle, SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_fps_clip("WalkBob", 0.90, Vec3::new(0.0, -0.01, 0.0), Vec3::new(0.02, 0.0, 0.0), [0.018, 0.014], skeleton, roles),
            allowed_states: vec![SmartContextState::Locomotion, SmartContextState::Crouching],
            nominal_vel_local: Vec3::new(0.0, 0.0, 2.0),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.22, "footstep", "fps_left"),
                make_notify(next_id(), 0.67, "footstep", "fps_right"),
            ],
        },
        SmartClipEntry {
            clip: make_fps_clip(
                "SprintLowReady",
                0.56,
                Vec3::new(-0.04, -0.09, -0.04),
                Vec3::new(0.28, -0.42, 0.22),
                [0.032, 0.028],
                skeleton,
                roles,
            ),
            allowed_states: vec![SmartContextState::Locomotion],
            nominal_vel_local: Vec3::new(0.0, 0.0, 6.5),
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: vec![
                make_notify(next_id(), 0.14, "footstep", "fps_sprint_l"),
                make_notify(next_id(), 0.42, "footstep", "fps_sprint_r"),
            ],
        },
        SmartClipEntry {
            clip: make_fps_clip("AdsIn", 0.80, Vec3::new(-0.085, 0.052, -0.045), Vec3::ZERO, [0.0008, 0.0008], skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_fps_clip("FireKick", 0.22, Vec3::new(0.0, 0.024, -0.075), Vec3::new(-0.20, 0.0, 0.0), [0.003, 0.008], skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![make_notify(next_id(), 0.02, "muzzle_flash", "fps_rifle")],
        },
        SmartClipEntry {
            clip: make_fps_clip("TacticalReload", 1.45, Vec3::new(-0.03, -0.06, -0.02), Vec3::new(0.24, 0.18, -0.25), [0.01, 0.015], skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: vec![
                make_notify(next_id(), 0.35, "mag_out", "fps_mag"),
                make_notify(next_id(), 0.95, "mag_in", "fps_mag"),
            ],
        },
        SmartClipEntry {
            clip: make_fps_clip("Inspect", 1.80, Vec3::new(-0.05, 0.02, -0.02), Vec3::new(0.10, 0.48, -0.35), [0.008, 0.008], skeleton, roles),
            allowed_states: vec![SmartContextState::CombatAction],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: false,
            notifies: Vec::new(),
        },
        SmartClipEntry {
            clip: make_fps_clip(
                "WallTuck",
                0.50,
                Vec3::new(-0.02, -0.10, -0.22),
                Vec3::new(-0.78, -0.15, 0.12),
                [0.003, 0.003],
                skeleton,
                roles,
            ),
            allowed_states: vec![SmartContextState::WeaponWallTuck],
            nominal_vel_local: Vec3::ZERO,
            nominal_yaw_rate: 0.0,
            looping: true,
            notifies: Vec::new(),
        },
    ]
}

// ============================================================================
// 5. Input, Telemetry & Output Types
// ============================================================================

/// Per-frame sensory, locomotion, combat, and vocal inputs fed into [`SmartAnimController::step`].
#[derive(Clone, Debug)]
pub struct SmartAnimInput {
    pub world_pos: Vec3,
    pub facing_yaw_rad: f32,
    pub velocity_world: Vec3,
    pub desired_velocity_world: Vec3,
    pub desired_facing_yaw_rad: f32,
    pub grounded: bool,
    pub crouching: bool,
    pub aiming: bool,
    pub firing: bool,
    pub reloading: bool,
    pub mantle_requested: bool,
    pub cover_requested: bool,
    pub peek_dir: f32,
    pub combat_action: Option<String>,
    pub look_target_world: Option<Vec3>,
    pub camera_pos_world: Option<Vec3>,
    pub threat_pos_world: Option<Vec3>,
    pub sound_stimuli: Vec<SoundStimulus>,
    pub ambient_temp_c: f32,
    pub suppression: f32,
    pub health: f32,
    pub phonemes: Vec<(f32, char)>,
    pub phoneme_time_s: f32,
    pub facs_track: Option<FacsCurveTrack>,
    pub facs_time_s: f32,
    pub weapon_grip_world: Option<Vec3>,
    pub offhand_grip_world: Option<Vec3>,
    pub held_object: Option<ObjectAffordance>,
    pub trigger_pull: f32,
    pub aim_yaw_rad: f32,
    pub aim_pitch_rad: f32,
}

impl Default for SmartAnimInput {
    fn default() -> Self {
        Self {
            world_pos: Vec3::ZERO,
            facing_yaw_rad: 0.0,
            velocity_world: Vec3::ZERO,
            desired_velocity_world: Vec3::ZERO,
            desired_facing_yaw_rad: 0.0,
            grounded: true,
            crouching: false,
            aiming: false,
            firing: false,
            reloading: false,
            mantle_requested: false,
            cover_requested: false,
            peek_dir: 0.0,
            combat_action: None,
            look_target_world: None,
            camera_pos_world: None,
            threat_pos_world: None,
            sound_stimuli: Vec::new(),
            ambient_temp_c: 20.0,
            suppression: 0.0,
            health: 100.0,
            phonemes: Vec::new(),
            phoneme_time_s: 0.0,
            facs_track: None,
            facs_time_s: 0.0,
            weapon_grip_world: None,
            offhand_grip_world: None,
            held_object: None,
            trigger_pull: 0.0,
            aim_yaw_rad: 0.0,
            aim_pitch_rad: 0.0,
        }
    }
}

/// Per-frame animation quality metrics measuring foot slide, pose continuity, and limb penetration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SmartAnimFrameMetrics {
    pub left_foot_slide_mm: f32,
    pub right_foot_slide_mm: f32,
    pub max_joint_delta_deg: f32,
    pub max_joint_pos_jump_mm: f32,
    pub max_limb_penetration_mm: f32,
}

/// Real-time diagnostics & explainability telemetry emitted every frame.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SmartAnimTelemetry {
    pub archetype: RigArchetype,
    pub context_state: SmartContextState,
    pub active_clip: String,
    pub clip_time_s: f32,
    pub playback_rate: f32,
    pub speed_mps: f32,
    pub match_cost: f32,
    pub stride_scale: f32,
    pub orientation_warp_deg: f32,
    pub pelvis_drop_m: f32,
    pub lean_pitch_deg: f32,
    pub lean_bank_deg: f32,
    pub feet_locked: u8,
    pub hand_ik_active: bool,
    pub heart_rate_bpm: f32,
    pub adrenaline: f32,
    pub fatigue: f32,
    pub breath_depth: f32,
    pub shiver_intensity: f32,
    pub blink_weight: f32,
    pub head_yaw_deg: f32,
    pub head_pitch_deg: f32,
    pub hit_reaction_rad: f32,
    pub ragdoll_weight: f32,
    pub wall_distance_m: Option<f32>,
    pub ledge_height_m: Option<f32>,
    pub held_item_category: String,
    pub held_mass_kg: f32,
    pub left_hand_grasp_style: String,
    pub right_hand_grasp_style: String,
    pub held_item_world_pos: Option<[f32; 3]>,
    pub upper_body_layer_weight: f32,
    pub secondary_sway_m: f32,
    pub decision_reason: String,
}

/// Evaluated pose, GPU skinning palette, morph weights, notifies, and telemetry.
#[derive(Clone, Debug)]
pub struct SmartAnimOutput {
    pub poses: Vec<JointPose>,
    pub world_matrices: Vec<Mat4>,
    pub gpu_pose: GpuPoseOutput,
    pub fired_notifies: Vec<AnimNotify>,
    pub left_hand_grasp: Option<SolvedHandPose>,
    pub right_hand_grasp: Option<SolvedHandPose>,
    pub held_item_world_pos: Option<Vec3>,
    pub held_item_world_rot: Option<Quat>,
    pub secondary_hair_points: Vec<Vec3>,
    pub secondary_cloth_points: Vec<Vec3>,
    pub telemetry: SmartAnimTelemetry,
}

// ============================================================================
// 6. SmartAnimController (8-Stage Smart Motion Brain)
// ============================================================================

#[derive(Clone, Debug, Default)]
struct FootLockState {
    locked: bool,
    pinned_world: Vec3,
    prev_foot_world: Vec3,
    blend: f32,
}

/// Unified Smart Motion Brain driving any character rig with zero manual state-machine wiring.
#[derive(Clone, Debug)]
pub struct SmartAnimController {
    preset_name: String,
    archetype: RigArchetype,
    skeleton: Skeleton,
    roles: BoneRoleMap,
    catalog: Vec<SmartClipEntry>,
    motion_db: MotionDatabase,
    config: SmartAnimConfig,

    // Playback & inertialization
    context_state: SmartContextState,
    active_clip_idx: usize,
    clip_time_s: f32,
    upper_layer_weight: f32,
    upper_clip_time_s: f32,
    inertializer: Inertializer,
    final_inertializer: crate::anim_graph_data::InertialPoseBlender,
    prev_aiming: bool,
    prev_poses: Vec<JointPose>,
    prev_prev_poses: Vec<JointPose>,
    prev_raw_poses: Vec<JointPose>,
    prev_prev_raw_poses: Vec<JointPose>,
    last_dt: f32,
    switch_cooldown_s: f32,
    time_s: f32,

    // Smoothed additive aim offset
    aim_yaw_rad: f32,
    aim_pitch_rad: f32,

    // Trajectory, momentum & secondary dynamics
    smoothed_vel_world: Vec3,
    prev_vel_world: Vec3,
    prev_yaw: f32,
    yaw_rate: f32,
    lean_pitch_rad: f32,
    lean_bank_rad: f32,
    mech_torso_lag_yaw: f32,
    fps_sway_phase: f32,
    fps_recoil_kick: f32,

    // Environmental & airborne state
    was_grounded: bool,
    airborne_time_s: f32,
    airborne_peak_fall_speed: f32,
    landing_timer_s: f32,
    landing_duration_s: f32,
    landing_impact: f32,
    mantle_timer_s: f32,
    vault_timer_s: f32,
    stagger_timer_s: f32,
    ledge_top_y: f32,
    wall_point: Vec3,
    wall_normal: Vec3,

    // Multi-limb foot locking & pelvis smoothing
    foot_locks: Vec<FootLockState>,
    smoothed_pelvis_drop: f32,

    // Living autonomy & 52-FACS
    physiology: HumanPhysiology,
    attention: HumanAttention,
    acoustic_memory_s: f32,
    blink_elapsed_s: f32,
    eye_yaw_rad: f32,
    eye_pitch_rad: f32,
    saccade_timer_s: f32,
    morph_rig: MorphTargetRig,
    facs_overrides: HashMap<usize, f32>,

    // Physics reactions, secondary Verlet/cloth physics & ragdoll
    hit_reaction: PhysicalHitReaction,
    ragdoll: Box<RagdollRig>,
    last_world_mats: Vec<Mat4>,
    hair_chain: VerletChain,
    cape_cloth: ClothGrid,
    tail_chain: VerletChain,
    wind_field: WindField3D,
    /// Authored secondary motion (jiggle component); runs on the final local pose.
    jiggle: Option<Box<crate::jiggle_runtime::JiggleRig>>,

    // Object affordance feel & procedural 5-finger grasping
    held_feel_state: HeldObjectFeelState,
    prev_firing: bool,
    mixamo_clip_count: usize,
}

impl SmartAnimController {
    /// Fallible preset constructor that returns an explicit error instead of silently falling back
    /// when `synthetic_coliseum_rig` is requested and its baked asset is missing or invalid.
    pub fn try_from_preset(preset: &str) -> Result<Self, String> {
        if preset.eq_ignore_ascii_case("synthetic_coliseum_rig") {
            let rig_path = find_synthetic_coliseum_rig_json().ok_or_else(|| {
                "missing synthetic_coliseum_rig.json (set AETHER_ASSET_ROOT or place under assets/synthetic_coliseum_rig/)"
                    .to_string()
            })?;
            let rig = load_synthetic_baked_rig(&rig_path)?;
            let skel = rig.to_skeleton();
            if skel.joints.len() != 52 {
                return Err(format!(
                    "synthetic_coliseum_rig.json expected 52 joints, found {}",
                    skel.joints.len()
                ));
            }
            let baked_clips = rig.to_clips();
            if baked_clips.is_empty() {
                return Err("synthetic_coliseum_rig.json contains no animation clips".to_string());
            }
            return Ok(Self::build_synthetic_coliseum_rig(preset, skel, baked_clips));
        }
        Ok(Self::from_preset(preset))
    }

    /// Construct a [`SmartAnimController`] from any built-in preset (`biped_shooter`,
    /// `action_rpg_hero`, `open_world_survival`, `quadruped_creature`, `mech_biped`,
    /// `fps_arms_weapon`, `synthetic_coliseum_rig`).
    pub fn from_preset(preset: &str) -> Self {
        if preset.eq_ignore_ascii_case(crate::jiggle_demo_rig::PRESET) {
            return Self::build_internal(
                preset,
                RigArchetype::Humanoid,
                crate::jiggle_demo_rig::ponytail_skeleton(),
                Vec::new(),
            );
        }
        if preset.eq_ignore_ascii_case("synthetic_coliseum_rig") {
            if let Some(rig_path) = find_synthetic_coliseum_rig_json() {
                if let Ok(rig) = load_synthetic_baked_rig(&rig_path) {
                    let skel = rig.to_skeleton();
                    let baked_clips = rig.to_clips();
                    if !skel.joints.is_empty() && !baked_clips.is_empty() {
                        return Self::build_synthetic_coliseum_rig(preset, skel, baked_clips);
                    }
                }
            }
            let mut editor = AnimEditorState::new();
            let _ = editor.load_preset("biped_shooter");
            return Self::build_internal(preset, RigArchetype::Humanoid, editor.skeleton, Vec::new());
        }
        let mut editor = AnimEditorState::new();
        let _ = editor.load_preset(preset);
        let archetype = RigArchetype::from_preset(preset);
        Self::build_internal(preset, archetype, editor.skeleton, Vec::new())
    }

    /// Construct a [`SmartAnimController`] from an arbitrary skeleton and optional custom clips.
    pub fn from_skeleton(name: &str, skeleton: Skeleton, clips: Vec<AnimationClip>) -> Self {
        let archetype = RigArchetype::from_preset(name);
        Self::build_internal(name, archetype, skeleton, clips)
    }

    fn build_synthetic_coliseum_rig(
        name: &str,
        skeleton: Skeleton,
        baked_clips: Vec<(String, AnimationClip, Vec3, f32, bool)>,
    ) -> Self {
        let archetype = RigArchetype::Humanoid;
        let roles = BoneRoleMap::detect(&skeleton, archetype);
        let lf = roles.legs.first().map(|l| l.end).unwrap_or(roles.pelvis);
        let rf = roles.legs.get(1).map(|l| l.end).unwrap_or(lf);

        let mut catalog = Vec::with_capacity(baked_clips.len());
        let mut next_notify_id = 6000u32;
        for (clip_name, clip, baked_vel, baked_yaw, baked_loop) in baked_clips {
            let cls = classify_mixamo_clip(&clip_name, baked_vel, baked_yaw, clip.duration);
            let nom_vel = if Vec3::new(baked_vel.x, 0.0, baked_vel.z).length() > 0.1 {
                sanitize_vec3(baked_vel)
            } else {
                Vec3::from_array(cls.nominal_vel_local)
            };
            let nom_yaw = if baked_yaw.is_finite() && baked_yaw.abs() > 0.1 {
                baked_yaw
            } else {
                cls.nominal_yaw_rate
            };
            let notifies = detect_footstep_notifies(&skeleton, &clip, lf, rf, next_notify_id);
            next_notify_id += notifies.len() as u32 + 1;
            catalog.push(SmartClipEntry {
                clip,
                allowed_states: cls.allowed_states,
                nominal_vel_local: nom_vel,
                nominal_yaw_rate: nom_yaw,
                looping: baked_loop || cls.looping,
                notifies,
            });
        }
        let mixamo_count = catalog.len();
        Self::build_from_catalog(name, archetype, skeleton, roles, catalog, mixamo_count)
    }

    fn build_internal(
        name: &str,
        archetype: RigArchetype,
        skeleton: Skeleton,
        extra_clips: Vec<AnimationClip>,
    ) -> Self {
        let roles = BoneRoleMap::detect(&skeleton, archetype);
        let mut catalog = build_smart_clip_catalog(archetype, &skeleton, &roles);
        for clip in extra_clips {
            if !catalog
                .iter()
                .any(|e| e.clip.name.eq_ignore_ascii_case(&clip.name))
            {
                catalog.push(SmartClipEntry {
                    clip,
                    allowed_states: vec![SmartContextState::Locomotion, SmartContextState::CombatAction],
                    nominal_vel_local: Vec3::ZERO,
                    nominal_yaw_rate: 0.0,
                    looping: true,
                    notifies: Vec::new(),
                });
            }
        }
        Self::build_from_catalog(name, archetype, skeleton, roles, catalog, 0)
    }

    fn build_from_catalog(
        name: &str,
        archetype: RigArchetype,
        skeleton: Skeleton,
        roles: BoneRoleMap,
        catalog: Vec<SmartClipEntry>,
        mixamo_clip_count: usize,
    ) -> Self {
        let lf = roles.legs.first().map(|l| l.end).unwrap_or(roles.pelvis);
        let rf = roles
            .legs
            .get(1)
            .map(|l| l.end)
            .unwrap_or(lf);

        let mut motion_db = MotionDatabase::default();
        for (cid, entry) in catalog.iter().enumerate() {
            motion_db.build_from_clip_with_motion(
                cid,
                &entry.clip,
                &skeleton,
                roles.pelvis,
                lf,
                rf,
                0.08,
                entry.nominal_vel_local,
                entry.nominal_yaw_rate,
            );
        }

        let rest = skeleton.rest_poses();
        let joint_count = skeleton.joints.len().max(1);
        let world_mats = skeleton.compute_world_matrices(&rest);
        let ragdoll = Box::new(RagdollRig::from_skeleton(&skeleton, &rest, Mat4::IDENTITY));
        let foot_locks = vec![FootLockState::default(); roles.legs.len()];

        let head_anchor = roles
            .head
            .and_then(|h| world_mats.get(h))
            .map(|m| sanitize_vec3(m.transform_point3(Vec3::new(0.0, 0.04, -0.09))))
            .unwrap_or(Vec3::new(0.0, 1.65, -0.09));
        let chest_anchor = roles
            .chest
            .or_else(|| roles.spine.last().copied())
            .and_then(|c| world_mats.get(c))
            .map(|m| sanitize_vec3(m.transform_point3(Vec3::new(-0.21, 0.12, -0.14))))
            .unwrap_or(Vec3::new(-0.21, 1.38, -0.14));
        let tail_anchor = roles
            .tail
            .first()
            .and_then(|&t| world_mats.get(t))
            .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
            .unwrap_or(Vec3::new(0.0, 0.65, -0.45));
        let tail_segments = roles.tail.len().max(3);

        let hair_chain = VerletChain::new(head_anchor, 5, 0.08, Vec3::new(0.0, -0.85, -0.52));
        let cape_cloth = ClothGrid::new(chest_anchor, 4, 4, 0.14);
        let tail_chain = VerletChain::new(tail_anchor, tail_segments, 0.14, Vec3::new(0.0, -0.25, -0.96));
        let wind_field = WindField3D::default();

        Self {
            preset_name: name.to_string(),
            archetype,
            skeleton,
            roles,
            catalog,
            motion_db,
            config: SmartAnimConfig::default(),
            context_state: SmartContextState::Idle,
            active_clip_idx: 0,
            clip_time_s: 0.0,
            upper_layer_weight: 0.0,
            upper_clip_time_s: 0.0,
            inertializer: Inertializer::new(joint_count, 0.20),
            final_inertializer: crate::anim_graph_data::InertialPoseBlender::new(joint_count),
            prev_aiming: false,
            prev_poses: rest.clone(),
            prev_prev_poses: rest.clone(),
            prev_raw_poses: rest.clone(),
            prev_prev_raw_poses: rest,
            last_dt: 1.0 / 60.0,
            switch_cooldown_s: 0.0,
            time_s: 0.0,
            aim_yaw_rad: 0.0,
            aim_pitch_rad: 0.0,
            smoothed_vel_world: Vec3::ZERO,
            prev_vel_world: Vec3::ZERO,
            prev_yaw: 0.0,
            yaw_rate: 0.0,
            lean_pitch_rad: 0.0,
            lean_bank_rad: 0.0,
            mech_torso_lag_yaw: 0.0,
            fps_sway_phase: 0.0,
            fps_recoil_kick: 0.0,
            was_grounded: true,
            airborne_time_s: 0.0,
            airborne_peak_fall_speed: 0.0,
            landing_timer_s: 0.0,
            landing_duration_s: 0.32,
            landing_impact: 0.0,
            mantle_timer_s: 0.0,
            vault_timer_s: 0.0,
            stagger_timer_s: 0.0,
            ledge_top_y: 0.0,
            wall_point: Vec3::ZERO,
            wall_normal: Vec3::Z,
            foot_locks,
            smoothed_pelvis_drop: 0.0,
            physiology: HumanPhysiology::default(),
            attention: HumanAttention::default(),
            acoustic_memory_s: 0.0,
            blink_elapsed_s: 0.0,
            eye_yaw_rad: 0.0,
            eye_pitch_rad: 0.0,
            saccade_timer_s: 0.6,
            morph_rig: MorphTargetRig::new(),
            facs_overrides: HashMap::new(),
            hit_reaction: PhysicalHitReaction::new(joint_count),
            ragdoll,
            last_world_mats: world_mats,
            hair_chain,
            jiggle: None,
            cape_cloth,
            tail_chain,
            wind_field,
            held_feel_state: HeldObjectFeelState::default(),
            prev_firing: false,
            mixamo_clip_count,
        }
    }

    pub fn preset_name(&self) -> &str {
        &self.preset_name
    }

    pub fn archetype(&self) -> RigArchetype {
        self.archetype
    }

    /// Install (or remove) the jiggle rig that runs on every step's final pose. The rig's joint
    /// count must match this controller's skeleton.
    pub fn set_jiggle(&mut self, rig: Option<crate::jiggle_runtime::JiggleRig>) -> bool {
        if rig
            .as_ref()
            .is_some_and(|r| r.joint_count() != self.skeleton.joints.len())
        {
            return false;
        }
        self.jiggle = rig.map(Box::new);
        true
    }

    pub fn jiggle_mut(&mut self) -> Option<&mut crate::jiggle_runtime::JiggleRig> {
        self.jiggle.as_deref_mut()
    }

    pub fn skeleton(&self) -> &Skeleton {
        &self.skeleton
    }

    pub fn config(&self) -> &SmartAnimConfig {
        &self.config
    }

    pub fn context_state(&self) -> SmartContextState {
        self.context_state
    }

    pub fn physiology(&self) -> &HumanPhysiology {
        &self.physiology
    }

    pub fn clip_names(&self) -> Vec<&str> {
        self.catalog.iter().map(|c| c.clip.name.as_str()).collect()
    }

    pub fn mixamo_clip_count(&self) -> usize {
        self.mixamo_clip_count
    }

    pub fn finger_bone_count(&self) -> usize {
        count_finger_bones(&self.skeleton)
    }

    /// Construct a [`SmartAnimController`] directly on an imported Mixamo character skeleton
    /// (preserving all 30 finger bones for 5-finger procedural grasping) and ingest its mocap clips.
    pub fn from_mixamo_character(
        name: &str,
        skeleton: Skeleton,
        clips: Vec<(String, AnimationClip)>,
    ) -> (Self, MixamoIngestReport) {
        let mut ctrl = Self::build_internal(name, RigArchetype::Humanoid, skeleton.clone(), Vec::new());
        let report = ctrl.ingest_mixamo_clips(&skeleton, &clips, true);
        (ctrl, report)
    }

    /// Retarget (if needed), auto-classify, and ingest Mixamo optical mocap clips into this
    /// controller's `MotionDatabase`. When `replace_procedural` is true, procedural clips sharing
    /// the same state & speed tier are replaced so real Mixamo mocap drives the character.
    pub fn ingest_mixamo_clips(
        &mut self,
        source_skeleton: &Skeleton,
        clips: &[(String, AnimationClip)],
        replace_procedural: bool,
    ) -> MixamoIngestReport {
        let mapping = map_mixamo_skeleton(source_skeleton, &self.skeleton);
        let lf = self.roles.legs.first().map(|l| l.end).unwrap_or(self.roles.pelvis);
        let rf = self.roles.legs.get(1).map(|l| l.end).unwrap_or(lf);

        let mut ingested_clips = Vec::new();
        let mut replaced_procedural = 0usize;
        let mut next_notify_id = 5000u32;

        for (label, raw_clip) in clips {
            let clip_name = if !label.trim().is_empty() {
                label.trim().to_string()
            } else {
                raw_clip.name.clone()
            };
            let (mut retargeted, measured_vel, measured_yaw) =
                retarget_mixamo_clip(source_skeleton, &self.skeleton, raw_clip, true);
            retargeted.name = clip_name.clone();

            let cls = classify_mixamo_clip(
                &clip_name,
                measured_vel,
                measured_yaw,
                retargeted.duration,
            );
            let nom_vel = Vec3::from_array(cls.nominal_vel_local);
            let notifies = detect_footstep_notifies(&self.skeleton, &retargeted, lf, rf, next_notify_id);
            next_notify_id += notifies.len() as u32 + 1;

            if replace_procedural {
                let before = self.catalog.len();
                let target_speed = Vec3::new(nom_vel.x, 0.0, nom_vel.z).length();
                self.catalog.retain(|entry| {
                    let same_primary_state = entry
                        .allowed_states
                        .first()
                        .zip(cls.allowed_states.first())
                        .is_some_and(|(a, b)| a == b);
                    if !same_primary_state {
                        return true;
                    }
                    let es = Vec3::new(entry.nominal_vel_local.x, 0.0, entry.nominal_vel_local.z).length();
                    let speed_close = (es - target_speed).abs() < 1.1;
                    let dir_close = if target_speed > 0.4 && es > 0.4 {
                        entry.nominal_vel_local.normalize_or_zero().dot(nom_vel.normalize_or_zero()) > 0.65
                    } else {
                        true
                    };
                    !(speed_close && dir_close)
                });
                replaced_procedural += before.saturating_sub(self.catalog.len());
            }

            self.catalog.push(SmartClipEntry {
                clip: retargeted,
                allowed_states: cls.allowed_states,
                nominal_vel_local: nom_vel,
                nominal_yaw_rate: cls.nominal_yaw_rate,
                looping: cls.looping,
                notifies,
            });
            ingested_clips.push(clip_name);
            self.mixamo_clip_count += 1;
        }

        // Rebuild MotionDatabase so Trajectory Motion Matching indexes all new Mixamo mocap clips.
        let mut new_db = MotionDatabase::default();
        for (cid, entry) in self.catalog.iter().enumerate() {
            new_db.build_from_clip_with_motion(
                cid,
                &entry.clip,
                &self.skeleton,
                self.roles.pelvis,
                lf,
                rf,
                0.08,
                entry.nominal_vel_local,
                entry.nominal_yaw_rate,
            );
        }
        self.motion_db = new_db;
        if self.active_clip_idx >= self.catalog.len() {
            self.active_clip_idx = 0;
            self.clip_time_s = 0.0;
        }

        MixamoIngestReport {
            source_rig: if is_mixamo_skeleton(source_skeleton) {
                "Mixamo".to_string()
            } else {
                "Humanoid".to_string()
            },
            mapped_body_bones: mapping.mapped_body_bones,
            mapped_finger_bones: mapping.mapped_finger_bones,
            ingested_clips,
            replaced_procedural,
            total_catalog_clips: self.catalog.len(),
        }
    }

    /// Update live smart animation configuration (sanitizing responsiveness & pelvis drop).
    pub fn apply_config(&mut self, mut cfg: SmartAnimConfig) {
        cfg.responsiveness = sanitize_f32(cfg.responsiveness, 0.12).clamp(0.03, 0.6);
        cfg.max_pelvis_drop = sanitize_f32(cfg.max_pelvis_drop, 0.38).clamp(0.0, 1.2);
        cfg.gaze_target = cfg.gaze_target.and_then(sanitize_arr3_opt);
        self.inertializer.half_life = cfg.responsiveness;
        self.config = cfg;
    }

    /// Inject a physical hit impulse onto an optional bone hint, triggering spring-damper recoil
    /// and a short stagger state on heavy impacts.
    pub fn inject_hit(&mut self, bone_hint: Option<&str>, impulse_world: Vec3) {
        let imp = sanitize_vec3(impulse_world);
        let mag = imp.length();
        if mag <= 1e-5 {
            return;
        }
        let target_bone = bone_hint
            .and_then(|hint| {
                let low = hint.trim().to_ascii_lowercase();
                self.skeleton
                    .joints
                    .iter()
                    .position(|j| j.name.to_ascii_lowercase().contains(&low))
            })
            .or(self.roles.chest)
            .or_else(|| self.roles.spine.first().copied())
            .unwrap_or(self.roles.pelvis);

        let has_stagger_clip = self
            .catalog
            .iter()
            .any(|e| e.allowed_states.contains(&SmartContextState::Staggering));
        let spring_imp = if mag >= 3.0 && has_stagger_clip && self.ragdoll.mode == RagdollMode::Kinematic {
            imp * 0.12
        } else {
            imp
        };
        let prop_depth = if has_stagger_clip { 1 } else { 2 };
        self.hit_reaction
            .apply_impulse(&self.skeleton, target_bone, spring_imp, &self.last_world_mats, prop_depth);
        if self.ragdoll.mode != RagdollMode::Kinematic {
            self.ragdoll.apply_bone_impulse(target_bone, imp);
        }
        if mag >= 3.0 {
            self.stagger_timer_s = (0.55 + (mag * 0.09).min(0.85)).min(1.45);
        }
        self.physiology.adrenaline = (self.physiology.adrenaline + 0.35).min(1.0);
        self.physiology.flinch_impulse = (self.physiology.flinch_impulse + 0.65).min(1.0);
    }

    /// Activate full physics ragdoll simulation from the current animated pose.
    pub fn trigger_ragdoll(&mut self, root_xform: Mat4, inherited_vel: Vec3) {
        let vel = sanitize_vec3(inherited_vel);
        let xform = if root_xform.is_finite() {
            root_xform
        } else {
            Mat4::IDENTITY
        };
        self.ragdoll
            .activate_from_pose(&self.skeleton, &self.prev_poses, xform, vel);
        self.context_state = SmartContextState::Ragdoll;
    }

    /// Smoothly blend out of ragdoll back into live animation over `duration_s` seconds.
    pub fn trigger_get_up(&mut self, duration_s: f32) {
        let dur = sanitize_f32(duration_s, 0.65).clamp(0.1, 3.0);
        self.ragdoll.start_recovery(dur);
        self.context_state = SmartContextState::GettingUp;
    }

    /// Set a manual ARKit FACS channel override (`0.0..=1.0`).
    pub fn set_facs_override(&mut self, channel: &str, weight: f32) {
        let w = sanitize_f32(weight, 0.0).clamp(0.0, 1.0);
        if let Some(idx) = MorphTargetRig::channel_index(channel).or_else(|| {
            FACS_CHANNELS
                .iter()
                .position(|&c| c.eq_ignore_ascii_case(channel))
        }) {
            self.facs_overrides.insert(idx, w);
        }
    }

    /// Clear all manual FACS overrides.
    pub fn clear_facs_overrides(&mut self) {
        self.facs_overrides.clear();
    }

    /// Execute the full 8-stage Smart Motion Brain pipeline for `dt_s` seconds.
    pub fn step(
        &mut self,
        input: &SmartAnimInput,
        world: &dyn AnimWorldQuery,
        dt_s: f32,
    ) -> SmartAnimOutput {
        // ====================================================================
        // Stage 1: Strict NaN / Infinity Sanitization
        // ====================================================================
        let dt = sanitize_f32(dt_s, 1.0 / 60.0).clamp(0.0, 0.1);
        let step_dt = dt.max(1e-4);
        self.time_s += dt;
        self.switch_cooldown_s = (self.switch_cooldown_s - dt).max(0.0);

        let world_pos = sanitize_vec3(input.world_pos);
        let facing_yaw = wrap_angle(sanitize_f32(input.facing_yaw_rad, 0.0));
        let desired_yaw = wrap_angle(sanitize_f32(input.desired_facing_yaw_rad, facing_yaw));
        let vel_world = sanitize_vec3(input.velocity_world);
        let des_vel_world = sanitize_vec3(input.desired_velocity_world);
        let peek_dir = sanitize_f32(input.peek_dir, 0.0).clamp(-1.0, 1.0);
        let ambient_temp = sanitize_f32(input.ambient_temp_c, 20.0).clamp(-60.0, 60.0);
        let suppression = sanitize_f32(input.suppression, 0.0).clamp(0.0, 1.0);
        let health = sanitize_f32(input.health, 100.0).clamp(0.0, 100.0);

        let root_rot = Quat::from_rotation_y(facing_yaw);
        let inv_root_rot = root_rot.inverse();
        let fwd_world = (root_rot * Vec3::Z).normalize_or_zero();
        let right_world = (root_rot * Vec3::X).normalize_or_zero();
        let root_xform = Mat4::from_translation(world_pos) * Mat4::from_quat(root_rot);

        // ====================================================================
        // Stage 2: Spring-Damped Trajectory Predictor & Turn/Pivot Analysis
        // ====================================================================
        let smooth_alpha = 1.0 - (-dt / self.config.responsiveness.max(0.04)).exp();
        self.smoothed_vel_world = self.smoothed_vel_world.lerp(vel_world, smooth_alpha.clamp(0.0, 1.0));

        let vel_xz = Vec3::new(vel_world.x, 0.0, vel_world.z);
        let des_vel_xz = Vec3::new(des_vel_world.x, 0.0, des_vel_world.z);
        let speed_mps = vel_xz.length();
        let des_speed_mps = des_vel_xz.length();

        let vel_local = inv_root_rot * vel_xz;
        let des_vel_local = inv_root_rot * des_vel_xz;

        let yaw_delta = wrap_angle(facing_yaw - self.prev_yaw);
        let raw_yaw_rate = (yaw_delta / step_dt).clamp(-12.0, 12.0);
        self.yaw_rate = self.yaw_rate + (raw_yaw_rate - self.yaw_rate) * smooth_alpha;
        self.prev_yaw = facing_yaw;

        let yaw_error = wrap_angle(desired_yaw - facing_yaw);
        let accel_world = (vel_xz - self.prev_vel_world) / step_dt;
        self.prev_vel_world = vel_xz;
        let accel_local = inv_root_rot * accel_world;

        // Predict future character-local trajectory at +0.2s, +0.4s, +0.6s
        let mut future_pos_xz = [[0.0f32; 2]; 3];
        let mut future_dir_xz = [[0.0f32; 2]; 3];
        let tau = self.config.responsiveness.max(0.05);
        for (k, &t_off) in [0.2f32, 0.4, 0.6].iter().enumerate() {
            let decay = (-t_off / tau).exp();
            let avg_v = des_vel_local + (vel_local - des_vel_local) * ((1.0 - decay) * tau / t_off);
            future_pos_xz[k] = [avg_v.x * t_off, avg_v.z * t_off];
            let pred_yaw = yaw_error * (1.0 - decay);
            future_dir_xz[k] = [pred_yaw.sin(), pred_yaw.cos()];
        }

        let is_pivot_brake = self.archetype != RigArchetype::FpsArms
            && speed_mps > 1.2
            && des_speed_mps > 0.6
            && vel_xz.normalize_or_zero().dot(des_vel_xz.normalize_or_zero()) < -0.342;
        let is_turn_in_place = self.archetype != RigArchetype::FpsArms
            && speed_mps < 0.35
            && des_speed_mps < 0.35
            && yaw_error.abs() > 35.0_f32.to_radians();

        // ====================================================================
        // Stage 3: World-Aware Contextual Decision Engine
        // ====================================================================
        let ground_center = world.probe_ground(
            [world_pos.x, world_pos.z],
            world_pos.y + 1.8,
            world_pos.y - 2.5,
        );
        let probe_h = match self.archetype {
            RigArchetype::Quadruped => 0.55,
            RigArchetype::Mech => 1.5,
            RigArchetype::FpsArms => 1.45,
            RigArchetype::Humanoid => 1.0,
        };
        let obstacle = if self.config.environmental_awareness {
            world.probe_obstacle(world_pos + Vec3::Y * probe_h, fwd_world, 1.55)
        } else {
            None
        };
        let wall_distance_m = obstacle.map(|o| o.distance);
        let ledge_height_m = obstacle
            .and_then(|o| o.top_y)
            .map(|ty| ty - ground_center.map_or(world_pos.y, |g| g.y));

        // Update timers
        self.stagger_timer_s = (self.stagger_timer_s - dt).max(0.0);
        self.mantle_timer_s = (self.mantle_timer_s - dt).max(0.0);
        self.vault_timer_s = (self.vault_timer_s - dt).max(0.0);
        self.landing_timer_s = (self.landing_timer_s - dt).max(0.0);

        if !input.grounded && self.archetype != RigArchetype::FpsArms {
            self.airborne_time_s += dt;
            self.airborne_peak_fall_speed =
                self.airborne_peak_fall_speed.max((-vel_world.y).max(0.0));
        } else if !self.was_grounded && input.grounded && self.archetype != RigArchetype::FpsArms {
            if self.airborne_time_s > 0.06 || self.airborne_peak_fall_speed > 1.2 {
                self.landing_impact = (self.airborne_peak_fall_speed / 7.5).clamp(0.25, 1.0);
                self.landing_duration_s = 0.24 + self.landing_impact * 0.22;
                self.landing_timer_s = self.landing_duration_s;
            }
            self.airborne_time_s = 0.0;
            self.airborne_peak_fall_speed = 0.0;
        }
        self.was_grounded = input.grounded;

        let mut want_upper_layer = false;
        let prev_state = self.context_state;
        let (next_state, decision_reason) = if matches!(
            self.ragdoll.mode,
            RagdollMode::Active | RagdollMode::BlendingToRagdoll { .. }
        ) {
            (SmartContextState::Ragdoll, "ragdoll_active".to_string())
        } else if matches!(self.ragdoll.mode, RagdollMode::Recovering { .. }) {
            (SmartContextState::GettingUp, "ragdoll_recovering".to_string())
        } else if self.stagger_timer_s > 0.0 {
            (SmartContextState::Staggering, "heavy_hit_stagger".to_string())
        } else if self.vault_timer_s > 0.0 {
            (SmartContextState::Vaulting, "vault_active".to_string())
        } else if self.mantle_timer_s > 0.0 {
            (SmartContextState::Mantling, "mantle_active".to_string())
        } else if self.config.environmental_awareness
            && input.mantle_requested
            && self.archetype != RigArchetype::FpsArms
            && obstacle.is_some_and(|o| {
                o.top_y.is_some()
                    && ledge_height_m.is_some_and(|h| (0.45..=2.25).contains(&h))
            })
        {
            let obs = obstacle.unwrap();
            self.ledge_top_y = obs.top_y.unwrap_or(world_pos.y + 1.2);
            self.wall_point = obs.point;
            self.wall_normal = obs.normal;
            if obs.depth_m < 0.9 {
                self.vault_timer_s = 0.58;
                (
                    SmartContextState::Vaulting,
                    format!("thin_ledge_vault(depth={:.2}m)", obs.depth_m),
                )
            } else {
                self.mantle_timer_s = 0.72;
                (
                    SmartContextState::Mantling,
                    format!("ledge_mantle(h={:.2}m)", ledge_height_m.unwrap_or(1.2)),
                )
            }
        } else if !input.grounded && self.archetype != RigArchetype::FpsArms {
            (SmartContextState::Airborne, "airborne_ungrounded".to_string())
        } else if self.landing_timer_s > 0.0 && self.archetype != RigArchetype::FpsArms {
            (
                SmartContextState::Landing,
                format!("touchdown_landing(impact={:.2})", self.landing_impact),
            )
        } else if self.archetype == RigArchetype::FpsArms
            && self.config.environmental_awareness
            && wall_distance_m.is_some_and(|d| d < 0.85)
        {
            (
                SmartContextState::WeaponWallTuck,
                format!("fps_wall_tuck(dist={:.2}m)", wall_distance_m.unwrap_or(0.5)),
            )
        } else if self.archetype == RigArchetype::Humanoid
            && self.config.environmental_awareness
            && obstacle.is_some_and(|o| o.distance < 1.05)
            && (input.cover_requested || speed_mps < 0.85)
        {
            let obs = obstacle.unwrap();
            self.wall_point = obs.point;
            self.wall_normal = obs.normal;
            if peek_dir.abs() > 0.25 {
                (
                    SmartContextState::CoverPeek,
                    format!("cover_peek(dir={:.1})", peek_dir),
                )
            } else {
                (
                    SmartContextState::CoverBrace,
                    format!("cover_brace(dist={:.2}m)", obs.distance),
                )
            }
        } else if input.firing || input.reloading || input.aiming || input.combat_action.is_some() {
            if speed_mps > 0.25 || des_speed_mps > 0.25 {
                want_upper_layer = true;
                if input.crouching {
                    (
                        SmartContextState::Crouching,
                        format!("layered_crouch_combat(speed={:.2}m/s)", speed_mps),
                    )
                } else {
                    (
                        SmartContextState::Locomotion,
                        format!("layered_locomotion_combat(speed={:.2}m/s)", speed_mps),
                    )
                }
            } else {
                (SmartContextState::CombatAction, "combat_action_input".to_string())
            }
        } else if input.crouching {
            (SmartContextState::Crouching, "crouch_stance".to_string())
        } else if is_pivot_brake {
            (SmartContextState::PivotBrake, "sharp_reversal_pivot_brake".to_string())
        } else if is_turn_in_place {
            (
                SmartContextState::TurnInPlace,
                format!("turn_in_place(err={:.1}deg)", yaw_error.to_degrees()),
            )
        } else if speed_mps > 0.2 || des_speed_mps > 0.2 {
            (
                SmartContextState::Locomotion,
                format!("locomotion(speed={:.2}m/s)", speed_mps),
            )
        } else {
            (SmartContextState::Idle, "idle_standing".to_string())
        };
        self.context_state = next_state;

        let target_upper_w = if want_upper_layer { 1.0 } else { 0.0 };
        let upper_alpha = (1.0 - (-dt * 12.0).exp()).clamp(0.0, 1.0);
        self.upper_layer_weight = sanitize_f32(
            self.upper_layer_weight + (target_upper_w - self.upper_layer_weight) * upper_alpha,
            0.0,
        )
        .clamp(0.0, 1.0);

        // ====================================================================
        // Stage 4: Trajectory Motion Matching + Critically-Damped Inertializer
        // ====================================================================
        let lf_idx = self.roles.legs.first().map(|l| l.end).unwrap_or(self.roles.pelvis);
        let rf_idx = self.roles.legs.get(1).map(|l| l.end).unwrap_or(lf_idx);
        let cur_root_p = self
            .last_world_mats
            .get(self.roles.pelvis)
            .map(|m| m.transform_point3(Vec3::ZERO))
            .unwrap_or(Vec3::ZERO);
        let cur_lf = self
            .last_world_mats
            .get(lf_idx)
            .map(|m| m.transform_point3(Vec3::ZERO) - cur_root_p)
            .unwrap_or(Vec3::ZERO);
        let cur_rf = self
            .last_world_mats
            .get(rf_idx)
            .map(|m| m.transform_point3(Vec3::ZERO) - cur_root_p)
            .unwrap_or(Vec3::ZERO);

        let query = MotionFeature {
            clip_id: self.active_clip_idx,
            frame_time: self.clip_time_s,
            future_pos_xz,
            future_dir_xz,
            left_foot_pos: cur_lf.to_array(),
            right_foot_pos: cur_rf.to_array(),
            hip_velocity: vel_local.to_array(),
        };

        let mut match_cost = 0.0f32;
        let forced_clip =
            self.pick_explicit_clip_for_state(next_state, input, peek_dir, yaw_error, vel_local);
        let (chosen_clip, chosen_time) = if let Some(cid) = forced_clip {
            (cid, if cid == self.active_clip_idx { self.clip_time_s } else { 0.0 })
        } else if self.config.motion_matching {
            if let Some(m) = self.motion_db.search_filtered(
                &query,
                1.0,
                0.35,
                Some((self.active_clip_idx, self.clip_time_s)),
                0.08,
                |cid| {
                    self.catalog
                        .get(cid)
                        .is_some_and(|e| e.allowed_states.contains(&next_state))
                },
            ) {
                match_cost = m.cost;
                if m.clip_id != self.active_clip_idx
                    && (next_state != prev_state || self.switch_cooldown_s <= 0.0)
                {
                    (m.clip_id, m.frame_time)
                } else {
                    (self.active_clip_idx, self.clip_time_s)
                }
            } else {
                (self.active_clip_idx, self.clip_time_s)
            }
        } else {
            let fallback = self
                .catalog
                .iter()
                .position(|e| e.allowed_states.contains(&next_state))
                .unwrap_or(0);
            (fallback, if fallback == self.active_clip_idx { self.clip_time_s } else { 0.0 })
        };

        let state_changed = next_state != prev_state;
        let clip_changed = chosen_clip != self.active_clip_idx;
        if (clip_changed || state_changed) && chosen_clip < self.catalog.len() {
            let target_pose = self.catalog[chosen_clip]
                .clip
                .sample(&self.skeleton, chosen_time);
            if !self.prev_raw_poses.is_empty() {
                let prev_prev = if self.prev_prev_raw_poses.is_empty() {
                    &self.prev_raw_poses
                } else {
                    &self.prev_prev_raw_poses
                };
                self.inertializer.trigger_transition(
                    &self.prev_raw_poses,
                    prev_prev,
                    &target_pose,
                    self.last_dt.max(1.0 / 60.0),
                );
            }
            self.active_clip_idx = chosen_clip;
            self.clip_time_s = chosen_time;
            self.switch_cooldown_s = 0.10;
        }

        // Stride warping playback rate computation
        let nom_speed = self
            .catalog
            .get(self.active_clip_idx)
            .map(|e| Vec3::new(e.nominal_vel_local.x, 0.0, e.nominal_vel_local.z).length())
            .unwrap_or(0.0);
        let (stride_scale, playback_rate) = if self.config.stride_warping
            && next_state == SmartContextState::Locomotion
            && nom_speed > 0.25
            && speed_mps > 0.1
        {
            let ratio = (speed_mps / nom_speed).clamp(0.45, 1.65);
            let ss = ratio.sqrt().clamp(0.82, 1.15);
            let pr = (ratio / ss).clamp(0.6, 1.55);
            (ss, pr)
        } else {
            (1.0, 1.0)
        };

        let prev_clip_t = self.clip_time_s;
        let mut fired_notifies = Vec::new();
        // root motion the playing clip's pelvis/root carries over this step, in the clip's own
        // frame: horizontal translation and yaw (vertical bounce is pose, not locomotion)
        let mut root_motion = RootMotionDelta::default();
        let raw_poses = if let Some(entry) = self.catalog.get(self.active_clip_idx) {
            let dur = entry.clip.duration.max(1e-4);
            let adv = dt * playback_rate;
            let new_t = if entry.looping {
                (prev_clip_t + adv).rem_euclid(dur)
            } else {
                (prev_clip_t + adv).min(dur)
            };
            self.clip_time_s = new_t;
            let end_t = if entry.looping { prev_clip_t + adv } else { new_t };
            let rm = entry.clip.extract_root_motion(&self.skeleton, self.roles.root, prev_clip_t, end_t, entry.looping);
            let yaw = 2.0 * rm.delta_rotation.y.atan2(rm.delta_rotation.w);
            root_motion = RootMotionDelta {
                delta_translation: Vec3::new(rm.delta_translation.x, 0.0, rm.delta_translation.z),
                delta_rotation: Quat::from_rotation_y(if yaw.is_finite() { yaw } else { 0.0 }),
            };
            // Collect crossed AnimNotifies
            for n in &entry.notifies {
                let nt = n.time.clamp(0.0, dur);
                let hit = if entry.looping && new_t < prev_clip_t {
                    nt > prev_clip_t || nt <= new_t
                } else {
                    nt > prev_clip_t && nt <= new_t
                };
                if hit {
                    fired_notifies.push(n.clone());
                }
            }
            entry.clip.sample(&self.skeleton, self.clip_time_s)
        } else {
            self.skeleton.rest_poses()
        };

        let mut poses = self.inertializer.apply(&raw_poses, dt);
        self.prev_prev_raw_poses = std::mem::replace(&mut self.prev_raw_poses, poses.clone());

        // Upper/lower body layered combat blend (legs keep striding while torso/arms aim/fire/reload)
        if self.upper_layer_weight > 0.01 {
            if let Some(upper_cid) = self.pick_explicit_clip_for_state(
                SmartContextState::CombatAction,
                input,
                peek_dir,
                yaw_error,
                vel_local,
            ) {
                if let Some(upper_entry) = self.catalog.get(upper_cid) {
                    let u_dur = upper_entry.clip.duration.max(1e-4);
                    self.upper_clip_time_s = (self.upper_clip_time_s + dt).rem_euclid(u_dur);
                    let upper_poses = upper_entry
                        .clip
                        .sample(&self.skeleton, self.upper_clip_time_s);

                    let mut upper_joints: Vec<usize> = Vec::with_capacity(16);
                    let mut push_unique = |idx: usize| {
                        if !upper_joints.contains(&idx) {
                            upper_joints.push(idx);
                        }
                    };
                    for &sp in &self.roles.spine {
                        push_unique(sp);
                    }
                    if let Some(ch) = self.roles.chest {
                        push_unique(ch);
                    }
                    if let Some(nk) = self.roles.neck {
                        push_unique(nk);
                    }
                    if let Some(hd) = self.roles.head {
                        push_unique(hd);
                    }
                    for arm in [&self.roles.left_arm, &self.roles.right_arm]
                        .into_iter()
                        .flatten()
                    {
                        if let Some(parent_idx) = self
                            .skeleton
                            .joints
                            .get(arm.root)
                            .and_then(|j| j.parent)
                        {
                            if parent_idx != self.roles.pelvis && parent_idx != self.roles.root {
                                push_unique(parent_idx);
                            }
                        }
                        push_unique(arm.root);
                        push_unique(arm.mid);
                        push_unique(arm.end);
                    }

                    let w = self.upper_layer_weight.clamp(0.0, 1.0);
                    for j in upper_joints {
                        if j < poses.len() && j < upper_poses.len() {
                            let base_q = if poses[j].rotation.is_finite()
                                && poses[j].rotation.length_squared() > 1e-8
                            {
                                poses[j].rotation.normalize()
                            } else {
                                Quat::IDENTITY
                            };
                            let upper_q = if upper_poses[j].rotation.is_finite()
                                && upper_poses[j].rotation.length_squared() > 1e-8
                            {
                                upper_poses[j].rotation.normalize()
                            } else {
                                Quat::IDENTITY
                            };
                            poses[j].rotation = base_q.slerp(upper_q, w).normalize();
                        }
                    }
                }
            }
        } else {
            self.upper_clip_time_s = 0.0;
        }

        // ====================================================================
        // Stage 5: Orientation Warping & Stride Warping
        // ====================================================================
        let active_is_strafe = self
            .catalog
            .get(self.active_clip_idx)
            .is_some_and(|e| e.nominal_vel_local.x.abs() > 0.5);
        let mut orientation_warp_deg = 0.0f32;
        if self.config.orientation_warping
            && next_state == SmartContextState::Locomotion
            && !active_is_strafe
            && self.archetype != RigArchetype::FpsArms
            && speed_mps > 0.35
        {
            let move_yaw_local = vel_local.x.atan2(vel_local.z);
            let warp = move_yaw_local.clamp(-35.0_f32.to_radians(), 35.0_f32.to_radians());
            orientation_warp_deg = warp.to_degrees();
            let pelvis_w = warp * 0.45;
            let wm_warp = self.skeleton.compute_world_matrices(&poses);
            if self.roles.pelvis < poses.len() {
                let p_rot = self.skeleton.joints[self.roles.pelvis]
                    .parent
                    .and_then(|p| wm_warp.get(p))
                    .map(|m| m.to_scale_rotation_translation().1.normalize())
                    .unwrap_or(Quat::IDENTITY);
                let dq = (p_rot.conjugate() * Quat::from_rotation_y(pelvis_w) * p_rot).normalize();
                poses[self.roles.pelvis].rotation = (dq * poses[self.roles.pelvis].rotation).normalize();
            }
            let spine_count = self.roles.spine.len().max(1) as f32;
            let wm_sp = self.skeleton.compute_world_matrices(&poses);
            for &sp in &self.roles.spine {
                if sp < poses.len() {
                    let p_rot = self.skeleton.joints[sp]
                        .parent
                        .and_then(|p| wm_sp.get(p))
                        .map(|m| m.to_scale_rotation_translation().1.normalize())
                        .unwrap_or(Quat::IDENTITY);
                    let dq = (p_rot.conjugate()
                        * Quat::from_rotation_y(-pelvis_w / spine_count)
                        * p_rot)
                        .normalize();
                    poses[sp].rotation = (dq * poses[sp].rotation).normalize();
                }
            }
        }

        if self.config.stride_warping && (stride_scale - 1.0).abs() > 1e-3 {
            let rest = self.skeleton.rest_poses();
            for leg in &self.roles.legs {
                if leg.root < poses.len() && leg.root < rest.len() {
                    let q_rel =
                        (poses[leg.root].rotation * rest[leg.root].rotation.conjugate()).normalize();
                    let (axis, ang) = q_rel.to_axis_angle();
                    let scaled_ang = (ang * stride_scale).clamp(-1.35, 1.35);
                    if scaled_ang.abs() > 1e-5 {
                        poses[leg.root].rotation =
                            (Quat::from_axis_angle(axis, scaled_ang) * rest[leg.root].rotation)
                                .normalize();
                    }
                }
            }
        }

        // ====================================================================
        // Stage 6: Momentum Lean, Banking & Archetype Secondary Dynamics
        // ====================================================================
        let target_pitch = (accel_local.z * 0.018).clamp(-0.14, 0.14);
        let target_bank = if active_is_strafe {
            0.0
        } else {
            ((-accel_local.x * 0.015) - (speed_mps * self.yaw_rate * 0.015)).clamp(-0.14, 0.14)
        };
        self.lean_pitch_rad += (target_pitch - self.lean_pitch_rad) * smooth_alpha;
        self.lean_bank_rad += (target_bank - self.lean_bank_rad) * smooth_alpha;

        if self.archetype != RigArchetype::FpsArms
            && (self.lean_pitch_rad.abs() > 1e-4 || self.lean_bank_rad.abs() > 1e-4)
        {
            if let Some(&sp) = self.roles.spine.first() {
                if sp < poses.len() {
                    let wm_lean = self.skeleton.compute_world_matrices(&poses);
                    let p_rot = self.skeleton.joints[sp]
                        .parent
                        .and_then(|p| wm_lean.get(p))
                        .map(|m| m.to_scale_rotation_translation().1.normalize())
                        .unwrap_or(Quat::IDENTITY);
                    let world_lean = Quat::from_euler(
                        EulerRot::YXZ,
                        0.0,
                        self.lean_pitch_rad,
                        self.lean_bank_rad,
                    );
                    let dq = (p_rot.conjugate() * world_lean * p_rot).normalize();
                    poses[sp].rotation = (dq * poses[sp].rotation).normalize();
                }
            }
        }

        // Landing compression
        let mut extra_pelvis_drop = 0.0f32;
        if self.landing_timer_s > 0.0 && self.landing_duration_s > 1e-4 {
            let u = 1.0 - (self.landing_timer_s / self.landing_duration_s).clamp(0.0, 1.0);
            let env = (u * PI).sin();
            extra_pelvis_drop = self.landing_impact * 0.24 * env;
            if self.roles.pelvis < poses.len() {
                poses[self.roles.pelvis].translation.y -= extra_pelvis_drop;
            }
        }

        // Archetype-specific secondary dynamics
        match self.archetype {
            RigArchetype::Quadruped => {
                // Spine turn-curve & tail counterbalance
                let curve = (self.yaw_rate * 0.12).clamp(-0.28, 0.28);
                for &sp in &self.roles.spine {
                    if sp < poses.len() {
                        poses[sp].rotation =
                            (poses[sp].rotation * Quat::from_rotation_y(curve * 0.35)).normalize();
                    }
                }
                for (ti, &tb) in self.roles.tail.iter().enumerate() {
                    if tb < poses.len() {
                        let wag = -curve * (0.45 + ti as f32 * 0.15)
                            + (self.time_s * 3.5 - ti as f32 * 0.6).sin() * 0.08;
                        poses[tb].rotation =
                            (poses[tb].rotation * Quat::from_rotation_y(wag)).normalize();
                    }
                }
            }
            RigArchetype::Mech => {
                // Hydraulic torso lag behind pelvis turn
                let lag_target = (-self.yaw_rate * 0.14).clamp(-0.35, 0.35);
                self.mech_torso_lag_yaw += (lag_target - self.mech_torso_lag_yaw) * (dt * 4.5).min(1.0);
                if let Some(&torso) = self.roles.spine.first() {
                    if torso < poses.len() {
                        poses[torso].rotation = (poses[torso].rotation
                            * Quat::from_rotation_y(self.mech_torso_lag_yaw))
                        .normalize();
                    }
                }
            }
            RigArchetype::FpsArms => {
                // Breathing figure-8 weapon sway + turn lag + recoil kick
                self.fps_sway_phase += dt * (1.8 + speed_mps * 0.35);
                if input.firing {
                    self.fps_recoil_kick = (self.fps_recoil_kick + 0.18).min(0.35);
                }
                self.fps_recoil_kick *= (-dt * 12.0).exp();
                if let Some(wr) = self.roles.weapon_root {
                    if wr < poses.len() {
                        let sway_scale = if input.aiming { 0.0025 } else { 0.009 };
                        let sx = self.fps_sway_phase.sin() * sway_scale;
                        let sy = (self.fps_sway_phase * 2.0).sin() * sway_scale * 0.6;
                        let lag_yaw = (-self.yaw_rate * 0.04).clamp(-0.14, 0.14);
                        poses[wr].translation += Vec3::new(sx, sy, -self.fps_recoil_kick * 0.18);
                        poses[wr].rotation = (poses[wr].rotation
                            * Quat::from_euler(EulerRot::YXZ, lag_yaw, -self.fps_recoil_kick, 0.0))
                        .normalize();
                    }
                }
            }
            RigArchetype::Humanoid => {}
        }

        // ====================================================================
        // Stage 7: Living Autonomy, Physiology & 52-FACS Face
        // ====================================================================
        let mut morph_weights = [0.0f32; 52];
        if self.config.living_autonomy {
            self.step_living_autonomy(
                input,
                world_pos,
                facing_yaw,
                speed_mps,
                ambient_temp,
                suppression,
                health,
                dt,
                &mut poses,
                &mut morph_weights,
            );
        }

        // Layer optional audio-driven FACS curve track & phoneme lip-sync
        if let Some(track) = &input.facs_track {
            let t = sanitize_f32(input.facs_time_s, 0.0).max(0.0);
            let sampled = track.sample_at(t);
            for (dst, src) in morph_weights.iter_mut().zip(sampled.iter()) {
                *dst = dst.max(*src).clamp(0.0, 1.0);
            }
        }
        if !input.phonemes.is_empty() {
            let pt = sanitize_f32(input.phoneme_time_s, 0.0).max(0.0);
            self.morph_rig.weights = morph_weights;
            self.morph_rig.lip_sync_from_phonemes(&input.phonemes, pt);
            morph_weights = self.morph_rig.weights;
        }
        for (&idx, &w) in &self.facs_overrides {
            if idx < 52 {
                morph_weights[idx] = w.clamp(0.0, 1.0);
            }
        }

        // True additive aim offset (clamped [-50°, 50°] yaw, [-35°, 35°] pitch)
        let max_aim_yaw = 50.0_f32.to_radians();
        let max_aim_pitch = 35.0_f32.to_radians();
        let target_aim_yaw = if input.aiming {
            sanitize_f32(input.aim_yaw_rad, 0.0).clamp(-max_aim_yaw, max_aim_yaw)
        } else {
            0.0
        };
        let target_aim_pitch = if input.aiming {
            sanitize_f32(input.aim_pitch_rad, 0.0).clamp(-max_aim_pitch, max_aim_pitch)
        } else {
            0.0
        };
        let aim_alpha = (1.0 - (-dt * 14.0).exp()).clamp(0.0, 1.0);
        self.aim_yaw_rad = sanitize_f32(
            self.aim_yaw_rad + (target_aim_yaw - self.aim_yaw_rad) * aim_alpha,
            0.0,
        )
        .clamp(-max_aim_yaw, max_aim_yaw);
        self.aim_pitch_rad = sanitize_f32(
            self.aim_pitch_rad + (target_aim_pitch - self.aim_pitch_rad) * aim_alpha,
            0.0,
        )
        .clamp(-max_aim_pitch, max_aim_pitch);

        if self.archetype != RigArchetype::FpsArms
            && (self.aim_yaw_rad.abs() > 1.0e-4 || self.aim_pitch_rad.abs() > 1.0e-4)
        {
            let lower_spines: Vec<usize> = self
                .roles
                .spine
                .iter()
                .copied()
                .filter(|&s| Some(s) != self.roles.chest)
                .collect();
            let mut aim_targets: Vec<(usize, f32)> = Vec::with_capacity(5);
            if lower_spines.len() >= 2 {
                aim_targets.push((lower_spines[0], 0.20));
                aim_targets.push((lower_spines[1], 0.25));
            } else if lower_spines.len() == 1 {
                aim_targets.push((lower_spines[0], 0.45));
            }
            if let Some(chest) = self.roles.chest {
                aim_targets.push((chest, 0.35));
            } else if let Some(&last_sp) = lower_spines.last() {
                aim_targets.push((last_sp, 0.35));
            }
            if let Some(neck) = self.roles.neck {
                aim_targets.push((neck, 0.10));
            }
            if let Some(head) = self.roles.head {
                aim_targets.push((head, 0.10));
            }
            for (j_idx, w) in aim_targets {
                if j_idx < poses.len() {
                    let wm_aim = self.skeleton.compute_world_matrices(&poses);
                    let p_rot = self.skeleton.joints[j_idx]
                        .parent
                        .and_then(|p| wm_aim.get(p))
                        .map(|m| m.to_scale_rotation_translation().1.normalize())
                        .unwrap_or(Quat::IDENTITY);
                    // Right-handed Y-up +Z-forward: negative X-rotation pitches +Z upward.
                    let world_dq = Quat::from_euler(
                        EulerRot::YXZ,
                        self.aim_yaw_rad * w,
                        -self.aim_pitch_rad * w,
                        0.0,
                    );
                    let local_dq = (p_rot.conjugate() * world_dq * p_rot).normalize();
                    poses[j_idx].rotation = (local_dq * poses[j_idx].rotation).normalize();
                }
            }
        }

        // ====================================================================
        // Stage 8: Multi-Limb Foot Locking + Terrain Foot-IK + Pelvis Drop
        //          + Ankle Normal Alignment + Hand-IK + HitReaction + Ragdoll
        // ====================================================================
        let mut world_mats = self.skeleton.compute_world_matrices(&poses);
        let mut feet_locked = 0u8;
        let mut pelvis_drop_m = extra_pelvis_drop;

        let release_foot_locks = !input.grounded
            || next_state == SmartContextState::Airborne
            || vel_world.y > 0.35;
        if release_foot_locks {
            for fl in &mut self.foot_locks {
                fl.locked = false;
                fl.blend = 0.0;
            }
        }

        let allow_foot_ik = self.archetype != RigArchetype::FpsArms
            && !release_foot_locks
            && !matches!(
                next_state,
                SmartContextState::Ragdoll
                    | SmartContextState::GettingUp
                    | SmartContextState::Mantling
                    | SmartContextState::Vaulting
                    | SmartContextState::Airborne
            );

        if allow_foot_ik && !self.roles.legs.is_empty() {
            let (locked_count, drop) = self.apply_multi_limb_foot_ik(
                world,
                root_xform,
                inv_root_rot,
                world_pos,
                fwd_world,
                dt,
                &mut poses,
                &mut world_mats,
            );
            feet_locked = locked_count;
            pelvis_drop_m += drop;
        } else {
            self.smoothed_pelvis_drop *= (-dt * 8.0).exp();
            for fl in &mut self.foot_locks {
                fl.locked = false;
                fl.blend = 0.0;
            }
        }

        // Object Affordance, Mass/Feel Inertia Physics & Procedural 5-Finger Grasping
        let active_held: Option<ObjectAffordance> = input.held_object.clone().or_else(|| {
            self.config
                .held_item
                .as_deref()
                .and_then(builtin_held_item_affordance)
        });
        let trigger_pull = sanitize_f32(
            if input.firing {
                input.trigger_pull.max(1.0)
            } else {
                input.trigger_pull
            },
            0.0,
        )
        .clamp(0.0, 1.0);

        let mut held_pose_opt: Option<HeldItemWorldPose> = None;
        let mut held_item_category = "none".to_string();
        let mut held_mass_kg = 0.0f32;
        if let Some(ref obj) = active_held {
            held_item_category = obj.category.as_str().to_string();
            held_mass_kg = sanitize_f32(obj.feel.mass_kg, 0.0).max(0.0);
            let linear_accel_local = inv_root_rot
                * ((self.smoothed_vel_world - self.prev_vel_world) / step_dt)
                    .clamp(Vec3::splat(-25.0), Vec3::splat(25.0));
            let fire_impulse = if input.firing && !self.prev_firing {
                1.0
            } else if input.firing {
                0.35
            } else {
                0.0
            };
            let (inertia_off, inertia_rot, recoil_kick) = self.held_feel_state.step(
                &obj.feel,
                linear_accel_local,
                self.yaw_rate,
                0.0,
                fire_impulse,
                dt,
            );
            // Heavy objects physically pull torso counterbalance back
            let cb_pitch = sanitize_f32(obj.feel.torso_counterbalance_pitch, 0.0).clamp(-0.35, 0.35);
            if cb_pitch.abs() > 1e-4 {
                if let Some(chest_idx) = self.roles.chest.or_else(|| self.roles.spine.first().copied()) {
                    if chest_idx < poses.len() {
                        poses[chest_idx].rotation =
                            (poses[chest_idx].rotation * Quat::from_rotation_x(-cb_pitch)).normalize();
                    }
                }
            }
            let chest_world = self
                .roles
                .chest
                .and_then(|c| world_mats.get(c))
                .map(|m| root_xform.transform_point3(m.transform_point3(Vec3::ZERO)))
                .unwrap_or_else(|| world_pos + Vec3::Y * 1.32);
            let aim_weight = if input.aiming { 1.0 } else { 0.0 };
            let wall_tuck = if next_state == SmartContextState::WeaponWallTuck {
                1.0
            } else {
                0.0
            };
            let aim_root_rot = (root_rot
                * Quat::from_euler(EulerRot::YXZ, self.aim_yaw_rad, -self.aim_pitch_rad, 0.0))
            .normalize();
            let mut hp = solve_held_item_pose(
                obj,
                chest_world,
                aim_root_rot,
                aim_weight,
                wall_tuck,
                recoil_kick,
                inertia_off,
                inertia_rot,
            );
            // Mirror lateral offset ONCE in aim_root_rot space around chest_world when the
            // skeleton places the right shoulder at -X (e.g. Mixamo-convention skeletons).
            if let Some(ra) = &self.roles.right_arm {
                let rest_wm = self.skeleton.compute_world_matrices(&self.skeleton.rest_poses());
                if rest_wm.get(ra.root).is_some_and(|m| m.w_axis.x < -0.01) {
                    let mirror_pt = |pt: Vec3| {
                        let mut loc = aim_root_rot.conjugate() * (pt - chest_world);
                        loc.x = -loc.x;
                        chest_world + aim_root_rot * loc
                    };
                    hp.world_pos = mirror_pt(hp.world_pos);
                    hp.primary_hand_target = mirror_pt(hp.primary_hand_target);
                    if let Some(sec) = hp.secondary_hand_target {
                        hp.secondary_hand_target = Some(mirror_pt(sec));
                    }
                }
            }
            held_pose_opt = Some(hp);
        }
        self.prev_firing = input.firing;

        // Contextual Hand-IK (Mantle/Vault ledge grab, CoverBrace wall brace, Held Object / Weapon IK)
        let hand_ik_active = self.apply_contextual_hand_ik(
            next_state,
            input,
            held_pose_opt.as_ref(),
            root_xform,
            world_pos,
            fwd_world,
            right_world,
            &mut poses,
            &mut world_mats,
        );

        // Limb-Torso & Leg-Leg Anti-Penetration Pass (right after Foot-IK & Hand-IK)
        self.apply_anti_penetration(&mut poses, &mut world_mats);

        // Solve 5-finger procedural surface-contact hand grasps and apply to finger joints
        let (left_hand_grasp, right_hand_grasp) = self.solve_contextual_hand_grasps(
            next_state,
            active_held.as_ref(),
            held_pose_opt.as_ref(),
            trigger_pull,
            root_xform,
            world_pos,
            right_world,
            &mut poses,
            &world_mats,
        );
        let left_hand_grasp_style = left_hand_grasp
            .as_ref()
            .map(|g| g.style.as_str().to_string())
            .unwrap_or_else(|| "none".to_string());
        let right_hand_grasp_style = right_hand_grasp
            .as_ref()
            .map(|g| g.style.as_str().to_string())
            .unwrap_or_else(|| "none".to_string());
        let held_item_world_pos = held_pose_opt.map(|hp| sanitize_vec3(hp.world_pos));
        let held_item_world_rot = held_pose_opt.map(|hp| {
            if hp.world_rot.is_finite() && hp.world_rot.length_squared() > 1e-8 {
                hp.world_rot.normalize()
            } else {
                Quat::IDENTITY
            }
        });

        // Physical hit reaction spring-damper overlay
        let mut hit_reaction_rad = 0.0f32;
        if self.config.physics_reactions {
            self.hit_reaction.step_and_apply(dt, &mut poses);
            hit_reaction_rad = self.hit_reaction.max_displacement_rad();
        }

        // Ragdoll active blend & recovery
        let mut ragdoll_weight = 0.0f32;
        if self.config.physics_reactions && self.ragdoll.mode != RagdollMode::Kinematic {
            self.ragdoll.floor_y = ground_center.map_or(0.0, |g| g.y);
            self.ragdoll.step(dt, 6, &[], &[]);
            self.ragdoll.write_to_poses(&self.skeleton, &mut poses, root_xform);
            ragdoll_weight = match self.ragdoll.mode {
                RagdollMode::Kinematic => 0.0,
                RagdollMode::BlendingToRagdoll { alpha } => alpha.clamp(0.0, 1.0),
                RagdollMode::Active => 1.0,
                RagdollMode::Recovering { elapsed, duration } => {
                    (1.0 - elapsed / duration.max(1e-4)).clamp(0.0, 1.0)
                }
            };
        }

        // Quadruped Verlet tail physics driving real tail joint rotations
        let gravity = Vec3::new(0.0, -9.81, 0.0);
        let aero_drag = (-vel_world * 0.65).clamp(Vec3::splat(-18.0), Vec3::splat(18.0));
        if self.archetype == RigArchetype::Quadruped && !self.roles.tail.is_empty() {
            world_mats = self.skeleton.compute_world_matrices(&poses);
            let tail_root_local = world_mats
                .get(self.roles.tail[0])
                .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
                .unwrap_or(Vec3::new(0.0, 0.65, -0.45));
            let tail_root_w = sanitize_vec3(root_xform.transform_point3(tail_root_local));
            if self
                .tail_chain
                .positions
                .first()
                .is_none_or(|p| !p.is_finite() || p.distance(tail_root_w) > 3.0)
            {
                let segs = self.roles.tail.len().max(3);
                let rest_dir = (root_rot * Vec3::new(0.0, -0.25, -0.96)).normalize_or_zero();
                self.tail_chain = VerletChain::new(tail_root_w, segs, 0.14, rest_dir);
            }
            self.tail_chain.step(
                tail_root_w,
                dt,
                gravity * 0.45 + aero_drag,
                &self.wind_field,
                self.time_s,
                &[],
                4,
            );
            for p in &mut self.tail_chain.positions {
                if !p.is_finite() {
                    *p = tail_root_w;
                }
            }
            for p in &mut self.tail_chain.prev_positions {
                if !p.is_finite() {
                    *p = tail_root_w;
                }
            }

            let inv_root = root_xform.inverse();
            for (ti, &tb) in self.roles.tail.iter().enumerate() {
                if tb < poses.len() && ti + 1 < self.tail_chain.positions.len() {
                    let seg_a = inv_root.transform_point3(self.tail_chain.positions[ti]);
                    let seg_b = inv_root.transform_point3(self.tail_chain.positions[ti + 1]);
                    let desired_dir = (seg_b - seg_a).normalize_or_zero();
                    let cur_dir = if let Some(&next_tb) = self.roles.tail.get(ti + 1) {
                        if next_tb < world_mats.len() {
                            let p0 = world_mats[tb].transform_point3(Vec3::ZERO);
                            let p1 = world_mats[next_tb].transform_point3(Vec3::ZERO);
                            (p1 - p0).normalize_or_zero()
                        } else {
                            world_mats[tb].transform_vector3(Vec3::NEG_Z).normalize_or_zero()
                        }
                    } else {
                        world_mats[tb].transform_vector3(Vec3::NEG_Z).normalize_or_zero()
                    };
                    if desired_dir.length_squared() > 0.5 && cur_dir.length_squared() > 0.5 {
                        let dq = Quat::from_rotation_arc(cur_dir, desired_dir);
                        let gp_rot = self.skeleton.joints[tb]
                            .parent
                            .and_then(|gp| world_mats.get(gp))
                            .map(|m| m.to_scale_rotation_translation().1.normalize())
                            .unwrap_or(Quat::IDENTITY);
                        let dq_local = (gp_rot.conjugate() * dq * gp_rot).normalize();
                        let target_q = (dq_local * poses[tb].rotation.normalize()).normalize();
                        if target_q.is_finite() {
                            poses[tb].rotation = poses[tb].rotation.normalize().slerp(target_q, 0.55).normalize();
                            world_mats = self.skeleton.compute_world_matrices(&poses);
                        }
                    }
                }
            }
        }

        // Post-IK critically-damped inertialization (smooth C1 transitions without hard-clamps)
        if next_state == SmartContextState::Ragdoll {
            self.final_inertializer.reset();
        } else if !self.prev_poses.is_empty() {
            // Detect both explicit state/clip/aim transitions AND sudden post-IK discontinuities
            // (e.g. loop seams, foot-lock releases, hit impulse onset, or IK pole flips).
            let mut max_raw_deg = 0.0f32;
            let mut max_raw_pos_m = 0.0f32;
            let n = poses.len().min(self.prev_poses.len());
            #[allow(clippy::needless_range_loop)]
            for ji in 0..n {
                let pq = if self.prev_poses[ji].rotation.is_finite()
                    && self.prev_poses[ji].rotation.length_squared() > 1e-8
                {
                    self.prev_poses[ji].rotation.normalize()
                } else {
                    Quat::IDENTITY
                };
                let cq = if poses[ji].rotation.is_finite()
                    && poses[ji].rotation.length_squared() > 1e-8
                {
                    poses[ji].rotation.normalize()
                } else {
                    Quat::IDENTITY
                };
                let d_deg = (2.0 * pq.dot(cq).abs().clamp(0.0, 1.0).acos()).to_degrees();
                max_raw_deg = max_raw_deg.max(d_deg);
                let dp = (poses[ji].translation - self.prev_poses[ji].translation).length();
                if dp.is_finite() {
                    max_raw_pos_m = max_raw_pos_m.max(dp);
                }
            }
            let explicit_transition = clip_changed || state_changed || input.aiming != self.prev_aiming;
            let discontinuity = !self.final_inertializer.is_active()
                && (max_raw_deg > 18.0 || max_raw_pos_m > 0.045);
            if explicit_transition || discontinuity {
                let prev_prev = if self.prev_prev_poses.is_empty() {
                    &self.prev_poses
                } else {
                    &self.prev_prev_poses
                };
                let dur = if state_changed
                    || input.aiming != self.prev_aiming
                    || max_raw_deg > 40.0
                    || max_raw_pos_m > 0.12
                {
                    0.30
                } else {
                    0.24
                };
                self.final_inertializer.trigger_transition(
                    &self.prev_poses,
                    prev_prev,
                    &poses,
                    self.last_dt.max(1.0 / 60.0),
                    dur,
                );
            }
        }
        if self.final_inertializer.is_active() {
            poses = self.final_inertializer.apply(&poses, dt);
        }
        self.prev_aiming = input.aiming;

        // Final pose sanitization + shortest-arc quaternion hemisphere check
        for (ji, p) in poses.iter_mut().enumerate() {
            p.translation = sanitize_vec3(p.translation);
            let mut q = if p.rotation.is_finite() && p.rotation.length_squared() > 1e-8 {
                p.rotation.normalize()
            } else {
                Quat::IDENTITY
            };
            if let Some(prev) = self.prev_poses.get(ji) {
                let pq = if prev.rotation.is_finite() && prev.rotation.length_squared() > 1e-8 {
                    prev.rotation.normalize()
                } else {
                    Quat::IDENTITY
                };
                if pq.dot(q) < 0.0 {
                    q = -q;
                }
            }
            p.rotation = q;
            p.scale = Vec3::new(
                sanitize_f32(p.scale.x, 1.0).clamp(0.05, 10.0),
                sanitize_f32(p.scale.y, 1.0).clamp(0.05, 10.0),
                sanitize_f32(p.scale.z, 1.0).clamp(0.05, 10.0),
            );
        }
        for w in &mut morph_weights {
            *w = sanitize_f32(*w, 0.0).clamp(0.0, 1.0);
        }

        if let Some(rig) = self.jiggle.as_mut() {
            let actor = crate::jiggle_runtime::JiggleActor {
                position: world_pos,
                rotation: root_rot,
            };
            rig.apply_joint_poses(&mut poses, actor, dt);
        }
        let final_world_mats = self.skeleton.compute_world_matrices(&poses);
        let bone_matrices = self.skeleton.compute_skin_matrices_gpu(&poses);

        // Secondary Verlet hair & cloth simulation (Humanoid) / tail sway telemetry (Quadruped)
        let mut secondary_hair_points = Vec::new();
        let mut secondary_cloth_points = Vec::new();
        let mut secondary_sway_m = 0.0f32;

        match self.archetype {
            RigArchetype::Humanoid => {
                let head_local_m = self
                    .roles
                    .head
                    .and_then(|h| final_world_mats.get(h))
                    .copied()
                    .unwrap_or_else(|| Mat4::from_translation(Vec3::new(0.0, 1.62, 0.0)));
                let (_, head_rot_raw, head_pos_raw) = (root_xform * head_local_m).to_scale_rotation_translation();
                let head_pos_w = sanitize_vec3(head_pos_raw);
                let head_rot_w = if head_rot_raw.is_finite() && head_rot_raw.length_squared() > 1e-8 {
                    head_rot_raw.normalize()
                } else {
                    root_rot
                };
                let hair_root = sanitize_vec3(head_pos_w + head_rot_w * Vec3::new(0.0, 0.04, -0.09));

                let chest_local_m = self
                    .roles
                    .chest
                    .or_else(|| self.roles.spine.last().copied())
                    .and_then(|c| final_world_mats.get(c))
                    .copied()
                    .unwrap_or_else(|| Mat4::from_translation(Vec3::new(0.0, 1.35, 0.0)));
                let (_, chest_rot_raw, chest_pos_raw) = (root_xform * chest_local_m).to_scale_rotation_translation();
                let chest_pos_w = sanitize_vec3(chest_pos_raw);
                let chest_rot_w = if chest_rot_raw.is_finite() && chest_rot_raw.length_squared() > 1e-8 {
                    chest_rot_raw.normalize()
                } else {
                    root_rot
                };

                if self
                    .hair_chain
                    .positions
                    .first()
                    .is_none_or(|p| !p.is_finite() || p.distance(hair_root) > 3.0)
                {
                    let dir = (head_rot_w * Vec3::new(0.0, -0.85, -0.52)).normalize_or_zero();
                    self.hair_chain = VerletChain::new(hair_root, 5, 0.08, dir);
                }
                let hair_colliders = [(head_pos_w, 0.11_f32), (chest_pos_w, 0.16_f32)];
                self.hair_chain.step(
                    hair_root,
                    dt,
                    gravity + aero_drag,
                    &self.wind_field,
                    self.time_s,
                    &hair_colliders,
                    4,
                );
                for p in &mut self.hair_chain.positions {
                    if !p.is_finite() {
                        *p = hair_root;
                    }
                }
                for p in &mut self.hair_chain.prev_positions {
                    if !p.is_finite() {
                        *p = hair_root;
                    }
                }

                // Pin top row of 4x4 cape cloth across upper chest/shoulders
                let cols = self.cape_cloth.cols;
                let spacing = self.cape_cloth.spacing;
                let cape_center_pin = sanitize_vec3(chest_pos_w + chest_rot_w * Vec3::new(0.0, 0.12, -0.14));
                if self
                    .cape_cloth
                    .positions
                    .first()
                    .is_none_or(|p| !p.is_finite() || p.distance(cape_center_pin) > 3.0)
                {
                    let origin = sanitize_vec3(
                        chest_pos_w
                            + chest_rot_w * Vec3::new(-((cols as f32 - 1.0) * 0.5) * spacing, 0.12, -0.14),
                    );
                    self.cape_cloth = ClothGrid::new(origin, 4, 4, 0.14);
                }
                for c in 0..cols {
                    let u = (c as f32) - (cols as f32 - 1.0) * 0.5;
                    let pin_pos = sanitize_vec3(chest_pos_w + chest_rot_w * Vec3::new(u * spacing, 0.12, -0.14));
                    self.cape_cloth.positions[c] = pin_pos;
                    self.cape_cloth.prev_positions[c] = pin_pos;
                }
                self.cape_cloth.step(dt, gravity + aero_drag, &self.wind_field, self.time_s, 4);
                for p in &mut self.cape_cloth.positions {
                    if !p.is_finite() {
                        *p = cape_center_pin;
                    }
                }
                for p in &mut self.cape_cloth.prev_positions {
                    if !p.is_finite() {
                        *p = cape_center_pin;
                    }
                }

                // Measure horizontal sway amplitude of hair tip and cape hem relative to vertical rest
                let hair_sway = self
                    .hair_chain
                    .positions
                    .last()
                    .map(|tip| {
                        let d = *tip - hair_root;
                        Vec3::new(d.x, 0.0, d.z).length()
                    })
                    .unwrap_or(0.0);
                let last_row_start = (self.cape_cloth.rows.saturating_sub(1)) * cols;
                let mut cloth_sway = 0.0f32;
                for c in 0..cols {
                    if let (Some(&top), Some(&bot)) = (
                        self.cape_cloth.positions.get(c),
                        self.cape_cloth.positions.get(last_row_start + c),
                    ) {
                        let d = bot - top;
                        cloth_sway = cloth_sway.max(Vec3::new(d.x, 0.0, d.z).length());
                    }
                }
                secondary_sway_m = sanitize_f32(hair_sway.max(cloth_sway), 0.0).max(0.0);
                secondary_hair_points = self.hair_chain.positions.clone();
                secondary_cloth_points = self.cape_cloth.positions.clone();
            }
            RigArchetype::Quadruped => {
                if let (Some(&root_p), Some(&tip_p)) = (
                    self.tail_chain.positions.first(),
                    self.tail_chain.positions.last(),
                ) {
                    let total_len: f32 = self.tail_chain.rest_lengths.iter().sum();
                    let rest_tip = root_p + (root_rot * Vec3::new(0.0, -0.25, -0.96)).normalize_or_zero() * total_len;
                    secondary_sway_m = sanitize_f32(tip_p.distance(rest_tip), 0.0).max(0.0);
                    secondary_hair_points = self.tail_chain.positions.clone();
                }
            }
            RigArchetype::Mech | RigArchetype::FpsArms => {}
        }

        self.last_world_mats = final_world_mats.clone();
        self.prev_prev_poses = std::mem::replace(&mut self.prev_poses, poses.clone());
        if dt > 1e-5 {
            self.last_dt = dt;
        }

        let active_clip = self
            .catalog
            .get(self.active_clip_idx)
            .map(|e| e.clip.name.clone())
            .unwrap_or_default();

        let telemetry = SmartAnimTelemetry {
            archetype: self.archetype,
            context_state: next_state,
            active_clip,
            clip_time_s: self.clip_time_s,
            playback_rate,
            speed_mps,
            match_cost,
            stride_scale,
            orientation_warp_deg,
            pelvis_drop_m,
            lean_pitch_deg: self.lean_pitch_rad.to_degrees(),
            lean_bank_deg: self.lean_bank_rad.to_degrees(),
            feet_locked,
            hand_ik_active,
            heart_rate_bpm: self.physiology.heart_rate_bpm,
            adrenaline: self.physiology.adrenaline,
            fatigue: self.physiology.fatigue,
            breath_depth: self.physiology.breath_depth,
            shiver_intensity: self.physiology.shiver_intensity,
            blink_weight: self.attention.blink_weight,
            head_yaw_deg: self.attention.head_yaw_rad.to_degrees(),
            head_pitch_deg: self.attention.head_pitch_rad.to_degrees(),
            hit_reaction_rad,
            ragdoll_weight,
            wall_distance_m,
            ledge_height_m,
            held_item_category,
            held_mass_kg,
            left_hand_grasp_style,
            right_hand_grasp_style,
            held_item_world_pos: held_item_world_pos.map(|p| p.to_array()),
            upper_body_layer_weight: self.upper_layer_weight,
            secondary_sway_m,
            decision_reason,
        };

        SmartAnimOutput {
            poses,
            world_matrices: final_world_mats,
            gpu_pose: GpuPoseOutput {
                bone_matrices,
                morph_weights,
                root_motion,
            },
            fired_notifies,
            left_hand_grasp,
            right_hand_grasp,
            held_item_world_pos,
            held_item_world_rot,
            secondary_hair_points,
            secondary_cloth_points,
            telemetry,
        }
    }

    fn pick_explicit_clip_for_state(
        &self,
        state: SmartContextState,
        input: &SmartAnimInput,
        peek_dir: f32,
        yaw_error: f32,
        vel_local: Vec3,
    ) -> Option<usize> {
        let find_name = |name: &str| {
            self.catalog
                .iter()
                .position(|e| e.clip.name.eq_ignore_ascii_case(name))
        };
        match state {
            SmartContextState::Idle => {
                if !input.aiming {
                    find_name("Idle")
                        .or_else(|| find_name("IdleSway"))
                        .or_else(|| find_name("IdleBreath"))
                } else {
                    None
                }
            }
            SmartContextState::Locomotion => {
                if vel_local.x.abs() > vel_local.z.abs() * 1.15 && vel_local.x.abs() > 0.35 {
                    if vel_local.x < 0.0 {
                        return find_name("Strafe_Left");
                    } else {
                        return find_name("Strafe_Right");
                    }
                }
                None
            }
            SmartContextState::CombatAction => {
                if let Some(ref action) = input.combat_action {
                    if let Some(idx) = find_name(action) {
                        return Some(idx);
                    }
                }
                if input.firing {
                    return find_name("FireRecoil")
                        .or_else(|| find_name("FireKick"))
                        .or_else(|| find_name("SalvoFire"))
                        .or_else(|| find_name("Pounce"))
                        .or_else(|| find_name("Rifle_Aim_Idle"));
                }
                if input.reloading {
                    return find_name("Reload").or_else(|| find_name("TacticalReload"));
                }
                if input.aiming {
                    return find_name("Rifle_Aim_Idle")
                        .or_else(|| find_name("AimReady"))
                        .or_else(|| find_name("AdsIn"));
                }
                None
            }
            SmartContextState::CoverPeek => {
                if peek_dir < 0.0 {
                    find_name("CoverPeekLeft")
                } else {
                    find_name("CoverPeekRight")
                }
            }
            SmartContextState::TurnInPlace => {
                if yaw_error >= 0.0 {
                    find_name("Turn_Left_90").or_else(|| find_name("TurnLeft"))
                } else {
                    find_name("Turn_Right_90").or_else(|| find_name("TurnRight"))
                }
            }
            SmartContextState::WeaponWallTuck => find_name("WallTuck"),
            SmartContextState::Mantling => find_name("MantleClimb").or_else(|| find_name("JumpLeap")),
            SmartContextState::Vaulting => find_name("VaultOver").or_else(|| find_name("JumpLeap")),
            SmartContextState::Landing => find_name("Land_Recover")
                .or_else(|| find_name("LandRecover"))
                .or_else(|| find_name("LandImpact")),
            SmartContextState::Airborne => find_name("Jump_Air")
                .or_else(|| find_name("JumpAir"))
                .or_else(|| find_name("JumpLeap")),
            SmartContextState::CoverBrace => find_name("CoverBrace"),
            SmartContextState::PivotBrake => find_name("StopPlant"),
            SmartContextState::Staggering => find_name("Hit_Reaction")
                .or_else(|| find_name("StumbleBack"))
                .or_else(|| find_name("StaggerBack"))
                .or_else(|| find_name("StaggerHeavy")),
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn step_living_autonomy(
        &mut self,
        input: &SmartAnimInput,
        world_pos: Vec3,
        facing_yaw: f32,
        speed_mps: f32,
        ambient_temp: f32,
        suppression: f32,
        health: f32,
        dt: f32,
        poses: &mut [JointPose],
        morph_weights: &mut [f32; 52],
    ) {
        self.physiology.health = health;
        self.physiology.suppression = suppression;

        // Acoustic stimuli: loudest sound spikes adrenaline & grabs attention
        let mut loudest: Option<SoundStimulus> = None;
        for s in &input.sound_stimuli {
            let loud = sanitize_f32(s.loudness, 0.0).max(0.0);
            if loud > 0.15 && loudest.is_none_or(|b| loud > b.loudness) {
                loudest = Some(SoundStimulus {
                    position: sanitize_vec3(s.position),
                    loudness: loud,
                    kind: s.kind,
                });
            }
        }
        if let Some(stim) = loudest {
            let spike = match stim.kind {
                SoundStimulusKind::Explosion => 0.65,
                SoundStimulusKind::Gunshot => 0.50,
                SoundStimulusKind::Thunder => 0.25,
                SoundStimulusKind::VoiceCallout => 0.18,
                SoundStimulusKind::Footstep => 0.12,
            } * stim.loudness.clamp(0.2, 1.5);
            self.physiology.adrenaline = (self.physiology.adrenaline + spike).min(1.0);
            self.attention.last_acoustic_pos = Some(stim.position);
            self.attention.alertness = (self.attention.alertness + spike).min(1.0);
            self.acoustic_memory_s = 3.5;
        } else {
            self.acoustic_memory_s = (self.acoustic_memory_s - dt).max(0.0);
            if self.acoustic_memory_s <= 0.0 {
                self.attention.last_acoustic_pos = None;
            }
        }

        // Adrenaline, fatigue, heart rate, breathing, core temperature & shivering
        let exertion = (speed_mps / 7.5).clamp(0.0, 1.0);
        let adrenaline_target = (suppression * 0.8 + if input.threat_pos_world.is_some() { 0.45 } else { 0.05 }).clamp(0.05, 1.0);
        self.physiology.adrenaline += (adrenaline_target - self.physiology.adrenaline) * (dt * 0.35).min(1.0);

        let fatigue_rate = if exertion > 0.55 { 0.04 * exertion } else { -0.025 };
        self.physiology.fatigue = (self.physiology.fatigue + fatigue_rate * dt).clamp(0.0, 1.0);

        let hr_target = (70.0
            + exertion * 65.0
            + self.physiology.adrenaline * 55.0
            + self.physiology.fatigue * 22.0)
            .clamp(65.0, 185.0);
        self.physiology.heart_rate_bpm +=
            (hr_target - self.physiology.heart_rate_bpm) * (dt * 1.6).min(1.0);

        let breath_hz = 0.22 + ((self.physiology.heart_rate_bpm - 65.0) / 120.0) * 0.52;
        self.physiology.breath_phase_rad =
            (self.physiology.breath_phase_rad + dt * breath_hz * TAU) % TAU;
        self.physiology.breath_depth =
            (0.24 + exertion * 0.42 + self.physiology.adrenaline * 0.30).clamp(0.2, 1.0);

        // Cold shivering when ambient_temp < 4.0 C
        let target_core = if ambient_temp < 4.0 {
            (37.0 - (4.0 - ambient_temp) * 0.08).clamp(34.5, 37.0)
        } else {
            37.0
        };
        self.physiology.core_temp_c += (target_core - self.physiology.core_temp_c) * (dt * 0.4).min(1.0);
        let shiver_target = if ambient_temp < 4.0 {
            ((4.0 - ambient_temp) / 14.0).clamp(0.15, 1.0)
        } else {
            0.0
        };
        self.physiology.shiver_intensity +=
            (shiver_target - self.physiology.shiver_intensity) * (dt * 2.5).min(1.0);

        // Spontaneous blink cycle
        self.attention.blink_timer_s -= dt;
        if self.attention.blink_timer_s <= 0.0 {
            self.blink_elapsed_s = 0.16;
            // Deterministic pseudo-random interval 2.4..4.2s
            let hash = ((self.time_s * 17.3).sin() * 0.5 + 0.5).clamp(0.0, 1.0);
            self.attention.blink_timer_s = 2.4 + hash * 1.8;
        }
        if self.blink_elapsed_s > 0.0 {
            self.blink_elapsed_s = (self.blink_elapsed_s - dt).max(0.0);
            let u = 1.0 - (self.blink_elapsed_s / 0.16).clamp(0.0, 1.0);
            self.attention.blink_weight = (u * PI).sin().clamp(0.0, 1.0);
        } else {
            self.attention.blink_weight = 0.0;
        }

        // Micro-saccades
        self.saccade_timer_s -= dt;
        if self.saccade_timer_s <= 0.0 {
            self.saccade_timer_s = 0.55 + ((self.time_s * 11.7).cos() * 0.5 + 0.5) * 1.1;
            self.attention.saccade_offset = [
                (self.time_s * 7.3).sin() * 0.09,
                (self.time_s * 5.1).cos() * 0.05,
            ];
        }

        // Gaze target hierarchy: explicit config -> input look_target -> acoustic -> threat -> camera -> forward
        let eye_origin = world_pos + Vec3::Y * 1.62;
        let gaze_world = self
            .config
            .gaze_target
            .map(Vec3::from_array)
            .or_else(|| input.look_target_world.map(sanitize_vec3))
            .or(self.attention.last_acoustic_pos)
            .or_else(|| input.threat_pos_world.map(sanitize_vec3))
            .or_else(|| input.camera_pos_world.map(sanitize_vec3))
            .unwrap_or_else(|| eye_origin + (Quat::from_rotation_y(facing_yaw) * Vec3::Z) * 6.0);
        self.attention.look_target = gaze_world;

        let to_gaze_local = Quat::from_rotation_y(-facing_yaw) * (gaze_world - eye_origin);
        let horiz = (to_gaze_local.x * to_gaze_local.x + to_gaze_local.z * to_gaze_local.z)
            .sqrt()
            .max(1e-4);
        let desired_yaw = to_gaze_local.x.atan2(to_gaze_local.z).clamp(-1.15, 1.15);
        let desired_pitch = (-to_gaze_local.y.atan2(horiz)).clamp(-0.65, 0.65);

        // Eyes-lead-head-leads-chest hierarchy
        let eye_alpha = (dt * 18.0).min(1.0);
        let head_alpha = (dt * 7.5).min(1.0);
        self.eye_yaw_rad += (desired_yaw - self.eye_yaw_rad) * eye_alpha;
        self.eye_pitch_rad += (desired_pitch - self.eye_pitch_rad) * eye_alpha;
        self.attention.head_yaw_rad +=
            (desired_yaw.clamp(-0.95, 0.95) - self.attention.head_yaw_rad) * head_alpha;
        self.attention.head_pitch_rad +=
            (desired_pitch.clamp(-0.55, 0.55) - self.attention.head_pitch_rad) * head_alpha;

        // Apply chest breathing, shivering, neck/head look-at onto skeleton poses
        let breath_scale = 1.0 + self.physiology.breath_phase_rad.sin() * 0.025 * self.physiology.breath_depth;
        let shiver_jitter = if self.physiology.shiver_intensity > 0.01 {
            (self.time_s * 42.0).sin() * 0.045 * self.physiology.shiver_intensity
        } else {
            0.0
        };

        if let Some(chest) = self.roles.chest {
            if chest < poses.len() {
                poses[chest].scale = Vec3::new(
                    poses[chest].scale.x * breath_scale,
                    poses[chest].scale.y,
                    poses[chest].scale.z * breath_scale,
                );
                let chest_q = Quat::from_euler(
                    EulerRot::YXZ,
                    self.attention.head_yaw_rad * 0.18,
                    shiver_jitter,
                    0.0,
                );
                poses[chest].rotation = (poses[chest].rotation * chest_q).normalize();
            }
        }
        if let Some(neck) = self.roles.neck {
            if neck < poses.len() {
                let q = Quat::from_euler(
                    EulerRot::YXZ,
                    self.attention.head_yaw_rad * 0.35,
                    self.attention.head_pitch_rad * 0.35,
                    0.0,
                );
                poses[neck].rotation = (poses[neck].rotation * q).normalize();
            }
        }
        if let Some(head) = self.roles.head {
            if head < poses.len() {
                let q = Quat::from_euler(
                    EulerRot::YXZ,
                    self.attention.head_yaw_rad * 0.65,
                    self.attention.head_pitch_rad * 0.65,
                    shiver_jitter * 0.6,
                );
                poses[head].rotation = (poses[head].rotation * q).normalize();
            }
        }

        // Populate 52 ARKit FACS facial weights
        let set_ch = |weights: &mut [f32; 52], name: &str, v: f32| {
            if let Some(idx) = MorphTargetRig::channel_index(name) {
                weights[idx] = v.clamp(0.0, 1.0);
            }
        };
        set_ch(morph_weights, "eyeBlinkLeft", self.attention.blink_weight);
        set_ch(morph_weights, "eyeBlinkRight", self.attention.blink_weight);

        let ey = (self.eye_yaw_rad - self.attention.head_yaw_rad * 0.5)
            + self.attention.saccade_offset[0];
        let ep = (self.eye_pitch_rad - self.attention.head_pitch_rad * 0.5)
            + self.attention.saccade_offset[1];
        set_ch(morph_weights, "eyeLookOutLeft", (-ey * 1.4).max(0.0));
        set_ch(morph_weights, "eyeLookInRight", (-ey * 1.4).max(0.0));
        set_ch(morph_weights, "eyeLookInLeft", (ey * 1.4).max(0.0));
        set_ch(morph_weights, "eyeLookOutRight", (ey * 1.4).max(0.0));
        set_ch(morph_weights, "eyeLookUpLeft", (-ep * 1.6).max(0.0));
        set_ch(morph_weights, "eyeLookUpRight", (-ep * 1.6).max(0.0));
        set_ch(morph_weights, "eyeLookDownLeft", (ep * 1.6).max(0.0));
        set_ch(morph_weights, "eyeLookDownRight", (ep * 1.6).max(0.0));

        let wide = (self.physiology.adrenaline * 0.65).clamp(0.0, 0.85);
        set_ch(morph_weights, "eyeWideLeft", wide);
        set_ch(morph_weights, "eyeWideRight", wide);
        set_ch(morph_weights, "browInnerUp", self.physiology.adrenaline * 0.45);
        let focus = if input.aiming { 0.45 } else { self.physiology.suppression * 0.5 };
        set_ch(morph_weights, "browDownLeft", focus);
        set_ch(morph_weights, "browDownRight", focus);
        set_ch(morph_weights, "eyeSquintLeft", focus * 0.7);
        set_ch(morph_weights, "eyeSquintRight", focus * 0.7);

        let breath_jaw = (self.physiology.breath_phase_rad.sin().max(0.0)
            * self.physiology.breath_depth
            * 0.35
            + self.physiology.shiver_intensity * 0.12 * (self.time_s * 36.0).sin().abs())
            .clamp(0.0, 0.65);
        set_ch(morph_weights, "jawOpen", breath_jaw);
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_multi_limb_foot_ik(
        &mut self,
        world: &dyn AnimWorldQuery,
        root_xform: Mat4,
        inv_root_rot: Quat,
        world_pos: Vec3,
        fwd_world: Vec3,
        dt: f32,
        poses: &mut [JointPose],
        world_mats: &mut Vec<Mat4>,
    ) -> (u8, f32) {
        let leg_count = self.roles.legs.len();
        if self.foot_locks.len() != leg_count {
            self.foot_locks.resize(leg_count, FootLockState::default());
        }

        let rest_wm = self.skeleton.compute_world_matrices(&self.skeleton.rest_poses());
        let mut foot_rest_ys: Vec<f32> = Vec::with_capacity(leg_count);
        for leg in &self.roles.legs {
            let raw_y = rest_wm
                .get(leg.end)
                .map(|m| sanitize_f32(m.w_axis.y, 0.09))
                .unwrap_or(0.09);
            foot_rest_ys.push(raw_y.clamp(0.03, 0.25));
        }

        let mut hits: Vec<Option<SurfaceSample>> = Vec::with_capacity(leg_count);
        let mut foot_world_positions: Vec<Vec3> = Vec::with_capacity(leg_count);
        let mut min_delta = 0.0f32;

        for (li, leg) in self.roles.legs.iter().enumerate() {
            let foot_rest_y = foot_rest_ys[li];
            let local_foot = world_mats
                .get(leg.end)
                .map(|m| m.transform_point3(Vec3::ZERO))
                .unwrap_or(Vec3::ZERO);
            let fw = root_xform.transform_point3(local_foot);
            let hit = world.probe_ground([fw.x, fw.z], world_pos.y + 1.6, world_pos.y - 2.0);
            if let Some(s) = hit {
                let terrain_delta = s.y - world_pos.y;
                if terrain_delta < min_delta {
                    min_delta = terrain_delta;
                }
            }
            foot_world_positions.push(fw);
            hits.push(hit);

            // Foot contact locking (pin world XZ when foot is near ground, low horizontal speed, and within leg reach)
            let fl = &mut self.foot_locks[li];
            let foot_vel = if dt > 1e-4 {
                ((fw - fl.prev_foot_world) * Vec3::new(1.0, 0.0, 1.0)).length() / dt
            } else {
                0.0
            };
            fl.prev_foot_world = fw;

            if self.config.foot_locking {
                let ground_y = hit.map_or(world_pos.y, |s| s.y);
                let height_above = fw.y - (ground_y + foot_rest_y);
                let hip_local = world_mats
                    .get(leg.root)
                    .map(|m| m.transform_point3(Vec3::ZERO))
                    .unwrap_or(Vec3::ZERO);
                let hip_w = root_xform.transform_point3(hip_local);
                let pin_world = Vec3::new(fl.pinned_world.x, ground_y + foot_rest_y, fl.pinned_world.z);
                let pin_horiz_dist = Vec3::new(pin_world.x - hip_w.x, 0.0, pin_world.z - hip_w.z).length();
                let pin_overstretched = leg.mid != leg.end
                    && (!pin_horiz_dist.is_finite() || pin_horiz_dist > 0.72);
                let mut released_overstretch = false;
                if fl.locked && pin_overstretched {
                    fl.locked = false;
                    fl.blend = (fl.blend - dt * 12.0).max(0.0);
                    released_overstretch = true;
                }
                let fw_ground = Vec3::new(fw.x, ground_y + foot_rest_y, fw.z);
                let fw_horiz_dist = Vec3::new(fw_ground.x - hip_w.x, 0.0, fw_ground.z - hip_w.z).length();
                let within_reach = if fl.locked {
                    !pin_overstretched
                } else {
                    leg.mid == leg.end || (fw_horiz_dist.is_finite() && fw_horiz_dist <= 0.72)
                };

                let idle_lock = foot_vel < 0.35 && height_above < 0.12 && within_reach;
                let heel_lock = height_above < 0.048 && foot_vel < 3.4 && within_reach;
                let want_lock = !released_overstretch && (idle_lock || heel_lock);
                if want_lock {
                    if !fl.locked {
                        fl.pinned_world = Vec3::new(fw.x, ground_y + foot_rest_y, fw.z);
                        fl.locked = true;
                        fl.blend = 1.0;
                    } else {
                        fl.blend = (fl.blend + dt * 18.0).min(1.0);
                    }
                } else {
                    fl.locked = false;
                    if fl.blend > 0.0 {
                        if !pin_overstretched && height_above < 0.055 {
                            let max_step = 0.012 * (dt * 60.0).max(0.25);
                            let dx = fw.x - fl.pinned_world.x;
                            let dz = fw.z - fl.pinned_world.z;
                            let dist_xz = (dx * dx + dz * dz).sqrt();
                            if dist_xz.is_finite() && dist_xz > max_step && dist_xz > 1e-6 {
                                let frac = max_step / dist_xz;
                                fl.pinned_world.x += dx * frac;
                                fl.pinned_world.z += dz * frac;
                            } else if dist_xz.is_finite() {
                                fl.pinned_world.x = fw.x;
                                fl.pinned_world.z = fw.z;
                            }
                            fl.pinned_world.y = ground_y + foot_rest_y;
                            fl.blend = (fl.blend - dt * 8.0).max(0.0);
                        } else {
                            fl.blend = (fl.blend - dt * 12.0).max(0.0);
                        }
                    }
                }
            } else {
                fl.locked = false;
                fl.blend = 0.0;
            }
        }

        // Smooth pelvis drop so lower foot can reach down onto stairs/slopes without hyperextension
        let mut pelvis_drop_applied = 0.0f32;
        if self.config.pelvis_adjustment && self.roles.pelvis < poses.len() {
            let target_drop = min_delta.clamp(-self.config.max_pelvis_drop, 0.0);
            let alpha = (dt * 12.0).min(1.0);
            self.smoothed_pelvis_drop += (target_drop - self.smoothed_pelvis_drop) * alpha;
            if self.smoothed_pelvis_drop.abs() > 1e-4 {
                poses[self.roles.pelvis].translation.y += self.smoothed_pelvis_drop;
                pelvis_drop_applied = -self.smoothed_pelvis_drop;
                *world_mats = self.skeleton.compute_world_matrices(poses);
            }
        }

        let inv_root = root_xform.inverse();
        let mut locked_count = 0u8;

        for (li, leg) in self.roles.legs.iter().enumerate() {
            if self.foot_locks[li].locked {
                locked_count = locked_count.saturating_add(1);
            }
            if !self.config.foot_ik {
                continue;
            }
            let Some(hit) = hits[li] else {
                continue;
            };
            let foot_rest_y = foot_rest_ys[li];
            let fw = foot_world_positions[li];
            // Preserve swing-foot arc height above ground; only clamp floor penetration and apply terrain delta
            let terrain_delta_y = hit.y - world_pos.y;
            let unpinned_y = (fw.y + terrain_delta_y).max(hit.y + foot_rest_y);
            let mut target_w = Vec3::new(fw.x, unpinned_y, fw.z);
            if self.foot_locks[li].blend > 1e-3 {
                let pinned = Vec3::new(
                    self.foot_locks[li].pinned_world.x,
                    hit.y + foot_rest_y,
                    self.foot_locks[li].pinned_world.z,
                );
                target_w = target_w.lerp(pinned, self.foot_locks[li].blend);
            }
            let target_local = inv_root.transform_point3(target_w);

            if leg.root < poses.len() && leg.mid < poses.len() && leg.end < poses.len() {
                if leg.mid != leg.end && leg.root != leg.mid {
                    // 3-bone analytical Two-Bone IK (Humanoid & reverse-joint Mech)
                    let hip_p = world_mats[leg.root].transform_point3(Vec3::ZERO);
                    let knee_p = world_mats[leg.mid].transform_point3(Vec3::ZERO);
                    let foot_p = world_mats[leg.end].transform_point3(Vec3::ZERO);
                    let l1 = (knee_p - hip_p).length().max(1e-4);
                    let l2 = (foot_p - knee_p).length().max(1e-4);
                    let pole_dir = if leg.reverse_knee {
                        Vec3::new(0.0, 0.0, -0.85)
                    } else {
                        Vec3::new(0.0, 0.0, 0.85)
                    };
                    let pole = knee_p + pole_dir;
                    let res = solve_two_bone_ik(hip_p, l1, l2, target_local, pole);
                    align_bone_chain(&self.skeleton, poses, world_mats, leg.root, leg.mid, res.mid_pos);
                    align_bone_chain(&self.skeleton, poses, world_mats, leg.mid, leg.end, res.end_pos);
                } else if leg.root != leg.mid {
                    // 2-bone Quadruped leg: adjust upper/lower pitch to match target height
                    let foot_p = world_mats[leg.end].transform_point3(Vec3::ZERO);
                    let dy = (target_local.y - foot_p.y).clamp(-0.35, 0.35);
                    poses[leg.root].rotation =
                        (poses[leg.root].rotation * Quat::from_rotation_x(-dy * 1.4)).normalize();
                    poses[leg.mid].rotation =
                        (poses[leg.mid].rotation * Quat::from_rotation_x(dy * 2.1)).normalize();
                    *world_mats = self.skeleton.compute_world_matrices(poses);
                }

                // Ankle normal alignment
                let local_n = (inv_root_rot * hit.normal).normalize_or_zero();
                if local_n.length_squared() > 0.5 {
                    let align_q = Quat::from_rotation_arc(Vec3::Y, local_n);
                    let ankle_bone = leg.toe.unwrap_or(leg.end);
                    if ankle_bone < poses.len() {
                        let parent_rot = self.skeleton.joints[ankle_bone]
                            .parent
                            .and_then(|p| world_mats.get(p))
                            .map(|m| m.to_scale_rotation_translation().1.normalize())
                            .unwrap_or(Quat::IDENTITY);
                        let local_align = (parent_rot.conjugate() * align_q * parent_rot).normalize();
                        poses[ankle_bone].rotation =
                            (local_align * poses[ankle_bone].rotation.normalize()).normalize();
                    }
                }
            }
        }
        let _ = fwd_world;
        *world_mats = self.skeleton.compute_world_matrices(poses);
        (locked_count, pelvis_drop_applied)
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_contextual_hand_ik(
        &self,
        state: SmartContextState,
        input: &SmartAnimInput,
        held_pose: Option<&HeldItemWorldPose>,
        root_xform: Mat4,
        world_pos: Vec3,
        fwd_world: Vec3,
        right_world: Vec3,
        poses: &mut [JointPose],
        world_mats: &mut Vec<Mat4>,
    ) -> bool {
        let (Some(la), Some(ra)) = (&self.roles.left_arm, &self.roles.right_arm) else {
            return false;
        };
        if matches!(
            state,
            SmartContextState::Staggering | SmartContextState::Ragdoll | SmartContextState::GettingUp
        ) {
            return false;
        }
        let inv_root = root_xform.inverse();

        // 1. Mantle / Vault ledge hand grabs
        if matches!(state, SmartContextState::Mantling | SmartContextState::Vaulting) {
            let ledge_center = Vec3::new(self.wall_point.x, self.ledge_top_y, self.wall_point.z);
            let l_target = inv_root.transform_point3(ledge_center - right_world * 0.24);
            let r_target = inv_root.transform_point3(ledge_center + right_world * 0.24);
            solve_arm_ik(&self.skeleton, poses, world_mats, la, l_target, Vec3::new(-0.4, 1.0, -0.3));
            solve_arm_ik(&self.skeleton, poses, world_mats, ra, r_target, Vec3::new(0.4, 1.0, -0.3));
            return true;
        }

        // 2. CoverBrace wall hand placement
        if state == SmartContextState::CoverBrace {
            let brace_w = Vec3::new(self.wall_point.x, world_pos.y + 1.18, self.wall_point.z)
                + self.wall_normal * 0.04;
            let l_target = inv_root.transform_point3(brace_w - right_world * 0.22);
            solve_arm_ik(&self.skeleton, poses, world_mats, la, l_target, Vec3::new(-0.45, 1.0, -0.25));
            return true;
        }

        // 3. Explicit two-hand weapon grip IK
        if let (Some(wg), Some(og)) = (input.weapon_grip_world, input.offhand_grip_world) {
            let wg_l = inv_root.transform_point3(sanitize_vec3(wg));
            let og_l = inv_root.transform_point3(sanitize_vec3(og));
            let target = HandWeaponIkTarget {
                right_shoulder: ra.root,
                right_elbow: ra.mid,
                right_hand: ra.end,
                left_shoulder: la.root,
                left_elbow: la.mid,
                left_hand: la.end,
                weapon_grip_world: wg_l,
                offhand_foregrip_world: og_l,
                right_pole: Vec3::new(0.45, 1.0, -0.25),
                left_pole: Vec3::new(-0.45, 1.0, -0.25),
                weight: 0.9,
            };
            let _ = solve_hand_weapon_ik(&self.skeleton, poses, world_mats, &target);
            let _ = fwd_world;
            return true;
        }

        // 4. Automatic object-affordance Hand-IK (dominant + optional support hand)
        if let Some(hp) = held_pose {
            let rest_wm = self.skeleton.compute_world_matrices(&self.skeleton.rest_poses());
            let right_side_sign = rest_wm
                .get(ra.root)
                .map(|m| if m.w_axis.x < -0.01 { -1.0_f32 } else { 1.0_f32 })
                .unwrap_or(1.0);
            let clamp_to_arm_reach = |target: Vec3, arm: &LimbChain, reach_frac: f32| -> Vec3 {
                if arm.root < world_mats.len()
                    && arm.mid < world_mats.len()
                    && arm.end < world_mats.len()
                {
                    let sh = sanitize_vec3(world_mats[arm.root].transform_point3(Vec3::ZERO));
                    let el = sanitize_vec3(world_mats[arm.mid].transform_point3(Vec3::ZERO));
                    let ha = sanitize_vec3(world_mats[arm.end].transform_point3(Vec3::ZERO));
                    let upper = (el - sh).length().max(1e-4);
                    let forearm = (ha - el).length().max(1e-4);
                    let max_r = (upper + forearm) * reach_frac;
                    let delta = target - sh;
                    let dist = delta.length();
                    if dist.is_finite() && dist > max_r && dist > 1e-6 {
                        return sh + delta * (max_r / dist);
                    }
                }
                target
            };
            let prim_l = clamp_to_arm_reach(
                inv_root.transform_point3(sanitize_vec3(hp.primary_hand_target)),
                ra,
                0.92,
            );
            let right_pole = Vec3::new(0.55 * right_side_sign, 0.85, 0.12);
            let left_pole = Vec3::new(-0.55 * right_side_sign, 0.85, 0.18);
            if let Some(sec_w) = hp.secondary_hand_target {
                let sec_l = clamp_to_arm_reach(
                    inv_root.transform_point3(sanitize_vec3(sec_w)),
                    la,
                    0.90,
                );
                let target = HandWeaponIkTarget {
                    right_shoulder: ra.root,
                    right_elbow: ra.mid,
                    right_hand: ra.end,
                    left_shoulder: la.root,
                    left_elbow: la.mid,
                    left_hand: la.end,
                    weapon_grip_world: prim_l,
                    offhand_foregrip_world: sec_l,
                    right_pole,
                    left_pole,
                    weight: 1.0,
                };
                let _ = solve_hand_weapon_ik(&self.skeleton, poses, world_mats, &target);
            } else {
                solve_arm_ik(&self.skeleton, poses, world_mats, ra, prim_l, right_pole);
            }
            *world_mats = self.skeleton.compute_world_matrices(poses);
            return true;
        }

        false
    }

    #[allow(clippy::too_many_arguments)]
    fn solve_contextual_hand_grasps(
        &self,
        state: SmartContextState,
        active_held: Option<&ObjectAffordance>,
        held_pose: Option<&HeldItemWorldPose>,
        trigger_pull: f32,
        root_xform: Mat4,
        world_pos: Vec3,
        right_world: Vec3,
        poses: &mut [JointPose],
        world_mats: &[Mat4],
    ) -> (Option<SolvedHandPose>, Option<SolvedHandPose>) {
        if self.archetype == RigArchetype::Quadruped || self.archetype == RigArchetype::Mech {
            return (None, None);
        }
        let hand_world = |arm_opt: &Option<LimbChain>, fallback_off: Vec3| -> (Vec3, Quat) {
            if let Some(arm) = arm_opt {
                if let Some(m) = world_mats.get(arm.end) {
                    let wm = root_xform * *m;
                    let (_, r, t) = wm.to_scale_rotation_translation();
                    return (sanitize_vec3(t), if r.is_finite() { r.normalize() } else { Quat::IDENTITY });
                }
            }
            (world_pos + fallback_off, Quat::IDENTITY)
        };

        let (l_pos, l_rot) = hand_world(&self.roles.left_arm, Vec3::new(-0.22, 1.0, 0.25));
        let (r_pos, r_rot) = hand_world(&self.roles.right_arm, Vec3::new(0.22, 1.0, 0.25));

        let (left_grasp, right_grasp) = if matches!(state, SmartContextState::Mantling | SmartContextState::Vaulting) {
            let ledge_c = Vec3::new(self.wall_point.x, self.ledge_top_y, self.wall_point.z);
            let ledge_surf = GraspSurface::BoxSurface {
                center: ledge_c - Vec3::Y * 0.05,
                half_extents: Vec3::new(0.6, 0.05, 0.15),
                rotation: Quat::IDENTITY,
            };
            (
                solve_hand_grasp(HandSide::Left, ledge_c - right_world * 0.24, l_rot, GraspStyle::LedgeHook, &ledge_surf, 1.0, 0.0),
                solve_hand_grasp(HandSide::Right, ledge_c + right_world * 0.24, r_rot, GraspStyle::LedgeHook, &ledge_surf, 1.0, 0.0),
            )
        } else if state == SmartContextState::CoverBrace {
            let wall_surf = GraspSurface::Plane {
                point: Vec3::new(self.wall_point.x, world_pos.y + 1.18, self.wall_point.z),
                normal: self.wall_normal,
            };
            let lg = solve_hand_grasp(HandSide::Left, l_pos, l_rot, GraspStyle::FlatSurfaceBrace, &wall_surf, 1.0, 0.0);
            let rg = if let (Some(obj), Some(hp)) = (active_held, held_pose) {
                solve_hand_grasp(HandSide::Right, hp.primary_hand_target, hp.primary_hand_rot, obj.grip.primary_style, &hp.primary_surface, 1.0, trigger_pull)
            } else {
                solve_hand_grasp(HandSide::Right, r_pos, r_rot, GraspStyle::RelaxedIdle, &GraspSurface::None, 0.25, 0.0)
            };
            (lg, rg)
        } else if let (Some(obj), Some(hp)) = (active_held, held_pose) {
            // Anchor palm on actual IK-solved wrist position so 5-finger hands stay attached to wrists
            let rg_palm = r_pos.lerp(hp.primary_hand_target, 0.35);
            let rg = solve_hand_grasp(
                HandSide::Right,
                rg_palm,
                hp.primary_hand_rot,
                obj.grip.primary_style,
                &hp.primary_surface,
                1.0,
                trigger_pull,
            );
            let lg = if let Some(sec_pos) = hp.secondary_hand_target {
                let lg_palm = l_pos.lerp(sec_pos, 0.35);
                solve_hand_grasp(
                    HandSide::Left,
                    lg_palm,
                    hp.secondary_hand_rot,
                    obj.grip.secondary_style,
                    &hp.secondary_surface,
                    1.0,
                    0.0,
                )
            } else {
                solve_hand_grasp(HandSide::Left, l_pos, l_rot, GraspStyle::RelaxedIdle, &GraspSurface::None, 0.25, 0.0)
            };
            (lg, rg)
        } else {
            (
                solve_hand_grasp(HandSide::Left, l_pos, l_rot, GraspStyle::RelaxedIdle, &GraspSurface::None, 0.2, 0.0),
                solve_hand_grasp(HandSide::Right, r_pos, r_rot, GraspStyle::RelaxedIdle, &GraspSurface::None, 0.2, 0.0),
            )
        };

        apply_hand_grasp_to_skeleton(&self.skeleton, poses, &left_grasp);
        apply_hand_grasp_to_skeleton(&self.skeleton, poses, &right_grasp);
        (Some(left_grasp), Some(right_grasp))
    }

    /// Limb-Torso & Leg-Leg anti-penetration pass (Stage 8, right after Foot-IK & Hand-IK).
    fn apply_anti_penetration(&self, poses: &mut [JointPose], world_mats: &mut Vec<Mat4>) {
        if self.archetype != RigArchetype::Humanoid || world_mats.is_empty() {
            return;
        }
        let n = self.skeleton.joints.len();
        if poses.len() < n || world_mats.len() < n {
            return;
        }

        // 1. Torso capsule anti-penetration for elbows & hands
        let pelvis_p = world_mats
            .get(self.roles.pelvis)
            .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
            .unwrap_or(Vec3::new(0.0, 0.96, 0.0));
        let chest_p = self
            .roles
            .chest
            .or_else(|| self.roles.spine.last().copied())
            .and_then(|c| world_mats.get(c))
            .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
            .unwrap_or(pelvis_p + Vec3::new(0.0, 0.45, 0.0));
        let cap_a = pelvis_p + Vec3::new(0.0, 0.08, 0.0);
        let cap_b = chest_p + Vec3::new(0.0, 0.08, 0.0);
        const TORSO_R_IN: f32 = 0.175;
        const TORSO_R_OUT: f32 = 0.185;

        let rest_wm = self.skeleton.compute_world_matrices(&self.skeleton.rest_poses());
        for arm in [&self.roles.left_arm, &self.roles.right_arm]
            .into_iter()
            .flatten()
        {
            if arm.root >= n || arm.mid >= n || arm.end >= n {
                continue;
            }
            let elbow_p = sanitize_vec3(world_mats[arm.mid].transform_point3(Vec3::ZERO));
            let hand_p = sanitize_vec3(world_mats[arm.end].transform_point3(Vec3::ZERO));
            let c_elbow = closest_point_on_segment(cap_a, cap_b, elbow_p);
            let c_hand = closest_point_on_segment(cap_a, cap_b, hand_p);
            let d_elbow = elbow_p.distance(c_elbow);
            let d_hand = hand_p.distance(c_hand);

            if d_elbow < TORSO_R_IN || d_hand < TORSO_R_IN {
                let side_x = rest_wm
                    .get(arm.root)
                    .map(|m| if m.w_axis.x < 0.0 { -1.0_f32 } else { 1.0_f32 })
                    .unwrap_or(if arm.is_left { 1.0_f32 } else { -1.0_f32 });
                let radial_e = elbow_p - c_elbow;
                let dir_e = if radial_e.length_squared() > 1.0e-6 {
                    radial_e.normalize()
                } else {
                    Vec3::new(side_x, 0.0, 0.0)
                };
                let desired_elbow = c_elbow + dir_e * TORSO_R_OUT;
                align_bone_chain(
                    &self.skeleton,
                    poses,
                    world_mats,
                    arm.root,
                    arm.mid,
                    desired_elbow,
                );

                // Re-check hand after elbow push-out and keep hand outside torso capsule too
                let new_hand_p = sanitize_vec3(world_mats[arm.end].transform_point3(Vec3::ZERO));
                let new_c_hand = closest_point_on_segment(cap_a, cap_b, new_hand_p);
                if new_hand_p.distance(new_c_hand) < TORSO_R_IN {
                    let radial_h = new_hand_p - new_c_hand;
                    let dir_h = if radial_h.length_squared() > 1.0e-6 {
                        radial_h.normalize()
                    } else {
                        Vec3::new(side_x, 0.0, 0.2).normalize()
                    };
                    let desired_hand = new_c_hand + dir_h * TORSO_R_OUT;
                    align_bone_chain(
                        &self.skeleton,
                        poses,
                        world_mats,
                        arm.mid,
                        arm.end,
                        desired_hand,
                    );
                }
            }
        }

        // 2. Leg-leg lateral separation guard (knees & ankles)
        let left_leg = self.roles.legs.iter().find(|l| l.is_left);
        let right_leg = self.roles.legs.iter().find(|l| !l.is_left);
        if let (Some(ll), Some(rl)) = (left_leg, right_leg) {
            if ll.root < n && ll.mid < n && ll.end < n && rl.root < n && rl.mid < n && rl.end < n {
                let mut worst_pen = 0.0f32;
                for (li_j, ri_j) in [(ll.mid, rl.mid), (ll.end, rl.end)] {
                    let lp = sanitize_vec3(world_mats[li_j].transform_point3(Vec3::ZERO));
                    let rp = sanitize_vec3(world_mats[ri_j].transform_point3(Vec3::ZERO));
                    let dy = (lp.y - rp.y).abs();
                    let dxz = Vec3::new(lp.x - rp.x, 0.0, lp.z - rp.z).length();
                    if dy < 0.18 && dxz < 0.085 {
                        worst_pen = worst_pen.max((0.085 - dxz) / 0.085);
                    }
                }
                if worst_pen > 1.0e-4 {
                    let roll = (0.06 * worst_pen).clamp(0.0, 0.06);
                    poses[ll.root].rotation =
                        (Quat::from_rotation_z(-roll) * poses[ll.root].rotation.normalize())
                            .normalize();
                    poses[rl.root].rotation =
                        (Quat::from_rotation_z(roll) * poses[rl.root].rotation.normalize())
                            .normalize();
                    *world_mats = self.skeleton.compute_world_matrices(poses);
                }
            }
        }
    }

    /// Measure per-frame animation quality metrics: planted foot slide (mm), max joint rotation delta (deg),
    /// max character-local joint position jump (mm), and max limb-torso / leg-leg penetration (mm).
    pub fn measure_frame_metrics(
        &self,
        prev_poses: &[JointPose],
        cur_poses: &[JointPose],
        prev_world_mats: &[Mat4],
        cur_world_mats: &[Mat4],
        prev_root_xform: Mat4,
        cur_root_xform: Mat4,
    ) -> SmartAnimFrameMetrics {
        let rest_wm = self.skeleton.compute_world_matrices(&self.skeleton.rest_poses());
        let prev_root_y = sanitize_f32(prev_root_xform.w_axis.y, 0.0);
        let cur_root_y = sanitize_f32(cur_root_xform.w_axis.y, 0.0);

        let foot_slide_for = |leg_idx: usize| -> f32 {
            let Some(leg) = self.roles.legs.get(leg_idx) else {
                return 0.0;
            };
            let (Some(pm), Some(cm)) = (prev_world_mats.get(leg.end), cur_world_mats.get(leg.end))
            else {
                return 0.0;
            };
            let rest_y = rest_wm
                .get(leg.end)
                .map(|m| sanitize_f32(m.w_axis.y, 0.09))
                .unwrap_or(0.09)
                .clamp(0.03, 0.25);
            let p_w = sanitize_vec3(prev_root_xform.transform_point3(pm.transform_point3(Vec3::ZERO)));
            let c_w = sanitize_vec3(cur_root_xform.transform_point3(cm.transform_point3(Vec3::ZERO)));
            let prev_planted = (p_w.y - prev_root_y) < (rest_y + 0.045);
            let cur_planted = (c_w.y - cur_root_y) < (rest_y + 0.045);
            let locked = self
                .foot_locks
                .get(leg_idx)
                .is_some_and(|fl| fl.locked);
            if (prev_planted && cur_planted) || locked {
                let d_xz = Vec3::new(c_w.x - p_w.x, 0.0, c_w.z - p_w.z).length();
                sanitize_f32(d_xz * 1000.0, 0.0).max(0.0)
            } else {
                0.0
            }
        };

        let left_foot_slide_mm = foot_slide_for(0);
        let right_foot_slide_mm = foot_slide_for(1);

        let mut max_joint_delta_deg = 0.0f32;
        for (p0, p1) in prev_poses.iter().zip(cur_poses.iter()) {
            let q0 = if p0.rotation.is_finite() && p0.rotation.length_squared() > 1e-8 {
                p0.rotation.normalize()
            } else {
                Quat::IDENTITY
            };
            let q1 = if p1.rotation.is_finite() && p1.rotation.length_squared() > 1e-8 {
                p1.rotation.normalize()
            } else {
                Quat::IDENTITY
            };
            let deg = sanitize_f32(q0.angle_between(q1).to_degrees(), 0.0).abs();
            if deg > max_joint_delta_deg {
                max_joint_delta_deg = deg;
            }
        }

        let mut max_joint_pos_jump_mm = 0.0f32;
        for (m0, m1) in prev_world_mats.iter().zip(cur_world_mats.iter()) {
            let p0 = sanitize_vec3(m0.transform_point3(Vec3::ZERO));
            let p1 = sanitize_vec3(m1.transform_point3(Vec3::ZERO));
            let mm = sanitize_f32((p1 - p0).length() * 1000.0, 0.0).max(0.0);
            if mm > max_joint_pos_jump_mm {
                max_joint_pos_jump_mm = mm;
            }
        }

        let mut max_limb_penetration_mm = 0.0f32;
        if self.archetype == RigArchetype::Humanoid && !cur_world_mats.is_empty() {
            let pelvis_p = cur_world_mats
                .get(self.roles.pelvis)
                .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
                .unwrap_or(Vec3::new(0.0, 0.96, 0.0));
            let chest_p = self
                .roles
                .chest
                .or_else(|| self.roles.spine.last().copied())
                .and_then(|c| cur_world_mats.get(c))
                .map(|m| sanitize_vec3(m.transform_point3(Vec3::ZERO)))
                .unwrap_or(pelvis_p + Vec3::new(0.0, 0.45, 0.0));
            let cap_a = pelvis_p + Vec3::new(0.0, 0.08, 0.0);
            let cap_b = chest_p + Vec3::new(0.0, 0.08, 0.0);
            for arm in [&self.roles.left_arm, &self.roles.right_arm]
                .into_iter()
                .flatten()
            {
                for j_idx in [arm.mid, arm.end] {
                    if let Some(m) = cur_world_mats.get(j_idx) {
                        let p = sanitize_vec3(m.transform_point3(Vec3::ZERO));
                        let c = closest_point_on_segment(cap_a, cap_b, p);
                        let pen_m = (0.175 - p.distance(c)).max(0.0);
                        max_limb_penetration_mm =
                            max_limb_penetration_mm.max(sanitize_f32(pen_m * 1000.0, 0.0));
                    }
                }
            }
            let left_leg = self.roles.legs.iter().find(|l| l.is_left);
            let right_leg = self.roles.legs.iter().find(|l| !l.is_left);
            if let (Some(ll), Some(rl)) = (left_leg, right_leg) {
                for (li_j, ri_j) in [(ll.mid, rl.mid), (ll.end, rl.end)] {
                    if let (Some(lm), Some(rm)) =
                        (cur_world_mats.get(li_j), cur_world_mats.get(ri_j))
                    {
                        let lp = sanitize_vec3(lm.transform_point3(Vec3::ZERO));
                        let rp = sanitize_vec3(rm.transform_point3(Vec3::ZERO));
                        let dy = (lp.y - rp.y).abs();
                        let dxz = Vec3::new(lp.x - rp.x, 0.0, lp.z - rp.z).length();
                        if dy < 0.18 && dxz < 0.085 {
                            let pen_m = (0.085 - dxz).max(0.0);
                            max_limb_penetration_mm =
                                max_limb_penetration_mm.max(sanitize_f32(pen_m * 1000.0, 0.0));
                        }
                    }
                }
            }
        }

        SmartAnimFrameMetrics {
            left_foot_slide_mm,
            right_foot_slide_mm,
            max_joint_delta_deg,
            max_joint_pos_jump_mm,
            max_limb_penetration_mm,
        }
    }
}

fn closest_point_on_segment(a: Vec3, b: Vec3, pt: Vec3) -> Vec3 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq < 1.0e-8 || !len_sq.is_finite() {
        return a;
    }
    let t = ((pt - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    sanitize_vec3(a + ab * t)
}

// ============================================================================
// 7. Internal Math & IK Helpers
// ============================================================================

fn sanitize_f32(v: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        sanitize_f32(v.x, 0.0),
        sanitize_f32(v.y, 0.0),
        sanitize_f32(v.z, 0.0),
    )
}

fn sanitize_arr3_opt(a: [f32; 3]) -> Option<[f32; 3]> {
    if a[0].is_finite() && a[1].is_finite() && a[2].is_finite() {
        Some(a)
    } else {
        None
    }
}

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

fn align_bone_chain(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    parent_idx: usize,
    child_idx: usize,
    desired_child_local: Vec3,
) {
    let p_w = world_mats[parent_idx].transform_point3(Vec3::ZERO);
    let c_w = world_mats[child_idx].transform_point3(Vec3::ZERO);
    let old_dir = (c_w - p_w).normalize_or_zero();
    let new_dir = (desired_child_local - p_w).normalize_or_zero();
    if old_dir.length_squared() < 0.5 || new_dir.length_squared() < 0.5 {
        return;
    }
    let dq = Quat::from_rotation_arc(old_dir, new_dir);
    let gp_rot = match skeleton.joints[parent_idx].parent {
        Some(gp) if gp < world_mats.len() => {
            world_mats[gp].to_scale_rotation_translation().1.normalize()
        }
        _ => Quat::IDENTITY,
    };
    let dq_local = (gp_rot.conjugate() * dq * gp_rot).normalize();
    poses[parent_idx].rotation = (dq_local * poses[parent_idx].rotation.normalize()).normalize();
    *world_mats = skeleton.compute_world_matrices(poses);
}

fn solve_arm_ik(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    arm: &LimbChain,
    target_local: Vec3,
    pole_local: Vec3,
) {
    let n = skeleton.joints.len();
    if arm.root >= n || arm.mid >= n || arm.end >= n || world_mats.len() < n {
        return;
    }
    let sp = world_mats[arm.root].transform_point3(Vec3::ZERO);
    let ep = world_mats[arm.mid].transform_point3(Vec3::ZERO);
    let hp = world_mats[arm.end].transform_point3(Vec3::ZERO);
    let l1 = (ep - sp).length().max(1e-4);
    let l2 = (hp - ep).length().max(1e-4);
    let res = solve_two_bone_ik(sp, l1, l2, target_local, pole_local);
    align_bone_chain(skeleton, poses, world_mats, arm.root, arm.mid, res.mid_pos);
    align_bone_chain(skeleton, poses, world_mats, arm.mid, arm.end, res.end_pos);
}

// ============================================================================
// 8. Comprehensive Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_all_finite(out: &SmartAnimOutput) {
        assert!(!out.gpu_pose.bone_matrices.is_empty());
        for m in &out.gpu_pose.bone_matrices {
            for col in m {
                for &v in col {
                    assert!(v.is_finite(), "non-finite bone matrix element: {v}");
                }
            }
        }
        for (i, &w) in out.gpu_pose.morph_weights.iter().enumerate() {
            assert!(w.is_finite() && (0.0..=1.0).contains(&w), "bad morph[{i}]={w}");
        }
        for (i, p) in out.secondary_hair_points.iter().enumerate() {
            assert!(p.is_finite(), "non-finite secondary_hair_points[{i}]: {p:?}");
        }
        for (i, p) in out.secondary_cloth_points.iter().enumerate() {
            assert!(p.is_finite(), "non-finite secondary_cloth_points[{i}]: {p:?}");
        }
        assert!(
            out.telemetry.upper_body_layer_weight.is_finite(),
            "non-finite upper_body_layer_weight"
        );
        assert!(
            out.telemetry.secondary_sway_m.is_finite(),
            "non-finite secondary_sway_m"
        );
    }

    #[test]
    fn all_four_archetypes_match_distinct_speed_tiers_with_finite_matrices() {
        let presets = [
            ("biped_shooter", RigArchetype::Humanoid, 0.0f32, 1.7f32, 7.2f32),
            ("quadruped_creature", RigArchetype::Quadruped, 0.0, 1.5, 7.2),
            ("mech_biped", RigArchetype::Mech, 0.0, 2.2, 8.2),
            ("fps_arms_weapon", RigArchetype::FpsArms, 0.0, 2.0, 6.4),
        ];
        let world = FlatGroundQuery { ground_y: 0.0 };

        for (preset, expected_arch, s0, s1, s2) in presets {
            let mut ctrl = SmartAnimController::from_preset(preset);
            assert_eq!(ctrl.archetype(), expected_arch);

            let mut clips_seen = Vec::new();
            for spd in [s0, s1, s2] {
                let input = SmartAnimInput {
                    velocity_world: Vec3::new(0.0, 0.0, spd),
                    desired_velocity_world: Vec3::new(0.0, 0.0, spd),
                    ..Default::default()
                };
                let mut last = None;
                for _ in 0..12 {
                    last = Some(ctrl.step(&input, &world, 1.0 / 60.0));
                }
                let out = last.unwrap();
                assert_all_finite(&out);
                clips_seen.push(out.telemetry.active_clip);
            }
            assert_ne!(
                clips_seen[0], clips_seen[2],
                "preset {preset} should match distinct clips across idle vs fast speeds: {clips_seen:?}"
            );
        }
    }

    #[test]
    fn legacy_controller_reports_real_root_motion_while_running() {
        let world = FlatGroundQuery { ground_y: 0.0 };
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let run = SmartAnimInput {
            velocity_world: Vec3::new(0.0, 0.0, 6.4),
            desired_velocity_world: Vec3::new(0.0, 0.0, 6.4),
            ..Default::default()
        };
        let mut travelled = 0.0f32;
        for _ in 0..180 {
            let out = ctrl.step(&run, &world, 1.0 / 60.0);
            let d = out.gpu_pose.root_motion.delta_translation;
            assert!(d.is_finite() && d.y == 0.0, "root motion must be finite and horizontal: {d:?}");
            assert!(out.gpu_pose.root_motion.delta_rotation.is_finite());
            travelled += d.length();
        }
        println!("legacy root motion over 3 s: {travelled:.3} m");
        assert!(travelled > 0.0, "a playing locomotion clip must carry root motion, got {travelled}");
    }

    #[test]
    fn slope_and_stairs_foot_ik_pelvis_drop_and_foot_lock() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let slope = SandboxTerrainQuery {
            terrain: SandboxTerrainKind::Slope { pitch_deg: 22.0 },
            base_y: 0.0,
            ..Default::default()
        };
        let input = SmartAnimInput {
            world_pos: Vec3::new(0.0, 0.0, 0.0),
            velocity_world: Vec3::ZERO,
            desired_velocity_world: Vec3::ZERO,
            grounded: true,
            ..Default::default()
        };
        let mut out = ctrl.step(&input, &slope, 1.0 / 60.0);
        for _ in 0..20 {
            out = ctrl.step(&input, &slope, 1.0 / 60.0);
        }
        assert_all_finite(&out);
        assert!(out.telemetry.feet_locked > 0, "idle feet should lock onto slope");

        // Stairs should induce measurable pelvis drop when feet straddle a step edge
        let stairs = SandboxTerrainQuery {
            terrain: SandboxTerrainKind::Stairs {
                step_h: 0.22,
                step_depth: 0.30,
            },
            base_y: -0.18,
            ..Default::default()
        };
        for _ in 0..25 {
            out = ctrl.step(&input, &stairs, 1.0 / 60.0);
        }
        assert_all_finite(&out);
        assert!(
            out.telemetry.pelvis_drop_m > 0.05,
            "expected pelvis drop on lower step, got {}",
            out.telemetry.pelvis_drop_m
        );
    }

    #[test]
    fn environmental_awareness_cover_wall_tuck_mantle_and_landing() {
        // 1. Humanoid wall -> CoverBrace
        let mut hum = SmartAnimController::from_preset("biped_shooter");
        let wall = SandboxTerrainQuery {
            wall_dist_m: Some(0.65),
            ..Default::default()
        };
        let out = hum.step(
            &SmartAnimInput {
                cover_requested: true,
                ..Default::default()
            },
            &wall,
            1.0 / 60.0,
        );
        assert_eq!(out.telemetry.context_state, SmartContextState::CoverBrace);
        assert!(out.telemetry.hand_ik_active);

        // 2. FPS Arms wall -> WeaponWallTuck
        let mut fps = SmartAnimController::from_preset("fps_arms_weapon");
        let fps_out = fps.step(&SmartAnimInput::default(), &wall, 1.0 / 60.0);
        assert_eq!(fps_out.telemetry.context_state, SmartContextState::WeaponWallTuck);

        // 3. Ledge + mantle_requested -> Mantling with hand IK active
        let ledge = SandboxTerrainQuery {
            wall_dist_m: Some(0.60),
            ledge_height_m: Some(1.35),
            ledge_depth_m: 1.8,
            ..Default::default()
        };
        let mantle_out = hum.step(
            &SmartAnimInput {
                mantle_requested: true,
                ..Default::default()
            },
            &ledge,
            1.0 / 60.0,
        );
        assert_eq!(mantle_out.telemetry.context_state, SmartContextState::Mantling);
        assert!(mantle_out.telemetry.hand_ik_active);

        // 4. Airborne -> touchdown -> Landing compression
        let mut jumper = SmartAnimController::from_preset("biped_shooter");
        let flat = FlatGroundQuery::default();
        for _ in 0..10 {
            let a = jumper.step(
                &SmartAnimInput {
                    grounded: false,
                    velocity_world: Vec3::new(0.0, -5.0, 0.0),
                    ..Default::default()
                },
                &flat,
                1.0 / 60.0,
            );
            assert_eq!(a.telemetry.context_state, SmartContextState::Airborne);
        }
        let land = jumper.step(
            &SmartAnimInput {
                grounded: true,
                velocity_world: Vec3::ZERO,
                ..Default::default()
            },
            &flat,
            1.0 / 60.0,
        );
        assert_eq!(land.telemetry.context_state, SmartContextState::Landing);
    }

    #[test]
    fn living_autonomy_gunshot_attention_blink_and_freezing_shiver() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let flat = FlatGroundQuery::default();
        let base_hr = ctrl.physiology().heart_rate_bpm;

        // Gunshot to the character's right (+X) at t = 3.0s (frame 180)
        let mut saw_blink = false;
        let mut last = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        for i in 0..240 {
            let stimuli = if i == 180 {
                vec![SoundStimulus {
                    position: Vec3::new(6.0, 1.5, 2.0),
                    loudness: 1.0,
                    kind: SoundStimulusKind::Gunshot,
                }]
            } else {
                Vec::new()
            };
            last = ctrl.step(
                &SmartAnimInput {
                    sound_stimuli: stimuli,
                    ambient_temp_c: -8.0,
                    ..Default::default()
                },
                &flat,
                1.0 / 60.0,
            );
            if last.telemetry.blink_weight > 0.2 {
                saw_blink = true;
            }
        }
        assert_all_finite(&last);
        assert!(
            last.telemetry.heart_rate_bpm > base_hr + 5.0,
            "gunshot should elevate HR: base={base_hr}, now={}",
            last.telemetry.heart_rate_bpm
        );
        assert!(
            last.telemetry.head_yaw_deg > 10.0,
            "head should turn toward gunshot at +X, got {} deg",
            last.telemetry.head_yaw_deg
        );
        assert!(saw_blink, "character should blink spontaneously over 4 seconds");
        assert!(
            last.telemetry.shiver_intensity > 0.5,
            "freezing temp should trigger shivering, got {}",
            last.telemetry.shiver_intensity
        );
    }

    #[test]
    fn physics_hit_reaction_stagger_and_ragdoll_recovery() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let flat = FlatGroundQuery::default();
        let _ = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);

        // Heavy hit impulse
        ctrl.inject_hit(Some("Chest"), Vec3::new(0.0, 0.0, -8.0));
        let hit_out = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        assert_eq!(hit_out.telemetry.context_state, SmartContextState::Staggering);
        assert!(hit_out.telemetry.hit_reaction_rad > 0.01);

        // Decay hit reaction
        let mut decayed = hit_out;
        for _ in 0..90 {
            decayed = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        }
        assert!(decayed.telemetry.hit_reaction_rad < 0.05);

        // Ragdoll -> get up recovery
        ctrl.trigger_ragdoll(Mat4::IDENTITY, Vec3::new(0.0, 0.0, -2.0));
        let rag = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        assert_eq!(rag.telemetry.context_state, SmartContextState::Ragdoll);
        assert!((rag.telemetry.ragdoll_weight - 1.0).abs() < 1e-3);

        ctrl.trigger_get_up(0.4);
        let mut rec = rag;
        for _ in 0..35 {
            rec = ctrl.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        }
        assert_all_finite(&rec);
        assert!(
            rec.telemetry.ragdoll_weight < 0.05,
            "ragdoll should finish recovering, weight={}",
            rec.telemetry.ragdoll_weight
        );
    }

    #[test]
    fn adversarial_nan_infinity_inputs_produce_finite_outputs() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let flat = FlatGroundQuery { ground_y: f32::NAN };
        let bad = SmartAnimInput {
            world_pos: Vec3::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY),
            facing_yaw_rad: f32::NAN,
            velocity_world: Vec3::splat(f32::INFINITY),
            desired_velocity_world: Vec3::splat(f32::NAN),
            desired_facing_yaw_rad: f32::NEG_INFINITY,
            peek_dir: f32::NAN,
            look_target_world: Some(Vec3::splat(f32::NAN)),
            ambient_temp_c: f32::NAN,
            suppression: f32::INFINITY,
            health: f32::NAN,
            sound_stimuli: vec![SoundStimulus {
                position: Vec3::splat(f32::NAN),
                loudness: f32::INFINITY,
                kind: SoundStimulusKind::Explosion,
            }],
            ..Default::default()
        };
        let out = ctrl.step(&bad, &flat, f32::NAN);
        assert_all_finite(&out);
    }

    #[test]
    fn held_rifle_and_crate_affordance_drive_hand_ik_and_5_finger_wrap() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let mut cfg = ctrl.config().clone();
        cfg.held_item = Some("assault_rifle".to_string());
        ctrl.apply_config(cfg);

        let flat = FlatGroundQuery::default();
        let inp = SmartAnimInput {
            aiming: true,
            firing: true,
            trigger_pull: 1.0,
            ..Default::default()
        };
        let out = ctrl.step(&inp, &flat, 1.0 / 60.0);
        assert_all_finite(&out);
        assert!(out.telemetry.hand_ik_active);
        assert_eq!(out.telemetry.held_item_category, "rifle");
        assert!(out.telemetry.held_mass_kg > 2.0);
        assert!(out.held_item_world_pos.is_some());
        let rg = out.right_hand_grasp.as_ref().expect("right hand grasp");
        let lg = out.left_hand_grasp.as_ref().expect("left hand grasp");
        assert_eq!(rg.style, GraspStyle::PistolTrigger);
        assert_eq!(lg.style, GraspStyle::RifleForendCClamp);
        assert!(rg.fingers_in_contact >= 3);
        assert!(lg.fingers_in_contact >= 3);
    }

    #[test]
    fn mixamo_character_ingests_mocap_clips_and_drives_30_real_finger_bones() {
        let skel = crate::mixamo::tests::build_test_mixamo_52_skeleton();
        let run_clip = AnimationClip {
            name: "Rifle Run".to_string(),
            duration: 0.72,
            channels: vec![AnimChannel {
                joint_index: 14, // mixamorig:LeftUpLeg
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.36, 0.72],
                values: ChannelValues::Rotation(vec![
                    Quat::from_rotation_x(-0.45),
                    Quat::from_rotation_x(0.45),
                    Quat::from_rotation_x(-0.45),
                ]),
            }],
        };

        let (mut ctrl, report) = SmartAnimController::from_mixamo_character(
            "mixamo_soldier",
            skel,
            vec![("Rifle Run".to_string(), run_clip)],
        );
        assert_eq!(report.source_rig, "Mixamo");
        assert_eq!(report.mapped_finger_bones, 30);
        assert_eq!(ctrl.finger_bone_count(), 30);
        assert_eq!(ctrl.mixamo_clip_count(), 1);

        let mut cfg = ctrl.config().clone();
        cfg.held_item = Some("rifle".to_string());
        ctrl.apply_config(cfg);

        let flat = FlatGroundQuery::default();
        let out = ctrl.step(
            &SmartAnimInput {
                velocity_world: Vec3::new(0.0, 0.0, 5.2),
                desired_velocity_world: Vec3::new(0.0, 0.0, 5.2),
                aiming: true,
                firing: true,
                trigger_pull: 1.0,
                ..Default::default()
            },
            &flat,
            1.0 / 60.0,
        );
        assert_all_finite(&out);
        assert!(out.held_item_world_pos.is_some());
        assert!(out.held_item_world_rot.is_some());
        assert!(out.right_hand_grasp.as_ref().unwrap().fingers_in_contact >= 3);
    }

    #[test]
    fn upper_lower_body_split_runs_while_firing_rifle() {
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");
        let mut cfg = ctrl.config().clone();
        cfg.held_item = Some("rifle".to_string());
        ctrl.apply_config(cfg);

        let flat = FlatGroundQuery::default();
        let inp = SmartAnimInput {
            velocity_world: Vec3::new(0.0, 0.0, 5.2),
            desired_velocity_world: Vec3::new(0.0, 0.0, 5.2),
            aiming: true,
            firing: true,
            trigger_pull: 1.0,
            ..Default::default()
        };

        let mut out = ctrl.step(&inp, &flat, 1.0 / 60.0);
        for _ in 1..20 {
            out = ctrl.step(&inp, &flat, 1.0 / 60.0);
        }

        assert_all_finite(&out);
        assert_eq!(
            out.telemetry.context_state,
            SmartContextState::Locomotion,
            "running while aiming & firing should keep lower body in Locomotion"
        );
        assert!(
            out.telemetry.upper_body_layer_weight > 0.5,
            "expected upper_body_layer_weight > 0.5, got {}",
            out.telemetry.upper_body_layer_weight
        );
        assert!(
            out.telemetry.hand_ik_active,
            "held rifle should keep Hand-IK active while running & firing"
        );
    }

    #[test]
    fn secondary_verlet_hair_cloth_and_quadruped_tail_react_finitely() {
        let flat = FlatGroundQuery::default();

        // 1. Humanoid (biped_shooter): Verlet hair chain + 4x4 cape cloth grid
        let mut hum = SmartAnimController::from_preset("biped_shooter");
        let mut hum_pos = Vec3::ZERO;
        let mut hum_out = hum.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        for _ in 0..30 {
            hum_pos.z += 4.5 / 60.0;
            hum_out = hum.step(
                &SmartAnimInput {
                    world_pos: hum_pos,
                    velocity_world: Vec3::new(0.0, 0.0, 4.5),
                    desired_velocity_world: Vec3::new(0.0, 0.0, 4.5),
                    ..Default::default()
                },
                &flat,
                1.0 / 60.0,
            );
        }
        assert_all_finite(&hum_out);
        assert!(
            !hum_out.secondary_hair_points.is_empty(),
            "biped_shooter should expose Verlet hair points"
        );
        assert!(
            !hum_out.secondary_cloth_points.is_empty(),
            "biped_shooter should expose Verlet cloth grid points"
        );
        assert!(
            hum_out.telemetry.secondary_sway_m > 0.001,
            "expected humanoid secondary_sway_m > 0.001, got {}",
            hum_out.telemetry.secondary_sway_m
        );

        // 2. Quadruped (quadruped_creature): Verlet tail chain driving real tail joints
        let mut quad = SmartAnimController::from_preset("quadruped_creature");
        let mut quad_pos = Vec3::ZERO;
        let mut quad_out = quad.step(&SmartAnimInput::default(), &flat, 1.0 / 60.0);
        for _ in 0..30 {
            quad_pos.z += 5.0 / 60.0;
            quad_out = quad.step(
                &SmartAnimInput {
                    world_pos: quad_pos,
                    velocity_world: Vec3::new(0.0, 0.0, 5.0),
                    desired_velocity_world: Vec3::new(0.0, 0.0, 5.0),
                    ..Default::default()
                },
                &flat,
                1.0 / 60.0,
            );
        }
        assert_all_finite(&quad_out);
        assert!(
            !quad_out.secondary_hair_points.is_empty(),
            "quadruped_creature should expose Verlet tail chain points"
        );
        assert!(
            quad_out.telemetry.secondary_sway_m > 0.001,
            "expected quadruped tail secondary_sway_m > 0.001, got {}",
            quad_out.telemetry.secondary_sway_m
        );
    }

    #[test]
    fn swing_foot_is_not_slammed_to_ground_during_walk_and_run() {
        let flat = FlatGroundQuery { ground_y: 0.0 };
        for (label, speed) in [("walk", 1.7_f32), ("run", 5.2_f32)] {
            let mut ctrl = SmartAnimController::from_preset("biped_shooter");
            let rest_wm = ctrl
                .skeleton()
                .compute_world_matrices(&ctrl.skeleton().rest_poses());
            let lf_idx = ctrl.roles.legs[0].end;
            let rf_idx = ctrl.roles.legs[1].end;
            let foot_rest_y = rest_wm[lf_idx].w_axis.y.clamp(0.03, 0.25);

            let mut max_foot_y = 0.0_f32;
            let mut pos = Vec3::ZERO;
            for _ in 0..90 {
                pos.z += speed / 60.0;
                let out = ctrl.step(
                    &SmartAnimInput {
                        world_pos: pos,
                        velocity_world: Vec3::new(0.0, 0.0, speed),
                        desired_velocity_world: Vec3::new(0.0, 0.0, speed),
                        grounded: true,
                        ..Default::default()
                    },
                    &flat,
                    1.0 / 60.0,
                );
                assert_all_finite(&out);
                let ly = out.world_matrices[lf_idx].w_axis.y;
                let ry = out.world_matrices[rf_idx].w_axis.y;
                max_foot_y = max_foot_y.max(ly).max(ry);
            }
            assert!(
                max_foot_y > foot_rest_y + 0.035,
                "{label}: swing foot should lift above foot_rest_y ({foot_rest_y:.3}), got max_foot_y={max_foot_y:.3}"
            );
        }
    }

    #[test]
    fn additive_aim_offset_rotates_spine_chest_head_and_held_rifle_finitely() {
        let flat = FlatGroundQuery::default();
        let run_aim = |yaw: f32, pitch: f32| -> SmartAnimOutput {
            let mut ctrl = SmartAnimController::from_preset("biped_shooter");
            let mut cfg = ctrl.config().clone();
            cfg.held_item = Some("assault_rifle".to_string());
            ctrl.apply_config(cfg);
            let inp = SmartAnimInput {
                aiming: true,
                aim_yaw_rad: yaw,
                aim_pitch_rad: pitch,
                ..Default::default()
            };
            let mut out = ctrl.step(&inp, &flat, 1.0 / 60.0);
            for _ in 0..25 {
                out = ctrl.step(&inp, &flat, 1.0 / 60.0);
            }
            out
        };

        let neutral = run_aim(0.0, 0.0);
        let aimed = run_aim(0.60, -0.30);
        assert_all_finite(&neutral);
        assert_all_finite(&aimed);

        let chest_idx = 2usize; // Chest in biped_shooter
        let chest_delta_deg = neutral.poses[chest_idx]
            .rotation
            .angle_between(aimed.poses[chest_idx].rotation)
            .to_degrees();
        assert!(
            chest_delta_deg > 5.0,
            "expected additive aim offset to rotate chest (>5 deg), got {chest_delta_deg:.2} deg"
        );

        let rot_neutral = neutral.held_item_world_rot.expect("held rifle rot");
        let rot_aimed = aimed.held_item_world_rot.expect("held rifle rot aimed");
        let rifle_delta_deg = rot_neutral.angle_between(rot_aimed).to_degrees();
        assert!(
            rifle_delta_deg > 15.0,
            "expected held rifle rotation to sweep with aim offset (>15 deg), got {rifle_delta_deg:.2} deg"
        );

        // Adversarial NaN/Infinity aim inputs must remain finite
        let bad = run_aim(f32::NAN, f32::INFINITY);
        assert_all_finite(&bad);
    }

    #[test]
    fn measure_frame_metrics_reports_finite_slide_jump_and_penetration() {
        let flat = FlatGroundQuery::default();
        let mut ctrl = SmartAnimController::from_preset("biped_shooter");

        // 1. Settle in idle and verify planted foot slide is well under 15 mm
        let idle_inp = SmartAnimInput::default();
        let mut prev = ctrl.step(&idle_inp, &flat, 1.0 / 60.0);
        for _ in 0..15 {
            prev = ctrl.step(&idle_inp, &flat, 1.0 / 60.0);
        }
        let cur = ctrl.step(&idle_inp, &flat, 1.0 / 60.0);
        let idle_m = ctrl.measure_frame_metrics(
            &prev.poses,
            &cur.poses,
            &prev.world_matrices,
            &cur.world_matrices,
            Mat4::IDENTITY,
            Mat4::IDENTITY,
        );
        assert!(idle_m.left_foot_slide_mm.is_finite() && idle_m.left_foot_slide_mm < 15.0);
        assert!(idle_m.right_foot_slide_mm.is_finite() && idle_m.right_foot_slide_mm < 15.0);
        assert!(idle_m.max_joint_delta_deg.is_finite() && idle_m.max_joint_delta_deg >= 0.0);
        assert!(idle_m.max_joint_pos_jump_mm.is_finite() && idle_m.max_joint_pos_jump_mm >= 0.0);
        assert!(idle_m.max_limb_penetration_mm.is_finite() && idle_m.max_limb_penetration_mm >= 0.0);

        // 2. Walk forward and confirm metrics remain finite across frames
        let mut pos = Vec3::ZERO;
        let mut prev_xform = Mat4::IDENTITY;
        let mut prev_out = cur;
        for _ in 0..20 {
            pos.z += 1.7 / 60.0;
            let cur_xform = Mat4::from_translation(pos);
            let out = ctrl.step(
                &SmartAnimInput {
                    world_pos: pos,
                    velocity_world: Vec3::new(0.0, 0.0, 1.7),
                    desired_velocity_world: Vec3::new(0.0, 0.0, 1.7),
                    grounded: true,
                    ..Default::default()
                },
                &flat,
                1.0 / 60.0,
            );
            let m = ctrl.measure_frame_metrics(
                &prev_out.poses,
                &out.poses,
                &prev_out.world_matrices,
                &out.world_matrices,
                prev_xform,
                cur_xform,
            );
            assert!(m.left_foot_slide_mm.is_finite());
            assert!(m.right_foot_slide_mm.is_finite());
            assert!(m.max_joint_delta_deg.is_finite());
            assert!(m.max_joint_pos_jump_mm.is_finite());
            assert!(m.max_limb_penetration_mm.is_finite());
            prev_out = out;
            prev_xform = cur_xform;
        }
    }

    #[test]
    fn coliseum_480_frame_choreography_post_fix_metrics() {
        let choreo_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/synthetic_coliseum_rig/synthetic_coliseum_choreography.json");
        if !choreo_path.exists() {
            println!(
                "SKIPPED: synthetic_coliseum_choreography.json not present at {}",
                choreo_path.display()
            );
            return;
        }
        let raw = std::fs::read_to_string(&choreo_path).expect("read choreography json");
        let v: serde_json::Value = serde_json::from_str(&raw).expect("parse choreography json");
        let frames = v["frames"].as_array().expect("frames array");
        assert_eq!(frames.len(), 480);

        let mut ctrl = SmartAnimController::from_preset("synthetic_coliseum_rig");
        assert_eq!(ctrl.skeleton().joints.len(), 52);
        let mut cfg = ctrl.config().clone();
        cfg.held_item = None;
        ctrl.apply_config(cfg);

        let flat = FlatGroundQuery { ground_y: 0.0 };
        let rifle = builtin_held_item_affordance("rifle");

        let read_v3 = |arr: &serde_json::Value| -> Vec3 {
            Vec3::new(
                arr[0].as_f64().unwrap_or(0.0) as f32,
                arr[1].as_f64().unwrap_or(0.0) as f32,
                arr[2].as_f64().unwrap_or(0.0) as f32,
            )
        };

        let mut prev_pos = read_v3(&frames[0]["pos"]);
        let mut prev_yaw = frames[0]["yaw_rad"].as_f64().unwrap_or(0.0) as f32;
        let mut prev_poses = ctrl.skeleton().rest_poses();
        let mut prev_wm = ctrl.skeleton().compute_world_matrices(&prev_poses);
        let mut prev_root = Mat4::from_translation(prev_pos) * Mat4::from_quat(Quat::from_rotation_y(prev_yaw));

        let mut slide_sum = 0.0f32;
        let mut max_slide = 0.0f32;
        let mut max_deg = 0.0f32;
        let mut max_pos_jump = 0.0f32;
        let mut max_pos_jump_frame = 0usize;
        let mut max_substep_pos_jump = 0.0f32;
        let mut max_substep_pos_jump_frame = 0usize;
        let mut max_transition_substep_jump = 0.0f32;
        let mut max_pen = 0.0f32;
        let mut per_frame_deg = Vec::with_capacity(frames.len());
        let mut prev_sub_poses = prev_poses.clone();
        let mut prev_sub_wm = prev_wm.clone();
        let mut prev_sub_root = prev_root;

        let transition_frames: std::collections::HashSet<usize> = v["segments"]
            .as_array()
            .map(|segs| {
                segs.iter()
                    .filter_map(|s| s["start_frame"].as_u64().map(|x| x as usize))
                    .filter(|&tf| tf > 0)
                    .collect()
            })
            .unwrap_or_default();

        for (i, f) in frames.iter().enumerate() {
            let cur_pos = read_v3(&f["pos"]);
            let cur_yaw = f["yaw_rad"].as_f64().unwrap_or(0.0) as f32;
            let cur_vel = read_v3(&f["vel"]);
            let grounded = f["grounded"].as_bool().unwrap_or(true);
            let aiming = f["aiming"].as_bool().unwrap_or(false);
            let aim_yaw = f["aim_yaw_rad"].as_f64().unwrap_or(0.0) as f32;
            let aim_pitch = f["aim_pitch_rad"].as_f64().unwrap_or(0.0) as f32;
            let hit = f["hit_trigger"].as_bool().unwrap_or(false);
            let la_idx = (i + 8).min(frames.len() - 1);
            let desired_yaw = frames[la_idx]["yaw_rad"].as_f64().unwrap_or(cur_yaw as f64) as f32;

            if hit {
                let fwd = Quat::from_rotation_y(cur_yaw) * Vec3::Z;
                ctrl.inject_hit(Some("Chest"), -fwd * 9.5);
            }

            let mut last_out = None;
            for sub in 0..2 {
                let frac = if sub == 0 { 0.5 } else { 1.0 };
                let sub_pos = prev_pos.lerp(cur_pos, frac);
                let sub_yaw = prev_yaw + (cur_yaw - prev_yaw) * frac;
                let inp = SmartAnimInput {
                    world_pos: sub_pos,
                    facing_yaw_rad: sub_yaw,
                    desired_facing_yaw_rad: desired_yaw,
                    velocity_world: cur_vel,
                    desired_velocity_world: cur_vel,
                    grounded,
                    aiming,
                    aim_yaw_rad: aim_yaw,
                    aim_pitch_rad: aim_pitch,
                    camera_pos_world: None,
                    held_object: if aiming { rifle.clone() } else { None },
                    ..Default::default()
                };
                let sub_out = ctrl.step(&inp, &flat, 1.0 / 60.0);
                let sub_root = Mat4::from_translation(sub_pos) * Mat4::from_quat(Quat::from_rotation_y(sub_yaw));
                if i > 0 || sub > 0 {
                    let sm = ctrl.measure_frame_metrics(
                        &prev_sub_poses,
                        &sub_out.poses,
                        &prev_sub_wm,
                        &sub_out.world_matrices,
                        prev_sub_root,
                        sub_root,
                    );
                    if sm.max_joint_pos_jump_mm > max_substep_pos_jump {
                        max_substep_pos_jump = sm.max_joint_pos_jump_mm;
                        max_substep_pos_jump_frame = i;
                    }
                    if sub == 0 && (transition_frames.contains(&i) || hit) {
                        max_transition_substep_jump =
                            max_transition_substep_jump.max(sm.max_joint_pos_jump_mm);
                    }
                }
                prev_sub_poses = sub_out.poses.clone();
                prev_sub_wm = sub_out.world_matrices.clone();
                prev_sub_root = sub_root;
                last_out = Some(sub_out);
            }
            let out = last_out.unwrap();
            let cur_root = Mat4::from_translation(cur_pos) * Mat4::from_quat(Quat::from_rotation_y(cur_yaw));
            let m = if i == 0 {
                ctrl.measure_frame_metrics(&out.poses, &out.poses, &out.world_matrices, &out.world_matrices, cur_root, cur_root)
            } else {
                ctrl.measure_frame_metrics(&prev_poses, &out.poses, &prev_wm, &out.world_matrices, prev_root, cur_root)
            };
            let s = m.left_foot_slide_mm.max(m.right_foot_slide_mm);
            slide_sum += (m.left_foot_slide_mm + m.right_foot_slide_mm) * 0.5;
            max_slide = max_slide.max(s);
            max_deg = max_deg.max(m.max_joint_delta_deg);
            if m.max_joint_pos_jump_mm > max_pos_jump {
                max_pos_jump = m.max_joint_pos_jump_mm;
                max_pos_jump_frame = i;
            }
            max_pen = max_pen.max(m.max_limb_penetration_mm);
            per_frame_deg.push(m.max_joint_delta_deg);

            prev_pos = cur_pos;
            prev_yaw = cur_yaw;
            prev_poses = out.poses;
            prev_wm = out.world_matrices;
            prev_root = cur_root;
        }

        let avg_slide = slide_sum / frames.len() as f32;
        println!(
            "POST_FIX_480_METRICS avg_slide_mm={:.3} max_slide_mm={:.3} max_joint_delta_deg={:.3} max_transition_substep_jump_mm={:.3} max_substep_60hz_pos_jump_mm={:.3} (frame={}) max_30fps_pos_jump_mm={:.3} (frame={}) max_penetration_mm={:.3}",
            avg_slide, max_slide, max_deg, max_transition_substep_jump, max_substep_pos_jump, max_substep_pos_jump_frame, max_pos_jump, max_pos_jump_frame, max_pen
        );
        if let Some(segs) = v["segments"].as_array() {
            for seg in segs {
                let name = seg["name"].as_str().unwrap_or("");
                let tf = seg["start_frame"].as_u64().unwrap_or(0) as usize;
                if tf == 0 {
                    continue;
                }
                let lo = tf.saturating_sub(2);
                let hi = (tf + 2).min(frames.len() - 1);
                let peak = per_frame_deg[lo..=hi].iter().copied().fold(0.0f32, f32::max);
                println!("POST_FIX_TRANSITION segment={} frame={} peak_deg={:.3}", name, tf, peak);
            }
        }
        assert!(max_transition_substep_jump < 75.0, "max_transition_substep_jump_mm too high: {max_transition_substep_jump}");
        assert!(max_substep_pos_jump < 160.0, "max_substep_60hz_pos_jump_mm too high: {max_substep_pos_jump}");
        assert!(max_pos_jump < 290.0, "max_30fps_pos_jump_mm too high: {max_pos_jump}");
        assert!(max_deg < 35.0, "max_joint_delta_deg too high: {max_deg}");
        assert!(max_pen < 50.0, "max_limb_penetration_mm too high: {max_pen}");
    }

    #[test]
    fn aim_offset_keeps_both_hands_locked_to_rifle_on_mirrored_mixamo_skeleton() {
        // Construct a Mixamo-convention skeleton where Left shoulder is at +X and Right shoulder is at -X
        let mut skel = crate::mixamo::tests::build_test_mixamo_52_skeleton();
        for j in &mut skel.joints {
            j.rest_translation.x = -j.rest_translation.x;
        }
        let rest_w = skel.compute_world_matrices(&skel.rest_poses());
        skel.inverse_bind_matrices = rest_w.into_iter().map(|m| m.inverse()).collect();

        let (mut ctrl, _) =
            SmartAnimController::from_mixamo_character("mirrored_mixamo", skel, Vec::new());
        let mut cfg = ctrl.config().clone();
        cfg.held_item = Some("assault_rifle".to_string());
        ctrl.apply_config(cfg);

        let flat = FlatGroundQuery::default();
        let la = ctrl.roles.left_arm.clone().expect("left arm");
        let ra = ctrl.roles.right_arm.clone().expect("right arm");

        // Sweep extreme aim offsets: ±40 deg yaw, -22/+25 deg pitch
        for (yaw_deg, pitch_deg) in [
            (-40.0_f32, -22.0_f32),
            (40.0_f32, 25.0_f32),
            (-40.0_f32, 25.0_f32),
            (40.0_f32, -22.0_f32),
        ] {
            let inp = SmartAnimInput {
                aiming: true,
                aim_yaw_rad: yaw_deg.to_radians(),
                aim_pitch_rad: pitch_deg.to_radians(),
                ..Default::default()
            };
            let mut out = ctrl.step(&inp, &flat, 1.0 / 60.0);
            for _ in 0..35 {
                out = ctrl.step(&inp, &flat, 1.0 / 60.0);
            }
            assert_all_finite(&out);
            assert!(out.telemetry.hand_ik_active);

            let rifle_pos = out.held_item_world_pos.expect("rifle world pos");
            let l_hand = out.world_matrices[la.end].transform_point3(Vec3::ZERO);
            let r_hand = out.world_matrices[ra.end].transform_point3(Vec3::ZERO);
            let l_dist = l_hand.distance(rifle_pos);
            let r_dist = r_hand.distance(rifle_pos);
            assert!(
                l_dist < 0.42,
                "yaw={yaw_deg} pitch={pitch_deg}: left hand detached from rifle (dist={l_dist:.3}m)"
            );
            assert!(
                r_dist < 0.35,
                "yaw={yaw_deg} pitch={pitch_deg}: right hand detached from rifle (dist={r_dist:.3}m)"
            );
        }
    }
}
