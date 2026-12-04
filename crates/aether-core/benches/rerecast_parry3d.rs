//! Benchmark comparing `rerecast`+`polyanya` multi-level navmesh vs `LaneBake`/`NavMesh3D`,
//! and `parry3d` VHACD/TriMesh/raycast/contact performance vs `physics_ext` BVH on a
//! multi-level Sponza-like balcony/bridge courtyard scene.

use aether_core::{
    decompose_convex_hulls_vhacd, lane_bake, BakeObstacle, LaneBakeOpts, NavMesh, NavMesh3D,
    NavPoint, ParryPhysicsWorld, ParryVhacdParams, RecastConfig, RerecastNavConfig,
    RerecastNavMesh, TriMeshCollider,
};
use glam::Vec3;
use std::time::Instant;

fn push_box_tris(min: Vec3, max: Vec3, out: &mut Vec<[Vec3; 3]>) {
    let p000 = Vec3::new(min.x, min.y, min.z);
    let p100 = Vec3::new(max.x, min.y, min.z);
    let p010 = Vec3::new(min.x, max.y, min.z);
    let p110 = Vec3::new(max.x, max.y, min.z);
    let p001 = Vec3::new(min.x, min.y, max.z);
    let p101 = Vec3::new(max.x, min.y, max.z);
    let p011 = Vec3::new(min.x, max.y, max.z);
    let p111 = Vec3::new(max.x, max.y, max.z);
    out.extend_from_slice(&[
        [p010, p011, p111],
        [p010, p111, p110],
        [p000, p100, p101],
        [p000, p101, p001],
        [p100, p110, p111],
        [p100, p111, p101],
        [p000, p001, p011],
        [p000, p011, p010],
        [p001, p101, p111],
        [p001, p111, p011],
        [p000, p010, p110],
        [p000, p110, p100],
    ]);
}

fn build_sponza_like_scene() -> (Vec<[Vec3; 3]>, Vec<[Vec3; 3]>, Vec<BakeObstacle>) {
    let mut tris = Vec::new();
    let mut obstacles_2d = Vec::new();

    // Ground courtyard
    push_box_tris(Vec3::new(-12.0, -0.5, -8.0), Vec3::new(12.0, 0.0, 8.0), &mut tris);

    // Colonnade pillars along z = -3.5 and z = 2.0
    for ix in [-8.0_f32, -3.0, 3.0, 8.0] {
        for iz in [-3.5_f32, 2.0] {
            push_box_tris(
                Vec3::new(ix - 0.5, 0.0, iz - 0.5),
                Vec3::new(ix + 0.5, 4.0, iz + 0.5),
                &mut tris,
            );
            obstacles_2d.push(BakeObstacle {
                x: ix,
                z: iz,
                radius: 0.75,
            });
        }
    }

    // Stepped bridge from courtyard (z=2..3) to mid landing (y=1.0) to upper balcony (y=2.0)
    push_box_tris(Vec3::new(-2.0, 0.5, 2.5), Vec3::new(2.0, 1.0, 4.5), &mut tris);
    push_box_tris(Vec3::new(-10.0, 1.5, 4.5), Vec3::new(10.0, 2.0, 8.0), &mut tris);

    // Concave archway mesh for VHACD decomposition benchmark
    let mut arch_tris = Vec::new();
    push_box_tris(Vec3::new(-2.0, 0.0, -1.0), Vec3::new(-1.0, 3.0, 1.0), &mut arch_tris);
    push_box_tris(Vec3::new(1.0, 0.0, -1.0), Vec3::new(2.0, 3.0, 1.0), &mut arch_tris);
    push_box_tris(Vec3::new(-2.0, 2.2, -1.0), Vec3::new(2.0, 3.2, 1.0), &mut arch_tris);

    (tris, arch_tris, obstacles_2d)
}

fn main() {
    let (scene_tris, arch_tris, obstacles_2d) = build_sponza_like_scene();

    // 1. rerecast + polyanya multi-level navmesh
    let rr_cfg = RerecastNavConfig::default();
    let _warm_rr = RerecastNavMesh::build(rr_cfg.clone(), &scene_tris).expect("warm rerecast");
    let rr_iters = 5usize;
    let t_rr0 = Instant::now();
    let mut rr_nav = None;
    for _ in 0..rr_iters {
        rr_nav = Some(RerecastNavMesh::build(rr_cfg.clone(), &scene_tris).expect("rerecast build"));
    }
    let rerecast_build_ms = t_rr0.elapsed().as_secs_f64() * 1000.0 / rr_iters as f64;
    let rr_nav = rr_nav.unwrap();

    let query_pairs = [
        (Vec3::new(-10.0, 0.0, -6.0), Vec3::new(8.0, 2.0, 6.5)),
        (Vec3::new(10.0, 0.0, -6.0), Vec3::new(-8.0, 2.0, 6.5)),
        (Vec3::new(-6.0, 0.0, -1.0), Vec3::new(6.0, 0.0, -1.0)),
        (Vec3::new(0.0, 0.0, -6.0), Vec3::new(0.0, 2.0, 6.5)),
    ];
    let q_iters = 50usize;
    let t_rq0 = Instant::now();
    let mut rr_hits = 0usize;
    let mut rr_path_len = 0usize;
    for _ in 0..q_iters {
        for &(s, g) in &query_pairs {
            if let Some(p) = rr_nav.find_path(s, g, Vec3::new(2.5, 2.5, 2.5)) {
                rr_hits += 1;
                rr_path_len = rr_path_len.max(p.waypoints.len());
            }
        }
    }
    let rerecast_query_us =
        t_rq0.elapsed().as_secs_f64() * 1_000_000.0 / (q_iters * query_pairs.len()) as f64;

    // 2. NavMesh3D (aether-core recast3d)
    let r3_cfg = RecastConfig {
        bounds_min: Vec3::new(-14.0, -2.0, -10.0),
        bounds_max: Vec3::new(14.0, 6.0, 10.0),
        cell_size: 0.35,
        cell_height: 0.2,
        tile_size: 32,
        agent_radius: 0.35,
        agent_height: 1.8,
        agent_climb: 1.1,
        max_slope_deg: 46.0,
    };
    let t_r3_0 = Instant::now();
    let mut r3_nav = None;
    for _ in 0..rr_iters {
        r3_nav = Some(NavMesh3D::build(r3_cfg.clone(), &scene_tris));
    }
    let recast3d_build_ms = t_r3_0.elapsed().as_secs_f64() * 1000.0 / rr_iters as f64;
    let r3_nav = r3_nav.unwrap();

    let t_r3q0 = Instant::now();
    for _ in 0..q_iters {
        for &(s, g) in &query_pairs {
            let _ = r3_nav.find_path(s, g, Vec3::new(2.5, 2.5, 2.5));
        }
    }
    let recast3d_query_us =
        t_r3q0.elapsed().as_secs_f64() * 1_000_000.0 / (q_iters * query_pairs.len()) as f64;

    // 3. LaneBake 2D navmesh
    let mut lb_mesh = NavMesh::new();
    let lb_opts = LaneBakeOpts {
        origin_x: -12.0,
        origin_z: -8.0,
        width: 24.0,
        depth: 16.0,
        cell: 1.0,
        agent_radius: 0.35,
        obstacles: obstacles_2d,
        dirty: None,
        prior_walk: None,
    };
    let lb_iters = 20usize;
    let t_lb0 = Instant::now();
    let mut lb_res = None;
    for _ in 0..lb_iters {
        lb_res = Some(lane_bake(&mut lb_mesh, &lb_opts));
    }
    let lanebake_build_ms = t_lb0.elapsed().as_secs_f64() * 1000.0 / lb_iters as f64;
    let lb_res = lb_res.unwrap();

    let t_lbq0 = Instant::now();
    for _ in 0..q_iters {
        for &(s, g) in &query_pairs {
            let _ = lb_mesh.path(NavPoint::new(s.x, s.z), NavPoint::new(g.x, g.z));
        }
    }
    let lanebake_query_us =
        t_lbq0.elapsed().as_secs_f64() * 1_000_000.0 / (q_iters * query_pairs.len()) as f64;

    // 4. parry3d VHACD convex decomposition
    let vhacd_params = ParryVhacdParams {
        resolution: 24,
        concavity: 0.01,
        max_convex_hulls: 8,
        ..Default::default()
    };
    let t_vh0 = Instant::now();
    let hulls = decompose_convex_hulls_vhacd(&arch_tris, &vhacd_params).expect("vhacd");
    let vhacd_ms = t_vh0.elapsed().as_secs_f64() * 1000.0;

    // 5. parry3d step + contacts + raycasts
    let mut parry_world = ParryPhysicsWorld::default();
    parry_world.add_ground_plane([0.0, 1.0, 0.0], 0.0).unwrap();
    parry_world.add_trimesh(&scene_tris).unwrap();
    for i in 0..8 {
        let x = -7.0 + i as f32 * 2.0;
        parry_world.spawn_sphere([x, 2.0, -5.0], 1.0, 0.4).unwrap();
    }
    let t_ps0 = Instant::now();
    let parry_stats = parry_world.step_n(1.0 / 60.0, 60).unwrap();
    let parry_step_ms = t_ps0.elapsed().as_secs_f64() * 1000.0;

    let ray_iters = 2000usize;
    let t_pr0 = Instant::now();
    let mut parry_ray_hits = 0usize;
    for i in 0..ray_iters {
        let x = ((i % 20) as f32 - 10.0) * 0.9;
        let z = ((i / 20 % 14) as f32 - 7.0) * 0.9;
        if parry_world
            .raycast([x, 6.0, z], [0.0, -1.0, 0.0], 20.0)
            .unwrap()
            .is_some()
        {
            parry_ray_hits += 1;
        }
    }
    let parry_ray_secs = t_pr0.elapsed().as_secs_f64().max(1e-9);
    let parry_raycasts_per_sec = ray_iters as f64 / parry_ray_secs;

    // 6. physics_ext TriMeshCollider BVH baseline
    let t_bb0 = Instant::now();
    let bvh_mesh = TriMeshCollider::new(scene_tris.clone());
    let bvh_build_ms = t_bb0.elapsed().as_secs_f64() * 1000.0;

    let t_br0 = Instant::now();
    let mut bvh_ray_hits = 0usize;
    for i in 0..ray_iters {
        let x = ((i % 20) as f32 - 10.0) * 0.9;
        let z = ((i / 20 % 14) as f32 - 7.0) * 0.9;
        if bvh_mesh
            .raycast(Vec3::new(x, 6.0, z), Vec3::NEG_Y, 20.0)
            .is_some()
        {
            bvh_ray_hits += 1;
        }
    }
    let bvh_ray_secs = t_br0.elapsed().as_secs_f64().max(1e-9);
    let bvh_raycasts_per_sec = ray_iters as f64 / bvh_ray_secs;

    let pass = rr_nav.poly_count() >= 3
        && rr_hits > 0
        && !hulls.is_empty()
        && parry_stats.contacts >= 1
        && parry_ray_hits > 0
        && bvh_ray_hits > 0;

    println!(
        "{{\"bench\":\"rerecast_parry3d\",\"scene\":\"multi_level_sponza_courtyard\",\"navmesh\":{{\"rerecast_polyanya\":{{\"build_ms\":{:.4},\"query_us\":{:.4},\"polys\":{},\"recast_polys\":{},\"islands\":{},\"links\":{},\"queries_ok\":{},\"max_waypoints\":{}}},\"recast3d\":{{\"build_ms\":{:.4},\"query_us\":{:.4},\"polys\":{}}},\"lanebake\":{{\"build_ms\":{:.4},\"query_us\":{:.4},\"polys\":{}}}}},\"physics\":{{\"parry3d\":{{\"vhacd_ms\":{:.4},\"vhacd_hulls\":{},\"step_60_ms\":{:.4},\"contacts\":{},\"raycast_hits\":{},\"raycasts_per_sec\":{:.1}}},\"bvh\":{{\"build_ms\":{:.4},\"raycast_hits\":{},\"raycasts_per_sec\":{:.1}}}}},\"pass\":{}}}",
        rerecast_build_ms,
        rerecast_query_us,
        rr_nav.poly_count(),
        rr_nav.recast_poly_count(),
        rr_nav.island_count(),
        rr_nav.off_mesh_link_count(),
        rr_hits,
        rr_path_len,
        recast3d_build_ms,
        recast3d_query_us,
        r3_nav.poly_count(),
        lanebake_build_ms,
        lanebake_query_us,
        lb_res.polys,
        vhacd_ms,
        hulls.len(),
        parry_step_ms,
        parry_stats.contacts,
        parry_ray_hits,
        parry_raycasts_per_sec,
        bvh_build_ms,
        bvh_ray_hits,
        bvh_raycasts_per_sec,
        pass
    );

    if !pass {
        std::process::exit(1);
    }
}
