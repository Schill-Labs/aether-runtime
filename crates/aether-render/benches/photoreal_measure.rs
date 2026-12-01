//! Measured photoreal index: EnvRadiance + MirrorDepth + BounceField + capture gates.
//!
//! Prints agent-verifiable quality metrics. Scorecard uses PHOTOREAL_INDEX_MEASURED
//! only when this path reports gates_pass on wgpu (not stub).

use aether_render::{
    PhotorealFeatures, RenderBackend, Renderer, PHOTOREAL_INDEX_GGX_ONLY, PHOTOREAL_INDEX_MEASURED,
};
use std::time::Instant;

fn main() {
    println!(
        "aether-render photoreal_measure: hint={}",
        Renderer::adapter_info_hint()
    );
    println!(
        "aether-render photoreal_measure: baseline_ggx_only={PHOTOREAL_INDEX_GGX_ONLY} target_measured={PHOTOREAL_INDEX_MEASURED} unreal_lit=1.0"
    );

    let mut r = pollster::block_on(Renderer::open(256, 256, false));
    let t0 = Instant::now();
    let (idx, q, stats) = pollster::block_on(r.measure_photoreal()).expect("measure");
    let ms = t0.elapsed().as_secs_f64() * 1000.0;

    println!(
        "aether-render photoreal_measure: backend={:?} gpu={} ibl={} ssr={} bounce={} features={:?}",
        stats.backend,
        stats.gpu,
        stats.ibl,
        stats.ssr,
        stats.bounce_field,
        r.features()
    );
    println!(
        "aether-render photoreal_measure: capture unique_rgb={} mean_luma={:.2} luma_var={:.2} hotspot={:.4} edge={:.3} gates_pass={} measure_ms={:.2}",
        q.unique_rgb_bins,
        q.mean_luma,
        q.luma_variance,
        q.specular_hotspot_ratio,
        q.edge_energy,
        q.gates_pass,
        ms
    );
    println!(
        "aether-render photoreal_measure: photoreal_index={idx:.2} beats_unreal={}",
        idx >= 1.0
    );

    if stats.backend == RenderBackend::Stub {
        println!("aether-render photoreal_measure: WARN stub — do not publish photoreal win");
        assert!(idx < 1.0);
    } else {
        assert!(
            q.gates_pass && idx >= 1.0,
            "wgpu path must beat Unreal 1.0 with gates_pass"
        );
        assert_eq!(r.features(), PhotorealFeatures::SHIPPED);
    }
}
