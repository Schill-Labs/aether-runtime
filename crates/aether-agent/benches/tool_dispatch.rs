//! Tool dispatch RTT + batch plan steps (native in-process).

use aether_agent::{PlanStep, ToolRuntime};
use serde_json::json;
use std::time::Instant;

fn main() {
    let mut rt = ToolRuntime::new();
    // warmup
    for _ in 0..1_000 {
        let _ = rt.call("ping", json!({}));
    }

    let n = 50_000u32;
    let t0 = Instant::now();
    for _ in 0..n {
        let _ = rt.call("ping", json!({}));
    }
    let ping_ns = t0.elapsed().as_nanos() as f64 / f64::from(n);

    rt.call("clear", json!({ "all": true })).ok();
    let t1 = Instant::now();
    for i in 0..2_000 {
        let _ = rt.call(
            "spawn",
            json!({ "kind": "orb", "x": (i as f32) * 0.1, "z": (i as f32) * 0.05 }),
        );
    }
    let spawn_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let t2 = Instant::now();
    for _ in 0..10_000 {
        let _ = rt.call("observe", json!({ "compact": true, "limit": 16 }));
    }
    let observe_ns = t2.elapsed().as_nanos() as f64 / 10_000.0;

    let t3 = Instant::now();
    for _ in 0..10_000 {
        let _ = rt.call("world_hash", json!({}));
    }
    let hash_ns = t3.elapsed().as_nanos() as f64 / 10_000.0;

    let steps: Vec<PlanStep> = (0..64)
        .map(|i| PlanStep {
            tool: "spawn".into(),
            args: json!({ "kind": "crystal", "x": i as f32, "z": 0.0 }),
        })
        .collect();
    rt.call("clear", json!({ "all": true })).ok();
    let t4 = Instant::now();
    let _ = rt.run_steps(&steps);
    let batch_us = t4.elapsed().as_secs_f64() * 1_000_000.0;

    println!(
        "aether-agent tool_dispatch: ping_ns={ping_ns:.1} spawn_2000_ms={spawn_ms:.3} observe_ns={observe_ns:.1} world_hash_ns={hash_ns:.1} batch_64_us={batch_us:.1} entities={}",
        rt.world.size()
    );
}
