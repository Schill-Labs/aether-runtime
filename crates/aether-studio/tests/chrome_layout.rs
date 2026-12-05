//! The default layout gives the viewport the window; every panel stays reachable from the
//! bottom strip, the toolbar and the command palette; focus mode, reset and persistence work.

use aether_host::editor_commands;
use aether_studio::command_palette::entries;
use aether_studio::{
    BackendPreference, Drawer, PanelId, Rect, StudioApp, StudioConfig, StudioLayout, StudioTab,
    UiAction, UiInputState, WorkspaceTool, UI_COMMANDS,
};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const VK_F11: u32 = 0x7A;
const VK_ESCAPE: u32 = 0x1B;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("aether_chrome_{name}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn app_at(w: u32, h: u32, dir: &std::path::Path, layout_file: Option<PathBuf>) -> StudioApp {
    let cfg = StudioConfig {
        width: w,
        height: h,
        backend: BackendPreference::Auto,
        workspace_dir: dir.to_path_buf(),
        offline: true,
        layout_path: layout_file,
        ..Default::default()
    };
    let mut app = StudioApp::new(cfg).expect("StudioApp::new");
    // These tests are about the chrome, not the first-run screens.
    app.onboarding = false;
    app
}

fn frame(app: &mut StudioApp, input: UiInputState) {
    app.step_headless_frame(input, 1.0 / 60.0).expect("frame");
}

fn region(app: &StudioApp, id: &str) -> Option<Rect> {
    app.ui.hit_regions.iter().find(|r| r.id == id).map(|r| r.rect)
}

fn click(app: &mut StudioApp, id: &str) {
    frame(app, UiInputState::default());
    let rect = region(app, id).unwrap_or_else(|| panic!("no control {id}"));
    frame(
        app,
        UiInputState {
            mouse_x: rect.x + rect.w * 0.5,
            mouse_y: rect.y + rect.h * 0.5,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
    );
    frame(app, UiInputState::default());
}

fn key(app: &mut StudioApp, vk: u32) {
    let mut input = UiInputState::default();
    input.just_pressed_keys.insert(vk);
    input.pressed_keys.insert(vk);
    frame(app, input);
}

fn run_from_palette(app: &mut StudioApp, query: &str) {
    app.palette.show();
    frame(
        app,
        UiInputState {
            typed_chars: query.chars().collect(),
            enter: true,
            ..Default::default()
        },
    );
    assert!(!app.palette.open, "palette stayed open for {query:?}");
}

/// What the old fixed layout gave the viewport, for the record.
fn legacy_fraction(w: u32, h: u32) -> f32 {
    StudioLayout::compute(w, h, 0.19, 0.22, 0.23).viewport_fraction()
}

#[test]
fn default_layout_gives_the_viewport_at_least_80_percent() {
    let dir = temp_dir("fraction");
    for (w, h) in [(1920, 1080), (1280, 720)] {
        let mut app = app_at(w, h, &dir, None);
        let report = app
            .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("frame");
        let layout = report.layout;
        let f = layout.viewport_fraction();
        println!(
            "{w}x{h}: viewport {:?} = {:.1}% (was {:.1}%)",
            layout.viewport,
            f * 100.0,
            legacy_fraction(w, h) * 100.0
        );
        assert!(f >= 0.80, "{w}x{h}: viewport is only {:.1}% of the window", f * 100.0);
        assert!(legacy_fraction(w, h) < 0.5);
        // The rectangle the UI actually reports, not just the arithmetic.
        let area = f64::from(layout.viewport.w) * f64::from(layout.viewport.h);
        assert!(area / (f64::from(w) * f64::from(h)) >= 0.80);
        assert!(layout.hidden.contains(&PanelId::Outliner));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn every_panel_is_reachable_from_the_strip_the_toolbar_and_the_palette() {
    let dir = temp_dir("reach");
    for (w, h) in [(1920, 1080), (1280, 720)] {
        let mut app = app_at(w, h, &dir, None);

        // Drawers: strip button opens, the close button closes.
        for d in Drawer::ALL {
            let id = format!("strip.panel.{}", d.cli_name());
            click(&mut app, &id);
            assert!(app.chrome.is_open(d), "{w}x{h}: strip did not open {d:?}");
            assert!(
                app.ui.hit_regions.iter().any(|r| r.panel == d.panel()),
                "{w}x{h}: {d:?} drew no controls once open"
            );
            click(&mut app, &format!("chrome.close.{}", d.cli_name()));
            assert!(!app.chrome.is_open(d), "{w}x{h}: close button left {d:?} open");
        }

        // Tools from the strip.
        for (id, tool) in [
            ("tb.tool.mat", WorkspaceTool::MaterialGraph),
            ("tb.tool.anim", WorkspaceTool::AnimSequencer),
            ("tb.tool.terr", WorkspaceTool::TerrainFoliage),
            ("tb.tool.ship", WorkspaceTool::ShipAndPorter),
            ("tb.tool.world", WorkspaceTool::WorldVfx),
            ("tb.tool.phys", WorkspaceTool::PhysicsChars),
            ("tb.tool.cinemaaudio", WorkspaceTool::CinemaAudio),
            ("tb.tool.vault", WorkspaceTool::VaultExport),
        ] {
            click(&mut app, id);
            assert_eq!(app.workspace_tool, tool, "{w}x{h}: {id}");
            click(&mut app, id);
            assert_eq!(app.workspace_tool, WorkspaceTool::None, "{w}x{h}: {id} off");
        }
        click(&mut app, "tb.tool.cine");
        assert!(app.show_cine_popover);
        click(&mut app, "tb.tool.cine");
        assert!(!app.show_cine_popover);

        // Editor tabs from the toolbar.
        for tab in StudioTab::ALL {
            click(&mut app, &format!("tb.tab.{tab:?}"));
            assert_eq!(app.active_tab, tab, "{w}x{h}: tab {tab:?}");
        }
        click(&mut app, "tb.tab.SceneViewport");

        // The palette button and the focus button.
        click(&mut app, "tb.palette");
        assert!(app.palette.open);
        app.palette.close();
        click(&mut app, "tb.focus");
        assert!(app.chrome.focus);
        app.chrome.set_focus(false);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_palette_lists_and_runs_every_panel_tool_tab_and_view_command() {
    // Every kind of thing the interface has is covered by some command.
    let has = |f: &dyn Fn(UiAction) -> bool| UI_COMMANDS.iter().any(|c| f(c.action));
    for d in Drawer::ALL {
        assert!(has(&|a| a == UiAction::ToggleDrawer(d)), "no palette command for {d:?}");
    }
    for tool in [
        WorkspaceTool::MaterialGraph,
        WorkspaceTool::AnimSequencer,
        WorkspaceTool::TerrainFoliage,
        WorkspaceTool::ShipAndPorter,
        WorkspaceTool::WorldVfx,
        WorkspaceTool::PhysicsChars,
        WorkspaceTool::CinemaAudio,
        WorkspaceTool::VaultExport,
    ] {
        assert!(has(&|a| a == UiAction::ToggleTool(tool)), "no palette command for {tool:?}");
    }
    for tab in StudioTab::ALL {
        assert!(has(&|a| a == UiAction::SwitchTab(tab)), "no palette command for {tab:?}");
    }
    for a in [UiAction::ToggleFocus, UiAction::ResetLayout, UiAction::ToggleCineCamera] {
        assert!(has(&|x| x == a), "no palette command for {a:?}");
    }
    for p in ["game", "ultra", "pt", "sky"] {
        assert!(has(&|a| a == UiAction::Preset(p)), "no palette command for preset {p}");
    }

    // Each one is found by its own title, and every editor command is still found by name.
    for c in UI_COMMANDS {
        let found = entries(c.title);
        assert!(
            found.iter().any(|e| matches!(e, aether_studio::command_palette::Entry::Ui(u) if u.id == c.id)),
            "{} not found by its title",
            c.id
        );
    }
    for spec in editor_commands::all() {
        assert!(
            entries(spec.name)
                .iter()
                .any(|e| matches!(e, aether_studio::command_palette::Entry::Host(h) if h.name == spec.name)),
            "editor command {} missing from the palette",
            spec.name
        );
    }

    // Typing a few letters and pressing Enter really does it.
    let dir = temp_dir("palette");
    let mut app = app_at(1280, 720, &dir, None);
    run_from_palette(&mut app, "toggle outliner");
    assert!(app.chrome.outliner_open);
    run_from_palette(&mut app, "toggle details");
    assert!(app.chrome.inspector_open);
    run_from_palette(&mut app, "toggle content");
    assert!(app.chrome.content_open);
    run_from_palette(&mut app, "hide all panels");
    assert!(!app.chrome.outliner_open && !app.chrome.inspector_open && !app.chrome.content_open);
    run_from_palette(&mut app, "show all");
    assert!(app.chrome.outliner_open && app.chrome.inspector_open && app.chrome.content_open);
    run_from_palette(&mut app, "material graph");
    assert_eq!(app.workspace_tool, WorkspaceTool::MaterialGraph);
    run_from_palette(&mut app, "material graph");
    assert_eq!(app.workspace_tool, WorkspaceTool::None);
    run_from_palette(&mut app, "blueprint graph");
    assert_eq!(app.active_tab, StudioTab::BlueprintGraph);
    run_from_palette(&mut app, "scene viewport");
    assert_eq!(app.active_tab, StudioTab::SceneViewport);
    // Fuzzy: letters in order, not a whole word.
    run_from_palette(&mut app, "focs mde");
    assert!(app.chrome.focus);
    run_from_palette(&mut app, "reset layout");
    assert!(!app.chrome.focus && !app.chrome.outliner_open && !app.chrome.content_open);
    drop(app);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn focus_mode_hides_everything_and_hotkeys_toggle_it() {
    let dir = temp_dir("focus");
    for (w, h) in [(1920, 1080), (1280, 720)] {
        let mut app = app_at(w, h, &dir, None);
        key(&mut app, VK_F11);
        assert!(app.chrome.focus);
        let layout = app.layout_for(w, h);
        assert_eq!(layout.viewport, Rect::new(0.0, 0.0, w as f32, h as f32));
        assert!((layout.viewport_fraction() - 1.0).abs() < 1e-6);
        frame(&mut app, UiInputState::default());
        // No toolbar or strip controls are drawn; only the viewport's own may remain.
        assert!(
            app.ui
                .hit_regions
                .iter()
                .all(|r| r.panel == PanelId::Viewport),
            "{w}x{h}: chrome controls left in focus mode"
        );
        key(&mut app, VK_F11);
        assert!(!app.chrome.focus);
        key(&mut app, VK_F11);
        key(&mut app, VK_ESCAPE);
        assert!(!app.chrome.focus, "Esc leaves focus mode");

        // Ctrl+K opens the palette, also in focus mode.
        key(&mut app, VK_F11);
        let mut input = UiInputState {
            ctrl: true,
            ..Default::default()
        };
        input.just_pressed_keys.insert(u32::from(b'K'));
        frame(&mut app, input);
        assert!(app.palette.open, "Ctrl+K opens the palette");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn selecting_an_object_shows_a_compact_inspector_card_in_the_viewport() {
    let dir = temp_dir("card");
    let mut app = app_at(1920, 1080, &dir, None);
    frame(&mut app, UiInputState::default());
    assert!(app.outliner.primary_selection.is_some(), "starter scene selects an object");
    assert!(region(&app, "sel.details").is_some(), "no contextual card for the selection");
    assert!(!app.chrome.inspector_open);
    let vp = app.layout_for(1920, 1080).viewport;
    assert!(vp.contains_rect(&region(&app, "sel.details").unwrap(), 0.5));
    click(&mut app, "sel.details");
    assert!(app.chrome.inspector_open, "the card opens the full Details panel");
    assert!(region(&app, "sel.details").is_none(), "the card gives way to the open panel");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn layout_persists_across_restarts_and_resets() {
    let dir = temp_dir("persist");
    let file = dir.join("layout.json");
    {
        let mut app = app_at(1280, 720, &dir, Some(file.clone()));
        click(&mut app, "strip.panel.inspector");
        click(&mut app, "strip.panel.content");
        assert!(file.exists(), "layout was not written");
    }
    {
        let mut app = app_at(1280, 720, &dir, Some(file.clone()));
        assert!(app.chrome.inspector_open && app.chrome.content_open && !app.chrome.outliner_open);
        frame(&mut app, UiInputState::default());
        assert!(app.ui.hit_regions.iter().any(|r| r.panel == PanelId::Inspector));
        run_from_palette(&mut app, "reset layout");
        assert!(!app.chrome.inspector_open && !app.chrome.content_open);
    }
    {
        let app = app_at(1280, 720, &dir, Some(file));
        assert!(!app.chrome.inspector_open && !app.chrome.content_open, "reset was not saved");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
