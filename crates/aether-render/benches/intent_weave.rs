//! CPU synthesis time and throughput for the authored Intent Weave motion field.

use aether_render::{demo_intent_grid, IntentWeaver, WeaveConfig};
use std::env;
use std::time::Instant;

fn main() {
    let json = env::args().any(|a| a == "--json");

    // Primary scorecard size: half-720p latch → 720p present (4× pixel upsample).
    let cfg = WeaveConfig {
        latch_hz: 30.0,
        present_hz: 120.0,
        latch_w: 640,
        latch_h: 360,
        present_w: 1280,
        present_h: 720,
    };
    let mut weaver = IntentWeaver::new(cfg);
    weaver.latch_synthetic_neon();
    weaver.set_intents(&demo_intent_grid(16, 9, 0.05));
    weaver.set_camera_drift(0.03, 0.0);

    // Warm
    for _ in 0..2 {
        let _ = weaver.present();
        weaver.advance_phase();
    }

    let frames = 24u32;
    let t0 = Instant::now();
    for _ in 0..frames {
        let _ = weaver.present();
        weaver.advance_phase();
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let add_latency_ms = (elapsed / f64::from(frames)) * 1000.0;
    let present_fps = f64::from(frames) / elapsed;

    // Compact latch path (agent preview / verify) — lower res, faster.
    let mut compact = IntentWeaver::new(WeaveConfig {
        latch_w: 160,
        latch_h: 90,
        present_w: 320,
        present_h: 180,
        ..cfg
    });
    compact.latch_synthetic_neon();
    compact.set_intents(&demo_intent_grid(8, 5, 0.05));
    let compact_stats = compact.bench_presents(48);

    let target_ms = 14.0;
    let target_fps = 120.0;
    let pass = add_latency_ms <= target_ms && present_fps >= target_fps;

    if json {
        let out = serde_json::json!({
            "path": "intent_weave",
            "not": ["dlss", "fsr_fg", "xess_fg", "optical_flow_fg"],
            "latch_hz": cfg.latch_hz,
            "present_hz": cfg.present_hz,
            "latch": [cfg.latch_w, cfg.latch_h],
            "present": [cfg.present_w, cfg.present_h],
            "frames": frames,
            "intent_samples": 16 * 9,
            "add_latency_ms": (add_latency_ms * 1000.0).round() / 1000.0,
            "present_fps": (present_fps * 10.0).round() / 10.0,
            "compact_add_latency_ms": (compact_stats.add_latency_ms * 1000.0).round() / 1000.0,
            "compact_present_fps": (compact_stats.present_fps * 10.0).round() / 10.0,
            "timing_scope": "CPU framebuffer synthesis",
            "targets": { "max_synthesis_ms": target_ms, "min_synthesis_fps": target_fps },
            "pass": pass,
            "note": "Authored-intent warp+upsample — not vendor FG quality claim. Sim latch stays authoritative.",
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
    } else {
        println!(
            "aether-render intent_weave: latch={}x{}@{}Hz → present={}x{} add_latency_ms={:.3} present_fps={:.1} compact_ms={:.3} compact_fps={:.1} pass={}",
            cfg.latch_w,
            cfg.latch_h,
            cfg.latch_hz,
            cfg.present_w,
            cfg.present_h,
            add_latency_ms,
            present_fps,
            compact_stats.add_latency_ms,
            compact_stats.present_fps,
            pass
        );
    }

    if !pass {
        std::process::exit(1);
    }
}
