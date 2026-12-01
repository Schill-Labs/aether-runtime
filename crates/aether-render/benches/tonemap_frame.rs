//! Full-res 5-coefficient filmic curve.
//! `cargo bench -p aether-render --bench tonemap_frame`
use aether_render::TonemapFrame;

fn main() {
    let frame = pollster::block_on(TonemapFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"coeffs\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"exposure\"}}",
        frame.coeffs,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
