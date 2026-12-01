//! Standalone full-resolution highlight knee benchmark.
//! `cargo bench -p aether-render --bench knee_frame`
use aether_render::{KneeFrame, RenderError};
use serde_json::json;
use wgpu::DeviceType;

fn main() {
    let (width, height, warmup, frames) = (1280, 720, 16, 120);
    let frame = match pollster::block_on(KneeFrame::open(width, height)) {
        Ok(frame) => frame,
        Err(RenderError::NoAdapter) => {
            println!("{}", json!({"gpu_measured": false, "source": "no_adapter"}));
            return;
        }
        Err(error) => panic!("{error}"),
    };
    let ms = frame.measure_ms(warmup, frames).expect("GPU frame submission");
    assert!(ms.is_finite() && ms > 0.0);
    let gpu_measured = matches!(
        frame.adapter.device_type,
        DeviceType::IntegratedGpu | DeviceType::DiscreteGpu | DeviceType::VirtualGpu
    );
    println!(
        "{}",
        json!({
            "width": width,
            "height": height,
            "full": true,
            "knee": 0.75,
            "taps": frame.taps,
            "frames": frames,
            "warmup": warmup,
            "ms_per_frame": ms,
            "gpu_measured": gpu_measured,
            "source": "standalone_wgpu_wall_clock",
            "adapter": frame.adapter.name,
            "backend": format!("{:?}", frame.adapter.backend),
        })
    );
}
