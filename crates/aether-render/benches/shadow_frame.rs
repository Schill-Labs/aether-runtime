//! 9-tap PCF shadow map frame. HighPerformance adapter. Not VSM/PCSS.
use aether_render::ShadowFrame;

fn main() {
    let frame = pollster::block_on(ShadowFrame::open(1280, 720)).expect("discrete adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"map\":{},\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"power\":\"high_performance\",\"adapter\":{},\"technique\":\"pcf9\",\"not\":\"vsm_pcss_rtxgi\"}}",
        frame.map,
        frame.taps,
        json_str(&frame.adapter_name),
    );
}

fn json_str(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
