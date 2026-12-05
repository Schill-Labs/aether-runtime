//! Automated GPU tests for X1 Weather rendering:
//! - 160x90x128 froxel volumetric fog visibility attenuation & flashlight cone illumination
//! - 1920x1080 froxel fog hardware GPU timestamp benchmark
//! - Roof-occluded GPU precipitation (rain blocked under overhead roof)
//! - Procedural 3D lightning bolt geometry + per-object material weathering shader hook

use aether_render::{
    Camera, ClearColor, Light, LightningBoltDesc, PointLight, RenderBackend, RenderCameraDef,
    RenderEntityDesc, RenderMaterialDesc, RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle,
    RenderSceneSnapshot, Renderer, Vertex, WeatherFrontGpu, WeatherRenderState,
};
use glam::{Mat4, Vec3};

fn open_gpu_renderer(width: u32, height: u32) -> Option<Renderer> {
    let r = pollster::block_on(Renderer::open(width, height, false));
    if r.backend() == RenderBackend::Stub {
        if std::env::var("AETHER_REQUIRE_GPU").is_ok() {
            panic!("AETHER_REQUIRE_GPU is set but no hardware GPU adapter was opened");
        }
        eprintln!("SKIPPED: weather_gpu requires a hardware GPU adapter (got RenderBackend::Stub)");
        return None;
    }
    Some(r)
}

#[cfg(feature = "open-world")]
fn srgb_channel_to_linear(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Linearise every pixel channel via exact IEC sRGB-to-linear before averaging into linear luma.
#[cfg(feature = "open-world")]
fn mean_region_linear_luma(rgba: &[u8], w: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
    let mut sum = 0.0f64;
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            let r = srgb_channel_to_linear(rgba[i] as f64 / 255.0);
            let g = srgb_channel_to_linear(rgba[i + 1] as f64 / 255.0);
            let b = srgb_channel_to_linear(rgba[i + 2] as f64 / 255.0);
            sum += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            count += 1;
        }
    }
    if count == 0 {
        0.0
    } else {
        sum / count as f64
    }
}

fn mean_region_rgb(rgba: &[u8], w: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> [f64; 3] {
    let mut sum = [0.0f64; 3];
    let mut count = 0u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = ((y * w + x) * 4) as usize;
            sum[0] += rgba[i] as f64 / 255.0;
            sum[1] += rgba[i + 1] as f64 / 255.0;
            sum[2] += rgba[i + 2] as f64 / 255.0;
            count += 1;
        }
    }
    let n = count.max(1) as f64;
    [sum[0] / n, sum[1] / n, sum[2] / n]
}

fn luma(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

fn unit_cube_mesh(handle: RenderMeshHandle) -> RenderMeshAsset {
    let faces: &[([f32; 3], [[f32; 3]; 4])] = &[
        ([0.0, 0.0, 1.0], [[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]]),
        ([0.0, 0.0, -1.0], [[0.5, -0.5, -0.5], [-0.5, -0.5, -0.5], [-0.5, 0.5, -0.5], [0.5, 0.5, -0.5]]),
        ([1.0, 0.0, 0.0], [[0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]]),
        ([-1.0, 0.0, 0.0], [[-0.5, -0.5, -0.5], [-0.5, -0.5, 0.5], [-0.5, 0.5, 0.5], [-0.5, 0.5, -0.5]]),
        ([0.0, 1.0, 0.0], [[-0.5, 0.5, 0.5], [0.5, 0.5, 0.5], [0.5, 0.5, -0.5], [-0.5, 0.5, -0.5]]),
        ([0.0, -1.0, 0.0], [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5], [0.5, -0.5, 0.5], [-0.5, -0.5, 0.5]]),
    ];
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut texcoords = Vec::new();
    let mut tangents = Vec::new();
    for (n, quad) in faces {
        let base = vertices.len() as u32;
        for (i, pos) in quad.iter().enumerate() {
            vertices.push(Vertex { position: *pos, normal: *n });
            let uv = match i {
                0 => [0.0, 1.0],
                1 => [1.0, 1.0],
                2 => [1.0, 0.0],
                _ => [0.0, 0.0],
            };
            texcoords.push(uv);
            tangents.push([1.0, 0.0, 0.0, 1.0]);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    RenderMeshAsset {
        handle,
        vertices,
        indices,
        texcoords,
        tangents,
        emission: [0.0; 3],
        generation: 1,
    }
}

#[test]
fn froxel_fog_attenuates_visibility_and_lights_flashlight_cone() {
    let Some(mut r) = open_gpu_renderer(320, 180) else {
        return;
    };
    r.set_atmosphere(0.0, 0.0, [0.0, 0.0, 0.0], 0.0, 0.0);
    r.set_clear(ClearColor { r: 0.01, g: 0.01, b: 0.02, a: 1.0 });
    r.set_camera(Camera {
        eye: [0.0, 1.7, 0.0],
        target: [0.0, 1.7, -20.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.1,
        zfar: 300.0,
    });
    r.set_light(Light {
        direction: [0.2, 0.8, 0.3],
        color: [0.2, 0.25, 0.3],
        intensity: 0.2,
    });
    // Bright white emissive monolith at 60 m along -Z via bindless snapshot.
    let snap = RenderSceneSnapshot {
        scene_generation: 1,
        camera: Some(RenderCameraDef {
            eye: [0.0, 1.7, 0.0],
            target: [0.0, 1.7, -20.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 300.0,
        }),
        directional_light: Some(Light {
            direction: [0.2, 0.8, 0.3],
            color: [0.2, 0.25, 0.3],
            intensity: 0.2,
        }),
        meshes: vec![unit_cube_mesh(RenderMeshHandle(1))],
        materials: vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [1.0, 1.0, 1.0, 1.0],
            emissive_factor: [2.5, 2.5, 2.5],
            metallic: 0.0,
            roughness: 0.8,
            generation: 1,
            ..Default::default()
        }],
        entities: vec![RenderEntityDesc {
            id: 1,
            transform: (Mat4::from_translation(Vec3::new(0.0, 2.0, -60.0))
                * Mat4::from_scale(Vec3::new(7.5, 7.5, 2.0)))
            .to_cols_array_2d(),
            mesh: RenderMeshHandle(1),
            material: RenderMaterialHandle(1),
            visible: true,
            cast_shadows: true,
            generation: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    r.try_sync_scene_snapshot(&snap).expect("sync 60m monolith");

    // 1. Clear baseline (froxel off): monolith at 60 m is bright.
    r.set_weather_render_state(WeatherRenderState::default());
    let clear_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("clear capture");
    let clear_center = luma(mean_region_rgb(&clear_rgba, 320, 145, 75, 175, 105));

    // 2. Inside 40 m visibility front, no flashlight: 60 m monolith is heavily attenuated.
    let front_40m = WeatherFrontGpu {
        center_radius_vis: [0.0, -25.0, 250.0, 40.0],
        tint_strength: [0.05, 0.07, 0.09, 1.0],
        wall_approach_cloud: [140.0, 1.0, 0.9, 25.0],
        approach_tint_pad: [0.05, 0.07, 0.09, 0.0],
    };
    let fog_state = WeatherRenderState {
        froxel_enabled: true,
        base_visibility_m: 40.0,
        base_fog_color: [0.05, 0.07, 0.09],
        fog_height_falloff: 0.0,
        sun_intensity: 0.1,
        moon_intensity: 0.05,
        fronts: vec![front_40m],
        ..WeatherRenderState::default()
    };
    r.set_weather_render_state(fog_state.clone());
    let fog_no_light = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("fog capture");
    let fog_center = luma(mean_region_rgb(&fog_no_light, 320, 145, 75, 175, 105));
    let clear_lin = clear_center.powf(2.2);
    let fog_lin = fog_center.powf(2.2);
    assert!(
        fog_lin < clear_lin * 0.20,
        "40m front must attenuate 60m target by >80% in linear radiance: clear_lin={clear_lin:.4} fog_lin={fog_lin:.4} (srgb {clear_center:.4} -> {fog_center:.4})"
    );

    // 3. Turn on a 30-deg spot flashlight aimed slightly left (-0.25, -0.05, -0.96) into the fog!
    r.set_point_lights(&[PointLight::spot(
        [-0.3, 1.6, -0.5],
        [-0.25, -0.05, -0.96],
        15.0,
        [1.0, 0.95, 0.85],
        80.0,
        55.0,
        false,
    )]);
    r.set_weather_render_state(fog_state);
    let fog_flashlight = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("flashlight fog capture");
    let beam_luma = luma(mean_region_rgb(&fog_flashlight, 320, 80, 75, 130, 115));
    let outside_beam_luma = luma(mean_region_rgb(&fog_flashlight, 320, 230, 75, 290, 115));
    let no_light_beam_luma = luma(mean_region_rgb(&fog_no_light, 320, 80, 75, 130, 115));
    println!(
        "froxel flashlight test: clear_50m={clear_center:.4} fog_50m={fog_center:.4} beam={beam_luma:.4} outside_beam={outside_beam_luma:.4} dark_beam={no_light_beam_luma:.4}"
    );
    assert!(
        beam_luma > no_light_beam_luma + 0.03 && beam_luma > outside_beam_luma + 0.02,
        "flashlight cone must visibly illuminate froxel fog: beam={beam_luma:.4} outside={outside_beam_luma:.4} no_light={no_light_beam_luma:.4}"
    );
}

#[test]
fn froxel_fog_1080p_gpu_timestamp_benchmark() {
    let Some(mut r) = open_gpu_renderer(1920, 1080) else {
        return;
    };
    r.set_camera(Camera {
        eye: [0.0, 1.7, 0.0],
        target: [0.0, 1.7, -20.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.1,
        zfar: 500.0,
    });
    r.set_point_lights(&[PointLight::spot(
        [0.0, 1.6, 0.0],
        [0.0, -0.05, -1.0],
        15.0,
        [1.0, 0.95, 0.85],
        60.0,
        55.0,
        false,
    )]);
    let f1 = WeatherFrontGpu {
        center_radius_vis: [0.0, -60.0, 1200.0, 40.0],
        tint_strength: [0.32, 0.38, 0.46, 1.0],
        wall_approach_cloud: [260.0, 1.0, 0.96, 160.0],
        approach_tint_pad: [0.24, 0.30, 0.42, 0.0],
    };
    r.set_weather_render_state(WeatherRenderState {
        froxel_enabled: true,
        base_visibility_m: 320.0,
        fronts: vec![f1],
        ..WeatherRenderState::default()
    });
    let _ = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("warmup 1080p frame");
    // Warm up GPU boost clocks before recording timestamps so the 1-front measurement is not
    // distorted by idle-clock ramp-up relative to the subsequent 4-front measurement.
    let _ = r.profile_froxel_fog_ms(8);
    let t1 = r
        .profile_froxel_fog_ms(16)
        .expect("GPU timestamp profiling must succeed on hardware GPU");
    println!(
        "froxel 1080p (1 front, 1 spot): inject={:.3}ms integrate={:.3}ms composite={:.3}ms total={:.3}ms",
        t1.inject_ms, t1.integrate_ms, t1.composite_ms, t1.total_ms
    );
    let is_cpu_adapter = r
        .device_queue()
        .is_some_and(|(dev, _)| dev.adapter_info().device_type == wgpu::DeviceType::Cpu);
    assert!(
        t1.total_ms.is_finite() && t1.total_ms > 0.001 && (is_cpu_adapter || t1.total_ms < 3.0),
        "1080p 1-front fog cost out of bounds: {:?}",
        t1
    );

    // Stress test: 4 overlapping fronts + 8 local point/spot lights at 1080p.
    let mut many_lights = Vec::new();
    for i in 0..8 {
        let x = (i as f32 - 3.5) * 6.0;
        many_lights.push(PointLight::spot(
            [x, 2.2, -5.0 - (i as f32) * 3.0],
            [0.0, -0.2, -0.98],
            16.0,
            [1.0, 0.92, 0.82],
            50.0,
            45.0,
            false,
        ));
    }
    r.set_point_lights(&many_lights);
    r.set_weather_render_state(WeatherRenderState {
        froxel_enabled: true,
        base_visibility_m: 320.0,
        fronts: vec![
            f1,
            WeatherFrontGpu { center_radius_vis: [200.0, -120.0, 900.0, 110.0], ..f1 },
            WeatherFrontGpu { center_radius_vis: [-220.0, -180.0, 1100.0, 28.0], ..f1 },
            WeatherFrontGpu { center_radius_vis: [80.0, -300.0, 1300.0, 32.0], ..f1 },
        ],
        ..WeatherRenderState::default()
    });
    let t4 = r
        .profile_froxel_fog_ms(16)
        .expect("GPU timestamp profiling (4 fronts, 8 lights)");
    println!(
        "froxel 1080p (4 fronts, 8 lights): inject={:.3}ms integrate={:.3}ms composite={:.3}ms total={:.3}ms",
        t4.inject_ms, t4.integrate_ms, t4.composite_ms, t4.total_ms
    );
    assert!(
        t4.total_ms.is_finite() && t4.total_ms > 0.001 && (is_cpu_adapter || t4.total_ms < 3.0),
        "1080p 4-front/8-light fog cost out of bounds: {:?}",
        t4
    );
}

#[test]
fn precipitation_roof_occlusion_blocks_rain_under_roof() {
    let Some(mut r) = open_gpu_renderer(320, 180) else {
        return;
    };
    r.set_atmosphere(0.0, 0.0, [0.0, 0.0, 0.0], 0.0, 0.0);
    r.set_clear(ClearColor { r: 0.0, g: 0.0, b: 0.0, a: 1.0 });
    r.set_camera(Camera {
        eye: [0.0, 1.7, 0.0],
        target: [0.0, 1.7, -10.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 60.0,
        znear: 0.1,
        zfar: 200.0,
    });
    r.set_light(Light {
        direction: [0.0, 1.0, 0.0],
        color: [0.0, 0.0, 0.0],
        intensity: 0.0,
    });
    let rain_state = WeatherRenderState {
        froxel_enabled: false,
        time_s: 1.0,
        dt_s: 1.0 / 60.0,
        precipitation_kind: 1,
        precipitation_intensity: 1.0,
        precipitation_tint: [0.95, 0.98, 1.0],
        wind_velocity: [1.0, 0.0, 0.0],
        ..WeatherRenderState::default()
    };

    // 1. Open sky (no roof): rain streaks light up the dark frame.
    r.set_instances(&[]);
    r.set_weather_render_state(rain_state.clone());
    let open_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("open rain capture");
    let open_luma = luma(mean_region_rgb(&open_rgba, 320, 20, 40, 300, 160));

    // 2. Giant flat roof slab directly overhead at y = 4.5 covering 40m x 40m around camera.
    let roof_snap = RenderSceneSnapshot {
        scene_generation: 1,
        camera: Some(RenderCameraDef {
            eye: [0.0, 1.7, 0.0],
            target: [0.0, 1.7, -10.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 60.0,
            znear: 0.1,
            zfar: 200.0,
        }),
        directional_light: Some(Light {
            direction: [0.0, 1.0, 0.0],
            color: [0.0, 0.0, 0.0],
            intensity: 0.0,
        }),
        meshes: vec![unit_cube_mesh(RenderMeshHandle(1))],
        materials: vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [0.0, 0.0, 0.0, 1.0],
            metallic: 0.0,
            roughness: 1.0,
            generation: 1,
            ..Default::default()
        }],
        entities: vec![RenderEntityDesc {
            id: 2,
            transform: (Mat4::from_translation(Vec3::new(0.0, 4.5, -5.0))
                * Mat4::from_scale(Vec3::new(40.0, 0.3, 40.0)))
            .to_cols_array_2d(),
            mesh: RenderMeshHandle(1),
            material: RenderMaterialHandle(1),
            visible: true,
            cast_shadows: true,
            generation: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    r.try_sync_scene_snapshot(&roof_snap).expect("sync roof slab");
    r.set_weather_render_state(rain_state);
    let roof_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("roofed rain capture");
    let roof_luma = luma(mean_region_rgb(&roof_rgba, 320, 20, 40, 300, 160));

    println!("roof occlusion test: open_rain_luma={open_luma:.5} under_roof_luma={roof_luma:.5}");
    assert!(
        open_luma > 0.002,
        "open-sky rain must be visibly rendered: {open_luma:.5}"
    );
    assert!(
        roof_luma < open_luma * 0.25,
        "overhead roof must occlude rain below it: open={open_luma:.5} roof={roof_luma:.5}"
    );
}

#[test]
fn lightning_bolt_and_material_weathering_render_visibly() {
    let Some(mut r) = open_gpu_renderer(320, 180) else {
        return;
    };
    r.set_atmosphere(0.0, 0.0, [0.0, 0.0, 0.0], 0.0, 0.0);
    r.set_clear(ClearColor { r: 0.01, g: 0.01, b: 0.02, a: 1.0 });

    // 1. Lightning bolt geometry in front of camera.
    r.set_camera(Camera {
        eye: [0.0, 2.0, 12.0],
        target: [0.0, 6.0, 0.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.1,
        zfar: 200.0,
    });
    r.set_instances(&[]);
    r.set_weather_render_state(WeatherRenderState::default());
    let dark_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("dark capture");
    let dark_luma = luma(mean_region_rgb(&dark_rgba, 320, 120, 20, 200, 160));

    r.set_weather_render_state(WeatherRenderState {
        lightning_bolts: vec![LightningBoltDesc {
            segments: vec![
                ([0.0, 16.0, 0.0], [0.6, 10.0, 0.0]),
                ([0.6, 10.0, 0.0], [-0.4, 5.0, 0.0]),
                ([-0.4, 5.0, 0.0], [0.0, 0.0, 0.0]),
            ],
            color: [0.75, 0.85, 1.0],
            width_m: 0.45,
            intensity: 12.0,
        }],
        sky_flash_intensity: 2.0,
        ..WeatherRenderState::default()
    });
    let bolt_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("bolt capture");
    let bolt_luma = luma(mean_region_rgb(&bolt_rgba, 320, 120, 20, 200, 160));
    println!("lightning bolt test: dark={dark_luma:.4} bolt={bolt_luma:.4}");
    assert!(
        bolt_luma > dark_luma + 0.04,
        "lightning bolt + flash must visibly brighten scene: dark={dark_luma:.4} bolt={bolt_luma:.4}"
    );

    // 2. Per-object material weathering via bindless snapshot + set_entity_weathering.
    let mesh = unit_cube_mesh(RenderMeshHandle(1));
    let mat = RenderMaterialDesc {
        handle: RenderMaterialHandle(1),
        base_color_factor: [0.85, 0.85, 0.85, 1.0],
        metallic: 0.0,
        roughness: 0.75,
        generation: 1,
        ..Default::default()
    };
    let snap = RenderSceneSnapshot {
        scene_generation: 1,
        camera: Some(RenderCameraDef {
            eye: [0.0, 1.5, 4.0],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 100.0,
        }),
        directional_light: Some(Light {
            direction: [0.3, 0.8, 0.5],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        }),
        meshes: vec![mesh],
        materials: vec![mat],
        entities: vec![RenderEntityDesc {
            id: 42,
            transform: (Mat4::from_translation(Vec3::new(0.0, 0.5, 0.0))
                * Mat4::from_scale(Vec3::splat(1.6)))
            .to_cols_array_2d(),
            mesh: RenderMeshHandle(1),
            material: RenderMaterialHandle(1),
            visible: true,
            cast_shadows: true,
            generation: 1,
            ..Default::default()
        }],
        ..Default::default()
    };
    r.set_weather_render_state(WeatherRenderState::default());
    r.try_sync_scene_snapshot(&snap).expect("sync cube snapshot");
    r.set_entity_weathering(42, [0.0, 0.0, 0.0, 0.0]);
    let dry_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("dry cube");
    let dry_rgb = mean_region_rgb(&dry_rgba, 320, 130, 70, 190, 120);

    // Apply heavy corrosion (rust tint) + wetness to entity 42.
    r.set_entity_weathering(42, [0.8, 0.9, 0.0, 0.0]);
    let corr_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("corroded cube");
    let corr_rgb = mean_region_rgb(&corr_rgba, 320, 130, 70, 190, 120);
    println!("material weathering test: dry={dry_rgb:?} wet_corroded={corr_rgb:?}");
    assert!(
        luma(corr_rgb) < luma(dry_rgb) * 0.85,
        "wet+corroded porous cube must darken vs dry: dry={dry_rgb:?} corr={corr_rgb:?}"
    );
    assert!(
        corr_rgb[0] / corr_rgb[2].max(1e-4) > (dry_rgb[0] / dry_rgb[2].max(1e-4)) * 1.15,
        "corrosion must shift cube chroma warmer/rusty: dry={dry_rgb:?} corr={corr_rgb:?}"
    );
}

#[cfg(feature = "open-world")]
#[test]
fn froxel_fog_matches_visibility_between_at_40m_60m_200m() {
    use aether_core::weather_fronts::RegionalWeatherSim;

    let Some(mut r) = open_gpu_renderer(320, 180) else {
        return;
    };
    r.set_atmosphere(0.0, 0.0, [0.0, 0.0, 0.0], 0.0, 0.0);
    r.set_clear(ClearColor {
        r: 0.02,
        g: 0.02,
        b: 0.03,
        a: 1.0,
    });
    r.set_camera(Camera {
        eye: [0.0, 2.0, 0.0],
        target: [0.0, 2.0, -50.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.2,
        zfar: 300.0,
    });
    r.set_light(Light {
        direction: [0.3, 0.9, 0.2],
        color: [1.0, 0.98, 0.95],
        intensity: 1.0,
    });

    // Real RegionalWeatherSim driving expected transmittance via visibility_between.
    let mut sim = RegionalWeatherSim::with_neutral_defaults(42);
    sim.spawn_front("heavy_storm", [0.0, -50.0], false)
        .expect("spawn heavy_storm");
    let def = sim.front_def("heavy_storm").expect("heavy_storm def");
    let front_gpu = WeatherFrontGpu {
        center_radius_vis: [0.0, -50.0, def.disc_radius_m, def.visibility_m],
        tint_strength: [def.tint[0], def.tint[1], def.tint[2], 1.0],
        wall_approach_cloud: [def.cloud_wall_height_m, 0.0, def.cloud_coverage, 120.0],
        approach_tint_pad: [
            def.approach_sky_tint[0],
            def.approach_sky_tint[1],
            def.approach_sky_tint[2],
            0.0,
        ],
    };

    // Tolerance rationale:
    // - 8-bit Rgba8UnormSrgb quantization (~1/255 sRGB -> up to ~0.008 linear delta)
    // - 128 exponential Z-slices + linear trilinear interpolation across slice boundaries
    // - Slight off-axis ray path (~0.4% longer than eye-Z at panel center x=139/181)
    // Margin: ±0.020 absolute transmittance at 40 m, ±0.015 at 60 m, ±0.010 at 200 m.
    for (dist_m, tol) in [(40.0f32, 0.020f64), (60.0f32, 0.015f64), (200.0f32, 0.010f64)] {
        let half_w = dist_m * 0.22;
        let half_h = dist_m * 0.22;
        let bright_mat = RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_factor: [0.0, 0.0, 0.0, 1.0],
            emissive_factor: [0.25, 0.25, 0.25],
            roughness: 1.0,
            metallic: 0.0,
            ..Default::default()
        };
        let dark_mat = RenderMaterialDesc {
            handle: RenderMaterialHandle(2),
            base_color_factor: [0.0, 0.0, 0.0, 1.0],
            emissive_factor: [0.0, 0.0, 0.0],
            roughness: 1.0,
            metallic: 0.0,
            ..Default::default()
        };
        let snap = RenderSceneSnapshot {
            scene_generation: dist_m as u64,
            camera: Some(RenderCameraDef {
                eye: [0.0, 2.0, 0.0],
                target: [0.0, 2.0, -dist_m],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.2,
                zfar: 300.0,
            }),
            meshes: vec![unit_cube_mesh(RenderMeshHandle(1))],
            materials: vec![bright_mat, dark_mat],
            entities: vec![
                // Left panel: bright marker at exact distance `dist_m` (spans ~px 120..158).
                RenderEntityDesc {
                    id: 100 + dist_m as u64,
                    transform: (Mat4::from_translation(Vec3::new(-half_w * 0.55, 2.0, -dist_m - 0.5))
                        * Mat4::from_scale(Vec3::new(half_w, half_h, 1.0)))
                    .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    cast_shadows: false,
                    generation: 1,
                    ..Default::default()
                },
                // Right panel: dark reference at exact same distance `dist_m` (spans ~px 162..200).
                RenderEntityDesc {
                    id: 200 + dist_m as u64,
                    transform: (Mat4::from_translation(Vec3::new(half_w * 0.55, 2.0, -dist_m - 0.5))
                        * Mat4::from_scale(Vec3::new(half_w, half_h, 1.0)))
                    .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    visible: true,
                    cast_shadows: false,
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.try_sync_scene_snapshot(&snap).expect("sync marker pair");

        // Sample strictly inside each panel (124..154 and 166..196), linearising per pixel before averaging.
        r.set_weather_render_state(WeatherRenderState::default());
        let clear_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("clear pair");
        let bright_clear = mean_region_linear_luma(&clear_rgba, 320, 124, 76, 154, 104);
        let dark_clear = mean_region_linear_luma(&clear_rgba, 320, 166, 76, 196, 104);
        let contrast_clear = (bright_clear - dark_clear).max(1e-4);

        // Inside 40 m heavy_storm front (fog_height_falloff = 0.0 -> matches visibility_between).
        let eye = Vec3::new(0.0, 2.0, 0.0);
        r.set_weather_render_state(WeatherRenderState {
            froxel_enabled: true,
            base_visibility_m: sim.clear_visibility_at(eye),
            base_fog_color: def.tint,
            fog_height_falloff: 0.0,
            sun_direction: [0.3, 0.9, 0.2],
            sun_color: [1.0, 0.95, 0.9],
            sun_intensity: 1.5,
            fronts: vec![front_gpu],
            ..Default::default()
        });
        let fog_rgba = { let _ = r.frame_stats(); pollster::block_on(r.capture_rgba()) }.expect("fog pair");
        let bright_fog = mean_region_linear_luma(&fog_rgba, 320, 124, 76, 154, 104);
        let dark_fog = mean_region_linear_luma(&fog_rgba, 320, 166, 76, 196, 104);
        let contrast_fog = (bright_fog - dark_fog).max(0.0);

        let measured_t = contrast_fog / contrast_clear;
        let expected_t = f64::from(
            sim.visibility_between(eye, Vec3::new(0.0, 2.0, -dist_m))
                .transmittance,
        );
        let abs_err = (measured_t - expected_t).abs();
        println!(
            "froxel parity d={dist_m:.0}m: measured_T={measured_t:.4} expected_T={expected_t:.5} err={abs_err:.4} (tol={tol:.3})"
        );
        assert!(
            abs_err <= tol,
            "froxel transmittance at {dist_m}m must match RegionalWeatherSim::visibility_between within {tol}: measured={measured_t:.4} expected={expected_t:.5}"
        );
    }
}
