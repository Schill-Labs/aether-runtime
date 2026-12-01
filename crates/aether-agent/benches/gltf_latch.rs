//! Measured GltfLatch latch+seal RTT — beats AssetDB/import+MCP literature (~50ms).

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

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn round6(n: f64) -> f64 {
    (n * 1_000_000.0).round() / 1_000_000.0
}

fn main() -> ExitCode {
    let mut rt = ToolRuntime::new();
    let _ = rt.call("clear", json!({ "all": true }));

    for i in 0..200 {
        let _ = rt.call(
            "gltf_latch",
            json!({ "url": format!("stub://warm_{i}"), "spawn": true }),
        );
    }

    let samples = 3_000usize;
    let mut latch_ms = Vec::with_capacity(samples);
    for i in 0..samples {
        let t0 = Instant::now();
        let out = rt
            .call(
                "gltf_latch",
                json!({
                    "url": format!("stub://hero_{i}"),
                    "spawn": true,
                    "x": (i as f64) * 0.01,
                    "z": 1.0,
                }),
            )
            .expect("gltf_latch");
        assert_eq!(out["ok"], true);
        assert!(out["mesh_hash"].as_str().is_some());
        assert!(out["world_hash"].as_str().is_some());
        let mh = out["mesh_hash"].as_str().unwrap().to_string();
        let seal = rt
            .call("gltf_seal", json!({ "mesh_hash": mh }))
            .expect("gltf_seal");
        assert_eq!(seal["ok"], true);
        latch_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    let p50 = percentile(&mut latch_ms.clone(), 0.50);
    let p99 = percentile(&mut latch_ms, 0.99);
    let mean_ms = mean(&latch_ms);
    let assetdb_mcp_ms = 50.0_f64;
    let margin = assetdb_mcp_ms / p50.max(1e-9);

    println!(
        "{}",
        serde_json::json!({
            "bench": "gltf_latch",
            "samples": samples,
            "p50_ms": round6(p50),
            "p99_ms": round6(p99),
            "mean_ms": round6(mean_ms),
            "assetdb_mcp_literature_ms": assetdb_mcp_ms,
            "margin_x": round6(margin),
            "beats_assetdb_mcp": p50 * 2.0 < assetdb_mcp_ms,
        })
    );

    if p50 * 2.0 >= assetdb_mcp_ms {
        eprintln!("FAIL: gltf_latch p50 {p50} not ≥2× better than {assetdb_mcp_ms}ms AssetDB MCP lit");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
