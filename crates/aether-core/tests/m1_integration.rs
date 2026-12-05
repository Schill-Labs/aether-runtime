//! M1 Cross-Module Integration Suite (`crates/aether-core/tests/m1_integration.rs`).
//! Exercises end-to-end integration across:
//! 1. `UnifiedScene` transactions / undo-redo / `.aether` text round-trip + `AnimEditorState::evaluate_gpu_pose` -> `SkeletonPoseRef`
//! 2. `PhysicsWorld` + `TriMeshCollider` BVH + swept-capsule `CharacterController` + `RagdollRig`
//! 3. `NavMesh3D` multi-layer + dynamic carving + `HumanAutonomySystem::step_unified`
//! 4. `AudioEngine` + `AcousticWorld` ray-traced against `PhysicsWorld` / `TriMeshCollider` + `AudioOutputDevice`
//! 5. `LogicGraph` <-> script AST <-> `ScriptVm` + `<100 ms` hot-reload
//! 6. ETAS v12 `EtasServer` + `EtasClient` `127.0.0.1:0` UDP loopback + prediction/reconcile + lag-comp rewind

use aether_core::etas_net::{
    EtasClient, EtasClientConfig, EtasServer, EtasServerConfig, UdpTransport,
};
use aether_core::net_crypto::random_bytes_32;
use aether_core::net_replication::{PlayerInputCmd, ReplicatedActor};
use aether_core::scripting::{CompiledScript, LogicContextHost, VmError};
use aether_core::world_doc::{
    CameraDef, DecalDef, LightDef, LightKind, MaterialGraphDef, MaterialShaderModel, MeshRef,
    PrefabDef, PrefabEntitySpec, SkeletonPoseRef, Transform, TxError, UnifiedScene, WaterVolumeDef,
};
use aether_core::{
    synth_sfx, AcousticRaycaster, AcousticWorld, AnimEditorState, AudioBackendKind,
    AudioDeviceConfig, AudioEngine, AudioOutputDevice, AudioSource, CharacterCollisionWorld,
    CharacterController, CharacterStance, Collider, CompareOp, ConvexHullCollider,
    DirectivityPattern, DynamicObstacle3D, GpuPoseOutput, HrtfSpatializer, HumanAgent,
    HumanAutonomySystem, HumanBehaviorState, LogicAction, LogicContext, LogicGraph, LogicNodeKind,
    LogicTrigger, MathOpKind, NavMesh3D, ObstacleAabb, PathFollower3D, PhysicsAcousticRaycaster,
    PhysicsWorld, RagdollMode, RagdollRig, RecastConfig, RigidBody, SfxPreset, SoundStimulus,
    SoundStimulusKind, TriMeshCollider, DEFAULT_ACOUSTIC_ABSORPTION,
};
use glam::{Mat4, Quat, Vec3};
use std::collections::{BTreeSet, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn quad_tris(min_x: f32, max_x: f32, min_z: f32, max_z: f32, y: f32) -> [[Vec3; 3]; 2] {
    [
        [
            Vec3::new(min_x, y, min_z),
            Vec3::new(max_x, y, max_z),
            Vec3::new(max_x, y, min_z),
        ],
        [
            Vec3::new(min_x, y, min_z),
            Vec3::new(min_x, y, max_z),
            Vec3::new(max_x, y, max_z),
        ],
    ]
}

fn box_tris(min: Vec3, max: Vec3) -> Vec<[Vec3; 3]> {
    let p000 = Vec3::new(min.x, min.y, min.z);
    let p100 = Vec3::new(max.x, min.y, min.z);
    let p010 = Vec3::new(min.x, max.y, min.z);
    let p110 = Vec3::new(max.x, max.y, min.z);
    let p001 = Vec3::new(min.x, min.y, max.z);
    let p101 = Vec3::new(max.x, min.y, max.z);
    let p011 = Vec3::new(min.x, max.y, max.z);
    let p111 = Vec3::new(max.x, max.y, max.z);
    vec![
        // +Y top
        [p010, p111, p110],
        [p010, p011, p111],
        // -Y bottom
        [p000, p100, p101],
        [p000, p101, p001],
        // -X left
        [p000, p001, p011],
        [p000, p011, p010],
        // +X right
        [p100, p111, p101],
        [p100, p110, p111],
        // -Z back
        [p000, p010, p110],
        [p000, p110, p100],
        // +Z front
        [p001, p111, p011],
        [p001, p101, p111],
    ]
}

#[test]
fn unified_scene_transactions_undo_aether_and_gpu_pose_roundtrip() {
    let mut anim = AnimEditorState::new();
    anim.set_param("speed", 4.2);
    anim.set_facs("jawOpen", 0.65).expect("valid FACS jawOpen");
    anim.set_facs("eyeBlinkLeft", 0.35)
        .expect("valid FACS eyeBlinkLeft");

    let (frame, gpu_pose): (_, GpuPoseOutput) = anim.evaluate_gpu_pose(0.25, 1.0 / 60.0);
    assert_eq!(gpu_pose.bone_matrices.len(), anim.skeleton.joints.len());
    assert!(!gpu_pose.bone_matrices.is_empty());
    for mat in &gpu_pose.bone_matrices {
        for col in mat {
            assert!(col.iter().all(|v| v.is_finite()));
        }
    }
    let jaw_idx = aether_core::MorphTargetRig::channel_index("jawOpen").unwrap();
    let blink_idx = aether_core::MorphTargetRig::channel_index("eyeBlinkLeft").unwrap();
    assert!((gpu_pose.morph_weights[jaw_idx] - 0.65).abs() < 1e-4);
    assert!((gpu_pose.morph_weights[blink_idx] - 0.35).abs() < 1e-4);

    let pose_ref: SkeletonPoseRef = gpu_pose.to_skeleton_pose_ref(
        "rig/biped_shooter.glb",
        Some(frame.active_clip.clone()),
        frame.time_s,
    );

    let mut scene = UnifiedScene::new("M1IntegrationLevel");
    let mid = scene.insert_material(MaterialGraphDef {
        shader_model: MaterialShaderModel::SubsurfaceSkin,
        sss_strength: 0.4,
        ..Default::default()
    });

    scene.prefabs.insert(
        "CrateRig".to_string(),
        PrefabDef {
            name: "CrateRig".to_string(),
            entities: vec![PrefabEntitySpec {
                name: "CrateMesh".to_string(),
                parent_index: None,
                transform: Transform::from_trs(Vec3::new(-4.0, 0.5, 0.0), Quat::IDENTITY, Vec3::ONE),
                tags: BTreeSet::from(["prop".to_string()]),
                mesh: Some(MeshRef::default()),
                material: Some(mid),
                light: None,
                physics: None,
            }],
        },
    );
    let prefab_ids = scene.spawn_prefab("CrateRig", 0, None);
    assert_eq!(prefab_ids.len(), 1);

    let root = scene.spawn("HeroRig");
    let child = scene.spawn("WeaponAttachment");
    assert!(scene.reparent(child, Some(root)));
    assert!(
        !scene.reparent(root, Some(child)),
        "cycle reparent must be rejected"
    );

    {
        let e = scene.get_mut(root).unwrap();
        e.mesh = Some(MeshRef {
            asset_path: "mesh/hero.glb".to_string(),
            ..Default::default()
        });
        e.material = Some(mid);
        e.light = Some(LightDef {
            kind: LightKind::Spot,
            intensity: 24.0,
            ..Default::default()
        });
        e.camera = Some(CameraDef {
            is_primary: true,
            fov_deg: 60.0,
            ..Default::default()
        });
        e.decal = Some(DecalDef::default());
        e.water_volume = Some(WaterVolumeDef::default());
        e.skeleton_pose = Some(pose_ref.clone());
    }
    scene.active_camera = Some(root);
    if let Some(c) = scene.get_mut(child) {
        c.transform = Transform::from_trs(Vec3::new(0.4, 1.1, 0.2), Quat::IDENTITY, Vec3::ONE);
    }
    scene.propagate_transforms();

    // Nested transactions + out-of-order rejection + rollback
    let outer = scene.begin_tx("outer_edit");
    let temp = scene.spawn("TempMarker");
    let inner = scene.begin_tx("inner_move");
    scene.get_mut(root).unwrap().transform.translation = [5.0, 1.0, -2.0];
    assert!(matches!(
        scene.commit(outer),
        Err(TxError::NotTopmostTx { .. })
    ));

    scene.rollback(inner).expect("rollback inner");
    assert_eq!(scene.get(root).unwrap().transform.translation, [0.0, 0.0, 0.0]);
    assert!(scene.get(temp).is_some());

    scene.rollback(outer).expect("rollback outer");
    assert!(scene.get(temp).is_none());

    // Committed tx + deterministic undo/redo
    let tx = scene.begin_tx("commit_hero_move");
    scene.get_mut(root).unwrap().transform =
        Transform::from_trs(Vec3::new(3.0, 0.5, 4.0), Quat::from_rotation_y(0.5), Vec3::ONE);
    scene.commit(tx).expect("commit hero move");
    assert!(scene.undo_len() >= 1);

    assert!(scene.undo());
    assert_eq!(scene.get(root).unwrap().transform.translation, [0.0, 0.0, 0.0]);

    assert!(scene.redo());
    assert_eq!(scene.get(root).unwrap().transform.translation, [3.0, 0.5, 4.0]);
    scene.propagate_transforms();
    let child_world = Mat4::from_cols_array_2d(&scene.get(child).unwrap().world_matrix);
    assert!(child_world.w_axis.x > 3.0);

    // Lossless .aether text round-trip
    let text = scene.to_aether_text();
    let parsed = UnifiedScene::from_aether_text(&text).expect("parse .aether");
    assert_eq!(parsed.entities.len(), scene.entities.len());
    assert_eq!(parsed.materials, scene.materials);
    assert_eq!(parsed.prefabs, scene.prefabs);
    assert_eq!(parsed.weather, scene.weather);
    assert_eq!(parsed.active_camera, scene.active_camera);

    let parsed_pose = parsed.get(root).unwrap().skeleton_pose.as_ref().unwrap();
    assert_eq!(parsed_pose.bone_matrices.len(), pose_ref.bone_matrices.len());
    for (a, b) in parsed_pose.bone_matrices.iter().zip(&pose_ref.bone_matrices) {
        for c in 0..4 {
            for r in 0..4 {
                assert!((a[c][r] - b[c][r]).abs() < 1e-4);
            }
        }
    }
    for (a, b) in parsed_pose.morph_weights.iter().zip(&pose_ref.morph_weights) {
        assert!((a - b).abs() < 1e-4);
    }
}

#[test]
fn physics_bvh_trimesh_swept_character_controller_and_ragdoll() {
    // 1. World geometry: floor + 28-deg ramp + 3-step stairs + 68-deg steep cliff
    let mut world_tris = Vec::new();
    world_tris.extend_from_slice(&quad_tris(-12.0, 20.0, -8.0, 8.0, 0.0));

    // Walkable 28-deg ramp from x=2..6, z in [-4..0], rising from y=0 to y=4*tan(28 deg) ~= 2.126
    let ramp_h = 4.0 * 28.0f32.to_radians().tan();
    world_tris.push([
        Vec3::new(2.0, 0.0, -4.0),
        Vec3::new(6.0, ramp_h, 0.0),
        Vec3::new(6.0, ramp_h, -4.0),
    ]);
    world_tris.push([
        Vec3::new(2.0, 0.0, -4.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(6.0, ramp_h, 0.0),
    ]);

    // 3-step staircase (0.22m rise, 0.65m tread + top landing) along z in [1..4]
    for s in 0..3 {
        let x0 = 2.0 + s as f32 * 0.65;
        let x1 = if s == 2 { 8.0 } else { x0 + 0.65 };
        let y_top = (s + 1) as f32 * 0.22;
        world_tris.extend(box_tris(
            Vec3::new(x0, 0.0, 1.0),
            Vec3::new(x1, y_top, 4.0),
        ));
    }

    // Steep 68-deg cliff at x=12..14, z in [-4..4]
    let cliff_dx = 2.0 / 68.0f32.to_radians().tan();
    world_tris.push([
        Vec3::new(12.0, 0.0, -4.0),
        Vec3::new(12.0 + cliff_dx, 2.0, 4.0),
        Vec3::new(12.0 + cliff_dx, 2.0, -4.0),
    ]);
    world_tris.push([
        Vec3::new(12.0, 0.0, -4.0),
        Vec3::new(12.0, 0.0, 4.0),
        Vec3::new(12.0 + cliff_dx, 2.0, 4.0),
    ]);

    let terrain_mesh = TriMeshCollider::new(world_tris.clone());
    let hull = ConvexHullCollider::from_box(Vec3::ZERO, Vec3::splat(0.5));

    let mut phys = PhysicsWorld::new([0.0, -9.81, 0.0]);
    phys.add_trimesh(1, terrain_mesh.clone());
    phys.add_convex_hull(2, [8.0, 0.5, 0.0], hull.clone());
    phys.add_body(RigidBody::dynamic(
        10,
        [0.0, 3.0, 0.0],
        2.0,
        Collider::Sphere { radius: 0.4 },
    ));

    for _ in 0..90 {
        phys.step(1.0 / 60.0);
    }
    let sphere = phys.body(10).unwrap();
    assert!(
        sphere.position[1] >= 0.35 && sphere.position[1] <= 0.55,
        "dynamic sphere must settle on TriMesh floor: y={}",
        sphere.position[1]
    );
    let ray = phys
        .raycast([-4.0, 5.0, 0.0], [0.0, -1.0, 0.0], 10.0)
        .expect("raycast onto TriMesh floor");
    assert_eq!(ray.body_id, 1);
    assert!((ray.distance - 5.0).abs() < 1e-3);
    assert!(phys.overlap_sphere([8.0, 0.5, 0.0], 0.8).contains(&2));

    // 2. Swept-capsule CharacterController: slopes, stairs, steep cliff block
    let cc_world = CharacterCollisionWorld {
        obstacles: &[],
        trimeshes: &[&terrain_mesh],
        hulls: &[],
        floor_y: Some(0.0),
    };

    let mut cc_ramp = CharacterController::new(Vec3::new(1.0, 0.9, -2.0));
    cc_ramp.grounded = true;
    for _ in 0..45 {
        cc_ramp.move_and_slide_world(Vec3::new(0.08, -0.05, 0.0), 1.0 / 60.0, &cc_world, Vec3::ZERO);
    }
    assert!(cc_ramp.grounded);
    assert!(
        cc_ramp.feet_y() > 0.5,
        "should climb 28-deg TriMesh ramp: feet_y={}",
        cc_ramp.feet_y()
    );

    let mut cc_stairs = CharacterController::new(Vec3::new(1.3, 0.9, 2.5));
    cc_stairs.grounded = true;
    for _ in 0..60 {
        cc_stairs.move_and_slide_world(
            Vec3::new(0.08, -0.05, 0.0),
            1.0 / 60.0,
            &cc_world,
            Vec3::ZERO,
        );
    }
    assert!(
        cc_stairs.feet_y() >= 0.60,
        "should climb 3-step TriMesh stairs: feet_y={}",
        cc_stairs.feet_y()
    );

    let mut cc_cliff = CharacterController::new(Vec3::new(11.3, 0.9, 0.0));
    cc_cliff.grounded = true;
    for _ in 0..40 {
        cc_cliff.move_and_slide_world(
            Vec3::new(0.08, -0.05, 0.0),
            1.0 / 60.0,
            &cc_world,
            Vec3::ZERO,
        );
    }
    assert!(
        cc_cliff.pos.x < 12.1 && cc_cliff.feet_y() < 0.25,
        "68-deg steep cliff must block horizontal climb: pos={:?}",
        cc_cliff.pos
    );

    // Crouch headroom check
    let low_ceiling = ObstacleAabb {
        min: Vec3::new(2.0, 1.25, -2.0),
        max: Vec3::new(6.0, 2.5, 2.0),
    };
    let crouch_world = CharacterCollisionWorld {
        obstacles: &[low_ceiling],
        trimeshes: &[],
        hulls: &[],
        floor_y: Some(0.0),
    };
    let mut cc_crouch = CharacterController::new(Vec3::new(0.0, 0.9, 0.0));
    cc_crouch.grounded = true;
    assert!(cc_crouch.set_crouch(true, &crouch_world));
    for _ in 0..30 {
        cc_crouch.move_and_slide_world(
            Vec3::new(0.12, 0.0, 0.0),
            1.0 / 60.0,
            &crouch_world,
            Vec3::ZERO,
        );
    }
    assert!(
        !cc_crouch.set_crouch(false, &crouch_world),
        "1.25m ceiling must block stand-up"
    );
    for _ in 0..45 {
        cc_crouch.move_and_slide_world(
            Vec3::new(0.12, 0.0, 0.0),
            1.0 / 60.0,
            &crouch_world,
            Vec3::ZERO,
        );
    }
    assert!(
        cc_crouch.set_crouch(false, &crouch_world),
        "moving clear of ceiling must allow stand-up"
    );

    // Mantle (1.3m deep ledge) & Vault (0.5m thin wall) & Cover
    let mantle_obs = ObstacleAabb {
        min: Vec3::new(0.0, 0.0, -2.0),
        max: Vec3::new(3.0, 1.3, 2.0),
    };
    let mantle_world = CharacterCollisionWorld {
        obstacles: &[mantle_obs],
        trimeshes: &[],
        hulls: &[],
        floor_y: Some(0.0),
    };
    let mut cc_mantle = CharacterController::new(Vec3::new(-0.55, 0.9, 0.0));
    let mantle = cc_mantle
        .try_mantle_or_vault(Vec3::X, &mantle_world)
        .expect("should mantle 1.3m ledge");
    assert_eq!(mantle.kind, CharacterStance::Mantling);
    assert!(cc_mantle.feet_y() >= 1.25);

    let vault_obs = ObstacleAabb {
        min: Vec3::new(0.0, 0.0, -2.0),
        max: Vec3::new(0.5, 1.1, 2.0),
    };
    let vault_world = CharacterCollisionWorld {
        obstacles: &[vault_obs],
        trimeshes: &[],
        hulls: &[],
        floor_y: Some(0.0),
    };
    let mut cc_vault = CharacterController::new(Vec3::new(-0.55, 0.9, 0.0));
    let vault = cc_vault
        .try_mantle_or_vault(Vec3::X, &vault_world)
        .expect("should vault 0.5m thin wall");
    assert_eq!(vault.kind, CharacterStance::Vaulting);
    assert!(cc_vault.pos.x > 0.5);

    let mut cc_cover = CharacterController::new(Vec3::new(-0.55, 0.9, 0.0));
    let cover = cc_cover
        .detect_cover(Vec3::X, &vault_world)
        .expect("should detect low cover");
    assert!(cover.is_low_cover && cover.can_peek_over);
    assert_eq!(cc_cover.stance, CharacterStance::InCover);

    // 3. Skeleton-driven RagdollRig
    let anim = AnimEditorState::new();
    let skeleton = &anim.skeleton;
    let rest_poses = skeleton.rest_poses();
    let mut poses = rest_poses.clone();
    let floor_mesh = TriMeshCollider::new(quad_tris(-10.0, 10.0, -10.0, 10.0, 0.0).to_vec());

    let mut ragdoll = RagdollRig::from_skeleton(skeleton, &poses, Mat4::IDENTITY);
    ragdoll.activate_from_pose(skeleton, &poses, Mat4::IDENTITY, Vec3::ZERO);
    ragdoll.apply_bone_impulse(2, Vec3::new(25.0, 2.0, 0.0));

    for _ in 0..45 {
        ragdoll.step(1.0 / 60.0, 6, &[&floor_mesh], &[]);
    }
    ragdoll.write_to_poses(skeleton, &mut poses, Mat4::IDENTITY);

    for binding in &ragdoll.bindings {
        let pos = ragdoll.solver.bodies[binding.body_index].pos;
        assert!(pos.y >= -0.05, "ragdoll bone penetrated floor: y={}", pos.y);
    }
    let rot_delta: f32 = poses
        .iter()
        .zip(&rest_poses)
        .map(|(a, b)| (1.0 - a.rotation.dot(b.rotation).abs()).max(0.0))
        .sum();
    assert!(rot_delta > 0.01, "ragdoll impulse must deflect bone poses");

    ragdoll.start_recovery(0.4);
    for _ in 0..35 {
        ragdoll.step(1.0 / 60.0, 4, &[&floor_mesh], &[]);
    }
    assert_eq!(ragdoll.mode, RagdollMode::Kinematic);
}

#[test]
fn recast3d_multilayer_navmesh_carving_and_human_autonomy() {
    // 1. Multi-layer 2-story triangle geometry + connecting ramp
    let mut tris = Vec::new();
    tris.extend_from_slice(&quad_tris(-8.0, 8.0, -8.0, 8.0, 0.0));
    tris.extend_from_slice(&quad_tris(-8.0, 2.0, -8.0, 8.0, 3.2));
    tris.extend_from_slice(&quad_tris(2.0, 8.0, 2.0, 8.0, 3.2));
    tris.extend_from_slice(&quad_tris(2.0, 8.0, -8.0, -2.0, 3.2));
    tris.extend_from_slice(&quad_tris(6.0, 8.0, -2.0, 2.0, 3.2));
    tris.push([
        Vec3::new(2.0, 0.0, -2.0),
        Vec3::new(6.0, 3.2, 2.0),
        Vec3::new(6.0, 3.2, -2.0),
    ]);
    tris.push([
        Vec3::new(2.0, 0.0, -2.0),
        Vec3::new(2.0, 0.0, 2.0),
        Vec3::new(6.0, 3.2, 2.0),
    ]);

    let cfg = RecastConfig {
        bounds_min: Vec3::new(-10.0, -1.0, -10.0),
        bounds_max: Vec3::new(10.0, 8.0, 10.0),
        cell_size: 0.4,
        cell_height: 0.2,
        tile_size: 10,
        agent_radius: 0.3,
        agent_height: 1.8,
        agent_climb: 0.5,
        max_slope_deg: 46.0,
    };
    let mut nav = NavMesh3D::build(cfg, &tris);

    let (_, p_low) = nav
        .nearest_poly(Vec3::new(-5.0, 0.1, 0.0), Vec3::new(1.5, 1.0, 1.5))
        .expect("ground floor");
    let (_, p_high) = nav
        .nearest_poly(Vec3::new(-5.0, 3.3, 0.0), Vec3::new(1.5, 1.0, 1.5))
        .expect("second floor");
    assert!(p_low.y < 0.5 && p_high.y > 2.8);

    let path = nav
        .find_path(
            Vec3::new(-6.0, 0.1, 0.0),
            Vec3::new(-6.0, 3.3, 5.0),
            Vec3::new(1.5, 1.2, 1.5),
        )
        .expect("multi-story path up ramp");
    assert!(path.waypoints.first().unwrap().y < 0.5);
    assert!(path.waypoints.last().unwrap().y > 2.8);

    // 2. Dynamic obstacle carving & uncarving + PathFollower3D
    let rebuilt = nav.carve_obstacle(DynamicObstacle3D::aabb(
        99,
        Vec3::new(0.5, 0.0, -8.0),
        Vec3::new(2.2, 2.8, 8.0),
    ));
    assert!(rebuilt < nav.tile_count());
    assert!(nav
        .find_path(
            Vec3::new(-6.0, 0.1, 0.0),
            Vec3::new(-6.0, 3.3, 5.0),
            Vec3::new(1.5, 1.2, 1.5),
        )
        .is_none());

    nav.uncarve_obstacle(99);
    let restored = nav
        .find_path(
            Vec3::new(-6.0, 0.1, 0.0),
            Vec3::new(-6.0, 3.3, 5.0),
            Vec3::new(1.5, 1.2, 1.5),
        )
        .expect("path restored after uncarving");

    let mut follower = PathFollower3D::new();
    follower.follow(1, restored, 4.0);
    let mut positions = HashMap::new();
    positions.insert(1, Vec3::new(-6.0, 0.1, 0.0));
    let ups = follower.tick(0.1, &positions);
    assert!(!ups.is_empty());
    assert!(ups[0].1.distance(Vec3::new(-6.0, 0.1, 0.0)) > 0.1);

    // 3. HumanAutonomySystem::step_unified driven by harsh weather + NavMesh3D + LOS threat perception
    let mut ai = HumanAutonomySystem::new();
    ai.add_agent(HumanAgent::new(
        1,
        "Guard",
        0,
        Vec3::new(-6.0, 0.0, 0.0),
        0.0,
    ));

    let shelter = [Vec3::new(-6.0, 3.2, 5.0)];
    let mut saw_shelter_callout = false;
    for _ in 0..60 {
        let callouts = ai.step_unified(
            0.05,
            0.95,
            0.0,
            2.0,
            &shelter,
            &[],
            &[],
            &[],
            &[],
            Some(&nav),
            None,
        );
        if !callouts.is_empty() {
            saw_shelter_callout = true;
        }
    }
    assert!(saw_shelter_callout);
    assert_eq!(ai.agents[0].behavior, HumanBehaviorState::SeekingShelter);
    assert!(
        ai.agents[0].position.distance(Vec3::new(-6.0, 0.0, 0.0)) > 1.0,
        "agent should navigate along NavMesh3D path toward shelter"
    );
    assert!(ai.agent_perception(1).is_some());

    // LOS-gated threat perception vs gunshot sound stimulus
    let mut ai_los = HumanAutonomySystem::new();
    ai_los.add_agent(HumanAgent::new(2, "Scout", 0, Vec3::ZERO, 0.0));
    let threat = [Vec3::new(0.0, 0.0, 8.0)];
    let blocked_los = |_a: Vec3, _b: Vec3| false;
    ai_los.step_unified(
        0.05,
        0.0,
        0.0,
        20.0,
        &[],
        &[],
        &[],
        &threat,
        &[],
        None,
        Some(&blocked_los),
    );
    assert_ne!(ai_los.agents[0].behavior, HumanBehaviorState::EngagingTarget);

    let clear_los = |_a: Vec3, _b: Vec3| true;
    ai_los.step_unified(
        0.1,
        0.0,
        0.0,
        20.0,
        &[],
        &[],
        &[],
        &threat,
        &[],
        None,
        Some(&clear_los),
    );
    assert_eq!(ai_los.agents[0].behavior, HumanBehaviorState::EngagingTarget);

    let gunshot = [SoundStimulus {
        position: Vec3::new(0.0, 0.0, 8.0),
        loudness: 1.0,
        kind: SoundStimulusKind::Gunshot,
    }];
    ai_los.step_unified(
        0.1,
        0.0,
        0.0,
        20.0,
        &[],
        &[],
        &[],
        &[],
        &gunshot,
        None,
        Some(&clear_los),
    );
    let perc = ai_los.agent_perception(2).expect("perception exists");
    assert!(perc.targets.values().any(|t| t.heard && t.awareness > 0.0));
}

#[test]
fn spatial_audio_physics_raycast_acoustics_and_output_device() {
    // 1. Acoustic wall + side reflectors in PhysicsWorld & TriMeshCollider
    let mut wall_tris = Vec::new();
    wall_tris.extend(box_tris(
        Vec3::new(-5.0, 0.0, -0.2),
        Vec3::new(5.0, 4.0, 0.2),
    ));
    wall_tris.extend(box_tris(
        Vec3::new(-6.0, 0.0, -6.0),
        Vec3::new(-5.5, 4.0, 6.0),
    ));
    wall_tris.extend(box_tris(
        Vec3::new(5.5, 0.0, -6.0),
        Vec3::new(6.0, 4.0, 6.0),
    ));
    let wall_mesh = TriMeshCollider::new(wall_tris);

    let mut physics_world = PhysicsWorld::default();
    physics_world.add_trimesh(1, wall_mesh.clone());
    let empty_physics = PhysicsWorld::default();

    let src_pos = Vec3::new(2.0, 1.5, -4.0);
    let listener_pos = Vec3::new(0.0, 1.5, 4.0);

    // 2. Ray-traced occlusion, directivity, early reflections, and HRTF spatialization
    let mut acoustics = AcousticWorld::default();
    let clear_trace = acoustics.trace_acoustics(
        &empty_physics,
        src_pos,
        listener_pos,
        Some(Vec3::Z),
        DirectivityPattern::Cardioid { sharpness: 1.0 },
        48_000.0,
    );
    let wall_trace = acoustics.trace_acoustics(
        &physics_world,
        src_pos,
        listener_pos,
        Some(Vec3::Z),
        DirectivityPattern::Cardioid { sharpness: 1.0 },
        48_000.0,
    );
    assert!(clear_trace.occlusion < 0.05);
    assert!(
        wall_trace.occlusion > 0.65,
        "wall must occlude direct path via PhysicsWorld::cast_ray: {}",
        wall_trace.occlusion
    );

    // Also verify PhysicsAcousticRaycaster adapter with custom surface absorption
    let adapter = PhysicsAcousticRaycaster::from_physics(&physics_world).with_body_absorption(1, 0.9);
    let hit = adapter
        .cast_ray(src_pos, listener_pos - src_pos, 20.0)
        .expect("adapter hits wall");
    assert!((hit.absorption - 0.9).abs() < 1e-5);
    assert_eq!(
        wall_mesh
            .cast_ray(src_pos, listener_pos - src_pos, 20.0)
            .unwrap()
            .absorption,
        DEFAULT_ACOUSTIC_ABSORPTION
    );

    let mono = synth_sfx(SfxPreset::Chime, 48_000);
    let hrtf = HrtfSpatializer::new(48_000.0);
    let mut ac_clear = AcousticWorld::default();
    let stereo_clear = ac_clear.process_source_spatialized(
        &hrtf,
        &empty_physics,
        src_pos,
        listener_pos,
        Vec3::X,
        None,
        DirectivityPattern::Omnidirectional,
        &mono,
    );
    let stereo_wall = acoustics.process_source_spatialized(
        &hrtf,
        &wall_mesh,
        src_pos,
        listener_pos,
        Vec3::X,
        None,
        DirectivityPattern::Omnidirectional,
        &mono,
    );
    assert_eq!(stereo_wall.len(), mono.len() * 2);
    assert!(stereo_wall.iter().all(|v| v.is_finite()));
    let clear_energy: f32 = stereo_clear.iter().map(|v| v * v).sum();
    let wall_energy: f32 = stereo_wall.iter().map(|v| v * v).sum();
    assert!(
        wall_energy < clear_energy * 0.4,
        "occluded wall output ({wall_energy}) should be strongly attenuated vs clear ({clear_energy})"
    );

    // 3. AudioEngine + AudioOutputDevice headless + live/fallback lifecycle
    let traced_mono = acoustics.process_source_traced(
        &physics_world,
        src_pos,
        listener_pos,
        None,
        DirectivityPattern::Omnidirectional,
        48_000.0,
        &mono,
    );
    let engine = Arc::new(Mutex::new(AudioEngine::new(48_000)));
    engine
        .lock()
        .unwrap()
        .add_source(AudioSource::new(1, [2.0, 1.5, 4.0], traced_mono, 48_000));

    let mut dev = AudioOutputDevice::open_engine(
        AudioDeviceConfig {
            prefer_headless: true,
            ..Default::default()
        },
        Arc::clone(&engine),
    )
    .expect("open_engine headless");
    assert_eq!(dev.backend(), AudioBackendKind::HeadlessNull);
    let buf = dev.render_headless_frames(512);
    assert_eq!(buf.len(), 1024);
    assert!(buf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    let energy: f32 = buf.iter().map(|v| v * v).sum();
    assert!(energy > 0.001, "audio output energy={energy}");
    assert_eq!(dev.stats().frames_rendered, 512);
    dev.stop();

    let mut live_dev = AudioOutputDevice::open(
        AudioDeviceConfig {
            prefer_headless: false,
            ..Default::default()
        },
        move |out, _sr, _ch| {
            for s in out.iter_mut() {
                *s = 0.0;
            }
        },
    )
    .expect("open live/fallback");
    match live_dev.backend() {
        AudioBackendKind::Wasapi | AudioBackendKind::WinMm | AudioBackendKind::Cpal => {
            std::thread::sleep(Duration::from_millis(40));
        }
        AudioBackendKind::HeadlessNull => {
            let _ = live_dev.render_headless_frames(128);
        }
    }
    assert_eq!(live_dev.stats().device_errors, 0);
    live_dev.stop();
}

#[test]
fn logic_graph_script_ast_bytecode_and_sub_100ms_hot_reload() {
    // 1. Visual LogicGraph -> Script Source -> LogicGraph round-trip
    let mut graph = LogicGraph::new();
    graph.add_node(1, LogicNodeKind::OnInputAction("Fire".into()));
    graph.add_node(2, LogicNodeKind::GetVar("ammo".into()));
    graph.add_node(
        3,
        LogicNodeKind::MathOp {
            op: MathOpKind::Sub,
            rhs: 1.0,
        },
    );
    graph.add_node(
        4,
        LogicNodeKind::Compare {
            op: CompareOp::Ge,
            rhs: 0.0,
        },
    );
    graph.add_node(5, LogicNodeKind::Branch);
    graph.add_node(
        6,
        LogicNodeKind::PlaySound {
            preset: "shot".into(),
        },
    );
    graph.add_node(7, LogicNodeKind::EmitEvent("fired".into()));
    graph.add_node(
        8,
        LogicNodeKind::PlaySound {
            preset: "empty".into(),
        },
    );
    graph.add_edge(1, 2, None);
    graph.add_edge(2, 3, None);
    graph.add_edge(3, 4, None);
    graph.add_edge(4, 5, None);
    graph.add_edge(5, 6, Some(true));
    graph.add_edge(6, 7, None);
    graph.add_edge(5, 8, Some(false));

    let src = graph.to_script_source().expect("to_script_source");
    let graph2 = LogicGraph::from_script_source(&src).expect("from_script_source");

    for ammo_val in [2.0f32, 0.0f32] {
        let mut ctx1 = LogicContext::default();
        ctx1.vars.insert("ammo".into(), ammo_val);
        graph.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx1);

        let mut ctx2 = LogicContext::default();
        ctx2.vars.insert("ammo".into(), ammo_val);
        graph2.execute_event(&LogicTrigger::InputAction("Fire".into()), &mut ctx2);

        assert_eq!(ctx1.actions, ctx2.actions);
        assert_eq!(ctx1.events, ctx2.events);
        assert_eq!(ctx1.condition, ctx2.condition);
        assert!((ctx1.accumulator - ctx2.accumulator).abs() < 1e-5);
    }

    // 2. CompiledScript / ScriptVm execution
    let mut compiled = CompiledScript::from_logic_graph(&graph).expect("from_logic_graph");
    compiled.vm.vars.insert("ammo".into(), 3.0);
    let mut vm_ctx = LogicContext::default();
    {
        let mut host = LogicContextHost::new(&mut vm_ctx);
        compiled
            .run_trigger(&LogicTrigger::InputAction("Fire".into()), &mut host)
            .expect("run_trigger");
    }
    assert_eq!(vm_ctx.events, vec!["fired".to_string()]);
    assert!(vm_ctx
        .actions
        .iter()
        .any(|a| matches!(a, LogicAction::PlaySound { preset } if preset == "shot")));

    // 3. <100ms hot-reload preserving live VM state
    compiled.vm.vars.insert("ammo".into(), 2.0);
    let v2_src = r#"
        var ammo = 99;
        on input("Fire") {
            if ammo > 0 {
                ammo = ammo - 1;
                play_sound("plasma");
                emit_event("plasma_fired");
            }
        }
    "#;
    let report = compiled.hot_reload(v2_src).expect("hot_reload");
    assert!(
        report.compile_us < 100_000,
        "hot-reload took {} us (must be <100ms)",
        report.compile_us
    );
    assert_ne!(report.prev_hash, report.new_hash);
    assert_eq!(
        compiled.vm.vars.get("ammo"),
        Some(&2.0),
        "hot-reload must preserve live VM vars"
    );

    let mut ctx_v2 = LogicContext::default();
    {
        let mut host = LogicContextHost::new(&mut ctx_v2);
        compiled
            .run_trigger(&LogicTrigger::InputAction("Fire".into()), &mut host)
            .expect("run_trigger v2");
    }
    assert_eq!(compiled.vm.vars.get("ammo"), Some(&1.0));
    assert_eq!(ctx_v2.events, vec!["plasma_fired".to_string()]);
    assert!(ctx_v2
        .actions
        .iter()
        .any(|a| matches!(a, LogicAction::PlaySound { preset } if preset == "plasma")));

    // Fuel guard safety against infinite loops
    let mut loop_script = CompiledScript::from_source(
        "on tick { while true { let x = 1; } }",
    )
    .expect("compile loop script");
    loop_script.vm.fuel_limit = 200;
    let mut dummy_ctx = LogicContext::default();
    let mut host = LogicContextHost::new(&mut dummy_ctx);
    let err = loop_script
        .run_trigger(&LogicTrigger::Tick, &mut host)
        .expect_err("infinite loop must hit FuelExhausted");
    assert!(matches!(err, VmError::FuelExhausted { .. }));
}

#[test]
fn dedicated_server_udp_loopback_prediction_rollback_and_lag_comp() {
    let loopback = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);
    let key = random_bytes_32();
    let mut cfg = EtasServerConfig::dedicated(key);
    cfg.interest_radius_m = 25.0;
    let mut server = EtasServer::new(UdpTransport::bind(loopback).expect("bind ETAS server"), cfg);
    let server_addr = server.transport().local_addr().unwrap();
    let server_pub = server.static_public_key();

    server
        .world
        .actors
        .insert(500, ReplicatedActor::new_player(500, 0, Vec3::new(5.0, 0.0, 0.0)));
    server
        .world
        .actors
        .insert(501, ReplicatedActor::new_player(501, 0, Vec3::new(120.0, 0.0, 0.0)));

    let mut t1 = UdpTransport::bind(loopback).unwrap();
    let p1 = t1.register_peer(server_addr);
    let mut c1 = EtasClient::connect(
        t1,
        p1,
        EtasClientConfig {
            session_key: key,
            expected_server_pub: Some(server_pub),
            player_name: "M1Client1".to_string(),
            resume_token: None,
        },
    );
    let mut t2 = UdpTransport::bind(loopback).unwrap();
    let p2 = t2.register_peer(server_addr);
    let mut c2 = EtasClient::connect(
        t2,
        p2,
        EtasClientConfig {
            session_key: key,
            expected_server_pub: Some(server_pub),
            player_name: "M1Client2".to_string(),
            resume_token: None,
        },
    );

    for _ in 0..60 {
        server.tick_once();
        c1.poll();
        c2.poll();
        if c1.is_connected() && c2.is_connected() {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(c1.is_connected());
    assert!(c2.is_connected());
    for _ in 0..10 {
        server.tick_once();
        c1.poll();
        c2.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(c1.world.actors.contains_key(&500));
    assert!(!c1.world.actors.contains_key(&501));
    assert!(c1.world.actors.contains_key(&c2.local_entity_id));

    let c1_id = c1.local_entity_id;
    let start_x = c1.world.actors[&c1_id].pos_m().x;
    for tick in 1..=8u32 {
        c1.send_input(PlayerInputCmd {
            tick,
            move_x: 1.0,
            ..Default::default()
        });
        assert!(c1.world.actors[&c1_id].pos_m().x > start_x);
        server.tick_once();
        c1.poll();
        c2.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    server.flush_weather_now();
    for _ in 0..15 {
        server.pump_network_only();
        c1.poll();
        c2.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(
        (c1.world.actors[&c1_id].pos_m().x - server.world.actors[&c1_id].pos_m().x).abs() < 0.15,
        "client {} vs server {}",
        c1.world.actors[&c1_id].pos_m().x,
        server.world.actors[&c1_id].pos_m().x
    );
    assert!(c2.world.actors[&c1_id].pos_m().x > start_x + 0.3);

    let now_ms = server.world.weather.world_time_ms;
    let target_pos = server.world.actors[&c1_id].pos_m();
    let hit = server.lag_comp.raycast_rewound(
        c2.local_entity_id,
        Vec3::new(target_pos.x, 0.9, target_pos.z - 5.0),
        Vec3::Z,
        20.0,
        now_ms,
        0.0,
    );
    assert!(hit.is_some(), "lag-comp raycast must hit active actor");

    let c2_id = c2.local_entity_id;
    c2.disconnect();
    for _ in 0..20 {
        server.tick_once();
        c1.poll();
        if !c1.world.actors.contains_key(&c2_id) {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(!c1.world.actors.contains_key(&c2_id));
    assert_eq!(server.connected_client_count(), 1);
}
