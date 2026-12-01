//! Full-res filmic curve. Do not copy ms_per_frame into GradeSeal until this runs.
//! `cargo bench -p aether-render --bench grade_frame`
use aether_render::GradeFrame;

fn main() {
    let frame = pollster::block_on(GradeFrame::open(1280, 720)).expect("adapter");
    let ms = frame.measure_ms(16, 120);
    println!(
        "{{\"width\":1280,\"height\":720,\"full\":true,\"taps\":{},\"frames\":120,\"warmup\":16,\"ms_per_frame\":{ms:.4},\"gpu_measured\":true,\"pending_ceiling_ms\":1.10,\"not\":\"grade_panel\"}}",
        frame.taps,
    );
}
