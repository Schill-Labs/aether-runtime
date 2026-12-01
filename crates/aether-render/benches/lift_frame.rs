//! Full-res shadow lift. Do not copy ms_per_frame into LiftSeal until this runs.
//! `cargo bench -p aether-render --bench lift_frame`
use aether_render::LiftFrame;

fn main() {
    let frame = pollster::block_on(LiftFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"lift\":0.04,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":3.70,\"not\":\"levels_panel\"}}",
        frame.taps,
    );
}
