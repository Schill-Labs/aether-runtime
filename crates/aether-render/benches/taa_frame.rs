//! Full-res 3×3 history clamp. Do not copy ms_per_frame into TaaSeal until this runs.
//! `cargo bench -p aether-render --bench taa_frame`
use aether_render::TaaFrame;

fn main() {
    let frame = pollster::block_on(TaaFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"blend\":0.1,\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.50,\"not\":\"taa_panel\"}}",
        frame.taps,
    );
}
