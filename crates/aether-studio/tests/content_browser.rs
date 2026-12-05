//! The content browser driven through the Studio's own input: open a project, import in the
//! background, see thumbnails, search, drag into the viewport, reimport on change.

use aether_host::content;
use aether_studio::{BackendPreference, MockDialogBridge, StudioApp, StudioConfig, UiInputState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DT: f32 = 1.0 / 60.0;

struct Studio {
    app: StudioApp,
    dialogs: MockDialogBridge,
    dir: PathBuf,
}

impl Drop for Studio {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn studio(tag: &str) -> Studio {
    let dir = std::env::temp_dir().join(format!("aether_browser_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("outside")).unwrap();
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: true,
        open_panels: vec!["all".to_string()],
        ..Default::default()
    };
    let dialogs = MockDialogBridge::new();
    let mut app = StudioApp::new_with_paths(
        cfg,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(dialogs.clone()),
    )
    .unwrap();
    app.viewport.open_offscreen(&app.config).unwrap();
    app.command("scene_new", serde_json::json!({"discard": true}));
    Studio { app, dialogs, dir }
}

fn frame(app: &mut StudioApp, input: UiInputState) {
    app.step_headless_frame(input, DT).unwrap();
}

fn idle(app: &mut StudioApp) {
    frame(app, UiInputState::default());
}

fn centre(app: &StudioApp, id: &str) -> [f32; 2] {
    let r = app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| panic!("no control {id}"))
        .rect;
    [r.x + r.w * 0.5, r.y + r.h * 0.5]
}

fn shows(app: &StudioApp, id: &str) -> bool {
    app.ui.hit_regions.iter().any(|r| r.id == id)
}

fn press_at(app: &mut StudioApp, at: [f32; 2]) {
    frame(
        app,
        UiInputState {
            mouse_x: at[0],
            mouse_y: at[1],
            left_clicked: true,
            left_down: true,
            ..Default::default()
        },
    );
}

fn release_at(app: &mut StudioApp, at: [f32; 2]) {
    frame(
        app,
        UiInputState {
            mouse_x: at[0],
            mouse_y: at[1],
            left_released: true,
            ..Default::default()
        },
    );
}

fn click(app: &mut StudioApp, id: &str) {
    idle(app);
    let at = centre(app, id);
    press_at(app, at);
    release_at(app, at);
}

/// Step frames until the background imports are done, returning how many frames ran while at
/// least one was still pending.
fn finish_imports(app: &mut StudioApp) -> usize {
    let start = Instant::now();
    let mut during = 0;
    while app.content.pending() > 0 {
        idle(app);
        if app.content.pending() > 0 {
            during += 1;
        }
        std::thread::sleep(Duration::from_millis(2));
        assert!(start.elapsed() < Duration::from_secs(120), "import hung");
    }
    idle(app);
    during
}

fn open_project(s: &mut Studio) -> PathBuf {
    let project = s.dir.join("project");
    std::fs::create_dir_all(&project).unwrap();
    s.dialogs.push_folder_response(Some(project.clone()));
    click(&mut s.app, "assets.tab_content");
    click(&mut s.app, "content.project");
    assert_eq!(
        s.app.host.unified().content.root(),
        Some(std::path::absolute(&project).unwrap().as_path()),
        "{}",
        s.app.status_message
    );
    project
}

fn import(s: &mut Studio, source: &Path) -> String {
    s.dialogs.push_open_response(Some(source.to_path_buf()));
    click(&mut s.app, "content.import");
    finish_imports(&mut s.app);
    let library = &s.app.host.unified().content;
    let stem = source.file_stem().unwrap().to_string_lossy().into_owned();
    library
        .search(&stem, None)
        .first()
        .unwrap_or_else(|| panic!("{stem} not imported: {}", s.app.status_message))
        .id
        .clone()
}

/// A 64x64 red and blue checker as an uncompressed TGA.
fn write_checker(path: &Path) {
    let mut bytes = vec![0u8; 18];
    bytes[2] = 2;
    bytes[12] = 64;
    bytes[14] = 64;
    bytes[16] = 24;
    for y in 0..64 {
        for x in 0..64 {
            let red = (x / 8 + y / 8) % 2 == 0;
            bytes.extend_from_slice(if red { &[0, 0, 255] } else { &[255, 0, 0] });
        }
    }
    std::fs::write(path, bytes).unwrap();
}

/// Catches: imports that freeze the editor, missing or blank thumbnails, and a search box that
/// does not filter.
#[test]
fn import_runs_in_the_background_and_shows_a_searchable_thumbnail() {
    let mut s = studio("import");
    open_project(&mut s);
    let source = s.dir.join("outside").join("waves.glb");
    content::write_test_glb(&source, 400, 2048).unwrap();
    s.dialogs.push_open_response(Some(source));
    click(&mut s.app, "content.import");
    let during = finish_imports(&mut s.app);
    assert!(during > 0, "no frame ran while the import was pending");

    let id = s.app.host.unified().content.search("waves", None)[0]
        .id
        .clone();
    let tile = format!("content.item.{id}");
    assert!(shows(&s.app, &tile), "no tile for {id}");
    let painted = s.app.ui.draw.thumbs.iter().flatten().any(|t| {
        let colours: std::collections::BTreeSet<[u8; 3]> = t
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        colours.len() > 20
    });
    assert!(painted, "the thumbnail is blank");

    click(&mut s.app, "content.search");
    frame(
        &mut s.app,
        UiInputState {
            typed_chars: "zzz".chars().collect(),
            ..Default::default()
        },
    );
    assert!(!shows(&s.app, &tile), "search did not filter");
    for _ in 0..3 {
        frame(
            &mut s.app,
            UiInputState {
                backspace: true,
                ..Default::default()
            },
        );
    }
    assert!(shows(&s.app, &tile), "clearing the search lost the tile");
}

/// Catches: drag and drop that places nothing or in the wrong spot, a texture drop that changes no
/// material, and placement that cannot be undone.
#[test]
fn dragging_into_the_viewport_places_and_textures() {
    let mut s = studio("drag");
    open_project(&mut s);
    let model = s.dir.join("outside").join("grid.glb");
    content::write_test_glb(&model, 8, 64).unwrap();
    let id = import(&mut s, &model);
    let image = s.dir.join("outside").join("checker.tga");
    write_checker(&image);
    let texture = import(&mut s, &image);

    s.app.viewport.camera.target = [0.0, 0.0, 0.0];
    s.app.viewport.camera.distance = 8.0;
    s.app.viewport.camera.pitch_rad = 0.7;
    idle(&mut s.app);
    let before = s.app.host.unified().scene.len();
    let layout = s.app.layout_for(1280, 720);
    // The picture covers the window, so the window's centre looks at the camera target; the
    // viewport panel's centre is somewhere else.
    let target = [640.0, 360.0];
    assert!(layout.viewport.contains(target[0], target[1]));
    let from = centre(&s.app, &format!("content.item.{id}"));
    press_at(&mut s.app, from);
    release_at(&mut s.app, target);
    let bridge = s.app.host.unified();
    assert_eq!(
        bridge.scene.len(),
        before + 1,
        "nothing placed: {}",
        s.app.status_message
    );
    let placed = *bridge.editor.selection.last().unwrap();
    let at = bridge.scene.get(placed).unwrap().transform.translation;
    assert_eq!(at[1], 0.0, "not on the ground: {at:?}");
    assert!(
        at[0].abs() < 0.5 && at[2].abs() < 0.5,
        "the centre of the view looks at the origin, got {at:?}"
    );

    // A press and release on the tile itself is a click, not a drop.
    click(&mut s.app, &format!("content.item.{id}"));
    assert_eq!(s.app.host.unified().scene.len(), before + 1);

    idle(&mut s.app);
    // What reaches the screen: the checker's tile shows its red and blue squares.
    let tile = s
        .app
        .ui
        .hit_regions
        .iter()
        .find(|r| r.id == format!("content.item.{texture}"))
        .unwrap()
        .rect;
    let (w, h, window) = s.app.capture_window().unwrap();
    let (mut red, mut blue) = (0, 0);
    for y in tile.y as u32..(tile.bottom() as u32).min(h) {
        for x in tile.x as u32..tile.right() as u32 {
            let p = &window[((y * w + x) * 4) as usize..][..3];
            red += u32::from(p[0] > 200 && p[1] < 60 && p[2] < 60);
            blue += u32::from(p[2] > 200 && p[0] < 60 && p[1] < 60);
        }
    }
    assert!(
        red > 500 && blue > 500,
        "thumbnail not on screen: {red} red, {blue} blue"
    );
    if let Ok(dir) = std::env::var("AETHER_EVIDENCE_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        aether_host::write_rgba8_png(&Path::new(&dir).join("content_browser.png"), w, h, &window)
            .unwrap();
    }
    let from = centre(&s.app, &format!("content.item.{texture}"));
    press_at(&mut s.app, from);
    release_at(&mut s.app, target);
    let bridge = s.app.host.unified();
    let material = bridge.scene.get(placed).unwrap().material.unwrap();
    let key = &bridge.scene.materials[&material].textures["base_color"];
    assert!(key.contains("checker"), "texture not assigned: {key}");
    assert!(bridge.cached_texture(key).is_some());

    assert!(s.app.undo().unwrap());
    assert!(s.app.undo().unwrap());
    assert_eq!(s.app.host.unified().scene.len(), before);
}

/// Catches: a changed source file never being picked up, and a dropped file bypassing the library.
#[test]
fn changed_sources_reimport_and_dropped_files_join_the_project() {
    let mut s = studio("reimport");
    open_project(&mut s);
    let model = s.dir.join("outside").join("grid.glb");
    content::write_test_glb(&model, 8, 64).unwrap();
    let before = s.app.host.unified().scene.len();
    s.app.drop_queue.push(model.clone());
    idle(&mut s.app);
    finish_imports(&mut s.app);
    let bridge = s.app.host.unified();
    assert_eq!(
        bridge.scene.len(),
        before,
        "a drop imports, it does not place"
    );
    let entry = bridge.content.search("grid", None)[0].clone();
    assert_eq!((entry.revision, entry.triangles), (1, 128));

    content::write_test_glb(&model, 12, 64).unwrap();
    let start = Instant::now();
    loop {
        // One second of editor time passes every two frames.
        s.app
            .step_headless_frame(UiInputState::default(), 0.5)
            .unwrap();
        let now = s.app.host.unified().content.get(&entry.id).unwrap().clone();
        if now.revision == 2 {
            assert_eq!(now.triangles, 288);
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "never reimported"
        );
    }
}
