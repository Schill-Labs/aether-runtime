//! Offscreen validation of the shared studio's full opaque Lantern base color.
use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{OpaqueBaseColor, Renderer};
use serde_json::json;
use std::{error::Error, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = STUDIO_EXTENT[0];
const HEIGHT: u32 = STUDIO_EXTENT[1];

fn changed_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| {
            a[..3]
                .iter()
                .zip(&b[..3])
                .any(|(&x, &y)| x.abs_diff(y) >= 3)
        })
        .count()
}

fn write_png(path: &Path, rgba: &[u8]) -> Result<()> {
    let mut encoder = png::Encoder::new(fs::File::create(path)?, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}

async fn capture(renderer: &mut Renderer) -> Result<Vec<u8>> {
    if !renderer.frame() {
        return Err("expected a native PBR frame".into());
    }
    let rgba = renderer.capture_rgba().await?;
    assert_eq!(rgba.len(), (WIDTH * HEIGHT * 4) as usize);
    Ok(rgba)
}

async fn run(backend: wgpu::Backends, output: &Path) -> Result<()> {
    let fixture = StudioScene::load(&StudioScene::default_asset_root()?)?;
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = backend;
    let instance = wgpu::Instance::new(descriptor);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })
        .await?;
    let info = adapter.get_info();
    if info.device_type == wgpu::DeviceType::Cpu {
        return Err("textured studio evidence requires a hardware adapter".into());
    }
    let mut renderer = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, &adapter, false).await?;
    renderer.set_camera(fixture.camera);
    renderer.set_instances(&[fixture.instance.mesh]);
    renderer.set_clear(fixture.clear);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    let mesh = std::slice::from_ref(&fixture.geometry);

    renderer.set_indexed_meshes(mesh)?;
    let white = capture(&mut renderer).await?;
    renderer.set_textured_indexed_meshes(mesh, &[None])?;
    let fallback = capture(&mut renderer).await?;
    assert_eq!(
        white, fallback,
        "a missing texture must preserve the legacy material"
    );

    let map = fixture.base_color();
    let missing_uv = OpaqueBaseColor {
        texcoords: &[],
        ..map
    };
    assert!(renderer
        .set_textured_indexed_meshes(mesh, &[Some(missing_uv)])
        .is_err());
    assert_eq!(
        white,
        capture(&mut renderer).await?,
        "invalid UVs must preserve the current draw"
    );

    renderer.set_textured_indexed_meshes(mesh, &[Some(map)])?;
    let textured = capture(&mut renderer).await?;

    let constant_uv = vec![[0.0; 2]; map.texcoords.len()];
    renderer.set_textured_indexed_meshes(
        mesh,
        &[Some(OpaqueBaseColor {
            texcoords: &constant_uv,
            ..map
        })],
    )?;
    let constant = capture(&mut renderer).await?;
    let texture_delta = changed_pixels(&white, &textured);
    let uv_delta = changed_pixels(&constant, &textured);
    assert!(
        texture_delta >= 100 && uv_delta >= 100,
        "expected visible texture and UV variation, got {texture_delta} and {uv_delta} pixels"
    );

    let mut zero_alpha = map.rgba.to_vec();
    for pixel in zero_alpha.chunks_exact_mut(4) {
        pixel[3] = 0;
    }
    renderer.set_textured_indexed_meshes(
        mesh,
        &[Some(OpaqueBaseColor {
            rgba: &zero_alpha,
            ..map
        })],
    )?;
    assert_eq!(
        textured,
        capture(&mut renderer).await?,
        "opaque materials must ignore base-color alpha"
    );

    fs::create_dir_all(output)?;
    write_png(&output.join("lantern-base-color.png"), &textured)?;
    write_png(&output.join("lantern-white.png"), &white)?;
    let report = json!({
        "workload": "Photoreal studio Lantern, opaque base color",
        "asset": "public/scenes/photoreal-studio/Lantern.glb",
        "adapter": info.name, "backend": format!("{:?}", info.backend),
        "driver": info.driver, "driver_info": info.driver_info,
        "output_size": STUDIO_EXTENT, "geometry": fixture.geometry_receipt(),
        "changed_rgb_pixels_vs_white": texture_delta, "changed_rgb_pixels_vs_constant_uv": uv_delta,
        "changed_pixel_min_channel_delta": 3, "white_fallback_exact": true,
        "missing_uv_rejected": true, "opaque_alpha_ignored": true,
    });
    let report = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &report)?;
    println!("{report}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [backend, output] = args.as_slice() else {
        return Err("usage: textured_studio <vulkan|dx12> <output directory>".into());
    };
    let backend = match backend.to_str() {
        Some("vulkan") => wgpu::Backends::VULKAN,
        Some("dx12") => wgpu::Backends::DX12,
        _ => return Err("backend must be vulkan or dx12".into()),
    };
    pollster::block_on(run(backend, Path::new(output)))
}
