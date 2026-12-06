//! # `aether-rig` — Humanoid Skeleton Standard, Retargeting & Rig Validation
//!
//! Pure-Rust, deterministic, leaf-dependency character rigging foundation for the Aether engine:
//!
//! - **Humanoid standard ([`humanoid`], [`aliases`], [`mapper`], [`pose`])**:
//!   65-bone canonical humanoid contract (15 required core + 50 optional spine/neck/clavicle/face/
//!   twist/30-finger phalanges), naming-alias tables for Mixamo, UE4/UE5 Mannequin, Unity Humanoid,
//!   Blender Rigify, VRM 1.0/0.x, Maya HIK, and Aether MetaHuman, hybrid name + hierarchy + proportion
//!   auto-mapper with confidence scoring, and T-pose / A-pose detection & normalization.
//! - **Animation retargeting ([`retarget`], [`clip`])**:
//!   Canonical world-delta rotation retargeting with rest-pose offset compensation across arbitrary
//!   proportions, rest poses (T ↔ A), bone rolls, and coordinate conventions (Y-up/Z-up, LH/RH);
//!   leg-length root motion scaling and hips-height scaling; per-chain overrides and limit clamping;
//!   distal-follow and proximal-counter twist-bone redistribution; `aether-ik`-compatible foot-lock
//!   hints and plant curves; and trait-based [`clip::ClipSource`] / [`clip::ClipSink`] adapters.
//! - **Skeleton validation ([`validate`])**:
//!   Structural, transform-hygiene, hierarchy, rest-pose, proportion, joint-limit, and twist-config
//!   validation emitting registered `AE-RIG-0001`..`AE-RIG-0020` `aether-diag` diagnostics and a
//!   machine-readable JSON report.
//! - **Rig profile format ([`profile`])**:
//!   Portable `aether.rig.profile.v1` JSON format storing bone mapping, rest/retarget pose config,
//!   joint limits, twist rules, chain overrides, root motion, and foot-lock parameters.

pub mod aliases;
pub mod clip;
pub mod humanoid;
pub mod mapper;
pub mod math;
pub mod pose;
pub mod profile;
pub mod retarget;
pub mod skeleton;
pub mod synthetic;
pub mod validate;

pub use aliases::{
    alias_table, detect_source_convention, infer_side_from_name, is_helper_bone_name,
    lookup_bone_alias, normalize_bone_token, AliasMatch, BoneAlias, RigSourceConvention,
};
pub use clip::{
    ClipSink, ClipSource, CurveInterpolation, JointTrack, RigClip, RigClipBuilder, ScalarCurve,
};
pub use humanoid::{BoneSide, HumanoidBone, HumanoidChain, HumanoidMapping, JointLimit};
pub use mapper::{auto_map_humanoid, AutoMapOptions, AutoMapResult, BoneMatchDetail, MatchSource};
pub use math::{
    angle_between_deg, clamp_swing_twist, quat_angle, quat_angle_between, rotation_arc_safe,
    signed_twist_angle, slerp_shortest, swing_twist_decomposition, AxisConvention, SignedAxis,
    Transform,
};
pub use pose::{
    analyze_pose, analyze_rest_pose, normalize_to_pose, NormalizedPoseResult, RestPoseAnalysis,
    RestPoseKind, TargetRestPose,
};
pub use profile::{RetargetPoseProfile, RigProfile, TwistBoneProfile, RIG_PROFILE_SCHEMA};
pub use retarget::{
    build_foot_ik_descriptor, infer_twist_rules, measure_ground_y, measure_leg_length,
    ChainRetargetConfig, ChainRotationMode, FootIkLimbDescriptor, FootIkRigDescriptor,
    FootLockConfig, FootLockHint, FootLockTrack, FootSide, HumanoidRetargeter, RetargetConfig,
    RetargetError, RetargetedClipOutput, RetargetedPoseOutput, RootMotionConfig, RootMotionSummary,
    TranslationRetargetMode, TwistBoneConfig, TwistHandlingConfig, TwistMode,
};
pub use skeleton::{Joint, RigPose, RigSkeleton, SkeletonSource, WorldTransforms};
pub use validate::{validate_skeleton, RigValidationMetrics, RigValidationReport, ValidatorConfig};
