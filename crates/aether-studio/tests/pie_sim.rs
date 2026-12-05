use aether_core::world_doc::{
    AudioSourceRef, MeshRef, NavAgentRef, PhysicsComponentRef, ScriptComponentRef, Transform,
};
use aether_studio::{
    BackendPreference, GamepadSnapshot, InputBridge, MockDialogBridge, PieSubsystem, StudioApp,
    StudioConfig, StudioTab, SyntheticInputOverride, UiInputState,
};
use glam::{Quat, Vec3};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "aether_studio_test_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn xinput_poll_when_unplugged_never_panics() {
    let slots = InputBridge::poll_all_xinput_slots();
    assert_eq!(slots.len(), 4);
    let mut bridge = InputBridge::new();
    let _ = bridge.poll_gamepad();
}

#[test]
fn pie_enter_step_physics_nav_audio_script_and_clean_snapshot_restore() {
    let dir = temp_test_dir("pie_sim");
    let script_path = dir.join("pie_actor.aetherscript");
    std::fs::write(
        &script_path,
        r#"
on begin_play {
    emit_event("pie_actor_begin");
    play_sound("chime");
}
on tick {
    emit_event("pie_actor_tick");
}
on input("jump") {
    emit_event("pie_actor_jump");
    play_sound("footstep");
}
"#,
    )
    .expect("write pie script");

    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");

    // Seed PIE test entities: Player, Low Wall (for cover/mantle), Dynamic Crate, NavAgent, AudioEmitter
    let root = app.host.unified().root_entity_id;
    let (player_id, crate_id, nav_id) = {
        let bridge = app.host.unified_mut();

        let player = bridge.scene.spawn("PlayerActor");
        if let Some(ent) = bridge.scene.get_mut(player) {
            ent.transform = Transform::from_trs(Vec3::new(0.0, 0.55, 2.0), Quat::IDENTITY, Vec3::ONE);
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:capsule".to_string(),
                ..Default::default()
            });
            ent.tags.insert("player".to_string());
            ent.script = Some(ScriptComponentRef {
                script_id: "pie_actor".to_string(),
                source_path: Some(script_path.display().to_string()),
                asset_id: None,
                enabled: true,
                vars: Default::default(),
            });
        }
        bridge.scene.reparent(player, Some(root));

        let low_wall = bridge.scene.spawn("CoverWall");
        if let Some(ent) = bridge.scene.get_mut(low_wall) {
            ent.transform = Transform::from_trs(
                Vec3::new(0.0, 0.15, -0.5),
                Quat::IDENTITY,
                Vec3::new(2.0, 1.05, 0.4),
            );
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                ..Default::default()
            });
        }
        bridge.scene.reparent(low_wall, Some(root));

        let dyn_crate = bridge.scene.spawn("PhysicsCrate");
        if let Some(ent) = bridge.scene.get_mut(dyn_crate) {
            ent.transform = Transform::from_trs(Vec3::new(3.0, 2.5, 0.0), Quat::IDENTITY, Vec3::ONE);
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                ..Default::default()
            });
            ent.physics = Some(PhysicsComponentRef {
                body_type: "Dynamic".to_string(),
                collider_shape: "Box".to_string(),
                half_extents: [0.5, 0.5, 0.5],
                mass: 5.0,
                ..Default::default()
            });
        }
        bridge.scene.reparent(dyn_crate, Some(root));

        let nav_ent = bridge.scene.spawn("PatrolBot");
        if let Some(ent) = bridge.scene.get_mut(nav_ent) {
            ent.transform =
                Transform::from_trs(Vec3::new(-2.0, -0.25, 0.0), Quat::IDENTITY, Vec3::splat(0.5));
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                ..Default::default()
            });
            ent.nav = Some(NavAgentRef {
                max_speed: 4.5,
                target: Some([2.0, -0.25, 0.0]),
                ..Default::default()
            });
            ent.audio = Some(AudioSourceRef {
                clip_or_preset: "chime".to_string(),
                ..Default::default()
            });
        }
        bridge.scene.reparent(nav_ent, Some(root));

        bridge.scene.propagate_transforms();
        (player, dyn_crate, nav_ent)
    };
    app.outliner.sync_from_host(&app.host);

    let pre_hash = app.host.unified().deterministic_scene_hash();
    let pre_undo_len = app.host.unified().editor.history.undo_len();
    let pre_cam = app.viewport.camera.clone();
    let pre_crate_y = app
        .host
        .unified()
        .scene
        .get(crate_id)
        .expect("crate exists")
        .transform
        .translation[1];

    // Enter PIE
    app.enter_pie().expect("enter PIE");
    assert!(app.pie.active);
    assert!(app.pie.pre_pie_snapshot.is_some());
    assert_eq!(app.active_tab, StudioTab::SceneViewport);
    if let Some(r) = app.viewport.active_renderer_mut() {
        assert!(r.gizmo_state().is_none(), "gizmo must be suppressed in PIE");
    }

    // Drive forward + jump + gamepad input via SyntheticInputOverride
    let mut keys = BTreeSet::new();
    keys.insert(0x57); // W
    let mut just = BTreeSet::new();
    just.insert(0x20); // Space
    app.set_synthetic_input(Some(SyntheticInputOverride {
        pressed_keys: keys.clone(),
        just_pressed_keys: just,
        mouse_dx: 12.0,
        mouse_dy: 0.0,
        gamepad: Some(GamepadSnapshot {
            connected: true,
            controller_index: 0,
            left_stick: [0.0, 0.6],
            a: true,
            ..Default::default()
        }),
    }));

    for i in 0..15 {
        let _ = app
            .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("step PIE frame");
        if i == 0 {
            // Clear just_pressed jump after first frame
            app.set_synthetic_input(Some(SyntheticInputOverride {
                pressed_keys: keys.clone(),
                just_pressed_keys: BTreeSet::new(),
                mouse_dx: 0.0,
                mouse_dy: 0.0,
                gamepad: Some(GamepadSnapshot {
                    connected: true,
                    controller_index: 0,
                    left_stick: [0.2, 0.8],
                    ..Default::default()
                }),
            }));
        }
    }

    assert!(app.pie.gamepad_connected);
    assert!(
        app.subsystem::<PieSubsystem>()
            .expect("PieSubsystem")
            .telemetry
            .gamepad_connected
    );

    // Exercise crouch with 'C' (0x43)
    let mut crouch_keys = BTreeSet::new();
    crouch_keys.insert(0x43);
    app.set_synthetic_input(Some(SyntheticInputOverride {
        pressed_keys: crouch_keys,
        gamepad: Some(GamepadSnapshot {
            connected: true,
            controller_index: 0,
            ..Default::default()
        }),
        ..Default::default()
    }));
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step crouch frame");

    {
        let pie_sub = app.subsystem::<PieSubsystem>().expect("PieSubsystem");
        assert!(
            pie_sub.controller.crouching,
            "C key must engage CharacterController crouch"
        );
        assert!(
            pie_sub.telemetry.player_pos[2] < 2.0,
            "forward W + stick input must move player from z=2.0 (got {:?})",
            pie_sub.telemetry.player_pos
        );
        assert!(pie_sub.telemetry.physics_bodies >= 2);
        assert!(pie_sub.telemetry.navmesh_polys > 0);
        assert_eq!(pie_sub.telemetry.audio_backend, "HeadlessNull");
        assert!(pie_sub.telemetry.audio_frames_rendered > 0);
        assert!(pie_sub.telemetry.script_actions_executed >= 2);
        assert!(pie_sub
            .telemetry
            .script_events
            .iter()
            .any(|e| e == "pie_actor_begin"));
        assert!(pie_sub
            .telemetry
            .script_events
            .iter()
            .any(|e| e == "pie_actor_jump"));
        assert!(pie_sub.telemetry.gamepad_connected);
    }

    // Dynamic crate must have fallen under gravity during PIE
    let post_crate_y = app
        .host
        .unified()
        .scene
        .get(crate_id)
        .expect("crate exists")
        .transform
        .translation[1];
    assert!(
        post_crate_y < pre_crate_y,
        "dynamic PhysicsWorld body must fall during PIE ({pre_crate_y} -> {post_crate_y})"
    );
    let _ = (player_id, nav_id);

    // Pause and Step single tick
    app.toggle_pie_pause();
    assert!(app.pie.paused);
    let elapsed_before_pause = app.pie.elapsed_sec;
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("paused frame");
    assert!((app.pie.elapsed_sec - elapsed_before_pause).abs() < 1e-6);
    let _ = app.step_pie_tick(1.0 / 60.0).expect("step single PIE tick");
    assert!(app.pie.elapsed_sec > elapsed_before_pause);

    app.set_synthetic_input(None);

    // Exit PIE and verify exact deterministic snapshot restore & zero UndoStack pollution
    app.exit_pie().expect("exit PIE");
    assert!(!app.pie.active);
    assert_eq!(
        app.host.unified().deterministic_scene_hash(),
        pre_hash,
        "PIE exit must deterministically restore pre-PIE UnifiedScene"
    );
    assert_eq!(
        app.host.unified().editor.history.undo_len(),
        pre_undo_len,
        "PIE simulation must NOT pollute UndoStack"
    );
    assert_eq!(app.viewport.camera, pre_cam);

    app.sync_gpu().expect("resync GPU after PIE exit");

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn pie_gates_editor_mutations_undo_stack_esc_exit_and_gamepad_deadzone() {
    let dir = temp_test_dir("pie_regressions");
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");

    // Push one legitimate pre-PIE UndoEntry so both undo_len and redo_len can be verified strictly
    let root = app.host.unified().root_entity_id;
    let extra_id = app
        .outliner
        .spawn_primitive(&mut app.host, aether_studio::PrimitiveKind::Cube, Some(root))
        .expect("spawn pre-PIE cube");
    app.outliner.select_single(&mut app.host, Some(extra_id));
    let _ = app
        .outliner
        .spawn_primitive(&mut app.host, aether_studio::PrimitiveKind::Sphere, Some(root))
        .expect("spawn second cube");
    assert!(app.undo().expect("create 1 redo entry"));
    app.outliner.select_single(&mut app.host, Some(extra_id));

    let pre_hash = app.host.unified().deterministic_scene_hash();
    let pre_count = app.host.unified().scene.len();
    let pre_undo_len = app.host.unified().editor.history.undo_len();
    let pre_redo_len = app.host.unified().editor.history.redo_len();
    assert_eq!(pre_undo_len, 1);
    assert_eq!(pre_redo_len, 1);

    // Verify InputBridge::poll_gamepad() enforces 0.24 radial deadzone on SyntheticInputOverride
    let mut bridge = InputBridge::new();
    bridge.set_synthetic_override(Some(SyntheticInputOverride {
        gamepad: Some(GamepadSnapshot {
            connected: true,
            controller_index: 0,
            left_stick: [0.08, 0.08], // radial magnitude ~0.113 < 0.24
            right_stick: [-0.1, 0.1], // radial magnitude ~0.141 < 0.24
            ..Default::default()
        }),
        ..Default::default()
    }));
    let filtered = bridge.poll_gamepad();
    assert_eq!(filtered.left_stick, [0.0, 0.0]);
    assert_eq!(filtered.right_stick, [0.0, 0.0]);

    // Populate UI hit regions before entering PIE
    app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("pre-PIE frame");

    app.enter_pie().expect("enter PIE");
    assert!(app.pie.active);

    // 1. Sub-deadzone synthetic gamepad stick [0.08, 0.08] must produce zero planar displacement
    app.set_synthetic_input(Some(SyntheticInputOverride {
        gamepad: Some(GamepadSnapshot {
            connected: true,
            controller_index: 0,
            left_stick: [0.08, 0.08],
            ..Default::default()
        }),
        ..Default::default()
    }));
    app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("first PIE frame");
    let start_pos = app
        .subsystem::<PieSubsystem>()
        .expect("PieSubsystem")
        .telemetry
        .player_pos;
    for _ in 0..15 {
        app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("step sub-deadzone PIE frame");
    }
    let after_deadzone_pos = app
        .subsystem::<PieSubsystem>()
        .expect("PieSubsystem")
        .telemetry
        .player_pos;
    let planar_disp = (after_deadzone_pos[0] - start_pos[0])
        .hypot(after_deadzone_pos[2] - start_pos[2]);
    assert!(
        planar_disp < 1e-5,
        "sub-deadzone stick [0.08, 0.08] must yield zero planar displacement, got {planar_disp}"
    );
    app.set_synthetic_input(None);

    // 2. Clicking editor mutation UI buttons during active PIE must NOT mutate scene or UndoStack
    for btn_id in [
        "outliner.spawn_cube",
        "outliner.duplicate",
        "outliner.delete",
        "details.field.name",
        "details.field.visible",
        "details.add_menu",
        "tb.undo",
        "tb.redo",
        "tb.move",
        "tb.rot",
    ] {
        if let Some(rect) = app
            .ui
            .hit_regions
            .iter()
            .find(|r| r.id == btn_id)
            .map(|r| r.rect)
        {
            app.step_headless_frame(
                UiInputState {
                    mouse_x: rect.x + 4.0,
                    mouse_y: rect.y + 4.0,
                    left_clicked: true,
                    left_down: true,
                    ..Default::default()
                },
                1.0 / 60.0,
            )
            .unwrap_or_else(|e| panic!("click {btn_id} during PIE: {e}"));
        }
        assert_eq!(
            app.host.unified().editor.history.undo_len(),
            pre_undo_len,
            "clicking {btn_id} during PIE must not push UndoStack"
        );
        assert_eq!(
            app.host.unified().editor.history.redo_len(),
            pre_redo_len,
            "clicking {btn_id} during PIE must not alter redo_len"
        );
        assert_eq!(
            app.host.unified().scene.len(),
            pre_count,
            "clicking {btn_id} during PIE must not spawn or delete entities"
        );
    }

    // Programmatic editor mutation entrypoints must also be gated during PIE
    assert!(!app.undo().expect("undo gated during PIE"));
    assert!(!app.redo().expect("redo gated during PIE"));
    assert!(app.open_aether_path(&dir.join("missing.aether")).is_err());
    assert!(app.import_asset_dialog().is_err());
    app.drop_queue.push(dir.join("dropped.aether"));
    let drop_res = app.process_drop_queue();
    assert_eq!(drop_res.len(), 1);
    assert!(!drop_res[0].ok);
    assert_eq!(
        app.handle_viewport_left_down(640.0, 360.0, false)
            .expect("viewport click during PIE"),
        None
    );

    // 3. Pressing Esc (VK_ESCAPE = 0x1B) in step_headless_frame must cleanly exit PIE
    let mut esc_keys = BTreeSet::new();
    esc_keys.insert(0x1B);
    app.step_headless_frame(
        UiInputState {
            just_pressed_keys: esc_keys,
            ..Default::default()
        },
        1.0 / 60.0,
    )
    .expect("Esc key in step_headless_frame");
    assert!(
        !app.pie.active,
        "VK_ESCAPE (0x1B) in step_headless_frame must exit PIE"
    );
    assert_eq!(app.host.unified().deterministic_scene_hash(), pre_hash);
    assert_eq!(app.host.unified().editor.history.undo_len(), pre_undo_len);
    assert_eq!(app.host.unified().editor.history.redo_len(), pre_redo_len);
    assert_eq!(app.host.unified().scene.len(), pre_count);

    // Confirm subsequent frame after Esc exit continues cleanly without quitting
    app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("frame after Esc exit");

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn static_nav_carving_obstacle_stays_stationary_while_carving_navmesh() {
    let dir = temp_test_dir("pie_static_carver");
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");

    let root = app.host.unified().root_entity_id;
    let carver_pos = [4.0, 0.5, 4.0];
    let carver_id = {
        let bridge = app.host.unified_mut();
        let floor = bridge.scene.spawn("GroundFloor");
        if let Some(ent) = bridge.scene.get_mut(floor) {
            ent.transform = Transform::from_trs(
                Vec3::new(0.0, -0.5, 0.0),
                Quat::IDENTITY,
                Vec3::new(24.0, 0.25, 24.0),
            );
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
        }
        bridge.scene.reparent(floor, Some(root));

        let carver = bridge.scene.spawn("StaticNavCarver");
        if let Some(ent) = bridge.scene.get_mut(carver) {
            ent.transform = Transform::from_trs(
                Vec3::from_array(carver_pos),
                Quat::IDENTITY,
                Vec3::new(4.0, 2.5, 4.0),
            );
            ent.mesh = Some(MeshRef {
                asset_path: "primitive:cube".to_string(),
                bounds_min: [-0.5, -0.5, -0.5],
                bounds_max: [0.5, 0.5, 0.5],
                ..Default::default()
            });
            ent.nav = Some(NavAgentRef {
                max_speed: 0.0,
                carves_navmesh: true,
                target: None,
                ..Default::default()
            });
        }
        bridge.scene.reparent(carver, Some(root));
        bridge.scene.propagate_transforms();
        carver
    };

    app.enter_pie().expect("enter PIE");
    for _ in 0..20 {
        app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("step PIE");
    }

    let pos_after = app
        .host
        .unified()
        .scene
        .get(carver_id)
        .expect("carver entity exists")
        .transform
        .translation;
    assert_eq!(
        pos_after, carver_pos,
        "static carves_navmesh obstacle with max_speed=0 and target=None must not drift"
    );

    let pie_sub = app.subsystem::<PieSubsystem>().expect("PieSubsystem");
    assert!(
        !pie_sub.nav_agents.iter().any(|&(eid, _, _)| eid == carver_id),
        "static carving obstacle must not be registered in moving nav_agents"
    );
    let navmesh = pie_sub.navmesh.as_ref().expect("PIE NavMesh3D built");
    let floor_y = pie_sub.floor_y.unwrap_or(-0.375);
    assert!(
        navmesh
            .nearest_poly(Vec3::new(-4.0, floor_y, -4.0), Vec3::new(0.5, 0.5, 0.5))
            .is_some(),
        "open floor away from obstacle must remain walkable"
    );
    assert!(
        navmesh
            .nearest_poly(Vec3::new(4.0, floor_y, 4.0), Vec3::new(0.1, 0.3, 0.1))
            .is_none(),
        "static carving obstacle footprint must be carved out of NavMesh3D"
    );

    app.exit_pie().expect("exit PIE");
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}
