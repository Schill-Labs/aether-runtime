//! Full-res 5-tap luma edge blend. `cargo bench -p aether-render --bench edge_frame`
use aether_render::EdgeFrame;

fn main() {
    let frame = pollster::block_on(EdgeFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"taa\"}}",
        frame.taps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
