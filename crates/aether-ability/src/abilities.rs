//! Gameplay ability definitions, lifecycle state, targeting data, input bindings, queueing, and tasks.
//!
//! Models Unreal Engine GAS `UGameplayAbility`, `EGameplayAbilityInstancingPolicy`,
//! `UAbilityTask`, Lyra Enhanced Input tag bindings, and fighting-game/action-RPG input buffering.

use crate::attributes::{hash_f64, hash_str, ActorId, Tick, TickDuration};
use crate::effects::MagnitudeSpec;
use crate::tags::{GameplayTag, GameplayTagContainer};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Unique monotonic runtime identifier for an active [`AbilityInstance`].
pub type AbilityInstanceId = u64;

/// Instancing policy controlling concurrent/stateful executions (GAS `EGameplayAbilityInstancingPolicy`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstancingPolicy {
    /// Stateless single-tick execution; cannot suspend on latent wait tasks.
    NonInstanced,
    /// At most one active instance per `(actor, ability_id)` at a time.
    #[default]
    InstancedPerActor,
    /// Spawns a fresh independent [`AbilityInstance`] per activation (supports concurrent casts).
    InstancedPerExecution,
}

/// Inline attribute cost subtracted from an attribute's base value on ability commit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttributeCostDef {
    /// Attribute to spend (e.g. `"Combat.Mana"` or `"Combat.Stamina"`).
    pub attribute: String,
    /// Positive amount required and deducted on commit.
    pub amount: MagnitudeSpec,
}

/// Cooldown specification for a [`AbilityDef`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum CooldownDef {
    /// Classic GAS cooldown backed by a duration [`crate::effects::EffectDef`] granting cooldown tags.
    Effect {
        /// Effect id applied to self on commit.
        effect_id: String,
    },
    /// Lightweight built-in cooldown granting `tags` to the caster for `duration_ticks`.
    Simple {
        /// Cooldown length in ticks (`>= 1`).
        duration_ticks: TickDuration,
        /// Cooldown tags granted while active (e.g. `Cooldown.Ability.Fireball`).
        #[serde(default)]
        tags: GameplayTagContainer,
    },
}

/// Which actor(s) receive effects applied by [`AbilityStepDef::ApplyEffects`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectTarget {
    /// Apply effects to the activating actor itself.
    #[default]
    SelfActor,
    /// Apply effects to the primary target resolved from [`TargetingData`].
    PrimaryTarget,
    /// Apply effects to every target resolved from [`TargetingData`] (in deterministic order).
    AllTargets,
}

/// Tag transition condition for [`AbilityStepDef::WaitForTag`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TagWaitKind {
    /// Resume when the actor acquires a matching tag (hierarchical match).
    Added,
    /// Resume when the actor loses all matching tags (hierarchical match).
    Removed,
}

impl TagWaitKind {
    /// Stable discriminant for canonical hashing.
    pub fn discriminant(self) -> u8 {
        match self {
            Self::Added => 0,
            Self::Removed => 1,
        }
    }
}

/// Declarative execution step or latent ability task inside an [`AbilityDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "step", rename_all = "snake_case", deny_unknown_fields)]
pub enum AbilityStepDef {
    /// Commit resources (cost + cooldown). If omitted from `steps`, commit occurs automatically on activation.
    Commit,
    /// Apply one or more [`crate::effects::EffectDef`] ids to `target`.
    ApplyEffects {
        /// Recipient selector (`self_actor`, `primary_target`, `all_targets`).
        #[serde(default)]
        target: EffectTarget,
        /// Ordered list of effect ids to apply.
        effects: Vec<String>,
        /// Optional `set_by_caller` overrides forwarded to each applied effect.
        #[serde(default)]
        set_by_caller: BTreeMap<String, f64>,
    },
    /// Latent task: pause ability progression for `ticks` simulation ticks (GAS `WaitDelay`).
    WaitTicks {
        /// Number of ticks to wait (`>= 1`).
        ticks: TickDuration,
    },
    /// Latent task: suspend until a tag is added to or removed from the owner (GAS `WaitGameplayTagAdded`/`Removed`).
    WaitForTag {
        /// Hierarchical tag to observe on the owner.
        tag: GameplayTag,
        /// Wait for `added` or `removed`.
        event: TagWaitKind,
        /// Optional timeout in ticks; if exceeded, the ability ends cleanly.
        #[serde(default)]
        timeout_ticks: Option<TickDuration>,
    },
    /// Latent task: suspend until an abstract gameplay / animation montage event arrives
    /// via `SendGameplayEvent` (GAS `WaitGameplayEvent` / `PlayMontageAndWait` event hook).
    WaitForEvent {
        /// Hierarchical event tag (e.g. `Montage.Fireball.Release`).
        event_tag: GameplayTag,
        /// Optional timeout in ticks.
        #[serde(default)]
        timeout_ticks: Option<TickDuration>,
        /// If `true`, timing out cancels the ability instead of advancing past the step.
        #[serde(default)]
        cancel_on_timeout: bool,
    },
    /// Emit an abstract gameplay cue event (VFX/SFX presentation hook decoupled from simulation).
    EmitCue {
        /// Cue tag (e.g. `Cue.Spell.Fireball.Cast`).
        cue_tag: GameplayTag,
    },
}

/// Data-driven gameplay ability definition (GAS `UGameplayAbility`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AbilityDef {
    /// Unique ability identifier.
    pub id: String,
    /// Instancing policy (`non_instanced`, `instanced_per_actor`, `instanced_per_execution`).
    #[serde(default)]
    pub instancing: InstancingPolicy,
    /// Optional logical input binding id (e.g. `"Input.Skill1"`).
    #[serde(default)]
    pub input_binding: Option<String>,
    /// Optional GAS cost gameplay effect applied on commit (negative modifiers are pre-checked).
    #[serde(default)]
    pub cost_effect: Option<String>,
    /// Optional inline attribute costs checked and deducted on commit.
    #[serde(default)]
    pub attribute_costs: Vec<AttributeCostDef>,
    /// Optional cooldown definition started on commit.
    #[serde(default)]
    pub cooldown: Option<CooldownDef>,
    /// Tags identifying this ability (checked by `cancel_abilities_with_tag` and `block_abilities_with_tag`).
    #[serde(default)]
    pub ability_tags: GameplayTagContainer,
    /// Activating this ability cancels any active ability on the same actor whose `ability_tags` match.
    #[serde(default)]
    pub cancel_abilities_with_tag: GameplayTagContainer,
    /// While this ability is active, blocks activation of other abilities whose `ability_tags` match.
    #[serde(default)]
    pub block_abilities_with_tag: GameplayTagContainer,
    /// Tags granted to the owner while this ability is active (removed on end or cancel).
    #[serde(default)]
    pub activation_owned_tags: GameplayTagContainer,
    /// Owner must possess ALL of these tags to activate.
    #[serde(default)]
    pub activation_required_tags: GameplayTagContainer,
    /// Owner must possess NONE of these tags to activate.
    #[serde(default)]
    pub activation_blocked_tags: GameplayTagContainer,
    /// Source (activator) required tags.
    #[serde(default)]
    pub source_required_tags: GameplayTagContainer,
    /// Source (activator) blocked tags.
    #[serde(default)]
    pub source_blocked_tags: GameplayTagContainer,
    /// Primary target required tags (checked when a target actor is supplied).
    #[serde(default)]
    pub target_required_tags: GameplayTagContainer,
    /// Primary target blocked tags (checked when a target actor is supplied).
    #[serde(default)]
    pub target_blocked_tags: GameplayTagContainer,
    /// If the owner acquires ANY of these tags while the ability is running, cancel it immediately.
    #[serde(default)]
    pub cancel_on_tags: GameplayTagContainer,
    /// If `> 0`, activations blocked by cooldown or active abilities are buffered for up to this many ticks.
    #[serde(default)]
    pub queue_window_ticks: TickDuration,
    /// Ordered steps and latent tasks executed during the ability lifecycle.
    #[serde(default)]
    pub steps: Vec<AbilityStepDef>,
}

impl AbilityDef {
    /// True if `steps` contains an explicit [`AbilityStepDef::Commit`] step.
    pub fn has_explicit_commit(&self) -> bool {
        self.steps
            .iter()
            .any(|s| matches!(s, AbilityStepDef::Commit))
    }

    /// True if `steps` contains any latent wait task.
    pub fn has_latent_tasks(&self) -> bool {
        self.steps.iter().any(|s| {
            matches!(
                s,
                AbilityStepDef::WaitTicks { .. }
                    | AbilityStepDef::WaitForTag { .. }
                    | AbilityStepDef::WaitForEvent { .. }
            )
        })
    }
}

/// Deterministic targeting payload passed when activating an ability or applying an effect.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum TargetingData {
    /// Targets only the activating actor.
    #[default]
    SelfOnly,
    /// Targets a single actor.
    SingleTarget {
        /// Target actor id.
        target: ActorId,
    },
    /// Targets an ordered list of actors.
    MultiTarget {
        /// Target actor ids in deterministic order.
        targets: Vec<ActorId>,
    },
    /// Ground/world area-of-effect target resolved by physics/spatial queries into `affected_actors`.
    Location {
        /// Target world position `[x, y, z]`.
        position: [f64; 3],
        /// Area radius.
        radius: f64,
        /// Actors resolved inside the area in deterministic order.
        #[serde(default)]
        affected_actors: Vec<ActorId>,
    },
    /// Directional ray/cone target resolved into `hit_actors`.
    Direction {
        /// Origin position `[x, y, z]`.
        origin: [f64; 3],
        /// Direction vector `[x, y, z]`.
        direction: [f64; 3],
        /// Maximum range.
        range: f64,
        /// Actors hit along the ray/cone in deterministic order.
        #[serde(default)]
        hit_actors: Vec<ActorId>,
    },
}

impl TargetingData {
    /// Primary target actor, if any (returns `None` for `SelfOnly` or empty hit lists).
    pub fn primary_target(&self) -> Option<ActorId> {
        match self {
            Self::SelfOnly => None,
            Self::SingleTarget { target } => Some(*target),
            Self::MultiTarget { targets } => targets.first().copied(),
            Self::Location {
                affected_actors, ..
            } => affected_actors.first().copied(),
            Self::Direction { hit_actors, .. } => hit_actors.first().copied(),
        }
    }

    /// Resolve recipients for an [`EffectTarget`] selector.
    pub fn resolve_targets(&self, selector: EffectTarget, self_actor: ActorId) -> Vec<ActorId> {
        match selector {
            EffectTarget::SelfActor => vec![self_actor],
            EffectTarget::PrimaryTarget => self.primary_target().into_iter().collect(),
            EffectTarget::AllTargets => match self {
                Self::SelfOnly => vec![self_actor],
                Self::SingleTarget { target } => vec![*target],
                Self::MultiTarget { targets } => targets.clone(),
                Self::Location {
                    affected_actors, ..
                } => affected_actors.clone(),
                Self::Direction { hit_actors, .. } => hit_actors.clone(),
            },
        }
    }

    /// Validate that all coordinates/ranges are finite.
    pub(crate) fn is_finite(&self) -> bool {
        match self {
            Self::SelfOnly | Self::SingleTarget { .. } | Self::MultiTarget { .. } => true,
            Self::Location {
                position, radius, ..
            } => position.iter().all(|v| v.is_finite()) && radius.is_finite(),
            Self::Direction {
                origin,
                direction,
                range,
                ..
            } => {
                origin.iter().all(|v| v.is_finite())
                    && direction.iter().all(|v| v.is_finite())
                    && range.is_finite()
            }
        }
    }

    /// Mix targeting data canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        match self {
            Self::SelfOnly => hasher.update([0u8]),
            Self::SingleTarget { target } => {
                hasher.update([1u8]);
                hasher.update(target.to_le_bytes());
            }
            Self::MultiTarget { targets } => {
                hasher.update([2u8]);
                hasher.update((targets.len() as u64).to_le_bytes());
                for t in targets {
                    hasher.update(t.to_le_bytes());
                }
            }
            Self::Location {
                position,
                radius,
                affected_actors,
            } => {
                hasher.update([3u8]);
                for c in position {
                    hash_f64(hasher, *c);
                }
                hash_f64(hasher, *radius);
                hasher.update((affected_actors.len() as u64).to_le_bytes());
                for a in affected_actors {
                    hasher.update(a.to_le_bytes());
                }
            }
            Self::Direction {
                origin,
                direction,
                range,
                hit_actors,
            } => {
                hasher.update([4u8]);
                for c in origin {
                    hash_f64(hasher, *c);
                }
                for c in direction {
                    hash_f64(hasher, *c);
                }
                hash_f64(hasher, *range);
                hasher.update((hit_actors.len() as u64).to_le_bytes());
                for a in hit_actors {
                    hasher.update(a.to_le_bytes());
                }
            }
        }
    }
}

/// Reason an ability activation attempt was rejected.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ActivationFailureReason {
    /// Actor does not exist in the system.
    ActorNotFound,
    /// Ability has not been granted to this actor (or does not exist in the pack).
    AbilityNotGranted,
    /// No granted ability matches the requested input binding id.
    UnknownInputBinding,
    /// `InstancedPerActor` ability already has an active instance.
    AlreadyActive,
    /// Ability cooldown is currently active.
    OnCooldown {
        /// Remaining cooldown ticks.
        remaining_ticks: TickDuration,
    },
    /// Actor cannot afford a required attribute cost.
    InsufficientCost {
        /// Attribute id that fell short.
        attribute: String,
        /// Amount required.
        required: f64,
        /// Current available amount above attribute minimum.
        available: f64,
    },
    /// Owner lacks one or more required activation/source tags.
    MissingRequiredTags,
    /// Owner holds a tag that blocks activation.
    BlockedByTags,
    /// Another active ability on the owner is blocking this ability via `block_abilities_with_tag`.
    BlockedByActiveAbility,
    /// Primary target failed `target_required_tags` or `target_blocked_tags`.
    TargetRequirementsNotMet,
}

impl ActivationFailureReason {
    /// True when the failure is transient and eligible for input queueing (`queue_window_ticks`).
    pub fn is_queueable(&self) -> bool {
        matches!(
            self,
            Self::AlreadyActive | Self::OnCooldown { .. } | Self::BlockedByActiveAbility
        )
    }
}

/// Runtime record of a granted ability on an actor.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantedAbility {
    /// Ability definition id.
    pub ability_id: String,
    /// Ability level (forwarded to curves and applied effects).
    pub level: u32,
}

/// Active latent task currently suspending an [`AbilityInstance`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AbilityTaskState {
    /// Waiting for `remaining_ticks` ticks to elapse.
    WaitingTicks {
        /// Ticks remaining before resuming.
        remaining_ticks: TickDuration,
    },
    /// Waiting for `tag` to be added to or removed from the owner.
    WaitingForTag {
        /// Watched tag.
        tag: GameplayTag,
        /// Transition kind.
        event: TagWaitKind,
        /// Optional deadline tick.
        timeout_at_tick: Option<Tick>,
    },
    /// Waiting for an abstract montage/gameplay event matching `event_tag`.
    WaitingForEvent {
        /// Expected event tag (hierarchical match).
        event_tag: GameplayTag,
        /// Optional deadline tick.
        timeout_at_tick: Option<Tick>,
        /// Whether timeout cancels the ability.
        cancel_on_timeout: bool,
    },
}

impl AbilityTaskState {
    /// Mix task state canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        match self {
            Self::WaitingTicks { remaining_ticks } => {
                hasher.update([0u8]);
                hasher.update(remaining_ticks.to_le_bytes());
            }
            Self::WaitingForTag {
                tag,
                event,
                timeout_at_tick,
            } => {
                hasher.update([1u8]);
                hash_str(hasher, tag.as_str());
                hasher.update([event.discriminant()]);
                match timeout_at_tick {
                    Some(t) => {
                        hasher.update([1u8]);
                        hasher.update(t.to_le_bytes());
                    }
                    None => hasher.update([0u8]),
                }
            }
            Self::WaitingForEvent {
                event_tag,
                timeout_at_tick,
                cancel_on_timeout,
            } => {
                hasher.update([2u8]);
                hash_str(hasher, event_tag.as_str());
                match timeout_at_tick {
                    Some(t) => {
                        hasher.update([1u8]);
                        hasher.update(t.to_le_bytes());
                    }
                    None => hasher.update([0u8]),
                }
                hasher.update([u8::from(*cancel_on_timeout)]);
            }
        }
    }
}

/// Live executing ability instance owned by an actor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AbilityInstance {
    /// Unique monotonic instance id.
    pub instance_id: AbilityInstanceId,
    /// Ability definition id.
    pub ability_id: String,
    /// Ability level at activation time.
    pub level: u32,
    /// Tick when activated.
    pub activated_at_tick: Tick,
    /// Whether cost and cooldown have been committed.
    pub committed: bool,
    /// Index of the next step in [`AbilityDef::steps`] to execute.
    pub next_step: usize,
    /// Currently blocking latent task, if any.
    pub task: Option<AbilityTaskState>,
    /// Targeting data captured on activation.
    pub targeting: TargetingData,
}

impl AbilityInstance {
    /// Mix instance state canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update(self.instance_id.to_le_bytes());
        hash_str(hasher, &self.ability_id);
        hasher.update(self.level.to_le_bytes());
        hasher.update(self.activated_at_tick.to_le_bytes());
        hasher.update([u8::from(self.committed)]);
        hasher.update((self.next_step as u64).to_le_bytes());
        match &self.task {
            Some(task) => {
                hasher.update([1u8]);
                task.write_hash(hasher);
            }
            None => hasher.update([0u8]),
        }
        self.targeting.write_hash(hasher);
    }
}

/// Active lightweight cooldown created by [`CooldownDef::Simple`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveCooldown {
    /// Ability definition id.
    pub ability_id: String,
    /// Tick when cooldown started.
    pub started_at_tick: Tick,
    /// Tick when cooldown expires.
    pub expires_at_tick: Tick,
    /// Tags granted to the actor for the duration of the cooldown.
    pub tags: GameplayTagContainer,
}

impl ActiveCooldown {
    /// Remaining ticks at `current_tick`.
    pub fn remaining_ticks(&self, current_tick: Tick) -> TickDuration {
        self.expires_at_tick.saturating_sub(current_tick)
    }

    /// Mix cooldown state canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hash_str(hasher, &self.ability_id);
        hasher.update(self.started_at_tick.to_le_bytes());
        hasher.update(self.expires_at_tick.to_le_bytes());
        self.tags.write_hash(hasher);
    }
}

/// Buffered ability activation waiting for a transient blocker to clear.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QueuedActivation {
    /// Monotonic queue entry id.
    pub queue_id: u64,
    /// Ability id to activate.
    pub ability_id: String,
    /// Targeting data captured when queued.
    pub targeting: TargetingData,
    /// Tick when queued.
    pub queued_at_tick: Tick,
    /// Inclusive last tick on which this queued activation may trigger.
    pub expires_at_tick: Tick,
}

impl QueuedActivation {
    /// Mix queued activation canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update(self.queue_id.to_le_bytes());
        hash_str(hasher, &self.ability_id);
        self.targeting.write_hash(hasher);
        hasher.update(self.queued_at_tick.to_le_bytes());
        hasher.update(self.expires_at_tick.to_le_bytes());
    }
}
