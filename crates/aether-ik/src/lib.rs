//! # `aether-ik` — AAA Procedural Inverse Kinematics for Aether
//!
//! Pure-math, deterministic, allocation-lean procedural animation and Inverse Kinematics
//! over a minimal skeleton/pose abstraction with thin adapters for Aether's animation
//! graph and secondary-motion (`jiggle`) pipeline.
//!
//! ## Solvers & Modules
//! - [`two_bone`]: Analytic two-bone IK (arms/legs) with pole vector, C1 soft-IK,
//!   translation-based stretch limits, bend-plane alignment, explicit pole twist,
//!   mid-joint bend angle bounds, and forearm/upper-arm twist-bone redistribution.
//! - [`chain`]: Multi-bone FABRIK, CCD, and hybrid FABRIK+CCD solvers for tails, spines,
//!   and articulated chains with quaternion swing-twist hinge, cone, and elliptical-cone limits.
//! - [`look_at`]: Multi-bone Look-At / Aim solver with proportional weighted distribution
//!   across spine/chest/neck/head + binocular eye convergence, automatic limit-overflow
//!   cascade, per-bone critically damped rotational springs, and optional deterministic eye saccades.
//! - [`foot_ik`]: Terrain-aware Foot IK with abstract [`foot_ik::GroundRaycaster`] trait,
//!   pelvis vertical offset solve, clamped slope orientation alignment, curve/heuristic
//!   foot planting & locking with blend weights, and stride/overstretch safety.
//! - [`pipeline`] & [`adapter`]: Composable [`pipeline::IkPass`] with master on/off blending
//!   and [`pipeline::AnimIkJigglePipeline`] enforcing canonical `AnimGraph -> IK -> Jiggle -> Skinning`
//!   ordering, plus thin AoS/SoA/Jiggle-world adapters.

pub mod adapter;
pub mod chain;
pub mod constraints;
pub mod error;
pub mod foot_ik;
pub mod look_at;
pub mod math;
pub mod pipeline;
pub mod skeleton;
pub mod two_bone;

pub use adapter::{
    export_world_bones, read_aos_pose, write_aos_pose, write_driven_world_rotations_to_pose,
    SkeletonBuilder, SoaPoseView, WorldBone,
};
pub use chain::{solve_chain_ik, ChainSolveReport, ChainSolverKind, ChainTarget, IkChain};
pub use constraints::JointConstraint;
pub use error::{codes as diag_codes, IkError, IkResult, IkSeverity, ALL_CODES};
pub use foot_ik::{
    ClosureRaycaster, FlatGround, FootIkConfig, FootIkInput, FootIkReport, FootIkSolver, FootInput,
    FootLimbConfig, FootLimbReport, FootLockConfig, GroundHit, GroundRay, GroundRaycaster,
    SlopedGround, StaircaseGround, StepGround,
};
pub use look_at::{
    LookAtBone, LookAtBoneReport, LookAtConfig, LookAtLimits, LookAtSolveReport, LookAtSolver,
    LookAtTarget, SaccadeConfig,
};
pub use math::{swing_twist_decomposition, DeterministicRng, QuatSpring, ScalarSpring, Vec3Spring};
pub use pipeline::{
    validate_stage_order, AnimGraphPoseSource, AnimIkJigglePipeline, ChainPassEntry, IkPass,
    IkPassReport, IkPassTargets, JiggleEnv, LookAtPassEntry, PipelineStage, PipelineTickReport,
    SecondaryMotionStage, TwoBonePassEntry,
};
pub use skeleton::{IkJoint, IkSkeleton, Pose, Transform, WorldPose};
pub use two_bone::{
    solve_two_bone_geometry, solve_two_bone_ik, PoleTarget, TwistBoneBinding, TwistSource,
    TwoBoneGeometry, TwoBoneLimb, TwoBoneSolveReport, TwoBoneTarget,
};
