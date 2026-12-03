//! Comprehensive M3.1 integration tests for Semantic Spatial Placement (`spatial.rs`),
//! Physics/NavMesh-wired `playtest_critic` (`playtest_critic.rs`), `ToolRuntime` wiring,
//! and `schemars` JSON Schema generation.

use aether_agent::{
    audit_overlaps, fill_room_layout, frame_camera_on_actor, keep_walkable_clearance,
    place_on_ground, run_unified_playtest_critic, snap_against_wall, AuditOverlapsRequest,
    FillRoomLayoutRequest, FillRoomLayoutReport, FrameCameraRequest, OverlapAuditReport,
    PlaceOnGroundRequest, PlacementReport, PlaytestCriticReport, PlaytestCriticRequest,
    PlaytestSeverity, RoomLayoutItemSpec, SnapAgainstWallRequest, ToolRuntime,
    WalkableClearanceRequest, WalkableClearanceReport, NATIVE_DONE,
};
use aether_core::world_doc::{
    EntityId, MeshRef, PhysicsComponentRef, PrefabDef, PrefabEntitySpec, Transform, UnifiedScene,
};
use glam::{Quat, Vec3};
use schemars::schema_for;
use serde_json::json;

fn spawn_box(
    scene: &mut UnifiedScene,
    name: &str,
    center: [f32; 3],
    half_extents: [f32; 3],
    rot: Quat,
    tags: &[&str],
) -> EntityId {
    let id = scene.spawn(name.to_string());
    if let Some(ent) = scene.get_mut(id) {
        ent.transform = Transform::from_trs(Vec3::from_array(center), rot, Vec3::ONE);
        for &t in tags {
            ent.tags.insert(t.to_string());
        }
        ent.mesh = Some(MeshRef {
            bounds_min: [-half_extents[0], -half_extents[1], -half_extents[2]],
            bounds_max: half_extents,
            ..Default::default()
        });
        ent.physics = Some(PhysicsComponentRef {
            half_extents,
            ..Default::default()
        });
    }
    scene.propagate_transforms();
    id
}

#[test]
fn place_on_ground_flat_sloped_and_missing_floor_error() {
    let mut scene = UnifiedScene::new("ground_test");
    // Elevated floor at y = -2.0 (top at y = -1.5)
    let floor_id = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -2.0, 0.0],
        [10.0, 0.5, 10.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Floating crate at x=0, y=5, z=0 with half_height=0.5
    let crate_id = spawn_box(
        &mut scene,
        "Crate",
        [0.0, 5.0, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );

    let rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: crate_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("flat ground placement");

    assert!(rep.applied);
    assert_eq!(rep.support_entity_id, Some(floor_id.0));
    // Floor top is at y = -1.5, crate half-height is 0.5 -> center at y = -1.0
    assert!(
        (rep.new_translation[1] - (-1.0)).abs() < 0.02,
        "expected crate y=-1.0, got {}",
        rep.new_translation[1]
    );
    assert!(rep.clearance_ok);

    // Sloped ramp tilted around Z by +20 degrees at x = 6, z = 0
    let slope_rot = Quat::from_rotation_z(20.0_f32.to_radians());
    let _ramp_id = spawn_box(
        &mut scene,
        "Ramp",
        [15.0, 0.0, 0.0],
        [4.0, 0.25, 4.0],
        slope_rot,
        &["ramp"],
    );
    let tilted_id = spawn_box(
        &mut scene,
        "TiltedProp",
        [15.0, 6.0, 0.0],
        [0.4, 0.4, 0.4],
        Quat::IDENTITY,
        &["prop"],
    );

    let slope_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: tilted_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: true,
            ignore_entities: Vec::new(),
        },
    )
    .expect("sloped ramp placement");
    assert!(slope_rep.applied);
    let n = Vec3::from_array(slope_rep.contact_normal.expect("contact normal"));
    assert!(n.x.abs() > 0.2 && n.y > 0.85, "expected tilted normal, got {n:?}");
    let q = Quat::from_array(slope_rep.new_rotation);
    let up_rot = q * Vec3::Y;
    assert!(
        up_rot.dot(n) > 0.98,
        "expected entity up aligned to ramp normal: up={up_rot:?}, n={n:?}"
    );

    // Missing floor over void at x = 100 must return Err (never fake y=0)
    let void_id = spawn_box(
        &mut scene,
        "VoidProp",
        [100.0, 4.0, 100.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let err = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: void_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    );
    assert!(
        err.is_err(),
        "place_on_ground over void must error, not fake y=0"
    );
}

#[test]
fn snap_against_wall_normal_alignment_and_gap() {
    let mut scene = UnifiedScene::new("wall_snap");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let wall_id = spawn_box(
        &mut scene,
        "NorthWall",
        [0.0, 2.0, -5.0],
        [8.0, 2.0, 0.25],
        Quat::IDENTITY,
        &["wall"],
    );
    // Cabinet at z = 0, half_z = 0.4, half_y = 0.8, y = 2.5 (elevated to test keep_on_ground too)
    let cabinet_id = spawn_box(
        &mut scene,
        "Cabinet",
        [0.0, 2.5, 0.0],
        [0.6, 0.8, 0.4],
        Quat::from_rotation_y(0.5),
        &["prop"],
    );

    let rep = snap_against_wall(
        &mut scene,
        SnapAgainstWallRequest {
            entity_id: cabinet_id.0,
            direction: Some([0.0, 0.0, -1.0]),
            wall_entity_id: Some(wall_id.0),
            max_distance: Some(20.0),
            gap: 0.1,
            align_to_wall_normal: true,
            keep_on_ground: true,
        },
    )
    .expect("snap against north wall");

    assert!(rep.applied);
    assert_eq!(rep.support_entity_id, Some(wall_id.0));
    // Wall inner face is at z = -4.75; cabinet half_z = 0.4 + gap 0.1 -> center z = -4.25
    assert!(
        (rep.new_translation[2] - (-4.25)).abs() < 0.03,
        "expected cabinet z=-4.25, got {}",
        rep.new_translation[2]
    );
    // Grounded onto y=0 floor with half_y = 0.8 -> y = 0.8
    assert!(
        (rep.new_translation[1] - 0.8).abs() < 0.03,
        "expected cabinet y=0.8, got {}",
        rep.new_translation[1]
    );
    // Forward (-Z) should face +Z (into room, matching wall normal [0,0,1])
    let fwd = Quat::from_array(rep.new_rotation) * Vec3::NEG_Z;
    assert!(fwd.z > 0.95, "expected cabinet -Z facing +Z, got {fwd:?}");
}

#[test]
fn fill_room_layout_preserves_navmesh_corridor() {
    let mut scene = UnifiedScene::new("room_layout");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.25, 0.0],
        [6.0, 0.25, 6.0],
        Quat::IDENTITY,
        &["floor"],
    );

    let rep = fill_room_layout(
        &mut scene,
        FillRoomLayoutRequest {
            room_entity_id: None,
            room_bounds_min: Some([-5.5, 0.0, -5.5]),
            room_bounds_max: Some([5.5, 3.0, 5.5]),
            layout_style: "perimeter".to_string(),
            items: vec![
                RoomLayoutItemSpec {
                    name: "Desk".to_string(),
                    asset_path: None,
                    prefab_name: None,
                    half_extents: [0.6, 0.4, 0.4],
                    count: 4,
                    placement_role: "wall".to_string(),
                    tag: Some("furniture".to_string()),
                },
                RoomLayoutItemSpec {
                    name: "Plant".to_string(),
                    asset_path: None,
                    prefab_name: None,
                    half_extents: [0.3, 0.6, 0.3],
                    count: 2,
                    placement_role: "corner".to_string(),
                    tag: Some("decor".to_string()),
                },
            ],
            min_spacing: 0.35,
            walkable_corridor_width: 1.2,
            seed: 42,
        },
    )
    .expect("fill room layout");

    assert_eq!(rep.placed_count, 6);
    assert_eq!(rep.rejected_count, 0);
    assert!(rep.navmesh_polys > 0);
    assert!(rep.walkable_verified);

    let audit = audit_overlaps(
        &scene,
        AuditOverlapsRequest {
            entity_ids: None,
            ignore_parent_child: true,
            tolerance: 0.005,
            check_triggers: false,
        },
    )
    .expect("audit after fill");
    assert!(
        audit.ok,
        "room layout must have zero overlaps, got {:?}",
        audit.overlaps
    );
}

#[test]
fn keep_walkable_clearance_auto_relocates_and_reports_immovable() {
    let mut scene = UnifiedScene::new("clearance_test");
    let _floor = spawn_box(
        &mut scene,
        "CorridorFloor",
        [0.0, -0.25, 0.0],
        [8.0, 0.25, 3.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Left and right corridor walls leaving a 3.6m wide hallway (z in [-1.8, 1.8])
    let _wall_n = spawn_box(
        &mut scene,
        "WallN",
        [0.0, 1.2, -2.3],
        [8.0, 1.2, 0.5],
        Quat::IDENTITY,
        &["wall"],
    );
    let _wall_s = spawn_box(
        &mut scene,
        "WallS",
        [0.0, 1.2, 2.3],
        [8.0, 1.2, 0.5],
        Quat::IDENTITY,
        &["wall"],
    );
    // Wide barricade across the middle of the corridor at x=0, z=0 (z span [-1.6, 1.6])
    let crate_id = spawn_box(
        &mut scene,
        "BlockerCrate",
        [0.0, 0.8, 0.0],
        [0.6, 0.8, 1.6],
        Quat::IDENTITY,
        &["prop"],
    );

    // First verify unmovable (auto_relocate = false) reports blocked
    let blocked_rep = keep_walkable_clearance(
        &mut scene,
        WalkableClearanceRequest {
            start: [-5.0, 0.0, 0.0],
            goal: [5.0, 0.0, 0.0],
            min_clearance_radius: 0.45,
            agent_height: 1.8,
            agent_climb: 0.45,
            max_slope_deg: 46.0,
            movable_entity_ids: vec![crate_id.0],
            auto_relocate: false,
        },
    )
    .expect("clearance check");
    assert!(!blocked_rep.clear, "corridor should initially be blocked");
    assert!(
        blocked_rep.blocking_entities.contains(&crate_id.0),
        "expected crate in blocking_entities: {:?}",
        blocked_rep.blocking_entities
    );

    // Now test auto-relocation on a corridor blocked by a centered movable crate,
    // where pushing it toward one wall opens a >= 1.4m passage on the opposite side.
    let mut scene2 = UnifiedScene::new("clearance_relocate");
    let _floor2 = spawn_box(
        &mut scene2,
        "HallwayFloor",
        [0.0, -0.25, 0.0],
        [8.0, 0.25, 3.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let _wall2_n = spawn_box(
        &mut scene2,
        "HallWallN",
        [0.0, 1.2, -3.5],
        [8.0, 1.2, 0.5],
        Quat::IDENTITY,
        &["wall"],
    );
    let _wall2_s = spawn_box(
        &mut scene2,
        "HallWallS",
        [0.0, 1.2, 3.5],
        [8.0, 1.2, 0.5],
        Quat::IDENTITY,
        &["wall"],
    );
    let mover_id = spawn_box(
        &mut scene2,
        "MoverCrate",
        [0.0, 0.8, 0.0],
        [0.5, 0.8, 2.2],
        Quat::IDENTITY,
        &["prop"],
    );

    let cleared_rep = keep_walkable_clearance(
        &mut scene2,
        WalkableClearanceRequest {
            start: [-5.0, 0.0, 0.0],
            goal: [5.0, 0.0, 0.0],
            min_clearance_radius: 0.45,
            agent_height: 1.8,
            agent_climb: 0.45,
            max_slope_deg: 46.0,
            movable_entity_ids: vec![mover_id.0],
            auto_relocate: true,
        },
    )
    .expect("auto relocate clearance");
    assert!(
        cleared_rep.clear,
        "expected corridor cleared after relocation: {:?}",
        cleared_rep.notes
    );
    assert!(!cleared_rep.relocated_entities.is_empty());
    assert!(!cleared_rep.path_waypoints.is_empty());
}

#[test]
fn frame_camera_on_actor_handles_occlusion_and_rh_orientation() {
    let mut scene = UnifiedScene::new("camera_test");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.5, 0.0],
        [15.0, 0.5, 15.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let hero_id = spawn_box(
        &mut scene,
        "Hero",
        [0.0, 1.0, 0.0],
        [0.5, 1.0, 0.5],
        Quat::IDENTITY,
        &["player"],
    );
    // Place an occluding wall directly along +Z (azimuth=0)
    let _occluder = spawn_box(
        &mut scene,
        "OccluderWall",
        [0.0, 1.5, 2.2],
        [1.2, 1.5, 0.25],
        Quat::IDENTITY,
        &["wall"],
    );

    let rep = frame_camera_on_actor(
        &mut scene,
        FrameCameraRequest {
            target_entity_id: hero_id.0,
            camera_entity_id: None,
            azimuth_deg: 0.0,
            elevation_deg: 15.0,
            fill_ratio: 0.65,
            fov_deg: Some(55.0),
            avoid_occlusion: true,
            set_active: true,
        },
    )
    .expect("frame camera");

    assert!(rep.applied);
    assert!(scene.active_camera.is_some());
    // Must have shifted azimuth away from 0 deg to avoid the occluder at +Z
    assert!(
        rep.new_translation[0].abs() > 0.5,
        "expected camera to shift azimuth around occluder, pos={:?}",
        rep.new_translation
    );
    // RH Y-up -Z forward must point toward Hero at (0, 1, 0)
    let cam_pos = Vec3::from_array(rep.new_translation);
    let target_pos = Vec3::new(0.0, 1.0, 0.0);
    let to_target = (target_pos - cam_pos).normalize();
    let cam_fwd = (Quat::from_array(rep.new_rotation) * Vec3::NEG_Z).normalize();
    assert!(
        cam_fwd.dot(to_target) > 0.99,
        "camera -Z must aim at target: fwd={cam_fwd:?}, to_target={to_target:?}"
    );
}

#[test]
fn audit_overlaps_obb_tolerance_and_parent_child_ignore() {
    let mut scene = UnifiedScene::new("overlap_test");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.5, 0.0],
        [10.0, 0.5, 10.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Flush box resting exactly on floor (y = 0.5, bottom = 0.0 == floor top 0.0)
    let box_a = spawn_box(
        &mut scene,
        "FlushBox",
        [0.0, 0.5, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );

    let clean = audit_overlaps(
        &scene,
        AuditOverlapsRequest {
            entity_ids: None,
            ignore_parent_child: true,
            tolerance: 0.005,
            check_triggers: false,
        },
    )
    .expect("flush audit");
    assert!(clean.ok, "flush ground contact must not false-positive");

    // Rotated OBB overlapping FlushBox
    let box_b = spawn_box(
        &mut scene,
        "RotatedOverlap",
        [0.6, 0.5, 0.0],
        [0.5, 0.5, 0.5],
        Quat::from_rotation_y(0.6),
        &["prop"],
    );
    let dirty = audit_overlaps(
        &scene,
        AuditOverlapsRequest {
            entity_ids: None,
            ignore_parent_child: true,
            tolerance: 0.005,
            check_triggers: false,
        },
    )
    .expect("overlap audit");
    assert!(!dirty.ok);
    assert!(dirty
        .overlaps
        .iter()
        .any(|o| (o.entity_a == box_a.0 && o.entity_b == box_b.0)
            || (o.entity_a == box_b.0 && o.entity_b == box_a.0)));

    // Parent-child relationship must be ignored when ignore_parent_child = true
    assert!(scene.reparent(box_b, Some(box_a)));
    scene.propagate_transforms();
    let ignored = audit_overlaps(
        &scene,
        AuditOverlapsRequest {
            entity_ids: Some(vec![box_a.0, box_b.0]),
            ignore_parent_child: true,
            tolerance: 0.005,
            check_triggers: false,
        },
    )
    .expect("parent-child ignored");
    assert!(ignored.ok);
}

#[test]
fn playtest_critic_passes_clean_slope_level_and_catches_real_defects() {
    // 1. Clean passing level with floor + walkable slope + player + goal
    let mut clean_scene = UnifiedScene::new("clean_level");
    let _floor = spawn_box(
        &mut clean_scene,
        "Floor",
        [0.0, -0.25, 0.0],
        [10.0, 0.25, 5.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let _player = spawn_box(
        &mut clean_scene,
        "Player",
        [-5.0, 0.9, 0.0],
        [0.35, 0.9, 0.35],
        Quat::IDENTITY,
        &["player"],
    );
    let _goal = spawn_box(
        &mut clean_scene,
        "Goal",
        [5.0, 0.5, 0.0],
        [0.4, 0.5, 0.4],
        Quat::IDENTITY,
        &["goal"],
    );

    let pass_rep = run_unified_playtest_critic(&clean_scene, PlaytestCriticRequest::default());
    assert!(
        pass_rep.passed,
        "clean level should pass: {:?}",
        pass_rep.issues
    );
    assert!(pass_rep.navmesh_polys > 0);
    assert_eq!(pass_rep.paths_checked, 1);
    assert_eq!(pass_rep.paths_reachable, 1);
    assert!(pass_rep.traversal_steps > 0);

    // 2. Blocked corridor -> UNREACHABLE_GOAL + repair step
    let mut blocked_scene = clean_scene.clone();
    let _wall = spawn_box(
        &mut blocked_scene,
        "BlockingWall",
        [0.0, 1.5, 0.0],
        [0.5, 1.5, 5.2],
        Quat::IDENTITY,
        &["wall"],
    );
    let blocked_rep =
        run_unified_playtest_critic(&blocked_scene, PlaytestCriticRequest::default());
    assert!(!blocked_rep.passed);
    assert!(blocked_rep
        .issues
        .iter()
        .any(|i| i.code == "UNREACHABLE_GOAL" && i.severity == PlaytestSeverity::Critical));
    assert!(blocked_rep
        .repair_plan
        .iter()
        .any(|r| r.tool == "keep_walkable_clearance"));

    // 3. Ungrounded actor / missing floor pit -> UNGROUNDED_ACTOR & FALL_OOB (no fake y=0 floor)
    let mut pit_scene = UnifiedScene::new("pit_level");
    let _start_pad = spawn_box(
        &mut pit_scene,
        "StartPad",
        [-5.0, -5.25, 0.0],
        [1.5, 0.25, 2.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Goal pad across a 5m void at y = -5.0 (no bridge!)
    let _goal_pad = spawn_box(
        &mut pit_scene,
        "GoalPad",
        [5.0, -5.25, 0.0],
        [1.5, 0.25, 2.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Floating player above start pad
    let _floating_player = spawn_box(
        &mut pit_scene,
        "Player",
        [-5.0, 2.0, 0.0],
        [0.35, 0.9, 0.35],
        Quat::IDENTITY,
        &["player"],
    );
    let pit_rep = run_unified_playtest_critic(
        &pit_scene,
        PlaytestCriticRequest {
            spawn_point: Some([-5.0, -5.0, 0.0]),
            goal_points: vec![[5.0, -5.0, 0.0]],
            fall_kill_y: Some(-7.0),
            ..Default::default()
        },
    );
    assert!(!pit_rep.passed);
    assert!(pit_rep
        .issues
        .iter()
        .any(|i| i.code == "UNGROUNDED_ACTOR"));
    assert!(pit_rep
        .issues
        .iter()
        .any(|i| i.code == "UNREACHABLE_GOAL" || i.code == "FALL_OOB"));

    // 4. Low headroom ceiling -> LOW_HEADROOM_CROUCH_REQUIRED
    let mut crouch_scene = UnifiedScene::new("crouch_level");
    let _cfloor = spawn_box(
        &mut crouch_scene,
        "Floor",
        [0.0, -0.25, 0.0],
        [8.0, 0.25, 2.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Overhead beam at y in [1.3, 2.6] across x in [-1.5, 1.5], full width so no going around
    let _beam = spawn_box(
        &mut crouch_scene,
        "LowCeiling",
        [0.0, 1.95, 0.0],
        [1.5, 0.65, 2.2],
        Quat::IDENTITY,
        &["wall"],
    );
    let crouch_rep = run_unified_playtest_critic(
        &crouch_scene,
        PlaytestCriticRequest {
            spawn_point: Some([-4.0, 0.0, 0.0]),
            goal_points: vec![[4.0, 0.0, 0.0]],
            check_crouch_clearance: true,
            ..Default::default()
        },
    );
    assert!(
        crouch_rep
            .issues
            .iter()
            .any(|i| i.code == "LOW_HEADROOM_CROUCH_REQUIRED"),
        "expected LOW_HEADROOM_CROUCH_REQUIRED, got {:?}",
        crouch_rep.issues
    );

    // 5. Overlapping colliders -> ENTITY_OVERLAP
    let mut overlap_scene = clean_scene;
    let _c1 = spawn_box(
        &mut overlap_scene,
        "CrateA",
        [1.0, 0.5, 2.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let _c2 = spawn_box(
        &mut overlap_scene,
        "CrateB",
        [1.3, 0.5, 2.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let overlap_rep =
        run_unified_playtest_critic(&overlap_scene, PlaytestCriticRequest::default());
    assert!(!overlap_rep.passed);
    assert!(overlap_rep
        .issues
        .iter()
        .any(|i| i.code == "ENTITY_OVERLAP"));
}

#[test]
fn tool_runtime_end_to_end_spatial_and_critic_calls() {
    for tool in [
        "place_on_ground",
        "snap_against_wall",
        "fill_room_layout",
        "keep_walkable_clearance",
        "frame_camera_on_actor",
        "audit_overlaps",
        "playtest_critic",
    ] {
        assert!(
            NATIVE_DONE.contains(&tool),
            "{tool} must be registered in NATIVE_DONE"
        );
    }

    let mut rt = ToolRuntime::new();
    let floor_id = rt
        .call(
            "spawn",
            json!({ "kind": "monolith", "x": 0.0, "y": -4.0, "z": 0.0, "scale": 8.0 }),
        )
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let prop_id = rt
        .call(
            "spawn",
            json!({ "kind": "crystal", "x": 0.0, "y": 4.0, "z": 0.0, "scale": 1.0 }),
        )
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let wall_id = rt
        .call(
            "spawn",
            json!({ "kind": "tower", "x": 0.0, "y": 1.0, "z": -4.0, "scale": 2.0 }),
        )
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    // place_on_ground via ToolRuntime::call
    let ground_res = rt
        .call("place_on_ground", json!({ "entity_id": prop_id }))
        .expect("ToolRuntime place_on_ground");
    assert_eq!(ground_res["applied"], true);
    assert_eq!(ground_res["support_entity_id"], floor_id);
    assert!((rt.world.get(prop_id as i32).unwrap().y - 0.5).abs() < 0.05);

    // snap_against_wall via ToolRuntime::call
    let snap_res = rt
        .call(
            "snap_against_wall",
            json!({
                "entity_id": prop_id,
                "wall_entity_id": wall_id,
                "direction": [0.0, 0.0, -1.0],
                "gap": 0.05,
                "keep_on_ground": true
            }),
        )
        .expect("ToolRuntime snap_against_wall");
    assert_eq!(snap_res["applied"], true);
    assert_eq!(snap_res["support_entity_id"], wall_id);

    // frame_camera_on_actor via ToolRuntime::call
    let cam_res = rt
        .call(
            "frame_camera_on_actor",
            json!({ "target_entity_id": prop_id }),
        )
        .expect("ToolRuntime frame_camera_on_actor");
    assert_eq!(cam_res["applied"], true);

    // audit_overlaps via ToolRuntime::call
    let audit_res = rt
        .call("audit_overlaps", json!({}))
        .expect("ToolRuntime audit_overlaps");
    assert_eq!(audit_res["ok"], true);

    // keep_walkable_clearance via ToolRuntime::call
    let clear_res = rt
        .call(
            "keep_walkable_clearance",
            json!({
                "start": [-3.0, 0.0, 2.0],
                "goal": [3.0, 0.0, 2.0],
                "min_clearance_radius": 0.4
            }),
        )
        .expect("ToolRuntime keep_walkable_clearance");
    assert_eq!(clear_res["clear"], true);

    // fill_room_layout via ToolRuntime::call
    let fill_res = rt
        .call(
            "fill_room_layout",
            json!({
                "room_bounds_min": [-4.0, 0.0, -2.5],
                "room_bounds_max": [4.0, 3.0, 4.0],
                "items": [{
                    "name": "Crate",
                    "half_extents": [0.4, 0.4, 0.4],
                    "count": 2,
                    "placement_role": "corner"
                }]
            }),
        )
        .expect("ToolRuntime fill_room_layout");
    assert_eq!(fill_res["placed_count"], 2);

    // Unified playtest_critic via ToolRuntime::call
    let critic_unified = rt
        .call(
            "playtest_critic",
            json!({
                "mode": "unified",
                "spawn_point": [-3.0, 0.0, 2.0],
                "goal_points": [[3.0, 0.0, 2.0]]
            }),
        )
        .expect("ToolRuntime unified playtest_critic");
    assert_eq!(critic_unified["passed"], true);
    assert_eq!(critic_unified["ok"], true);

    // Legacy failures playtest_critic compatibility
    let critic_legacy = rt
        .call(
            "playtest_critic",
            json!({ "failures": [{ "error": "entity 99 not found" }] }),
        )
        .expect("ToolRuntime legacy playtest_critic");
    assert_eq!(critic_legacy["ok"], true);
    assert_eq!(critic_legacy["matched"], 1);
}

#[test]
fn schemars_json_schema_generation_smoke() {
    let schemas = [
        serde_json::to_string(&schema_for!(PlaceOnGroundRequest)).unwrap(),
        serde_json::to_string(&schema_for!(SnapAgainstWallRequest)).unwrap(),
        serde_json::to_string(&schema_for!(FillRoomLayoutRequest)).unwrap(),
        serde_json::to_string(&schema_for!(FillRoomLayoutReport)).unwrap(),
        serde_json::to_string(&schema_for!(WalkableClearanceRequest)).unwrap(),
        serde_json::to_string(&schema_for!(WalkableClearanceReport)).unwrap(),
        serde_json::to_string(&schema_for!(FrameCameraRequest)).unwrap(),
        serde_json::to_string(&schema_for!(AuditOverlapsRequest)).unwrap(),
        serde_json::to_string(&schema_for!(OverlapAuditReport)).unwrap(),
        serde_json::to_string(&schema_for!(PlacementReport)).unwrap(),
        serde_json::to_string(&schema_for!(PlaytestCriticRequest)).unwrap(),
        serde_json::to_string(&schema_for!(PlaytestCriticReport)).unwrap(),
    ];
    for s in schemas {
        assert!(!s.is_empty());
        assert!(s.contains("properties"));
    }
}

#[test]
fn regression_tool_runtime_fill_room_layout_id_roundtrip_with_despawn_gap() {
    let mut rt = ToolRuntime::new();
    // Spawn floor (id 1) and 3 temporary props (ids 2, 3, 4), then despawn 2..=4
    // so rt.world has an ID gap and rt.world.next_id (5) exceeds scene.next_entity_id.
    let _floor_id = rt
        .call(
            "spawn",
            json!({ "kind": "monolith", "x": 0.0, "y": -4.0, "z": 0.0, "scale": 8.0 }),
        )
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    for i in 0..3 {
        let tmp = rt
            .call(
                "spawn",
                json!({ "kind": "crystal", "x": i as f64, "y": 1.0, "z": 0.0, "scale": 1.0 }),
            )
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        rt.call("despawn", json!({ "id": tmp })).unwrap();
    }

    let fill_res = rt
        .call(
            "fill_room_layout",
            json!({
                "room_bounds_min": [-3.5, 0.0, -3.5],
                "room_bounds_max": [3.5, 3.0, 3.5],
                "items": [{
                    "name": "Desk",
                    "half_extents": [0.5, 0.4, 0.4],
                    "count": 3,
                    "placement_role": "wall"
                }]
            }),
        )
        .expect("ToolRuntime fill_room_layout with despawn gap");
    assert_eq!(fill_res["placed_count"], 3);
    let spawned_ids: Vec<u64> = fill_res["spawned_entity_ids"]
        .as_array()
        .expect("spawned_entity_ids array")
        .iter()
        .map(|v| v.as_u64().expect("u64 entity id"))
        .collect();
    assert_eq!(spawned_ids.len(), 3);

    for &eid in &spawned_ids {
        assert!(
            rt.world.get(eid as i32).is_some(),
            "spawned entity {eid} must exist in ToolRuntime::world"
        );
        // Elevate slightly and re-ground via ToolRuntime::call to verify roundtrip
        rt.call("set_transform", json!({ "id": eid, "y": 2.0 }))
            .expect("set_transform on spawned id");
        let ground_rep = rt
            .call("place_on_ground", json!({ "entity_id": eid }))
            .expect("follow-up place_on_ground on spawned id");
        assert_eq!(ground_rep["applied"], true);
    }

    let audit_res = rt
        .call("audit_overlaps", json!({ "entity_ids": spawned_ids }))
        .expect("follow-up audit_overlaps");
    assert_eq!(audit_res["ok"], true);
    assert_eq!(audit_res["checked_entities"], 3);
}

#[test]
fn regression_roofed_room_place_on_ground_and_snap_against_wall_stay_below_ceiling() {
    let mut scene = UnifiedScene::new("roofed_room");
    // Floor top at y = 0.0
    let floor_id = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.25, 0.0],
        [8.0, 0.25, 8.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Ceiling/roof slab occupying y in [3.0, 3.4]
    let _ceiling_id = spawn_box(
        &mut scene,
        "CeilingRoof",
        [0.0, 3.2, 0.0],
        [8.0, 0.2, 8.0],
        Quat::IDENTITY,
        &["ceiling"],
    );
    // North wall inside the room
    let wall_id = spawn_box(
        &mut scene,
        "NorthWall",
        [0.0, 1.5, -5.0],
        [6.0, 1.5, 0.25],
        Quat::IDENTITY,
        &["wall"],
    );
    // Prop inside room (wmax.y = 1.7 < ceiling bottom 3.0)
    let prop_id = spawn_box(
        &mut scene,
        "IndoorCrate",
        [0.0, 1.2, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );

    let ground_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: prop_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("place_on_ground inside roofed room");
    assert_eq!(ground_rep.support_entity_id, Some(floor_id.0));
    assert!(
        (ground_rep.new_translation[1] - 0.5).abs() < 0.02,
        "expected crate y=0.5 on floor (not roof), got {}",
        ground_rep.new_translation[1]
    );

    // Move prop up inside room and run snap_against_wall with keep_on_ground = true
    if let Some(ent) = scene.get_mut(prop_id) {
        ent.transform.translation = [0.0, 1.8, -1.0];
    }
    scene.propagate_transforms();
    let snap_rep = snap_against_wall(
        &mut scene,
        SnapAgainstWallRequest {
            entity_id: prop_id.0,
            direction: Some([0.0, 0.0, -1.0]),
            wall_entity_id: Some(wall_id.0),
            max_distance: Some(15.0),
            gap: 0.1,
            align_to_wall_normal: true,
            keep_on_ground: true,
        },
    )
    .expect("snap_against_wall inside roofed room");
    assert_eq!(snap_rep.support_entity_id, Some(wall_id.0));
    assert!(
        (snap_rep.new_translation[1] - 0.5).abs() < 0.02,
        "expected snapped crate y=0.5 on floor (not roof 3.9), got {}",
        snap_rep.new_translation[1]
    );
    assert!((snap_rep.new_translation[2] - (-4.15)).abs() < 0.03);
}

#[test]
fn regression_place_on_ground_25deg_ramp_flush_no_hover() {
    let mut scene = UnifiedScene::new("ramp_25deg");
    let angle = 25.0_f32.to_radians();
    let ramp_rot = Quat::from_rotation_z(angle);
    let ramp_half = [6.0, 0.25, 4.0];
    let ramp_id = spawn_box(
        &mut scene,
        "Ramp25",
        [0.0, 0.0, 0.0],
        ramp_half,
        ramp_rot,
        &["ramp"],
    );
    let prop_id = spawn_box(
        &mut scene,
        "RampCrate",
        [0.0, 4.0, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );

    let rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: prop_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: true,
            ignore_entities: Vec::new(),
        },
    )
    .expect("place on 25-deg ramp");
    assert_eq!(rep.support_entity_id, Some(ramp_id.0));
    assert!(rep.clearance_ok, "flush ramp contact must have zero overlap");

    let ramp_normal = (ramp_rot * Vec3::Y).normalize();
    let ramp_top_center = ramp_normal * ramp_half[1];
    let prop_center = Vec3::from_array(rep.new_translation);
    let center_dist_above_plane = (prop_center - ramp_top_center).dot(ramp_normal);
    assert!(
        (center_dist_above_plane - 0.5).abs() < 0.02,
        "expected center_dist_above_plane == 0.500 +- 0.02, got {center_dist_above_plane:.4}"
    );
}

#[test]
fn regression_non_finite_and_malformed_json_inputs_rejected() {
    let mut scene = UnifiedScene::new("nan_validation");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.5, 0.0],
        [5.0, 0.5, 5.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let _wall = spawn_box(
        &mut scene,
        "Wall",
        [0.0, 1.0, -3.0],
        [4.0, 1.0, 0.2],
        Quat::IDENTITY,
        &["wall"],
    );
    let prop_id = spawn_box(
        &mut scene,
        "Prop",
        [0.0, 2.0, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );

    let nan_ground = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: prop_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: f32::NAN,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    );
    assert!(nan_ground.is_err(), "offset_y = NaN must return Err");
    assert!(
        scene.entities[&prop_id].transform.translation[1].is_finite(),
        "scene transform must not be poisoned with NaN"
    );

    let nan_wall = snap_against_wall(
        &mut scene,
        SnapAgainstWallRequest {
            entity_id: prop_id.0,
            direction: Some([0.0, 0.0, -1.0]),
            wall_entity_id: None,
            max_distance: None,
            gap: f32::NAN,
            align_to_wall_normal: true,
            keep_on_ground: false,
        },
    );
    assert!(nan_wall.is_err(), "gap = NaN must return Err");

    let inf_critic = run_unified_playtest_critic(
        &scene,
        PlaytestCriticRequest {
            agent_radius: f32::INFINITY,
            ..Default::default()
        },
    );
    assert!(!inf_critic.passed);
    assert!(inf_critic.issues.iter().any(|i| i.code == "INVALID_INPUT"));

    let mut rt = ToolRuntime::new();
    rt.call(
        "spawn",
        json!({ "kind": "monolith", "x": 0.0, "y": -0.5, "z": 0.0, "scale": 2.0 }),
    )
    .unwrap();
    assert!(
        rt.call("audit_overlaps", json!({ "tolerance": "not_a_number" }))
            .is_err(),
        "malformed audit_overlaps args must return Err"
    );
    assert!(
        rt.call("playtest_critic", json!({ "agent_radius": "not_a_number" }))
            .is_err(),
        "malformed playtest_critic args must return Err"
    );
    // Empty object {} and null still work with defaults
    assert!(rt.call("audit_overlaps", json!({})).is_ok());
    assert!(rt.call("playtest_critic", serde_json::Value::Null).is_ok());
}

#[test]
fn regression_fill_room_layout_with_registered_prefab_and_long_hallway() {
    let mut scene = UnifiedScene::new("prefab_room");
    let _floor = spawn_box(
        &mut scene,
        "Floor",
        [0.0, -0.25, 0.0],
        [6.0, 0.25, 6.0],
        Quat::IDENTITY,
        &["floor"],
    );

    let mut tags = std::collections::BTreeSet::new();
    tags.insert("furniture".to_string());
    scene.prefabs.insert(
        "DeskPrefab".to_string(),
        PrefabDef {
            name: "DeskPrefab".to_string(),
            entities: vec![PrefabEntitySpec {
                name: "PrefabDesk".to_string(),
                parent_index: None,
                transform: Transform::default(),
                tags,
                mesh: Some(MeshRef {
                    asset_path: "prefab:desk".to_string(),
                    bounds_min: [-0.5, -0.4, -0.4],
                    bounds_max: [0.5, 0.4, 0.4],
                    ..Default::default()
                }),
                material: None,
                light: None,
                physics: Some(PhysicsComponentRef {
                    half_extents: [0.5, 0.4, 0.4],
                    ..Default::default()
                }),
            }],
        },
    );

    let rep = fill_room_layout(
        &mut scene,
        FillRoomLayoutRequest {
            room_entity_id: None,
            room_bounds_min: Some([-5.0, 0.0, -5.0]),
            room_bounds_max: Some([5.0, 3.0, 5.0]),
            layout_style: "perimeter".to_string(),
            items: vec![RoomLayoutItemSpec {
                name: "Desk".to_string(),
                asset_path: None,
                prefab_name: Some("DeskPrefab".to_string()),
                half_extents: [0.5, 0.4, 0.4],
                count: 3,
                placement_role: "wall".to_string(),
                tag: None,
            }],
            min_spacing: 0.35,
            walkable_corridor_width: 1.2,
            seed: 7,
        },
    )
    .expect("fill room layout with prefab");
    assert_eq!(rep.placed_count, 3);
    assert_eq!(rep.spawned_entity_ids.len(), 3);
    for id in &rep.spawned_entity_ids {
        let ent = scene.entities.get(&EntityId(*id)).expect("prefab spawned");
        assert_eq!(
            ent.prefab_instance.as_ref().map(|p| p.prefab_name.as_str()),
            Some("DeskPrefab")
        );
    }

    // Long straight open hallway (>40m) to verify verify_corridor step cap scales with distance
    let mut long_hall = UnifiedScene::new("long_hall");
    let _hall_floor = spawn_box(
        &mut long_hall,
        "LongFloor",
        [0.0, -0.25, 0.0],
        [25.0, 0.25, 3.0],
        Quat::IDENTITY,
        &["floor"],
    );
    let hall_rep = keep_walkable_clearance(
        &mut long_hall,
        WalkableClearanceRequest {
            start: [-22.0, 0.0, 0.0],
            goal: [22.0, 0.0, 0.0],
            min_clearance_radius: 0.45,
            agent_height: 1.8,
            agent_climb: 0.45,
            max_slope_deg: 46.0,
            movable_entity_ids: Vec::new(),
            auto_relocate: false,
        },
    )
    .expect("long hallway clearance");
    assert!(
        hall_rep.clear,
        "44m open straight hallway must pass verify_corridor: {:?}",
        hall_rep.notes
    );
}

#[test]
fn regression_near_ceiling_touching_ceiling_and_floor_embedded_place_on_ground() {
    let mut scene = UnifiedScene::new("near_ceil_and_embedded");
    // Floor1 occupies y in [-0.5, 0.0] (top = 0.0)
    let floor_id = spawn_box(
        &mut scene,
        "Floor1",
        [0.0, -0.25, 0.0],
        [6.0, 0.25, 6.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Ceil occupies y in [3.0, 3.4] (underside = 3.0, top = 3.4)
    let _ceil_id = spawn_box(
        &mut scene,
        "Ceil",
        [0.0, 3.2, 0.0],
        [6.0, 0.2, 6.0],
        Quat::IDENTITY,
        &["ceiling"],
    );

    // 1. NearCeil298: center y=2.48, wmax.y=2.98 (< 3.0 ceiling underside by 0.02)
    let near_ceil_id = spawn_box(
        &mut scene,
        "NearCeil298",
        [-2.0, 2.48, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let near_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: near_ceil_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("NearCeil298 place_on_ground");
    assert_eq!(near_rep.support_entity_id, Some(floor_id.0));
    assert!(
        (near_rep.new_translation[1] - 0.5).abs() < 1e-3,
        "NearCeil298 must snap onto Floor1 at y=0.500 (not Ceil 3.500), got {}",
        near_rep.new_translation[1]
    );

    // 2. TouchCeil300: center y=2.50, wmax.y=3.00 (touching ceiling underside)
    let touch_ceil_id = spawn_box(
        &mut scene,
        "TouchCeil300",
        [0.0, 2.50, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let touch_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: touch_ceil_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("TouchCeil300 place_on_ground");
    assert_eq!(touch_rep.support_entity_id, Some(floor_id.0));
    assert!(
        (touch_rep.new_translation[1] - 0.5).abs() < 1e-3,
        "TouchCeil300 must snap onto Floor1 at y=0.500 (not Ceil 3.500), got {}",
        touch_rep.new_translation[1]
    );

    // 3. Partially floor-embedded prop: center y=-0.1, wmax.y=0.4 inside Floor1 (-0.5..0.0) under Ceil (3.0..3.4)
    let embedded_id = spawn_box(
        &mut scene,
        "FloorEmbedded",
        [2.0, -0.1, 0.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let emb_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: embedded_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("FloorEmbedded place_on_ground");
    assert_eq!(emb_rep.support_entity_id, Some(floor_id.0));
    assert!(
        (emb_rep.new_translation[1] - 0.5).abs() < 1e-3,
        "FloorEmbedded must snap onto Floor1 at y=0.500, got {}",
        emb_rep.new_translation[1]
    );

    // 4. Deeply floor-embedded prop: center y=-0.35, wmax.y=0.15 inside Floor1 (-0.5..0.0) under Ceil (3.0..3.4)
    let deep_embedded_id = spawn_box(
        &mut scene,
        "DeepFloorEmbedded",
        [0.0, -0.35, 2.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let deep_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: deep_embedded_id.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("DeepFloorEmbedded place_on_ground");
    assert_eq!(deep_rep.support_entity_id, Some(floor_id.0));
    assert!(
        (deep_rep.new_translation[1] - 0.5).abs() < 1e-3,
        "DeepFloorEmbedded must snap onto Floor1 at y=0.500, got {}",
        deep_rep.new_translation[1]
    );
}

#[test]
fn regression_floor_embedded_prop_under_flush_prop_multistory_a4b() {
    let mut scene = UnifiedScene::new("multistory_a4b");
    // Floor1: y in [-0.5, 0.0]
    let _floor1 = spawn_box(
        &mut scene,
        "Floor1",
        [0.0, -0.25, 0.0],
        [6.0, 0.25, 6.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Floor2: y in [3.0, 3.4]
    let floor2 = spawn_box(
        &mut scene,
        "Floor2",
        [0.0, 3.2, 0.0],
        [6.0, 0.2, 6.0],
        Quat::IDENTITY,
        &["floor"],
    );
    // Roof: y in [6.4, 6.8]
    let _roof = spawn_box(
        &mut scene,
        "Roof",
        [0.0, 6.6, 0.0],
        [6.0, 0.2, 6.0],
        Quat::IDENTITY,
        &["ceiling"],
    );

    // TopProp placed on Floor2 via place_on_ground (settles at y ~ 3.8999999, bottom ~ 3.3999999)
    let top_prop = spawn_box(
        &mut scene,
        "TopProp",
        [0.0, 4.8, 2.0],
        [0.5, 0.5, 0.5],
        Quat::IDENTITY,
        &["prop"],
    );
    let top_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: top_prop.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("TopProp place_on_ground on Floor2");
    assert_eq!(top_rep.support_entity_id, Some(floor2.0));
    assert!((top_rep.new_translation[1] - 3.9).abs() < 1e-3);

    // EmbUnder spawned embedded inside Floor2 directly beneath TopProp
    let emb_under = spawn_box(
        &mut scene,
        "EmbUnder",
        [0.0, 3.25, 2.0],
        [0.4, 0.5, 0.4],
        Quat::IDENTITY,
        &["prop"],
    );
    let emb_rep = place_on_ground(
        &mut scene,
        PlaceOnGroundRequest {
            entity_id: emb_under.0,
            ray_start_height: None,
            max_ray_distance: None,
            offset_y: 0.0,
            align_to_normal: false,
            ignore_entities: Vec::new(),
        },
    )
    .expect("EmbUnder place_on_ground must exit Floor2 and stack on TopProp");

    assert_ne!(
        emb_rep.support_entity_id,
        Some(floor2.0),
        "EmbUnder must not snap to Floor2 underside: {emb_rep:?}"
    );
    assert_eq!(emb_rep.support_entity_id, Some(top_prop.0));
    let contact = emb_rep.contact_point.expect("contact_point");
    assert!(
        contact[1] >= 3.4,
        "contact_point[1] must be >= 3.4 (above Floor2), got {}",
        contact[1]
    );
    assert!(
        emb_rep.new_translation[1] >= 3.9,
        "new_translation[1] must be >= 3.9, got {}",
        emb_rep.new_translation[1]
    );
    assert!(
        (emb_rep.new_translation[1] - 4.9).abs() < 1e-2,
        "expected EmbUnder stacked cleanly on TopProp at y~4.900, got {}",
        emb_rep.new_translation[1]
    );
    assert!(
        emb_rep.clearance_ok,
        "EmbUnder clearance_ok must be true, got {:?}",
        emb_rep
    );
}
