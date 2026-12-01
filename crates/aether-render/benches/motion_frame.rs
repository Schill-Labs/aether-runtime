//! Velocity write plus 4-tap reprojection. Copy ms_per_frame into MotionSeal after this runs.
//! `cargo bench -p aether-render --bench motion_frame`
use aether_render::MotionFrame;

fn main() {
    let frame = pollster::block_on(MotionFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"motion_panel\"}}",
        frame.taps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
