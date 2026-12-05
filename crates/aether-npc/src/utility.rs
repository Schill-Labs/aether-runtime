//! Deterministic Infinite Axis Utility System (IAUS) with response curves,
//! Dave Mark compensation factor, inertia/commitment, seeded weighted random selection,
//! and structured debug score breakdowns.

use crate::blackboard::Blackboard;
use crate::math::DeterministicRng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const TIME_EPS: f64 = 1e-6;

fn default_one() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

/// Mathematical curve shaping a normalized `[0.0, 1.0]` consideration input into `[0.0, 1.0]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ResponseCurve {
    /// `clamp(slope * x + intercept, 0, 1)`.
    Linear {
        /// Linear slope `m` (default `1.0`).
        #[serde(default = "default_one")]
        slope: f32,
        /// Y-intercept `b` (default `0.0`).
        #[serde(default)]
        intercept: f32,
    },
    /// Polynomial / quadratic curve `clamp(slope * clamp(x - x_shift, 0, 1)^exponent + y_shift, 0, 1)`.
    Quadratic {
        /// Scale multiplier (default `1.0`).
        #[serde(default = "default_one")]
        slope: f32,
        /// Exponent (e.g. `2.0` for quadratic ease-in, `0.5` for square-root ease-out).
        exponent: f32,
        /// Horizontal shift before exponentiation (default `0.0`).
        #[serde(default)]
        x_shift: f32,
        /// Vertical shift after scaling (default `0.0`).
        #[serde(default)]
        y_shift: f32,
    },
    /// Sigmoid / logistic S-curve `clamp(slope / (1 + exp(-steepness * (x - midpoint))) + y_shift, 0, 1)`.
    Logistic {
        /// Curve steepness `k` (higher = sharper step around `midpoint`).
        steepness: f32,
        /// Inflection point along `[0.0, 1.0]`.
        midpoint: f32,
        /// Amplitude multiplier (default `1.0`).
        #[serde(default = "default_one")]
        slope: f32,
        /// Vertical offset (default `0.0`).
        #[serde(default)]
        y_shift: f32,
    },
    /// Custom piecewise linear interpolation through strictly increasing `[x, y]` control points.
    PiecewiseLinear {
        /// Control points `[x, y]` with `x` strictly ascending in `[0.0, 1.0]` and `y` in `[0.0, 1.0]`.
        points: Vec<[f32; 2]>,
    },
}

impl ResponseCurve {
    /// Identity linear curve `y = x`.
    pub const fn linear() -> Self {
        Self::Linear {
            slope: 1.0,
            intercept: 0.0,
        }
    }

    /// Standard polynomial curve `y = x^exponent`.
    pub const fn quadratic(exponent: f32) -> Self {
        Self::Quadratic {
            slope: 1.0,
            exponent,
            x_shift: 0.0,
            y_shift: 0.0,
        }
    }

    /// Standard logistic S-curve centered at `midpoint` with steepness `steepness`.
    pub const fn logistic(steepness: f32, midpoint: f32) -> Self {
        Self::Logistic {
            steepness,
            midpoint,
            slope: 1.0,
            y_shift: 0.0,
        }
    }

    /// Custom piecewise-linear curve from `[x, y]` control points.
    pub fn piecewise_linear(points: Vec<[f32; 2]>) -> Self {
        Self::PiecewiseLinear { points }
    }

    /// Evaluate the curve at `x` (clamped into `[0.0, 1.0]`), returning a finite value in `[0.0, 1.0]`.
    pub fn evaluate(&self, x: f32) -> f32 {
        let xc = if x.is_finite() {
            x.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let raw = match self {
            Self::Linear { slope, intercept } => slope * xc + intercept,
            Self::Quadratic {
                slope,
                exponent,
                x_shift,
                y_shift,
            } => {
                let base = (xc - x_shift).clamp(0.0, 1.0);
                slope * base.powf(*exponent) + y_shift
            }
            Self::Logistic {
                steepness,
                midpoint,
                slope,
                y_shift,
            } => {
                let exp_arg = (-steepness * (xc - midpoint)).clamp(-80.0, 80.0);
                slope / (1.0 + exp_arg.exp()) + y_shift
            }
            Self::PiecewiseLinear { points } => eval_piecewise(points, xc),
        };
        if raw.is_finite() {
            raw.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

fn eval_piecewise(points: &[[f32; 2]], x: f32) -> f32 {
    if points.is_empty() {
        return 0.0;
    }
    if points.len() == 1 || x <= points[0][0] {
        return points[0][1];
    }
    let last = points[points.len() - 1];
    if x >= last[0] {
        return last[1];
    }
    for window in points.windows(2) {
        let [x0, y0] = window[0];
        let [x1, y1] = window[1];
        if x <= x1 {
            let span = x1 - x0;
            if span <= 1e-9 {
                return y1;
            }
            let t = ((x - x0) / span).clamp(0.0, 1.0);
            return y0 + (y1 - y0) * t;
        }
    }
    last[1]
}

/// One scored input axis contributing to a [`UtilityActionDef`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsiderationDef {
    /// Optional human-readable label (defaults to `input_key`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Blackboard key read as a number (`Float`, `Int`, or `Bool`).
    pub input_key: String,
    /// Minimum bookend mapped to `0.0`.
    pub min: f32,
    /// Maximum bookend mapped to `1.0` (must be strictly greater than `min`).
    pub max: f32,
    /// Fallback raw input value when `input_key` is absent from the blackboard (default `0.0`).
    #[serde(default)]
    pub default_input: f32,
    /// Response curve shaping normalized input.
    pub curve: ResponseCurve,
    /// When true, replaces curve output `y` with `1.0 - y`.
    #[serde(default)]
    pub invert: bool,
}

impl ConsiderationDef {
    /// Display name for breakdowns and dumps.
    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.input_key)
    }

    /// Evaluate against `blackboard`, returning a detailed [`ConsiderationScore`].
    pub fn evaluate(&self, blackboard: &Blackboard) -> ConsiderationScore {
        let raw_input = blackboard
            .as_number(&self.input_key)
            .filter(|v| v.is_finite())
            .unwrap_or(self.default_input);
        let span = self.max - self.min;
        let normalized = if span.is_finite() && span > 1e-9 {
            ((raw_input - self.min) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let curve_output = self.curve.evaluate(normalized);
        let final_score = if self.invert {
            (1.0 - curve_output).clamp(0.0, 1.0)
        } else {
            curve_output
        };
        ConsiderationScore {
            name: self.display_name().to_string(),
            input_key: self.input_key.clone(),
            raw_input,
            normalized,
            curve_output,
            final_score,
        }
    }
}

/// Candidate action evaluated by a [`UtilityBrain`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UtilityActionDef {
    /// Unique identifier for this action.
    pub id: String,
    /// Base priority multiplier (`>= 0.0`, default `1.0`).
    #[serde(default = "default_one")]
    pub weight: f32,
    /// Additive hysteresis bonus applied while this action is currently active and non-vetoed.
    #[serde(default)]
    pub inertia_bonus: f32,
    /// Minimum commitment duration in simulation seconds before another action can replace
    /// this action (broken early if this action's score drops to `0.0` or override margin is exceeded).
    #[serde(default)]
    pub min_commitment_secs: f32,
    /// Optional lockout duration in seconds after switching away from this action.
    #[serde(default)]
    pub cooldown_secs: f32,
    /// Considerations multiplied (with optional compensation factor) to score this action.
    #[serde(default)]
    pub considerations: Vec<ConsiderationDef>,
}

/// How [`UtilityBrain`] picks among eligible scored actions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum SelectionPolicy {
    /// Always pick the highest effective score (deterministic tie-break: weight desc, id asc).
    #[default]
    HighestScore,
    /// Sample probabilistically proportional to `score^(1 / temperature)` using a seeded RNG.
    WeightedRandom {
        /// Optional cap on top-scoring candidates eligible for the draw (`>= 1` when `Some`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top_k: Option<usize>,
        /// Softness exponent denominator (`> 0.0`, default `1.0`). Smaller values favor top scores.
        #[serde(default = "default_one")]
        temperature: f32,
        /// Minimum effective score required to enter the weighted pool (default `0.0`).
        #[serde(default)]
        min_score: f32,
    },
}

/// Complete utility action set configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UtilitySet {
    /// Human-readable set name.
    pub name: String,
    /// Selection strategy (argmax or seeded weighted random).
    #[serde(default)]
    pub policy: SelectionPolicy,
    /// Apply Dave Mark's IAUS compensation factor when combining multiple considerations.
    #[serde(default = "default_true")]
    pub use_compensation: bool,
    /// Optional score margin above the committed action's effective score that breaks
    /// `min_commitment_secs` early (e.g. emergency interrupt). `None` keeps strict commitment while valid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commitment_override_margin: Option<f32>,
    /// Candidate actions.
    pub actions: Vec<UtilityActionDef>,
}

/// Debug breakdown for one evaluated consideration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConsiderationScore {
    /// Display name.
    pub name: String,
    /// Blackboard key queried.
    pub input_key: String,
    /// Raw input value read from blackboard (or default).
    pub raw_input: f32,
    /// Normalized `[0.0, 1.0]` value before response curve.
    pub normalized: f32,
    /// Output of response curve before optional inversion.
    pub curve_output: f32,
    /// Final `[0.0, 1.0]` contribution after optional inversion.
    pub final_score: f32,
}

/// Debug breakdown for one candidate action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionScoreBreakdown {
    /// Action identifier.
    pub action_id: String,
    /// Per-consideration evaluation trace.
    pub considerations: Vec<ConsiderationScore>,
    /// Uncompensated product of consideration scores.
    pub raw_product: f32,
    /// Dave Mark compensation factor `1 - 1/n` (`0.0` when disabled or `n <= 1`).
    pub compensation_factor: f32,
    /// Score after applying compensation factor (before weight/inertia).
    pub compensated_score: f32,
    /// Action weight multiplier.
    pub weight: f32,
    /// Inertia bonus actually applied on this tick (`0.0` if inactive or vetoed).
    pub inertia_applied: f32,
    /// Final effective score used for ranking and weighted sampling.
    pub effective_score: f32,
    /// True if skipped because the action is currently on cooldown.
    pub on_cooldown: bool,
    /// Name of the first consideration that scored `0.0` and vetoed the action, if any.
    pub vetoed_by: Option<String>,
}

/// Explanation of why a decision selected its winning action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SelectionReason {
    /// Selected highest effective score.
    HighestScore,
    /// Selected via seeded weighted random roll.
    WeightedRandom {
        /// Uniform sample drawn in `[0.0, total_weight)`.
        roll: f32,
        /// Sum of candidate weights in the draw pool.
        total_weight: f32,
        /// Number of candidates in the draw pool.
        pool_size: usize,
    },
    /// Retained current action because `min_commitment_secs` has not yet elapsed.
    Committed {
        /// Remaining commitment time in seconds.
        remaining_secs: f32,
    },
    /// Broke commitment early because a challenger exceeded `commitment_override_margin`.
    CommitmentOverridden {
        /// Previously committed action id.
        previous_action: String,
    },
    /// No action had a strictly positive eligible score.
    NoEligibleAction,
}

/// Result of evaluating a [`UtilitySet`] on one tick, including full score breakdowns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UtilityDecision {
    /// Winning action id, if any action was eligible.
    pub selected_action: Option<String>,
    /// Selection rationale.
    pub reason: SelectionReason,
    /// Sorted score breakdown (descending effective score, deterministic tie-break).
    pub breakdowns: Vec<ActionScoreBreakdown>,
}

impl UtilityDecision {
    /// Render a readable debug score table for tools and diagnostics.
    pub fn dump_text(&self) -> String {
        let mut out = format!(
            "UtilityDecision: selected={:?} reason={:?}\n",
            self.selected_action, self.reason
        );
        for b in &self.breakdowns {
            out.push_str(&format!(
                "  - {:<20} eff={:.4} (comp={:.4} * w={:.2} + inertia={:.2}, raw={:.4}, mod={:.3})",
                b.action_id,
                b.effective_score,
                b.compensated_score,
                b.weight,
                b.inertia_applied,
                b.raw_product,
                b.compensation_factor
            ));
            if b.on_cooldown {
                out.push_str(" [COOLDOWN]");
            }
            if let Some(ref veto) = b.vetoed_by {
                out.push_str(&format!(" [VETOED by {veto}]"));
            }
            out.push('\n');
            for c in &b.considerations {
                out.push_str(&format!(
                    "      * {} ({}): raw={:.3} -> norm={:.3} -> curve={:.3} -> final={:.3}\n",
                    c.name, c.input_key, c.raw_input, c.normalized, c.curve_output, c.final_score
                ));
            }
        }
        out
    }
}

/// Apply Dave Mark's IAUS compensation factor to `raw_product` across `consideration_count` axes.
///
/// Returns `(compensation_factor, compensated_score)`.
pub fn apply_compensation(raw_product: f32, consideration_count: usize) -> (f32, f32) {
    if consideration_count <= 1 || raw_product <= 0.0 {
        return (0.0, raw_product.clamp(0.0, 1.0));
    }
    let mod_factor = 1.0 - (1.0 / (consideration_count as f32));
    let makeup = (1.0 - raw_product) * mod_factor;
    let compensated = (raw_product + makeup * raw_product).clamp(0.0, 1.0);
    (mod_factor, compensated)
}

/// Stateful per-NPC Utility AI evaluator tracking active commitment, inertia, cooldowns, and RNG.
#[derive(Clone, Debug)]
pub struct UtilityBrain {
    set: UtilitySet,
    rng: DeterministicRng,
    time_secs: f64,
    active_action: Option<String>,
    active_elapsed_secs: f64,
    cooldowns: BTreeMap<String, f64>,
    last_decision: Option<UtilityDecision>,
}

impl UtilityBrain {
    /// Construct a new brain from a [`UtilitySet`] and fixed deterministic RNG `seed`.
    pub fn new(set: UtilitySet, seed: u64) -> Self {
        Self {
            set,
            rng: DeterministicRng::new(seed),
            time_secs: 0.0,
            active_action: None,
            active_elapsed_secs: 0.0,
            cooldowns: BTreeMap::new(),
            last_decision: None,
        }
    }

    /// Borrow the underlying [`UtilitySet`].
    pub fn set(&self) -> &UtilitySet {
        &self.set
    }

    /// Currently active action id, if any.
    pub fn active_action(&self) -> Option<&str> {
        self.active_action.as_deref()
    }

    /// Elapsed simulation time spent in the current action.
    pub fn active_elapsed_secs(&self) -> f64 {
        self.active_elapsed_secs
    }

    /// Current deterministic simulation clock in seconds.
    pub fn time_secs(&self) -> f64 {
        self.time_secs
    }

    /// Most recent [`UtilityDecision`] produced by [`Self::select`].
    pub fn last_decision(&self) -> Option<&UtilityDecision> {
        self.last_decision.as_ref()
    }

    /// Clear the active action (for example, when an action completes or is interrupted externally)
    /// and start its cooldown if configured.
    pub fn clear_active(&mut self) {
        if let Some(prev) = self.active_action.take() {
            self.start_cooldown_for(&prev);
        }
        self.active_elapsed_secs = 0.0;
    }

    /// Evaluate all actions without mutating RNG, active commitment, or cooldown state.
    pub fn evaluate_scores(&self, blackboard: &Blackboard) -> Vec<ActionScoreBreakdown> {
        let mut breakdowns: Vec<ActionScoreBreakdown> = self
            .set
            .actions
            .iter()
            .map(|action| self.score_action(action, blackboard))
            .collect();
        sort_breakdowns(&mut breakdowns);
        breakdowns
    }

    /// Advance the brain by `dt` seconds and select the next action deterministically.
    pub fn select(&mut self, blackboard: &Blackboard, dt: f32) -> UtilityDecision {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        self.time_secs += f64::from(dt);
        if self.active_action.is_some() {
            self.active_elapsed_secs += f64::from(dt);
        }

        let breakdowns = self.evaluate_scores(blackboard);

        // Check whether the currently active action is still committed.
        let mut commitment_overridden_from: Option<String> = None;
        if let Some(ref current_id) = self.active_action {
            if let Some(def) = self.set.actions.iter().find(|a| &a.id == current_id) {
                let remaining = f64::from(def.min_commitment_secs) - self.active_elapsed_secs;
                let current_bd = breakdowns.iter().find(|b| &b.action_id == current_id);
                let current_valid = current_bd.is_some_and(|b| {
                    b.effective_score > 0.0 && !b.on_cooldown && b.vetoed_by.is_none()
                });

                if remaining > TIME_EPS && current_valid {
                    let current_score = current_bd.map_or(0.0, |b| b.effective_score);
                    let override_challenger =
                        self.set.commitment_override_margin.and_then(|margin| {
                            breakdowns.iter().find(|b| {
                                &b.action_id != current_id
                                    && b.effective_score > current_score + margin
                            })
                        });

                    if override_challenger.is_none() {
                        let decision = UtilityDecision {
                            selected_action: Some(current_id.clone()),
                            reason: SelectionReason::Committed {
                                remaining_secs: remaining as f32,
                            },
                            breakdowns,
                        };
                        self.last_decision = Some(decision.clone());
                        return decision;
                    } else {
                        commitment_overridden_from = Some(current_id.clone());
                    }
                }
            }
        }

        let (selected, base_reason) = match self.set.policy {
            SelectionPolicy::HighestScore => select_highest(&breakdowns),
            SelectionPolicy::WeightedRandom {
                top_k,
                temperature,
                min_score,
            } => select_weighted_random(&breakdowns, top_k, temperature, min_score, &mut self.rng),
        };

        let reason = match (commitment_overridden_from, &selected) {
            (Some(prev), Some(next)) if *next != prev => SelectionReason::CommitmentOverridden {
                previous_action: prev,
            },
            _ => base_reason,
        };

        // Update active action & start cooldown when leaving a previous action.
        if self.active_action != selected {
            if let Some(prev) = self.active_action.take() {
                self.start_cooldown_for(&prev);
            }
            self.active_action = selected.clone();
            self.active_elapsed_secs = 0.0;
        }

        let decision = UtilityDecision {
            selected_action: selected,
            reason,
            breakdowns,
        };
        self.last_decision = Some(decision.clone());
        decision
    }

    fn start_cooldown_for(&mut self, action_id: &str) {
        if let Some(def) = self.set.actions.iter().find(|a| a.id == action_id) {
            if def.cooldown_secs > 0.0 && def.cooldown_secs.is_finite() {
                self.cooldowns.insert(
                    def.id.clone(),
                    self.time_secs + f64::from(def.cooldown_secs),
                );
            }
        }
    }

    fn is_on_cooldown(&self, action_id: &str) -> bool {
        self.cooldowns
            .get(action_id)
            .is_some_and(|&until| self.time_secs + TIME_EPS < until)
    }

    fn score_action(
        &self,
        action: &UtilityActionDef,
        blackboard: &Blackboard,
    ) -> ActionScoreBreakdown {
        let is_active = self.active_action.as_deref() == Some(action.id.as_str());
        let on_cooldown = !is_active && self.is_on_cooldown(&action.id);
        let mut considerations = Vec::with_capacity(action.considerations.len());
        let mut raw_product = 1.0f32;
        let mut vetoed_by = None;

        for c in &action.considerations {
            let cs = c.evaluate(blackboard);
            if cs.final_score <= 0.0 && vetoed_by.is_none() {
                vetoed_by = Some(cs.name.clone());
            }
            raw_product *= cs.final_score;
            considerations.push(cs);
        }

        if action.considerations.is_empty() {
            raw_product = 1.0;
        }
        if vetoed_by.is_some() {
            raw_product = 0.0;
        }

        let (compensation_factor, compensated_score) = if self.set.use_compensation {
            apply_compensation(raw_product, action.considerations.len())
        } else {
            (0.0, raw_product.clamp(0.0, 1.0))
        };

        let weighted = if on_cooldown || vetoed_by.is_some() {
            0.0
        } else {
            (compensated_score * action.weight).max(0.0)
        };

        // Never grant inertia to a vetoed or cooling-down action.
        let inertia_applied = if is_active && weighted > 0.0 {
            action.inertia_bonus.max(0.0)
        } else {
            0.0
        };
        let effective_score = if weighted > 0.0 {
            weighted + inertia_applied
        } else {
            0.0
        };

        ActionScoreBreakdown {
            action_id: action.id.clone(),
            considerations,
            raw_product,
            compensation_factor,
            compensated_score,
            weight: action.weight,
            inertia_applied,
            effective_score,
            on_cooldown,
            vetoed_by,
        }
    }
}

fn sort_breakdowns(breakdowns: &mut [ActionScoreBreakdown]) {
    breakdowns.sort_by(|a, b| {
        b.effective_score
            .total_cmp(&a.effective_score)
            .then_with(|| b.weight.total_cmp(&a.weight))
            .then_with(|| a.action_id.cmp(&b.action_id))
    });
}

fn select_highest(breakdowns: &[ActionScoreBreakdown]) -> (Option<String>, SelectionReason) {
    match breakdowns.first() {
        Some(best) if best.effective_score > 0.0 => {
            (Some(best.action_id.clone()), SelectionReason::HighestScore)
        }
        _ => (None, SelectionReason::NoEligibleAction),
    }
}

fn select_weighted_random(
    breakdowns: &[ActionScoreBreakdown],
    top_k: Option<usize>,
    temperature: f32,
    min_score: f32,
    rng: &mut DeterministicRng,
) -> (Option<String>, SelectionReason) {
    let temp = if temperature.is_finite() && temperature > 1e-4 {
        temperature
    } else {
        1.0
    };
    let exponent = 1.0 / temp;
    let limit = top_k.unwrap_or(breakdowns.len());

    let mut pool: Vec<(&str, f32)> = Vec::new();
    let mut total_weight = 0.0f32;
    for b in breakdowns.iter().take(limit) {
        if b.effective_score > 0.0 && b.effective_score >= min_score {
            let w = b.effective_score.powf(exponent);
            if w.is_finite() && w > 0.0 {
                total_weight += w;
                pool.push((b.action_id.as_str(), w));
            }
        }
    }

    if pool.is_empty() || total_weight <= 0.0 {
        return (None, SelectionReason::NoEligibleAction);
    }

    let roll = rng.next_f32() * total_weight;
    let mut accum = 0.0f32;
    let mut chosen = pool[pool.len() - 1].0;
    for &(id, w) in &pool {
        accum += w;
        if roll < accum {
            chosen = id;
            break;
        }
    }

    (
        Some(chosen.to_string()),
        SelectionReason::WeightedRandom {
            roll,
            total_weight,
            pool_size: pool.len(),
        },
    )
}
