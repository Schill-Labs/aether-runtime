//! Headless, deterministic fixed-timestep playtest simulation and replay verification.
//!
//! Designed for AI agent verification loops (`playtest_run`, `playtest_replay`):
//! - Zero nondeterminism: `BTreeMap` / `BTreeSet` / ascending `EntityId` order only; no wall-clock
//!   values or thread scheduling ever enter simulation state or hashes.
//! - Real spatial physics: solid obstacles resolve AABB collisions against the player (blocking
//!   movement and firing `"collision"` events), hazards deal damage, pickups heal, triggers fire
//!   named events, and goals transition outcome to `Won`.
//! - Per-tick SHA-256 world hashes enable exact tick-level divergence detection in `replay_playtest`.

use crate::world_doc::UnifiedScene;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Maximum ticks permitted in a single headless playtest run.
pub const MAX_PLAYTEST_TICKS: u32 = 100_000;

/// Win/lose/in-progress outcome of a playtest simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestOutcome {
    Playing,
    Won,
    Lost,
}

impl PlaytestOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Won => "won",
            Self::Lost => "lost",
        }
    }
}

/// Comparison operator for `health` assertions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
}

impl HealthOp {
    pub fn evaluate(self, actual: f32, expected: f32) -> bool {
        let eps = 1e-3;
        match self {
            Self::Eq => (actual - expected).abs() <= eps,
            Self::Ne => (actual - expected).abs() > eps,
            Self::Gt => actual > expected,
            Self::Gte => actual >= expected - eps,
            Self::Lt => actual < expected,
            Self::Lte => actual <= expected + eps,
        }
    }
}

/// Scripted input active during `[start_tick, end_tick)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputTimelineEntry {
    pub start_tick: u32,
    pub end_tick: u32,
    #[serde(default)]
    pub keys: Vec<String>,
    /// Optional `[right, forward]` movement axis in `[-1, 1]` (`forward > 0` moves along `-Z` when `yaw_deg == 0`).
    #[serde(default)]
    pub move_axis: Option<[f32; 2]>,
    #[serde(default)]
    pub yaw_deg: Option<f32>,
    #[serde(default)]
    pub jump: bool,
    /// Optional deterministic damage `(entity_name_or_id, amount)` applied once on `start_tick`.
    #[serde(default)]
    pub damage_target: Option<(String, f32)>,
    /// Optional deterministic heal `(entity_name_or_id, amount)` applied once on `start_tick`.
    #[serde(default)]
    pub heal_target: Option<(String, f32)>,
    /// Optional custom event name emitted once on `start_tick`.
    #[serde(default)]
    pub emit_event: Option<String>,
}

/// Assertion evaluated at the end of a playtest run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PlaytestAssertion {
    EntityExists {
        entity: String,
        #[serde(default = "default_true")]
        expected: bool,
    },
    PositionInBounds {
        entity: String,
        min: [f32; 3],
        max: [f32; 3],
    },
    Health {
        entity: String,
        op: HealthOp,
        value: f32,
    },
    EventFired {
        event: String,
        #[serde(default = "default_true")]
        expected: bool,
        #[serde(default)]
        min_count: Option<u32>,
    },
    Outcome {
        expected: PlaytestOutcome,
    },
}

fn default_true() -> bool {
    true
}

/// Result of evaluating a single [`PlaytestAssertion`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AssertionResult {
    pub index: usize,
    pub kind: String,
    pub passed: bool,
    pub expected: String,
    pub actual: String,
    pub detail: String,
}

/// Deterministic simulation entity materialized from a [`UnifiedScene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SimEntity {
    pub id: u64,
    pub name: String,
    pub tags: BTreeSet<String>,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub yaw_rad: f32,
    pub half_extents: [f32; 3],
    pub health: f32,
    pub max_health: f32,
    pub alive: bool,
    pub is_solid: bool,
    pub is_player: bool,
    pub is_goal: bool,
    pub is_hazard: bool,
    pub is_pickup: bool,
    pub is_trigger: bool,
    pub collected: bool,
}

/// Event emitted during a fixed tick.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimEvent {
    pub tick: u32,
    pub name: String,
    pub entity: Option<String>,
    pub detail: String,
}

/// Configuration for a headless playtest run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaytestConfig {
    pub scene_label: String,
    pub ticks: u32,
    pub dt: f32,
    pub seed: u64,
    #[serde(default)]
    pub player: Option<String>,
    #[serde(default = "default_goal_radius")]
    pub goal_radius: f32,
    #[serde(default = "default_player_speed")]
    pub player_speed: f32,
    #[serde(default = "default_gravity")]
    pub gravity: f32,
    #[serde(default = "default_fall_kill_y")]
    pub fall_kill_y: f32,
    #[serde(default)]
    pub inputs: Vec<InputTimelineEntry>,
    #[serde(default)]
    pub assertions: Vec<PlaytestAssertion>,
}

fn default_goal_radius() -> f32 {
    1.5
}

fn default_player_speed() -> f32 {
    8.0
}

fn default_gravity() -> f32 {
    -9.81
}

fn default_fall_kill_y() -> f32 {
    -20.0
}

/// Measured per-tick CPU step timing statistics (milliseconds).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameTimeStats {
    pub ticks_measured: u32,
    pub min_ms: f64,
    pub mean_ms: f64,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
    pub total_ms: f64,
}

/// Measured simulation and process memory statistics (bytes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryStats {
    pub sim_state_bytes: u64,
    pub entity_count: usize,
    pub event_count: usize,
    pub tick_hash_bytes: u64,
    pub process_working_set_bytes: u64,
}

/// Serializable playtest recording consumed by [`replay_playtest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaytestRecording {
    pub format_version: u32,
    pub config: PlaytestConfig,
    pub initial_entities: Vec<SimEntity>,
    pub world_hash: String,
    pub tick_hashes: Vec<String>,
}

/// Full report returned by [`run_playtest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaytestReport {
    pub passed: bool,
    pub scene: String,
    pub ticks: u32,
    pub dt: f32,
    pub seed: u64,
    pub outcome: PlaytestOutcome,
    pub world_hash: String,
    pub assertions: Vec<AssertionResult>,
    pub events: Vec<SimEvent>,
    pub final_entities: Vec<SimEntity>,
    pub frame_time_stats: FrameTimeStats,
    pub memory_stats: MemoryStats,
    pub recording: PlaytestRecording,
}

/// Report returned by [`replay_playtest`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplayReport {
    pub matched: bool,
    pub diverged_tick: Option<u32>,
    pub expected_tick_hash: Option<String>,
    pub actual_tick_hash: Option<String>,
    pub expected_world_hash: String,
    pub actual_world_hash: String,
    pub ticks_verified: u32,
    pub total_ticks: u32,
    pub frame_time_stats: FrameTimeStats,
    pub detail: String,
}

/// Extract deterministic initial [`SimEntity`] records from a [`UnifiedScene`].
pub fn extract_sim_entities(scene: &UnifiedScene, player_override: Option<&str>) -> Vec<SimEntity> {
    let mut scene_copy = scene.clone();
    scene_copy.propagate_transforms();

    let mut out = Vec::new();
    for ent in scene_copy.entities.values() {
        let is_root = ent.parent.is_none()
            && ent.name.eq_ignore_ascii_case("World")
            && ent.mesh.is_none()
            && ent.physics.is_none();
        if is_root {
            continue;
        }
        let m = Mat4::from_cols_array_2d(&ent.world_matrix);
        let (scale, rot, pos) = m.to_scale_rotation_translation();
        let (yaw_rad, _, _) = rot.to_euler(glam::EulerRot::YXZ);

        let low_tags: BTreeSet<String> = ent
            .tags
            .iter()
            .map(|t| t.trim().to_ascii_lowercase())
            .collect();
        let low_name = ent.name.to_ascii_lowercase();

        let is_player = match player_override {
            Some(target) => {
                ent.name.eq_ignore_ascii_case(target) || ent.id.0.to_string() == target
            }
            None => low_tags.contains("player") || low_name == "player" || low_name == "player_start",
        };
        let is_goal = low_tags.contains("goal") || low_name.contains("goal");
        let is_hazard = low_tags.contains("hazard")
            || low_tags.contains("enemy")
            || low_tags.contains("damage")
            || low_tags.contains("trap");
        let is_pickup = low_tags.contains("pickup")
            || low_tags.contains("medkit")
            || low_tags.contains("health");
        let is_trigger = low_tags.contains("trigger")
            || low_tags.contains("zone")
            || ent.physics.as_ref().is_some_and(|p| p.is_trigger);

        let is_floor = low_tags.contains("floor")
            || low_tags.contains("ground")
            || low_tags.contains("terrain")
            || low_name.contains("floor")
            || low_name.contains("ground");

        let is_passable_arch = low_tags.contains("arch")
            || low_tags.contains("doorway")
            || low_name == "gate";
        let static_physics_solid = ent.physics.as_ref().is_some_and(|p| {
            !p.is_trigger && p.body_type.eq_ignore_ascii_case("static")
        });
        let solid_tag = low_tags.contains("solid")
            || low_tags.contains("wall")
            || low_tags.contains("obstacle")
            || low_tags.contains("blocker")
            || low_tags.contains("barrier")
            || low_tags.contains("pillar")
            || low_tags.contains("prop_solid");
        let is_solid = !is_player
            && !is_goal
            && !is_hazard
            && !is_pickup
            && !is_trigger
            && !is_floor
            && (solid_tag || (static_physics_solid && !is_passable_arch));

        let half_extents = if let Some(phys) = &ent.physics {
            [
                (phys.half_extents[0].abs() * scale.x.abs()).max(0.1),
                (phys.half_extents[1].abs() * scale.y.abs()).max(0.1),
                (phys.half_extents[2].abs() * scale.z.abs()).max(0.1),
            ]
        } else if let Some(mesh) = &ent.mesh {
            let hx = ((mesh.bounds_max[0] - mesh.bounds_min[0]).abs() * 0.5 * scale.x.abs()).max(0.25);
            let hy = ((mesh.bounds_max[1] - mesh.bounds_min[1]).abs() * 0.5 * scale.y.abs()).max(0.25);
            let hz = ((mesh.bounds_max[2] - mesh.bounds_min[2]).abs() * 0.5 * scale.z.abs()).max(0.25);
            [hx, hy, hz]
        } else {
            let hx = (0.5 * scale.x.abs()).max(0.25);
            let hy = (0.5 * scale.y.abs()).max(0.25);
            let hz = (0.5 * scale.z.abs()).max(0.25);
            [hx, hy, hz]
        };

        // Player uses a standard humanoid half-extent for clean corridor/obstacle collision.
        let half_extents = if is_player {
            [0.35, 0.9, 0.35]
        } else {
            half_extents
        };

        out.push(SimEntity {
            id: ent.id.0,
            name: ent.name.clone(),
            tags: ent.tags.clone(),
            position: pos.to_array(),
            velocity: [0.0, 0.0, 0.0],
            yaw_rad,
            half_extents,
            health: 100.0,
            max_health: 100.0,
            alive: true,
            is_solid,
            is_player,
            is_goal,
            is_hazard,
            is_pickup,
            is_trigger,
            collected: false,
        });
    }
    out.sort_by_key(|e| e.id);
    out
}

/// Run a deterministic headless playtest on the given initial entities and config.
pub fn run_playtest(initial_entities: Vec<SimEntity>, config: PlaytestConfig) -> Result<PlaytestReport, String> {
    validate_config(&config)?;
    let (entities_map, events, outcome, tick_hashes, frame_time_stats) =
        execute_simulation(&initial_entities, &config)?;

    let final_entities: Vec<SimEntity> = entities_map.values().cloned().collect();
    let world_hash = tick_hashes
        .last()
        .cloned()
        .unwrap_or_else(|| hash_tick_state(0, config.seed, config.dt, outcome, &entities_map, 0, &[]));

    let assertions = evaluate_assertions(&config.assertions, &entities_map, &events, outcome);
    let passed = assertions.iter().all(|a| a.passed);

    let sim_state_bytes = estimate_sim_bytes(&final_entities, &events);
    let tick_hash_bytes = (tick_hashes.len() as u64) * 64;
    let memory_stats = MemoryStats {
        sim_state_bytes,
        entity_count: final_entities.len(),
        event_count: events.len(),
        tick_hash_bytes,
        process_working_set_bytes: current_process_working_set_bytes(),
    };

    let recording = PlaytestRecording {
        format_version: 1,
        config: config.clone(),
        initial_entities,
        world_hash: world_hash.clone(),
        tick_hashes,
    };

    Ok(PlaytestReport {
        passed,
        scene: config.scene_label,
        ticks: config.ticks,
        dt: config.dt,
        seed: config.seed,
        outcome,
        world_hash,
        assertions,
        events,
        final_entities,
        frame_time_stats,
        memory_stats,
        recording,
    })
}

/// Re-run a recorded playtest and verify every tick hash matches, or report the first diverging tick.
pub fn replay_playtest(
    recording: &PlaytestRecording,
    entities_override: Option<Vec<SimEntity>>,
) -> Result<ReplayReport, String> {
    validate_config(&recording.config)?;
    let start_entities = entities_override
        .as_deref()
        .unwrap_or(&recording.initial_entities);

    let (_entities_map, _events, _outcome, actual_hashes, frame_time_stats) =
        execute_simulation(start_entities, &recording.config)?;

    let total_ticks = recording.config.ticks;
    let actual_world_hash = actual_hashes.last().cloned().unwrap_or_default();

    let compare_len = recording.tick_hashes.len().min(actual_hashes.len());
    for t in 0..compare_len {
        if recording.tick_hashes[t] != actual_hashes[t] {
            return Ok(ReplayReport {
                matched: false,
                diverged_tick: Some(t as u32),
                expected_tick_hash: Some(recording.tick_hashes[t].clone()),
                actual_tick_hash: Some(actual_hashes[t].clone()),
                expected_world_hash: recording.world_hash.clone(),
                actual_world_hash,
                ticks_verified: t as u32,
                total_ticks,
                frame_time_stats,
                detail: format!(
                    "replay diverged at tick {t}: expected hash {}, got {}",
                    recording.tick_hashes[t], actual_hashes[t]
                ),
            });
        }
    }

    if recording.tick_hashes.len() != actual_hashes.len() {
        let div = compare_len as u32;
        return Ok(ReplayReport {
            matched: false,
            diverged_tick: Some(div),
            expected_tick_hash: recording.tick_hashes.get(compare_len).cloned(),
            actual_tick_hash: actual_hashes.get(compare_len).cloned(),
            expected_world_hash: recording.world_hash.clone(),
            actual_world_hash,
            ticks_verified: div,
            total_ticks,
            frame_time_stats,
            detail: format!(
                "tick hash count mismatch: recording has {}, replay produced {}",
                recording.tick_hashes.len(),
                actual_hashes.len()
            ),
        });
    }

    let final_match = actual_world_hash == recording.world_hash;
    Ok(ReplayReport {
        matched: final_match,
        diverged_tick: if final_match {
            None
        } else {
            Some(total_ticks.saturating_sub(1))
        },
        expected_tick_hash: if final_match {
            None
        } else {
            Some(recording.world_hash.clone())
        },
        actual_tick_hash: if final_match {
            None
        } else {
            Some(actual_world_hash.clone())
        },
        expected_world_hash: recording.world_hash.clone(),
        actual_world_hash,
        ticks_verified: total_ticks,
        total_ticks,
        frame_time_stats,
        detail: if final_match {
            format!("all {total_ticks} ticks matched recorded hashes")
        } else {
            "final world_hash mismatch".to_string()
        },
    })
}

fn validate_config(config: &PlaytestConfig) -> Result<(), String> {
    if config.ticks == 0 || config.ticks > MAX_PLAYTEST_TICKS {
        return Err(format!(
            "ticks must be in 1..={MAX_PLAYTEST_TICKS}, got {}",
            config.ticks
        ));
    }
    if !config.dt.is_finite() || config.dt <= 0.0 || config.dt > 0.5 {
        return Err(format!("dt must be finite and in (0.0, 0.5], got {}", config.dt));
    }
    if !config.goal_radius.is_finite() || config.goal_radius <= 0.0 {
        return Err(format!("goal_radius must be > 0, got {}", config.goal_radius));
    }
    if !config.player_speed.is_finite() || config.player_speed < 0.0 {
        return Err(format!("player_speed must be >= 0, got {}", config.player_speed));
    }
    Ok(())
}

type SimRunOutput = (
    BTreeMap<u64, SimEntity>,
    Vec<SimEvent>,
    PlaytestOutcome,
    Vec<String>,
    FrameTimeStats,
);

fn execute_simulation(
    initial_entities: &[SimEntity],
    config: &PlaytestConfig,
) -> Result<SimRunOutput, String> {
    let mut entities: BTreeMap<u64, SimEntity> = BTreeMap::new();
    for e in initial_entities {
        entities.insert(e.id, e.clone());
    }

    let player_id = resolve_player_id(&entities, config.player.as_deref());
    let mut events: Vec<SimEvent> = Vec::new();
    let mut outcome = PlaytestOutcome::Playing;
    let mut tick_hashes: Vec<String> = Vec::with_capacity(config.ticks as usize);
    let mut tick_times_ms: Vec<f64> = Vec::with_capacity(config.ticks as usize);
    let mut active_triggers: BTreeSet<u64> = BTreeSet::new();
    let mut active_collisions: BTreeSet<u64> = BTreeSet::new();

    let total_t0 = Instant::now();

    for tick in 0..config.ticks {
        let step_t0 = Instant::now();
        let tick_event_start = events.len();

        // 1. Gather deterministic active inputs for this tick.
        let mut keys: BTreeSet<&str> = BTreeSet::new();
        let mut axis = [0.0f32; 2];
        let mut has_axis = false;
        let mut yaw_override: Option<f32> = None;
        let mut want_jump = false;
        let mut tick_damages: Vec<(String, f32)> = Vec::new();
        let mut tick_heals: Vec<(String, f32)> = Vec::new();
        let mut tick_custom_events: Vec<String> = Vec::new();

        for entry in &config.inputs {
            if tick >= entry.start_tick && tick < entry.end_tick {
                for k in &entry.keys {
                    keys.insert(k.as_str());
                }
                if let Some(a) = entry.move_axis {
                    axis[0] += a[0].clamp(-1.0, 1.0);
                    axis[1] += a[1].clamp(-1.0, 1.0);
                    has_axis = true;
                }
                if let Some(deg) = entry.yaw_deg {
                    if deg.is_finite() {
                        yaw_override = Some(deg.to_radians());
                    }
                }
                if entry.jump {
                    want_jump = true;
                }
            }
            if tick == entry.start_tick {
                if let Some((target, amount)) = &entry.damage_target {
                    if amount.is_finite() && *amount > 0.0 {
                        tick_damages.push((target.clone(), *amount));
                    }
                }
                if let Some((target, amount)) = &entry.heal_target {
                    if amount.is_finite() && *amount > 0.0 {
                        tick_heals.push((target.clone(), *amount));
                    }
                }
                if let Some(ev) = &entry.emit_event {
                    if !ev.trim().is_empty() {
                        tick_custom_events.push(ev.trim().to_string());
                    }
                }
            }
        }

        // 2. Step player controller + deterministic solid AABB collision resolution.
        if let Some(pid) = player_id {
            let player_alive = entities.get(&pid).is_some_and(|p| p.alive);
            if player_alive && outcome == PlaytestOutcome::Playing {
                // Collect solid obstacles in deterministic EntityId order.
                let solids: Vec<(u64, String, [f32; 3], [f32; 3])> = entities
                    .values()
                    .filter(|e| e.id != pid && e.is_solid)
                    .map(|e| (e.id, e.name.clone(), e.position, e.half_extents))
                    .collect();

                let mut new_collisions: BTreeSet<u64> = BTreeSet::new();
                if let Some(player) = entities.get_mut(&pid) {
                    if let Some(y_rad) = yaw_override {
                        player.yaw_rad = y_rad;
                    }
                    let yaw = player.yaw_rad;
                    let fx = -yaw.sin();
                    let fz = -yaw.cos();
                    let rx = yaw.cos();
                    let rz = -yaw.sin();

                    let mut move_x = 0.0f32;
                    let mut move_z = 0.0f32;
                    if keys.contains("KeyW") || keys.contains("W") || keys.contains("Up") {
                        move_x += fx;
                        move_z += fz;
                    }
                    if keys.contains("KeyS") || keys.contains("S") || keys.contains("Down") {
                        move_x -= fx;
                        move_z -= fz;
                    }
                    if keys.contains("KeyD") || keys.contains("D") || keys.contains("Right") {
                        move_x += rx;
                        move_z += rz;
                    }
                    if keys.contains("KeyA") || keys.contains("A") || keys.contains("Left") {
                        move_x -= rx;
                        move_z -= rz;
                    }
                    if has_axis {
                        move_x += rx * axis[0] + fx * axis[1];
                        move_z += rz * axis[0] + fz * axis[1];
                    }

                    let sprint = if keys.contains("ShiftLeft") || keys.contains("ShiftRight") {
                        1.6
                    } else {
                        1.0
                    };
                    let horiz_len = (move_x * move_x + move_z * move_z).sqrt();
                    if horiz_len > 1e-6 {
                        let nx = move_x / horiz_len;
                        let nz = move_z / horiz_len;
                        player.velocity[0] = nx * config.player_speed * sprint;
                        player.velocity[2] = nz * config.player_speed * sprint;
                    } else {
                        player.velocity[0] = 0.0;
                        player.velocity[2] = 0.0;
                    }

                    let grounded = player.position[1] <= 1e-4;
                    if (want_jump || keys.contains("Space")) && grounded {
                        player.velocity[1] = 6.0;
                    }
                    player.velocity[1] += config.gravity * config.dt;

                    player.position[0] += player.velocity[0] * config.dt;
                    player.position[1] += player.velocity[1] * config.dt;
                    player.position[2] += player.velocity[2] * config.dt;

                    if player.position[1] < 0.0 {
                        player.position[1] = 0.0;
                        if player.velocity[1] < 0.0 {
                            player.velocity[1] = 0.0;
                        }
                    }

                    // Resolve solid AABB overlaps along minimum horizontal penetration axis.
                    let ph = player.half_extents;
                    for (oid, oname, opos, oh) in &solids {
                        let dx = player.position[0] - opos[0];
                        let dz = player.position[2] - opos[2];
                        let overlap_x = (ph[0] + oh[0]) - dx.abs();
                        let overlap_z = (ph[2] + oh[2]) - dz.abs();
                        let py_center = player.position[1] + ph[1];
                        let overlap_y = (ph[1] + oh[1]) - (py_center - opos[1]).abs();
                        if overlap_x > 0.0 && overlap_z > 0.0 && overlap_y > 0.0 {
                            if overlap_x < overlap_z {
                                let sign = if dx >= 0.0 { 1.0 } else { -1.0 };
                                player.position[0] += sign * overlap_x;
                                player.velocity[0] = 0.0;
                            } else {
                                let sign = if dz >= 0.0 { 1.0 } else { -1.0 };
                                player.position[2] += sign * overlap_z;
                                player.velocity[2] = 0.0;
                            }
                            new_collisions.insert(*oid);
                            if !active_collisions.contains(oid) {
                                events.push(SimEvent {
                                    tick,
                                    name: "collision".to_string(),
                                    entity: Some(oname.clone()),
                                    detail: format!("player collided with solid '{oname}'"),
                                });
                                events.push(SimEvent {
                                    tick,
                                    name: format!("collision:{oname}"),
                                    entity: Some(oname.clone()),
                                    detail: format!("player collided with solid '{oname}'"),
                                });
                            }
                        }
                    }
                }
                active_collisions = new_collisions;
            }
        }

        // 3. Apply explicit timeline damage/heal/custom events.
        for (target, amount) in tick_damages {
            if let Some(eid) = find_entity_id(&entities, &target) {
                if let Some(ent) = entities.get_mut(&eid) {
                    if ent.alive {
                        ent.health = (ent.health - amount).max(0.0);
                        let ename = ent.name.clone();
                        let hp = ent.health;
                        events.push(SimEvent {
                            tick,
                            name: "entity_damaged".to_string(),
                            entity: Some(ename.clone()),
                            detail: format!("{ename} took {amount:.2} damage (hp={hp:.2})"),
                        });
                        if ent.health <= 0.0 {
                            ent.alive = false;
                            events.push(SimEvent {
                                tick,
                                name: "entity_died".to_string(),
                                entity: Some(ename.clone()),
                                detail: format!("{ename} died"),
                            });
                            if Some(eid) == player_id && outcome == PlaytestOutcome::Playing {
                                outcome = PlaytestOutcome::Lost;
                                events.push(SimEvent {
                                    tick,
                                    name: "lose".to_string(),
                                    entity: Some(ename),
                                    detail: "player health reached 0".to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
        for (target, amount) in tick_heals {
            if let Some(eid) = find_entity_id(&entities, &target) {
                if let Some(ent) = entities.get_mut(&eid) {
                    if ent.alive {
                        ent.health = (ent.health + amount).min(ent.max_health);
                        let ename = ent.name.clone();
                        let hp = ent.health;
                        events.push(SimEvent {
                            tick,
                            name: "entity_healed".to_string(),
                            entity: Some(ename.clone()),
                            detail: format!("{ename} healed {amount:.2} (hp={hp:.2})"),
                        });
                    }
                }
            }
        }
        for ev_name in tick_custom_events {
            events.push(SimEvent {
                tick,
                name: ev_name.clone(),
                entity: None,
                detail: format!("timeline emitted '{ev_name}'"),
            });
        }

        // 4. Evaluate spatial interactions (hazards, pickups, triggers, goals, fall-kill).
        if let Some(pid) = player_id {
            if let Some(player_snap) = entities.get(&pid).cloned() {
                let ppos = Vec3::from_array(player_snap.position);

                if player_snap.alive && player_snap.position[1] < config.fall_kill_y {
                    if let Some(p) = entities.get_mut(&pid) {
                        p.health = 0.0;
                        p.alive = false;
                    }
                    events.push(SimEvent {
                        tick,
                        name: "entity_died".to_string(),
                        entity: Some(player_snap.name.clone()),
                        detail: "fell below fall_kill_y".to_string(),
                    });
                    if outcome == PlaytestOutcome::Playing {
                        outcome = PlaytestOutcome::Lost;
                        events.push(SimEvent {
                            tick,
                            name: "lose".to_string(),
                            entity: Some(player_snap.name.clone()),
                            detail: "player fell out of world".to_string(),
                        });
                    }
                }

                // Hazards
                let hazard_hits: Vec<(u64, String)> = entities
                    .values()
                    .filter(|e| e.id != pid && e.is_hazard)
                    .filter(|e| {
                        let d = Vec3::from_array(e.position).distance(ppos);
                        let r = e.half_extents[0].max(e.half_extents[2]) + player_snap.half_extents[0];
                        d <= r + 0.25
                    })
                    .map(|e| (e.id, e.name.clone()))
                    .collect();
                for (_hid, hname) in hazard_hits {
                    let dmg = 30.0 * config.dt;
                    if let Some(p) = entities.get_mut(&pid) {
                        if p.alive {
                            p.health = (p.health - dmg).max(0.0);
                            let hp = p.health;
                            let pname = p.name.clone();
                            events.push(SimEvent {
                                tick,
                                name: "entity_damaged".to_string(),
                                entity: Some(pname.clone()),
                                detail: format!("hazard '{hname}' dealt {dmg:.2} (hp={hp:.2})"),
                            });
                            if p.health <= 0.0 {
                                p.alive = false;
                                events.push(SimEvent {
                                    tick,
                                    name: "entity_died".to_string(),
                                    entity: Some(pname.clone()),
                                    detail: format!("killed by hazard '{hname}'"),
                                });
                                if outcome == PlaytestOutcome::Playing {
                                    outcome = PlaytestOutcome::Lost;
                                    events.push(SimEvent {
                                        tick,
                                        name: "lose".to_string(),
                                        entity: Some(pname),
                                        detail: format!("player killed by '{hname}'"),
                                    });
                                }
                            }
                        }
                    }
                }

                // Pickups
                let pickup_hits: Vec<(u64, String)> = entities
                    .values()
                    .filter(|e| e.id != pid && e.is_pickup && !e.collected)
                    .filter(|e| {
                        let d = Vec3::from_array(e.position).distance(ppos);
                        let r = e.half_extents[0].max(e.half_extents[2]) + player_snap.half_extents[0];
                        d <= r + 0.5
                    })
                    .map(|e| (e.id, e.name.clone()))
                    .collect();
                for (pk_id, pk_name) in pickup_hits {
                    if let Some(pk) = entities.get_mut(&pk_id) {
                        pk.collected = true;
                    }
                    if let Some(p) = entities.get_mut(&pid) {
                        if p.alive {
                            p.health = (p.health + 25.0).min(p.max_health);
                        }
                    }
                    events.push(SimEvent {
                        tick,
                        name: "pickup_collected".to_string(),
                        entity: Some(pk_name.clone()),
                        detail: format!("collected pickup '{pk_name}'"),
                    });
                    events.push(SimEvent {
                        tick,
                        name: format!("pickup_collected:{pk_name}"),
                        entity: Some(pk_name),
                        detail: "pickup collected".to_string(),
                    });
                }

                // Triggers
                let mut now_triggers = BTreeSet::new();
                for e in entities.values().filter(|e| e.id != pid && e.is_trigger) {
                    let d = Vec3::from_array(e.position).distance(ppos);
                    let r = e.half_extents[0].max(e.half_extents[2]) + player_snap.half_extents[0];
                    if d <= r + 0.25 {
                        now_triggers.insert(e.id);
                        if !active_triggers.contains(&e.id) {
                            events.push(SimEvent {
                                tick,
                                name: "trigger_entered".to_string(),
                                entity: Some(e.name.clone()),
                                detail: format!("entered trigger '{}'", e.name),
                            });
                            events.push(SimEvent {
                                tick,
                                name: format!("trigger_entered:{}", e.name),
                                entity: Some(e.name.clone()),
                                detail: "trigger entered".to_string(),
                            });
                        }
                    }
                }
                active_triggers = now_triggers;

                // Goal check
                if outcome == PlaytestOutcome::Playing
                    && entities.get(&pid).is_some_and(|p| p.alive)
                {
                    let cur_ppos = Vec3::from_array(entities[&pid].position);
                    let goal_hit = entities.values().find(|e| {
                        if !e.is_goal || e.id == pid {
                            return false;
                        }
                        let gpos = Vec3::from_array(e.position);
                        let dx = cur_ppos.x - gpos.x;
                        let dz = cur_ppos.z - gpos.z;
                        let dy = (cur_ppos.y - gpos.y).abs();
                        let dist_xz = (dx * dx + dz * dz).sqrt();
                        dist_xz <= config.goal_radius && dy <= (config.goal_radius + 1.5)
                    });
                    if let Some(goal) = goal_hit {
                        let gname = goal.name.clone();
                        outcome = PlaytestOutcome::Won;
                        events.push(SimEvent {
                            tick,
                            name: "goal_reached".to_string(),
                            entity: Some(gname.clone()),
                            detail: format!("player reached goal '{gname}'"),
                        });
                        events.push(SimEvent {
                            tick,
                            name: "win".to_string(),
                            entity: Some(gname),
                            detail: "playtest win condition reached".to_string(),
                        });
                    }
                }
            }
        }

        // 5. Canonical SHA-256 tick hash (deterministic, zero wall-clock inputs).
        let tick_hash = hash_tick_state(
            tick,
            config.seed,
            config.dt,
            outcome,
            &entities,
            events.len(),
            &events[tick_event_start..],
        );
        tick_hashes.push(tick_hash);

        tick_times_ms.push(step_t0.elapsed().as_secs_f64() * 1000.0);
    }

    let total_ms = total_t0.elapsed().as_secs_f64() * 1000.0;
    let frame_time_stats = compute_frame_time_stats(&mut tick_times_ms, total_ms);
    Ok((entities, events, outcome, tick_hashes, frame_time_stats))
}

fn resolve_player_id(entities: &BTreeMap<u64, SimEntity>, override_name: Option<&str>) -> Option<u64> {
    if let Some(target) = override_name {
        if let Some(id) = find_entity_id(entities, target) {
            return Some(id);
        }
    }
    entities
        .values()
        .find(|e| e.is_player)
        .map(|e| e.id)
}

fn find_entity_id(entities: &BTreeMap<u64, SimEntity>, name_or_id: &str) -> Option<u64> {
    if let Ok(id) = name_or_id.parse::<u64>() {
        if entities.contains_key(&id) {
            return Some(id);
        }
    }
    entities
        .values()
        .find(|e| e.name.eq_ignore_ascii_case(name_or_id))
        .map(|e| e.id)
}

fn canonical_f32_bits(v: f32) -> [u8; 4] {
    let normalized = if v == 0.0 { 0.0f32 } else { v };
    normalized.to_le_bytes()
}

fn hash_tick_state(
    tick: u32,
    seed: u64,
    dt: f32,
    outcome: PlaytestOutcome,
    entities: &BTreeMap<u64, SimEntity>,
    total_events: usize,
    tick_events: &[SimEvent],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aether.playtest.v1:");
    hasher.update(tick.to_le_bytes());
    hasher.update(seed.to_le_bytes());
    hasher.update(canonical_f32_bits(dt));
    hasher.update(outcome.as_str().as_bytes());
    hasher.update((entities.len() as u64).to_le_bytes());
    for e in entities.values() {
        hasher.update(e.id.to_le_bytes());
        hasher.update((e.name.len() as u32).to_le_bytes());
        hasher.update(e.name.as_bytes());
        for f in e
            .position
            .iter()
            .chain(e.velocity.iter())
            .chain(std::iter::once(&e.yaw_rad))
            .chain(std::iter::once(&e.health))
        {
            hasher.update(canonical_f32_bits(*f));
        }
        hasher.update([u8::from(e.alive), u8::from(e.collected), u8::from(e.is_solid)]);
    }
    hasher.update((total_events as u64).to_le_bytes());
    for ev in tick_events {
        hasher.update(ev.tick.to_le_bytes());
        hasher.update((ev.name.len() as u32).to_le_bytes());
        hasher.update(ev.name.as_bytes());
        if let Some(ent) = &ev.entity {
            hasher.update(ent.as_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn evaluate_assertions(
    assertions: &[PlaytestAssertion],
    entities: &BTreeMap<u64, SimEntity>,
    events: &[SimEvent],
    outcome: PlaytestOutcome,
) -> Vec<AssertionResult> {
    let mut results = Vec::with_capacity(assertions.len());
    for (index, assertion) in assertions.iter().enumerate() {
        let res = match assertion {
            PlaytestAssertion::EntityExists { entity, expected } => {
                let exists = find_entity_id(entities, entity).is_some();
                let passed = exists == *expected;
                AssertionResult {
                    index,
                    kind: "entity_exists".to_string(),
                    passed,
                    expected: format!("exists={expected} for '{entity}'"),
                    actual: format!("exists={exists}"),
                    detail: if passed {
                        format!("entity '{entity}' existence matched ({exists})")
                    } else {
                        format!("entity '{entity}' expected exists={expected}, got {exists}")
                    },
                }
            }
            PlaytestAssertion::PositionInBounds { entity, min, max } => {
                match find_entity_id(entities, entity).and_then(|id| entities.get(&id)) {
                    Some(ent) => {
                        let p = ent.position;
                        let in_x = p[0] >= min[0] && p[0] <= max[0];
                        let in_y = p[1] >= min[1] && p[1] <= max[1];
                        let in_z = p[2] >= min[2] && p[2] <= max[2];
                        let passed = in_x && in_y && in_z;
                        AssertionResult {
                            index,
                            kind: "position_in_bounds".to_string(),
                            passed,
                            expected: format!("min={min:?}, max={max:?}"),
                            actual: format!("[{:.3}, {:.3}, {:.3}]", p[0], p[1], p[2]),
                            detail: if passed {
                                format!("'{entity}' is within bounds")
                            } else {
                                format!(
                                    "'{entity}' at [{:.3}, {:.3}, {:.3}] is outside min={min:?}..max={max:?}",
                                    p[0], p[1], p[2]
                                )
                            },
                        }
                    }
                    None => AssertionResult {
                        index,
                        kind: "position_in_bounds".to_string(),
                        passed: false,
                        expected: format!("entity '{entity}' within min={min:?}..max={max:?}"),
                        actual: "entity not found".to_string(),
                        detail: format!("entity '{entity}' does not exist in scene"),
                    },
                }
            }
            PlaytestAssertion::Health { entity, op, value } => {
                match find_entity_id(entities, entity).and_then(|id| entities.get(&id)) {
                    Some(ent) => {
                        let passed = op.evaluate(ent.health, *value);
                        AssertionResult {
                            index,
                            kind: "health".to_string(),
                            passed,
                            expected: format!("{op:?} {value}"),
                            actual: format!("{:.3}", ent.health),
                            detail: if passed {
                                format!("'{entity}' health {:.2} satisfied {op:?} {value}", ent.health)
                            } else {
                                format!("'{entity}' health {:.2} failed {op:?} {value}", ent.health)
                            },
                        }
                    }
                    None => AssertionResult {
                        index,
                        kind: "health".to_string(),
                        passed: false,
                        expected: format!("'{entity}' health {op:?} {value}"),
                        actual: "entity not found".to_string(),
                        detail: format!("entity '{entity}' does not exist in scene"),
                    },
                }
            }
            PlaytestAssertion::EventFired {
                event,
                expected,
                min_count,
            } => {
                let count = events
                    .iter()
                    .filter(|e| e.name.eq_ignore_ascii_case(event))
                    .count() as u32;
                let required_min = min_count.unwrap_or(1);
                let passed = if *expected {
                    count >= required_min
                } else {
                    count == 0
                };
                AssertionResult {
                    index,
                    kind: "event_fired".to_string(),
                    passed,
                    expected: if *expected {
                        format!("event '{event}' count >= {required_min}")
                    } else {
                        format!("event '{event}' not fired (count == 0)")
                    },
                    actual: format!("count={count}"),
                    detail: if passed {
                        format!("event '{event}' count={count} matched expectation")
                    } else {
                        format!("event '{event}' count={count} failed expectation (expected={expected}, min={required_min})")
                    },
                }
            }
            PlaytestAssertion::Outcome { expected } => {
                let passed = outcome == *expected;
                AssertionResult {
                    index,
                    kind: "outcome".to_string(),
                    passed,
                    expected: expected.as_str().to_string(),
                    actual: outcome.as_str().to_string(),
                    detail: if passed {
                        format!("outcome matched '{}'", outcome.as_str())
                    } else {
                        format!(
                            "expected outcome '{}', got '{}'",
                            expected.as_str(),
                            outcome.as_str()
                        )
                    },
                }
            }
        };
        results.push(res);
    }
    results
}

fn compute_frame_time_stats(samples: &mut [f64], total_ms: f64) -> FrameTimeStats {
    if samples.is_empty() {
        return FrameTimeStats {
            ticks_measured: 0,
            min_ms: 0.0,
            mean_ms: 0.0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            max_ms: 0.0,
            total_ms,
        };
    }
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let sum: f64 = samples.iter().sum();
    let p50 = samples[n / 2];
    let p95 = samples[((n as f64) * 0.95).floor().min((n - 1) as f64) as usize];
    FrameTimeStats {
        ticks_measured: n as u32,
        min_ms: samples[0],
        mean_ms: sum / (n as f64),
        p50_ms: p50,
        p95_ms: p95,
        max_ms: samples[n - 1],
        total_ms,
    }
}

fn estimate_sim_bytes(entities: &[SimEntity], events: &[SimEvent]) -> u64 {
    let ent_bytes: usize = entities
        .iter()
        .map(|e| {
            std::mem::size_of::<SimEntity>()
                + e.name.len()
                + e.tags.iter().map(String::len).sum::<usize>()
        })
        .sum();
    let ev_bytes: usize = events
        .iter()
        .map(|ev| {
            std::mem::size_of::<SimEvent>()
                + ev.name.len()
                + ev.detail.len()
                + ev.entity.as_ref().map_or(0, String::len)
        })
        .sum();
    (ent_bytes + ev_bytes) as u64
}

#[cfg(windows)]
fn current_process_working_set_bytes() -> u64 {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn K32GetProcessMemoryInfo(
            process: *mut core::ffi::c_void,
            ppsmem_counters: *mut ProcessMemoryCounters,
            cb: u32,
        ) -> i32;
    }

    let mut counters = ProcessMemoryCounters {
        cb: std::mem::size_of::<ProcessMemoryCounters>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb)
    };
    if ok != 0 {
        counters.working_set_size as u64
    } else {
        0
    }
}

#[cfg(not(windows))]
fn current_process_working_set_bytes() -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world_doc::{MeshRef, Transform};

    fn make_arena_scene(with_goal: bool, with_blocker: bool, with_hazard: bool) -> UnifiedScene {
        let mut scene = UnifiedScene::new("test_arena");
        let p = scene.spawn("player_start");
        if let Some(e) = scene.get_mut(p) {
            e.transform = Transform {
                translation: [0.0, 0.0, 10.0],
                ..Default::default()
            };
            e.tags.insert("player".into());
            e.mesh = Some(MeshRef::default());
        }
        if with_goal {
            let g = scene.spawn("goal_orb");
            if let Some(e) = scene.get_mut(g) {
                e.transform = Transform {
                    translation: [0.0, 1.0, -8.0],
                    ..Default::default()
                };
                e.tags.insert("goal".into());
                e.mesh = Some(MeshRef::default());
            }
        }
        if with_blocker {
            let w = scene.spawn("blocker_wall");
            if let Some(e) = scene.get_mut(w) {
                e.transform = Transform {
                    translation: [0.0, 0.5, 2.0],
                    scale: [6.0, 3.0, 1.0],
                    ..Default::default()
                };
                e.tags.insert("wall".into());
                e.tags.insert("solid".into());
                e.mesh = Some(MeshRef::default());
            }
        }
        if with_hazard {
            let h = scene.spawn("lava_pit");
            if let Some(e) = scene.get_mut(h) {
                e.transform = Transform {
                    translation: [0.0, 0.0, 5.0],
                    scale: [3.0, 1.0, 3.0],
                    ..Default::default()
                };
                e.tags.insert("hazard".into());
                e.mesh = Some(MeshRef::default());
            }
        }
        scene.propagate_transforms();
        scene
    }

    fn forward_config(assertions: Vec<PlaytestAssertion>) -> PlaytestConfig {
        PlaytestConfig {
            scene_label: "test_arena".into(),
            ticks: 180,
            dt: 1.0 / 60.0,
            seed: 42,
            player: None,
            goal_radius: 1.5,
            player_speed: 8.0,
            gravity: -9.81,
            fall_kill_y: -20.0,
            inputs: vec![InputTimelineEntry {
                start_tick: 0,
                end_tick: 180,
                keys: vec!["KeyW".into()],
                move_axis: None,
                yaw_deg: Some(0.0),
                jump: false,
                damage_target: None,
                heal_target: None,
                emit_event: None,
            }],
            assertions,
        }
    }

    #[test]
    fn playtest_passes_and_is_deterministic_10x() {
        let scene = make_arena_scene(true, false, false);
        let entities = extract_sim_entities(&scene, None);
        let cfg = forward_config(vec![
            PlaytestAssertion::EntityExists {
                entity: "goal_orb".into(),
                expected: true,
            },
            PlaytestAssertion::PositionInBounds {
                entity: "player_start".into(),
                min: [-2.0, -0.5, -10.0],
                max: [2.0, 2.0, -6.0],
            },
            PlaytestAssertion::Health {
                entity: "player_start".into(),
                op: HealthOp::Eq,
                value: 100.0,
            },
            PlaytestAssertion::EventFired {
                event: "goal_reached".into(),
                expected: true,
                min_count: Some(1),
            },
            PlaytestAssertion::Outcome {
                expected: PlaytestOutcome::Won,
            },
        ]);

        let first = run_playtest(entities.clone(), cfg.clone()).unwrap();
        assert!(first.passed, "assertions: {:?}", first.assertions);
        assert_eq!(first.outcome, PlaytestOutcome::Won);
        assert_eq!(first.world_hash.len(), 64);

        for run_idx in 1..10 {
            let next = run_playtest(entities.clone(), cfg.clone()).unwrap();
            assert_eq!(
                first.world_hash, next.world_hash,
                "run {run_idx} diverged from run 0"
            );
        }
    }

    #[test]
    fn playtest_fails_when_goal_removed_or_path_blocked() {
        let assertions = vec![
            PlaytestAssertion::EntityExists {
                entity: "goal_orb".into(),
                expected: true,
            },
            PlaytestAssertion::EventFired {
                event: "goal_reached".into(),
                expected: true,
                min_count: Some(1),
            },
            PlaytestAssertion::Outcome {
                expected: PlaytestOutcome::Won,
            },
        ];

        // Broken #1: goal removed
        let no_goal = extract_sim_entities(&make_arena_scene(false, false, false), None);
        let r1 = run_playtest(no_goal, forward_config(assertions.clone())).unwrap();
        assert!(!r1.passed);
        assert_eq!(r1.outcome, PlaytestOutcome::Playing);
        assert!(!r1.assertions[0].passed);

        // Broken #2: solid wall blocking path
        let blocked = extract_sim_entities(&make_arena_scene(true, true, false), None);
        let r2 = run_playtest(blocked, forward_config(assertions)).unwrap();
        assert!(!r2.passed);
        assert_eq!(r2.outcome, PlaytestOutcome::Playing);
        assert!(r2.events.iter().any(|e| e.name == "collision"));
        let player = r2.final_entities.iter().find(|e| e.is_player).unwrap();
        assert!(player.position[2] > 2.4, "player should stop before wall at z=2, got {}", player.position[2]);
    }

    #[test]
    fn playtest_hazard_damages_player_and_replay_detects_exact_divergence_tick() {
        let scene = make_arena_scene(true, false, true);
        let entities = extract_sim_entities(&scene, None);
        let cfg = forward_config(vec![
            PlaytestAssertion::Health {
                entity: "player_start".into(),
                op: HealthOp::Lt,
                value: 100.0,
            },
            PlaytestAssertion::EventFired {
                event: "entity_damaged".into(),
                expected: true,
                min_count: Some(1),
            },
        ]);
        let report = run_playtest(entities.clone(), cfg).unwrap();
        assert!(report.passed, "assertions: {:?}", report.assertions);

        // Replay exact match
        let rep_ok = replay_playtest(&report.recording, None).unwrap();
        assert!(rep_ok.matched);
        assert_eq!(rep_ok.diverged_tick, None);
        assert_eq!(rep_ok.ticks_verified, 180);

        // Tamper tick 17 -> replay must report diverged_tick == Some(17)
        let mut tampered = report.recording.clone();
        tampered.tick_hashes[17] = "0".repeat(64);
        let rep_bad = replay_playtest(&tampered, None).unwrap();
        assert!(!rep_bad.matched);
        assert_eq!(rep_bad.diverged_tick, Some(17));
    }
}
