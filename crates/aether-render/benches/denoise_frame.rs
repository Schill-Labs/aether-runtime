//! Half-res 3×3 box. Do not copy ms_per_frame into DenoiseSeal until this runs.
//! `cargo bench -p aether-render --bench denoise_frame`
use aether_render::DenoiseFrame;

fn main() {
    let frame = pollster::block_on(DenoiseFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.50,\"not\":\"denoise_panel\"}}",
        frame.taps,
    );
}
