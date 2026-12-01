//! Full-res hue rotate. Do not copy ms_per_frame into HueSeal until this runs.
//! `cargo bench -p aether-render --bench hue_frame`
use aether_render::HueFrame;

fn main() {
    let frame = pollster::block_on(HueFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"degrees\":15,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":3.30,\"not\":\"hue_panel\"}}",
        frame.taps,
    );
}
