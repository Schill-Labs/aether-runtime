//! One indexed mesh, 1,048,576 triangles, HighPerformance adapter.
use aether_render::MeshBudget;

fn main() {
    let mesh = pollster::block_on(MeshBudget::open(1280, 720)).expect("discrete adapter");
    let ms = mesh.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"tris\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"indexed\":true,\"instanced\":false,\"power\":\"high_performance\",\"adapter\":{},\"not\":\"nanite_ism\"}}",
        mesh.tris,
        json_str(&mesh.adapter_name),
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
