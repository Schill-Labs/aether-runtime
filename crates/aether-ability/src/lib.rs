#![warn(missing_docs)]
//! Data-driven, deterministic gameplay ability framework (`aether-ability`).
//!
//! Modeled after Unreal Engine's Gameplay Ability System (GAS), Lyra modular abilities,
//! and rollback-safe deterministic simulation architectures:
//! - [`tags`]: Hierarchical dot-delimited gameplay tags, containers, ref-counted maps, and queries.
//! - [`attributes`]: Attribute sets with base/current values, ordered channel modifiers (`0..=9`),
//!   static/dynamic clamping, topological derived formulas, and change events.
//! - [`effects`]: Instant, duration, infinite, and periodic effects; curves; snapshot vs live
//!   attribute capture; stacking (source/target, caps, refresh/extend, decay, overflow); and a
//!   pure-Rust [`ExecutionRegistry`].
//! - [`abilities`]: Ability definitions (costs, cooldowns, tag rules, instancing policies, input
//!   bindings, targeting data, input queueing, and latent ability tasks including montage events).
//! - [`loader`]: Serde JSON schema, Draft-07 JSON Schema generation, and `aether-diag` (`AE-ABL-*`)
//!   validation.
//! - [`system`]: Fixed-tick deterministic [`AbilitySystem`], canonical SHA-256 state hashing, and
//!   rollback-friendly [`AbilitySnapshot`] save/restore.
//! - [`rng`]: Seedable, serializable Xoshiro256** [`AbilityRng`] passed explicitly into simulation.

pub mod abilities;
pub mod attributes;
pub mod effects;
pub mod loader;
pub mod rng;
pub mod system;
pub mod tags;

pub use abilities::{
    AbilityDef, AbilityInstance, AbilityInstanceId, AbilityStepDef, AbilityTaskState,
    ActivationFailureReason, ActiveCooldown, AttributeCostDef, CooldownDef, EffectTarget,
    GrantedAbility, InstancingPolicy, QueuedActivation, TagWaitKind, TargetingData,
};
pub use attributes::{
    ActorAttributes, ActorId, AggregatorModifier, AttributeChangeEvent, AttributeDef,
    AttributeSetDef, AttributeValue, DerivedFormula, DerivedTerm, ModifierOp, Tick, TickDuration,
    CHANNEL_BASE, CHANNEL_BUFF, CHANNEL_DEBUFF, CHANNEL_FINAL, CHANNEL_GEAR, MAX_MODIFIER_CHANNEL,
};
pub use effects::{
    ActiveEffect, AttributeCaptureDef, CaptureKey, CaptureSource, CurveDef, CurveInterp,
    CurveKeyframe, DamageMitigatedExecution, EffectDef, EffectDurationPolicy, EffectHandle,
    EffectModifierDef, ExecutionCalculation, ExecutionContext, ExecutionModifier, ExecutionNotice,
    ExecutionOutput, ExecutionRef, ExecutionRegistry, HealExecution, MagnitudeSpec, PeriodicPolicy,
    ShieldGrantExecution, StackDurationRefresh, StackExpiration, StackPeriodReset, StackingPolicy,
    StackingType,
};
pub use loader::{
    ability_pack_schema, load_pack_from_path, load_pack_from_str, validate_pack, AbilityPack,
    AbilitySetDef, AbilitySetEntry, TagDecl, ValidatedAbilityPack, ABILITY_PACK_SCHEMA_VERSION,
};
pub use rng::AbilityRng;
pub use system::{
    AbilityCommand, AbilityEvent, AbilitySnapshot, AbilitySystem, ActivationOutcome, ActorState,
    CancelReason, EffectBlockReason, EffectRemovalReason, SnapshotError, ABILITY_SNAPSHOT_VERSION,
};
pub use tags::{
    GameplayTag, GameplayTagContainer, TagCountChange, TagCountMap, TagError, TagQuery,
    TagRequirements,
};
