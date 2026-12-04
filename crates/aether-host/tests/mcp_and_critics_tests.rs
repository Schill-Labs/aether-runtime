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
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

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
        tools.len() >= 550,
        "expected >= 550 strict MCP tools (native + M3.2 + spatial + ToolRuntime), got {}",
        tools.len()
    );

    // Every tool name must be unique (including smoke_latch deduplication)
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
        names.contains("smoke_latch"),
        "ToolRuntime smoke_latch tool must be exposed once"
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
    assert!(schemas_json["tool_count"].as_u64().unwrap() >= 550);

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
    thread::sleep(Duration::from_millis(80));

    let http_req = |method: &str, path: &str, body_bytes: &[u8]| -> (String, String) {
        let mut sock = TcpStream::connect(addr).expect("connect ephemeral http");
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        sock.write_all(req.as_bytes()).unwrap();
        sock.write_all(body_bytes).unwrap();
        let mut resp = String::new();
        sock.read_to_string(&mut resp).unwrap();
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
fn session_call_enforces_schema_validation_and_runtime_id_1_placement_updates_gpu_pixels() {
    let mut session = open_gpu_session(200, 120);

    // 1. session.call() must enforce McpDispatcher schema validation
    assert!(
        session
            .call("begin_tx", json!({ "bogus_field": 123 }))
            .is_err(),
        "NativeAgentSession::call() must reject invalid schema fields"
    );

    // 2. Spawn runtime entity first so its ToolRuntime ID is 1 (matching root EntityId(1)),
    //    plus a ground floor via native_scene_graph.
    let rt_orb = session
        .call("spawn", json!({ "kind": "orb", "x": 0.0, "y": 3.5, "z": 0.0, "scale": 1.0 }))
        .unwrap();
    assert_eq!(rt_orb["id"], 1);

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

    // place_on_ground { entity_id: 1 } must resolve to runtime entity 1 (NOT World root EntityId(1))!
    let placed = session
        .call("place_on_ground", json!({ "entity_id": 1 }))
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
