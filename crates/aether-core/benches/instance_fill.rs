//! Lean SoA instance fill — scorecard `instanced_fill_5k_ms`.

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

    // Literature baselines (literature_agent_workflow_v1)
    let unity = 4.0;
    let unreal = 5.0;
    let bevy = 2.0;
    let godot = 6.0;
    let beats_all = ms <= unity && ms <= unreal && ms <= bevy && ms <= godot;

    let json = env::args().any(|a| a == "--json");
    if json {
        println!(
            "{{\"n\":5000,\"iters\":{iters},\"ms_per_fill\":{ms:.6},\"beats_all\":{beats_all},\"backend\":\"instance_soa\",\"baselines_ms\":{{\"unity\":{unity},\"unreal\":{unreal},\"bevy\":{bevy},\"godot\":{godot},\"source\":\"literature_agent_workflow_v1\"}},\"note\":\"Lean InstanceSoa fill — not a GPU draw\"}}"
        );
    } else {
        println!(
            "aether-core instance_fill: N=5000 iters={iters} ms_per_fill={ms:.4} beats_all={beats_all} baselines_ms={{unity:{unity},unreal:{unreal},bevy:{bevy},godot:{godot}}}"
        );
    }
}
