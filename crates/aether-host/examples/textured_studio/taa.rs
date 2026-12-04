use crate::{capture, changed_pixels, write_png, Result, HEIGHT, WIDTH};
use aether_host::studio::StudioScene;
use aether_render::{Camera, IndexedMesh, Light, MeshInstance, Renderer, TemporalInstance, Vertex};
use serde_json::json;
use std::{fs, path::Path};

pub async fn run(
    adapter: &wgpu::Adapter,
    studio: &StudioScene,
    info: &wgpu::AdapterInfo,
    output: &Path,
) -> Result<()> {
    let mut non_temporal = Renderer::open_offscreen_on_adapter(WIDTH, HEIGHT, adapter, false).await?;
    assert!(
        non_temporal.set_temporal_aa(true).is_err(),
        "non-temporal renderer must reject native TAA"
    );
    assert!(non_temporal.set_temporal_aa(false).is_ok());

    let mut renderer =
        Renderer::open_offscreen_taa_on_adapter(WIDTH, HEIGHT, adapter, false).await?;
    assert!(renderer.temporal_aa());
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);

    // 1. Static slanted edge antialiasing: 8-frame TAA must produce smoother edge transitions than frame 0.
    let (aliased_edge_px, taa_edge_px, edge_aliased, edge_taa) =
        verify_static_edge(&mut renderer).await?;

    // 2. Moving geometry tracking and trailing disocclusion without ghosting.
    let moving_report = verify_moving_geometry(&mut renderer).await?;

    // 3. Sudden foreground removal must reject stale depth history immediately without reset.
    let depth_reject_report = verify_depth_rejection(&mut renderer).await?;

    // 4. Camera cut with reset_temporal_history() must match a fresh single-frame render exactly.
    let camera_cut_diff = verify_camera_cut(&mut renderer).await?;

    // 5. Photoreal Studio TAA capture and 720p GPU timing (off vs on).
    let (studio_off, studio_on, studio_delta, timing_runs) =
        verify_studio_taa(&mut renderer, studio).await?;

    fs::create_dir_all(output)?;
    write_png(&output.join("edge-aliased.png"), &edge_aliased)?;
    write_png(&output.join("edge-taa.png"), &edge_taa)?;
    write_png(&output.join("studio-taa-off.png"), &studio_off)?;
    write_png(&output.join("studio-taa-on.png"), &studio_on)?;
    let report = json!({
        "backend": format!("{:?}", info.backend),
        "adapter": info.name,
        "driver": info.driver,
        "driver_info": info.driver_info,
        "extent": [WIDTH, HEIGHT],
        "non_temporal_rejected": true,
        "static_edge": {
            "aliased_intermediate_pixels": aliased_edge_px,
            "taa_intermediate_pixels": taa_edge_px,
            "edge_smoothing_gain": taa_edge_px.saturating_sub(aliased_edge_px),
        },
        "moving_geometry": moving_report,
        "depth_rejection": depth_reject_report,
        "camera_cut_changed_pixels_vs_fresh": camera_cut_diff,
        "studio_changed_pixels_at_3_codes": studio_delta,
        "gpu_timings": timing_runs,
    });
    let text = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("taa-report.json"), &text)?;
    println!("{text}");
    Ok(())
}

async fn verify_static_edge(
    renderer: &mut Renderer,
) -> Result<(usize, usize, Vec<u8>, Vec<u8>)> {
    let camera = Camera {
        eye: [0.0, 4.5, 4.5],
        target: [0.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    renderer.set_light(Light {
        direction: [0.2, 1.0, 0.2],
        color: [1.0; 3],
        intensity: 3.0,
    });
    renderer.set_ibl_intensity(0.3);
    renderer.set_hdr_environment(None)?;
    let floor = horizontal_quad([-6.0, 6.0, -6.0, 6.0], 0.0);
    let bar = horizontal_quad([-0.18, 0.18, -2.5, 2.5], 0.0);
    renderer.set_indexed_meshes(&[floor, bar])?;
    let instances = [
        TemporalInstance {
            id: 1,
            mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.05; 3], 0.9),
        },
        TemporalInstance {
            id: 2,
            mesh: MeshInstance {
                position: [0.0, 0.02, 0.0],
                scale: 1.0,
                yaw: 0.28,
                albedo: [0.95; 3],
                metallic: 0.0,
                roughness: 0.9,
            },
        },
    ];

    renderer.set_temporal_aa(false)?;
    renderer.set_temporal_scene(camera, &instances)?;
    let aliased = capture(renderer).await?;

    renderer.set_temporal_aa(true)?;
    renderer.reset_temporal_history();
    for _ in 0..8 {
        renderer.set_temporal_scene(camera, &instances)?;
        assert!(renderer.frame());
    }
    let taa = renderer.capture_rgba().await?;

    // Sample representative floor (dark) and bar (bright) values from known safe points.
    let (vp, _) = camera.view_proj(WIDTH as f32 / HEIGHT as f32);
    let dark_px = project_pixel(&aliased, vp, [2.0, 0.0, 0.0]);
    let bright_px = project_pixel(&aliased, vp, [0.0, 0.02, 0.0]);
    let dark = dark_px[0];
    let bright = bright_px[0];
    assert!(
        dark + 80 < bright,
        "expected strong edge contrast between floor ({dark}) and bar ({bright})"
    );
    let low = dark + 12;
    let high = bright - 12;
    let count_intermediate = |rgba: &[u8]| {
        rgba.as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] >= low && px[0] <= high)
            .count()
    };
    let aliased_edge = count_intermediate(&aliased);
    let taa_edge = count_intermediate(&taa);
    assert!(
        taa_edge >= aliased_edge + 80,
        "expected TAA to smooth slanted edge: aliased={aliased_edge}, taa={taa_edge}"
    );
    Ok((aliased_edge, taa_edge, aliased, taa))
}

async fn verify_moving_geometry(renderer: &mut Renderer) -> Result<serde_json::Value> {
    let camera = Camera {
        eye: [0.0, 4.5, 4.5],
        target: [0.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    let floor = horizontal_quad([-6.0, 6.0, -6.0, 6.0], 0.0);
    let tile = horizontal_quad([-0.35, 0.35, -0.35, 0.35], 0.0);
    renderer.set_indexed_meshes(&[floor, tile])?;
    let floor_inst = TemporalInstance {
        id: 10,
        mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.08, 0.12, 0.25], 0.9),
    };
    let (vp, _) = camera.view_proj(WIDTH as f32 / HEIGHT as f32);

    // Capture clean floor baseline at the trailing position (x = 0.0) with tile far away.
    renderer.set_temporal_aa(true)?;
    renderer.reset_temporal_history();
    let far_tile = TemporalInstance {
        id: 11,
        mesh: MeshInstance::dielectric([10.0, 0.5, 0.0], 1.0, [0.95, 0.05, 0.05], 0.8),
    };
    renderer.set_temporal_scene(camera, &[floor_inst, far_tile])?;
    let baseline = capture(renderer).await?;
    let floor_ref = project_pixel(&baseline, vp, [0.0, 0.0, 0.0]);

    // Move red tile across the floor in +0.9 steps so x = 0.0 is covered on step 3 and disoccluded on step 4.
    renderer.reset_temporal_history();
    let mut final_rgba = Vec::new();
    for x in [-1.8f32, -0.9, 0.0, 0.9] {
        let tile_inst = TemporalInstance {
            id: 11,
            mesh: MeshInstance::dielectric([x, 0.5, 0.0], 1.0, [0.95, 0.05, 0.05], 0.8),
        };
        renderer.set_temporal_scene(camera, &[floor_inst, tile_inst])?;
        final_rgba = capture(renderer).await?;
    }
    let current_tile_px = project_pixel(&final_rgba, vp, [0.9, 0.5, 0.0]);
    let trailing_floor_px = project_pixel(&final_rgba, vp, [0.0, 0.0, 0.0]);
    assert!(
        current_tile_px[0] > 150 && current_tile_px[0] > current_tile_px[2] + 80,
        "moving red tile missed expected color at final position: {current_tile_px:?}"
    );
    let trail_err: u8 = trailing_floor_px[..3]
        .iter()
        .zip(&floor_ref[..3])
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        trail_err <= 4,
        "disoccluded trailing floor retained ghosting: ref={floor_ref:?}, got={trailing_floor_px:?}"
    );
    Ok(json!({
        "current_tile_rgba": current_tile_px,
        "trailing_floor_ref_rgba": floor_ref,
        "trailing_floor_got_rgba": trailing_floor_px,
        "trailing_max_channel_error": trail_err,
    }))
}

async fn verify_depth_rejection(renderer: &mut Renderer) -> Result<serde_json::Value> {
    let camera = Camera {
        eye: [0.0, 0.0, 5.0],
        target: [0.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    renderer.set_light(Light {
        direction: [0.0, 0.2, 1.0],
        color: [1.0; 3],
        intensity: 3.0,
    });
    let backdrop = vertical_quad([-4.0, 4.0, -3.0, 3.0], 0.0);
    let occluder = vertical_quad([-1.2, 1.2, -1.2, 1.2], 0.0);
    renderer.set_indexed_meshes(&[backdrop, occluder])?;
    let bg = TemporalInstance {
        id: 20,
        mesh: MeshInstance::dielectric([0.0, 0.0, -1.5], 1.0, [0.08, 0.15, 0.95], 0.9),
    };
    let fg_blocking = TemporalInstance {
        id: 21,
        mesh: MeshInstance::dielectric([0.0, 0.0, 1.5], 1.0, [0.05, 0.95, 0.05], 0.9),
    };
    let fg_cleared = TemporalInstance {
        id: 21,
        mesh: MeshInstance::dielectric([8.0, 0.0, 1.5], 1.0, [0.05, 0.95, 0.05], 0.9),
    };
    let center = 4 * ((HEIGHT as usize / 2) * WIDTH as usize + WIDTH as usize / 2);

    // Clean backdrop reference.
    renderer.set_temporal_aa(true)?;
    renderer.reset_temporal_history();
    renderer.set_temporal_scene(camera, &[bg, fg_cleared])?;
    let clean_bg = capture(renderer).await?;
    let ref_px = [
        clean_bg[center],
        clean_bg[center + 1],
        clean_bg[center + 2],
        clean_bg[center + 3],
    ];

    // Accumulate 4 frames with green occluder at center, then remove occluder without resetting history.
    renderer.reset_temporal_history();
    let mut blocked = Vec::new();
    for _ in 0..4 {
        renderer.set_temporal_scene(camera, &[bg, fg_blocking])?;
        blocked = capture(renderer).await?;
    }
    let blocked_px = [
        blocked[center],
        blocked[center + 1],
        blocked[center + 2],
        blocked[center + 3],
    ];
    assert!(
        blocked_px[1] > 150 && blocked_px[1] > blocked_px[2] + 80,
        "green foreground occluder did not cover center: {blocked_px:?}"
    );

    renderer.set_temporal_scene(camera, &[bg, fg_cleared])?;
    let revealed = capture(renderer).await?;
    let revealed_px = [
        revealed[center],
        revealed[center + 1],
        revealed[center + 2],
        revealed[center + 3],
    ];
    let max_err: u8 = revealed_px[..3]
        .iter()
        .zip(&ref_px[..3])
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(
        max_err <= 4,
        "depth rejection failed on sudden disocclusion: ref={ref_px:?}, got={revealed_px:?}"
    );
    Ok(json!({
        "blocked_center_rgba": blocked_px,
        "reference_bg_rgba": ref_px,
        "revealed_center_rgba": revealed_px,
        "max_channel_error": max_err,
    }))
}

async fn verify_camera_cut(renderer: &mut Renderer) -> Result<usize> {
    let wall_a = vertical_quad([-3.0, 3.0, -3.0, 3.0], 0.0);
    let wall_b = vertical_quad([-3.0, 3.0, -3.0, 3.0], 0.0);
    renderer.set_indexed_meshes(&[wall_a, wall_b])?;
    let scene = [
        TemporalInstance {
            id: 30,
            mesh: MeshInstance::dielectric([-10.0, 0.0, 0.0], 1.0, [0.95, 0.85, 0.05], 0.9),
        },
        TemporalInstance {
            id: 31,
            mesh: MeshInstance::dielectric([10.0, 0.0, 0.0], 1.0, [0.05, 0.15, 0.65], 0.9),
        },
    ];
    let cam_a = Camera {
        eye: [-10.0, 0.0, 4.0],
        target: [-10.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };
    let cam_b = Camera {
        eye: [10.0, 0.0, 4.0],
        target: [10.0, 0.0, 0.0],
        fovy_deg: 40.0,
        ..Camera::default()
    };

    renderer.set_temporal_aa(true)?;
    renderer.reset_temporal_history();
    renderer.set_temporal_scene(cam_b, &scene)?;
    let fresh_b = capture(renderer).await?;

    renderer.reset_temporal_history();
    for _ in 0..4 {
        renderer.set_temporal_scene(cam_a, &scene)?;
        assert!(renderer.frame());
    }
    renderer.reset_temporal_history();
    renderer.set_temporal_scene(cam_b, &scene)?;
    let post_cut_b = capture(renderer).await?;
    let diff = changed_pixels(&fresh_b, &post_cut_b);
    assert_eq!(
        diff, 0,
        "camera cut after reset_temporal_history() must match a fresh frame exactly"
    );
    Ok(diff)
}

async fn verify_studio_taa(
    renderer: &mut Renderer,
    studio: &StudioScene,
) -> Result<(Vec<u8>, Vec<u8>, usize, Vec<serde_json::Value>)> {
    let meshes = [studio.geometry.clone(), studio.floor.geometry.clone()];
    let materials = [
        Some(studio.indexed_material()),
        Some(studio.floor.material(true).into()),
    ];
    let instances = [studio.instance, studio.floor.instance];
    renderer.set_clear(studio.clear);
    renderer.set_light(Light {
        intensity: 0.0,
        ..Light::default()
    });
    renderer.set_ibl_intensity(studio.environment_intensity);
    renderer.set_hdr_environment(Some(studio.hdr_environment()))?;
    renderer.set_indexed_materials(&meshes, &materials)?;

    renderer.set_temporal_aa(false)?;
    renderer.set_temporal_scene(studio.camera, &instances)?;
    let studio_off = capture(renderer).await?;

    renderer.set_temporal_aa(true)?;
    renderer.reset_temporal_history();
    for _ in 0..16 {
        renderer.set_temporal_scene(studio.camera, &instances)?;
        assert!(renderer.frame());
    }
    let studio_on = renderer.capture_rgba().await?;
    let delta = changed_pixels(&studio_off, &studio_on);
    assert!(
        delta > 200,
        "expected Studio TAA to refine edges on Lantern, got {delta} changed pixels"
    );

    let mut timings = Vec::new();
    for &enabled in &[false, true] {
        renderer.set_temporal_aa(enabled)?;
        renderer.reset_temporal_history();
        renderer.set_temporal_scene(studio.camera, &instances)?;
        for _ in 0..16 {
            renderer.frame();
        }
        let samples = renderer.profile_gpu_frames(60, |_, _, _| Ok(()))?;
        let mut total: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
        let mut pbr: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
        total.sort_by(f64::total_cmp);
        pbr.sort_by(f64::total_cmp);
        timings.push(json!({
            "native_taa": enabled,
            "frames": samples.len(),
            "pbr_median_ms": pbr[pbr.len() / 2],
            "total_median_ms": total[total.len() / 2],
        }));
    }
    Ok((studio_off, studio_on, delta, timings))
}

fn project_pixel(rgba: &[u8], vp: glam::Mat4, world: [f32; 3]) -> [u8; 4] {
    let ndc = vp.project_point3(world.into());
    let col = ((ndc.x + 1.0) * 0.5 * WIDTH as f32).clamp(0.0, (WIDTH - 1) as f32) as usize;
    let row = ((1.0 - ndc.y) * 0.5 * HEIGHT as f32).clamp(0.0, (HEIGHT - 1) as f32) as usize;
    let offset = 4 * (row * WIDTH as usize + col);
    [
        rgba[offset],
        rgba[offset + 1],
        rgba[offset + 2],
        rgba[offset + 3],
    ]
}

fn horizontal_quad([x0, x1, z0, z1]: [f32; 4], y: f32) -> IndexedMesh {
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

fn vertical_quad([x0, x1, y0, y1]: [f32; 4], z: f32) -> IndexedMesh {
    IndexedMesh {
        vertices: [[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]]
            .map(|position| Vertex {
                position,
                normal: [0.0, 0.0, 1.0],
            })
            .to_vec(),
        indices: vec![0, 1, 2, 0, 2, 3],
        emission: [0.0; 3],
    }
}
