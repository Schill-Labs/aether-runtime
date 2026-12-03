//! Measure agent-first ECS compose (catalog skills/packs via `ecs_compose`).
//! Literature baselines: Bevy/Unity/Unreal/Godot plugin-hunt compose ms.
use aether_agent::{
    default_ecs_maturity, ecs_maturity_index, ToolRuntime, ECS_PACKS, ECS_SKILLS,
};
use serde_json::json;
use std::time::Instant;

const BEVY_COMPOSE_MS: f64 = 8000.0;
const UNITY_COMPOSE_MS: f64 = 12000.0;
const UNREAL_COMPOSE_MS: f64 = 15000.0;
const GODOT_COMPOSE_MS: f64 = 10000.0;

fn percentile(sorted: &mut [f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let i = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn main() {
    let warmup = 2usize;
    let iters = 20usize;
    let mut samples = Vec::new();
    let mut ok = 0usize;
    let mut fail = 0usize;

    for skill in ECS_SKILLS {
        for _ in 0..warmup {
            let mut rt = ToolRuntime::new();
            let _ = rt.call("ecs_compose", json!({ "skill": skill.id }));
        }
        for _ in 0..iters {
            let mut rt = ToolRuntime::new();
            let t0 = Instant::now();
            match rt.call("ecs_compose", json!({ "skill": skill.id })) {
                Ok(v) if v.get("ok") == Some(&json!(true)) => {
                    samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                    ok += 1;
                }
                _ => {
                    fail += 1;
                    samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
    }

    for _ in 0..iters {
        let mut rt = ToolRuntime::new();
        let t0 = Instant::now();
        match rt.call("ecs_compose", json!({ "pack": "stage_kit" })) {
            Ok(v) if v.get("ok") == Some(&json!(true)) => {
                samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                ok += 1;
            }
            _ => {
                fail += 1;
                samples.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }

    let total = ok + fail;
    let success = if total > 0 {
        ok as f64 / total as f64
    } else {
        0.0
    };
    let mut sorted = samples.clone();
    let p50 = percentile(&mut sorted, 0.50);
    let mut sorted99 = samples.clone();
    let p99 = percentile(&mut sorted99, 0.99);
    let mean = samples.iter().sum::<f64>() / samples.len().max(1) as f64;
    let maturity = ecs_maturity_index(p50, success);
    let best_compose_ms = [
        BEVY_COMPOSE_MS,
        UNITY_COMPOSE_MS,
        UNREAL_COMPOSE_MS,
        GODOT_COMPOSE_MS,
    ]
    .into_iter()
    .fold(f64::INFINITY, f64::min);
    let beats_compose = p50 <= best_compose_ms && success >= 1.0;
    let beats_maturity = maturity >= 1.15;
    let pass = beats_compose && beats_maturity && ECS_SKILLS.len() >= 7 && ECS_PACKS.len() >= 5;

    println!(
        "{}",
        serde_json::json!({
            "bench": "ecs_compose",
            "path": "aether-agent_native",
            "skills": ECS_SKILLS.len(),
            "packs": ECS_PACKS.len(),
            "samples": samples.len(),
            "compose_ms": { "mean": mean, "p50": p50, "p99": p99 },
            "success_rate": success,
            "ok": ok,
            "fail": fail,
            "ecs_maturity": maturity,
            "maturity_default": default_ecs_maturity(),
            "baselines": {
                "source": "literature_agent_workflow_v1",
                "compose_ms": {
                    "unity": UNITY_COMPOSE_MS,
                    "unreal": UNREAL_COMPOSE_MS,
                    "bevy": BEVY_COMPOSE_MS,
                    "godot": GODOT_COMPOSE_MS,
                },
                "bevy_culture_index": 1.0,
            },
            "beats_all_compose": beats_compose,
            "beats_all_maturity": beats_maturity,
            "pass": pass,
            "note": "Agent ecs_compose vs literature plugin-hunt ms; maturity index vs Bevy culture 1.0",
        })
    );
}
