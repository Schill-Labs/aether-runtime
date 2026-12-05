//! GPU perception ("eyes"), ground-truth ID-buffer verification, image diff,
//! deterministic headless playtest, replay divergence, and adversarial error tests.
//!
//! All GPU tests assert `gpu == true` and FAIL LOUDLY if the GPU path did not run.

use aether_host::{AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

fn project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .to_path_buf()
}

struct TestOutGuard {
    rel_dir: String,
    abs_dir: PathBuf,
}

impl TestOutGuard {
    fn new(tag: &str) -> Self {
        let rel_dir = format!(
            "target/agent_eyes_tests/{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let abs_dir = project_root().join(&rel_dir);
        let _ = fs::create_dir_all(&abs_dir);
        Self { rel_dir, abs_dir }
    }

    fn rel(&self, name: &str) -> String {
        format!("{}/{name}", self.rel_dir)
    }

    fn abs(&self, name: &str) -> PathBuf {
        self.abs_dir.join(name)
    }
}

impl Drop for TestOutGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.abs_dir);
    }
}

fn open_gpu_session(width: u32, height: u32) -> Box<NativeAgentSession> {
    let mut session = NativeAgentSession::open_boxed(AppConfig {
        width,
        height,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan GPU NativeAgentSession");
    let status = session.call("native_render_status", json!({})).unwrap();
    assert_eq!(
        status["gpu"],
        json!(true),
        "GPU path MUST run on this machine (no silent early return): status={status}"
    );
    session
}

fn find_entity_id_by_name(session: &NativeAgentSession, name: &str) -> u64 {
    session
        .unified_bridge()
        .scene
        .entities
        .values()
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .map(|e| e.id.0)
        .unwrap_or_else(|| panic!("entity '{name}' not found in UnifiedScene"))
}

fn build_ground_truth_box_scene(session: &mut NativeAgentSession) -> (u64, u64, u64) {
    session.call("clear", json!({})).unwrap();
    // Place front_box at (0, 0, 0) scale 2x2x2 (front face at z = +1.0)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "front_box",
                "pos": [0.0, 0.0, 0.0],
                "scale": [2.0, 2.0, 2.0],
                "preset": "gold_emit"
            }),
        )
        .unwrap();
    let front_id = find_entity_id_by_name(session, "front_box");

    // Place side_box at (3.2, 0, 0) scale 1.2x1.2x1.2
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "side_box",
                "pos": [3.2, 0.0, 0.0],
                "scale": [1.2, 1.2, 1.2],
                "preset": "teal_glass"
            }),
        )
        .unwrap();
    let side_id = find_entity_id_by_name(session, "side_box");

    // Place hidden_box directly behind front_box at (0, 0, -4.0) scale 1.0x1.0x1.0 (completely occluded)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "hidden_box",
                "pos": [0.0, 0.0, -4.0],
                "scale": [1.0, 1.0, 1.0],
                "preset": "metal_dark"
            }),
        )
        .unwrap();
    let hidden_id = find_entity_id_by_name(session, "hidden_box");

    // Spawn a named camera entity at (0, 0, 6) looking toward -Z (origin)
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "cam_front",
                "pos": [0.0, 0.0, 6.0],
                "kind": "camera"
            }),
        )
        .unwrap();
    let cam_id = find_entity_id_by_name(session, "cam_front");
    if let Some(ent) = session
        .unified_bridge_mut()
        .scene
        .get_mut(aether_host::EntityId(cam_id))
    {
        ent.mesh = None;
        ent.camera = Some(aether_core::world_doc::CameraDef {
            fov_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
            is_primary: true,
            ..Default::default()
        });
    }
    session.unified_bridge_mut().scene.propagate_transforms();
    session.sync_scene_to_gpu().unwrap();

    (front_id, side_id, hidden_id)
}

#[test]
fn gpu_capture_frame_and_buffers_on_real_scene() {
    let out = TestOutGuard::new("capture_frame_and_buffers");
    let mut session = open_gpu_session(320, 180);

    // Import real glTF asset from this repo
    let lantern_path = project_root().join("public/scenes/photoreal-studio/Lantern.glb");
    let imported = session
        .call(
            "native_import_asset",
            json!({ "path": lantern_path.display().to_string(), "normalize_extent": 4.0 }),
        )
        .unwrap();
    assert!(imported["imported"]["triangles"].as_u64().unwrap() > 1000);

    let cam_before = session.call("native_engine_introspect", json!({})).unwrap()["camera"].clone();

    // Default resolution capture_frame
    let f1 = session
        .call(
            "capture_frame",
            json!({ "camera": "active", "path": out.rel("lantern_320.png") }),
        )
        .unwrap();
    assert_eq!(f1["gpu"], json!(true));
    assert_eq!(f1["width"], json!(320));
    assert_eq!(f1["height"], json!(180));
    assert!(f1["png_bytes"].as_u64().unwrap() > 200);
    assert_eq!(f1["sha256"].as_str().unwrap().len(), 64);
    assert!(f1["frame_ms"].as_f64().unwrap() > 0.0);
    let png_bytes = fs::read(out.abs("lantern_320.png")).unwrap();
    assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

    // Custom resolution capture_frame (native GPU 640x360) with explicit camera
    let f2 = session
        .call(
            "capture_frame",
            json!({
                "camera": { "eye": [2.2, 2.0, 4.0], "target": [0.0, 1.5, 0.0], "fovy_deg": 45.0 },
                "width": 640,
                "height": 360,
                "path": out.rel("lantern_640.png")
            }),
        )
        .unwrap();
    assert_eq!(f2["gpu"], json!(true));
    assert_eq!(f2["width"], json!(640));
    assert_eq!(f2["height"], json!(360));
    assert!(f2["png_bytes"].as_u64().unwrap() > 500);
    assert_ne!(f1["sha256"], f2["sha256"]);

    // Verify live camera was NOT mutated
    let cam_after = session.call("native_engine_introspect", json!({})).unwrap()["camera"].clone();
    assert_eq!(cam_before, cam_after);

    // capture_buffers (depth, object_id, world_normal)
    let bufs = session
        .call(
            "capture_buffers",
            json!({
                "camera": "active",
                "width": 320,
                "height": 180,
                "out_dir": out.rel("buffers")
            }),
        )
        .unwrap();
    assert_eq!(bufs["gpu"], json!(true));
    assert!(bufs["visible_entity_count"].as_u64().unwrap() >= 1);
    assert!(bufs["buffers"]["depth"]["valid_pixels"].as_u64().unwrap() > 100);
    assert!(bufs["buffers"]["depth"]["max_m"].as_f64().unwrap() > 0.1);
    assert!(bufs["buffers"]["object_id"]["unique_entities"].as_u64().unwrap() >= 1);
    assert!(out.abs("buffers/depth.png").is_file());
    assert!(out.abs("buffers/object_id.png").is_file());
    assert!(out.abs("buffers/world_normal.png").is_file());
}

#[test]
fn gpu_query_screen_matches_ground_truth_and_occlusion() {
    let out = TestOutGuard::new("query_screen_gt");
    let mut session = open_gpu_session(320, 180);
    let (front_id, side_id, hidden_id) = build_ground_truth_box_scene(&mut session);

    // Capture buffers + query_screen from named camera "cam_front"
    let bufs = session
        .call(
            "capture_buffers",
            json!({
                "camera": "cam_front",
                "width": 320,
                "height": 180,
                "out_dir": out.rel("gt_bufs")
            }),
        )
        .unwrap();
    assert_eq!(bufs["gpu"], json!(true));

    let qs = session
        .call(
            "query_screen",
            json!({ "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(qs["gpu"], json!(true));
    assert_eq!(qs["source"], json!("gpu_object_id_buffer"));

    let entities = qs["entities"].as_array().unwrap();
    let find_ent = |id: u64| -> Option<&Value> {
        entities.iter().find(|e| e["entity_id"].as_u64() == Some(id))
    };

    let front_e = find_ent(front_id).expect("front_box must be visible");
    let side_e = find_ent(side_id).expect("side_box must be visible");
    assert!(
        find_ent(hidden_id).is_none(),
        "hidden_box behind front_box MUST be occluded (not guessed from transforms): {entities:?}"
    );

    // Independently verify query_screen matches the raw GPU object_id.u64 buffer bit-for-bit!
    let raw_bytes = fs::read(out.abs("gt_bufs/object_id.u64")).unwrap();
    assert_eq!(raw_bytes.len(), 320 * 180 * 8);
    let mut gt_front_px = 0u64;
    let mut gt_front_bbox = [u32::MAX, u32::MAX, 0u32, 0u32];
    let mut gt_side_px = 0u64;
    for y in 0..180u32 {
        for x in 0..320u32 {
            let off = ((y * 320 + x) * 8) as usize;
            let eid = u64::from_le_bytes(raw_bytes[off..off + 8].try_into().unwrap());
            if eid == front_id {
                gt_front_px += 1;
                gt_front_bbox[0] = gt_front_bbox[0].min(x);
                gt_front_bbox[1] = gt_front_bbox[1].min(y);
                gt_front_bbox[2] = gt_front_bbox[2].max(x);
                gt_front_bbox[3] = gt_front_bbox[3].max(y);
            } else if eid == side_id {
                gt_side_px += 1;
            }
        }
    }
    assert!(gt_front_px > 500, "front_box should cover significant pixels");
    assert!(gt_side_px > 100, "side_box should cover visible pixels");
    assert_eq!(front_e["pixel_count"].as_u64().unwrap(), gt_front_px);
    assert_eq!(side_e["pixel_count"].as_u64().unwrap(), gt_side_px);
    assert_eq!(front_e["bbox_px"], json!(gt_front_bbox));
    let expected_cov = (gt_front_px as f64 / (320.0 * 180.0)) * 100.0;
    assert!((front_e["coverage_pct"].as_f64().unwrap() - expected_cov).abs() < 1e-3);
}

#[test]
fn gpu_pick_returns_entity_world_pos_normal_and_material() {
    let mut session = open_gpu_session(320, 180);
    let (front_id, _side_id, _hidden_id) = build_ground_truth_box_scene(&mut session);

    // Pick center of screen (160, 90) -> must hit front face of front_box at z = +1.0, normal = (0, 0, 1)
    let hit = session
        .call(
            "pick",
            json!({ "x": 160, "y": 90, "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(hit["gpu"], json!(true));
    assert_eq!(hit["hit"], json!(true));
    assert_eq!(hit["entity_id"].as_u64(), Some(front_id));
    assert_eq!(hit["entity_name"], json!("front_box"));

    let wp = hit["world_position"].as_array().unwrap();
    let wx = wp[0].as_f64().unwrap();
    let wy = wp[1].as_f64().unwrap();
    let wz = wp[2].as_f64().unwrap();
    assert!(wx.abs() < 0.1, "expected wx near 0, got {wx}");
    assert!(wy.abs() < 0.1, "expected wy near 0, got {wy}");
    assert!((wz - 1.0).abs() < 0.05, "expected front face wz near 1.0, got {wz}");

    let wn = hit["world_normal"].as_array().unwrap();
    assert!(wn[2].as_f64().unwrap() > 0.99, "expected normal +Z toward camera, got {wn:?}");
    assert_eq!(hit["material"]["preset"], json!("gold_emit"));

    // Pick top-left corner (2, 2) -> sky miss
    let miss = session
        .call(
            "pick",
            json!({ "x": 2, "y": 2, "camera": "cam_front", "width": 320, "height": 180 }),
        )
        .unwrap();
    assert_eq!(miss["hit"], json!(false));
    assert!(miss["entity_id"].is_null());
}

#[test]
fn gpu_compare_image_ssim_heatmap_and_top_regions() {
    let out = TestOutGuard::new("compare_image");
    let mut session = open_gpu_session(320, 180);
    let (_front_id, side_id, _hidden_id) = build_ground_truth_box_scene(&mut session);

    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("a.png") }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("a2.png") }),
        )
        .unwrap();

    // Identical images -> SSIM == 1.0, MAE == 0.0
    let same = session
        .call(
            "compare_image",
            json!({
                "captured_path": out.rel("a.png"),
                "reference_path": out.rel("a2.png"),
                "heatmap_path": out.rel("diff_same.png")
            }),
        )
        .unwrap();
    assert!(same["ssim"].as_f64().unwrap() >= 0.9999);
    assert_eq!(same["mae"].as_f64().unwrap(), 0.0);

    // Move side_box to the left side of screen -> significant diff
    session
        .call(
            "native_scene_graph",
            json!({ "action": "set_transform", "id": side_id, "pos": [-3.2, 0.5, 0.0] }),
        )
        .unwrap();
    session
        .call(
            "capture_frame",
            json!({ "camera": "cam_front", "width": 320, "height": 180, "path": out.rel("b.png") }),
        )
        .unwrap();

    let diff = session
        .call(
            "compare_image",
            json!({
                "captured_path": out.rel("b.png"),
                "reference_path": out.rel("a.png"),
                "heatmap_path": out.rel("diff_moved.png"),
                "grid_cols": 8,
                "grid_rows": 8,
                "top_k": 5
            }),
        )
        .unwrap();
    assert!(diff["ssim"].as_f64().unwrap() < 0.995, "expected ssim drop, got {}", diff["ssim"]);
    assert!(diff["changed_pixel_pct"].as_f64().unwrap() > 0.5);
    assert!(out.abs("diff_moved.png").is_file());
    let top = diff["top_regions"].as_array().unwrap();
    assert_eq!(top.len(), 5);
    assert!(top[0]["mean_diff"].as_f64().unwrap() > 1.0);
}

#[test]
fn playtest_run_passes_real_scene_fails_when_broken_and_is_deterministic_10x() {
    let out = TestOutGuard::new("playtest_run");
    let mut session = open_gpu_session(160, 90);

    let pass_args = json!({
        "scene": "public/scenes/agent_demo.json",
        "ticks": 180,
        "dt": 1.0 / 60.0,
        "seed": 7,
        "inputs": [
            { "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }
        ],
        "assertions": [
            { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
            { "kind": "position_in_bounds", "entity": "player_start", "min": [-2.0, -0.5, -10.0], "max": [2.0, 2.0, -6.0] },
            { "kind": "health", "entity": "player_start", "op": "eq", "value": 100.0 },
            { "kind": "event_fired", "event": "goal_reached", "expected": true, "min_count": 1 },
            { "kind": "outcome", "expected": "won" }
        ],
        "record_path": out.rel("orb_rush_recording.json")
    });

    let first = session.call("playtest_run", pass_args.clone()).unwrap();
    assert_eq!(first["passed"], json!(true), "assertions={}", first["assertions"]);
    assert_eq!(first["outcome"], json!("won"));
    let h0 = first["world_hash"].as_str().unwrap().to_string();
    assert_eq!(h0.len(), 64);

    // Determinism: 10 runs -> 1 identical hash
    for i in 1..10 {
        let run = session.call("playtest_run", pass_args.clone()).unwrap();
        assert_eq!(
            run["world_hash"].as_str().unwrap(),
            h0,
            "run {i} produced different world_hash"
        );
    }

    // Broken #1: remove goal_orb from loaded scene -> must FAIL
    session.call("boot_playable", json!({ "goal": "orb rush" })).unwrap();
    let goal_eid = session
        .unified_bridge()
        .scene
        .entities
        .values()
        .find(|e| e.name.eq_ignore_ascii_case("goal_orb"))
        .map(|e| e.id.0)
        .expect("goal_orb in agent_demo");
    session
        .call("native_scene_graph", json!({ "action": "delete", "id": goal_eid }))
        .unwrap();
    let broken_no_goal = session
        .call(
            "playtest_run",
            json!({
                "scene": "current",
                "ticks": 180,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [
                    { "kind": "entity_exists", "entity": "goal_orb", "expected": true },
                    { "kind": "event_fired", "event": "goal_reached", "expected": true },
                    { "kind": "outcome", "expected": "won" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(broken_no_goal["passed"], json!(false));
    assert_eq!(broken_no_goal["outcome"], json!("playing"));

    // Broken #2: restore scene and block path with solid wall -> player collides & FAILS
    session.call("boot_playable", json!({ "goal": "orb rush" })).unwrap();
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "blocker_wall",
                "pos": [0.0, 0.5, 2.0],
                "scale": [6.0, 3.0, 1.0],
                "tags": ["wall", "solid"]
            }),
        )
        .unwrap();
    let broken_blocked = session
        .call(
            "playtest_run",
            json!({
                "scene": "current",
                "ticks": 180,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [
                    { "kind": "event_fired", "event": "goal_reached", "expected": true },
                    { "kind": "outcome", "expected": "won" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(broken_blocked["passed"], json!(false));
    assert_eq!(broken_blocked["outcome"], json!("playing"));
    assert!(broken_blocked["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == json!("collision") && e["entity"] == json!("blocker_wall")));
}

#[test]
fn playtest_replay_matches_and_detects_first_diverging_tick() {
    let out = TestOutGuard::new("playtest_replay");
    let mut session = open_gpu_session(160, 90);

    let rec_rel = out.rel("rec.json");
    let run = session
        .call(
            "playtest_run",
            json!({
                "scene": "public/scenes/agent_demo.json",
                "ticks": 180,
                "dt": 1.0 / 60.0,
                "seed": 11,
                "inputs": [{ "start_tick": 0, "end_tick": 180, "keys": ["KeyW"], "yaw_deg": 0.0 }],
                "assertions": [{ "kind": "outcome", "expected": "won" }],
                "record_path": rec_rel
            }),
        )
        .unwrap();
    assert_eq!(run["passed"], json!(true));

    // Exact match replay
    let ok_rep = session
        .call("playtest_replay", json!({ "recording_path": rec_rel }))
        .unwrap();
    assert_eq!(ok_rep["matched"], json!(true));
    assert!(ok_rep["diverged_tick"].is_null());
    assert_eq!(ok_rep["ticks_verified"], json!(180));

    // Tamper tick 15 hash -> reports diverged_tick == 15
    let mut tampered = run["recording"].clone();
    tampered["tick_hashes"][15] = json!("0".repeat(64));
    let div_rep = session
        .call("playtest_replay", json!({ "recording": tampered }))
        .unwrap();
    assert_eq!(div_rep["matched"], json!(false));
    assert_eq!(div_rep["diverged_tick"], json!(15));
}

#[test]
fn adversarial_errors_reject_malformed_huge_missing_and_path_escapes() {
    let mut session = open_gpu_session(160, 90);

    let cases: Vec<(&str, Value, &str)> = vec![
        ("capture_frame", json!({ "width": 0, "height": 180 }), "width"),
        ("capture_frame", json!({ "width": 99999, "height": 180 }), "width"),
        ("capture_frame", json!({ "bogus_field": 1 }), "bogus_field"),
        ("capture_frame", json!({ "camera": "nonexistent_cam" }), "camera"),
        ("capture_frame", json!({ "path": "../outside_project.png" }), "path"),
        ("capture_frame", json!({ "path": "C:\\Windows\\Temp\\outside.png" }), "path"),
        ("capture_buffers", json!({ "out_dir": "../../escape_dir" }), "out_dir"),
        ("pick", json!({ "x": 9999, "y": 10 }), "x"),
        ("pick", json!({ "x": -5, "y": 10 }), "x"),
        ("compare_image", json!({ "captured_path": "missing_a.png", "reference_path": "missing_b.png" }), "captured_path"),
        ("compare_image", json!({ "captured_path": "../evil.png", "reference_path": "public/scenes/agent_demo.json" }), "captured_path"),
        ("playtest_run", json!({ "scene": "does_not_exist_scene", "ticks": 10, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "scene"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 0, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "ticks"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 9999999, "assertions": [{"kind": "outcome", "expected": "playing"}] }), "ticks"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "record_path": "../escape_rec.json", "assertions": [{"kind": "outcome", "expected": "playing"}] }), "record_path"),
        ("playtest_run", json!({ "scene": "agent_demo", "ticks": 10, "assertions": [] }), "assertions"),
        ("playtest_replay", json!({}), "recording"),
        ("playtest_replay", json!({ "recording_path": "../escape_rec.json" }), "recording_path"),
    ];

    for (tool, args, expected_substr) in cases {
        let err = session
            .call(tool, args.clone())
            .expect_err(&format!("{tool} with {args} MUST fail"));
        assert!(
            err.to_ascii_lowercase().contains(&expected_substr.to_ascii_lowercase()),
            "{tool} error '{err}' should mention '{expected_substr}'"
        );
        assert!(
            err.contains("Example:"),
            "{tool} error '{err}' must include an actionable Example"
        );
    }

    // Confirm no file was created outside project root
    assert!(!Path::new("C:\\Windows\\Temp\\outside.png").exists());
}
