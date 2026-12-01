//! Discrete-GPU lit grid + post. HighPerformance adapter only. Not Nanite/ISM/RTXGI.
use aether_render::{neon_grid, Camera, Renderer};

fn main() {
    let mut r = pollster::block_on(Renderer::open_discrete(1280, 720));
    r.set_camera(Camera {
        eye: [18.0, 14.0, 22.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    r.set_instances(&neon_grid(2048));
    let (ms, gpu) = r.measure_lit_ms(16, 120);
    let stats = r.frame_stats();
    println!(
        "{{\"width\":1280,\"height\":720,\"instances\":{},\"triangles\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":{gpu},\"ibl\":{},\"ssr\":{},\"bounce\":{},\"adapter\":{},\"power\":\"high_performance\",\"not\":\"nanite_ism_rtxgi\"}}",
        stats.instances,
        stats.triangles,
        stats.ibl,
        stats.ssr,
        stats.bounce_field,
        json_str(&r.adapter_name()),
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
