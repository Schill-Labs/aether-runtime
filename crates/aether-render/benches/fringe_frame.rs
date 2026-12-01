//! Full-res 2-tap chromatic offset. Do not copy ms_per_frame into FringeSeal until this runs.
//! `cargo bench -p aether-render --bench fringe_frame`
use aether_render::FringeFrame;

fn main() {
    let frame = pollster::block_on(FringeFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":2.10,\"not\":\"lens_panel\"}}",
        frame.taps,
    );
}
