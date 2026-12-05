//! The agent tool surface of the editor: every command is a tool, schemas are enforced, and the
//! tools change the real scene, files and rendered pixels.

use aether_host::{editor_commands, AppConfig, McpDispatcher, NativeAgentSession};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn session() -> Box<NativeAgentSession> {
    NativeAgentSession::open_boxed(AppConfig {
        width: 320,
        height: 180,
        taa: false,
        ..Default::default()
    })
    .expect("open session")
}

fn call(s: &mut NativeAgentSession, tool: &str, args: Value) -> Value {
    s.call_tool(tool, args.clone())
        .unwrap_or_else(|e| panic!("{tool} {args}: {e}"))
}

/// Catches: a command that is not reachable by agents, or whose published schema disagrees with
/// what the command accepts.
#[test]
fn every_editor_command_is_an_agent_tool() {
    let tools = McpDispatcher::tool_definitions();
    let names: BTreeSet<&str> = editor_commands::all().map(|c| c.name).collect();
    assert_eq!(
        names.len(),
        editor_commands::all().count(),
        "duplicate command names"
    );
    for spec in editor_commands::all() {
        let tool = format!("ed_{}", spec.name);
        let def = tools
            .iter()
            .find(|t| t["name"] == tool)
            .unwrap_or_else(|| panic!("{tool} is not a tool"));
        let required: Vec<&str> = spec
            .params
            .iter()
            .filter(|p| p.required)
            .map(|p| p.name)
            .collect();
        let published: Vec<&str> = def["inputSchema"]["required"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let (mut a, mut b) = (required, published);
        a.sort_unstable();
        b.sort_unstable();
        assert_eq!(a, b, "{tool} required arguments");
        assert!(
            McpDispatcher::validate_args(&tool, &json!({"no_such_argument": 1})).is_err(),
            "{tool} accepts unknown arguments"
        );
    }
}

fn mean_abs_difference(a: &Path, b: &Path) -> f64 {
    let read = |p: &Path| {
        aether_host::asset_import::decode_image_bytes(&fs::read(p).unwrap(), Some("png")).unwrap()
    };
    let (a, b) = (read(a), read(b));
    assert_eq!(a.rgba.len(), b.rgba.len());
    a.rgba
        .iter()
        .zip(&b.rgba)
        .map(|(x, y)| f64::from(x.abs_diff(*y)))
        .sum::<f64>()
        / a.rgba.len() as f64
}

/// Catches: editor tools that report success without changing the scene, the files or the picture.
#[test]
fn editor_tools_build_save_and_reopen_a_level() {
    let dir: PathBuf = std::env::temp_dir().join(format!("aether_ed_tools_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let asset = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../public/scenes/photoreal-studio/Lantern.glb");
    let mut s = session();
    let project = dir.join("project");
    call(&mut s, "ed_project_open", json!({"path": project}));
    call(&mut s, "ed_scene_new", json!({"discard": true}));
    let floor = call(
        &mut s,
        "ed_spawn",
        json!({"kind": "plane", "scale": [6.0, 1.0, 6.0]}),
    );
    let cube = call(
        &mut s,
        "ed_spawn",
        json!({"kind": "cube", "position": [0.0, 0.5, 0.0]}),
    )["id"]
        .as_u64()
        .unwrap();
    assert!(floor["id"].is_u64());
    call(&mut s, "ed_spawn", json!({"kind": "directional_light"}));
    call(
        &mut s,
        "ed_view_set",
        json!({"eye": [3.0, 2.5, 4.0], "target": [0.0, 0.5, 0.0]}),
    );
    call(&mut s, "ed_camera_from_view", json!({}));

    let before = dir.join("before.png");
    call(
        &mut s,
        "native_capture_png",
        json!({"path": before, "frames": 4}),
    );
    call(
        &mut s,
        "ed_set",
        json!({"ids": [cube], "field": "material.base_color", "value": [0.9, 0.02, 0.02, 1.0]}),
    );
    call(
        &mut s,
        "ed_translate",
        json!({"ids": [cube], "delta": [0.0, 0.8, 0.0]}),
    );
    let after = dir.join("after.png");
    call(
        &mut s,
        "native_capture_png",
        json!({"path": after, "frames": 4}),
    );
    assert!(
        mean_abs_difference(&before, &after) > 0.05,
        "the edit is not visible"
    );

    let imported = call(&mut s, "ed_asset_import", json!({"source": asset}));
    assert_eq!(imported["parts"], 3);
    let found = call(&mut s, "ed_asset_search", json!({"query": "lant"}));
    assert_eq!(found["assets"].as_array().unwrap().len(), 1);
    call(
        &mut s,
        "ed_asset_place",
        json!({"asset": "Lantern", "position": [1.5, 0.0, 0.0], "scale": 0.08}),
    );
    let count = call(&mut s, "ed_scene_info", json!({}))["entities"]
        .as_u64()
        .unwrap();

    let unsaved = s.call_tool("ed_scene_new", json!({}));
    assert!(unsaved.unwrap_err().contains("unsaved"));
    let outside = s.call_tool("ed_scene_save", json!({"path": dir.join("outside.aether")}));
    assert!(
        outside.is_err(),
        "a scene that would lose its content was saved"
    );
    let scene = project.join("level.aether");
    call(&mut s, "ed_scene_save", json!({"path": scene}));
    // The exported package carries the imported geometry, not a stand-in.
    let exported = call(
        &mut s,
        "ed_game_export",
        json!({"folder": dir.join("export")}),
    );
    assert_eq!(exported["missing_assets"], json!([]));
    let bytes = fs::read(dir.join("export/game.apak")).unwrap();
    let pak = aether_render::ApakReader::open(&bytes).unwrap();
    let meshes: Value =
        serde_json::from_slice(pak.get("meshes/scene_meshes.json").unwrap().unwrap()).unwrap();
    let imported = meshes
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["name"].as_str().unwrap().starts_with("content:"))
        .map(|m| m["vertices"].as_array().unwrap().len())
        .sum::<usize>();
    assert!(imported > 1000, "exported {imported} imported vertices");
    call(&mut s, "ed_scene_new", json!({}));
    assert_eq!(call(&mut s, "ed_scene_info", json!({}))["entities"], 1);
    drop(s);

    let mut s = session();
    let opened = call(&mut s, "ed_scene_open", json!({"path": scene}));
    assert_eq!(opened["missing_assets"], json!([]));
    assert_eq!(
        call(&mut s, "ed_scene_info", json!({}))["entities"]
            .as_u64()
            .unwrap(),
        count
    );
    let moved = call(
        &mut s,
        "ed_get",
        json!({"id": cube, "field": "transform.translation"}),
    );
    assert!(
        (moved["value"][1].as_f64().unwrap() - 1.3).abs() < 1e-5,
        "{moved}"
    );
    call(
        &mut s,
        "ed_translate",
        json!({"ids": [cube], "delta": [1.0, 0.0, 0.0]}),
    );
    assert_eq!(call(&mut s, "ed_undo", json!({}))["applied"], 1);
    let back = call(
        &mut s,
        "ed_get",
        json!({"id": cube, "field": "transform.translation"}),
    );
    assert!(back["value"][0].as_f64().unwrap().abs() < 1e-5, "{back}");
    assert!(s
        .call_tool(
            "ed_set",
            json!({"ids": [cube], "field": "material.roughness", "value": 7})
        )
        .is_err());
    let _ = fs::remove_dir_all(&dir);
}

/// Catches: an entity deleted by an editor command being respawned by the runtime that mirrors
/// it, editor weather being overwritten at save, and other tools' edits being thrown away by
/// `ed_scene_new` without asking.
#[test]
fn editor_commands_hold_against_the_older_tools() {
    let mut s = session();
    let dir = std::env::temp_dir().join(format!("aether_ed_older_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("level.aether");
    call(&mut s, "ed_scene_new", json!({"discard": true}));

    call(&mut s, "spawn", json!({"kind": "orb", "x": 1.0}));
    call(&mut s, "native_save_aether", json!({"path": file}));
    let named = |s: &mut NativeAgentSession| {
        call(s, "ed_find", json!({"name": "orb"}))["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_u64().unwrap())
            .collect::<Vec<_>>()
    };
    let ids = named(&mut s);
    assert_eq!(ids.len(), 1, "the runtime spawn is not in the scene");
    assert!(
        s.call_tool("ed_scene_new", json!({})).is_err(),
        "unsaved work from another tool was discarded"
    );
    call(&mut s, "ed_delete", json!({"ids": ids}));
    call(&mut s, "native_save_aether", json!({"path": file}));
    assert!(named(&mut s).is_empty(), "the deleted entity came back");

    call(
        &mut s,
        "ed_weather_set",
        json!({"field": "time_of_day_hour", "value": 4.5}),
    );
    call(&mut s, "native_save_aether", json!({"path": file}));
    call(&mut s, "ed_scene_new", json!({"discard": true}));
    call(&mut s, "ed_scene_open", json!({"path": file}));
    let hour = call(&mut s, "native_set_weather", json!({}))["hour"]
        .as_f64()
        .unwrap();
    assert!(
        (hour - 4.5).abs() < 1e-3,
        "the save lost the weather edit: {hour}"
    );
    let _ = fs::remove_dir_all(&dir);
}
