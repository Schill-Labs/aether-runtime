//! Attempts to break the quest world with damaged or hostile input.

mod quest_support;

use aether_core::quest_world::{GameplayEvent, SaveSection, Scope};
use quest_support::*;
use serde_json::{json, Value};

fn running_night() -> (
    aether_core::quest_world::QuestWorld,
    aether_core::quest_world::SimWorld,
) {
    let mut world = example_world(3);
    let mut queries = sim(&[(1, [0.0; 3])]);
    queries.occluders = broken_ring(25.0, 24, 2.0);
    world.step(0.0, &[join(1, 1)], &queries);
    world
        .director_mut()
        .unwrap()
        .request("final_wave", vec![1])
        .unwrap();
    world.step(30.0, &[], &queries);
    assert!(!world.spawner().agents.is_empty());
    (world, queries)
}

#[test]
fn a_tampered_save_is_refused_instead_of_crashing_or_hanging() {
    let (world, queries) = running_night();
    let good = world.write_section().unwrap();
    let huge = json!(u64::MAX);
    let cases: &[(&str, Value)] = &[
        ("/state/version", huge.clone()),
        ("/state/epoch", huge.clone()),
        ("/director/time_us", huge.clone()),
        ("/director/remainder_us", huge.clone()),
        ("/director/ticks", huge.clone()),
        ("/director/next_event_id", huge.clone()),
        ("/director/next_agent_id", huge.clone()),
        // Would hand out an id that a living agent already has.
        ("/director/next_agent_id", json!(1)),
        ("/director/next_event_id", json!(1)),
        ("/director/groups/0/members", json!([])),
        ("/director/groups/0/tension", json!(1e30)),
    ];
    for (pointer, value) in cases {
        let mut bad = good.clone();
        *bad.pointer_mut(pointer)
            .unwrap_or_else(|| panic!("{pointer}")) = value.clone();
        let (mut target, _) = running_night();
        let before = target.write_section().unwrap();
        let result = target.read_section(1, &bad);
        assert!(result.is_err(), "{pointer} = {value} was accepted");
        assert_eq!(
            target.write_section().unwrap(),
            before,
            "{pointer} changed the world"
        );
    }
    // The untouched save still loads and runs.
    let (mut target, _) = running_night();
    target.read_section(1, &good).unwrap();
    target.step(10.0, &[join(1, 1)], &queries);
}

#[test]
fn extreme_event_values_do_not_crash() {
    let (mut world, queries) = running_night();
    let events = [
        GameplayEvent::ShotFired {
            player: 1,
            count: u32::MAX,
            suppressed: false,
        },
        GameplayEvent::ShotFired {
            player: 1,
            count: u32::MAX,
            suppressed: false,
        },
        GameplayEvent::DamageTaken {
            player: 1,
            amount: f32::MAX,
        },
        GameplayEvent::DamageTaken {
            player: 1,
            amount: f32::MAX,
        },
        GameplayEvent::DamageTaken {
            player: 1,
            amount: f32::NAN,
        },
        GameplayEvent::Noise {
            position: [f32::MAX; 3],
            loudness: f32::MAX,
        },
        GameplayEvent::Explosion {
            position: [f32::NAN; 3],
        },
        collect(1, "plank", u32::MAX),
        collect(1, "plank", u32::MAX),
    ];
    world.step(60.0, &events, &queries);
    let tension = world.director().unwrap().group_of(1).unwrap().tension;
    assert!(
        tension.is_finite() && (0.0..=10.0).contains(&tension),
        "{tension}"
    );
    // What it saves, it can load again.
    let saved = world.write_section().unwrap();
    world.read_section(1, &saved).unwrap();
}

#[test]
fn a_quest_restarted_forever_cannot_hang_a_step() {
    let pack = r#"{"schema_version":1,"quests":[{"id":"loop","title":"Loop","scope":"world","autostart":true,
      "start_step":"a","steps":[{"id":"a","objectives":[{"id":"o","goal":{"type":"event","name":"never"}}],
      "fail_when":[{"id":"r","when":[{"type":"not","condition":{"type":"event_seen","name":"never"}}],"outcome":"restart_step"}]}]}]}"#;
    let mut world = aether_core::quest_world::QuestWorld::new(1);
    world.load_quests(library_from(pack)).unwrap();
    let queries = sim(&[(1, [0.0; 3])]);
    let report = world.step(5.0, &[join(1, 1)], &queries);
    assert!(report.quests.len() < 5_000, "{}", report.quests.len());
    assert!(step_of(&world, "loop", Scope::World) == "a");
}

#[test]
fn asking_again_for_an_encounter_still_waiting_does_not_queue_a_pile_of_them() {
    let mut world = example_world(3);
    // Open ground: the attack can never be placed, so it waits.
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    for _ in 0..40 {
        world
            .director_mut()
            .unwrap()
            .request("final_wave", vec![1])
            .unwrap();
        world.step(5.0, &[], &queries);
    }
    let waiting = world
        .director()
        .unwrap()
        .state()
        .events
        .iter()
        .filter(|e| e.event == "final_wave")
        .count();
    assert_eq!(waiting, 1);
}

#[test]
fn absurd_tuning_factors_cannot_stall_the_game() {
    let mut config = example_director();
    config.squad[0].budget_factor = 1.0e6;
    for tier in &mut config.tiers {
        tier.budget = 1.0e6;
    }
    let mut world = aether_core::quest_world::QuestWorld::new(1);
    world.load_director(config).unwrap();
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    world
        .director_mut()
        .unwrap()
        .request("final_wave", vec![1])
        .unwrap();
    let started = std::time::Instant::now();
    world.step(5.0, &[], &queries);
    let pending = world.director().unwrap().state().events[0].pending.len();
    assert!(pending <= 1024, "{pending} agents queued");
    assert!(started.elapsed().as_secs() < 5);
}
