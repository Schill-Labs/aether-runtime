//! Full-res saturation stretch. Do not copy ms_per_frame into SatSeal until this runs.
//! `cargo bench -p aether-render --bench sat_frame`
use aether_render::SatFrame;

fn main() {
    let frame = pollster::block_on(SatFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"amount\":1.35,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":3.10,\"not\":\"sat_panel\"}}",
        frame.taps,
    );
}
