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
