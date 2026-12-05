//! Native SoA step bench — 2k bodies, sustained frame after settle.
//! Aligns with scorecard axis `soa_step_ms` (compared against estimates only).

use aether_core::bench_support::{comparisons_json, engine_comparisons, Direction, ReferenceSet};
use aether_core::SoaStore;
use glam::Vec3;
use std::time::Instant;

fn main() {
    let mut store = SoaStore::new();
    let n: usize = 2000;
    for i in 0..n {
        let x = ((i as f32 * 0.17) % 40.0) - 20.0;
        let z = ((i as f32 * 0.31) % 40.0) - 20.0;
        let y = 1.0 + ((i as f32 * 0.09) % 5.0);
        store
            .alloc(i as i32, Vec3::new(x, y, z), 0.5, 1.0)
            .expect("alloc");
    }

    // Settle (gravity + sleep) before measuring sustained step — matches engine frame-time literature.
    let warmup = 90;
    for _ in 0..warmup {
        let _ = store.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
    }

    let t0 = Instant::now();
    let steps = 300;
    let mut checks = 0u32;
    for _ in 0..steps {
        checks = checks.wrapping_add(store.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5));
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let per = ms / steps as f64;
    let cmp = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "engines.json")
        .and_then(|set| {
            engine_comparisons(&set, "soa_step_2k_bodies_ms", per, Direction::LowerIsBetter)
        })
        .unwrap_or_else(|e| {
            eprintln!("soa_step: reference data unavailable: {e}");
            std::process::exit(1);
        });
    let block = comparisons_json(&cmp);

    // Human line for cargo bench logs
    println!(
        "aether-core soa_step: N={n} warmup={warmup} steps={steps} total_ms={ms:.3} per_step_ms={per:.4} checks={checks}"
    );
    for c in &cmp {
        println!("  {}", c.headline());
    }

    // Machine-readable for bench-scorecard
    let row = serde_json::json!({
        "bodies": n,
        "warmup": warmup,
        "steps": steps,
        "total_ms": (ms * 1000.0).round() / 1000.0,
        "ms_per_frame": per,
        "soa_step_ms": per,
        "checks": checks,
        "reference": block,
        "pass": true,
        "path": "aether-core_native",
    });
    println!("{row}");
}
