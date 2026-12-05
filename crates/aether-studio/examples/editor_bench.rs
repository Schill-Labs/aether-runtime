//! Editor speed measurements.
//!
//! `cargo run --release --locked -p aether-studio --example editor_bench -- <output folder>`
//!
//! Writes `speed.json` and `speed.txt`. Everything runs offscreen through the same calls the
//! window's event loop makes. A GPU frame is only counted as finished after the image has been read
//! back, so those figures include the read back.

use aether_core::world_doc::{EntityId, MeshRef, UnifiedScene};
use aether_host::content;
use aether_render::{GizmoAxis, GizmoMode};
use aether_studio::{BackendPreference, MockDialogBridge, StudioApp, StudioConfig, UiInputState};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Instant;

const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;
const DT: f32 = 1.0 / 60.0;
const OBJECTS: usize = 10_000;
const UNDO_OBJECTS: usize = 1_000;
const IMPORT_BYTES: u64 = 50 * 1024 * 1024;

type Result<T> = std::result::Result<T, String>;
type Section<'a> = (&'static str, &'a dyn Fn(&Path) -> Result<Value>);

fn ms(from: Instant) -> f64 {
    from.elapsed().as_secs_f64() * 1000.0
}

/// Median, fastest and slowest of a set of timings.
fn spread(mut values: Vec<f64>) -> Value {
    values.sort_by(f64::total_cmp);
    let round = |v: f64| (v * 100.0).round() / 100.0;
    let at = |q: f64| round(values[((values.len() - 1) as f64 * q).round() as usize]);
    json!({"median_ms": at(0.5), "min_ms": at(0.0), "p95_ms": at(0.95), "max_ms": at(1.0), "samples": values.len()})
}

fn studio(dir: &Path) -> Result<StudioApp> {
    let config = StudioConfig {
        width: WIDTH,
        height: HEIGHT,
        backend: BackendPreference::Auto,
        workspace_dir: dir.to_path_buf(),
        offline: true,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        config,
        dir.join("vault.json"),
        dir.join("cache"),
        Arc::new(MockDialogBridge::new()),
    )?;
    app.viewport.open_offscreen(&app.config)?;
    Ok(app)
}

fn editor_frame(app: &mut StudioApp, input: UiInputState) -> Result<()> {
    app.step_headless_frame(input, DT)?;
    if let Some(r) = app.viewport.active_renderer_mut() {
        r.frame();
    }
    Ok(())
}

/// Wait until the GPU has produced the image.
fn finish_gpu(app: &mut StudioApp) -> Result<()> {
    let r = app
        .viewport
        .offscreen_renderer
        .as_mut()
        .ok_or("no offscreen renderer")?;
    pollster::block_on(r.capture_rgba()).map_err(|e| e.to_string())?;
    Ok(())
}

fn full_frame(app: &mut StudioApp, input: UiInputState) -> Result<()> {
    editor_frame(app, input)?;
    finish_gpu(app)
}

/// A flat field of `count` cubes under the starter lights.
fn cube_field(count: usize) -> UnifiedScene {
    let mut scene = UnifiedScene::new("benchmark");
    let root = scene.spawn("World");
    if let Some(e) = scene.get_mut(root) {
        e.tags.insert("root".into());
    }
    let material = scene.alloc_material("Grey".to_string());
    let side = (count as f32).sqrt().ceil() as usize;
    for i in 0..count {
        let id = scene.spawn(format!("cube_{i}"));
        if let Some(e) = scene.get_mut(id) {
            e.transform.translation = [
                (i % side) as f32 * 1.5 - side as f32 * 0.75,
                0.5,
                (i / side) as f32 * 1.5 - side as f32 * 0.75,
            ];
            e.mesh = Some(MeshRef {
                asset_path: "primitive:cube".into(),
                ..Default::default()
            });
            e.material = Some(material);
        }
        scene.reparent(id, Some(root));
    }
    scene.propagate_transforms();
    scene
}

fn first_cube(app: &StudioApp) -> Result<EntityId> {
    app.host
        .unified()
        .scene
        .entities
        .values()
        .find(|e| e.mesh.is_some())
        .map(|e| e.id)
        .ok_or_else(|| "the scene holds no cube".to_string())
}

/// The child process of the start-up measurement: open the editor, finish one frame, say so.
fn startup_child(dir: &Path) -> Result<()> {
    let mut app = studio(dir)?;
    full_frame(&mut app, UiInputState::default())?;
    println!("ready");
    std::io::stdout().flush().map_err(|e| e.to_string())
}

fn startup(dir: &Path, runs: usize) -> Result<Value> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut times = Vec::new();
    for i in 0..runs {
        let work = dir.join(format!("start{i}"));
        std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
        let from = Instant::now();
        let mut child = Command::new(&exe)
            .arg("--startup-child")
            .arg(&work)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let out = child.stdout.take().ok_or("no child output")?;
        let ready = BufReader::new(out)
            .lines()
            .map_while(std::result::Result::ok)
            .any(|l| l == "ready");
        let took = ms(from);
        let status = child.wait().map_err(|e| e.to_string())?;
        if !ready {
            return Err(format!("the start-up child failed: {status}"));
        }
        times.push(took);
    }
    Ok(spread(times))
}

fn scene_open_and_frames(dir: &Path) -> Result<Value> {
    let path = dir.join("field.aether");
    std::fs::write(&path, cube_field(OBJECTS).to_aether_text()).map_err(|e| e.to_string())?;
    let mut opens = Vec::new();
    for _ in 0..3 {
        let mut app = studio(dir)?;
        full_frame(&mut app, UiInputState::default())?;
        let from = Instant::now();
        app.open_aether_path(&path)?;
        full_frame(&mut app, UiInputState::default())?;
        opens.push(ms(from));
    }

    let mut app = studio(dir)?;
    app.open_aether_path(&path)?;
    app.viewport.camera.distance = 120.0;
    app.viewport.camera.pitch_rad = 0.6;
    app.mark_camera_dirty();
    full_frame(&mut app, UiInputState::default())?;
    let stats = app
        .viewport
        .active_renderer_mut()
        .ok_or("no renderer")?
        .frame_stats();
    if (stats.instances as usize) < OBJECTS {
        return Err(format!(
            "only {} of {OBJECTS} objects were drawn",
            stats.instances
        ));
    }

    let mut still = Vec::new();
    for _ in 0..60 {
        let from = Instant::now();
        full_frame(&mut app, UiInputState::default())?;
        still.push(ms(from));
    }
    let mut moving = Vec::new();
    for _ in 0..30 {
        app.viewport.camera.yaw_rad += 0.01;
        app.mark_camera_dirty();
        let from = Instant::now();
        full_frame(&mut app, UiInputState::default())?;
        moving.push(ms(from));
    }

    let cube = first_cube(&app)?;
    app.run_command("select", json!({"ids": [cube.0]}))?;
    app.gizmo.set_mode(GizmoMode::Translate);
    app.gizmo.snap_enabled = false;
    full_frame(&mut app, UiInputState::default())?;
    let camera = app.viewport.camera.to_render_camera();
    let size = (WIDTH, HEIGHT);
    let centre = [WIDTH as f32 * 0.5, HEIGHT as f32 * 0.5];
    app.gizmo
        .begin_drag_on_axis(&mut app.host, &camera, cube, GizmoAxis::X, centre, size)?;
    let before = app.host.unified().scene.entities[&cube]
        .transform
        .translation;
    let mut drag = Vec::new();
    for step in 1..=30 {
        let from = Instant::now();
        app.gizmo.update_drag(
            &mut app.host,
            &camera,
            centre[0] + step as f32 * 6.0,
            centre[1],
            WIDTH,
            HEIGHT,
        )?;
        full_frame(&mut app, UiInputState::default())?;
        drag.push(ms(from));
    }
    app.gizmo.end_drag(&mut app.host)?;
    if app.host.unified().scene.entities[&cube]
        .transform
        .translation
        == before
    {
        return Err("the measured drag moved nothing".into());
    }

    Ok(json!({
        "objects": OBJECTS,
        "objects_drawn": stats.instances,
        "triangles": stats.triangles,
        "scene_open_to_first_image": spread(opens),
        "frame_camera_still": spread(still),
        "frame_camera_moving": spread(moving),
        "gizmo_drag_input_to_image": spread(drag),
    }))
}

fn undo(dir: &Path) -> Result<Value> {
    let path = dir.join("thousand.aether");
    std::fs::write(&path, cube_field(UNDO_OBJECTS).to_aether_text()).map_err(|e| e.to_string())?;
    let mut app = studio(dir)?;
    app.open_aether_path(&path)?;
    app.run_command("select_all", json!({}))?;
    let selected = app.host.unified().editor.selection.len();
    if selected < UNDO_OBJECTS {
        return Err(format!("only {selected} objects selected"));
    }
    let probe = first_cube(&app)?;
    let home = app.host.unified().scene.entities[&probe]
        .transform
        .translation;
    let (mut edit, mut back, mut image) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..10 {
        let from = Instant::now();
        app.run_command(
            "translate",
            json!({"delta": [0.0, 1.0, 0.0], "snap": false}),
        )?;
        edit.push(ms(from));
        full_frame(&mut app, UiInputState::default())?;
        let from = Instant::now();
        if !app.undo()? {
            return Err("nothing to undo".into());
        }
        back.push(ms(from));
        full_frame(&mut app, UiInputState::default())?;
        image.push(ms(from));
        if app.host.unified().scene.entities[&probe]
            .transform
            .translation
            != home
        {
            return Err("undo did not restore the position".into());
        }
    }
    Ok(json!({
        "objects_edited": selected,
        "edit_command": spread(edit),
        "undo_command": spread(back),
        "undo_to_finished_image": spread(image),
    }))
}

fn import(dir: &Path) -> Result<Value> {
    // Pick the grid size that lands just above the target.
    let probe = dir.join("probe.glb");
    let small = content::write_test_glb(&probe, 100, 512)?;
    let larger = content::write_test_glb(&probe, 200, 512)?;
    let per_cell = (larger - small) as f64 / f64::from(200 * 200 - 100 * 100);
    let cells = ((IMPORT_BYTES.saturating_sub(small) as f64 / per_cell + 10_000.0).sqrt() * 1.002)
        .ceil() as u32;
    let source = dir.join("fifty.glb");
    let bytes = content::write_test_glb(&source, cells, 512)?;
    if bytes < IMPORT_BYTES {
        return Err(format!("test model is only {bytes} bytes"));
    }

    let (mut total, mut longest_stall, mut commit_frame) = (Vec::new(), Vec::new(), Vec::new());
    let mut triangles = 0;
    for i in 0..3 {
        let project = dir.join(format!("project{i}"));
        let mut app = studio(dir)?;
        app.run_command("project_open", json!({"path": project}))?;
        full_frame(&mut app, UiInputState::default())?;
        let from = Instant::now();
        app.import_content(&source)?;
        let mut worst: f64 = 0.0;
        let mut last = 0.0;
        while app.content.pending() > 0 {
            let frame = Instant::now();
            editor_frame(&mut app, UiInputState::default())?;
            last = ms(frame);
            worst = worst.max(last);
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        finish_gpu(&mut app)?;
        total.push(ms(from));
        longest_stall.push(worst);
        commit_frame.push(last);
        triangles = app
            .host
            .unified()
            .content
            .search("fifty", None)
            .first()
            .ok_or_else(|| format!("import failed: {}", app.status_message))?
            .triangles;
    }
    Ok(json!({
        "file_bytes": bytes,
        "triangles": triangles,
        "import_start_to_ready": spread(total),
        "longest_editor_frame_during_import": spread(longest_stall),
        "frame_that_installed_the_asset": spread(commit_frame),
    }))
}

fn describe(name: &str, value: &Value, out: &mut String) {
    if let Some(median) = value.get("median_ms") {
        out.push_str(&format!(
            "{name:<52} median {median:>9} ms   min {:>9}   p95 {:>9}   n={}\n",
            value["min_ms"], value["p95_ms"], value["samples"]
        ));
    } else if let Some(map) = value.as_object() {
        for (k, v) in map {
            let full = if name.is_empty() {
                k.clone()
            } else {
                format!("{name}.{k}")
            };
            describe(&full, v, out);
        }
    } else {
        out.push_str(&format!("{name:<52} {value}\n"));
    }
}

fn run(out_dir: &Path) -> Result<()> {
    if cfg!(debug_assertions) {
        eprintln!("warning: this is a debug build; its timings mean little");
    }
    let work = std::env::temp_dir().join(format!("aether_editor_bench_{}", std::process::id()));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let mut results = json!({
        "build": if cfg!(debug_assertions) { "debug" } else { "release" },
        "viewport": [WIDTH, HEIGHT],
        "logical_cpus": std::thread::available_parallelism().map_or(0, |n| n.get()),
        "note": "offscreen, warm file cache; other builds may have been running on the machine",
    });
    let adapter = {
        let mut app = studio(&work)?;
        app.viewport
            .active_renderer_mut()
            .map(|r| format!("{:?}", r.frame_stats().backend))
    };
    results["backend"] = json!(adapter);
    let sections: [Section<'_>; 4] = [
        ("start_to_first_image", &|d| startup(d, 7)),
        ("scene_10000", &scene_open_and_frames),
        ("undo_1000", &undo),
        ("import_50mb_gltf", &import),
    ];
    let mut failed = Vec::new();
    for (name, section) in sections {
        eprintln!("measuring {name}");
        results[name] = match section(&work) {
            Ok(v) => v,
            Err(e) => {
                failed.push(format!("{name}: {e}"));
                json!({"failed": e})
            }
        };
    }
    let mut text = String::new();
    describe("", &results, &mut text);
    print!("{text}");
    std::fs::write(
        out_dir.join("speed.json"),
        serde_json::to_string_pretty(&results).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(out_dir.join("speed.txt"), text).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&work);
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("; "))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [flag, dir] if flag == "--startup-child" => startup_child(&PathBuf::from(dir)),
        [dir] => run(&PathBuf::from(dir)),
        _ => Err("usage: editor_bench <output folder>".to_string()),
    };
    if let Err(e) = result {
        eprintln!("editor_bench: {e}");
        std::process::exit(1);
    }
}
