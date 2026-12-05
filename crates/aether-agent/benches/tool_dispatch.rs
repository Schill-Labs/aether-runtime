//! CI-friendly ToolRuntime benches — agent-loop dominance evidence.
//!
//! Emits one JSON object (stdout). Exit 1 if gates fail.
//! Measures: ping RTT p50/p99, observe digest tokens, plan→world_hash verify loop.
//! Verify path uses pooled undo + compact FNV (SoA centi pack) in ToolRuntime.

use aether_agent::{plan_goal, PlanStep, ToolRuntime};
use aether_core::bench_support::{comparisons_json, engine_comparisons, Direction, ReferenceSet};
use serde_json::{json, Value};
use std::process::ExitCode;
use std::time::Instant;

fn percentile(xs: &mut [f64], p: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((xs.len() as f64 - 1.0) * p).round() as usize;
    xs[i.min(xs.len() - 1)]
}

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn round6(n: f64) -> f64 {
    (n * 1_000_000.0).round() / 1_000_000.0
}

fn sample_rtt_ms(rt: &mut ToolRuntime, tool: &str, args: Value, n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let t0 = Instant::now();
        let _ = rt.call(tool, args.clone());
        out.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    out
}

fn estimate_tokens(v: &Value) -> usize {
    let s = serde_json::to_string(v).unwrap_or_default();
    s.len().div_ceil(4)
}

fn main() -> ExitCode {
    let mut rt = ToolRuntime::new();

    // Seed a small world so observe/hash are non-trivial.
    rt.call("clear", json!({ "all": true })).ok();
    for i in 0..32 {
        let _ = rt.call(
            "spawn",
            json!({ "kind": "orb", "x": (i as f32) * 0.1, "z": (i as f32) * 0.05 }),
        );
    }

    // Warmup (not measured).
    for _ in 0..2_000 {
        let _ = rt.call("ping", json!({}));
        let _ = rt.call("observe", json!({ "digest": true, "limit": 16 }));
    }

    let samples = 5_000usize;

    let mut ping = sample_rtt_ms(&mut rt, "ping", json!({}), samples);
    let ping_p50 = percentile(&mut ping.clone(), 0.50);
    let ping_p99 = percentile(&mut ping, 0.99);
    let ping_mean = mean(&ping);

    let mut observe = sample_rtt_ms(
        &mut rt,
        "observe",
        json!({ "digest": true, "limit": 16 }),
        samples,
    );
    let observe_p50 = percentile(&mut observe.clone(), 0.50);
    let observe_p99 = percentile(&mut observe, 0.99);
    let observe_mean = mean(&observe);

    let compact = rt
        .call("observe", json!({ "compact": true, "limit": 16 }))
        .unwrap();
    let digest = rt
        .call("observe", json!({ "digest": true, "limit": 16 }))
        .unwrap();
    let full = rt
        .call("observe", json!({ "compact": false, "limit": 16 }))
        .unwrap();
    let compact_bytes = serde_json::to_string(&compact).unwrap().len();
    let digest_bytes = serde_json::to_string(&digest).unwrap().len();
    let full_bytes = serde_json::to_string(&full).unwrap().len();
    let observe_tokens = estimate_tokens(&digest);

    // plan → world_hash verify loop: compile plan, then checkpoint/mutate/hash/undo/hash.
    let plan = plan_goal("closed loop verify world hash");
    let plan_steps = plan["steps"].as_array().cloned().unwrap_or_default();
    let plan_uses_digest = plan_steps.iter().all(|s| {
        s["tool"] != "observe" || s["args"]["digest"].as_bool() == Some(true)
    });
    let plan_has_verify = plan_steps.iter().any(|s| s["tool"] == "world_hash")
        && plan_steps.iter().any(|s| s["tool"] == "undo_checkpoint");

    let verify_iters = 1_000usize;
    let mut verify_ms = Vec::with_capacity(verify_iters);
    for i in 0..verify_iters {
        let t0 = Instant::now();
        let _ = rt.call("undo_checkpoint", json!({ "label": "agent_verify" }));
        let id = rt.world.values().next().map(|e| e.id).unwrap_or(1);
        let _ = rt.call(
            "set_transform",
            json!({ "id": id, "x": (i as f32) * 0.01 }),
        );
        let h1 = rt.call("world_hash", json!({})).unwrap();
        let _ = rt.call("undo", json!({}));
        let h2 = rt.call("world_hash", json!({})).unwrap();
        let _ = (h1, h2);
        verify_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let verify_p50 = percentile(&mut verify_ms.clone(), 0.50);
    let verify_p99 = percentile(&mut verify_ms, 0.99);
    let verify_mean = mean(&verify_ms);

    // Also time plan compile + run_steps once as a batch path.
    let steps: Vec<PlanStep> = plan_steps
        .iter()
        .filter_map(|s| {
            Some(PlanStep {
                tool: s["tool"].as_str()?.into(),
                args: s.get("args").cloned().unwrap_or(json!({})),
            })
        })
        .collect();
    let t_plan = Instant::now();
    let _ = plan_goal("closed loop verify world hash");
    let plan_compile_ms = t_plan.elapsed().as_secs_f64() * 1000.0;
    rt.call("clear", json!({ "all": true })).ok();
    for i in 0..8 {
        let _ = rt.call(
            "spawn",
            json!({ "kind": "crystal", "x": i as f32, "z": 0.0 }),
        );
    }
    let t_run = Instant::now();
    let _ = rt.run_steps(&steps);
    let plan_run_ms = t_run.elapsed().as_secs_f64() * 1000.0;

    // Lean InstanceSoa 5k fill (scorecard `instanced_fill_5k_ms`).
    for _ in 0..20 {
        let _ = rt.call("burst_spawn", json!({ "count": 5000, "radius": 20 }));
    }
    let fill_iters = 100usize;
    let mut fill_ms_samples = Vec::with_capacity(fill_iters);
    for _ in 0..fill_iters {
        let v = rt
            .call("burst_spawn", json!({ "count": 5000, "radius": 20 }))
            .expect("burst");
        fill_ms_samples.push(v["ms"].as_f64().unwrap_or(0.0));
    }
    let fill_mean = mean(&fill_ms_samples);
    let fill_p50 = percentile(&mut fill_ms_samples.clone(), 0.50);
    let fill_within_budget = fill_p50 <= 2.0; // absolute 2 ms budget, not a competitor comparison

    // Competitor numbers: estimates only (bench/reference/engines.json), labelled in the output.
    let refs = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "engines.json")
        .expect("bench/reference/engines.json");
    let cmp = |metric: &str, ours: f64| {
        comparisons_json(
            &engine_comparisons(&refs, metric, ours, Direction::LowerIsBetter)
                .expect("reference metric"),
        )
    };
    let baselines = json!({
        "kind": "estimate",
        "basis": "measured-vs-estimate",
        "source_file": "bench/reference/engines.json",
        "agent_rtt_ms": cmp("agent_rtt_ms", ping_p50),
        "observe_tokens": cmp("observe_tokens", observe_tokens as f64),
        "verify_loop_ms": cmp("verify_loop_ms", verify_p50),
        "instanced_fill_5k_ms": cmp("instanced_fill_5k_ms", fill_p50),
    });

    let gates = json!({
        "ping_p50_ms_lt": 0.05,
        "ping_p99_ms_lt": 0.2,
        "observe_p50_ms_lt": 0.5,
        "observe_tokens_lt": 250,
        "verify_p50_ms_lt": 5.0,
        "digest_lt_compact": true,
        "instanced_fill_5k_ms_lt": 2.0,
        "compact_lt_full": true,
        "plan_verify_tools": true,
        "plan_observe_digest": true,
    });

    let pass = ping_p50 < 0.05
        && ping_p99 < 0.2
        && observe_p50 < 0.5
        && observe_tokens < 250
        && verify_p50 < 5.0
        && digest_bytes < compact_bytes
        && fill_within_budget
        && compact_bytes < full_bytes
        && plan_has_verify
        && plan_uses_digest;

    // Agent motion recipe + PoseSeal: define → blend → play → pose_seal → hash.
    rt.call("clear", json!({ "all": true })).ok();
    let stub = rt
        .call("load_gltf", json!({ "url": "stub://idle,walk,run" }))
        .unwrap();
    let sid = stub["id"].as_i64().unwrap();
    let t_motion = Instant::now();
    let motion_iters = 2_000usize;
    for _ in 0..motion_iters {
        let _ = rt.call(
            "clip_recipe",
            json!({
                "id": sid,
                "recipe": "loco",
                "idle": "idle",
                "walk": "walk",
                "run": "run",
                "param": "speed"
            }),
        );
        let _ = rt.call(
            "clip_blend",
            json!({ "id": sid, "param": "speed", "value": 0.7 }),
        );
        let _ = rt.call(
            "clip_play",
            json!({ "id": sid, "node": "Locomotion", "force": true }),
        );
        let _ = rt.call("pose_seal", json!({ "id": sid, "t": 0.25 }));
        let _ = rt.call("world_hash", json!({}));
    }
    let motion_recipe_us = t_motion.elapsed().as_secs_f64() * 1_000_000.0 / motion_iters as f64;

    let result = json!({
        "bench": "aether-agent/tool_dispatch",
        "runtime": "ToolRuntime",
        "dispatch_path": "in-memory ToolRuntime (HashMap world); not the editor / host dispatch",
        "samples": samples,
        "verify_iters": verify_iters,
        "ping_rtt_ms": {
            "mean": round6(ping_mean),
            "p50": round6(ping_p50),
            "p99": round6(ping_p99),
        },
        "observe_digest_ms": {
            "mean": round6(observe_mean),
            "p50": round6(observe_p50),
            "p99": round6(observe_p99),
        },
        "observe_tokens": observe_tokens,
        "observe_digest_bytes": digest_bytes,
        "observe_compact_bytes": compact_bytes,
        "observe_full_bytes": full_bytes,
        "verify_loop_ms": {
            "mean": round6(verify_mean),
            "p50": round6(verify_p50),
            "p99": round6(verify_p99),
            "path": "undo_checkpoint → set_transform → world_hash → undo → world_hash",
            "impl": "compact_fnv+soa+checkpoint_pool",
        },
        "instanced_fill_5k_ms": {
            "mean": round6(fill_mean),
            "p50": round6(fill_p50),
            "within_2ms_budget": fill_within_budget,
            "backend": "instance_soa",
        },
        "plan_compile_ms": round6(plan_compile_ms),
        "plan_run_steps_ms": round6(plan_run_ms),
        "plan_tools": steps.iter().map(|s| s.tool.clone()).collect::<Vec<_>>(),
        "plan_has_verify": plan_has_verify,
        "plan_observe_digest": plan_uses_digest,
        "motion_recipe_us": round6(motion_recipe_us),
        "baselines": baselines,
        "gates": gates,
        "pass": pass,
        "note": "Measured in-process ToolRuntime digest observe + compact FNV verify. Competitor numbers are estimates (measured-vs-estimate); see bench/reference/engines.json.",
    });

    println!("{}", serde_json::to_string_pretty(&result).unwrap());
    if pass {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
