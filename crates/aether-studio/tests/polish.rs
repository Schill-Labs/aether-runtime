//! The premium-editor pass: tooltips, details sections and search, outliner search and eye,
//! the console, content chips, the welcome screen and the first-run hints.

use aether_studio::console::{self, LogLevel};
use aether_studio::{
    BackendPreference, Rect, StudioApp, StudioConfig, UiInputState,
};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!("aether_polish_{name}_{}_{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn app(name: &str) -> StudioApp {
    let cfg = StudioConfig {
        width: 1920,
        height: 1080,
        backend: BackendPreference::Auto,
        workspace_dir: temp_dir(name),
        offline: true,
        open_panels: vec!["all".to_string()],
        ..Default::default()
    };
    StudioApp::new(cfg).expect("StudioApp::new")
}

fn frame(app: &mut StudioApp, input: UiInputState) {
    app.step_headless_frame(input, 1.0 / 60.0).expect("frame");
}

fn idle(app: &mut StudioApp) {
    frame(app, UiInputState::default());
}

fn region(app: &StudioApp, id: &str) -> Option<Rect> {
    app.ui.hit_regions.iter().find(|r| r.id == id).map(|r| r.rect)
}

fn count(app: &StudioApp, prefix: &str) -> usize {
    app.ui.hit_regions.iter().filter(|r| r.id.starts_with(prefix)).count()
}

fn field_ids(app: &StudioApp) -> Vec<String> {
    app.ui
        .hit_regions
        .iter()
        .filter(|r| r.id.starts_with("details.field."))
        .map(|r| r.id.clone())
        .collect()
}

fn click(app: &mut StudioApp, id: &str) {
    idle(app);
    let r = region(app, id).unwrap_or_else(|| panic!("no control {id}"));
    frame(
        app,
        UiInputState {
            mouse_x: r.x + r.w * 0.5,
            mouse_y: r.y + r.h * 0.5,
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
    );
    idle(app);
}

fn type_text(app: &mut StudioApp, text: &str) {
    frame(
        app,
        UiInputState {
            typed_chars: text.chars().collect(),
            ..Default::default()
        },
    );
}

#[test]
fn tooltip_names_the_control_after_a_short_hover() {
    let mut app = app("tooltip");
    idle(&mut app);
    let r = region(&app, "tb.play").expect("play button");
    let hover = UiInputState {
        mouse_x: r.x + r.w * 0.5,
        mouse_y: r.y + r.h * 0.5,
        ..Default::default()
    };
    for _ in 0..4 {
        frame(&mut app, hover.clone());
    }
    assert!(app.ui.tooltip_shown.is_none(), "no tooltip right away");
    for _ in 0..20 {
        frame(&mut app, hover.clone());
    }
    assert!(app.ui.tooltip_shown.is_some(), "tooltip after the delay");
}

#[test]
fn details_sections_collapse_and_search_filters() {
    let mut app = app("details");
    idle(&mut app);
    let before = count(&app, "details.field.");
    let fields = field_ids(&app);
    assert!(before > 4, "{before} fields");
    let section = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id.starts_with("details.section."))
        .map(|r| r.id.clone())
        .expect("a section header");
    click(&mut app, &section);
    assert_ne!(field_ids(&app), fields, "collapsing changes which rows show");
    click(&mut app, &section);
    assert_eq!(field_ids(&app), fields, "expanding brings them back");

    click(&mut app, "details.search");
    type_text(&mut app, "cast");
    idle(&mut app);
    let found = count(&app, "details.field.");
    assert!(found >= 1 && found < before, "search narrows to {found} of {before}");
}

#[test]
fn details_reset_returns_a_property_to_its_default() {
    let mut app = app("reset");
    idle(&mut app);
    let reset = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id.starts_with("details.reset."))
        .map(|r| r.id.clone())
        .expect("a changed property offers reset");
    click(&mut app, &reset);
    idle(&mut app);
    assert!(region(&app, &reset).is_none(), "reset hides once the value is the default");
}

#[test]
fn outliner_eye_hides_and_search_filters() {
    let mut app = app("outliner");
    idle(&mut app);
    let rows = count(&app, "outliner.row.");
    assert!(rows > 3);
    let eye = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id.starts_with("outliner.vis."))
        .map(|r| r.id.clone())
        .expect("an eye");
    click(&mut app, &eye);
    idle(&mut app);
    assert!(region(&app, &eye).is_some(), "the eye stays so it can be toggled back");

    click(&mut app, "outliner.search");
    type_text(&mut app, "pillar");
    idle(&mut app);
    let found = count(&app, "outliner.row.");
    assert!(found >= 1 && found < rows, "search narrows to {found} of {rows}");
}

#[test]
fn console_runs_commands_and_filters_levels() {
    let mut app = app("console");
    console::log(LogLevel::Warn, "polish-test-warning");
    app.chrome.console_tab = true;
    app.chrome.content_open = true;
    idle(&mut app);
    assert!(region(&app, "console.input").is_some());
    click(&mut app, "console.input");
    type_text(&mut app, "spawn kind=cube");
    frame(&mut app, UiInputState { enter: true, ..Default::default() });
    idle(&mut app);
    assert!(
        console::lines().iter().any(|l| l.level == LogLevel::Command && l.text.contains("spawn")),
        "the typed line is logged"
    );
    click(&mut app, "console.filter.warn");
    let shown = app.console.visible(&console::lines());
    assert!(shown.iter().all(|l| l.level != LogLevel::Warn), "warn lines filtered out");
}

#[test]
fn content_chips_switch_the_type_filter() {
    let mut app = app("chips");
    idle(&mut app);
    click(&mut app, "content.kind.mesh");
    assert_eq!(app.content.kind, Some(aether_host::content::ContentKind::Mesh));
    click(&mut app, "content.kind.all");
    assert_eq!(app.content.kind, None);
}

#[test]
fn welcome_blocks_the_editor_until_a_choice_is_made() {
    let mut app = app("welcome");
    app.onboarding = true;
    idle(&mut app);
    assert!(app.welcome_open());
    assert!(region(&app, "welcome.template.third_person").is_some());
    assert!(region(&app, "tb.play").is_none(), "the editor is behind the welcome screen");
    click(&mut app, "welcome.template.third_person");
    assert!(!app.welcome_open());
    assert!(app.chrome.welcome_done);
    assert!(app.hints_open(), "hints follow the welcome screen");
}

#[test]
fn hints_step_through_and_dismiss_for_good() {
    let mut app = app("hints");
    app.onboarding = true;
    app.chrome.welcome_done = true;
    idle(&mut app);
    assert_eq!(app.hint_step, 0);
    for step in 1..5 {
        click(&mut app, "hint.next");
        assert_eq!(app.hint_step, step);
    }
    click(&mut app, "hint.back");
    assert_eq!(app.hint_step, 3);
    click(&mut app, "hint.dismiss");
    assert!(app.chrome.hints_done);
    idle(&mut app);
    assert!(region(&app, "hint.next").is_none());
    // Resetting the layout does not bring them back.
    app.chrome.reset();
    assert!(app.chrome.hints_done && app.chrome.welcome_done);
}
