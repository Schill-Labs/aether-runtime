//! SkillLatch bench — steps-to-playable vs Unity 7 CLI literature + index margin.

use aether_agent::ToolRuntime;
use serde_json::json;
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

fn main() -> ExitCode {
    let mut rt = ToolRuntime::new();
    let args = json!({
        "goal": "neon yard with cinematic camera",
        "human_steps": [{ "tool": "set_mood", "args": { "name": "neon" } }],
        "execute": true,
    });
    for _ in 0..4 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call("skill_latch", args.clone());
    }
    let mut ms = Vec::with_capacity(48);
    let mut index = 0.0;
    let mut outer = 1.0;
    for _ in 0..48 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let out = rt.call("skill_latch", args.clone()).expect("skill_latch");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["skill_latch_index"].as_f64().unwrap_or(index);
        outer = out["outer_steps"].as_f64().unwrap_or(outer);
        assert_eq!(out["beats_unity7"], true);
        assert_eq!(out["executed_ok"], true);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let unity7_cli = 9.0_f64;
    let out = json!({
        "bench": "skill_latch",
        "latch_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "outer_steps": outer,
        "unity7_cli_steps_literature": unity7_cli,
        "steps_reduction_vs_unity7": unity7_cli / outer.max(0.001),
        "skill_latch_index": index,
        "beats_unity7": index - 0.42 >= 0.15,
        "beats_all": index >= 0.90 && outer * 2.0 <= unity7_cli && p50 < 50.0,
        "margin_vs_unity7": index - 0.42,
        "invention": "skill_latch",
        "pass": index - 0.42 >= 0.15 && outer * 2.0 <= unity7_cli,
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["pass"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
