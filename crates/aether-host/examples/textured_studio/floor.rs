use crate::{capture, changed_pixels, write_png, Result, WIDTH};
use aether_host::studio::StudioScene;
use aether_render::{Light, Renderer};
use serde_json::json;
use std::{fs, path::Path};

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
    renderer.set_ibl_intensity(studio.environment_intensity);
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;

    renderer.set_indexed_materials(
        std::slice::from_ref(&studio.geometry),
        &[Some(studio.indexed_material())],
    )?;
    let model = capture(renderer).await?;
    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    renderer.set_instances(&[studio.instance.mesh, studio.floor.instance.mesh]);
    renderer.set_indexed_materials(
        &meshes,
        &[
            Some(studio.indexed_material()),
            Some(studio.floor.material(false).into()),
        ],
    )?;
    let flat = capture(renderer).await?;
    renderer.set_indexed_materials(
        &meshes,
        &[
            Some(studio.indexed_material()),
            Some(studio.floor.material(true).into()),
        ],
    )?;
    let shaded = capture(renderer).await?;

    let mut lit_floor = 0;
    let mut largest_darkening = (0, 0);
    for (pixel, ((model, flat), shaded)) in model
        .as_chunks::<4>()
        .0
        .iter()
        .zip(flat.as_chunks::<4>().0.iter())
        .zip(shaded.as_chunks::<4>().0.iter())
        .enumerate()
    {
        assert!(
            shaded[..3]
                .iter()
                .zip(&flat[..3])
                .all(|(a, b)| *a <= b.saturating_add(1)),
            "receiver visibility unexpectedly added light"
        );
        if model != flat && flat == shaded {
            lit_floor += 1;
        }
        let darkening: u16 = flat[..3]
            .iter()
            .zip(&shaded[..3])
            .map(|(a, b)| u16::from(a.saturating_sub(*b)))
            .sum();
        if darkening > largest_darkening.1 {
            largest_darkening = (pixel, darkening);
        }
    }
    let floor_pixels = changed_pixels(&model, &flat);
    let shadow_pixels = changed_pixels(&flat, &shaded);
    assert!(floor_pixels > 250_000 && lit_floor > 50_000 && shadow_pixels > 1_000);
    assert!(largest_darkening.1 > 60);
    assert_eq!(renderer.indexed_texture_count(), 5);

    fs::create_dir_all(output)?;
    write_png(&output.join("studio-without-occlusion.png"), &flat)?;
    write_png(&output.join("studio-authored-occlusion.png"), &shaded)?;
    let (index, delta) = largest_darkening;
    let report = json!({
        "backend": format!("{:?}", info.backend),
        "adapter": info.name,
        "geometry": studio.geometry_receipt(),
        "gpu_textures": renderer.indexed_texture_count(),
        "floor_pixels_at_3_codes": floor_pixels,
        "occluded_pixels_at_3_codes": shadow_pixels,
        "unchanged_floor_pixels": lit_floor,
        "strongest_shadow": {
            "xy": [index % WIDTH as usize, index / WIDTH as usize],
            "total_rgb_code_decrease": delta,
        },
    });
    let text = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("floor-report.json"), &text)?;
    println!("{text}");
    Ok(())
}
