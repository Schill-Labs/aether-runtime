use aether_core::scene::{ColorblindMode, FocusDir, UiActivationResult};
use aether_studio::{
    run_headless_ui_test, BackendPreference, GameUiDocMode, GameUiSubsystem, MockDialogBridge,
    StudioApp, StudioConfig, StudioTab, UiInputState,
};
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
fn game_ui_editor_docs_focus_colorblind_locale_and_hit_region_containment() {
    let dir = temp_test_dir("game_ui_editor");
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

    app.active_tab = StudioTab::GameUiEditor;
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("initial game ui frame");

    // 1. HUD widget addition, ColorblindMode filtering, Locale switching, & Font scaling
    {
        let mut gui_state = app.game_ui.clone();
        let gui = app
            .subsystem_mut::<GameUiSubsystem>()
            .expect("GameUiSubsystem");

        let before_count = gui.hud.widgets.len();
        let new_wid = gui.add_hud_widget(&mut gui_state);
        assert_eq!(gui.hud.widgets.len(), before_count + 1);
        assert_eq!(gui_state.selected_widget_id.as_deref(), Some(new_wid.to_string().as_str()));

        let en_health = gui
            .preview_quads
            .iter()
            .filter_map(|q| q.text.as_deref())
            .find(|t| *t == "HEALTH");
        assert!(en_health.is_some(), "expected en-US translated HUD text");
        let base_color = gui.preview_quads[1].color;

        gui.toggle_locale(&mut gui_state, "es-ES");
        assert!(gui
            .preview_quads
            .iter()
            .filter_map(|q| q.text.as_deref())
            .any(|t| t == "SALUD"));

        let cb = gui.cycle_colorblind_mode(&mut gui_state);
        assert_eq!(cb, ColorblindMode::Protanopia);
        assert_ne!(
            gui.preview_quads[1].color, base_color,
            "colorblind mode must transform rendered UI quad colors"
        );

        gui.set_font_scale(&mut gui_state, 1.5);
        assert!(gui
            .preview_quads
            .iter()
            .any(|q| q.font_size >= 19.0));

        // 2. Menu mode: step selection + activate focused
        gui.set_mode(GameUiDocMode::Menu, &mut gui_state);
        assert!(gui.validation_issues.is_empty());
        let next_idx = gui.step_selection(1, &mut gui_state).expect("step menu");
        assert_eq!(next_idx, 1);
        let act = gui.activate_focused(&mut gui_state);
        assert!(matches!(
            act,
            Some(UiActivationResult::MenuItemActivated { index: 1, .. })
        ));

        // 3. Inventory mode + focus check
        gui.set_mode(GameUiDocMode::Inventory, &mut gui_state);
        assert!(gui.validation_issues.is_empty());
        assert!(!gui.preview_quads.is_empty());
        let _ = gui.move_focus(FocusDir::Down, &mut gui_state);

        // 4. Dialogue mode: verify gated choice + activation advances to "gate" node
        gui.set_mode(GameUiDocMode::Dialogue, &mut gui_state);
        assert!(gui.validation_issues.is_empty());
        assert_eq!(gui.active_dialogue_node, "intro");
        let dlg_act = gui.activate_focused(&mut gui_state);
        assert!(matches!(
            dlg_act,
            Some(UiActivationResult::DialogueChoiceSelected { .. })
        ));
        assert_eq!(gui.active_dialogue_node, "gate");

        // Switch back to HUD and test preview click hit-testing
        gui.set_mode(GameUiDocMode::Hud, &mut gui_state);
        app.game_ui = gui_state;
    }

    // Step frame so `preview_rect` is computed, then click inside preview canvas over Hotbar (BottomCenter)
    let _ = app
        .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("step frame for preview_rect");
    {
        let mut gui_state = app.game_ui.clone();
        let gui = app
            .subsystem_mut::<GameUiSubsystem>()
            .expect("GameUiSubsystem");
        let pr = gui.preview_rect.expect("preview_rect set");
        let slot_q = gui
            .preview_quads
            .iter()
            .find(|q| q.node_id == 104)
            .expect("HotbarGrid #104 quad")
            .clone();
        let pw = gui_state.preview_width.max(320) as f32;
        let ph = gui_state.preview_height.max(240) as f32;
        let hit_x = pr.x + pr.w * ((slot_q.x + slot_q.w * 0.5) / pw);
        let hit_y = pr.y + pr.h * ((slot_q.y + slot_q.h * 0.5) / ph);
        let hit_id = gui.hit_test_screen_pos(hit_x, hit_y, &mut gui_state);
        assert_eq!(hit_id, Some(104), "preview hit-test must hit HotbarGrid #104");
        app.game_ui = gui_state;
    }

    // Validate hit-region containment across all 4 resolutions and all 4 GameUiDocMode modes
    for &[rw, rh] in &[[320u32, 240u32], [1280, 720], [1920, 1080], [3840, 2160]] {
        for mode in [
            GameUiDocMode::Hud,
            GameUiDocMode::Menu,
            GameUiDocMode::Inventory,
            GameUiDocMode::Dialogue,
        ] {
            let mut gui_state = app.game_ui.clone();
            if let Some(gui) = app.subsystem_mut::<GameUiSubsystem>() {
                gui.set_mode(mode, &mut gui_state);
            }
            app.game_ui = gui_state;
            let layout = app.build_ui_and_handle_input(rw, rh, UiInputState::default(), 1.0 / 60.0);
            layout.validate().expect("layout valid");
            app.ui
                .validate_hit_regions_for_layout(&layout)
                .unwrap_or_else(|e| panic!("GameUi hit regions failed at {rw}x{rh} {mode:?}: {e}"));
            app.ui
                .validate_hit_regions()
                .unwrap_or_else(|e| panic!("GameUi self hit regions failed at {rw}x{rh}: {e}"));
        }
    }

    drop(app);

    // Also verify run_headless_ui_test covers all 5 StudioTab::ALL tabs and 4 subsystems
    let ui_cfg = StudioConfig {
        width: 1280,
        height: 720,
        workspace_dir: dir.clone(),
        ..Default::default()
    };
    let report = run_headless_ui_test(ui_cfg).expect("run_headless_ui_test");
    assert!(report.ok);
    assert_eq!(report.min_resolution_verified, [320, 240]);
    assert_eq!(report.tabs_verified, StudioTab::ALL.to_vec());
    assert!(report.subsystems_verified.len() >= 4);
    assert!(report.total_hit_regions_checked > 50);

    let _ = std::fs::remove_dir_all(&dir);
}
