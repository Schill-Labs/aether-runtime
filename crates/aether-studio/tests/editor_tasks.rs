//! The twenty standard editor tasks of `docs/editor/STUDIO_AUDIT.md`, carried out in the Studio
//! through the command surface the palette and agents use, each checked and timed.
//!
//! With `AETHER_EVIDENCE_DIR` set, writes `tasks.json` and `tasks.md` there. Times are machine
//! execution time including one finished editor frame; they are not how long a person takes.

use aether_core::world_doc::{EntityId, UnifiedScene};
use aether_host::content;
use aether_studio::{BackendPreference, MockDialogBridge, StudioApp, StudioConfig, UiInputState};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

const DT: f32 = 1.0 / 60.0;

type Check = Result<(), String>;

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if $cond {
        } else {
            return Err(format!($($why)+));
        }
    };
}

#[derive(Clone, Copy)]
enum Outcome {
    Yes,
    Partial(&'static str),
    No(&'static str),
}

struct Env {
    app: StudioApp,
    dir: PathBuf,
    project: PathBuf,
}

fn studio(dir: &Path) -> StudioApp {
    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.to_path_buf(),
        offline: true,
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
    app
}

fn frame(app: &mut StudioApp) -> Check {
    app.step_headless_frame(UiInputState::default(), DT)?;
    Ok(())
}

fn picture(app: &mut StudioApp) -> Result<Vec<u8>, String> {
    for _ in 0..2 {
        frame(app)?;
    }
    Ok(app.capture_window()?.2)
}

impl Env {
    fn run(&mut self, name: &str, args: Value) -> Result<Value, String> {
        self.app
            .run_command(name, args)
            .map_err(|e| format!("{name}: {e}"))
    }

    fn scene(&self) -> &UnifiedScene {
        &self.app.host.unified().scene
    }

    fn text(&self) -> String {
        self.scene().to_aether_text()
    }

    fn spawn(&mut self, kind: &str, at: [f32; 3]) -> Result<u64, String> {
        self.run("spawn", json!({"kind": kind, "position": at}))?["id"]
            .as_u64()
            .ok_or_else(|| "spawn returned no id".to_string())
    }

    fn at(&self, id: u64) -> Result<[f32; 3], String> {
        let e = self
            .scene()
            .get(EntityId(id))
            .ok_or_else(|| format!("no entity {id}"))?;
        let m = e.world_matrix;
        Ok([m[3][0], m[3][1], m[3][2]])
    }

    fn asset(&mut self, source: &Path) -> Result<String, String> {
        self.run("asset_import", json!({"source": source}))?["id"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| "import returned no id".to_string())
    }

    fn place(&mut self, asset: &str, at: [f32; 3]) -> Result<u64, String> {
        self.run("asset_place", json!({"asset": asset, "position": at}))?["id"]
            .as_u64()
            .ok_or_else(|| "place returned no id".to_string())
    }

    fn fresh_level(&mut self) -> Check {
        self.run("scene_new", json!({"discard": true}))?;
        Ok(())
    }
}

fn ids(value: &Value) -> Result<Vec<u64>, String> {
    value["ids"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .ok_or_else(|| format!("no ids in {value}"))
}

fn new_level(env: &mut Env) -> Check {
    env.fresh_level()?;
    ensure!(env.scene().len() == 1, "{} entities", env.scene().len());
    Ok(())
}

fn place_fifty(env: &mut Env) -> Check {
    env.fresh_level()?;
    env.run("snap_set", json!({"enabled": true, "translate_m": 1.0}))?;
    let first = env.spawn("cube", [0.0, 0.5, 0.0])?;
    let mut all = ids(&env.run("duplicate", json!({"ids": [first], "count": 49}))?)?;
    all.push(first);
    ensure!(all.len() == 50, "{} props", all.len());
    env.run(
        "arrange_grid",
        json!({"ids": all, "columns": 10, "spacing": 2.0, "origin": [0.0, 0.5, 0.0]}),
    )?;
    env.run("translate", json!({"ids": all, "delta": [3.2, 0.0, 0.0]}))?;
    let mut seen = std::collections::BTreeSet::new();
    for &id in &all {
        let p = env.at(id)?;
        ensure!(
            (p[0] - p[0].round()).abs() < 1e-4 && (p[2] - p[2].round()).abs() < 1e-4,
            "off the grid: {p:?}"
        );
        seen.insert((p[0].round() as i32, p[2].round() as i32));
    }
    ensure!(seen.len() == 50, "props overlap: {} cells", seen.len());
    env.run("snap_set", json!({"enabled": false}))?;
    Ok(())
}

fn transform_selection(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [1.0, 0.0, 0.0])?;
    let b = env.spawn("cube", [3.0, 0.0, 0.0])?;
    env.run("select", json!({"ids": [b, a]}))?;
    env.run("translate", json!({"delta": [0.0, 2.0, 0.0]}))?;
    env.run("rotate", json!({"axis": "y", "degrees": 90.0}))?;
    env.run("scale", json!({"factor": [2.0, 2.0, 2.0]}))?;
    let (pa, pb) = (env.at(a)?, env.at(b)?);
    ensure!((pa[1] - 2.0).abs() < 1e-4, "not moved: {pa:?}");
    let apart = ((pa[0] - pb[0]).powi(2) + (pa[2] - pb[2]).powi(2)).sqrt();
    ensure!((pa[2] - pb[2]).abs() > 1.0, "not rotated: {pa:?} {pb:?}");
    ensure!((apart - 4.0).abs() < 1e-3, "spacing not scaled: {apart}");
    Ok(())
}

fn group_and_reparent(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [0.0, 0.0, 0.0])?;
    let b = env.spawn("cube", [4.0, 0.0, 0.0])?;
    let c = env.spawn("sphere", [9.0, 1.0, 0.0])?;
    let group = env.run("group", json!({"ids": [a, b], "name": "pair"}))?["id"]
        .as_u64()
        .ok_or("group returned no id")?;
    env.run("set_parent", json!({"ids": [c], "parent": group}))?;
    let parent = env.scene().get(EntityId(c)).and_then(|e| e.parent);
    ensure!(parent == Some(EntityId(group)), "not attached: {parent:?}");
    let p = env.at(c)?;
    ensure!((p[0] - 9.0).abs() < 1e-4, "attaching moved it: {p:?}");
    env.run(
        "translate",
        json!({"ids": [group], "delta": [0.0, 5.0, 0.0]}),
    )?;
    ensure!((env.at(c)?[1] - 6.0).abs() < 1e-4, "child did not follow");
    Ok(())
}

fn box_select(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [-1.0, 0.0, 0.0])?;
    let b = env.spawn("cube", [1.0, 0.0, 0.0])?;
    let far = env.spawn("cube", [60.0, 0.0, 0.0])?;
    env.run(
        "view_set",
        json!({"eye": [0.0, 3.0, 10.0], "target": [0.0, 0.0, 0.0], "width": 1280.0, "height": 720.0}),
    )?;
    env.run(
        "select_box",
        json!({"x0": 300.0, "y0": 200.0, "x1": 980.0, "y1": 520.0}),
    )?;
    let selected = &env.app.outliner.selection;
    ensure!(
        selected.contains(&EntityId(a)) && selected.contains(&EntityId(b)),
        "missed: {selected:?}"
    );
    ensure!(!selected.contains(&EntityId(far)), "took the far one");
    Ok(())
}

fn live_material(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [0.0, 0.5, 0.0])?;
    let material = env.run(
        "material_create",
        json!({"name": "paint", "base_color": [0.9, 0.05, 0.05, 1.0], "assign": [a]}),
    )?["material"]
        .as_u64()
        .or_else(|| {
            env.scene()
                .get(EntityId(a))
                .and_then(|e| e.material)
                .map(|m| m.0)
        })
        .ok_or("no material")?;
    env.run("select_none", json!({}))?;
    let red = picture(&mut env.app)?;
    env.run(
        "material_set",
        json!({"material": material, "field": "base_color", "value": [0.05, 0.9, 0.05, 1.0]}),
    )?;
    let green = picture(&mut env.app)?;
    let changed = red
        .chunks(4)
        .zip(green.chunks(4))
        .filter(|(x, y)| x[0].abs_diff(y[0]) > 30 && x[1].abs_diff(y[1]) > 30)
        .count();
    ensure!(
        changed > 200,
        "the picture did not change ({changed} pixels)"
    );
    Ok(())
}

fn textured_gltf(env: &mut Env) -> Check {
    env.fresh_level()?;
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio/Lantern.glb");
    let copy = env.dir.join("sources").join("Lantern.glb");
    std::fs::copy(source, &copy).map_err(|e| e.to_string())?;
    let id = env.asset(&copy)?;
    env.place(&id, [0.0, 0.0, 0.0])?;
    let entry = env
        .app
        .host
        .unified()
        .content
        .get(&id)
        .ok_or("entry missing")?;
    let textured = entry
        .parts
        .iter()
        .filter(|p| p.textures.contains_key("base_color"))
        .count();
    ensure!(
        textured == entry.parts.len() && textured > 0,
        "textures lost"
    );
    Ok(())
}

fn fbx(env: &mut Env) -> Check {
    env.fresh_level()?;
    let path = env.dir.join("sources").join("quad.fbx");
    std::fs::write(
        &path,
        "; FBX 7.4.0 project file\nObjects: {\n  Geometry: 100, \"Geometry::Quad\", \"Mesh\" {\n    Vertices: *12 { a: -1,0,-1, 1,0,-1, 1,0,1, -1,0,1 }\n    PolygonVertexIndex: *4 { a: 0, 1, 2, -4 }\n  }\n}\n",
    )
    .map_err(|e| e.to_string())?;
    let id = env.asset(&path)?;
    env.place(&id, [0.0, 0.0, 0.0])?;
    frame(&mut env.app)
}

fn textures_and_sky(env: &mut Env) -> Check {
    env.fresh_level()?;
    let png = env.dir.join("sources").join("paint.png");
    aether_host::write_rgba8_png(&png, 8, 8, &[10u8, 200, 30, 255].repeat(64))?;
    let sky = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio/studio_small_08_2k.hdr");
    let hdr = env.dir.join("sources").join("sky.hdr");
    std::fs::copy(sky, &hdr).map_err(|e| e.to_string())?;
    let cube = env.spawn("cube", [0.0, 0.5, 0.0])?;
    let material = env.run("material_create", json!({"name": "m", "assign": [cube]}))?;
    let material = material["material"]
        .as_u64()
        .or_else(|| {
            env.scene()
                .get(EntityId(cube))
                .and_then(|e| e.material)
                .map(|m| m.0)
        })
        .ok_or("no material")?;
    let paint = env.asset(&png)?;
    let before = picture(&mut env.app)?;
    env.run(
        "asset_texture",
        json!({"material": material, "slot": "base_color", "asset": paint}),
    )?;
    let sky = env.asset(&hdr)?;
    env.run("asset_environment", json!({"asset": sky}))?;
    ensure!(
        content::environment_of(env.scene()).as_deref() == Some(sky.as_str()),
        "sky not set"
    );
    ensure!(
        picture(&mut env.app)? != before,
        "the picture did not change"
    );
    Ok(())
}

fn place_asset(env: &mut Env) -> Check {
    env.fresh_level()?;
    let source = env.dir.join("sources").join("grid.glb");
    content::write_test_glb(&source, 16, 64)?;
    let id = env.asset(&source)?;
    let top = env.place(&id, [7.0, 1.0, -3.0])?;
    ensure!(env.at(top)? == [7.0, 1.0, -3.0], "wrong place");
    Ok(())
}

fn lights(env: &mut Env) -> Check {
    env.fresh_level()?;
    for (kind, x) in [
        ("point_light", 0.0),
        ("spot_light", 3.0),
        ("directional_light", 6.0),
    ] {
        let id = env.spawn(kind, [x, 4.0, 0.0])?;
        env.run(
            "set",
            json!({"ids": [id], "field": "light.intensity", "value": 3.5}),
        )?;
        env.run(
            "set",
            json!({"ids": [id], "field": "light.color", "value": [1.0, 0.5, 0.2]}),
        )?;
        let light = env
            .scene()
            .get(EntityId(id))
            .and_then(|e| e.light)
            .ok_or("no light")?;
        ensure!((light.intensity - 3.5).abs() < 1e-6, "{kind} intensity");
    }
    Ok(())
}

fn camera_shot(env: &mut Env) -> Check {
    env.fresh_level()?;
    env.run(
        "view_set",
        json!({"eye": [4.0, 3.0, 4.0], "target": [0.0, 1.0, 0.0], "fovy_deg": 35.0}),
    )?;
    env.run("camera_from_view", json!({"name": "shot"}))?;
    let camera = env
        .scene()
        .entities
        .values()
        .find(|e| e.name == "shot" && e.camera.is_some())
        .ok_or("no camera")?;
    let m = camera.world_matrix;
    ensure!((m[3][0] - 4.0).abs() < 1e-3, "camera not at the view");
    let id = camera.id.0;
    env.run("camera_activate", json!({"id": id}))?;
    env.run("view_set", json!({"eye": [0.0, 50.0, 0.1]}))?;
    env.run("view_from_camera", json!({}))?;
    let eye = env.app.host.unified().editor.view.eye;
    ensure!((eye[0] - 4.0).abs() < 1e-3, "view did not return: {eye:?}");
    Ok(())
}

fn terrain(_: &mut Env) -> Check {
    Ok(())
}

fn scatter(env: &mut Env) -> Check {
    env.fresh_level()?;
    let source = env.spawn("cube", [0.0, 0.5, 0.0])?;
    let before = env.scene().len();
    env.run(
        "scatter",
        json!({"ids": [source], "count": 200, "radius": 30.0, "seed": 7, "scale_min": 0.5, "scale_max": 1.5}),
    )?;
    ensure!(
        env.scene().len() >= before + 200,
        "{} added",
        env.scene().len() - before
    );
    Ok(())
}

fn undo_twenty(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [0.0, 0.5, 0.0])?;
    let start = env.at(a)?;
    for _ in 0..20 {
        env.run("translate", json!({"ids": [a], "delta": [0.5, 0.0, 0.0]}))?;
    }
    ensure!((env.at(a)?[0] - 10.0).abs() < 1e-4, "edits lost");
    env.run("undo", json!({"count": 20}))?;
    ensure!(env.at(a)? == start, "not back: {:?}", env.at(a)?);
    env.run("redo", json!({"count": 20}))?;
    ensure!((env.at(a)?[0] - 10.0).abs() < 1e-4, "redo failed");
    Ok(())
}

fn save_and_reopen(env: &mut Env) -> Check {
    env.fresh_level()?;
    let source = env.dir.join("sources").join("grid.glb");
    content::write_test_glb(&source, 12, 64)?;
    let id = env.asset(&source)?;
    env.place(&id, [1.0, 0.0, 1.0])?;
    let light = env.spawn("spot_light", [0.0, 5.0, 0.0])?;
    env.run(
        "add_component",
        json!({"ids": [light], "component": "network"}),
    )?;
    let saved = env.text();
    let path = env.project.join("level.aether");
    env.run("scene_save", json!({"path": path}))?;
    let other = env.dir.join("second");
    std::fs::create_dir_all(&other).map_err(|e| e.to_string())?;
    let mut second = studio(&other);
    second.run_command("scene_open", json!({"path": path, "discard": true}))?;
    let bridge = second.host.unified();
    ensure!(bridge.scene.to_aether_text() == saved, "the text differs");
    ensure!(
        bridge.has_mesh_asset(&content::mesh_key(&id, 0)),
        "geometry missing after reopening"
    );
    Ok(())
}

fn play_and_stop(env: &mut Env) -> Check {
    env.fresh_level()?;
    env.spawn("cube", [0.0, 0.5, 0.0])?;
    env.app.enter_pie()?;
    for _ in 0..30 {
        env.app.step_pie_tick(DT)?;
    }
    ensure!(
        env.app.pie.active && env.app.pie.frame_count >= 30,
        "not playing"
    );
    env.app.exit_pie()
}

fn stop_restores(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [0.0, 8.0, 0.0])?;
    let before = env.text();
    env.app.enter_pie()?;
    env.app
        .host
        .unified_mut()
        .scene
        .get_mut(EntityId(a))
        .ok_or("gone")?
        .transform
        .translation = [9.0, 9.0, 9.0];
    for _ in 0..10 {
        env.app.step_pie_tick(DT)?;
    }
    env.app.exit_pie()?;
    ensure!(
        env.at(a)? == [0.0, 8.0, 0.0],
        "not restored: {:?}",
        env.at(a)?
    );
    let after = UnifiedScene::from_aether_text(&env.text()).map_err(|e| e.to_string())?;
    let before = UnifiedScene::from_aether_text(&before).map_err(|e| e.to_string())?;
    ensure!(
        after.entities.len() == before.entities.len(),
        "entities differ"
    );
    Ok(())
}

fn find_asset(env: &mut Env) -> Check {
    for name in ["barrel.glb", "crate.glb"] {
        let source = env.dir.join("sources").join(name);
        content::write_test_glb(&source, 4, 32)?;
        env.asset(&source)?;
    }
    let found = env.run("asset_search", json!({"query": "barr"}))?;
    let list = found["assets"].as_array().ok_or("no list")?;
    ensure!(list.len() == 1 && list[0]["name"] == "barrel", "{found}");
    Ok(())
}

fn prefab_override(env: &mut Env) -> Check {
    env.fresh_level()?;
    let a = env.spawn("cube", [0.0, 0.5, 0.0])?;
    env.run("prefab_create", json!({"ids": [a], "name": "Crate"}))?;
    let b = ids(&env.run(
        "prefab_spawn",
        json!({"name": "Crate", "position": [3.0, 0.5, 0.0]}),
    )?)?[0];
    let c = ids(&env.run(
        "prefab_spawn",
        json!({"name": "Crate", "position": [6.0, 0.5, 0.0]}),
    )?)?[0];
    env.run(
        "set",
        json!({"ids": [b], "field": "material.roughness", "value": 0.05}),
    )?;
    let rough = |env: &Env, id: u64| -> Result<f32, String> {
        let m = env
            .scene()
            .get(EntityId(id))
            .and_then(|e| e.material)
            .ok_or("no material")?;
        Ok(env.scene().materials[&m].roughness)
    };
    ensure!((rough(env, b)? - 0.05).abs() < 1e-6, "override not set");
    ensure!((rough(env, c)? - 0.5).abs() < 1e-6, "override leaked");
    env.run("prefab_revert", json!({"ids": [b]}))?;
    ensure!((rough(env, b)? - 0.5).abs() < 1e-6, "revert failed");
    Ok(())
}

type Task = (&'static str, Outcome, fn(&mut Env) -> Check, &'static str);

const TASKS: [Task; 20] = [
    (
        "Create a new empty level",
        Outcome::Yes,
        new_level,
        "Ctrl+N (twice if there are unsaved changes).",
    ),
    (
        "Place 50 props with grid snapping",
        Outcome::Yes,
        place_fifty,
        "+Cube; Ctrl+P, duplicate, count=49; Ctrl+P, arrange_grid, columns=10 spacing=2.",
    ),
    (
        "Transform a multi-selection",
        Outcome::Yes,
        transform_selection,
        "Drag a box or Ctrl+click rows; W, E or R and drag a handle; or type in Details.",
    ),
    (
        "Group and reparent objects",
        Outcome::Partial("no drag and drop in the outliner; attach goes through the palette"),
        group_and_reparent,
        "Select, Ctrl+G; Ctrl+P, set_parent, parent=<id>.",
    ),
    (
        "Box-select objects",
        Outcome::Yes,
        box_select,
        "Drag from empty space in the viewport; Shift adds.",
    ),
    (
        "Edit a material and see it live",
        Outcome::Partial("fields and palette only; no node graph editing through commands"),
        live_material,
        "Select; edit the material rows in Details.",
    ),
    (
        "Import a textured glTF",
        Outcome::Yes,
        textured_gltf,
        "Content, Project..., Import..., or drop the file on the window.",
    ),
    (
        "Import an FBX",
        Outcome::Partial("ASCII FBX only; binary FBX needs Blender installed"),
        fbx,
        "As task 7.",
    ),
    (
        "Import PNG and HDR/EXR, assign as texture and environment",
        Outcome::Yes,
        textures_and_sky,
        "Import; drag the texture onto an object; drag the sky into the viewport.",
    ),
    (
        "Place an imported asset where wanted",
        Outcome::Yes,
        place_asset,
        "Drag the tile into the viewport.",
    ),
    (
        "Lay out lights",
        Outcome::Partial("no light gizmos or shapes in the viewport"),
        lights,
        "+Light or Ctrl+P spawn; set intensity and colour in Details.",
    ),
    (
        "Set up a camera shot",
        Outcome::Partial("no timeline, no camera preview window"),
        camera_shot,
        "Fly with the right button and WASD; Ctrl+P, camera_from_view.",
    ),
    (
        "Sculpt and paint terrain",
        Outcome::No(
            "terrain belongs to the world stream; the Studio tool still draws stand-in cubes",
        ),
        terrain,
        "",
    ),
    (
        "Scatter foliage",
        Outcome::Partial("scatters copies on a flat disc; no brush, no terrain conforming"),
        scatter,
        "Select a prop; Ctrl+P, scatter, count=200 radius=30.",
    ),
    (
        "Undo twenty steps",
        Outcome::Yes,
        undo_twenty,
        "Ctrl+Z twenty times.",
    ),
    (
        "Save and reopen without loss",
        Outcome::Yes,
        save_and_reopen,
        "Ctrl+S inside the project folder; Open.",
    ),
    (
        "Play in the editor",
        Outcome::Partial("the older play preview, not the shipped runtime"),
        play_and_stop,
        "Play.",
    ),
    (
        "Stop and get the scene back",
        Outcome::Yes,
        stop_restores,
        "Stop or Escape.",
    ),
    (
        "Find an asset by name",
        Outcome::Yes,
        find_asset,
        "Click Search in the content browser and type.",
    ),
    (
        "Duplicate a prefab and override one instance",
        Outcome::Yes,
        prefab_override,
        "Make Prefab; Ctrl+P, prefab_spawn, name=<name>; edit one in Details; prefab_revert.",
    ),
];

/// Carry out every task once in a fresh Studio and project. Returns each task's time.
fn run_once(run_index: usize) -> Vec<Option<f64>> {
    let dir = std::env::temp_dir().join(format!("aether_tasks_{}_{run_index}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sources")).unwrap();
    let project = dir.join("project");
    let mut env = Env {
        app: studio(&dir),
        dir: dir.clone(),
        project: project.clone(),
    };
    env.run("project_open", json!({"path": project})).unwrap();
    frame(&mut env.app).unwrap();

    let mut times = Vec::new();
    let mut failures = Vec::new();
    for (i, (title, outcome, run, _)) in TASKS.iter().enumerate() {
        let number = i + 1;
        if matches!(outcome, Outcome::No(_)) {
            times.push(None);
            continue;
        }
        let from = Instant::now();
        let result = run(&mut env).and_then(|()| frame(&mut env.app));
        times.push(Some(from.elapsed().as_secs_f64() * 1000.0));
        if env.app.pie.active {
            let _ = env.app.exit_pie();
        }
        if let Err(e) = result {
            failures.push(format!("task {number} ({title}): {e}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(env);
    let _ = std::fs::remove_dir_all(&dir);
    times
}

fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        sorted[mid]
    } else {
        (sorted[mid - 1] + sorted[mid]) / 2.0
    }
}

/// Catches: any of the standard tasks no longer being possible through the command surface.
///
/// `AETHER_TASK_RUNS` repeats the whole list in this process and reports the median.
#[test]
fn twenty_standard_tasks() {
    let count: usize = std::env::var("AETHER_TASK_RUNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1)
        .max(1);
    let runs: Vec<Vec<Option<f64>>> = (0..count).map(run_once).collect();
    let tenth = |v: f64| (v * 10.0).round() / 10.0;
    let rows: Vec<serde_json::Value> = TASKS
        .iter()
        .enumerate()
        .map(|(i, (title, outcome, _, manual))| {
            let (status, note) = match outcome {
                Outcome::Yes => ("yes", ""),
                Outcome::Partial(why) => ("partial", *why),
                Outcome::No(why) => ("no", *why),
            };
            let times: Option<Vec<f64>> = runs.iter().map(|r| r[i]).collect();
            json!({
                "task": i + 1, "title": title, "status": status, "note": note,
                "scripted_ms": times.as_deref().map(|t| tenth(median(t))),
                "runs_ms": times.map(|t| t.into_iter().map(tenth).collect::<Vec<_>>()),
                "manual": manual,
            })
        })
        .collect();
    let statistic = format!("median of {count} runs in one process");

    if let Ok(out) = std::env::var("AETHER_EVIDENCE_DIR") {
        let out = Path::new(&out);
        std::fs::create_dir_all(out).unwrap();
        let build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let mut md = format!(
            "# Twenty editor tasks, scripted run ({build} build, offscreen 1280x720, {statistic})\n\n\
             `scripted ms` is machine time to carry the task out through editor commands, check it \
             and draw one frame. It is not human time, which is unknown: nobody was timed.\n\n\
             | # | task | Studio | scripted ms | manual steps | limits |\n|---|---|---|---|---|---|\n"
        );
        for r in &rows {
            let ms = r["scripted_ms"]
                .as_f64()
                .map_or_else(|| "not run".to_string(), |v| format!("{v}"));
            md.push_str(&format!(
                "| {} | {} | {} | {ms} | {} | {} |\n",
                r["task"],
                r["title"].as_str().unwrap_or(""),
                r["status"].as_str().unwrap_or(""),
                r["manual"].as_str().unwrap_or(""),
                r["note"].as_str().unwrap_or(""),
            ));
        }
        std::fs::write(out.join("tasks.md"), md).unwrap();
        std::fs::write(
            out.join("tasks.json"),
            serde_json::to_string_pretty(
                &json!({"build": build, "statistic": statistic, "tasks": rows}),
            )
            .unwrap(),
        )
        .unwrap();
    }
}
