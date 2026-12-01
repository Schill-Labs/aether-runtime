//! Full-res warm shift. Do not copy ms_per_frame into WarmSeal until this runs.
//! `cargo bench -p aether-render --bench warm_frame`
use aether_render::WarmFrame;

fn main() {
    let frame = pollster::block_on(WarmFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"bias\":0.06,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":3.50,\"not\":\"wb_panel\"}}",
        frame.taps,
    );
}
