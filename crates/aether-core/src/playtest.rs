//! Headless, deterministic fixed-timestep playtest simulation and replay verification.
//!
//! Uses the **single canonical simulation tick** ([`crate::sim::step_sim_tick`]) shared with
//! `sim_step`:
//! - Real `ParryPhysicsWorld` collision (greybox rooms/doorways, solid boxes/spheres/trimeshes,
//!   real floor/platform support without a hardcoded `y = 0` clamp).
//! - Real script VM (`UnifiedScene::scripts`), `LogicGraph`, and seeded `SimRng`.
//! - Strict validation: refuses empty assertions, empty scenes, unresolved `player` overrides,
//!   missing players, and oversized input timelines (`MAX_PLAYTEST_INPUTS`).
//! - Per-tick SHA-256 world hashes enable exact tick-level divergence detection in [`replay_playtest`].

use crate::physics_parry::ParryPhysicsWorld;
use crate::sim::{
    entity_is_solid, is_root_entity, resolve_player_entity, step_sim_duration, SimInput,
    SimRuntimeState,
};
use crate::world_doc::{
    EntityId, GameVarValue, PhysicsComponentRef, Transform, UnifiedEntity, UnifiedScene,
};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Maximum ticks permitted in a single headless playtest run.
pub const MAX_PLAYTEST_TICKS: u32 = 100_000;

/// Maximum scripted input timeline entries permitted in a single playtest run.
pub const MAX_PLAYTEST_INPUTS: usize = 1024;

/// Win/lose/in-progress outcome of a playtest simulation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaytestOutcome {
    #[default]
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

/// Comparison operator for `health` and `game_var` assertions.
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
    GameVar {
        key: String,
        op: HealthOp,
        value: f32,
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

/// Deterministic simulation entity snapshot materialized from a [`UnifiedScene`].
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_aether: Option<String>,
    pub world_hash: String,
    pub tick_hashes: Vec<String>,
}

/// Full report returned by [`run_playtest`] and [`run_playtest_scene`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaytestReport {
    pub passed: bool,
    pub player_found: bool,
    pub player_id: Option<u64>,
    pub scene: String,
    pub ticks: u32,
    pub dt: f32,
    pub seed: u64,
    pub outcome: PlaytestOutcome,
    pub world_hash: String,
    #[serde(default)]
    pub scene_world_hash: String,
    pub game_vars: BTreeMap<String, GameVarValue>,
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

/// Extract deterministic [`SimEntity`] snapshots from a [`UnifiedScene`].
///
/// Honest metadata extraction:
/// - Goals require the explicit `"goal"` tag (never substring name heuristics).
/// - Solid vs passable comes strictly from collider `is_trigger` and solid tags (never arch name bypasses).
/// - Health / max_health come from `UnifiedEntity::health` / `max_health` when present.
pub fn extract_sim_entities(scene: &UnifiedScene, player_override: Option<&str>) -> Vec<SimEntity> {
    extract_sim_entities_with_runtime(scene, player_override, None)
}

fn extract_sim_entities_with_runtime(
    scene: &UnifiedScene,
    player_override: Option<&str>,
    rt: Option<&SimRuntimeState>,
) -> Vec<SimEntity> {
    let mut scene_copy = scene.clone();
    scene_copy.propagate_transforms();

    let resolved_player = resolve_player_entity(&scene_copy, None, player_override);

    let mut out = Vec::new();
    for ent in scene_copy.entities.values() {
        if is_root_entity(ent) {
            continue;
        }
        let m = Mat4::from_cols_array_2d(&ent.world_matrix);
        let (scale, rot, pos) = m.to_scale_rotation_translation();
        let (yaw_rad, _, _) = rot.to_euler(EulerRot::YXZ);

        let low_tags: BTreeSet<String> = ent
            .tags
            .iter()
            .map(|t| t.trim().to_ascii_lowercase())
            .collect();

        let is_player = resolved_player == Some(ent.id);
        let is_goal = low_tags.contains("goal");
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
        let is_solid = entity_is_solid(ent);

        let half_extents = if is_player {
            [0.35, 0.9, 0.35]
        } else if let Some(phys) = &ent.physics {
            [
                phys.half_extents[0].abs().max(0.05),
                phys.half_extents[1].abs().max(0.05),
                phys.half_extents[2].abs().max(0.05),
            ]
        } else if let Some(mesh) = &ent.mesh {
            [
                ((mesh.bounds_max[0] - mesh.bounds_min[0]).abs() * 0.5 * scale.x.abs()).max(0.2),
                ((mesh.bounds_max[1] - mesh.bounds_min[1]).abs() * 0.5 * scale.y.abs()).max(0.2),
                ((mesh.bounds_max[2] - mesh.bounds_min[2]).abs() * 0.5 * scale.z.abs()).max(0.2),
            ]
        } else {
            [
                (0.5 * scale.x.abs()).max(0.2),
                (0.5 * scale.y.abs()).max(0.2),
                (0.5 * scale.z.abs()).max(0.2),
            ]
        };

        let max_health = ent.max_health.unwrap_or(100.0);
        let health = ent.health.unwrap_or(max_health);
        let velocity = rt
            .and_then(|r| r.velocities.get(&ent.id.0).copied())
            .unwrap_or([0.0, 0.0, 0.0]);
        let collected = rt.is_some_and(|r| r.collected_pickups.contains(&ent.id.0));

        out.push(SimEntity {
            id: ent.id.0,
            name: ent.name.clone(),
            tags: ent.tags.clone(),
            position: pos.to_array(),
            velocity,
            yaw_rad,
            half_extents,
            health,
            max_health,
            alive: ent.visible && health > 0.0,
            is_solid,
            is_player,
            is_goal,
            is_hazard,
            is_pickup,
            is_trigger,
            collected,
        });
    }
    out.sort_by_key(|e| e.id);
    out
}

fn scene_from_sim_entities(entities: &[SimEntity], config: &PlaytestConfig) -> UnifiedScene {
    let mut scene = UnifiedScene::new(&config.scene_label);
    scene.player_speed = config.player_speed;
    scene.ground_plane_y = Some(0.0);
    for se in entities {
        let eid = EntityId(se.id);
        let mut ent = UnifiedEntity::new(eid, se.name.clone());
        ent.transform = Transform::from_trs(
            Vec3::from_array(se.position),
            Quat::from_rotation_y(se.yaw_rad),
            Vec3::ONE,
        );
        ent.visible = se.alive;
        ent.tags = se.tags.clone();
        if se.is_player {
            ent.tags.insert("player".to_string());
        }
        if se.is_goal {
            ent.tags.insert("goal".to_string());
        }
        if se.is_hazard {
            ent.tags.insert("hazard".to_string());
        }
        if se.is_pickup {
            ent.tags.insert("pickup".to_string());
        }
        if se.is_trigger {
            ent.tags.insert("trigger".to_string());
        }
        ent.health = Some(se.health);
        ent.max_health = Some(se.max_health);
        if !se.is_player {
            ent.physics = Some(PhysicsComponentRef {
                body_type: "Static".to_string(),
                collider_shape: "Box".to_string(),
                half_extents: se.half_extents,
                radius: se.half_extents[0].max(se.half_extents[2]),
                mass: 0.0,
                restitution: 0.2,
                friction: 0.6,
                is_trigger: !se.is_solid,
            });
        }
        scene.entities.insert(eid, ent);
    }
    scene.propagate_transforms();
    scene
}

/// Run a deterministic headless playtest on a full [`UnifiedScene`] using [`crate::sim::step_sim_duration`].
pub fn run_playtest_scene(
    scene: &UnifiedScene,
    config: PlaytestConfig,
) -> Result<PlaytestReport, String> {
    run_playtest_scene_with_extra_tris(scene, config, &[])
}

/// Run a deterministic headless playtest on a full [`UnifiedScene`] with optional imported-scene
/// collision triangles (`extra_tris`), executing the exact same fixed-timestep accumulator as `sim_step`.
pub fn run_playtest_scene_with_extra_tris(
    scene: &UnifiedScene,
    config: PlaytestConfig,
    extra_tris: &[[Vec3; 3]],
) -> Result<PlaytestReport, String> {
    validate_config(&config)?;
    let mut sim_scene = scene.clone();
    sim_scene.player_speed = config.player_speed;
    sim_scene.propagate_transforms();

    let non_root_count = sim_scene
        .entities
        .values()
        .filter(|e| !is_root_entity(e))
        .count();
    if non_root_count == 0 {
        return Err("cannot run playtest on an empty scene (0 non-root entities)".to_string());
    }

    let player_eid = resolve_player_entity(&sim_scene, None, config.player.as_deref()).ok_or_else(
        || match &config.player {
            Some(target) => format!("player override '{target}' matched no entity in scene"),
            None => "no player entity found in scene (tag an entity 'player')".to_string(),
        },
    )?;

    let initial_entities = extract_sim_entities(&sim_scene, config.player.as_deref());
    let scene_aether = Some(sim_scene.to_aether_text());

    let (mut final_scene, rt, tick_hashes, frame_time_stats) =
        execute_scene_simulation(sim_scene, &config, extra_tris)?;
    final_scene.sim_state = Some(rt.to_persisted());

    let final_entities =
        extract_sim_entities_with_runtime(&final_scene, config.player.as_deref(), Some(&rt));
    let entities_map: BTreeMap<u64, SimEntity> = final_entities
        .iter()
        .map(|e| (e.id, e.clone()))
        .collect();
    let scene_world_hash = final_scene.deterministic_world_hash();
    let world_hash = tick_hashes
        .last()
        .cloned()
        .unwrap_or_else(|| {
            hash_tick_state(
                0,
                config.seed,
                config.dt,
                rt.outcome,
                &entities_map,
                &final_scene.game_vars,
                0,
                &[],
            )
        });

    let assertions = evaluate_assertions(
        &config.assertions,
        &entities_map,
        &final_scene.game_vars,
        &rt.events,
        rt.outcome,
    );
    let passed = !assertions.is_empty() && assertions.iter().all(|a| a.passed);

    let sim_state_bytes = estimate_sim_bytes(&final_entities, &rt.events);
    let tick_hash_bytes = (tick_hashes.len() as u64) * 64;
    let memory_stats = MemoryStats {
        sim_state_bytes,
        entity_count: final_entities.len(),
        event_count: rt.events.len(),
        tick_hash_bytes,
        process_working_set_bytes: current_process_working_set_bytes(),
    };

    let recording = PlaytestRecording {
        format_version: 2,
        config: config.clone(),
        initial_entities,
        scene_aether,
        world_hash: world_hash.clone(),
        tick_hashes,
    };

    Ok(PlaytestReport {
        passed,
        player_found: true,
        player_id: Some(player_eid.0),
        scene: config.scene_label,
        ticks: config.ticks,
        dt: config.dt,
        seed: config.seed,
        outcome: rt.outcome,
        world_hash,
        scene_world_hash,
        game_vars: final_scene.game_vars,
        assertions,
        events: rt.events,
        final_entities,
        frame_time_stats,
        memory_stats,
        recording,
    })
}

/// Run a deterministic headless playtest from pre-extracted [`SimEntity`] records.
pub fn run_playtest(
    initial_entities: Vec<SimEntity>,
    config: PlaytestConfig,
) -> Result<PlaytestReport, String> {
    if initial_entities.is_empty() {
        return Err("cannot run playtest on an empty entity list".to_string());
    }
    let scene = scene_from_sim_entities(&initial_entities, &config);
    run_playtest_scene(&scene, config)
}

/// Re-run a recorded playtest and verify every tick hash matches, or report the first diverging tick.
pub fn replay_playtest(
    recording: &PlaytestRecording,
    entities_override: Option<Vec<SimEntity>>,
) -> Result<ReplayReport, String> {
    validate_config(&recording.config)?;

    let start_scene = if let Some(override_ents) = entities_override {
        if override_ents.is_empty() {
            return Err("replay scene override has 0 entities".to_string());
        }
        scene_from_sim_entities(&override_ents, &recording.config)
    } else if let Some(aether_text) = &recording.scene_aether {
        let mut s = UnifiedScene::from_aether_text(aether_text)
            .map_err(|e| format!("failed to parse recorded scene_aether: {e}"))?;
        s.player_speed = recording.config.player_speed;
        s.propagate_transforms();
        s
    } else {
        if recording.initial_entities.is_empty() {
            return Err("recording has no initial entities".to_string());
        }
        scene_from_sim_entities(&recording.initial_entities, &recording.config)
    };

    let (_final_scene, _rt, actual_hashes, frame_time_stats) =
        execute_scene_simulation(start_scene, &recording.config, &[])?;

    let total_ticks = recording.config.ticks;
    let actual_world_hash = actual_hashes.last().cloned().unwrap_or_default();

    for (t, (expected_h, actual_h)) in recording
        .tick_hashes
        .iter()
        .zip(actual_hashes.iter())
        .enumerate()
    {
        if expected_h != actual_h {
            return Ok(ReplayReport {
                matched: false,
                diverged_tick: Some(t as u32),
                expected_tick_hash: Some(expected_h.clone()),
                actual_tick_hash: Some(actual_h.clone()),
                expected_world_hash: recording.world_hash.clone(),
                actual_world_hash,
                ticks_verified: t as u32,
                total_ticks,
                frame_time_stats,
                detail: format!(
                    "replay diverged at tick {t}: expected hash {expected_h}, got {actual_h}"
                ),
            });
        }
    }

    if recording.tick_hashes.len() != actual_hashes.len() {
        let compare_len = recording.tick_hashes.len().min(actual_hashes.len());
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
    // One-shot inputs (damage, heal, events) attach to one playtest step. With a step that is
    // not exactly one sim tick they would be dropped (0 ticks) or repeated (N ticks).
    let has_one_shots = config.inputs.iter().any(|e| {
        e.damage_target.is_some() || e.heal_target.is_some() || e.emit_event.is_some()
    });
    if has_one_shots && (config.dt - crate::sim::FIXED_DT).abs() > 1.0e-6 {
        return Err(format!(
            "inputs with damage, heal or emit_event need dt = 1/60 (one sim tick), got {}",
            config.dt
        ));
    }
    if !config.goal_radius.is_finite() || config.goal_radius <= 0.0 {
        return Err(format!("goal_radius must be > 0, got {}", config.goal_radius));
    }
    if !config.player_speed.is_finite() || config.player_speed < 0.0 || config.player_speed > 200.0 {
        return Err(format!(
            "player_speed must be finite in [0.0, 200.0], got {}",
            config.player_speed
        ));
    }
    if config.inputs.len() > MAX_PLAYTEST_INPUTS {
        return Err(format!(
            "inputs length {} exceeds maximum of {MAX_PLAYTEST_INPUTS}",
            config.inputs.len()
        ));
    }
    if config.assertions.is_empty() {
        return Err(
            "assertions must contain at least one assertion (refusing vacuous pass)".to_string(),
        );
    }
    Ok(())
}

type SceneSimRunOutput = (
    UnifiedScene,
    SimRuntimeState,
    Vec<String>,
    FrameTimeStats,
);

fn execute_scene_simulation(
    mut scene: UnifiedScene,
    config: &PlaytestConfig,
    extra_tris: &[[Vec3; 3]],
) -> Result<SceneSimRunOutput, String> {
    let mut parry = ParryPhysicsWorld::new([0.0, config.gravity, 0.0]);
    let mut rt = SimRuntimeState::new(config.seed);
    rt.goal_radius = config.goal_radius;
    rt.gravity = config.gravity;
    rt.fall_kill_y = config.fall_kill_y;
    rt.player_override = config.player.clone();

    let mut tick_hashes: Vec<String> = Vec::with_capacity(config.ticks as usize);
    let mut tick_times_ms: Vec<f64> = Vec::with_capacity(config.ticks as usize);

    let total_t0 = Instant::now();

    for tick in 0..config.ticks {
        let step_t0 = Instant::now();
        let tick_event_total_start = rt.total_events_emitted;

        let mut input = SimInput {
            control_mode: "character".to_string(),
            ..Default::default()
        };

        for entry in &config.inputs {
            if tick >= entry.start_tick && tick < entry.end_tick {
                for k in &entry.keys {
                    input.keys.insert(k.clone());
                }
                if let Some(a) = entry.move_axis {
                    let cur = input.move_axis.unwrap_or([0.0, 0.0]);
                    input.move_axis = Some([
                        (cur[0] + a[0]).clamp(-1.0, 1.0),
                        (cur[1] + a[1]).clamp(-1.0, 1.0),
                    ]);
                }
                if let Some(deg) = entry.yaw_deg {
                    if deg.is_finite() {
                        input.yaw_rad = Some(deg.to_radians());
                    }
                }
                if entry.jump {
                    input.jump = true;
                }
            }
            if tick == entry.start_tick {
                if let Some((target, amount)) = &entry.damage_target {
                    if amount.is_finite() && *amount > 0.0 {
                        input.damage_targets.push((target.clone(), *amount));
                    }
                }
                if let Some((target, amount)) = &entry.heal_target {
                    if amount.is_finite() && *amount > 0.0 {
                        input.heal_targets.push((target.clone(), *amount));
                    }
                }
                if let Some(ev) = &entry.emit_event {
                    if !ev.trim().is_empty() {
                        input.custom_events.push(ev.trim().to_string());
                    }
                }
            }
        }

        // Execute the exact same fixed-timestep accumulator (`FIXED_DT`) shared with `sim_step`.
        let _ = step_sim_duration(&mut scene, &mut parry, extra_tris, &mut rt, &input, config.dt)?;

        let snap_entities =
            extract_sim_entities_with_runtime(&scene, config.player.as_deref(), Some(&rt));
        let snap_map: BTreeMap<u64, SimEntity> =
            snap_entities.into_iter().map(|e| (e.id, e)).collect();

        let newly_emitted = (rt.total_events_emitted.saturating_sub(tick_event_total_start)) as usize;
        let slice_start = rt.events.len().saturating_sub(newly_emitted);
        let tick_hash = hash_tick_state(
            tick,
            config.seed,
            config.dt,
            rt.outcome,
            &snap_map,
            &scene.game_vars,
            rt.total_events_emitted as usize,
            &rt.events[slice_start..],
        );
        tick_hashes.push(tick_hash);
        tick_times_ms.push(step_t0.elapsed().as_secs_f64() * 1000.0);
    }

    let total_ms = total_t0.elapsed().as_secs_f64() * 1000.0;
    let frame_time_stats = compute_frame_time_stats(&mut tick_times_ms, total_ms);
    Ok((scene, rt, tick_hashes, frame_time_stats))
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

#[allow(clippy::too_many_arguments)]
fn hash_tick_state(
    tick: u32,
    seed: u64,
    dt: f32,
    outcome: PlaytestOutcome,
    entities: &BTreeMap<u64, SimEntity>,
    game_vars: &BTreeMap<String, GameVarValue>,
    total_events: usize,
    tick_events: &[SimEvent],
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aether.playtest.v2:");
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
    hasher.update((game_vars.len() as u64).to_le_bytes());
    for (k, v) in game_vars {
        hasher.update((k.len() as u32).to_le_bytes());
        hasher.update(k.as_bytes());
        match v {
            GameVarValue::Bool(b) => hasher.update([1, u8::from(*b)]),
            GameVarValue::Number(n) => {
                hasher.update([2]);
                hasher.update(canonical_f32_bits(*n));
            }
            GameVarValue::Str(s) => {
                hasher.update([3]);
                hasher.update((s.len() as u32).to_le_bytes());
                hasher.update(s.as_bytes());
            }
        }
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
    game_vars: &BTreeMap<String, GameVarValue>,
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
                                format!(
                                    "'{entity}' health {:.2} satisfied {op:?} {value}",
                                    ent.health
                                )
                            } else {
                                format!(
                                    "'{entity}' health {:.2} failed {op:?} {value}",
                                    ent.health
                                )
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
            PlaytestAssertion::GameVar { key, op, value } => {
                let actual = game_vars.get(key).map(GameVarValue::as_f32).unwrap_or(0.0);
                let passed = op.evaluate(actual, *value);
                AssertionResult {
                    index,
                    kind: "game_var".to_string(),
                    passed,
                    expected: format!("game_var '{key}' {op:?} {value}"),
                    actual: format!("{actual:.3}"),
                    detail: if passed {
                        format!("game_var '{key}'={actual:.3} satisfied {op:?} {value}")
                    } else {
                        format!("game_var '{key}'={actual:.3} failed {op:?} {value}")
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
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb) };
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
    use crate::greybox::{DoorwayCut, GreyboxBrush, GreyboxShape, WallSide};
    use crate::world_doc::{MeshRef, SceneScript, Transform};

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
        assert!(first.player_found);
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
        assert!(
            player.position[2] > 2.4,
            "player should stop before wall at z=2, got {}",
            player.position[2]
        );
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
        let report = run_playtest(entities, cfg).unwrap();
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

    #[test]
    fn playtest_rejects_empty_assertions_empty_scene_and_missing_player() {
        let scene = make_arena_scene(true, false, false);
        // Zero assertions -> error (never vacuous pass)
        let cfg_empty_assert = forward_config(vec![]);
        assert!(run_playtest_scene(&scene, cfg_empty_assert).is_err());

        // Empty scene -> error
        let empty_scene = UnifiedScene::new("empty");
        let cfg_ok = forward_config(vec![PlaytestAssertion::Outcome {
            expected: PlaytestOutcome::Playing,
        }]);
        assert!(run_playtest_scene(&empty_scene, cfg_ok.clone()).is_err());

        // Unresolved player override -> error
        let mut cfg_bad_player = cfg_ok;
        cfg_bad_player.player = Some("does_not_exist".into());
        assert!(run_playtest_scene(&scene, cfg_bad_player).is_err());
    }

    #[test]
    fn playtest_runs_real_scripts_seeded_rng_and_greybox_door_collision() {
        let mut scene = UnifiedScene::new("scripted_room");
        let room_brush = GreyboxBrush {
            id: "room_enclosure".into(),
            shape: GreyboxShape::RoomShell {
                width: 12.0,
                height: 4.0,
                depth: 12.0,
                wall_thickness: 0.4,
                doorways: vec![DoorwayCut {
                    wall: WallSide::North,
                    offset: 0.0,
                    width: 2.4,
                    height: 2.4,
                }],
            },
            position: [0.0, 0.0, 0.0],
            rotation_deg: [0.0, 0.0, 0.0],
            snap_grid: 0.0,
            uv_scale: 1.0,
            material: "greybox_grid".into(),
        };
        scene.greybox_brushes.push(room_brush);
        let r_id = scene.spawn("room_enclosure");
        if let Some(e) = scene.get_mut(r_id) {
            e.tags.insert("greybox".into());
            e.tags.insert("room".into());
        }
        let p_id = scene.spawn("player");
        if let Some(e) = scene.get_mut(p_id) {
            e.transform.translation = [0.0, 0.0, 2.0];
            e.tags.insert("player".into());
        }
        let d_id = scene.spawn("door");
        if let Some(e) = scene.get_mut(d_id) {
            e.transform.translation = [0.0, 1.2, -5.5];
            e.tags.insert("door".into());
            e.physics = Some(PhysicsComponentRef {
                body_type: "Static".into(),
                half_extents: [1.2, 1.2, 0.4],
                is_trigger: false,
                ..Default::default()
            });
        }
        scene.scripts.push(SceneScript {
            id: "main".into(),
            source: "var ticks = 0; var r = 0; on tick { ticks = ticks + 1; r = rand(); set_var(\"ticks\", ticks); set_var(\"r\", r); }".into(),
            enabled: true,
            vars: BTreeMap::new(),
            begin_play_ran: false,
        });
        scene.propagate_transforms();

        let mut cfg = forward_config(vec![PlaytestAssertion::GameVar {
            key: "ticks".into(),
            op: HealthOp::Eq,
            value: 180.0,
        }]);
        cfg.seed = 100;
        let rep1 = run_playtest_scene(&scene, cfg.clone()).unwrap();
        assert!(rep1.passed, "assertions: {:?}", rep1.assertions);
        let p1 = rep1.final_entities.iter().find(|e| e.is_player).unwrap();
        // Blocked by closed solid door at z = -5.5 (half_extent 0.4 + player 0.35 => z >= -4.8)
        assert!(
            p1.position[2] > -5.2,
            "closed solid door must block player, got z={}",
            p1.position[2]
        );

        // Different seed changes script rand() output and world_hash
        let mut cfg2 = cfg.clone();
        cfg2.seed = 200;
        let rep2 = run_playtest_scene(&scene, cfg2).unwrap();
        assert_ne!(rep1.game_vars.get("r"), rep2.game_vars.get("r"));
        assert_ne!(rep1.world_hash, rep2.world_hash);
    }
}
