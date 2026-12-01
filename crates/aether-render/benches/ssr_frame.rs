//! Half-res 8-step screen-space march. Copy ms_per_frame into SsrSeal only after this runs.
//! `cargo bench -p aether-render --bench ssr_frame`
use aether_render::SsrFrame;

fn main() {
    let frame = pollster::block_on(SsrFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"steps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"ssr_panel\"}}",
        frame.steps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
