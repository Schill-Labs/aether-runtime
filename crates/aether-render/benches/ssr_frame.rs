//! Half-res 4-step screen-space march. Do not copy ms_per_frame into SsrSeal until this runs.
//! `cargo bench -p aether-render --bench ssr_frame`
use aether_render::SsrFrame;

fn main() {
    let frame = pollster::block_on(SsrFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"steps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":0.45,\"not\":\"lumen\"}}",
        frame.steps,
    );
}
