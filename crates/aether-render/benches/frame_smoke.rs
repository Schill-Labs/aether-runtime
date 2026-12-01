//! Frame smoke — stub always; wgpu clear + PBR when an adapter is present (incl. lavapipe).

use aether_render::{neon_grid, ClearColor, RenderBackend, Renderer};
use std::time::Instant;

fn main() {
    let frames = 120;

    // --- stub ---
    let mut stub = Renderer::stub(1280, 720);
    stub.set_clear(ClearColor::NEON);
    for _ in 0..10 {
        let _ = stub.frame_stats();
    }
    let t0 = Instant::now();
    for _ in 0..frames {
        let _ = stub.frame_stats();
    }
    let stub_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "aether-render frame_smoke: backend=Stub frames={frames} total_ms={stub_ms:.3} per_frame_ms={:.4}",
        stub_ms / frames as f64
    );

    // --- wgpu clear (or honest stub fallback) ---
    let mut gpu = pollster::block_on(Renderer::open(256, 256, false));
    let backend = gpu.backend();
    for _ in 0..5 {
        let _ = gpu.frame_stats();
    }
    let t1 = Instant::now();
    let mut last_gpu = false;
    for _ in 0..frames {
        last_gpu = gpu.frame_stats().gpu;
    }
    let gpu_ms = t1.elapsed().as_secs_f64() * 1000.0;
    println!(
        "aether-render frame_smoke: backend={backend:?} mode=clear gpu={last_gpu} frames={frames} total_ms={gpu_ms:.3} per_frame_ms={:.4}",
        gpu_ms / frames as f64
    );

    // --- wgpu PBR instanced ---
    gpu.set_instances(&neon_grid(256));
    for _ in 0..5 {
        let _ = gpu.frame_stats();
    }
    let t2 = Instant::now();
    let mut last = gpu.frame_stats();
    for _ in 1..frames {
        last = gpu.frame_stats();
    }
    let pbr_ms = t2.elapsed().as_secs_f64() * 1000.0;
    println!(
        "aether-render frame_smoke: backend={:?} mode=pbr_instances={} tris={} gpu={} frames={frames} total_ms={pbr_ms:.3} per_frame_ms={:.4}",
        last.backend,
        last.instances,
        last.triangles,
        last.gpu,
        pbr_ms / frames as f64
    );

    if backend == RenderBackend::Wgpu {
        let px = pollster::block_on(gpu.capture_rgba()).expect("capture");
        println!(
            "aether-render capture: bytes={} px0=[{},{},{},{}]",
            px.len(),
            px[0],
            px[1],
            px[2],
            px[3]
        );
    } else {
        println!("aether-render capture: skipped (no adapter — stub fallback)");
    }
}
