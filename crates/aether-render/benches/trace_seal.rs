//! TraceSeal agent RT verify bench — feeds `agent_rt_verify_ms` scorecard axis.
//!
//! Scene: 64×64, 16 neon cubes, Shadows soft_samples=1.
//! Local engine workload for tracking frame and capture performance.

use aether_render::{neon_grid, Camera, RtBackend, RtMode, TraceSealer};
use std::time::Instant;

fn main() {
    let mut s = pollster::block_on(async {
        if std::env::var_os("WGPU_ADAPTER_NAME").is_none() {
            return TraceSealer::open(64, 64, false).await;
        }
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle().with_env());
        let adapter = wgpu::util::initialize_adapter_from_env(&instance, None)
            .await
            .expect("select requested TraceSeal adapter");
        TraceSealer::try_open_on_adapter(64, 64, &adapter)
            .await
            .expect("initialize requested TraceSeal adapter")
    });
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
    if let Some(adapter) = s.adapter_info() {
        println!(
            "trace_seal adapter={:?} api={:?} driver={:?} info={:?}",
            adapter.name, adapter.backend, adapter.driver, adapter.driver_info
        );
    }
    assert!(
        p50 < 450.0,
        "TraceSeal p50={p50} ms exceeds the local 450 ms smoke ceiling"
    );
}
