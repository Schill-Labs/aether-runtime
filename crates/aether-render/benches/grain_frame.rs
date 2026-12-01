//! Full-res one-tap film grain. Do not copy ms_per_frame into GrainSeal until this runs.
//! `cargo bench -p aether-render --bench grain_frame`
use aether_render::GrainFrame;

fn main() {
    let frame = pollster::block_on(GrainFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.70,\"not\":\"grain_panel\"}}",
        frame.taps,
    );
}
