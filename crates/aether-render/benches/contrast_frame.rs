//! Full-res midtone stretch. Do not copy ms_per_frame into ContrastSeal until this runs.
//! `cargo bench -p aether-render --bench contrast_frame`
use aether_render::ContrastFrame;

fn main() {
    let frame = pollster::block_on(ContrastFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"amount\":1.4,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":2.90,\"not\":\"contrast_panel\"}}",
        frame.taps,
    );
}
