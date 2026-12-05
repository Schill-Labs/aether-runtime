use aether_core::script_api::test_world::{TestEntity, TestWorld};
use aether_core::script_api::{EntityId, ScriptWorld, Transform, Value};
use aether_core::script_luau::{Limits, LuauRuntime, ScriptProject};
use std::path::Path;

fn examples() -> (LuauRuntime, TestWorld) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/scripts");
    let project = ScriptProject::from_directory(path).unwrap();
    (
        LuauRuntime::new(project, Limits::default()).unwrap(),
        TestWorld::default(),
    )
}

fn attach(
    runtime: &mut LuauRuntime,
    world: &mut TestWorld,
    entity: TestEntity,
    path: &str,
) -> EntityId {
    let id = world.insert(entity).unwrap();
    runtime.attach(id, path).unwrap();
    runtime.start(world, id).unwrap();
    id
}

fn deliver(runtime: &mut LuauRuntime, world: &mut TestWorld) {
    for event in world.drain_events() {
        runtime.event(world, event).unwrap();
    }
}

#[test]
fn door_opens_once_while_pressed_and_closes_on_next_press() {
    let (mut runtime, mut world) = examples();
    let id = attach(&mut runtime, &mut world, TestEntity::default(), "door");
    for (action, height) in [(0.0, 0.0), (1.0, 2.0), (1.0, 2.0), (0.0, 2.0), (1.0, 0.0)] {
        world.actions.insert((id, "interact".into()), action);
        runtime.tick(&mut world, id, 1.0 / 60.0).unwrap();
        assert_eq!(world.transform(id).unwrap().translation, [0.0, height, 0.0]);
    }
}

#[test]
fn pickup_adds_payload_once_and_despawns() {
    let (mut runtime, mut world) = examples();
    let id = attach(&mut runtime, &mut world, TestEntity::default(), "pickup");
    world.set_game_var("collected", Value::Integer(5)).unwrap();
    world.emit("collect", Value::Integer(2)).unwrap();
    world.emit("collect", Value::Integer(2)).unwrap();
    deliver(&mut runtime, &mut world);
    assert_eq!(world.game_var("collected"), Value::Integer(7));
    assert!(!world.entity_exists(id));
    world.emit("collect", Value::Integer(2)).unwrap();
    assert!(world.drain_events().is_empty());
}

#[test]
fn repeating_timer_spawns_at_its_owners_transform() {
    let (mut runtime, mut world) = examples();
    world.prefabs.insert(
        "marker".into(),
        TestEntity {
            name: "marker".into(),
            ..TestEntity::default()
        },
    );
    let transform = Transform {
        translation: [2.0, 3.0, 4.0],
        ..Transform::default()
    };
    attach(
        &mut runtime,
        &mut world,
        TestEntity {
            transform,
            ..TestEntity::default()
        },
        "timer_spawner",
    );
    for expected in [0, 1, 1, 2, 2] {
        world.advance_tick().unwrap();
        deliver(&mut runtime, &mut world);
        let markers: Vec<_> = world
            .entities
            .values()
            .filter(|entity| entity.name == "marker")
            .collect();
        assert_eq!(markers.len(), expected);
        assert!(markers.iter().all(|entity| entity.transform == transform));
    }
}
