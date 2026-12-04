use aether_core::world_doc::{MeshRef, UnifiedScene};
use aether_host::{handle_mcp_message, AppConfig, NativeAgentSession};
use aether_host::editor::EditorState;
use aether_render::{
    decode_bc6h_ufloat, find_windows_dxc_exe, ApakReader, PlatformTarget, ShaderBytecodeKind,
    TerrainSystem,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aether_m41_{tag}_{}_{}",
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

fn host_exe() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_aether-host"))
}

fn player_exe() -> PathBuf {
    if let Ok(p) = std::env::var("CARGO_BIN_EXE_aether-player") {
        let pb = PathBuf::from(p);
        if pb.is_file() {
            return pb;
        }
    }
    let bin_name = if cfg!(windows) {
        "aether-player.exe"
    } else {
        "aether-player"
    };
    let sibling = host_exe().with_file_name(bin_name);
    if sibling.is_file() {
        return sibling;
    }
    let mut cmd = Command::new("cargo");
    cmd.args(["build", "--locked", "--offline", "-p", "aether-player"]);
    if !cfg!(debug_assertions) {
        cmd.arg("--release");
    }
    let status = cmd
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .status()
        .expect("invoke cargo build for aether-player");
    assert!(status.success(), "cargo build -p aether-player failed");
    assert!(
        sibling.is_file(),
        "expected player binary at {}",
        sibling.display()
    );
    sibling
}

fn parse_hex_32(hex: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (idx, chunk) in hex.as_bytes().as_chunks::<2>().0.iter().enumerate() {
        let s = std::str::from_utf8(chunk).unwrap();
        out[idx] = u8::from_str_radix(s, 16).unwrap();
    }
    out
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn editor_cook_real_encrypted_apak_and_run_game_bat() {
    let tmp = TempDirGuard::new("cook_real");
    let title_key_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let key_bytes = parse_hex_32(title_key_hex);

    // 1. Legacy v1 5-entry compatibility when unencrypted + root-only scene.
    {
        let v1_dir = tmp.path().join("v1_baseline");
        let mut ed_v1 = EditorState::new();
        let res_v1 = ed_v1
            .handle_cook_and_package(
                &json!({
                    "output_dir": v1_dir.to_string_lossy(),
                    "texture_dim": 32,
                    "target": "pc_dx12_ultra",
                }),
                json!({ "world_scene": { "entities": [] } }),
                PlatformTarget::PcDx12Ultra,
            )
            .expect("v1 baseline cook");
        assert_eq!(res_v1["ok"], true);
        assert_eq!(res_v1["encrypted"], false);
        assert_eq!(res_v1["apak_version"], 1);
        assert_eq!(res_v1["apak_entries"], 5);
        let bat_v1 = fs::read_to_string(v1_dir.join("run_game.bat")).unwrap();
        assert!(bat_v1.contains("aether-player.exe --pak game.apak"));
        assert!(!bat_v1.contains("--key-env"));
    }

    // 2. Real encrypted v2 cook with entities + terrain + UnifiedScene + shader bundle + BC7/BC6H.
    let enc_dir = tmp.path().join("v2_encrypted");
    let mut ed = EditorState::new();
    ed.spawn_scene_node(
        "ObsidianMonolith",
        None,
        [2.0, 1.0, -3.0],
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        "metal_dark",
        vec![],
    );
    ed.spawn_scene_node(
        "RadiantOrb",
        None,
        [-1.5, 2.0, 1.0],
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        "gold_emit",
        vec![],
    );
    ed.terrain = Some(TerrainSystem::generate_mountain_valley(8, 8, 7));

    let res = ed
        .handle_cook_and_package(
            &json!({
                "output_dir": enc_dir.to_string_lossy(),
                "texture_dim": 32,
                "target": "pc_dx12_ultra",
                "encrypt": true,
                "title_key": title_key_hex,
            }),
            json!({ "world_scene": { "entities": [] } }),
            PlatformTarget::PcDx12Ultra,
        )
        .expect("encrypted v2 cook");

    assert_eq!(res["ok"], true);
    assert_eq!(res["verified"], true);
    assert_eq!(res["encrypted"], true);
    assert_eq!(res["apak_version"], 2);
    assert!(res["bc7_texture_count"].as_u64().unwrap() >= 3);
    assert_eq!(res["bc6h_texture_count"], 1);
    assert!(res["mesh_count"].as_u64().unwrap() >= 2);
    assert!(res["shader_entries"].as_u64().unwrap() >= 2);

    let apak_path = enc_dir.join("game.apak");
    let disk_bytes = fs::read(&apak_path).expect("read game.apak");
    assert!(
        ApakReader::open(&disk_bytes).is_err(),
        "v2 encrypted archive must reject unencrypted open()"
    );
    assert!(!find_bytes(&disk_bytes, &key_bytes));
    assert!(!find_bytes(&disk_bytes, title_key_hex.as_bytes()));
    assert!(!find_bytes(&disk_bytes, b"scene.aether"));
    assert!(!find_bytes(&disk_bytes, b"project.aether.json"));
    assert!(!find_bytes(&disk_bytes, b"ObsidianMonolith"));

    let reader = ApakReader::open_encrypted(&disk_bytes, &key_bytes).expect("open_encrypted");
    reader.verify_all().expect("verify_all encrypted");
    assert!(reader.is_encrypted());

    let aether_bytes = reader.get("scene.aether").unwrap().expect("scene.aether");
    let parsed_scene =
        UnifiedScene::from_aether_text(std::str::from_utf8(aether_bytes).unwrap()).unwrap();
    assert!(parsed_scene
        .entities
        .values()
        .any(|e| e.name == "ObsidianMonolith"));
    assert!(parsed_scene
        .entities
        .values()
        .any(|e| e.name == "RadiantOrb"));

    let meshes_bytes = reader
        .get("meshes/scene_meshes.json")
        .unwrap()
        .expect("meshes/scene_meshes.json");
    let meshes_val: Value = serde_json::from_slice(meshes_bytes).unwrap();
    let mesh_arr = meshes_val.as_array().unwrap();
    assert!(mesh_arr
        .iter()
        .any(|m| m["name"] == "terrain:heightfield"));

    let bc6h_bytes = reader
        .get("textures/env_sky.bc6h")
        .unwrap()
        .expect("textures/env_sky.bc6h");
    let decoded_hdr = decode_bc6h_ufloat(16, 8, bc6h_bytes);
    assert_eq!(decoded_hdr.len(), 16 * 8 * 3);
    assert!(decoded_hdr.iter().all(|v| v.is_finite() && *v >= 0.0));

    let bundle = reader
        .read_shader_bundle()
        .unwrap()
        .expect("precompiled shader bundle");
    assert!(bundle.get("StandardPbr", ShaderBytecodeKind::Wgsl).is_some());
    assert!(bundle.get("StandardPbr", ShaderBytecodeKind::SpirV).is_some());
    if find_windows_dxc_exe().is_some() {
        assert!(bundle.get("StandardPbr", ShaderBytecodeKind::Dxil).is_some());
    }

    for sidecar in [
        "aether_manifest.json",
        "platform_config.json",
        "run_game.bat",
        "run_game.sh",
    ] {
        let text = fs::read_to_string(enc_dir.join(sidecar)).unwrap();
        assert!(
            !text.contains(title_key_hex),
            "raw key leaked into {sidecar}"
        );
    }

    let bat = fs::read_to_string(enc_dir.join("run_game.bat")).unwrap();
    assert!(bat.contains("aether-player.exe --pak game.apak --key-env AETHER_PAK_KEY"));
    let sh = fs::read_to_string(enc_dir.join("run_game.sh")).unwrap();
    assert!(sh.contains("aether-player --pak game.apak --key-env AETHER_PAK_KEY"));

    // 3. Direct typed helper cook_unified_encrypted_package
    let typed_dir = tmp.path().join("typed_cook");
    let mut typed_scene = UnifiedScene::new("TypedWorld");
    let eid = typed_scene.spawn("TypedCrystal");
    if let Some(ent) = typed_scene.entities.get_mut(&eid) {
        ent.mesh = Some(MeshRef {
            asset_path: "primitive:crystal".to_string(),
            ..Default::default()
        });
    }
    let typed_res = ed
        .cook_unified_encrypted_package(
            &typed_dir,
            &typed_scene,
            None,
            &key_bytes,
            PlatformTarget::PcDx12Ultra,
            32,
        )
        .expect("typed encrypted cook");
    assert_eq!(typed_res["ok"], true);
    assert_eq!(typed_res["encrypted"], true);
    let typed_disk = fs::read(typed_dir.join("game.apak")).unwrap();
    let typed_reader = ApakReader::open_encrypted(&typed_disk, &key_bytes).unwrap();
    typed_reader.verify_all().unwrap();
}

#[test]
fn editor_cook_encrypted_apak_boots_in_aether_player_and_rejects_wrong_key_or_tamper() {
    let tmp = TempDirGuard::new("player_boot");
    let enc_dir = tmp.path().join("pkg");
    let valid_key_hex = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";
    let wrong_key_hex = "0000000000000000000000000000000000000000000000000000000000000001";

    let mut ed = EditorState::new();
    ed.spawn_scene_node(
        "BootOrb",
        None,
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        "gold_emit",
        vec![],
    );
    let res = ed
        .handle_cook_and_package(
            &json!({
                "output_dir": enc_dir.to_string_lossy(),
                "texture_dim": 32,
                "encrypt": true,
                "title_key": valid_key_hex,
            }),
            json!({ "world_scene": { "entities": [] } }),
            PlatformTarget::PcDx12Ultra,
        )
        .expect("cook encrypted package");
    assert_eq!(res["ok"], true);

    let apak_path = enc_dir.join("game.apak");
    let player = player_exe();

    // 1. Valid key via --key-env AETHER_PAK_KEY exits 0
    let ok_out = Command::new(&player)
        .args([
            "--pak",
            &apak_path.to_string_lossy(),
            "--key-env",
            "AETHER_PAK_KEY",
            "--smoke-frames",
            "3",
            "--width",
            "160",
            "--height",
            "90",
        ])
        .env("AETHER_PAK_KEY", valid_key_hex)
        .output()
        .expect("spawn aether-player valid");
    assert!(
        ok_out.status.success(),
        "valid player boot failed: status={:?}\nstdout={}\nstderr={}",
        ok_out.status.code(),
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );

    // 2. Wrong key rejected non-zero without panic
    let bad_key_out = Command::new(&player)
        .args([
            "--pak",
            &apak_path.to_string_lossy(),
            "--key-env",
            "AETHER_PAK_KEY",
            "--smoke-frames",
            "3",
        ])
        .env("AETHER_PAK_KEY", wrong_key_hex)
        .output()
        .expect("spawn aether-player wrong key");
    assert!(!bad_key_out.status.success());
    let bad_text = format!(
        "{}{}",
        String::from_utf8_lossy(&bad_key_out.stdout),
        String::from_utf8_lossy(&bad_key_out.stderr)
    )
    .to_lowercase();
    assert!(!bad_text.contains("panic"), "unexpected panic: {bad_text}");

    // 3. Tampered .apak rejected non-zero even with valid key
    let tampered_path = tmp.path().join("tampered.apak");
    let mut tampered_bytes = fs::read(&apak_path).unwrap();
    let last = tampered_bytes.len() - 1;
    tampered_bytes[last] ^= 0x5A;
    fs::write(&tampered_path, &tampered_bytes).unwrap();

    let tamper_out = Command::new(&player)
        .args([
            "--pak",
            &tampered_path.to_string_lossy(),
            "--key-env",
            "AETHER_PAK_KEY",
            "--smoke-frames",
            "3",
        ])
        .env("AETHER_PAK_KEY", valid_key_hex)
        .output()
        .expect("spawn aether-player tampered");
    assert!(!tamper_out.status.success());

    // 4. Dedicated server smoke with encrypted .apak exits 0
    let srv_out = Command::new(&player)
        .args([
            "--pak",
            &apak_path.to_string_lossy(),
            "--key-env",
            "AETHER_PAK_KEY",
            "--dedicated-server",
            "127.0.0.1:0",
            "--smoke-frames",
            "5",
        ])
        .env("AETHER_PAK_KEY", valid_key_hex)
        .output()
        .expect("spawn aether-player dedicated server");
    assert!(
        srv_out.status.success(),
        "dedicated server failed: {}",
        String::from_utf8_lossy(&srv_out.stderr)
    );
}

#[test]
fn host_cli_studio_http_and_conflict_flags() {
    let host = host_exe();

    // 1. --studio --smoke-test exits 0 cleanly
    let smoke_out = Command::new(&host)
        .args(["--studio", "--smoke-test", "--width", "160", "--height", "90"])
        .output()
        .expect("run aether-host --studio --smoke-test");
    assert!(
        smoke_out.status.success(),
        "--studio --smoke-test failed: {}",
        String::from_utf8_lossy(&smoke_out.stderr)
    );
    let smoke_stdout = String::from_utf8_lossy(&smoke_out.stdout);
    assert!(smoke_stdout.contains("\"studio\""), "{smoke_stdout}");

    // 2. --studio --mcp fails with "error"
    let conflict_out = Command::new(&host)
        .args(["--studio", "--mcp"])
        .output()
        .expect("run aether-host --studio --mcp");
    assert!(!conflict_out.status.success());
    let conflict_text = format!(
        "{}{}",
        String::from_utf8_lossy(&conflict_out.stdout),
        String::from_utf8_lossy(&conflict_out.stderr)
    )
    .to_lowercase();
    assert!(conflict_text.contains("error"), "{conflict_text}");

    // 3. --studio --__probe_unknown__ preserves "unknown flag" wording
    let unknown_out = Command::new(&host)
        .args(["--studio", "--__probe_unknown__"])
        .output()
        .expect("run aether-host --studio --__probe_unknown__");
    assert!(!unknown_out.status.success());
    let unknown_text = format!(
        "{}{}",
        String::from_utf8_lossy(&unknown_out.stdout),
        String::from_utf8_lossy(&unknown_out.stderr)
    );
    assert!(
        unknown_text.contains("unknown flag '--__probe_unknown__'"),
        "{unknown_text}"
    );

    // 4. --http HOST:PORT serves GET /health -> 200 and shuts down cleanly
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap();
    drop(probe);

    let mut child = Command::new(&host)
        .args([
            "--http",
            &addr.to_string(),
            "--width",
            "160",
            "--height",
            "90",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn aether-host --http");

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut health_ok = false;
    while Instant::now() < deadline {
        if let Ok(mut stream) = TcpStream::connect(addr) {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let req = format!(
                "GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
            );
            if stream.write_all(req.as_bytes()).is_ok() {
                let mut buf = String::new();
                let _ = stream.read_to_string(&mut buf);
                if buf.contains("200 OK") && buf.contains("aether.agent.v1") {
                    health_ok = true;
                    break;
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }

    // Request graceful shutdown via /aether/call
    if let Ok(mut stream) = TcpStream::connect(addr) {
        let body = r#"{"tool":"shutdown","args":{}}"#;
        let req = format!(
            "POST /aether/call HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(req.as_bytes());
    }

    let wait_deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < wait_deadline {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    assert!(health_ok, "GET /health did not return 200 aether.agent.v1");
}

fn mcp_call_tool_json(
    session: &mut NativeAgentSession,
    id: u64,
    tool_name: &str,
    arguments: Value,
) -> Value {
    let (resp, _) = handle_mcp_message(
        session,
        &json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": {
                "name": tool_name,
                "arguments": arguments,
            }
        }),
    )
    .expect("mcp tools/call response");
    assert_eq!(
        resp["result"]["isError"],
        json!(false),
        "MCP tool '{tool_name}' returned error: {resp}"
    );
    let text = resp["result"]["content"][0]["text"]
        .as_str()
        .expect("MCP text content");
    serde_json::from_str(text).expect("parse MCP JSON content")
}

#[test]
fn mcp_cook_and_package_encrypted_unified_scene_boots_in_aether_player() {
    let tmp = TempDirGuard::new("mcp_cook_player");
    let mut session = NativeAgentSession::open(AppConfig {
        width: 160,
        height: 90,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open Vulkan NativeAgentSession");

    // 1. Verify MCP tools/list exposes native_cook_and_package with encryption & cook_scene fields + additionalProperties: false.
    let (tools_list_resp, _) = handle_mcp_message(
        &mut session,
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} }),
    )
    .expect("tools/list");
    let tools = tools_list_resp["result"]["tools"]
        .as_array()
        .expect("tools array");
    let cook_tool = tools
        .iter()
        .find(|t| t["name"].as_str() == Some("native_cook_and_package"))
        .expect("native_cook_and_package in tools/list");
    assert_eq!(cook_tool["inputSchema"]["additionalProperties"], json!(false));
    let cook_props = cook_tool["inputSchema"]["properties"]
        .as_object()
        .expect("cook properties");
    for field in [
        "output_dir",
        "output_path",
        "target",
        "texture_dim",
        "encrypt",
        "title_key",
        "key_hex",
        "encryption_key",
        "cook_scene",
    ] {
        assert!(
            cook_props.contains_key(field),
            "missing '{field}' in native_cook_and_package tools/list schema"
        );
    }
    assert!(
        cook_props["texture_dim"].get("maximum").is_none(),
        "texture_dim must not cap below ai_hub 1024"
    );

    // 2. Verify MCP resources/read aether://engine/schemas matches and tools/call rejects unknown fields.
    let (schemas_resp, _) = handle_mcp_message(
        &mut session,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "resources/read",
            "params": { "uri": "aether://engine/schemas" }
        }),
    )
    .expect("resources/read schemas");
    let schemas_text = schemas_resp["result"]["contents"][0]["text"]
        .as_str()
        .expect("schemas resource text");
    let schemas_json: Value = serde_json::from_str(schemas_text).expect("parse schemas json");
    let res_cook_schema = &schemas_json["tools"]["native_cook_and_package"];
    assert_eq!(res_cook_schema["additionalProperties"], json!(false));
    for field in ["encrypt", "title_key", "key_hex", "encryption_key", "cook_scene"] {
        assert!(
            res_cook_schema["properties"].get(field).is_some(),
            "missing '{field}' in aether://engine/schemas"
        );
    }

    let (bad_call, _) = handle_mcp_message(
        &mut session,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "native_cook_and_package",
                "arguments": { "bogus_unknown_prop": true }
            }
        }),
    )
    .expect("bad tools/call");
    assert_eq!(bad_call["result"]["isError"], json!(true));

    // 3. Empty-session unencrypted MCP cook preserves exact 5-entry v1 baseline.
    let empty_v1_dir = tmp.path().join("mcp_empty_v1");
    let empty_v1_res = mcp_call_tool_json(
        &mut session,
        4,
        "native_cook_and_package",
        json!({
            "output_dir": empty_v1_dir.to_string_lossy(),
            "texture_dim": 32,
            "target": "pc_dx12_ultra",
        }),
    );
    assert_eq!(empty_v1_res["ok"], json!(true));
    assert_eq!(empty_v1_res["encrypted"], json!(false));
    assert_eq!(empty_v1_res["apak_version"], json!(1));
    assert_eq!(empty_v1_res["apak_entries"], json!(5));

    // 4. Mutate UnifiedScene via MCP tools/call (native_scene_graph + place_on_ground).
    let floor_res = mcp_call_tool_json(
        &mut session,
        5,
        "native_scene_graph",
        json!({
            "action": "spawn",
            "name": "GroundFloor",
            "pos": [0.0, -0.5, 0.0],
            "scale": [20.0, 1.0, 20.0],
            "material_preset": "stone_moss"
        }),
    );
    assert_eq!(floor_res["ok"], json!(true));
    let tower_res = mcp_call_tool_json(
        &mut session,
        6,
        "native_scene_graph",
        json!({
            "action": "spawn",
            "name": "McpSanctumTower",
            "pos": [2.0, 1.5, -3.0],
            "material_preset": "stone_moss"
        }),
    );
    assert_eq!(tower_res["ok"], json!(true));
    let orb_res = mcp_call_tool_json(
        &mut session,
        7,
        "native_scene_graph",
        json!({
            "action": "spawn",
            "name": "McpRelicOrb",
            "pos": [-1.5, 2.5, 1.0],
            "material_preset": "gold_polished"
        }),
    );
    assert_eq!(orb_res["ok"], json!(true));
    let orb_id = orb_res["extra"]["spawned_id"]
        .as_u64()
        .expect("spawned orb spawned_id");
    let _ = mcp_call_tool_json(
        &mut session,
        8,
        "place_on_ground",
        json!({ "entity_id": orb_id }),
    );

    // 5. Populated-scene unencrypted MCP cook (no encrypt/key args) MUST stay unencrypted v1!
    let pop_v1_dir = tmp.path().join("mcp_populated_v1");
    let pop_v1_res = mcp_call_tool_json(
        &mut session,
        9,
        "native_cook_and_package",
        json!({
            "output_dir": pop_v1_dir.to_string_lossy(),
            "texture_dim": 32,
            "target": "pc_dx12_ultra",
        }),
    );
    assert_eq!(pop_v1_res["ok"], json!(true));
    assert_eq!(pop_v1_res["encrypted"], json!(false));
    assert_eq!(pop_v1_res["apak_version"], json!(1));
    let pop_v1_bytes = fs::read(pop_v1_dir.join("game.apak")).expect("read populated v1 apak");
    let pop_v1_reader = ApakReader::open(&pop_v1_bytes).expect("open unencrypted populated v1");
    pop_v1_reader.verify_all().expect("verify populated v1");
    let pop_aether = std::str::from_utf8(
        pop_v1_reader
            .get("scene.aether")
            .unwrap()
            .expect("scene.aether in populated v1"),
    )
    .unwrap();
    assert!(pop_aether.contains("McpSanctumTower"));

    // 6. Encrypted MCP cook with encrypt: true + title_key (and verify key_hex alias).
    let title_key_hex = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    let key_bytes = parse_hex_32(title_key_hex);
    let enc_dir = tmp.path().join("mcp_encrypted_v2");
    let enc_res = mcp_call_tool_json(
        &mut session,
        10,
        "native_cook_and_package",
        json!({
            "output_dir": enc_dir.to_string_lossy(),
            "texture_dim": 32,
            "target": "pc_dx12_ultra",
            "encrypt": true,
            "title_key": title_key_hex,
        }),
    );
    assert_eq!(enc_res["ok"], json!(true));
    assert_eq!(enc_res["verified"], json!(true));
    assert_eq!(enc_res["encrypted"], json!(true));
    assert_eq!(enc_res["apak_version"], json!(2));
    assert!(enc_res["shader_entries"].as_u64().unwrap() >= 2);

    let apak_path = enc_dir.join("game.apak");
    let disk_bytes = fs::read(&apak_path).expect("read encrypted game.apak");
    assert!(ApakReader::open(&disk_bytes).is_err());
    assert!(!find_bytes(&disk_bytes, &key_bytes));
    assert!(!find_bytes(&disk_bytes, title_key_hex.as_bytes()));
    assert!(!find_bytes(&disk_bytes, b"McpSanctumTower"));

    let reader = ApakReader::open_encrypted(&disk_bytes, &key_bytes).expect("open_encrypted");
    reader.verify_all().expect("verify_all encrypted");
    let enc_aether = std::str::from_utf8(
        reader
            .get("scene.aether")
            .unwrap()
            .expect("scene.aether in encrypted v2"),
    )
    .unwrap();
    assert!(enc_aether.contains("McpSanctumTower"));
    assert!(enc_aether.contains("McpRelicOrb"));

    let bundle = reader
        .read_shader_bundle()
        .unwrap()
        .expect("PrecompiledShaderBundle");
    assert!(bundle.get("StandardPbr", ShaderBytecodeKind::Wgsl).is_some());
    assert!(bundle.get("StandardPbr", ShaderBytecodeKind::SpirV).is_some());

    for sidecar in [
        "aether_manifest.json",
        "platform_config.json",
        "run_game.bat",
        "run_game.sh",
    ] {
        let text = fs::read_to_string(enc_dir.join(sidecar)).unwrap();
        assert!(!text.contains(title_key_hex), "raw key leaked into {sidecar}");
    }
    let bat = fs::read_to_string(enc_dir.join("run_game.bat")).unwrap();
    assert!(bat.contains("aether-player.exe --pak game.apak --key-env AETHER_PAK_KEY"));

    // Verify key_hex alias without explicit encrypt bool also produces encrypted v2.
    let alias_key_hex = "aabbccddeeff00112233445566778899aabbccddeeff00112233445566778899";
    let alias_dir = tmp.path().join("mcp_key_hex_alias");
    let alias_res = mcp_call_tool_json(
        &mut session,
        11,
        "native_cook_and_package",
        json!({
            "output_dir": alias_dir.to_string_lossy(),
            "texture_dim": 32,
            "key_hex": alias_key_hex,
        }),
    );
    assert_eq!(alias_res["encrypted"], json!(true));
    assert_eq!(alias_res["apak_version"], json!(2));
    let alias_disk = fs::read(alias_dir.join("game.apak")).unwrap();
    let alias_reader =
        ApakReader::open_encrypted(&alias_disk, &parse_hex_32(alias_key_hex)).unwrap();
    alias_reader.verify_all().unwrap();

    // Verify blank/whitespace title_key does not shadow key_hex alias.
    let blank_fallback_dir = tmp.path().join("mcp_blank_title_key_fallback");
    let blank_fallback_res = mcp_call_tool_json(
        &mut session,
        12,
        "native_cook_and_package",
        json!({
            "output_dir": blank_fallback_dir.to_string_lossy(),
            "texture_dim": 32,
            "title_key": "   ",
            "key_hex": alias_key_hex,
        }),
    );
    assert_eq!(blank_fallback_res["ok"], json!(true));
    assert_eq!(blank_fallback_res["encrypted"], json!(true));
    assert_eq!(blank_fallback_res["apak_version"], json!(2));
    let blank_fallback_disk = fs::read(blank_fallback_dir.join("game.apak")).unwrap();
    let blank_fallback_reader =
        ApakReader::open_encrypted(&blank_fallback_disk, &parse_hex_32(alias_key_hex)).unwrap();
    blank_fallback_reader.verify_all().unwrap();

    // Verify encrypt: false with empty title_key succeeds as unencrypted v1.
    let blank_unenc_dir = tmp.path().join("mcp_blank_title_key_unencrypted");
    let blank_unenc_res = mcp_call_tool_json(
        &mut session,
        13,
        "native_cook_and_package",
        json!({
            "output_dir": blank_unenc_dir.to_string_lossy(),
            "texture_dim": 32,
            "encrypt": false,
            "title_key": "",
        }),
    );
    assert_eq!(blank_unenc_res["ok"], json!(true));
    assert_eq!(blank_unenc_res["encrypted"], json!(false));
    assert_eq!(blank_unenc_res["apak_version"], json!(1));
    let blank_unenc_disk = fs::read(blank_unenc_dir.join("game.apak")).unwrap();
    let blank_unenc_reader = ApakReader::open(&blank_unenc_disk).unwrap();
    blank_unenc_reader.verify_all().unwrap();

    // Verify encrypt: true without explicit key or AETHER_PAK_KEY errors cleanly instead of minting an unbootable archive.
    if std::env::var("AETHER_PAK_KEY").map_or(true, |v| v.trim().is_empty()) {
        let keyless_dir = tmp.path().join("mcp_keyless_encrypt_error");
        let (keyless_resp, _) = handle_mcp_message(
            &mut session,
            &json!({
                "jsonrpc": "2.0",
                "id": 14,
                "method": "tools/call",
                "params": {
                    "name": "native_cook_and_package",
                    "arguments": {
                        "output_dir": keyless_dir.to_string_lossy(),
                        "texture_dim": 32,
                        "encrypt": true,
                    }
                }
            }),
        )
        .expect("keyless encrypt tools/call response");
        assert_eq!(keyless_resp["result"]["isError"], json!(true));
        assert!(!keyless_dir.join("game.apak").exists());
    }

    // 7. Boot encrypted MCP package in aether-player.exe and verify wrong key fails without panic.
    let player = player_exe();
    let ok_out = Command::new(&player)
        .current_dir(&enc_dir)
        .args([
            "--pak",
            "game.apak",
            "--key-env",
            "AETHER_PAK_KEY",
            "--smoke-frames",
            "2",
            "--width",
            "160",
            "--height",
            "90",
        ])
        .env("AETHER_PAK_KEY", title_key_hex)
        .output()
        .expect("spawn aether-player valid MCP encrypted pak");
    assert!(
        ok_out.status.success(),
        "aether-player boot failed: status={:?}\nstdout={}\nstderr={}",
        ok_out.status.code(),
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );

    let wrong_key_hex = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    let bad_out = Command::new(&player)
        .args([
            "--pak",
            &apak_path.to_string_lossy(),
            "--key-env",
            "AETHER_PAK_KEY",
            "--smoke-frames",
            "2",
        ])
        .env("AETHER_PAK_KEY", wrong_key_hex)
        .output()
        .expect("spawn aether-player wrong key");
    assert!(!bad_out.status.success());
    let bad_text = format!(
        "{}{}",
        String::from_utf8_lossy(&bad_out.stdout),
        String::from_utf8_lossy(&bad_out.stderr)
    )
    .to_lowercase();
    assert!(!bad_text.contains("panic"), "unexpected panic: {bad_text}");
}
