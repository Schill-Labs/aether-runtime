//! Attribute definitions, ordered channel aggregation, clamping, derived formulas, and events.
//!
//! Models Unreal Engine GAS `FAggregator` / `EGameplayModEvaluationChannel` (`Channel0..=Channel9`),
//! with deterministic topological evaluation for clamped and derived attributes.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// Unique identifier for an actor participating in the ability system.
pub type ActorId = u64;

/// Simulation tick index (strictly monotonic integer ticks, zero wall-clock usage).
pub type Tick = u64;

/// Duration expressed in integer simulation ticks.
pub type TickDuration = u64;

/// Maximum valid modifier evaluation channel index (`0..=9`, matching GAS `Channel0..Channel9`).
pub const MAX_MODIFIER_CHANNEL: u8 = 9;

/// Named channel convention: foundational / base adjustments.
pub const CHANNEL_BASE: u8 = 0;
/// Named channel convention: equipment / passive gear bonuses.
pub const CHANNEL_GEAR: u8 = 1;
/// Named channel convention: active buffs.
pub const CHANNEL_BUFF: u8 = 2;
/// Named channel convention: active debuffs.
pub const CHANNEL_DEBUFF: u8 = 3;
/// Named channel convention: final overrides / hard caps.
pub const CHANNEL_FINAL: u8 = 9;

/// Normalize `-0.0` to `+0.0` so hashing and equality comparisons are bit-canonical.
#[inline]
pub fn canonical_f64(value: f64) -> f64 {
    if value == 0.0 {
        0.0
    } else {
        value
    }
}

/// Write a canonical IEEE-754 `f64` into a SHA-256 hasher.
#[inline]
pub fn hash_f64(hasher: &mut Sha256, value: f64) {
    hasher.update(canonical_f64(value).to_bits().to_le_bytes());
}

/// Write a length-prefixed UTF-8 string into a SHA-256 hasher.
#[inline]
pub fn hash_str(hasher: &mut Sha256, value: &str) {
    let bytes = value.as_bytes();
    hasher.update((bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// Mathematical operation performed by an attribute modifier inside its channel.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum ModifierOp {
    /// Adds magnitude to the running channel value (`v + m`).
    Add,
    /// Multiplies the running channel value (`v * m`, e.g. `1.25` for +25%).
    Multiply,
    /// Divides the running channel value (`v / m`); zero magnitudes are ignored safely.
    Divide,
    /// Hard-sets the channel output (`m`), superseding Add/Multiply/Divide in the same channel.
    Override,
}

impl ModifierOp {
    /// Stable integer discriminant for canonical hashing.
    pub fn discriminant(self) -> u8 {
        match self {
            Self::Add => 0,
            Self::Multiply => 1,
            Self::Divide => 2,
            Self::Override => 3,
        }
    }
}

/// One term in a [`DerivedFormula::Linear`] expression.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DerivedTerm {
    /// Referenced attribute id.
    pub attribute: String,
    /// Scalar multiplier applied to the referenced attribute value.
    pub coefficient: f64,
    /// If `true`, reads the attribute's `base` value instead of `current`.
    #[serde(default)]
    pub use_base: bool,
}

/// Pure deterministic formula computing a derived attribute's base value from other attributes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum DerivedFormula {
    /// `bias + sum(term.coefficient * value(term.attribute))`.
    Linear {
        /// Constant additive offset.
        #[serde(default)]
        bias: f64,
        /// Linearly combined source terms.
        terms: Vec<DerivedTerm>,
    },
    /// `(numerator / denominator) * scale`, or `zero_fallback` when `denominator == 0.0`.
    Ratio {
        /// Numerator attribute id.
        numerator: String,
        /// Denominator attribute id.
        denominator: String,
        /// Output multiplier (defaults to `1.0`).
        #[serde(default = "default_one")]
        scale: f64,
        /// Fallback returned when denominator is zero.
        #[serde(default)]
        zero_fallback: f64,
    },
    /// `scale * product(attributes)`.
    Product {
        /// Attribute ids multiplied together.
        attributes: Vec<String>,
        /// Scalar multiplier (defaults to `1.0`).
        #[serde(default = "default_one")]
        scale: f64,
    },
    /// Minimum current value across `attributes`.
    Min {
        /// Attribute ids to compare.
        attributes: Vec<String>,
    },
    /// Maximum current value across `attributes`.
    Max {
        /// Attribute ids to compare.
        attributes: Vec<String>,
    },
    /// Clamps a single source attribute to `[min, max]`.
    Clamp {
        /// Source attribute id.
        source: String,
        /// Inclusive lower bound.
        min: f64,
        /// Inclusive upper bound.
        max: f64,
    },
}

fn default_one() -> f64 {
    1.0
}

fn default_true() -> bool {
    true
}

impl DerivedFormula {
    /// Collect all attribute ids referenced by this formula.
    pub fn referenced_attributes(&self) -> Vec<&str> {
        match self {
            Self::Linear { terms, .. } => terms.iter().map(|t| t.attribute.as_str()).collect(),
            Self::Ratio {
                numerator,
                denominator,
                ..
            } => vec![numerator.as_str(), denominator.as_str()],
            Self::Product { attributes, .. }
            | Self::Min { attributes }
            | Self::Max { attributes } => attributes.iter().map(String::as_str).collect(),
            Self::Clamp { source, .. } => vec![source.as_str()],
        }
    }

    /// Evaluate the formula against current actor attribute state.
    pub fn evaluate(&self, values: &BTreeMap<String, AttributeValue>) -> f64 {
        let get_cur = |id: &str| values.get(id).map_or(0.0, |v| v.current);
        let get_base = |id: &str| values.get(id).map_or(0.0, |v| v.base);
        let raw = match self {
            Self::Linear { bias, terms } => {
                let mut acc = *bias;
                for term in terms {
                    let v = if term.use_base {
                        get_base(&term.attribute)
                    } else {
                        get_cur(&term.attribute)
                    };
                    acc += term.coefficient * v;
                }
                acc
            }
            Self::Ratio {
                numerator,
                denominator,
                scale,
                zero_fallback,
            } => {
                let denom = get_cur(denominator);
                if denom == 0.0 {
                    *zero_fallback
                } else {
                    (get_cur(numerator) / denom) * *scale
                }
            }
            Self::Product { attributes, scale } => {
                let mut prod = *scale;
                for attr in attributes {
                    prod *= get_cur(attr);
                }
                prod
            }
            Self::Min { attributes } => attributes
                .iter()
                .map(|a| get_cur(a))
                .fold(f64::INFINITY, f64::min),
            Self::Max { attributes } => attributes
                .iter()
                .map(|a| get_cur(a))
                .fold(f64::NEG_INFINITY, f64::max),
            Self::Clamp { source, min, max } => get_cur(source).clamp(*min, *max),
        };
        if raw.is_finite() {
            canonical_f64(raw)
        } else {
            0.0
        }
    }
}

/// Data-driven schema definition for a single gameplay attribute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttributeDef {
    /// Unique attribute identifier across the pack (e.g. `"Combat.Health"`).
    pub id: String,
    /// Initial base value when the attribute set is instantiated on an actor.
    pub base_value: f64,
    /// Optional static inclusive minimum bound.
    #[serde(default)]
    pub min_value: Option<f64>,
    /// Optional static inclusive maximum bound.
    #[serde(default)]
    pub max_value: Option<f64>,
    /// Optional dynamic lower-bound attribute (uses that attribute's `current` value).
    #[serde(default)]
    pub min_attribute: Option<String>,
    /// Optional dynamic upper-bound attribute (e.g. `"Combat.MaxHealth"`).
    #[serde(default)]
    pub max_attribute: Option<String>,
    /// Whether `base` is also clamped to bounds during direct mutations and bound reductions
    /// (prevents phantom vital pool overflow when a MaxHealth buff expires).
    #[serde(default = "default_true")]
    pub clamp_base: bool,
    /// Optional derived formula; when set, base value is computed from dependencies every recalc.
    #[serde(default)]
    pub derived: Option<DerivedFormula>,
}

/// Named group of attributes that can be attached to actors (GAS `UAttributeSet`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AttributeSetDef {
    /// Unique attribute set identifier (e.g. `"CombatSet"`).
    pub id: String,
    /// Attributes declared in this set.
    pub attributes: Vec<AttributeDef>,
}

/// Live value pair for one attribute on an actor (GAS `FGameplayAttributeData`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttributeValue {
    /// Permanent base value mutated by instant effects, periodic ticks, or derived formulas.
    pub base: f64,
    /// Effective current value after ordered channel modifiers and clamping.
    pub current: f64,
}

impl AttributeValue {
    /// Create an attribute value where `base == current`.
    pub fn new(value: f64) -> Self {
        let v = canonical_f64(value);
        Self {
            base: v,
            current: v,
        }
    }
}

/// Concrete evaluated modifier contribution feeding into an attribute's channel aggregator.
#[derive(Clone, Debug, PartialEq)]
pub struct AggregatorModifier {
    /// Handle of the active effect owning this modifier (breaks ties deterministically).
    pub effect_handle: u64,
    /// Index of the modifier within the effect definition.
    pub modifier_index: u32,
    /// Target attribute id.
    pub attribute: String,
    /// Mathematical operation.
    pub op: ModifierOp,
    /// Evaluation channel (`0..=9`).
    pub channel: u8,
    /// Ordering priority inside the channel (ascending; higher priority overrides win).
    pub priority: i32,
    /// Final evaluated scalar magnitude (already curve/capture/stack scaled).
    pub magnitude: f64,
}

/// Event emitted whenever an attribute's `base` or `current` value changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttributeChangeEvent {
    /// Simulation tick when the change occurred.
    pub tick: Tick,
    /// Actor whose attribute changed.
    pub actor: ActorId,
    /// Attribute identifier.
    pub attribute: String,
    /// Previous base value.
    pub old_base: f64,
    /// Updated base value.
    pub new_base: f64,
    /// Previous current value.
    pub old_current: f64,
    /// Updated current value.
    pub new_current: f64,
    /// Instigator actor if caused by an effect or ability.
    pub source_actor: Option<ActorId>,
    /// Effect id if caused by a gameplay effect.
    pub source_effect: Option<String>,
}

/// Evaluate all channel modifiers over `base` in ascending channel order `0..=9`.
///
/// Within each channel:
/// - If any [`ModifierOp::Override`] modifier is present, the last one in sorted
///   `(priority, effect_handle, modifier_index)` order sets the channel output.
/// - Otherwise `value = ((value + sum(Add)) * product(Multiply)) / product(Divide)`,
///   applying each operator in deterministic sorted order.
pub fn evaluate_channels(base: f64, modifiers: &[&AggregatorModifier]) -> f64 {
    let mut sorted: Vec<&AggregatorModifier> = modifiers.to_vec();
    sorted.sort_by_key(|m| (m.channel, m.priority, m.effect_handle, m.modifier_index));

    let mut value = canonical_f64(base);
    let mut idx = 0;
    while idx < sorted.len() {
        let channel = sorted[idx].channel;
        let start = idx;
        while idx < sorted.len() && sorted[idx].channel == channel {
            idx += 1;
        }
        let slice = &sorted[start..idx];

        let mut override_val: Option<f64> = None;
        let mut add_sum = 0.0;
        let mut mul_prod = 1.0;
        let mut div_prod = 1.0;

        for m in slice {
            if !m.magnitude.is_finite() {
                continue;
            }
            match m.op {
                ModifierOp::Override => override_val = Some(m.magnitude),
                ModifierOp::Add => add_sum += m.magnitude,
                ModifierOp::Multiply => mul_prod *= m.magnitude,
                ModifierOp::Divide => {
                    if m.magnitude != 0.0 {
                        div_prod *= m.magnitude;
                    }
                }
            }
        }

        if let Some(ov) = override_val {
            value = ov;
        } else {
            value = ((value + add_sum) * mul_prod) / div_prod;
        }
        if !value.is_finite() {
            value = 0.0;
        }
    }
    canonical_f64(value)
}

/// Apply an instant/permanent modifier operation directly to an attribute base value.
pub fn apply_instant_op(base: f64, op: ModifierOp, magnitude: f64) -> f64 {
    if !magnitude.is_finite() {
        return canonical_f64(base);
    }
    let out = match op {
        ModifierOp::Add => base + magnitude,
        ModifierOp::Multiply => base * magnitude,
        ModifierOp::Divide => {
            if magnitude == 0.0 {
                base
            } else {
                base / magnitude
            }
        }
        ModifierOp::Override => magnitude,
    };
    if out.is_finite() {
        canonical_f64(out)
    } else {
        canonical_f64(base)
    }
}

/// Compute a deterministic topological evaluation order for attributes based on
/// derived formulas and dynamic `min_attribute` / `max_attribute` clamp references.
///
/// Returns `Err(remaining_cycle_nodes)` if a dependency cycle exists.
pub fn compute_attribute_eval_order(
    defs: &BTreeMap<String, AttributeDef>,
) -> Result<Vec<String>, Vec<String>> {
    let mut indegree: BTreeMap<String, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();

    for id in defs.keys() {
        indegree.insert(id.clone(), 0);
        dependents.insert(id.clone(), Vec::new());
    }

    for (id, def) in defs {
        let mut deps: BTreeSet<&str> = BTreeSet::new();
        if let Some(ref min_a) = def.min_attribute {
            if defs.contains_key(min_a) {
                deps.insert(min_a.as_str());
            }
        }
        if let Some(ref max_a) = def.max_attribute {
            if defs.contains_key(max_a) {
                deps.insert(max_a.as_str());
            }
        }
        if let Some(ref formula) = def.derived {
            for dep in formula.referenced_attributes() {
                if defs.contains_key(dep) {
                    deps.insert(dep);
                }
            }
        }
        for dep in deps {
            if let Some(list) = dependents.get_mut(dep) {
                list.push(id.clone());
            }
            if let Some(deg) = indegree.get_mut(id) {
                *deg += 1;
            }
        }
    }

    let mut ready: BTreeSet<String> = indegree
        .iter()
        .filter(|(_, &deg)| deg == 0)
        .map(|(id, _)| id.clone())
        .collect();

    let mut order = Vec::with_capacity(defs.len());
    while let Some(next) = ready.pop_first() {
        order.push(next.clone());
        if let Some(children) = dependents.get(&next) {
            for child in children {
                if let Some(deg) = indegree.get_mut(child) {
                    *deg -= 1;
                    if *deg == 0 {
                        ready.insert(child.clone());
                    }
                }
            }
        }
    }

    if order.len() != defs.len() {
        let cycle: Vec<String> = indegree
            .into_iter()
            .filter(|(_, deg)| *deg > 0)
            .map(|(id, _)| id)
            .collect();
        return Err(cycle);
    }

    Ok(order)
}

/// Clamp `value` using both static (`min_value`/`max_value`) and dynamic
/// (`min_attribute`/`max_attribute`) bounds from `def`.
pub fn clamp_attribute_value(
    def: &AttributeDef,
    value: f64,
    values: &BTreeMap<String, AttributeValue>,
) -> f64 {
    let mut lower = def.min_value.unwrap_or(f64::NEG_INFINITY);
    if let Some(ref min_attr) = def.min_attribute {
        if let Some(bound) = values.get(min_attr) {
            lower = lower.max(bound.current);
        }
    }
    let mut upper = def.max_value.unwrap_or(f64::INFINITY);
    if let Some(ref max_attr) = def.max_attribute {
        if let Some(bound) = values.get(max_attr) {
            upper = upper.min(bound.current);
        }
    }
    if lower > upper {
        // Dynamic upper bound dropped below lower bound (e.g. MaxHealth == 0): clamp to upper.
        return canonical_f64(upper);
    }
    canonical_f64(value.clamp(lower, upper))
}

/// Per-actor attribute storage with canonical hashing and change event emission.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActorAttributes {
    values: BTreeMap<String, AttributeValue>,
}

impl ActorAttributes {
    /// Create empty attribute storage.
    pub fn new() -> Self {
        Self::default()
    }

    /// Initialize an attribute if not already present.
    pub fn insert(&mut self, id: String, value: AttributeValue) {
        self.values.insert(id, value);
    }

    /// Read full `(base, current)` pair.
    pub fn get(&self, id: &str) -> Option<AttributeValue> {
        self.values.get(id).copied()
    }

    /// Read current effective value.
    pub fn current(&self, id: &str) -> Option<f64> {
        self.values.get(id).map(|v| v.current)
    }

    /// Read permanent base value.
    pub fn base(&self, id: &str) -> Option<f64> {
        self.values.get(id).map(|v| v.base)
    }

    /// Mutate base value directly, returning previous and new base values if present.
    pub fn set_base(&mut self, id: &str, new_base: f64) -> Option<(f64, f64)> {
        let entry = self.values.get_mut(id)?;
        let old = entry.base;
        let clean = if new_base.is_finite() {
            canonical_f64(new_base)
        } else {
            old
        };
        entry.base = clean;
        Some((old, clean))
    }

    /// Read-only view of all attributes in canonical sorted order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, AttributeValue)> {
        self.values.iter().map(|(k, &v)| (k.as_str(), v))
    }

    /// Validate that all stored attribute values are finite (used on snapshot restore).
    pub(crate) fn all_finite(&self) -> bool {
        self.values
            .values()
            .all(|v| v.base.is_finite() && v.current.is_finite())
    }

    /// Re-evaluate derived attributes, ordered channel modifiers, and bounds in topological order.
    ///
    /// Returns [`AttributeChangeEvent`] entries for every attribute whose `base` or `current`
    /// bit-representation changed.
    #[allow(clippy::too_many_arguments)]
    pub fn recalculate(
        &mut self,
        tick: Tick,
        actor: ActorId,
        defs: &BTreeMap<String, AttributeDef>,
        eval_order: &[String],
        modifiers: &[AggregatorModifier],
        source_actor: Option<ActorId>,
        source_effect: Option<&str>,
    ) -> Vec<AttributeChangeEvent> {
        // Snapshot old state before recalculation so change events capture exact deltas.
        let before: BTreeMap<String, AttributeValue> = self.values.clone();
        let mut events = Vec::new();

        for attr_id in eval_order {
            if !self.values.contains_key(attr_id) {
                continue;
            }
            let Some(def) = defs.get(attr_id) else {
                continue;
            };

            // 1. Recompute derived base value if this attribute is derived.
            let mut base = if let Some(ref formula) = def.derived {
                formula.evaluate(&self.values)
            } else {
                self.values[attr_id].base
            };

            // 2. Clamp base if configured (prevents phantom vital overflow when dynamic max drops).
            if def.clamp_base {
                base = clamp_attribute_value(def, base, &self.values);
            }

            // 3. Aggregate channel modifiers over base.
            let matching: Vec<&AggregatorModifier> = modifiers
                .iter()
                .filter(|m| m.attribute == *attr_id)
                .collect();
            let aggregated = if matching.is_empty() {
                base
            } else {
                evaluate_channels(base, &matching)
            };

            // 4. Clamp current effective value.
            let current = clamp_attribute_value(def, aggregated, &self.values);

            if let Some(slot) = self.values.get_mut(attr_id) {
                slot.base = base;
                slot.current = current;
            }

            if let Some(&prev) = before.get(attr_id) {
                if prev.base.to_bits() != base.to_bits()
                    || prev.current.to_bits() != current.to_bits()
                {
                    events.push(AttributeChangeEvent {
                        tick,
                        actor,
                        attribute: attr_id.clone(),
                        old_base: prev.base,
                        new_base: base,
                        old_current: prev.current,
                        new_current: current,
                        source_actor,
                        source_effect: source_effect.map(ToString::to_string),
                    });
                }
            }
        }

        events
    }

    /// Mix all attribute base and current values canonically into a SHA-256 hasher.
    pub fn write_hash(&self, hasher: &mut Sha256) {
        hasher.update((self.values.len() as u64).to_le_bytes());
        for (id, val) in &self.values {
            hash_str(hasher, id);
            hash_f64(hasher, val.base);
            hash_f64(hasher, val.current);
        }
    }
}
