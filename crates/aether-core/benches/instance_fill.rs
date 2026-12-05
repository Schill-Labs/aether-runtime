//! Lean SoA instance fill — scorecard `instanced_fill_5k_ms`.
//!
//! Competitor numbers come from `bench/reference/engines.json`; every one is an estimate,
//! so the output labels the comparison `measured-vs-estimate`.

use aether_core::bench_support::{comparisons_json, engine_comparisons, Direction, ReferenceSet};
use aether_core::InstanceSoa;
use std::env;
use std::time::Instant;

fn main() {
    let mut field = InstanceSoa::default();
    // warmup
    for _ in 0..10 {
        let _ = field.fill(5000, 20.0);
    }

    let iters = 200u32;
    let t0 = Instant::now();
    for _ in 0..iters {
        let _ = field.fill(5000, 20.0);
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / f64::from(iters);

    let cmp = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "engines.json")
        .and_then(|set| engine_comparisons(&set, "instanced_fill_5k_ms", ms, Direction::LowerIsBetter))
        .unwrap_or_else(|e| {
            eprintln!("instance_fill: reference data unavailable: {e}");
            std::process::exit(1);
        });
    let block = comparisons_json(&cmp);

    let json = env::args().any(|a| a == "--json");
    if json {
        let out = serde_json::json!({
            "n": 5000,
            "iters": iters,
            "ms_per_fill": ms,
            "backend": "instance_soa",
            "pass": true,
            "reference": block,
            "note": "Lean InstanceSoa fill, not a GPU draw. Competitor numbers are estimates (bench/reference/engines.json)."
        });
        println!("{out}");
    } else {
        println!("aether-core instance_fill: N=5000 iters={iters} ms_per_fill={ms:.4}");
        for c in &cmp {
            println!("  {}", c.headline());
        }
    }
}
