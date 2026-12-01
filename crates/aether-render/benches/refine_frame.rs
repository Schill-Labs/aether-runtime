//! Half-res 4-step binary reflection refine. Copy ms_per_frame into RefineSeal after this runs.
//! `cargo bench -p aether-render --bench refine_frame`
use aether_render::RefineFrame;

fn main() {
    let frame = pollster::block_on(RefineFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"half\":true,\"steps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"ssr_march\"}}",
        frame.steps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
