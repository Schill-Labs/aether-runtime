//! PBR GPU instancing frame-time bench (1 / 256 / 1k / 4k cubes).
//!
//! Honest: measures submit+queue path on whatever adapter `Renderer::open` finds
//! (real GPU or lavapipe). Stub path reports gpu=false — do not treat as fidelity.

use aether_render::{neon_grid, Camera, RenderBackend, Renderer};
use std::time::Instant;

fn bench(label: &str, count: u32, frames: u32) {
    let mut r = pollster::block_on(Renderer::open(640, 360, false));
    r.set_camera(Camera {
        eye: [18.0, 14.0, 22.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    r.set_instances(&neon_grid(count));

    for _ in 0..8 {
        let _ = r.frame_stats();
    }

    let t0 = Instant::now();
    let mut last = r.frame_stats();
    for _ in 1..frames {
        last = r.frame_stats();
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "aether-render pbr_instances: {label} backend={:?} gpu={} instances={} tris={} frames={frames} total_ms={ms:.3} per_frame_ms={:.4}",
        last.backend,
        last.gpu,
        last.instances,
        last.triangles,
        ms / frames as f64
    );
}

fn main() {
    let frames = 90;
    println!(
        "aether-render pbr_instances: hint={} (no Lumen/Nanite/IBL)",
        Renderer::adapter_info_hint()
    );
    for (label, n) in [("n1", 1), ("n256", 256), ("n1k", 1024), ("n4k", 4096)] {
        bench(label, n, frames);
    }

    // One capture smoke on mid count for agent verify hooks.
    let mut r = pollster::block_on(Renderer::open(128, 128, false));
    r.set_instances(&neon_grid(64));
    let stats = r.frame_stats();
    if stats.backend == RenderBackend::Wgpu {
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        let mut sum = 0u64;
        for b in &px {
            sum += *b as u64;
        }
        println!(
            "aether-render pbr_instances: capture_ok bytes={} mean_byte={:.2}",
            px.len(),
            sum as f64 / px.len() as f64
        );
    } else {
        println!("aether-render pbr_instances: capture skipped (stub — no adapter)");
    }
}
