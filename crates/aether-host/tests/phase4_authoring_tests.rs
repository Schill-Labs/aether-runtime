//! End-to-end integration tests for Phase 4 Authoring, Greyboxing, Atlas Packing,
//! Material Maker `.ptex`, Save-Slots + Input Profiles, and 1-Click AI Orchestration.

use aether_host::{AppConfig, McpDispatcher, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!(
            "aether_phase4_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&p);
        Self(p)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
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

fn call_strict(session: &mut NativeAgentSession, tool: &str, args: Value) -> Result<Value, String> {
    McpDispatcher::dispatch(session, tool, args)
}

fn write_solid_png(path: &Path, w: u32, h: u32, rgba: [u8; 4]) {
    let mut data = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        data.extend_from_slice(&rgba);
    }
    let f = fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(f, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(&data).expect("png data");
}

#[test]
fn greybox_spawns_room_stairs_arch_spline_exports_valid_glb_and_supports_undo() {
    let td = TempDir::new("greybox");
    let mut session = open_session();

    let room = call_strict(
        &mut session,
        "native_greybox",
        json!({
            "action": "spawn_room",
            "id": "main_hall",
            "width": 10.0,
            "height": 4.0,
            "depth": 8.0,
            "wall_thickness": 0.3,
            "doorways": [{"wall": "south", "offset": 0.0, "width": 2.0, "height": 2.5}],
            "register_parry": true
        }),
    )
    .expect("spawn room");
    assert_eq!(room["ok"], true);
    assert!(room["triangles"].as_u64().unwrap() >= 24);
    assert!(room["parry_triangles"].as_u64().unwrap() >= 24);

    let stairs = call_strict(
        &mut session,
        "native_greybox",
        json!({ "action": "spawn_stairs", "id": "north_stairs", "steps": 6, "position": [0.0, 0.0, -2.0] }),
    )
    .expect("spawn stairs");
    assert_eq!(stairs["ok"], true);

    let arch = call_strict(
        &mut session,
        "native_greybox",
        json!({ "action": "spawn_arch", "id": "gate_arch", "span": 3.0, "height": 3.5, "segments": 10 }),
    )
    .expect("spawn arch");
    assert_eq!(arch["ok"], true);

    let spline = call_strict(
        &mut session,
        "native_greybox",
        json!({
            "action": "spawn_spline",
            "id": "path_curb",
            "points": [[0.0, 0.0, 0.0], [3.0, 0.0, 2.0], [6.0, 0.2, 2.0]],
            "width": 1.2,
            "height": 0.3
        }),
    )
    .expect("spawn spline");
    assert_eq!(spline["ok"], true);

    let list = call_strict(&mut session, "native_greybox", json!({ "action": "list_brushes" }))
        .expect("list brushes");
    assert_eq!(list["count"], 4);

    let glb_path = td.path().join("level_blockout.glb");
    let exported = call_strict(
        &mut session,
        "native_greybox",
        json!({ "action": "export_glb", "out_path": glb_path.display().to_string() }),
    )
    .expect("export glb");
    assert_eq!(exported["ok"], true);
    assert!(glb_path.is_file());

    // Validate exported GLB via Aether's glTF-Validator + structural gate
    let glb_bytes = fs::read(&glb_path).expect("read exported glb");
    aether_host::asset_import::validate_gltf_asset(&glb_path, &glb_bytes)
        .expect("greybox GLB must pass glTF-Validator cleanly");

    // Undo should cleanly remove the last spawned brush entity
    let undo = call_strict(&mut session, "unified_undo", json!({})).expect("undo");
    assert_eq!(undo["ok"], true);
}

#[test]
fn pack_atlas_and_import_ptex_work_end_to_end() {
    let td = TempDir::new("atlas_ptex");
    let sprites_dir = td.path().join("sprites");
    fs::create_dir_all(&sprites_dir).unwrap();
    write_solid_png(&sprites_dir.join("hp_bar.png"), 48, 16, [220, 40, 40, 255]);
    write_solid_png(&sprites_dir.join("mana_orb.png"), 32, 32, [40, 120, 240, 255]);
    write_solid_png(&sprites_dir.join("sword_icon.png"), 24, 40, [200, 200, 210, 255]);

    let mut session = open_session();
    let out_png = td.path().join("ui_atlas.png");
    let out_manifest = td.path().join("ui_atlas.json");
    let atlas = call_strict(
        &mut session,
        "native_pack_atlas",
        json!({
            "input_dir": sprites_dir.display().to_string(),
            "output_png": out_png.display().to_string(),
            "output_manifest": out_manifest.display().to_string(),
            "padding": 2,
            "extrude_px": 1,
            "power_of_two": true
        }),
    )
    .expect("pack atlas");
    assert_eq!(atlas["ok"], true);
    assert_eq!(atlas["sprite_count"], 3);
    assert!(out_png.is_file());
    assert!(out_manifest.is_file());
    assert!(atlas["asset_id"].as_str().is_some_and(|s| !s.is_empty()));

    // Material Maker .ptex import (both direct and via native_import_asset auto-route)
    let ptex_path = td.path().join("obsidian_tile.ptex");
    fs::write(
        &ptex_path,
        r#"{
            "name": "obsidian_tile",
            "nodes": [
                {"name": "voronoi", "type": "voronoi", "parameters": {"scale_x": 6.0}},
                {"name": "Material", "type": "material", "parameters": {
                    "albedo_color": {"r": 0.12, "g": 0.14, "b": 0.18, "a": 1.0},
                    "metallic": 0.15,
                    "roughness": 0.22
                }}
            ],
            "connections": [
                {"from": "voronoi", "from_port": 0, "to": "Material", "to_port": 2}
            ]
        }"#,
    )
    .unwrap();
    let ptex_res = call_strict(
        &mut session,
        "native_import_ptex",
        json!({ "path": ptex_path.display().to_string() }),
    )
    .expect("import ptex");
    assert_eq!(ptex_res["ok"], true);
    assert_eq!(ptex_res["node_count"], 2);
    assert_eq!(ptex_res["connection_count"], 1);
    assert!(ptex_res["material_id"].as_u64().unwrap() >= 1);

    let auto_res = call_strict(
        &mut session,
        "native_import_asset",
        json!({ "path": ptex_path.display().to_string() }),
    )
    .expect("import_asset ptex auto-route");
    assert_eq!(auto_res["ok"], true);
    assert_eq!(auto_res["name"], "obsidian_tile");
}

#[test]
fn save_slot_and_input_profile_roundtrip_and_reject_tamper() {
    let td = TempDir::new("save_input");
    let save_dir = td.path().join("saves");
    let profile_path = td.path().join("input_profile.json");
    let mut session = open_session();

    // Rebind action & tune deadzone
    let rebind = call_strict(
        &mut session,
        "native_input_profile",
        json!({
            "action": "rebind",
            "context": "gameplay",
            "action_name": "dash",
            "source_kind": "key",
            "source_value": "ShiftLeft"
        }),
    )
    .expect("rebind");
    assert_eq!(rebind["rebound"], true);

    call_strict(
        &mut session,
        "native_input_profile",
        json!({ "action": "set_deadzone", "deadzone": 0.25, "gamepad_kind": "xbox" }),
    )
    .expect("set deadzone");

    call_strict(
        &mut session,
        "native_input_profile",
        json!({ "action": "save", "path": profile_path.display().to_string() }),
    )
    .expect("save input profile");
    assert!(profile_path.is_file());

    // Spawn a greybox brush and save slot
    call_strict(
        &mut session,
        "native_greybox",
        json!({ "action": "spawn_brush", "id": "checkpoint_pillar", "kind": "cylinder" }),
    )
    .expect("spawn pillar");

    let saved = call_strict(
        &mut session,
        "native_save_slot",
        json!({
            "action": "save",
            "save_dir": save_dir.display().to_string(),
            "slot_id": "slot_alpha",
            "display_name": "Before Boss",
            "playtime_secs": 315.2,
            "custom_data": { "hp": 88, "chapter": 2 }
        }),
    )
    .expect("save slot");
    assert_eq!(saved["ok"], true);

    let verified = call_strict(
        &mut session,
        "native_save_slot",
        json!({ "action": "verify", "save_dir": save_dir.display().to_string(), "slot_id": "slot_alpha" }),
    )
    .expect("verify slot");
    assert_eq!(verified["verified"], true);

    // Mutate deadzone then load slot -> deadzone must revert to 0.25
    call_strict(
        &mut session,
        "native_input_profile",
        json!({ "action": "set_deadzone", "deadzone": 0.05 }),
    )
    .expect("mutate deadzone");

    let loaded = call_strict(
        &mut session,
        "native_save_slot",
        json!({ "action": "load", "save_dir": save_dir.display().to_string(), "slot_id": "slot_alpha" }),
    )
    .expect("load slot");
    assert_eq!(loaded["loaded"], true);
    assert_eq!(loaded["custom_data"]["hp"], 88);

    let inspected = call_strict(&mut session, "native_input_profile", json!({ "action": "inspect" }))
        .expect("inspect profile");
    assert!((inspected["profile"]["deadzone"].as_f64().unwrap() - 0.25).abs() < 1e-4);

    // Tamper save file on disk -> verify MUST fail
    let save_file = PathBuf::from(saved["path"].as_str().unwrap());
    let tampered = fs::read_to_string(&save_file)
        .unwrap()
        .replace("\"hp\": 88", "\"hp\": 9999");
    fs::write(&save_file, tampered).unwrap();
    let err = call_strict(
        &mut session,
        "native_save_slot",
        json!({ "action": "verify", "save_dir": save_dir.display().to_string(), "slot_id": "slot_alpha" }),
    )
    .unwrap_err();
    assert!(err.contains("SHA-256"), "expected SHA-256 tamper error, got: {err}");
}

#[test]
fn ai_orchestrate_asset_validates_cooks_lods_stamps_provenance_and_restores_vram_on_error() {
    let td = TempDir::new("orchestrate");
    let mut session = open_session();

    // Enable RT GI so VRAM guard pauses & restores it
    let _ = call_strict(&mut session, "native_render_config", json!({ "rt_gi": true }));
    let pre_rt_gi = call_strict(&mut session, "native_render_status", json!({}))
        .expect("status")["rt_gi"]
        .as_bool()
        .unwrap_or(false);

    // 1. Happy path via greybox source
    let res = call_strict(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({
            "source_kind": "greybox",
            "name": "SM_HeroArch",
            "class": "hero",
            "greybox_shape": {
                "kind": "arch",
                "span": 3.0,
                "height": 3.6,
                "thickness": 0.45,
                "depth": 0.6,
                "segments": 12
            },
            "validate_gltf": true,
            "generate_lods": true,
            "register_parry_collider": true,
            "place_on_ground": true,
            "ai_provenance_origin": "hybrid",
            "ai_tool": "aether_greybox_test",
            "output_dir": td.path().display().to_string()
        }),
    )
    .expect("orchestrate asset");
    assert_eq!(res["ok"], true);
    assert_eq!(res["vram_restored"], true);
    assert_eq!(res["lod_triangles"].as_array().unwrap().len(), 4);
    // Collision comes from the game-ready gate: convex hulls, never a raw trimesh.
    assert!(res["parry_hulls"].as_u64().unwrap() >= 1 || res["parry_primitive"] == "box");
    assert!(res["gate"]["stats"]["hulls"].as_u64().unwrap() >= 1);
    assert_eq!(res["ai_provenance"]["origin"], "hybrid");
    assert_eq!(res["ai_provenance"]["disclose_steam"], true);

    let post_rt_gi = call_strict(&mut session, "native_render_status", json!({}))
        .expect("status")["rt_gi"]
        .as_bool()
        .unwrap_or(false);
    assert_eq!(post_rt_gi, pre_rt_gi, "RT GI must be restored after orchestration");

    // 2. Error path must restore VRAM settings and roll back transaction atomically
    let hash_before = call_strict(&mut session, "native_render_status", json!({}))
        .expect("status");
    let err = call_strict(
        &mut session,
        "native_ai_orchestrate_asset",
        json!({
            "source_kind": "greybox",
            "name": "fail_prop",
            "output_dir": td.path().display().to_string(),
            "simulate_stage_error": "after_validate"
        }),
    )
    .unwrap_err();
    assert!(err.contains("simulated orchestrator failure"));

    let after_err = call_strict(&mut session, "native_render_status", json!({})).expect("status");
    assert_eq!(after_err["rt_gi"].as_bool().unwrap_or(false), pre_rt_gi);
    assert_eq!(after_err["rt_gi"], hash_before["rt_gi"]);
}
