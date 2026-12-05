//! GPU tests for the raster shadow maps: read back pixels and check the shadow behaves.
//!
//! The scene is a large dielectric slab (a diffuse ground) with a box on it under a directional
//! light. Tests skip with a message only when no GPU adapter exists.

use aether_render::shadow_maps::{CascadeConfig, ShadowFilter, ShadowSettings};
use aether_render::{Camera, Light, MeshInstance, PointLight, RenderBackend, Renderer};
use glam::{Mat4, Vec3, Vec4};

const W: u32 = 640;
const H: u32 = 360;
const GROUND_TOP: f32 = 0.02;

fn big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("test thread panicked")
}

fn open() -> Option<Renderer> {
    let r = pollster::block_on(Renderer::open(W, H, false));
    if r.backend() == RenderBackend::Stub {
        eprintln!("SKIPPED: no GPU adapter");
        return None;
    }
    Some(r)
}

fn scene(box_pos: [f32; 3]) -> Vec<MeshInstance> {
    vec![
        // 100 m slab whose top face is the ground (just above the built-in mirror plane).
        MeshInstance::dielectric([0.0, GROUND_TOP - 50.0, 0.0], 100.0, [0.6, 0.6, 0.6], 0.8),
        MeshInstance::dielectric(box_pos, 1.0, [0.8, 0.3, 0.2], 0.7),
    ]
}

fn luma(px: &[u8]) -> f32 {
    0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
}

fn project(cam: &Camera, p: Vec3) -> Option<(f32, f32)> {
    let (vp, _) = cam.view_proj(W as f32 / H as f32);
    let c = vp * Vec4::new(p.x, p.y, p.z, 1.0);
    if c.w <= 0.0 {
        return None;
    }
    let n = c.truncate() / c.w;
    Some(((n.x * 0.5 + 0.5) * W as f32, (0.5 - n.y * 0.5) * H as f32))
}

fn sample(rgba: &[u8], x: f32, y: f32) -> f32 {
    let (xi, yi) = (x.round() as i32, y.round() as i32);
    let mut sum = 0.0;
    let mut n = 0.0;
    for dy in -1..=1 {
        for dx in -1..=1 {
            let (px, py) = ((xi + dx).clamp(0, W as i32 - 1) as usize, (yi + dy).clamp(0, H as i32 - 1) as usize);
            sum += luma(&rgba[(py * W as usize + px) * 4..]);
            n += 1.0;
        }
    }
    sum / n
}

fn settings_pcf() -> ShadowSettings {
    ShadowSettings {
        contact: false,
        filter: ShadowFilter::Pcf16,
        ..ShadowSettings::for_level("high")
    }
}

fn render(r: &mut Renderer, frames: usize) -> Vec<u8> {
    for _ in 0..frames {
        r.frame();
    }
    pollster::block_on(r.capture_rgba()).expect("capture")
}

fn sun() -> Light {
    Light {
        direction: [0.5, 0.8, 0.33],
        color: [1.0, 0.97, 0.92],
        intensity: 3.0,
    }
}

#[test]
fn box_casts_a_dark_shadow_where_expected_and_ground_elsewhere_is_lit() {
    big_stack(|| {
        let Some(mut r) = open() else { return };
        let box_pos = [0.0, GROUND_TOP + 0.5, 0.0];
        r.set_instances(&scene(box_pos));
        r.set_light(sun());
        let cam = Camera {
            eye: [0.0, 9.0, 7.0],
            target: [0.0, 0.0, 0.0],
            ..Camera::default()
        };
        r.set_camera(cam);

        r.set_shadow_settings(ShadowSettings::disabled());
        let lit = render(&mut r, 2);
        r.set_shadow_settings(settings_pcf());
        let shadowed = render(&mut r, 2);

        let to_light = Vec3::from_array(sun().direction).normalize();
        // Ground point shadowed by the middle of the box's top face, and a point well clear of it.
        let top = Vec3::new(0.0, GROUND_TOP + 1.0, 0.0);
        let in_shadow = top - to_light * ((top.y - GROUND_TOP) / to_light.y);
        let in_shadow = Vec3::new(in_shadow.x, GROUND_TOP, in_shadow.z);
        let away = Vec3::new(4.0, GROUND_TOP, 3.0);
        let (sx, sy) = project(&cam, in_shadow).expect("shadow point on screen");
        let (ax, ay) = project(&cam, away).expect("lit point on screen");
        let (lit_s, sh_s) = (sample(&lit, sx, sy), sample(&shadowed, sx, sy));
        let (lit_a, sh_a) = (sample(&lit, ax, ay), sample(&shadowed, ax, ay));
        eprintln!("shadow point luma {lit_s:.1} -> {sh_s:.1}; lit point luma {lit_a:.1} -> {sh_a:.1}");
        assert!(sh_s < lit_s * 0.8, "shadow region must be clearly darker: {lit_s} -> {sh_s}");
        assert!(
            (sh_a - lit_a).abs() < lit_a * 0.08 + 1.0,
            "lit ground must be unchanged by shadows: {lit_a} -> {sh_a}"
        );
        assert!(sh_s < sh_a * 0.7, "shadow region darker than lit ground: {sh_s} vs {sh_a}");
    });
}

#[test]
fn static_scene_renders_no_shadow_tiles_on_the_second_frame() {
    big_stack(|| {
        let Some(mut r) = open() else { return };
        r.set_instances(&scene([0.0, GROUND_TOP + 0.5, 0.0]));
        r.set_light(sun());
        r.set_camera(Camera {
            eye: [0.0, 6.0, 8.0],
            target: [0.0, 0.0, 0.0],
            ..Camera::default()
        });
        r.set_shadow_settings(settings_pcf());
        r.set_point_lights(&[
            PointLight::point([2.0, 1.5, 1.0], [1.0, 0.8, 0.6], 30.0, 8.0, true),
            PointLight::spot([-2.0, 2.5, 1.0], [0.4, -0.8, -0.2], 40.0, [0.6, 0.8, 1.0], 40.0, 9.0, true),
        ]);
        r.frame();
        let first = r.shadow_stats();
        assert!(first.cascades_rendered > 0, "first frame renders cascades: {first:?}");
        assert_eq!(first.local_lights_shadowed, 2, "{first:?}");
        assert_eq!(first.local_tiles_rendered, 7, "6 point faces + 1 spot tile: {first:?}");
        r.frame();
        let second = r.shadow_stats();
        assert_eq!(second.cascades_rendered, 0, "static scene: no cascade re-render: {second:?}");
        assert_eq!(second.local_tiles_rendered, 0, "static scene: no tile re-render: {second:?}");
        assert_eq!(second.local_tiles_resident, 7, "{second:?}");

        // Moving one caster dirties only the tiles that can see it.
        let mut moved = scene([0.0, GROUND_TOP + 0.5, 0.0]);
        moved[1].position[0] = 0.3;
        r.set_instances(&moved);
        r.frame();
        let third = r.shadow_stats();
        assert!(third.cascades_rendered > 0 && third.local_tiles_rendered > 0, "{third:?}");
    });
}

/// Estimated world-space x of the shadow's right-hand edge along a band of image rows, averaged
/// over the rows so PCF noise cancels.
fn shadow_edge_world_x(rgba: &[u8], cam: &Camera) -> f32 {
    let aspect = W as f32 / H as f32;
    let (vp, _) = cam.view_proj(aspect);
    let inv = vp.inverse();
    let ground_point = |px: f32, py: f32| -> Vec3 {
        let ndc = Vec4::new(px / W as f32 * 2.0 - 1.0, 1.0 - py / H as f32 * 2.0, 0.5, 1.0);
        let near = inv * Vec4::new(ndc.x, ndc.y, 0.0, 1.0);
        let far = inv * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
        let (n, f) = (near.truncate() / near.w, far.truncate() / far.w);
        let t = (GROUND_TOP - n.y) / (f.y - n.y);
        n + (f - n) * t
    };
    // Shadow of the box falls toward -x / -z; scan rows through the shadow and find the edge where
    // luma rises back to the lit-ground level going toward +x.
    let (cx, cy) = project(cam, Vec3::new(-0.6, GROUND_TOP, -0.3)).expect("on screen");
    let mut acc = 0.0;
    let mut n = 0.0;
    for dy in -12..=12 {
        let y = (cy + dy as f32).round().clamp(0.0, H as f32 - 1.0);
        let row: Vec<f32> = (0..W).map(|x| luma(&rgba[((y as usize) * W as usize + x as usize) * 4..])).collect();
        let x0 = cx as usize;
        let dark = row[x0.saturating_sub(10)..x0].iter().sum::<f32>() / 10.0;
        let lit = row[(x0 + 140).min(W as usize - 11)..(x0 + 150).min(W as usize - 1)].iter().sum::<f32>() / 10.0;
        if lit - dark < 15.0 {
            continue;
        }
        let mid = 0.5 * (dark + lit);
        let mut xs = x0;
        while xs + 1 < W as usize && row[xs] < mid {
            xs += 1;
        }
        let frac = if xs > 0 && row[xs] != row[xs - 1] { (mid - row[xs - 1]) / (row[xs] - row[xs - 1]) } else { 0.0 };
        let edge = xs as f32 - 1.0 + frac;
        acc += ground_point(edge + 0.5, y + 0.5).x;
        n += 1.0;
    }
    assert!(n >= 8.0, "shadow edge not found in enough rows ({n})");
    acc / n
}

#[test]
fn camera_motion_does_not_shimmer_static_shadow_edges() {
    big_stack(|| {
        let Some(mut r) = open() else { return };
        r.set_instances(&scene([0.0, GROUND_TOP + 0.5, 0.0]));
        r.set_light(Light {
            direction: [0.6, 0.7, 0.2],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });
        // One low-resolution cascade makes a texel ~7 cm, so unsnapped maps would swim visibly.
        r.set_shadow_settings(ShadowSettings {
            cascades: CascadeConfig {
                count: 1,
                resolution: 256,
                max_distance: 14.0,
                ..CascadeConfig::default()
            },
            filter: ShadowFilter::Pcf8,
            contact: false,
            ..ShadowSettings::for_level("low")
        });
        let mut edges = Vec::new();
        for i in 0..10 {
            let dx = i as f32 * 0.0137;
            let cam = Camera {
                eye: [dx, 8.0, 5.0],
                target: [dx, 0.0, 0.0],
                ..Camera::default()
            };
            r.set_camera(cam);
            let img = render(&mut r, 2);
            edges.push(shadow_edge_world_x(&img, &cam));
        }
        let (mn, mx) = edges.iter().fold((f32::MAX, f32::MIN), |(a, b), &e| (a.min(e), b.max(e)));
        eprintln!("edge world x per camera offset: {edges:?} spread {:.4} m", mx - mn);
        // A texel is about 7 cm; a stable (texel-snapped) map keeps the edge within a fraction of it.
        assert!(mx - mn < 0.03, "shadow edge shimmered by {:.4} m", mx - mn);
    });
}

#[test]
fn matrix_helpers_are_consistent() {
    // Guards the test's own projection maths so a broken helper cannot mask a shadow bug.
    let cam = Camera::default();
    let (vp, _) = cam.view_proj(16.0 / 9.0);
    let p = Vec3::new(0.3, 0.2, -0.4);
    let c = vp * Vec4::new(p.x, p.y, p.z, 1.0);
    let back = Mat4::inverse(&vp) * c;
    assert!((back.truncate() / back.w - p).length() < 1e-3);
}
