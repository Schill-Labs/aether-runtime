//! Full-res 4×4 Bayer. Do not copy ms_per_frame into DitherSeal until this runs.
//! `cargo bench -p aether-render --bench dither_frame`
use aether_render::DitherFrame;

fn main() {
    let frame = pollster::block_on(DitherFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"bayer\":4,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":2.30,\"not\":\"dither_panel\"}}",
        frame.taps,
    );
}
