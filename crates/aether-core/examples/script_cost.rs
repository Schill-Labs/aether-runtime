use aether_core::scene::LogicTrigger;
use aether_core::script_api::test_world::{TestEntity, TestWorld};
use aether_core::script_api::{Binding, EntityId, Event, ScriptWorld, Value};
use aether_core::script_luau::{Limits, LuauRuntime, ScriptProject};
use aether_core::scripting::{ScriptBytecode, ScriptCompiler, ScriptVm, ScriptWorldHost};
use std::hint::black_box;
use std::time::{Duration, Instant};

const ENTITIES: usize = 1000;
const TICKS: usize = 600;
const WARMUP: usize = 20;
const DT: f64 = 1.0 / 60.0;

fn luau_source(increment: &str) -> String {
    format!(
        r#"
        local script = {{ state = {{ counter = 0 }} }}
        function script.on_tick(_dt)
            script.state.counter += {increment}
        end
        function script.on_event(name, _payload)
            aether.set_game_var(name, script.state.counter)
        end
        return script
        "#
    )
}

fn luau_ticks(runtime: &mut LuauRuntime, world: &mut TestWorld, ids: &[EntityId], ticks: usize) {
    for _ in 0..ticks {
        for &id in ids {
            runtime.tick(world, id, DT).unwrap();
        }
    }
}

fn read_counter(runtime: &mut LuauRuntime, world: &mut TestWorld, entity: EntityId) -> Value {
    runtime
        .event(
            world,
            Event {
                entity,
                name: "bench_counter".into(),
                payload: Value::Nil,
            },
        )
        .unwrap();
    world.game_var("bench_counter")
}

fn vm_ticks(
    vms: &mut [ScriptVm],
    code: &ScriptBytecode,
    world: &mut TestWorld,
    ids: &[EntityId],
    ticks: usize,
) {
    for _ in 0..ticks {
        for (vm, &id) in vms.iter_mut().zip(ids) {
            let mut host = ScriptWorldHost::new(world, id);
            vm.run_trigger(code, &LogicTrigger::Tick, &mut host)
                .unwrap();
        }
    }
}

fn rust_ticks(states: &mut [f32], ticks: usize) {
    fn tick(state: &mut f32, increment: f32) {
        *state += increment;
    }
    for _ in 0..ticks {
        for state in &mut *states {
            tick(black_box(state), black_box(1.0));
        }
    }
}

fn timed(run: impl FnOnce()) -> Duration {
    let start = Instant::now();
    run();
    start.elapsed()
}

fn metric(name: &str, elapsed: Duration, calls: usize) {
    println!(
        "{name} total_ns={} calls={calls} ns_per_call={:.3}",
        elapsed.as_nanos(),
        elapsed.as_nanos() as f64 / calls as f64
    );
}

fn measure_binding(runtime: &mut LuauRuntime, world: &mut TestWorld, id: EntityId, calls: usize) {
    const ACTION: &str = "measure";
    world.actions.insert((id, ACTION.into()), 1.0);
    let value_args = [Value::String(ACTION.into())];
    let direct = |world: &mut TestWorld, count: usize| {
        let mut sum = 0.0;
        for _ in 0..count {
            sum += black_box(f64::from(
                world.input_action(black_box(id), black_box(ACTION)),
            ));
        }
        assert_eq!(sum, count as f64);
    };
    let binding = |world: &mut TestWorld, count: usize| {
        let mut sum = 0.0;
        for _ in 0..count {
            let result = Binding::Input
                .call(world, black_box(id), black_box(&value_args))
                .unwrap();
            let Value::Number(value) = black_box(result) else {
                panic!("expected action value")
            };
            sum += value;
        }
        assert_eq!(sum, count as f64);
    };
    direct(world, WARMUP * ENTITIES);
    binding(world, WARMUP * ENTITIES);
    metric("input_direct", timed(|| direct(world, calls)), calls);
    metric(
        "input_shared_binding",
        timed(|| binding(world, calls)),
        calls,
    );

    runtime.attach(id, "binding").unwrap();
    runtime.start(world, id).unwrap();
    luau_ticks(runtime, world, &[id], WARMUP * ENTITIES);
    let bound = timed(|| luau_ticks(runtime, world, &[id], calls));
    assert_eq!(
        read_counter(runtime, world, id),
        Value::Integer((calls + WARMUP * ENTITIES) as i64)
    );
    runtime.destroy(world, id).unwrap();

    runtime.attach(id, "control").unwrap();
    runtime.start(world, id).unwrap();
    luau_ticks(runtime, world, &[id], WARMUP * ENTITIES);
    let control = timed(|| luau_ticks(runtime, world, &[id], calls));
    assert_eq!(
        read_counter(runtime, world, id),
        Value::Integer((calls + WARMUP * ENTITIES) as i64)
    );
    metric("luau_single_entity_bound", bound, calls);
    metric("luau_single_entity_control", control, calls);
}

fn main() {
    let calls = ENTITIES * TICKS;
    println!(
        "entities={ENTITIES} ticks={TICKS} warmup_ticks={WARMUP} debug_assertions={}",
        cfg!(debug_assertions)
    );
    let project = ScriptProject::from_sources([
        ("counter", luau_source("1")),
        ("control", luau_source("1")),
        ("binding", luau_source("aether.input_action(\"measure\")")),
    ])
    .unwrap();
    let mut runtime = LuauRuntime::new(project, Limits::default()).unwrap();
    let mut world = TestWorld::default();
    let ids: Vec<_> = (0..ENTITIES)
        .map(|_| {
            let id = world.insert(TestEntity::default()).unwrap();
            runtime.attach(id, "counter").unwrap();
            runtime.start(&mut world, id).unwrap();
            id
        })
        .collect();
    luau_ticks(&mut runtime, &mut world, &ids, WARMUP);
    metric(
        "luau",
        timed(|| luau_ticks(&mut runtime, &mut world, &ids, TICKS)),
        calls,
    );
    let total = (WARMUP + TICKS) as i64;
    for &id in &ids {
        assert_eq!(
            read_counter(&mut runtime, &mut world, id),
            Value::Integer(total)
        );
    }

    let code =
        ScriptCompiler::compile_source("var counter = 0; on tick { counter = counter + 1; }")
            .unwrap();
    let mut vms = vec![ScriptVm::new(); ENTITIES];
    vm_ticks(&mut vms, &code, &mut world, &ids, WARMUP);
    metric(
        "script_vm",
        timed(|| vm_ticks(&mut vms, &code, &mut world, &ids, TICKS)),
        calls,
    );
    assert!(vms.iter().all(|vm| vm.vars["counter"] == total as f32));

    let mut states = vec![0.0; ENTITIES];
    rust_ticks(&mut states, WARMUP);
    metric(
        "plain_rust",
        timed(|| rust_ticks(&mut states, TICKS)),
        calls,
    );
    assert!(states.iter().all(|state| *state == total as f32));

    let edited = luau_source("2");
    let start = Instant::now();
    let report = runtime.reload_file("counter", edited).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(report.preserved_state, ids);
    assert!(report.reset_state.is_empty());
    luau_ticks(&mut runtime, &mut world, &ids, 1);
    for &id in &ids {
        assert_eq!(
            read_counter(&mut runtime, &mut world, id),
            Value::Integer(total + 2)
        );
    }
    metric("reload_one_file", elapsed, 1);

    let id = world.insert(TestEntity::default()).unwrap();
    measure_binding(&mut runtime, &mut world, id, calls);
}
