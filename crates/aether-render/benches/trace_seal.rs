//! TraceSeal agent RT verify bench — feeds `agent_rt_verify_ms` scorecard axis.
//!
//! Scene: 64×64, 16 neon cubes, Shadows soft_samples=1.
//! Literature Unreal Lumen agent-capture proxy: 450ms (see docs/rt.md).

use aether_render::{neon_grid, Camera, RtBackend, RtMode, TraceSealer};
use std::time::Instant;

fn main() {
    let mut s = pollster::block_on(TraceSealer::open(64, 64, false));
    s.set_camera(Camera {
        eye: [8.0, 6.0, 10.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    s.set_instances(&neon_grid(16));

    for _ in 0..3 {
        let _ = s.agent_rt_verify(RtMode::Shadows { soft_samples: 1 });
    }

    let mut samples = Vec::with_capacity(21);
    let mut last_backend = RtBackend::Off;
    let mut hw = false;
    for _ in 0..21 {
        let (ms, st, px) = s.agent_rt_verify(RtMode::Shadows { soft_samples: 1 });
        last_backend = st.backend;
        hw = st.hw_ray_query_available;
        assert_eq!(px.len(), 64 * 64 * 4);
        samples.push(ms);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p50 = samples[samples.len() / 2];
    let mean = samples.iter().sum::<f64>() / samples.len() as f64;

    let t0 = Instant::now();
    let (b_ms, b_st, _) = s.agent_rt_verify(RtMode::Bounce1 { spp: 1 });
    let bounce_wall = t0.elapsed().as_secs_f64() * 1000.0;

    println!(
        "trace_seal agent_rt_verify_ms p50={p50:.4} mean={mean:.4} backend={last_backend:?} hw_ray_query={hw}"
    );
    println!(
        "trace_seal bounce1_ms={b_ms:.4} wall={bounce_wall:.4} backend={:?}",
        b_st.backend
    );
    assert!(
        p50 < 450.0,
        "ZERO-LOSE: agent_rt_verify_ms p50={p50} must beat Unreal 450ms"
    );
}
