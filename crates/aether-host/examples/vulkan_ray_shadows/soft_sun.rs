use crate::game::Scene;
use aether_render::{Camera, IndexedMesh, Light, MeshInstance, RenderError, Renderer, Vertex};
use serde_json::{json, Value};
use std::{error::Error, fs, path::Path};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const RADIUS: f32 = 12.0;
const CENTERS: [f32; 2] = [-1.5, 1.5];
const HEIGHTS: [f32; 2] = [0.35, 1.3];
const HALF_WIDTH: f32 = 0.55;
const HALF_DEPTH: f32 = 0.31;

pub async fn run(
    output: &Path,
    adapter: &wgpu::Adapter,
    renderer: &mut Renderer,
    timing: bool,
) -> Result<()> {
    renderer.set_ssr(false);
    renderer.set_bounce_field(false);
    renderer.set_ibl_intensity(0.0);
    let camera = Camera {
        eye: [0.0, 5.0, 7.0],
        target: [0.0; 3],
        fovy_deg: 38.0,
        ..Camera::default()
    };
    renderer.set_camera(camera);
    renderer.set_light(Light {
        direction: [0.0, 1.0, 0.0],
        color: [1.0; 3],
        intensity: 4.0,
    });
    let [near, far] = [0, 1].map(|i| {
        let x = CENTERS[i];
        quad(
            [x - HALF_WIDTH, x + HALF_WIDTH, -HALF_DEPTH, HALF_DEPTH],
            HEIGHTS[i],
        )
    });
    renderer.set_indexed_meshes(&[quad([-6.0, 6.0, -5.0, 5.0], 0.0), near, far])?;
    let sample_pose = MeshInstance::dielectric([0.0; 3], 1.0, [0.8; 3], 1.0);
    renderer.set_instances(&[sample_pose; 3]);
    assert!(renderer.frame());
    let default_hard = renderer.capture_rgba().await?;
    renderer.set_sun_angular_radius(RADIUS)?;
    assert!(renderer.frame());
    let soft = renderer.capture_rgba().await?;
    renderer.set_sun_angular_radius(0.0)?;
    assert!(renderer.frame());
    let hard = renderer.capture_rgba().await?;
    assert_eq!(
        hard, default_hard,
        "explicit zero radius must restore hard shadows"
    );

    let (width, height) = renderer.size();
    let (view_proj, _) = camera.view_proj(width as f32 / height as f32);
    let coords = |x| {
        let ndc = view_proj.project_point3([x, 0.0, 0.0].into());
        [
            ((ndc.x + 1.0) * 0.5 * width as f32) as usize,
            ((1.0 - ndc.y) * 0.5 * height as f32) as usize,
        ]
    };
    let mut samples = Vec::new();
    for (&center, &height) in CENTERS.iter().zip(&HEIGHTS) {
        let edge = center + HALF_WIDTH;
        let [first, row] = coords(edge - 0.36);
        let [last, _] = coords(edge + 0.36);
        let [core, _] = coords(center);
        let red = |frame: &[u8], col| frame[4 * (row * width as usize + col)];
        let dark = red(&hard, core);
        let lit = red(&hard, last);
        assert!(
            dark.saturating_add(80) < lit,
            "hard umbra and lit receiver must differ: {dark}, {lit}"
        );
        let hard_profile: Vec<_> = (first..=last).map(|col| red(&hard, col)).collect();
        let soft_profile: Vec<_> = (first..=last).map(|col| red(&soft, col)).collect();
        let partial = |profile: &[u8]| {
            profile
                .iter()
                .filter(|&&v| v > dark + 4 && v < lit - 4)
                .count()
        };
        let hard_width = partial(&hard_profile);
        let soft_width = partial(&soft_profile);
        assert!(
            hard_width <= 1,
            "hard visibility must have a sharp edge, got {hard_width}"
        );
        assert!(
            soft_width >= 3,
            "finite light must have a penumbra, got {soft_width}"
        );
        assert!(
            red(&soft, core) <= dark + 4,
            "finite light must preserve the shadow core"
        );
        assert!(
            red(&soft, last).abs_diff(lit) <= 4,
            "finite light must preserve the lit surface"
        );
        samples.push(json!({
            "caster_height": height, "receiver_row": row, "receiver_first_col": first,
            "hard_penumbra_px": hard_width, "soft_penumbra_px": soft_width,
            "umbra_red": dark, "lit_red": lit, "hard_red": hard_profile, "soft_red": soft_profile,
        }));
    }
    let near = samples[0]["soft_penumbra_px"].as_u64().unwrap();
    let far = samples[1]["soft_penumbra_px"].as_u64().unwrap();
    assert!(
        far >= near * 2,
        "higher caster must have a wider penumbra: {near} vs {far}"
    );
    for (name, rgba) in [("hard-sun.png", &hard), ("finite-sun.png", &soft)] {
        let mut png = png::Encoder::new(fs::File::create(output.join(name))?, width, height);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()?.write_image_data(rgba)?;
    }

    let info = adapter.get_info();
    let report = json!({
        "adapter": info.name, "driver": info.driver_info, "backend": format!("{:?}", info.backend),
        "extent": [width, height], "angular_radius_deg": RADIUS, "rays_per_fragment": 16,
        "zero_radius_matches_default": true, "profiles": samples,
    });
    let report = serde_json::to_string_pretty(&report)?;
    fs::write(output.join("report.json"), &report)?;
    println!("{report}");
    if timing {
        let times = time_replay(renderer)?;
        fs::write(
            output.join("gpu-timings.json"),
            serde_json::to_vec_pretty(&times)?,
        )?;
    }
    Ok(())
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

fn time_replay(renderer: &mut Renderer) -> Result<Value> {
    let scene = Scene::load(true)?;
    let geometry = scene.geometry().ok_or("missing Orb Rush geometry")?;
    renderer.set_indexed_meshes(&geometry.meshes)?;
    renderer.set_clear(geometry.clear);
    renderer.set_light(geometry.light);
    renderer.set_ibl_intensity(1.15);
    let mut runs = Vec::new();
    let [width, height] = renderer.size().into();
    for (repeat, order) in [[0.0, RADIUS], [RADIUS, 0.0], [0.0, RADIUS], [RADIUS, 0.0]]
        .into_iter()
        .enumerate()
    {
        for radius in order {
            let mut replay = Scene::load(true)?;
            let poses: Vec<_> = replay.instances().iter().map(|part| part.mesh).collect();
            renderer.set_camera(replay.camera());
            renderer.set_instances(&poses);
            renderer.set_sun_angular_radius(radius)?;
            for _ in 0..30 {
                renderer.frame();
            }
            let samples = renderer.profile_gpu_frames(180, |frame, camera, instances| {
                replay
                    .update(frame, false, 1, 1.0 / 60.0)
                    .map_err(RenderError::Temporal)?;
                *camera = replay.camera();
                for (dst, src) in instances.iter_mut().zip(replay.instances()) {
                    *dst = src.mesh;
                }
                Ok(())
            })?;
            assert_eq!(replay.goal().unwrap()["won"], true);
            assert_eq!(samples.len(), 180);
            let rows: Vec<_> = samples
                .iter()
                .map(|s| {
                    assert!(s.total_ms.is_finite() && s.total_ms > 0.0);
                    assert!(s.pbr_ms.is_finite() && s.pbr_ms > 0.0);
                    [s.total_ms, s.pbr_ms, s.post_ms]
                })
                .collect();
            runs.push(json!({"repeat": repeat, "radius_deg": radius, "samples_ms": rows}));
        }
    }
    Ok(json!({
        "scene": scene.name(), "extent": [width, height], "warmup_frames": 30,
        "columns": ["gpu_total_ms", "pbr_ms", "post_ms"], "runs": runs,
    }))
}
