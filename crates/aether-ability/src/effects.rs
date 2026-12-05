//! Gameplay effects, curves, attribute capture (snapshot vs live), stacking, and execution registry.
//!
//! Models Unreal Engine GAS `UGameplayEffect`, `FAttributeBasedFloat`, `UGameplayEffectExecutionCalculation`,
//! and stacking policies with strictly deterministic integer ticks and pure-Rust execution hooks.

use crate::attributes::{
    canonical_f64, hash_f64, hash_str, ActorAttributes, ActorId, ModifierOp, Tick, TickDuration,
};
use crate::rng::AbilityRng;
use crate::tags::{GameplayTagContainer, TagCountMap, TagRequirements};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Unique monotonic runtime handle identifying an active [`ActiveEffect`] instance.
pub type EffectHandle = u64;

/// Interpolation mode for a [`CurveDef`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterp {
    /// Piecewise linear interpolation between adjacent keyframes.
    #[default]
    Linear,
    /// Constant step value held from each keyframe until the next.
    Step,
}

/// One `(x, y)` sample point inside a [`CurveDef`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveKeyframe {
    /// Domain input (e.g. ability level or captured stat value).
    pub x: f64,
    /// Range output scalar.
    pub y: f64,
}

/// Pure deterministic lookup curve using only IEEE-754 elementary arithmetic (no `libm`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CurveDef {
    /// Unique curve identifier inside the ability pack.
    pub id: String,
    /// Interpolation mode between keyframes.
    #[serde(default)]
    pub interp: CurveInterp,
    /// Keyframes ordered by non-decreasing `x`.
    pub keys: Vec<CurveKeyframe>,
}

impl CurveDef {
    /// Evaluate the curve at `x`, clamping outside the first/last keyframe domain.
    pub fn sample(&self, x: f64) -> f64 {
        if self.keys.is_empty() || !x.is_finite() {
            return 0.0;
        }
        if x <= self.keys[0].x {
            return canonical_f64(self.keys[0].y);
        }
        let last = self.keys[self.keys.len() - 1];
        if x >= last.x {
            return canonical_f64(last.y);
        }
        for pair in self.keys.windows(2) {
            let k0 = pair[0];
            let k1 = pair[1];
            if x <= k1.x {
                return match self.interp {
                    CurveInterp::Step => canonical_f64(k0.y),
                    CurveInterp::Linear => {
                        let span = k1.x - k0.x;
                        if span == 0.0 {
                            canonical_f64(k1.y)
                        } else {
                            let t = (x - k0.x) / span;
                            canonical_f64(k0.y + (k1.y - k0.y) * t)
                        }
                    }
                };
            }
        }
        canonical_f64(last.y)
    }
}

/// Lifetime class of a [`EffectDef`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "policy", rename_all = "snake_case", deny_unknown_fields)]
pub enum EffectDurationPolicy {
    /// Permanently mutates base values and runs executions immediately; never remains active.
    Instant,
    /// Remains active for a fixed number of simulation ticks.
    HasDuration {
        /// Lifetime in integer simulation ticks (`>= 1`).
        duration_ticks: TickDuration,
    },
    /// Remains active until explicitly removed by handle, tag removal, or actor despawn.
    Infinite,
}

/// Periodic ticking configuration for DoTs, HoTs, and pulsed auras.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PeriodicPolicy {
    /// Interval in ticks between periodic executions (`>= 1`).
    pub period_ticks: TickDuration,
    /// When `true`, fires one periodic execution immediately upon application (GAS `bExecutePeriodicEffectOnApplication`).
    #[serde(default)]
    pub execute_on_application: bool,
}

/// How repeated applications of the same effect aggregate into stacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackingType {
    /// Each application creates an independent active effect handle.
    #[default]
    None,
    /// Applications from the same `(source_actor, effect_id)` share one stack pool on the target.
    AggregateBySource,
    /// All applications of `effect_id` on the target share one stack pool regardless of source.
    AggregateByTarget,
}

/// How an active stacked effect's remaining duration behaves when another stack is applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "policy", rename_all = "snake_case", deny_unknown_fields)]
pub enum StackDurationRefresh {
    /// Reset remaining duration back to the effect's base `duration_ticks`.
    #[default]
    RefreshOnApplication,
    /// Extend remaining duration by `duration_ticks`, optionally clamped to `max_duration_ticks`.
    ExtendByDuration {
        /// Optional upper cap on remaining ticks after extension.
        #[serde(default)]
        max_duration_ticks: Option<TickDuration>,
    },
    /// Do not modify the existing expiration tick.
    NeverRefresh,
}

/// How an active stacked periodic effect's period timer behaves when another stack is applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackPeriodReset {
    /// Reset the next periodic tick to `current_tick + period_ticks` (prevents stack-spam tick clipping).
    #[default]
    ResetOnApplication,
    /// Leave the periodic tick schedule untouched.
    NeverReset,
}

/// What happens when a stacked effect's duration expires.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StackExpiration {
    /// Remove the entire effect and all stacks at once.
    #[default]
    ClearEntireStack,
    /// Decrement `stacks` by 1 and refresh duration if stacks remain (`stacks > 1`).
    RemoveSingleStackAndRefresh,
}

/// Complete stacking configuration for a duration or infinite gameplay effect.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StackingPolicy {
    /// Aggregation scope (`none`, `aggregate_by_source`, `aggregate_by_target`).
    pub kind: StackingType,
    /// Maximum allowed stack count (`>= 1`).
    pub limit: u32,
    /// Duration refresh or extension behavior on re-application.
    #[serde(default)]
    pub duration_refresh: StackDurationRefresh,
    /// Periodic timer reset behavior on re-application.
    #[serde(default)]
    pub period_reset: StackPeriodReset,
    /// Expiration behavior when remaining duration reaches zero.
    #[serde(default)]
    pub expiration: StackExpiration,
    /// Secondary effects applied to the target whenever an application overflows `limit`.
    #[serde(default)]
    pub overflow_effects: Vec<String>,
    /// When `true`, overflow applications neither refresh duration nor reset period.
    #[serde(default)]
    pub deny_overflow_application: bool,
}

/// Which actor an attribute capture reads from.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSource {
    /// Read from the instigator/caster actor.
    Source,
    /// Read from the recipient actor.
    Target,
}

impl CaptureSource {
    /// Stable integer discriminant for canonical hashing.
    pub fn discriminant(self) -> u8 {
        match self {
            Self::Source => 0,
            Self::Target => 1,
        }
    }
}

/// Attribute capture specification (GAS `FGameplayEffectAttributeCaptureDefinition`).
#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(deny_unknown_fields)]
pub struct AttributeCaptureDef {
    /// Attribute id to capture.
    pub attribute: String,
    /// Whether to capture from the source or target actor.
    pub source: CaptureSource,
    /// When `true`, the value is frozen at effect application time (snapshot).
    /// When `false`, the value is read live on every evaluation or periodic tick.
    #[serde(default)]
    pub snapshot: bool,
    /// When `true`, captures the attribute's `base` value rather than `current`.
    #[serde(default)]
    pub use_base: bool,
}

/// Canonical lookup key for snapshotted attribute captures stored on an [`ActiveEffect`].
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CaptureKey {
    /// Source or target actor.
    pub source: CaptureSource,
    /// Attribute id.
    pub attribute: String,
    /// Whether base value was captured.
    pub use_base: bool,
}

impl From<&AttributeCaptureDef> for CaptureKey {
    fn from(def: &AttributeCaptureDef) -> Self {
        Self {
            source: def.source,
            attribute: def.attribute.clone(),
            use_base: def.use_base,
        }
    }
}

mod snapshot_map_serde {
    use super::*;

    #[derive(Serialize, Deserialize)]
    struct SnapshotEntry {
        source: CaptureSource,
        attribute: String,
        use_base: bool,
        value: f64,
    }

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<CaptureKey, f64>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let entries: Vec<SnapshotEntry> = map
            .iter()
            .map(|(k, &value)| SnapshotEntry {
                source: k.source,
                attribute: k.attribute.clone(),
                use_base: k.use_base,
                value,
            })
            .collect();
        entries.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<CaptureKey, f64>, D::Error> {
        let entries = Vec::<SnapshotEntry>::deserialize(deserializer)?;
        let mut out = BTreeMap::new();
        for e in entries {
            out.insert(
                CaptureKey {
                    source: e.source,
                    attribute: e.attribute,
                    use_base: e.use_base,
                },
                e.value,
            );
        }
        Ok(out)
    }
}

fn default_one() -> f64 {
    1.0
}

/// Data-driven magnitude specification for effect modifiers (GAS `FGameplayEffectModifierMagnitude`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum MagnitudeSpec {
    /// Constant scalar, optionally multiplied by a curve sampled at the effect's `level`.
    ScalableFloat {
        /// Base scalar value.
        value: f64,
        /// Optional curve id evaluated at `level as f64`.
        #[serde(default)]
        curve: Option<String>,
    },
    /// Derived from a snapshotted or live captured attribute:
    /// `raw = (captured + pre_multiply_add) * coefficient + post_multiply_add`,
    /// optionally mapped through `curve`.
    AttributeBased {
        /// Attribute capture specification.
        capture: AttributeCaptureDef,
        /// Linear multiplier applied after `pre_multiply_add`.
        #[serde(default = "default_one")]
        coefficient: f64,
        /// Constant added before multiplying by `coefficient`.
        #[serde(default)]
        pre_multiply_add: f64,
        /// Constant added after multiplying by `coefficient`.
        #[serde(default)]
        post_multiply_add: f64,
        /// Optional curve id applied to the computed value.
        #[serde(default)]
        curve: Option<String>,
    },
    /// Magnitude injected at runtime by the caller/ability via `set_by_caller[key]`.
    SetByCaller {
        /// Key in the effect application's `set_by_caller` map.
        key: String,
        /// Fallback scalar if the key was not supplied.
        #[serde(default)]
        default: f64,
    },
}

/// One attribute modifier belonging to a [`EffectDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectModifierDef {
    /// Target attribute id on the recipient actor.
    pub attribute: String,
    /// Mathematical operation (`add`, `multiply`, `divide`, `override`).
    pub op: ModifierOp,
    /// Evaluation channel (`0..=9`, evaluated ascending).
    #[serde(default)]
    pub channel: u8,
    /// Ordering priority inside the channel.
    #[serde(default)]
    pub priority: i32,
    /// How the modifier magnitude is computed.
    pub magnitude: MagnitudeSpec,
    /// When `true`, scales the modifier with active stack count:
    /// `Add` multiplies by `stacks`; `Multiply`/`Divide` scale linearly as `1 + (m - 1) * stacks`.
    #[serde(default)]
    pub scale_by_stacks: bool,
    /// Optional tags required/blocked on the source actor for this modifier to apply.
    #[serde(default)]
    pub source_tags: TagRequirements,
    /// Optional tags required/blocked on the target actor for this modifier to apply.
    #[serde(default)]
    pub target_tags: TagRequirements,
}

/// Scale an evaluated modifier magnitude by `stacks` when `scale_by_stacks` is enabled.
pub fn scale_magnitude_for_stacks(op: ModifierOp, magnitude: f64, stacks: u32) -> f64 {
    if stacks <= 1 {
        return canonical_f64(magnitude);
    }
    let s = f64::from(stacks);
    let out = match op {
        ModifierOp::Add => magnitude * s,
        ModifierOp::Multiply | ModifierOp::Divide => 1.0 + (magnitude - 1.0) * s,
        ModifierOp::Override => magnitude,
    };
    canonical_f64(out)
}

/// Reference to a pure-Rust [`ExecutionCalculation`] invoked by an instant or periodic effect.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ExecutionRef {
    /// Registered execution id in [`ExecutionRegistry`].
    pub id: String,
    /// Attributes captured (snapshot or live) and exposed via [`ExecutionContext`].
    #[serde(default)]
    pub captures: Vec<AttributeCaptureDef>,
    /// Data-driven numeric tuning parameters passed to the execution.
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
}

/// Data-driven gameplay effect definition (GAS `UGameplayEffect`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectDef {
    /// Unique effect identifier.
    pub id: String,
    /// Lifetime policy (`instant`, `has_duration`, `infinite`).
    pub duration: EffectDurationPolicy,
    /// Optional periodic execution settings (only valid on duration or infinite effects).
    #[serde(default)]
    pub periodic: Option<PeriodicPolicy>,
    /// Optional stacking settings (only valid on duration or infinite effects).
    #[serde(default)]
    pub stacking: Option<StackingPolicy>,
    /// Attribute modifiers evaluated continuously (duration/infinite without period) or applied to base (instant/periodic).
    #[serde(default)]
    pub modifiers: Vec<EffectModifierDef>,
    /// Pure-Rust execution calculations invoked on instant application or each periodic tick.
    #[serde(default)]
    pub executions: Vec<ExecutionRef>,
    /// Tags describing the effect itself (used for cleanse/removal and execution inspection).
    #[serde(default)]
    pub asset_tags: GameplayTagContainer,
    /// Tags granted to the target actor while this effect is active and not inhibited.
    #[serde(default)]
    pub granted_tags: GameplayTagContainer,
    /// Target tag requirements checked at application time.
    #[serde(default)]
    pub application_tag_requirements: TagRequirements,
    /// Target tag requirements checked continuously; if unmet, active modifiers and granted tags are inhibited.
    #[serde(default)]
    pub ongoing_tag_requirements: TagRequirements,
    /// If the target has any of these tags, application is blocked as immune.
    #[serde(default)]
    pub application_immunity_tags: GameplayTagContainer,
    /// Existing active effects on the target whose `asset_tags` or `granted_tags` match any of these are removed upon application.
    #[serde(default)]
    pub remove_effects_with_tags: GameplayTagContainer,
    /// Abstract gameplay cue tags emitted for presentation layers.
    #[serde(default)]
    pub cue_tags: GameplayTagContainer,
}

impl EffectDef {
    /// Collect all [`AttributeCaptureDef`] entries declared across modifiers and executions.
    pub fn all_captures(&self) -> Vec<&AttributeCaptureDef> {
        let mut out = Vec::new();
        for m in &self.modifiers {
            if let MagnitudeSpec::AttributeBased { capture, .. } = &m.magnitude {
                out.push(capture);
            }
        }
        for ex in &self.executions {
            for cap in &ex.captures {
                out.push(cap);
            }
        }
        out
    }

    /// True when this effect runs periodic ticks (modifying base values per period rather than continuously aggregating modifiers).
    pub fn is_periodic(&self) -> bool {
        self.periodic.is_some()
    }
}

/// Live runtime instance of a duration or infinite gameplay effect attached to an actor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveEffect {
    /// Unique monotonic handle.
    pub handle: EffectHandle,
    /// Definition id in the loaded pack.
    pub effect_id: String,
    /// Instigator actor id.
    pub source_actor: ActorId,
    /// Effect level (used for curve sampling).
    pub level: u32,
    /// Current stack count (`>= 1`).
    pub stacks: u32,
    /// Tick when initially applied.
    pub applied_at_tick: Tick,
    /// Base duration in ticks (`None` for infinite effects).
    pub duration_ticks: Option<TickDuration>,
    /// Tick when this effect expires (`None` for infinite effects).
    pub expires_at_tick: Option<Tick>,
    /// Next scheduled periodic execution tick (`None` if non-periodic).
    pub next_period_tick: Option<Tick>,
    /// True when `ongoing_tag_requirements` are currently unmet (modifiers and granted tags suppressed).
    pub inhibited: bool,
    /// Frozen snapshot captures taken at application time.
    #[serde(with = "snapshot_map_serde")]
    pub snapshots: BTreeMap<CaptureKey, f64>,
    /// Runtime caller-provided scalar magnitudes.
    pub set_by_caller: BTreeMap<String, f64>,
}

impl ActiveEffect {
    /// Remaining ticks at `current_tick`, or `None` if infinite.
    pub fn remaining_ticks(&self, current_tick: Tick) -> Option<TickDuration> {
        self.expires_at_tick
            .map(|exp| exp.saturating_sub(current_tick))
    }

    /// Mix this active effect canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update(self.handle.to_le_bytes());
        hash_str(hasher, &self.effect_id);
        hasher.update(self.source_actor.to_le_bytes());
        hasher.update(self.level.to_le_bytes());
        hasher.update(self.stacks.to_le_bytes());
        hasher.update(self.applied_at_tick.to_le_bytes());
        match self.duration_ticks {
            Some(d) => {
                hasher.update([1u8]);
                hasher.update(d.to_le_bytes());
            }
            None => hasher.update([0u8]),
        }
        match self.expires_at_tick {
            Some(e) => {
                hasher.update([1u8]);
                hasher.update(e.to_le_bytes());
            }
            None => hasher.update([0u8]),
        }
        match self.next_period_tick {
            Some(p) => {
                hasher.update([1u8]);
                hasher.update(p.to_le_bytes());
            }
            None => hasher.update([0u8]),
        }
        hasher.update([u8::from(self.inhibited)]);
        hasher.update((self.snapshots.len() as u64).to_le_bytes());
        for (k, &v) in &self.snapshots {
            hasher.update([k.source.discriminant(), u8::from(k.use_base)]);
            hash_str(hasher, &k.attribute);
            hash_f64(hasher, v);
        }
        hasher.update((self.set_by_caller.len() as u64).to_le_bytes());
        for (k, &v) in &self.set_by_caller {
            hash_str(hasher, k);
            hash_f64(hasher, v);
        }
    }
}

/// Evaluate a [`MagnitudeSpec`] using snapshots, live attributes, curves, and `set_by_caller`.
#[allow(clippy::too_many_arguments)]
pub fn evaluate_magnitude(
    spec: &MagnitudeSpec,
    level: u32,
    curves: &BTreeMap<String, CurveDef>,
    snapshots: &BTreeMap<CaptureKey, f64>,
    set_by_caller: &BTreeMap<String, f64>,
    source_attrs: Option<&ActorAttributes>,
    target_attrs: Option<&ActorAttributes>,
) -> f64 {
    let raw = match spec {
        MagnitudeSpec::ScalableFloat { value, curve } => {
            let scale = curve
                .as_deref()
                .and_then(|cid| curves.get(cid))
                .map_or(1.0, |c| c.sample(f64::from(level)));
            *value * scale
        }
        MagnitudeSpec::AttributeBased {
            capture,
            coefficient,
            pre_multiply_add,
            post_multiply_add,
            curve,
        } => {
            let captured = resolve_capture(capture, snapshots, source_attrs, target_attrs);
            let linear = (captured + *pre_multiply_add) * *coefficient + *post_multiply_add;
            if let Some(cid) = curve.as_deref() {
                curves.get(cid).map_or(linear, |c| c.sample(linear))
            } else {
                linear
            }
        }
        MagnitudeSpec::SetByCaller { key, default } => {
            set_by_caller.get(key).copied().unwrap_or(*default)
        }
    };
    if raw.is_finite() {
        canonical_f64(raw)
    } else {
        0.0
    }
}

/// Resolve a single [`AttributeCaptureDef`] from snapshots (when `snapshot == true`) or live state.
pub fn resolve_capture(
    capture: &AttributeCaptureDef,
    snapshots: &BTreeMap<CaptureKey, f64>,
    source_attrs: Option<&ActorAttributes>,
    target_attrs: Option<&ActorAttributes>,
) -> f64 {
    if capture.snapshot {
        let key = CaptureKey::from(capture);
        if let Some(&val) = snapshots.get(&key) {
            return canonical_f64(val);
        }
    }
    let attrs = match capture.source {
        CaptureSource::Source => source_attrs,
        CaptureSource::Target => target_attrs,
    };
    let val = attrs
        .and_then(|a| {
            if capture.use_base {
                a.base(&capture.attribute)
            } else {
                a.current(&capture.attribute)
            }
        })
        .unwrap_or(0.0);
    canonical_f64(val)
}

/// Capture all snapshot-flagged attributes declared on `effect` into a canonical map.
pub fn capture_snapshots(
    effect: &EffectDef,
    source_attrs: Option<&ActorAttributes>,
    target_attrs: Option<&ActorAttributes>,
) -> BTreeMap<CaptureKey, f64> {
    let mut snapshots = BTreeMap::new();
    for cap in effect.all_captures() {
        if !cap.snapshot {
            continue;
        }
        let attrs = match cap.source {
            CaptureSource::Source => source_attrs,
            CaptureSource::Target => target_attrs,
        };
        let value = attrs
            .and_then(|a| {
                if cap.use_base {
                    a.base(&cap.attribute)
                } else {
                    a.current(&cap.attribute)
                }
            })
            .unwrap_or(0.0);
        snapshots.insert(CaptureKey::from(cap), canonical_f64(value));
    }
    snapshots
}

/// Read-only context supplied to a pure-Rust [`ExecutionCalculation`].
pub struct ExecutionContext<'a> {
    /// Current simulation tick.
    pub tick: Tick,
    /// Instigator actor id.
    pub source_actor: ActorId,
    /// Recipient actor id.
    pub target_actor: ActorId,
    /// Effect definition id.
    pub effect_id: &'a str,
    /// Effect level.
    pub level: u32,
    /// Active stack count (1 for instant effects).
    pub stacks: u32,
    /// Tags describing the executing effect.
    pub effect_tags: &'a GameplayTagContainer,
    /// Current tag counts on source actor (empty if source was despawned).
    pub source_tags: &'a TagCountMap,
    /// Current tag counts on target actor.
    pub target_tags: &'a TagCountMap,
    /// Pre-resolved captured attribute values (snapshot or live according to [`AttributeCaptureDef`]).
    pub captures: BTreeMap<(CaptureSource, String), f64>,
    /// Data-driven parameters declared on [`ExecutionRef::params`].
    pub params: &'a BTreeMap<String, f64>,
    /// Caller-provided `set_by_caller` magnitudes.
    pub set_by_caller: &'a BTreeMap<String, f64>,
    /// Curves defined in the ability pack.
    pub curves: &'a BTreeMap<String, CurveDef>,
}

impl<'a> ExecutionContext<'a> {
    /// Look up a captured attribute value for `source` and `attribute`.
    pub fn captured(&self, source: CaptureSource, attribute: &str) -> Option<f64> {
        self.captures.get(&(source, attribute.to_string())).copied()
    }

    /// Look up a numeric parameter declared in [`ExecutionRef::params`].
    pub fn param(&self, key: &str) -> Option<f64> {
        self.params.get(key).copied()
    }

    /// Look up a runtime `set_by_caller` scalar.
    pub fn set_by_caller(&self, key: &str) -> Option<f64> {
        self.set_by_caller.get(key).copied()
    }

    /// Sample a curve by id at `x`.
    pub fn sample_curve(&self, curve_id: &str, x: f64) -> Option<f64> {
        self.curves.get(curve_id).map(|c| c.sample(x))
    }
}

/// One base-attribute mutation emitted by an [`ExecutionCalculation`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExecutionModifier {
    /// Target attribute id on the target actor.
    pub attribute: String,
    /// Operation applied to the attribute's base value.
    pub op: ModifierOp,
    /// Scalar magnitude.
    pub magnitude: f64,
}

/// Structured combat/gameplay telemetry emitted by an [`ExecutionCalculation`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExecutionNotice {
    /// Kind identifier (e.g. `"damage"`, `"heal"`, `"shield"`).
    pub kind: String,
    /// Primary final amount (e.g. damage dealt to health after mitigation & shield).
    pub amount: f64,
    /// Amount absorbed by shields or mitigation, if applicable.
    pub absorbed: f64,
    /// Whether a critical strike rolled.
    pub is_crit: bool,
    /// Tags associated with this notice (e.g. `Combat.Damage.Fire`).
    pub tags: GameplayTagContainer,
}

/// Output produced by [`ExecutionCalculation::execute`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExecutionOutput {
    /// Permanent base attribute mutations applied in order to the target actor.
    pub modifiers: Vec<ExecutionModifier>,
    /// Optional follow-up effects triggered on the target actor.
    pub triggered_effects: Vec<String>,
    /// Structured notices forwarded into simulation events.
    pub notices: Vec<ExecutionNotice>,
}

/// Pure-Rust custom gameplay execution calculation (GAS `UGameplayEffectExecutionCalculation`).
pub trait ExecutionCalculation: Send + Sync {
    /// Unique string identifier referenced by [`ExecutionRef::id`].
    fn id(&self) -> &str;

    /// Deterministically compute output modifiers and notices using only `ctx` and `rng`.
    fn execute(&self, ctx: &ExecutionContext<'_>, rng: &mut AbilityRng) -> ExecutionOutput;
}

/// Registry mapping string execution ids to pure-Rust [`ExecutionCalculation`] implementations.
#[derive(Default)]
pub struct ExecutionRegistry {
    calcs: BTreeMap<String, Box<dyn ExecutionCalculation>>,
}

impl ExecutionRegistry {
    /// Create an empty execution registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a registry pre-populated with standard AAA built-in calculations:
    /// - `"builtin.damage_mitigated"`: attack/spell power scaling, RNG crit roll, armor mitigation, shield absorption, health deduction.
    /// - `"builtin.heal"`: base heal + spell power scaling + crit heal support.
    /// - `"builtin.shield_grant"`: grants shield points to the configured shield attribute.
    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register(Box::new(DamageMitigatedExecution));
        reg.register(Box::new(HealExecution));
        reg.register(Box::new(ShieldGrantExecution));
        reg
    }

    /// Register (or replace) a pure-Rust execution calculation by its [`ExecutionCalculation::id`].
    pub fn register(&mut self, calc: Box<dyn ExecutionCalculation>) {
        self.calcs.insert(calc.id().to_string(), calc);
    }

    /// Look up an execution calculation by id.
    pub fn get(&self, id: &str) -> Option<&dyn ExecutionCalculation> {
        self.calcs.get(id).map(AsRef::as_ref)
    }

    /// True if `id` is registered.
    pub fn contains(&self, id: &str) -> bool {
        self.calcs.contains_key(id)
    }

    /// List all registered execution ids in deterministic sorted order.
    pub fn ids(&self) -> Vec<&str> {
        self.calcs.keys().map(String::as_str).collect()
    }
}

/// Built-in `"builtin.damage_mitigated"` calculation.
///
/// Reads:
/// - `set_by_caller("damage")` or `param("base_damage")` (scaled by `stacks` if `param("scale_by_stacks") > 0`)
/// - `Source.Combat.AttackPower` * `param("attack_power_scale")` (default 0.0)
/// - `Source.Combat.SpellPower` * `param("spell_power_scale")` (default 0.0)
/// - `Source.Combat.CritChance` & `Source.Combat.CritMultiplier` (default 1.5) when `param("can_crit") > 0`
/// - `Target.Combat.Armor` with formula `armor / (armor + armor_k)` (`armor_k` defaults to 100.0; skipped if `param("ignore_armor") > 0`)
/// - `Target.Combat.Shield`: absorbs damage before deducting remainder from `Target.Combat.Health`.
pub struct DamageMitigatedExecution;

impl ExecutionCalculation for DamageMitigatedExecution {
    fn id(&self) -> &str {
        "builtin.damage_mitigated"
    }

    fn execute(&self, ctx: &ExecutionContext<'_>, rng: &mut AbilityRng) -> ExecutionOutput {
        let base = ctx
            .set_by_caller("damage")
            .or_else(|| ctx.param("base_damage"))
            .unwrap_or(0.0);
        let ap = ctx
            .captured(CaptureSource::Source, "Combat.AttackPower")
            .unwrap_or(0.0);
        let sp = ctx
            .captured(CaptureSource::Source, "Combat.SpellPower")
            .unwrap_or(0.0);
        let ap_scale = ctx.param("attack_power_scale").unwrap_or(0.0);
        let sp_scale = ctx.param("spell_power_scale").unwrap_or(0.0);
        let scale_stacks = ctx.param("scale_by_stacks").unwrap_or(0.0) > 0.0;

        let mut raw_damage = (base + ap * ap_scale + sp * sp_scale).max(0.0);
        if scale_stacks {
            raw_damage *= f64::from(ctx.stacks);
        }

        let can_crit = ctx.param("can_crit").unwrap_or(0.0) > 0.0;
        let crit_chance = ctx
            .captured(CaptureSource::Source, "Combat.CritChance")
            .unwrap_or(0.0);
        let crit_mult = ctx
            .captured(CaptureSource::Source, "Combat.CritMultiplier")
            .unwrap_or(1.5)
            .max(1.0);
        let is_crit = can_crit && rng.chance(crit_chance);
        if is_crit {
            raw_damage *= crit_mult;
        }

        let ignore_armor = ctx.param("ignore_armor").unwrap_or(0.0) > 0.0;
        let armor = if ignore_armor {
            0.0
        } else {
            ctx.captured(CaptureSource::Target, "Combat.Armor")
                .unwrap_or(0.0)
                .max(0.0)
        };
        let armor_k = ctx.param("armor_k").unwrap_or(100.0).max(1.0);
        let mitigation = armor / (armor + armor_k);
        let post_armor = canonical_f64((raw_damage * (1.0 - mitigation)).max(0.0));

        let shield = ctx
            .captured(CaptureSource::Target, "Combat.Shield")
            .unwrap_or(0.0)
            .max(0.0);
        let absorbed = canonical_f64(post_armor.min(shield));
        let hp_damage = canonical_f64((post_armor - absorbed).max(0.0));

        let mut modifiers = Vec::new();
        if absorbed > 0.0 {
            modifiers.push(ExecutionModifier {
                attribute: "Combat.Shield".to_string(),
                op: ModifierOp::Add,
                magnitude: -absorbed,
            });
        }
        if hp_damage > 0.0 {
            modifiers.push(ExecutionModifier {
                attribute: "Combat.Health".to_string(),
                op: ModifierOp::Add,
                magnitude: -hp_damage,
            });
        }

        ExecutionOutput {
            modifiers,
            triggered_effects: Vec::new(),
            notices: vec![ExecutionNotice {
                kind: "damage".to_string(),
                amount: hp_damage,
                absorbed,
                is_crit,
                tags: ctx.effect_tags.clone(),
            }],
        }
    }
}

/// Built-in `"builtin.heal"` calculation.
pub struct HealExecution;

impl ExecutionCalculation for HealExecution {
    fn id(&self) -> &str {
        "builtin.heal"
    }

    fn execute(&self, ctx: &ExecutionContext<'_>, rng: &mut AbilityRng) -> ExecutionOutput {
        let base = ctx
            .set_by_caller("heal")
            .or_else(|| ctx.param("base_heal"))
            .unwrap_or(0.0);
        let sp = ctx
            .captured(CaptureSource::Source, "Combat.SpellPower")
            .unwrap_or(0.0);
        let sp_scale = ctx.param("spell_power_scale").unwrap_or(0.0);
        let scale_stacks = ctx.param("scale_by_stacks").unwrap_or(0.0) > 0.0;

        let mut heal = (base + sp * sp_scale).max(0.0);
        if scale_stacks {
            heal *= f64::from(ctx.stacks);
        }

        let can_crit = ctx.param("can_crit").unwrap_or(0.0) > 0.0;
        let crit_chance = ctx
            .captured(CaptureSource::Source, "Combat.CritChance")
            .unwrap_or(0.0);
        let crit_mult = ctx
            .captured(CaptureSource::Source, "Combat.CritMultiplier")
            .unwrap_or(1.5)
            .max(1.0);
        let is_crit = can_crit && rng.chance(crit_chance);
        if is_crit {
            heal *= crit_mult;
        }
        heal = canonical_f64(heal);

        let mut modifiers = Vec::new();
        if heal > 0.0 {
            modifiers.push(ExecutionModifier {
                attribute: "Combat.Health".to_string(),
                op: ModifierOp::Add,
                magnitude: heal,
            });
        }

        ExecutionOutput {
            modifiers,
            triggered_effects: Vec::new(),
            notices: vec![ExecutionNotice {
                kind: "heal".to_string(),
                amount: heal,
                absorbed: 0.0,
                is_crit,
                tags: ctx.effect_tags.clone(),
            }],
        }
    }
}

/// Built-in `"builtin.shield_grant"` calculation.
pub struct ShieldGrantExecution;

impl ExecutionCalculation for ShieldGrantExecution {
    fn id(&self) -> &str {
        "builtin.shield_grant"
    }

    fn execute(&self, ctx: &ExecutionContext<'_>, _rng: &mut AbilityRng) -> ExecutionOutput {
        let base = ctx
            .set_by_caller("shield")
            .or_else(|| ctx.param("base_shield"))
            .unwrap_or(0.0);
        let sp = ctx
            .captured(CaptureSource::Source, "Combat.SpellPower")
            .unwrap_or(0.0);
        let sp_scale = ctx.param("spell_power_scale").unwrap_or(0.0);
        let amount = canonical_f64((base + sp * sp_scale).max(0.0));

        let mut modifiers = Vec::new();
        if amount > 0.0 {
            modifiers.push(ExecutionModifier {
                attribute: "Combat.Shield".to_string(),
                op: ModifierOp::Add,
                magnitude: amount,
            });
        }
        ExecutionOutput {
            modifiers,
            triggered_effects: Vec::new(),
            notices: vec![ExecutionNotice {
                kind: "shield".to_string(),
                amount,
                absorbed: 0.0,
                is_crit: false,
                tags: ctx.effect_tags.clone(),
            }],
        }
    }
}
