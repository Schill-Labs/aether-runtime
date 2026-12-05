//! Deterministic tick-based ability simulation engine, commands, events, snapshots, and state hashing.

use crate::abilities::{
    AbilityDef, AbilityInstance, AbilityInstanceId, AbilityStepDef, AbilityTaskState,
    ActivationFailureReason, ActiveCooldown, CooldownDef, GrantedAbility, InstancingPolicy,
    QueuedActivation, TagWaitKind, TargetingData,
};
use crate::attributes::{
    apply_instant_op, canonical_f64, clamp_attribute_value, hash_str, ActorAttributes, ActorId,
    AggregatorModifier, AttributeChangeEvent, AttributeValue, ModifierOp, Tick, TickDuration,
};
use crate::effects::{
    capture_snapshots, evaluate_magnitude, resolve_capture, scale_magnitude_for_stacks,
    ActiveEffect, EffectDef, EffectDurationPolicy, EffectHandle, ExecutionContext, ExecutionNotice,
    ExecutionRegistry, StackDurationRefresh, StackExpiration, StackPeriodReset, StackingType,
};
use crate::loader::ValidatedAbilityPack;
use crate::rng::AbilityRng;
use crate::tags::{GameplayTag, GameplayTagContainer, TagCountMap};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Current binary/JSON snapshot format version.
pub const ABILITY_SNAPSHOT_VERSION: u32 = 1;

const MAX_EFFECT_CHAIN_DEPTH: usize = 8;

/// Reason an active gameplay effect was removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectRemovalReason {
    /// Duration reached zero.
    Expired,
    /// Dispelled by another effect's `remove_effects_with_tags` or explicit command.
    Dispelled,
    /// Explicitly removed by handle.
    Manual,
    /// Owning actor despawned.
    ActorDespawned,
}

/// Reason an effect application was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectBlockReason {
    /// Target actor does not exist.
    TargetNotFound,
    /// Effect id does not exist in pack.
    UnknownEffect,
    /// Target held an immunity tag matching `application_immunity_tags`.
    Immune,
    /// Target did not satisfy `application_tag_requirements`.
    TagRequirementsNotMet,
    /// Maximum recursive effect-trigger depth exceeded.
    ChainDepthExceeded,
}

/// Reason an active ability was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CancelReason {
    /// Cancelled by an explicit command or API call.
    Manual,
    /// Cancelled by another ability's `cancel_abilities_with_tag`.
    CancelledByAbility,
    /// Cancelled because the owner acquired a tag matching `cancel_on_tags`.
    CancelledByTag,
    /// Cancelled because a deferred `Commit` step could no longer pay cost or pass cooldown.
    CommitFailed,
    /// Cancelled because a `WaitForEvent` task timed out with `cancel_on_timeout = true`.
    TaskTimeout,
    /// Owning actor despawned.
    ActorDespawned,
}

/// Deterministic event emitted during a simulation tick or API mutation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AbilityEvent {
    /// Actor spawned into the ability system.
    ActorSpawned {
        /// Tick of spawn.
        tick: Tick,
        /// Actor id.
        actor: ActorId,
    },
    /// Actor despawned from the ability system.
    ActorDespawned {
        /// Tick of despawn.
        tick: Tick,
        /// Actor id.
        actor: ActorId,
    },
    /// Tag count changed on an actor.
    TagChanged {
        /// Tick of change.
        tick: Tick,
        /// Actor id.
        actor: ActorId,
        /// Exact tag whose reference count changed.
        tag: GameplayTag,
        /// Previous reference count.
        old_count: u32,
        /// New reference count.
        new_count: u32,
    },
    /// Attribute base or current value changed.
    AttributeChanged(AttributeChangeEvent),
    /// Gameplay effect applied (handle is `None` for instant effects).
    EffectApplied {
        /// Tick of application.
        tick: Tick,
        /// Instigator actor id.
        source: ActorId,
        /// Recipient actor id.
        target: ActorId,
        /// Effect definition id.
        effect_id: String,
        /// Active handle if duration/infinite; `None` if instant.
        handle: Option<EffectHandle>,
        /// Active stack count.
        stacks: u32,
    },
    /// Gameplay effect application was blocked.
    EffectBlocked {
        /// Tick of attempt.
        tick: Tick,
        /// Instigator actor id.
        source: ActorId,
        /// Recipient actor id.
        target: ActorId,
        /// Effect definition id.
        effect_id: String,
        /// Rejection reason.
        reason: EffectBlockReason,
    },
    /// Existing active effect gained a stack.
    EffectStacked {
        /// Tick of stack addition.
        tick: Tick,
        /// Recipient actor id.
        target: ActorId,
        /// Active effect handle.
        handle: EffectHandle,
        /// Effect definition id.
        effect_id: String,
        /// Previous stack count.
        old_stacks: u32,
        /// New stack count.
        new_stacks: u32,
    },
    /// Active effect stack hit its cap and overflowed.
    EffectOverflow {
        /// Tick of overflow.
        tick: Tick,
        /// Recipient actor id.
        target: ActorId,
        /// Active effect handle.
        handle: EffectHandle,
        /// Effect definition id.
        effect_id: String,
        /// Stack count at cap.
        stacks: u32,
    },
    /// Periodic effect executed one tick.
    EffectPeriodicTick {
        /// Tick of periodic execution.
        tick: Tick,
        /// Recipient actor id.
        target: ActorId,
        /// Active effect handle.
        handle: EffectHandle,
        /// Effect definition id.
        effect_id: String,
        /// Stack count during this tick.
        stacks: u32,
    },
    /// Active effect removed.
    EffectRemoved {
        /// Tick of removal.
        tick: Tick,
        /// Recipient actor id.
        target: ActorId,
        /// Removed handle.
        handle: EffectHandle,
        /// Effect definition id.
        effect_id: String,
        /// Removal reason.
        reason: EffectRemovalReason,
    },
    /// Structured combat/gameplay notice emitted by a pure-Rust execution calculation.
    ExecutionNotice {
        /// Tick of execution.
        tick: Tick,
        /// Instigator actor id.
        source: ActorId,
        /// Recipient actor id.
        target: ActorId,
        /// Effect id.
        effect_id: String,
        /// Notice payload.
        notice: ExecutionNotice,
    },
    /// Ability activated.
    AbilityActivated {
        /// Tick of activation.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id.
        ability_id: String,
        /// Active instance id (`None` for stateless `NonInstanced` abilities).
        instance_id: Option<AbilityInstanceId>,
    },
    /// Ability activation was rejected.
    AbilityActivationFailed {
        /// Tick of attempt.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id (or input binding when unknown).
        ability_id: String,
        /// Failure reason.
        reason: ActivationFailureReason,
    },
    /// Ability activation was buffered inside its `queue_window_ticks`.
    AbilityQueued {
        /// Tick when queued.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id.
        ability_id: String,
        /// Queue entry id.
        queue_id: u64,
        /// Expiration tick of queue window.
        expires_at_tick: Tick,
    },
    /// Ability committed cost and cooldown.
    AbilityCommitted {
        /// Tick of commit.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id.
        ability_id: String,
        /// Instance id if instanced.
        instance_id: Option<AbilityInstanceId>,
    },
    /// Latent ability task started waiting.
    AbilityTaskStarted {
        /// Tick task began.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Active instance id.
        instance_id: AbilityInstanceId,
        /// Step index in `AbilityDef::steps`.
        step_index: usize,
    },
    /// Latent ability task completed (resumed or timed out).
    AbilityTaskCompleted {
        /// Tick task completed.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Active instance id.
        instance_id: AbilityInstanceId,
        /// Step index in `AbilityDef::steps`.
        step_index: usize,
        /// True if completed due to timeout.
        timed_out: bool,
    },
    /// Ability completed normally.
    AbilityEnded {
        /// Tick of completion.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id.
        ability_id: String,
        /// Instance id if instanced.
        instance_id: Option<AbilityInstanceId>,
    },
    /// Ability was cancelled before completing.
    AbilityCancelled {
        /// Tick of cancellation.
        tick: Tick,
        /// Owner actor id.
        actor: ActorId,
        /// Ability id.
        ability_id: String,
        /// Cancelled instance id.
        instance_id: AbilityInstanceId,
        /// Cancellation reason.
        reason: CancelReason,
    },
    /// Abstract presentation gameplay cue event (VFX/SFX/animation hook).
    GameplayCue {
        /// Tick of cue.
        tick: Tick,
        /// Instigator actor id.
        source: ActorId,
        /// Target/owner actor id.
        target: ActorId,
        /// Cue tag.
        cue_tag: GameplayTag,
    },
}

/// Result returned by ability activation calls.
#[derive(Clone, Debug, PartialEq)]
pub enum ActivationOutcome {
    /// Ability activated (holds instance id when instanced, or `None` for `NonInstanced` which ended immediately).
    Activated(Option<AbilityInstanceId>),
    /// Ability activation was queued for retry within its `queue_window_ticks`.
    Queued(u64),
    /// Activation failed immediately.
    Failed(ActivationFailureReason),
}

/// Deterministic input command fed into [`AbilitySystem::step`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum AbilityCommand {
    /// Spawn a new actor with the specified attribute sets, initial loose tags, and granted abilities.
    SpawnActor {
        /// Unique actor id.
        actor: ActorId,
        /// Attribute set ids from the loaded pack to instantiate.
        attribute_sets: Vec<String>,
        /// Initial loose tags granted with count 1.
        initial_tags: Vec<GameplayTag>,
        /// Initial granted `(ability_id, level)` pairs.
        granted_abilities: Vec<(String, u32)>,
    },
    /// Remove an actor and clean up all active effects and abilities.
    DespawnActor {
        /// Actor id.
        actor: ActorId,
    },
    /// Grant an ability (or update its level) on an actor.
    GrantAbility {
        /// Actor id.
        actor: ActorId,
        /// Ability id.
        ability: String,
        /// Ability level (`>= 1`).
        level: u32,
    },
    /// Revoke a granted ability from an actor.
    RevokeAbility {
        /// Actor id.
        actor: ActorId,
        /// Ability id.
        ability: String,
    },
    /// Add `count` references to a loose gameplay tag on an actor.
    AddLooseTag {
        /// Actor id.
        actor: ActorId,
        /// Tag to add.
        tag: GameplayTag,
        /// Reference count delta.
        count: u32,
    },
    /// Remove `count` references from a loose gameplay tag on an actor.
    RemoveLooseTag {
        /// Actor id.
        actor: ActorId,
        /// Tag to remove.
        tag: GameplayTag,
        /// Reference count delta.
        count: u32,
    },
    /// Apply a gameplay effect directly from `source` to `target`.
    ApplyEffect {
        /// Source/instigator actor id.
        source: ActorId,
        /// Target actor id.
        target: ActorId,
        /// Effect id in the pack.
        effect: String,
        /// Effect level.
        level: u32,
        /// Caller-supplied dynamic magnitudes.
        set_by_caller: BTreeMap<String, f64>,
    },
    /// Remove an active effect by handle.
    RemoveEffect {
        /// Target actor id.
        target: ActorId,
        /// Effect handle.
        handle: EffectHandle,
    },
    /// Remove all active effects on `target` whose asset or granted tags match `tags`.
    RemoveEffectsWithTags {
        /// Target actor id.
        target: ActorId,
        /// Matching tags to dispel.
        tags: GameplayTagContainer,
    },
    /// Activate a granted ability by id.
    ActivateAbility {
        /// Activating actor id.
        actor: ActorId,
        /// Ability id.
        ability: String,
        /// Targeting payload.
        targeting: TargetingData,
    },
    /// Activate a granted ability mapped to logical `input_binding`.
    ActivateByInput {
        /// Activating actor id.
        actor: ActorId,
        /// Logical input binding id (e.g. `"Input.Skill1"`).
        input: String,
        /// Targeting payload.
        targeting: TargetingData,
    },
    /// Cancel a specific active ability instance.
    CancelAbility {
        /// Owner actor id.
        actor: ActorId,
        /// Active instance id.
        instance: AbilityInstanceId,
    },
    /// Cancel all active abilities on `actor` whose `ability_tags` match `tags`.
    CancelAbilitiesWithTags {
        /// Owner actor id.
        actor: ActorId,
        /// Matching tags.
        tags: GameplayTagContainer,
    },
    /// End an active ability instance cleanly.
    EndAbility {
        /// Owner actor id.
        actor: ActorId,
        /// Active instance id.
        instance: AbilityInstanceId,
    },
    /// Deliver an abstract gameplay or animation montage event (wakes matching `WaitForEvent` tasks).
    SendGameplayEvent {
        /// Target actor listening for the event.
        actor: ActorId,
        /// Hierarchical event tag (e.g. `Montage.Fireball.Release`).
        event_tag: GameplayTag,
    },
    /// Directly set an attribute's base value on an actor (e.g. equipment/level-up sync).
    SetAttributeBase {
        /// Actor id.
        actor: ActorId,
        /// Attribute id.
        attribute: String,
        /// New base value.
        value: f64,
    },
}

/// Complete deterministic per-actor ability runtime state.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActorState {
    /// Attributes (base + current).
    pub attributes: ActorAttributes,
    /// Reference-counted active gameplay tags (loose + effects + abilities + cooldowns).
    pub tags: TagCountMap,
    /// Granted abilities indexed by ability id.
    pub granted_abilities: BTreeMap<String, GrantedAbility>,
    /// Active non-instant gameplay effects indexed by monotonic handle.
    pub active_effects: BTreeMap<EffectHandle, ActiveEffect>,
    /// Active running ability instances indexed by monotonic instance id.
    pub active_abilities: BTreeMap<AbilityInstanceId, AbilityInstance>,
    /// Active lightweight simple cooldowns indexed by ability id.
    pub cooldowns: BTreeMap<String, ActiveCooldown>,
    /// Queued buffered ability activations indexed by queue id.
    pub queued_activations: BTreeMap<u64, QueuedActivation>,
}

impl ActorState {
    fn write_hash(&self, hasher: &mut Sha256) {
        self.attributes.write_hash(hasher);
        self.tags.write_hash(hasher);

        hasher.update((self.granted_abilities.len() as u64).to_le_bytes());
        for (id, ga) in &self.granted_abilities {
            hash_str(hasher, id);
            hasher.update(ga.level.to_le_bytes());
        }

        hasher.update((self.active_effects.len() as u64).to_le_bytes());
        for eff in self.active_effects.values() {
            eff.write_hash(hasher);
        }

        hasher.update((self.active_abilities.len() as u64).to_le_bytes());
        for inst in self.active_abilities.values() {
            inst.write_hash(hasher);
        }

        hasher.update((self.cooldowns.len() as u64).to_le_bytes());
        for cd in self.cooldowns.values() {
            cd.write_hash(hasher);
        }

        hasher.update((self.queued_activations.len() as u64).to_le_bytes());
        for q in self.queued_activations.values() {
            q.write_hash(hasher);
        }
    }
}

/// Rollback-friendly full state snapshot of an [`AbilitySystem`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AbilitySnapshot {
    /// Snapshot schema version ([`ABILITY_SNAPSHOT_VERSION`]).
    pub version: u32,
    /// Canonical SHA-256 digest of the [`ValidatedAbilityPack`] that produced this snapshot.
    pub pack_hash: [u8; 32],
    /// Current simulation tick.
    pub tick: Tick,
    /// Next monotonic effect handle id.
    pub next_effect_handle: u64,
    /// Next monotonic ability instance id.
    pub next_ability_instance: u64,
    /// Next monotonic queue id.
    pub next_queue_id: u64,
    /// Complete actor runtime table.
    pub actors: BTreeMap<ActorId, ActorState>,
}

/// Error returned when [`AbilitySystem::restore`] rejects a corrupted or mismatched snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    /// Snapshot format version is unsupported.
    UnsupportedVersion {
        /// Version found in snapshot.
        found: u32,
        /// Expected version.
        expected: u32,
    },
    /// Snapshot was recorded against a different [`ValidatedAbilityPack`].
    PackHashMismatch,
    /// Snapshot contains invalid, unknown, or non-finite runtime state.
    InvalidState(String),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    f,
                    "unsupported ability snapshot version {found} (expected {expected})"
                )
            }
            Self::PackHashMismatch => {
                write!(f, "ability snapshot pack_hash does not match loaded pack")
            }
            Self::InvalidState(msg) => write!(f, "invalid ability snapshot state: {msg}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

/// Deterministic, rollback-capable gameplay ability simulation runtime.
pub struct AbilitySystem {
    pack: ValidatedAbilityPack,
    executions: ExecutionRegistry,
    tick: Tick,
    next_effect_handle: u64,
    next_ability_instance: u64,
    next_queue_id: u64,
    actors: BTreeMap<ActorId, ActorState>,
    events: Vec<AbilityEvent>,
}

impl AbilitySystem {
    /// Create a new ability system from a validated pack and execution calculation registry.
    pub fn new(pack: ValidatedAbilityPack, executions: ExecutionRegistry) -> Self {
        Self {
            pack,
            executions,
            tick: 0,
            next_effect_handle: 1,
            next_ability_instance: 1,
            next_queue_id: 1,
            actors: BTreeMap::new(),
            events: Vec::new(),
        }
    }

    /// Create an ability system using [`ExecutionRegistry::with_builtins`].
    pub fn with_builtins(pack: ValidatedAbilityPack) -> Self {
        Self::new(pack, ExecutionRegistry::with_builtins())
    }

    /// Current simulation tick.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// Loaded validated ability pack.
    pub fn pack(&self) -> &ValidatedAbilityPack {
        &self.pack
    }

    /// Registered pure-Rust execution calculations.
    pub fn executions(&self) -> &ExecutionRegistry {
        &self.executions
    }

    /// Mutable access to register additional execution calculations.
    pub fn executions_mut(&mut self) -> &mut ExecutionRegistry {
        &mut self.executions
    }

    /// Read-only actor state lookup.
    pub fn actor(&self, actor: ActorId) -> Option<&ActorState> {
        self.actors.get(&actor)
    }

    /// Iterate over all live actor ids in deterministic sorted order.
    pub fn actor_ids(&self) -> impl Iterator<Item = ActorId> + '_ {
        self.actors.keys().copied()
    }

    /// Read an actor's current effective attribute value.
    pub fn attribute_current(&self, actor: ActorId, attribute: &str) -> Option<f64> {
        self.actors.get(&actor)?.attributes.current(attribute)
    }

    /// Read an actor's permanent base attribute value.
    pub fn attribute_base(&self, actor: ActorId, attribute: &str) -> Option<f64> {
        self.actors.get(&actor)?.attributes.base(attribute)
    }

    /// Check whether an actor has a tag (hierarchical match).
    pub fn has_tag(&self, actor: ActorId, tag: &GameplayTag) -> bool {
        self.actors.get(&actor).is_some_and(|a| a.tags.has_tag(tag))
    }

    /// Remaining cooldown ticks for `ability_id` on `actor`, or `0` if ready.
    pub fn cooldown_remaining(&self, actor: ActorId, ability_id: &str) -> TickDuration {
        let Some(state) = self.actors.get(&actor) else {
            return 0;
        };
        let Some(def) = self.pack.abilities.get(ability_id) else {
            return 0;
        };
        self.compute_cooldown_remaining(state, def)
    }

    /// Drain events accumulated by direct imperative API calls outside [`Self::step`].
    pub fn drain_events(&mut self) -> Vec<AbilityEvent> {
        std::mem::take(&mut self.events)
    }

    /// Capture a rollback-friendly snapshot of the entire runtime state.
    pub fn snapshot(&self) -> AbilitySnapshot {
        AbilitySnapshot {
            version: ABILITY_SNAPSHOT_VERSION,
            pack_hash: self.pack.pack_hash,
            tick: self.tick,
            next_effect_handle: self.next_effect_handle,
            next_ability_instance: self.next_ability_instance,
            next_queue_id: self.next_queue_id,
            actors: self.actors.clone(),
        }
    }

    /// Atomically validate and restore a previously captured [`AbilitySnapshot`].
    pub fn restore(&mut self, snapshot: &AbilitySnapshot) -> Result<(), SnapshotError> {
        if snapshot.version != ABILITY_SNAPSHOT_VERSION {
            return Err(SnapshotError::UnsupportedVersion {
                found: snapshot.version,
                expected: ABILITY_SNAPSHOT_VERSION,
            });
        }
        if snapshot.pack_hash != self.pack.pack_hash {
            return Err(SnapshotError::PackHashMismatch);
        }
        for (&actor_id, state) in &snapshot.actors {
            if !state.attributes.all_finite() {
                return Err(SnapshotError::InvalidState(format!(
                    "actor {actor_id} has non-finite attribute value"
                )));
            }
            if state.tags.has_zero_entries() {
                return Err(SnapshotError::InvalidState(format!(
                    "actor {actor_id} has zero-count tag entry"
                )));
            }
            for ab_id in state.granted_abilities.keys() {
                if !self.pack.abilities.contains_key(ab_id) {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} grants unknown ability '{ab_id}'"
                    )));
                }
            }
            for (&handle, eff) in &state.active_effects {
                if handle >= snapshot.next_effect_handle {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} effect handle {handle} >= next_effect_handle"
                    )));
                }
                if !self.pack.effects.contains_key(&eff.effect_id) {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} references unknown effect '{}'",
                        eff.effect_id
                    )));
                }
                if eff.stacks == 0 {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} effect handle {handle} has 0 stacks"
                    )));
                }
                if eff.snapshots.values().any(|v| !v.is_finite())
                    || eff.set_by_caller.values().any(|v| !v.is_finite())
                {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} effect handle {handle} has non-finite scalars"
                    )));
                }
            }
            for (&inst_id, inst) in &state.active_abilities {
                if inst_id >= snapshot.next_ability_instance {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} ability instance {inst_id} >= next_ability_instance"
                    )));
                }
                if !self.pack.abilities.contains_key(&inst.ability_id) {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} active ability '{}' is unknown",
                        inst.ability_id
                    )));
                }
                if !inst.targeting.is_finite() {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} ability instance {inst_id} has non-finite targeting"
                    )));
                }
            }
            for (&qid, q) in &state.queued_activations {
                if qid >= snapshot.next_queue_id {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} queued id {qid} >= next_queue_id"
                    )));
                }
                if !self.pack.abilities.contains_key(&q.ability_id) {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} queued unknown ability '{}'",
                        q.ability_id
                    )));
                }
                if !q.targeting.is_finite() {
                    return Err(SnapshotError::InvalidState(format!(
                        "actor {actor_id} queued id {qid} has non-finite targeting"
                    )));
                }
            }
        }

        self.tick = snapshot.tick;
        self.next_effect_handle = snapshot.next_effect_handle;
        self.next_ability_instance = snapshot.next_ability_instance;
        self.next_queue_id = snapshot.next_queue_id;
        self.actors = snapshot.actors.clone();
        self.events.clear();
        Ok(())
    }

    /// Canonical SHA-256 hash of the complete deterministic simulation state.
    pub fn state_hash(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        self.write_state_hash(&mut h);
        h.finalize().into()
    }

    /// Canonical SHA-256 hash combining system state and caller-owned [`AbilityRng`] state.
    pub fn state_hash_with_rng(&self, rng: &AbilityRng) -> [u8; 32] {
        let mut h = Sha256::new();
        self.write_state_hash(&mut h);
        rng.write_hash(&mut h);
        h.finalize().into()
    }

    /// Lowercase hex-encoded [`Self::state_hash`].
    pub fn state_hash_hex(&self) -> String {
        self.state_hash()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn write_state_hash(&self, h: &mut Sha256) {
        h.update(b"AETHER_ABILITY_STATE_V1");
        h.update(self.pack.pack_hash);
        h.update(self.tick.to_le_bytes());
        h.update(self.next_effect_handle.to_le_bytes());
        h.update(self.next_ability_instance.to_le_bytes());
        h.update(self.next_queue_id.to_le_bytes());
        h.update((self.actors.len() as u64).to_le_bytes());
        for (&actor_id, state) in &self.actors {
            h.update(actor_id.to_le_bytes());
            state.write_hash(h);
        }
    }

    /// Advance the simulation by one deterministic fixed tick, applying `commands` in order.
    ///
    /// Returns all [`AbilityEvent`] records emitted during this tick.
    pub fn step(&mut self, commands: &[AbilityCommand], rng: &mut AbilityRng) -> Vec<AbilityEvent> {
        self.tick = self.tick.saturating_add(1);

        // 1. Apply incoming commands in deterministic order.
        for cmd in commands {
            self.execute_command(cmd, rng);
        }

        // 2. Retry queued activations whose blockers may already be clear.
        self.process_queued_activations(rng);

        // 3. Advance latent tasks on active abilities (WaitTicks / timeouts).
        self.tick_active_abilities(rng);

        // 4. Advance simple cooldowns and active gameplay effects (inhibition, periodic ticks, expiry).
        self.tick_cooldowns_and_effects(rng);

        // 5. Re-evaluate cross-actor live captures and ensure all attributes are up to date.
        self.recalculate_live_capture_dependents();

        // 6. Retry queued activations once more so abilities fire on the exact tick a cooldown ends.
        self.process_queued_activations(rng);

        self.drain_events()
    }

    /// Spawn a new actor with the specified attribute sets, initial tags, and granted abilities.
    pub fn spawn_actor(
        &mut self,
        actor: ActorId,
        attribute_sets: &[String],
        initial_tags: &[GameplayTag],
        granted_abilities: &[(String, u32)],
    ) {
        let mut state = ActorState::default();
        for set_id in attribute_sets {
            if let Some(set_def) = self.pack.attribute_sets.get(set_id) {
                for attr in &set_def.attributes {
                    state
                        .attributes
                        .insert(attr.id.clone(), AttributeValue::new(attr.base_value));
                }
            }
        }
        for tag in initial_tags {
            state.tags.add(tag.clone(), 1);
        }
        for (ab_id, level) in granted_abilities {
            if self.pack.abilities.contains_key(ab_id) {
                state.granted_abilities.insert(
                    ab_id.clone(),
                    GrantedAbility {
                        ability_id: ab_id.clone(),
                        level: (*level).max(1),
                    },
                );
            }
        }
        self.actors.insert(actor, state);
        self.events.push(AbilityEvent::ActorSpawned {
            tick: self.tick,
            actor,
        });
        // Initial evaluation computes derived attributes and clamps cleanly (without emitting spurious init deltas).
        self.recalculate_actor_silent(actor);
    }

    /// Spawn an actor directly from a named Lyra-style [`crate::loader::AbilitySetDef`] in the pack.
    pub fn spawn_actor_from_set(&mut self, actor: ActorId, ability_set_id: &str) -> bool {
        let Some(aset) = self.pack.ability_sets.get(ability_set_id).cloned() else {
            return false;
        };
        let abilities: Vec<(String, u32)> = aset
            .abilities
            .into_iter()
            .map(|e| (e.ability_id, e.level))
            .collect();
        self.spawn_actor(actor, &aset.attribute_sets, &aset.initial_tags, &abilities);
        true
    }

    /// Despawn an actor, cleaning up all active abilities and effects.
    pub fn despawn_actor(&mut self, actor: ActorId) -> bool {
        let Some(removed) = self.actors.remove(&actor) else {
            return false;
        };
        for inst in removed.active_abilities.values() {
            self.events.push(AbilityEvent::AbilityCancelled {
                tick: self.tick,
                actor,
                ability_id: inst.ability_id.clone(),
                instance_id: inst.instance_id,
                reason: CancelReason::ActorDespawned,
            });
        }
        for eff in removed.active_effects.values() {
            self.events.push(AbilityEvent::EffectRemoved {
                tick: self.tick,
                target: actor,
                handle: eff.handle,
                effect_id: eff.effect_id.clone(),
                reason: EffectRemovalReason::ActorDespawned,
            });
        }
        self.events.push(AbilityEvent::ActorDespawned {
            tick: self.tick,
            actor,
        });
        true
    }

    /// Grant an ability (or update its level) on an actor.
    pub fn grant_ability(&mut self, actor: ActorId, ability_id: &str, level: u32) -> bool {
        if !self.pack.abilities.contains_key(ability_id) {
            return false;
        }
        let Some(state) = self.actors.get_mut(&actor) else {
            return false;
        };
        state.granted_abilities.insert(
            ability_id.to_string(),
            GrantedAbility {
                ability_id: ability_id.to_string(),
                level: level.max(1),
            },
        );
        true
    }

    /// Revoke a granted ability from an actor.
    pub fn revoke_ability(&mut self, actor: ActorId, ability_id: &str) -> bool {
        let Some(state) = self.actors.get_mut(&actor) else {
            return false;
        };
        state.granted_abilities.remove(ability_id).is_some()
    }

    /// Add `count` references to a loose gameplay tag on an actor.
    pub fn add_loose_tag(
        &mut self,
        actor: ActorId,
        tag: GameplayTag,
        count: u32,
        rng: &mut AbilityRng,
    ) {
        if count == 0 || !self.actors.contains_key(&actor) {
            return;
        }
        self.mutate_actor_tag(actor, tag, count as i64, rng);
    }

    /// Remove `count` references from a loose gameplay tag on an actor.
    pub fn remove_loose_tag(
        &mut self,
        actor: ActorId,
        tag: &GameplayTag,
        count: u32,
        rng: &mut AbilityRng,
    ) {
        if count == 0 || !self.actors.contains_key(&actor) {
            return;
        }
        self.mutate_actor_tag(actor, tag.clone(), -(count as i64), rng);
    }

    /// Directly mutate an attribute base value and recalculate derived/clamped attributes.
    pub fn set_attribute_base(&mut self, actor: ActorId, attribute: &str, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let Some(state) = self.actors.get_mut(&actor) else {
            return false;
        };
        if state.attributes.set_base(attribute, value).is_none() {
            return false;
        }
        self.recalculate_actor(actor, None, None);
        true
    }

    /// Apply a gameplay effect from `source` to `target`.
    ///
    /// Returns `Some(EffectHandle)` for active duration/infinite effects, or `None` for instant or blocked effects.
    pub fn apply_effect(
        &mut self,
        source: ActorId,
        target: ActorId,
        effect_id: &str,
        level: u32,
        set_by_caller: BTreeMap<String, f64>,
        rng: &mut AbilityRng,
    ) -> Option<EffectHandle> {
        self.apply_effect_internal(
            source,
            target,
            effect_id,
            level.max(1),
            set_by_caller,
            rng,
            0,
        )
    }

    /// Remove an active effect by handle.
    pub fn remove_effect(
        &mut self,
        target: ActorId,
        handle: EffectHandle,
        reason: EffectRemovalReason,
        rng: &mut AbilityRng,
    ) -> bool {
        let Some(state) = self.actors.get_mut(&target) else {
            return false;
        };
        let Some(removed) = state.active_effects.remove(&handle) else {
            return false;
        };
        let granted_tags = if !removed.inhibited {
            self.pack
                .effects
                .get(&removed.effect_id)
                .map(|d| d.granted_tags.clone())
                .unwrap_or_default()
        } else {
            GameplayTagContainer::new()
        };

        self.events.push(AbilityEvent::EffectRemoved {
            tick: self.tick,
            target,
            handle,
            effect_id: removed.effect_id.clone(),
            reason,
        });

        for tag in granted_tags.iter() {
            self.mutate_actor_tag(target, tag.clone(), -1, rng);
        }
        self.recalculate_actor(target, Some(removed.source_actor), Some(&removed.effect_id));
        true
    }

    /// Remove all active effects on `target` whose `asset_tags` or `granted_tags` match `tags`.
    pub fn remove_effects_with_tags(
        &mut self,
        target: ActorId,
        tags: &GameplayTagContainer,
        rng: &mut AbilityRng,
    ) -> usize {
        if tags.is_empty() {
            return 0;
        }
        let matching_handles: Vec<EffectHandle> = match self.actors.get(&target) {
            Some(state) => state
                .active_effects
                .iter()
                .filter_map(|(&handle, active)| {
                    let def = self.pack.effects.get(&active.effect_id)?;
                    if def.asset_tags.has_any(tags) || def.granted_tags.has_any(tags) {
                        Some(handle)
                    } else {
                        None
                    }
                })
                .collect(),
            None => return 0,
        };
        let count = matching_handles.len();
        for handle in matching_handles {
            self.remove_effect(target, handle, EffectRemovalReason::Dispelled, rng);
        }
        count
    }

    /// Check whether `actor` can currently activate `ability_id` with `targeting`.
    pub fn can_activate_ability(
        &self,
        actor: ActorId,
        ability_id: &str,
        targeting: &TargetingData,
    ) -> Result<(), ActivationFailureReason> {
        let Some(state) = self.actors.get(&actor) else {
            return Err(ActivationFailureReason::ActorNotFound);
        };
        let Some(granted) = state.granted_abilities.get(ability_id) else {
            return Err(ActivationFailureReason::AbilityNotGranted);
        };
        let Some(def) = self.pack.abilities.get(ability_id) else {
            return Err(ActivationFailureReason::AbilityNotGranted);
        };

        if def.instancing == InstancingPolicy::InstancedPerActor
            && state
                .active_abilities
                .values()
                .any(|inst| inst.ability_id == ability_id)
        {
            return Err(ActivationFailureReason::AlreadyActive);
        }

        let cd_rem = self.compute_cooldown_remaining(state, def);
        if cd_rem > 0 {
            return Err(ActivationFailureReason::OnCooldown {
                remaining_ticks: cd_rem,
            });
        }

        if !state.tags.has_all(&def.activation_required_tags)
            || !state.tags.has_all(&def.source_required_tags)
        {
            return Err(ActivationFailureReason::MissingRequiredTags);
        }
        if state.tags.has_any(&def.activation_blocked_tags)
            || state.tags.has_any(&def.source_blocked_tags)
        {
            return Err(ActivationFailureReason::BlockedByTags);
        }

        for active in state.active_abilities.values() {
            if let Some(active_def) = self.pack.abilities.get(&active.ability_id) {
                if !active_def.block_abilities_with_tag.is_empty()
                    && def
                        .ability_tags
                        .has_any(&active_def.block_abilities_with_tag)
                {
                    return Err(ActivationFailureReason::BlockedByActiveAbility);
                }
            }
        }

        if !def.target_required_tags.is_empty() || !def.target_blocked_tags.is_empty() {
            let Some(target_id) = targeting.primary_target() else {
                return Err(ActivationFailureReason::TargetRequirementsNotMet);
            };
            let Some(target_state) = self.actors.get(&target_id) else {
                return Err(ActivationFailureReason::TargetRequirementsNotMet);
            };
            if !target_state.tags.has_all(&def.target_required_tags)
                || target_state.tags.has_any(&def.target_blocked_tags)
            {
                return Err(ActivationFailureReason::TargetRequirementsNotMet);
            }
        }

        self.check_ability_cost(state, def, granted.level)?;
        Ok(())
    }

    /// Attempt to activate `ability_id` on `actor` with `targeting`.
    pub fn activate_ability(
        &mut self,
        actor: ActorId,
        ability_id: &str,
        targeting: TargetingData,
        rng: &mut AbilityRng,
    ) -> ActivationOutcome {
        self.activate_ability_internal(actor, ability_id, targeting, true, rng)
    }

    /// Activate the granted ability bound to `input_binding` on `actor`.
    pub fn activate_by_input(
        &mut self,
        actor: ActorId,
        input_binding: &str,
        targeting: TargetingData,
        rng: &mut AbilityRng,
    ) -> ActivationOutcome {
        let matched = self.actors.get(&actor).and_then(|state| {
            state.granted_abilities.keys().find(|ab_id| {
                self.pack
                    .abilities
                    .get(ab_id.as_str())
                    .and_then(|d| d.input_binding.as_deref())
                    == Some(input_binding)
            })
        });
        let Some(ability_id) = matched.cloned() else {
            let reason = if self.actors.contains_key(&actor) {
                ActivationFailureReason::UnknownInputBinding
            } else {
                ActivationFailureReason::ActorNotFound
            };
            self.events.push(AbilityEvent::AbilityActivationFailed {
                tick: self.tick,
                actor,
                ability_id: input_binding.to_string(),
                reason: reason.clone(),
            });
            return ActivationOutcome::Failed(reason);
        };
        self.activate_ability(actor, &ability_id, targeting, rng)
    }

    /// Manually commit an active, uncommitted ability instance (pays cost and starts cooldown).
    pub fn commit_ability(
        &mut self,
        actor: ActorId,
        instance_id: AbilityInstanceId,
        rng: &mut AbilityRng,
    ) -> Result<(), ActivationFailureReason> {
        let (ability_id, level, already_committed) = match self
            .actors
            .get(&actor)
            .and_then(|s| s.active_abilities.get(&instance_id))
        {
            Some(inst) => (inst.ability_id.clone(), inst.level, inst.committed),
            None => return Err(ActivationFailureReason::ActorNotFound),
        };
        if already_committed {
            return Ok(());
        }
        self.commit_ability_resources(actor, &ability_id, level, Some(instance_id), rng)?;
        if let Some(inst) = self
            .actors
            .get_mut(&actor)
            .and_then(|s| s.active_abilities.get_mut(&instance_id))
        {
            inst.committed = true;
        }
        Ok(())
    }

    /// Cancel an active ability instance on `actor`.
    pub fn cancel_ability(
        &mut self,
        actor: ActorId,
        instance_id: AbilityInstanceId,
        reason: CancelReason,
        rng: &mut AbilityRng,
    ) -> bool {
        let Some(inst) = self
            .actors
            .get_mut(&actor)
            .and_then(|s| s.active_abilities.remove(&instance_id))
        else {
            return false;
        };
        let owned_tags = self
            .pack
            .abilities
            .get(&inst.ability_id)
            .map(|d| d.activation_owned_tags.clone())
            .unwrap_or_default();

        self.events.push(AbilityEvent::AbilityCancelled {
            tick: self.tick,
            actor,
            ability_id: inst.ability_id,
            instance_id,
            reason,
        });
        for tag in owned_tags.iter() {
            self.mutate_actor_tag(actor, tag.clone(), -1, rng);
        }
        true
    }

    /// Cancel all active abilities on `actor` whose `ability_tags` match `tags`.
    pub fn cancel_abilities_with_tags(
        &mut self,
        actor: ActorId,
        tags: &GameplayTagContainer,
        reason: CancelReason,
        rng: &mut AbilityRng,
    ) -> usize {
        if tags.is_empty() {
            return 0;
        }
        let to_cancel: Vec<AbilityInstanceId> = match self.actors.get(&actor) {
            Some(state) => state
                .active_abilities
                .iter()
                .filter_map(|(&inst_id, inst)| {
                    let def = self.pack.abilities.get(&inst.ability_id)?;
                    if def.ability_tags.has_any(tags) {
                        Some(inst_id)
                    } else {
                        None
                    }
                })
                .collect(),
            None => return 0,
        };
        let count = to_cancel.len();
        for inst_id in to_cancel {
            self.cancel_ability(actor, inst_id, reason, rng);
        }
        count
    }

    /// Cleanly end an active ability instance on `actor`.
    pub fn end_ability(
        &mut self,
        actor: ActorId,
        instance_id: AbilityInstanceId,
        rng: &mut AbilityRng,
    ) -> bool {
        let Some(inst) = self
            .actors
            .get_mut(&actor)
            .and_then(|s| s.active_abilities.remove(&instance_id))
        else {
            return false;
        };
        let owned_tags = self
            .pack
            .abilities
            .get(&inst.ability_id)
            .map(|d| d.activation_owned_tags.clone())
            .unwrap_or_default();

        self.events.push(AbilityEvent::AbilityEnded {
            tick: self.tick,
            actor,
            ability_id: inst.ability_id,
            instance_id: Some(instance_id),
        });
        for tag in owned_tags.iter() {
            self.mutate_actor_tag(actor, tag.clone(), -1, rng);
        }
        true
    }

    /// Deliver an abstract gameplay / animation montage event to `actor`,
    /// waking any active ability suspended in [`AbilityTaskState::WaitingForEvent`].
    pub fn send_gameplay_event(
        &mut self,
        actor: ActorId,
        event_tag: &GameplayTag,
        rng: &mut AbilityRng,
    ) -> usize {
        let waking: Vec<(AbilityInstanceId, usize)> = match self.actors.get(&actor) {
            Some(state) => state
                .active_abilities
                .iter()
                .filter_map(|(&inst_id, inst)| match &inst.task {
                    Some(AbilityTaskState::WaitingForEvent {
                        event_tag: expected,
                        ..
                    }) if event_tag.matches(expected) => {
                        Some((inst_id, inst.next_step.saturating_sub(1)))
                    }
                    _ => None,
                })
                .collect(),
            None => return 0,
        };
        let count = waking.len();
        for (inst_id, step_index) in waking {
            if let Some(inst) = self
                .actors
                .get_mut(&actor)
                .and_then(|s| s.active_abilities.get_mut(&inst_id))
            {
                inst.task = None;
            } else {
                continue;
            }
            self.events.push(AbilityEvent::AbilityTaskCompleted {
                tick: self.tick,
                actor,
                instance_id: inst_id,
                step_index,
                timed_out: false,
            });
            self.advance_ability_instance(actor, inst_id, rng);
        }
        count
    }

    // =========================================================================
    // Internal simulation machinery
    // =========================================================================

    fn execute_command(&mut self, cmd: &AbilityCommand, rng: &mut AbilityRng) {
        match cmd {
            AbilityCommand::SpawnActor {
                actor,
                attribute_sets,
                initial_tags,
                granted_abilities,
            } => self.spawn_actor(*actor, attribute_sets, initial_tags, granted_abilities),
            AbilityCommand::DespawnActor { actor } => {
                self.despawn_actor(*actor);
            }
            AbilityCommand::GrantAbility {
                actor,
                ability,
                level,
            } => {
                self.grant_ability(*actor, ability, *level);
            }
            AbilityCommand::RevokeAbility { actor, ability } => {
                self.revoke_ability(*actor, ability);
            }
            AbilityCommand::AddLooseTag { actor, tag, count } => {
                self.add_loose_tag(*actor, tag.clone(), *count, rng);
            }
            AbilityCommand::RemoveLooseTag { actor, tag, count } => {
                self.remove_loose_tag(*actor, tag, *count, rng);
            }
            AbilityCommand::ApplyEffect {
                source,
                target,
                effect,
                level,
                set_by_caller,
            } => {
                self.apply_effect(*source, *target, effect, *level, set_by_caller.clone(), rng);
            }
            AbilityCommand::RemoveEffect { target, handle } => {
                self.remove_effect(*target, *handle, EffectRemovalReason::Manual, rng);
            }
            AbilityCommand::RemoveEffectsWithTags { target, tags } => {
                self.remove_effects_with_tags(*target, tags, rng);
            }
            AbilityCommand::ActivateAbility {
                actor,
                ability,
                targeting,
            } => {
                self.activate_ability(*actor, ability, targeting.clone(), rng);
            }
            AbilityCommand::ActivateByInput {
                actor,
                input,
                targeting,
            } => {
                self.activate_by_input(*actor, input, targeting.clone(), rng);
            }
            AbilityCommand::CancelAbility { actor, instance } => {
                self.cancel_ability(*actor, *instance, CancelReason::Manual, rng);
            }
            AbilityCommand::CancelAbilitiesWithTags { actor, tags } => {
                self.cancel_abilities_with_tags(*actor, tags, CancelReason::Manual, rng);
            }
            AbilityCommand::EndAbility { actor, instance } => {
                self.end_ability(*actor, *instance, rng);
            }
            AbilityCommand::SendGameplayEvent { actor, event_tag } => {
                self.send_gameplay_event(*actor, event_tag, rng);
            }
            AbilityCommand::SetAttributeBase {
                actor,
                attribute,
                value,
            } => {
                self.set_attribute_base(*actor, attribute, *value);
            }
        }
    }

    fn alloc_effect_handle(&mut self) -> EffectHandle {
        let id = self.next_effect_handle;
        self.next_effect_handle = self.next_effect_handle.saturating_add(1);
        id
    }

    fn alloc_ability_instance(&mut self) -> AbilityInstanceId {
        let id = self.next_ability_instance;
        self.next_ability_instance = self.next_ability_instance.saturating_add(1);
        id
    }

    fn alloc_queue_id(&mut self) -> u64 {
        let id = self.next_queue_id;
        self.next_queue_id = self.next_queue_id.saturating_add(1);
        id
    }

    fn compute_cooldown_remaining(&self, state: &ActorState, def: &AbilityDef) -> TickDuration {
        let Some(ref cd) = def.cooldown else {
            return 0;
        };
        match cd {
            CooldownDef::Simple { .. } => state
                .cooldowns
                .get(&def.id)
                .map_or(0, |active| active.remaining_ticks(self.tick)),
            CooldownDef::Effect { effect_id } => {
                let mut max_rem = 0u64;
                for active in state.active_effects.values() {
                    if active.effect_id == *effect_id {
                        let rem = active.remaining_ticks(self.tick).unwrap_or(u64::MAX);
                        max_rem = max_rem.max(rem);
                    }
                }
                if max_rem > 0 {
                    return max_rem;
                }
                if let Some(cd_def) = self.pack.effects.get(effect_id) {
                    if !cd_def.granted_tags.is_empty() && state.tags.has_any(&cd_def.granted_tags) {
                        return 1;
                    }
                }
                0
            }
        }
    }

    fn check_ability_cost(
        &self,
        state: &ActorState,
        def: &AbilityDef,
        level: u32,
    ) -> Result<(), ActivationFailureReason> {
        let empty_snaps = BTreeMap::new();
        let empty_sbc = BTreeMap::new();

        // 1. Check inline attribute costs.
        for cost in &def.attribute_costs {
            let required = evaluate_magnitude(
                &cost.amount,
                level,
                &self.pack.curves,
                &empty_snaps,
                &empty_sbc,
                Some(&state.attributes),
                Some(&state.attributes),
            )
            .max(0.0);
            if required == 0.0 {
                continue;
            }
            let current = state.attributes.current(&cost.attribute).unwrap_or(0.0);
            let min_bound = self
                .pack
                .attributes
                .get(&cost.attribute)
                .and_then(|d| d.min_value)
                .unwrap_or(0.0);
            let available = (current - min_bound).max(0.0);
            if available + 1e-9 < required {
                return Err(ActivationFailureReason::InsufficientCost {
                    attribute: cost.attribute.clone(),
                    required,
                    available,
                });
            }
        }

        // 2. Check GAS cost_effect negative additive modifiers.
        if let Some(ref cost_eff_id) = def.cost_effect {
            if let Some(cost_eff) = self.pack.effects.get(cost_eff_id) {
                for m in &cost_eff.modifiers {
                    if m.op != ModifierOp::Add {
                        continue;
                    }
                    let delta = evaluate_magnitude(
                        &m.magnitude,
                        level,
                        &self.pack.curves,
                        &empty_snaps,
                        &empty_sbc,
                        Some(&state.attributes),
                        Some(&state.attributes),
                    );
                    if delta >= 0.0 {
                        continue;
                    }
                    let required = -delta;
                    let current = state.attributes.current(&m.attribute).unwrap_or(0.0);
                    let min_bound = self
                        .pack
                        .attributes
                        .get(&m.attribute)
                        .and_then(|d| d.min_value)
                        .unwrap_or(0.0);
                    let available = (current - min_bound).max(0.0);
                    if available + 1e-9 < required {
                        return Err(ActivationFailureReason::InsufficientCost {
                            attribute: m.attribute.clone(),
                            required,
                            available,
                        });
                    }
                }
            }
        }

        Ok(())
    }

    fn commit_ability_resources(
        &mut self,
        actor: ActorId,
        ability_id: &str,
        level: u32,
        instance_id: Option<AbilityInstanceId>,
        rng: &mut AbilityRng,
    ) -> Result<(), ActivationFailureReason> {
        let Some(def) = self.pack.abilities.get(ability_id).cloned() else {
            return Err(ActivationFailureReason::AbilityNotGranted);
        };
        let Some(state) = self.actors.get(&actor) else {
            return Err(ActivationFailureReason::ActorNotFound);
        };
        let cd_rem = self.compute_cooldown_remaining(state, &def);
        if cd_rem > 0 {
            return Err(ActivationFailureReason::OnCooldown {
                remaining_ticks: cd_rem,
            });
        }
        self.check_ability_cost(state, &def, level)?;

        // Pay inline attribute costs.
        let empty_snaps = BTreeMap::new();
        let empty_sbc = BTreeMap::new();
        let mut paid_inline = false;
        let inline_deductions: Vec<(String, f64)> = {
            let state = self.actors.get(&actor).expect("actor exists");
            def.attribute_costs
                .iter()
                .map(|c| {
                    let amt = evaluate_magnitude(
                        &c.amount,
                        level,
                        &self.pack.curves,
                        &empty_snaps,
                        &empty_sbc,
                        Some(&state.attributes),
                        Some(&state.attributes),
                    )
                    .max(0.0);
                    (c.attribute.clone(), amt)
                })
                .collect()
        };
        if let Some(state) = self.actors.get_mut(&actor) {
            for (attr, amt) in inline_deductions {
                if amt > 0.0 {
                    if let Some(base) = state.attributes.base(&attr) {
                        state.attributes.set_base(&attr, base - amt);
                        paid_inline = true;
                    }
                }
            }
        }
        if paid_inline {
            self.recalculate_actor(actor, Some(actor), None);
        }

        // Apply GAS cost_effect.
        if let Some(ref cost_eff_id) = def.cost_effect {
            self.apply_effect_internal(actor, actor, cost_eff_id, level, BTreeMap::new(), rng, 0);
        }

        // Start cooldown.
        if let Some(ref cd) = def.cooldown {
            match cd {
                CooldownDef::Effect { effect_id } => {
                    self.apply_effect_internal(
                        actor,
                        actor,
                        effect_id,
                        level,
                        BTreeMap::new(),
                        rng,
                        0,
                    );
                }
                CooldownDef::Simple {
                    duration_ticks,
                    tags,
                } => {
                    let cd_entry = ActiveCooldown {
                        ability_id: def.id.clone(),
                        started_at_tick: self.tick,
                        expires_at_tick: self.tick.saturating_add(*duration_ticks),
                        tags: tags.clone(),
                    };
                    let replaced = self
                        .actors
                        .get_mut(&actor)
                        .and_then(|s| s.cooldowns.insert(def.id.clone(), cd_entry));
                    if let Some(old_cd) = replaced {
                        for tag in old_cd.tags.iter() {
                            self.mutate_actor_tag(actor, tag.clone(), -1, rng);
                        }
                    }
                    for tag in tags.iter() {
                        self.mutate_actor_tag(actor, tag.clone(), 1, rng);
                    }
                }
            }
        }

        self.events.push(AbilityEvent::AbilityCommitted {
            tick: self.tick,
            actor,
            ability_id: def.id,
            instance_id,
        });
        Ok(())
    }

    fn activate_ability_internal(
        &mut self,
        actor: ActorId,
        ability_id: &str,
        targeting: TargetingData,
        allow_queue: bool,
        rng: &mut AbilityRng,
    ) -> ActivationOutcome {
        if let Err(reason) = self.can_activate_ability(actor, ability_id, &targeting) {
            if allow_queue && reason.is_queueable() {
                let queue_window = self
                    .pack
                    .abilities
                    .get(ability_id)
                    .map_or(0, |d| d.queue_window_ticks);
                if queue_window > 0 {
                    let qid = self.alloc_queue_id();
                    let expires = self.tick.saturating_add(queue_window);
                    if let Some(state) = self.actors.get_mut(&actor) {
                        // Deduplicate prior queued entries for the same ability.
                        state
                            .queued_activations
                            .retain(|_, q| q.ability_id != ability_id);
                        state.queued_activations.insert(
                            qid,
                            QueuedActivation {
                                queue_id: qid,
                                ability_id: ability_id.to_string(),
                                targeting,
                                queued_at_tick: self.tick,
                                expires_at_tick: expires,
                            },
                        );
                    }
                    self.events.push(AbilityEvent::AbilityQueued {
                        tick: self.tick,
                        actor,
                        ability_id: ability_id.to_string(),
                        queue_id: qid,
                        expires_at_tick: expires,
                    });
                    return ActivationOutcome::Queued(qid);
                }
            }
            self.events.push(AbilityEvent::AbilityActivationFailed {
                tick: self.tick,
                actor,
                ability_id: ability_id.to_string(),
                reason: reason.clone(),
            });
            return ActivationOutcome::Failed(reason);
        }

        let def = self.pack.abilities[ability_id].clone();
        let level = self.actors[&actor].granted_abilities[ability_id].level;

        // Cancel competing abilities before granting activation_owned_tags.
        if !def.cancel_abilities_with_tag.is_empty() {
            self.cancel_abilities_with_tags(
                actor,
                &def.cancel_abilities_with_tag,
                CancelReason::CancelledByAbility,
                rng,
            );
        }

        if def.instancing == InstancingPolicy::NonInstanced {
            // Stateless single-tick execution.
            for tag in def.activation_owned_tags.iter() {
                self.mutate_actor_tag(actor, tag.clone(), 1, rng);
            }
            self.events.push(AbilityEvent::AbilityActivated {
                tick: self.tick,
                actor,
                ability_id: def.id.clone(),
                instance_id: None,
            });
            let mut committed = false;
            if !def.has_explicit_commit()
                && self
                    .commit_ability_resources(actor, &def.id, level, None, rng)
                    .is_ok()
            {
                committed = true;
            }
            for step in &def.steps {
                match step {
                    AbilityStepDef::Commit => {
                        if !committed {
                            if self
                                .commit_ability_resources(actor, &def.id, level, None, rng)
                                .is_err()
                            {
                                break;
                            }
                            committed = true;
                        }
                    }
                    AbilityStepDef::ApplyEffects {
                        target,
                        effects,
                        set_by_caller,
                    } => {
                        let recipients = targeting.resolve_targets(*target, actor);
                        for recipient in recipients {
                            for eff_id in effects {
                                self.apply_effect_internal(
                                    actor,
                                    recipient,
                                    eff_id,
                                    level,
                                    set_by_caller.clone(),
                                    rng,
                                    0,
                                );
                            }
                        }
                    }
                    AbilityStepDef::EmitCue { cue_tag } => {
                        self.events.push(AbilityEvent::GameplayCue {
                            tick: self.tick,
                            source: actor,
                            target: targeting.primary_target().unwrap_or(actor),
                            cue_tag: cue_tag.clone(),
                        });
                    }
                    AbilityStepDef::WaitTicks { .. }
                    | AbilityStepDef::WaitForTag { .. }
                    | AbilityStepDef::WaitForEvent { .. } => {}
                }
            }
            self.events.push(AbilityEvent::AbilityEnded {
                tick: self.tick,
                actor,
                ability_id: def.id.clone(),
                instance_id: None,
            });
            for tag in def.activation_owned_tags.iter() {
                self.mutate_actor_tag(actor, tag.clone(), -1, rng);
            }
            return ActivationOutcome::Activated(None);
        }

        // InstancedPerActor or InstancedPerExecution
        let inst_id = self.alloc_ability_instance();
        let instance = AbilityInstance {
            instance_id: inst_id,
            ability_id: def.id.clone(),
            level,
            activated_at_tick: self.tick,
            committed: false,
            next_step: 0,
            task: None,
            targeting,
        };
        if let Some(state) = self.actors.get_mut(&actor) {
            state.active_abilities.insert(inst_id, instance);
        }
        for tag in def.activation_owned_tags.iter() {
            self.mutate_actor_tag(actor, tag.clone(), 1, rng);
        }
        self.events.push(AbilityEvent::AbilityActivated {
            tick: self.tick,
            actor,
            ability_id: def.id.clone(),
            instance_id: Some(inst_id),
        });

        if !def.has_explicit_commit() && self.commit_ability(actor, inst_id, rng).is_err() {
            self.cancel_ability(actor, inst_id, CancelReason::CommitFailed, rng);
            return ActivationOutcome::Activated(Some(inst_id));
        }

        self.advance_ability_instance(actor, inst_id, rng);
        ActivationOutcome::Activated(Some(inst_id))
    }

    fn advance_ability_instance(
        &mut self,
        actor: ActorId,
        instance_id: AbilityInstanceId,
        rng: &mut AbilityRng,
    ) {
        loop {
            let (ability_id, level, next_step, targeting) = match self
                .actors
                .get(&actor)
                .and_then(|s| s.active_abilities.get(&instance_id))
            {
                Some(inst) => {
                    if inst.task.is_some() {
                        return;
                    }
                    (
                        inst.ability_id.clone(),
                        inst.level,
                        inst.next_step,
                        inst.targeting.clone(),
                    )
                }
                None => return,
            };

            let Some(def) = self.pack.abilities.get(&ability_id).cloned() else {
                self.end_ability(actor, instance_id, rng);
                return;
            };

            if next_step >= def.steps.len() {
                self.end_ability(actor, instance_id, rng);
                return;
            }

            let step = def.steps[next_step].clone();
            if let Some(inst) = self
                .actors
                .get_mut(&actor)
                .and_then(|s| s.active_abilities.get_mut(&instance_id))
            {
                inst.next_step = next_step + 1;
            } else {
                return;
            }

            match step {
                AbilityStepDef::Commit => {
                    if self.commit_ability(actor, instance_id, rng).is_err() {
                        self.cancel_ability(actor, instance_id, CancelReason::CommitFailed, rng);
                        return;
                    }
                }
                AbilityStepDef::ApplyEffects {
                    target,
                    effects,
                    set_by_caller,
                } => {
                    let recipients = targeting.resolve_targets(target, actor);
                    for recipient in recipients {
                        for eff_id in &effects {
                            self.apply_effect_internal(
                                actor,
                                recipient,
                                eff_id,
                                level,
                                set_by_caller.clone(),
                                rng,
                                0,
                            );
                        }
                    }
                    // If applying an effect cancelled this ability via cancel_on_tags, loop check exits cleanly.
                }
                AbilityStepDef::EmitCue { cue_tag } => {
                    self.events.push(AbilityEvent::GameplayCue {
                        tick: self.tick,
                        source: actor,
                        target: targeting.primary_target().unwrap_or(actor),
                        cue_tag,
                    });
                }
                AbilityStepDef::WaitTicks { ticks } => {
                    if let Some(inst) = self
                        .actors
                        .get_mut(&actor)
                        .and_then(|s| s.active_abilities.get_mut(&instance_id))
                    {
                        inst.task = Some(AbilityTaskState::WaitingTicks {
                            remaining_ticks: ticks,
                        });
                    }
                    self.events.push(AbilityEvent::AbilityTaskStarted {
                        tick: self.tick,
                        actor,
                        instance_id,
                        step_index: next_step,
                    });
                    return;
                }
                AbilityStepDef::WaitForTag {
                    tag,
                    event,
                    timeout_ticks,
                } => {
                    let timeout_at_tick = timeout_ticks.map(|d| self.tick.saturating_add(d));
                    if let Some(inst) = self
                        .actors
                        .get_mut(&actor)
                        .and_then(|s| s.active_abilities.get_mut(&instance_id))
                    {
                        inst.task = Some(AbilityTaskState::WaitingForTag {
                            tag,
                            event,
                            timeout_at_tick,
                        });
                    }
                    self.events.push(AbilityEvent::AbilityTaskStarted {
                        tick: self.tick,
                        actor,
                        instance_id,
                        step_index: next_step,
                    });
                    return;
                }
                AbilityStepDef::WaitForEvent {
                    event_tag,
                    timeout_ticks,
                    cancel_on_timeout,
                } => {
                    let timeout_at_tick = timeout_ticks.map(|d| self.tick.saturating_add(d));
                    if let Some(inst) = self
                        .actors
                        .get_mut(&actor)
                        .and_then(|s| s.active_abilities.get_mut(&instance_id))
                    {
                        inst.task = Some(AbilityTaskState::WaitingForEvent {
                            event_tag,
                            timeout_at_tick,
                            cancel_on_timeout,
                        });
                    }
                    self.events.push(AbilityEvent::AbilityTaskStarted {
                        tick: self.tick,
                        actor,
                        instance_id,
                        step_index: next_step,
                    });
                    return;
                }
            }
        }
    }

    fn process_queued_activations(&mut self, rng: &mut AbilityRng) {
        let actor_ids: Vec<ActorId> = self.actors.keys().copied().collect();
        for actor in actor_ids {
            let queued_keys: Vec<u64> = self
                .actors
                .get(&actor)
                .map(|s| s.queued_activations.keys().copied().collect())
                .unwrap_or_default();
            for qid in queued_keys {
                let entry = match self
                    .actors
                    .get(&actor)
                    .and_then(|s| s.queued_activations.get(&qid))
                {
                    Some(q) => q.clone(),
                    None => continue,
                };
                if self.tick > entry.expires_at_tick {
                    if let Some(state) = self.actors.get_mut(&actor) {
                        state.queued_activations.remove(&qid);
                    }
                    continue;
                }
                if self
                    .can_activate_ability(actor, &entry.ability_id, &entry.targeting)
                    .is_ok()
                {
                    if let Some(state) = self.actors.get_mut(&actor) {
                        state.queued_activations.remove(&qid);
                    }
                    self.activate_ability_internal(
                        actor,
                        &entry.ability_id,
                        entry.targeting,
                        false,
                        rng,
                    );
                }
            }
        }
    }

    fn tick_active_abilities(&mut self, rng: &mut AbilityRng) {
        let actor_ids: Vec<ActorId> = self.actors.keys().copied().collect();
        for actor in actor_ids {
            let inst_ids: Vec<AbilityInstanceId> = self
                .actors
                .get(&actor)
                .map(|s| s.active_abilities.keys().copied().collect())
                .unwrap_or_default();
            for inst_id in inst_ids {
                enum TaskAction {
                    None,
                    Resume { step_index: usize, timed_out: bool },
                    CancelTimeout { step_index: usize },
                }

                let action = {
                    let Some(inst) = self
                        .actors
                        .get_mut(&actor)
                        .and_then(|s| s.active_abilities.get_mut(&inst_id))
                    else {
                        continue;
                    };
                    let step_index = inst.next_step.saturating_sub(1);
                    match inst.task.as_mut() {
                        Some(AbilityTaskState::WaitingTicks { remaining_ticks }) => {
                            *remaining_ticks = remaining_ticks.saturating_sub(1);
                            if *remaining_ticks == 0 {
                                inst.task = None;
                                TaskAction::Resume {
                                    step_index,
                                    timed_out: false,
                                }
                            } else {
                                TaskAction::None
                            }
                        }
                        Some(AbilityTaskState::WaitingForTag {
                            timeout_at_tick: Some(deadline),
                            ..
                        }) if self.tick >= *deadline => {
                            inst.task = None;
                            TaskAction::Resume {
                                step_index,
                                timed_out: true,
                            }
                        }
                        Some(AbilityTaskState::WaitingForEvent {
                            timeout_at_tick: Some(deadline),
                            cancel_on_timeout,
                            ..
                        }) if self.tick >= *deadline => {
                            let cancel = *cancel_on_timeout;
                            inst.task = None;
                            if cancel {
                                TaskAction::CancelTimeout { step_index }
                            } else {
                                TaskAction::Resume {
                                    step_index,
                                    timed_out: true,
                                }
                            }
                        }
                        _ => TaskAction::None,
                    }
                };

                match action {
                    TaskAction::None => {}
                    TaskAction::Resume {
                        step_index,
                        timed_out,
                    } => {
                        self.events.push(AbilityEvent::AbilityTaskCompleted {
                            tick: self.tick,
                            actor,
                            instance_id: inst_id,
                            step_index,
                            timed_out,
                        });
                        self.advance_ability_instance(actor, inst_id, rng);
                    }
                    TaskAction::CancelTimeout { step_index } => {
                        self.events.push(AbilityEvent::AbilityTaskCompleted {
                            tick: self.tick,
                            actor,
                            instance_id: inst_id,
                            step_index,
                            timed_out: true,
                        });
                        self.cancel_ability(actor, inst_id, CancelReason::TaskTimeout, rng);
                    }
                }
            }
        }
    }

    fn tick_cooldowns_and_effects(&mut self, rng: &mut AbilityRng) {
        let actor_ids: Vec<ActorId> = self.actors.keys().copied().collect();
        for actor in actor_ids {
            // 1. Expire simple cooldowns.
            let expired_cds: Vec<String> = self
                .actors
                .get(&actor)
                .map(|s| {
                    s.cooldowns
                        .iter()
                        .filter(|(_, cd)| self.tick >= cd.expires_at_tick)
                        .map(|(k, _)| k.clone())
                        .collect()
                })
                .unwrap_or_default();
            for ab_id in expired_cds {
                if let Some(cd) = self
                    .actors
                    .get_mut(&actor)
                    .and_then(|s| s.cooldowns.remove(&ab_id))
                {
                    for tag in cd.tags.iter() {
                        self.mutate_actor_tag(actor, tag.clone(), -1, rng);
                    }
                }
            }

            // 2. Tick active effects in deterministic handle order.
            let handles: Vec<EffectHandle> = self
                .actors
                .get(&actor)
                .map(|s| s.active_effects.keys().copied().collect())
                .unwrap_or_default();

            for handle in handles {
                // Re-fetch each iteration in case an earlier periodic effect dispelled this one.
                let active_snapshot = match self
                    .actors
                    .get(&actor)
                    .and_then(|s| s.active_effects.get(&handle))
                {
                    Some(a) => a.clone(),
                    None => continue,
                };
                let Some(def) = self.pack.effects.get(&active_snapshot.effect_id).cloned() else {
                    continue;
                };

                // Periodic tick (fires before expiration on the exact final tick if aligned).
                if let (Some(periodic), Some(next_tick)) =
                    (def.periodic, active_snapshot.next_period_tick)
                {
                    if !active_snapshot.inhibited && self.tick >= next_tick {
                        if let Some(slot) = self
                            .actors
                            .get_mut(&actor)
                            .and_then(|s| s.active_effects.get_mut(&handle))
                        {
                            slot.next_period_tick =
                                Some(next_tick.saturating_add(periodic.period_ticks));
                        }
                        self.execute_periodic_tick(actor, handle, &def, rng);
                    }
                }

                // Expiration check (re-fetch in case periodic tick removed/refreshed this effect).
                let exp_info = self
                    .actors
                    .get(&actor)
                    .and_then(|s| s.active_effects.get(&handle))
                    .map(|a| (a.expires_at_tick, a.stacks, a.duration_ticks));
                if let Some((Some(expires_at), stacks, duration_ticks)) = exp_info {
                    if self.tick >= expires_at {
                        let decay_one = def.stacking.as_ref().is_some_and(|st| {
                            st.expiration == StackExpiration::RemoveSingleStackAndRefresh
                                && stacks > 1
                        });
                        if decay_one {
                            let new_stacks = stacks - 1;
                            if let Some(slot) = self
                                .actors
                                .get_mut(&actor)
                                .and_then(|s| s.active_effects.get_mut(&handle))
                            {
                                slot.stacks = new_stacks;
                                if let Some(dur) = duration_ticks {
                                    slot.expires_at_tick = Some(self.tick.saturating_add(dur));
                                }
                            }
                            self.events.push(AbilityEvent::EffectStacked {
                                tick: self.tick,
                                target: actor,
                                handle,
                                effect_id: def.id.clone(),
                                old_stacks: stacks,
                                new_stacks,
                            });
                            self.recalculate_actor(
                                actor,
                                Some(active_snapshot.source_actor),
                                Some(&def.id),
                            );
                        } else {
                            self.remove_effect(actor, handle, EffectRemovalReason::Expired, rng);
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_effect_internal(
        &mut self,
        source: ActorId,
        target: ActorId,
        effect_id: &str,
        level: u32,
        set_by_caller: BTreeMap<String, f64>,
        rng: &mut AbilityRng,
        depth: usize,
    ) -> Option<EffectHandle> {
        if depth > MAX_EFFECT_CHAIN_DEPTH {
            self.events.push(AbilityEvent::EffectBlocked {
                tick: self.tick,
                source,
                target,
                effect_id: effect_id.to_string(),
                reason: EffectBlockReason::ChainDepthExceeded,
            });
            return None;
        }
        let Some(def) = self.pack.effects.get(effect_id).cloned() else {
            self.events.push(AbilityEvent::EffectBlocked {
                tick: self.tick,
                source,
                target,
                effect_id: effect_id.to_string(),
                reason: EffectBlockReason::UnknownEffect,
            });
            return None;
        };
        let Some(target_state) = self.actors.get(&target) else {
            self.events.push(AbilityEvent::EffectBlocked {
                tick: self.tick,
                source,
                target,
                effect_id: effect_id.to_string(),
                reason: EffectBlockReason::TargetNotFound,
            });
            return None;
        };

        if !def.application_immunity_tags.is_empty()
            && target_state.tags.has_any(&def.application_immunity_tags)
        {
            self.events.push(AbilityEvent::EffectBlocked {
                tick: self.tick,
                source,
                target,
                effect_id: def.id.clone(),
                reason: EffectBlockReason::Immune,
            });
            return None;
        }
        if !def.application_tag_requirements.is_empty()
            && !def
                .application_tag_requirements
                .is_satisfied_by(&target_state.tags)
        {
            self.events.push(AbilityEvent::EffectBlocked {
                tick: self.tick,
                source,
                target,
                effect_id: def.id.clone(),
                reason: EffectBlockReason::TagRequirementsNotMet,
            });
            return None;
        }

        // Remove matching effects prior to applying the new effect (e.g. Cleanse).
        if !def.remove_effects_with_tags.is_empty() {
            self.remove_effects_with_tags(target, &def.remove_effects_with_tags, rng);
        }

        // Emit abstract presentation cues.
        for cue in def.cue_tags.iter() {
            self.events.push(AbilityEvent::GameplayCue {
                tick: self.tick,
                source,
                target,
                cue_tag: cue.clone(),
            });
        }

        let snapshots = {
            let src_attrs = self.actors.get(&source).map(|a| &a.attributes);
            let tgt_attrs = self.actors.get(&target).map(|a| &a.attributes);
            capture_snapshots(&def, src_attrs, tgt_attrs)
        };

        match def.duration {
            EffectDurationPolicy::Instant => {
                self.events.push(AbilityEvent::EffectApplied {
                    tick: self.tick,
                    source,
                    target,
                    effect_id: def.id.clone(),
                    handle: None,
                    stacks: 1,
                });
                self.execute_effect_payload(
                    source,
                    target,
                    &def,
                    level,
                    1,
                    &snapshots,
                    &set_by_caller,
                    rng,
                    depth,
                );
                None
            }
            EffectDurationPolicy::HasDuration { duration_ticks } => self.apply_persistent_effect(
                source,
                target,
                &def,
                level,
                Some(duration_ticks),
                snapshots,
                set_by_caller,
                rng,
                depth,
            ),
            EffectDurationPolicy::Infinite => self.apply_persistent_effect(
                source,
                target,
                &def,
                level,
                None,
                snapshots,
                set_by_caller,
                rng,
                depth,
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_persistent_effect(
        &mut self,
        source: ActorId,
        target: ActorId,
        def: &EffectDef,
        level: u32,
        duration_ticks: Option<TickDuration>,
        snapshots: BTreeMap<crate::effects::CaptureKey, f64>,
        set_by_caller: BTreeMap<String, f64>,
        rng: &mut AbilityRng,
        depth: usize,
    ) -> Option<EffectHandle> {
        // Check stacking rules for existing matching active handle.
        if let Some(ref stacking) = def.stacking {
            if stacking.kind != StackingType::None {
                let existing_handle = self.actors.get(&target).and_then(|state| {
                    state
                        .active_effects
                        .iter()
                        .find(|(_, active)| {
                            active.effect_id == def.id
                                && (stacking.kind == StackingType::AggregateByTarget
                                    || active.source_actor == source)
                        })
                        .map(|(&h, _)| h)
                });

                if let Some(handle) = existing_handle {
                    let (old_stacks, overflowed) = {
                        let active = self.actors[&target].active_effects[&handle].clone();
                        (active.stacks, active.stacks >= stacking.limit)
                    };

                    if overflowed {
                        self.events.push(AbilityEvent::EffectOverflow {
                            tick: self.tick,
                            target,
                            handle,
                            effect_id: def.id.clone(),
                            stacks: old_stacks,
                        });
                        for overflow_id in &stacking.overflow_effects {
                            self.apply_effect_internal(
                                source,
                                target,
                                overflow_id,
                                level,
                                BTreeMap::new(),
                                rng,
                                depth + 1,
                            );
                        }
                        if stacking.deny_overflow_application {
                            return Some(handle);
                        }
                    } else {
                        let new_stacks = old_stacks + 1;
                        if let Some(slot) = self
                            .actors
                            .get_mut(&target)
                            .and_then(|s| s.active_effects.get_mut(&handle))
                        {
                            slot.stacks = new_stacks;
                            slot.level = slot.level.max(level);
                            slot.snapshots = snapshots;
                            for (k, v) in set_by_caller {
                                slot.set_by_caller.insert(k, v);
                            }
                        }
                        self.events.push(AbilityEvent::EffectStacked {
                            tick: self.tick,
                            target,
                            handle,
                            effect_id: def.id.clone(),
                            old_stacks,
                            new_stacks,
                        });
                    }

                    // Duration refresh / extend and period reset.
                    if let Some(slot) = self
                        .actors
                        .get_mut(&target)
                        .and_then(|s| s.active_effects.get_mut(&handle))
                    {
                        if let Some(dur) = duration_ticks {
                            match stacking.duration_refresh {
                                StackDurationRefresh::RefreshOnApplication => {
                                    slot.expires_at_tick = Some(self.tick.saturating_add(dur));
                                }
                                StackDurationRefresh::ExtendByDuration { max_duration_ticks } => {
                                    let current_rem = slot
                                        .expires_at_tick
                                        .unwrap_or(self.tick)
                                        .saturating_sub(self.tick);
                                    let extended = current_rem.saturating_add(dur);
                                    let final_rem = max_duration_ticks
                                        .map_or(extended, |cap| extended.min(cap));
                                    slot.expires_at_tick =
                                        Some(self.tick.saturating_add(final_rem));
                                }
                                StackDurationRefresh::NeverRefresh => {}
                            }
                        }
                        if let Some(periodic) = def.periodic {
                            if stacking.period_reset == StackPeriodReset::ResetOnApplication {
                                slot.next_period_tick =
                                    Some(self.tick.saturating_add(periodic.period_ticks));
                            }
                        }
                    }

                    self.recalculate_actor(target, Some(source), Some(&def.id));
                    return Some(handle);
                }
            }
        }

        // Brand-new active effect instance.
        let handle = self.alloc_effect_handle();
        let inhibited = self.actors.get(&target).is_some_and(|s| {
            !def.ongoing_tag_requirements.is_empty()
                && !def.ongoing_tag_requirements.is_satisfied_by(&s.tags)
        });
        let expires_at_tick = duration_ticks.map(|d| self.tick.saturating_add(d));
        let next_period_tick = def
            .periodic
            .map(|p| self.tick.saturating_add(p.period_ticks));

        let active = ActiveEffect {
            handle,
            effect_id: def.id.clone(),
            source_actor: source,
            level,
            stacks: 1,
            applied_at_tick: self.tick,
            duration_ticks,
            expires_at_tick,
            next_period_tick,
            inhibited,
            snapshots,
            set_by_caller,
        };
        if let Some(state) = self.actors.get_mut(&target) {
            state.active_effects.insert(handle, active);
        }
        self.events.push(AbilityEvent::EffectApplied {
            tick: self.tick,
            source,
            target,
            effect_id: def.id.clone(),
            handle: Some(handle),
            stacks: 1,
        });

        if !inhibited {
            for tag in def.granted_tags.iter() {
                self.mutate_actor_tag(target, tag.clone(), 1, rng);
            }
        }

        if let Some(periodic) = def.periodic {
            if periodic.execute_on_application && !inhibited {
                self.execute_periodic_tick(target, handle, def, rng);
            }
        }

        self.recalculate_actor(target, Some(source), Some(&def.id));
        Some(handle)
    }

    fn execute_periodic_tick(
        &mut self,
        target: ActorId,
        handle: EffectHandle,
        def: &EffectDef,
        rng: &mut AbilityRng,
    ) {
        let Some(active) = self
            .actors
            .get(&target)
            .and_then(|s| s.active_effects.get(&handle))
            .cloned()
        else {
            return;
        };
        self.events.push(AbilityEvent::EffectPeriodicTick {
            tick: self.tick,
            target,
            handle,
            effect_id: def.id.clone(),
            stacks: active.stacks,
        });
        self.execute_effect_payload(
            active.source_actor,
            target,
            def,
            active.level,
            active.stacks,
            &active.snapshots,
            &active.set_by_caller,
            rng,
            0,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_effect_payload(
        &mut self,
        source: ActorId,
        target: ActorId,
        def: &EffectDef,
        level: u32,
        stacks: u32,
        snapshots: &BTreeMap<crate::effects::CaptureKey, f64>,
        set_by_caller: &BTreeMap<String, f64>,
        rng: &mut AbilityRng,
        depth: usize,
    ) {
        let empty_tags = TagCountMap::new();

        // 1. Apply direct modifiers to target base values (instant or periodic tick).
        let base_deltas: Vec<(String, ModifierOp, f64)> = {
            let src = self.actors.get(&source);
            let Some(tgt) = self.actors.get(&target) else {
                return;
            };
            let src_tags = src.map_or(&empty_tags, |a| &a.tags);
            let src_attrs = src.map(|a| &a.attributes);
            let mut out = Vec::new();
            for m in &def.modifiers {
                if !m.source_tags.is_empty() && !m.source_tags.is_satisfied_by(src_tags) {
                    continue;
                }
                if !m.target_tags.is_empty() && !m.target_tags.is_satisfied_by(&tgt.tags) {
                    continue;
                }
                let raw_mag = evaluate_magnitude(
                    &m.magnitude,
                    level,
                    &self.pack.curves,
                    snapshots,
                    set_by_caller,
                    src_attrs,
                    Some(&tgt.attributes),
                );
                let mag = if m.scale_by_stacks {
                    scale_magnitude_for_stacks(m.op, raw_mag, stacks)
                } else {
                    raw_mag
                };
                out.push((m.attribute.clone(), m.op, mag));
            }
            out
        };

        if !base_deltas.is_empty() {
            if let Some(tgt) = self.actors.get_mut(&target) {
                for (attr_id, op, mag) in base_deltas {
                    if let Some(base) = tgt.attributes.base(&attr_id) {
                        let next_base = apply_instant_op(base, op, mag);
                        tgt.attributes.set_base(&attr_id, next_base);
                    }
                }
            }
            self.recalculate_actor(target, Some(source), Some(&def.id));
        }

        // 2. Run pure-Rust execution calculations.
        let mut chained_effects: Vec<String> = Vec::new();
        for exec_ref in &def.executions {
            let Some(calc) = self.executions.get(&exec_ref.id) else {
                continue;
            };
            let output = {
                let src = self.actors.get(&source);
                let Some(tgt) = self.actors.get(&target) else {
                    break;
                };
                let src_attrs = src.map(|a| &a.attributes);
                let src_tags = src.map_or(&empty_tags, |a| &a.tags);
                let mut captures = BTreeMap::new();
                for cap in &exec_ref.captures {
                    let val = resolve_capture(cap, snapshots, src_attrs, Some(&tgt.attributes));
                    captures.insert((cap.source, cap.attribute.clone()), val);
                }
                let ctx = ExecutionContext {
                    tick: self.tick,
                    source_actor: source,
                    target_actor: target,
                    effect_id: &def.id,
                    level,
                    stacks,
                    effect_tags: &def.asset_tags,
                    source_tags: src_tags,
                    target_tags: &tgt.tags,
                    captures,
                    params: &exec_ref.params,
                    set_by_caller,
                    curves: &self.pack.curves,
                };
                calc.execute(&ctx, rng)
            };

            for notice in output.notices {
                self.events.push(AbilityEvent::ExecutionNotice {
                    tick: self.tick,
                    source,
                    target,
                    effect_id: def.id.clone(),
                    notice,
                });
            }

            if !output.modifiers.is_empty() {
                if let Some(tgt) = self.actors.get_mut(&target) {
                    for m in output.modifiers {
                        if let Some(base) = tgt.attributes.base(&m.attribute) {
                            let next_base = apply_instant_op(base, m.op, m.magnitude);
                            tgt.attributes.set_base(&m.attribute, next_base);
                        }
                    }
                }
                self.recalculate_actor(target, Some(source), Some(&def.id));
            }

            chained_effects.extend(output.triggered_effects);
        }

        for trig_id in chained_effects {
            self.apply_effect_internal(
                source,
                target,
                &trig_id,
                level,
                BTreeMap::new(),
                rng,
                depth + 1,
            );
        }
    }

    fn mutate_actor_tag(
        &mut self,
        actor: ActorId,
        tag: GameplayTag,
        delta: i64,
        rng: &mut AbilityRng,
    ) {
        let change = {
            let Some(state) = self.actors.get_mut(&actor) else {
                return;
            };
            if delta > 0 {
                state.tags.add(tag.clone(), delta as u32)
            } else if delta < 0 {
                state.tags.remove(&tag, (-delta) as u32)
            } else {
                return;
            }
        };
        if change.old_count == change.new_count {
            return;
        }
        self.events.push(AbilityEvent::TagChanged {
            tick: self.tick,
            actor,
            tag: tag.clone(),
            old_count: change.old_count,
            new_count: change.new_count,
        });

        // 1. Update ongoing tag inhibition on active effects for this actor.
        self.refresh_effect_inhibition(actor, rng);

        // 2. Wake WaitForTag ability tasks if tag transitioned 0 -> >0 or >0 -> 0.
        if change.became_present() || change.became_absent() {
            let waking: Vec<(AbilityInstanceId, usize)> = match self.actors.get(&actor) {
                Some(state) => state
                    .active_abilities
                    .iter()
                    .filter_map(|(&inst_id, inst)| match &inst.task {
                        Some(AbilityTaskState::WaitingForTag {
                            tag: watched,
                            event,
                            ..
                        }) if tag.matches(watched) => {
                            let fired = match event {
                                TagWaitKind::Added => {
                                    change.became_present() && state.tags.has_tag(watched)
                                }
                                TagWaitKind::Removed => {
                                    change.became_absent() && !state.tags.has_tag(watched)
                                }
                            };
                            if fired {
                                Some((inst_id, inst.next_step.saturating_sub(1)))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    })
                    .collect(),
                None => Vec::new(),
            };
            for (inst_id, step_index) in waking {
                if let Some(inst) = self
                    .actors
                    .get_mut(&actor)
                    .and_then(|s| s.active_abilities.get_mut(&inst_id))
                {
                    inst.task = None;
                } else {
                    continue;
                }
                self.events.push(AbilityEvent::AbilityTaskCompleted {
                    tick: self.tick,
                    actor,
                    instance_id: inst_id,
                    step_index,
                    timed_out: false,
                });
                self.advance_ability_instance(actor, inst_id, rng);
            }
        }

        // 3. Cancel active abilities whose cancel_on_tags match newly acquired tags.
        if change.became_present() {
            let to_cancel: Vec<AbilityInstanceId> = match self.actors.get(&actor) {
                Some(state) => state
                    .active_abilities
                    .iter()
                    .filter_map(|(&inst_id, inst)| {
                        let def = self.pack.abilities.get(&inst.ability_id)?;
                        if !def.cancel_on_tags.is_empty() && state.tags.has_any(&def.cancel_on_tags)
                        {
                            Some(inst_id)
                        } else {
                            None
                        }
                    })
                    .collect(),
                None => Vec::new(),
            };
            for inst_id in to_cancel {
                self.cancel_ability(actor, inst_id, CancelReason::CancelledByTag, rng);
            }
        }

        // 4. Conditional tag-gated attribute modifiers may have toggled; recalculate actor.
        self.recalculate_actor(actor, None, None);
    }

    fn refresh_effect_inhibition(&mut self, actor: ActorId, rng: &mut AbilityRng) {
        let transitions: Vec<(EffectHandle, bool, GameplayTagContainer)> = {
            let Some(state) = self.actors.get(&actor) else {
                return;
            };
            state
                .active_effects
                .iter()
                .filter_map(|(&handle, active)| {
                    let def = self.pack.effects.get(&active.effect_id)?;
                    if def.ongoing_tag_requirements.is_empty() {
                        return None;
                    }
                    let should_inhibit = !def.ongoing_tag_requirements.is_satisfied_by(&state.tags);
                    if should_inhibit != active.inhibited {
                        Some((handle, should_inhibit, def.granted_tags.clone()))
                    } else {
                        None
                    }
                })
                .collect()
        };

        if transitions.is_empty() {
            return;
        }
        for (handle, should_inhibit, granted_tags) in transitions {
            if let Some(slot) = self
                .actors
                .get_mut(&actor)
                .and_then(|s| s.active_effects.get_mut(&handle))
            {
                slot.inhibited = should_inhibit;
            } else {
                continue;
            }
            let delta = if should_inhibit { -1 } else { 1 };
            for tag in granted_tags.iter() {
                self.mutate_actor_tag(actor, tag.clone(), delta, rng);
            }
        }
        self.recalculate_actor(actor, None, None);
    }

    fn collect_actor_modifiers(&self, actor: ActorId) -> Vec<AggregatorModifier> {
        let Some(target_state) = self.actors.get(&actor) else {
            return Vec::new();
        };
        let empty_tags = TagCountMap::new();
        let mut out = Vec::new();

        for (&handle, active) in &target_state.active_effects {
            if active.inhibited {
                continue;
            }
            let Some(def) = self.pack.effects.get(&active.effect_id) else {
                continue;
            };
            // Periodic effects mutate base values on periodic ticks rather than aggregating continuously.
            if def.is_periodic() {
                continue;
            }
            let src = self.actors.get(&active.source_actor);
            let src_tags = src.map_or(&empty_tags, |a| &a.tags);
            let src_attrs = src.map(|a| &a.attributes);

            for (m_idx, m) in def.modifiers.iter().enumerate() {
                if !m.source_tags.is_empty() && !m.source_tags.is_satisfied_by(src_tags) {
                    continue;
                }
                if !m.target_tags.is_empty() && !m.target_tags.is_satisfied_by(&target_state.tags) {
                    continue;
                }
                let raw_mag = evaluate_magnitude(
                    &m.magnitude,
                    active.level,
                    &self.pack.curves,
                    &active.snapshots,
                    &active.set_by_caller,
                    src_attrs,
                    Some(&target_state.attributes),
                );
                let mag = if m.scale_by_stacks {
                    scale_magnitude_for_stacks(m.op, raw_mag, active.stacks)
                } else {
                    raw_mag
                };
                out.push(AggregatorModifier {
                    effect_handle: handle,
                    modifier_index: m_idx as u32,
                    attribute: m.attribute.clone(),
                    op: m.op,
                    channel: m.channel,
                    priority: m.priority,
                    magnitude: canonical_f64(mag),
                });
            }
        }
        out
    }

    fn recalculate_actor(
        &mut self,
        actor: ActorId,
        source_actor: Option<ActorId>,
        source_effect: Option<&str>,
    ) {
        let modifiers = self.collect_actor_modifiers(actor);
        let Some(state) = self.actors.get_mut(&actor) else {
            return;
        };
        let changes = state.attributes.recalculate(
            self.tick,
            actor,
            &self.pack.attributes,
            &self.pack.attribute_eval_order,
            &modifiers,
            source_actor,
            source_effect,
        );
        for ev in changes {
            self.events.push(AbilityEvent::AttributeChanged(ev));
        }
    }

    fn recalculate_actor_silent(&mut self, actor: ActorId) {
        let Some(state) = self.actors.get_mut(&actor) else {
            return;
        };
        let mut computed: BTreeMap<String, AttributeValue> = state
            .attributes
            .iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        for attr_id in &self.pack.attribute_eval_order {
            if !computed.contains_key(attr_id) {
                continue;
            }
            let Some(def) = self.pack.attributes.get(attr_id) else {
                continue;
            };
            let mut base = if let Some(ref formula) = def.derived {
                formula.evaluate(&computed)
            } else {
                computed[attr_id].base
            };
            if def.clamp_base {
                base = clamp_attribute_value(def, base, &computed);
            }
            let current = clamp_attribute_value(def, base, &computed);
            computed.insert(attr_id.clone(), AttributeValue { base, current });
            state
                .attributes
                .insert(attr_id.clone(), AttributeValue { base, current });
        }
    }

    fn recalculate_live_capture_dependents(&mut self) {
        let mut actors_with_live_captures: BTreeSet<ActorId> = BTreeSet::new();
        for (&actor_id, state) in &self.actors {
            for active in state.active_effects.values() {
                if active.inhibited {
                    continue;
                }
                if let Some(def) = self.pack.effects.get(&active.effect_id) {
                    if !def.is_periodic() && def.all_captures().iter().any(|c| !c.snapshot) {
                        actors_with_live_captures.insert(actor_id);
                        break;
                    }
                }
            }
        }
        for actor_id in actors_with_live_captures {
            self.recalculate_actor(actor_id, None, None);
        }
    }
}
