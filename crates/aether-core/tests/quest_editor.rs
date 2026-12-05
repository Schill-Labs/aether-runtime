//! The data API an editor panel uses: inspect, edit live, save definitions.

mod quest_support;

use aether_core::quest_world::{
    edit_schema, Edit, InstanceStatus, QuestWorld, Scope, SimWorld, StateValue,
};
use quest_support::*;
use serde_json::{json, Value};

const CAMP: &str = "example.outpost";

fn playing() -> (QuestWorld, SimWorld) {
    let mut world = example_world(11);
    let mut queries = sim(&[(1, [0.0; 3])]);
    queries.occluders = broken_ring(25.0, 24, 2.0);
    world.step(0.0, &[join(1, 1)], &queries);
    (world, queries)
}

/// Edits arrive as data, the way a panel or another process sends them.
fn apply(world: &mut QuestWorld, queries: &SimWorld, edit: Value) -> Result<Vec<String>, String> {
    let edit: Edit = serde_json::from_value(edit).map_err(|e| e.to_string())?;
    world
        .edit(&edit, queries)
        .map(|o| o.warnings)
        .map_err(|e| e.join("; "))
}

fn ok(world: &mut QuestWorld, queries: &SimWorld, edit: Value) {
    apply(world, queries, edit.clone()).unwrap_or_else(|e| panic!("{edit}: {e}"));
}

/// An edit that must be refused and must leave everything as it was.
fn refused(world: &mut QuestWorld, queries: &SimWorld, edit: Value) {
    let before = (world.inspect(), world.definitions());
    assert!(
        apply(world, queries, edit.clone()).is_err(),
        "{edit} was accepted"
    );
    assert_eq!(
        (world.inspect(), world.definitions()),
        before,
        "{edit} changed something"
    );
}

#[test]
fn the_inspection_shows_flags_quests_and_director_and_says_when_to_redraw() {
    let (mut world, queries) = playing();
    let first = world.inspect();
    let crates = first
        .flags
        .iter()
        .find(|f| f.id == "station.crates_found")
        .expect("declared flags are listed before anyone sets them");
    assert!(!crates.stored);
    assert_eq!(crates.value, Some(StateValue::Counter(0)));
    assert!(first
        .quests
        .iter()
        .any(|q| q.quest == CAMP && q.step == "arrive"));
    assert!(first.director.is_some());
    assert_eq!(world.revision(), first.revision, "reading changes nothing");

    ok(
        &mut world,
        &queries,
        json!({"op":"add_counter","scope":"world","id":"station.crates_found","amount":2}),
    );
    let second = world.inspect();
    assert!(second.revision.runtime > first.revision.runtime);
    assert_eq!(second.revision.definitions, first.revision.definitions);
    // It is plain data.
    let wire = serde_json::to_string(&second).unwrap();
    assert_eq!(
        serde_json::from_str::<aether_core::quest_world::Inspection>(&wire).unwrap(),
        second
    );
    assert!(edit_schema().to_string().contains("set_tuning"));
}

#[test]
fn quests_can_be_steered_while_they_run() {
    let (mut world, queries) = playing();
    let owner = json!({"party":1});
    ok(
        &mut world,
        &queries,
        json!({"op":"goto_step","quest":CAMP,"owner":owner,"step":"hold"}),
    );
    assert_eq!(step_of(&world, CAMP, Scope::Party(1)), "hold");

    ok(
        &mut world,
        &queries,
        json!({"op":"set_progress","quest":CAMP,"owner":owner,"objective":"hold_out","amount":30.0}),
    );
    let progress = |w: &QuestWorld| {
        w.inspect()
            .quests
            .iter()
            .find(|q| q.quest == CAMP)
            .unwrap()
            .objectives
            .iter()
            .find(|o| o.id == "hold_out")
            .unwrap()
            .progress
    };
    assert!((progress(&world) - 30.0).abs() < 1e-6);
    // Creating the timer the step waits for, already elapsed, plus full progress moves on.
    ok(
        &mut world,
        &queries,
        json!({"op":"set_timer","quest":CAMP,"owner":owner,"timer":"countdown","seconds":0.0}),
    );
    ok(
        &mut world,
        &queries,
        json!({"op":"set_progress","quest":CAMP,"owner":owner,"objective":"hold_out","amount":60.0}),
    );
    assert_eq!(step_of(&world, CAMP, Scope::Party(1)), "defend");

    refused(
        &mut world,
        &queries,
        json!({"op":"goto_step","quest":CAMP,"owner":owner,"step":"nowhere"}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_progress","quest":CAMP,"owner":owner,"objective":"repel","amount":-1.0}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_progress","quest":CAMP,"owner":owner,"objective":"repel","player":1,"amount":1.0}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_timer","quest":CAMP,"owner":owner,"timer":"countdown","seconds":-5.0}),
    );

    ok(
        &mut world,
        &queries,
        json!({"op":"fail_quest","quest":CAMP,"owner":owner}),
    );
    assert_eq!(
        world
            .quests()
            .instance(CAMP, Scope::Party(1))
            .unwrap()
            .status,
        InstanceStatus::Failed
    );
    ok(
        &mut world,
        &queries,
        json!({"op":"goto_step","quest":CAMP,"owner":owner,"step":"arrive"}),
    );
    assert_eq!(step_of(&world, CAMP, Scope::Party(1)), "arrive");
}

#[test]
fn the_director_can_be_steered_and_retuned_while_it_runs() {
    let (mut world, queries) = playing();
    ok(
        &mut world,
        &queries,
        json!({"op":"request_event","event":"final_wave"}),
    );
    world.step(30.0, &[], &queries);
    let director = world.inspect().director.unwrap();
    let event = director
        .events
        .iter()
        .find(|e| e.event == "final_wave")
        .unwrap()
        .id;
    let agent = director
        .agents
        .iter()
        .find(|a| a.event_id == event)
        .unwrap()
        .id;
    let before = world.spawner().agents.len();

    ok(
        &mut world,
        &queries,
        json!({"op":"despawn_agent","agent":agent}),
    );
    assert_eq!(world.spawner().agents.len(), before - 1);
    refused(
        &mut world,
        &queries,
        json!({"op":"despawn_agent","agent":agent}),
    );
    let witness = json!({"id":"panel.witness","title":"Witness","scope":"party","autostart":true,"start_step":"a",
        "steps":[{"id":"a","objectives":[{"id":"o","goal":{"type":"event","name":"encounter.cancelled.final_wave"}}]}]});
    ok(
        &mut world,
        &queries,
        json!({"op":"put_quest","quest":witness}),
    );
    world.step(0.0, &[], &queries);
    assert_eq!(step_of(&world, "panel.witness", Scope::Party(1)), "a");
    ok(
        &mut world,
        &queries,
        json!({"op":"cancel_event","event_id":event}),
    );
    assert_eq!(
        step_of(&world, "panel.witness", Scope::Party(1)),
        "completed",
        "quests hear the cancellation"
    );
    let director = world.inspect().director.unwrap();
    assert!(director.events.iter().all(|e| e.id != event));
    assert!(director.agents.iter().all(|a| a.event_id != event));
    assert!(world
        .spawner()
        .agents
        .values()
        .all(|(r, _)| r.event != "final_wave"));

    refused(&mut world, &queries, json!({"op":"set_tier","tier":99}));
    ok(
        &mut world,
        &queries,
        json!({"op":"set_tension","player":1,"value":7.5}),
    );
    assert_eq!(world.director().unwrap().group_of(1).unwrap().tension, 7.5);
    ok(
        &mut world,
        &queries,
        json!({"op":"clear_cooldowns","player":1}),
    );
    assert!(world
        .director()
        .unwrap()
        .group_of(1)
        .unwrap()
        .cooldowns
        .is_empty());

    let was = world.revision();
    ok(
        &mut world,
        &queries,
        json!({"op":"set_tuning","pointer":"/roll/max_probability","value":0.9}),
    );
    assert_eq!(
        world.definitions().director.unwrap().roll.max_probability,
        0.9
    );
    assert!(world.revision().definitions > was.definitions);
    // An optional value that was absent can be added.
    ok(
        &mut world,
        &queries,
        json!({"op":"set_tuning","pointer":"/inputs/0/cap","value":0.5}),
    );
    assert_eq!(
        world.definitions().director.unwrap().inputs[0].cap,
        Some(0.5)
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_tuning","pointer":"/roll/max_probability","value":7.0}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_tuning","pointer":"/roll/max_probabilty","value":0.1}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"set_tuning","pointer":"/no/such/place","value":1}),
    );
    // The quests still ask for this event, so the tuning may not lose it.
    let mut tuning = serde_json::to_value(world.definitions().director.unwrap()).unwrap();
    tuning["events"]
        .as_array_mut()
        .unwrap()
        .retain(|e| e["id"] != "final_wave");
    refused(
        &mut world,
        &queries,
        json!({"op":"replace_tuning","tuning":tuning}),
    );
}

#[test]
fn definitions_can_be_edited_saved_and_loaded_elsewhere() {
    let (mut world, queries) = playing();
    let quest = json!({"id":"panel.added","title":"Added live","scope":"world","autostart":true,"start_step":"a",
        "steps":[{"id":"a","objectives":[{"id":"o","goal":{"type":"event","name":"panel.ping"}}]}]});
    ok(
        &mut world,
        &queries,
        json!({"op":"put_quest","quest":quest}),
    );
    world.step(0.1, &[], &queries);
    assert_eq!(step_of(&world, "panel.added", Scope::World), "a");
    // Progress made so far survives a definition edit.
    assert_eq!(step_of(&world, CAMP, Scope::Party(1)), "arrive");
    ok(
        &mut world,
        &queries,
        json!({"op":"put_flag","flag":{"id":"panel.note","type":"text","scope":"world"}}),
    );
    ok(
        &mut world,
        &queries,
        json!({"op":"put_area","area":{"id":"panel.spot","center":[1.0,0.0,2.0],"radius":3.0}}),
    );
    let mut broken = quest.clone();
    broken["start_step"] = json!("missing");
    refused(
        &mut world,
        &queries,
        json!({"op":"put_quest","quest":broken}),
    );
    refused(
        &mut world,
        &queries,
        json!({"op":"remove_quest","id":"example.nothing"}),
    );
    // Another quest starts this one, so it cannot simply be removed.
    refused(
        &mut world,
        &queries,
        json!({"op":"remove_quest","id":"example.supply_line"}),
    );

    let dir = temp_dir("editor-save");
    let (quests, director) = (dir.join("quests.json"), dir.join("director.json"));
    assert!(world
        .save_definitions(Some(&quests), Some(&quests))
        .is_err());
    assert!(
        !quests.exists(),
        "nothing is written when the request is refused"
    );
    world
        .save_definitions(Some(&quests), Some(&director))
        .unwrap();
    assert_eq!(world.definitions().quest_paths, vec![quests.clone()]);
    assert!(
        !world.poll_reload().unwrap().quests,
        "our own save is not a change"
    );

    let mut other = QuestWorld::new(1);
    other
        .watch_definitions(Some(vec![quests.clone()]), Some(director))
        .unwrap();
    assert_eq!(other.definitions().quests, world.definitions().quests);
    assert_eq!(other.definitions().director, world.definitions().director);

    ok(
        &mut world,
        &queries,
        json!({"op":"remove_quest","id":"panel.added"}),
    );
    assert!(
        world.definitions().quest_paths.is_empty(),
        "an edit in memory stops the watch"
    );
    let _ = std::fs::remove_dir_all(dir);
}
