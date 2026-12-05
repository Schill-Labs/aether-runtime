//! Quest runtime, co-op rules, definition validation, hot reload, replication and saves.

mod quest_support;

use aether_core::quest_world::defs::quest_pack_schema;
use aether_core::quest_world::director_config::director_schema;
use aether_core::quest_world::save::{open, seal};
use aether_core::quest_world::{
    read_section_file, write_section_file, GameplayEvent, QuestLibrary, QuestNotice, QuestWorld,
    SaveSection, Scope, StateValue, WorldState,
};
use quest_support::*;

const CAMP: &str = "example.outpost";
const POWER: &str = "example.supply_line";
const PARTY: Scope = Scope::Party(1);

fn supplies(p: u32) -> Vec<GameplayEvent> {
    vec![
        interact(p, "locker", 2),
        collect(p, "part", 2),
        collect(p, "plank", 5),
    ]
}

fn fortify(p: u32) -> Vec<GameplayEvent> {
    vec![
        build(p, "platform", 2),
        build(p, "barrier", 4),
        build(p, "beacon", 1),
        interact(p, "beacon.switch", 3),
        custom("perimeter.closed", Some(p)),
    ]
}

#[test]
fn objectives_advance_only_on_matching_events() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3])]);
    assert_clean(&world.step(0.0, &[join(1, 1)], &queries));
    assert_eq!(step_of(&world, CAMP, PARTY), "arrive");

    world.step(0.0, &[interact(1, "gate.side", 9)], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "arrive");
    let report = world.step(0.0, &[interact(1, "gate.main", 1)], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "gather");
    assert!(report
        .quests
        .iter()
        .any(|n| matches!(n, QuestNotice::GrantXp { amount: 10, players, .. } if players == &[1])));

    // Four of five planks are not enough.
    let mut partial = supplies(1);
    partial[2] = collect(1, "plank", 4);
    world.step(0.0, &partial, &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "gather");
    world.step(0.0, &[collect(1, "plank", 1)], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "build");
}

#[test]
fn removing_a_piece_takes_its_credit_back() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), interact(1, "gate.main", 1)], &queries);
    world.step(0.0, &supplies(1), &queries);
    world.step(0.0, &[build(1, "barrier", 2)], &queries);
    world.step(
        0.0,
        &[
            GameplayEvent::PieceRemoved {
                player: 1,
                piece: "barrier".into(),
                count: 2,
            },
            build(1, "barrier", 2),
        ],
        &queries,
    );
    let barriers = &world.quests().instance(CAMP, PARTY).unwrap().objectives["barriers"];
    assert_eq!((barriers.shared, barriers.done), (2, false));
}

#[test]
fn each_entity_counts_once_for_a_distinct_interaction() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3]), (2, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), join(2, 2)], &queries);
    for _ in 0..5 {
        world.step(0.0, &[interact(1, "crate", 40)], &queries);
    }
    world.step(0.0, &[interact(2, "crate", 40)], &queries);
    let crates = &world
        .quests()
        .instance("example.crates", Scope::World)
        .unwrap()
        .objectives["crates"];
    assert_eq!(crates.shared, 1);
    // Another party finishes the world quest.
    world.step(
        0.0,
        &[interact(2, "crate", 41), interact(1, "crate", 42)],
        &queries,
    );
    assert_eq!(step_of(&world, "example.crates", Scope::World), "completed");
    assert_eq!(
        world.state().get(Scope::World, "station.crates_found"),
        Some(StateValue::Counter(3))
    );
}

#[test]
fn player_quests_do_not_share_progress() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3]), (2, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), join(2, 1)], &queries);
    world.step(0.0, &[interact(2, "notice_board", 7)], &queries);
    assert_eq!(
        step_of(&world, "example.briefing", Scope::Player(1)),
        "read"
    );
    assert_eq!(
        step_of(&world, "example.briefing", Scope::Player(2)),
        "completed"
    );
    assert_eq!(
        world.state().get(Scope::Player(1), "player.briefed"),
        Some(StateValue::Flag(false))
    );
    assert_eq!(
        world.state().get(Scope::Player(2), "player.briefed"),
        Some(StateValue::Flag(true))
    );
}

fn to_regroup(world: &mut QuestWorld, lever: &str) {
    let queries = sim(&[(1, [0.0; 3]), (2, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), join(2, 1)], &queries);
    world
        .set_flag(
            Scope::World,
            "station.opened",
            StateValue::Flag(true),
            &queries,
        )
        .unwrap();
    world.start_quest(POWER, PARTY, &queries).unwrap();
    world.step(0.0, &[interact(1, lever, 8)], &queries);
    let work = if lever == "sign.road" {
        build(2, "bridge", 2)
    } else {
        collect(2, "rope", 3)
    };
    world.step(0.0, &[work], &queries);
    assert_eq!(step_of(world, POWER, PARTY), "regroup");
}

#[test]
fn branches_follow_the_objective_that_was_done() {
    for (lever, route) in [("sign.road", "road"), ("sign.river", "river")] {
        let mut world = example_world(1);
        to_regroup(&mut world, lever);
        assert_eq!(
            world.state().get(PARTY, "station.route"),
            Some(StateValue::Text(route.into()))
        );
    }
}

#[test]
fn prerequisites_gate_a_quest() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1)], &queries);
    let refused = world.start_quest(POWER, PARTY, &queries).unwrap_err();
    assert!(refused.contains("prerequisites"), "{refused}");
    assert_eq!(step_of(&world, POWER, PARTY), "-");
    assert!(world.start_quest(POWER, Scope::World, &queries).is_err());
}

#[test]
fn each_player_objectives_wait_for_everyone_including_late_joiners() {
    let mut world = example_world(1);
    to_regroup(&mut world, "sign.road");
    let yard = [30.0, 0.0, 0.0];
    let mut queries = sim(&[(1, yard), (2, [0.0; 3])]);
    world.step(1.0, &[], &queries);
    assert_eq!(step_of(&world, POWER, PARTY), "regroup");

    // Player 3 arrives late, sees the current step, and is now required as well.
    queries = sim(&[(1, yard), (2, [0.0; 3]), (3, [0.0; 3])]);
    world.step(0.0, &[join(3, 1)], &queries);
    let joined = world.replication_since(3, 0).unwrap();
    assert!(joined.state.full);
    let view = joined.quests.iter().find(|q| q.quest == POWER).unwrap();
    assert_eq!(view.step, "regroup");
    assert_eq!(view.objectives[0].per_player.get(&1), Some(&1.0));
    assert_eq!(view.objectives[0].per_player.get(&3), None);

    queries = sim(&[(1, yard), (2, yard), (3, [0.0; 3])]);
    world.step(1.0, &[], &queries);
    assert_eq!(step_of(&world, POWER, PARTY), "regroup");
    // The straggler leaves; the two who made it are enough.
    world.step(0.0, &[GameplayEvent::PlayerLeft { player: 3 }], &queries);
    assert_eq!(step_of(&world, POWER, PARTY), "completed");
}

#[test]
fn survive_pauses_while_downed_and_a_wipe_restarts_the_step_once() {
    let mut world = example_world(1);
    let mut queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), interact(1, "gate.main", 1)], &queries);
    world.step(0.0, &supplies(1), &queries);
    world.step(0.0, &fortify(1), &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "hold");
    world.step(40.0, &[], &queries);
    let survived =
        |w: &QuestWorld| w.quests().instance(CAMP, PARTY).unwrap().objectives["hold_out"].shared;
    assert_eq!(survived(&world), 40_000_000);

    queries.players.get_mut(&1).unwrap().downed = true;
    let mut fired = 0;
    for _ in 0..10 {
        fired += world
            .step(5.0, &[], &queries)
            .quests
            .iter()
            .filter(|n| matches!(n, QuestNotice::FailRuleFired { .. }))
            .count();
    }
    assert_eq!(fired, 1, "a rule that stays true fires once");
    assert_eq!(survived(&world), 0);

    queries.players.get_mut(&1).unwrap().downed = false;
    world.step(10.0, &[], &queries);
    assert_eq!(survived(&world), 10_000_000);
    // The timer from the earlier step kept running through the restart.
    assert!(world.quests().instance(CAMP, PARTY).unwrap().timers["countdown"] < 70_000_000);
    world.step(49.0, &[], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "hold");
    world.step(11.0, &[], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "defend");
}

#[test]
fn time_stands_still_with_nobody_connected() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), interact(1, "gate.main", 1)], &queries);
    world.step(0.0, &supplies(1), &queries);
    world.step(0.0, &fortify(1), &queries);
    world.step(0.0, &[GameplayEvent::PlayerLeft { player: 1 }], &queries);
    let before = world.quests().instance(CAMP, PARTY).unwrap().clone();
    world.step(600.0, &[], &queries);
    assert_eq!(world.quests().instance(CAMP, PARTY).unwrap(), &before);
}

#[test]
fn input_that_cannot_apply_is_reported() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3])]);
    let r = world.step(0.0, &[interact(1, "gate.main", 1)], &queries);
    assert!(r.rejections()[0].contains("not connected"));
    let r = world.step(f32::NAN, &[], &queries);
    assert!(r.rejections()[0].contains("dt"));
    let r = world.step(
        0.0,
        &[GameplayEvent::Killed {
            player: None,
            archetype: "grunt".into(),
            agent: Some(999),
        }],
        &queries,
    );
    assert!(r.rejections()[0].contains("unknown agent"));
}

#[test]
fn replicas_follow_the_host_through_deltas() {
    let mut world = example_world(1);
    let queries = sim(&[(1, [0.0; 3]), (2, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), join(2, 2)], &queries);
    let first = world.replication_since(1, 0).unwrap();
    let mut replica = WorldState::new();
    replica.apply_delta(&first.state).unwrap();
    assert!(first.quests.iter().all(|q| q.owner != Scope::Party(2)));
    let mut seen = first.state.version;

    world.step(
        0.0,
        &[
            interact(1, "notice_board", 4),
            interact(2, "notice_board", 5),
        ],
        &queries,
    );
    world.step(0.0, &[interact(2, "gate.main", 1)], &queries);
    let next = world.replication_since(1, seen).unwrap();
    assert!(!next.state.full);
    replica.apply_delta(&next.state).unwrap();
    seen = next.state.version;
    assert_eq!(
        replica.get(Scope::Player(1), "player.briefed"),
        Some(StateValue::Flag(true))
    );
    // Nothing private to player 2 or party 2 leaks.
    assert_eq!(replica.stored(Scope::Player(2), "player.briefed"), None);
    assert_eq!(next.quests.len(), 1, "{:#?}", next.quests);
    assert_eq!(next.quests[0].quest, "example.briefing");
    // Nothing new, nothing sent.
    let idle = world.replication_since(1, seen).unwrap();
    assert!(idle.state.entries.is_empty() && idle.quests.is_empty());
    // Changing party starts the replica over.
    world.step(0.0, &[join(1, 2)], &queries);
    assert!(world.replication_since(1, seen).unwrap().state.full);
}

#[test]
fn validation_reports_every_broken_reference() {
    let broken = r#"{
      "schema_version": 1,
      "flags": [ { "id": "p", "type": "flag", "scope": "party" } ],
      "quests": [ {
        "id": "q", "title": "q", "scope": "world", "start_step": "a",
        "steps": [
          { "id": "a", "next": "nowhere", "objectives": [
            { "id": "o", "goal": { "type": "reach_area", "area": "missing" } },
            { "id": "o", "goal": { "type": "timer", "timer": "never" } },
            { "id": "z", "goal": { "type": "kill", "archetype": "x", "count": 0 } }
          ],
          "on_complete": [
            { "type": "set_flag", "id": "undeclared", "value": true },
            { "type": "set_flag", "id": "p", "scope": "party", "value": true },
            { "type": "start_quest", "quest": "ghost" }
          ] },
          { "id": "orphan", "objectives": [ { "id": "o", "optional": true, "goal": { "type": "survive", "seconds": -1 } } ] }
        ]
      } ]
    }"#;
    let errors = QuestLibrary::from_json(&[("broken".into(), broken.into())]).unwrap_err();
    let all = errors.join("\n");
    for needle in [
        "unknown area 'missing'",
        "duplicate objective id",
        "timer 'never' is never started",
        "count must be at least 1",
        "flag 'undeclared' is not declared",
        "cannot use the Party-scoped flag",
        "unknown quest 'ghost'",
        "next step 'nowhere'",
        "not optional",
        "seconds -1",
        "steps never reached: orphan",
    ] {
        assert!(all.contains(needle), "missing '{needle}' in:\n{all}");
    }
    let typo = r#"{ "schema_version": 1, "quests": [], "qests": [] }"#;
    assert!(
        QuestLibrary::from_json(&[("typo".into(), typo.into())]).unwrap_err()[0]
            .contains("unknown field")
    );
}

#[test]
fn a_quest_that_loops_forever_is_stopped_and_reported() {
    let looping = r#"{
      "schema_version": 1,
      "flags": [ { "id": "t", "type": "flag", "scope": "world", "default": true },
                 { "id": "exit", "type": "flag", "scope": "world" } ],
      "quests": [ { "id": "loop", "title": "l", "scope": "world", "autostart": true, "start_step": "a",
        "steps": [
          { "id": "a", "next": "b", "objectives": [ { "id": "o", "goal": { "type": "flag", "test": { "id": "t", "value": true } } } ] },
          { "id": "b", "next": "a", "objectives": [ { "id": "o", "goal": { "type": "flag", "test": { "id": "t", "value": true } } } ],
            "branches": [ { "when": [ { "type": "flag", "test": { "id": "exit", "value": true } } ] } ] }
        ] } ]
    }"#;
    let mut world = QuestWorld::new(1);
    world.load_quests(library_from(looping)).unwrap();
    let r = world.step(0.0, &[join(1, 1)], &sim(&[(1, [0.0; 3])]));
    assert!(r
        .rejections()
        .iter()
        .any(|m| m.contains("check for a loop")));
}

#[test]
fn encounter_rewards_must_name_a_known_director_event() {
    let mut world = QuestWorld::new(1);
    world.load_director(example_director()).unwrap();
    let text = read("assets/quests/example_quests.json")
        .replace("\"event\": \"final_wave\"", "\"event\": \"nope\"");
    let errors = world.load_quests(library_from(&text)).unwrap_err();
    assert!(
        errors[0].contains("unknown director event 'nope'"),
        "{errors:?}"
    );
    assert!(world.quests().library().quests.is_empty());
}

#[test]
fn hot_reload_keeps_progress_and_rejects_broken_edits() {
    let dir = temp_dir("reload");
    let file = dir.join("quests.json");
    let original = read("assets/quests/example_quests.json");
    std::fs::write(&file, &original).unwrap();
    let mut world = QuestWorld::new(1);
    world.load_director(example_director()).unwrap();
    world.watch_quest_files(vec![dir.clone()]).unwrap();
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(0.0, &[join(1, 1), interact(1, "gate.main", 1)], &queries);
    world.step(0.0, &[collect(1, "plank", 4)], &queries);
    assert!(
        !world.poll_reload().unwrap().quests,
        "unchanged files are ignored"
    );

    std::fs::write(&file, &original[..original.len() / 2]).unwrap();
    assert!(world.poll_reload().is_err());
    assert_eq!(step_of(&world, CAMP, PARTY), "gather");

    // Lower the plank requirement: the four already held now satisfy it.
    let eased = original.replace(
        "\"item\": \"plank\", \"count\": 5",
        "\"item\": \"plank\", \"count\": 4",
    );
    assert_ne!(eased, original);
    std::fs::write(&file, &eased).unwrap();
    assert!(world.poll_reload().unwrap().quests);
    world.step(0.0, &[], &queries);
    assert!(world.quests().instance(CAMP, PARTY).unwrap().objectives["plank"].done);

    // Removing the current step restarts the quest and says so.
    let renamed = eased
        .replace("\"id\": \"gather\"", "\"id\": \"forage\"")
        .replace("\"next\": \"gather\"", "\"next\": \"forage\"");
    std::fs::write(&file, &renamed).unwrap();
    let report = world.poll_reload().unwrap();
    assert!(report
        .warnings
        .iter()
        .any(|w| w.contains("lost step 'gather'")));
    assert_eq!(step_of(&world, CAMP, PARTY), "arrive");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_save_restores_quests_flags_and_director_in_a_new_world() {
    let dir = temp_dir("save");
    let file = dir.join("slot.json");
    let mut world = example_world(7);
    let mut queries = sim(&[(1, [0.0; 3])]);
    queries.occluders = broken_ring(25.0, 24, 2.0);
    world.step(0.0, &[join(1, 1), interact(1, "gate.main", 1)], &queries);
    world.step(0.0, &supplies(1), &queries);
    world.step(0.0, &fortify(1), &queries);
    world.step(200.0, &[], &queries);
    assert_eq!(step_of(&world, CAMP, PARTY), "defend");
    world.step(20.0, &[], &queries);
    assert!(!world.spawner().agents.is_empty(), "the encounter spawned");
    write_section_file(&file, &world).unwrap();

    let mut loaded = example_world(999);
    let warnings = read_section_file(&file, &mut loaded).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(step_of(&loaded, CAMP, PARTY), "defend");
    assert_eq!(loaded.state().entries(), world.state().entries());
    assert!(loaded.state().epoch() > world.state().epoch());
    assert_eq!(
        loaded.director().unwrap().state(),
        world.director().unwrap().state()
    );
    assert_eq!(
        loaded.spawner().agents.keys().collect::<Vec<_>>(),
        world.spawner().agents.keys().collect::<Vec<_>>()
    );
    assert!(loaded.spawner().agents.values().all(|(r, _)| r.restored));
    assert!(loaded.quests().connected().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_bad_save_changes_nothing() {
    let mut world = example_world(7);
    let queries = sim(&[(1, [0.0; 3])]);
    world.step(30.0, &[join(1, 1)], &queries);
    let good = seal(&world).unwrap();
    let before = world.write_section().unwrap();

    let mut wrong_version = good.clone();
    wrong_version.version = 99;
    assert!(open(&mut world, &wrong_version).is_err());
    let mut wrong_section = good.clone();
    wrong_section.section = "inventory".into();
    assert!(open(&mut world, &wrong_section).is_err());
    let mut broken = good.clone();
    broken.data["quests"]["instances"][0]["status"] = "sleeping".into();
    assert!(open(&mut world, &broken).is_err());
    // A flag stored with the wrong type contradicts the definitions.
    let mut mistyped = good.clone();
    mistyped.data["state"]["entries"] = serde_json::json!([
        { "scope": "world", "id": "station.opened", "value": 3, "version": 1 }
    ]);
    assert!(open(&mut world, &mistyped).is_err());
    assert_eq!(world.write_section().unwrap(), before);

    let mut no_director = QuestWorld::new(1);
    no_director.load_quests(example_library()).unwrap();
    let refused = open(&mut no_director, &good).unwrap_err();
    assert!(refused.contains("Director"), "{refused}");
}

#[test]
fn published_schemas_match_the_types() {
    for (path, schema) in [
        ("docs/quests/quest_pack.schema.json", quest_pack_schema()),
        ("docs/quests/director.schema.json", director_schema()),
    ] {
        let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        if std::env::var_os("AETHER_WRITE_SCHEMAS").is_some() {
            std::fs::write(repo_root().join(path), &text).unwrap();
        }
        assert_eq!(
            read(path).replace("\r\n", "\n"),
            text,
            "{path} is stale; rerun with AETHER_WRITE_SCHEMAS=1"
        );
    }
}
