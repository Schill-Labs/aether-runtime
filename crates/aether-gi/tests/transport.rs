use aether_gi::*;
use glam::{Mat4, Quat, Vec3};
use std::{f32::consts::PI, sync::Arc};

fn quad(y: f32, radius: f32) -> [Vec3; 4] {
    [
        Vec3::new(-radius, y, -radius),
        Vec3::new(-radius, y, radius),
        Vec3::new(radius, y, radius),
        Vec3::new(radius, y, -radius),
    ]
}

fn plane(material: Material) -> Scene {
    let mesh = Mesh::new(&quad(0.0, 2.0), &[[0, 1, 2], [0, 2, 3]]).unwrap();
    Scene::new(mesh, vec![material; 2]).unwrap()
}

fn integrator(bounces: u32) -> ReferenceIntegrator {
    ReferenceIntegrator::new(ReferenceSettings {
        samples: 64,
        max_bounces: bounces,
        max_distance: 10_000.0,
        ray_bias: 0.001,
    })
    .unwrap()
}

fn close(found: Vec3, expected: Vec3, epsilon: f32) {
    assert!(
        (found - expected).abs().max_element() < epsilon,
        "{found:?} vs {expected:?}"
    );
}

#[test]
fn clipmap_scroll_retains_ring_samples_and_instances_recompose() {
    let scene = plane(Material::new(Vec3::ONE, Vec3::ZERO).unwrap());
    let sdf = Arc::new(MeshSdf::bake(scene.mesh(), DistanceKind::Unsigned, 64).unwrap());
    let instance = |translation, rotation, scale| {
        SdfInstance::new(Arc::clone(&sdf), translation, rotation, scale).unwrap()
    };
    let mut clip = GlobalSdf::new(
        Vec3::ZERO,
        16,
        2,
        0.25,
        vec![instance(Vec3::ZERO, Quat::IDENTITY, 1.0)],
    )
    .unwrap();
    let p = Vec3::new(-1.0, 0.5, -1.0);
    assert_eq!(clip.sample(p).unwrap().distance, 0.5);
    assert_eq!(clip.sample(Vec3::new(2.0, 0.5, 0.0)).unwrap().level, 1);
    assert_eq!(
        clip.recenter(Vec3::new(-0.125, 0.0, 0.0)).unwrap(),
        2 * 16 * 16
    );
    assert_eq!(clip.sample(p).unwrap().distance, 0.5);
    assert_eq!(clip.recenter(Vec3::new(-0.125, 0.0, 0.0)).unwrap(), 0);
    let rebuilt = GlobalSdf::new(
        Vec3::new(-0.125, 0.0, 0.0),
        16,
        2,
        0.25,
        vec![instance(Vec3::ZERO, Quat::IDENTITY, 1.0)],
    )
    .unwrap();
    for (a, b) in clip.levels().iter().zip(rebuilt.levels()) {
        assert_eq!(a.values(), b.values());
    }

    let ray = Ray::new(Vec3::Y, -Vec3::Y, 0.0, 2.5).unwrap();
    assert_eq!(clip.trace(ray, 0), SdfTrace::StepLimit);
    let SdfTrace::Hit(hit) = clip.trace(ray, 64) else {
        panic!("expected SDF hit")
    };
    assert!((hit.distance - 1.0).abs() <= hit.tolerance + 1.0e-5);
    assert!(hit.normal.dot(Vec3::Y) > 0.99);
    assert!(clip.recenter(Vec3::splat(f32::NAN)).is_err());
    assert_eq!(clip.sample(p).unwrap().distance, 0.5);
    clip.replace_instances(vec![instance(
        Vec3::X,
        Quat::from_rotation_z(PI / 2.0),
        0.5,
    )]);
    assert!(clip.sample(Vec3::X).unwrap().distance < 1.0e-5);
    assert!(clip.sample(Vec3::ZERO).unwrap().distance > 0.99);
    clip.replace_instances(Vec::new());
    assert_eq!(clip.trace(ray, 64), SdfTrace::Miss);
    let outside = Ray::new(Vec3::splat(12.0), Vec3::X, 0.0, 1.0).unwrap();
    assert_eq!(clip.trace(outside, 64), SdfTrace::Uncovered);
    assert!(GlobalSdf::new(Vec3::ZERO, 128, 8, 0.25, Vec::new()).is_err());
    assert!(SdfInstance::new(sdf, Vec3::ZERO, Quat::IDENTITY, f32::NAN).is_err());
}

#[test]
fn reference_paths_transfer_emissive_energy_across_multiple_bounces() {
    let mut vertices = quad(0.0, 1000.0).to_vec();
    vertices.extend(quad(1.0, 1000.0));
    let mesh = Mesh::new(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]).unwrap();
    let diffuse = Material::new(Vec3::splat(0.5), Vec3::ZERO).unwrap();
    let emitter = Material::new(Vec3::splat(0.5), Vec3::X * 2.0).unwrap();
    let scene = Scene::new(mesh, vec![diffuse, diffuse, emitter, emitter]).unwrap();
    let lights = Lighting::new(Vec3::ZERO, Vec::new()).unwrap();
    let camera = Ray::new(Vec3::Y * 0.5, -Vec3::Y, 0.0, 2.0).unwrap();
    let direct = integrator(0).trace(&scene, &lights, camera, 41);
    assert_eq!(direct.radiance(), Vec3::ZERO);
    assert_eq!(direct.distance(), 0.5);
    close(
        integrator(1).trace(&scene, &lights, camera, 41).radiance(),
        Vec3::X,
        1.0e-4,
    );
    let reference = integrator(3);
    let result = reference.trace(&scene, &lights, camera, 41);
    close(result.radiance(), Vec3::X * 1.25, 1.0e-4);
    assert_eq!(result, reference.trace(&scene, &lights, camera, 41));
}

#[test]
fn point_lights_are_inverse_square_and_geometry_casts_shadows() {
    let white = Material::new(Vec3::ONE, Vec3::ZERO).unwrap();
    let floor = plane(white);
    let mut vertices = quad(0.0, 2.0).to_vec();
    vertices.extend(quad(1.0, 2.0));
    let mesh = Mesh::new(&vertices, &[[0, 1, 2], [0, 2, 3], [4, 5, 6], [4, 6, 7]]).unwrap();
    let blocked = Scene::new(mesh, vec![white; 4]).unwrap();
    let light = PointLight::new(Vec3::Y * 2.0, Vec3::splat(4.0 * PI)).unwrap();
    let lights = Lighting::new(Vec3::ZERO, vec![light]).unwrap();
    let ray = Ray::new(Vec3::Y * 0.5, -Vec3::Y, 0.0, 2.0).unwrap();
    let reference = integrator(0);
    close(
        reference.trace(&floor, &lights, ray, 0).radiance(),
        Vec3::ONE,
        1.0e-5,
    );
    assert_eq!(
        reference.trace(&blocked, &lights, ray, 0).radiance(),
        Vec3::ZERO
    );
    assert!(Material::new(Vec3::splat(-0.5), Vec3::ZERO).is_err());
    assert!(Lighting::new(Vec3::splat(f32::INFINITY), Vec::new()).is_err());
    assert!(ReferenceIntegrator::new(ReferenceSettings {
        samples: 0,
        ..ReferenceSettings::default()
    })
    .is_err());
}

fn grid() -> WorldGrid {
    WorldGrid {
        origin: Vec3::ZERO,
        dimensions: [2, 1, 1],
        spacing: 1.0,
        trace_distance: 10.0,
        visibility_bias: 0.01,
    }
}

#[test]
fn probe_sh_and_seams_preserve_constant_hdr_and_directionality() {
    let sky = Vec3::new(3.0, 0.7, 0.2);
    let probe = IrradianceProbe::capture(Vec3::ZERO, 0.0, 10.0, |_| {
        TraceSample::new(sky, 10.0).unwrap()
    })
    .unwrap();
    for n in [Vec3::X, Vec3::Z, -Vec3::Z, Vec3::new(3.0, 1.0, -2.0)] {
        close(probe.irradiance(n).unwrap(), sky * PI, 3.0e-5);
        close(probe.directional(n).unwrap().radiance, sky, 1.0e-6);
    }
    let gradient = IrradianceProbe::capture(Vec3::ZERO, 0.0, 10.0, |ray| {
        TraceSample::new(Vec3::splat(1.0 + 0.5 * ray.direction().x), 10.0).unwrap()
    })
    .unwrap();
    assert!(
        gradient.irradiance(Vec3::X).unwrap().x > gradient.irradiance(-Vec3::X).unwrap().x + 1.9
    );
    let a = gradient.directional(Vec3::new(1.0e-6, -0.2, -1.0)).unwrap();
    let b = gradient
        .directional(Vec3::new(-1.0e-6, -0.2, -1.0))
        .unwrap();
    close(a.radiance, b.radiance, 1.0e-5);
    assert!(gradient.irradiance(Vec3::ZERO).is_none());
}

#[test]
fn world_probe_update_is_transactional_and_visibility_rejects_leaks() {
    let mut world = WorldCache::new(grid()).unwrap();
    let middle = Vec3::X * 0.5;
    assert_eq!(world.radiance(middle, Vec3::Y), None);
    let trace = |ray: Ray| {
        let color = if ray.origin().x == 0.0 {
            Vec3::X
        } else {
            Vec3::Z
        };
        TraceSample::new(color, 10.0).unwrap()
    };
    world.update(0..2, 0.0, trace).unwrap();
    close(
        world.radiance(middle, Vec3::Y).unwrap(),
        Vec3::new(0.5, 0.0, 0.5),
        1.0e-6,
    );
    let before = world.probes().to_vec();
    assert!(world
        .update(0..2, 0.0, |ray| if ray.origin().x == 0.0 {
            TraceSample::new(Vec3::Y, 1.0).unwrap()
        } else {
            TraceSample::new(Vec3::Y, 11.0).unwrap()
        })
        .is_err());
    assert_eq!(world.probes(), before);
    world
        .update(0..1, 0.5, |_| TraceSample::new(Vec3::Y, 10.0).unwrap())
        .unwrap();
    close(
        world.radiance(Vec3::ZERO, Vec3::Y).unwrap(),
        Vec3::new(0.5, 0.5, 0.0),
        1.0e-6,
    );
    world.invalidate(0..2).unwrap();
    world
        .update(0..1, 0.0, |_| TraceSample::new(Vec3::X, 0.1).unwrap())
        .unwrap();
    assert_eq!(world.radiance(middle, Vec3::Y), None);
    assert!(world.radiance(Vec3::splat(100.0), Vec3::Y).is_none());
    assert_eq!(
        world.update(0..3, 0.0, trace).unwrap_err().code.code,
        "AE-GI-0002"
    );
}

#[test]
fn reflection_chain_uses_the_first_available_source() {
    let color = Vec3::new(0.25, 0.5, 1.0);
    let scene = plane(Material::new(Vec3::ZERO, color).unwrap());
    let lights = Lighting::new(Vec3::splat(0.2), Vec::new()).unwrap();
    let mut cards = SurfaceCache::new(&scene, 4).unwrap();
    assert!(cards.lookup(Vec3::ZERO, Vec3::Y, 0.01).is_none());
    assert!(cards.relight(0..3, &lights, &integrator(0), 8).is_err());
    cards.relight(0..2, &lights, &integrator(0), 8).unwrap();
    assert_eq!(
        cards.lookup(Vec3::ZERO, -Vec3::Y, 0.01).unwrap().radiance,
        color
    );

    let field = Arc::new(MeshSdf::bake(scene.mesh(), DistanceKind::Unsigned, 64).unwrap());
    let instance = SdfInstance::new(field, Vec3::ZERO, Quat::IDENTITY, 1.0).unwrap();
    let clip = GlobalSdf::new(Vec3::ZERO, 16, 2, 0.25, vec![instance]).unwrap();
    let screen = ScreenBuffer::new(
        [1, 1],
        Mat4::IDENTITY,
        vec![Some(
            ScreenPixel::new(Vec3::Z * 0.5, -Vec3::Z, Vec3::X).unwrap(),
        )],
    )
    .unwrap();
    let trace_settings = ScreenTrace::new(0.2, 0.01, 64).unwrap();
    let mut world = WorldCache::new(grid()).unwrap();
    world
        .update(0..2, 0.0, |_| TraceSample::new(Vec3::Y, 10.0).unwrap())
        .unwrap();

    let mut sources = ReflectionSources {
        screen: Some((&screen, trace_settings)),
        software: Some((&clip, &cards, 64)),
        world: Some(&world),
        lighting: &lights,
    };
    let view = Ray::new(Vec3::ZERO, Vec3::Z, 0.01, 1.0).unwrap();
    let result = sources.resolve(view, |_| panic!("screen should win"));
    assert_eq!(
        (
            result.source,
            result.sample.radiance(),
            result.sample.distance()
        ),
        (ReflectionSource::Screen, Vec3::X, 0.5)
    );
    sources.screen = None;
    let bounce = Ray::new(Vec3::Y, -Vec3::Y, 0.01, 2.0).unwrap();
    let offscreen = |_: Ray| Some(TraceSample::new(Vec3::Z, 1.0).unwrap());
    assert_eq!(
        sources.resolve(bounce, offscreen).source,
        ReflectionSource::Offscreen
    );
    let result = sources.resolve(bounce, |_| Some(TraceSample::new(Vec3::Z, 3.0).unwrap()));
    assert_eq!(result.source, ReflectionSource::SurfaceCard);
    close(result.sample.radiance(), color, 1.0e-6);
    sources.software = None;
    assert_eq!(
        sources.resolve(view, |_| None).source,
        ReflectionSource::WorldProbe
    );
    sources.world = None;
    let result = sources.resolve(view, |_| None);
    assert_eq!(result.source, ReflectionSource::Environment);
    assert_eq!(result.sample.radiance(), lights.environment());
    cards.invalidate(0..2).unwrap();
    assert!(cards.lookup(Vec3::ZERO, Vec3::Y, 0.01).is_none());
    let unresolved = ReflectionSources {
        screen: None,
        software: Some((&clip, &cards, 64)),
        world: None,
        lighting: &lights,
    }
    .resolve(bounce, |_| None);
    assert_eq!(unresolved.source, ReflectionSource::UnlitSurface);
    assert_eq!(unresolved.sample.radiance(), Vec3::ZERO);
    assert!(unresolved.sample.distance() < bounce.interval()[1]);
}

#[test]
fn card_and_world_snapshots_transfer_changed_lighting() {
    let scene = plane(Material::new(Vec3::splat(0.5), Vec3::ZERO).unwrap());
    let sdf = Arc::new(MeshSdf::bake(scene.mesh(), DistanceKind::Unsigned, 64).unwrap());
    let instance = SdfInstance::new(sdf, Vec3::ZERO, Quat::IDENTITY, 1.0).unwrap();
    let clip = GlobalSdf::new(Vec3::ZERO, 32, 2, 0.25, vec![instance]).unwrap();
    let mut world = WorldCache::new(WorldGrid {
        origin: Vec3::splat(-2.0),
        dimensions: [2, 2, 2],
        spacing: 4.0,
        trace_distance: 10.0,
        visibility_bias: 0.1,
    })
    .unwrap();
    let mut cards = SurfaceCache::new(&scene, 4).unwrap();
    let integrator = integrator(0);
    for sky in [Vec3::X, Vec3::Z] {
        let lights = Lighting::new(sky, Vec::new()).unwrap();
        cards
            .relight_from_probes(0..2, &lights, &integrator, None)
            .unwrap();
        assert_eq!(
            cards.lookup(Vec3::ZERO, Vec3::Y, 0.01).unwrap().radiance,
            Vec3::ZERO
        );
        let sources = ReflectionSources {
            screen: None,
            software: Some((&clip, &cards, 64)),
            world: None,
            lighting: &lights,
        };
        world
            .update(0..8, 0.0, |ray| sources.resolve(ray, |_| None).sample)
            .unwrap();
        cards
            .relight_from_probes(0..2, &lights, &integrator, Some(&world))
            .unwrap();
        let outgoing = cards.lookup(Vec3::ZERO, Vec3::Y, 0.01).unwrap().radiance;
        assert!(outgoing.dot(sky) > 0.25);
        assert_eq!(outgoing * (Vec3::ONE - sky), Vec3::ZERO);
    }
}

#[test]
fn screen_probe_tiles_reject_depth_discontinuities_and_use_world_fallback() {
    let front = ScreenPixel::new(Vec3::ZERO, Vec3::Y, Vec3::X).unwrap();
    let back = ScreenPixel::new(Vec3::Y * 0.5, Vec3::Y, Vec3::Z).unwrap();
    let screen =
        ScreenBuffer::new([3, 1], Mat4::IDENTITY, vec![Some(front), Some(back), None]).unwrap();
    let probes = ScreenProbes::capture(&screen, 2, 0.01, 10.0, |_| {
        TraceSample::new(Vec3::X, 10.0).unwrap()
    })
    .unwrap();
    close(
        probes.irradiance([0, 0], 0.1, None).unwrap(),
        Vec3::X * PI,
        1.0e-5,
    );
    assert!(probes.irradiance([1, 0], 0.1, None).is_none());
    let mut world = WorldCache::new(grid()).unwrap();
    world
        .update(0..2, 0.0, |_| TraceSample::new(Vec3::Z, 10.0).unwrap())
        .unwrap();
    close(
        probes
            .irradiance([1, 0], 0.1, Some(&world))
            .unwrap_or(Vec3::ZERO),
        Vec3::ZERO,
        1.0e-6,
    );
    // A fallback probe above the receiver contributes through its front hemisphere.
    let mut overhead = WorldCache::new(WorldGrid {
        origin: Vec3::Y,
        ..grid()
    })
    .unwrap();
    overhead
        .update(0..2, 0.0, |_| TraceSample::new(Vec3::Z, 10.0).unwrap())
        .unwrap();
    close(
        probes.irradiance([1, 0], 0.1, Some(&overhead)).unwrap(),
        Vec3::Z * PI,
        1.0e-5,
    );
    assert!(probes.irradiance([2, 0], 0.1, Some(&overhead)).is_none());
    assert!(ScreenBuffer::new([1, 1], Mat4::ZERO, vec![None]).is_err());
}
