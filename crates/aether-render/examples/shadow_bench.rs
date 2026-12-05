//! GPU time of the shadow passes at 1440p with a moving camera (worst case: cascades re-render
//! every frame) and with a static camera (cached). Prints one JSON line per scenario.
//!
//! `shadow_bench [level]` where level is low | medium | high | ultra (default high).
use aether_render::shadow_maps::ShadowSettings;
use aether_render::{neon_grid, Camera, Light, MeshInstance, PointLight, RenderBackend, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(run)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "render thread panicked")?
        .map_err(|e| e.to_string().into())
}

fn scenario(r: &mut Renderer, label: &str, moving: bool, frames: usize) {
    let mut shadow_ms = Vec::new();
    let mut total_ms = Vec::new();
    for i in 0..frames + 6 {
        if moving {
            let a = i as f32 * 0.01;
            r.set_camera(Camera {
                eye: [9.0 * a.cos() + 2.0, 6.0, 11.0 * a.sin() + 8.0],
                target: [0.0, 0.5, 0.0],
                ..Camera::default()
            });
        }
        // Waiting for the GPU after every frame makes each one a profiled sample.
        r.frame();
        r.wait_gpu_idle();
        if i >= 6 {
            if let Some(t) = r.pass_timings() {
                if let Some(ms) = t.get("shadow_maps") {
                    shadow_ms.push(ms);
                    total_ms.push(t.total_ms);
                }
            }
        }
    }
    shadow_ms.sort_by(f64::total_cmp);
    total_ms.sort_by(f64::total_cmp);
    let med = |v: &[f64]| v.get(v.len() / 2).copied().unwrap_or(f64::NAN);
    let p95 = |v: &[f64]| v.get(v.len() * 95 / 100).copied().unwrap_or(f64::NAN);
    if let Some(t) = r.pass_timings() {
        println!("{}", t.to_json());
    }
    println!(
        "{{\"scenario\":\"{label}\",\"samples\":{},\"shadow_ms_median\":{:.3},\"shadow_ms_p95\":{:.3},\"frame_ms_median\":{:.3},\"stats\":\"{:?}\"}}",
        shadow_ms.len(),
        med(&shadow_ms),
        p95(&shadow_ms),
        med(&total_ms),
        r.shadow_stats()
    );
}

fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let level = std::env::args().nth(1).unwrap_or_else(|| "high".into());
    let mut r = pollster::block_on(Renderer::open(2560, 1440, false));
    if r.backend() == RenderBackend::Stub {
        return Err("no GPU adapter".into());
    }
    let mut scene = neon_grid(36);
    // A few hundred extra casters so the cascades have real work.
    for i in 0..400u32 {
        let (x, z) = ((i % 20) as f32 * 3.0 - 30.0, (i / 20) as f32 * 3.0 - 30.0);
        scene.push(MeshInstance::dielectric([x, 0.5, z], 1.0, [0.6, 0.5, 0.4], 0.6));
    }
    scene.push(MeshInstance::dielectric([0.0, 0.02 - 60.0, 0.0], 120.0, [0.26, 0.27, 0.28], 0.85));
    r.set_instances(&scene);
    r.set_light(Light {
        direction: [-0.55, 0.62, 0.55],
        ..Light::default()
    });
    r.set_point_lights(&[
        PointLight::point([3.0, 2.0, 2.0], [1.0, 0.8, 0.6], 40.0, 10.0, true),
        PointLight::point([-4.0, 2.0, 3.0], [0.6, 0.8, 1.0], 40.0, 10.0, true),
        PointLight::spot([0.0, 5.0, -3.0], [0.0, -1.0, 0.2], 40.0, [1.0, 1.0, 0.9], 60.0, 12.0, true),
    ]);
    r.set_shadow_settings(ShadowSettings::for_level(&level));
    println!("{{\"level\":\"{level}\",\"casters\":{}}}", scene.len());
    scenario(&mut r, "moving_camera", true, 90);
    scenario(&mut r, "static_camera", false, 60);
    Ok(())
}
