//! Full-res 3-tap chromatic split. `cargo bench -p aether-render --bench chroma_frame`
use aether_render::ChromaFrame;

fn main() {
    let frame = pollster::block_on(ChromaFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"shift\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"grade\"}}",
        frame.shift,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
