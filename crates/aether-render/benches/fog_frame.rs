//! Half-res 4-step height fog. Do not copy ms_per_frame into FogSeal until this runs.
//! `cargo bench -p aether-render --bench fog_frame`
use aether_render::FogFrame;

fn main() {
    let frame = pollster::block_on(FogFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"steps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":0.90,\"not\":\"fog_volume\"}}",
        frame.steps,
    );
}
