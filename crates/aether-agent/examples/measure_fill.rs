//! One-shot fill measurement helper (before/after).
use aether_agent::ToolRuntime;
use serde_json::json;
use std::time::Instant;

fn main() {
    let mut rt = ToolRuntime::new();
    let _ = rt.call("burst_spawn", json!({ "count": 5000, "radius": 20 }));
    let _ = rt.call("benchmark", json!({ "instances": 5000 }));

    let mut burst_ms = 0.0;
    for _ in 0..20 {
        let v = rt
            .call("burst_spawn", json!({ "count": 5000, "radius": 20 }))
            .unwrap();
        let _ = Instant::now();
        burst_ms += v["ms"].as_f64().unwrap_or(0.0);
    }
    burst_ms /= 20.0;

    let mut fill_ms = 0.0;
    let mut burst5k = 0.0;
    let mut beats = false;
    for _ in 0..10 {
        let v = rt.call("benchmark", json!({ "instances": 5000 })).unwrap();
        fill_ms += v["instanced_fill"]["ms"].as_f64().unwrap_or(0.0);
        if let Some(axes) = v["scorecard"]["axes"].as_array() {
            if let Some(a) = axes.iter().find(|a| a["axis"] == "instanced_fill_5k_ms") {
                burst5k = a["aether"].as_f64().unwrap_or(0.0);
                beats = a["beats_all"].as_bool().unwrap_or(false);
            }
        }
    }
    fill_ms /= 10.0;

    println!(
        "burst_spawn_5k_ms={burst_ms:.4} benchmark_fill_5k_ms={fill_ms:.4} scorecard_aether={burst5k:.4} beats_all={beats}"
    );
}
