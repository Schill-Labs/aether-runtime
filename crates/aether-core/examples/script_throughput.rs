//! Gameplay script throughput through the real fixed-step sim.
//!
//! Every scripted entity ticks `on_tick` once per frame through `step_sim_tick` (scene, physics,
//! timers, events and all). Reports milliseconds per frame, so the budget is read directly
//! against 16.67 ms at 60 Hz.
//!
//! Reproduce (the numbers are only meaningful in release):
//!
//! ```text
//! cargo run --release -p aether-core --example script_throughput --offline --locked
//! cargo run --release -p aether-core --example script_throughput --offline --locked -- 10000 120
//! ```

use aether_core::physics_parry::ParryPhysicsWorld;
use aether_core::sim::{step_sim_tick, SimInput, SimRuntimeState, FIXED_DT};
use aether_core::world_doc::{
    EntityId, PhysicsComponentRef, PrefabDef, PrefabEntitySpec, ScriptComponentRef, Transform,
    UnifiedScene,
};
use std::time::Instant;

const COUNTER: &str = r#"
local m = { state = { n = 0 } }
function m.on_tick(dt) m.state.n += 1 end
return m
"#;

const MOVER: &str = r#"
local m = { state = { n = 0 } }
function m.on_tick(dt)
    local me = aether.self()
    local t = aether.get_transform(me)
    t.translation += vector.create(0.01, 0, 0)
    aether.set_transform(me, t)
    m.state.n += 1
end
return m
"#;

const SPAWNER: &str = r#"
local m = { state = { n = 0 } }
function m.on_tick(dt)
    m.state.n += 1
    if m.state.n % 2 == 0 then
        aether.spawn_prefab("bolt", aether.get_transform(aether.self()))
    end
end
return m
"#;

const BOLT: &str = r#"
local m = { state = { age = 0 } }
function m.on_tick() m.state.age += 1 if m.state.age >= 3 then aether.despawn(aether.self()) end end
return m
"#;

struct Run {
    scene: UnifiedScene,
    parry: ParryPhysicsWorld,
    rt: SimRuntimeState,
    input: SimInput,
}

impl Run {
    fn new(count: usize, sources: &[(&str, &str)], script: &str) -> Self {
        let mut rt = SimRuntimeState::new(1);
        rt.gameplay.state.quiet_errors = true;
        for (path, text) in sources {
            rt.gameplay.add_source(path, text).unwrap();
        }
        let mut scene = UnifiedScene::new("throughput");
        scene.ground_plane_y = None;
        for i in 0..count {
            let id = scene.spawn(format!("e{i}"));
            let entity = scene.get_mut(id).unwrap();
            entity.transform.translation = [(i % 100) as f32, 0.0, (i / 100) as f32];
            entity.script = Some(ScriptComponentRef {
                script_id: script.to_owned(),
                source_path: Some(script.to_owned()),
                ..ScriptComponentRef::default()
            });
        }
        Self {
            scene,
            parry: ParryPhysicsWorld::new([0.0; 3]),
            rt,
            input: SimInput::default(),
        }
    }

    fn tick(&mut self) {
        step_sim_tick(
            &mut self.scene,
            &mut self.parry,
            &[],
            &mut self.rt,
            &self.input,
            FIXED_DT,
        )
        .unwrap();
    }
}

fn report(name: &str, count: usize, frames: &mut [f64]) {
    frames.sort_by(f64::total_cmp);
    let mean = frames.iter().sum::<f64>() / frames.len() as f64;
    let p95 = frames[(frames.len() * 95 / 100).min(frames.len() - 1)];
    println!(
        "{name}: scripted_entities={count} frames={} mean_ms_per_frame={mean:.3} p95_ms={p95:.3} max_ms={:.3} ns_per_script_tick={:.0}",
        frames.len(),
        frames[frames.len() - 1],
        mean * 1.0e6 / count as f64,
    );
}

fn measure(name: &str, mut run: Run, count: usize, frames: usize) -> Run {
    // The first tick attaches and starts every script; it is reported separately.
    let started = Instant::now();
    run.tick();
    println!(
        "{name}: first tick (attach + on_start for {count} scripts) = {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    for _ in 0..10 {
        run.tick();
    }
    let mut times = Vec::with_capacity(frames);
    for _ in 0..frames {
        let started = Instant::now();
        run.tick();
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    report(name, count, &mut times);
    assert_eq!(run.rt.gameplay.state.stats.script_errors, 0);
    run
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let count: usize = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(10_000);
    let frames: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(120);
    println!(
        "entities={count} frames={frames} debug_assertions={} (budget at 60 Hz: 16.67 ms/frame)",
        cfg!(debug_assertions)
    );

    let run = measure(
        "counter (one table increment per tick)",
        Run::new(count, &[("counter.luau", COUNTER)], "counter.luau"),
        count,
        frames,
    );
    println!(
        "  shared Luau heap: {:.1} MiB for {} instances",
        run.rt.gameplay.script_memory_bytes() as f64 / (1024.0 * 1024.0),
        run.rt.gameplay.script_count()
    );

    measure(
        "mover (get_transform + set_transform per tick)",
        Run::new(count, &[("mover.luau", MOVER)], "mover.luau"),
        count,
        frames,
    );

    // Spawn/despawn churn: every second tick each of `spawners` entities fires a bolt that
    // lives three ticks. Compare a pooled prefab against an unpooled one.
    let spawners = (count / 20).max(1);
    for pooled in [false, true] {
        let mut run = Run::new(spawners, &[("spawner.luau", SPAWNER), ("bolt.luau", BOLT)], "spawner.luau");
        let mut tags = std::collections::BTreeSet::new();
        tags.insert("script:bolt.luau".to_owned());
        if pooled {
            tags.insert("pooled".to_owned());
        }
        run.scene.prefabs.insert(
            "bolt".into(),
            PrefabDef {
                name: "bolt".into(),
                entities: vec![PrefabEntitySpec {
                    name: "bolt".into(),
                    parent_index: None,
                    transform: Transform::default(),
                    tags,
                    mesh: None,
                    material: None,
                    light: None,
                    physics: Some(PhysicsComponentRef::default()),
                }],
            },
        );
        let label = if pooled { "spawn churn, pooled" } else { "spawn churn, unpooled" };
        let run = measure(label, run, spawners, frames);
        let stats = run.rt.gameplay.state.stats;
        println!(
            "  spawned={} pool_reuses={} despawned={} live_entities={}",
            stats.spawned,
            stats.pool_reuses,
            stats.despawned,
            run.scene.entities.len()
        );
    }

    // Hot reload: edit one script that all `count` instances run.
    let mut run = Run::new(count, &[("counter.luau", COUNTER)], "counter.luau");
    run.tick();
    let edited = COUNTER.replace("+= 1", "+= 2");
    let started = Instant::now();
    run.rt.gameplay.add_source("counter.luau", &edited).unwrap();
    let reload_ms = started.elapsed().as_secs_f64() * 1000.0;
    let record = run.rt.gameplay.reloads.last().unwrap();
    println!(
        "hot reload of one script file shared by {count} instances: {reload_ms:.1} ms ({} instances restaged, state preserved for {})",
        record.instances, record.preserved_state
    );
    run.tick();
    assert!(run.scene.get(EntityId(1)).is_some());
}
