//! Four-level min-depth pyramid plus a half-res occlusion test.
//! `cargo bench -p aether-render --bench hiz_frame`
use aether_render::HizFrame;

fn main() {
    let frame = pollster::block_on(HizFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"levels\":{},\"half\":true,\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"ao\"}}",
        frame.levels_n,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
