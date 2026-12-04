use crate::{capture, changed_pixels, write_png, Result, HEIGHT, WIDTH};
use aether_host::studio::StudioScene;
use aether_render::{
    Camera, HdrEnvironment, IndexedMesh, Light, MeshInstance, Renderer, ToneMap, Vertex,
};
use serde_json::json;
use std::{fs, path::Path};

pub async fn run(
    adapter: &wgpu::Adapter,
    studio: &StudioScene,
    info: &wgpu::AdapterInfo,
    output: &Path,
) -> Result<()> {
    let mut raster = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, adapter, false).await?;
    assert!(
        raster.set_ray_traced_skylight(true).is_err(),
        "non-RT renderer must reject ray-traced skylight"
    );
    assert!(raster.set_ray_traced_skylight(false).is_ok());

    let mut traced = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, adapter, true).await?;
    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    let materials = [
        Some(studio.indexed_material()),
        Some(studio.floor.material(false).into()),
    ];
    let poses = [studio.instance.mesh, studio.floor.instance.mesh];
    for renderer in [&mut raster, &mut traced] {
        renderer.set_camera(studio.camera);
        renderer.set_clear(studio.clear);
        renderer.set_light(Light {
            intensity: 0.0,
            ..Light::default()
        });
        renderer.set_ibl_intensity(studio.environment_intensity);
        renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
        renderer.set_ssr(false);
        renderer.set_bounce_field(false);
        renderer.set_indexed_materials(&meshes, &materials)?;
        renderer.set_instances(&poses);
    }

    let raster_flat = capture(&mut raster).await?;
    traced.set_ray_traced_skylight(false)?;
    let traced_off = capture(&mut traced).await?;
    let off_diff = changed_pixels(&raster_flat, &traced_off);
    assert_eq!(
        off_diff, 0,
        "ray-traced skylight disabled must match raster baseline"
    );

    traced.set_ray_traced_skylight(true)?;
    assert!(traced.ray_traced_skylight());
    let traced_on = capture(&mut traced).await?;

    let mut largest_darkening = (0usize, 0u16);
    for (pixel, (off, on)) in traced_off
        .as_chunks::<4>()
        .0
        .iter()
        .zip(traced_on.as_chunks::<4>().0.iter())
        .enumerate()
    {
        assert!(
            on[..3]
                .iter()
                .zip(&off[..3])
                .all(|(a, b)| *a <= b.saturating_add(1)),
            "ray-traced skylight unexpectedly added light at pixel {pixel}: {off:?} -> {on:?}"
        );
        let darkening: u16 = off[..3]
            .iter()
            .zip(&on[..3])
            .map(|(a, b)| u16::from(a.saturating_sub(*b)))
            .sum();
        if darkening > largest_darkening.1 {
            largest_darkening = (pixel, darkening);
        }
    }
    let occluded_pixels = changed_pixels(&traced_off, &traced_on);
    assert!(
        occluded_pixels > 5_000,
        "expected visible dynamic skylight occlusion, got {occluded_pixels} pixels"
    );
    assert!(
        largest_darkening.1 > 40,
        "expected meaningful darkening under Lantern, got {}",
        largest_darkening.1
    );

    // Move the Lantern left and right and verify dynamic Studio occlusion follows the mesh.
    let mut left_pose = studio.instance.mesh;
    left_pose.position[0] -= 0.75;
    traced.set_instances(&[left_pose, studio.floor.instance.mesh]);
    let studio_left = capture(&mut traced).await?;

    let mut right_pose = studio.instance.mesh;
    right_pose.position[0] += 0.75;
    traced.set_instances(&[right_pose, studio.floor.instance.mesh]);
    let studio_right = capture(&mut traced).await?;
    let studio_moved_pixels = changed_pixels(&studio_left, &studio_right);
    assert!(
        studio_moved_pixels > 5_000,
        "moving Lantern must move dynamic skylight occlusion: {studio_moved_pixels}"
    );

    // Measure GPU time on the canonical Studio pose (skylight off vs on).
    traced.set_instances(&poses);
    let mut timing_runs = Vec::new();
    for &enabled in &[false, true] {
        traced.set_ray_traced_skylight(enabled)?;
        for _ in 0..16 {
            traced.frame();
        }
        let samples = traced.profile_gpu_frames(60, |_, _, _| Ok(()))?;
        let mut pbr: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
        let mut total: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
        pbr.sort_by(f64::total_cmp);
        total.sort_by(f64::total_cmp);
        timing_runs.push(json!({
            "ray_traced_skylight": enabled,
            "frames": samples.len(),
            "pbr_median_ms": pbr[pbr.len() / 2],
            "total_median_ms": total[total.len() / 2],
        }));
    }

    // Controlled moving-blocker verification on an unobstructed receiver under the HDR sky.
    let moving_blocker = verify_moving_blocker(&mut traced).await?;

    // Verify hardware ray-traced specular reflections occlude mirror reflections behind a blocker,
    // and benchmark 4-ray temporal skylight + 1-ray RT reflections + TAA vs 32-ray static skylight.
    let (temporal_rt_report, studio_temporal_rt) =
        verify_temporal_rt_and_reflections(adapter, studio).await?;

    fs::create_dir_all(output)?;
    write_png(&output.join("studio-skylight-off.png"), &traced_off)?;
    write_png(&output.join("studio-skylight-on.png"), &traced_on)?;
    write_png(&output.join("studio-skylight-left.png"), &studio_left)?;
    write_png(&output.join("studio-skylight-right.png"), &studio_right)?;
    write_png(&output.join("studio-temporal-rt-taa.png"), &studio_temporal_rt)?;
    let (index, delta) = largest_darkening;
    let report = json!({
        "backend": format!("{:?}", info.backend),
        "adapter": info.name,
        "driver": info.driver,
        "driver_info": info.driver_info,
        "extent": [WIDTH, HEIGHT],
        "rays_per_fragment": 32,
        "disabled_matches_raster_exact": off_diff == 0,
        "non_rt_rejected": true,
        "occluded_pixels_at_3_codes": occluded_pixels,
        "strongest_occlusion": {
            "xy": [index % WIDTH as usize, index / WIDTH as usize],
            "total_rgb_code_decrease": delta,
        },
        "studio_moved_pixels_at_3_codes": studio_moved_pixels,
        "moving_blocker_floor_luma": moving_blocker,
        "gpu_timings": timing_runs,
        "temporal_rt_and_reflections": temporal_rt_report,
    });
    let text = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("skylight-report.json"), &text)?;
    println!("{text}");
    Ok(())
}

async fn verify_moving_blocker(renderer: &mut Renderer) -> Result<serde_json::Value> {
    let camera = Camera {
        eye: [0.0, 2.0, 5.0],
        target: [0.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    renderer.set_camera(camera);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    let uniform_sky = [[1.0f32; 3]; 4];
    renderer.set_hdr_environment(Some(HdrEnvironment {
        width: 2,
        height: 2,
        rgb: &uniform_sky,
    }))?;
    renderer.set_ibl_intensity(1.0);
    renderer.set_ray_traced_skylight(true)?;
    let floor = quad([-6.0, 6.0, -5.0, 5.0], 0.0);
    // From eye = (0, 2, 5), the sight ray to (x, 0, 0) passes y = 0.25 at z = 0.625,
    // clearing z <= 0.4 while the blocker covers most of the hemisphere overhead.
    let blocker = quad([-1.0, 1.0, -1.5, 0.4], 0.0);
    renderer.set_indexed_meshes(&[floor, blocker])?;

    let (vp, _) = camera.view_proj(WIDTH as f32 / HEIGHT as f32);
    let probe_points = [[-1.6, 0.0, 0.0], [1.6, 0.0, 0.0]];
    let offsets = probe_points.map(|point| {
        let ndc = vp.project_point3(point.into());
        let col = ((ndc.x + 1.0) * 0.5 * WIDTH as f32) as usize;
        let row = ((1.0 - ndc.y) * 0.5 * HEIGHT as f32) as usize;
        4 * (row * WIDTH as usize + col)
    });

    let floor_pose = MeshInstance::dielectric([0.0; 3], 1.0, [0.85; 3], 0.9);
    let mut samples = [[0u16; 2]; 2];
    for (view, blocker_x) in [-1.6f32, 1.6].into_iter().enumerate() {
        let blocker_pose = MeshInstance::dielectric([blocker_x, 0.25, 0.0], 1.0, [0.1; 3], 0.9);
        renderer.set_instances(&[floor_pose, blocker_pose]);
        let rgba = capture(renderer).await?;
        samples[view] = offsets.map(|o| u16::from(rgba[o]) + u16::from(rgba[o + 1]) + u16::from(rgba[o + 2]));
    }
    assert!(
        samples[0][0] + 100 < samples[1][0] && samples[1][1] + 100 < samples[0][1],
        "moving skylight blocker did not swap floor shadow between left and right probes: {samples:?}"
    );
    Ok(json!({
        "blocker_left_rgb_sum": samples[0],
        "blocker_right_rgb_sum": samples[1],
    }))
}

fn quad([x0, x1, z0, z1]: [f32; 4], y: f32) -> IndexedMesh {
    IndexedMesh {
        vertices: [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]]
            .map(|position| Vertex {
                position,
                normal: [0.0, 1.0, 0.0],
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }
}

async fn verify_temporal_rt_and_reflections(
    adapter: &wgpu::Adapter,
    studio: &StudioScene,
) -> Result<(serde_json::Value, Vec<u8>)> {
    let mut rt_taa =
        Renderer::open_offscreen_taa_on_adapter(WIDTH, HEIGHT, adapter, true).await?;
    rt_taa.set_ssr(false);
    rt_taa.set_bounce_field(false);
    rt_taa.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    let uniform_sky = [[1.5f32; 3]; 4];
    rt_taa.set_hdr_environment(Some(HdrEnvironment {
        width: 2,
        height: 2,
        rgb: &uniform_sky,
    }))?;
    rt_taa.set_ibl_intensity(1.0);

    // Mirror floor (metallic 1.0, roughness 0.05) + overhead blocker right along the reflection ray!
    // Camera at (0, 2, 4) looking at (0, 0, 0): view ray to origin has reflection vector (0, 2, -4) normalized.
    // At y = 1.0, reflection ray passes through (0, 1.0, -2.0). Place a blocker there!
    let camera = Camera {
        eye: [0.0, 2.0, 4.0],
        target: [0.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    let floor = quad([-6.0, 6.0, -6.0, 6.0], 0.0);
    let blocker = quad([-1.5, 1.5, -1.5, 1.5], 0.0);
    rt_taa.set_indexed_meshes(&[floor, blocker])?;
    let mirror = MeshInstance::metal_cube([0.0; 3], 1.0, [0.95; 3]);
    let mirror = MeshInstance {
        metallic: 1.0,
        roughness: 0.05,
        ..mirror
    };
    let overhead = MeshInstance::dielectric([0.0, 1.0, -2.0], 1.0, [0.1; 3], 0.9);
    rt_taa.set_temporal_aa(false)?;
    rt_taa.set_camera(camera);
    rt_taa.set_instances(&[mirror, overhead]);

    let center = 4 * ((HEIGHT as usize / 2) * WIDTH as usize + WIDTH as usize / 2);
    rt_taa.set_ray_traced_reflections(0)?;
    let refl_off = capture(&mut rt_taa).await?;
    rt_taa.set_ray_traced_reflections(1)?;
    let refl_on = capture(&mut rt_taa).await?;
    let off_luma = u16::from(refl_off[center]) + u16::from(refl_off[center + 1]) + u16::from(refl_off[center + 2]);
    let on_luma = u16::from(refl_on[center]) + u16::from(refl_on[center + 1]) + u16::from(refl_on[center + 2]);
    assert!(
        on_luma + 200 < off_luma,
        "hardware RT reflection did not occlude mirror sky reflection behind blocker: off={off_luma}, on={on_luma}"
    );

    // 1-bounce colored hit-shaded reflection + emissive diffuse GI color bleeding!
    let green_panel = IndexedMesh {
        emission: [0.0, 2.5, 0.0],
        ..quad([-1.5, 1.5, -1.5, 1.5], 0.0)
    };
    let floor2 = quad([-6.0, 6.0, -6.0, 6.0], 0.0);
    rt_taa.set_indexed_meshes(&[floor2, green_panel])?;
    rt_taa.set_instances(&[mirror, overhead]);
    rt_taa.set_ray_traced_gi(true)?;
    rt_taa.set_ray_traced_reflections(1)?;
    let hit_refl = capture(&mut rt_taa).await?;
    let hit_rgb = [hit_refl[center], hit_refl[center + 1], hit_refl[center + 2]];
    assert!(
        hit_rgb[1] > hit_rgb[0] + 50 && hit_rgb[1] > hit_rgb[2] + 50,
        "1-bounce RT reflection did not reflect green emissive panel: {hit_rgb:?}"
    );

    // Matte white floor beside a vertical red emissive wall: GI enabled must bleed warm red onto the floor.
    let red_wall = IndexedMesh {
        vertices: [
            [-2.5, 0.0, 0.0],
            [2.5, 0.0, 0.0],
            [2.5, 2.5, 0.0],
            [-2.5, 2.5, 0.0],
        ]
        .map(|position| Vertex {
            position,
            normal: [0.0, 0.0, 1.0],
        })
        .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [4.0, 0.1, 0.05],
    };
    let matte_floor = quad([-6.0, 6.0, -6.0, 6.0], 0.0);
    rt_taa.set_indexed_meshes(&[matte_floor, red_wall])?;
    let matte_inst = MeshInstance::dielectric([0.0; 3], 1.0, [0.9; 3], 0.9);
    let wall_inst = MeshInstance::dielectric([0.0, 0.0, -1.2], 1.0, [0.9, 0.1, 0.05], 0.9);
    rt_taa.set_camera(Camera {
        eye: [0.0, 2.2, 4.5],
        target: [0.0, 0.0, -0.4],
        fovy_deg: 40.0,
        ..Camera::default()
    });
    rt_taa.set_ibl_intensity(0.25);
    rt_taa.set_instances(&[matte_inst, wall_inst]);
    rt_taa.set_ray_traced_reflections(0)?;
    rt_taa.set_ray_traced_skylight_samples(16)?;
    rt_taa.set_ray_traced_gi(false)?;
    let gi_off = capture(&mut rt_taa).await?;
    rt_taa.set_ray_traced_gi(true)?;
    let gi_on = capture(&mut rt_taa).await?;
    let floor_px = 4 * ((HEIGHT as usize * 55 / 100) * WIDTH as usize + WIDTH as usize / 2);
    let gi_off_red_minus_blue = i16::from(gi_off[floor_px]) - i16::from(gi_off[floor_px + 2]);
    let gi_on_red_minus_blue = i16::from(gi_on[floor_px]) - i16::from(gi_on[floor_px + 2]);
    assert!(
        gi_on_red_minus_blue > gi_off_red_minus_blue + 25,
        "1-bounce RT GI did not bleed red emissive bounce onto floor: off_rb={gi_off_red_minus_blue}, on_rb={gi_on_red_minus_blue}"
    );

    // Benchmark 4-ray temporal skylight + 1-ray RT reflections + 1-bounce GI + TAA + ACES Filmic on Photoreal Studio.
    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    let materials = [
        Some(studio.indexed_material()),
        Some(studio.floor.material(false).into()),
    ];
    let instances = [studio.instance, studio.floor.instance];
    rt_taa.set_clear(studio.clear);
    rt_taa.set_hdr_environment(Some(studio.hdr_environment()))?;
    rt_taa.set_ibl_intensity(studio.environment_intensity);
    rt_taa.set_indexed_materials(&meshes, &materials)?;
    rt_taa.set_temporal_aa(true)?;
    rt_taa.set_ray_traced_skylight_samples(4)?;
    rt_taa.set_ray_traced_reflections(1)?;
    rt_taa.set_ray_traced_gi(true)?;
    rt_taa.set_tone_map(ToneMap::AcesFilmic);
    rt_taa.set_exposure(1.1)?;
    rt_taa.reset_temporal_history();
    for _ in 0..16 {
        rt_taa.set_temporal_scene(studio.camera, &instances)?;
        assert!(rt_taa.frame());
    }
    let converged = rt_taa.capture_rgba().await?;
    let samples = rt_taa.profile_gpu_frames(60, |_, _, _| Ok(()))?;
    let mut pbr: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
    let mut total: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
    pbr.sort_by(f64::total_cmp);
    total.sort_by(f64::total_cmp);
    let report = json!({
        "mirror_reflection_occlusion": {
            "center_rgb_sum_off": off_luma,
            "center_rgb_sum_on": on_luma,
        },
        "colored_hit_reflection_rgb": hit_rgb,
        "diffuse_gi_emissive_bleed_rb_delta": {
            "gi_off": gi_off_red_minus_blue,
            "gi_on": gi_on_red_minus_blue,
        },
        "studio_temporal_4ray_gi_1ray_refl_taa_aces": {
            "skylight_rays_per_frame": 4,
            "reflection_rays_per_frame": 1,
            "ray_traced_gi": true,
            "tone_map": "AcesFilmic",
            "taa_enabled": true,
            "frames": samples.len(),
            "pbr_median_ms": pbr[pbr.len() / 2],
            "total_median_ms": total[total.len() / 2],
        }
    });
    Ok((report, converged))
}
