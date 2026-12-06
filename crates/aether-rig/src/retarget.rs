//! Humanoid animation retargeting engine.
//!
//! Combines proven AAA retargeting techniques (Unreal Engine 5 IK Retargeter, Unity Humanoid,
//! Godot 4 Rest Fixer, and Frostbite/Decima twist + foot-lock grounding):
//! 1. **Canonical rest-pose offset compensation**: Transfers world-space delta rotations
//!    `delta_W = W_anim_src * W_ref_src^-1` onto `W_ref_dst` across arbitrary rest poses
//!    (T-pose ↔ A-pose), arbitrary local bone rolls, and arbitrary coordinate conventions
//!    (Y-up / Z-up, right-handed / left-handed) via exact orthogonal basis conjugation.
//! 2. **Root motion scaling by leg length** & **hips height scaling**: Scales locomotion travel
//!    proportionally to anatomical leg length and vertical hip bob/crouch proportionally to
//!    standing hips height, supporting both separate `Root + Hips` (UE5/Rigify/HIK) and
//!    `Hips`-only (Mixamo/Unity/VRM) rigs.
//! 3. **Per-chain overrides**: Enable/disable chains, blend weights, additive angular offsets
//!    (e.g., armor clearance), distributed multi-segment spine sharing, and optional joint-limit
//!    clamping.
//! 4. **Twist bone handling**: Swing-twist axial roll redistribution for distal-follow
//!    (`lowerarm_twist`, `calf_twist`) and proximal-counter (`upperarm_twist`, `thigh_twist`)
//!    deformation roll bones.
//! 5. **`aether-ik`-compatible foot-lock hints**: Computes per-frame left/right plant weights
//!    (`0.0..=1.0`, matching `aether_ik::FootInput::plant_curve` thresholds `0.85`/`0.45`),
//!    hysteresis lock flags, proportion-scaled target ankle positions/orientations, and
//!    `foot_lock_l` / `foot_lock_r` scalar curves.

use crate::clip::{ClipSink, ClipSource, RigClip, RigClipBuilder, ScalarCurve};
use crate::humanoid::{HumanoidBone, HumanoidChain, HumanoidMapping, JointLimit};
use crate::math::{
    clamp_swing_twist, quat_angle_between, sanitize_f32, sanitize_quat, sanitize_vec3,
    signed_twist_angle, slerp_shortest, Transform, EPS_LEN_SQ,
};
use crate::pose::{normalize_to_pose, TargetRestPose};
use crate::skeleton::{RigPose, RigSkeleton, WorldTransforms};
use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// How rotations are transferred along a [`HumanoidChain`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChainRotationMode {
    /// Preserve exact canonical world delta on each mapped joint (exact round-trip).
    #[default]
    WorldDelta,
    /// Distribute angular deltas smoothly across unmapped intermediate vertebrae (e.g. 5-bone UE5 spine)
    /// while still hitting exact distal world orientation on mapped joints.
    DistributedIntermediate,
}

/// How translations are retargeted for hips or custom chains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationRetargetMode {
    /// Keep target rest translation (standard for limbs/spine/fingers).
    #[default]
    RestOnly,
    /// Scale horizontal XZ by leg-length ratio and vertical Y by hips-height ratio.
    ScaledLegAndHips,
    /// Scale all 3 translation axes uniformly by hips-height ratio.
    ScaledByHipsHeight,
    /// Scale all 3 translation axes uniformly by leg-length ratio.
    ScaledByLegLength,
    /// Copy canonical translation offset 1:1 without proportion scaling.
    AbsoluteOffset,
}

/// Per-chain retargeting override.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChainRetargetConfig {
    /// When false, all joints in this chain stay at the target rest pose.
    pub enabled: bool,
    /// Rotation blend weight in `[0.0, 1.0]` (`0.0` = target rest, `1.0` = full source motion).
    pub rotation_weight: f32,
    /// Rotation transfer strategy for intermediate bones.
    pub rotation_mode: ChainRotationMode,
    /// Additive canonical Euler offset `[pitch_x, yaw_y, roll_z]` in degrees (e.g. widen shoulders for armor).
    pub rotation_offset_deg: [f32; 3],
    /// Optional clamp of retargeted local delta rotation against the target's joint limits.
    pub enforce_joint_limits: bool,
}

impl Default for ChainRetargetConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            rotation_weight: 1.0,
            rotation_mode: ChainRotationMode::WorldDelta,
            rotation_offset_deg: [0.0, 0.0, 0.0],
            enforce_joint_limits: false,
        }
    }
}

/// Root motion and pelvis translation retargeting settings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RootMotionConfig {
    /// Enable root/pelvis translation transfer.
    pub enabled: bool,
    /// Global scale multiplier applied on top of anatomical leg-length ratio (default `1.0`).
    pub scale_multiplier: f32,
    /// Optional explicit override for leg-length ratio (disables auto-measured ratio when `Some`).
    pub leg_length_ratio_override: Option<f32>,
    /// Optional explicit override for hips-height ratio (disables auto-measured ratio when `Some`).
    pub hips_height_ratio_override: Option<f32>,
    /// Translation scaling mode for the hips joint.
    pub hips_translation_mode: TranslationRetargetMode,
    /// Strip horizontal XZ travel from root/hips while keeping vertical bob (in-place locomotion).
    pub strip_horizontal_xz: bool,
    /// When source has no `Root` bone (e.g. Mixamo) and target has `Root` (e.g. UE5), extract
    /// horizontal XZ travel from source Hips onto target `Root` and keep Hips centered horizontally.
    pub extract_hips_xz_to_root: bool,
    /// Restrict `Root` bone rotation to yaw around canonical `+Y` only.
    pub root_yaw_only: bool,
}

impl Default for RootMotionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            scale_multiplier: 1.0,
            leg_length_ratio_override: None,
            hips_height_ratio_override: None,
            hips_translation_mode: TranslationRetargetMode::ScaledLegAndHips,
            strip_horizontal_xz: false,
            extract_hips_xz_to_root: false,
            root_yaw_only: false,
        }
    }
}

/// Twist-bone kinematic relationship mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TwistMode {
    /// Child of limb bone (e.g. `lowerarm_twist_01_l` under `lowerarm_l`), follows `+weight` of
    /// distal child (`hand_l`) axial twist around the limb axis.
    DistalFollow,
    /// Child of limb bone (e.g. `upperarm_twist_01_l` under `upperarm_l`), counter-rotates by
    /// `-weight` of `upperarm_l`'s axial twist relative to its parent to prevent deltoid pinching.
    ProximalCounter,
}

/// Resolved twist bone rule operating on target joint indices.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwistBoneConfig {
    /// Target twist joint index to drive.
    pub twist_joint: usize,
    /// Target joint whose axial twist is extracted (`hand` for `DistalFollow`, `upperarm` for `ProximalCounter`).
    pub driver_joint: usize,
    /// Unit longitudinal twist axis in the driver's evaluation frame.
    pub local_twist_axis: Vec3,
    /// Distribution weight (typically `0.5` for single mid-limb twist, `0.33`/`0.67` for dual twist).
    pub weight: f32,
    pub mode: TwistMode,
}

/// Configuration for automatic or explicit twist-bone redistribution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TwistHandlingConfig {
    /// Enable swing-twist redistribution for target twist bones.
    pub enabled: bool,
    /// Automatically infer twist rules from mapped canonical `*Twist` bones when `explicit_rules` is empty.
    pub auto_infer_from_mapping: bool,
    /// Default distal twist weight (e.g. forearm/calf twist = `0.5`).
    pub default_distal_weight: f32,
    /// Default proximal counter-twist weight (e.g. upperarm/thigh counter-twist = `0.5`).
    pub default_proximal_weight: f32,
    /// Explicit twist rules (takes precedence over auto-inferred rules if non-empty).
    pub explicit_rules: Vec<TwistBoneConfig>,
}

impl Default for TwistHandlingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_infer_from_mapping: true,
            default_distal_weight: 0.5,
            default_proximal_weight: 0.5,
            explicit_rules: Vec::new(),
        }
    }
}

/// Foot side identifier for IK hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FootSide {
    Left,
    Right,
}

/// Settings for generating `aether-ik`-compatible foot-lock hints during retargeting.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootLockConfig {
    /// Enable foot-lock hint calculation.
    pub enabled: bool,
    /// Height above reference ground plane (m) at or below which foot height score is `1.0`.
    pub lock_height_m: f32,
    /// Height above reference ground plane (m) at or above which foot height score drops to `0.0`.
    pub unlock_height_m: f32,
    /// Horizontal speed (m/s) at or below which speed score is `1.0`.
    pub lock_speed_mps: f32,
    /// Horizontal speed (m/s) at or above which speed score drops to `0.0`.
    pub unlock_speed_mps: f32,
    /// Hysteresis lock threshold matching `aether_ik::FootLockConfig::lock_curve_threshold` (`0.85`).
    pub lock_curve_threshold: f32,
    /// Hysteresis unlock threshold matching `aether_ik::FootLockConfig::unlock_curve_threshold` (`0.45`).
    pub unlock_curve_threshold: f32,
    /// Emit `"foot_lock_l"` and `"foot_lock_r"` scalar curves onto retargeted clips.
    pub emit_scalar_curves: bool,
}

impl Default for FootLockConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            lock_height_m: 0.045,
            unlock_height_m: 0.12,
            lock_speed_mps: 0.45,
            unlock_speed_mps: 1.25,
            lock_curve_threshold: 0.85,
            unlock_curve_threshold: 0.45,
            emit_scalar_curves: true,
        }
    }
}

/// Per-foot per-frame hint compatible with `aether-ik` (`FootInput { plant_curve, ik_weight }` +
/// world/model-space ankle target).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootLockHint {
    pub side: FootSide,
    pub foot_joint: usize,
    pub toe_joint: Option<usize>,
    /// Continuous plant weight in `[0.0, 1.0]`. Directly feeds `aether_ik::FootInput::plant_curve`.
    pub plant_weight: f32,
    /// Recommended Foot IK weight in `[0.0, 1.0]`. Directly feeds `aether_ik::FootInput::ik_weight`.
    pub ik_weight: f32,
    /// Hysteresis-evaluated lock state (`true` when planted).
    pub locked: bool,
    /// Proportion-scaled desired ankle position in target native model space.
    pub target_ankle_pos: Vec3,
    /// Retargeted ankle orientation in target native model space.
    pub target_ankle_rot: Quat,
    /// Foot elevation above reference ground plane in metres.
    pub height_above_ground_m: f32,
    /// Scaled horizontal ankle speed in m/s.
    pub horizontal_speed_mps: f32,
}

/// Time-series foot-lock hint output produced alongside a retargeted animation clip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FootLockTrack {
    pub times: Vec<f32>,
    pub left: Vec<FootLockHint>,
    pub right: Vec<FootLockHint>,
}

impl FootLockTrack {
    /// Convert left and right `plant_weight` streams into named [`ScalarCurve`]s
    /// (`"foot_lock_l"`, `"foot_lock_r"`).
    pub fn to_plant_curves(&self) -> (ScalarCurve, ScalarCurve) {
        let left = ScalarCurve::new(
            "foot_lock_l",
            self.times.clone(),
            self.left.iter().map(|h| h.plant_weight).collect(),
        );
        let right = ScalarCurve::new(
            "foot_lock_r",
            self.times.clone(),
            self.right.iter().map(|h| h.plant_weight).collect(),
        );
        (left, right)
    }
}

/// Leg descriptor mirroring `aether_ik::FootIkConfig` / `FootLimbConfig` fields so callers can
/// wire a mapped skeleton into `aether-ik` with zero manual joint lookups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootIkLimbDescriptor {
    pub side: FootSide,
    pub hip_joint: usize,
    pub knee_joint: usize,
    pub ankle_joint: usize,
    pub toe_joint: Option<usize>,
    pub ankle_height_m: f32,
    pub foot_length_m: f32,
    pub pole_direction_model: Vec3,
}

/// Complete Foot IK rig descriptor extracted from a mapped [`RigSkeleton`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FootIkRigDescriptor {
    pub pelvis_joint: usize,
    pub legs: Vec<FootIkLimbDescriptor>,
}

/// Master configuration for [`HumanoidRetargeter`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RetargetConfig {
    /// Automatically normalize both source and target retarget reference poses into this canonical
    /// pose (`CanonicalTPose` by default) so A-pose ↔ T-pose retargeting compensates rest-pose offsets.
    /// Set to `None` to retarget directly relative to raw rest poses.
    pub auto_normalize_pose: Option<TargetRestPose>,
    /// Optional explicit source retarget reference pose (overrides `auto_normalize_pose` for source).
    pub source_reference_pose: Option<RigPose>,
    /// Optional explicit target retarget reference pose (overrides `auto_normalize_pose` for target).
    pub target_reference_pose: Option<RigPose>,
    /// Root motion & pelvis translation settings.
    pub root_motion: RootMotionConfig,
    /// Per-chain rotation/offset/limit overrides.
    pub chain_overrides: BTreeMap<HumanoidChain, ChainRetargetConfig>,
    /// Optional target joint limits used when a chain enables `enforce_joint_limits`.
    pub target_joint_limits: BTreeMap<HumanoidBone, JointLimit>,
    /// Twist-bone redistribution configuration.
    pub twist_handling: TwistHandlingConfig,
    /// Foot-lock hint output settings.
    pub foot_lock: FootLockConfig,
    /// Resample rate (Hz) used when source clip does not provide explicit keyframes or when
    /// `force_uniform_resample` is true.
    pub sample_rate_hz: f32,
    /// Force uniform sampling at `sample_rate_hz` even if source exposes sparse keyframe times.
    pub force_uniform_resample: bool,
    /// Pass through named scalar curves (morphs, gameplay curves) from source clip to output clip.
    pub preserve_source_curves: bool,
}

impl Default for RetargetConfig {
    fn default() -> Self {
        Self {
            auto_normalize_pose: Some(TargetRestPose::CanonicalTPose),
            source_reference_pose: None,
            target_reference_pose: None,
            root_motion: RootMotionConfig::default(),
            chain_overrides: BTreeMap::new(),
            target_joint_limits: BTreeMap::new(),
            twist_handling: TwistHandlingConfig::default(),
            foot_lock: FootLockConfig::default(),
            sample_rate_hz: 60.0,
            force_uniform_resample: false,
            preserve_source_curves: true,
        }
    }
}

impl RetargetConfig {
    /// Effective [`ChainRetargetConfig`] for `chain`.
    pub fn chain_config(&self, chain: HumanoidChain) -> ChainRetargetConfig {
        self.chain_overrides
            .get(&chain)
            .copied()
            .unwrap_or_default()
    }
}

/// Summary of measured/retargeted root travel across a clip.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RootMotionSummary {
    pub total_translation_canonical: Vec3,
    pub average_horizontal_speed_mps: f32,
    pub leg_length_ratio: f32,
    pub hips_height_ratio: f32,
}

/// Output of single-frame retargeting ([`HumanoidRetargeter::retarget_pose`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RetargetedPoseOutput {
    pub pose: RigPose,
    pub foot_hints: Vec<FootLockHint>,
}

/// Output of full-clip retargeting ([`HumanoidRetargeter::retarget_clip_into`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RetargetedClipOutput<T> {
    pub clip: T,
    pub foot_locks: Option<FootLockTrack>,
    pub root_motion: RootMotionSummary,
    pub frame_count: usize,
}

/// Error constructing a [`HumanoidRetargeter`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetargetError {
    MissingSourceHips,
    MissingTargetHips,
    EmptySkeleton(&'static str),
}

impl std::fmt::Display for RetargetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingSourceHips => write!(f, "source humanoid mapping is missing Hips"),
            Self::MissingTargetHips => write!(f, "target humanoid mapping is missing Hips"),
            Self::EmptySkeleton(side) => write!(f, "{side} skeleton has no joints"),
        }
    }
}

impl std::error::Error for RetargetError {}

/// Precomputed retargeter bridging a mapped source skeleton and mapped target skeleton.
#[derive(Clone, Debug)]
pub struct HumanoidRetargeter {
    src_skel: RigSkeleton,
    dst_skel: RigSkeleton,
    src_map: HumanoidMapping,
    dst_map: HumanoidMapping,
    dst_joint_to_bone: BTreeMap<usize, HumanoidBone>,
    src_ref_pose: RigPose,
    dst_ref_pose: RigPose,
    dst_rest_pose: RigPose,
    src_ref_canon: Vec<Transform>,
    dst_ref_canon: Vec<Transform>,
    src_rest_canon_pos: Vec<Vec3>,
    dst_rest_canon_pos: Vec<Vec3>,
    src_hips: usize,
    dst_hips: usize,
    src_root: Option<usize>,
    dst_root: Option<usize>,
    src_leg_length: f32,
    dst_leg_length: f32,
    leg_length_ratio: f32,
    src_hips_height: f32,
    dst_hips_height: f32,
    hips_height_ratio: f32,
    src_ground_y: f32,
    dst_ground_y: f32,
    twist_rules: Vec<TwistBoneConfig>,
    twist_joint_set: Vec<bool>,
    /// Intermediate unmapped spine chain links: `unmapped_joint -> (distal_mapped_joint, share_fraction)`.
    intermediate_shares: BTreeMap<usize, (usize, f32)>,
    pub config: RetargetConfig,
}

impl HumanoidRetargeter {
    /// Construct a retargeter between `src_skel` and `dst_skel`, precomputing reference poses,
    /// proportion ratios, intermediate chain shares, and twist-bone rules.
    pub fn new(
        src_skel: RigSkeleton,
        src_map: HumanoidMapping,
        dst_skel: RigSkeleton,
        dst_map: HumanoidMapping,
        config: RetargetConfig,
    ) -> Result<Self, RetargetError> {
        if src_skel.is_empty() {
            return Err(RetargetError::EmptySkeleton("source"));
        }
        if dst_skel.is_empty() {
            return Err(RetargetError::EmptySkeleton("target"));
        }
        let src_hips = src_map
            .get(HumanoidBone::Hips)
            .ok_or(RetargetError::MissingSourceHips)?;
        let dst_hips = dst_map
            .get(HumanoidBone::Hips)
            .ok_or(RetargetError::MissingTargetHips)?;

        let src_rest = src_skel.rest_pose();
        let dst_rest = dst_skel.rest_pose();

        let src_ref_pose = if let Some(ref p) = config.source_reference_pose {
            p.clone()
        } else if let Some(target_pose) = config.auto_normalize_pose {
            normalize_to_pose(&src_skel, &src_map, target_pose).pose
        } else {
            src_rest.clone()
        };

        let dst_ref_pose = if let Some(ref p) = config.target_reference_pose {
            p.clone()
        } else if let Some(target_pose) = config.auto_normalize_pose {
            normalize_to_pose(&dst_skel, &dst_map, target_pose).pose
        } else {
            dst_rest.clone()
        };

        let src_ref_canon = src_skel.compute_canonical_world_transforms(&src_ref_pose);
        let dst_ref_canon = dst_skel.compute_canonical_world_transforms(&dst_ref_pose);

        let src_rest_canon = src_skel.compute_canonical_world_positions(&src_rest);
        let dst_rest_canon = dst_skel.compute_canonical_world_positions(&dst_rest);

        let src_ground_y = measure_ground_y(&src_map, &src_rest_canon);
        let dst_ground_y = measure_ground_y(&dst_map, &dst_rest_canon);

        let src_leg_length = measure_leg_length(&src_map, &src_rest_canon).max(0.05);
        let dst_leg_length = measure_leg_length(&dst_map, &dst_rest_canon).max(0.05);

        let src_hips_height = (src_rest_canon[src_hips].y - src_ground_y).abs().max(0.05);
        let dst_hips_height = (dst_rest_canon[dst_hips].y - dst_ground_y).abs().max(0.05);

        let leg_length_ratio = config
            .root_motion
            .leg_length_ratio_override
            .unwrap_or(dst_leg_length / src_leg_length)
            .clamp(0.05, 20.0);

        let hips_height_ratio = config
            .root_motion
            .hips_height_ratio_override
            .unwrap_or(dst_hips_height / src_hips_height)
            .clamp(0.05, 20.0);

        let twist_rules = if !config.twist_handling.enabled {
            Vec::new()
        } else if !config.twist_handling.explicit_rules.is_empty() {
            config.twist_handling.explicit_rules.clone()
        } else if config.twist_handling.auto_infer_from_mapping {
            infer_twist_rules(
                &dst_skel,
                &dst_map,
                config.twist_handling.default_distal_weight,
                config.twist_handling.default_proximal_weight,
            )
        } else {
            Vec::new()
        };

        let mut twist_joint_set = vec![false; dst_skel.len()];
        for rule in &twist_rules {
            if rule.twist_joint < twist_joint_set.len() {
                twist_joint_set[rule.twist_joint] = true;
            }
        }

        let dst_joint_to_bone = dst_map.joint_to_bone_map();
        let intermediate_shares = compute_intermediate_chain_shares(&dst_skel, &dst_map, &config);

        Ok(Self {
            src_root: src_map.get(HumanoidBone::Root),
            dst_root: dst_map.get(HumanoidBone::Root),
            src_skel,
            dst_skel,
            src_map,
            dst_map,
            dst_joint_to_bone,
            src_ref_pose,
            dst_ref_pose,
            dst_rest_pose: dst_rest,
            src_ref_canon,
            dst_ref_canon,
            src_rest_canon_pos: src_rest_canon,
            dst_rest_canon_pos: dst_rest_canon,
            src_hips,
            dst_hips,
            src_leg_length,
            dst_leg_length,
            leg_length_ratio,
            src_hips_height,
            dst_hips_height,
            hips_height_ratio,
            src_ground_y,
            dst_ground_y,
            twist_rules,
            twist_joint_set,
            intermediate_shares,
            config,
        })
    }

    pub fn leg_length_ratio(&self) -> f32 {
        self.leg_length_ratio
    }

    pub fn hips_height_ratio(&self) -> f32 {
        self.hips_height_ratio
    }

    pub fn source_leg_length(&self) -> f32 {
        self.src_leg_length
    }

    pub fn target_leg_length(&self) -> f32 {
        self.dst_leg_length
    }

    pub fn source_hips_height(&self) -> f32 {
        self.src_hips_height
    }

    pub fn target_hips_height(&self) -> f32 {
        self.dst_hips_height
    }

    pub fn source_reference_pose(&self) -> &RigPose {
        &self.src_ref_pose
    }

    pub fn target_reference_pose(&self) -> &RigPose {
        &self.dst_ref_pose
    }

    pub fn twist_rules(&self) -> &[TwistBoneConfig] {
        &self.twist_rules
    }

    /// Retarget a single source [`RigPose`] onto the target skeleton.
    ///
    /// Pass optional `(prev_left_ankle_canon, prev_right_ankle_canon, dt, prev_locked)` when
    /// evaluating sequential frames for velocity-aware foot-lock hints.
    pub fn retarget_pose(&self, src_pose: &RigPose) -> RetargetedPoseOutput {
        self.retarget_pose_with_foot_state(src_pose, None, None, 0.0, [false, false])
    }

    fn retarget_pose_with_foot_state(
        &self,
        src_pose: &RigPose,
        prev_l_ankle_canon: Option<Vec3>,
        prev_r_ankle_canon: Option<Vec3>,
        dt: f32,
        prev_locked: [bool; 2],
    ) -> RetargetedPoseOutput {
        let src_anim_canon = self.src_skel.compute_canonical_world_transforms(src_pose);
        let mut out_pose = self.dst_rest_pose.clone();
        let mut live_world = WorldTransforms::new(self.dst_skel.len());

        // Precompute desired canonical world deltas for all mapped target joints so intermediate
        // chain distribution can look ahead cleanly.
        let mut desired_canon_world_rot: Vec<Option<Quat>> = vec![None; self.dst_skel.len()];
        for (&dst_idx, &bone) in &self.dst_joint_to_bone {
            if self.twist_joint_set[dst_idx] {
                continue;
            }
            let chain_cfg = self.config.chain_config(bone.chain());
            if !chain_cfg.enabled {
                continue;
            }
            let Some(src_idx) = self.src_map.get(bone) else {
                continue;
            };
            let w_anim = sanitize_quat(src_anim_canon[src_idx].rotation);
            let w_ref = sanitize_quat(self.src_ref_canon[src_idx].rotation);
            let mut delta_w = sanitize_quat(w_anim * w_ref.conjugate());

            if bone == HumanoidBone::Root && self.config.root_motion.root_yaw_only {
                let yaw = signed_twist_angle(delta_w, Vec3::Y);
                delta_w = sanitize_quat(Quat::from_axis_angle(Vec3::Y, yaw));
            }

            if (chain_cfg.rotation_weight - 1.0).abs() > 1.0e-5 {
                delta_w = slerp_shortest(Quat::IDENTITY, delta_w, chain_cfg.rotation_weight);
            }

            let off = chain_cfg.rotation_offset_deg;
            if off[0].abs() > 1.0e-5 || off[1].abs() > 1.0e-5 || off[2].abs() > 1.0e-5 {
                let q_off = Quat::from_euler(
                    EulerRot::XYZ,
                    off[0].to_radians(),
                    off[1].to_radians(),
                    off[2].to_radians(),
                );
                delta_w = sanitize_quat(q_off * delta_w);
            }

            let target_w_canon = sanitize_quat(delta_w * self.dst_ref_canon[dst_idx].rotation);
            desired_canon_world_rot[dst_idx] = Some(target_w_canon);
        }

        // Compute root & hips canonical world translation targets before topological walk.
        let (target_root_pos_canon, target_hips_pos_canon) =
            self.compute_root_and_hips_translations(&src_anim_canon);

        // Pass 1: Topological FK walk solving primary joints + optional intermediate chain sharing.
        for &dst_idx in self.dst_skel.topo_order() {
            let parent_w_native = match self.dst_skel.parent(dst_idx) {
                Some(p) => live_world.transforms[p],
                None => Transform::IDENTITY,
            };

            let mut local = self.dst_rest_pose.locals[dst_idx].sanitized();

            // Apply Root or Hips translation target.
            if Some(dst_idx) == self.dst_root {
                if let Some(root_canon) = target_root_pos_canon {
                    let root_native = self.dst_skel.axis.point_from_canonical(root_canon);
                    local.translation = parent_w_native.inverse_transform_point(root_native);
                }
            } else if dst_idx == self.dst_hips {
                if let Some(hips_canon) = target_hips_pos_canon {
                    let hips_native = self.dst_skel.axis.point_from_canonical(hips_canon);
                    local.translation = parent_w_native.inverse_transform_point(hips_native);
                }
            }

            // Apply rotation target.
            if let Some(target_w_canon) = desired_canon_world_rot[dst_idx] {
                let target_w_native = self.dst_skel.axis.quat_from_canonical(target_w_canon);
                let mut q_local = sanitize_quat(
                    sanitize_quat(parent_w_native.rotation).conjugate() * target_w_native,
                );

                // Optional per-chain joint limit clamp in target rest frame.
                if let Some(&bone) = self.dst_joint_to_bone.get(&dst_idx) {
                    let chain_cfg = self.config.chain_config(bone.chain());
                    if chain_cfg.enforce_joint_limits {
                        let limit = self
                            .config
                            .target_joint_limits
                            .get(&bone)
                            .copied()
                            .unwrap_or_else(|| bone.default_joint_limit());
                        q_local = apply_joint_limit_to_local(
                            &self.dst_skel,
                            dst_idx,
                            self.dst_rest_pose.locals[dst_idx].rotation,
                            q_local,
                            &limit,
                        );
                    }
                }
                local.rotation = q_local;
            } else if let Some(&(distal_idx, frac)) = self.intermediate_shares.get(&dst_idx) {
                // Smoothly share fraction `frac` of distal canonical delta onto unmapped spine vertebra.
                if let Some(distal_w_canon) = desired_canon_world_rot[distal_idx] {
                    let distal_delta = sanitize_quat(
                        distal_w_canon * self.dst_ref_canon[distal_idx].rotation.conjugate(),
                    );
                    let shared_delta = slerp_shortest(Quat::IDENTITY, distal_delta, frac);
                    let u_w_canon =
                        sanitize_quat(shared_delta * self.dst_ref_canon[dst_idx].rotation);
                    let u_w_native = self.dst_skel.axis.quat_from_canonical(u_w_canon);
                    local.rotation = sanitize_quat(
                        sanitize_quat(parent_w_native.rotation).conjugate() * u_w_native,
                    );
                }
            }

            out_pose.locals[dst_idx] = local;
            live_world.transforms[dst_idx] = parent_w_native.mul_transform(local);
        }

        // Pass 2: Twist-bone axial roll redistribution.
        if self.config.twist_handling.enabled && !self.twist_rules.is_empty() {
            self.apply_twist_rules(&mut out_pose);
            self.dst_skel
                .compute_world_transforms_into(&out_pose, &mut live_world);
        }

        // Pass 3: Optional `aether-ik`-compatible foot-lock hints.
        let foot_hints = if self.config.foot_lock.enabled {
            self.compute_foot_hints(
                &src_anim_canon,
                &live_world,
                prev_l_ankle_canon,
                prev_r_ankle_canon,
                dt,
                prev_locked,
            )
        } else {
            Vec::new()
        };

        RetargetedPoseOutput {
            pose: out_pose,
            foot_hints,
        }
    }

    fn compute_root_and_hips_translations(
        &self,
        src_anim_canon: &[Transform],
    ) -> (Option<Vec3>, Option<Vec3>) {
        if !self.config.root_motion.enabled {
            return (None, None);
        }
        let rm = self.config.root_motion;
        let leg_scale = self.leg_length_ratio * sanitize_f32(rm.scale_multiplier, 1.0);
        let hips_scale = self.hips_height_ratio;

        match (self.src_root, self.dst_root) {
            // Case 1: Both source and target have explicit Root bones (e.g. UE5 <-> Rigify/HIK).
            (Some(sr), Some(dr)) => {
                let d_root = src_anim_canon[sr].translation - self.src_ref_canon[sr].translation;
                let mut scaled_root = Vec3::new(
                    d_root.x * leg_scale,
                    d_root.y * hips_scale,
                    d_root.z * leg_scale,
                );
                if rm.strip_horizontal_xz {
                    scaled_root.x = 0.0;
                    scaled_root.z = 0.0;
                }
                let root_target = self.dst_ref_canon[dr].translation + scaled_root;

                let rel_hips_anim =
                    src_anim_canon[self.src_hips].translation - src_anim_canon[sr].translation;
                let rel_hips_ref = self.src_ref_canon[self.src_hips].translation
                    - self.src_ref_canon[sr].translation;
                let d_hips = rel_hips_anim - rel_hips_ref;
                let scaled_hips_rel =
                    scale_hips_delta(d_hips, rm.hips_translation_mode, leg_scale, hips_scale);
                let dst_hips_rest_rel = self.dst_ref_canon[self.dst_hips].translation
                    - self.dst_ref_canon[dr].translation;
                let hips_target = root_target + dst_hips_rest_rel + scaled_hips_rel;

                (Some(root_target), Some(hips_target))
            }
            // Case 2: Source has no Root (Mixamo/Unity/VRM), Target has Root (UE5/Rigify).
            (None, Some(dr)) => {
                let d_hips = src_anim_canon[self.src_hips].translation
                    - self.src_ref_canon[self.src_hips].translation;
                if rm.extract_hips_xz_to_root {
                    let mut root_xz = Vec3::new(d_hips.x * leg_scale, 0.0, d_hips.z * leg_scale);
                    if rm.strip_horizontal_xz {
                        root_xz = Vec3::ZERO;
                    }
                    let root_target = self.dst_ref_canon[dr].translation + root_xz;
                    let hips_vert = scale_hips_delta(
                        Vec3::new(0.0, d_hips.y, 0.0),
                        rm.hips_translation_mode,
                        leg_scale,
                        hips_scale,
                    );
                    let dst_hips_rest_rel = self.dst_ref_canon[self.dst_hips].translation
                        - self.dst_ref_canon[dr].translation;
                    let hips_target = root_target + dst_hips_rest_rel + hips_vert;
                    (Some(root_target), Some(hips_target))
                } else {
                    let mut scaled_hips =
                        scale_hips_delta(d_hips, rm.hips_translation_mode, leg_scale, hips_scale);
                    if rm.strip_horizontal_xz {
                        scaled_hips.x = 0.0;
                        scaled_hips.z = 0.0;
                    }
                    let hips_target = self.dst_ref_canon[self.dst_hips].translation + scaled_hips;
                    (None, Some(hips_target))
                }
            }
            // Case 3: Target has no Root (Mixamo/Unity/VRM) — handles both Rooted & Rootless sources.
            (_, None) => {
                let d_hips = src_anim_canon[self.src_hips].translation
                    - self.src_ref_canon[self.src_hips].translation;
                let mut scaled_hips =
                    scale_hips_delta(d_hips, rm.hips_translation_mode, leg_scale, hips_scale);
                if rm.strip_horizontal_xz {
                    scaled_hips.x = 0.0;
                    scaled_hips.z = 0.0;
                }
                let hips_target = self.dst_ref_canon[self.dst_hips].translation + scaled_hips;
                (None, Some(hips_target))
            }
        }
    }

    fn apply_twist_rules(&self, pose: &mut RigPose) {
        let n = self.dst_skel.len();
        for rule in &self.twist_rules {
            if rule.twist_joint >= n || rule.driver_joint >= n {
                continue;
            }
            let Some(axis) = rule.local_twist_axis.try_normalize() else {
                continue;
            };
            let rest_twist = sanitize_quat(self.dst_rest_pose.locals[rule.twist_joint].rotation);
            let rest_driver = sanitize_quat(self.dst_rest_pose.locals[rule.driver_joint].rotation);
            let live_driver = sanitize_quat(pose.locals[rule.driver_joint].rotation);

            let (twist_angle, signed_weight) = match rule.mode {
                TwistMode::DistalFollow => {
                    // Delta of distal driver expressed in driver's parent frame (same frame as twist bone).
                    let delta_in_parent = sanitize_quat(live_driver * rest_driver.conjugate());
                    (signed_twist_angle(delta_in_parent, axis), rule.weight)
                }
                TwistMode::ProximalCounter => {
                    // Delta of proximal driver expressed in driver's own rest frame (parent of twist bone).
                    let delta_in_self = sanitize_quat(rest_driver.conjugate() * live_driver);
                    (signed_twist_angle(delta_in_self, axis), -rule.weight)
                }
            };

            let applied_angle = sanitize_f32(twist_angle * signed_weight, 0.0);
            let q_twist = sanitize_quat(Quat::from_axis_angle(axis, applied_angle));
            pose.locals[rule.twist_joint].rotation = sanitize_quat(q_twist * rest_twist);
        }
    }

    fn compute_foot_hints(
        &self,
        src_anim_canon: &[Transform],
        dst_live_world: &WorldTransforms,
        prev_l_ankle_canon: Option<Vec3>,
        prev_r_ankle_canon: Option<Vec3>,
        dt: f32,
        prev_locked: [bool; 2],
    ) -> Vec<FootLockHint> {
        let mut hints = Vec::with_capacity(2);
        let cfg = self.config.foot_lock;

        let sides = [
            (
                FootSide::Left,
                HumanoidBone::LeftFoot,
                HumanoidBone::LeftToes,
                prev_l_ankle_canon,
                prev_locked[0],
            ),
            (
                FootSide::Right,
                HumanoidBone::RightFoot,
                HumanoidBone::RightToes,
                prev_r_ankle_canon,
                prev_locked[1],
            ),
        ];

        for (side, foot_b, toe_b, prev_pos_opt, was_locked) in sides {
            let (Some(src_f), Some(dst_f)) = (self.src_map.get(foot_b), self.dst_map.get(foot_b))
            else {
                continue;
            };
            let dst_toe = self.dst_map.get(toe_b);

            let src_pos = src_anim_canon[src_f].translation;
            let src_rest_pos = self.src_rest_canon_pos[src_f];
            let dst_rest_pos = self.dst_rest_canon_pos[dst_f];

            let src_height = (src_pos.y - self.src_ground_y).max(0.0);
            let src_rest_ankle_h = (src_rest_pos.y - self.src_ground_y).max(0.0);
            // Elevation of sole above ground (0 when standing flat at rest height).
            let sole_height_src = (src_height - src_rest_ankle_h).max(0.0);
            let sole_height_dst = sole_height_src * self.hips_height_ratio;

            let horiz_speed_mps = if let (Some(prev), true) = (prev_pos_opt, dt > 1.0e-5) {
                let d = (src_pos - prev) * self.leg_length_ratio;
                Vec3::new(d.x, 0.0, d.z).length() / dt
            } else {
                0.0
            };

            let h_score =
                inverse_smoothstep(cfg.lock_height_m, cfg.unlock_height_m, sole_height_dst);
            let v_score = if dt > 1.0e-5 {
                inverse_smoothstep(cfg.lock_speed_mps, cfg.unlock_speed_mps, horiz_speed_mps)
            } else {
                1.0
            };
            let plant_weight = (h_score * v_score).clamp(0.0, 1.0);

            let locked = if was_locked {
                plant_weight >= cfg.unlock_curve_threshold
            } else {
                plant_weight >= cfg.lock_curve_threshold
            };

            // Target ankle model-space position scaled from source foot motion relative to rest.
            let delta_src = src_pos - src_rest_pos;
            let scaled_delta = Vec3::new(
                delta_src.x * self.leg_length_ratio,
                delta_src.y * self.hips_height_ratio,
                delta_src.z * self.leg_length_ratio,
            );
            let mut desired_ankle_canon = dst_rest_pos + scaled_delta;
            // Keep target ankle at least at target's rest ankle clearance above ground.
            let dst_rest_ankle_h = (dst_rest_pos.y - self.dst_ground_y).max(0.0);
            desired_ankle_canon.y = desired_ankle_canon
                .y
                .max(self.dst_ground_y + dst_rest_ankle_h);

            let target_ankle_pos = self.dst_skel.axis.point_from_canonical(desired_ankle_canon);
            let target_ankle_rot = dst_live_world.rotation(dst_f);

            hints.push(FootLockHint {
                side,
                foot_joint: dst_f,
                toe_joint: dst_toe,
                plant_weight,
                ik_weight: plant_weight,
                locked,
                target_ankle_pos,
                target_ankle_rot,
                height_above_ground_m: sole_height_dst,
                horizontal_speed_mps: horiz_speed_mps,
            });
        }

        hints
    }

    /// Retarget an animation clip from any [`ClipSource`] into any [`ClipSink`].
    pub fn retarget_clip_into<C: ClipSource, S: ClipSink>(
        &self,
        source: &C,
        mut sink: S,
    ) -> RetargetedClipOutput<S::Output> {
        let duration = sanitize_f32(source.duration(), 0.0).max(0.0);
        let sample_times = build_sample_times(
            source,
            duration,
            self.config.sample_rate_hz,
            self.config.force_uniform_resample,
        );

        let frame_count = sample_times.len();
        let n_dst = self.dst_skel.len();

        let mut translations: Vec<Vec<Vec3>> = vec![Vec::with_capacity(frame_count); n_dst];
        let mut rotations: Vec<Vec<Quat>> = vec![Vec::with_capacity(frame_count); n_dst];
        let mut scales: Vec<Vec<Vec3>> = vec![Vec::with_capacity(frame_count); n_dst];

        let mut foot_track = if self.config.foot_lock.enabled {
            Some(FootLockTrack {
                times: sample_times.clone(),
                left: Vec::with_capacity(frame_count),
                right: Vec::with_capacity(frame_count),
            })
        } else {
            None
        };

        let mut src_pose_buf = self.src_skel.rest_pose();
        let mut prev_l_canon: Option<Vec3> = None;
        let mut prev_r_canon: Option<Vec3> = None;
        let mut prev_time = sample_times.first().copied().unwrap_or(0.0);
        let mut prev_locked = [false, false];

        let mut first_root_canon: Option<Vec3> = None;
        let mut last_root_canon: Option<Vec3> = None;

        for (frame_idx, &t) in sample_times.iter().enumerate() {
            source.sample_pose(&self.src_skel, t, &mut src_pose_buf);
            let dt = if frame_idx == 0 {
                0.0
            } else {
                (t - prev_time).max(0.0)
            };

            let res = self.retarget_pose_with_foot_state(
                &src_pose_buf,
                prev_l_canon,
                prev_r_canon,
                dt,
                prev_locked,
            );

            // Track source ankles for next frame's finite-difference velocity.
            let src_canon = self
                .src_skel
                .compute_canonical_world_positions(&src_pose_buf);
            prev_l_canon = self
                .src_map
                .get(HumanoidBone::LeftFoot)
                .map(|i| src_canon[i]);
            prev_r_canon = self
                .src_map
                .get(HumanoidBone::RightFoot)
                .map(|i| src_canon[i]);
            prev_time = t;

            // Track target root/hips canonical travel for summary.
            let dst_canon = self.dst_skel.compute_canonical_world_positions(&res.pose);
            let track_joint = self.dst_root.unwrap_or(self.dst_hips);
            let cur_root_pos = dst_canon[track_joint];
            if first_root_canon.is_none() {
                first_root_canon = Some(cur_root_pos);
            }
            last_root_canon = Some(cur_root_pos);

            // Record per-joint channels.
            for j in 0..n_dst {
                let tf = res.pose.locals[j];
                translations[j].push(tf.translation);
                rotations[j].push(tf.rotation);
                scales[j].push(tf.scale);
            }

            // Record foot-lock hints.
            if let Some(ft) = foot_track.as_mut() {
                for hint in &res.foot_hints {
                    match hint.side {
                        FootSide::Left => {
                            prev_locked[0] = hint.locked;
                            ft.left.push(*hint);
                        }
                        FootSide::Right => {
                            prev_locked[1] = hint.locked;
                            ft.right.push(*hint);
                        }
                    }
                }
            }
        }

        // Write into sink, omitting static rest-only tracks to keep output clips lean.
        sink.begin_clip(source.clip_name(), duration, &self.dst_skel);
        for j in 0..n_dst {
            let rest = self.dst_rest_pose.locals[j];
            let tr_changed = translations[j]
                .iter()
                .any(|&v| v.distance_squared(rest.translation) > 1.0e-10);
            if tr_changed {
                sink.push_translation_track(
                    j,
                    sample_times.clone(),
                    std::mem::take(&mut translations[j]),
                );
            }

            let rot_changed = rotations[j]
                .iter()
                .any(|&q| quat_angle_between(q, rest.rotation) > 1.0e-5);
            if rot_changed || self.dst_joint_to_bone.contains_key(&j) {
                sink.push_rotation_track(
                    j,
                    sample_times.clone(),
                    std::mem::take(&mut rotations[j]),
                );
            }

            let sc_changed = scales[j]
                .iter()
                .any(|&s| s.distance_squared(rest.scale) > 1.0e-10);
            if sc_changed {
                sink.push_scale_track(j, sample_times.clone(), std::mem::take(&mut scales[j]));
            }
        }

        if self.config.preserve_source_curves {
            for curve in source.scalar_curves() {
                sink.push_scalar_curve(curve);
            }
        }

        if let Some(ref ft) = foot_track {
            if self.config.foot_lock.emit_scalar_curves && !ft.left.is_empty() {
                let (l_curve, r_curve) = ft.to_plant_curves();
                sink.push_scalar_curve(l_curve);
                if !ft.right.is_empty() {
                    sink.push_scalar_curve(r_curve);
                }
            }
        }

        let total_tr = match (first_root_canon, last_root_canon) {
            (Some(a), Some(b)) => sanitize_vec3(b - a, Vec3::ZERO),
            _ => Vec3::ZERO,
        };
        let horiz_dist = Vec3::new(total_tr.x, 0.0, total_tr.z).length();
        let avg_speed = if duration > 1.0e-5 {
            horiz_dist / duration
        } else {
            0.0
        };

        RetargetedClipOutput {
            clip: sink.finish(),
            foot_locks: foot_track,
            root_motion: RootMotionSummary {
                total_translation_canonical: total_tr,
                average_horizontal_speed_mps: avg_speed,
                leg_length_ratio: self.leg_length_ratio,
                hips_height_ratio: self.hips_height_ratio,
            },
            frame_count,
        }
    }

    /// Convenience wrapper retargeting any [`ClipSource`] into a [`RigClip`].
    pub fn retarget_clip<C: ClipSource>(&self, source: &C) -> RetargetedClipOutput<RigClip> {
        self.retarget_clip_into(source, RigClipBuilder::new())
    }
}

/// Extract an `aether-ik`-compatible [`FootIkRigDescriptor`] from any mapped humanoid skeleton.
pub fn build_foot_ik_descriptor(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
) -> Option<FootIkRigDescriptor> {
    let pelvis_joint = mapping.get(HumanoidBone::Hips)?;
    let canon_pos = skeleton.compute_canonical_world_positions(&skeleton.rest_pose());
    let ground_y = measure_ground_y(mapping, &canon_pos);
    let pole_model = skeleton
        .axis
        .point_from_canonical(Vec3::Z)
        .normalize_or(Vec3::Z);

    let mut legs = Vec::new();
    for (side, hip_b, knee_b, ankle_b, toe_b) in [
        (
            FootSide::Left,
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
            HumanoidBone::LeftToes,
        ),
        (
            FootSide::Right,
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
            HumanoidBone::RightToes,
        ),
    ] {
        let (Some(hip_joint), Some(knee_joint), Some(ankle_joint)) = (
            mapping.get(hip_b),
            mapping.get(knee_b),
            mapping.get(ankle_b),
        ) else {
            continue;
        };
        let toe_joint = mapping.get(toe_b);
        let ankle_height_m = (canon_pos[ankle_joint].y - ground_y).max(0.0);
        let foot_length_m = toe_joint.map_or(0.22, |t| {
            let d = canon_pos[t] - canon_pos[ankle_joint];
            Vec3::new(d.x, 0.0, d.z).length().max(0.08) * 1.35
        });
        legs.push(FootIkLimbDescriptor {
            side,
            hip_joint,
            knee_joint,
            ankle_joint,
            toe_joint,
            ankle_height_m,
            foot_length_m,
            pole_direction_model: pole_model,
        });
    }

    if legs.is_empty() {
        return None;
    }

    Some(FootIkRigDescriptor { pelvis_joint, legs })
}

/// Automatically infer [`TwistBoneConfig`] rules from mapped canonical `*Twist` bones.
pub fn infer_twist_rules(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    distal_weight: f32,
    proximal_weight: f32,
) -> Vec<TwistBoneConfig> {
    let mut rules = Vec::new();
    let specs = [
        // Distal-follow twist bones (forearm & calf follow hand/foot axial twist)
        (
            HumanoidBone::LeftLowerArmTwist,
            HumanoidBone::LeftLowerArm,
            HumanoidBone::LeftHand,
            TwistMode::DistalFollow,
            distal_weight,
        ),
        (
            HumanoidBone::RightLowerArmTwist,
            HumanoidBone::RightLowerArm,
            HumanoidBone::RightHand,
            TwistMode::DistalFollow,
            distal_weight,
        ),
        (
            HumanoidBone::LeftLowerLegTwist,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
            TwistMode::DistalFollow,
            distal_weight,
        ),
        (
            HumanoidBone::RightLowerLegTwist,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
            TwistMode::DistalFollow,
            distal_weight,
        ),
        // Proximal-counter twist bones (upper arm & thigh counter-twist deltoid/hip roll)
        (
            HumanoidBone::LeftUpperArmTwist,
            HumanoidBone::LeftUpperArm,
            HumanoidBone::LeftLowerArm,
            TwistMode::ProximalCounter,
            proximal_weight,
        ),
        (
            HumanoidBone::RightUpperArmTwist,
            HumanoidBone::RightUpperArm,
            HumanoidBone::RightLowerArm,
            TwistMode::ProximalCounter,
            proximal_weight,
        ),
        (
            HumanoidBone::LeftUpperLegTwist,
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            TwistMode::ProximalCounter,
            proximal_weight,
        ),
        (
            HumanoidBone::RightUpperLegTwist,
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            TwistMode::ProximalCounter,
            proximal_weight,
        ),
    ];

    let rest = skeleton.rest_pose();
    for (twist_b, parent_b, child_b, mode, weight) in specs {
        let (Some(twist_joint), Some(parent_joint), Some(child_joint)) = (
            mapping.get(twist_b),
            mapping.get(parent_b),
            mapping.get(child_b),
        ) else {
            continue;
        };

        // Compute unit bone axis along `parent_joint -> child_joint` in `parent_joint`'s local frame.
        let axis = rest.locals[child_joint]
            .translation
            .try_normalize()
            .unwrap_or(Vec3::Y);

        let driver_joint = match mode {
            TwistMode::DistalFollow => child_joint,
            TwistMode::ProximalCounter => parent_joint,
        };

        rules.push(TwistBoneConfig {
            twist_joint,
            driver_joint,
            local_twist_axis: axis,
            weight,
            mode,
        });
    }

    rules
}

fn compute_intermediate_chain_shares(
    skeleton: &RigSkeleton,
    mapping: &HumanoidMapping,
    config: &RetargetConfig,
) -> BTreeMap<usize, (usize, f32)> {
    let mut shares = BTreeMap::new();
    let spine_cfg = config.chain_config(HumanoidChain::Spine);
    if !spine_cfg.enabled || spine_cfg.rotation_mode != ChainRotationMode::DistributedIntermediate {
        return shares;
    }

    let spine_pairs = [
        (HumanoidBone::Hips, HumanoidBone::Spine),
        (HumanoidBone::Spine, HumanoidBone::Chest),
        (HumanoidBone::Chest, HumanoidBone::UpperChest),
    ];

    let mapped_set: Vec<bool> = (0..skeleton.len())
        .map(|i| mapping.bone_for_joint(i).is_some())
        .collect();

    for (a_b, d_b) in spine_pairs {
        let (Some(a), Some(d)) = (mapping.get(a_b), mapping.get(d_b)) else {
            continue;
        };
        let Some(chain) = skeleton.chain_between(a, d) else {
            continue;
        };
        let middle: Vec<usize> = chain[1..chain.len() - 1]
            .iter()
            .copied()
            .filter(|&idx| !mapped_set[idx])
            .collect();
        let count = middle.len();
        if count > 0 {
            for (k, &u) in middle.iter().enumerate() {
                let frac = (k + 1) as f32 / (count + 1) as f32;
                shares.insert(u, (d, frac));
            }
        }
    }

    shares
}

fn apply_joint_limit_to_local(
    skeleton: &RigSkeleton,
    joint_idx: usize,
    rest_local: Quat,
    proposed_local: Quat,
    limit: &JointLimit,
) -> Quat {
    let r0 = sanitize_quat(rest_local);
    let q = sanitize_quat(proposed_local);
    let delta = sanitize_quat(r0.conjugate() * q);

    // Estimate bone's primary twist axis from its first child's local translation, or +Y fallback.
    let twist_axis = skeleton
        .children(joint_idx)
        .first()
        .and_then(|&c| skeleton.joints[c].rest.translation.try_normalize())
        .unwrap_or(Vec3::Y);

    let clamped_delta = clamp_swing_twist(
        delta,
        twist_axis,
        limit.max_swing_deg.to_radians(),
        limit.min_twist_deg.to_radians(),
        limit.max_twist_deg.to_radians(),
    );
    sanitize_quat(r0 * clamped_delta)
}

fn scale_hips_delta(
    delta: Vec3,
    mode: TranslationRetargetMode,
    leg_scale: f32,
    hips_scale: f32,
) -> Vec3 {
    match mode {
        TranslationRetargetMode::RestOnly => Vec3::ZERO,
        TranslationRetargetMode::ScaledLegAndHips => Vec3::new(
            delta.x * leg_scale,
            delta.y * hips_scale,
            delta.z * leg_scale,
        ),
        TranslationRetargetMode::ScaledByHipsHeight => delta * hips_scale,
        TranslationRetargetMode::ScaledByLegLength => delta * leg_scale,
        TranslationRetargetMode::AbsoluteOffset => delta,
    }
}

/// Measure average anatomical leg length (`|UpperLeg - LowerLeg| + |LowerLeg - Foot|`) in canonical space.
pub fn measure_leg_length(mapping: &HumanoidMapping, canon_pos: &[Vec3]) -> f32 {
    let mut sum = 0.0f32;
    let mut count = 0u32;
    for (u_b, l_b, f_b) in [
        (
            HumanoidBone::LeftUpperLeg,
            HumanoidBone::LeftLowerLeg,
            HumanoidBone::LeftFoot,
        ),
        (
            HumanoidBone::RightUpperLeg,
            HumanoidBone::RightLowerLeg,
            HumanoidBone::RightFoot,
        ),
    ] {
        if let (Some(u), Some(l), Some(f)) = (mapping.get(u_b), mapping.get(l_b), mapping.get(f_b))
        {
            let d = canon_pos[u].distance(canon_pos[l]) + canon_pos[l].distance(canon_pos[f]);
            if d.is_finite() && d > 1.0e-3 {
                sum += d;
                count += 1;
            }
        }
    }
    if count > 0 {
        return sum / count as f32;
    }
    // Fallback: vertical distance from Hips to lowest joint.
    let ground = measure_ground_y(mapping, canon_pos);
    if let Some(h) = mapping.get(HumanoidBone::Hips) {
        let fallback = (canon_pos[h].y - ground).abs();
        if fallback > 1.0e-3 {
            return fallback;
        }
    }
    0.88
}

/// Measure reference ground plane Y in canonical space (lowest of feet, toes, or root).
pub fn measure_ground_y(mapping: &HumanoidMapping, canon_pos: &[Vec3]) -> f32 {
    let mut lo = f32::INFINITY;
    for b in [
        HumanoidBone::LeftToes,
        HumanoidBone::RightToes,
        HumanoidBone::LeftFoot,
        HumanoidBone::RightFoot,
        HumanoidBone::Root,
    ] {
        if let Some(i) = mapping.get(b) {
            let y = canon_pos[i].y;
            if y.is_finite() {
                lo = lo.min(y);
            }
        }
    }
    if lo.is_finite() {
        lo
    } else {
        canon_pos
            .iter()
            .map(|p| p.y)
            .filter(|y| y.is_finite())
            .fold(0.0f32, f32::min)
    }
}

fn build_sample_times<C: ClipSource>(
    source: &C,
    duration: f32,
    sample_rate_hz: f32,
    force_uniform: bool,
) -> Vec<f32> {
    if !force_uniform {
        if let Some(times) = source.keyframe_times() {
            if !times.is_empty() {
                return times;
            }
        }
    }
    if duration <= 1.0e-5 {
        return vec![0.0];
    }
    let hz = sanitize_f32(sample_rate_hz, 60.0).clamp(1.0, 240.0);
    let steps = (duration * hz).ceil().max(1.0) as usize;
    let mut times = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = (i as f32 / steps as f32) * duration;
        times.push(t);
    }
    times
}

/// Smooth inverse ramp: returns `1.0` when `x <= low`, `0.0` when `x >= high`, C1 smoothstep between.
#[inline]
fn inverse_smoothstep(low: f32, high: f32, x: f32) -> f32 {
    if x <= low {
        return 1.0;
    }
    let span = high - low;
    if span <= EPS_LEN_SQ || x >= high {
        return 0.0;
    }
    let u = ((x - low) / span).clamp(0.0, 1.0);
    1.0 - (u * u * (3.0 - 2.0 * u))
}
