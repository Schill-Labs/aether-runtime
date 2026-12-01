//! 50k soft particles with depth collision. HighPerformance adapter.
use aether_render::ParticleFrame;

fn main() {
    let frame = pollster::block_on(ParticleFrame::open(1280, 720)).expect("discrete adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"count\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"soft\":true,\"depth_collision\":true,\"power\":\"high_performance\",\"adapter\":{},\"not\":\"niagara_vfx_graph\"}}",
        frame.count,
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
