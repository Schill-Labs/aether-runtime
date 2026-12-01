//! Full-res 16-stop 1D lookup. `cargo bench -p aether-render --bench lut_frame`
use aether_render::LutFrame;

fn main() {
    let frame = pollster::block_on(LutFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"stops\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"filmic\"}}",
        frame.stops,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
