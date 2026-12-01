//! Full-res gain multiply. Do not copy ms_per_frame into GainSeal until this runs.
//! `cargo bench -p aether-render --bench gain_frame`
use aether_render::GainFrame;

fn main() {
    let frame = pollster::block_on(GainFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"gain\":1.15,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":3.90,\"not\":\"gain_panel\"}}",
        frame.taps,
    );
}
