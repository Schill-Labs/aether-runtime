use aether_core::world_doc::UnifiedScene;
use aether_studio::{
    run_headless_ui_test, run_smoke_test, BackendPreference, EditorSubsystem, MockDialogBridge,
    PanelId, Rect, StudioApp, StudioConfig, StudioTab, SubsystemContext, UiBuilder, UiInputState,
};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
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

struct StubBlueprintSubsystem {
    updates: Arc<Mutex<u32>>,
    renders: Arc<Mutex<u32>>,
}

impl EditorSubsystem for StubBlueprintSubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_blueprint_stub"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::BlueprintGraph
    }

    fn update(&mut self, ctx: &mut SubsystemContext<'_>, _dt_sec: f32) {
        if let Ok(mut g) = self.updates.lock() {
            *g += 1;
        }
        ctx.blueprint.dirty = true;
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        _ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        if let Ok(mut g) = self.renders.lock() {
            *g += 1;
        }
        ui.label(
            bounds.x + 16.0,
            bounds.y + 16.0,
            ui.palette.accent_cyan,
            "Blueprint Extension Active",
        );
    }

    fn on_scene_reloaded(&mut self, _scene: &UnifiedScene) {}
}

#[test]
fn responsive_docking_hit_testing_and_subsystem_hooks() {
    let dir = temp_test_dir("ui_layout_headless");
    let cfg = StudioConfig {
        width: 1920,
        height: 1080,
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
    .expect("create StudioApp");

    // 1. Validate non-overlapping, non-empty panels across 720p, 1080p, 1440p, and 4K
    for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
        let layout = app.layout_for(w, h);
        layout
            .validate()
            .unwrap_or_else(|e| panic!("layout {w}x{h} failed validation: {e}"));
        assert!(layout.viewport.w >= 400.0 && layout.viewport.h >= 250.0);
    }

    // 2. Register M4.2.2 subsystem hook and switch tab via UI click
    let updates = Arc::new(Mutex::new(0u32));
    let renders = Arc::new(Mutex::new(0u32));
    app.register_subsystem(Box::new(StubBlueprintSubsystem {
        updates: updates.clone(),
        renders: renders.clone(),
    }));

    let frame0 = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("frame 0");
    assert!(frame0.ui_instance_count > 20);
    assert!(frame0.ui_text_runs > 5);
    assert!(frame0.hit_region_count > 10);

    // Click "+Cube" button in Outliner via hit-test registry
    let spawn_btn = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == "outliner.spawn_cube" && r.panel == PanelId::Outliner)
        .expect("outliner.spawn_cube hit region")
        .rect;
    let initial_entities = app.host.unified().scene.len();
    let frame1 = app
        .step_headless_frame(
            UiInputState {
                mouse_x: spawn_btn.x + 5.0,
                mouse_y: spawn_btn.y + 5.0,
                left_clicked: true,
                left_down: true,
                ..Default::default()
            },
            1.0 / 60.0,
        )
        .expect("frame 1 click spawn_cube");
    assert_eq!(frame1.entity_count, initial_entities + 1);

    // Switch to BlueprintGraph tab via toolbar hit region
    let bp_tab_btn = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == "tb.tab.BlueprintGraph")
        .expect("tb.tab.BlueprintGraph hit region")
        .rect;
    let frame2 = app
        .step_headless_frame(
            UiInputState {
                mouse_x: bp_tab_btn.x + 5.0,
                mouse_y: bp_tab_btn.y + 5.0,
                left_clicked: true,
                left_down: true,
                ..Default::default()
            },
            1.0 / 60.0,
        )
        .expect("frame 2 switch tab");
    assert_eq!(frame2.active_tab, StudioTab::BlueprintGraph);
    assert!(*updates.lock().unwrap() >= 1);
    assert!(*renders.lock().unwrap() >= 1);
    assert!(app.blueprint.dirty);

    drop(app);

    // 3. Verify --smoke-test & --headless-ui-test library entrypoints
    let smoke_cfg = StudioConfig {
        width: 1280,
        height: 720,
        workspace_dir: dir.clone(),
        ..Default::default()
    };
    let smoke = run_smoke_test(smoke_cfg.clone()).expect("run_smoke_test");
    assert!(smoke.ok);
    assert!(smoke.entities >= 2);
    assert!(smoke.ui_instances > 0);

    let ui_report = run_headless_ui_test(smoke_cfg).expect("run_headless_ui_test");
    assert!(ui_report.ok);
    assert_eq!(
        ui_report.resolutions_verified,
        vec![[1280, 720], [1920, 1080], [3840, 2160]]
    );

    let _ = std::fs::remove_dir_all(&dir);
}

struct StubViewportOverlaySubsystem {
    updates: Arc<Mutex<u32>>,
    renders: Arc<Mutex<u32>>,
}

impl EditorSubsystem for StubViewportOverlaySubsystem {
    fn id(&self) -> &'static str {
        "m4_2_2_viewport_overlay_stub"
    }

    fn tab(&self) -> StudioTab {
        StudioTab::SceneViewport
    }

    fn update(&mut self, _ctx: &mut SubsystemContext<'_>, _dt_sec: f32) {
        if let Ok(mut g) = self.updates.lock() {
            *g += 1;
        }
    }

    fn render_panel(
        &mut self,
        ui: &mut UiBuilder,
        _ctx: &mut SubsystemContext<'_>,
        bounds: Rect,
    ) {
        if let Ok(mut g) = self.renders.lock() {
            *g += 1;
        }
        let _ = ui.button(
            PanelId::Viewport,
            "overlay.pie_btn",
            Rect::new(bounds.x + 24.0, bounds.y + 40.0, 96.0, 24.0),
            "PIE Overlay",
            false,
        );
    }
}

#[test]
fn subsystem_updates_in_scene_viewport_and_non_viewport_tab_blocks_picking() {
    let dir = temp_test_dir("ui_subsystem_and_tab_guard");
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new(cfg).expect("StudioApp::new offline");
    assert!(
        !dir.join(".aether_studio_offline_tmp").exists(),
        "offline StudioApp::new must not pollute workspace_dir"
    );

    let vp_updates = Arc::new(Mutex::new(0u32));
    let vp_renders = Arc::new(Mutex::new(0u32));
    let bp_updates = Arc::new(Mutex::new(0u32));
    let bp_renders = Arc::new(Mutex::new(0u32));

    app.register_subsystem(Box::new(StubViewportOverlaySubsystem {
        updates: vp_updates.clone(),
        renders: vp_renders.clone(),
    }));
    app.register_subsystem(Box::new(StubBlueprintSubsystem {
        updates: bp_updates.clone(),
        renders: bp_renders.clone(),
    }));

    // 1. In SceneViewport tab, ALL subsystems receive update() and SceneViewport subsystem renders overlay
    let f0 = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step SceneViewport frame");
    assert_eq!(f0.active_tab, StudioTab::SceneViewport);
    assert_eq!(*vp_updates.lock().unwrap(), 1);
    assert_eq!(*bp_updates.lock().unwrap(), 1);
    assert_eq!(*vp_renders.lock().unwrap(), 1);
    assert_eq!(*bp_renders.lock().unwrap(), 0);

    // Ensure an entity is selected, then click the overlay button inside layout.viewport
    let selected_id = app
        .outliner
        .primary_selection
        .expect("starter scene must have selected entity");
    let overlay_rect = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == "overlay.pie_btn")
        .expect("overlay.pie_btn hit region")
        .rect;
    let pick_on_overlay = app
        .handle_viewport_left_down(overlay_rect.x + 10.0, overlay_rect.y + 8.0, false)
        .expect("handle_viewport_left_down over overlay button");
    assert_eq!(
        pick_on_overlay, None,
        "interactive UI hit region inside viewport must block 3D picking"
    );
    assert_eq!(
        app.outliner.primary_selection,
        Some(selected_id),
        "clicking viewport overlay button must preserve selection"
    );

    // 2. Switch to BlueprintGraph tab: handle_viewport_left_down anywhere inside layout.viewport
    // must NOT pick or clear outliner.selection
    app.active_tab = StudioTab::BlueprintGraph;
    let f1 = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step BlueprintGraph frame");
    assert_eq!(f1.active_tab, StudioTab::BlueprintGraph);
    assert_eq!(*vp_updates.lock().unwrap(), 2);
    assert_eq!(*bp_updates.lock().unwrap(), 2);
    assert_eq!(*vp_renders.lock().unwrap(), 1);
    assert_eq!(*bp_renders.lock().unwrap(), 1);

    let vp = f1.layout.viewport;
    let pick_on_bp = app
        .handle_viewport_left_down(vp.x + vp.w * 0.5, vp.y + vp.h * 0.5, false)
        .expect("handle_viewport_left_down on BlueprintGraph tab");
    assert_eq!(
        pick_on_bp, None,
        "viewport picking must be disabled when active_tab != SceneViewport"
    );
    assert_eq!(
        app.outliner.primary_selection,
        Some(selected_id),
        "clicking inside layout.viewport on non-viewport tab must preserve selection"
    );

    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hit_regions_contained_and_non_overlapping_at_320x240_and_all_resolutions() {
    let dir = temp_test_dir("ui_320x240_containment");
    for (w, h) in [(320u32, 240u32), (1280, 720), (1920, 1080), (3840, 2160)] {
        let cfg = StudioConfig {
            width: w,
            height: h,
            backend: BackendPreference::Auto,
            workspace_dir: dir.clone(),
            offline: true,
            ..Default::default()
        };
        let mut app = StudioApp::new(cfg).expect("StudioApp::new");
        // Ensure a light component is also present on selection to exercise Inspector light UI
        if let Some(sel) = app.outliner.primary_selection {
            let _ = app.inspector.edit_entity_light(&mut app.host, sel, |l| {
                l.intensity = 10.0;
            });
        }
        let report = app
            .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .unwrap_or_else(|e| panic!("step_headless_frame failed at {w}x{h}: {e}"));
        app.ui
            .validate_hit_regions_for_layout(&report.layout)
            .unwrap_or_else(|e| panic!("hit region validation failed at {w}x{h}: {e}"));
        app.ui
            .validate_hit_regions()
            .unwrap_or_else(|e| panic!("self hit region validation failed at {w}x{h}: {e}"));

        // At 320x240, verify clicking inside layout.viewport does not hit outliner.delete or delete entities
        if w == 320 && h == 240 {
            let count_before = app.host.unified().scene.len();
            let vp = report.layout.viewport;
            let cx = vp.x + vp.w * 0.5;
            let cy = vp.y + vp.h * 0.5;
            assert!(
                app.ui.hit_test(cx, cy).is_none(),
                "center of 320x240 viewport must not be covered by any panel hit region"
            );
            let _ = app.step_headless_frame(
                UiInputState {
                    mouse_x: cx,
                    mouse_y: cy,
                    left_clicked: true,
                    left_down: true,
                    ..Default::default()
                },
                1.0 / 60.0,
            );
            assert_eq!(app.host.unified().scene.len(), count_before);
        }
        drop(app);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
