//! Full-res 4-tap anisotropic stretch. `cargo bench -p aether-render --bench aniso_frame`
use aether_render::AnisoFrame;

fn main() {
    let frame = pollster::block_on(AnisoFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"adapter\":\"{}\",\"backend\":\"{}\",\"not\":\"blur\"}}",
        frame.taps,
        frame.adapter_name.replace('"', "'"),
        frame.backend,
    );
}
