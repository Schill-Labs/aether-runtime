//! IkIntent bench — ik_intent goal+seal vs Control Rig literature.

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
        "id": "hero",
        "bone": "hand_r",
        "x": 0.5,
        "y": 1.2,
        "z": -0.1
    });
    for _ in 0..8 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call("ik_intent", args.clone());
    }
    let mut ms = Vec::with_capacity(64);
    let mut index = 0.0;
    for _ in 0..64 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let out = rt.call("ik_intent", args.clone()).expect("ik_intent");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["ik_intent_index"].as_f64().unwrap_or(index);
        assert_eq!(out["ok"], true);
        assert!(out["ik_hash"].as_str().is_some());
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let out = json!({
        "bench": "ik_intent",
        "goal_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "ik_intent_index": index,
        "beats_all": index >= 0.90 && p50 < 50.0,
        "margin_vs_control_rig": index - 0.32,
        "technique": "ik_intent",
        "not": "control_rig",
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
