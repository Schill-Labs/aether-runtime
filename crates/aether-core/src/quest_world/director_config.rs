//! Encounter Director tuning as data. Every number the Director uses comes from here.
//!
//! The published JSON Schema (`docs/quests/director.schema.json`) is generated from these types.

use super::defs::{CompareOp, MAX_SECONDS};
use super::state::{validate_id, StateValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const DIRECTOR_SCHEMA_VERSION: u32 = 1;

fn one_f() -> f32 {
    1.0
}

fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

fn ground() -> String {
    "ground".to_string()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectorConfig {
    pub schema_version: u32,
    /// Seconds between Director decisions.
    pub tick_s: f32,
    /// Players of one party closer than this (chained) share one tension value.
    pub split_distance_m: f32,
    #[serde(default = "one")]
    pub default_tier: u32,
    pub tension: TensionConfig,
    pub inputs: Vec<InputRule>,
    pub roll: RollConfig,
    pub spawn: SpawnConfig,
    pub tiers: Vec<TierConfig>,
    /// One row per group size; the largest row not above the group size applies.
    pub squad: Vec<SquadConfig>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub difficulties: BTreeMap<String, DifficultyConfig>,
    /// Difficulty preset in force at the start; absent means all factors 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_difficulty: Option<String>,
    /// Region used when the game does not name one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_region: Option<String>,
    pub events: Vec<EventConfig>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meters: Vec<MeterConfig>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TensionConfig {
    #[serde(default)]
    pub initial: f32,
    pub max: f32,
    /// At or above this the group is in `peak`.
    pub peak_at: f32,
    /// Reaching this starts `relax`.
    pub relax_at: f32,
    pub relax_duration_s: f32,
    /// Tension falls in a straight line to this value across the relax period.
    pub relax_end: f32,
    /// This many kills inside the window also starts `relax`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub major_fight: Option<MajorFight>,
    /// Custom gameplay event names that start `relax` at once.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub relax_events: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MajorFight {
    pub kills: u32,
    pub window_s: f32,
}

/// What an input rule measures, once per tick and group.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Signal {
    /// Always 1.
    Passive,
    ShotsLoud,
    ShotsSuppressed,
    Explosions,
    /// Sum of loudness of noises within `radius_m` of a group member.
    Noise {
        radius_m: f32,
    },
    /// Health points reported by `damage_taken`.
    DamageTaken,
    PlayersDowned,
    Kills,
    /// 1 when any enemy near the group is aware of it.
    EnemyAware {
        radius_m: f32,
    },
    /// Number of living enemies near the group.
    EnemiesAlive {
        radius_m: f32,
    },
    /// 1 when no enemy is near the group.
    NoEnemyNear {
        radius_m: f32,
    },
    /// Average missing health of the group, 0..=1.
    HealthDeficit,
    /// Average missing ammunition of the group, 0..=1.
    AmmoDeficit,
    /// 1 once this long has passed without an encounter.
    SinceEncounter {
        seconds: f32,
    },
    /// 1 when nobody is aware and no shot was fired this tick.
    Calm,
    /// 1 when every member is sheltered.
    Sheltered,
    /// Director events that ended since the last tick.
    EventsEnded,
    /// Occurrences of a custom gameplay event.
    Custom {
        name: String,
    },
    /// A level the game computes (`WorldQueries::signal`).
    World {
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InputRule {
    pub id: String,
    pub signal: Signal,
    /// Tension change per unit of the signal per tick (negative lowers it).
    pub gain: f32,
    /// Largest absolute change from this rule in one tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap: Option<f32>,
    /// Only while tension is above this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_above: Option<f32>,
    /// Only while tension is below this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_below: Option<f32>,
    /// Multiply by the tier's `passive_factor`.
    #[serde(default)]
    pub tier_scaled: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RollConfig {
    /// In `peak` the chance per tick is
    /// `clamp((tension - zero_at) / span, 0, 1) * max_probability`.
    pub zero_at: f32,
    pub span: f32,
    pub max_probability: f32,
    /// Chance per tick of an ambient event in `build_up`.
    #[serde(default)]
    pub ambient_probability: f32,
    /// Quiet time after any non-ambient event begins.
    pub global_cooldown_s: f32,
    pub max_active_events: u32,
    pub max_active_major: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpawnConfig {
    /// No spawn point is closer than this to any player.
    pub min_distance_m: f32,
    /// A spawn point is no farther than this from the group it targets.
    pub max_distance_m: f32,
    /// Agents farther than this from every player...
    pub despawn_distance_m: f32,
    /// ...for this long are removed.
    pub despawn_after_s: f32,
    /// Random points tried per placement.
    pub candidate_attempts: u32,
    /// Further ticks a rolled event keeps looking for hidden points before it is cancelled.
    /// Events asked for by a quest or by hand keep trying.
    pub retry_limit: u32,
    /// Spread of one group of agents around its anchor point.
    pub cluster_radius_m: f32,
    pub near_radius_m: f32,
    /// Hostiles allowed within `near_radius_m` of a group.
    pub max_active_near: u32,
    pub max_active_world: u32,
    /// Heights above the spawn point that must all be hidden from every player.
    pub sample_heights_m: Vec<f32>,
    /// Half width of the body; both sides must be hidden too.
    #[serde(default)]
    pub sample_half_width_m: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TierConfig {
    pub tier: u32,
    /// Spawn budget for one player.
    pub budget: f32,
    #[serde(default = "one_f")]
    pub passive_factor: f32,
    /// Event weight factor by event class; a missing class is 1.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub class_weights: BTreeMap<String, f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SquadConfig {
    pub players: u32,
    #[serde(default = "one_f")]
    pub budget_factor: f32,
    #[serde(default = "one_f")]
    pub event_rate: f32,
    #[serde(default = "one_f")]
    pub tension_growth: f32,
    #[serde(default = "one_f")]
    pub health_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DifficultyConfig {
    #[serde(default = "one_f")]
    pub budget_scale: f32,
    #[serde(default = "one_f")]
    pub tension_growth_scale: f32,
    #[serde(default = "one_f")]
    pub event_rate_scale: f32,
    #[serde(default = "one_f")]
    pub relax_duration_scale: f32,
    #[serde(default = "one_f")]
    pub health_scale: f32,
}

impl Default for DifficultyConfig {
    fn default() -> Self {
        Self {
            budget_scale: 1.0,
            tension_growth_scale: 1.0,
            event_rate_scale: 1.0,
            relax_duration_scale: 1.0,
            health_scale: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SpawnSpec {
    pub archetype: String,
    /// Budget points per agent.
    pub cost: f32,
    #[serde(default)]
    pub min: u32,
    pub max: u32,
    /// Only from this threat tier on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_tier: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_distance_m: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_distance_m: Option<f32>,
    /// Surface name passed to the navigation query.
    #[serde(default = "ground")]
    pub surface: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlagRequirement {
    /// A world-scoped flag.
    pub id: String,
    #[serde(default)]
    pub op: CompareOp,
    pub value: StateValue,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EventConfig {
    pub id: String,
    #[serde(default)]
    pub title: String,
    /// Free name used by tier weights.
    pub class: String,
    /// Counts against `max_active_major`.
    #[serde(default)]
    pub major: bool,
    /// Rolls in `build_up`, ignores the global cooldown and the event cap.
    #[serde(default)]
    pub ambient: bool,
    /// Base weight. Zero: only on request.
    #[serde(default)]
    pub weight: f32,
    /// When present, the weight is the value for the current region (missing region: 0).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub region_weights: BTreeMap<String, f32>,
    /// Weight factor per active condition tag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub condition_weights: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<FlagRequirement>,
    #[serde(default)]
    pub cooldown_s: f32,
    /// The event ends after this long even if agents remain. Zero: only when they are gone
    /// (an event without agents ends on its first tick).
    #[serde(default)]
    pub duration_s: f32,
    /// Delay before agents appear.
    #[serde(default)]
    pub spawn_delay_s: f32,
    #[serde(default = "one_f")]
    pub budget_multiplier: f32,
    /// Scale `min` and `max` by the squad budget factor.
    #[serde(default = "yes")]
    pub scale_counts: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spawns: Vec<SpawnSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<PlacementConfig>,
    /// Spawned agents already know where the group is.
    #[serde(default)]
    pub aware: bool,
    /// Passed through to the game when the event starts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, Value>,
}

/// A named accumulator that fires something when full.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeterConfig {
    pub id: String,
    /// Same signals as tension rules; gains add per unit per tick.
    pub gains: Vec<MeterGain>,
    #[serde(default)]
    pub decay_per_tick: f32,
    pub full_at: f32,
    /// Director event requested when full. The meter then returns to zero.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_full: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MeterGain {
    pub signal: Signal,
    pub gain: f32,
}

pub fn director_schema() -> Value {
    serde_json::to_value(schemars::schema_for!(DirectorConfig)).expect("schema serialises")
}

impl DirectorConfig {
    pub fn from_json(source: &str, json: &str) -> Result<Self, Vec<String>> {
        let config: DirectorConfig =
            serde_json::from_str(json).map_err(|e| vec![format!("{source}: {e}")])?;
        config
            .validate()
            .map_err(|errors| {
                errors
                    .into_iter()
                    .map(|e| format!("{source}: {e}"))
                    .collect::<Vec<_>>()
            })
            .map(|()| config)
    }

    pub fn event(&self, id: &str) -> Option<&EventConfig> {
        self.events.iter().find(|e| e.id == id)
    }

    pub fn tier(&self, tier: u32) -> Option<&TierConfig> {
        self.tiers.iter().find(|t| t.tier == tier)
    }

    pub fn squad_for(&self, players: usize) -> SquadConfig {
        self.squad
            .iter()
            .filter(|s| s.players as usize <= players.max(1))
            .max_by_key(|s| s.players)
            .copied()
            .unwrap_or(SquadConfig {
                players: 1,
                budget_factor: 1.0,
                event_rate: 1.0,
                tension_growth: 1.0,
                health_scale: 1.0,
            })
    }

    pub fn difficulty(&self, name: Option<&str>) -> DifficultyConfig {
        name.and_then(|n| self.difficulties.get(n))
            .copied()
            .unwrap_or_default()
    }

    /// Every problem in the file.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut e = Vec::new();
        if self.schema_version != DIRECTOR_SCHEMA_VERSION {
            e.push(format!(
                "schema_version {} is not {DIRECTOR_SCHEMA_VERSION}",
                self.schema_version
            ));
        }
        let positive = |e: &mut Vec<String>, name: &str, v: f32| {
            if !(v.is_finite() && v > 0.0 && v <= MAX_SECONDS) {
                e.push(format!("{name} must be above 0, is {v}"));
            }
        };
        let not_negative = |e: &mut Vec<String>, name: &str, v: f32| {
            if !(v.is_finite() && (0.0..=MAX_SECONDS).contains(&v)) {
                e.push(format!("{name} must not be negative, is {v}"));
            }
        };
        let finite = |e: &mut Vec<String>, name: &str, v: f32| {
            if !v.is_finite() {
                e.push(format!("{name} must be finite"));
            }
        };

        positive(&mut e, "tick_s", self.tick_s);
        if self.tick_s < 0.05 {
            e.push("tick_s below 0.05 is not supported".to_string());
        }
        positive(&mut e, "split_distance_m", self.split_distance_m);

        let t = &self.tension;
        positive(&mut e, "tension.max", t.max);
        positive(&mut e, "tension.relax_duration_s", t.relax_duration_s);
        if !(t.peak_at > 0.0 && t.peak_at < t.relax_at && t.relax_at <= t.max) {
            e.push("tension needs 0 < peak_at < relax_at <= max".to_string());
        }
        if !(t.relax_end >= 0.0 && t.relax_end < t.relax_at) {
            e.push("tension.relax_end must be in [0, relax_at)".to_string());
        }
        if !(t.initial >= 0.0 && t.initial < t.relax_at) {
            e.push("tension.initial must be in [0, relax_at)".to_string());
        }
        if let Some(m) = t.major_fight {
            if m.kills == 0 {
                e.push("tension.major_fight.kills must be at least 1".to_string());
            }
            positive(&mut e, "tension.major_fight.window_s", m.window_s);
        }

        let r = &self.roll;
        positive(&mut e, "roll.span", r.span);
        finite(&mut e, "roll.zero_at", r.zero_at);
        for (name, p) in [
            ("roll.max_probability", r.max_probability),
            ("roll.ambient_probability", r.ambient_probability),
        ] {
            if !(0.0..=1.0).contains(&p) {
                e.push(format!("{name} must be in [0, 1]"));
            }
        }
        not_negative(&mut e, "roll.global_cooldown_s", r.global_cooldown_s);

        let s = &self.spawn;
        not_negative(&mut e, "spawn.min_distance_m", s.min_distance_m);
        positive(&mut e, "spawn.max_distance_m", s.max_distance_m);
        if s.max_distance_m < s.min_distance_m {
            e.push("spawn.max_distance_m is below min_distance_m".to_string());
        }
        if s.despawn_distance_m <= s.max_distance_m {
            e.push("spawn.despawn_distance_m must exceed max_distance_m".to_string());
        }
        not_negative(&mut e, "spawn.despawn_after_s", s.despawn_after_s);
        if !(1..=4096).contains(&s.candidate_attempts) {
            e.push("spawn.candidate_attempts must be in 1..=4096".to_string());
        }
        not_negative(&mut e, "spawn.cluster_radius_m", s.cluster_radius_m);
        positive(&mut e, "spawn.near_radius_m", s.near_radius_m);
        if s.max_active_world > 4096 || s.max_active_near > s.max_active_world {
            e.push("spawn caps need max_active_near <= max_active_world <= 4096".to_string());
        }
        if s.sample_heights_m.is_empty() || s.sample_heights_m.len() > 8 {
            e.push("spawn.sample_heights_m needs 1..=8 heights".to_string());
        }
        for h in &s.sample_heights_m {
            not_negative(&mut e, "spawn.sample_heights_m", *h);
        }
        not_negative(&mut e, "spawn.sample_half_width_m", s.sample_half_width_m);

        if self.tier(self.default_tier).is_none() {
            e.push(format!(
                "default_tier {} has no tier row",
                self.default_tier
            ));
        }
        let mut tiers = BTreeSet::new();
        for tier in &self.tiers {
            if !tiers.insert(tier.tier) {
                e.push(format!("tier {} appears twice", tier.tier));
            }
            not_negative(&mut e, "tier.budget", tier.budget);
            not_negative(&mut e, "tier.passive_factor", tier.passive_factor);
            for w in tier.class_weights.values() {
                not_negative(&mut e, "tier.class_weights", *w);
            }
        }
        let mut sizes = BTreeSet::new();
        for row in &self.squad {
            if row.players == 0 || !sizes.insert(row.players) {
                e.push("squad rows need distinct player counts of at least 1".to_string());
            }
            for v in [
                row.budget_factor,
                row.event_rate,
                row.tension_growth,
                row.health_scale,
            ] {
                not_negative(&mut e, "squad factor", v);
            }
        }
        for d in self.difficulties.values() {
            for v in [
                d.budget_scale,
                d.tension_growth_scale,
                d.event_rate_scale,
                d.health_scale,
            ] {
                not_negative(&mut e, "difficulty factor", v);
            }
            positive(
                &mut e,
                "difficulty.relax_duration_scale",
                d.relax_duration_scale,
            );
        }
        if let Some(d) = &self.default_difficulty {
            if !self.difficulties.contains_key(d) {
                e.push(format!("default_difficulty '{d}' is not defined"));
            }
        }

        let mut rules = BTreeSet::new();
        for rule in &self.inputs {
            if let Err(err) = validate_id(&rule.id) {
                e.push(format!("input {err}"));
            }
            if !rules.insert(&rule.id) {
                e.push(format!("input '{}' appears twice", rule.id));
            }
            finite(&mut e, "input gain", rule.gain);
            if let Some(cap) = rule.cap {
                not_negative(&mut e, "input cap", cap);
            }
            check_signal(&mut e, &rule.signal);
        }

        let mut events = BTreeSet::new();
        for ev in &self.events {
            let at = format!("event '{}'", ev.id);
            if let Err(err) = validate_id(&ev.id) {
                e.push(format!("event {err}"));
            }
            if !events.insert(&ev.id) {
                e.push(format!("{at} appears twice"));
            }
            not_negative(&mut e, &format!("{at} weight"), ev.weight);
            for w in ev
                .region_weights
                .values()
                .chain(ev.condition_weights.values())
            {
                not_negative(&mut e, &format!("{at} weight"), *w);
            }
            not_negative(&mut e, &format!("{at} cooldown_s"), ev.cooldown_s);
            not_negative(&mut e, &format!("{at} duration_s"), ev.duration_s);
            not_negative(&mut e, &format!("{at} spawn_delay_s"), ev.spawn_delay_s);
            not_negative(
                &mut e,
                &format!("{at} budget_multiplier"),
                ev.budget_multiplier,
            );
            if !ev.spawns.is_empty() && ev.spawns.iter().all(|sp| sp.min_tier.is_some()) {
                e.push(format!("{at} needs a spawn without min_tier"));
            }
            for sp in &ev.spawns {
                if let Err(err) = validate_id(&sp.archetype) {
                    e.push(format!("{at} archetype {err}"));
                }
                positive(&mut e, &format!("{at} cost"), sp.cost);
                if sp.max == 0 || sp.min > sp.max || sp.max > 256 {
                    e.push(format!(
                        "{at} '{}' needs min <= max and max in 1..=256",
                        sp.archetype
                    ));
                }
            }
            if let Some(p) = &ev.placement {
                let min = p.min_distance_m.unwrap_or(s.min_distance_m);
                let max = p.max_distance_m.unwrap_or(s.max_distance_m);
                not_negative(&mut e, &format!("{at} min_distance_m"), min);
                positive(&mut e, &format!("{at} max_distance_m"), max);
                if max < min {
                    e.push(format!("{at} placement max distance is below min"));
                }
                if max >= s.despawn_distance_m {
                    e.push(format!("{at} would spawn beyond the despawn distance"));
                }
            }
            for req in &ev.requires {
                if let Err(err) = validate_id(&req.id) {
                    e.push(format!("{at} requirement {err}"));
                }
            }
        }

        let mut meters = BTreeSet::new();
        for m in &self.meters {
            if let Err(err) = validate_id(&m.id) {
                e.push(format!("meter {err}"));
            }
            if !meters.insert(&m.id) {
                e.push(format!("meter '{}' appears twice", m.id));
            }
            positive(&mut e, "meter.full_at", m.full_at);
            not_negative(&mut e, "meter.decay_per_tick", m.decay_per_tick);
            for g in &m.gains {
                finite(&mut e, "meter gain", g.gain);
                check_signal(&mut e, &g.signal);
            }
            if let Some(ev) = &m.on_full {
                if self.event(ev).is_none() {
                    e.push(format!("meter '{}' requests unknown event '{ev}'", m.id));
                }
            }
        }

        if e.is_empty() {
            Ok(())
        } else {
            Err(e)
        }
    }
}

fn check_signal(e: &mut Vec<String>, signal: &Signal) {
    match signal {
        Signal::Noise { radius_m }
        | Signal::EnemyAware { radius_m }
        | Signal::EnemiesAlive { radius_m }
        | Signal::NoEnemyNear { radius_m } => {
            if !(radius_m.is_finite() && *radius_m > 0.0) {
                e.push("signal radius_m must be above 0".to_string());
            }
        }
        Signal::SinceEncounter { seconds } => {
            if !(seconds.is_finite() && *seconds >= 0.0) {
                e.push("since_encounter.seconds must not be negative".to_string());
            }
        }
        Signal::Custom { name } | Signal::World { name } => {
            if let Err(err) = validate_id(name) {
                e.push(format!("signal {err}"));
            }
        }
        _ => {}
    }
}
