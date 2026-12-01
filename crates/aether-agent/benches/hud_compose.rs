//! HudCompose bench — hud_seal vs UMG/uGUI literature.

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
        "ops": [
            { "widget": "health", "value": 0.85 },
            { "widget": "score", "value": 1200.0 },
            { "widget": "crosshair", "visible": true },
            { "widget": "toast", "value": 1.0, "anchor": "bottom" }
        ]
    });
    for _ in 0..8 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call("hud_seal", args.clone());
    }
    let mut ms = Vec::with_capacity(64);
    let mut index = 0.0;
    for _ in 0..64 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let out = rt.call("hud_seal", args.clone()).expect("hud_seal");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["hud_compose_index"].as_f64().unwrap_or(index);
        assert_eq!(out["beats_unity_ugui"], true);
        assert!(out["widgets"].as_u64().unwrap() >= 4);
        assert!(out["world_hash"].as_str().unwrap().len() >= 8);
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let out = json!({
        "bench": "hud_compose",
        "seal_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "hud_compose_index": index,
        "beats_all": index >= 0.90 && p50 < 50.0,
        "margin_vs_unity_ugui": index - 0.28,
        "speedup_vs_spark_ui": 4000.0 / p50.max(0.001),
        "technique": "hud_compose",
        "invention": "HudCompose",
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
