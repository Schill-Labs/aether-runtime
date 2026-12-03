//! Native SoA step bench — 2k bodies, sustained frame after settle.
//! Aligns with scorecard axis `soa_step_ms` (beat literature Bevy 0.25ms).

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
    let baselines = Baselines {
        unity: 0.5,
        unreal: 0.35,
        bevy: 0.25,
        godot: 0.7,
    };
    let beats_all = per <= baselines.unity
        && per <= baselines.unreal
        && per <= baselines.bevy
        && per <= baselines.godot;

    // Human line for cargo bench logs
    println!(
        "aether-core soa_step: N={n} warmup={warmup} steps={steps} total_ms={ms:.3} per_step_ms={per:.4} checks={checks} beats_all={beats_all}"
    );

    // Machine-readable for bench-scorecard
    println!(
        "{}",
        serde_json_like(&ScorecardRow {
            n,
            warmup,
            steps,
            total_ms: ms,
            per,
            checks,
            beats_all,
            baselines: &baselines,
        })
    );
}

struct Baselines {
    unity: f64,
    unreal: f64,
    bevy: f64,
    godot: f64,
}

struct ScorecardRow<'a> {
    n: usize,
    warmup: usize,
    steps: usize,
    total_ms: f64,
    per: f64,
    checks: u32,
    beats_all: bool,
    baselines: &'a Baselines,
}

fn serde_json_like(row: &ScorecardRow<'_>) -> String {
    let b = row.baselines;
    format!(
        "{{\"bodies\":{},\"warmup\":{},\"steps\":{},\"total_ms\":{:.3},\"ms_per_frame\":{:.4},\"soa_step_ms\":{:.4},\"checks\":{},\"baselines\":{{\"unity\":{},\"unreal\":{},\"bevy\":{},\"godot\":{}}},\"baseline_source\":\"literature_agent_workflow_v1\",\"beats_all_soa\":{},\"pass\":{},\"path\":\"aether-core_native\"}}",
        row.n,
        row.warmup,
        row.steps,
        row.total_ms,
        row.per,
        row.per,
        row.checks,
        b.unity,
        b.unreal,
        b.bevy,
        b.godot,
        row.beats_all,
        row.beats_all
    )
}
