//! Deterministic chaos-physics benchmark. Run in release:
//!
//! `cargo run --release -p aether-core --example chaos_benchmark -- [--scenario NAME] [--steps N] [--assert-p99-ms X]`
//!
//! Scenarios: `wall10k`, `building2k`, `cloth100`, `debris1k`, or `all` (default). Each prints
//! step-time p50/p99/max in milliseconds, active body counts and the final state hash. The
//! simulation is deterministic, so the hash is identical on every run on the same build.
//! No numbers from other engines are printed: none were measured on this machine.

use aether_core::chaos::*;
use aether_core::physics_parry::ParryPhysicsWorld;
use glam::{Quat, Vec3};
use std::sync::Arc;
use std::time::Instant;

struct Report {
    name: &'static str,
    steps: usize,
    p50: f32,
    p99: f32,
    max: f32,
    bodies: u32,
    awake_peak: u32,
    awake_end: u32,
    sleeping_end: u32,
    attached_end: u32,
    particles: u64,
    hash: u64,
    extra: String,
}

fn percentile(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f32 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn ground() -> ParryPhysicsWorld {
    let mut w = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
    w.add_ground_plane([0.0, 1.0, 0.0], 0.0).expect("ground plane");
    w
}

fn finish(name: &'static str, scene: &ChaosScene, times: &mut [f32], awake_peak: u32, particles: u64, extra: String) -> Report {
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let st = scene.stats();
    Report {
        name,
        steps: times.len(),
        p50: percentile(times, 0.50),
        p99: percentile(times, 0.99),
        max: times.last().copied().unwrap_or(0.0),
        bodies: st.bodies,
        awake_peak,
        awake_end: st.bodies_awake,
        sleeping_end: st.bodies_sleeping,
        attached_end: st.leaves_attached,
        particles,
        hash: scene.state_hash(),
        extra,
    }
}

fn drive(
    scene: &mut ChaosScene,
    world: &mut ParryPhysicsWorld,
    steps: usize,
    mut hook: impl FnMut(usize, &mut ChaosScene, &mut ParryPhysicsWorld),
) -> (Vec<f32>, u32) {
    let mut times = Vec::with_capacity(steps);
    let mut awake_peak = 0;
    for i in 0..steps {
        hook(i, scene, world);
        let t = Instant::now();
        scene.step_fixed(world);
        world.step(scene.cfg.fixed_dt);
        times.push(t.elapsed().as_secs_f32() * 1000.0);
        awake_peak = awake_peak.max(scene.stats().bodies_awake);
    }
    (times, awake_peak)
}

fn wall10k(steps: usize) -> Report {
    let asset = Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [12.0, 8.3, 0.3],
            pattern: Pattern::Brick { size: [0.4, 0.2, 0.3] },
            cluster_levels: vec![32, 400],
            material: MaterialPreset::Brick,
            ..Default::default()
        })
        .expect("author wall"),
    );
    let pieces = asset.leaf_count();
    let mut world = ground();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset, Vec3::new(0.0, 8.3, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .expect("wall");
    let particles = std::cell::Cell::new(0u64);
    let (mut times, peak) = drive(&mut scene, &mut world, steps, |i, s, _w| {
        if i == 10 {
            // Cut the wall through at 3 m: everything above loses its connection to the ground.
            let d = s.destructible_mut(h).expect("wall");
            for k in 0..30 {
                let x = -12.0 + k as f32 * 0.8;
                let spec = DamageSpec {
                    shape: DamageShape::Radial { center: [x, 3.0, 0.0], radius: 0.7 },
                    amount: 1.0e9,
                    falloff: Falloff::None,
                };
                d.apply_damage(&spec);
            }
        }
        particles.set(particles.get());
    });
    let extra = format!("pieces={pieces}");
    finish("wall10k", &scene, &mut times, peak, particles.get(), extra)
}

fn building2k(steps: usize) -> Report {
    let asset = Arc::new(
        FractureAsset::author(&FractureParams {
            half_extents: [5.0, 10.0, 5.0],
            pattern: Pattern::Slice { nx: 10, ny: 20, nz: 10, jitter: 0.0 },
            cluster_levels: vec![8, 80],
            material: MaterialPreset::Concrete,
            ..Default::default()
        })
        .expect("author building"),
    );
    let pieces = asset.leaf_count();
    let mut world = ground();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let h = scene
        .add_destructible(asset, Vec3::new(0.0, 10.0, 0.0), Quat::IDENTITY, DestructibleConfig::default())
        .expect("building");
    let (mut times, peak) = drive(&mut scene, &mut world, steps, |i, s, _w| {
        if i == 10 {
            // Sever the structure through floor 4 (a plane of bonds), then remove one anchor
            // column, so everything above the cut loses support and falls.
            let d = s.destructible_mut(h).expect("building");
            for kx in 0..6 {
                for kz in 0..6 {
                    let spec = DamageSpec {
                        shape: DamageShape::Radial {
                            center: [-4.5 + kx as f32 * 1.8, 2.0, -4.5 + kz as f32 * 1.8],
                            radius: 1.4,
                        },
                        amount: 1.0e9,
                        falloff: Falloff::None,
                    };
                    d.apply_damage(&spec);
                }
            }
        }
    });
    finish("building2k", &scene, &mut times, peak, 0, format!("pieces={pieces}"))
}

fn debris1k(steps: usize) -> Report {
    let mut world = ground();
    for (c, h) in [
        ([6.0, 3.0, 0.0], [0.2, 3.0, 6.0]),
        ([-6.0, 3.0, 0.0], [0.2, 3.0, 6.0]),
        ([0.0, 3.0, 6.0], [6.0, 3.0, 0.2]),
        ([0.0, 3.0, -6.0], [6.0, 3.0, 0.2]),
    ] {
        world.add_box(c, h, 0.0).expect("wall");
    }
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let mut rng = 12345u64;
    let mut next = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((rng >> 33) as f32) / (1u64 << 31) as f32
    };
    let mats = MaterialPreset::ALL;
    let mut count = 0;
    for i in 0..1000 {
        let p = Vec3::new(next() * 8.0 - 4.0, 1.0 + (i as f32) * 0.05 + next() * 0.5, next() * 8.0 - 4.0);
        let half = Vec3::new(0.08 + next() * 0.12, 0.05 + next() * 0.1, 0.08 + next() * 0.12);
        let q = Quat::from_euler(glam::EulerRot::XYZ, next() * 3.0, next() * 3.0, next() * 3.0);
        if scene.spawn_debris_box(p, q, half, mats[i % mats.len()], Vec3::ZERO).is_ok() {
            count += 1;
        }
    }
    let (mut times, peak) = drive(&mut scene, &mut world, steps, |_, _, _| {});
    finish("debris1k", &scene, &mut times, peak, 0, format!("spawned={count}"))
}

fn cloth100(steps: usize) -> Report {
    let mut world = ground();
    world.add_entity_sphere(None, "ball", [0.0, 0.8, 0.0], 0.6, 0.0, true).expect("sphere");
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let cfg = ClothConfig { substeps: 8, ..Default::default() };
    let cloth = Cloth::grid(100, 100, 0.02, Vec3::new(-1.0, 2.0, -1.0), Vec3::X, Vec3::Z, 2.0e-5, cfg)
        .expect("cloth");
    let h = scene.add_cloth(cloth).expect("add cloth");
    let mut wind = Field::new(
        FieldKind::Directional {
            direction: [1.0, 0.0, 0.2],
            speed: 4.0,
            noise: Some(Noise { amplitude: 0.5, frequency: 0.6, speed: 1.0, seed: 5 }),
        },
        FieldShape::Global,
        Vec3::ZERO,
    );
    wind.falloff = FieldFalloff::None;
    scene.add_field(wind).expect("wind");
    let (mut times, peak) = drive(&mut scene, &mut world, steps, |_, _, _| {});
    let c = scene.cloth(h).expect("cloth");
    let center = Vec3::new(0.0, 0.8, 0.0);
    let min_gap = c.positions().iter().map(|p| p.distance(center) - 0.6).fold(f32::MAX, f32::min);
    let extra = format!(
        "particles={} min_gap_to_sphere_m={:.4} max_stretch={:.3} max_speed={:.2}",
        c.particle_count(), min_gap, c.stats().max_stretch_ratio, c.stats().max_speed
    );
    finish("cloth100", &scene, &mut times, peak, 0, extra)
}

fn stack10(steps: usize) -> Report {
    let mut world = ground();
    let mut scene = ChaosScene::new(ChaosConfig::default());
    let mut hs = Vec::new();
    for i in 0..10 {
        let y = 0.25 + i as f32 * 0.5;
        hs.push(
            scene
                .spawn_debris_box(Vec3::new(0.0, y, 0.0), Quat::IDENTITY, Vec3::splat(0.25), MaterialPreset::Concrete, Vec3::ZERO)
                .expect("box"),
        );
    }
    let (mut times, peak) = drive(&mut scene, &mut world, steps, |_, _, _| {});
    let top = scene.rigid.bodies.get(hs[9]).expect("top").pos;
    let drift = (top.x * top.x + top.z * top.z).sqrt();
    let extra = format!("top_height_m={:.3} (ideal 4.750) top_lateral_drift_m={:.4}", top.y, drift);
    finish("stack10", &scene, &mut times, peak, 0, extra)
}

fn print_report(r: &Report) {
    println!(
        "{:<11} steps={:<5} step_ms p50={:>7.3} p99={:>7.3} max={:>7.3} | bodies={} awake_peak={} awake_end={} asleep_end={} attached_end={} particles={} | hash={:016x} {}",
        r.name, r.steps, r.p50, r.p99, r.max, r.bodies, r.awake_peak, r.awake_end, r.sleeping_end, r.attached_end, r.particles, r.hash, r.extra
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut scenario = "all".to_string();
    let mut steps = 600usize;
    let mut assert_p99: Option<f32> = None;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--scenario" => {
                i += 1;
                scenario = args.get(i).cloned().unwrap_or_default();
            }
            "--steps" => {
                i += 1;
                steps = args.get(i).and_then(|s| s.parse().ok()).unwrap_or(600);
            }
            "--assert-p99-ms" => {
                i += 1;
                assert_p99 = args.get(i).and_then(|s| s.parse().ok());
            }
            other => {
                eprintln!("unknown argument {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    let mut reports = Vec::new();
    let want = |n: &str| scenario == "all" || scenario == n;
    if want("wall10k") {
        reports.push(wall10k(steps));
    }
    if want("building2k") {
        reports.push(building2k(steps));
    }
    if want("cloth100") {
        reports.push(cloth100(steps));
    }
    if want("stack10") {
        reports.push(stack10(steps));
    }
    if want("debris1k") {
        reports.push(debris1k(steps));
    }
    if reports.is_empty() {
        eprintln!("no scenario matched '{scenario}'");
        std::process::exit(2);
    }
    println!("chaos_benchmark (fixed dt = 1/60 s, deterministic; times are wall-clock per step incl. world step)");
    let mut failed = false;
    for r in &reports {
        print_report(r);
        if let Some(limit) = assert_p99 {
            if r.p99 > limit {
                eprintln!("FAIL {}: p99 {:.3} ms exceeds limit {:.3} ms", r.name, r.p99, limit);
                failed = true;
            }
        }
    }
    if failed {
        std::process::exit(1);
    }
}
