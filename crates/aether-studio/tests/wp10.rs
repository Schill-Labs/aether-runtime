//! WP10: the basics a first-time user needs: unsaved-work prompts, autosave and crash recovery,
//! render on demand, snapping, bookmarks, pilot mode, property copy and paste, preferences,
//! shortcut rebinding, the real console, and outliner editing.

use aether_core::world_doc::EntityId;
use aether_studio::console::{self, LogLevel};
use aether_studio::guard::{backup_path, rotate_backups, Pending, UnsavedChoice};
use aether_studio::keymap::{Chord, Keymap};
use aether_studio::prefs_panel::Prefs;
use aether_studio::{BackendPreference, MockDialogBridge, Rect, StudioApp, StudioConfig, UiInputState};
use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;

const DT: f32 = 1.0 / 60.0;

struct Studio {
    app: StudioApp,
    dir: PathBuf,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn studio_in(dir: PathBuf) -> StudioApp {
    studio_with(dir, true)
}

fn studio_with(dir: PathBuf, clean: bool) -> StudioApp {
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = StudioConfig {
        width: 1600,
        height: 900,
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
    app.onboarding = false;
    if clean {
        app.command("scene_new", json!({"discard": true}));
    }
    app
}

fn studio(tag: &str) -> Studio {
    let dir = std::env::temp_dir().join(format!("aether_wp10_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Studio { app: studio_in(dir.clone()), dir }
}

fn idle(app: &mut StudioApp) {
    app.step_headless_frame(UiInputState::default(), DT).unwrap();
}

fn region(app: &StudioApp, id: &str) -> Option<Rect> {
    app.ui.hit_regions.iter().find(|r| r.id == id).map(|r| r.rect)
}

fn click(app: &mut StudioApp, id: &str) {
    idle(app);
    let r = region(app, id).unwrap_or_else(|| panic!("no control {id}"));
    app.step_headless_frame(
        UiInputState {
            mouse_x: r.x + r.w * 0.5,
            mouse_y: r.y + r.h * 0.5,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
        DT,
    )
    .unwrap();
}

fn press(app: &mut StudioApp, vk: u32, ctrl: bool, shift: bool) {
    let mut input = UiInputState { ctrl, shift, ..Default::default() };
    input.just_pressed_keys.insert(vk);
    input.pressed_keys.insert(vk);
    if ctrl {
        input.pressed_keys.insert(0x11);
    }
    if shift {
        input.pressed_keys.insert(0x10);
    }
    app.step_headless_frame(input, DT).unwrap();
}

fn spawn(app: &mut StudioApp, kind: &str, at: [f32; 3]) -> EntityId {
    let out = app.run_command("spawn", json!({"kind": kind, "position": at})).unwrap();
    EntityId(out["id"].as_u64().unwrap())
}

fn position(app: &StudioApp, id: EntityId) -> [f32; 3] {
    app.host.unified().scene.get(id).unwrap().transform.translation
}

fn count(app: &StudioApp) -> usize {
    app.host.unified().scene.len()
}

/// Catches: New / Open / template replacing unsaved work without asking, and a Cancel that
/// still loses it.
#[test]
fn unsaved_prompt_save_discard_cancel() {
    let mut s = studio("prompt");
    let scene = s.dir.join("level.aether");
    let app = &mut s.app;
    let a = spawn(app, "cube", [1.0, 0.5, 0.0]);

    for action in [Pending::New, Pending::OpenDialog, Pending::Quit] {
        assert!(!app.ask_unsaved(action), "dirty scene must ask");
        assert!(app.unsaved.is_some());
        assert!(app.modal_open());
        app.resolve_unsaved(UnsavedChoice::Cancel);
        assert!(app.unsaved.is_none());
        assert!(app.host.unified().scene.get(a).is_some(), "cancel lost the work");
        assert!(!app.should_quit());
    }

    // Pressing the dialog's buttons works through the real UI.
    assert!(!app.ask_unsaved(Pending::New));
    idle(app);
    for id in ["unsaved.save", "unsaved.discard", "unsaved.cancel"] {
        assert!(region(app, id).is_some(), "dialog has no {id}");
    }
    click(app, "unsaved.cancel");
    idle(app);
    assert!(app.unsaved.is_none());

    // Save writes the file, then performs the action.
    app.current_scene_path = Some(scene.clone());
    assert!(!app.ask_unsaved(Pending::New));
    app.resolve_unsaved(UnsavedChoice::Save);
    assert!(scene.is_file(), "Save did not write the scene");
    assert!(app.host.unified().scene.get(a).is_none(), "New did not follow the save");

    // Discard drops the work and performs the action.
    let b = spawn(app, "cube", [0.0, 0.5, 0.0]);
    assert!(!app.ask_unsaved(Pending::New));
    app.resolve_unsaved(UnsavedChoice::Discard);
    assert!(app.host.unified().scene.get(b).is_none());

    // A template goes through the same prompt.
    spawn(app, "cube", [0.0, 0.5, 0.0]);
    let n = count(app);
    app.load_template_asked(aether_studio::GameTemplate::PhotorealShowcase);
    assert!(app.unsaved.is_some(), "template replaced unsaved work silently");
    assert_eq!(count(app), n);
}

/// Catches: a title that never shows unsaved state.
#[test]
fn window_title_shows_unsaved_star() {
    let mut s = studio("title");
    let app = &mut s.app;
    assert!(!app.window_title().contains('*'));
    spawn(app, "cube", [0.0, 0.5, 0.0]);
    assert!(app.window_title().contains('*'));
}

/// Catches: autosave that never writes, writes when nothing changed, or a recovery offer that
/// does not bring the work back.
#[test]
fn autosave_then_recover_after_a_crash() {
    let dir = std::env::temp_dir().join(format!("aether_wp10_recover_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    {
        let mut app = studio_in(dir.clone());
        app.prefs.autosave_secs = 10;
        let id = spawn(&mut app, "sphere", [4.0, 0.5, 4.0]);
        app.autosave_tick(5.0);
        assert!(!app.recovery_path().exists(), "autosaved before the interval");
        app.autosave_tick(6.0);
        assert!(app.recovery_path().exists(), "no autosave after the interval");
        let stamp = std::fs::metadata(app.recovery_path()).unwrap().modified().unwrap();
        app.autosave_tick(60.0);
        assert_eq!(
            std::fs::metadata(app.recovery_path()).unwrap().modified().unwrap(),
            stamp,
            "wrote again with no new change"
        );
        let _ = id;
        // The process "crashes" here: nothing is cleaned up.
    }
    // A new session starts on the same workspace without clearing anything.
    let mut app = studio_with(dir.clone(), false);
    app.offer_recovery();
    let offer = app.recovery_offer.clone().expect("no recovery offer");
    assert!(offer.age_secs < 3600);
    idle(&mut app);
    assert!(region(&app, "recovery.restore").is_some() && region(&app, "recovery.discard").is_some());
    app.resolve_recovery(true);
    assert!(app.host.unified().editor.is_dirty(), "recovered work must count as unsaved");
    assert!(
        app.host.unified().scene.entities.values().any(|e| e.transform.translation == [4.0, 0.5, 4.0]),
        "the sphere did not come back"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Catches: a panic inside a frame losing the open scene.
#[test]
fn a_panic_saves_the_scene_first() {
    let mut s = studio("panic");
    let app = &mut s.app;
    spawn(app, "cube", [7.0, 0.5, 7.0]);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.guarded(|_| panic!("boom in a frame"));
    }));
    assert!(result.is_err(), "the panic must still propagate");
    assert!(app.recovery_path().exists(), "no crash recovery file");
    let note = std::fs::read_to_string(app.recovery_path().with_extension("crash.txt")).unwrap();
    assert!(note.contains("boom in a frame"), "crash note: {note}");
}

/// Catches: save overwriting the only copy.
#[test]
fn saving_keeps_rolling_backups() {
    let dir = std::env::temp_dir().join(format!("aether_wp10_bak_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let scene = dir.join("level.aether");
    for generation in 1..=4 {
        rotate_backups(&scene, 2);
        std::fs::write(&scene, format!("gen {generation}")).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&scene).unwrap(), "gen 4");
    assert_eq!(std::fs::read_to_string(backup_path(&scene, 1)).unwrap(), "gen 3");
    assert_eq!(std::fs::read_to_string(backup_path(&scene, 2)).unwrap(), "gen 2");
    assert!(!backup_path(&scene, 3).exists(), "kept more backups than asked");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Catches: the console staying empty: process output and `log` records must land in it.
#[test]
fn console_receives_engine_log_lines() {
    console::capture_process_logs();
    log::warn!(target: "wgpu_hal", "validation warning from the engine");
    log::error!(target: "aether_render", "an error from the renderer");
    let lines = console::lines();
    assert!(lines.iter().any(|l| l.level == LogLevel::Warn && l.text.contains("validation warning")));
    assert!(lines.iter().any(|l| l.level == LogLevel::Error && l.text.contains("renderer")));
    assert_eq!(console::classify("warning: x"), LogLevel::Warn);
    assert_eq!(console::classify("thread panicked at"), LogLevel::Error);
}

/// Catches: the "draw only when something changes" loop drawing every iteration, or never
/// waking up.
#[test]
fn idle_gate_skips_drawing_until_something_changes() {
    let mut s = studio("idle");
    let app = &mut s.app;
    app.prefs.render_on_demand = true;
    assert!(!app.idle_gate(true, 1.0), "busy frames must draw");
    assert!(!app.idle_gate(false, 0.5), "must settle first");
    assert!(app.idle_gate(false, 2.0), "a quiet editor must not draw");
    assert_eq!(app.idle_frames, 1);
    assert!(!app.idle_gate(true, DT), "input wakes it at once");
    app.prefs.render_on_demand = false;
    assert!(!app.idle_gate(false, 60.0), "the option can keep drawing");
}

/// Catches: autosave not running while the editor is idle (the idle gate skips the UI).
#[test]
fn autosave_runs_while_idle() {
    let mut s = studio("idle_autosave");
    let app = &mut s.app;
    app.prefs.autosave_secs = 5;
    spawn(app, "cube", [0.0, 0.5, 0.0]);
    for _ in 0..10 {
        app.idle_gate(false, 1.0);
    }
    assert!(app.recovery_path().exists());
}

/// Catches: a rebind that is lost, or a conflict that silently steals a key.
#[test]
fn shortcuts_rebind_conflict_and_persist() {
    let mut keymap = Keymap::from_overrides(&Default::default());
    let save = Chord::parse("Ctrl+S").unwrap();
    assert_eq!(keymap.action_for(save).unwrap().id, "save");
    // Taking another action's chord is refused and names the owner.
    let err = keymap.set("new", save).unwrap_err();
    assert!(err.contains("Save scene"), "{err}");
    assert_eq!(keymap.chord("new"), Chord::parse("Ctrl+N"));
    // A free chord rebinds, and the old one is free again.
    keymap.set("new", Chord::parse("Ctrl+Alt+N").unwrap()).unwrap();
    assert!(keymap.action_for(Chord::parse("Ctrl+N").unwrap()).is_none());
    assert!(keymap.conflicts().is_empty());

    let dir = std::env::temp_dir().join(format!("aether_wp10_keys_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("prefs.json");
    let mut prefs = Prefs { bindings: keymap.overrides().clone(), ..Prefs::default() };
    prefs.camera_speed = 9.0;
    prefs.save(&file).unwrap();
    let back = Prefs::load(&file);
    assert_eq!(back.camera_speed, 9.0);
    let reloaded = Keymap::from_overrides(&back.bindings);
    assert_eq!(reloaded.chord("new"), Chord::parse("Ctrl+Alt+N"));
    keymap.reset("new");
    assert_eq!(keymap.chord("new"), Chord::parse("Ctrl+N"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Catches: a rebound key still triggering the old action, and the shortcuts window being
/// unreachable from the keyboard.
#[test]
fn rebound_key_runs_the_new_action() {
    let mut s = studio("rebind");
    let app = &mut s.app;
    let id = spawn(app, "cube", [0.0, 0.5, 0.0]);
    app.outliner.select_single(&mut app.host, Some(id));
    app.keymap.set("tool_scale", Chord::parse("Ctrl+Alt+Q").unwrap()).unwrap();
    press(app, u32::from(b'R'), false, false);
    assert_ne!(app.gizmo.mode, aether_render::GizmoMode::Scale, "old key still works");
    let mut input = UiInputState { ctrl: true, alt: true, ..Default::default() };
    input.just_pressed_keys.insert(u32::from(b'Q'));
    input.pressed_keys.insert(0x11);
    input.pressed_keys.insert(0x12);
    app.step_headless_frame(input, DT).unwrap();
    assert_eq!(app.gizmo.mode, aether_render::GizmoMode::Scale);

    let mut keys = UiInputState { ctrl: true, alt: true, ..Default::default() };
    keys.just_pressed_keys.insert(u32::from(b'K'));
    keys.pressed_keys.insert(0x11);
    keys.pressed_keys.insert(0x12);
    app.step_headless_frame(keys, DT).unwrap();
    assert!(app.prefs_panel.open, "Ctrl+Alt+K must open the shortcuts");
}

/// Catches: bookmarks that are lost between sessions or that save the wrong view.
#[test]
fn camera_bookmarks_save_go_and_persist() {
    let mut s = studio("bookmarks");
    let scene = s.dir.join("level.aether");
    let app = &mut s.app;
    app.save_aether_path(&scene).unwrap();
    app.viewport.camera.set_eye_target([10.0, 6.0, 10.0], [0.0, 1.0, 0.0]);
    app.bookmark_set(3);
    app.viewport.camera.set_eye_target([-5.0, 2.0, 8.0], [0.0, 0.0, 0.0]);
    app.bookmark_goto(3);
    let eye = app.viewport.camera.to_render_camera().eye;
    for (got, want) in eye.iter().zip([10.0, 6.0, 10.0]) {
        assert!((got - want).abs() < 0.05, "eye {eye:?}");
    }
    assert!(scene.with_extension("views.json").is_file());
    app.bookmark_goto(5);
    assert!(app.status_message.contains("empty"), "{}", app.status_message);

    // A new session opening the same scene finds the view.
    let dir2 = s.dir.join("second");
    let mut other = studio_in(dir2);
    other.open_aether_path(&scene).unwrap();
    other.bookmark_goto(3);
    let eye = other.viewport.camera.to_render_camera().eye;
    assert!((eye[0] - 10.0).abs() < 0.05, "{eye:?}");
}

/// Catches: pilot mode that makes many undo steps, ignores cancel, or never moves the camera.
#[test]
fn pilot_commits_one_undo_step_and_cancel_restores() {
    let mut s = studio("pilot");
    let app = &mut s.app;
    let cam = spawn(app, "camera", [0.0, 2.0, 5.0]);
    app.outliner.select_single(&mut app.host, Some(cam));
    let before = position(app, cam);
    let steps = app.host.unified().editor.history.undo_len();

    app.pilot_toggle();
    assert!(app.pilot.is_some(), "{}", app.status_message);
    app.viewport.camera.set_eye_target([3.0, 4.0, 9.0], [3.0, 4.0, 0.0]);
    app.pilot_eject(false);
    assert!(app.pilot.is_none());
    assert_eq!(position(app, cam), before, "cancel changed the camera");
    assert_eq!(app.host.unified().editor.history.undo_len(), steps);

    app.pilot_toggle();
    app.viewport.camera.set_eye_target([3.0, 4.0, 9.0], [3.0, 4.0, 0.0]);
    app.pilot_toggle();
    let moved = position(app, cam);
    assert!((moved[0] - 3.0).abs() < 0.1 && (moved[1] - 4.0).abs() < 0.1 && (moved[2] - 9.0).abs() < 0.1, "{moved:?}");
    assert_eq!(app.host.unified().editor.history.undo_len(), steps + 1, "one undo step");
    app.undo().unwrap();
    assert_eq!(position(app, cam), before);
}

/// Catches: drop-to-floor ignoring objects below, and sinking through the ground.
#[test]
fn drop_to_floor_lands_on_surfaces() {
    let mut s = studio("drop");
    let app = &mut s.app;
    let cube = spawn(app, "cube", [0.0, 6.0, 0.0]);
    app.outliner.select_single(&mut app.host, Some(cube));
    app.drop_to_floor(false);
    let low = position(app, cube)[1];
    assert!(low < 1.5 && low > -0.1, "landed at {low}");

    // Another box underneath holds it up.
    let base = spawn(app, "cube", [0.0, 0.5, 0.0]);
    app.outliner.select_single(&mut app.host, Some(cube));
    app.run_command("set", json!({"ids": [cube.0], "field": "transform.translation", "value": [0.0, 8.0, 0.0]})).unwrap();
    app.drop_to_floor(false);
    let on_top = position(app, cube)[1];
    assert!(on_top > low + 0.5, "ignored the box below: {on_top} vs {low}");
    let _ = base;
    app.undo().unwrap();
    assert!((position(app, cube)[1] - 8.0).abs() < 1e-3, "drop must be one undo step");
}

/// Catches: snap values not reaching the gizmo, and the grid/snap menu not opening.
#[test]
fn snap_menu_and_grid_use_the_prefs() {
    let mut s = studio("snap");
    let app = &mut s.app;
    idle(app);
    assert!(region(app, "tb.snap_menu").is_some(), "no snap menu button");
    click(app, "tb.snap_menu");
    idle(app);
    assert!(app.snap_menu_open);
    app.prefs.snap_translate_m = 0.5;
    app.prefs.snap_rotate_deg = 45.0;
    app.prefs.snap_scale = 0.25;
    app.prefs.snap_enabled = true;
    idle(app);
    assert!(app.gizmo.snap_enabled);
    assert_eq!(app.gizmo.translate_snap, 0.5);
    assert_eq!(app.gizmo.rotate_snap_deg, 45.0);
    assert_eq!(app.gizmo.scale_snap, 0.25);
    press(app, 0x09, false, true);
    assert!(!app.gizmo.snap_enabled, "Shift+Tab must toggle snapping");
    let grid = app.prefs.show_grid;
    press(app, u32::from(b'G'), false, true);
    assert_ne!(app.prefs.show_grid, grid);
}

/// Catches: copy/paste of properties writing nothing, writing over the wrong component, or
/// making several undo steps.
#[test]
fn copy_and_paste_properties() {
    let mut s = studio("props");
    let app = &mut s.app;
    let source = spawn(app, "point_light", [0.0, 3.0, 0.0]);
    let target = spawn(app, "point_light", [5.0, 3.0, 0.0]);
    app.run_command("set", json!({"ids": [source.0], "field": "light.intensity", "value": 777.0})).unwrap();
    app.outliner.select_single(&mut app.host, Some(source));
    app.copy_properties();
    assert!(app.status_message.starts_with("Copied"), "{}", app.status_message);
    app.outliner.select_single(&mut app.host, Some(target));
    let steps = app.host.unified().editor.history.undo_len();
    app.paste_properties();
    let intensity = app.host.unified().scene.get(target).unwrap().light.as_ref().unwrap().intensity;
    assert_eq!(intensity, 777.0);
    assert_eq!(app.host.unified().editor.history.undo_len(), steps + 1, "one undo step");
    assert_eq!(position(app, target)[0], 5.0, "pasted over the position");
}

/// Catches: multi-select that does not extend, and rename that is not an undoable command.
#[test]
fn outliner_multi_select_rename_and_reparent() {
    let mut s = studio("outliner");
    let app = &mut s.app;
    let a = spawn(app, "cube", [0.0, 0.5, 0.0]);
    let b = spawn(app, "cube", [2.0, 0.5, 0.0]);
    let c = spawn(app, "cube", [4.0, 0.5, 0.0]);
    idle(app);

    click(app, &format!("outliner.row.{}", a.0));
    assert_eq!(app.outliner.selection, vec![a]);
    // Ctrl+click adds, a second Ctrl+click removes.
    idle(app);
    let r = region(app, &format!("outliner.row.{}", b.0)).unwrap();
    let ctrl_click = |app: &mut StudioApp, r: Rect| {
        app.step_headless_frame(
            UiInputState { mouse_x: r.x + 4.0, mouse_y: r.y + 4.0, left_clicked: true, left_down: true, ctrl: true, ..Default::default() },
            DT,
        )
        .unwrap();
    };
    ctrl_click(app, r);
    assert_eq!(app.outliner.selection.len(), 2, "{:?}", app.outliner.selection);
    idle(app);
    let rc = region(app, &format!("outliner.row.{}", c.0)).unwrap();
    ctrl_click(app, rc);
    assert_eq!(app.outliner.selection.len(), 3);
    idle(app);
    ctrl_click(app, r);
    assert_eq!(app.outliner.selection.len(), 2);
    assert!(!app.outliner.selection.contains(&b));

    // F2 renames the primary selection through the `rename` command.
    app.outliner.select_single(&mut app.host, Some(a));
    press(app, 0x71, false, false);
    assert!(app.outliner.rename.is_some(), "F2 did not start a rename");
    let steps = app.host.unified().editor.history.undo_len();
    app.step_headless_frame(UiInputState { typed_chars: "X".chars().collect(), ..Default::default() }, DT).unwrap();
    app.step_headless_frame(UiInputState { enter: true, ..Default::default() }, DT).unwrap();
    assert!(app.outliner.rename.is_none());
    let name = app.host.unified().scene.get(a).unwrap().name.clone();
    assert!(name.ends_with('X'), "{name}");
    assert_eq!(app.host.unified().editor.history.undo_len(), steps + 1);

    // Dragging a row onto another attaches it.
    idle(app);
    let from = region(app, &format!("outliner.row.{}", c.0)).unwrap();
    let to = region(app, &format!("outliner.row.{}", b.0)).unwrap();
    app.step_headless_frame(
        UiInputState { mouse_x: from.x + 6.0, mouse_y: from.y + 6.0, left_clicked: true, left_down: true, ..Default::default() },
        DT,
    )
    .unwrap();
    app.step_headless_frame(
        UiInputState { mouse_x: to.x + 6.0, mouse_y: to.y + 6.0, left_down: true, ..Default::default() },
        DT,
    )
    .unwrap();
    app.step_headless_frame(
        UiInputState { mouse_x: to.x + 6.0, mouse_y: to.y + 6.0, left_released: true, ..Default::default() },
        DT,
    )
    .unwrap();
    idle(app);
    assert_eq!(app.host.unified().scene.get(c).unwrap().parent, Some(b), "drag did not re-parent");
}

/// Catches: preferences that do not reach the controllers or the disk.
#[test]
fn preferences_panel_changes_apply_and_save() {
    let mut s = studio("prefs");
    let path = s.dir.join("prefs.json");
    let app = &mut s.app;
    app.prefs_path = Some(path.clone());
    app.run_action("preferences");
    idle(app);
    assert!(app.prefs_panel.open);
    for id in ["prefs.render_on_demand", "prefs.tab.general", "prefs.tab.shortcuts"] {
        assert!(region(app, id).is_some(), "no {id}");
    }
    let before = app.prefs.render_on_demand;
    click(app, "prefs.render_on_demand");
    idle(app);
    assert_ne!(app.prefs.render_on_demand, before);
    idle(app);
    assert!(path.is_file(), "preferences were not saved");
    assert_eq!(Prefs::load(&path).render_on_demand, app.prefs.render_on_demand);
}

fn shot(app: &mut StudioApp, name: &str) {
    idle(app);
    idle(app);
    let (w, h, rgba) = app.capture_window().unwrap();
    assert!(rgba.iter().any(|b| *b != 0), "{name} is blank");
    if let Ok(dir) = std::env::var("AETHER_EVIDENCE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        aether_host::write_rgba8_png(&std::path::Path::new(&dir).join(name), w, h, &rgba).unwrap();
    }
}

/// Evidence run: a real project with imported assets, then the new windows. Writes PNGs when
/// `AETHER_EVIDENCE_DIR` is set; always checks that the thumbnails reach the screen.
#[test]
fn evidence_screens_with_a_real_project() {
    let dir = std::env::temp_dir().join(format!("aether_wp10_shots_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dialogs = MockDialogBridge::new();
    let cfg = StudioConfig {
        width: 1600,
        height: 900,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        open_panels: vec!["all".to_string()],
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(cfg, dir.join("vault.json"), dir.join("cache"), Arc::new(dialogs.clone())).unwrap();
    app.viewport.open_offscreen(&app.config).unwrap();
    app.onboarding = false;
    app.command("scene_new", json!({"discard": true}));

    let project = dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    dialogs.push_folder_response(Some(project.clone()));
    click(&mut app, "content.project");
    for (name, cells) in [("waves", 400u32), ("terrain", 900), ("rock", 200)] {
        let source = dir.join(format!("{name}.glb"));
        aether_host::content::write_test_glb(&source, cells, 512).unwrap();
        dialogs.push_open_response(Some(source));
        click(&mut app, "content.import");
        let started = std::time::Instant::now();
        while app.content.pending() > 0 {
            idle(&mut app);
            std::thread::sleep(std::time::Duration::from_millis(2));
            assert!(started.elapsed().as_secs() < 120, "import hung");
        }
    }
    idle(&mut app);
    let thumbs = app.host.unified().content.search("", None).len();
    assert!(thumbs >= 3, "imported {thumbs} assets");

    let a = spawn(&mut app, "cube", [0.0, 0.5, 0.0]);
    spawn(&mut app, "point_light", [3.0, 3.0, 2.0]);
    spawn(&mut app, "sphere", [-2.0, 0.5, 1.0]);
    app.outliner.select_single(&mut app.host, Some(a));
    app.viewport.camera.set_eye_target([7.0, 5.0, 9.0], [0.0, 0.5, 0.0]);
    app.prefs.show_grid = true;
    app.prefs.snap_enabled = true;
    console::log(LogLevel::Warn, "example warning line");
    log::warn!(target: "wgpu_hal", "validation: example from the engine");
    shot(&mut app, "wp10_project.png");

    click(&mut app, "tb.snap_menu");
    shot(&mut app, "wp10_snap_menu.png");
    app.snap_menu_open = false;

    app.run_action("preferences");
    shot(&mut app, "wp10_prefs.png");
    app.run_action("shortcuts");
    shot(&mut app, "wp10_shortcuts.png");
    app.prefs_panel.close();

    assert!(!app.ask_unsaved(Pending::New));
    shot(&mut app, "wp10_unsaved.png");
    app.resolve_unsaved(UnsavedChoice::Cancel);
    let _ = std::fs::remove_dir_all(&dir);
}
