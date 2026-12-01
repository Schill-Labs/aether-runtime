//! Cheap smoke bench — mirrors `scripts/bench-soa.mjs` shape (N=2000, 120 steps).

use aether_core::SoaStore;
use glam::Vec3;
use std::time::Instant;

fn main() {
    let mut store = SoaStore::new();
    let n = 2000;
    for i in 0..n {
        let x = ((i as f32 * 0.17) % 40.0) - 20.0;
        let z = ((i as f32 * 0.31) % 40.0) - 20.0;
        let y = 1.0 + ((i as f32 * 0.09) % 5.0);
        store
            .alloc(i as i32, Vec3::new(x, y, z), 0.5, 1.0)
            .expect("alloc");
    }

    // warmup
    for _ in 0..10 {
        let _ = store.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5);
    }

    let t0 = Instant::now();
    let steps = 120;
    let mut checks = 0u32;
    for _ in 0..steps {
        checks = checks.wrapping_add(store.step(1.0 / 60.0, -18.0, 0.35, 0.12, 2.5));
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "aether-core soa_step: N={n} steps={steps} total_ms={ms:.3} per_step_ms={:.4} checks={checks}",
        ms / steps as f64
    );
}
