//! 64 skinned characters, 30 bones, two influences. HighPerformance adapter.
use aether_render::SkinFrame;

fn main() {
    let mut frame = pollster::block_on(SkinFrame::open(1280, 720)).expect("discrete adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"chars\":{},\"bones\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"influences\":2,\"power\":\"high_performance\",\"adapter\":{},\"not\":\"anim_blueprint\"}}",
        frame.chars,
        frame.bones_per_char,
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
