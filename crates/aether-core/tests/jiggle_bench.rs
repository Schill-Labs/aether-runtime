//! Cost of jiggle for a crowd: 1,000 characters, each with one six-bone chain, stepped once per
//! frame the way the animation runtime steps actors (a parallel iterator over the characters).
//!
//! Reproduce (prints sequential and parallel numbers; the frame budget for the whole crowd is
//! 1.0 ms):
//!
//! ```text
//! cargo test --offline --locked -p aether-core --test jiggle_bench \
//!     --config "profile.test.package.aether-core.opt-level=3" -- --ignored --nocapture
//! ```

use aether_core::animation::{Joint, JointPose, Skeleton};
use aether_core::jiggle_runtime::{JiggleActor, JiggleComponent, JiggleRig};
use glam::{Mat4, Quat, Vec3};
use rayon::prelude::*;
use std::time::Instant;

const CHARACTERS: usize = 1000;
const BONES: usize = 6;
const WARMUP: usize = 60;
const FRAMES: usize = 240;
const DT: f32 = 1.0 / 60.0;
/// Characters per parallel task: large enough that scheduling is a small part of the work.
const CHUNK: usize = 32;

fn skeleton() -> Skeleton {
    let joints = (0..BONES)
        .map(|i| Joint {
            name: format!("b{i}"),
            parent: if i == 0 { None } else { Some(i - 1) },
            rest_translation: if i == 0 { Vec3::new(0.0, 1.5, 0.0) } else { Vec3::new(0.0, -0.1, 0.0) },
            rest_rotation: Quat::IDENTITY,
            rest_scale: Vec3::ONE,
        })
        .collect();
    let mut s = Skeleton { joints, inverse_bind_matrices: Vec::new() };
    let w = s.compute_world_matrices(&s.rest_poses());
    s.inverse_bind_matrices = w.iter().map(Mat4::inverse).collect();
    s
}

struct Character {
    rig: JiggleRig,
    poses: Vec<JointPose>,
    phase: f32,
}

fn crowd() -> Vec<Character> {
    let skel = skeleton();
    let doc = r#"{"schema":"aether.jiggle.v1","wind":[1.0,0,0.5],"wind_variation":0.3,"chains":[{"name":"tail","preset":"hair","bones":[0,1,2,3,4,5],"lod_distance":1000.0}]}"#;
    let comp = JiggleComponent { document: Some(doc.to_string()), ..JiggleComponent::default() };
    (0..CHARACTERS)
        .map(|i| Character {
            rig: JiggleRig::from_component(&comp, &skel, &|_| None).expect("rig"),
            poses: skel.rest_poses(),
            phase: i as f32 * 0.37,
        })
        .collect()
}

fn step(c: &mut Character, frame: usize) {
    let t = frame as f32 * DT + c.phase;
    let actor = JiggleActor { position: Vec3::new(t.sin() * 2.0, 0.0, t.cos() * 2.0), rotation: Quat::from_rotation_y(t) };
    c.rig.env.viewer_distance = 10.0;
    c.rig.apply_joint_poses(&mut c.poses, actor, DT);
}

/// (mean, median, 95th percentile, max) in milliseconds.
fn stats(mut ms: Vec<f64>) -> (f64, f64, f64, f64) {
    ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    (mean, ms[ms.len() / 2], ms[ms.len() * 95 / 100], *ms.last().unwrap())
}

/// Same work, same results, with and without the parallel iterator.
#[test]
#[ignore = "benchmark: run with --ignored --nocapture"]
fn thousand_characters_one_six_bone_chain_each() {
    let mut seq = crowd();
    let mut par = crowd();
    for f in 0..WARMUP {
        seq.iter_mut().for_each(|c| step(c, f));
        par.par_chunks_mut(CHUNK).for_each(|cs| cs.iter_mut().for_each(|c| step(c, f)));
    }
    let mut seq_ms = Vec::new();
    let mut par_ms = Vec::new();
    for f in WARMUP..WARMUP + FRAMES {
        let t = Instant::now();
        seq.iter_mut().for_each(|c| step(c, f));
        seq_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        let t = Instant::now();
        par.par_chunks_mut(CHUNK).for_each(|cs| cs.iter_mut().for_each(|c| step(c, f)));
        par_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let same = seq.iter().zip(&par).all(|(a, b)| a.rig.state_hash() == b.rig.state_hash());
    let (sm, smed, s95, smax) = stats(seq_ms);
    let (pm, pmed, p95, pmax) = stats(par_ms);
    println!(
        "jiggle crowd: {CHARACTERS} characters x 1 chain x {BONES} bones, {FRAMES} frames, {} threads\n  sequential: mean {sm:.3} ms  median {smed:.3} ms  p95 {s95:.3} ms  max {smax:.3} ms\n  parallel:   mean {pm:.3} ms  median {pmed:.3} ms  p95 {p95:.3} ms  max {pmax:.3} ms\n  identical results: {same}",
        rayon::current_num_threads()
    );
    assert!(same, "parallel stepping must give the same state as sequential");
    assert!(pmed < 1.0, "parallel median {pmed:.3} ms is over the 1.0 ms budget");
}
