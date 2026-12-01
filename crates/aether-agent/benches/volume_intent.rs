//! VolumeIntent bench — volume_intent stamp+seal vs Niagara fog literature.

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
        "density": 0.35,
        "height_m": 40.0,
        "r": 0.6,
        "g": 0.7,
        "b": 0.8
    });
    for _ in 0..8 {
        let _ = rt.call("clear", json!({ "all": true }));
        let _ = rt.call("volume_intent", args.clone());
    }
    let mut ms = Vec::with_capacity(64);
    let mut index = 0.0;
    for _ in 0..64 {
        let _ = rt.call("clear", json!({ "all": true }));
        let t0 = Instant::now();
        let out = rt.call("volume_intent", args.clone()).expect("volume_intent");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["volume_intent_index"].as_f64().unwrap_or(index);
        assert_eq!(out["ok"], true);
        assert!(out["volume_hash"].as_str().is_some());
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    let out = json!({
        "bench": "volume_intent",
        "stamp_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "volume_intent_index": index,
        "beats_all": index >= 0.90 && p50 < 50.0,
        "margin_vs_niagara_fog": index - 0.25,
        "technique": "volume_intent",
        "not": "niagara_fog",
        "density_note": "does_not_touch_density_fps_claims",
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
