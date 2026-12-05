//! Integration tests for M3.2 Strict `schemars` MCP Schemas, validation rejection,
//! `aether://engine/schemas`, semantic spatial placement tools, dual-mode `playtest_critic`,
//! 5-mode multi-angle `capture_diagnostic` (with camera preservation), and ephemeral HTTP `127.0.0.1:0`.

use aether_host::{
    handle_mcp_message, mcp_tool_definitions, serve_http, AppConfig, McpDispatcher,
    NativeAgentSession,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

fn wait_for_http_ready(addr: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(mut sock) = TcpStream::connect_timeout(&addr, Duration::from_millis(100)) {
            let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
            let req = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
            if sock.write_all(req.as_bytes()).is_ok() {
                let mut raw = Vec::new();
                let res = sock.read_to_end(&mut raw);
                let ok_or_reset_with_data = res.is_ok()
                    || (res
                        .as_ref()
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
                        && !raw.is_empty());
                if ok_or_reset_with_data && String::from_utf8_lossy(&raw).contains("200 OK") {
                    return;
                }
            }
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("HTTP server on {addr} did not become ready within 5s");
}

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aether_m32_mcp_{tag}_{}_{}",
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
fn strict_mcp_schemas_cover_all_tools_and_reject_invalid_args() {
    let tools = mcp_tool_definitions();
    assert!(
        tools.len() >= 390,
        "expected >= 390 strict MCP tools (native + M3.2 + spatial + ToolRuntime), got {}",
        tools.len()
    );

    // Every tool name must be unique (including world_memory deduplication)
    let mut names = BTreeSet::new();
    for t in &tools {
        let name = t["name"].as_str().expect("tool name string");
        assert!(names.insert(name.to_string()), "duplicate tool '{name}'");
        assert!(t["description"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(t["inputSchema"].is_object());
    }

    // Core tools + M3.2 tools must have strict additionalProperties: false when properties are declared
    for required_tool in [
        "native_list_tools",
        "native_render_config",
        "native_scene_graph",
        "native_save_aether",
        "native_load_aether",
        "unified_undo",
        "unified_redo",
        "begin_tx",
        "commit",
        "rollback",
        "capture_diagnostic",
        "place_on_ground",
        "snap_against_wall",
        "fill_room_layout",
        "keep_walkable_clearance",
        "frame_camera_on_actor",
        "audit_overlaps",
        "playtest_critic",
        "boot_playable",
        "spawn",
        "set_transform",
    ] {
        let def = tools
            .iter()
            .find(|t| t["name"].as_str() == Some(required_tool))
            .unwrap_or_else(|| panic!("missing tool '{required_tool}'"));
        assert_eq!(
            def["inputSchema"]["additionalProperties"],
            json!(false),
            "tool '{required_tool}' schema must enforce additionalProperties: false"
        );
    }
    assert!(
        names.contains("world_memory"),
        "ToolRuntime world_memory tool must be exposed once"
    );

    // MCP resources/list must include 6 resources including aether://engine/schemas & aether://engine/narrative
    let mut session = open_gpu_session(160, 90);
    let (res_list, _) = handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/list", "params": {} }),
    )
    .unwrap();
    let resources = res_list["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 6);
    assert!(resources
        .iter()
        .any(|r| r["uri"].as_str() == Some("aether://engine/schemas")));
    assert!(resources
        .iter()
        .any(|r| r["uri"].as_str() == Some("aether://engine/narrative")));

    let (schemas_res, _) = handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": "aether://engine/schemas" } }),
    )
    .unwrap();
    let schemas_text = schemas_res["result"]["contents"][0]["text"].as_str().unwrap();
    let schemas_json: Value = serde_json::from_str(schemas_text).unwrap();
    assert!(schemas_json["tool_count"].as_u64().unwrap() >= 390);

    // Schema validator rejects unknown tools, unexpected fields, missing required fields, bad types, out-of-range numbers
    assert!(McpDispatcher::validate_args("no_such_tool_xyz", &json!({})).is_err());
    assert!(
        McpDispatcher::validate_args("begin_tx", &json!({ "label": "ok", "extra_typo": 123 })).is_err()
    );
    assert!(McpDispatcher::validate_args("commit", &json!({})).is_err());
    assert!(
        McpDispatcher::validate_args("native_render_frame", &json!({ "frames": 9999 })).is_err()
    );
    assert!(
        McpDispatcher::validate_args("native_render_config", &json!({ "tone_map": "bogus_tm" })).is_err()
    );

    // MCP tools/call returns isError: true when schema validation fails
    let (bad_mcp, _) = handle_mcp_message(
        &mut session,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "begin_tx", "arguments": { "bogus_key": true } }
        }),
    )
    .unwrap();
    assert_eq!(bad_mcp["result"]["isError"], true);
}

#[test]
fn semantic_spatial_placement_and_playtest_critic_operate_on_unified_scene() {
    let mut session = open_gpu_session(256, 144);

    // Build a grounded room in UnifiedScene: Floor + NorthWall + FloatingCrate + Blocker
    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "RoomFloor",
                "pos": [0.0, -0.25, 0.0],
                "scale": [16.0, 0.5, 16.0],
                "material_preset": "stone_moss",
                "tags": ["floor"]
            }),
        )
        .unwrap();
    let wall_res = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "NorthWall",
                "pos": [0.0, 1.5, -5.5],
                "scale": [12.0, 3.0, 0.5],
                "material_preset": "stone_moss",
                "tags": ["wall"]
            }),
        )
        .unwrap();
    let wall_id = wall_res["extra"]["spawned_id"].as_u64().unwrap();

    let crate_res = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "FloatingCrate",
                "pos": [0.0, 5.0, -2.0],
                "scale": [1.0, 1.0, 1.0],
                "material_preset": "gold_polished",
                "tags": ["prop"]
            }),
        )
        .unwrap();
    let crate_id = crate_res["extra"]["spawned_id"].as_u64().unwrap();

    // 1. place_on_ground via call_tool (schema-validated)
    let grounded = session
        .call_tool("place_on_ground", json!({ "entity_id": crate_id }))
        .unwrap();
    assert_eq!(grounded["ok"], true);
    assert_eq!(grounded["placed"], true);
    assert_eq!(grounded["hit"], true);
    let new_y = grounded["new_translation"][1].as_f64().unwrap();
    assert!(
        (new_y - 0.5).abs() < 0.15,
        "expected crate bottom at y=0 (center ~0.5), got y={new_y}"
    );

    // 2. snap_against_wall via E2E aliases (wall_id, dir)
    let snapped = session
        .call_tool(
            "snap_against_wall",
            json!({
                "entity_id": crate_id,
                "wall_id": wall_id,
                "dir": [0.0, 0.0, -1.0],
                "gap": 0.05
            }),
        )
        .unwrap();
    assert_eq!(snapped["ok"], true);
    assert_eq!(snapped["snapped"], true);

    // 3. fill_room_layout via E2E aliases (bounds_min, bounds_max, theme, count)
    let filled = session
        .call_tool(
            "fill_room_layout",
            json!({
                "bounds_min": [-6.0, 0.0, -5.0],
                "bounds_max": [6.0, 3.0, 5.0],
                "theme": "tavern",
                "count": 4
            }),
        )
        .unwrap();
    assert_eq!(filled["ok"], true);
    assert!(filled["placed_count"].as_u64().unwrap() >= 1);

    // Invalid fill_room_layout bounds rejected
    assert!(session
        .call_tool(
            "fill_room_layout",
            json!({
                "bounds_min": [2.0, 0.0, 2.0],
                "bounds_max": [1.0, 0.0, 1.0],
                "theme": "tavern",
                "count": 2
            }),
        )
        .is_err());

    // 4. keep_walkable_clearance with a blocking pillar in corridor
    let pillar_res = session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "BlockingPillar",
                "pos": [0.0, 0.75, 0.0],
                "scale": [1.5, 1.5, 1.5],
                "material_preset": "iron_forged"
            }),
        )
        .unwrap();
    let pillar_id = pillar_res["extra"]["spawned_id"].as_u64().unwrap();
    let cleared = session
        .call_tool(
            "keep_walkable_clearance",
            json!({
                "start": [-4.0, 0.0, 0.0],
                "end": [4.0, 0.0, 0.0],
                "min_width": 0.9,
                "movable_entity_ids": [pillar_id]
            }),
        )
        .unwrap();
    assert_eq!(cleared["ok"], true);
    assert_eq!(cleared["clear"], true);

    // 5. frame_camera_on_actor updates live camera
    let framed = session
        .call_tool("frame_camera_on_actor", json!({ "entity_id": crate_id }))
        .unwrap();
    assert_eq!(framed["ok"], true);
    assert!(framed["camera"]["eye"].is_array());

    // 6. audit_overlaps checks overlaps cleanly
    let audit = session.call_tool("audit_overlaps", json!({})).unwrap();
    assert!(audit.get("overlap_count").is_some());

    // 7. playtest_critic legacy + unified modes
    let legacy_pt = session
        .call_tool(
            "playtest_critic",
            json!({
                "failures": [
                    { "error": "entity 99 not found" },
                    { "message": "unknown mood: fog" }
                ]
            }),
        )
        .unwrap();
    assert_eq!(legacy_pt["ok"], true);
    assert_eq!(legacy_pt["matched"], 2);

    let unified_pt = session
        .call_tool(
            "playtest_critic",
            json!({
                "spawn_point": [-4.0, 0.0, 2.0],
                "goal_points": [[4.0, 0.0, 2.0]],
                "check_navmesh": true,
                "check_physics": true,
                "failures": []
            }),
        )
        .unwrap();
    assert_eq!(unified_pt["navmesh_checked"], true);
    assert_eq!(unified_pt["physics_checked"], true);
    assert_eq!(unified_pt["reachable"], true);
}

#[test]
fn diagnostic_capture_all_5_modes_multi_view_preserves_camera_and_http_ephemeral() {
    let dir = TempDirGuard::new("diag_http");
    let mut session = open_gpu_session(200, 120);
    session
        .call("boot_playable", json!({ "goal": "cyber shrine" }))
        .unwrap();

    // Record live camera before diagnostic captures
    let intro_before = session.call("native_engine_introspect", json!({})).unwrap();
    let cam_before = intro_before["camera"].clone();

    // Capture all 5 diagnostic modes
    let mut digests = BTreeSet::new();
    for mode in ["beauty", "albedo", "lighting_heatmap", "depth", "wireframe"] {
        let diag = session
            .call_tool(
                "capture_diagnostic",
                json!({
                    "mode": mode,
                    "width": 160,
                    "height": 96,
                    "views": [
                        { "label": "front", "eye": [0.0, 3.0, 8.0], "target": [0.0, 0.5, 0.0], "up": [0.0, 1.0, 0.0], "fovy_deg": 55.0 },
                        { "label": "iso", "eye": [6.0, 5.0, 6.0], "target": [0.0, 0.5, 0.0], "up": [0.0, 1.0, 0.0], "fovy_deg": 50.0 }
                    ],
                    "out_dir": dir.path().display().to_string()
                }),
            )
            .unwrap();
        assert_eq!(diag["ok"], true);
        assert_eq!(diag["view_count"], 2);
        let views = diag["views"].as_array().unwrap();
        assert_eq!(views.len(), 2);
        for v in views {
            assert_eq!(v["width"], 160);
            assert_eq!(v["height"], 96);
            assert!(v["png_bytes"].as_u64().unwrap() > 100);
            let p = Path::new(v["path"].as_str().unwrap());
            assert!(p.exists(), "diagnostic PNG missing at {}", p.display());
            let bytes = fs::read(p).unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        }
        digests.insert(views[0]["sha256"].as_str().unwrap().to_string());
    }
    assert!(
        digests.len() >= 3,
        "diagnostic modes must produce distinct GPU renders, got {} unique hashes",
        digests.len()
    );

    // Unknown named camera & width==0 must error without corrupting live camera
    assert!(session
        .call_tool("capture_diagnostic", json!({ "mode": "beauty", "camera": "NoSuchCam" }))
        .is_err());
    assert!(session
        .call_tool("capture_diagnostic", json!({ "mode": "beauty", "width": 0, "height": 64 }))
        .is_err());

    let intro_after = session.call("native_engine_introspect", json!({})).unwrap();
    assert_eq!(
        intro_after["camera"]["eye"], cam_before["eye"],
        "capture_diagnostic must preserve live camera eye"
    );
    assert_eq!(
        intro_after["camera"]["target"], cam_before["target"],
        "capture_diagnostic must preserve live camera target"
    );

    // Spin up ephemeral HTTP control server strictly on 127.0.0.1:0 (never :8088)
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let addr_str = addr.to_string();

    let server_handle = thread::spawn(move || serve_http(session, &addr_str));
    wait_for_http_ready(addr);

    let http_req = |method: &str, path: &str, body_bytes: &[u8]| -> (String, String) {
        let mut sock = TcpStream::connect(addr).expect("connect ephemeral http");
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        sock.write_all(req.as_bytes()).unwrap();
        if !body_bytes.is_empty() {
            sock.write_all(body_bytes).unwrap();
        }
        let _ = sock.flush();
        let mut raw = Vec::new();
        if let Err(e) = sock.read_to_end(&mut raw) {
            if e.kind() != std::io::ErrorKind::ConnectionReset || raw.is_empty() {
                panic!("read HTTP response ({method} {path}): {e}");
            }
        }
        let resp = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        (head.to_string(), body.to_string())
    };

    // Valid call via HTTP POST /aether/call
    let (h1, b1) = http_req(
        "POST",
        "/aether/call",
        br#"{"tool":"begin_tx","args":{"label":"http_tx"}}"#,
    );
    assert!(h1.contains("200 OK"), "unexpected HTTP status: {h1}");
    let v1: Value = serde_json::from_str(&b1).unwrap();
    assert_eq!(v1["ok"], true);
    let tx_id = v1["result"]["tx_id"].as_u64().unwrap();

    // Invalid schema call via HTTP POST /aether/call rejected with 400 Bad Request
    let (h2, b2) = http_req(
        "POST",
        "/aether/call",
        br#"{"tool":"begin_tx","args":{"unexpected_arg":true}}"#,
    );
    assert!(h2.contains("400 Bad Request"), "expected 400 Bad Request, got: {h2}");
    let v2: Value = serde_json::from_str(&b2).unwrap();
    assert_eq!(v2["ok"], false);

    // Oversized Content-Length (> 16 MiB) rejected with 413 Payload Too Large
    {
        let mut sock = TcpStream::connect(addr).unwrap();
        let oversized = format!(
            "POST /aether/call HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            17 * 1024 * 1024
        );
        sock.write_all(oversized.as_bytes()).unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).unwrap();
        assert!(resp.contains("413 Payload Too Large"), "expected 413, got: {resp}");
    }

    // Commit and shutdown cleanly
    let commit_body = format!(r#"{{"tool":"commit","args":{{"tx_id":{tx_id}}}}}"#);
    let (h3, _) = http_req("POST", "/aether/call", commit_body.as_bytes());
    assert!(h3.contains("200 OK"));

    let (h4, _) = http_req("POST", "/aether/call", br#"{"tool":"shutdown","args":{}}"#);
    assert!(h4.contains("200 OK"));
    let _ = server_handle.join().unwrap();
}

#[test]
fn session_call_enforces_schema_validation_and_runtime_placement_updates_gpu_pixels() {
    let mut session = open_gpu_session(200, 120);

    // 1. session.call() must enforce McpDispatcher schema validation
    assert!(
        session
            .call("begin_tx", json!({ "bogus_field": 123 }))
            .is_err(),
        "NativeAgentSession::call() must reject invalid schema fields"
    );

    // 2. Spawn a runtime entity plus a ground floor via native_scene_graph. Runtime ids
    //    follow the one shared scene, so the spawned orb never reuses the World root's id 1.
    let rt_orb = session
        .call("spawn", json!({ "kind": "orb", "x": 0.0, "y": 3.5, "z": 0.0, "scale": 1.0 }))
        .unwrap();
    let orb_id = rt_orb["id"].as_i64().expect("spawned orb id");
    assert_ne!(orb_id, 1, "spawned entity must not share the World root's id");

    session
        .call(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "GroundSlab",
                "pos": [0.0, -0.25, 0.0],
                "scale": [16.0, 0.5, 16.0],
                "material_preset": "stone_moss",
                "tags": ["floor"]
            }),
        )
        .unwrap();
    session
        .call(
            "native_render_config",
            json!({ "camera": { "eye": [0.0, 2.2, 7.0], "target": [0.0, 1.5, 0.0] } }),
        )
        .unwrap();

    let cap_before = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();

    // place_on_ground must resolve to the spawned runtime orb, not the World root.
    let placed = session
        .call("place_on_ground", json!({ "entity_id": orb_id }))
        .unwrap();
    assert_eq!(placed["ok"], true);
    assert_eq!(placed["placed"], true);
    assert_ne!(placed["entity_id"], 1, "must resolve to spawned entity, not World root");
    let new_y = placed["new_translation"][1].as_f64().unwrap();
    assert!(
        (new_y - 0.5).abs() < 0.15,
        "expected dropped runtime orb center ~0.5, got {new_y}"
    );

    let cap_after = session.call("native_capture_png", json!({ "frames": 1 })).unwrap();
    assert_ne!(
        cap_before["sha256"], cap_after["sha256"],
        "place_on_ground on runtime entity must update GPU rendered pixels"
    );

    // Schema alias fields (search_radius, name, position/look_at/fov_deg) must pass strict validation
    let diag = session
        .call(
            "capture_diagnostic",
            json!({
                "mode": "beauty",
                "width": 128,
                "height": 72,
                "views": [{
                    "label": "alias_cam",
                    "position": [0.0, 2.0, 6.0],
                    "look_at": [0.0, 0.5, 0.0],
                    "fov_deg": 50.0
                }]
            }),
        )
        .unwrap();
    assert_eq!(diag["ok"], true);
}

#[test]
fn m4_schema_parity_accepts_goal_variants_2d_move_and_runtime_fallbacks() {
    assert!(McpDispatcher::validate_args(
        "playtest_critic",
        &json!({ "goal": [18.0, 0.5, 0.0], "check_navmesh": true })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "playtest_critic",
        &json!({ "goal": "verify_quest_progression", "crouch_height": 1.1, "check_nav_carving": true })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "playtest_critic",
        &json!({
            "image_path": "frame.png",
            "check_visual": true,
            "provider": "local_ollama",
            "model": "qwen2.5vl:7b",
            "fallback_provider": "openai_codex"
        })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "playtest_critic",
        &json!({ "goal": [1.0, 2.0] })
    )
    .is_err());

    assert!(McpDispatcher::validate_args(
        "native_character_ai",
        &json!({ "desired_move": [1.0, 0.0], "dt": 0.016 })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "native_character_ai",
        &json!({ "desired_move": [1.0, 0.0, 0.5] })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "native_character_ai",
        &json!({ "desired_move": [1.0] })
    )
    .is_err());

    assert!(McpDispatcher::validate_args(
        "native_ai_accounts",
        &json!({ "action": "purge_all" })
    )
    .is_ok());
    assert!(McpDispatcher::validate_args(
        "native_ui_hud",
        &json!({ "colorblind_mode": "ultraviolet_bogus" })
    )
    .is_ok());

    let mut session = open_gpu_session(160, 90);
    let acct_err = session
        .call("native_ai_accounts", json!({ "action": "purge_all" }))
        .unwrap_err();
    assert!(
        acct_err.to_ascii_lowercase().contains("unknown native_ai_accounts action"),
        "unexpected error: {acct_err}"
    );
    let hud_res = session
        .call("native_ui_hud", json!({ "colorblind_mode": "ultraviolet_bogus" }))
        .unwrap();
    assert_eq!(hud_res["colorblind_mode"], "None");
    let char_res = session
        .call("native_character_ai", json!({ "desired_move": [1.0, 0.0], "dt": 0.016, "speed": 4.5 }))
        .unwrap();
    assert_eq!(char_res["ok"], true);
    assert_eq!(char_res["controller_grounded"], true);

    // boot_playable clean scene audit must pass with zero Runtime_Implicit_Floor overlaps
    session.call("boot_playable", json!({ "goal": "clean nav physics audit" })).unwrap();
    session.call("rebuild_nav", json!({})).unwrap();
    let clean_audit = session
        .call("playtest_critic", json!({ "check_navmesh": true, "check_physics": true, "failures": [] }))
        .unwrap();
    assert_eq!(clean_audit["ok"], true, "clean audit failed: {clean_audit}");
    assert_eq!(clean_audit["issues"], json!([]), "unexpected issues: {clean_audit}");
}

#[test]
fn m4_http_profiler_and_nonblocking_ws_viewport_streaming() {
    use aether_host::ws_viewport::{
        compute_websocket_accept, encode_close_payload, read_ws_frame, MAX_CLIENT_WS_PAYLOAD,
        OPCODE_BINARY, OPCODE_CLOSE, OPCODE_PING, OPCODE_PONG, OPCODE_TEXT,
    };
    use std::io::BufReader;

    let mut session = open_gpu_session(192, 108);
    session.call("boot_playable", json!({ "goal": "ws_profiler_e2e" })).unwrap();

    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let addr_str = addr.to_string();
    let server_handle = thread::spawn(move || serve_http(session, &addr_str));
    wait_for_http_ready(addr);

    let http_req = |method: &str, path: &str, body_bytes: &[u8]| -> (String, String) {
        let mut sock = TcpStream::connect(addr).expect("connect ephemeral http");
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        sock.write_all(req.as_bytes()).unwrap();
        if !body_bytes.is_empty() {
            sock.write_all(body_bytes).unwrap();
        }
        let _ = sock.flush();
        let mut raw = Vec::new();
        if let Err(e) = sock.read_to_end(&mut raw) {
            if e.kind() != std::io::ErrorKind::ConnectionReset || raw.is_empty() {
                panic!("read HTTP response ({method} {path}): {e}");
            }
        }
        let resp = String::from_utf8_lossy(&raw).into_owned();
        let (head, body) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        (head.to_string(), body.to_string())
    };

    // 1. P12 GET /api/profiler/frame, POST 405, bad params, 404 traversal
    let (h_prof1, b_prof1) = http_req("GET", "/api/profiler/frame", b"");
    assert!(h_prof1.contains("200 OK"), "{h_prof1}");
    let prof1: Value = serde_json::from_str(&b_prof1).unwrap();
    assert_eq!(prof1["ok"], true);
    let idx1 = prof1["frame_index"].as_u64().unwrap();

    let (h_rf, _) = http_req(
        "POST",
        "/aether/call",
        br#"{"tool":"native_render_frame","args":{"frames":3}}"#,
    );
    assert!(h_rf.contains("200 OK"), "{h_rf}");

    let (h_prof2, b_prof2) = http_req("GET", "/api/profiler/frame", b"");
    assert!(h_prof2.contains("200 OK"), "{h_prof2}");
    let prof2: Value = serde_json::from_str(&b_prof2).unwrap();
    let idx2 = prof2["frame_index"].as_u64().unwrap();
    assert!(idx2 > idx1, "frame_index must advance: {idx1} -> {idx2}");
    assert!(prof2["root"]["children"].is_array());
    assert!(!prof2["scopes"].as_array().unwrap().is_empty());

    let (h_post_prof, _) = http_req("POST", "/api/profiler/frame", b"{}");
    assert!(h_post_prof.contains("405 Method Not Allowed"), "{h_post_prof}");

    let (h_badq, b_badq) = http_req("GET", "/api/profiler/frame?frame=not_an_int&depth=-5", b"");
    assert!(h_badq.contains("200 OK"), "{h_badq}");
    let badq: Value = serde_json::from_str(&b_badq).unwrap();
    assert_eq!(badq["ok"], true);

    let (h_trav, _) = http_req("GET", "/api/profiler/frame/../../etc/passwd", b"");
    assert!(h_trav.contains("404 Not Found"), "{h_trav}");

    // 2. P14 plain GET /ws/viewport rejected with 426
    let (h_plain_ws, _) = http_req("GET", "/ws/viewport", b"");
    assert!(h_plain_ws.contains("426 Upgrade Required"), "{h_plain_ws}");

    // 3. P14 RFC 6455 handshake + binary JPEG push + non-blocking concurrent HTTP camera orbit + ping/pong + close
    let mut ws_sock = TcpStream::connect(addr).unwrap();
    ws_sock.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let upgrade_req = format!(
        "GET /ws/viewport HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    ws_sock.write_all(upgrade_req.as_bytes()).unwrap();
    let mut ws_reader = BufReader::new(ws_sock.try_clone().unwrap());
    let mut status_and_headers = String::new();
    loop {
        use std::io::BufRead;
        let mut line = String::new();
        ws_reader.read_line(&mut line).unwrap();
        status_and_headers.push_str(&line);
        if line == "\r\n" || line.is_empty() {
            break;
        }
    }
    assert!(status_and_headers.contains("101 Switching Protocols"), "{status_and_headers}");
    assert!(status_and_headers.contains(&compute_websocket_accept(key)), "{status_and_headers}");

    let frame1 = read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD)
        .unwrap()
        .unwrap();
    assert_eq!(frame1.opcode, OPCODE_BINARY);
    assert!(frame1.payload.starts_with(&[0xFF, 0xD8]));

    // Send concurrent HTTP camera orbit + render while WS connection remains open
    let (h_cam, _) = http_req(
        "POST",
        "/aether/call",
        br#"{"tool":"native_fly_camera","args":{"orbit_yaw":0.95,"orbit_pitch":0.25}}"#,
    );
    assert!(h_cam.contains("200 OK"), "{h_cam}");

    let mut frame2 = read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD)
        .unwrap()
        .unwrap();
    for _ in 0..4 {
        if frame2.opcode == OPCODE_BINARY && frame2.payload != frame1.payload {
            break;
        }
        frame2 = read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
    }
    assert_ne!(frame2.payload, frame1.payload, "WS frame must update after camera orbit");

    // Send masked Ping + invalid text JSON (must not crash) + Close(1000)
    let send_masked = |sock: &mut TcpStream, opcode: u8, payload: &[u8]| {
        let mut out = vec![0x80 | (opcode & 0x0F)];
        let len = payload.len();
        if len < 126 {
            out.push(0x80 | (len as u8));
        } else {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        let mask = [0x11, 0x22, 0x33, 0x44];
        out.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            out.push(b ^ mask[i % 4]);
        }
        sock.write_all(&out).unwrap();
    };

    send_masked(&mut ws_sock, OPCODE_TEXT, b"{not-valid-ws-json!!!");
    send_masked(&mut ws_sock, OPCODE_PING, b"ping-m4");
    let mut got_pong = false;
    for _ in 0..8 {
        let f = read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD)
            .unwrap()
            .unwrap();
        if f.opcode == OPCODE_PONG && f.payload == b"ping-m4" {
            got_pong = true;
            break;
        }
    }
    assert!(got_pong, "expected WebSocket Pong response");

    send_masked(&mut ws_sock, OPCODE_CLOSE, &encode_close_payload(1000, "done"));
    let mut got_close = false;
    for _ in 0..8 {
        match read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD).unwrap() {
            Some(f) if f.opcode == OPCODE_CLOSE => {
                got_close = true;
                break;
            }
            Some(_) => continue,
            None => {
                got_close = true;
                break;
            }
        }
    }
    assert!(got_close, "expected clean WebSocket close");
    drop(ws_sock);

    let (h_shut, _) = http_req("POST", "/aether/call", br#"{"tool":"shutdown","args":{}}"#);
    assert!(h_shut.contains("200 OK"), "{h_shut}");
    let _ = server_handle.join().unwrap();
}

#[test]
fn m4_ws_viewport_rejects_oversized_and_fragmented_control_frames_with_1002_t5() {
    use aether_host::ws_viewport::{
        compute_websocket_accept, read_ws_frame, MAX_CLIENT_WS_PAYLOAD, OPCODE_CLOSE, OPCODE_PING,
    };
    use std::io::{BufRead, BufReader};

    let mut session = open_gpu_session(192, 108);
    session.call("boot_playable", json!({ "goal": "ws_ctrl_frame_t5" })).unwrap();

    let probe = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = probe.local_addr().unwrap();
    drop(probe);
    let addr_str = addr.to_string();
    let server_handle = thread::spawn(move || serve_http(session, &addr_str));
    wait_for_http_ready(addr);

    let send_raw_masked = |sock: &mut TcpStream, fin: bool, opcode: u8, payload: &[u8]| {
        let mut out = vec![(if fin { 0x80 } else { 0x00 }) | (opcode & 0x0F)];
        let len = payload.len();
        if len < 126 {
            out.push(0x80 | (len as u8));
        } else {
            out.push(0x80 | 126);
            out.extend_from_slice(&(len as u16).to_be_bytes());
        }
        let mask = [0x11, 0x22, 0x33, 0x44];
        out.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            out.push(b ^ mask[i % 4]);
        }
        sock.write_all(&out).unwrap();
    };

    for (label, fin, payload) in [
        ("130B_ping", true, vec![b'P'; 130]),
        ("fragmented_ping", false, b"frag".to_vec()),
    ] {
        let mut ws_sock = TcpStream::connect(addr).unwrap();
        ws_sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let ws_key = "dGhlIHNhbXBsZSBub25jZQ==";
        let upgrade_req = format!(
            "GET /ws/viewport HTTP/1.1\r\n\
             Host: {addr}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: {ws_key}\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        ws_sock.write_all(upgrade_req.as_bytes()).unwrap();
        let mut ws_reader = BufReader::new(ws_sock.try_clone().unwrap());
        let mut status_line = String::new();
        ws_reader.read_line(&mut status_line).unwrap();
        assert!(status_line.contains("101"), "{label}: {status_line}");
        let mut accept_hdr = None;
        loop {
            let mut line = String::new();
            ws_reader.read_line(&mut line).unwrap();
            if line == "\r\n" || line.is_empty() {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("sec-websocket-accept") {
                    accept_hdr = Some(v.trim().to_string());
                }
            }
        }
        assert_eq!(accept_hdr.as_deref(), Some(compute_websocket_accept(ws_key).as_str()));

        send_raw_masked(&mut ws_sock, fin, OPCODE_PING, &payload);
        let mut got_1002 = false;
        for _ in 0..8 {
            match read_ws_frame(&mut ws_reader, MAX_CLIENT_WS_PAYLOAD) {
                Ok(Some(f)) if f.opcode == OPCODE_CLOSE => {
                    assert!(f.payload.len() >= 2, "{label}: empty close payload");
                    let code = u16::from_be_bytes([f.payload[0], f.payload[1]]);
                    assert_eq!(code, 1002, "{label}: expected close 1002, got {code}");
                    got_1002 = true;
                    break;
                }
                Ok(Some(f)) => {
                    assert_ne!(
                        f.opcode,
                        aether_host::ws_viewport::OPCODE_PONG,
                        "{label}: server must never echo invalid control frame as PONG"
                    );
                }
                Ok(None) | Err(_) => break,
            }
        }
        assert!(got_1002, "{label}: expected WebSocket Close 1002");
    }

    let mut shut_sock = TcpStream::connect(addr).unwrap();
    let body = br#"{"tool":"shutdown","args":{}}"#;
    let req = format!(
        "POST /aether/call HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    shut_sock.write_all(req.as_bytes()).unwrap();
    shut_sock.write_all(body).unwrap();
    let mut shut_resp = String::new();
    let _ = shut_sock.read_to_string(&mut shut_resp);
    assert!(shut_resp.contains("200 OK"), "{shut_resp}");
    let _ = server_handle.join().unwrap();
}

#[test]
fn m4_vlm_playtest_critic_mock_http_and_fallback() {
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    let tmp = TempDirGuard::new("vlm_critic");
    let vault = tmp.path().join("ai_accounts.json");
    let cache = tmp.path().join("ai_cache");
    let png_path = tmp.path().join("vlm_frame.png");
    let bad_png = tmp.path().join("corrupt.png");
    fs::write(&bad_png, b"NOT_A_PNG").unwrap();

    let stop = Arc::new(AtomicBool::new(false));
    let ollama_hits = Arc::new(AtomicUsize::new(0));
    let openai_hits = Arc::new(AtomicUsize::new(0));
    let fail_ollama = Arc::new(AtomicBool::new(false));

    let srv_listener = TcpListener::bind("127.0.0.1:0").unwrap();
    srv_listener.set_nonblocking(true).unwrap();
    let srv_addr = srv_listener.local_addr().unwrap();

    let stop_c = Arc::clone(&stop);
    let ollama_c = Arc::clone(&ollama_hits);
    let openai_c = Arc::clone(&openai_hits);
    let fail_c = Arc::clone(&fail_ollama);
    let mock_handle = thread::spawn(move || {
        while !stop_c.load(Ordering::Acquire) {
            match srv_listener.accept() {
                Ok((mut sock, _)) => {
                    let _ = sock.set_nonblocking(false);
                    let mut reader = BufReader::new(sock.try_clone().unwrap());
                    let mut req_line = String::new();
                    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
                        continue;
                    }
                    let path = req_line.split_whitespace().nth(1).unwrap_or("/");
                    let mut clen = 0usize;
                    loop {
                        let mut hdr = String::new();
                        if reader.read_line(&mut hdr).unwrap_or(0) == 0
                            || hdr == "\r\n"
                            || hdr == "\n"
                        {
                            break;
                        }
                        if let Some((k, v)) = hdr.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                clen = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = vec![0u8; clen];
                    if clen > 0 {
                        let _ = reader.read_exact(&mut body);
                    }
                    let (status, resp_body) = if path.starts_with("/ollama") {
                        ollama_c.fetch_add(1, Ordering::AcqRel);
                        if fail_c.load(Ordering::Acquire) {
                            ("503 Service Unavailable", json!({"error": "busy"}).to_string())
                        } else {
                            (
                                "200 OK",
                                json!({
                                    "choices": [{
                                        "message": {
                                            "content": "{\"passed\": true, \"visual_issues\": [], \"summary\": \"Frame looks crisp and legible.\"}"
                                        }
                                    }]
                                })
                                .to_string(),
                            )
                        }
                    } else if path.starts_with("/openai") {
                        openai_c.fetch_add(1, Ordering::AcqRel);
                        (
                            "200 OK",
                            json!({
                                "choices": [{
                                    "message": {
                                        "content": "{\"passed\": true, \"visual_issues\": [], \"summary\": \"Fallback VLM inspection passed.\"}"
                                    }
                                }]
                            })
                            .to_string(),
                        )
                    } else {
                        ("404 Not Found", json!({"error": "unknown"}).to_string())
                    };
                    let hdr = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = sock.write_all(hdr.as_bytes());
                    let _ = sock.write_all(resp_body.as_bytes());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let mut session = open_gpu_session(320, 180);
    session.set_ai_hub_paths(vault, cache, true);
    session
        .call(
            "native_ai_accounts",
            json!({
                "action": "sign_in",
                "provider": "local_ollama",
                "api_key": "",
                "model": "qwen2.5vl:7b",
                "endpoint": format!("http://{srv_addr}/ollama/v1")
            }),
        )
        .unwrap();
    session
        .call(
            "native_ai_accounts",
            json!({
                "action": "sign_in",
                "provider": "openai_codex",
                "api_key": "test-openai-key",
                "endpoint": format!("http://{srv_addr}/openai/v1")
            }),
        )
        .unwrap();
    session.call("boot_playable", json!({ "goal": "vlm_test" })).unwrap();
    session
        .call("native_capture_png", json!({ "frames": 1, "path": png_path.to_string_lossy() }))
        .unwrap();

    // 1. Primary VLM passes
    let ok_res = session
        .call(
            "playtest_critic",
            json!({
                "provider": "local_ollama",
                "model": "qwen2.5vl:7b",
                "image_path": png_path.to_string_lossy(),
                "check_visual": true
            }),
        )
        .unwrap();
    assert_eq!(ok_res["ok"], true);
    assert_eq!(ok_res["provider_used"], "local_ollama");
    assert!(ollama_hits.load(Ordering::Acquire) >= 1);

    // 2. Missing and corrupt image rejected cleanly
    assert!(session
        .call(
            "playtest_critic",
            json!({ "image_path": tmp.path().join("missing.png").to_string_lossy(), "check_visual": true })
        )
        .is_err());
    assert!(session
        .call(
            "playtest_critic",
            json!({ "image_path": bad_png.to_string_lossy(), "check_visual": true })
        )
        .is_err());

    // 3. 503 fallback to openai_codex
    fail_ollama.store(true, Ordering::Release);
    let fb_res = session
        .call(
            "playtest_critic",
            json!({
                "provider": "local_ollama",
                "fallback_provider": "openai_codex",
                "image_path": png_path.to_string_lossy(),
                "check_visual": true
            }),
        )
        .unwrap();
    assert_eq!(fb_res["ok"], true);
    assert_eq!(fb_res["fallback_used"], true);
    assert_eq!(fb_res["provider_used"], "openai_codex");
    assert!(openai_hits.load(Ordering::Acquire) >= 1);

    stop.store(true, Ordering::Release);
    let _ = mock_handle.join();
}
