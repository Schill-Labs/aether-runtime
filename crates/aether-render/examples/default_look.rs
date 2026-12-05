//! Render the out-of-the-box look (no preset applied) to a PNG: `default_look <out.png>`.
use aether_render::{neon_grid, Camera, MeshInstance, RenderBackend, Renderer};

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
    let out = std::env::args().nth(1).ok_or("usage: default_look <out.png>")?;
    let (w, h) = (960u32, 540u32);
    let mut r = pollster::block_on(Renderer::open(w, h, false));
    if r.backend() == RenderBackend::Stub {
        return Err("no GPU adapter".into());
    }
    let mut scene = neon_grid(36);
    scene.push(MeshInstance::dielectric([0.0, 0.4, 5.5], 0.8, [0.8, 0.8, 0.8], 0.5));
    r.set_instances(&scene);
    r.set_camera(Camera {
        eye: [9.0, 6.0, 11.0],
        target: [0.0, 0.5, 0.0],
        ..Camera::default()
    });
    for _ in 0..8 {
        r.frame();
    }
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
    println!("{{\"mean_luma\":{mean:.1},\"luma_stddev\":{:.1}}}", var.sqrt());
    Ok(())
}
