//! Full-res 5-tap unsharp. Do not copy ms_per_frame into SharpSeal until this runs.
//! `cargo bench -p aether-render --bench sharp_frame`
use aether_render::SharpFrame;

fn main() {
    let frame = pollster::block_on(SharpFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.30,\"not\":\"sharp_panel\"}}",
        frame.taps,
    );
}
