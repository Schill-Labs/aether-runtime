//! Deterministic chaos-physics benchmark. Run in release:
//!
//! `cargo run --release -p aether-core --example chaos_benchmark -- [--scenario NAME] [--steps N] [--assert-p99-ms X] [--trace]`
//!
//! `--trace` prints the awake-body count and peak speeds every 60 steps.
//!
//! Scenarios: `wall10k`, `building2k`, `cloth100`, `stack10`, `debris1k`, or `all` (default).
//! Each prints step-time p50/p99/max in milliseconds (nearest-rank, `bench_support::FrameStats`),
//! active body counts and the final state hash. Destruction scenarios also report the p99 of the
//! collapse phase (from the cut until fewer than 5% of the peak bodies are awake) and of the
//! settled phase after it. The CPU load sampled just before the run is printed so that numbers
//! taken on a busy machine can be recognised. The simulation is deterministic, so the hash is
//! identical on every run on the same build. No numbers from other engines are printed: none
//! were measured on this machine.

use aether_core::bench_support::FrameStats;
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
    /// (collapse p99, collapse steps, settled p99, settled steps) for destruction scenarios.
    phases: Option<(f32, usize, f32, usize)>,
    bodies: u32,
    awake_peak: u32,
    awake_end: u32,
    sleeping_end: u32,
    attached_end: u32,
    particles: u64,
    hash: u64,
    extra: String,
}

fn stats(times: &[f32]) -> FrameStats {
    let ms: Vec<f64> = times.iter().map(|&t| t as f64).collect();
    FrameStats::from_ms(&ms).unwrap_or(FrameStats {
        frames: 0,
        mean_ms: 0.0,
        p50_ms: 0.0,
        p95_ms: 0.0,
        p99_ms: 0.0,
        p999_ms: 0.0,
        max_ms: 0.0,
        hitch_count: 0,
        hitch_threshold_ms: 0.0,
    })
}

/// Split the run at `start` (the cut) into a collapse phase, which lasts until fewer than 5% of
/// the peak bodies are awake, and the settled phase after it.
fn phases(times: &[f32], awake: &[u32], start: usize) -> Option<(f32, usize, f32, usize)> {
    if start >= times.len() {
        return None;
    }
    let peak = awake[start..].iter().copied().max().unwrap_or(0);
    let peak_at = start + awake[start..].iter().position(|&a| a == peak).unwrap_or(0);
    let end = (peak_at..awake.len()).find(|&i| (awake[i] as f32) < peak as f32 * 0.05).unwrap_or(awake.len());
    let collapse = stats(&times[start..end]);
    let settled = stats(&times[end..]);
    Some((collapse.p99_ms as f32, end - start, settled.p99_ms as f32, times.len() - end))
}

/// System-wide CPU load just before a run (Windows `typeperf`; `None` elsewhere or if unavailable).
fn cpu_load_percent() -> Option<f64> {
    let out = std::process::Command::new("typeperf")
        .args([r"\Processor(_Total)\% Processor Time", "-sc", "1"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .filter(|l| l.starts_with('"'))
        .nth(1)
        .and_then(|l| l.rsplit(',').next())
        .and_then(|v| v.trim().trim_matches('"').parse::<f64>().ok())
}

fn ground() -> ParryPhysicsWorld {
    let mut w = ParryPhysicsWorld::new([0.0, -9.81, 0.0]);
    w.add_ground_plane([0.0, 1.0, 0.0], 0.0).expect("ground plane");
    w
}

fn finish(name: &'static str, scene: &ChaosScene, run: &Run, phase_start: Option<usize>, particles: u64, extra: String) -> Report {
    let st = scene.stats();
    let fs = stats(&run.times);
    Report {
        name,
        steps: run.times.len(),
        p50: fs.p50_ms as f32,
        p99: fs.p99_ms as f32,
        max: fs.max_ms as f32,
        phases: phase_start.and_then(|s| phases(&run.times, &run.awake, s)),
        bodies: st.bodies,
        awake_peak: run.awake.iter().copied().max().unwrap_or(0),
        awake_end: st.bodies_awake,
        sleeping_end: st.bodies_sleeping,
        attached_end: st.leaves_attached,
        particles,
        hash: scene.state_hash(),
        extra: {
            let n = run.times.len().max(1) as f32;
            let p = run.phase_ms.map(|v| v / n);
            format!(
                "{extra} solver_mean_ms[broad={:.3} narrow={:.3} transient={:.3} solve={:.3} islands={:.3}]",
                p[0], p[1], p[2], p[3], p[4]
            )
        },
    }
}

fn trace_enabled() -> bool {
    std::env::args().any(|a| a == "--trace")
}

/// Per-step wall-clock times (ms) and awake body counts.
struct Run {
    times: Vec<f32>,
    awake: Vec<u32>,
    /// Summed rigid-solver phase times (broad, narrow, transient, solve, islands), ms.
    phase_ms: [f32; 5],
}

fn drive(
    scene: &mut ChaosScene,
    world: &mut ParryPhysicsWorld,
    steps: usize,
    mut hook: impl FnMut(usize, &mut ChaosScene, &mut ParryPhysicsWorld),
) -> Run {
    let mut run = Run { times: Vec::with_capacity(steps), awake: Vec::with_capacity(steps), phase_ms: [0.0; 5] };
    for i in 0..steps {
        hook(i, scene, world);
        let t = Instant::now();
        scene.step_fixed(world);
        world.step(scene.cfg.fixed_dt);
        run.times.push(t.elapsed().as_secs_f32() * 1000.0);
        run.awake.push(scene.stats().bodies_awake);
        if trace_enabled() && i % 60 == 59 {
            let (mut n, mut fast, mut vmax, mut wmax) = (0u32, 0u32, 0.0f32, 0.0f32);
            for (_, b) in scene.rigid.iter().filter(|(_, b)| !b.sleeping) {
                n += 1;
                let (v, w) = (b.lin_vel.length(), b.ang_vel.length());
                vmax = vmax.max(v);
                wmax = wmax.max(w);
                if v > scene.cfg.rigid.sleep_lin || w > scene.cfg.rigid.sleep_ang {
                    fast += 1;
                }
            }
            let st = scene.rigid.world.stats();
            println!(
                "  trace step {}: awake {n} above-sleep-threshold {fast} vmax {vmax:.2} wmax {wmax:.2} sleeping-islands {} step {:.2} ms",
                i + 1,
                st.islands_sleeping,
                run.times[i]
            );
        }
        for (acc, v) in run.phase_ms.iter_mut().zip(scene.rigid.world.stats().phase_ms) {
            *acc += v;
        }
    }
    run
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
    let run = drive(&mut scene, &mut world, steps, |i, s, _w| {
        if i == 10 {
            // Cut the wall through at 3 m over its full 24 m width (31 overlapping 0.7 m discs
            // from x = -12 to +12): everything above loses its connection to the ground.
            let d = s.destructible_mut(h).expect("wall");
            for k in 0..=30 {
                let x = -12.0 + k as f32 * 0.8;
                let spec = DamageSpec {
                    shape: DamageShape::Radial { center: [x, 3.0, 0.0], radius: 0.7 },
                    amount: 1.0e9,
                    falloff: Falloff::None,
                };
                d.apply_damage(&spec);
            }
        }
    });
    let extra = format!("pieces={pieces}");
    finish("wall10k", &scene, &run, Some(10), 0, extra)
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
    let run = drive(&mut scene, &mut world, steps, |i, s, _w| {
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
    finish("building2k", &scene, &run, Some(10), 0, format!("pieces={pieces}"))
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
    let run = drive(&mut scene, &mut world, steps, |_, _, _| {});
    finish("debris1k", &scene, &run, None, 0, format!("spawned={count}"))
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
    let run = drive(&mut scene, &mut world, steps, |_, _, _| {});
    let c = scene.cloth(h).expect("cloth");
    let center = Vec3::new(0.0, 0.8, 0.0);
    let min_gap = c.positions().iter().map(|p| p.distance(center) - 0.6).fold(f32::MAX, f32::min);
    let extra = format!(
        "particles={} min_gap_to_sphere_m={:.4} max_stretch={:.3} max_speed={:.2}",
        c.particle_count(), min_gap, c.stats().max_stretch_ratio, c.stats().max_speed
    );
    finish("cloth100", &scene, &run, None, 0, extra)
}

fn stack10(steps: usize) -> Report {
    let mut world = ground();
    // Keep the sleeping stack (debris is normally removed after sleeping for a while).
    let rigid = debris::RigidConfig { remove_after_sleep: f32::INFINITY, ..Default::default() };
    let mut scene = ChaosScene::new(ChaosConfig { rigid, ..Default::default() });
    let mut hs = Vec::new();
    for i in 0..10 {
        let y = 0.25 + i as f32 * 0.5;
        hs.push(
            scene
                .spawn_debris_box(Vec3::new(0.0, y, 0.0), Quat::IDENTITY, Vec3::splat(0.25), MaterialPreset::Concrete, Vec3::ZERO)
                .expect("box"),
        );
    }
    let run = drive(&mut scene, &mut world, steps, |_, _, _| {});
    let top = scene.rigid.get(hs[9]).expect("top").pos;
    let drift = (top.x * top.x + top.z * top.z).sqrt();
    let extra = format!("top_height_m={:.3} (ideal 4.750) top_lateral_drift_m={:.4}", top.y, drift);
    finish("stack10", &scene, &run, None, 0, extra)
}

fn print_report(r: &Report) {
    let phases = match r.phases {
        Some((c, cn, s, sn)) => format!(" collapse_p99={c:.3} ({cn} steps) settled_p99={s:.3} ({sn} steps)"),
        None => String::new(),
    };
    println!(
        "{:<11} steps={:<5} step_ms p50={:>7.3} p99={:>7.3} max={:>7.3}{} | bodies={} awake_peak={} awake_end={} asleep_end={} attached_end={} particles={} | hash={:016x} {}",
        r.name, r.steps, r.p50, r.p99, r.max, phases, r.bodies, r.awake_peak, r.awake_end, r.sleeping_end, r.attached_end, r.particles, r.hash, r.extra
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
            "--trace" => {}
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
    let want = |n: &str| scenario == "all" || scenario == n;
    type Scenario = fn(usize) -> Report;
    let all: [(&str, Scenario); 5] =
        [("wall10k", wall10k), ("building2k", building2k), ("cloth100", cloth100), ("stack10", stack10), ("debris1k", debris1k)];
    if !all.iter().any(|(n, _)| want(n)) {
        eprintln!("no scenario matched '{scenario}'");
        std::process::exit(2);
    }
    println!("chaos_benchmark (fixed dt = 1/60 s, deterministic; times are wall-clock per step incl. world step)");
    match cpu_load_percent() {
        Some(p) => println!("system CPU load before the run: {p:.0}% (other processes compete for the CPU above ~10%)"),
        None => println!("system CPU load before the run: unknown"),
    }
    let mut failed = false;
    for (name, run) in all {
        if !want(name) {
            continue;
        }
        let r = run(steps);
        print_report(&r);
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
