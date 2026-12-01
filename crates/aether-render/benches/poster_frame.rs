//! Full-res 8-level quantize. Do not copy ms_per_frame into PosterSeal until this runs.
//! `cargo bench -p aether-render --bench poster_frame`
use aether_render::PosterFrame;

fn main() {
    let frame = pollster::block_on(PosterFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"levels\":8,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":2.50,\"not\":\"poster_panel\"}}",
        frame.taps,
    );
}
