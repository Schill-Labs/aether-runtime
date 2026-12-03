//! Speculative probe + budget_observe + seal — agent-first invention benches.

use aether_agent::ToolRuntime;
use serde_json::json;
use std::time::Instant;

fn main() {
    let mut rt = ToolRuntime::new();
    for i in 0..500 {
        let _ = rt.call(
            "spawn",
            json!({ "kind": "orb", "x": (i as f32) * 0.2, "z": (i as f32) * 0.1 }),
        );
    }

    // warmup
    for _ in 0..200 {
        let _ = rt.call("budget_observe", json!({ "token_budget": 256 }));
    }

    let n = 2_000u32;
    let t0 = Instant::now();
    for _ in 0..n {
        let _ = rt.call("budget_observe", json!({ "token_budget": 256 }));
    }
    let budget_ns = t0.elapsed().as_nanos() as f64 / f64::from(n);

    let dig = rt
        .call("budget_observe", json!({ "token_budget": 256 }))
        .unwrap();
    let tokens = dig["tokens_est"].as_u64().unwrap_or(0);
    let pruned = dig["pruned"].as_u64().unwrap_or(0);

    let full = rt
        .call("observe", json!({ "compact": false, "limit": 64 }))
        .unwrap();
    let full_chars = serde_json::to_string(&full).unwrap().len();
    let full_tokens = full_chars.div_ceil(4);

    let branches = json!({
        "token_budget": 256,
        "branches": (0..8).map(|i| json!({
            "id": format!("b{i}"),
            "steps": [
                { "tool": "spawn", "args": { "kind": "crystal", "x": i as f32, "z": 1.0 } },
                { "tool": "set_mood", "args": { "mood": "neon" } }
            ]
        })).collect::<Vec<_>>(),
    });

    for _ in 0..20 {
        let _ = rt.call("probe", branches.clone());
    }
    let t1 = Instant::now();
    let rounds = 200u32;
    for _ in 0..rounds {
        let _ = rt.call("probe", branches.clone());
    }
    let probe_us = t1.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(rounds);

    let seal_args = json!({
        "steps": [
            { "tool": "spawn", "args": { "kind": "tower", "x": 7.0 } }
        ],
        "token_budget": 256,
        "on_fail": "rollback",
        "expect_hash": "00000000"
    });
    for _ in 0..50 {
        let _ = rt.call("seal", seal_args.clone());
    }
    let t2 = Instant::now();
    let seal_n = 500u32;
    for _ in 0..seal_n {
        let _ = rt.call("seal", seal_args.clone());
    }
    let seal_us = t2.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(seal_n);

    println!(
        "aether-agent probe_seal: budget_observe_ns={budget_ns:.1} tokens_est={tokens} pruned={pruned} full_observe_tokens≈{full_tokens} probe_8branch_us={probe_us:.1} seal_rollback_us={seal_us:.1} entities={}",
        rt.world.size()
    );
}
