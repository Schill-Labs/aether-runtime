//! Acceptance tests for the rigid solver. Every scenario runs three times and must produce
//! the same state hash each time.

use super::*;
use glam::{Quat, Vec3};

const DT: f32 = 1.0 / 60.0;

fn run(w: &mut RigidWorld, steps: usize) {
    for _ in 0..steps {
        w.step(DT);
    }
}

/// Run `f` three times and require an identical hash; returns the first run's result.
fn deterministic<T>(f: impl Fn() -> (u64, T)) -> T {
    let (h1, r1) = f();
    let (h2, _) = f();
    let (h3, _) = f();
    assert_eq!(h1, h2, "run 2 diverged");
    assert_eq!(h1, h3, "run 3 diverged");
    r1
}

#[test]
fn free_fall_matches_analytic() {
    let mut w = RigidWorld::new(4, SolverConfig::default());
    let h = w.add_body(&BodyDesc::dynamic_sphere(Vec3::new(0.0, 100.0, 0.0), 0.5)).unwrap();
    run(&mut w, 60);
    let y = w.position(h).unwrap().y;
    let ideal = 100.0 - 0.5 * 9.81;
    // Symplectic Euler with 240 substeps/s: error is ~g*t*h/2.
    assert!((y - ideal).abs() < 0.03, "y {y} ideal {ideal}");
}

#[test]
fn spinning_asymmetric_body_keeps_bounded_energy() {
    let e = deterministic(|| {
        let cfg = SolverConfig { gravity: Vec3::ZERO, ..Default::default() };
        let mut w = RigidWorld::new(4, cfg);
        let h = w
            .add_body(&BodyDesc {
                shape: Shape::Box { half: Vec3::new(0.6, 0.2, 0.05) },
                // Spin near the unstable intermediate axis (Dzhanibekov effect).
                angular_velocity: Vec3::new(0.05, 8.0, 0.05),
                ..BodyDesc::dynamic_box(Vec3::ZERO, Vec3::ONE)
            })
            .unwrap();
        let i = w.index_of(h).unwrap();
        let e0 = w.bodies.kinetic_energy(i);
        let mut max_ratio: f32 = 0.0;
        for _ in 0..1200 {
            w.step(DT);
            max_ratio = max_ratio.max(w.bodies.kinetic_energy(i) / e0);
        }
        let end = w.bodies.kinetic_energy(i) / e0;
        (w.state_hash(), (max_ratio, end))
    });
    let (max_ratio, end) = e;
    assert!(max_ratio <= 1.0 + 1.0e-3, "energy grew: {max_ratio}");
    assert!(end > 0.5, "energy collapsed: {end}");
}

fn ground(cap: usize) -> RigidWorld {
    let mut w = RigidWorld::new(cap, SolverConfig::default());
    w.add_body(&BodyDesc::ground_plane(Vec3::Y, 0.0)).unwrap();
    w
}

fn cube(p: Vec3, half: f32) -> BodyDesc {
    BodyDesc { mass: MassSpec::Density(500.0), ..BodyDesc::dynamic_box(p, Vec3::splat(half)) }
}

/// Stack `n` 0.5 m cubes; returns (hash, positions) after `steps`.
fn stack(n: usize, steps: usize) -> (u64, Vec<Vec3>) {
    let mut w = ground(n + 2);
    let hs: Vec<_> = (0..n).map(|i| w.add_body(&cube(Vec3::new(0.0, 0.25 + i as f32 * 0.5, 0.0), 0.25)).unwrap()).collect();
    run(&mut w, steps);
    let ps = hs.iter().map(|h| w.position(*h).unwrap()).collect();
    (w.state_hash(), ps)
}

#[test]
fn stack_of_10_boxes_stands_10_seconds() {
    let ps = deterministic(|| {
        let (h, ps) = stack(10, 600);
        (h, ps)
    });
    let top = ps[9];
    let ideal = 4.75;
    let lateral = Vec3::new(top.x, 0.0, top.z).length();
    assert!((top.y - ideal).abs() < 0.01, "top box at {top:?}, ideal y {ideal}");
    assert!(lateral < 0.01, "top box drifted {lateral} m");
}

#[test]
fn stack_of_30_boxes_stands() {
    let ps = deterministic(|| stack(30, 600));
    let top = ps[29];
    let ideal = 0.25 + 29.0 * 0.5;
    let lateral = Vec3::new(top.x, 0.0, top.z).length();
    assert!((top.y - ideal).abs() < 0.05, "top box at {top:?}, ideal y {ideal}");
    assert!(lateral < 0.02, "top box drifted {lateral} m");
}

#[test]
fn pyramid_of_210_boxes_is_stable() {
    let (moved, asleep) = deterministic(|| {
        let mut w = ground(256);
        let base = 20;
        let mut hs = Vec::new();
        let mut start = Vec::new();
        for row in 0..base {
            let count = base - row;
            for k in 0..count {
                let x = (k as f32 - (count as f32 - 1.0) * 0.5) * 0.51;
                let p = Vec3::new(x, 0.25 + row as f32 * 0.5, 0.0);
                hs.push(w.add_body(&cube(p, 0.25)).unwrap());
                start.push(p);
            }
        }
        assert_eq!(hs.len(), 210);
        run(&mut w, 600);
        let moved = hs.iter().zip(&start).map(|(h, s)| w.position(*h).unwrap().distance(*s)).fold(0.0f32, f32::max);
        let asleep = hs.iter().filter(|h| w.is_sleeping(**h).unwrap()).count();
        (w.state_hash(), (moved, asleep))
    });
    assert!(moved < 0.05, "a pyramid box moved {moved} m");
    assert_eq!(asleep, 210, "the settled pyramid should sleep");
}

fn incline(mu: f32) -> (u64, f32) {
    let angle = 30f32.to_radians();
    let mut w = RigidWorld::new(4, SolverConfig::default());
    let q = Quat::from_rotation_z(angle);
    w.add_body(&BodyDesc { friction: mu, ..BodyDesc::static_box(Vec3::ZERO, q, Vec3::new(10.0, 0.5, 2.0)) }).unwrap();
    // Box resting on the slope surface near the top.
    let n = q * Vec3::Y;
    let along = q * Vec3::X;
    let p = n * 0.75 + along * 6.0;
    let h = w
        .add_body(&BodyDesc { rotation: q, friction: mu, ..cube(p, 0.25) })
        .unwrap();
    run(&mut w, 120);
    let d = w.position(h).unwrap().distance(p);
    (w.state_hash(), d)
}

#[test]
fn box_holds_on_30_degree_incline_with_friction_07_and_slides_with_03() {
    let held = deterministic(|| incline(0.7));
    assert!(held < 0.02, "box crept {held} m with mu 0.7");
    let slid = deterministic(|| incline(0.3));
    // a = g (sin 30 - 0.3 cos 30) = 2.36 m/s^2 -> 4.7 m in 2 s.
    assert!(slid > 3.5 && slid < 5.5, "box slid {slid} m with mu 0.3 (expected ~4.7)");
}

#[test]
fn pile_of_1000_bodies_settles_and_sleeps() {
    let (asleep, lowest, n) = deterministic(|| {
        let mut w = ground(1100);
        for (c, h) in [
            (Vec3::new(4.2, 2.0, 0.0), Vec3::new(0.2, 2.0, 4.4)),
            (Vec3::new(-4.2, 2.0, 0.0), Vec3::new(0.2, 2.0, 4.4)),
            (Vec3::new(0.0, 2.0, 4.2), Vec3::new(4.4, 2.0, 0.2)),
            (Vec3::new(0.0, 2.0, -4.2), Vec3::new(4.4, 2.0, 0.2)),
        ] {
            w.add_body(&BodyDesc::static_box(c, Quat::IDENTITY, h)).unwrap();
        }
        let mut rng = crate::chaos::pool::Rng::new(7);
        let mut hs = Vec::new();
        for i in 0..1000 {
            let p = Vec3::new(rng.range(-3.5, 3.5), 0.5 + i as f32 * 0.02, rng.range(-3.5, 3.5));
            let d = if i % 3 == 0 {
                BodyDesc { mass: MassSpec::Density(500.0), ..BodyDesc::dynamic_sphere(p, rng.range(0.08, 0.18)) }
            } else {
                let half = Vec3::new(rng.range(0.06, 0.18), rng.range(0.05, 0.15), rng.range(0.06, 0.18));
                let q = Quat::from_euler(glam::EulerRot::XYZ, rng.range(0.0, 3.0), rng.range(0.0, 3.0), rng.range(0.0, 3.0));
                BodyDesc { rotation: q, mass: MassSpec::Density(500.0), ..BodyDesc::dynamic_box(p, half) }
            };
            hs.push(w.add_body(&d).unwrap());
        }
        run(&mut w, 900);
        let asleep = hs.iter().filter(|h| w.is_sleeping(**h).unwrap()).count();
        let lowest = hs.iter().map(|h| w.position(*h).unwrap().y).fold(f32::MAX, f32::min);
        (w.state_hash(), (asleep, lowest, hs.len()))
    });
    assert!(lowest > 0.0, "a body fell through the floor: y {lowest}");
    assert!(asleep as f32 >= n as f32 * 0.98, "only {asleep} of {n} asleep after 15 s");
}

#[test]
fn restless_body_does_not_keep_a_large_pile_awake_and_a_new_touch_wakes_it() {
    let (asleep, restless_awake, woke) = deterministic(|| {
        let mut w = ground(128);
        // 10 x 10 cubes side by side: one island of 100 touching bodies.
        let hs: Vec<_> = (0..100)
            .map(|k| w.add_body(&cube(Vec3::new((k % 10) as f32 * 0.5, 0.25, (k / 10) as f32 * 0.5), 0.25)).unwrap())
            .collect();
        let restless = hs[0];
        for _ in 0..180 {
            // Keep one corner cube turning slowly: above the sleep speed, below the wake speed.
            w.set_velocity(restless, Vec3::ZERO, Vec3::new(0.0, 0.2, 0.0));
            w.step(DT);
        }
        let asleep = hs.iter().filter(|h| w.is_sleeping(**h).unwrap()).count();
        let restless_awake = !w.is_sleeping(restless).unwrap();
        // A box dropped onto the sleeping part wakes it.
        w.add_body(&cube(Vec3::new(2.5, 1.0, 2.5), 0.25)).unwrap();
        run(&mut w, 30);
        let woke = !w.is_sleeping(hs[55]).unwrap();
        (w.state_hash(), (asleep, restless_awake, woke))
    });
    assert!(asleep >= 98, "only {asleep} of 100 asleep with one restless body");
    assert!(restless_awake, "the restless body itself must stay awake");
    assert!(woke, "a new touch must wake the sleeping pile");
}
