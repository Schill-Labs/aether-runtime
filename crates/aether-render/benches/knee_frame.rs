//! Full-res highlight knee. Do not copy ms_per_frame into KneeSeal until this runs.
//! `cargo bench -p aether-render --bench knee_frame`
use aether_render::KneeFrame;

fn main() {
    let frame = pollster::block_on(KneeFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"knee\":0.75,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":4.10,\"not\":\"curves_panel\"}}",
        frame.taps,
    );
}
