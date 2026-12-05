//! PulseLatch density FPS — 5k procedural markers, BurstPresent drain.
//! Prints JSON for `scripts/bench-density.mjs`. Not Lumen/Nanite/ISM.
//! Decent-margin gate: ≥240 FPS (2× Unreal lit. 120).

use aether_core::bench_support::{
    comparisons_json, engine_comparisons, sample_gpu_contention, Direction, ReferenceSet,
};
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

    let contention = sample_gpu_contention();
    let mut scene = pollster::block_on(DensityScene::try_open(width, height, instances));
    let m = scene.measure_fps(warmup, frames);

    if !m.gpu_measured || m.backend == RenderBackend::Stub {
        // No GPU: skipped, not a number.
        if json {
            println!(
                "{{\"skipped\":true,\"skip_reason\":\"no GPU adapter\",\"instances\":{},\"gpu_measured\":false,\"fps\":null,\"density_fps_5k_for_scorecard\":null,\"contention\":{},\"pass\":false}}",
                m.instances,
                contention.to_json()
            );
        } else {
            eprintln!("density_fps: skipped (no GPU adapter); no FPS reported");
            std::process::exit(2);
        }
        return;
    }

    let cmp = ReferenceSet::load_workspace(env!("CARGO_MANIFEST_DIR"), "engines.json")
        .and_then(|set| engine_comparisons(&set, "density_fps_5k", m.fps, Direction::HigherIsBetter))
        .unwrap_or_else(|e| {
            eprintln!("density_fps: reference data unavailable: {e}");
            std::process::exit(1);
        });
    let block = comparisons_json(&cmp);
    let beats_all_estimates = block["better_than_all_estimates"].as_bool().unwrap_or(false);
    let decent_margin_2x = m.fps >= DENSITY_DECENT_MARGIN_FPS;
    // A contended run is never recorded as passing.
    let pass = contention.may_record_as_passing();

    if json {
        // Minimal hand-rolled JSON for the fixed fields; the reference block comes from serde_json.
        println!(
            "{{\"instances\":{},\"frames\":{},\"warmup\":{},\"width\":{},\"height\":{},\"ms_per_frame\":{:.4},\"fps\":{:.2},\"density_fps_5k_for_scorecard\":{:.2},\"gpu_measured\":true,\"skipped\":false,\"backend\":\"{:?}\",\"adapter\":{},\"invention\":\"pulselatch_v1\",\"contention\":{},\"contended\":{},\"reference\":{},\"beats_all_estimates\":{},\"decent_margin_2x_estimate\":{},\"decent_margin_fps\":{},\"pass\":{},\"note\":\"PulseLatch: procedural 5k markers + BurstPresent drain, not Lumen/Nanite/ISM. Competitor FPS are estimates (measured-vs-estimate).\"}}",
            m.instances,
            m.frames,
            m.warmup,
            m.width,
            m.height,
            m.ms_per_frame,
            m.fps,
            m.fps,
            m.backend,
            json_str(&m.adapter_hint),
            contention.to_json(),
            contention.contended,
            block,
            beats_all_estimates,
            decent_margin_2x,
            DENSITY_DECENT_MARGIN_FPS,
            pass
        );
    } else {
        println!(
            "aether-render density_fps: backend={:?} instances={} {}x{} frames={} ms/frame={:.4} fps={:.1} adapter={} contended={}",
            m.backend,
            m.instances,
            m.width,
            m.height,
            m.frames,
            m.ms_per_frame,
            m.fps,
            m.adapter_hint,
            contention.contended
        );
        println!("  {}", contention.note);
        for c in &cmp {
            println!("  {}", c.headline());
        }
    }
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
