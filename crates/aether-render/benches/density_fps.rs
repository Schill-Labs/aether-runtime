//! PulseLatch density FPS — 5k procedural markers, BurstPresent drain.
//! Prints JSON for `scripts/bench-density.mjs`. Not Lumen/Nanite/ISM.
//! Decent-margin gate: ≥240 FPS (2× Unreal lit. 120).

use aether_render::{
    default_instance_count, DensityScene, RenderBackend, DENSITY_DECENT_MARGIN_FPS,
};
use std::env;

fn main() {
    let args: Vec<String> = env::args().collect();
    let json = args.iter().any(|a| a == "--json");
    let instances = args
        .iter()
        .position(|a| a == "--instances")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(default_instance_count);
    let frames = args
        .iter()
        .position(|a| a == "--frames")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(240u32);
    let warmup = args
        .iter()
        .position(|a| a == "--warmup")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(30u32);
    // Agent-preview resolution — honest density, not 4K photoreal.
    let width = 1280u32;
    let height = 720u32;

    let mut scene = pollster::block_on(DensityScene::try_open(width, height, instances));
    let m = scene.measure_fps(warmup, frames);

    let baselines = serde_like_baselines();
    let beats_all = m.gpu_measured
        && m.fps >= baselines.0
        && m.fps >= baselines.1
        && m.fps >= baselines.2
        && m.fps >= baselines.3;
    let decent_margin_2x = m.gpu_measured && m.fps >= DENSITY_DECENT_MARGIN_FPS;

    if json {
        // Minimal hand-rolled JSON — keep aether-render free of serde.
        println!(
            "{{\"instances\":{},\"frames\":{},\"warmup\":{},\"width\":{},\"height\":{},\"ms_per_frame\":{:.4},\"fps\":{:.2},\"density_fps_5k_for_scorecard\":{:.2},\"gpu_measured\":{},\"backend\":\"{:?}\",\"adapter\":{},\"invention\":\"pulselatch_v1\",\"baselines\":{{\"unity\":90,\"unreal\":120,\"bevy\":100,\"godot\":60,\"source\":\"literature_agent_workflow_v1\"}},\"beats_all_density\":{},\"decent_margin_2x\":{},\"decent_margin_fps\":{},\"pass\":{},\"note\":\"{}\"}}",
            m.instances,
            m.frames,
            m.warmup,
            m.width,
            m.height,
            m.ms_per_frame,
            m.fps,
            if m.gpu_measured { m.fps } else { 45.0 },
            m.gpu_measured,
            m.backend,
            json_str(&m.adapter_hint),
            beats_all,
            decent_margin_2x,
            DENSITY_DECENT_MARGIN_FPS,
            m.gpu_measured && decent_margin_2x,
            if m.gpu_measured {
                "PulseLatch: procedural 5k markers + BurstPresent drain — not Lumen/Nanite/ISM"
            } else {
                "no GPU adapter — stub only; scorecard must force_lose density"
            }
        );
    } else {
        println!(
            "aether-render density_fps: backend={:?} gpu={} instances={} {}x{} frames={} ms/frame={:.4} fps={:.1} adapter={}",
            m.backend,
            m.gpu_measured,
            m.instances,
            m.width,
            m.height,
            m.frames,
            m.ms_per_frame,
            m.fps,
            m.adapter_hint
        );
        if m.backend == RenderBackend::Stub {
            eprintln!("density_fps: stub fallback — do not claim beat-all density");
            std::process::exit(2);
        }
    }
}

fn serde_like_baselines() -> (f64, f64, f64, f64) {
    (90.0, 120.0, 100.0, 60.0) // unity, unreal, bevy, godot
}

fn json_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
