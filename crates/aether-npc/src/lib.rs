#![warn(missing_docs)]
//! Deterministic AAA NPC behavior trees, utility AI, and perception system (`aether-npc`).
//!
//! # Architecture
//! - [`blackboard`]: Typed-key deterministic blackboard with schema enforcement, revision tracking,
//!   and data-driven [`BlackboardCondition`] predicates.
//! - [`bt`]: Flat-arena compiled behavior trees (`Sequence`, `Selector`, `Parallel`, `Inverter`,
//!   `Repeater`, `Cooldown`, `Timeout`, `Condition`, `BlackboardGuard`, `Action`, `Wait`) with
//!   Unreal-style [`AbortMode`] observer aborts, a generic [`ActionRegistry`], and deterministic
//!   [`BtTrace`] hashing/text dumps.
//! - [`utility`]: Dave Mark Infinite Axis Utility System (IAUS) with linear, quadratic, logistic,
//!   and piecewise-linear response curves, compensation factor, inertia/commitment hysteresis,
//!   seeded weighted random selection, and full [`UtilityDecision`] score breakdowns.
//! - [`perception`]: Multi-sense perception (sight cone/peripheral/LOS via [`RaycastProvider`],
//!   hearing with loudness & falloff, damage, and touch), team affiliation filtering, stimulus
//!   aging/forgetting, last-known position memory, and tiered [`AwarenessLevel`] transitions.
//! - [`format`]: Versioned JSON (`serde`) loaders and validators emitting coded `aether-diag`
//!   (`AE-NPC-*`) diagnostics.

pub mod blackboard;
pub mod bt;
pub mod format;
pub mod math;
pub mod perception;
pub mod utility;

pub use blackboard::{
    Blackboard, BlackboardCondition, BlackboardError, BlackboardKeyDecl, BlackboardType,
    BlackboardValue, BlackboardValueType, TypedKey,
};
pub use bt::{
    AbortMode, AbortReason, ActionHandler, ActionRegistry, BehaviorTree, BtInstance, BtNodeDef,
    BtTrace, BtTraceEvent, ConditionContext, ConditionHandler, CooldownTrigger, NodeId, NodeStatus,
    ParallelPolicy, TickContext, TraceEventKind,
};
pub use format::{
    compile_behavior_tree_json, compile_behavior_tree_json_with_registry,
    load_perception_config_json, load_utility_set_json, parse_behavior_tree_json,
    parse_npc_profile_json, parse_perception_json, parse_utility_set_json, validate_behavior_tree,
    validate_behavior_tree_with_registry, validate_npc_profile, validate_perception_asset,
    validate_perception_config, validate_utility_asset, validate_utility_set, BehaviorTreeAsset,
    NpcProfileAsset, PerceptionAsset, UtilitySetAsset, BT_SCHEMA, PERCEPTION_SCHEMA,
    PROFILE_SCHEMA, UTILITY_SCHEMA,
};
pub use math::{DeterministicRng, EntityId, TraceHasher, Vec3};
pub use perception::{
    AabbObstacle, AabbRaycastWorld, AwarenessConfig, AwarenessLevel, ClearRaycast, DamageConfig,
    DamageEvent, HearingConfig, HearingEvent, PerceptionConfig, PerceptionInput, PerceptionSystem,
    RaycastHit, RaycastProvider, SenseAffiliationFilter, SenseKind, SightConfig, SightTarget,
    SoundFalloff, StimulusRecord, TargetMemory, TeamAttitude, TeamId, TeamMatrix, TouchConfig,
    TouchEvent,
};
pub use utility::{
    apply_compensation, ActionScoreBreakdown, ConsiderationDef, ConsiderationScore, ResponseCurve,
    SelectionPolicy, SelectionReason, UtilityActionDef, UtilityBrain, UtilityDecision, UtilitySet,
};
