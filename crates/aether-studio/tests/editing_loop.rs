//! The core editing loop driven through the Studio's own input handling: keys, clicks and typing
//! go in as frames, and the scene is checked.

use aether_core::world_doc::{EntityId, MeshRef};
use aether_render::{GizmoAxis, GizmoMode};
use aether_studio::{BackendPreference, MockDialogBridge, StudioApp, StudioConfig, UiInputState};
use std::path::PathBuf;
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;
const CTRL: u32 = 0x11;
const ESCAPE: u32 = 0x1B;
const DELETE: u32 = 0x2E;

struct Studio {
    app: StudioApp,
    dir: PathBuf,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn studio(tag: &str) -> Studio {
    let dir = std::env::temp_dir().join(format!("aether_editing_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        open_panels: vec!["all".to_string()],
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )
    .unwrap();
    app.viewport.open_offscreen(&app.config).unwrap();
    app.command("scene_new", serde_json::json!({"discard": true}));
    Studio { app, dir }
}

fn frame(app: &mut StudioApp, input: UiInputState) {
    app.step_headless_frame(input, DT).unwrap();
}

fn press(app: &mut StudioApp, vk: u32, ctrl: bool) {
    let mut input = UiInputState {
        ctrl,
        ..Default::default()
    };
    input.just_pressed_keys.insert(vk);
    input.pressed_keys.insert(vk);
    if ctrl {
        input.pressed_keys.insert(CTRL);
    }
    frame(app, input);
}

/// Click a control, scrolling the details panel until it shows.
fn click(app: &mut StudioApp, id: &str) {
    app.details.scroll = 0;
    frame(app, UiInputState::default());
    let rect = loop {
        if let Some(r) = app.ui.hit_regions.iter().find(|r| r.id == id) {
            break r.rect;
        }
        app.details.scroll += 3;
        assert!(app.details.scroll < 300, "no control {id}");
        frame(app, UiInputState::default());
    };
    frame(
        app,
        UiInputState {
            mouse_x: rect.x + 3.0,
            mouse_y: rect.y + 3.0,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
    );
}

fn type_enter(app: &mut StudioApp, text: &str) {
    frame(
        app,
        UiInputState {
            typed_chars: text.chars().collect(),
            enter: true,
            ..Default::default()
        },
    );
}

fn spawn(app: &mut StudioApp, at: [f32; 3]) -> EntityId {
    let out = app
        .run_command("spawn", serde_json::json!({"kind": "cube", "position": at}))
        .unwrap();
    EntityId(out["id"].as_u64().unwrap())
}

fn position(app: &StudioApp, id: EntityId) -> [f32; 3] {
    app.host
        .unified()
        .scene
        .get(id)
        .unwrap()
        .transform
        .translation
}

/// Catches: shortcuts not reaching commands, a palette that cannot run a command with arguments,
/// and Escape quitting the program.
#[test]
fn keys_and_palette_drive_the_command_system() {
    let mut s = studio("keys");
    let app = &mut s.app;
    let empty = app.host.unified().scene.len();

    press(app, u32::from(b'P'), true);
    assert!(app.palette.open);
    type_enter(app, "place actor");
    assert_eq!(app.palette.arguments_for, Some("spawn"));
    type_enter(app, "kind=cube position=[1, 0, 2] name=Left Crate");
    assert!(!app.palette.open, "{:?}", app.palette.error);
    assert_eq!(app.host.unified().scene.len(), empty + 1);
    let id = app.outliner.primary_selection.unwrap();
    assert_eq!(app.host.unified().scene.get(id).unwrap().name, "Left Crate");
    assert_eq!(position(app, id), [1.0, 0.0, 2.0]);

    press(app, u32::from(b'D'), true);
    press(app, u32::from(b'D'), true);
    assert_eq!(app.host.unified().scene.len(), empty + 3);
    press(app, u32::from(b'A'), true);
    press(app, u32::from(b'G'), true);
    assert_eq!(app.host.unified().scene.len(), empty + 4, "group");
    press(app, u32::from(b'Z'), true);
    assert_eq!(app.host.unified().scene.len(), empty + 3);
    press(app, u32::from(b'Y'), true);
    assert_eq!(app.host.unified().scene.len(), empty + 4);
    press(app, DELETE, false);
    assert_eq!(app.host.unified().scene.len(), empty);
    press(app, u32::from(b'Z'), true);
    assert_eq!(app.host.unified().scene.len(), empty + 4);

    press(app, u32::from(b'A'), true);
    press(app, ESCAPE, false);
    assert!(app.outliner.selection.is_empty(), "Escape deselects");
    assert!(!app.should_quit(), "Escape must not quit");

    // A bad argument stays in the palette and changes nothing.
    press(app, u32::from(b'P'), true);
    type_enter(app, "spawn");
    type_enter(app, "kind=teapot");
    assert!(app.palette.open && app.palette.error.is_some());
    assert_eq!(app.host.unified().scene.len(), empty + 4);
}

/// Catches: details edits skipping validation, not reaching the whole selection, not being
/// undoable, or typing leaking into shortcuts.
#[test]
fn details_panel_edits_validate_and_undo() {
    let mut s = studio("details");
    let app = &mut s.app;
    let a = spawn(app, [0.0, 0.0, 0.0]);
    let b = spawn(app, [3.0, 0.0, 0.0]);
    app.run_command("select", serde_json::json!({"ids": [a.0, b.0]}))
        .unwrap();

    click(app, "details.field.transform.scale");
    type_enter(app, "2, 3, 4");
    for id in [a, b] {
        let t = app.host.unified().scene.get(id).unwrap().transform;
        assert_eq!(t.scale, [2.0, 3.0, 4.0]);
    }
    assert_eq!(position(app, b), [3.0, 0.0, 0.0], "other fields untouched");

    click(app, "details.field.transform.scale");
    // Typing a shortcut letter into a field must stay text.
    let mut input = UiInputState {
        typed_chars: vec!['w'],
        ..Default::default()
    };
    input.just_pressed_keys.insert(DELETE);
    frame(app, input);
    assert!(app.host.unified().scene.get(a).is_some());
    type_enter(app, "");
    assert!(app.details.error.is_some(), "text is not a vector");
    press(app, ESCAPE, false);
    assert!(!app.details.is_typing());

    assert!(app.undo().unwrap());
    for id in [a, b] {
        let t = app.host.unified().scene.get(id).unwrap().transform;
        assert_eq!(t.scale, [1.0, 1.0, 1.0]);
    }

    app.run_command("select", serde_json::json!({"ids": [a.0]}))
        .unwrap();
    click(app, "details.add_menu");
    click(app, "details.add.light");
    assert!(app.host.unified().scene.get(a).unwrap().light.is_some());
    click(app, "details.remove.light");
    assert!(app.host.unified().scene.get(a).unwrap().light.is_none());
    assert!(app.undo().unwrap());
    assert!(app.host.unified().scene.get(a).unwrap().light.is_some());
}

/// Catches: the gizmo moving only the primary object, ignoring local space, or pushing more than
/// one undo step per drag.
#[test]
fn gizmo_drags_the_selection_in_world_and_local_space() {
    let mut s = studio("gizmo");
    let app = &mut s.app;
    let a = spawn(app, [-1.0, 0.0, 0.0]);
    let b = spawn(app, [1.0, 0.0, 0.0]);
    // The primary faces along -Z: its local X is world -Z.
    app.run_command(
        "set",
        serde_json::json!({"ids": [b.0], "field": "transform.rotation_deg", "value": [0.0, 90.0, 0.0]}),
    )
    .unwrap();
    app.run_command("select", serde_json::json!({"ids": [a.0, b.0]}))
        .unwrap();
    app.gizmo.set_mode(GizmoMode::Translate);
    app.gizmo.snap_enabled = false;
    let steps = app.host.unified().editor.history.undo_len();
    let camera = app.viewport.camera.to_render_camera();

    app.gizmo
        .begin_drag_on_axis(
            &mut app.host,
            &camera,
            b,
            GizmoAxis::X,
            [600.0, 360.0],
            (1280, 720),
        )
        .unwrap();
    for x in [640.0, 700.0, 760.0] {
        app.gizmo
            .update_drag(&mut app.host, &camera, x, 360.0, 1280, 720)
            .unwrap();
    }
    app.gizmo.end_drag(&mut app.host).unwrap();
    let (moved_a, moved_b) = (position(app, a), position(app, b));
    let dx = moved_b[0] - 1.0;
    assert!(dx.abs() > 0.05, "no movement: {moved_b:?}");
    assert!((moved_a[0] - (-1.0 + dx)).abs() < 1e-4, "{moved_a:?}");
    assert!(
        moved_b[1].abs() < 1e-5 && moved_b[2].abs() < 1e-5,
        "{moved_b:?}"
    );
    assert_eq!(app.host.unified().editor.history.undo_len(), steps + 1);
    assert!(app.undo().unwrap());
    assert_eq!(position(app, a), [-1.0, 0.0, 0.0]);

    app.toggle_space();
    app.run_command("select", serde_json::json!({"ids": [a.0, b.0]}))
        .unwrap();
    app.gizmo
        .begin_drag_on_axis(
            &mut app.host,
            &camera,
            b,
            GizmoAxis::X,
            [600.0, 360.0],
            (1280, 720),
        )
        .unwrap();
    app.gizmo
        .update_drag(&mut app.host, &camera, 700.0, 330.0, 1280, 720)
        .unwrap();
    app.gizmo.end_drag(&mut app.host).unwrap();
    let local = position(app, b);
    assert!(
        (local[0] - 1.0).abs() < 1e-4,
        "local X is not world X: {local:?}"
    );
    assert!(
        local[2].abs() > 0.05,
        "no movement along local X: {local:?}"
    );
}

/// Catches: box selection not working from mouse input, and older panels' direct writes escaping
/// undo.
#[test]
fn box_select_and_panel_writes_are_covered() {
    let mut s = studio("box");
    let app = &mut s.app;
    let a = spawn(app, [-1.0, 0.0, 0.0]);
    let b = spawn(app, [1.0, 0.0, 0.0]);
    app.run_command("select_none", serde_json::json!({}))
        .unwrap();
    app.viewport.camera.target = [0.0, 0.0, 0.0];
    app.viewport.camera.yaw_rad = 0.0;
    app.viewport.camera.pitch_rad = 0.35;
    app.viewport.camera.distance = 8.0;
    app.mark_force_resync();
    frame(app, UiInputState::default());

    let (w, h) = app.viewport.current_size;
    let view = app.layout_for(w, h).viewport;
    let start = [view.x + 20.0, view.y + 60.0];
    let end = [view.right() - 20.0, view.bottom() - 20.0];
    assert_eq!(
        app.handle_viewport_left_down(start[0], start[1], false)
            .unwrap(),
        None,
        "the corner is empty"
    );
    frame(
        app,
        UiInputState {
            mouse_x: end[0],
            mouse_y: end[1],
            left_released: true,
            ..Default::default()
        },
    );
    assert!(
        app.outliner.selection.contains(&a) && app.outliner.selection.contains(&b),
        "{:?}",
        app.outliner.selection
    );

    // A write straight into the scene, as the older tool panels do.
    app.host.unified_mut().scene.get_mut(a).unwrap().mesh = Some(MeshRef {
        asset_path: "primitive:orb".to_string(),
        ..Default::default()
    });
    frame(app, UiInputState::default());
    assert!(app.undo().unwrap());
    let mesh = app
        .host
        .unified()
        .scene
        .get(a)
        .unwrap()
        .mesh
        .clone()
        .unwrap();
    assert_ne!(mesh.asset_path, "primitive:orb");
    assert!(app.host.unified().scene.get(b).is_some());
}

/// Catches: closing or starting a new scene silently throwing away work, and save losing the path.
#[test]
fn unsaved_work_is_guarded() {
    let mut s = studio("guard");
    let scene = s.dir.join("level.aether");
    let app = &mut s.app;
    let a = spawn(app, [0.0, 1.0, 0.0]);

    assert!(!app.request_quit(), "first close must ask");
    assert!(app.recovery_path().exists(), "no recovery copy");

    press(app, u32::from(b'N'), true);
    assert!(
        app.host.unified().scene.get(a).is_some(),
        "first New must ask"
    );
    assert!(app.unsaved.is_some(), "no prompt");
    app.resolve_unsaved(aether_studio::guard::UnsavedChoice::Cancel);

    app.save_aether_path(&scene).unwrap();
    assert!(!app.host.unified().editor.is_dirty());
    frame(app, UiInputState::default());
    press(app, u32::from(b'N'), true);
    assert!(app.host.unified().scene.get(a).is_none(), "a clean scene must start the new one at once");
    app.open_aether_path(&scene).unwrap();
    assert_eq!(position(app, a), [0.0, 1.0, 0.0]);
    assert!(app.request_quit(), "a clean scene closes at once");
}

/// Catches: outliner buttons editing the scene behind the command system's back (no named undo
/// step, or no undo at all).
#[test]
fn outliner_buttons_run_the_same_commands() {
    let mut s = studio("outliner");
    let before = s.app.host.unified().scene.len();
    click(&mut s.app, "outliner.spawn_cube");
    assert_eq!(s.app.host.unified().scene.len(), before + 1);
    let id = s.app.outliner.primary_selection.unwrap();
    click(&mut s.app, "outliner.duplicate");
    assert_eq!(s.app.host.unified().scene.len(), before + 2);
    click(&mut s.app, &format!("outliner.vis.{}", id.0));
    assert!(!s.app.host.unified().scene.get(id).unwrap().visible);
    click(&mut s.app, "outliner.delete");
    assert_eq!(s.app.host.unified().scene.len(), before + 1);
    let history = &s.app.host.unified().editor.history;
    assert_eq!(history.undo_len(), 4, "one step per button");
    for _ in 0..4 {
        assert!(s.app.undo().unwrap());
    }
    assert_eq!(s.app.host.unified().scene.len(), before);
}

/// Catches: a discard request staying armed after more work, and a dropped or browsed scene file
/// replacing unsaved work without asking.
#[test]
fn discard_must_be_asked_again_after_more_work() {
    let mut s = studio("rearm");
    let saved = s.dir.join("saved.aether");
    let app = &mut s.app;
    app.save_aether_path(&saved).unwrap();
    let a = spawn(app, [0.0, 1.0, 0.0]);
    press(app, u32::from(b'N'), true);
    let b = spawn(app, [2.0, 1.0, 0.0]);
    press(app, u32::from(b'N'), true);
    assert!(app.host.unified().scene.get(b).is_some(), "stale arming");
    app.resolve_unsaved(aether_studio::guard::UnsavedChoice::Cancel);

    spawn(app, [4.0, 1.0, 0.0]);
    app.drop_queue.push(saved.clone());
    let first = app.process_drop_queue();
    assert!(!first[0].ok);
    assert!(
        app.host.unified().scene.get(a).is_some(),
        "dropped over work"
    );
    assert!(app.unsaved.is_some(), "a dropped scene must open the prompt");
    app.resolve_unsaved(aether_studio::guard::UnsavedChoice::Discard);
    assert!(app.host.unified().scene.get(a).is_none());
}

/// Catches: the open command palette letting clicks reach the panels beneath it, or not being
/// drawn at all outside the viewport tab.
#[test]
fn the_palette_is_modal() {
    let mut s = studio("modal");
    let app = &mut s.app;
    frame(app, UiInputState::default());
    let under = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == "outliner.spawn_cube")
        .unwrap()
        .rect;
    let before = app.host.unified().scene.len();
    press(app, u32::from(b'P'), true);
    frame(
        app,
        UiInputState {
            mouse_x: under.x + 3.0,
            mouse_y: under.y + 3.0,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
    );
    assert_eq!(app.host.unified().scene.len(), before, "click went through");
    app.active_tab = aether_studio::StudioTab::Profiler;
    type_enter(app, "place actor");
    assert_eq!(app.palette.arguments_for, Some("spawn"));
}

/// Catches: a playing sequence filling the undo history with one entry per frame, and snap values
/// set by command being overwritten by the gizmo's own.
#[test]
fn playback_is_not_history_and_snap_commands_reach_the_gizmo() {
    let mut s = studio("playback");
    let app = &mut s.app;
    let id = spawn(app, [0.0, 1.0, 0.0]);
    app.outliner.select_single(&mut app.host, Some(id));
    let depth = app.host.unified().editor.history.undo_len();
    app.anim_sequencer.playing = true;
    for i in 0..20 {
        let bridge = app.host.unified_mut();
        bridge.scene.get_mut(id).unwrap().transform.translation[1] = i as f32;
        frame(app, UiInputState::default());
    }
    assert_eq!(app.host.unified().editor.history.undo_len(), depth);
    app.anim_sequencer.playing = false;
    frame(app, UiInputState::default());
    assert_eq!(app.host.unified().editor.history.undo_len(), depth + 1);

    app.run_command(
        "snap_set",
        serde_json::json!({"enabled": true, "translate_m": 2.0}),
    )
    .unwrap();
    let camera = app.viewport.camera.to_render_camera();
    app.gizmo
        .begin_drag_on_axis(
            &mut app.host,
            &camera,
            id,
            GizmoAxis::X,
            [640.0, 360.0],
            (1280, 720),
        )
        .unwrap();
    assert_eq!(app.host.unified().editor.snap.translate_m, 2.0);
    assert!(app.host.unified().editor.snap.enabled);
    app.gizmo.cancel_drag_esc(&mut app.host).unwrap();
}

/// Catches: weather changed through the session tools being neither undoable nor unsaved work.
#[test]
fn session_weather_changes_can_be_undone() {
    let mut s = studio("weather");
    let app = &mut s.app;
    frame(app, UiInputState::default());
    app.save_aether_path(&s.dir.join("sky.aether")).unwrap();
    let before = app.host.unified().scene.weather.time_of_day_hour;
    app.host
        .call_tool("native_set_weather", serde_json::json!({"hour": 3.25}))
        .unwrap();
    frame(app, UiInputState::default());
    frame(app, UiInputState::default());
    assert!(app.host.unified().editor.is_dirty(), "not unsaved work");
    assert!(app.undo().unwrap());
    frame(app, UiInputState::default());
    let after = app.host.unified().scene.weather.time_of_day_hour;
    assert!(
        (after - before).abs() < 1e-3,
        "{after} after undo, was {before}"
    );
}
