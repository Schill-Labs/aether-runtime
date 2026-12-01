//! Half-res 5-tap depth of field. Copy ms_per_frame into DofSeal only after this runs.
//! `cargo bench -p aether-render --bench dof_frame`
use aether_render::DofFrame;

fn main() {
    let frame = pollster::block_on(DofFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"taps\":{},\"focus\":0.55,\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"dof_panel\"}}",
        frame.taps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
