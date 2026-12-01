use crate::{capture, changed_pixels, write_png, Result, HEIGHT, WIDTH};
use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{Camera, HdrEnvironment, IndexedMesh, Light, MeshInstance, Renderer, Vertex};
use glam::Vec3;
use serde_json::{json, Value};
use std::{fs, path::Path};

const W: u32 = 32;
const H: u32 = 16;
const RADIANCE: [f32; 3] = [2.0, 1.0, 0.25];
const RED: [f32; 3] = [4.0, 0.1, 0.1];
const GREEN: [f32; 3] = [0.1, 4.0, 0.1];
const NORTH: [f32; 3] = [0.1, 0.1, 4.0];
const SOUTH: [f32; 3] = [4.0, 4.0, 0.1];

pub async fn run(
    renderer: &mut Renderer,
    studio: &StudioScene,
    info: &wgpu::AdapterInfo,
    output: &Path,
) -> Result<()> {
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_ibl_intensity(1.0);
    let uniform = vec![RADIANCE; (W * H) as usize];
    renderer.set_hdr_environment(Some(panorama(&uniform)))?;
    let mirror = card(renderer, Vec3::Z, 1.0, 1.0, 0.04).await?;
    assert_radiance(mirror, RADIANCE);
    let rough_mirror = card(renderer, Vec3::Z, 1.0, 1.0, 1.0).await?;
    assert_radiance(rough_mirror, RADIANCE);
    let matte = card(renderer, Vec3::Z, 0.0, 0.5, 1.0).await?;
    assert_radiance(matte, RADIANCE.map(|value| value * 0.52));
    renderer.set_ibl_intensity(0.5);
    let half = card(renderer, Vec3::Z, 1.0, 1.0, 0.04).await?;
    assert_radiance(half, RADIANCE.map(|value| value * 0.5));

    let directional: Vec<_> = (0..W * H)
        .map(|pixel| match (pixel % W, pixel / W) {
            (_, 0..=2) => NORTH,
            (_, 13..=15) => SOUTH,
            (20..=27, _) => RED,
            (0..=3 | 28..=31, _) => GREEN,
            _ => [0.1; 3],
        })
        .collect();
    renderer.set_hdr_environment(Some(panorama(&directional)))?;
    renderer.set_ibl_intensity(1.0);
    let plus_z = card(renderer, Vec3::Z, 1.0, 1.0, 0.04).await?;
    assert_radiance(plus_z, RED);
    renderer.set_environment_yaw(90.0)?;
    let yawed = card(renderer, Vec3::Z, 1.0, 1.0, 0.04).await?;
    assert_radiance(yawed, GREEN);
    let north = card(renderer, Vec3::Y, 1.0, 1.0, 0.04).await?;
    let south = card(renderer, -Vec3::Y, 1.0, 1.0, 0.04).await?;
    assert_radiance(north, NORTH);
    assert_radiance(south, SOUTH);

    renderer.set_camera(studio.camera);
    renderer.set_instances(&[studio.instance.mesh]);
    renderer.set_material_indexed_meshes(
        std::slice::from_ref(&studio.geometry),
        &[Some(studio.material_textures())],
    )?;
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
    renderer.set_environment_yaw(0.0)?;
    renderer.set_ibl_intensity(studio.environment_intensity);
    let authored = capture(renderer).await?;
    renderer.set_environment_yaw(60.0)?;
    let rotated = capture(renderer).await?;
    renderer.set_environment_yaw(0.0)?;
    renderer.set_ibl_intensity(0.0);
    let dark = capture(renderer).await?;
    let rotation_delta = changed_pixels(&authored, &rotated);
    let lighting_delta = changed_pixels(&authored, &dark);
    assert!(rotation_delta >= 1000 && lighting_delta >= 1000,
        "authored panorama did not light the model: yaw {rotation_delta}, intensity {lighting_delta}");

    fs::create_dir_all(output)?;
    for (name, rgba) in [
        ("lantern-hdr.png", authored),
        ("lantern-hdr-yaw60.png", rotated),
        ("lantern-hdr-off.png", dark),
    ] {
        write_png(&output.join(name), &rgba)?;
    }

    renderer.set_ibl_intensity(studio.environment_intensity);
    let timing = time(renderer, studio)?;
    fs::write(
        output.join("gpu-timings.json"),
        serde_json::to_vec_pretty(&timing)?,
    )?;
    let report = json!({
        "adapter": info.name, "backend": format!("{:?}", info.backend),
        "driver": info.driver, "driver_info": info.driver_info,
        "output_size": STUDIO_EXTENT, "geometry": studio.geometry_receipt(),
        "changed_rgb_pixels_yaw60": rotation_delta, "changed_rgb_pixels_intensity_zero": lighting_delta,
        "controls": { "uniform_radiance": RADIANCE, "uniform_mirror_rgb": mirror,
            "uniform_rough_mirror_rgb": rough_mirror, "uniform_matte_rgb": matte, "half_intensity_rgb": half,
            "plus_z_rgb": plus_z, "yaw90_rgb": yawed, "north_rgb": north, "south_rgb": south },
    });
    let text = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &text)?;
    println!("{text}");
    Ok(())
}

fn panorama(rgb: &[[f32; 3]]) -> HdrEnvironment<'_> {
    HdrEnvironment {
        width: W,
        height: H,
        rgb,
    }
}

async fn card(
    renderer: &mut Renderer,
    normal: Vec3,
    metallic: f32,
    color: f32,
    roughness: f32,
) -> Result<[u8; 3]> {
    let up = normal.cross(Vec3::X);
    let vertices = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| Vertex {
            position: (Vec3::X * x + up * y).to_array(),
            normal: normal.to_array(),
        })
        .to_vec();
    renderer.set_camera(Camera {
        eye: (normal * 3.0).to_array(),
        target: [0.0; 3],
        up: up.to_array(),
        ..Camera::default()
    });
    renderer.set_indexed_meshes(&[IndexedMesh {
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }])?;
    let mut material = MeshInstance::dielectric([0.0; 3], 1.0, [color; 3], roughness);
    material.metallic = metallic;
    renderer.set_instances(&[material]);
    let rgba = capture(renderer).await?;
    let center = ((HEIGHT / 2 * WIDTH + WIDTH / 2) * 4) as usize;
    Ok(rgba[center..center + 3].try_into()?)
}

fn assert_radiance(rgb: [u8; 3], radiance: [f32; 3]) {
    let expected = radiance.map(|value| {
        let linear = value / (1.0 + value);
        let srgb = if linear <= 0.0031308 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    });
    assert!(
        rgb.iter()
            .zip(expected)
            .all(|(actual, expected)| actual.abs_diff(expected) <= 3),
        "HDR screenshot RGB {rgb:?} differs from {expected:?} for radiance {radiance:?}"
    );
}

fn time(renderer: &mut Renderer, studio: &StudioScene) -> Result<Value> {
    let mut runs = Vec::new();
    for (repeat, order) in [[false, true], [true, false], [false, true]]
        .into_iter()
        .enumerate()
    {
        for hdr in order {
            renderer.set_hdr_environment(hdr.then(|| studio.hdr_environment()))?;
            for _ in 0..30 {
                renderer.frame();
            }
            let samples = renderer.profile_gpu_frames(120, |_, _, _| Ok(()))?;
            assert_eq!(samples.len(), 120);
            let rows: Vec<_> = samples
                .iter()
                .map(|sample| {
                    assert!(
                        sample.total_ms.is_finite() && sample.total_ms > 0.0 && sample.pbr_ms > 0.0
                    );
                    [sample.total_ms, sample.pbr_ms, sample.post_ms]
                })
                .collect();
            runs.push(json!({"repeat": repeat, "hdr": hdr, "samples_ms": rows}));
        }
    }
    Ok(json!({
        "extent": STUDIO_EXTENT, "warmup_frames": 30,
        "columns": ["gpu_total_ms", "pbr_ms", "post_ms"], "runs": runs,
    }))
}
