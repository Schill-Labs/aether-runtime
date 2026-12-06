//! An AI agent drives the whole asset pipeline through the tool surface, with no manual step:
//! generate (local greybox, no network) -> gameready -> validate -> cook -> place. A
//! deliberately broken asset must fail with its expected code and an applicable fix.
//!
//! The tests share one project folder per test through `AETHER_PROJECT_ROOT` and
//! `AETHER_COOK_BIN`, so they must run with `--test-threads=1`.

use aether_host::{AppConfig, McpDispatcher, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct Project(PathBuf);

impl Project {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "aether_pipeline_e2e_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(root.join("assets")).expect("project folder");
        std::env::set_var("AETHER_PROJECT_ROOT", &root);
        std::env::set_var("AETHER_COOK_BIN", env!("CARGO_BIN_EXE_aether-cook"));
        Self(root)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_session() -> Box<NativeAgentSession> {
    NativeAgentSession::open_boxed(AppConfig {
        width: 320,
        height: 180,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open NativeAgentSession")
}

fn call(session: &mut NativeAgentSession, tool: &str, args: Value) -> Result<Value, String> {
    McpDispatcher::dispatch(session, tool, args)
}

fn codes_of(doc: &Value) -> Vec<String> {
    doc["report"]["diagnostics"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter_map(|d| d["code"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// A closed unit cube, twelve triangles, as OBJ text.
const CUBE_OBJ: &str = "\
v -0.5 0.0 -0.5
v 0.5 0.0 -0.5
v 0.5 0.0 0.5
v -0.5 0.0 0.5
v -0.5 1.0 -0.5
v 0.5 1.0 -0.5
v 0.5 1.0 0.5
v -0.5 1.0 0.5
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 2 3 7
f 2 7 6
f 3 4 8
f 3 8 7
f 4 1 5
f 4 5 8
";

/// A cube plus two triangles with zero area.
const BROKEN_OBJ: &str = "\
v -0.5 0.0 -0.5
v 0.5 0.0 -0.5
v 0.5 0.0 0.5
v -0.5 0.0 0.5
v -0.5 1.0 -0.5
v 0.5 1.0 -0.5
v 0.5 1.0 0.5
v -0.5 1.0 0.5
v 0.0 0.5 0.0
v 0.25 0.5 0.0
v 0.5 0.5 0.0
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 2 6
f 1 6 5
f 2 3 7
f 2 7 6
f 3 4 8
f 3 8 7
f 4 1 5
f 4 5 8
f 9 10 11
f 9 9 10
";

#[test]
fn generate_gameready_validate_cook_place_without_a_manual_step() {
    let project = Project::new("full");
    let mut session = open_session();

    // 1. generate: a procedural mesh from the local greybox builder. No network.
    let brush = call(
        &mut session,
        "native_greybox",
        json!({ "action": "spawn_brush", "id": "crate", "kind": "box", "size": [1.0, 1.0, 1.0] }),
    )
    .expect("greybox brush");
    assert_eq!(brush["ok"], true, "{brush}");
    let glb = project.path().join("assets").join("SM_Crate.glb");
    let exported = call(
        &mut session,
        "native_greybox",
        json!({ "action": "export_glb", "out_path": glb.display().to_string() }),
    )
    .expect("export glb");
    assert_eq!(exported["ok"], true, "{exported}");
    assert!(glb.is_file());

    // 2. gameready: the gate runs through its tool and writes collision beside the asset.
    let gate = call(
        &mut session,
        "asset_gameready",
        json!({ "path": "assets/SM_Crate.glb", "class": "prop", "apply": true }),
    )
    .expect("gameready");
    assert_eq!(gate["schema"], "aether.asset.v1", "{gate}");
    assert_eq!(gate["command"], "gameready");
    assert_eq!(gate["asset"], "assets/SM_Crate.glb", "paths are project-relative");
    assert_eq!(gate["ok"], true, "{gate}");
    assert!(gate["report"]["stats"]["hulls"].as_u64().unwrap_or(0) >= 1, "{gate}");

    // 3. validate: the project rules pass with only coded diagnostics.
    let valid = call(&mut session, "asset_validate", json!({})).expect("validate");
    assert_eq!(valid["schema"], "aether.asset.v1");
    assert_eq!(valid["project"], ".");
    assert_eq!(valid["ok"], true, "{valid}");
    for code in codes_of(&valid) {
        assert!(aether_diag::code_info(&code).is_some(), "unregistered {code}");
    }

    // 4. cook: a verified pak, then a second cook that takes everything from the cache.
    let cooked = call(
        &mut session,
        "asset_cook",
        json!({ "input": "assets", "output": "cooked", "target": "windows" }),
    )
    .expect("cook");
    assert_eq!(cooked["ok"], true, "{cooked}");
    assert_eq!(cooked["verified"]["ok"], true, "{cooked}");
    assert!(cooked["apak_entries"].as_u64().unwrap_or(0) >= 1, "{cooked}");
    let apak = cooked["apak"].as_str().expect("pak path");
    assert!(!apak.contains('\\') && !apak.starts_with('/'), "relative: {apak}");
    assert!(project.path().join(apak).is_file());
    let again = call(
        &mut session,
        "asset_cook",
        json!({ "input": "assets", "output": "cooked", "target": "windows" }),
    )
    .expect("recook");
    assert_eq!(again["warm_skip"], true, "nothing changed, so the pak is not rewritten: {again}");
    assert_eq!(again["apak_id"], cooked["apak_id"]);

    // One new asset recooks incrementally: the old ones come from the derived-data cache.
    fs::write(project.path().join("assets").join("SM_Second.obj"), CUBE_OBJ).unwrap();
    let one = call(
        &mut session,
        "asset_cook",
        json!({ "input": "assets", "output": "cooked", "target": "windows" }),
    )
    .expect("incremental cook");
    assert_eq!(one["verified"]["ok"], true, "{one}");
    assert_eq!(one["cache"]["assets_cooked"], 1, "only the new asset cooks: {one}");
    assert!(one["cache"]["assets_from_cache"].as_u64().unwrap_or(0) >= 1, "{one}");
    assert_ne!(one["apak_id"], cooked["apak_id"]);

    // 5. place: the asset enters the scene.
    let placed = call(
        &mut session,
        "native_import_asset",
        json!({ "path": glb.display().to_string(), "keep_camera": true }),
    )
    .expect("place");
    assert_eq!(placed["imported"]["ok"], true, "{placed}");
    assert_eq!(placed["imported"]["triangles"], 12, "{placed}");
    assert!(placed["asset_id"].is_string(), "{placed}");
}

#[test]
fn a_broken_asset_fails_with_its_code_and_an_applicable_fix() {
    let project = Project::new("broken");
    let mut session = open_session();
    fs::write(project.path().join("assets").join("SM_Broken.obj"), BROKEN_OBJ).unwrap();
    fs::write(project.path().join("assets").join("SM_Crate.obj"), CUBE_OBJ).unwrap();

    let before = call(&mut session, "asset_validate", json!({})).expect("validate");
    assert_eq!(before["ok"], false, "{before}");
    let row = before["report"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "AE-VAL-0402")
        .unwrap_or_else(|| panic!("AE-VAL-0402 missing: {before}"));
    assert_eq!(row["asset"], "assets/SM_Broken.obj");
    assert_eq!(row["fix"]["kind"], "drop_degenerate_tris");
    assert_eq!(row["fix"]["auto"], true);
    assert_eq!(row["severity"], "error");

    // The fix is applicable: a dry run plans it and writes nothing, the real run clears it.
    let source = fs::read(project.path().join("assets").join("SM_Broken.obj")).unwrap();
    let dry = call(
        &mut session,
        "asset_fix",
        json!({ "path": "assets", "codes": ["AE-VAL-0402"], "dry_run": true }),
    )
    .expect("dry fix");
    assert_eq!(dry["dry_run"], true, "{dry}");
    assert!(!dry["applied"].as_array().unwrap().is_empty(), "{dry}");
    assert_eq!(
        fs::read(project.path().join("assets").join("SM_Broken.obj")).unwrap(),
        source,
        "dry run must not write"
    );
    let fixed = call(
        &mut session,
        "asset_fix",
        json!({ "path": "assets", "codes": ["AE-VAL-0402"] }),
    )
    .expect("fix");
    assert_eq!(fixed["dry_run"], false, "{fixed}");
    let after = call(&mut session, "asset_validate", json!({})).expect("revalidate");
    assert!(!codes_of(&after).contains(&"AE-VAL-0402".to_string()), "{after}");
}

#[test]
fn tool_failures_carry_code_severity_message_asset_and_fix() {
    let project = Project::new("errors");
    let mut session = open_session();

    // A path outside the project is refused with a code.
    let escaped = call(&mut session, "asset_inspect", json!({ "path": "../secret.glb" })).unwrap_err();
    let doc: Value = serde_json::from_str(&escaped).expect("envelope is JSON");
    assert_eq!(doc["code"], "AE-IMP-0007", "{escaped}");
    assert_eq!(doc["severity"], "error");
    assert!(doc["message"].as_str().unwrap().contains("refused"));
    assert!(doc["fix"]["kind"].is_string());

    // A missing asset.
    let missing = call(&mut session, "asset_inspect", json!({ "path": "assets/Nope.glb" })).unwrap_err();
    let doc: Value = serde_json::from_str(&missing).unwrap();
    assert_eq!(doc["code"], "AE-IMP-0002", "{missing}");
    assert_eq!(doc["asset"], "assets/Nope.glb");

    // A missing cook input.
    let cook = call(&mut session, "asset_cook", json!({ "input": "nothing_here" })).unwrap_err();
    let doc: Value = serde_json::from_str(&cook).unwrap();
    assert_eq!(doc["code"], "AE-COOK-0002", "{cook}");

    // A legacy import tool: its String error becomes a coded envelope with the asset.
    let import = call(
        &mut session,
        "native_import_asset",
        json!({ "path": project.path().join("assets").join("Missing.glb").display().to_string() }),
    )
    .unwrap_err();
    let doc: Value = serde_json::from_str(&import).expect("import failure is an envelope");
    assert!(doc["code"].as_str().unwrap().starts_with("AE-"), "{import}");
    assert_eq!(doc["severity"], "error");
    assert_eq!(doc["asset"], "assets/Missing.glb");
    assert!(doc["fix"].is_object());

    // The orchestrator reports a bad source with AE-GEN-0001.
    let gen = call(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({ "source_kind": "file" }),
    )
    .unwrap_err();
    let doc: Value = serde_json::from_str(&gen).unwrap();
    assert_eq!(doc["code"], "AE-GEN-0001", "{gen}");
}

#[test]
fn orchestrator_runs_the_gate_registers_hulls_and_reports_provenance() {
    let project = Project::new("orchestrate");
    let mut session = open_session();
    let out = project.path().join("assets");
    let reply = call(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({
            "source_kind": "greybox",
            "name": "SM_GateCrate",
            "greybox_shape": { "kind": "box", "size": [1.0, 1.0, 1.0] },
            "output_dir": out.display().to_string(),
            "ai_provenance_origin": "ai_generated",
        }),
    )
    .expect("orchestrate");
    assert_eq!(reply["ok"], true, "{reply}");
    assert!(reply["gate"]["stats"]["hulls"].as_u64().unwrap_or(0) >= 1, "{reply}");
    assert!(reply["parry_hulls"].as_u64().unwrap_or(0) >= 1 || reply["parry_primitive"] == "box");
    assert!(reply.get("parry_triangles").is_none(), "no raw trimesh collider");
    assert_eq!(reply["provenance"]["origin"], "ai_generated");
    assert!(reply["license_restriction"].is_null());
    assert!(reply["warning"].is_null());
    assert_eq!(reply["lod_triangles"].as_array().map(Vec::len), Some(4));
}

#[test]
fn orchestrator_fails_a_degenerate_asset_with_coded_diagnostics_and_fixes() {
    let project = Project::new("orchestrate_bad");
    let mut session = open_session();
    let obj = project.path().join("assets").join("SM_Bad.obj");
    fs::write(&obj, BROKEN_OBJ).unwrap();
    let err = call(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({
            "source_kind": "file",
            "source_path": obj.display().to_string(),
            "name": "SM_Bad",
            "register_parry_collider": true,
        }),
    )
    .unwrap_err();
    let doc: Value = serde_json::from_str(&err).expect("coded envelope");
    assert_eq!(doc["ok"], false);
    let rows = doc["diagnostics"].as_array().unwrap();
    assert!(rows.iter().any(|d| d["code"] == "AE-GEN-0201" && d["fix"]["kind"] == "drop_degenerate_tris"), "{err}");
    assert!(rows.iter().any(|d| d["code"] == "AE-GEN-0004"), "{err}");
}

#[test]
fn non_commercial_provenance_is_reported_with_a_top_level_warning() {
    let project = Project::new("noncommercial");
    let mut session = open_session();
    let obj = project.path().join("assets").join("SM_Crate.obj");
    fs::write(&obj, CUBE_OBJ).unwrap();
    let reply = call(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({
            "source_kind": "file",
            "source_path": obj.display().to_string(),
            "name": "SM_Crate",
            "ai_tool": "forge3d_trellis2",
        }),
    )
    .expect("orchestrate");
    assert_eq!(reply["license_restriction"], "non_commercial", "{reply}");
    assert!(reply["warning"].as_str().unwrap().contains("non-commercial"));
    assert_eq!(reply["provenance"]["license_restriction"], "non_commercial");
    assert!(reply["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "AE-GEN-0701"));
}

#[test]
fn the_tools_are_listed_and_callable_over_mcp() {
    let project = Project::new("mcp");
    let mut session = open_session();
    fs::write(project.path().join("assets").join("SM_Crate.obj"), CUBE_OBJ).unwrap();
    let list = aether_host::handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
    )
    .expect("list")
    .0;
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str())
        .collect();
    for tool in ["asset_inspect", "asset_validate", "asset_fix", "asset_plan", "asset_gameready", "asset_cook"] {
        assert!(names.contains(&tool), "{tool} missing from tools/list");
    }
    let ok = aether_host::handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                 "params": { "name": "asset_inspect", "arguments": { "path": "assets/SM_Crate.obj" } } }),
    )
    .expect("call")
    .0;
    assert_eq!(ok["result"]["isError"], false, "{ok}");
    let doc: Value = serde_json::from_str(ok["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(doc["schema"], "aether.asset.v1");
    assert_eq!(doc["asset"], "assets/SM_Crate.obj");
    assert_eq!(doc["triangles"], 12);
    // An unknown argument is refused by the strict schema, with a coded envelope.
    let bad = aether_host::handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call",
                 "params": { "name": "asset_inspect", "arguments": { "path": "x", "nope": 1 } } }),
    )
    .expect("call")
    .0;
    assert_eq!(bad["result"]["isError"], true, "{bad}");
    let env: Value = serde_json::from_str(bad["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(env["code"], "AE-GEN-0005", "{env}");
}
