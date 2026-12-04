//! Compare direct sun shadows on the authored Orb Rush level with the same PBR pass unshadowed.

#[path = "dx12_present/game.rs"]
mod game;
#[path = "vulkan_ray_shadows/soft_sun.rs"]
mod soft_sun;

use aether_render::{Camera, Light, Renderer};
use game::Scene;
use serde_json::json;
use std::{error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    let output = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("usage: vulkan_ray_shadows OUTPUT_DIR")?,
    );
    fs::create_dir_all(&output)?;
    let mut timing = false;
    let mut soft = false;
    for flag in std::env::args_os().skip(2) {
        match flag.to_str() {
            Some("--gpu-timing") if !timing => timing = true,
            Some("--soft-sun") if !soft => soft = true,
            _ => return Err("expected optional --gpu-timing and --soft-sun".into()),
        }
    }
    pollster::block_on(run(output, timing, soft))
}

async fn run(output: PathBuf, timing: bool, soft: bool) -> Result<(), Box<dyn Error>> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await?;
    let [width, height] = [640, 360];
    let mut traced = Renderer::open_offscreen_on_adapter(width, height, &adapter, true).await?;
    if soft {
        return soft_sun::run(&output, &adapter, &mut traced, timing).await;
    }
    let mut raster = Renderer::open_offscreen_on_adapter(width, height, &adapter, false).await?;
    let mut scene = Scene::load(true)?;
    let geometry = scene
        .geometry()
        .ok_or("Orb Rush indexed geometry unavailable")?;
    for renderer in [&mut raster, &mut traced] {
        renderer.set_indexed_meshes(&geometry.meshes)?;
        renderer.set_clear(geometry.clear);
        renderer.set_light(geometry.light);
        renderer.set_camera(Camera {
            eye: [9.0, 8.0, 12.0],
            target: [0.0, 0.0, -1.0],
            ..Camera::default()
        });
        renderer.set_ssr(false);
        renderer.set_bounce_field(false);
    }

    let mut previous_mask = None;
    let mut evidence = Vec::new();
    for (name, steps) in [("start", 0), ("win", 240)] {
        for index in 0..steps {
            scene.update(index, false, 1, 1.0 / 60.0)?;
        }
        let poses: Vec<_> = scene.instances().iter().map(|part| part.mesh).collect();
        for renderer in [&mut raster, &mut traced] {
            renderer.set_instances(&poses);
            let stats = renderer.frame_stats();
            assert!(stats.gpu && stats.triangles > 6000);
        }

        let raster_rgba = raster.capture_rgba().await?;
        let traced_rgba = traced.capture_rgba().await?;
        let mut lit_increase = 0;
        let mask: Vec<_> = raster_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(traced_rgba.as_chunks::<4>().0.iter())
            .map(|(raster, shadow)| {
                let luma = |pixel: &[u8]| {
                    2 * i32::from(pixel[0]) + 7 * i32::from(pixel[1]) + i32::from(pixel[2])
                };
                let darkened = luma(raster) - luma(shadow);
                lit_increase += usize::from(darkened < -10);
                darkened >= 20
            })
            .collect();
        let shadow_pixels = mask.iter().filter(|&&pixel| pixel).count();
        assert!(
            shadow_pixels > 100,
            "{name}: no meaningful ray-shadow coverage"
        );
        assert_eq!(
            lit_increase, 0,
            "{name}: shadow pass unexpectedly brightened pixels"
        );
        let moved_shadow_pixels = previous_mask.as_ref().map(|before: &Vec<bool>| {
            before
                .iter()
                .zip(&mask)
                .filter(|(before, after)| before != after)
                .count()
        });
        previous_mask = Some(mask);
        if let Some(changed) = moved_shadow_pixels {
            assert!(
                changed > 10,
                "expected shadow mask to move with scene transforms"
            );
        }
        fs::write(output.join(format!("{name}-raster.rgba")), raster_rgba)?;
        fs::write(output.join(format!("{name}-ray-shadow.rgba")), traced_rgba)?;
        evidence.push(json!({"view": name, "shadow_pixels": shadow_pixels, "changed_shadow_pixels": moved_shadow_pixels}));
    }
    assert_eq!(scene.goal().unwrap()["won"], true);
    if timing {
        let mut measurements = Vec::new();
        for repeat in 0..4u32 {
            let order = if repeat.is_multiple_of(2) {
                [false, true]
            } else {
                [true, false]
            };
            for ray_shadows in order {
                let renderer = if ray_shadows {
                    &mut traced
                } else {
                    &mut raster
                };
                let mut replay = Scene::load(true)?;
                for _ in 0..30 {
                    renderer.frame();
                }
                let samples = renderer.profile_gpu_frames(180, |frame, camera, instances| {
                    replay
                        .update(frame, false, 1, 1.0 / 60.0)
                        .map_err(aether_render::RenderError::Temporal)?;
                    *camera = replay.camera();
                    for (dst, src) in instances.iter_mut().zip(replay.instances()) {
                        *dst = src.mesh;
                    }
                    Ok(())
                })?;
                assert_eq!(replay.goal().unwrap()["won"], true);
                let rows: Vec<_> = samples
                    .iter()
                    .map(|s| [s.total_ms, s.pbr_ms, s.post_ms])
                    .collect();
                measurements.push(
                    json!({"repeat": repeat, "ray_shadows": ray_shadows, "samples_ms": rows}),
                );
            }
        }
        fs::write(
            output.join("gpu-timings.json"),
            serde_json::to_vec(&json!({
                "adapter": adapter.get_info().name, "extent": [width,height],
                "columns": ["gpu_total_ms","pbr_ms","post_ms"], "warmup": 30, "runs": measurements
            }))?,
        )?;
    }
    let caster = verify_moving_caster(&scene, &mut traced).await?;
    let info = adapter.get_info();
    println!(
        "{}",
        json!({
            "width": width, "height": height, "adapter": info.name, "backend": format!("{:?}", info.backend),
            "driver": info.driver, "hardware_ray_traced_sun": true, "scene": scene.name(),
            "geometry": scene.geometry_receipt(), "goal": scene.goal(), "evidence": evidence,
            "moving_caster_ground_red": caster,
        })
    );
    Ok(())
}

// The same two floor samples must switch from shadow to light and light to shadow.
async fn verify_moving_caster(
    scene: &Scene,
    renderer: &mut Renderer,
) -> Result<[[u8; 2]; 2], Box<dyn Error>> {
    let [width, height] = renderer.size().into();
    let camera = Camera {
        eye: [0.0, 10.0, 4.0],
        target: [0.0; 3],
        ..scene.camera()
    };
    renderer.set_camera(camera);
    renderer.set_light(Light {
        direction: [1.0, 1.0, 0.0],
        ..Light::default()
    });
    let (vp, _) = camera.view_proj(width as f32 / height as f32);
    let pixels = [-4.0, 0.0].map(|x| {
        let ndc = vp.project_point3([x, 0.0, 0.0].into());
        let col = ((ndc.x + 1.0) * 0.5 * width as f32) as usize;
        let row = ((1.0 - ndc.y) * 0.5 * height as f32) as usize;
        4 * (row * width as usize + col)
    });
    let goal_id = scene.goal().unwrap()["goal_id"].as_u64().unwrap();
    let mut red = [[0; 2]; 2];
    for (view, x) in [-2.0, 2.0].into_iter().enumerate() {
        let poses: Vec<_> = scene
            .instances()
            .iter()
            .map(|part| {
                let mut mesh = part.mesh;
                match part.id >> 32 {
                    0 => {
                        mesh.albedo = [0.8; 3];
                        mesh.metallic = 0.0;
                    }
                    id if id == goal_id => mesh.position = [x, 0.6, 0.0],
                    _ => mesh.position[0] += 1000.0,
                }
                mesh
            })
            .collect();
        renderer.set_instances(&poses);
        renderer.frame();
        let rgba = renderer.capture_rgba().await?;
        red[view] = pixels.map(|pixel| rgba[pixel]);
    }
    assert!(red[0][0].saturating_add(10) < red[1][0] && red[1][1].saturating_add(10) < red[0][1],
        "translated sphere did not move its ground shadow between expected world positions: {red:?}");
    Ok(red)
}
