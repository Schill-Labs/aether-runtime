//! Director tension model, event roll, spawn planning, caps, despawn and determinism.
//! Numbers come from `assets/director/example_director.json` or from the test's own rules.

mod quest_support;

use aether_core::quest_world::{
    AgentRoster, AgentSpawner, AgentStatus, DirectorConfig, DirectorNotice, EnemySnapshot,
    GameplayEvent, PlayerSnapshot, QuestWorld, SaveSection, Scope, SimWorld, SpawnRequest,
    StateValue, StepReport, TensionState, WorldQueries,
};
use quest_support::*;
use serde_json::json;

const TICK: f32 = 3.0;

/// Only the Director, so quests do not ask for encounters of their own.
fn director_only(seed: u64, config: DirectorConfig) -> QuestWorld {
    let mut world = QuestWorld::new(seed);
    world.load_director(config).unwrap();
    world
}

fn covered(players: &[(u32, [f32; 3])]) -> SimWorld {
    let mut s = sim(players);
    s.occluders = broken_ring(25.0, 24, 2.0);
    s
}

fn tension(world: &QuestWorld, player: u32) -> f32 {
    world.director().unwrap().group_of(player).unwrap().tension
}

fn state(world: &QuestWorld, player: u32) -> TensionState {
    world.director().unwrap().group_of(player).unwrap().state
}

fn set_tension(world: &mut QuestWorld, value: f32) {
    world.director_mut().unwrap().set_tension(1, value).unwrap();
}

fn started(report: &StepReport) -> Vec<(String, bool)> {
    report
        .director
        .iter()
        .filter_map(|n| match n {
            DirectorNotice::EventStarted { event, forced, .. } => Some((event.clone(), *forced)),
            _ => None,
        })
        .collect()
}

fn spawned(report: &StepReport) -> Vec<(u64, String, [f32; 3])> {
    report
        .director
        .iter()
        .filter_map(|n| match n {
            DirectorNotice::Spawned {
                agent,
                archetype,
                position,
                ..
            } => Some((*agent, archetype.clone(), *position)),
            _ => None,
        })
        .collect()
}

fn force(world: &mut QuestWorld, event: &str, players: &[u32]) {
    world
        .director_mut()
        .unwrap()
        .request(event, players.to_vec())
        .unwrap();
}

/// The quiet config with the test's own input rules and a 0..=100 scale, so the arithmetic of
/// each rule kind is checked apart from whatever the example tuning uses.
fn lab() -> DirectorConfig {
    let mut c = quiet();
    c.tension = serde_json::from_value(json!({
        "max": 100.0, "peak_at": 50.0, "relax_at": 90.0, "relax_duration_s": 120.0,
        "relax_end": 10.0, "major_fight": { "kills": 5, "window_s": 30.0 },
        "relax_events": ["wave.survived"]
    }))
    .unwrap();
    c.inputs = serde_json::from_value(json!([
        { "id": "time", "signal": { "type": "passive" }, "gain": 1.0 },
        { "id": "fire", "signal": { "type": "shots_loud" }, "gain": 0.5, "cap": 4.0 },
        { "id": "blast", "signal": { "type": "explosions" }, "gain": 5.0 },
        { "id": "hurt", "signal": { "type": "damage_taken" }, "gain": 0.1 },
        { "id": "weak", "signal": { "type": "health_deficit" }, "gain": -2.0 },
        { "id": "dry", "signal": { "type": "ammo_deficit" }, "gain": -2.0 },
        { "id": "rest", "signal": { "type": "sheltered" }, "gain": -1.0 },
        { "id": "noise", "signal": { "type": "noise", "radius_m": 20.0 }, "gain": 1.0, "cap": 5.0 },
        { "id": "hazard", "signal": { "type": "world", "name": "hazard" }, "gain": 2.0 }
    ]))
    .unwrap();
    c
}

/// A config in which nothing happens unless a test asks for it.
fn quiet() -> DirectorConfig {
    let mut c = example_director();
    c.roll.max_probability = 0.0;
    c.roll.ambient_probability = 0.0;
    c
}

#[test]
fn one_tick_applies_each_input_rule_with_its_cap() {
    let mut world = director_only(1, lab());
    let mut queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    // passive 1 + twenty loud shots capped at 4.
    let shots = GameplayEvent::ShotFired {
        player: 1,
        count: 20,
        suppressed: false,
    };
    world.step(TICK, &[shots], &queries);
    assert!(
        (tension(&world, 1) - 5.0).abs() < 1e-4,
        "{}",
        tension(&world, 1)
    );

    // passive 1 + damage 20 * 0.1 + health deficit 0.5 * -2 + shelter -1.
    let p = queries.players.get_mut(&1).unwrap();
    p.health = 0.5;
    p.sheltered = true;
    world.step(
        TICK,
        &[GameplayEvent::DamageTaken {
            player: 1,
            amount: 20.0,
        }],
        &queries,
    );
    assert!(
        (tension(&world, 1) - 6.0).abs() < 1e-4,
        "{}",
        tension(&world, 1)
    );

    // Noise only counts within its radius; the hazard signal comes from the game.
    let p = queries.players.get_mut(&1).unwrap();
    p.health = 1.0;
    p.sheltered = false;
    queries.signals.insert("hazard".into(), 1.0);
    let noise = |x: f32| GameplayEvent::Noise {
        position: [x, 0.0, 0.0],
        loudness: 3.0,
    };
    world.step(TICK, &[noise(10.0), noise(500.0)], &queries);
    assert!(
        (tension(&world, 1) - 12.0).abs() < 1e-4,
        "{}",
        tension(&world, 1)
    );
}

#[test]
fn tension_walks_build_up_peak_relax_and_back() {
    let mut world = director_only(3, lab());
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    world.step(TICK, &[], &queries);
    assert_eq!(state(&world, 1), TensionState::BuildUp);
    set_tension(&mut world, 49.0);
    world.step(TICK, &[], &queries);
    assert_eq!(state(&world, 1), TensionState::Peak);

    set_tension(&mut world, 85.0);
    let blast = GameplayEvent::Explosion {
        position: [5.0, 0.0, 0.0],
    };
    let r = world.step(TICK, &[blast], &queries);
    assert_eq!(state(&world, 1), TensionState::Relax);
    assert!(r.director.iter().any(|n| matches!(
        n,
        DirectorNotice::StateChanged {
            to: TensionState::Relax,
            ..
        }
    )));
    let top = tension(&world, 1);
    // Half way through the 120 s relax period the straight line is half way to 10.
    world.step(60.0, &[], &queries);
    let half = tension(&world, 1);
    assert!((half - (top + 10.0) / 2.0).abs() < 0.01, "{top} {half}");
    // Gunfire does not interrupt it.
    world.step(
        30.0,
        &[GameplayEvent::ShotFired {
            player: 1,
            count: 50,
            suppressed: false,
        }],
        &queries,
    );
    assert!(tension(&world, 1) < half);
    world.step(30.0, &[], &queries);
    assert_eq!(state(&world, 1), TensionState::BuildUp);
    assert!((tension(&world, 1) - 10.0).abs() < 0.01);
}

#[test]
fn a_major_fight_or_a_named_event_forces_relax() {
    for events in [
        (0..5)
            .map(|_| GameplayEvent::Killed {
                player: Some(1),
                archetype: "grunt".into(),
                agent: None,
            })
            .collect::<Vec<_>>(),
        vec![custom("wave.survived", Some(1))],
    ] {
        let mut world = director_only(1, lab());
        let queries = sim(&[(1, [0.0; 3])]);
        world.step(0.0, &[join(1, 1)], &queries);
        world.step(TICK, &events, &queries);
        assert_eq!(state(&world, 1), TensionState::Relax, "{:?}", events[0]);
        assert_eq!(tension(&world, 1), 90.0);
    }
}

#[test]
fn only_ambient_events_roll_below_peak_and_nothing_rolls_in_relax() {
    let mut config = example_director();
    config.inputs.clear();
    config.roll.max_probability = 1.0;
    config.roll.ambient_probability = 1.0;
    config.roll.global_cooldown_s = 0.0;
    config.tension.relax_duration_s = 10_000.0;
    config.tension.relax_end = 7.0;
    let mut world = director_only(5, config);
    let queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    let calm = world.step(600.0, &[], &queries);
    assert!(!started(&calm).is_empty());
    assert!(started(&calm).iter().all(|(e, _)| e == "birds"));

    set_tension(&mut world, 8.0);
    let busy = world.step(600.0, &[], &queries);
    assert!(started(&busy).iter().any(|(e, _)| e != "birds"));

    world.step(TICK, &[custom("lull.requested", Some(1))], &queries);
    assert_eq!(state(&world, 1), TensionState::Relax);
    let resting = world.step(900.0, &[], &queries);
    assert!(started(&resting).is_empty(), "{:?}", started(&resting));
}

#[test]
fn spawns_are_far_enough_and_invisible_to_every_player() {
    let mut total = 0;
    for seed in 0..40 {
        let mut world = director_only(seed, quiet());
        let players = [(1, [0.0, 0.0, 0.0]), (2, [4.0, 0.0, 3.0])];
        let queries = covered(&players);
        world.step(0.0, &[join(1, 1), join(2, 1)], &queries);
        force(&mut world, "skirmish", &[1, 2]);
        for (_, _, at) in spawned(&world.step(60.0, &[], &queries)) {
            total += 1;
            for player in queries.players.values() {
                let d = ((at[0] - player.position[0]).powi(2)
                    + (at[2] - player.position[2]).powi(2))
                .sqrt();
                assert!(d >= 30.0, "seed {seed}: {at:?} is {d} m from {}", player.id);
                for h in [0.1, 1.0, 1.8] {
                    let target = [at[0], at[1] + h, at[2]];
                    assert!(
                        !marched_visible(&queries.occluders, player.eye(), target),
                        "seed {seed}: {at:?} at height {h} is visible to player {}",
                        player.id
                    );
                }
            }
        }
    }
    assert!(total >= 80, "only {total} spawns were checked");
    // The scene must be able to expose a bad planner: much of the band is in plain view.
    let queries = covered(&[(1, [0.0; 3])]);
    let visible = (0..360)
        .filter(|a| {
            let a = (*a as f32).to_radians();
            marched_visible(
                &queries.occluders,
                [0.0, 1.7, 0.0],
                [a.cos() * 40.0, 1.0, a.sin() * 40.0],
            )
        })
        .count();
    assert!(visible > 60, "{visible} of 360 directions are visible");
}

#[test]
fn in_the_open_nothing_spawns_and_only_asked_for_events_keep_trying() {
    let mut config = example_director();
    config.inputs.clear();
    config.roll.ambient_probability = 0.0;
    config.roll.max_probability = 1.0;
    let mut world = director_only(2, config);
    let open = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &open);
    world.step(TICK, &[], &open);
    set_tension(&mut world, 8.0);
    let r = world.step(120.0, &[], &open);
    assert!(spawned(&r).is_empty());
    assert!(r.director.iter().any(|n| matches!(
        n,
        DirectorNotice::EventCancelled { reason, .. } if reason.contains("hidden")
    )));

    set_tension(&mut world, 0.0);
    world.step(600.0, &[], &open);
    force(&mut world, "final_wave", &[1]);
    let waiting = world.step(300.0, &[], &open);
    assert!(spawned(&waiting).is_empty());
    assert!(!waiting.director.iter().any(|n| matches!(
        n,
        DirectorNotice::EventCancelled { event, .. } if event == "final_wave"
    )));
    // Cover appears.
    let r = world.step(60.0, &[], &covered(&[(1, [0.0; 3])]));
    assert_eq!(spawned(&r).iter().filter(|s| s.1 == "grunt").count(), 4);
}

#[test]
fn spawn_budget_follows_tier_and_squad_size() {
    let count = |players: u32, tier: u32| {
        let mut world = director_only(4, quiet());
        let list: Vec<(u32, [f32; 3])> = (1..=players).map(|i| (i, [i as f32, 0.0, 0.0])).collect();
        let queries = covered(&list);
        let joins: Vec<_> = (1..=players).map(|i| join(i, 1)).collect();
        world.step(0.0, &joins, &queries);
        world.director_mut().unwrap().set_tier(tier).unwrap();
        force(&mut world, "ambush", &(1..=players).collect::<Vec<_>>());
        spawned(&world.step(60.0, &[], &queries)).len()
    };
    // A bruiser costs 10: budget 12 buys one, 36 buys three, 36 * 2.5 = 90 buys nine.
    assert_eq!(count(1, 1), 1);
    assert_eq!(count(1, 3), 3);
    assert_eq!(count(4, 3), 9);
}

#[test]
fn the_active_agent_caps_hold() {
    let mut config = quiet();
    config.spawn.max_active_near = 7;
    config.spawn.max_active_world = 7;
    let mut world = director_only(4, config);
    let mut queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    for _ in 0..12 {
        force(&mut world, "skirmish", &[1]);
        world.step(30.0, &[], &queries);
        assert!(world.spawner().agents.len() <= 7);
    }
    assert!(world.spawner().agents.len() >= 6);
    // Hostiles the Director did not make count too.
    let mut world = director_only(4, {
        let mut c = quiet();
        c.spawn.max_active_near = 7;
        c.spawn.max_active_world = 7;
        c
    });
    queries.enemies = (0..7)
        .map(|_| aether_core::quest_world::EnemySnapshot {
            position: [1.0, 0.0, 1.0],
            aware: false,
        })
        .collect();
    world.step(0.0, &[join(1, 1)], &queries);
    force(&mut world, "skirmish", &[1]);
    assert!(spawned(&world.step(60.0, &[], &queries)).is_empty());
}

#[test]
fn agents_left_far_behind_are_removed_after_the_delay() {
    let mut world = director_only(4, quiet());
    let near = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &near);
    force(&mut world, "final_wave", &[1]);
    world.step(30.0, &[], &near);
    let made = world.spawner().agents.len();
    assert_eq!(made, 4);

    let far = sim(&[(1, [1000.0, 0.0, 0.0])]);
    world.step(18.0, &[], &far);
    assert_eq!(world.spawner().agents.len(), made, "not before 20 s");
    // Coming back resets the clock.
    world.step(3.0, &[], &near);
    world.step(18.0, &[], &far);
    assert_eq!(world.spawner().agents.len(), made);
    let r = world.step(9.0, &[], &far);
    assert!(world.spawner().agents.is_empty());
    assert!(r.director.iter().any(|n| matches!(
        n,
        DirectorNotice::EventEnded {
            outcome: aether_core::quest_world::EventOutcome::Abandoned,
            ..
        }
    )));
}

#[test]
fn killing_every_agent_clears_the_event_and_eases_tension() {
    let mut world = director_only(4, quiet());
    let queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    force(&mut world, "final_wave", &[1]);
    world.step(30.0, &[], &queries);
    let agents: Vec<u64> = world.spawner().agents.keys().copied().collect();
    let kills: Vec<GameplayEvent> = agents
        .iter()
        .map(|a| GameplayEvent::Killed {
            player: Some(1),
            archetype: "whatever".into(),
            agent: Some(*a),
        })
        .collect();
    world.step(0.0, &kills, &queries);
    let r = world.step(TICK, &[], &queries);
    assert!(r.director.iter().any(|n| matches!(
        n,
        DirectorNotice::EventEnded {
            outcome: aether_core::quest_world::EventOutcome::Cleared,
            ..
        }
    )));
    // Repeating the report changes nothing.
    let again = world.step(0.0, &kills, &queries);
    assert_eq!(again.rejections().len(), 4);
    set_tension(&mut world, 5.0);
    let before = tension(&world, 1);
    world.step(TICK, &[], &queries);
    assert!(
        tension(&world, 1) < before - 2.0,
        "{before} -> {}",
        tension(&world, 1)
    );
}

#[test]
fn a_split_squad_gets_two_tension_values() {
    let mut world = director_only(1, lab());
    let together = sim(&[(1, [0.0; 3]), (2, [10.0, 0.0, 0.0])]);
    world.step(0.0, &[join(1, 1), join(2, 1)], &together);
    world.step(TICK, &[], &together);
    assert_eq!(world.director().unwrap().state().groups.len(), 1);

    let apart = sim(&[(1, [0.0; 3]), (2, [400.0, 0.0, 0.0])]);
    let shots = GameplayEvent::ShotFired {
        player: 2,
        count: 8,
        suppressed: false,
    };
    world.step(TICK, &[shots], &apart);
    assert_eq!(world.director().unwrap().state().groups.len(), 2);
    assert!((tension(&world, 2) - tension(&world, 1) - 4.0).abs() < 1e-4);
    let high = tension(&world, 2);
    world.step(TICK, &[], &together);
    assert_eq!(world.director().unwrap().state().groups.len(), 1);
    assert!(
        tension(&world, 1) >= high,
        "the merged group keeps the higher value"
    );
    // Different parties never share a group.
    let mut other = director_only(1, lab());
    other.step(TICK, &[join(1, 1), join(2, 2)], &together);
    assert_eq!(other.director().unwrap().state().groups.len(), 2);
}

#[test]
fn event_requirements_and_meters() {
    let mut config = example_director();
    config.inputs.clear();
    config.roll.max_probability = 1.0;
    config.roll.ambient_probability = 0.0;
    config.roll.global_cooldown_s = 0.0;
    for e in &mut config.events {
        e.cooldown_s = 0.0;
        if e.id != "picket" {
            e.weight = 0.0;
        }
    }
    let mut world = QuestWorld::new(9);
    world.load_quests(example_library()).unwrap();
    world.load_director(config).unwrap();
    let queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    world.step(TICK, &[], &queries);
    set_tension(&mut world, 8.0);
    assert!(started(&world.step(300.0, &[], &queries)).is_empty());
    world
        .set_flag(
            Scope::World,
            "station.opened",
            StateValue::Flag(true),
            &queries,
        )
        .unwrap();
    assert!(started(&world.step(300.0, &[], &queries))
        .iter()
        .any(|(e, _)| e == "picket"));

    // Each alarm adds 4 and half a point drains per tick: the third fills the meter of 10.
    let mut world = director_only(9, quiet());
    world.step(0.0, &[join(1, 1)], &queries);
    let alarm = custom("alarm_raised", None);
    for _ in 0..2 {
        let r = world.step(TICK, std::slice::from_ref(&alarm), &queries);
        assert!(started(&r).is_empty());
    }
    let r = world.step(TICK, &[alarm], &queries);
    assert!(r
        .director
        .iter()
        .any(|n| matches!(n, DirectorNotice::MeterFull { meter, .. } if meter == "alarm")));
    assert_eq!(started(&r), vec![("lookout".to_string(), true)]);
}

struct Refusing;

impl AgentSpawner for Refusing {
    fn spawn(&mut self, _: &SpawnRequest) -> Result<u64, String> {
        Err("navigation not ready".into())
    }
    fn despawn(&mut self, _: u64) {}
    fn status(&self, _: u64) -> Option<AgentStatus> {
        None
    }
}

#[test]
fn a_refusing_spawner_is_reported_and_nothing_is_tracked() {
    let mut world = QuestWorld::with_spawner(1, Refusing);
    world.load_director(quiet()).unwrap();
    let queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    world
        .director_mut()
        .unwrap()
        .request("final_wave", vec![1])
        .unwrap();
    let r = world.step(20.0, &[], &queries);
    assert!(r.director.iter().any(|n| matches!(
        n,
        DirectorNotice::SpawnDeferred { reason, .. } if reason.contains("navigation not ready")
    )));
    assert!(world.director().unwrap().state().agents.is_empty());
}

fn night(seed: u64, dt: f32) -> (Vec<DirectorNotice>, f32) {
    let mut world = director_only(seed, example_director());
    let mut queries = covered(&[(1, [0.0; 3]), (2, [3.0, 0.0, 0.0])]);
    queries.conditions = vec!["dark".into()];
    world.step(0.0, &[join(1, 1), join(2, 1)], &queries);
    let mut notices = Vec::new();
    for _ in 0..(900.0 / dt) as u32 {
        notices.extend(world.step(dt, &[], &queries).director);
    }
    let t = tension(&world, 1);
    (notices, t)
}

#[test]
fn the_same_seed_gives_the_same_night_however_time_is_cut() {
    let a = night(11, 0.1);
    assert!(a
        .0
        .iter()
        .any(|n| matches!(n, DirectorNotice::Spawned { .. })));
    assert_eq!(a, night(11, 0.1));
    assert_eq!(a, night(11, 0.5));
    assert_ne!(a.0, night(12, 0.5).0);
}

#[test]
fn broken_tuning_is_rejected_with_every_reason() {
    let mut c = example_director();
    c.tick_s = 0.0;
    c.tension.peak_at = 9.5;
    c.spawn.despawn_distance_m = 10.0;
    c.events[0].spawns[0].min = 9;
    c.meters[0].on_full = Some("ghost".into());
    let all = c.validate().unwrap_err().join("\n");
    for needle in [
        "tick_s",
        "peak_at < relax_at",
        "despawn_distance_m",
        "min <= max",
        "ghost",
    ] {
        assert!(all.contains(needle), "missing '{needle}' in:\n{all}");
    }
    let mut world = director_only(1, example_director());
    assert!(world.load_director(c).is_err());
    assert_eq!(world.director().unwrap().config().tick_s, 3.0);
    assert!(world
        .director_mut()
        .unwrap()
        .request("ghost", vec![1])
        .is_err());
}

#[test]
fn occluders_answer_the_line_of_sight_query() {
    let queries = covered(&[(1, [0.0; 3])]);
    assert!(!queries.line_of_sight([0.0, 1.0, 0.0], [50.0, 1.0, 0.0]));
}

#[test]
fn a_spawn_can_wait_for_a_higher_threat_tier() {
    let mut config = quiet();
    let ambush = config.events.iter_mut().find(|e| e.id == "ambush").unwrap();
    let mut elite = ambush.spawns[0].clone();
    elite.archetype = "elite".into();
    elite.cost = 1.0;
    elite.min = 1;
    elite.max = 1;
    elite.min_tier = Some(3);
    ambush.spawns.push(elite);
    let elites = |tier: u32| {
        let mut world = director_only(4, config.clone());
        let queries = covered(&[(1, [0.0; 3])]);
        world.step(0.0, &[join(1, 1)], &queries);
        world.director_mut().unwrap().set_tier(tier).unwrap();
        force(&mut world, "ambush", &[1]);
        let all = spawned(&world.step(60.0, &[], &queries));
        assert!(!all.is_empty(), "tier {tier}");
        all.iter().filter(|s| s.1 == "elite").count()
    };
    assert_eq!(elites(2), 0);
    assert_eq!(elites(3), 1);
}

#[test]
fn a_rule_can_stop_above_a_tension_and_background_events_give_no_relief() {
    let mut config = quiet();
    let time = config.inputs.iter_mut().find(|r| r.id == "time").unwrap();
    time.only_below = Some(3.0);
    let mut world = director_only(1, config);
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    world.step(TICK * 20.0, &[], &queries);
    let held = tension(&world, 1);
    assert!((3.0..3.5 + 1e-4).contains(&held), "{held}");

    set_tension(&mut world, 5.0);
    force(&mut world, "birds", &[1]);
    let report = world.step(90.0, &[], &queries);
    assert!(
        report
            .director
            .iter()
            .any(|n| matches!(n, DirectorNotice::EventEnded { .. })),
        "{report:?}"
    );
    // Above the limit, and an ambient event ending gives no relief.
    assert!(tension(&world, 1) >= 5.0, "{}", tension(&world, 1));
}

/// A game that answers with garbage.
struct Broken(SimWorld);

impl WorldQueries for Broken {
    fn player(&self, id: u32) -> Option<PlayerSnapshot> {
        let mut s = self.0.player(id)?;
        s.health = f32::NAN;
        s.ammo = f32::NEG_INFINITY;
        s.eye_height = f32::NAN;
        Some(s)
    }
    fn line_of_sight(&self, from: [f32; 3], to: [f32; 3]) -> bool {
        self.0.line_of_sight(from, to)
    }
    fn ground_point(&self, p: [f32; 3], surface: &str) -> Option<[f32; 3]> {
        // Every other answer is unusable.
        if (p[0] * 1000.0) as i64 % 2 == 0 {
            return Some([f32::NAN, p[1], p[2]]);
        }
        self.0.ground_point(p, surface)
    }
    fn signal(&self, _: &str, _: &[u32]) -> f32 {
        f32::INFINITY
    }
    fn other_enemies(&self) -> Vec<EnemySnapshot> {
        vec![EnemySnapshot {
            position: [f32::NAN; 3],
            aware: true,
        }]
    }
}

/// An AI system whose position reports are garbage.
#[derive(Default)]
struct Lost(AgentRoster);

impl AgentSpawner for Lost {
    fn spawn(&mut self, r: &SpawnRequest) -> Result<u64, String> {
        self.0.spawn(r)
    }
    fn despawn(&mut self, handle: u64) {
        self.0.despawn(handle)
    }
    fn status(&self, handle: u64) -> Option<AgentStatus> {
        self.0.status(handle).map(|mut s| {
            s.position = [f32::NAN; 3];
            s
        })
    }
}

#[test]
fn numbers_that_are_not_numbers_cannot_poison_tension_or_the_save() {
    let mut config = lab();
    config.inputs[4].gain = -1.0e38;
    config.inputs[8].gain = 1.0e38;
    let mut world = QuestWorld::with_spawner(5, Lost::default());
    world.load_director(config).unwrap();
    let queries = Broken(covered(&[(1, [0.0; 3])]));
    world.step(0.0, &[join(1, 1)], &queries);
    world
        .director_mut()
        .unwrap()
        .request("final_wave", vec![1])
        .unwrap();
    for _ in 0..20 {
        let events = [
            GameplayEvent::DamageTaken {
                player: 1,
                amount: f32::MAX,
            },
            GameplayEvent::Noise {
                position: [0.0; 3],
                loudness: f32::MAX,
            },
        ];
        world.step(TICK, &events, &queries);
        let t = world.director().unwrap().group_of(1).unwrap().tension;
        assert!(t.is_finite() && (0.0..=100.0).contains(&t), "{t}");
    }
    // Inputs still waiting for their tick are part of the save too.
    for _ in 0..3 {
        world.step(
            0.1,
            &[GameplayEvent::DamageTaken {
                player: 1,
                amount: f32::MAX,
            }],
            &queries,
        );
    }
    let state = world.director().unwrap().state();
    assert!(!state.agents.is_empty(), "the encounter still spawned");
    assert!(state
        .agents
        .iter()
        .all(|a| a.position.iter().all(|v| v.is_finite())));
    let saved = world.write_section().unwrap();
    world.read_section(1, &saved).unwrap();
}

#[test]
fn the_director_takes_nothing_from_players_who_are_not_connected() {
    let mut world = director_only(4, lab());
    let queries = covered(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    force(&mut world, "final_wave", &[1]);
    world.step(30.0, &[], &queries);
    let victim = *world.spawner().agents.keys().next().unwrap();
    let mut noise: Vec<GameplayEvent> = (100..2000)
        .map(|player| GameplayEvent::DamageTaken {
            player,
            amount: 50.0,
        })
        .collect();
    // Dead is dead, whoever says so, but nobody gets the credit.
    noise.push(GameplayEvent::Killed {
        player: Some(99),
        archetype: "grunt".into(),
        agent: Some(victim),
    });
    let r = world.step(0.0, &noise, &queries);
    assert_eq!(r.rejections().len(), noise.len());
    let state = world.director().unwrap().state();
    assert!(state.inputs.players.is_empty(), "{:?}", state.inputs);
    assert!(state.agents.iter().all(|a| a.id != victim));
    // A kill that names no player credits nobody either.
    let next = state.agents[0].id;
    world.step(
        0.0,
        &[GameplayEvent::Killed {
            player: None,
            archetype: "grunt".into(),
            agent: Some(next),
        }],
        &queries,
    );
    assert!(world.director().unwrap().state().inputs.players.is_empty());
}
