//! Encounter Director: tracks tension per group of players, rolls events on a fixed tick, places
//! agents out of sight and removes the ones left far behind.
//!
//! Deterministic: time is integer microseconds, randomness is one seeded generator, and every
//! collection is walked in a stable order. The Director only decides; agents are created through
//! [`AgentSpawner`] and think elsewhere.

use super::defs::{seconds_to_us, FlagTest};
use super::director_config::{DirectorConfig, EventConfig, Signal, SquadConfig};
use super::events::{
    AgentSpawner, EnemySnapshot, GameplayEvent, PlayerId, PlayerSnapshot, SpawnRequest,
    WorldQueries,
};
use super::state::{Scope, ScopeKind, WorldState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TensionState {
    BuildUp,
    Peak,
    Relax,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Relax {
    pub start_tension: f32,
    pub elapsed_us: u64,
    pub duration_us: u64,
}

/// Players who share one tension value.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    /// Lowest member id.
    pub id: PlayerId,
    pub party: u32,
    pub members: Vec<PlayerId>,
    pub tension: f32,
    pub state: TensionState,
    pub relax: Option<Relax>,
    pub last_event_us: Option<u64>,
    /// Event id to the time it may roll again.
    pub cooldowns: BTreeMap<String, u64>,
    pub last_encounter_us: u64,
    pub kill_times: Vec<u64>,
    pub meters: BTreeMap<String, f32>,
    /// Events that ended and have not yet been fed to the input rules.
    pub events_ended: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "phase")]
pub enum EventPhase {
    /// Waiting for its delay, for room under the caps, or for hidden spawn points.
    Waiting {
        due_us: u64,
        tries: u32,
    },
    Running {
        ends_us: Option<u64>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveEvent {
    pub id: u64,
    pub event: String,
    pub players: Vec<PlayerId>,
    pub forced: bool,
    pub major: bool,
    pub ambient: bool,
    pub started_us: u64,
    pub phase: EventPhase,
    /// Archetypes still to be spawned, required ones first.
    pub pending: Vec<String>,
    pub required: u32,
    pub killed: u32,
    /// Agents removed without dying.
    pub lost: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackedAgent {
    pub id: u64,
    pub handle: u64,
    pub event_id: u64,
    pub event: String,
    pub archetype: String,
    pub position: [f32; 3],
    pub aware: bool,
    pub health_scale: f32,
    /// How long it has been beyond the despawn distance.
    pub far_us: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerInputs {
    pub shots_loud: u32,
    pub shots_suppressed: u32,
    pub damage: f32,
    pub downed: u32,
    pub kills: u32,
}

/// Inputs gathered since the last tick.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    pub players: BTreeMap<PlayerId, PlayerInputs>,
    pub explosions: Vec<[f32; 3]>,
    pub noises: Vec<([f32; 3], f32)>,
    pub customs: Vec<(Option<PlayerId>, String, u32)>,
}

const MAX_QUEUED_INPUTS: usize = 1024;
/// Ceiling for accumulated damage and for one noise, so sums stay finite and can be saved.
const MAX_INPUT_AMOUNT: f32 = 1.0e9;
/// Most agents of one archetype, and in total, that a single event may queue.
const MAX_EVENT_AGENTS: u32 = 1024;
/// Longest unspent tick time a save may carry, unless the tick itself is longer.
const MAX_TICK_REMAINDER_S: f32 = 3600.0;
const MAX_SAVED_TENSION: f32 = 1.0e9;
/// No clock or counter of a real session gets near this; a save beyond it is damaged.
pub(super) const MAX_SAVED_COUNTER: u64 = 1 << 60;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub event: String,
    pub players: Vec<PlayerId>,
}

/// Everything the Director remembers. This is what is saved.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectorState {
    pub time_us: u64,
    pub remainder_us: u64,
    pub ticks: u64,
    pub rng: u64,
    pub tier: u32,
    pub difficulty: Option<String>,
    pub groups: Vec<Group>,
    pub events: Vec<ActiveEvent>,
    pub agents: Vec<TrackedAgent>,
    pub requests: Vec<Request>,
    pub next_event_id: u64,
    pub next_agent_id: u64,
    pub inputs: Inputs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventOutcome {
    /// Every agent died (or it had none and ran its course).
    Cleared,
    /// At least one agent was removed without dying.
    Abandoned,
    /// Its duration ran out.
    Expired,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DirectorNotice {
    StateChanged {
        group: PlayerId,
        from: TensionState,
        to: TensionState,
        tension: f32,
    },
    EventStarted {
        event_id: u64,
        event: String,
        players: Vec<PlayerId>,
        forced: bool,
        params: BTreeMap<String, Value>,
    },
    Spawned {
        event_id: u64,
        agent: u64,
        archetype: String,
        position: [f32; 3],
        /// Distance to the closest player when placed.
        nearest_player_m: f32,
    },
    SpawnDeferred {
        event_id: u64,
        reason: String,
    },
    EventCancelled {
        event_id: u64,
        event: String,
        players: Vec<PlayerId>,
        reason: String,
    },
    Despawned {
        agent: u64,
        event_id: u64,
    },
    EventEnded {
        event_id: u64,
        event: String,
        players: Vec<PlayerId>,
        outcome: EventOutcome,
    },
    MeterFull {
        group: PlayerId,
        meter: String,
    },
    Rejected {
        reason: String,
    },
}

/// Deterministic generator (splitmix64).
fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// In `[0, 1)`.
fn unit(state: &mut u64) -> f32 {
    (next_u64(state) >> 40) as f32 / (1u64 << 24) as f32
}

fn index(state: &mut u64, len: usize) -> usize {
    (next_u64(state) % len as u64) as usize
}

fn finite(p: [f32; 3]) -> bool {
    p.iter().all(|v| v.is_finite())
}

/// The game's numbers are not trusted: one NaN would poison tension and make the save
/// unreadable. A player without a usable position is left out; other bad values become the
/// neutral default.
fn usable(mut s: PlayerSnapshot) -> Option<PlayerSnapshot> {
    if !finite(s.position) {
        return None;
    }
    let fraction = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            1.0
        }
    };
    s.health = fraction(s.health);
    s.ammo = fraction(s.ammo);
    if !(s.eye_height.is_finite() && s.eye_height >= 0.0) {
        s.eye_height = PlayerSnapshot::at(s.id, s.position).eye_height;
    }
    Some(s)
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

fn nearest(p: [f32; 3], players: &[&PlayerSnapshot]) -> f32 {
    players
        .iter()
        .map(|s| distance(p, s.position))
        .fold(f32::INFINITY, f32::min)
}

/// True when no player can see any sample of a body standing at `p`.
pub fn hidden_from_all(
    p: [f32; 3],
    players: &[&PlayerSnapshot],
    heights: &[f32],
    half_width: f32,
    queries: &dyn WorldQueries,
) -> bool {
    players.iter().all(|player| {
        let eye = player.eye();
        let (dx, dz) = (p[0] - eye[0], p[2] - eye[2]);
        let len = (dx * dx + dz * dz).sqrt().max(1e-3);
        let side = [-dz / len * half_width, dx / len * half_width];
        let offsets: &[f32] = if half_width > 0.0 {
            &[0.0, 1.0, -1.0]
        } else {
            &[0.0]
        };
        heights.iter().all(|h| {
            offsets.iter().all(|k| {
                let target = [p[0] + side[0] * k, p[1] + h, p[2] + side[1] * k];
                !queries.line_of_sight(eye, target)
            })
        })
    })
}

struct Placement {
    min: f32,
    max: f32,
    surface: String,
}

struct Sight<'a> {
    config: &'a DirectorConfig,
    everyone: &'a [&'a PlayerSnapshot],
    group: &'a [&'a PlayerSnapshot],
    queries: &'a dyn WorldQueries,
}

impl Sight<'_> {
    fn acceptable(&self, p: [f32; 3], place: &Placement) -> bool {
        if !finite(p) {
            return false;
        }
        p.iter().all(|v| v.is_finite())
            && nearest(p, self.everyone) >= place.min
            && nearest(p, self.group) <= place.max
            && hidden_from_all(
                p,
                self.everyone,
                &self.config.spawn.sample_heights_m,
                self.config.spawn.sample_half_width_m,
                self.queries,
            )
    }

    fn ring_point(
        &self,
        center: [f32; 3],
        lo: f32,
        hi: f32,
        surface: &str,
        rng: &mut u64,
    ) -> Option<[f32; 3]> {
        let angle = unit(rng) * std::f32::consts::TAU;
        let radius = lo + unit(rng) * (hi - lo);
        self.queries.ground_point(
            [
                center[0] + angle.cos() * radius,
                center[1],
                center[2] + angle.sin() * radius,
            ],
            surface,
        )
    }

    /// Up to `count` hidden points clustered around one anchor. Fewer than `needed` is no plan.
    fn plan(
        &self,
        count: usize,
        needed: usize,
        place: &Placement,
        rng: &mut u64,
    ) -> Option<Vec<[f32; 3]>> {
        let spawn = &self.config.spawn;
        let candidates = self.queries.spawn_candidates(&place.surface);
        let mut best: Vec<[f32; 3]> = Vec::new();
        let mut anchors = 0;
        for _ in 0..spawn.candidate_attempts {
            let anchor = match &candidates {
                Some(list) if list.is_empty() => return None,
                Some(list) => Some(list[index(rng, list.len())]),
                None => {
                    let around = self.group[index(rng, self.group.len())].position;
                    self.ring_point(around, place.min, place.max, &place.surface, rng)
                }
            };
            let Some(anchor) = anchor.filter(|p| self.acceptable(*p, place)) else {
                continue;
            };
            let mut points = vec![anchor];
            for _ in 0..spawn.candidate_attempts {
                if points.len() >= count {
                    break;
                }
                let near = match &candidates {
                    Some(list) => Some(list[index(rng, list.len())])
                        .filter(|p| distance(*p, anchor) <= spawn.cluster_radius_m),
                    None => {
                        self.ring_point(anchor, 0.0, spawn.cluster_radius_m, &place.surface, rng)
                    }
                };
                // Bodies keep a metre apart.
                if let Some(p) = near.filter(|p| {
                    points.iter().all(|q| distance(*p, *q) >= 1.0) && self.acceptable(*p, place)
                }) {
                    points.push(p);
                }
            }
            if points.len() > best.len() {
                best = points;
            }
            anchors += 1;
            if best.len() >= count || anchors >= 8 {
                break;
            }
        }
        (best.len() >= needed.max(1)).then_some(best)
    }
}

#[derive(Clone, Debug)]
pub struct Director {
    config: Arc<DirectorConfig>,
    state: DirectorState,
}

/// Mutable surroundings of one Director call.
pub struct DirectorCtx<'a> {
    pub queries: &'a dyn WorldQueries,
    pub world: &'a WorldState,
    /// Connected players and their party.
    pub players: &'a [(PlayerId, u32)],
    pub spawner: &'a mut dyn AgentSpawner,
    pub notices: &'a mut Vec<DirectorNotice>,
}

impl Director {
    pub fn new(config: Arc<DirectorConfig>, seed: u64) -> Self {
        let state = DirectorState {
            time_us: 0,
            remainder_us: 0,
            ticks: 0,
            rng: seed,
            tier: config.default_tier,
            difficulty: config.default_difficulty.clone(),
            groups: Vec::new(),
            events: Vec::new(),
            agents: Vec::new(),
            requests: Vec::new(),
            next_event_id: 1,
            next_agent_id: 1,
            inputs: Inputs::default(),
        };
        Self { config, state }
    }

    pub fn config(&self) -> &DirectorConfig {
        &self.config
    }

    pub fn state(&self) -> &DirectorState {
        &self.state
    }

    pub fn agent(&self, id: u64) -> Option<&TrackedAgent> {
        self.state.agents.iter().find(|a| a.id == id)
    }

    pub fn group_of(&self, player: PlayerId) -> Option<&Group> {
        self.state
            .groups
            .iter()
            .find(|g| g.members.contains(&player))
    }

    /// Swap tuning while running. Waiting events that no longer exist are cancelled.
    pub fn set_config(&mut self, config: Arc<DirectorConfig>, notices: &mut Vec<DirectorNotice>) {
        self.config = config;
        let config = self.config.clone();
        if config.tier(self.state.tier).is_none() {
            self.state.tier = config.default_tier;
        }
        if self
            .state
            .difficulty
            .as_ref()
            .is_some_and(|d| !config.difficulties.contains_key(d))
        {
            self.state.difficulty = config.default_difficulty.clone();
        }
        self.state.events.retain(|e| {
            let keep =
                config.event(&e.event).is_some() || matches!(e.phase, EventPhase::Running { .. });
            if !keep {
                notices.push(DirectorNotice::EventCancelled {
                    event_id: e.id,
                    event: e.event.clone(),
                    players: e.players.clone(),
                    reason: "the event was removed from the tuning".to_string(),
                });
            }
            keep
        });
        self.state
            .requests
            .retain(|r| config.event(&r.event).is_some());
        for g in &mut self.state.groups {
            g.meters
                .retain(|id, _| config.meters.iter().any(|m| &m.id == id));
            g.tension = g.tension.min(config.tension.max);
        }
    }

    pub fn set_tier(&mut self, tier: u32) -> Result<(), String> {
        if self.config.tier(tier).is_none() {
            return Err(format!("tier {tier} is not in the tuning"));
        }
        self.state.tier = tier;
        Ok(())
    }

    pub fn set_difficulty(&mut self, name: Option<&str>) -> Result<(), String> {
        if let Some(n) = name {
            if !self.config.difficulties.contains_key(n) {
                return Err(format!("difficulty '{n}' is not in the tuning"));
            }
        }
        self.state.difficulty = name.map(str::to_string);
        Ok(())
    }

    /// Overwrite the tension of the group a player is in. Ends any relax period.
    pub fn set_tension(&mut self, player: PlayerId, value: f32) -> Result<(), String> {
        let max = self.config.tension.max;
        if !(value.is_finite() && (0.0..=max).contains(&value)) {
            return Err(format!("tension must be in 0..={max}"));
        }
        let peak = self.config.tension.peak_at;
        let group = self
            .state
            .groups
            .iter_mut()
            .find(|g| g.members.contains(&player))
            .ok_or_else(|| format!("player {player} is in no group yet (advance a tick first)"))?;
        group.tension = value;
        group.relax = None;
        group.state = if value >= peak {
            TensionState::Peak
        } else {
            TensionState::BuildUp
        };
        Ok(())
    }

    /// Ask for an event now, skipping the roll, cooldowns and state. Budget and caps still apply.
    pub fn request(&mut self, event: &str, players: Vec<PlayerId>) -> Result<(), String> {
        if self.config.event(event).is_none() {
            return Err(format!("unknown director event '{event}'"));
        }
        if players.is_empty() {
            return Err("an encounter needs at least one player".to_string());
        }
        let request = Request {
            event: event.to_string(),
            players,
        };
        if !self.state.requests.contains(&request) {
            self.state.requests.push(request);
        }
        Ok(())
    }

    /// End an active event now and remove its agents.
    pub fn cancel_event(
        &mut self,
        event_id: u64,
        spawner: &mut dyn AgentSpawner,
        notices: &mut Vec<DirectorNotice>,
    ) -> Result<(), String> {
        let at = self
            .state
            .events
            .iter()
            .position(|e| e.id == event_id)
            .ok_or_else(|| format!("no active event {event_id}"))?;
        let event = self.state.events.remove(at);
        self.state.agents.retain(|a| {
            if a.event_id != event_id {
                return true;
            }
            spawner.despawn(a.handle);
            notices.push(DirectorNotice::Despawned {
                agent: a.id,
                event_id,
            });
            false
        });
        notices.push(DirectorNotice::EventCancelled {
            event_id,
            event: event.event,
            players: event.players,
            reason: "cancelled by hand".to_string(),
        });
        Ok(())
    }

    /// Remove one tracked agent without counting it as killed.
    pub fn despawn_agent(
        &mut self,
        agent: u64,
        spawner: &mut dyn AgentSpawner,
        notices: &mut Vec<DirectorNotice>,
    ) -> Result<(), String> {
        let at = self
            .state
            .agents
            .iter()
            .position(|a| a.id == agent)
            .ok_or_else(|| format!("no tracked agent {agent}"))?;
        let gone = self.state.agents.remove(at);
        spawner.despawn(gone.handle);
        if let Some(e) = self.state.events.iter_mut().find(|e| e.id == gone.event_id) {
            e.lost += 1;
        }
        notices.push(DirectorNotice::Despawned {
            agent,
            event_id: gone.event_id,
        });
        Ok(())
    }

    /// Let every event roll again at once for the group a player is in.
    pub fn clear_cooldowns(&mut self, player: PlayerId) -> Result<(), String> {
        let group = self
            .state
            .groups
            .iter_mut()
            .find(|g| g.members.contains(&player))
            .ok_or_else(|| format!("player {player} is in no group yet (advance a tick first)"))?;
        group.cooldowns.clear();
        group.last_event_us = None;
        Ok(())
    }

    /// Record an input. `false` means the event names an agent the Director does not track
    /// (a repeated or stale kill report) and should be ignored by everyone.
    pub fn ingest(
        &mut self,
        event: &GameplayEvent,
        spawner: &mut dyn AgentSpawner,
        notices: &mut Vec<DirectorNotice>,
    ) -> bool {
        use GameplayEvent as E;
        fn of(inputs: &mut Inputs, player: PlayerId) -> Option<&mut PlayerInputs> {
            if inputs.players.len() >= MAX_QUEUED_INPUTS && !inputs.players.contains_key(&player) {
                return None;
            }
            Some(inputs.players.entry(player).or_default())
        }
        let inputs = &mut self.state.inputs;
        match event {
            E::ShotFired {
                player,
                count,
                suppressed,
            } => {
                if let Some(p) = of(inputs, *player) {
                    let slot = if *suppressed {
                        &mut p.shots_suppressed
                    } else {
                        &mut p.shots_loud
                    };
                    *slot = slot.saturating_add(*count);
                }
            }
            E::DamageTaken { player, amount } => {
                if amount.is_finite() && *amount > 0.0 {
                    if let Some(p) = of(inputs, *player) {
                        p.damage = (p.damage + amount).min(MAX_INPUT_AMOUNT);
                    }
                }
            }
            E::PlayerDowned { player } => {
                if let Some(p) = of(inputs, *player) {
                    p.downed = p.downed.saturating_add(1);
                }
            }
            E::Explosion { position } => {
                if inputs.explosions.len() < MAX_QUEUED_INPUTS
                    && position.iter().all(|v| v.is_finite())
                {
                    inputs.explosions.push(*position);
                }
            }
            E::Noise { position, loudness } => {
                if inputs.noises.len() < MAX_QUEUED_INPUTS
                    && loudness.is_finite()
                    && position.iter().all(|v| v.is_finite())
                {
                    inputs
                        .noises
                        .push((*position, loudness.clamp(0.0, MAX_INPUT_AMOUNT)));
                }
            }
            E::Custom {
                name,
                player,
                amount,
            } => {
                if inputs.customs.len() < MAX_QUEUED_INPUTS {
                    inputs.customs.push((*player, name.clone(), *amount));
                }
            }
            E::Killed { player, agent, .. } => {
                // A kill nobody is named for is credited to nobody.
                if let Some(id) = agent {
                    let Some(at) = self.state.agents.iter().position(|a| a.id == *id) else {
                        notices.push(DirectorNotice::Rejected {
                            reason: format!("kill report for unknown agent {id}"),
                        });
                        return false;
                    };
                    let dead = self.state.agents.remove(at);
                    spawner.release_dead(dead.handle);
                    if let Some(e) = self.state.events.iter_mut().find(|e| e.id == dead.event_id) {
                        e.killed += 1;
                    }
                }
                if let Some(p) = player.and_then(|p| of(&mut self.state.inputs, p)) {
                    p.kills = p.kills.saturating_add(1);
                }
            }
            _ => {}
        }
        true
    }

    /// Move time forward, running every whole tick that elapsed.
    pub fn advance(&mut self, dt_us: u64, ctx: &mut DirectorCtx<'_>) {
        // Nothing happens while nobody is connected.
        if ctx.players.is_empty() {
            return;
        }
        let tick = seconds_to_us(self.config.tick_s);
        self.state.remainder_us = self.state.remainder_us.saturating_add(dt_us);
        while self.state.remainder_us >= tick {
            self.state.remainder_us -= tick;
            self.state.time_us = self.state.time_us.saturating_add(tick);
            self.tick(tick, ctx);
        }
    }

    fn tick(&mut self, tick_us: u64, ctx: &mut DirectorCtx<'_>) {
        let snapshots: Vec<(PlayerSnapshot, u32)> = ctx
            .players
            .iter()
            .filter_map(|(id, party)| {
                let s = usable(ctx.queries.player(*id)?)?;
                Some((s, *party))
            })
            .collect();
        // With nobody in the world nothing happens, and queued inputs wait.
        if snapshots.is_empty() {
            return;
        }
        self.state.ticks += 1;
        let everyone: Vec<&PlayerSnapshot> = snapshots.iter().map(|(s, _)| s).collect();
        self.regroup(&snapshots);
        self.refresh_agents(ctx);
        self.despawn_far(tick_us, &everyone, ctx);
        let inputs = std::mem::take(&mut self.state.inputs);
        let mut others = ctx.queries.other_enemies();
        others.retain(|e| finite(e.position));
        let active: Vec<usize> = self
            .state
            .groups
            .iter()
            .enumerate()
            .filter(|(_, g)| {
                g.members
                    .iter()
                    .any(|m| everyone.iter().any(|s| s.id == *m))
            })
            .map(|(i, _)| i)
            .collect();
        let owners = Ownership::new(&self.state.groups, &active, &everyone);
        for &i in &active {
            self.update_group(i, tick_us, &inputs, &owners, &everyone, &others, ctx);
        }
        self.end_events(ctx);
        self.take_requests(ctx);
        self.place_waiting(&everyone, &others, ctx);
        for &i in &active {
            self.roll(i, ctx);
        }
        // Delay-free events spawn in the tick that rolled them.
        self.place_fresh(&everyone, &others, ctx);
    }

    fn regroup(&mut self, snapshots: &[(PlayerSnapshot, u32)]) {
        let split = self.config.split_distance_m;
        let mut label: Vec<usize> = (0..snapshots.len()).collect();
        loop {
            let mut changed = false;
            for a in 0..snapshots.len() {
                for b in 0..snapshots.len() {
                    if snapshots[a].1 == snapshots[b].1
                        && label[b] > label[a]
                        && distance(snapshots[a].0.position, snapshots[b].0.position) <= split
                    {
                        label[b] = label[a];
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let mut clusters: BTreeMap<usize, (u32, Vec<PlayerId>)> = BTreeMap::new();
        for (i, (s, party)) in snapshots.iter().enumerate() {
            clusters
                .entry(label[i])
                .or_insert((*party, Vec::new()))
                .1
                .push(s.id);
        }
        let old = std::mem::take(&mut self.state.groups);
        let mut next: Vec<Group> = Vec::new();
        for (_, (party, mut members)) in clusters {
            members.sort_unstable();
            let mut sources: Vec<&Group> = old
                .iter()
                .filter(|g| g.members.iter().any(|m| members.contains(m)))
                .collect();
            sources.sort_by(|a, b| b.tension.total_cmp(&a.tension).then(a.id.cmp(&b.id)));
            let mut group = match sources.first() {
                Some(g) => (*g).clone(),
                None => Group {
                    id: members[0],
                    party,
                    members: Vec::new(),
                    tension: self.config.tension.initial,
                    state: TensionState::BuildUp,
                    relax: None,
                    last_event_us: None,
                    cooldowns: BTreeMap::new(),
                    last_encounter_us: self.state.time_us,
                    kill_times: Vec::new(),
                    meters: BTreeMap::new(),
                    events_ended: 0,
                },
            };
            // Merging keeps the strictest memory of both.
            for other in sources.iter().skip(1) {
                group.last_event_us = group.last_event_us.max(other.last_event_us);
                group.last_encounter_us = group.last_encounter_us.max(other.last_encounter_us);
                for (id, until) in &other.cooldowns {
                    let slot = group.cooldowns.entry(id.clone()).or_default();
                    *slot = (*slot).max(*until);
                }
                for (id, v) in &other.meters {
                    let slot = group.meters.entry(id.clone()).or_default();
                    *slot = slot.max(*v);
                }
            }
            group.id = members[0];
            group.party = party;
            group.members = members;
            next.push(group);
        }
        // Groups whose players are all absent (not yet back after a load) are kept.
        let present: BTreeSet<PlayerId> = snapshots.iter().map(|(s, _)| s.id).collect();
        next.extend(
            old.into_iter()
                .filter(|g| !g.members.iter().any(|m| present.contains(m))),
        );
        next.sort_by_key(|g| (g.id, g.party));
        self.state.groups = next;
    }

    fn refresh_agents(&mut self, ctx: &mut DirectorCtx<'_>) {
        let events = &mut self.state.events;
        self.state.agents.retain_mut(|a| {
            let status = ctx.spawner.status(a.handle);
            match status {
                Some(s) if s.alive => {
                    // A broken position report keeps the last good one.
                    if finite(s.position) {
                        a.position = s.position;
                    }
                    a.aware = s.aware;
                    true
                }
                gone => {
                    if let Some(e) = events.iter_mut().find(|e| e.id == a.event_id) {
                        match gone {
                            Some(_) => e.killed += 1,
                            None => e.lost += 1,
                        }
                    }
                    if gone.is_some() {
                        ctx.spawner.release_dead(a.handle);
                    }
                    false
                }
            }
        });
    }

    fn despawn_far(
        &mut self,
        tick_us: u64,
        everyone: &[&PlayerSnapshot],
        ctx: &mut DirectorCtx<'_>,
    ) {
        let spawn = &self.config.spawn;
        let limit = seconds_to_us(spawn.despawn_after_s);
        let events = &mut self.state.events;
        self.state.agents.retain_mut(|a| {
            if nearest(a.position, everyone) <= spawn.despawn_distance_m {
                a.far_us = 0;
                return true;
            }
            a.far_us = a.far_us.saturating_add(tick_us);
            if a.far_us < limit {
                return true;
            }
            ctx.spawner.despawn(a.handle);
            if let Some(e) = events.iter_mut().find(|e| e.id == a.event_id) {
                e.lost += 1;
            }
            ctx.notices.push(DirectorNotice::Despawned {
                agent: a.id,
                event_id: a.event_id,
            });
            false
        });
    }

    /// (director agents + other enemies) near any of `members`: (alive, any aware).
    fn enemies_near(
        &self,
        radius: f32,
        members: &[&PlayerSnapshot],
        others: &[EnemySnapshot],
    ) -> (u32, bool) {
        let all = self
            .state
            .agents
            .iter()
            .map(|a| (a.position, a.aware))
            .chain(others.iter().map(|e| (e.position, e.aware)));
        let mut count = 0;
        let mut aware = false;
        for (position, knows) in all {
            if nearest(position, members) <= radius {
                count += 1;
                aware |= knows;
            }
        }
        (count, aware)
    }

    #[allow(clippy::too_many_arguments)]
    fn update_group(
        &mut self,
        at: usize,
        tick_us: u64,
        inputs: &Inputs,
        owners: &Ownership,
        everyone: &[&PlayerSnapshot],
        others: &[EnemySnapshot],
        ctx: &mut DirectorCtx<'_>,
    ) {
        let config = self.config.clone();
        let now = self.state.time_us;
        let mut group = self.state.groups[at].clone();
        let members: Vec<&PlayerSnapshot> = everyone
            .iter()
            .copied()
            .filter(|s| group.members.contains(&s.id))
            .collect();
        let sum = |f: fn(&PlayerInputs) -> f32| -> f32 {
            group
                .members
                .iter()
                .filter_map(|m| inputs.players.get(m))
                .map(f)
                .sum()
        };
        let shots_loud = sum(|p| p.shots_loud as f32);
        let shots_quiet = sum(|p| p.shots_suppressed as f32);
        let damage = sum(|p| p.damage);
        let downed = sum(|p| p.downed as f32);
        let kills = sum(|p| p.kills as f32);
        let custom = |name: &str| -> f32 {
            inputs
                .customs
                .iter()
                .filter(|(p, n, _)| n == name && p.is_none_or(|p| group.members.contains(&p)))
                .map(|(_, _, c)| *c as f32)
                .sum()
        };
        let near = self.enemies_near(config.spawn.near_radius_m, &members, others);
        let engaged = near.1 || shots_loud + shots_quiet + damage > 0.0;
        if engaged {
            group.last_encounter_us = now;
        }
        let events_ended = std::mem::take(&mut group.events_ended);
        let value = |signal: &Signal| -> f32 {
            let flag = |b: bool| f32::from(u8::from(b));
            match signal {
                Signal::Passive => 1.0,
                Signal::ShotsLoud => shots_loud,
                Signal::ShotsSuppressed => shots_quiet,
                Signal::Explosions => inputs
                    .explosions
                    .iter()
                    .filter(|p| owners.nearest_group(**p) == Some(at))
                    .count() as f32,
                Signal::Noise { radius_m } => inputs
                    .noises
                    .iter()
                    .filter(|(p, _)| nearest(*p, &members) <= *radius_m)
                    .map(|(_, l)| *l)
                    .sum(),
                Signal::DamageTaken => damage,
                Signal::PlayersDowned => downed,
                Signal::Kills => kills,
                Signal::EnemyAware { radius_m } => {
                    flag(self.enemies_near(*radius_m, &members, others).1)
                }
                Signal::EnemiesAlive { radius_m } => {
                    self.enemies_near(*radius_m, &members, others).0 as f32
                }
                Signal::NoEnemyNear { radius_m } => {
                    flag(self.enemies_near(*radius_m, &members, others).0 == 0)
                }
                Signal::HealthDeficit => {
                    members
                        .iter()
                        .map(|m| 1.0 - m.health.clamp(0.0, 1.0))
                        .sum::<f32>()
                        / members.len() as f32
                }
                Signal::AmmoDeficit => {
                    members
                        .iter()
                        .map(|m| 1.0 - m.ammo.clamp(0.0, 1.0))
                        .sum::<f32>()
                        / members.len() as f32
                }
                Signal::SinceEncounter { seconds } => {
                    flag(now.saturating_sub(group.last_encounter_us) >= seconds_to_us(*seconds))
                }
                Signal::Calm => flag(!near.1 && shots_loud + shots_quiet == 0.0),
                Signal::Sheltered => flag(members.iter().all(|m| m.sheltered)),
                Signal::EventsEnded => events_ended as f32,
                Signal::Custom { name } => custom(name),
                Signal::World { name } => {
                    let v = ctx.queries.signal(name, &group.members);
                    if v.is_finite() {
                        v
                    } else {
                        0.0
                    }
                }
            }
        };

        let tier = config
            .tier(self.state.tier)
            .map_or(1.0, |t| t.passive_factor);
        let squad = config.squad_for(members.len());
        let difficulty = config.difficulty(self.state.difficulty.as_deref());
        let growth = squad.tension_growth * difficulty.tension_growth_scale;
        let mut change = 0.0;
        for rule in &config.inputs {
            if rule.only_above.is_some_and(|floor| group.tension <= floor)
                || rule.only_below.is_some_and(|limit| group.tension >= limit)
            {
                continue;
            }
            let mut delta = rule.gain * value(&rule.signal);
            if rule.tier_scaled {
                delta *= tier;
            }
            if let Some(cap) = rule.cap {
                delta = delta.clamp(-cap, cap);
            }
            let mut delta = finite_or_zero(delta);
            if delta > 0.0 {
                delta *= growth;
            }
            change = finite_or_zero(change + delta);
        }

        let mut full_meters = Vec::new();
        for meter in &config.meters {
            let gain: f32 = meter
                .gains
                .iter()
                .map(|g| g.gain * value(&g.signal))
                .sum::<f32>()
                - meter.decay_per_tick;
            let level = group.meters.entry(meter.id.clone()).or_default();
            *level = (*level + finite_or_zero(gain)).clamp(0.0, meter.full_at);
            if *level >= meter.full_at {
                *level = 0.0;
                full_meters.push((meter.id.clone(), meter.on_full.clone()));
            }
        }

        let relax_called = config
            .tension
            .relax_events
            .iter()
            .any(|name| custom(name) > 0.0);

        let before = group.state;
        if let Some(fight) = config.tension.major_fight {
            let window = seconds_to_us(fight.window_s);
            group.kill_times.retain(|t| now.saturating_sub(*t) < window);
            let more = (kills as usize).min(fight.kills as usize);
            group.kill_times.extend(std::iter::repeat_n(now, more));
        }
        match group.relax.clone() {
            Some(mut relax) => {
                relax.elapsed_us = relax.elapsed_us.saturating_add(tick_us);
                let f = (relax.elapsed_us as f64 / relax.duration_us.max(1) as f64).min(1.0) as f32;
                let end = config.tension.relax_end.min(relax.start_tension);
                group.tension = relax.start_tension + (end - relax.start_tension) * f;
                if relax.elapsed_us >= relax.duration_us {
                    group.relax = None;
                    group.kill_times.clear();
                    group.state = if group.tension >= config.tension.peak_at {
                        TensionState::Peak
                    } else {
                        TensionState::BuildUp
                    };
                } else {
                    group.relax = Some(relax);
                }
            }
            None => {
                group.tension = (group.tension + change).clamp(0.0, config.tension.max);
                let major = config
                    .tension
                    .major_fight
                    .is_some_and(|f| group.kill_times.len() >= f.kills as usize);
                if relax_called || major || group.tension >= config.tension.relax_at {
                    group.tension = group.tension.max(config.tension.relax_at);
                    group.relax = Some(Relax {
                        start_tension: group.tension,
                        elapsed_us: 0,
                        duration_us: seconds_to_us(
                            config.tension.relax_duration_s * difficulty.relax_duration_scale,
                        ),
                    });
                    group.kill_times.clear();
                    group.state = TensionState::Relax;
                } else if group.tension >= config.tension.peak_at {
                    group.state = TensionState::Peak;
                } else {
                    group.state = TensionState::BuildUp;
                }
            }
        }
        if group.state != before {
            ctx.notices.push(DirectorNotice::StateChanged {
                group: group.id,
                from: before,
                to: group.state,
                tension: group.tension,
            });
        }
        for (meter, event) in full_meters {
            ctx.notices.push(DirectorNotice::MeterFull {
                group: group.id,
                meter,
            });
            if let Some(event) = event {
                self.state.requests.push(Request {
                    event,
                    players: group.members.clone(),
                });
            }
        }
        self.state.groups[at] = group;
    }

    fn end_events(&mut self, ctx: &mut DirectorCtx<'_>) {
        let now = self.state.time_us;
        let agents = &self.state.agents;
        let mut ended = Vec::new();
        self.state.events.retain(|e| {
            let EventPhase::Running { ends_us } = e.phase else {
                return true;
            };
            let alive = agents.iter().any(|a| a.event_id == e.id);
            let had_agents = alive || e.killed + e.lost > 0;
            let outcome = if had_agents && !alive {
                Some(if e.lost > 0 {
                    EventOutcome::Abandoned
                } else {
                    EventOutcome::Cleared
                })
            } else if ends_us.is_some_and(|t| now >= t) {
                Some(if had_agents {
                    EventOutcome::Expired
                } else {
                    EventOutcome::Cleared
                })
            } else if !had_agents && ends_us.is_none() {
                Some(EventOutcome::Cleared)
            } else {
                None
            };
            match outcome {
                Some(o) => {
                    ended.push((e.clone(), o));
                    false
                }
                None => true,
            }
        });
        for (e, outcome) in ended {
            // Background events ending is no relief.
            for g in self.state.groups.iter_mut().filter(|_| !e.ambient) {
                if g.members.iter().any(|m| e.players.contains(m)) {
                    g.events_ended += 1;
                }
            }
            ctx.notices.push(DirectorNotice::EventEnded {
                event_id: e.id,
                event: e.event,
                players: e.players,
                outcome,
            });
        }
    }

    fn take_requests(&mut self, ctx: &mut DirectorCtx<'_>) {
        let config = self.config.clone();
        let mut waiting = Vec::new();
        for request in std::mem::take(&mut self.state.requests) {
            let group = self.state.groups.iter().position(|g| {
                g.members
                    .iter()
                    .any(|m| request.players.contains(m) && ctx.players.iter().any(|(p, _)| p == m))
            });
            match (group, config.event(&request.event)) {
                (Some(at), Some(def)) => {
                    // One that is still waiting for room or cover already answers this.
                    let members = &self.state.groups[at].members;
                    let waiting = self.state.events.iter().any(|e| {
                        e.event == def.id
                            && matches!(e.phase, EventPhase::Waiting { .. })
                            && e.players.iter().any(|p| members.contains(p))
                    });
                    if !waiting {
                        self.create(at, def, true, ctx);
                    }
                }
                (None, Some(_)) => waiting.push(request),
                (_, None) => ctx.notices.push(DirectorNotice::Rejected {
                    reason: format!("unknown director event '{}'", request.event),
                }),
            }
        }
        self.state.requests = waiting;
    }

    fn budget(&self, def: &EventConfig, squad: SquadConfig) -> f32 {
        let tier = self.config.tier(self.state.tier).map_or(0.0, |t| t.budget);
        let difficulty = self.config.difficulty(self.state.difficulty.as_deref());
        tier * squad.budget_factor * difficulty.budget_scale * def.budget_multiplier
    }

    fn limits<'a>(
        &self,
        def: &'a EventConfig,
        squad: SquadConfig,
    ) -> Vec<(&'a str, f32, u32, u32)> {
        let factor = if def.scale_counts {
            squad.budget_factor
        } else {
            1.0
        };
        def.spawns
            .iter()
            .filter(|s| s.min_tier.is_none_or(|t| self.state.tier >= t))
            .map(|s| {
                let min = ((s.min as f32 * factor).round() as u32).min(MAX_EVENT_AGENTS);
                let max = ((s.max as f32 * factor).round() as u32)
                    .min(MAX_EVENT_AGENTS)
                    .max(min)
                    .max(1);
                (s.archetype.as_str(), s.cost, min, max)
            })
            .collect()
    }

    /// Whether the budget buys the required agents and at least one.
    fn affordable(&self, def: &EventConfig, squad: SquadConfig) -> bool {
        if def.spawns.is_empty() {
            return true;
        }
        let budget = self.budget(def, squad) + 1e-3;
        let limits = self.limits(def, squad);
        let required: f32 = limits.iter().map(|l| l.1 * l.2 as f32).sum();
        required <= budget && (required > 0.0 || limits.iter().any(|l| l.1 <= budget))
    }

    /// Spend the budget: required agents first, then random picks that still fit.
    /// Returns the list and how many of it are required.
    fn compose(&mut self, def: &EventConfig, squad: SquadConfig) -> (Vec<String>, u32) {
        let mut left = self.budget(def, squad) + 1e-3;
        let limits = self.limits(def, squad);
        let mut counts: Vec<u32> = limits.iter().map(|l| l.2).collect();
        let mut out = Vec::new();
        for l in &limits {
            for _ in 0..l.2 {
                out.push(l.0.to_string());
                left -= l.1;
            }
        }
        out.truncate(MAX_EVENT_AGENTS as usize);
        let required = out.len() as u32;
        while out.len() < MAX_EVENT_AGENTS as usize {
            let open: Vec<usize> = (0..limits.len())
                .filter(|&i| counts[i] < limits[i].3 && limits[i].1 <= left)
                .collect();
            if open.is_empty() {
                break;
            }
            let i = open[index(&mut self.state.rng, open.len())];
            counts[i] += 1;
            left -= limits[i].1;
            out.push(limits[i].0.to_string());
        }
        // A requested event always brings someone.
        if out.is_empty() {
            if let Some(l) = limits.first() {
                out.push(l.0.to_string());
            }
        }
        (out, required.max(1))
    }

    fn create(&mut self, at: usize, def: &EventConfig, forced: bool, ctx: &mut DirectorCtx<'_>) {
        let players = self.state.groups[at].members.clone();
        let squad = self.config.squad_for(players.len());
        let (pending, required) = if def.spawns.is_empty() {
            (Vec::new(), 0)
        } else {
            self.compose(def, squad)
        };
        let now = self.state.time_us;
        let id = self.state.next_event_id;
        self.state.next_event_id += 1;
        let group = &mut self.state.groups[at];
        group
            .cooldowns
            .insert(def.id.clone(), now + seconds_to_us(def.cooldown_s));
        if !def.ambient {
            group.last_event_us = Some(now);
        }
        let phase = if pending.is_empty() {
            let ends = (def.duration_s > 0.0).then(|| now + seconds_to_us(def.duration_s));
            EventPhase::Running { ends_us: ends }
        } else {
            EventPhase::Waiting {
                due_us: now + seconds_to_us(def.spawn_delay_s),
                tries: 0,
            }
        };
        self.state.events.push(ActiveEvent {
            id,
            event: def.id.clone(),
            players: players.clone(),
            forced,
            major: def.major,
            ambient: def.ambient,
            started_us: now,
            phase,
            pending,
            required,
            killed: 0,
            lost: 0,
        });
        ctx.notices.push(DirectorNotice::EventStarted {
            event_id: id,
            event: def.id.clone(),
            players,
            forced,
            params: def.params.clone(),
        });
    }

    fn place_waiting(
        &mut self,
        everyone: &[&PlayerSnapshot],
        others: &[EnemySnapshot],
        ctx: &mut DirectorCtx<'_>,
    ) {
        self.place(everyone, others, ctx, |_| true);
    }

    fn place_fresh(
        &mut self,
        everyone: &[&PlayerSnapshot],
        others: &[EnemySnapshot],
        ctx: &mut DirectorCtx<'_>,
    ) {
        let now = self.state.time_us;
        self.place(everyone, others, ctx, |e| e.started_us == now);
    }

    fn place(
        &mut self,
        everyone: &[&PlayerSnapshot],
        others: &[EnemySnapshot],
        ctx: &mut DirectorCtx<'_>,
        select: impl Fn(&ActiveEvent) -> bool,
    ) {
        let config = self.config.clone();
        let now = self.state.time_us;
        let tick = seconds_to_us(config.tick_s);
        let ids: Vec<u64> = self
            .state
            .events
            .iter()
            .filter(|e| {
                matches!(e.phase, EventPhase::Waiting { due_us, .. } if due_us <= now) && select(e)
            })
            .map(|e| e.id)
            .collect();
        for id in ids {
            let Some(at) = self.state.events.iter().position(|e| e.id == id) else {
                continue;
            };
            let event = self.state.events[at].clone();
            let Some(def) = config.event(&event.event) else {
                continue;
            };
            let group: Vec<&PlayerSnapshot> = everyone
                .iter()
                .copied()
                .filter(|s| event.players.contains(&s.id))
                .collect();
            if group.is_empty() {
                continue;
            }
            let place = Placement {
                min: def
                    .placement
                    .as_ref()
                    .and_then(|p| p.min_distance_m)
                    .unwrap_or(config.spawn.min_distance_m),
                max: def
                    .placement
                    .as_ref()
                    .and_then(|p| p.max_distance_m)
                    .unwrap_or(config.spawn.max_distance_m),
                surface: def
                    .placement
                    .as_ref()
                    .map_or_else(|| "ground".to_string(), |p| p.surface.clone()),
            };
            let world_used = self.state.agents.len() + others.len();
            let near_used = self
                .enemies_near(config.spawn.near_radius_m, &group, others)
                .0 as usize;
            let room = (config.spawn.max_active_world as usize)
                .saturating_sub(world_used)
                .min((config.spawn.max_active_near as usize).saturating_sub(near_used));
            let needed = (event.required.max(1) as usize).min(event.pending.len());
            let want = event.pending.len().min(room);
            let mut reason = None;
            let mut points = Vec::new();
            if want < needed {
                reason = Some(format!("caps leave room for {room}, {needed} needed"));
            } else {
                let sight = Sight {
                    config: &config,
                    everyone,
                    group: &group,
                    queries: ctx.queries,
                };
                match sight.plan(want, needed, &place, &mut self.state.rng) {
                    Some(p) => points = p,
                    None => reason = Some("no hidden spawn points found".to_string()),
                }
            }
            let squad = config.squad_for(group.len());
            let health = squad.health_scale
                * config
                    .difficulty(self.state.difficulty.as_deref())
                    .health_scale;
            let mut spawned = 0;
            for (position, archetype) in points.iter().zip(&event.pending) {
                let agent = self.state.next_agent_id;
                let request = SpawnRequest {
                    agent,
                    event: event.event.clone(),
                    archetype: archetype.clone(),
                    position: *position,
                    health_scale: health,
                    aware: def.aware,
                    restored: false,
                };
                match ctx.spawner.spawn(&request) {
                    Ok(handle) => {
                        self.state.next_agent_id += 1;
                        spawned += 1;
                        self.state.agents.push(TrackedAgent {
                            id: agent,
                            handle,
                            event_id: id,
                            event: event.event.clone(),
                            archetype: archetype.clone(),
                            position: *position,
                            aware: def.aware,
                            health_scale: health,
                            far_us: 0,
                        });
                        ctx.notices.push(DirectorNotice::Spawned {
                            event_id: id,
                            agent,
                            archetype: archetype.clone(),
                            position: *position,
                            nearest_player_m: nearest(*position, everyone),
                        });
                    }
                    Err(e) => reason = Some(format!("spawner refused: {e}")),
                }
            }
            if spawned > 0 {
                let e = &mut self.state.events[at];
                e.pending.clear();
                e.phase = EventPhase::Running {
                    ends_us: (def.duration_s > 0.0).then(|| now + seconds_to_us(def.duration_s)),
                };
                continue;
            }
            let reason = reason.unwrap_or_else(|| "nothing could be spawned".to_string());
            let EventPhase::Waiting { tries, .. } = event.phase else {
                continue;
            };
            if !event.forced && tries >= config.spawn.retry_limit {
                self.state.events.remove(at);
                ctx.notices.push(DirectorNotice::EventCancelled {
                    event_id: id,
                    event: event.event,
                    players: event.players,
                    reason,
                });
            } else {
                self.state.events[at].phase = EventPhase::Waiting {
                    due_us: now + tick,
                    tries: tries.saturating_add(1),
                };
                ctx.notices.push(DirectorNotice::SpawnDeferred {
                    event_id: id,
                    reason,
                });
            }
        }
    }

    /// Event weight for one group right now, or `None` when it may not roll.
    fn weight(&self, group: &Group, def: &EventConfig, ctx: &DirectorCtx<'_>) -> Option<f32> {
        let config = &self.config;
        let now = self.state.time_us;
        if group.cooldowns.get(&def.id).is_some_and(|t| now < *t) {
            return None;
        }
        let mine: Vec<&ActiveEvent> = self
            .state
            .events
            .iter()
            .filter(|e| e.players.iter().any(|p| group.members.contains(p)))
            .collect();
        if mine.iter().any(|e| e.event == def.id) {
            return None;
        }
        if !def.ambient {
            let busy = mine.iter().filter(|e| !e.ambient).count();
            let major = mine.iter().filter(|e| e.major).count();
            if busy >= config.roll.max_active_events as usize
                || (def.major && major >= config.roll.max_active_major as usize)
                || group.last_event_us.is_some_and(|t| {
                    now.saturating_sub(t) < seconds_to_us(config.roll.global_cooldown_s)
                })
            {
                return None;
            }
        }
        let flags_hold = def.requires.iter().all(|r| {
            FlagTest {
                id: r.id.clone(),
                scope: ScopeKind::World,
                op: r.op,
                value: r.value.clone(),
            }
            .holds(ctx.world.get(Scope::World, &r.id).as_ref())
        });
        if !flags_hold || !self.affordable(def, config.squad_for(group.members.len())) {
            return None;
        }
        let region = ctx
            .queries
            .region(&group.members)
            .or_else(|| config.default_region.clone());
        let mut weight = if def.region_weights.is_empty() {
            def.weight
        } else {
            region
                .and_then(|r| def.region_weights.get(&r).copied())
                .unwrap_or(0.0)
        };
        if let Some(tier) = config.tier(self.state.tier) {
            weight *= tier.class_weights.get(&def.class).copied().unwrap_or(1.0);
        }
        for tag in ctx.queries.conditions().iter().collect::<BTreeSet<_>>() {
            weight *= def.condition_weights.get(tag).copied().unwrap_or(1.0);
        }
        (weight > 0.0).then_some(weight)
    }

    fn roll(&mut self, at: usize, ctx: &mut DirectorCtx<'_>) {
        let config = self.config.clone();
        let group = &self.state.groups[at];
        let (ambient, chance) = match group.state {
            TensionState::Relax => return,
            TensionState::BuildUp => (true, config.roll.ambient_probability),
            TensionState::Peak => {
                let squad = config.squad_for(group.members.len());
                let rate = squad.event_rate
                    * config
                        .difficulty(self.state.difficulty.as_deref())
                        .event_rate_scale;
                let level =
                    ((group.tension - config.roll.zero_at) / config.roll.span).clamp(0.0, 1.0);
                (false, (level * config.roll.max_probability * rate).min(1.0))
            }
        };
        let open: Vec<(&EventConfig, f32)> = config
            .events
            .iter()
            .filter(|e| e.ambient == ambient)
            .filter_map(|e| self.weight(group, e, ctx).map(|w| (e, w)))
            .collect();
        if open.is_empty() || unit(&mut self.state.rng) >= chance {
            return;
        }
        let total: f32 = open.iter().map(|(_, w)| w).sum();
        let mut pick = unit(&mut self.state.rng) * total;
        let mut chosen = open[open.len() - 1].0;
        for (def, w) in &open {
            if pick < *w {
                chosen = def;
                break;
            }
            pick -= w;
        }
        self.create(at, chosen, false, ctx);
    }

    /// Refuse saved state that could not have been written by a running Director.
    pub fn check_saved(config: &DirectorConfig, state: &DirectorState) -> Result<(), String> {
        let bad = |what: &str| Err(format!("director save is damaged: {what}"));
        let counters = [
            state.time_us,
            state.ticks,
            state.next_event_id,
            state.next_agent_id,
        ];
        if counters.iter().any(|v| *v > MAX_SAVED_COUNTER) {
            return bad("a clock or counter is out of range");
        }
        // A remainder is always less than the tick that was in force; allow for retuning.
        if state.remainder_us > seconds_to_us(config.tick_s.max(MAX_TICK_REMAINDER_S)) {
            return bad("the tick remainder is out of range");
        }
        let mut agents = BTreeSet::new();
        if state
            .agents
            .iter()
            .any(|a| a.id >= state.next_agent_id || !agents.insert(a.id))
        {
            return bad("agent ids repeat or run ahead of the counter");
        }
        let mut events = BTreeSet::new();
        if state
            .events
            .iter()
            .any(|e| e.id >= state.next_event_id || !events.insert(e.id))
        {
            return bad("event ids repeat or run ahead of the counter");
        }
        for g in &state.groups {
            if g.members.is_empty() {
                return bad("a group has no members");
            }
            if !(g.tension.is_finite() && (0.0..=MAX_SAVED_TENSION).contains(&g.tension)) {
                return bad("a tension value is out of range");
            }
        }
        Ok(())
    }

    /// Rebuild from a save and re-create the tracked agents through `spawner`. The caller has
    /// already removed whatever agents the previous Director held.
    pub fn restore(
        config: Arc<DirectorConfig>,
        mut state: DirectorState,
        spawner: &mut dyn AgentSpawner,
        warnings: &mut Vec<String>,
    ) -> Self {
        if config.tier(state.tier).is_none() {
            warnings.push(format!(
                "director tier {} is gone; using default",
                state.tier
            ));
            state.tier = config.default_tier;
        }
        if state
            .difficulty
            .as_ref()
            .is_some_and(|d| !config.difficulties.contains_key(d))
        {
            warnings.push("director difficulty preset is gone; using default".to_string());
            state.difficulty = config.default_difficulty.clone();
        }
        state.events.retain(|e| {
            let keep =
                config.event(&e.event).is_some() || matches!(e.phase, EventPhase::Running { .. });
            if !keep {
                warnings.push(format!("director event '{}' is gone", e.event));
            }
            keep
        });
        state.requests.retain(|r| config.event(&r.event).is_some());
        let agents = std::mem::take(&mut state.agents);
        for mut a in agents {
            let request = SpawnRequest {
                agent: a.id,
                event: a.event.clone(),
                archetype: a.archetype.clone(),
                position: a.position,
                health_scale: a.health_scale,
                aware: a.aware,
                restored: true,
            };
            match spawner.spawn(&request) {
                Ok(handle) => {
                    a.handle = handle;
                    state.agents.push(a);
                }
                Err(e) => {
                    warnings.push(format!("agent {} could not be re-created: {e}", a.id));
                    if let Some(ev) = state.events.iter_mut().find(|ev| ev.id == a.event_id) {
                        ev.lost += 1;
                    }
                }
            }
        }
        Self { config, state }
    }

    /// Remove every tracked agent from the spawner.
    pub fn release_agents(&self, spawner: &mut dyn AgentSpawner) {
        for a in &self.state.agents {
            spawner.despawn(a.handle);
        }
    }
}

/// Which active group a world position belongs to.
struct Ownership {
    positions: Vec<(usize, [f32; 3])>,
}

impl Ownership {
    fn new(groups: &[Group], active: &[usize], everyone: &[&PlayerSnapshot]) -> Self {
        let positions = active
            .iter()
            .flat_map(|&i| {
                groups[i].members.iter().filter_map(move |m| {
                    everyone
                        .iter()
                        .find(|s| s.id == *m)
                        .map(|s| (i, s.position))
                })
            })
            .collect();
        Self { positions }
    }

    fn nearest_group(&self, p: [f32; 3]) -> Option<usize> {
        self.positions
            .iter()
            .min_by(|a, b| distance(a.1, p).total_cmp(&distance(b.1, p)))
            .map(|(i, _)| *i)
    }
}
