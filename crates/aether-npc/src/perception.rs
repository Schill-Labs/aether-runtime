//! Deterministic multi-sense NPC perception system: sight (cone, peripheral vision, range,
//! LOS via abstract raycast trait), hearing (loudness & falloff), damage, touch, stimulus aging,
//! team affiliation, last-known position memory, and tiered awareness levels.

use crate::blackboard::{Blackboard, BlackboardError, BlackboardValue};
use crate::math::{EntityId, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Result of an obstructing hit returned by [`RaycastProvider`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RaycastHit {
    /// Distance from ray origin to the obstruction point.
    pub distance: f32,
    /// World-space impact point.
    pub point: Vec3,
    /// Optional blocking entity identifier.
    pub blocker: Option<EntityId>,
}

/// Abstract line-of-sight occlusion interface decoupling perception from any specific physics engine.
pub trait RaycastProvider {
    /// Cast a segment from `origin` to `target`.
    ///
    /// Returns `Some(hit)` if obstructed before reaching `target`, or `None` when line-of-sight is clear.
    /// `ignore_entities` lists entities (observer and target) that must not self-occlude the ray.
    fn raycast(
        &self,
        origin: Vec3,
        target: Vec3,
        ignore_entities: &[EntityId],
    ) -> Option<RaycastHit>;
}

/// Trivial [`RaycastProvider`] where all lines of sight are unobstructed.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClearRaycast;

impl RaycastProvider for ClearRaycast {
    fn raycast(
        &self,
        _origin: Vec3,
        _target: Vec3,
        _ignore_entities: &[EntityId],
    ) -> Option<RaycastHit> {
        None
    }
}

/// Axis-aligned bounding box occluder for deterministic headless testing and simple worlds.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AabbObstacle {
    /// Optional entity id for ignore filtering.
    pub entity: Option<EntityId>,
    /// Minimum corner `[x, y, z]`.
    pub min: Vec3,
    /// Maximum corner `[x, y, z]`.
    pub max: Vec3,
}

impl AabbObstacle {
    /// Construct an AABB obstacle from `min` and `max` corners.
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self {
            entity: None,
            min: Vec3::new(
                min.x().min(max.x()),
                min.y().min(max.y()),
                min.z().min(max.z()),
            ),
            max: Vec3::new(
                min.x().max(max.x()),
                min.y().max(max.y()),
                min.z().max(max.z()),
            ),
        }
    }

    /// Attach an entity id to this obstacle.
    pub const fn with_entity(mut self, entity: EntityId) -> Self {
        self.entity = Some(entity);
        self
    }

    /// Segment-AABB intersection using the Kay-Kajiya slab method. Returns parametric `t` in `[0, 1]`.
    fn intersect_segment(&self, origin: Vec3, delta: Vec3) -> Option<f32> {
        let mut t_min = 0.0f32;
        let mut t_max = 1.0f32;
        for axis in 0..3 {
            let o = origin.0[axis];
            let d = delta.0[axis];
            let lo = self.min.0[axis];
            let hi = self.max.0[axis];
            if d.abs() < 1e-8 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let inv = 1.0 / d;
                let mut t1 = (lo - o) * inv;
                let mut t2 = (hi - o) * inv;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                t_min = t_min.max(t1);
                t_max = t_max.min(t2);
                if t_min > t_max {
                    return None;
                }
            }
        }
        if t_min <= 1.0 && t_max >= 0.0 {
            Some(t_min.clamp(0.0, 1.0))
        } else {
            None
        }
    }
}

/// Simple deterministic obstacle collection implementing [`RaycastProvider`].
#[derive(Clone, Debug, Default)]
pub struct AabbRaycastWorld {
    /// Static or dynamic box occluders.
    pub obstacles: Vec<AabbObstacle>,
}

impl AabbRaycastWorld {
    /// Empty world with no occluders.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a box occluder.
    pub fn add_box(&mut self, obstacle: AabbObstacle) {
        self.obstacles.push(obstacle);
    }
}

impl RaycastProvider for AabbRaycastWorld {
    fn raycast(
        &self,
        origin: Vec3,
        target: Vec3,
        ignore_entities: &[EntityId],
    ) -> Option<RaycastHit> {
        let delta = target - origin;
        let seg_len = delta.length();
        if seg_len <= 1e-6 {
            return None;
        }
        let mut closest: Option<(f32, Option<EntityId>)> = None;
        for obs in &self.obstacles {
            if let Some(eid) = obs.entity {
                if ignore_entities.contains(&eid) {
                    continue;
                }
            }
            if let Some(t) = obs.intersect_segment(origin, delta) {
                // Treat hits strictly before the target point as occluding.
                if t < 1.0 - 1e-5 && closest.is_none_or(|(best_t, _)| t < best_t) {
                    closest = Some((t, obs.entity));
                }
            }
        }
        closest.map(|(t, blocker)| RaycastHit {
            distance: seg_len * t,
            point: origin + delta * t,
            blocker,
        })
    }
}

/// Faction / team identifier used for affiliation filtering.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct TeamId(pub u32);

/// Relationship between an observer's team and another entity's team.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamAttitude {
    /// Allied entity.
    Friendly,
    /// Non-combatant / neutral entity.
    Neutral,
    /// Enemy entity.
    Hostile,
}

/// Per-sense affiliation filter (mirrors Unreal `FAISenseAffiliationFilter`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SenseAffiliationFilter {
    /// Sense hostile teams.
    pub detect_enemies: bool,
    /// Sense neutral teams.
    pub detect_neutrals: bool,
    /// Sense friendly teams.
    pub detect_friendlies: bool,
}

impl Default for SenseAffiliationFilter {
    fn default() -> Self {
        Self::enemies_only()
    }
}

impl SenseAffiliationFilter {
    /// Detect hostile entities only (standard guard default).
    pub const fn enemies_only() -> Self {
        Self {
            detect_enemies: true,
            detect_neutrals: false,
            detect_friendlies: false,
        }
    }

    /// Detect enemies and neutrals, ignoring friendlies.
    pub const fn enemies_and_neutrals() -> Self {
        Self {
            detect_enemies: true,
            detect_neutrals: true,
            detect_friendlies: false,
        }
    }

    /// Detect all teams regardless of attitude.
    pub const fn all() -> Self {
        Self {
            detect_enemies: true,
            detect_neutrals: true,
            detect_friendlies: true,
        }
    }

    /// True if `attitude` passes this filter.
    pub const fn accepts(self, attitude: TeamAttitude) -> bool {
        match attitude {
            TeamAttitude::Hostile => self.detect_enemies,
            TeamAttitude::Neutral => self.detect_neutrals,
            TeamAttitude::Friendly => self.detect_friendlies,
        }
    }
}

/// Deterministic team attitude lookup table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMatrix {
    /// Default attitude when two entities belong to different teams with no explicit rule.
    pub default_other_team: TeamAttitude,
    /// Explicit directional overrides `(observer_team, target_team) -> attitude`.
    #[serde(default)]
    pub overrides: BTreeMap<(TeamId, TeamId), TeamAttitude>,
}

impl Default for TeamMatrix {
    fn default() -> Self {
        Self {
            default_other_team: TeamAttitude::Hostile,
            overrides: BTreeMap::new(),
        }
    }
}

impl TeamMatrix {
    /// Create a team matrix with a custom default attitude between distinct teams.
    pub fn new(default_other_team: TeamAttitude) -> Self {
        Self {
            default_other_team,
            overrides: BTreeMap::new(),
        }
    }

    /// Set a symmetric relationship between team `a` and team `b`.
    pub fn set_symmetric(&mut self, a: TeamId, b: TeamId, attitude: TeamAttitude) {
        self.overrides.insert((a, b), attitude);
        self.overrides.insert((b, a), attitude);
    }

    /// Set a one-way relationship from `observer` toward `target`.
    pub fn set_directed(&mut self, observer: TeamId, target: TeamId, attitude: TeamAttitude) {
        self.overrides.insert((observer, target), attitude);
    }

    /// Resolve `observer`'s attitude toward `target`.
    pub fn attitude(&self, observer: TeamId, target: TeamId) -> TeamAttitude {
        if let Some(&explicit) = self.overrides.get(&(observer, target)) {
            return explicit;
        }
        if observer == target {
            TeamAttitude::Friendly
        } else {
            self.default_other_team
        }
    }
}

/// Kind of sensory channel producing a stimulus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SenseKind {
    /// Visual cone + line-of-sight detection.
    Sight,
    /// Acoustic noise event detection.
    Hearing,
    /// Direct incoming damage instigator detection.
    Damage,
    /// Physical contact / bump detection.
    Touch,
}

impl fmt::Display for SenseKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Sight => "sight",
            Self::Hearing => "hearing",
            Self::Damage => "damage",
            Self::Touch => "touch",
        })
    }
}

/// Tiered stealth/combat awareness ladder.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum AwarenessLevel {
    /// No active suspicion or known threat.
    #[default]
    Unaware,
    /// Partial glimpse, footstep, or decaying alert requiring investigation.
    Suspicious,
    /// Confirmed threat driving active pursuit or combat.
    Alerted,
}

impl AwarenessLevel {
    /// Stable lowercase identifier written to the blackboard (`"unaware"`, `"suspicious"`, `"alerted"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unaware => "unaware",
            Self::Suspicious => "suspicious",
            Self::Alerted => "alerted",
        }
    }
}

impl fmt::Display for AwarenessLevel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Sight sense parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SightConfig {
    /// Enable visual sensing.
    pub enabled: bool,
    /// Maximum initial acquisition distance in meters.
    pub range: f32,
    /// Hysteresis distance (`>= range`) out to which an already-seen target stays visible.
    pub lose_sight_range: f32,
    /// Central vision cone full angle in degrees (`0 < fov_deg <= 360`).
    pub fov_deg: f32,
    /// Optional wider peripheral cone full angle (`>= fov_deg`, `<= 360`).
    pub peripheral_fov_deg: f32,
    /// Awareness gain multiplier for targets spotted in the peripheral cone (`0.0..=1.0`).
    pub peripheral_gain_scale: f32,
    /// Base awareness accumulation per second at close range for a fully visible target.
    pub gain_rate: f32,
    /// Seconds before an unrefreshed sight stimulus expires (`0.0` = never expires automatically).
    pub max_age_secs: f32,
    /// Team affiliation filter.
    #[serde(default)]
    pub affiliation: SenseAffiliationFilter,
}

impl Default for SightConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            range: 20.0,
            lose_sight_range: 24.0,
            fov_deg: 90.0,
            peripheral_fov_deg: 140.0,
            peripheral_gain_scale: 0.35,
            gain_rate: 1.5,
            max_age_secs: 6.0,
            affiliation: SenseAffiliationFilter::enemies_only(),
        }
    }
}

/// Attenuation curve for acoustic events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SoundFalloff {
    /// Linear attenuation `loudness * max(0, 1 - dist / effective_range)`.
    #[default]
    Linear,
    /// Inverse-square attenuation `loudness / (1 + (dist / reference_distance)^2)` clipped at `effective_range`.
    InverseSquare {
        /// Reference distance where attenuation reaches 50% (`> 0.0`).
        reference_distance: f32,
    },
}

/// Hearing sense parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HearingConfig {
    /// Enable acoustic sensing.
    pub enabled: bool,
    /// Baseline hearing range in meters for loudness `1.0`.
    pub range: f32,
    /// Minimum attenuated loudness required to register a stimulus.
    pub min_audibility: f32,
    /// Distance attenuation model.
    #[serde(default)]
    pub falloff: SoundFalloff,
    /// Converts perceived audibility into an awareness impulse.
    pub awareness_scale: f32,
    /// Seconds before an unrefreshed hearing stimulus expires.
    pub max_age_secs: f32,
    /// Team affiliation filter.
    #[serde(default)]
    pub affiliation: SenseAffiliationFilter,
}

impl Default for HearingConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            range: 18.0,
            min_audibility: 0.05,
            falloff: SoundFalloff::Linear,
            awareness_scale: 0.65,
            max_age_secs: 5.0,
            affiliation: SenseAffiliationFilter::enemies_only(),
        }
    }
}

/// Damage sense parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DamageConfig {
    /// Enable damage sensing.
    pub enabled: bool,
    /// Awareness added immediately when taking damage (typically `1.0` for instant alert).
    pub awareness_gain: f32,
    /// Seconds before a damage stimulus expires.
    pub max_age_secs: f32,
    /// Team affiliation filter.
    #[serde(default)]
    pub affiliation: SenseAffiliationFilter,
}

impl Default for DamageConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            awareness_gain: 1.0,
            max_age_secs: 10.0,
            affiliation: SenseAffiliationFilter::enemies_only(),
        }
    }
}

/// Touch / physical bump sense parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TouchConfig {
    /// Enable touch sensing.
    pub enabled: bool,
    /// Automatic proximity bump radius in meters (set `0.0` to accept explicit touch events only).
    pub proximity_radius: f32,
    /// Awareness added when bumped or touched.
    pub awareness_gain: f32,
    /// Seconds before a touch stimulus expires.
    pub max_age_secs: f32,
    /// Team affiliation filter.
    #[serde(default)]
    pub affiliation: SenseAffiliationFilter,
}

impl Default for TouchConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            proximity_radius: 1.0,
            awareness_gain: 0.85,
            max_age_secs: 4.0,
            affiliation: SenseAffiliationFilter::enemies_only(),
        }
    }
}

/// Awareness ladder thresholds and forgetting timings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AwarenessConfig {
    /// Awareness `[0..1]` required to rise from `Unaware` into `Suspicious`.
    pub suspicious_threshold: f32,
    /// Awareness `[0..1]` required to rise into `Alerted`.
    pub alerted_threshold: f32,
    /// Lower hysteresis threshold (`<= alerted_threshold`) below which `Alerted` drops to `Suspicious`.
    pub alerted_drop_threshold: f32,
    /// Grace seconds after losing all active stimuli before awareness starts decaying.
    pub decay_delay_secs: f32,
    /// Awareness lost per second while decaying.
    pub decay_rate_per_sec: f32,
    /// Hard eviction timeout in seconds after losing all active stimuli (`0.0` = rely on stimulus expiry + decay).
    pub forget_after_secs: f32,
}

impl Default for AwarenessConfig {
    fn default() -> Self {
        Self {
            suspicious_threshold: 0.25,
            alerted_threshold: 0.85,
            alerted_drop_threshold: 0.50,
            decay_delay_secs: 1.5,
            decay_rate_per_sec: 0.20,
            forget_after_secs: 12.0,
        }
    }
}

/// Full sensor + awareness configuration for one NPC.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PerceptionConfig {
    /// Visual cone and LOS settings.
    #[serde(default)]
    pub sight: SightConfig,
    /// Acoustic perception settings.
    #[serde(default)]
    pub hearing: HearingConfig,
    /// Damage sense settings.
    #[serde(default)]
    pub damage: DamageConfig,
    /// Physical contact sense settings.
    #[serde(default)]
    pub touch: TouchConfig,
    /// Awareness ladder and memory decay settings.
    #[serde(default)]
    pub awareness: AwarenessConfig,
}

/// Entity candidate visible in the world during a perception update.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SightTarget {
    /// Entity identifier.
    pub entity: EntityId,
    /// Entity team affiliation.
    pub team: TeamId,
    /// World-space target position (e.g. torso/eye center).
    pub position: Vec3,
    /// Stealth/lighting visibility factor (`0.0` = invisible, `1.0` = fully visible).
    pub visibility: f32,
}

/// Acoustic event emitted in the world on the current tick.
#[derive(Clone, Debug, PartialEq)]
pub struct HearingEvent {
    /// Entity that generated the noise.
    pub source: EntityId,
    /// Source team affiliation.
    pub team: TeamId,
    /// World-space origin of the sound.
    pub position: Vec3,
    /// Normalized loudness multiplier (`> 0.0`, e.g. `0.5` crouch step, `1.0` footstep, `2.5` gunshot).
    pub loudness: f32,
    /// Optional hard maximum range override for this sound event.
    pub max_range: Option<f32>,
    /// Optional semantic tag (e.g. `"footstep"`, `"gunshot"`).
    pub tag: Option<String>,
}

/// Incoming damage stimulus delivered to an NPC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DamageEvent {
    /// Entity that dealt the damage.
    pub instigator: EntityId,
    /// Instigator's team affiliation.
    pub team: TeamId,
    /// Instigator's world position at the time of attack.
    pub source_position: Vec3,
    /// Impact point on this NPC.
    pub hit_position: Vec3,
    /// Damage magnitude (`>= 0.0`).
    pub amount: f32,
}

/// Physical collision / bump stimulus delivered to an NPC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TouchEvent {
    /// Entity that physically touched this NPC.
    pub other: EntityId,
    /// Other entity's team affiliation.
    pub team: TeamId,
    /// World-space contact position.
    pub position: Vec3,
    /// Contact strength multiplier (`> 0.0`, default `1.0`).
    pub intensity: f32,
}

/// Per-tick sensory frame supplied by the simulation to [`PerceptionSystem::update`].
pub struct PerceptionInput<'a> {
    /// Observing NPC's own entity id (ignored during raycasts and self-sensing).
    pub observer_id: EntityId,
    /// Observing NPC's team id.
    pub observer_team: TeamId,
    /// Observer eye/sensor world position.
    pub observer_pos: Vec3,
    /// Observer facing direction (normalized internally).
    pub observer_forward: Vec3,
    /// Candidate visible entities.
    pub sight_targets: &'a [SightTarget],
    /// Acoustic events emitted since last tick.
    pub hearing_events: &'a [HearingEvent],
    /// Damage events received since last tick.
    pub damage_events: &'a [DamageEvent],
    /// Explicit touch events received since last tick.
    pub touch_events: &'a [TouchEvent],
}

/// Stored state for a single sensory channel on one perceived target.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StimulusRecord {
    /// True if this sense detected the target on the most recent update tick.
    pub active: bool,
    /// Strength of the most recent detection (`0.0..=1.0+`).
    pub strength: f32,
    /// World position reported by this sense.
    pub position: Vec3,
    /// Seconds elapsed since this sense was last refreshed.
    pub age_secs: f32,
    /// Configured expiration time (`0.0` = never expires).
    pub max_age_secs: f32,
    /// True once `age_secs >= max_age_secs` (for finite `max_age_secs > 0`).
    pub expired: bool,
}

/// Per-entity memory maintained by [`PerceptionSystem`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TargetMemory {
    /// Perceived entity id.
    pub entity: EntityId,
    /// Entity's team.
    pub team: TeamId,
    /// Attitude resolved via [`TeamMatrix`].
    pub attitude: TeamAttitude,
    /// Continuous awareness gauge `[0.0, 1.0]`.
    pub awareness: f32,
    /// Discrete awareness ladder tier.
    pub level: AwarenessLevel,
    /// Most recent known world position (persisted when LOS is lost until forgotten).
    pub last_known_position: Vec3,
    /// Estimated velocity from consecutive visual updates.
    pub last_known_velocity: Vec3,
    /// Per-sense stimulus records (sorted by [`SenseKind`]).
    pub stimuli: BTreeMap<SenseKind, StimulusRecord>,
    /// Seconds elapsed since ANY sense detected this entity.
    pub time_since_any_stimulus: f32,
    /// True if currently seen with clear line-of-sight on this tick.
    pub currently_visible: bool,
}

/// Per-NPC perception component aggregating Sight, Hearing, Damage, and Touch into memory and awareness.
#[derive(Clone, Debug)]
pub struct PerceptionSystem {
    config: PerceptionConfig,
    memories: BTreeMap<EntityId, TargetMemory>,
}

impl PerceptionSystem {
    /// Create a perception system with the given sensor and awareness configuration.
    pub fn new(config: PerceptionConfig) -> Self {
        Self {
            config,
            memories: BTreeMap::new(),
        }
    }

    /// Borrow the active configuration.
    pub fn config(&self) -> &PerceptionConfig {
        &self.config
    }

    /// Look up memory for a specific entity, if currently tracked.
    pub fn memory(&self, entity: EntityId) -> Option<&TargetMemory> {
        self.memories.get(&entity)
    }

    /// Iterate all tracked target memories in deterministic [`EntityId`] order.
    pub fn memories(&self) -> &BTreeMap<EntityId, TargetMemory> {
        &self.memories
    }

    /// Highest [`AwarenessLevel`] across all currently tracked memories.
    pub fn highest_awareness_level(&self) -> AwarenessLevel {
        self.memories
            .values()
            .map(|m| m.level)
            .max()
            .unwrap_or(AwarenessLevel::Unaware)
    }

    /// Select the primary perceived threat deterministically:
    /// highest `level`, then highest `awareness`, then closest distance to `observer_pos`, then lowest `EntityId`.
    pub fn primary_target(&self, observer_pos: Vec3) -> Option<&TargetMemory> {
        self.memories.values().max_by(|a, b| {
            a.level
                .cmp(&b.level)
                .then_with(|| a.awareness.total_cmp(&b.awareness))
                .then_with(|| {
                    let da = observer_pos.distance_squared(a.last_known_position);
                    let db = observer_pos.distance_squared(b.last_known_position);
                    db.total_cmp(&da)
                })
                .then_with(|| b.entity.cmp(&a.entity))
        })
    }

    /// Advance all four senses, stimulus aging, awareness transitions, and forgetting by `dt` seconds.
    pub fn update(
        &mut self,
        input: &PerceptionInput<'_>,
        teams: &TeamMatrix,
        raycaster: &dyn RaycastProvider,
        dt: f32,
    ) {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };

        // 1. Mark all existing stimuli inactive for this tick and advance age.
        for mem in self.memories.values_mut() {
            mem.currently_visible = false;
            for stim in mem.stimuli.values_mut() {
                stim.active = false;
                stim.age_secs += dt;
                if stim.max_age_secs > 0.0 && stim.age_secs >= stim.max_age_secs {
                    stim.expired = true;
                }
            }
        }

        // 2. Sight sense (+ optional proximity touch check).
        if self.config.sight.enabled
            || (self.config.touch.enabled && self.config.touch.proximity_radius > 0.0)
        {
            let fwd = input.observer_forward.normalize_or_zero();
            let central_cos = (self.config.sight.fov_deg * 0.5).to_radians().cos();
            let periph_fov = self
                .config
                .sight
                .peripheral_fov_deg
                .max(self.config.sight.fov_deg);
            let periph_cos = (periph_fov * 0.5).to_radians().cos();

            for target in input.sight_targets {
                if target.entity == input.observer_id || !target.position.is_finite() {
                    continue;
                }
                let attitude = teams.attitude(input.observer_team, target.team);
                let delta = target.position - input.observer_pos;
                let dist = delta.length();

                // Proximity touch bump check
                if self.config.touch.enabled
                    && self.config.touch.proximity_radius > 0.0
                    && self.config.touch.affiliation.accepts(attitude)
                    && dist <= self.config.touch.proximity_radius
                {
                    let gain = self.config.touch.awareness_gain.max(0.0);
                    let max_age = self.config.touch.max_age_secs;
                    self.record_stimulus(
                        target.entity,
                        target.team,
                        attitude,
                        SenseKind::Touch,
                        target.position,
                        1.0,
                        gain,
                        max_age,
                        dt,
                        false,
                    );
                }

                // Sight check
                if !self.config.sight.enabled
                    || !self.config.sight.affiliation.accepts(attitude)
                    || target.visibility <= 0.0
                    || !target.visibility.is_finite()
                {
                    continue;
                }

                let was_seen = self
                    .memories
                    .get(&target.entity)
                    .and_then(|m| m.stimuli.get(&SenseKind::Sight))
                    .is_some_and(|s| !s.expired && s.age_secs <= dt + 1e-4);
                let max_range = if was_seen {
                    self.config
                        .sight
                        .lose_sight_range
                        .max(self.config.sight.range)
                } else {
                    self.config.sight.range
                };
                if dist > max_range {
                    continue;
                }

                let cone_scale = if dist <= 1e-5 {
                    1.0
                } else {
                    let dot = fwd.dot(delta / dist);
                    if dot >= central_cos {
                        1.0
                    } else if dot >= periph_cos {
                        self.config.sight.peripheral_gain_scale.clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                };
                if cone_scale <= 0.0 {
                    continue;
                }

                // Line-of-sight occlusion raycast.
                let ignore = [input.observer_id, target.entity];
                if raycaster
                    .raycast(input.observer_pos, target.position, &ignore)
                    .is_some()
                {
                    continue;
                }

                // Distance falloff: closer targets fill awareness faster, minimum floor 0.25 at max range.
                let dist_factor = if max_range > 1e-5 {
                    (1.0 - (dist / max_range)).clamp(0.25, 1.0)
                } else {
                    1.0
                };
                let strength = (dist_factor * cone_scale * target.visibility).clamp(0.0, 1.0);
                let gain = self.config.sight.gain_rate * strength * dt;
                let max_age = self.config.sight.max_age_secs;
                self.record_stimulus(
                    target.entity,
                    target.team,
                    attitude,
                    SenseKind::Sight,
                    target.position,
                    strength,
                    gain,
                    max_age,
                    dt,
                    true,
                );
            }
        }

        // 3. Hearing sense.
        if self.config.hearing.enabled {
            for event in input.hearing_events {
                if event.source == input.observer_id
                    || !event.position.is_finite()
                    || !event.loudness.is_finite()
                    || event.loudness <= 0.0
                {
                    continue;
                }
                let attitude = teams.attitude(input.observer_team, event.team);
                if !self.config.hearing.affiliation.accepts(attitude) {
                    continue;
                }
                let dist = input.observer_pos.distance(event.position);
                let eff_range = self.config.hearing.range * event.loudness;
                let capped_range = match event.max_range {
                    Some(cap) if cap.is_finite() && cap >= 0.0 => eff_range.min(cap),
                    _ => eff_range,
                };
                if capped_range <= 0.0 || dist > capped_range {
                    continue;
                }
                let audibility = match self.config.hearing.falloff {
                    SoundFalloff::Linear => {
                        event.loudness * (1.0 - dist / capped_range).clamp(0.0, 1.0)
                    }
                    SoundFalloff::InverseSquare { reference_distance } => {
                        let ref_d = reference_distance.max(1e-3);
                        let ratio = dist / ref_d;
                        event.loudness / (1.0 + ratio * ratio)
                    }
                };
                if audibility < self.config.hearing.min_audibility {
                    continue;
                }
                let gain = audibility * self.config.hearing.awareness_scale;
                let max_age = self.config.hearing.max_age_secs;
                self.record_stimulus(
                    event.source,
                    event.team,
                    attitude,
                    SenseKind::Hearing,
                    event.position,
                    audibility.clamp(0.0, 1.0),
                    gain,
                    max_age,
                    dt,
                    false,
                );
            }
        }

        // 4. Damage sense.
        if self.config.damage.enabled {
            for event in input.damage_events {
                if event.instigator == input.observer_id
                    || !event.source_position.is_finite()
                    || !event.amount.is_finite()
                    || event.amount <= 0.0
                {
                    continue;
                }
                let attitude = teams.attitude(input.observer_team, event.team);
                if !self.config.damage.affiliation.accepts(attitude) {
                    continue;
                }
                let gain = self.config.damage.awareness_gain.max(0.0);
                let max_age = self.config.damage.max_age_secs;
                self.record_stimulus(
                    event.instigator,
                    event.team,
                    attitude,
                    SenseKind::Damage,
                    event.source_position,
                    1.0,
                    gain,
                    max_age,
                    dt,
                    false,
                );
            }
        }

        // 5. Explicit Touch sense events.
        if self.config.touch.enabled {
            for event in input.touch_events {
                if event.other == input.observer_id
                    || !event.position.is_finite()
                    || !event.intensity.is_finite()
                    || event.intensity <= 0.0
                {
                    continue;
                }
                let attitude = teams.attitude(input.observer_team, event.team);
                if !self.config.touch.affiliation.accepts(attitude) {
                    continue;
                }
                let gain = (self.config.touch.awareness_gain * event.intensity).max(0.0);
                let max_age = self.config.touch.max_age_secs;
                self.record_stimulus(
                    event.other,
                    event.team,
                    attitude,
                    SenseKind::Touch,
                    event.position,
                    event.intensity.clamp(0.0, 1.0),
                    gain,
                    max_age,
                    dt,
                    false,
                );
            }
        }

        // 6. Awareness decay, tier hysteresis, and stimulus forgetting/eviction.
        let aw = &self.config.awareness;
        self.memories.retain(|_, mem| {
            let any_active = mem.stimuli.values().any(|s| s.active);
            if any_active {
                mem.time_since_any_stimulus = 0.0;
            } else {
                mem.time_since_any_stimulus += dt;
                if mem.time_since_any_stimulus >= aw.decay_delay_secs {
                    mem.awareness = (mem.awareness - aw.decay_rate_per_sec * dt).max(0.0);
                }
            }

            mem.awareness = mem.awareness.clamp(0.0, 1.0);
            mem.level = compute_awareness_level(mem.level, mem.awareness, aw);

            let all_expired = mem.stimuli.values().all(|s| s.expired);
            let hard_forgotten = !any_active
                && aw.forget_after_secs > 0.0
                && mem.time_since_any_stimulus >= aw.forget_after_secs;
            if hard_forgotten {
                return false;
            }
            !(all_expired && mem.awareness <= 1e-6)
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn record_stimulus(
        &mut self,
        entity: EntityId,
        team: TeamId,
        attitude: TeamAttitude,
        kind: SenseKind,
        position: Vec3,
        strength: f32,
        awareness_gain: f32,
        max_age_secs: f32,
        dt: f32,
        is_visual: bool,
    ) {
        let entry = self.memories.entry(entity).or_insert_with(|| TargetMemory {
            entity,
            team,
            attitude,
            awareness: 0.0,
            level: AwarenessLevel::Unaware,
            last_known_position: position,
            last_known_velocity: Vec3::ZERO,
            stimuli: BTreeMap::new(),
            time_since_any_stimulus: 0.0,
            currently_visible: false,
        });

        entry.team = team;
        entry.attitude = attitude;
        if is_visual {
            if dt > 1e-5 && entry.time_since_any_stimulus <= dt + 1e-4 {
                entry.last_known_velocity = (position - entry.last_known_position) * (1.0 / dt);
            } else {
                entry.last_known_velocity = Vec3::ZERO;
            }
            entry.currently_visible = true;
            entry.last_known_position = position;
        } else if !entry.currently_visible {
            // Non-visual cues update last-known position only when visual confirmation is absent.
            entry.last_known_position = position;
        }

        entry.awareness = (entry.awareness + awareness_gain.max(0.0)).clamp(0.0, 1.0);
        entry.time_since_any_stimulus = 0.0;
        entry.stimuli.insert(
            kind,
            StimulusRecord {
                active: true,
                strength,
                position,
                age_secs: 0.0,
                max_age_secs,
                expired: false,
            },
        );
    }

    /// Synchronize the primary perceived threat and active sense flags into a [`Blackboard`].
    pub fn sync_to_blackboard(
        &self,
        observer_pos: Vec3,
        bb: &mut Blackboard,
    ) -> Result<(), BlackboardError> {
        if let Some(target) = self.primary_target(observer_pos) {
            let dist = observer_pos.distance(target.last_known_position);
            let heard = target
                .stimuli
                .get(&SenseKind::Hearing)
                .is_some_and(|s| s.active);
            let damaged = target
                .stimuli
                .get(&SenseKind::Damage)
                .is_some_and(|s| s.active);
            let touched = target
                .stimuli
                .get(&SenseKind::Touch)
                .is_some_and(|s| s.active);

            bb.set(
                "perception.awareness_level",
                BlackboardValue::String(target.level.as_str().to_string()),
            )?;
            bb.set(
                "perception.awareness",
                BlackboardValue::Float(target.awareness),
            )?;
            bb.set(
                "perception.has_target",
                BlackboardValue::Bool(target.level != AwarenessLevel::Unaware),
            )?;
            bb.set(
                "perception.target_visible",
                BlackboardValue::Bool(target.currently_visible),
            )?;
            bb.set(
                "perception.target_entity",
                BlackboardValue::Entity(target.entity),
            )?;
            bb.set(
                "perception.last_known_pos",
                BlackboardValue::Vec3(target.last_known_position),
            )?;
            bb.set("perception.target_distance", BlackboardValue::Float(dist))?;
            bb.set("perception.heard_sound", BlackboardValue::Bool(heard))?;
            bb.set("perception.took_damage", BlackboardValue::Bool(damaged))?;
            bb.set("perception.touched", BlackboardValue::Bool(touched))?;
        } else {
            bb.set(
                "perception.awareness_level",
                BlackboardValue::String(AwarenessLevel::Unaware.as_str().to_string()),
            )?;
            bb.set("perception.awareness", BlackboardValue::Float(0.0))?;
            bb.set("perception.has_target", BlackboardValue::Bool(false))?;
            bb.set("perception.target_visible", BlackboardValue::Bool(false))?;
            bb.clear("perception.target_entity");
            bb.clear("perception.last_known_pos");
            bb.set("perception.target_distance", BlackboardValue::Float(999.0))?;
            bb.set("perception.heard_sound", BlackboardValue::Bool(false))?;
            bb.set("perception.took_damage", BlackboardValue::Bool(false))?;
            bb.set("perception.touched", BlackboardValue::Bool(false))?;
        }
        Ok(())
    }

    /// Render a deterministic text summary of all currently tracked memories for debuggers.
    pub fn dump_text(&self) -> String {
        let mut out = format!(
            "PerceptionSystem (memories={}, max_level={}):\n",
            self.memories.len(),
            self.highest_awareness_level()
        );
        if self.memories.is_empty() {
            out.push_str("  <none>\n");
            return out;
        }
        for mem in self.memories.values() {
            out.push_str(&format!(
                "  - {} team={} attitude={:?} level={} awareness={:.3} visible={} lkp={} age={:.2}s\n",
                mem.entity,
                mem.team.0,
                mem.attitude,
                mem.level,
                mem.awareness,
                mem.currently_visible,
                mem.last_known_position,
                mem.time_since_any_stimulus
            ));
            for (sense, stim) in &mem.stimuli {
                out.push_str(&format!(
                    "      [{sense}] active={} expired={} str={:.2} age={:.2}/{:.2}s pos={}\n",
                    stim.active,
                    stim.expired,
                    stim.strength,
                    stim.age_secs,
                    stim.max_age_secs,
                    stim.position
                ));
            }
        }
        out
    }
}

fn compute_awareness_level(
    previous: AwarenessLevel,
    awareness: f32,
    cfg: &AwarenessConfig,
) -> AwarenessLevel {
    if awareness >= cfg.alerted_threshold
        || (previous == AwarenessLevel::Alerted && awareness >= cfg.alerted_drop_threshold)
    {
        AwarenessLevel::Alerted
    } else if awareness >= cfg.suspicious_threshold {
        AwarenessLevel::Suspicious
    } else {
        AwarenessLevel::Unaware
    }
}
