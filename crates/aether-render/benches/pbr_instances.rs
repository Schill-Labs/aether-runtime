//! PBR GPU instancing frame-time bench (1 / 256 / 1k / 4k cubes).
//!
//! The default measures CPU time in `frame_stats` (including queue submission).
//! `--readback` synchronizes every sampled frame and includes pixel transfer to CPU.
//! `--1080p` uses 1920×1080, and `--json` prints one JSON record per workload.

use aether_render::{neon_grid, Camera, RenderBackend, Renderer};
use serde_json::{json, Value};
use std::time::Instant;

const FRAMES: usize = 90;
const WARMUP: usize = 8;

fn timing_ms(samples: &mut [f64]) -> Value {
    samples.sort_unstable_by(f64::total_cmp);
    let n = samples.len();
    json!({
        "mean": samples.iter().sum::<f64>() / n as f64,
        "p50": samples[(n * 50).div_ceil(100) - 1],
        "p95": samples[(n * 95).div_ceil(100) - 1],
    })
}

fn bench(label: &str, count: u32, size: (u32, u32), readback: bool, json_output: bool) {
    let (width, height) = size;
    let mut r = pollster::block_on(Renderer::open(width, height, false));
    r.set_camera(Camera {
        eye: [18.0, 14.0, 22.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    r.set_instances(&neon_grid(count));

    for _ in 0..WARMUP {
        let _ = r.frame_stats();
    }
    let synchronized = readback && r.backend() == RenderBackend::Wgpu;
    if synchronized {
        pollster::block_on(r.capture_rgba()).expect("drain warmup");
    }

    let mut submit = Vec::with_capacity(FRAMES);
    let mut capture = Vec::with_capacity(FRAMES);
    let mut last = None;
    let t0 = Instant::now();
    for _ in 0..FRAMES {
        let started = Instant::now();
        last = Some(r.frame_stats());
        submit.push(started.elapsed().as_secs_f64() * 1000.0);
        if synchronized {
            let pixels = pollster::block_on(r.capture_rgba()).expect("frame capture");
            capture.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(pixels.len(), width as usize * height as usize * 4);
        }
    }
    let last = last.expect("frames measured");
    let ms = t0.elapsed().as_secs_f64() * 1000.0;
    let submit_ms = timing_ms(&mut submit);
    let render_readback_ms = synchronized.then(|| timing_ms(&mut capture));
    if json_output {
        println!(
            "{}",
            json!({
                "bench": "pbr_instances",
                "workload": label,
                "mode": if readback { "synchronized_readback" } else { "submit_only" },
                "backend": format!("{:?}", last.backend),
                "wgpu_submitted": last.gpu,
                "width": last.width, "height": last.height,
                "instances": last.instances, "triangles": last.triangles,
                "ibl": last.ibl, "ssr": last.ssr, "bounce_field": last.bounce_field,
                "frames": FRAMES, "warmup": WARMUP,
                "cpu_submit_ms": submit_ms,
                "render_readback_wall_ms": render_readback_ms,
                "readback_bytes": synchronized.then_some(width as u64 * height as u64 * 4),
            })
        );
    } else {
        println!(
            "aether-render pbr_instances: {label} backend={:?} gpu={} {width}x{height} instances={} tris={} frames={FRAMES} total_ms={ms:.3} per_frame_ms={:.4} cpu_submit_ms={submit_ms} render_readback_wall_ms={}",
            last.backend,
            last.gpu,
            last.instances,
            last.triangles,
            ms / FRAMES as f64,
            render_readback_ms.unwrap_or(Value::Null)
        );
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let json_output = args.iter().any(|a| a == "--json");
    let readback = args.iter().any(|a| a == "--readback");
    let size = if args.iter().any(|a| a == "--1080p") {
        (1920, 1080)
    } else {
        (640, 360)
    };
    if !json_output {
        println!(
            "aether-render pbr_instances: hint={}",
            Renderer::adapter_info_hint()
        );
    }
    for (label, n) in [("n1", 1), ("n256", 256), ("n1k", 1024), ("n4k", 4096)] {
        bench(label, n, size, readback, json_output);
    }
    if readback || json_output {
        return;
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
