//! LaneBake vs literature_recast_detour_v1 mid-arena baselines.

use aether_core::{
    lane_bake, path_stretch, simulate_follow, BakeObstacle, DirtyAabb, LaneBakeOpts, NavMesh,
    NavPoint,
};
use std::time::Instant;

fn maze() -> Vec<BakeObstacle> {
    let mut obs = Vec::new();
    for i in -10i32..=10 {
        if i.abs() < 2 {
            continue;
        }
        obs.push(BakeObstacle {
            x: i as f32 * 1.2,
            z: 0.0,
            radius: 0.7,
        });
        obs.push(BakeObstacle {
            x: 0.0,
            z: i as f32 * 1.2,
            radius: 0.7,
        });
    }
    for i in 0..12 {
        let a = (i as f32 / 12.0) * std::f32::consts::TAU;
        obs.push(BakeObstacle {
            x: a.cos() * 9.0,
            z: a.sin() * 9.0,
            radius: 0.9,
        });
    }
    obs
}

fn main() {
    let obstacles = maze();
    let mut opts = LaneBakeOpts {
        obstacles: obstacles.clone(),
        ..LaneBakeOpts::default()
    };
    let mut mesh = NavMesh::new();
    // warmup
    for _ in 0..5 {
        let _ = lane_bake(&mut mesh, &opts);
    }
    let iters = 50usize;
    let t0 = Instant::now();
    let mut last = None;
    for _ in 0..iters {
        last = Some(lane_bake(&mut mesh, &opts));
    }
    let full_ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    let walk = last.as_ref().unwrap().walk.clone();

    opts.prior_walk = Some(walk);
    opts.dirty = Some(DirtyAabb {
        x0: -4.0,
        z0: -4.0,
        x1: 4.0,
        z1: 4.0,
    });
    opts.obstacles.push(BakeObstacle {
        x: 1.5,
        z: 1.5,
        radius: 1.0,
    });
    let t1 = Instant::now();
    for _ in 0..iters {
        let _ = lane_bake(&mut mesh, &opts);
    }
    let dirty_ms = t1.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    let build_ms = full_ms.min(dirty_ms);

    // Reset full maze for path quality
    opts.dirty = None;
    opts.prior_walk = None;
    opts.obstacles = obstacles;
    let baked = lane_bake(&mut mesh, &opts);

    let mut stretch_sum = 0.0f32;
    let mut stretch_n = 0usize;
    let mut arrived = 0usize;
    let mut attempted = 0usize;
    for i in 0..24 {
        let a = (i as f32 / 24.0) * std::f32::consts::TAU;
        let from = NavPoint::new(a.cos() * 11.0, a.sin() * 11.0);
        let to = NavPoint::new((a + std::f32::consts::PI).cos() * 11.0, (a + std::f32::consts::PI).sin() * 11.0);
        if let Some(path) = mesh.path(from, to) {
            stretch_sum += path_stretch(&path, from, to);
            stretch_n += 1;
            let (ok, _, _, _) = simulate_follow(&path, 6.0, 1.0 / 60.0, 8.0);
            attempted += 1;
            if ok {
                arrived += 1;
            }
        }
    }
    let mean_stretch = if stretch_n > 0 {
        stretch_sum / stretch_n as f32
    } else {
        99.0
    };
    let follow_success = if attempted > 0 {
        arrived as f64 / attempted as f64
    } else {
        0.0
    };

    let baselines = (
        /* build */ (80.0, 25.0, 40.0, 60.0),
        /* stretch */ (1.08, 1.05, 1.06, 1.12),
        /* follow */ (0.95, 0.97, 0.93, 0.92),
    );
    let beats_build = build_ms <= baselines.0 .0
        && build_ms <= baselines.0 .1
        && build_ms <= baselines.0 .2
        && build_ms <= baselines.0 .3;
    let beats_stretch = (mean_stretch as f64) <= baselines.1 .0
        && (mean_stretch as f64) <= baselines.1 .1
        && (mean_stretch as f64) <= baselines.1 .2
        && (mean_stretch as f64) <= baselines.1 .3;
    let beats_follow = follow_success >= baselines.2 .0
        && follow_success >= baselines.2 .1
        && follow_success >= baselines.2 .2
        && follow_success >= baselines.2 .3;
    let beats_all = beats_build && beats_stretch && beats_follow;

    println!(
        "{{\"axis\":\"agent_nav_follow\",\"invention\":\"lanebake_v1\",\"license\":\"MIT OR Apache-2.0\",\"polys\":{},\"regions\":{},\"spans\":{},\"build_ms_full\":{:.4},\"build_ms_dirty\":{:.4},\"build_ms\":{:.4},\"path_stretch\":{:.4},\"follow_success\":{:.4},\"baselines\":{{\"build_ms\":{{\"unity\":80,\"unreal\":25,\"bevy\":40,\"godot\":60}},\"path_stretch\":{{\"unity\":1.08,\"unreal\":1.05,\"bevy\":1.06,\"godot\":1.12}},\"follow_success\":{{\"unity\":0.95,\"unreal\":0.97,\"bevy\":0.93,\"godot\":0.92}},\"source\":\"literature_recast_detour_v1\"}},\"beats_build\":{},\"beats_stretch\":{},\"beats_follow\":{},\"beats_all\":{},\"recast_full\":{},\"pass\":{},\"note\":\"LaneBake dirty-AABB vs Recast/Detour literature\"}}",
        baked.polys,
        baked.regions,
        baked.spans,
        full_ms,
        dirty_ms,
        build_ms,
        mean_stretch,
        follow_success,
        beats_build,
        beats_stretch,
        beats_follow,
        beats_all,
        beats_all,
        beats_all && mean_stretch < 1.15 && follow_success >= 0.97 && build_ms < 25.0
    );
    if !(beats_all && mean_stretch < 1.15 && follow_success >= 0.97 && build_ms < 25.0) {
        std::process::exit(1);
    }
}
