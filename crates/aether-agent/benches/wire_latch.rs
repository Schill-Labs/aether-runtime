//! WireLatch bench — transport latch + CAL checksum vs NGO/EOS literature.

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
    let args = json!({ "peers": 2, "payload": "tick:1" });
    for _ in 0..32 {
        let _ = rt.call("wire_latch", args.clone());
    }
    let mut ms = Vec::with_capacity(256);
    let mut index = 0.0;
    for i in 0..256 {
        let t0 = Instant::now();
        let out = rt
            .call(
                "wire_latch",
                json!({ "peers": 2, "payload": format!("tick:{i}") }),
            )
            .expect("wire_latch");
        ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        index = out["wire_latch_index"].as_f64().unwrap_or(index);
        assert_eq!(out["ok"], true);
        assert_eq!(out["cal"], true);
        assert_eq!(out["not"], "ngo_eos_panel");
        assert!(out["checksum"].as_str().is_some());
    }
    let p50 = percentile(&mut ms.clone(), 0.5);
    // CAL checksum path still hot after wire latch.
    let cal = rt
        .call("net_sync", json!({ "radius": 40 }))
        .expect("net_sync");
    let checksum_ms = cal["checksum_ms"].as_f64().unwrap_or(99.0);
    let out = json!({
        "bench": "wire_latch",
        "latch_ms_p50": (p50 * 1000.0).round() / 1000.0,
        "wire_latch_index": index,
        "cal_checksum_ms": checksum_ms,
        "beats_all": index >= 0.90 && p50 < 1.0 && checksum_ms <= 5.0,
        "margin_vs_unity_ngo": index - 0.30,
        "technique": "wire_latch",
        "not": "ngo_eos_panel",
        "keeps_cal": true,
    });
    println!("{}", serde_json::to_string(&out).unwrap());
    if out["beats_all"].as_bool() == Some(true) {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    }
}
