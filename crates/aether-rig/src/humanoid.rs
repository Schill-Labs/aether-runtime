//! Canonical Aether humanoid skeleton standard (65 bones: 15 required + 50 optional).
//!
//! Aligned with VRM 1.0 (`VRMC_vrm-1.0`), Unity Humanoid/Mecanim, Godot 4
//! `SkeletonProfileHumanoid`, Unreal Engine 5 Mannequin (Manny/Quinn), and Mixamo 52/65 rigs:
//! - **15 required core bones**: `Hips`, `Spine`, `Head`, and both arms (`UpperArm`,
//!   `LowerArm`, `Hand`) and legs (`UpperLeg`, `LowerLeg`, `Foot`).
//! - **12 optional body/face bones**: `Root`, `Chest`, `UpperChest`, `Neck`, `UpperNeck`,
//!   `LeftShoulder`/`RightShoulder` (clavicles), `LeftToes`/`RightToes`, `Jaw`, `LeftEye`, `RightEye`.
//! - **8 optional twist/roll bones**: upper/lower arm & upper/lower leg twist bones for L/R.
//! - **30 optional finger phalanges**: 5 fingers × 3 phalanges (`Proximal`, `Intermediate`,
//!   `Distal`) × 2 hands.
//!
//! Hierarchy validation uses **ancestor-descendant** checks rather than direct-parent-only checks,
//! so intervening bones (e.g. UE5's 5-bone spine `spine_01..05` or finger metacarpals) are
//! first-class valid citizens.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Anatomical side of a canonical humanoid bone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoneSide {
    Center,
    Left,
    Right,
}

/// Functional anatomical chain used for per-chain retargeting overrides and validation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanoidChain {
    Root,
    Hips,
    Spine,
    NeckHead,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    LeftHandFingers,
    RightHandFingers,
    Face,
}

impl HumanoidChain {
    pub const ALL: [Self; 11] = [
        Self::Root,
        Self::Hips,
        Self::Spine,
        Self::NeckHead,
        Self::LeftArm,
        Self::RightArm,
        Self::LeftLeg,
        Self::RightLeg,
        Self::LeftHandFingers,
        Self::RightHandFingers,
        Self::Face,
    ];
}

/// Rotational joint limit expressed in degrees around a canonical bone's rest frame.
///
/// Supports both swing-cone + axial twist limits (used by quaternion retarget clamping and
/// deformation safety) and per-axis Euler bounds `[min_deg, max_deg]` for authoring/inspection.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointLimit {
    /// Maximum cone swing half-angle away from rest direction (degrees, `0..=180`).
    pub max_swing_deg: f32,
    /// Minimum axial twist angle around bone longitudinal axis (degrees, `-180..=180`).
    pub min_twist_deg: f32,
    /// Maximum axial twist angle around bone longitudinal axis (degrees, `-180..=180`).
    pub max_twist_deg: f32,
    /// Optional per-axis local Euler lower bounds `[x, y, z]` in degrees (`-180..=180`).
    pub min_euler_deg: [f32; 3],
    /// Optional per-axis local Euler upper bounds `[x, y, z]` in degrees (`-180..=180`).
    pub max_euler_deg: [f32; 3],
}

impl JointLimit {
    pub const fn new(
        max_swing_deg: f32,
        min_twist_deg: f32,
        max_twist_deg: f32,
        min_euler_deg: [f32; 3],
        max_euler_deg: [f32; 3],
    ) -> Self {
        Self {
            max_swing_deg,
            min_twist_deg,
            max_twist_deg,
            min_euler_deg,
            max_euler_deg,
        }
    }

    /// True if all limit bounds are finite, ordered (`min <= max`), and within `[-180, 180]`.
    pub fn is_valid(&self) -> bool {
        if !self.max_swing_deg.is_finite()
            || !self.min_twist_deg.is_finite()
            || !self.max_twist_deg.is_finite()
        {
            return false;
        }
        if !(0.0..=180.0).contains(&self.max_swing_deg) {
            return false;
        }
        if self.min_twist_deg < -180.0
            || self.max_twist_deg > 180.0
            || self.min_twist_deg > self.max_twist_deg
        {
            return false;
        }
        for i in 0..3 {
            let lo = self.min_euler_deg[i];
            let hi = self.max_euler_deg[i];
            if !lo.is_finite() || !hi.is_finite() || lo < -180.0 || hi > 180.0 || lo > hi {
                return false;
            }
        }
        true
    }
}

/// Canonical Aether humanoid bone identifiers (65 total: 15 required, 50 optional).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanoidBone {
    // --- Optional ground/scene root ---
    Root,

    // --- Core torso & head ---
    Hips,
    Spine,
    Chest,
    UpperChest,
    Neck,
    UpperNeck,
    Head,

    // --- Optional face ---
    Jaw,
    LeftEye,
    RightEye,

    // --- Left arm ---
    LeftShoulder,
    LeftUpperArm,
    LeftUpperArmTwist,
    LeftLowerArm,
    LeftLowerArmTwist,
    LeftHand,

    // --- Right arm ---
    RightShoulder,
    RightUpperArm,
    RightUpperArmTwist,
    RightLowerArm,
    RightLowerArmTwist,
    RightHand,

    // --- Left leg ---
    LeftUpperLeg,
    LeftUpperLegTwist,
    LeftLowerLeg,
    LeftLowerLegTwist,
    LeftFoot,
    LeftToes,

    // --- Right leg ---
    RightUpperLeg,
    RightUpperLegTwist,
    RightLowerLeg,
    RightLowerLegTwist,
    RightFoot,
    RightToes,

    // --- Left hand fingers (15 phalanges) ---
    LeftThumbProximal,
    LeftThumbIntermediate,
    LeftThumbDistal,
    LeftIndexProximal,
    LeftIndexIntermediate,
    LeftIndexDistal,
    LeftMiddleProximal,
    LeftMiddleIntermediate,
    LeftMiddleDistal,
    LeftRingProximal,
    LeftRingIntermediate,
    LeftRingDistal,
    LeftLittleProximal,
    LeftLittleIntermediate,
    LeftLittleDistal,

    // --- Right hand fingers (15 phalanges) ---
    RightThumbProximal,
    RightThumbIntermediate,
    RightThumbDistal,
    RightIndexProximal,
    RightIndexIntermediate,
    RightIndexDistal,
    RightMiddleProximal,
    RightMiddleIntermediate,
    RightMiddleDistal,
    RightRingProximal,
    RightRingIntermediate,
    RightRingDistal,
    RightLittleProximal,
    RightLittleIntermediate,
    RightLittleDistal,
}

impl HumanoidBone {
    /// All 65 canonical bones in topological parent-before-child order.
    pub const ALL: [Self; 65] = [
        Self::Root,
        Self::Hips,
        Self::Spine,
        Self::Chest,
        Self::UpperChest,
        Self::Neck,
        Self::UpperNeck,
        Self::Head,
        Self::Jaw,
        Self::LeftEye,
        Self::RightEye,
        Self::LeftShoulder,
        Self::LeftUpperArm,
        Self::LeftUpperArmTwist,
        Self::LeftLowerArm,
        Self::LeftLowerArmTwist,
        Self::LeftHand,
        Self::RightShoulder,
        Self::RightUpperArm,
        Self::RightUpperArmTwist,
        Self::RightLowerArm,
        Self::RightLowerArmTwist,
        Self::RightHand,
        Self::LeftUpperLeg,
        Self::LeftUpperLegTwist,
        Self::LeftLowerLeg,
        Self::LeftLowerLegTwist,
        Self::LeftFoot,
        Self::LeftToes,
        Self::RightUpperLeg,
        Self::RightUpperLegTwist,
        Self::RightLowerLeg,
        Self::RightLowerLegTwist,
        Self::RightFoot,
        Self::RightToes,
        Self::LeftThumbProximal,
        Self::LeftThumbIntermediate,
        Self::LeftThumbDistal,
        Self::LeftIndexProximal,
        Self::LeftIndexIntermediate,
        Self::LeftIndexDistal,
        Self::LeftMiddleProximal,
        Self::LeftMiddleIntermediate,
        Self::LeftMiddleDistal,
        Self::LeftRingProximal,
        Self::LeftRingIntermediate,
        Self::LeftRingDistal,
        Self::LeftLittleProximal,
        Self::LeftLittleIntermediate,
        Self::LeftLittleDistal,
        Self::RightThumbProximal,
        Self::RightThumbIntermediate,
        Self::RightThumbDistal,
        Self::RightIndexProximal,
        Self::RightIndexIntermediate,
        Self::RightIndexDistal,
        Self::RightMiddleProximal,
        Self::RightMiddleIntermediate,
        Self::RightMiddleDistal,
        Self::RightRingProximal,
        Self::RightRingIntermediate,
        Self::RightRingDistal,
        Self::RightLittleProximal,
        Self::RightLittleIntermediate,
        Self::RightLittleDistal,
    ];

    /// The 15 required core humanoid bones (matching VRM 1.0 and Unity Humanoid minimums).
    pub const REQUIRED: [Self; 15] = [
        Self::Hips,
        Self::Spine,
        Self::Head,
        Self::LeftUpperArm,
        Self::LeftLowerArm,
        Self::LeftHand,
        Self::RightUpperArm,
        Self::RightLowerArm,
        Self::RightHand,
        Self::LeftUpperLeg,
        Self::LeftLowerLeg,
        Self::LeftFoot,
        Self::RightUpperLeg,
        Self::RightLowerLeg,
        Self::RightFoot,
    ];

    /// The 8 optional deformation twist/roll bones.
    pub const TWIST_BONES: [Self; 8] = [
        Self::LeftUpperArmTwist,
        Self::LeftLowerArmTwist,
        Self::RightUpperArmTwist,
        Self::RightLowerArmTwist,
        Self::LeftUpperLegTwist,
        Self::LeftLowerLegTwist,
        Self::RightUpperLegTwist,
        Self::RightLowerLegTwist,
    ];

    /// True if this bone is mandatory for a valid Aether humanoid skeleton.
    #[inline]
    pub const fn is_required(self) -> bool {
        matches!(
            self,
            Self::Hips
                | Self::Spine
                | Self::Head
                | Self::LeftUpperArm
                | Self::LeftLowerArm
                | Self::LeftHand
                | Self::RightUpperArm
                | Self::RightLowerArm
                | Self::RightHand
                | Self::LeftUpperLeg
                | Self::LeftLowerLeg
                | Self::LeftFoot
                | Self::RightUpperLeg
                | Self::RightLowerLeg
                | Self::RightFoot
        )
    }

    /// True if this bone is a finger phalanx.
    #[inline]
    pub const fn is_finger(self) -> bool {
        matches!(
            self.chain(),
            HumanoidChain::LeftHandFingers | HumanoidChain::RightHandFingers
        )
    }

    /// True if this bone is a limb twist/roll deformation helper.
    #[inline]
    pub const fn is_twist(self) -> bool {
        matches!(
            self,
            Self::LeftUpperArmTwist
                | Self::LeftLowerArmTwist
                | Self::RightUpperArmTwist
                | Self::RightLowerArmTwist
                | Self::LeftUpperLegTwist
                | Self::LeftLowerLegTwist
                | Self::RightUpperLegTwist
                | Self::RightLowerLegTwist
        )
    }

    /// Anatomical side (`Center`, `Left`, or `Right`).
    #[inline]
    pub const fn side(self) -> BoneSide {
        match self {
            Self::Root
            | Self::Hips
            | Self::Spine
            | Self::Chest
            | Self::UpperChest
            | Self::Neck
            | Self::UpperNeck
            | Self::Head
            | Self::Jaw => BoneSide::Center,

            Self::LeftEye
            | Self::LeftShoulder
            | Self::LeftUpperArm
            | Self::LeftUpperArmTwist
            | Self::LeftLowerArm
            | Self::LeftLowerArmTwist
            | Self::LeftHand
            | Self::LeftUpperLeg
            | Self::LeftUpperLegTwist
            | Self::LeftLowerLeg
            | Self::LeftLowerLegTwist
            | Self::LeftFoot
            | Self::LeftToes
            | Self::LeftThumbProximal
            | Self::LeftThumbIntermediate
            | Self::LeftThumbDistal
            | Self::LeftIndexProximal
            | Self::LeftIndexIntermediate
            | Self::LeftIndexDistal
            | Self::LeftMiddleProximal
            | Self::LeftMiddleIntermediate
            | Self::LeftMiddleDistal
            | Self::LeftRingProximal
            | Self::LeftRingIntermediate
            | Self::LeftRingDistal
            | Self::LeftLittleProximal
            | Self::LeftLittleIntermediate
            | Self::LeftLittleDistal => BoneSide::Left,

            Self::RightEye
            | Self::RightShoulder
            | Self::RightUpperArm
            | Self::RightUpperArmTwist
            | Self::RightLowerArm
            | Self::RightLowerArmTwist
            | Self::RightHand
            | Self::RightUpperLeg
            | Self::RightUpperLegTwist
            | Self::RightLowerLeg
            | Self::RightLowerLegTwist
            | Self::RightFoot
            | Self::RightToes
            | Self::RightThumbProximal
            | Self::RightThumbIntermediate
            | Self::RightThumbDistal
            | Self::RightIndexProximal
            | Self::RightIndexIntermediate
            | Self::RightIndexDistal
            | Self::RightMiddleProximal
            | Self::RightMiddleIntermediate
            | Self::RightMiddleDistal
            | Self::RightRingProximal
            | Self::RightRingIntermediate
            | Self::RightRingDistal
            | Self::RightLittleProximal
            | Self::RightLittleIntermediate
            | Self::RightLittleDistal => BoneSide::Right,
        }
    }

    /// Return the mirrored bone (`Left* <-> Right*`, `Center -> self`).
    #[inline]
    pub const fn mirror(self) -> Self {
        match self {
            Self::LeftEye => Self::RightEye,
            Self::RightEye => Self::LeftEye,
            Self::LeftShoulder => Self::RightShoulder,
            Self::RightShoulder => Self::LeftShoulder,
            Self::LeftUpperArm => Self::RightUpperArm,
            Self::RightUpperArm => Self::LeftUpperArm,
            Self::LeftUpperArmTwist => Self::RightUpperArmTwist,
            Self::RightUpperArmTwist => Self::LeftUpperArmTwist,
            Self::LeftLowerArm => Self::RightLowerArm,
            Self::RightLowerArm => Self::LeftLowerArm,
            Self::LeftLowerArmTwist => Self::RightLowerArmTwist,
            Self::RightLowerArmTwist => Self::LeftLowerArmTwist,
            Self::LeftHand => Self::RightHand,
            Self::RightHand => Self::LeftHand,
            Self::LeftUpperLeg => Self::RightUpperLeg,
            Self::RightUpperLeg => Self::LeftUpperLeg,
            Self::LeftUpperLegTwist => Self::RightUpperLegTwist,
            Self::RightUpperLegTwist => Self::LeftUpperLegTwist,
            Self::LeftLowerLeg => Self::RightLowerLeg,
            Self::RightLowerLeg => Self::LeftLowerLeg,
            Self::LeftLowerLegTwist => Self::RightLowerLegTwist,
            Self::RightLowerLegTwist => Self::LeftLowerLegTwist,
            Self::LeftFoot => Self::RightFoot,
            Self::RightFoot => Self::LeftFoot,
            Self::LeftToes => Self::RightToes,
            Self::RightToes => Self::LeftToes,
            Self::LeftThumbProximal => Self::RightThumbProximal,
            Self::RightThumbProximal => Self::LeftThumbProximal,
            Self::LeftThumbIntermediate => Self::RightThumbIntermediate,
            Self::RightThumbIntermediate => Self::LeftThumbIntermediate,
            Self::LeftThumbDistal => Self::RightThumbDistal,
            Self::RightThumbDistal => Self::LeftThumbDistal,
            Self::LeftIndexProximal => Self::RightIndexProximal,
            Self::RightIndexProximal => Self::LeftIndexProximal,
            Self::LeftIndexIntermediate => Self::RightIndexIntermediate,
            Self::RightIndexIntermediate => Self::LeftIndexIntermediate,
            Self::LeftIndexDistal => Self::RightIndexDistal,
            Self::RightIndexDistal => Self::LeftIndexDistal,
            Self::LeftMiddleProximal => Self::RightMiddleProximal,
            Self::RightMiddleProximal => Self::LeftMiddleProximal,
            Self::LeftMiddleIntermediate => Self::RightMiddleIntermediate,
            Self::RightMiddleIntermediate => Self::LeftMiddleIntermediate,
            Self::LeftMiddleDistal => Self::RightMiddleDistal,
            Self::RightMiddleDistal => Self::LeftMiddleDistal,
            Self::LeftRingProximal => Self::RightRingProximal,
            Self::RightRingProximal => Self::LeftRingProximal,
            Self::LeftRingIntermediate => Self::RightRingIntermediate,
            Self::RightRingIntermediate => Self::LeftRingIntermediate,
            Self::LeftRingDistal => Self::RightRingDistal,
            Self::RightRingDistal => Self::LeftRingDistal,
            Self::LeftLittleProximal => Self::RightLittleProximal,
            Self::RightLittleProximal => Self::LeftLittleProximal,
            Self::LeftLittleIntermediate => Self::RightLittleIntermediate,
            Self::RightLittleIntermediate => Self::LeftLittleIntermediate,
            Self::LeftLittleDistal => Self::RightLittleDistal,
            Self::RightLittleDistal => Self::LeftLittleDistal,
            other => other,
        }
    }

    /// Functional chain membership.
    #[inline]
    pub const fn chain(self) -> HumanoidChain {
        match self {
            Self::Root => HumanoidChain::Root,
            Self::Hips => HumanoidChain::Hips,
            Self::Spine | Self::Chest | Self::UpperChest => HumanoidChain::Spine,
            Self::Neck | Self::UpperNeck | Self::Head => HumanoidChain::NeckHead,
            Self::Jaw | Self::LeftEye | Self::RightEye => HumanoidChain::Face,
            Self::LeftShoulder
            | Self::LeftUpperArm
            | Self::LeftUpperArmTwist
            | Self::LeftLowerArm
            | Self::LeftLowerArmTwist
            | Self::LeftHand => HumanoidChain::LeftArm,
            Self::RightShoulder
            | Self::RightUpperArm
            | Self::RightUpperArmTwist
            | Self::RightLowerArm
            | Self::RightLowerArmTwist
            | Self::RightHand => HumanoidChain::RightArm,
            Self::LeftUpperLeg
            | Self::LeftUpperLegTwist
            | Self::LeftLowerLeg
            | Self::LeftLowerLegTwist
            | Self::LeftFoot
            | Self::LeftToes => HumanoidChain::LeftLeg,
            Self::RightUpperLeg
            | Self::RightUpperLegTwist
            | Self::RightLowerLeg
            | Self::RightLowerLegTwist
            | Self::RightFoot
            | Self::RightToes => HumanoidChain::RightLeg,
            Self::LeftThumbProximal
            | Self::LeftThumbIntermediate
            | Self::LeftThumbDistal
            | Self::LeftIndexProximal
            | Self::LeftIndexIntermediate
            | Self::LeftIndexDistal
            | Self::LeftMiddleProximal
            | Self::LeftMiddleIntermediate
            | Self::LeftMiddleDistal
            | Self::LeftRingProximal
            | Self::LeftRingIntermediate
            | Self::LeftRingDistal
            | Self::LeftLittleProximal
            | Self::LeftLittleIntermediate
            | Self::LeftLittleDistal => HumanoidChain::LeftHandFingers,
            Self::RightThumbProximal
            | Self::RightThumbIntermediate
            | Self::RightThumbDistal
            | Self::RightIndexProximal
            | Self::RightIndexIntermediate
            | Self::RightIndexDistal
            | Self::RightMiddleProximal
            | Self::RightMiddleIntermediate
            | Self::RightMiddleDistal
            | Self::RightRingProximal
            | Self::RightRingIntermediate
            | Self::RightRingDistal
            | Self::RightLittleProximal
            | Self::RightLittleIntermediate
            | Self::RightLittleDistal => HumanoidChain::RightHandFingers,
        }
    }

    /// Canonical parent in the full 65-bone standard tree.
    ///
    /// When an optional intermediate bone is absent from a rig, walk `canonical_parent()`
    /// upward to find the nearest mapped ancestor.
    #[inline]
    pub const fn canonical_parent(self) -> Option<Self> {
        match self {
            Self::Root => None,
            Self::Hips => Some(Self::Root),
            Self::Spine => Some(Self::Hips),
            Self::Chest => Some(Self::Spine),
            Self::UpperChest => Some(Self::Chest),
            Self::Neck => Some(Self::UpperChest),
            Self::UpperNeck => Some(Self::Neck),
            Self::Head => Some(Self::UpperNeck),
            Self::Jaw | Self::LeftEye | Self::RightEye => Some(Self::Head),

            Self::LeftShoulder => Some(Self::UpperChest),
            Self::LeftUpperArm => Some(Self::LeftShoulder),
            Self::LeftUpperArmTwist => Some(Self::LeftUpperArm),
            Self::LeftLowerArm => Some(Self::LeftUpperArm),
            Self::LeftLowerArmTwist => Some(Self::LeftLowerArm),
            Self::LeftHand => Some(Self::LeftLowerArm),

            Self::RightShoulder => Some(Self::UpperChest),
            Self::RightUpperArm => Some(Self::RightShoulder),
            Self::RightUpperArmTwist => Some(Self::RightUpperArm),
            Self::RightLowerArm => Some(Self::RightUpperArm),
            Self::RightLowerArmTwist => Some(Self::RightLowerArm),
            Self::RightHand => Some(Self::RightLowerArm),

            Self::LeftUpperLeg => Some(Self::Hips),
            Self::LeftUpperLegTwist => Some(Self::LeftUpperLeg),
            Self::LeftLowerLeg => Some(Self::LeftUpperLeg),
            Self::LeftLowerLegTwist => Some(Self::LeftLowerLeg),
            Self::LeftFoot => Some(Self::LeftLowerLeg),
            Self::LeftToes => Some(Self::LeftFoot),

            Self::RightUpperLeg => Some(Self::Hips),
            Self::RightUpperLegTwist => Some(Self::RightUpperLeg),
            Self::RightLowerLeg => Some(Self::RightUpperLeg),
            Self::RightLowerLegTwist => Some(Self::RightLowerLeg),
            Self::RightFoot => Some(Self::RightLowerLeg),
            Self::RightToes => Some(Self::RightFoot),

            Self::LeftThumbProximal
            | Self::LeftIndexProximal
            | Self::LeftMiddleProximal
            | Self::LeftRingProximal
            | Self::LeftLittleProximal => Some(Self::LeftHand),
            Self::LeftThumbIntermediate => Some(Self::LeftThumbProximal),
            Self::LeftThumbDistal => Some(Self::LeftThumbIntermediate),
            Self::LeftIndexIntermediate => Some(Self::LeftIndexProximal),
            Self::LeftIndexDistal => Some(Self::LeftIndexIntermediate),
            Self::LeftMiddleIntermediate => Some(Self::LeftMiddleProximal),
            Self::LeftMiddleDistal => Some(Self::LeftMiddleIntermediate),
            Self::LeftRingIntermediate => Some(Self::LeftRingProximal),
            Self::LeftRingDistal => Some(Self::LeftRingIntermediate),
            Self::LeftLittleIntermediate => Some(Self::LeftLittleProximal),
            Self::LeftLittleDistal => Some(Self::LeftLittleIntermediate),

            Self::RightThumbProximal
            | Self::RightIndexProximal
            | Self::RightMiddleProximal
            | Self::RightRingProximal
            | Self::RightLittleProximal => Some(Self::RightHand),
            Self::RightThumbIntermediate => Some(Self::RightThumbProximal),
            Self::RightThumbDistal => Some(Self::RightThumbIntermediate),
            Self::RightIndexIntermediate => Some(Self::RightIndexProximal),
            Self::RightIndexDistal => Some(Self::RightIndexIntermediate),
            Self::RightMiddleIntermediate => Some(Self::RightMiddleProximal),
            Self::RightMiddleDistal => Some(Self::RightMiddleIntermediate),
            Self::RightRingIntermediate => Some(Self::RightRingProximal),
            Self::RightRingDistal => Some(Self::RightRingIntermediate),
            Self::RightLittleIntermediate => Some(Self::RightLittleProximal),
            Self::RightLittleDistal => Some(Self::RightLittleIntermediate),
        }
    }

    /// Stable canonical snake_case bone name used in Aether rig profiles and diagnostics.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::Root => "root",
            Self::Hips => "hips",
            Self::Spine => "spine",
            Self::Chest => "chest",
            Self::UpperChest => "upper_chest",
            Self::Neck => "neck",
            Self::UpperNeck => "upper_neck",
            Self::Head => "head",
            Self::Jaw => "jaw",
            Self::LeftEye => "left_eye",
            Self::RightEye => "right_eye",
            Self::LeftShoulder => "left_shoulder",
            Self::LeftUpperArm => "left_upper_arm",
            Self::LeftUpperArmTwist => "left_upper_arm_twist",
            Self::LeftLowerArm => "left_lower_arm",
            Self::LeftLowerArmTwist => "left_lower_arm_twist",
            Self::LeftHand => "left_hand",
            Self::RightShoulder => "right_shoulder",
            Self::RightUpperArm => "right_upper_arm",
            Self::RightUpperArmTwist => "right_upper_arm_twist",
            Self::RightLowerArm => "right_lower_arm",
            Self::RightLowerArmTwist => "right_lower_arm_twist",
            Self::RightHand => "right_hand",
            Self::LeftUpperLeg => "left_upper_leg",
            Self::LeftUpperLegTwist => "left_upper_leg_twist",
            Self::LeftLowerLeg => "left_lower_leg",
            Self::LeftLowerLegTwist => "left_lower_leg_twist",
            Self::LeftFoot => "left_foot",
            Self::LeftToes => "left_toes",
            Self::RightUpperLeg => "right_upper_leg",
            Self::RightUpperLegTwist => "right_upper_leg_twist",
            Self::RightLowerLeg => "right_lower_leg",
            Self::RightLowerLegTwist => "right_lower_leg_twist",
            Self::RightFoot => "right_foot",
            Self::RightToes => "right_toes",
            Self::LeftThumbProximal => "left_thumb_proximal",
            Self::LeftThumbIntermediate => "left_thumb_intermediate",
            Self::LeftThumbDistal => "left_thumb_distal",
            Self::LeftIndexProximal => "left_index_proximal",
            Self::LeftIndexIntermediate => "left_index_intermediate",
            Self::LeftIndexDistal => "left_index_distal",
            Self::LeftMiddleProximal => "left_middle_proximal",
            Self::LeftMiddleIntermediate => "left_middle_intermediate",
            Self::LeftMiddleDistal => "left_middle_distal",
            Self::LeftRingProximal => "left_ring_proximal",
            Self::LeftRingIntermediate => "left_ring_intermediate",
            Self::LeftRingDistal => "left_ring_distal",
            Self::LeftLittleProximal => "left_little_proximal",
            Self::LeftLittleIntermediate => "left_little_intermediate",
            Self::LeftLittleDistal => "left_little_distal",
            Self::RightThumbProximal => "right_thumb_proximal",
            Self::RightThumbIntermediate => "right_thumb_intermediate",
            Self::RightThumbDistal => "right_thumb_distal",
            Self::RightIndexProximal => "right_index_proximal",
            Self::RightIndexIntermediate => "right_index_intermediate",
            Self::RightIndexDistal => "right_index_distal",
            Self::RightMiddleProximal => "right_middle_proximal",
            Self::RightMiddleIntermediate => "right_middle_intermediate",
            Self::RightMiddleDistal => "right_middle_distal",
            Self::RightRingProximal => "right_ring_proximal",
            Self::RightRingIntermediate => "right_ring_intermediate",
            Self::RightRingDistal => "right_ring_distal",
            Self::RightLittleProximal => "right_little_proximal",
            Self::RightLittleIntermediate => "right_little_intermediate",
            Self::RightLittleDistal => "right_little_distal",
        }
    }

    /// Biomechanical default rotational joint limit for this canonical bone (degrees).
    pub const fn default_joint_limit(self) -> JointLimit {
        match self {
            Self::Root | Self::Hips => JointLimit::new(
                180.0,
                -180.0,
                180.0,
                [-180.0, -180.0, -180.0],
                [180.0, 180.0, 180.0],
            ),
            Self::Spine | Self::Chest | Self::UpperChest => {
                JointLimit::new(45.0, -40.0, 40.0, [-40.0, -40.0, -35.0], [45.0, 40.0, 35.0])
            }
            Self::Neck | Self::UpperNeck => {
                JointLimit::new(45.0, -55.0, 55.0, [-40.0, -55.0, -35.0], [45.0, 55.0, 35.0])
            }
            Self::Head => {
                JointLimit::new(50.0, -70.0, 70.0, [-45.0, -70.0, -40.0], [50.0, 70.0, 40.0])
            }
            Self::Jaw => {
                JointLimit::new(40.0, -10.0, 10.0, [-5.0, -10.0, -10.0], [40.0, 10.0, 10.0])
            }
            Self::LeftEye | Self::RightEye => {
                JointLimit::new(40.0, -10.0, 10.0, [-30.0, -40.0, -10.0], [30.0, 40.0, 10.0])
            }
            Self::LeftShoulder | Self::RightShoulder => {
                JointLimit::new(35.0, -25.0, 25.0, [-25.0, -30.0, -30.0], [30.0, 30.0, 30.0])
            }
            Self::LeftUpperArm | Self::RightUpperArm => JointLimit::new(
                125.0,
                -90.0,
                90.0,
                [-120.0, -110.0, -120.0],
                [120.0, 110.0, 120.0],
            ),
            Self::LeftLowerArm | Self::RightLowerArm => JointLimit::new(
                150.0,
                -90.0,
                90.0,
                [-10.0, -90.0, -150.0],
                [150.0, 90.0, 150.0],
            ),
            Self::LeftHand | Self::RightHand => {
                JointLimit::new(85.0, -45.0, 45.0, [-80.0, -45.0, -70.0], [80.0, 45.0, 70.0])
            }
            Self::LeftUpperLeg | Self::RightUpperLeg => JointLimit::new(
                120.0,
                -55.0,
                55.0,
                [-120.0, -55.0, -75.0],
                [60.0, 55.0, 75.0],
            ),
            Self::LeftLowerLeg | Self::RightLowerLeg => JointLimit::new(
                150.0,
                -25.0,
                25.0,
                [-10.0, -25.0, -15.0],
                [150.0, 25.0, 15.0],
            ),
            Self::LeftFoot | Self::RightFoot => {
                JointLimit::new(65.0, -35.0, 35.0, [-50.0, -35.0, -35.0], [65.0, 35.0, 35.0])
            }
            Self::LeftToes | Self::RightToes => {
                JointLimit::new(60.0, -15.0, 15.0, [-35.0, -15.0, -15.0], [60.0, 15.0, 15.0])
            }
            Self::LeftUpperArmTwist
            | Self::LeftLowerArmTwist
            | Self::RightUpperArmTwist
            | Self::RightLowerArmTwist
            | Self::LeftUpperLegTwist
            | Self::LeftLowerLegTwist
            | Self::RightUpperLegTwist
            | Self::RightLowerLegTwist => {
                JointLimit::new(15.0, -95.0, 95.0, [-15.0, -95.0, -15.0], [15.0, 95.0, 15.0])
            }
            // Fingers
            _ => JointLimit::new(
                105.0,
                -20.0,
                20.0,
                [-20.0, -25.0, -105.0],
                [105.0, 25.0, 25.0],
            ),
        }
    }
}

impl fmt::Display for HumanoidBone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.canonical_name())
    }
}

/// Deterministic bijection mapping canonical [`HumanoidBone`] slots to joint indices in a
/// [`crate::skeleton::RigSkeleton`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanoidMapping {
    /// Canonical bone -> skeleton joint index (ordered deterministically).
    pub bone_to_joint: BTreeMap<HumanoidBone, usize>,
}

impl HumanoidMapping {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, bone: HumanoidBone, joint_index: usize) -> Option<usize> {
        self.bone_to_joint.insert(bone, joint_index)
    }

    #[inline]
    pub fn get(&self, bone: HumanoidBone) -> Option<usize> {
        self.bone_to_joint.get(&bone).copied()
    }

    #[inline]
    pub fn contains(&self, bone: HumanoidBone) -> bool {
        self.bone_to_joint.contains_key(&bone)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.bone_to_joint.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.bone_to_joint.is_empty()
    }

    /// Reverse lookup: canonical bone assigned to `joint_index`, if any.
    pub fn bone_for_joint(&self, joint_index: usize) -> Option<HumanoidBone> {
        self.bone_to_joint
            .iter()
            .find_map(|(&bone, &idx)| (idx == joint_index).then_some(bone))
    }

    /// Build a reverse table `joint_index -> HumanoidBone`.
    pub fn joint_to_bone_map(&self) -> BTreeMap<usize, HumanoidBone> {
        self.bone_to_joint
            .iter()
            .map(|(&bone, &idx)| (idx, bone))
            .collect()
    }

    /// Return the nearest canonical ancestor of `bone` that is present in this mapping.
    pub fn nearest_mapped_ancestor(&self, bone: HumanoidBone) -> Option<(HumanoidBone, usize)> {
        let mut cur = bone.canonical_parent();
        while let Some(anc) = cur {
            if let Some(idx) = self.get(anc) {
                return Some((anc, idx));
            }
            cur = anc.canonical_parent();
        }
        None
    }

    /// Return all missing required canonical bones in canonical order.
    pub fn missing_required(&self) -> Vec<HumanoidBone> {
        HumanoidBone::REQUIRED
            .iter()
            .copied()
            .filter(|b| !self.contains(*b))
            .collect()
    }

    /// Fraction of required bones mapped (`0.0..=1.0`).
    pub fn required_coverage(&self) -> f32 {
        let mapped = HumanoidBone::REQUIRED
            .iter()
            .filter(|b| self.contains(**b))
            .count();
        mapped as f32 / HumanoidBone::REQUIRED.len() as f32
    }

    /// Fraction of optional bones mapped (`0.0..=1.0`).
    pub fn optional_coverage(&self) -> f32 {
        let total_opt = HumanoidBone::ALL.len() - HumanoidBone::REQUIRED.len();
        let mapped_opt = self
            .bone_to_joint
            .keys()
            .filter(|b| !b.is_required())
            .count();
        mapped_opt as f32 / total_opt as f32
    }

    /// Build default biomechanical joint limits for all mapped bones.
    pub fn default_joint_limits(&self) -> BTreeMap<HumanoidBone, JointLimit> {
        self.bone_to_joint
            .keys()
            .map(|&b| (b, b.default_joint_limit()))
            .collect()
    }
}
