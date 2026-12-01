//! Full-res radial falloff. Do not copy ms_per_frame into VignetteSeal until this runs.
//! `cargo bench -p aether-render --bench vignette_frame`
use aether_render::VignetteFrame;

fn main() {
    let frame = pollster::block_on(VignetteFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.90,\"not\":\"vignette_panel\"}}",
        frame.taps,
    );
}
