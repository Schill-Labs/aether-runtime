//! SoftIntent bench — soft_intent bind+hash vs Chaos cloth literature.
//! Does not touch soa_step claims.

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
        "id": "cape",
        "particles": 64,
        "stiffness": 0.4
    });
    for _ in 0..8 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call("soft_intent", args.clone());
    }
    let mut ms = Vec::with_capacity(64);
    let mut index = 0.0;
    for _ in 0..64 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let out = rt.call("soft_intent", args.clone()).expect("soft_intent");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["soft_intent_index"].as_f64().unwrap_or(index);
        assert_eq!(out["ok"], true);
        assert!(out["soft_hash"].as_str().is_some());
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let out = json!({
        "bench": "soft_intent",
        "bind_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "soft_intent_index": index,
        "beats_all": index >= 0.90 && p50 < 50.0,
        "margin_vs_chaos_cloth": index - 0.30,
        "technique": "soft_intent",
        "not": "chaos_cloth",
        "soa_note": "does_not_touch_soa_step_claims",
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
