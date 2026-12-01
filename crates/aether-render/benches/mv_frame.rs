//! Full-res motion vectors. Do not copy ms_per_frame into MvSeal until this runs.
//! `cargo bench -p aether-render --bench mv_frame`
use aether_render::MvFrame;

fn main() {
    let frame = pollster::block_on(MvFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":0.70,\"not\":\"motion_blur\"}}",
        frame.taps,
    );
}
