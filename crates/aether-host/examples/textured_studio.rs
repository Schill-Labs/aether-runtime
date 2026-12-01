//! Offscreen validation of the shared studio's opaque Lantern material maps.
#[path = "textured_studio/floor.rs"]
mod floor;

#[path = "textured_studio/hdr.rs"]
mod hdr;
#[path = "textured_studio/normal.rs"]
mod normal;
#[path = "textured_studio/skylight.rs"]
mod skylight;
#[path = "textured_studio/strict_capture.rs"]
mod strict_capture;
#[path = "textured_studio/taa.rs"]
mod taa;

use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{IndexedMesh, OpaqueBaseColor, PbrTextureSet, Renderer, RgbaMap};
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

enum Probe {
    Material,
    Hdr,
    Normal,
    Floor,
    Skylight,
    Taa,
    StrictCapture {
        run_id: String,
        taa: bool,
        ray_skylight: bool,
    },
}

async fn run(backend: wgpu::Backends, output: &Path, probe: Probe) -> Result<()> {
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
    if matches!(probe, Probe::Skylight) {
        return skylight::run(&adapter, &fixture, &info, output).await;
    }
    if matches!(probe, Probe::Taa) {
        return taa::run(&adapter, &fixture, &info, output).await;
    }
    if let Probe::StrictCapture {
        run_id,
        taa,
        ray_skylight,
    } = probe
    {
        return strict_capture::run(&adapter, &fixture, &info, output, &run_id, taa, ray_skylight)
            .await;
    }
    let mut renderer = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, &adapter, false).await?;
    renderer.set_camera(fixture.camera);
    renderer.set_instances(&[fixture.instance.mesh]);
    renderer.set_clear(fixture.clear);
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    match probe {
        Probe::Hdr => return hdr::run(&mut renderer, &fixture, &info, output).await,
        Probe::Normal => return normal::run(&mut renderer, &fixture, &info, output).await,
        Probe::Floor => return floor::run(&mut renderer, &fixture, &info, output).await,
        Probe::Skylight | Probe::Taa | Probe::StrictCapture { .. } => unreachable!(),
        Probe::Material => {}
    }
    let geometry = &fixture.geometry;
    let mut legacy = IndexedMesh {
        vertices: geometry.vertices.clone(),
        indices: geometry.indices.clone(),
        emission: [0.0; 3],
    };
    let mesh = std::slice::from_ref(&legacy);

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

    let maps = fixture.material_textures();
    let mesh = std::slice::from_ref(geometry);
    renderer.set_material_indexed_meshes(mesh, &[Some(maps)])?;
    assert_eq!(renderer.indexed_texture_count(), 3);
    let full = capture(&mut renderer).await?;

    let neutral_mr = PbrTextureSet {
        metallic_roughness: None,
        ..maps
    };
    renderer.set_material_indexed_meshes(mesh, &[Some(neutral_mr)])?;
    let without_mr = capture(&mut renderer).await?;
    let mr_delta = changed_pixels(&full, &without_mr);
    assert!(
        mr_delta >= 100,
        "metallic-roughness did not change the Lantern: {mr_delta} pixels"
    );

    let black = Some(RgbaMap {
        width: 1,
        height: 1,
        rgba: &[0, 0, 0, 255],
    });
    let no_emission = PbrTextureSet {
        emissive: black,
        ..maps
    };
    renderer.set_material_indexed_meshes(mesh, &[Some(no_emission)])?;
    let without_emission = capture(&mut renderer).await?;
    let emissive_delta = changed_pixels(&full, &without_emission);
    assert!(
        emissive_delta >= 100,
        "emissive map did not change the Lantern: {emissive_delta} pixels"
    );

    // Compare the packed linear G/B texels to the same factors applied directly.
    let packed = Some(RgbaMap {
        width: 1,
        height: 1,
        rgba: &[199, 128, 64, 71],
    });
    renderer.set_material_indexed_meshes(
        mesh,
        &[Some(PbrTextureSet {
            metallic_roughness: packed,
            ..no_emission
        })],
    )?;
    let packed_frame = capture(&mut renderer).await?;
    let mut factors = fixture.instance.mesh;
    factors.roughness *= 128.0 / 255.0;
    factors.metallic *= 64.0 / 255.0;
    renderer.set_instances(&[factors]);
    renderer.set_material_indexed_meshes(
        mesh,
        &[Some(PbrTextureSet {
            metallic_roughness: None,
            ..no_emission
        })],
    )?;
    let linear_error = changed_pixels(&packed_frame, &capture(&mut renderer).await?);
    assert_eq!(
        linear_error, 0,
        "packed material data must be linear and use G/B"
    );
    renderer.set_instances(&[fixture.instance.mesh]);

    // The same emitted radiance can come from a decoded sRGB sample or a linear factor.
    let gray = Some(RgbaMap {
        width: 1,
        height: 1,
        rgba: &[128, 128, 128, 0],
    });
    renderer.set_material_indexed_meshes(
        mesh,
        &[Some(PbrTextureSet {
            emissive: gray,
            ..maps
        })],
    )?;
    let gray_frame = capture(&mut renderer).await?;
    let gray_linear = ((128.0_f32 / 255.0 + 0.055) / 1.055).powf(2.4);
    legacy.emission = [gray_linear; 3];
    renderer.set_material_indexed_meshes(
        std::slice::from_ref(&legacy),
        &[Some(PbrTextureSet {
            emissive: None,
            ..maps
        })],
    )?;
    let srgb_error = changed_pixels(&gray_frame, &capture(&mut renderer).await?);
    assert_eq!(
        srgb_error, 0,
        "sRGB emissive texels must multiply the linear factor"
    );

    let extra = IndexedMesh {
        vertices: geometry.vertices.clone(),
        indices: geometry.indices.clone(),
        emission: geometry.emission,
    };
    let two_meshes = [legacy, extra];
    renderer.set_material_indexed_meshes(&two_meshes, &[Some(maps); 2])?;
    let shared_count = renderer.indexed_texture_count();
    assert_eq!(
        shared_count, 3,
        "two draws must share the same three authored GPU maps"
    );
    let reused = PbrTextureSet {
        metallic_roughness: maps.base_color,
        emissive: maps.base_color,
        ..maps
    };
    renderer.set_material_indexed_meshes(&two_meshes, &[Some(reused); 2])?;
    let split_count = renderer.indexed_texture_count();
    assert_eq!(
        split_count, 2,
        "the same bytes require separate sRGB and linear formats"
    );

    fs::create_dir_all(output)?;
    write_png(&output.join("lantern-materials.png"), &full)?;
    write_png(
        &output.join("lantern-neutral-metallic-roughness.png"),
        &without_mr,
    )?;
    write_png(&output.join("lantern-emissive-off.png"), &without_emission)?;
    write_png(&output.join("lantern-base-color.png"), &textured)?;
    write_png(&output.join("lantern-white.png"), &white)?;
    let report = json!({
        "workload": "Photoreal studio Lantern, opaque material maps",
        "asset": "public/scenes/photoreal-studio/Lantern.glb",
        "adapter": info.name, "backend": format!("{:?}", info.backend),
        "driver": info.driver, "driver_info": info.driver_info,
        "output_size": STUDIO_EXTENT, "geometry": fixture.geometry_receipt(),
        "changed_rgb_pixels_vs_white": texture_delta, "changed_rgb_pixels_vs_constant_uv": uv_delta,
        "changed_pixel_min_channel_delta": 3, "white_fallback_exact": true,
        "changed_rgb_pixels_vs_neutral_metallic_roughness": mr_delta,
        "changed_rgb_pixels_vs_disabled_emissive": emissive_delta,
        "linear_control_pixels_with_error_at_threshold": linear_error,
        "srgb_control_pixels_with_error_at_threshold": srgb_error,
        "shared_two_draw_texture_count": shared_count,
        "shared_source_separate_color_spaces_texture_count": split_count,
        "missing_uv_rejected": true, "opaque_alpha_ignored": true,
    });
    let report = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &report)?;
    println!("{report}");
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [backend, output, flags @ ..] = args.as_slice() else {
        return Err(
            "usage: textured_studio <vulkan|dx12> <output directory> [--hdr | --normal | --floor | --skylight | --taa]"
                .into(),
        );
    };
    let probe = match flags {
        [] => Probe::Material,
        [flag] if flag == "--hdr" => Probe::Hdr,
        [flag] if flag == "--normal" => Probe::Normal,
        [flag] if flag == "--floor" => Probe::Floor,
        [flag] if flag == "--skylight" => Probe::Skylight,
        [flag] if flag == "--taa" => Probe::Taa,
        [flag, rest @ ..] if flag == "--strict-capture" => {
            let mut run_id = "aether-strict-1".to_string();
            let mut taa = false;
            let mut ray_skylight = false;
            let mut iter = rest.iter();
            while let Some(arg) = iter.next() {
                match arg.to_str() {
                    Some("--run-id") => {
                        run_id = iter
                            .next()
                            .and_then(|v| v.to_str())
                            .ok_or("--run-id requires a value")?
                            .to_string();
                    }
                    Some("--taa") => taa = true,
                    Some("--ray-skylight") => ray_skylight = true,
                    _ => return Err("unexpected --strict-capture flag".into()),
                }
            }
            Probe::StrictCapture {
                run_id,
                taa,
                ray_skylight,
            }
        }
        _ => return Err("expected optional --hdr, --normal, --floor, --skylight, --taa, or --strict-capture".into()),
    };
    let backend = match backend.to_str() {
        Some("vulkan") => wgpu::Backends::VULKAN,
        Some("dx12") => wgpu::Backends::DX12,
        _ => return Err("backend must be vulkan or dx12".into()),
    };
    pollster::block_on(run(backend, Path::new(output), probe))
}
