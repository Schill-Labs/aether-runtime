//! Full end-to-end deterministic stealth guard scenario:
//! Guard patrols -> hears player -> investigates -> spots player -> chases (with Utility tactic)
//! -> player breaks LOS behind cover -> guard loses track -> returns to patrol.
//! Asserts every phase transition, observer aborts, byte-identical replay, and pinned trace hash.

use aether_npc::{
    compile_behavior_tree_json_with_registry, load_utility_set_json, AabbObstacle,
    AabbRaycastWorld, AbortReason, ActionHandler, ActionRegistry, AwarenessLevel, BlackboardValue,
    EntityId, HearingEvent, NodeStatus, PerceptionConfig, PerceptionInput, PerceptionSystem,
    SightTarget, TeamAttitude, TeamId, TeamMatrix, TickContext, TraceEventKind, UtilityBrain, Vec3,
};
use std::path::PathBuf;

const GUARD_ID: EntityId = EntityId(100);
const PLAYER_ID: EntityId = EntityId(200);
const TEAM_GUARD: TeamId = TeamId(1);
const TEAM_PLAYER: TeamId = TeamId(2);

struct GuardSimWorld {
    guard_pos: Vec3,
    guard_forward: Vec3,
    waypoints: Vec<Vec3>,
    waypoint_idx: usize,
    utility: UtilityBrain,
    phases: Vec<&'static str>,
    aborted_actions: Vec<&'static str>,
    callouts: Vec<String>,
}

impl GuardSimWorld {
    fn record_phase(&mut self, phase: &'static str) {
        if self.phases.last().copied() != Some(phase) {
            self.phases.push(phase);
        }
    }

    fn move_towards(&mut self, target: Vec3, speed_mps: f32, dt: f32) -> f32 {
        let delta = target - self.guard_pos;
        let dist = delta.length();
        if dist > 1e-4 {
            let dir = delta / dist;
            self.guard_forward = dir;
            let step = (speed_mps * dt).min(dist);
            self.guard_pos += dir * step;
            (dist - step).max(0.0)
        } else {
            0.0
        }
    }
}

struct PatrolAction;
impl ActionHandler<GuardSimWorld> for PatrolAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        params: &serde_json::Value,
    ) -> NodeStatus {
        ctx.world.record_phase("patrol");
        let speed = params["speed_mps"].as_f64().unwrap_or(1.8) as f32;
        let arrival = params["arrival_radius"].as_f64().unwrap_or(0.4) as f32;
        let wp = ctx.world.waypoints[ctx.world.waypoint_idx];
        let rem = ctx.world.move_towards(wp, speed, ctx.dt);
        if rem <= arrival {
            ctx.world.waypoint_idx = (ctx.world.waypoint_idx + 1) % ctx.world.waypoints.len();
            NodeStatus::Success
        } else {
            NodeStatus::Running
        }
    }

    fn on_abort(&self, ctx: &mut TickContext<'_, GuardSimWorld>, _params: &serde_json::Value) {
        ctx.world.aborted_actions.push("patrol_waypoint");
    }
}

struct InvestigateAction;
impl ActionHandler<GuardSimWorld> for InvestigateAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        params: &serde_json::Value,
    ) -> NodeStatus {
        ctx.world.record_phase("investigate");
        let Some(lkp) = ctx.blackboard.get_vec3("perception.last_known_pos") else {
            return NodeStatus::Failure;
        };
        let speed = params["speed_mps"].as_f64().unwrap_or(2.4) as f32;
        let arrival = params["arrival_radius"].as_f64().unwrap_or(0.6) as f32;
        let rem = ctx.world.move_towards(lkp, speed, ctx.dt);
        if rem <= arrival {
            NodeStatus::Success
        } else {
            NodeStatus::Running
        }
    }

    fn on_abort(&self, ctx: &mut TickContext<'_, GuardSimWorld>, _params: &serde_json::Value) {
        ctx.world.aborted_actions.push("investigate_lkp");
    }
}

struct ScanAreaAction;
impl ActionHandler<GuardSimWorld> for ScanAreaAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        params: &serde_json::Value,
    ) -> NodeStatus {
        ctx.world.record_phase("investigate");
        let duration = params["duration_secs"].as_f64().unwrap_or(1.5);
        if ctx.node_elapsed_secs + 1e-6 >= duration {
            NodeStatus::Success
        } else {
            NodeStatus::Running
        }
    }

    fn on_abort(&self, ctx: &mut TickContext<'_, GuardSimWorld>, _params: &serde_json::Value) {
        ctx.world.aborted_actions.push("scan_area");
    }
}

struct SelectTacticAction;
impl ActionHandler<GuardSimWorld> for SelectTacticAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        _params: &serde_json::Value,
    ) -> NodeStatus {
        let decision = ctx.world.utility.select(ctx.blackboard, ctx.dt);
        if let Some(action) = decision.selected_action {
            let _ = ctx
                .blackboard
                .set("guard.tactic", BlackboardValue::String(action));
            NodeStatus::Success
        } else {
            NodeStatus::Failure
        }
    }
}

struct ChaseAction;
impl ActionHandler<GuardSimWorld> for ChaseAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        params: &serde_json::Value,
    ) -> NodeStatus {
        ctx.world.record_phase("chase");
        let Some(lkp) = ctx.blackboard.get_vec3("perception.last_known_pos") else {
            return NodeStatus::Failure;
        };
        let tactic = ctx.blackboard.get_str("guard.tactic").unwrap_or("pursue");
        let base_speed = params["speed_mps"].as_f64().unwrap_or(4.5) as f32;
        let speed = if tactic == "sprint_pursue" {
            base_speed
        } else {
            base_speed * 0.75
        };
        let _ = ctx.world.move_towards(lkp, speed, ctx.dt);
        NodeStatus::Running
    }

    fn on_abort(&self, ctx: &mut TickContext<'_, GuardSimWorld>, _params: &serde_json::Value) {
        ctx.world.aborted_actions.push("chase_target");
    }
}

struct CalloutAction;
impl ActionHandler<GuardSimWorld> for CalloutAction {
    fn tick(
        &self,
        ctx: &mut TickContext<'_, GuardSimWorld>,
        params: &serde_json::Value,
    ) -> NodeStatus {
        let msg = params["message"].as_str().unwrap_or("alert").to_string();
        ctx.world.callouts.push(msg);
        NodeStatus::Running
    }
}

struct ScenarioOutcome {
    phases: Vec<&'static str>,
    aborted_actions: Vec<&'static str>,
    callouts: Vec<String>,
    tactics_chosen: Vec<String>,
    awareness_history: Vec<AwarenessLevel>,
    trace_dump: String,
    trace_hash: String,
    final_guard_pos: Vec3,
    aborted_lower_priority: bool,
    aborted_self: bool,
}

fn run_guard_scenario() -> ScenarioOutcome {
    let sample_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../docs/npc/samples");
    let bt_json = std::fs::read_to_string(sample_dir.join("guard_behavior_tree.json")).unwrap();
    let util_json = std::fs::read_to_string(sample_dir.join("guard_utility_set.json")).unwrap();

    let mut registry = ActionRegistry::<GuardSimWorld>::new();
    registry.register_action("patrol_waypoint", PatrolAction);
    registry.register_action("investigate_lkp", InvestigateAction);
    registry.register_action("scan_area", ScanAreaAction);
    registry.register_action("select_chase_tactic", SelectTacticAction);
    registry.register_action("chase_target", ChaseAction);
    registry.register_action("callout", CalloutAction);

    let tree = compile_behavior_tree_json_with_registry(&bt_json, &registry)
        .expect("guard BT sample compiles");
    let utility_set = load_utility_set_json(&util_json).expect("guard utility sample loads");

    let mut perc_cfg = PerceptionConfig::default();
    perc_cfg.sight.range = 16.0;
    perc_cfg.sight.lose_sight_range = 20.0;
    perc_cfg.sight.fov_deg = 95.0;
    perc_cfg.sight.gain_rate = 2.4;
    perc_cfg.sight.max_age_secs = 2.0;
    perc_cfg.hearing.range = 16.0;
    perc_cfg.hearing.awareness_scale = 0.7;
    perc_cfg.hearing.max_age_secs = 2.0;
    perc_cfg.awareness.suspicious_threshold = 0.25;
    perc_cfg.awareness.alerted_threshold = 0.85;
    perc_cfg.awareness.alerted_drop_threshold = 0.50;
    perc_cfg.awareness.decay_delay_secs = 0.5;
    perc_cfg.awareness.decay_rate_per_sec = 0.35;
    perc_cfg.awareness.forget_after_secs = 6.0;

    let mut perception = PerceptionSystem::new(perc_cfg);
    let teams = TeamMatrix::new(TeamAttitude::Hostile);

    // Wall cover slab at x in [6, 8], z in [4, 14] blocking sight from left side to right side.
    let mut ray_world = AabbRaycastWorld::new();
    ray_world.add_box(AabbObstacle::new(
        Vec3::new(6.0, 0.0, 4.0),
        Vec3::new(8.0, 3.0, 14.0),
    ));

    let mut bb = tree.create_blackboard().unwrap();
    let mut inst = tree.instantiate(1337);
    inst.set_tracing(true);

    let mut world = GuardSimWorld {
        guard_pos: Vec3::new(0.0, 1.5, 0.0),
        guard_forward: Vec3::Z,
        waypoints: vec![Vec3::new(0.0, 1.5, 10.0), Vec3::new(0.0, 1.5, 0.0)],
        waypoint_idx: 0,
        utility: UtilityBrain::new(utility_set, 777),
        phases: Vec::new(),
        aborted_actions: Vec::new(),
        callouts: Vec::new(),
    };

    let mut awareness_history = Vec::new();
    let mut tactics_chosen = Vec::new();
    let dt = 0.1f32;

    for tick in 0..160u32 {
        // Scripted player behavior:
        // - Ticks 0..20: Player stays hidden far behind wall; guard patrols peacefully.
        // - Tick 20: Player makes a footstep noise at (3, 1.5, 8) -> guard hears & investigates.
        // - Ticks 28..48: Player steps out in open at (2, 1.5, 11) in clear LOS while guard is
        //   investigating -> guard spots player, preempts investigate, & chases!
        // - Ticks 48..160: Player slips behind the wall at (11, 1.5, 9) and stays silent -> guard
        //   loses track, decays through Suspicious -> Unaware, & resumes patrol!
        let player_pos = if tick < 28 {
            Vec3::new(11.0, 1.5, 9.0)
        } else if tick < 48 {
            Vec3::new(2.0, 1.5, 11.0)
        } else {
            Vec3::new(11.0, 1.5, 9.0)
        };

        let mut noises = Vec::new();
        if tick == 20 {
            noises.push(HearingEvent {
                source: PLAYER_ID,
                team: TEAM_PLAYER,
                position: Vec3::new(3.0, 1.5, 8.0),
                loudness: 1.0,
                max_range: None,
                tag: Some("footstep".into()),
            });
        }

        let targets = [SightTarget {
            entity: PLAYER_ID,
            team: TEAM_PLAYER,
            position: player_pos,
            visibility: 1.0,
        }];

        perception.update(
            &PerceptionInput {
                observer_id: GUARD_ID,
                observer_team: TEAM_GUARD,
                observer_pos: world.guard_pos,
                observer_forward: world.guard_forward,
                sight_targets: &targets,
                hearing_events: &noises,
                damage_events: &[],
                touch_events: &[],
            },
            &teams,
            &ray_world,
            dt,
        );
        perception
            .sync_to_blackboard(world.guard_pos, &mut bb)
            .unwrap();

        let level = perception.highest_awareness_level();
        if awareness_history.last().copied() != Some(level) {
            awareness_history.push(level);
        }

        inst.tick(&tree, &registry, &mut bb, &mut world, dt);

        if let Some(t) = bb.get_str("guard.tactic") {
            if tactics_chosen.last().map(String::as_str) != Some(t) {
                tactics_chosen.push(t.to_string());
            }
        }
    }

    let aborted_lower_priority = inst.trace().events().iter().any(|e| {
        matches!(
            e.kind,
            TraceEventKind::Aborted {
                reason: AbortReason::ObserverLowerPriority { .. }
            }
        )
    });
    let aborted_self = inst.trace().events().iter().any(|e| {
        matches!(
            e.kind,
            TraceEventKind::Aborted {
                reason: AbortReason::ObserverSelf
            }
        )
    });

    ScenarioOutcome {
        phases: world.phases,
        aborted_actions: world.aborted_actions,
        callouts: world.callouts,
        tactics_chosen,
        awareness_history,
        trace_dump: inst.trace().dump_text(),
        trace_hash: inst.trace().hash_hex(),
        final_guard_pos: world.guard_pos,
        aborted_lower_priority,
        aborted_self,
    }
}

#[test]
fn full_guard_patrol_investigate_chase_lose_track_deterministic_hash() {
    let run1 = run_guard_scenario();
    let run2 = run_guard_scenario();

    // Verify full gameplay lifecycle: patrol -> investigate -> chase -> investigate/search -> patrol
    assert_eq!(run1.phases.first().copied(), Some("patrol"));
    assert!(
        run1.phases
            .windows(3)
            .any(|w| w == ["patrol", "investigate", "chase"]),
        "expected patrol -> investigate -> chase sequence, got {:?}",
        run1.phases
    );
    assert_eq!(
        run1.phases.last().copied(),
        Some("patrol"),
        "guard should return to patrol after losing track, got {:?}",
        run1.phases
    );

    // Verify awareness ladder progression: Unaware -> Suspicious -> Alerted -> Suspicious -> Unaware
    assert_eq!(
        run1.awareness_history,
        vec![
            AwarenessLevel::Unaware,
            AwarenessLevel::Suspicious,
            AwarenessLevel::Alerted,
            AwarenessLevel::Suspicious,
            AwarenessLevel::Unaware,
        ]
    );

    // Verify observer aborts fired properly (LowerPriority on escalation, SelfBranch on de-escalation)
    assert!(run1.aborted_lower_priority);
    assert!(run1.aborted_self);
    assert!(run1.aborted_actions.contains(&"patrol_waypoint"));
    assert!(run1.aborted_actions.contains(&"investigate_lkp"));
    assert!(run1.aborted_actions.contains(&"chase_target"));
    assert!(!run1.callouts.is_empty());
    assert!(run1.tactics_chosen.iter().any(|t| t == "sprint_pursue"));

    // Verify strict bit-for-bit determinism across independent runs and pinned trace hash
    const EXPECTED_TRACE_HASH: &str = "5baefa304058bec1";
    assert_eq!(run1.trace_hash, run2.trace_hash);
    assert_eq!(run1.trace_hash, EXPECTED_TRACE_HASH);
    assert_eq!(run1.trace_dump, run2.trace_dump);
    assert_eq!(run1.final_guard_pos, run2.final_guard_pos);
}
