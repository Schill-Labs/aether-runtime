//! Render the out-of-the-box look (no preset applied) to a PNG: `default_look <out.png>`.
use aether_render::shadow_maps::ShadowSettings;
use aether_render::{neon_grid, Camera, Light, MeshInstance, RenderBackend, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Unoptimized builds need more than the default main-thread stack to create the pipelines.
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(run)
        .map_err(|e| e.to_string())?
        .join()
        .map_err(|_| "render thread panicked")?
        .map_err(|e| e.to_string().into())
}

fn run() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().ok_or("usage: default_look <out.png> [--no-shadows] [--matte-ground]")?;
    let flags: Vec<String> = args.collect();
    let no_shadows = flags.iter().any(|f| f == "--no-shadows");
    let matte_ground = flags.iter().any(|f| f == "--matte-ground");
    let (w, h) = (960u32, 540u32);
    let mut r = pollster::block_on(Renderer::open(w, h, false));
    if r.backend() == RenderBackend::Stub {
        return Err("no GPU adapter".into());
    }
    let mut scene = neon_grid(36);
    scene.push(MeshInstance::dielectric([0.0, 0.4, 5.5], 0.8, [0.8, 0.8, 0.8], 0.5));
    if matte_ground {
        // A large matte slab as the ground so shadows and contact are visible on it.
        scene.push(MeshInstance::dielectric([0.0, 0.02 - 60.0, 0.0], 120.0, [0.26, 0.27, 0.28], 0.85));
    }
    // Sun from the camera's left so cast shadows fall into view instead of behind the cubes.
    r.set_light(Light {
        direction: [-0.55, 0.62, 0.55],
        ..Light::default()
    });
    if no_shadows {
        r.set_shadow_settings(ShadowSettings::disabled());
    }
    r.set_instances(&scene);
    r.set_camera(Camera {
        eye: [9.0, 6.0, 11.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    for _ in 0..8 {
        r.frame();
    }
    let stats = r.shadow_stats();
    let rgba = pollster::block_on(r.capture_rgba())?;
    let file = std::io::BufWriter::new(std::fs::File::create(&out)?);
    let mut enc = png::Encoder::new(file, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&rgba)?;
    let luma: Vec<f32> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]))
        .collect();
    let mean = luma.iter().sum::<f32>() / luma.len() as f32;
    let var = luma.iter().map(|l| (l - mean) * (l - mean)).sum::<f32>() / luma.len() as f32;
    println!(
        "{{\"mean_luma\":{mean:.1},\"luma_stddev\":{:.1},\"shadow_stats\":{stats:?}}}",
        var.sqrt()
    );
    Ok(())
}
