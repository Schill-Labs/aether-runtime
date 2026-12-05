use super::*;
use crate::script_api::test_world::{TestEntity, TestWorld};
use crate::script_api::Value;

fn setup(files: &[(&str, &str)]) -> (LuauRuntime, TestWorld, EntityId) {
    let project = ScriptProject::from_sources(files.iter().copied()).unwrap();
    let runtime = LuauRuntime::new(project, Limits::default()).unwrap();
    let mut world = TestWorld::new(57);
    let id = world.insert(TestEntity::default()).unwrap();
    (runtime, world, id)
}

#[test]
fn hooks_deliver_payload_and_use_world_random() {
    let source = r#"
        local module = {}
        function module.on_start()
            assert(os == nil and io == nil and require ~= nil)
            assert(math.random == nil and math.randomseed == nil)
            aether.listen("pulse")
            aether.set_game_var("start", aether.random())
        end
        function module.on_tick(dt) aether.set_game_var("delta", dt) end
        function module.on_event(name, payload)
            assert(name == "pulse")
            aether.set_game_var("payload", payload)
        end
        function module.on_destroy() aether.set_game_var("destroyed", true) end
        return module
    "#;
    let (mut runtime, mut world, id) = setup(&[("entry", source)]);
    runtime.attach(id, "entry").unwrap();
    runtime.start(&mut world, id).unwrap();
    runtime.start(&mut world, id).unwrap();
    let mut reference = TestWorld::new(57);
    assert_eq!(world.game_var("start"), Value::Number(reference.random()));
    assert_eq!(world.random(), reference.random());
    runtime.tick(&mut world, id, 0.125).unwrap();
    assert_eq!(world.game_var("delta"), Value::Number(0.125));
    let payload = Value::Map(
        [
            ("wide".into(), Value::Integer(i64::MAX)),
            ("entity".into(), Value::Entity(EntityId(u64::MAX))),
            (
                "nested".into(),
                Value::List(vec![Value::Nil, Value::List(vec![])]),
            ),
        ]
        .into(),
    );
    world.emit("pulse", payload.clone()).unwrap();
    let events = world.drain_events();
    assert_eq!(events.len(), 1);
    for event in events {
        runtime.event(&mut world, event).unwrap();
    }
    assert_eq!(world.game_var("payload"), payload);
    runtime.destroy(&mut world, id).unwrap();
    assert_eq!(world.game_var("destroyed"), Value::Bool(true));
}

#[test]
fn reload_preserves_each_state_or_reports_reset_and_rolls_back_bad_edit() {
    let entry = r#"
        local shared = require("lib/counter")
        local module = { state = { value = 0 }, preserve_state = shared.preserve }
        function module.on_tick(dt)
            module.state.value += shared.step
            aether.set_game_var(aether.self().id, module.state.value)
        end
        return module
    "#;
    let (mut runtime, mut world, first) = setup(&[
        ("entry", entry),
        ("lib/counter", "return { step = 1, preserve = true }"),
    ]);
    let second = world.insert(TestEntity::default()).unwrap();
    for id in [first, second] {
        runtime.attach(id, "entry.luau").unwrap();
        runtime.start(&mut world, id).unwrap();
    }
    runtime.tick(&mut world, second, 0.0).unwrap();
    assert!(runtime.tick_all(&mut world, 0.0).is_empty());
    let report = runtime
        .reload_file("lib/counter", "return { step = 3, preserve = true }")
        .unwrap();
    assert_eq!(report.preserved_state, [first, second]);
    assert!(report.reset_state.is_empty());
    let error = runtime
        .reload_file("lib/counter", "\nreturn { step = }")
        .unwrap_err();
    assert_eq!(
        (error.kind, error.path.as_str(), error.line),
        (ErrorKind::Syntax, "lib/counter.luau", 2)
    );
    assert!(runtime.tick_all(&mut world, 0.0).is_empty());
    assert_eq!(world.game_var(&first.0.to_string()), Value::Integer(4));
    assert_eq!(world.game_var(&second.0.to_string()), Value::Integer(5));
    let report = runtime
        .reload_file("lib/counter", "return { step = 2, preserve = false }")
        .unwrap();
    assert_eq!(report.reset_state, [first, second]);
    assert!(report.preserved_state.is_empty());
    assert!(runtime.tick_all(&mut world, 0.0).is_empty());
    assert_eq!(world.game_var(&first.0.to_string()), Value::Integer(2));
    assert_eq!(world.game_var(&second.0.to_string()), Value::Integer(2));
}

#[test]
fn infinite_loop_reports_location_and_budget_resets_for_next_hook() {
    let source = "return {\n on_tick = function()\n  while true do end\n end,\n on_event = function() aether.set_game_var('alive', true) end,\n}";
    let (mut runtime, mut world, id) = setup(&[("loop", source)]);
    runtime.attach(id, "loop").unwrap();
    runtime.start(&mut world, id).unwrap();
    let error = runtime.tick(&mut world, id, 0.0).unwrap_err();
    assert_eq!(
        (error.kind, error.path.as_str(), error.line),
        (ErrorKind::InstructionBudget, "loop.luau", 3)
    );
    runtime
        .event(
            &mut world,
            Event {
                entity: id,
                name: "probe".into(),
                payload: Value::Nil,
            },
        )
        .unwrap();
    assert_eq!(world.game_var("alive"), Value::Bool(true));
}

#[test]
fn allocation_limit_is_a_script_error_and_does_not_break_other_instances() {
    let (mut runtime, mut world, id) = setup(&[
        ("alloc", "return { on_tick = function() local data = string.rep('x', 8 * 1024 * 1024); aether.log(data) end }"),
        ("healthy", "return { on_tick = function() aether.set_game_var('healthy', true) end }"),
    ]);
    let healthy = world.insert(TestEntity::default()).unwrap();
    for (entity, path) in [(id, "alloc"), (healthy, "healthy")] {
        runtime.attach(entity, path).unwrap();
        runtime.start(&mut world, entity).unwrap();
    }
    let errors = runtime.tick_all(&mut world, 0.0);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let (entity, error) = &errors[0];
    assert_eq!(
        (*entity, error.kind, error.path.as_str(), error.line),
        (id, ErrorKind::MemoryLimit, "alloc.luau", 1)
    );
    assert!(world.logs.is_empty());
    assert_eq!(world.game_var("healthy"), Value::Bool(true));
}

#[test]
fn deep_luau_recursion_reports_stack_error() {
    let project = ScriptProject::from_sources([(
        "recursive",
        "local function recur() return 1 + recur() end\nreturn { on_tick = recur }",
    )])
    .unwrap();
    let mut runtime = LuauRuntime::new(
        project,
        Limits {
            interrupts_per_call: 80_000,
            memory_bytes: 16 * 1024 * 1024,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut world = TestWorld::default();
    let id = world.insert(TestEntity::default()).unwrap();
    runtime.attach(id, "recursive").unwrap();
    runtime.start(&mut world, id).unwrap();
    let error = runtime.tick(&mut world, id, 0.0).unwrap_err();
    assert_eq!(
        (error.kind, error.path.as_str(), error.line),
        (ErrorKind::Runtime, "recursive.luau", 1)
    );
    assert!(error.message.contains("stack overflow"), "{error}");
}

#[test]
fn start_error_has_source_location_and_failed_instance_does_not_tick() {
    let source = r#"return {
        on_start = function()
            error("start failed")
        end,
        on_tick = function() aether.set_game_var("unexpected_tick", true) end,
    }"#;
    let (mut runtime, mut world, id) = setup(&[("start", source)]);
    runtime.attach(id, "start").unwrap();
    let error = runtime.start(&mut world, id).unwrap_err();
    assert_eq!(
        (error.kind, error.path.as_str(), error.line),
        (ErrorKind::Runtime, "start.luau", 3)
    );
    assert!(error.message.contains("start failed"));
    assert!(runtime.tick_all(&mut world, 0.0).is_empty());
    assert_eq!(world.game_var("unexpected_tick"), Value::Nil);
    runtime.attach(id, "start").unwrap();
}

#[test]
fn tick_can_despawn_self_and_destroy_runs_once_after_tick() {
    let source = r#"return {
        on_tick = function()
            aether.despawn(aether.self())
            assert(not aether.entity_exists(aether.self()))
            aether.set_game_var("last_hook", "tick")
        end,
        on_destroy = function()
            assert(aether.get_game_var("last_hook") == "tick")
            aether.set_game_var("last_hook", "destroy")
            aether.log("destroyed")
        end,
    }"#;
    let (mut runtime, mut world, id) = setup(&[("self_remove", source)]);
    runtime.attach(id, "self_remove").unwrap();
    runtime.start(&mut world, id).unwrap();
    runtime.tick(&mut world, id, 0.0).unwrap();
    runtime.tick(&mut world, id, 0.0).unwrap();
    runtime.destroy(&mut world, id).unwrap();
    assert!(!world.entity_exists(id));
    assert_eq!(world.game_var("last_hook"), Value::String("destroy".into()));
    assert_eq!(world.logs, [(id, "destroyed".into())]);
}

#[test]
fn event_storm_caps_deliveries_and_nested_emissions_wait_for_next_pump() {
    use crate::script_api::test_world::EVENT_CAPACITY;
    let source = r#"return {
        on_start = function() aether.listen("storm") end,
        on_tick = function()
            for i = 1, 2000 do aether.emit_event("storm", i) end
        end,
        on_event = function(name, payload)
            if payload == 1 then
                aether.emit_event(name, 9000)
            end
            aether.set_game_var("last", payload)
        end,
    }"#;
    let (mut runtime, mut world, id) = setup(&[("storm", source)]);
    runtime.attach(id, "storm").unwrap();
    runtime.start(&mut world, id).unwrap();
    let error = runtime.tick(&mut world, id, 0.0).unwrap_err();
    assert!(
        error.message.contains("event queue capacity exceeded"),
        "{error}"
    );
    let events = world.drain_events();
    assert_eq!(events.len(), EVENT_CAPACITY);
    for event in events {
        runtime.event(&mut world, event).unwrap();
    }
    assert_eq!(
        world.game_var("last"),
        Value::Integer(EVENT_CAPACITY as i64)
    );
    assert_eq!(
        world.drain_events(),
        [Event {
            entity: id,
            name: "storm".into(),
            payload: Value::Integer(9000),
        }]
    );
}

#[test]
fn require_rejects_outside_paths_and_cycles() {
    for target in [
        "../secret",
        "lib/../secret",
        "/secret",
        "C:/secret",
        "lib\\secret",
        "//share/secret",
    ] {
        let source = format!("return {{ on_start = function() require({target:?}) end }}");
        let (mut runtime, mut world, id) = setup(&[("entry", &source), ("secret", "return {}")]);
        runtime.attach(id, "entry").unwrap();
        let error = runtime.start(&mut world, id).unwrap_err();
        assert!(
            error.message.contains("project-relative script path"),
            "{target} accepted or gave {error}"
        );
    }
    let (mut runtime, _, id) = setup(&[
        ("entry", "return require('second')"),
        ("second", "return require('entry')"),
    ]);
    let error = runtime.attach(id, "entry").unwrap_err();
    assert!(error.message.contains("cyclic require"), "{error}");
}

#[test]
fn non_finite_transforms_leave_the_world_unchanged() {
    for field in [
        "t.translation = vector.create(0/0, 0, 0)",
        "t.scale = vector.create(math.huge, 1, 1)",
        "t.rotation = aether.quat(0, 0, 0, 0)",
    ] {
        let source = format!("return {{ on_tick = function() local id = aether.self(); local t = aether.get_transform(id); {field}; aether.set_transform(id, t) end }}");
        let (mut runtime, mut world, id) = setup(&[("transform", &source)]);
        let original = crate::script_api::Transform {
            translation: [4.0, 2.0, 1.0],
            ..Default::default()
        };
        world.set_transform(id, original).unwrap();
        runtime.attach(id, "transform").unwrap();
        runtime.start(&mut world, id).unwrap();
        let error = runtime.tick(&mut world, id, 0.0).unwrap_err();
        assert_eq!(error.kind, ErrorKind::Runtime, "{field}");
        assert_eq!(world.transform(id).unwrap(), original);
    }
}

#[test]
fn string_format_cannot_turn_address_into_game_state() {
    let source = r#"return {
        on_start = function() aether.set_game_var("scalar", ("%%* %*"):format(123)) end,
        on_tick = function() aether.set_game_var("address", ("%*"):format({})) end,
    }"#;
    let (mut runtime, mut world, id) = setup(&[("address", source)]);
    runtime.attach(id, "address").unwrap();
    runtime.start(&mut world, id).unwrap();
    assert_eq!(world.game_var("scalar"), Value::String("%* 123".into()));
    let error = runtime.tick(&mut world, id, 0.0).unwrap_err();
    assert!(error.message.contains("address-dependent formatting"));
    assert_eq!(world.game_var("address"), Value::Nil);
}

#[test]
fn removing_script_cancels_its_schedule_even_on_failed_start() {
    let source = r#"
        local function schedule()
            aether.set_timer(1, true, "timer")
            aether.listen("message")
            aether.emit_event("message", "queued")
        end
        return {
            on_start = schedule,
            on_destroy = schedule,
        }
    "#;
    let failing = source.replace(
        "on_start = schedule",
        "on_start = function() schedule(); error('boom') end",
    );
    let (mut runtime, mut world, id) = setup(&[("failing", &failing), ("healthy", source)]);
    runtime.attach(id, "failing").unwrap();
    assert!(runtime.start(&mut world, id).is_err());
    let after_start = world.drain_events();
    world.advance_tick().unwrap();
    assert!(after_start.is_empty());
    assert!(world.drain_events().is_empty());
    runtime.attach(id, "healthy").unwrap();
    runtime.start(&mut world, id).unwrap();
    runtime.destroy(&mut world, id).unwrap();
    world.advance_tick().unwrap();
    world.emit("message", Value::Bool(true)).unwrap();
    assert!(world.entity_exists(id));
    assert!(world.drain_events().is_empty());
}

#[test]
fn require_length_limit_applies_after_suffix_normalization() {
    let accepted = "a".repeat(235);
    let long = "a".repeat(236);
    assert!(ScriptProject::from_sources([(&long, "return {}")]).is_err());
    let (mut runtime, mut world, id) = setup(&[(&accepted, "return {}")]);
    runtime.attach(id, &accepted).unwrap();
    runtime.start(&mut world, id).unwrap();
}

#[test]
fn void_and_optional_binding_results_have_distinct_arities() {
    let (mut runtime, mut world, id) = setup(&[(
        "arity",
        r#"return {
        on_start = function()
            assert(select('#', aether.log("entered")) == 0)
            assert(select('#', aether.find_entity("missing")) == 1)
            assert(aether.find_entity("missing") == nil)
        end,
    }"#,
    )]);
    runtime.attach(id, "arity").unwrap();
    runtime.start(&mut world, id).unwrap();
    assert_eq!(world.logs, [(id, "entered".into())]);
}

#[test]
fn diagnostic_location_uses_traceback_before_user_error_text() {
    let source = r#"return {
        on_start = function()
            error("fake.luau:999: made up", 0)
        end,
    }"#;
    let (mut runtime, mut world, id) = setup(&[("actual", source)]);
    runtime.attach(id, "actual").unwrap();
    let error = runtime.start(&mut world, id).unwrap_err();
    assert_eq!((error.path.as_str(), error.line), ("actual.luau", 3));
}
