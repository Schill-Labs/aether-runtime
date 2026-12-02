use crate::{capture, changed_pixels, write_png, Result, HEIGHT, WIDTH};
use aether_host::studio::{StudioScene, STUDIO_EXTENT};
use aether_render::{
    Camera, IndexedMaterial, IndexedMesh, Light, MeshInstance, PbrTextureSet, Renderer, RgbaMap,
    TangentNormalMap, Vertex,
};
use glam::Vec3;
use serde_json::json;
use std::{fs, path::Path};

const SWATCH: [u8; 4] = [205, 170, 220, 0];

pub async fn run(
    renderer: &mut Renderer,
    studio: &StudioScene,
    info: &wgpu::AdapterInfo,
    output: &Path,
) -> Result<()> {
    renderer.set_camera(Camera {
        eye: [0.0, 0.0, 3.0],
        target: [0.0; 3],
        ..Camera::default()
    });
    renderer.set_ibl_intensity(0.0);
    renderer.set_light(Light {
        direction: [0.6, 0.5, 0.6],
        color: [1.0; 3],
        intensity: 4.0,
    });
    let mut pose = MeshInstance::dielectric([0.0; 3], 1.0, [0.6; 3], 0.9);
    let mut controls = Vec::new();
    for (name, tangent, sign, scale, yaw) in [
        ("positive", Vec3::X, 1.0, 1.0, 0.0),
        ("negative_handedness", Vec3::X, -1.0, 1.0, 0.0),
        ("scaled_rotated_frame", Vec3::Y, 1.0, 0.5, 0.3),
        ("zero_strength", Vec3::X, 1.0, 0.0, 0.0),
    ] {
        pose.yaw = yaw;
        renderer.set_instances(&[pose]);
        let tangents = [[tangent.x, tangent.y, tangent.z, sign]; 4];
        let material = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &[[0.5; 2]; 4],
                base_color: None,
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: Some(TangentNormalMap {
                map: RgbaMap {
                    width: 1,
                    height: 1,
                    rgba: &SWATCH,
                },
                tangents: &tangents,
                scale,
            }),
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        };
        renderer.set_indexed_materials(&[card(Vec3::Z)], &[Some(material)])?;
        let mapped = center(&capture(renderer).await?);
        let [x, y, z] =
            [SWATCH[0], SWATCH[1], SWATCH[2]].map(|v| f32::from(v) * (2.0 / 255.0) - 1.0);
        let bitangent = Vec3::Z.cross(tangent) * sign;
        let expected = (tangent * (x * scale) + bitangent * (y * scale) + Vec3::Z * z).normalize();
        renderer.set_indexed_meshes(&[card(expected)])?;
        let reference = center(&capture(renderer).await?);
        assert!(
            mapped
                .iter()
                .zip(reference)
                .all(|(actual, reference)| actual.abs_diff(reference) <= 3),
            "{name}: normal-mapped RGB {mapped:?} differs from geometric reference {reference:?}"
        );
        controls.push(
            json!({"name":name, "normal_mapped_rgb":mapped, "geometric_reference_rgb":reference}),
        );
    }
    let red = |i: usize| controls[i]["normal_mapped_rgb"][0].as_u64().unwrap();
    assert!(
        red(0).abs_diff(red(1)) >= 6 && red(0).abs_diff(red(3)) >= 6,
        "known tangent sign and strength must visibly affect the swatch: {controls:?}"
    );

    renderer.set_camera(studio.camera);
    renderer.set_instances(&[studio.instance.mesh]);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
    renderer.set_ibl_intensity(studio.environment_intensity);
    let mesh = std::slice::from_ref(&studio.geometry);
    let material = studio.indexed_material();
    let normal = material.normal_map.ok_or("authored normal map missing")?;

    renderer.set_indexed_materials(mesh, &[Some(material)])?;
    assert_eq!(renderer.indexed_texture_count(), 4);
    let mapped = capture(renderer).await?;
    let unperturbed = IndexedMaterial::from(material.textures);
    renderer.set_indexed_materials(mesh, &[Some(unperturbed)])?;
    assert_eq!(renderer.indexed_texture_count(), 3);
    let plain = capture(renderer).await?;
    let delta = changed_pixels(&mapped, &plain);
    assert!(
        delta >= 1000,
        "normal map did not affect the Lantern: {delta} pixels"
    );

    fs::create_dir_all(output)?;
    write_png(&output.join("lantern-normal-map.png"), &mapped)?;
    write_png(&output.join("lantern-geometric-normals.png"), &plain)?;
    renderer.set_indexed_materials(mesh, &[Some(material)])?;
    let mut runs = Vec::new();
    for repeat in 0..3 {
        for _ in 0..30 {
            assert!(renderer.frame());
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
        runs.push(json!({"repeat": repeat, "samples_ms": rows}));
    }
    let timing = json!({
        "scene": "authored_lantern_hdr_with_normal_map",
        "extent": STUDIO_EXTENT, "warmup_frames": 30,
        "columns": ["gpu_total_ms", "pbr_ms", "post_ms"], "runs": runs,
    });
    fs::write(
        output.join("gpu-timings.json"),
        serde_json::to_vec_pretty(&timing)?,
    )?;
    let report = json!({
        "adapter": info.name, "backend": format!("{:?}", info.backend),
        "driver": info.driver, "driver_info": info.driver_info,
        "output_size": STUDIO_EXTENT, "geometry": studio.geometry_receipt(),
        "normal_map_size": [normal.map.width, normal.map.height],
        "changed_rgb_pixels_vs_geometric_normals": delta, "changed_pixel_min_channel_delta": 3,
        "swatch_linear_rgba8": SWATCH, "controls": controls,
    });
    let text = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &text)?;
    println!("{text}");
    Ok(())
}

fn center(rgba: &[u8]) -> [u8; 3] {
    let offset = ((HEIGHT / 2 * WIDTH + WIDTH / 2) * 4) as usize;
    rgba[offset..offset + 3].try_into().unwrap()
}

fn card(normal: Vec3) -> IndexedMesh {
    IndexedMesh {
        vertices: [
            [-1.0, -1.0, 0.0],
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [-1.0, 1.0, 0.0],
        ]
        .map(|position| Vertex {
            position,
            normal: normal.to_array(),
        })
        .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }
}
