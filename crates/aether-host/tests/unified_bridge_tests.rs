//! Integration tests for M3.2 Canonical `UnifiedScene` Bridge, 4-holder unification,
//! bindless GPU sync, skinning palette uploads, atomic transactions, deterministic `UndoStack`,
//! and `.aether` text roundtrip.

use aether_host::{AppConfig, NativeAgentSession};
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aether_m32_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn open_gpu_session(width: u32, height: u32) -> NativeAgentSession {
    NativeAgentSession::open(AppConfig {
        width,
        height,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: true,
    })
    .expect("open Vulkan GPU NativeAgentSession")
}

#[test]
fn four_scene_holders_unify_into_canonical_scene_and_sync_to_bindless_gpu() {
    let mut session = open_gpu_session(256, 144);

    let status0 = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(status0["gpu"], true, "expected hardware Vulkan GPU");
    assert_eq!(status0["bindless_active"], true, "bindless pipeline must be active");
    assert_eq!(status0["visbuffer_active"], true, "visbuffer must be enabled");
    assert!(
        status0["vtex_budget_bytes"].as_u64().unwrap_or(0) > 0,
        "vtex_budget_bytes must be reported > 0"
    );

    // 1. Runtime holder (`boot_playable` + `spawn`) -> unified_scene
    session
        .call("boot_playable", json!({ "goal": "neon arena" }))
        .unwrap();
    let rt_spawn = session
        .call(
            "spawn",
            json!({ "kind": "crystal", "x": 1.5, "y": 1.0, "z": -2.0, "scale": 1.2 }),
        )
        .unwrap();
    assert!(rt_spawn["id"].as_i64().is_some());

    let after_rt_count = session.unified_bridge().scene.len();
    assert!(after_rt_count >= 2, "runtime entities must reconcile into UnifiedScene");
    let sg_inspect = session
        .call("native_scene_graph", json!({ "action": "inspect" }))
        .unwrap();
    assert_eq!(
        sg_inspect["entity_count"].as_u64().unwrap() as usize,
        after_rt_count,
        "native_scene_graph must inspect the same canonical UnifiedScene"
    );

    // 2. Editor / native_scene_graph holder -> unified_scene + introspect top-level camera + M2 telemetry
    let sg_spawn = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "UnifiedMonolith",
                "kind": "monolith",
                "pos": [2.0, 0.5, -1.0],
                "material_preset": "gold_polished",
                "tags": ["unified_test"]
            }),
        )
        .unwrap();
    let monolith_id = sg_spawn["extra"]["spawned_id"].as_u64().unwrap();
    assert!(session
        .unified_bridge()
        .scene
        .entities
        .contains_key(&aether_core::world_doc::EntityId(monolith_id)));

    let intro = session.call("native_engine_introspect", json!({})).unwrap();
    assert!(intro["camera"]["eye"].is_array(), "introspect must include top-level camera");
    assert!(intro["camera"]["target"].is_array());
    assert!(intro["camera"]["fovy_deg"].is_number());
    assert_eq!(
        intro["unified_scene"]["entities"].as_u64().unwrap() as usize,
        session.unified_bridge().scene.len()
    );

    let prof = session.call("native_live_profiler", json!({})).unwrap();
    assert_eq!(prof["bindless_active"], true);
    assert_eq!(prof["visbuffer_active"], true);
    assert!(prof.get("hiz_culled_meshlets").is_some());
    assert!(prof["vtex_budget_bytes"].as_u64().unwrap() > 0);
    assert!(prof.get("blas_refit_ms").is_some());

    // 3. Studio holder (`studio_mode: true`) -> UnifiedScene (`Studio_Lantern`, `Studio_Floor`)
    session
        .call("native_render_config", json!({ "studio_mode": true }))
        .unwrap();
    let names_studio: Vec<String> = session
        .unified_bridge()
        .scene
        .entities
        .values()
        .map(|e| e.name.clone())
        .collect();
    assert!(
        names_studio.iter().any(|n| n == "Studio_Lantern")
            && names_studio.iter().any(|n| n == "Studio_Floor"),
        "studio_mode must ingest Studio_Lantern & Studio_Floor into UnifiedScene, got {names_studio:?}"
    );
    let studio_cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert!(
        studio_cap["quality"]["unique_rgb_bins"].as_u64().unwrap() > 8,
        "studio capture must produce non-trivial GPU render"
    );

    // Turning studio_mode off clears studio entities
    session
        .call("native_render_config", json!({ "studio_mode": false }))
        .unwrap();
    assert!(!session
        .unified_bridge()
        .scene
        .entities
        .values()
        .any(|e| e.name == "Studio_Lantern"));

    // 4. ImportedScene holder (`Lantern.glb`) -> UnifiedScene parts + textures
    let lantern_dir = TempDirGuard::new("lantern_unify");
    let lantern = lantern_dir.path().join("Lantern.glb");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb"),
        &lantern,
    )
    .expect("copy Lantern.glb to temp dir");
    let imp = session
        .call("native_import_asset", json!({ "path": lantern.display().to_string() }))
        .unwrap();
    assert!(imp["imported"]["parts"].as_u64().unwrap() >= 1);
    assert!(
        session
            .unified_bridge()
            .scene
            .entities
            .values()
            .any(|e| e.tags.contains("imported")),
        "imported asset parts must be present in UnifiedScene"
    );
    let imp_cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert!(imp_cap["png_bytes"].as_u64().unwrap() > 500);
}

#[test]
fn gpu_skinning_upload_via_anim_editor_works_on_unified_scene() {
    let mut session = open_gpu_session(160, 90);

    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "ActionHero",
                "pos": [0.0, 0.5, 0.0],
                "material_preset": "gold_polished",
                "tags": ["hero", "rigged"]
            }),
        )
        .unwrap();
    session
        .call("native_anim_editor", json!({ "action": "load_preset", "preset": "action_rpg_hero" }))
        .unwrap();
    session
        .call(
            "native_anim_editor",
            json!({ "action": "set_keyframe", "clip": "HeavySlash", "bone": "RightHand", "time": 0.25, "rot_deg": [40.0, 15.0, 0.0] }),
        )
        .unwrap();
    let eval = session
        .call("native_anim_editor", json!({ "action": "evaluate", "time": 0.25 }))
        .unwrap();
    assert!(eval["ok"].as_bool().unwrap_or(true));

    let has_skinned = session
        .unified_bridge()
        .scene
        .entities
        .values()
        .any(|e| e.skeleton_pose.as_ref().is_some_and(|p| !p.bone_matrices.is_empty()));
    assert!(has_skinned, "anim_editor evaluation must populate UnifiedEntity::skeleton_pose");

    let frame = session.call("native_render_frame", json!({ "frames": 2 })).unwrap();
    assert_eq!(frame["gpu"], true);
    let status = session.call("native_render_status", json!({})).unwrap();
    assert!(status["blas_refit_ms"].as_f64().is_some());
}

#[test]
fn atomic_transactions_nested_commit_rollback_and_errors_work_end_to_end() {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 160,
        height: 90,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan GPU NativeAgentSession");

    let anchor_res = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "AnchorCube", "pos": [0.0, 0.5, 0.0], "material_preset": "stone_moss" }),
        )
        .unwrap();
    let anchor_id = anchor_res["extra"]["spawned_id"].as_u64().unwrap();
    let baseline_entities = session.unified_bridge().scene.len();
    let baseline_hash = session.unified_bridge().deterministic_scene_hash();
    let baseline_cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();

    // Begin outer transaction
    let outer = session
        .call("begin_tx", json!({ "label": "outer_ai_edit" }))
        .unwrap();
    let outer_tx = outer["tx_id"].as_u64().unwrap();
    assert_eq!(outer["active_tx_depth"], 1);

    let outer_spawn = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "OuterCube", "pos": [2.0, 0.5, 0.0] }),
        )
        .unwrap();
    let outer_eid = outer_spawn["extra"]["spawned_id"].as_u64().unwrap();

    // Begin nested inner transaction
    let inner = session
        .call("begin_tx", json!({ "label": "inner_ai_edit" }))
        .unwrap();
    let inner_tx = inner["tx_id"].as_u64().unwrap();
    assert_eq!(inner["active_tx_depth"], 2);

    let inner_spawn = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "InnerCube", "pos": [-2.0, 1.5, 0.0] }),
        )
        .unwrap();
    let inner_eid = inner_spawn["extra"]["spawned_id"].as_u64().unwrap();
    session
        .call(
            "native_scene_graph",
            json!({ "action": "transform", "id": anchor_id, "pos": [8.0, 4.0, -3.0] }),
        )
        .unwrap();

    // Reject out-of-order commit of outer while inner is still open
    assert!(
        session.call("commit", json!({ "tx_id": outer_tx })).is_err(),
        "out-of-order commit of outer tx while inner is active must fail"
    );

    // Roll back inner -> InnerCube gone & AnchorCube restored, OuterCube preserved
    let rb_inner = session.call("rollback", json!({ "tx_id": inner_tx })).unwrap();
    assert_eq!(rb_inner["rolled_back"], true);
    assert_eq!(rb_inner["active_tx_depth"], 1);
    assert!(!session
        .unified_bridge()
        .scene
        .entities
        .contains_key(&aether_core::world_doc::EntityId(inner_eid)));
    assert!(session
        .unified_bridge()
        .scene
        .entities
        .contains_key(&aether_core::world_doc::EntityId(outer_eid)));
    let anchor_pos = session
        .unified_bridge()
        .scene
        .entities
        .get(&aether_core::world_doc::EntityId(anchor_id))
        .unwrap()
        .transform
        .translation;
    assert!((anchor_pos[0] - 0.0).abs() < 1e-4 && (anchor_pos[1] - 0.5).abs() < 1e-4);

    // Roll back outer -> everything restored to baseline (including GPU render output!)
    let rb_outer = session.call("rollback", json!({ "tx_id": outer_tx })).unwrap();
    assert_eq!(rb_outer["active_tx_depth"], 0);
    assert_eq!(session.unified_bridge().scene.len(), baseline_entities);
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), baseline_hash);
    let restored_cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert_eq!(
        restored_cap["sha256"], baseline_cap["sha256"],
        "GPU rendered output must match pre-transaction baseline after rollback"
    );

    // Error paths: unknown tx_id, double commit, rollback after commit
    assert!(session.call("commit", json!({ "tx_id": 999999 })).is_err());
    assert!(session.call("rollback", json!({ "tx_id": 999999 })).is_err());

    let tx_ok = session
        .call("begin_tx", json!({ "label": "commit_test" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "CommittedProp", "pos": [1.0, 0.5, 1.0] }),
        )
        .unwrap();
    let cm = session.call("commit", json!({ "tx_id": tx_ok })).unwrap();
    assert_eq!(cm["committed"], true);
    assert!(session.call("commit", json!({ "tx_id": tx_ok })).is_err(), "double commit must error");
    assert!(
        session.call("rollback", json!({ "tx_id": tx_ok })).is_err(),
        "rollback after commit must error"
    );
}

#[test]
fn aether_text_format_roundtrip_and_deterministic_undo_redo_work() {
    let dir = TempDirGuard::new("aether_fmt");
    let aether_path = dir.path().join("scene_test.aether");
    let mut session = open_gpu_session(160, 90);

    // Build a room + props + undoable edits
    let sp = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "HeroStatue",
                "pos": [1.0, 2.0, -3.0],
                "material_preset": "gold_polished",
                "tags": ["hero", "statue"]
            }),
        )
        .unwrap();
    let statue_id = sp["extra"]["spawned_id"].as_u64().unwrap();
    let hash_before_move = session.unified_bridge().deterministic_scene_hash();

    session
        .call(
            "native_scene_graph",
            json!({ "action": "transform", "id": statue_id, "pos": [5.0, 2.0, -3.0] }),
        )
        .unwrap();
    let hash_after_move = session.unified_bridge().deterministic_scene_hash();
    assert_ne!(hash_before_move, hash_after_move);

    // Deterministic unified_undo -> unified_redo
    let undone = session.call("unified_undo", json!({})).unwrap();
    assert_eq!(undone["applied"], true);
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), hash_before_move);

    let redone = session.call("unified_redo", json!({})).unwrap();
    assert_eq!(redone["applied"], true);
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), hash_after_move);

    // Save via native_save_project (.aether auto-detect) and native_save_aether
    let saved = session
        .call("native_save_project", json!({ "path": aether_path.display().to_string() }))
        .unwrap();
    assert_eq!(saved["ok"], true);
    assert_eq!(saved["format"], "aether_scene_v1");
    let text = fs::read_to_string(&aether_path).unwrap();
    assert!(text.starts_with("aether_scene "), ".aether file must start with aether_scene header");
    assert!(text.contains("HeroStatue"));

    // Mutate scene then reload via native_load_project (.aether auto-detect)
    session
        .call("native_scene_graph", json!({ "action": "delete", "id": statue_id }))
        .unwrap();
    assert_ne!(session.unified_bridge().deterministic_scene_hash(), hash_after_move);

    let loaded = session
        .call("native_load_project", json!({ "path": aether_path.display().to_string() }))
        .unwrap();
    assert_eq!(loaded["ok"], true);
    assert_eq!(loaded["format"], "aether_scene_v1");
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), hash_after_move);

    // Also verify explicit native_save_aether / native_load_aether
    let aether2 = dir.path().join("explicit.aether");
    let sv2 = session
        .call("native_save_aether", json!({ "path": aether2.display().to_string() }))
        .unwrap();
    assert_eq!(sv2["ok"], true);
    let ld2 = session
        .call("native_load_aether", json!({ "path": aether2.display().to_string() }))
        .unwrap();
    assert_eq!(ld2["ok"], true);
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), hash_after_move);

    let cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert!(cap["png_bytes"].as_u64().unwrap() > 400);
}

#[test]
fn runtime_world_matrix_delete_resurrection_material_sync_and_cross_holder_undo_redo() {
    let mut session = open_gpu_session(200, 120);

    // 1. Runtime spawn -> world_matrix must reflect [5.0, 3.0, -4.0] and root.children must contain it
    let sp1 = session
        .call(
            "spawn",
            json!({ "kind": "monolith", "x": 5.0, "y": 3.0, "z": -4.0, "scale": 1.0 }),
        )
        .unwrap();
    let rt_id1 = sp1["id"].as_i64().unwrap();
    // Runtime ids follow the shared scene, so the first spawn never reuses the World root id.
    assert_ne!(rt_id1 as u64, session.unified_bridge().root_entity_id.0);

    let root_id = session.unified_bridge().root_entity_id;
    let (&eid1, ent1) = session
        .unified_bridge()
        .scene
        .entities
        .iter()
        .find(|(&id, _)| id != root_id)
        .expect("reconciled runtime entity");
    assert!(
        session
            .unified_bridge()
            .scene
            .get(root_id)
            .unwrap()
            .children
            .contains(&eid1),
        "root.children must include reconciled runtime entity"
    );
    assert!((ent1.world_matrix[3][0] - 5.0).abs() < 1e-4);
    assert!((ent1.world_matrix[3][1] - 3.0).abs() < 1e-4);
    assert!((ent1.world_matrix[3][2] - (-4.0)).abs() < 1e-4);

    // 2. set_material_preset on runtime entity persists across reconcile_runtime & syncs to ToolRuntime
    session
        .call(
            "native_scene_graph",
            json!({ "action": "set_material_preset", "id": eid1.0, "preset": "gold_polished" }),
        )
        .unwrap();
    assert!(
        session.runtime().entity_material(rt_id1 as i32).is_some(),
        "ToolRuntime entity_material must be synced after set_material_preset"
    );
    // Trigger another reconcile_runtime via a second spawn -> eid1 must keep "gold_polished"
    let sp2 = session
        .call(
            "spawn",
            json!({ "kind": "orb", "x": -2.0, "y": 1.0, "z": -2.0, "scale": 1.0 }),
        )
        .unwrap();
    let rt_id2 = sp2["id"].as_i64().unwrap();
    let eid1_mat_id = session
        .unified_bridge()
        .scene
        .get(eid1)
        .unwrap()
        .material
        .unwrap();
    assert_eq!(
        session
            .unified_bridge()
            .scene
            .materials
            .get(&eid1_mat_id)
            .unwrap()
            .preset,
        "gold_polished",
        "reconcile_runtime must not overwrite UnifiedScene gold_polished material"
    );

    // 3. Deleting runtime entity via native_scene_graph(delete) removes from runtime.world & updates world_hash
    let wh_before_del = session.call("world_hash", json!({})).unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_string();
    session
        .call("native_scene_graph", json!({ "action": "delete", "id": eid1.0 }))
        .unwrap();
    let wh_after_del = session.call("world_hash", json!({})).unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(wh_before_del, wh_after_del, "world_hash must update on delete");

    let obs_after_del = session.call("observe", json!({})).unwrap();
    assert_eq!(obs_after_del["entities"], 1);
    assert!(session.runtime().world.get(rt_id1 as i32).is_none());

    // Delete second runtime entity too -> observe shows 0, next spawn must NOT resurrect deleted entities
    let eid2 = session
        .unified_bridge()
        .scene
        .entities
        .keys()
        .copied()
        .find(|&id| id != root_id)
        .unwrap();
    session
        .call("native_scene_graph", json!({ "action": "delete", "id": eid2.0 }))
        .unwrap();
    let obs_zero = session.call("observe", json!({})).unwrap();
    assert_eq!(obs_zero["entities"], 0);
    assert!(session.runtime().world.get(rt_id2 as i32).is_none());

    session
        .call("spawn", json!({ "kind": "crystal", "x": 0.0, "y": 1.0, "z": 0.0 }))
        .unwrap();
    assert_eq!(session.call("observe", json!({})).unwrap()["entities"], 1);
    assert_eq!(session.unified_bridge().non_root_entity_count(), 1);

    // 4. Cross-holder UndoStack: native_scene_graph(spawn) -> spawn -> native_import_asset -> unified_undo -> unified_redo
    session.call("clear", json!({ "all": true })).unwrap();
    session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "GraphCube", "pos": [2.0, 0.5, 0.0] }),
        )
        .unwrap();
    session
        .call("spawn", json!({ "kind": "orb", "x": -1.0, "y": 1.0, "z": -1.0 }))
        .unwrap();
    let lantern_dir = TempDirGuard::new("lantern_undo");
    let lantern = lantern_dir.path().join("Lantern.glb");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb"),
        &lantern,
    )
    .expect("copy Lantern.glb to temp dir");
    session
        .call("native_import_asset", json!({ "path": lantern.display().to_string() }))
        .unwrap();

    let hash_with_all = session.unified_bridge().deterministic_scene_hash();
    let count_with_all = session.unified_bridge().scene.len();
    assert!(count_with_all >= 4);

    let undone = session.call("unified_undo", json!({})).unwrap();
    assert_eq!(undone["applied"], true);
    assert!(session.unified_bridge().scene.len() < count_with_all);

    let redone = session.call("unified_redo", json!({})).unwrap();
    assert_eq!(redone["applied"], true);
    assert_eq!(session.unified_bridge().scene.len(), count_with_all);
    assert_eq!(
        session.unified_bridge().deterministic_scene_hash(),
        hash_with_all,
        "unified_undo -> unified_redo must preserve exact entities and world_hash across holders"
    );
}

#[test]
fn aether_load_restores_weather_camera_clears_runtime_and_syncs_world_hash() {
    let dir = TempDirGuard::new("aether_restore");
    let aether_path = dir.path().join("storm_scene.aether");

    // Author a small 1-entity scene with thunderstorm weather + custom camera
    let mut author = open_gpu_session(160, 90);
    author
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "StormBeacon", "pos": [0.0, 1.0, 0.0], "material_preset": "gold_polished" }),
        )
        .unwrap();
    author
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 16.5, "step_dt": 0.2 }),
        )
        .unwrap();
    author
        .call_tool(
            "frame_camera_on_actor",
            json!({ "actor": "StormBeacon", "set_active": true }),
        )
        .unwrap();
    let expected_cam = author.call("native_engine_introspect", json!({})).unwrap()["camera"].clone();
    let saved = author
        .call("native_save_aether", json!({ "path": aether_path.display().to_string() }))
        .unwrap();
    let expected_hash = saved["world_hash"].as_str().unwrap().to_string();

    // Mutate a second session with larger boot_playable world, clear weather, and stale camera_override
    let mut session = open_gpu_session(160, 90);
    session
        .call("boot_playable", json!({ "goal": "large arena" }))
        .unwrap();
    assert!(session.unified_bridge().non_root_entity_count() >= 2);
    session
        .call("native_set_weather", json!({ "preset": "clear", "hour": 12.0 }))
        .unwrap();
    session
        .call(
            "native_render_config",
            json!({ "camera": { "eye": [99.0, 12.0, 99.0], "target": [0.0, 0.0, 0.0] } }),
        )
        .unwrap();

    // Load smaller .aether -> must clear boot_playable runtime, restore thunderstorm, restore camera, and update world_hash
    let loaded = session
        .call("native_load_aether", json!({ "path": aether_path.display().to_string() }))
        .unwrap();
    assert_eq!(loaded["world_hash"], expected_hash);
    // The runtime now mirrors exactly the loaded scene: the boot_playable arena is gone.
    let obs = session.call("observe", json!({})).unwrap();
    assert_eq!(
        obs["entities"].as_u64().unwrap() as usize,
        session.unified_bridge().non_root_entity_count()
    );
    let names: Vec<&str> = obs["objects"].as_array().unwrap().iter().filter_map(|o| o["name"].as_str()).collect();
    assert!(names.contains(&"StormBeacon"), "loaded entity missing: {names:?}");
    assert!(names.iter().all(|n| n.contains("StormBeacon")), "stale runtime entities survived load: {names:?}");
    assert!(
        session.unified_bridge().scene.weather.rain_intensity > 0.8,
        "loaded thunderstorm rain_intensity must not be wiped"
    );
    let intro_after = session.call("native_engine_introspect", json!({})).unwrap();
    assert_eq!(intro_after["camera"]["eye"], expected_cam["eye"]);
    assert_eq!(
        session.call("native_render_status", json!({})).unwrap()["world_hash"],
        expected_hash
    );
    let wh = session.call("world_hash", json!({})).unwrap()["hash"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        wh.contains(&expected_hash),
        "world_hash '{wh}' must reflect loaded .aether hash '{expected_hash}'"
    );
}

#[test]
fn multi_entity_gpu_skinning_with_ray_traced_shadows_runs_on_gpu() {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 256,
        height: 144,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: true,
        taa: false,
    })
    .expect("open Vulkan RT GPU session");

    for (name, pos) in [("HeroA", [-1.5, 0.5, 0.0]), ("HeroB", [1.5, 0.5, 0.0])] {
        session
            .call(
                "native_scene_graph",
                json!({
                    "action": "spawn",
                    "name": name,
                    "pos": pos,
                    "material_preset": "gold_polished",
                    "tags": ["hero", "rigged"]
                }),
            )
            .unwrap();
    }
    session
        .call("native_anim_editor", json!({ "action": "load_preset", "preset": "action_rpg_hero" }))
        .unwrap();
    session
        .call(
            "native_anim_editor",
            json!({ "action": "set_keyframe", "clip": "HeavySlash", "bone": "RightHand", "time": 0.25, "rot_deg": [45.0, 20.0, 0.0] }),
        )
        .unwrap();
    session
        .call("native_anim_editor", json!({ "action": "evaluate", "time": 0.25 }))
        .unwrap();

    session.call("native_render_frame", json!({ "frames": 2 })).unwrap();
    let cap = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert!(cap["png_bytes"].as_u64().unwrap() > 100);

    let stats = session.renderer().skinning_stats();
    assert!(
        stats.active_skinned_meshes >= 2,
        "expected >= 2 active skinned meshes, got {}",
        stats.active_skinned_meshes
    );
    assert_eq!(stats.cpu_vertex_staging_bytes, 0);
    if session.renderer().ray_traced_skylight() {
        assert!(
            stats.blas_refit_count > 0 && stats.blas_refit_ms >= 0.0,
            "expected active RT BLAS refit on RTX GPU, got {stats:?}"
        );
    }
    let status = session.call("native_render_status", json!({})).unwrap();
    assert!(status["blas_refit_ms"].as_f64().is_some());
}

#[test]
fn native_scene_graph_delete_immediately_unregisters_gpu_skinned_mesh() {
    let mut session = open_gpu_session(160, 90);

    let mut hero_ids = Vec::new();
    for (name, pos) in [("HeroA", [-1.5, 0.5, 0.0]), ("HeroB", [1.5, 0.5, 0.0])] {
        let sp = session
            .call(
                "native_scene_graph",
                json!({
                    "action": "spawn",
                    "name": name,
                    "pos": pos,
                    "material_preset": "gold_polished",
                    "tags": ["hero", "rigged"]
                }),
            )
            .unwrap();
        hero_ids.push(sp["extra"]["spawned_id"].as_u64().unwrap());
    }

    session
        .call(
            "native_anim_editor",
            json!({ "action": "load_preset", "preset": "action_rpg_hero" }),
        )
        .unwrap();
    session
        .call(
            "native_anim_editor",
            json!({
                "action": "set_keyframe",
                "clip": "HeavySlash",
                "bone": "RightHand",
                "time": 0.25,
                "rot_deg": [40.0, 15.0, 0.0]
            }),
        )
        .unwrap();
    session
        .call("native_anim_editor", json!({ "action": "evaluate", "time": 0.25 }))
        .unwrap();
    session
        .call("native_render_frame", json!({ "frames": 2 }))
        .unwrap();

    assert_eq!(
        session.renderer().skinning_stats().active_skinned_meshes,
        2,
        "expected 2 active skinned meshes before delete"
    );

    // Deleting HeroB via native_scene_graph must immediately unregister its GPU skinned mesh
    session
        .call(
            "native_scene_graph",
            json!({ "action": "delete", "id": hero_ids[1] }),
        )
        .unwrap();
    assert_eq!(
        session.renderer().skinning_stats().active_skinned_meshes,
        1,
        "native_scene_graph(delete) must immediately drop active_skinned_meshes from 2 to 1"
    );
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        session.renderer().skinning_stats().active_skinned_meshes,
        1
    );

    // Undo restores HeroB -> 2 skinned meshes; redo removes it -> 1 skinned mesh
    session.call("unified_undo", json!({})).unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        session.renderer().skinning_stats().active_skinned_meshes,
        2,
        "unified_undo must restore both skinned meshes"
    );
    session.call("unified_redo", json!({})).unwrap();
    assert_eq!(
        session.renderer().skinning_stats().active_skinned_meshes,
        1,
        "unified_redo must drop active_skinned_meshes back to 1"
    );
}

#[test]
fn native_scene_graph_returns_post_commit_undo_and_redo_depths() {
    let mut session = open_gpu_session(160, 90);

    let r1 = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "DepthA", "pos": [0.0, 0.5, 0.0] }),
        )
        .unwrap();
    assert_eq!(
        r1["undo_depth"].as_u64().unwrap() as usize,
        session.unified_bridge().scene.undo_len()
    );
    assert_eq!(
        r1["redo_depth"].as_u64().unwrap() as usize,
        session.unified_bridge().scene.redo_len()
    );
    assert_eq!(r1["undo_depth"], 1);
    assert_eq!(r1["redo_depth"], 0);

    let r2 = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "DepthB", "pos": [1.0, 0.5, 0.0] }),
        )
        .unwrap();
    assert_eq!(r2["undo_depth"], 2);
    assert_eq!(r2["redo_depth"], 0);

    // Undo x2 -> Redo x1 -> undo_len == 1, redo_len == 1
    session.call("unified_undo", json!({})).unwrap();
    session.call("unified_undo", json!({})).unwrap();
    session.call("unified_redo", json!({})).unwrap();
    assert_eq!(session.unified_bridge().scene.undo_len(), 1);
    assert_eq!(session.unified_bridge().scene.redo_len(), 1);

    // Mutating via native_scene_graph clears redo stack and must report post-commit depths (undo_depth=2, redo_depth=0)
    let r3 = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "DepthC", "pos": [2.0, 0.5, 0.0] }),
        )
        .unwrap();
    assert_eq!(
        r3["undo_depth"].as_u64().unwrap() as usize,
        session.unified_bridge().scene.undo_len(),
        "undo_depth must match post-commit scene.undo_len()"
    );
    assert_eq!(
        r3["redo_depth"].as_u64().unwrap() as usize,
        session.unified_bridge().scene.redo_len(),
        "redo_depth must match post-commit scene.redo_len()"
    );
    assert_eq!(r3["undo_depth"], 2);
    assert_eq!(r3["redo_depth"], 0);

    // Nested begin_tx defers commit until explicit commit: undo_depth remains 2 during tx
    let tx = session
        .call("begin_tx", json!({ "label": "nested_depth_check" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    let r_nested = session
        .call(
            "native_scene_graph",
            json!({ "action": "spawn", "name": "DepthNested", "pos": [3.0, 0.5, 0.0] }),
        )
        .unwrap();
    assert_eq!(r_nested["undo_depth"], 2);
    assert_eq!(session.unified_bridge().scene.undo_len(), 2);
    let cm = session.call("commit", json!({ "tx_id": tx })).unwrap();
    assert_eq!(cm["undo_len"], 3);
    assert_eq!(session.unified_bridge().scene.undo_len(), 3);
}

#[test]
fn aether_load_and_rollback_undo_redo_preserve_weather_solar_ibl_and_clear_particles() {
    let dir = TempDirGuard::new("weather_parity");
    let storm_path = dir.path().join("storm_night.aether");
    let clear_path = dir.path().join("clear_noon.aether");

    let mut session = NativeAgentSession::open(AppConfig {
        width: 256,
        height: 144,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan GPU NativeAgentSession");

    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "Ground",
                "pos": [0.0, -0.25, 0.0],
                "scale": [24.0, 0.5, 24.0],
                "material_preset": "stone_moss"
            }),
        )
        .unwrap();
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "Pillar",
                "pos": [0.0, 1.5, 0.0],
                "scale": [3.0, 3.0, 3.0],
                "material_preset": "gold_polished"
            }),
        )
        .unwrap();
    session
        .call_tool(
            "frame_camera_on_actor",
            json!({ "actor": "Pillar", "set_active": true }),
        )
        .unwrap();

    // 1. Author thunderstorm at night (21:00) and save .aether
    session
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 21.0, "step_dt": 0.1 }),
        )
        .unwrap();
    let storm_ibl = session.ibl_intensity();
    let storm_light = session.active_light();
    let storm_cap = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap();
    let storm_luma = storm_cap["quality"]["mean_luma"].as_f64().unwrap();
    session
        .call(
            "native_save_aether",
            json!({ "path": storm_path.display().to_string() }),
        )
        .unwrap();

    // 2. Switch to clear noon (12:00) and save .aether
    session
        .call(
            "native_set_weather",
            json!({ "preset": "clear", "hour": 12.0, "step_dt": 0.1 }),
        )
        .unwrap();
    let clear_ibl = session.ibl_intensity();
    let clear_light = session.active_light();
    let clear_cap = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap();
    let clear_luma = clear_cap["quality"]["mean_luma"].as_f64().unwrap();
    assert!(
        (clear_luma - storm_luma).abs() > 10.0,
        "expected distinct clear ({clear_luma:.2}) vs storm ({storm_luma:.2}) luma"
    );
    assert!((clear_ibl - storm_ibl).abs() > 0.1);
    session
        .call(
            "native_save_aether",
            json!({ "path": clear_path.display().to_string() }),
        )
        .unwrap();

    // 3. Load storm .aether while currently at clear noon -> luma, IBL, and sun must match storm!
    session
        .call(
            "native_load_aether",
            json!({ "path": storm_path.display().to_string() }),
        )
        .unwrap();
    assert!(
        (session.ibl_intensity() - storm_ibl).abs() < 1e-3,
        "loaded storm IBL {} must match saved {}",
        session.ibl_intensity(),
        storm_ibl
    );
    assert!((session.active_light().intensity - storm_light.intensity).abs() < 1e-3);
    assert!(
        !session
            .weather()
            .generate_precipitation_particles(glam::Vec3::new(0.0, 2.0, 6.0), 64)
            .is_empty(),
        "loaded thunderstorm must regenerate precipitation"
    );
    let loaded_storm_cap = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap();
    let loaded_storm_luma = loaded_storm_cap["quality"]["mean_luma"].as_f64().unwrap();
    assert!(
        (loaded_storm_luma - storm_luma).abs() < 2.0,
        "loaded storm luma ({loaded_storm_luma:.2}) must match original storm luma ({storm_luma:.2}) within < 2.0"
    );

    // 4. Load clear .aether while in storm -> clears storm particles, restores clear luma/IBL/sun
    session
        .call(
            "native_load_aether",
            json!({ "path": clear_path.display().to_string() }),
        )
        .unwrap();
    assert!((session.ibl_intensity() - clear_ibl).abs() < 1e-3);
    assert!((session.active_light().intensity - clear_light.intensity).abs() < 1e-3);
    assert!(session
        .weather()
        .generate_precipitation_particles(glam::Vec3::new(0.0, 2.0, 6.0), 64)
        .is_empty());
    let loaded_clear_cap = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap();
    let loaded_clear_luma = loaded_clear_cap["quality"]["mean_luma"].as_f64().unwrap();
    assert!(
        (loaded_clear_luma - clear_luma).abs() < 2.0,
        "loaded clear luma ({loaded_clear_luma:.2}) must match original clear luma ({clear_luma:.2}) within < 2.0"
    );

    // 5. Transactional rollback of thunderstorm back to clear restores IBL, light, luma, and clears particles
    let tx = session
        .call("begin_tx", json!({ "label": "weather_rollback" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    session
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 21.0, "step_dt": 0.1 }),
        )
        .unwrap();
    session.call("rollback", json!({ "tx_id": tx })).unwrap();
    assert!((session.ibl_intensity() - clear_ibl).abs() < 1e-3);
    assert!((session.active_light().intensity - clear_light.intensity).abs() < 1e-3);
    assert!(session.unified_bridge().scene.weather.rain_intensity < 0.01);
    let rb_cap = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap();
    let rb_luma = rb_cap["quality"]["mean_luma"].as_f64().unwrap();
    assert!(
        (rb_luma - clear_luma).abs() < 2.0,
        "rolled-back luma ({rb_luma:.2}) must match pre-tx clear luma ({clear_luma:.2})"
    );

    // 6. Committed weather change -> unified_undo -> unified_redo
    let tx2 = session
        .call("begin_tx", json!({ "label": "weather_commit_undo" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    session
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 21.0, "step_dt": 0.1 }),
        )
        .unwrap();
    session.call("commit", json!({ "tx_id": tx2 })).unwrap();
    let committed_storm_luma = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap()["quality"]["mean_luma"]
        .as_f64()
        .unwrap();
    assert!((committed_storm_luma - storm_luma).abs() < 2.0);

    session.call("unified_undo", json!({})).unwrap();
    assert!((session.ibl_intensity() - clear_ibl).abs() < 1e-3);
    let undone_luma = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap()["quality"]["mean_luma"]
        .as_f64()
        .unwrap();
    assert!(
        (undone_luma - clear_luma).abs() < 2.0,
        "unified_undo weather luma ({undone_luma:.2}) must match clear ({clear_luma:.2})"
    );

    session.call("unified_redo", json!({})).unwrap();
    assert!((session.ibl_intensity() - storm_ibl).abs() < 1e-3);
    let redone_luma = session
        .call("native_capture_png", json!({ "frames": 2 }))
        .unwrap()["quality"]["mean_luma"]
        .as_f64()
        .unwrap();
    assert!(
        (redone_luma - storm_luma).abs() < 2.0,
        "unified_redo weather luma ({redone_luma:.2}) must match storm ({storm_luma:.2})"
    );
}

fn mean_rgb_from_png_path(path: &Path) -> ([f64; 3], [f64; 3]) {
    let png_bytes = fs::read(path).expect("read captured png");
    let decoder = png::Decoder::new(png_bytes.as_slice());
    let mut reader = decoder.read_info().expect("decode png header");
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).expect("decode png frame");
    let bytes = &buf[..info.buffer_size()];
    let stride = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        other => panic!("unexpected png color type: {other:?}"),
    };
    let w = info.width as usize;
    let h = info.height as usize;
    let x0 = w / 3;
    let x1 = (2 * w) / 3;
    let y0 = h / 3;
    let y1 = (2 * h) / 3;
    let mut r_sum = 0.0_f64;
    let mut g_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;
    let mut cr_sum = 0.0_f64;
    let mut cg_sum = 0.0_f64;
    let mut cb_sum = 0.0_f64;
    let mut c_count = 0.0_f64;
    let count = (w * h) as f64;
    for y in 0..h {
        for x in 0..w {
            let idx = (y * w + x) * stride;
            let r = f64::from(bytes[idx]);
            let g = f64::from(bytes[idx + 1]);
            let b = f64::from(bytes[idx + 2]);
            r_sum += r;
            g_sum += g;
            b_sum += b;
            if (x0..x1).contains(&x) && (y0..y1).contains(&y) {
                cr_sum += r;
                cg_sum += g;
                cb_sum += b;
                c_count += 1.0;
            }
        }
    }
    (
        [r_sum / count, g_sum / count, b_sum / count],
        [cr_sum / c_count, cg_sum / c_count, cb_sum / c_count],
    )
}

#[test]
fn in_place_material_graph_edit_recompiles_and_restores_on_rollback_undo_redo() {
    use aether_core::world_doc::{
        EntityId, MaterialEdgeDef, MaterialGraphDef, MaterialId, MaterialNodeDef,
        MaterialShaderModel,
    };
    use std::collections::BTreeMap;

    let tmp = TempDirGuard::new("mat_graph_edit");
    let mut session = NativeAgentSession::open(AppConfig {
        width: 160,
        height: 90,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan GPU NativeAgentSession");

    let sp = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "GraphCube",
                "pos": [0.0, 0.5, 0.0],
                "scale": [2.0, 2.0, 2.0]
            }),
        )
        .unwrap();
    let eid = sp["extra"]["spawned_id"].as_u64().unwrap();
    session
        .call_tool(
            "frame_camera_on_actor",
            json!({
                "actor": "GraphCube",
                "azimuth_deg": 0.0,
                "elevation_deg": 10.0,
                "fill_ratio": 0.95,
                "set_active": true
            }),
        )
        .unwrap();

    let mid = MaterialId(77);
    let mut red_params = BTreeMap::new();
    red_params.insert("x".to_string(), 0.95_f32);
    red_params.insert("y".to_string(), 0.05_f32);
    red_params.insert("z".to_string(), 0.05_f32);
    let red_mat = MaterialGraphDef {
        id: mid,
        name: "CustomGraph".to_string(),
        preset: "custom_graph".to_string(),
        shader_model: MaterialShaderModel::StandardPbr,
        base_color: [0.95, 0.05, 0.05, 1.0],
        graph_nodes: vec![
            MaterialNodeDef {
                id: 1,
                kind: "ConstVec3".to_string(),
                params: red_params,
            },
            MaterialNodeDef {
                id: 2,
                kind: "MaterialOutput".to_string(),
                params: BTreeMap::new(),
            },
        ],
        graph_edges: vec![MaterialEdgeDef {
            from_node: 1,
            from_slot: "value".to_string(),
            to_node: 2,
            to_slot: "base_color".to_string(),
        }],
        ..Default::default()
    };
    session.unified_bridge_mut().scene.materials.insert(mid, red_mat);
    session
        .unified_bridge_mut()
        .scene
        .get_mut(EntityId(eid))
        .unwrap()
        .material = Some(mid);

    let pre_png = tmp.path().join("pre_red.png");
    let pre_cap = session
        .call(
            "native_capture_png",
            json!({ "frames": 1, "path": pre_png.display().to_string() }),
        )
        .unwrap();
    let (red_rgb, red_center_rgb) = mean_rgb_from_png_path(&pre_png);
    let (pre_hash, pre_handle) = session
        .unified_bridge()
        .compiled_material_graph_entry(mid)
        .expect("compiled material graph before tx");
    assert_eq!(
        session.unified_bridge().entity_material_graph_assigned(eid),
        Some((mid, pre_handle))
    );
    assert!(
        red_center_rgb[0] > red_center_rgb[2] + 20.0,
        "red ConstVec3->MaterialOutput.base_color must render red-dominant center RGB, got center={red_center_rgb:?}, full={red_rgb:?}"
    );

    // Open transaction and perform a COLOR-ONLY ConstVec3 mutation on MaterialId(77) (keeping StandardPbr)
    let tx = session
        .call("begin_tx", json!({ "label": "in_place_mat_graph" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    {
        let mat = session
            .unified_bridge_mut()
            .scene
            .materials
            .get_mut(&mid)
            .unwrap();
        mat.base_color = [0.05, 0.10, 0.95, 1.0];
        if let Some(node) = mat.graph_nodes.first_mut() {
            node.params.insert("x".to_string(), 0.05);
            node.params.insert("y".to_string(), 0.10);
            node.params.insert("z".to_string(), 0.95);
        }
    }
    let edit_png = tmp.path().join("edit_blue.png");
    let edit_cap = session
        .call(
            "native_capture_png",
            json!({ "frames": 1, "path": edit_png.display().to_string() }),
        )
        .unwrap();
    let (blue_rgb, blue_center_rgb) = mean_rgb_from_png_path(&edit_png);
    let (edit_hash, edit_handle) = session
        .unified_bridge()
        .compiled_material_graph_entry(mid)
        .expect("recompiled material graph after in-place edit");
    assert_ne!(edit_hash, pre_hash, "in-place edit must change graph hash");
    assert_ne!(
        edit_handle, pre_handle,
        "in-place edit must compile and register a new MaterialGraphHandle"
    );
    assert_eq!(
        session.unified_bridge().entity_material_graph_assigned(eid),
        Some((mid, edit_handle)),
        "entity must be re-assigned to the newly compiled MaterialGraphHandle"
    );
    assert_ne!(
        edit_cap["sha256"], pre_cap["sha256"],
        "color-only ConstVec3 edit must change GPU rendered pixels (red_center={red_center_rgb:?}, blue_center={blue_center_rgb:?})"
    );
    assert!(
        blue_center_rgb[2] > blue_center_rgb[0] + 20.0
            && red_center_rgb[0] > blue_center_rgb[0] + 20.0
            && blue_center_rgb[2] > red_center_rgb[2] + 20.0,
        "expected red-to-blue GPU pixel shift: red_center={red_center_rgb:?} (full={red_rgb:?}), blue_center={blue_center_rgb:?} (full={blue_rgb:?})"
    );

    // Rollback must evict stale handle, recompile pre-tx graph, re-assign entity, and match baseline pixels
    session.call("rollback", json!({ "tx_id": tx })).unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    let (rb_hash, rb_handle) = session
        .unified_bridge()
        .compiled_material_graph_entry(mid)
        .expect("recompiled material graph after rollback");
    assert_eq!(rb_hash, pre_hash);
    assert_ne!(rb_handle, edit_handle);
    assert_eq!(
        session.unified_bridge().entity_material_graph_assigned(eid),
        Some((mid, rb_handle))
    );
    let rb_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        rb_cap["sha256"], pre_cap["sha256"],
        "rolled-back render output must match pre-tx MaterialGraphDef output"
    );

    // Repeat with commit -> unified_undo -> unified_redo
    let tx2 = session
        .call("begin_tx", json!({ "label": "in_place_mat_graph_commit" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    {
        let mat = session
            .unified_bridge_mut()
            .scene
            .materials
            .get_mut(&mid)
            .unwrap();
        mat.base_color = [0.05, 0.10, 0.95, 1.0];
        if let Some(node) = mat.graph_nodes.first_mut() {
            node.params.insert("x".to_string(), 0.05);
            node.params.insert("y".to_string(), 0.10);
            node.params.insert("z".to_string(), 0.95);
        }
    }
    let commit_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        commit_cap["sha256"], edit_cap["sha256"],
        "re-applied blue ConstVec3 edit must match earlier blue GPU sha256"
    );
    session.call("commit", json!({ "tx_id": tx2 })).unwrap();

    session.call("unified_undo", json!({})).unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    let (undo_hash, undo_handle) = session
        .unified_bridge()
        .compiled_material_graph_entry(mid)
        .unwrap();
    assert_eq!(undo_hash, pre_hash);
    assert_eq!(
        session.unified_bridge().entity_material_graph_assigned(eid),
        Some((mid, undo_handle))
    );
    let undo_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(undo_cap["sha256"], pre_cap["sha256"]);

    session.call("unified_redo", json!({})).unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    let (redo_hash, redo_handle) = session
        .unified_bridge()
        .compiled_material_graph_entry(mid)
        .unwrap();
    assert_eq!(redo_hash, edit_hash);
    assert_ne!(redo_handle, undo_handle);
    assert_eq!(
        session.unified_bridge().entity_material_graph_assigned(eid),
        Some((mid, redo_handle))
    );
    let redo_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        redo_cap["sha256"], commit_cap["sha256"],
        "unified_redo render output must match committed blue MaterialGraphDef output"
    );
}

#[test]
fn rollback_restores_bruneton_sky_atmosphere_override_and_exact_png_parity() {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 320,
        height: 180,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open fresh Vulkan GPU NativeAgentSession (taa: false)");

    session
        .call("spawn", json!({ "kind": "monolith", "x": 0.0, "y": 0.5, "z": -3.0 }))
        .unwrap();

    let pre_status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(pre_status["bruneton_sky_active"], false, "fresh session starts with bruneton_sky_active=false");
    let pre_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    let pre_sha = pre_cap["sha256"].as_str().unwrap().to_string();

    let tx1 = session
        .call("begin_tx", json!({ "label": "atmo_and_storm_tx" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    session
        .call(
            "native_set_atmosphere",
            json!({
                "fog_density": 0.15,
                "godray_strength": 0.9,
                "bloom_intensity": 0.8
            }),
        )
        .unwrap();
    session
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 22.0, "step_dt": 0.5 }),
        )
        .unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    let mid_status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(mid_status["bruneton_sky_active"], true);

    session.call("rollback", json!({ "tx_id": tx1 })).unwrap();
    let rb_status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(
        rb_status["bruneton_sky_active"], false,
        "rollback must restore bruneton_sky_active == false"
    );
    let rb_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        rb_cap["sha256"].as_str().unwrap(),
        pre_sha,
        "rollback must restore exact pre-tx PNG sha256 when taa=false"
    );

    // Also verify pre-tx native_set_atmosphere values survive begin_tx -> native_set_weather -> rollback
    session
        .call(
            "native_set_atmosphere",
            json!({
                "fog_density": 0.042,
                "fog_height_falloff": 0.33,
                "fog_color": [0.4, 0.55, 0.75],
                "bloom_intensity": 0.65,
                "godray_strength": 1.25
            }),
        )
        .unwrap();
    let custom_pre_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    let custom_pre_sha = custom_pre_cap["sha256"].as_str().unwrap().to_string();
    let pre_atmo = session.renderer().atmosphere_config();

    let tx2 = session
        .call("begin_tx", json!({ "label": "weather_over_atmo_tx" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    session
        .call(
            "native_set_weather",
            json!({ "preset": "thunderstorm", "hour": 22.0, "step_dt": 0.5 }),
        )
        .unwrap();
    session
        .call("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    session.call("rollback", json!({ "tx_id": tx2 })).unwrap();

    let post_atmo = session.renderer().atmosphere_config();
    assert!((post_atmo.fog_density - pre_atmo.fog_density).abs() < 1e-6);
    assert!((post_atmo.fog_height_falloff - pre_atmo.fog_height_falloff).abs() < 1e-6);
    assert!((post_atmo.bloom_intensity - pre_atmo.bloom_intensity).abs() < 1e-6);
    assert!((post_atmo.godray_strength - pre_atmo.godray_strength).abs() < 1e-6);
    assert_eq!(post_atmo.enabled, pre_atmo.enabled);
    let custom_rb_cap = session
        .call("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(
        custom_rb_cap["sha256"].as_str().unwrap(),
        custom_pre_sha,
        "rollback must restore exact pre-tx native_set_atmosphere PNG sha256"
    );
}
