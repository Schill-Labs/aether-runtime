//! Full-res gamma 2.2. Do not copy ms_per_frame into GammaSeal until this runs.
//! `cargo bench -p aether-render --bench gamma_frame`
use aether_render::GammaFrame;

fn main() {
    let frame = pollster::block_on(GammaFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"gamma\":2.2,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":2.70,\"not\":\"gamma_panel\"}}",
        frame.taps,
    );
}
