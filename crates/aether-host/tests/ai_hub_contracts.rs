//! M3.3 Automated Contract & Integration Tests:
//! - Windows DPAPI (and non-Windows fallback) key vault at rest + zero plaintext + legacy migration + corrupt JSON recovery
//! - All 11 BYOK providers (`openai_codex`, `anthropic_claude`, `google_gemini`, `antigravity`,
//!   `local_ollama`, `meshy`, `tripo`, `rodin`, `elevenlabs`, `skybox`, `forge3d_local`)
//!   probes, headers, payloads, and binary-safe async poll -> download -> `.glb`/`.wav`/`.hdr` GPU/scene import
//! - Multi-turn stateful `AgentChatSession` tool-call -> tool-result -> LLM loop + `begin_tx`/`commit`/`abort`/`rollback`
//! - Strict `schemars` MCP tools (`native_ai_poll_asset`, `native_ai_chat_session`, updated `native_ai_generate_asset` & `native_ai_agent_chat`)
//! - HTTP `/api/ai/*` REST routes on ephemeral `127.0.0.1:0` and `HostCore` M4 Rust facade

use aether_host::{
    find_provider, mcp_tool_definitions, serve_http, AiHub, AppConfig, AssetGenJobStatus,
    AssetGenRequest, HostCore, McpDispatcher, NativeAgentSession, PROVIDER_CATALOG,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn wait_for_http_ready(addr: &str) {
    let parsed: std::net::SocketAddr = addr.parse().expect("valid socket addr");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(mut sock) = TcpStream::connect_timeout(&parsed, Duration::from_millis(100)) {
            let _ = sock.set_read_timeout(Some(Duration::from_millis(250)));
            let req = format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
            if sock.write_all(req.as_bytes()).is_ok() {
                let mut resp = String::new();
                if sock.read_to_string(&mut resp).is_ok() && resp.contains("200 OK") {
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
            "aether_m33_contracts_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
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

#[derive(Clone, Debug)]
struct RecordedHttpRequest {
    provider: String,
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body_json: Value,
}

struct MockByokServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedHttpRequest>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockByokServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral mock BYOK server");
        let addr = listener.local_addr().expect("mock local_addr");
        listener.set_nonblocking(true).ok();
        let base_url = format!("http://{addr}");
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let reqs_ref = Arc::clone(&requests);
        let stop_ref = Arc::clone(&stop);
        let base_clone = base_url.clone();

        let handle = thread::spawn(move || {
            let mut meshy_polls = 0u32;
            while !stop_ref.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        Self::handle_conn(&mut stream, &base_clone, &reqs_ref, &mut meshy_polls);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url,
            requests,
            stop,
            handle: Some(handle),
        }
    }

    fn endpoint_for(&self, provider: &str) -> String {
        let prefix = match provider {
            "openai_codex" => "/openai/v1",
            "anthropic_claude" => "/anthropic/v1",
            "google_gemini" => "/gemini/v1beta",
            "local_ollama" => "/ollama/v1",
            "meshy" => "/meshy/v2",
            "tripo" => "/tripo/v2/openapi",
            "rodin" => "/rodin/v2",
            "elevenlabs" => "/elevenlabs/v1",
            "skybox" => "/skybox/v1",
            _ => "",
        };
        format!("{}{prefix}", self.base_url)
    }

    fn requests_for(&self, provider: &str) -> Vec<RecordedHttpRequest> {
        self.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.provider == provider)
            .cloned()
            .collect()
    }

    fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    fn handle_conn(
        stream: &mut TcpStream,
        base_url: &str,
        reqs: &Arc<Mutex<Vec<RecordedHttpRequest>>>,
        meshy_polls: &mut u32,
    ) {
        let Ok(cloned) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(cloned);
        let mut req_line = String::new();
        if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
            return;
        }
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("GET").to_string();
        let full_path = parts.next().unwrap_or("/").to_string();
        let path_only = full_path.split('?').next().unwrap_or(&full_path).to_string();

        let mut headers = BTreeMap::new();
        let mut content_len = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" || line == "\n" {
                break;
            }
            if let Some((k, v)) = line.split_once(':') {
                let kl = k.trim().to_ascii_lowercase();
                let vv = v.trim().to_string();
                if kl == "content-length" {
                    content_len = vv.parse().unwrap_or(0);
                }
                headers.insert(kl, vv);
            }
        }

        let mut body = vec![0u8; content_len];
        if content_len > 0 {
            let _ = reader.read_exact(&mut body);
        }
        let body_json: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);

        let prefixes: [(&str, &str); 9] = [
            ("openai_codex", "/openai/v1"),
            ("anthropic_claude", "/anthropic/v1"),
            ("google_gemini", "/gemini/v1beta"),
            ("local_ollama", "/ollama/v1"),
            ("meshy", "/meshy/v2"),
            ("tripo", "/tripo/v2/openapi"),
            ("rodin", "/rodin/v2"),
            ("elevenlabs", "/elevenlabs/v1"),
            ("skybox", "/skybox/v1"),
        ];

        let mut matched_prov = "unknown".to_string();
        let mut subpath = path_only.clone();
        for (prov, pref) in prefixes {
            if let Some(rest) = path_only.strip_prefix(pref) {
                matched_prov = prov.to_string();
                subpath = rest.to_string();
                break;
            }
        }

        reqs.lock().unwrap().push(RecordedHttpRequest {
            provider: matched_prov.clone(),
            method: method.clone(),
            path: subpath.clone(),
            headers: headers.clone(),
            body_json: body_json.clone(),
        });

        let (status, ctype, resp_bytes): (&str, &str, Vec<u8>) = match matched_prov.as_str() {
            "openai_codex" => {
                if method == "GET" && subpath == "/models" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"data": [{"id": "gpt-5.2-codex"}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath == "/chat/completions" {
                    let msgs = body_json["messages"].as_array().cloned().unwrap_or_default();
                    let has_tool_result = msgs.iter().any(|m| {
                        m["content"]
                            .as_str()
                            .is_some_and(|s| s.contains("[Tool Result:"))
                    });
                    let plan = if has_tool_result {
                        json!({
                            "reply": "Tool result observed; finishing inspection.",
                            "tool_calls": [{"tool": "observe", "args": {"compact": true}}],
                            "done": true
                        })
                    } else {
                        json!({
                            "reply": "Spawning requested entity in UnifiedScene.",
                            "tool_calls": [{
                                "tool": "native_scene_graph",
                                "args": {
                                    "action": "spawn",
                                    "name": "ChatTower",
                                    "pos": [1.0, 0.0, 2.0],
                                    "tags": ["tower"]
                                }
                            }],
                            "done": false
                        })
                    };
                    (
                        "200 OK",
                        "application/json",
                        json!({
                            "id": "chatcmpl-test-001",
                            "choices": [{"index": 0, "message": {"role": "assistant", "content": plan.to_string()}}]
                        })
                        .to_string()
                        .into_bytes(),
                    )
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "local_ollama" => {
                if method == "GET" && subpath == "/models" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"object": "list", "data": [{"id": "qwen2.5-coder:14b-instruct-q4_K_M"}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath == "/chat/completions" {
                    let plan = json!({
                        "reply": "Ollama multi-turn plan ok.",
                        "tool_calls": [{"tool": "observe", "args": {"compact": true}}],
                        "done": true
                    });
                    (
                        "200 OK",
                        "application/json",
                        json!({"choices": [{"message": {"content": plan.to_string()}}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "anthropic_claude" => {
                if method == "GET" && subpath == "/models" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"data": [{"id": "claude-sonnet-4-5"}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath == "/messages" {
                    let plan = json!({
                        "reply": "Claude multi-turn plan ok.",
                        "tool_calls": [{"tool": "observe", "args": {"compact": true}}],
                        "done": true
                    });
                    (
                        "200 OK",
                        "application/json",
                        json!({"content": [{"type": "text", "text": plan.to_string()}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "google_gemini" => {
                if method == "GET" && subpath == "/models" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"models": [{"name": "models/gemini-2.5-pro"}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath.ends_with(":generateContent") {
                    let plan = json!({
                        "reply": "Gemini multi-turn plan ok.",
                        "tool_calls": [{"tool": "observe", "args": {"compact": true}}],
                        "done": true
                    });
                    (
                        "200 OK",
                        "application/json",
                        json!({"candidates": [{"content": {"parts": [{"text": plan.to_string()}]}}]})
                            .to_string()
                            .into_bytes(),
                    )
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "meshy" => {
                if method == "GET" && subpath == "/text-to-3d" {
                    ("200 OK", "application/json", b"{\"result\":[]}".to_vec())
                } else if method == "POST" && (subpath == "/text-to-3d" || subpath == "/image-to-3d") {
                    (
                        "200 OK",
                        "application/json",
                        json!({"result": "meshy_task_101"}).to_string().into_bytes(),
                    )
                } else if method == "GET" && subpath.starts_with("/text-to-3d/") {
                    *meshy_polls += 1;
                    if *meshy_polls == 1 {
                        (
                            "200 OK",
                            "application/json",
                            json!({"id": "meshy_task_101", "status": "IN_PROGRESS", "progress": 50})
                                .to_string()
                                .into_bytes(),
                        )
                    } else {
                        (
                            "200 OK",
                            "application/json",
                            json!({
                                "id": "meshy_task_101",
                                "status": "SUCCEEDED",
                                "progress": 100,
                                "model_urls": { "glb": format!("{base_url}/meshy/v2/assets/meshy_task_101.glb") }
                            })
                            .to_string()
                            .into_bytes(),
                        )
                    }
                } else if method == "GET" && subpath.ends_with(".glb") {
                    ("200 OK", "model/gltf-binary", build_minimal_glb_bytes())
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "tripo" => {
                if method == "GET" && subpath == "/user/balance" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"code": 0, "data": {"balance": 250, "frozen": 0}})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath == "/task" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"code": 0, "data": {"task_id": "tripo_task_202"}})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "GET" && subpath.starts_with("/task/") {
                    (
                        "200 OK",
                        "application/json",
                        json!({
                            "code": 0,
                            "data": {
                                "task_id": "tripo_task_202",
                                "status": "success",
                                "output": { "model": format!("{base_url}/tripo/v2/openapi/models/tripo_task_202.glb") }
                            }
                        })
                        .to_string()
                        .into_bytes(),
                    )
                } else if method == "GET" && subpath.ends_with(".glb") {
                    ("200 OK", "model/gltf-binary", build_minimal_glb_bytes())
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "rodin" => {
                if method == "POST" && subpath == "/rodin" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"uuid": "rodin_task_303", "status": "submitted"})
                            .to_string()
                            .into_bytes(),
                    )
                } else if subpath == "/status" {
                    (
                        "200 OK",
                        "application/json",
                        json!({
                            "status": "Done",
                            "uuid": "rodin_task_303",
                            "list": [{"url": format!("{base_url}/rodin/v2/assets/rodin_task_303.glb")}]
                        })
                        .to_string()
                        .into_bytes(),
                    )
                } else if method == "GET" && subpath.ends_with(".glb") {
                    ("200 OK", "model/gltf-binary", build_minimal_glb_bytes())
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "elevenlabs" => {
                if method == "GET" && subpath == "/user/subscription" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"character_count": 120, "character_limit": 10000})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "POST" && subpath == "/sound-generation" {
                    ("200 OK", "audio/wav", build_minimal_wav_bytes())
                } else {
                    ("404 Not Found", "application/json", b"{}".to_vec())
                }
            }
            "skybox" => {
                if method == "POST" && subpath == "/skybox" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"id": 98765, "status": "pending"})
                            .to_string()
                            .into_bytes(),
                    )
                } else if method == "GET" && subpath.starts_with("/imagine/requests/") {
                    (
                        "200 OK",
                        "application/json",
                        json!({
                            "id": 98765,
                            "status": "complete",
                            "file_url": format!("{base_url}/skybox/v1/hdr/98765.hdr")
                        })
                        .to_string()
                        .into_bytes(),
                    )
                } else if method == "GET" && subpath.ends_with(".hdr") {
                    ("200 OK", "image/vnd.radiance", build_minimal_hdr_bytes())
                } else {
                    // Notice `/skybox/styles` intentionally returns 404 to test fallback to `/imagine/requests/0`!
                    ("404 Not Found", "application/json", b"{\"error\":\"not_found\"}".to_vec())
                }
            }
            _ => ("404 Not Found", "application/json", b"{}".to_vec()),
        };

        let header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            resp_bytes.len()
        );
        let _ = stream.write_all(header.as_bytes());
        let _ = stream.write_all(&resp_bytes);
        let _ = stream.flush();
    }
}

impl Drop for MockByokServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn build_minimal_glb_bytes() -> Vec<u8> {
    let mut bin_chunk = Vec::with_capacity(104);
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let indices: [u16; 3] = [0, 1, 2];
    for f in positions {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in normals {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in uvs {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for i in indices {
        bin_chunk.extend_from_slice(&i.to_le_bytes());
    }
    bin_chunk.extend_from_slice(&[0u8, 0u8]);

    let gltf_json = json!({
        "asset": {"version": "2.0", "generator": "aether-m33-contract"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "ContractTriangle", "mesh": 0}],
        "meshes": [{
            "name": "ContractMesh",
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                "indices": 3,
                "material": 0,
                "mode": 4
            }]
        }],
        "materials": [{
            "name": "ContractMat",
            "pbrMetallicRoughness": {
                "baseColorFactor": [0.8, 0.45, 0.25, 1.0],
                "metallicFactor": 0.25,
                "roughnessFactor": 0.55
            }
        }],
        "buffers": [{"byteLength": bin_chunk.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 72, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    let mut json_bytes = serde_json::to_vec(&gltf_json).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total_len = (12 + 8 + json_bytes.len() + 8 + bin_chunk.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\x00");
    out.extend_from_slice(&bin_chunk);
    out
}

fn build_minimal_wav_bytes() -> Vec<u8> {
    let sample_rate: u32 = 22050;
    let channels: u16 = 1;
    let frames: u32 = 128;
    let bits: u16 = 16;
    let block_align: u16 = channels * (bits / 8);
    let byte_rate: u32 = sample_rate * u32::from(block_align);
    let data_len: u32 = frames * u32::from(block_align);
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        let s = (12000.0 * (2.0 * std::f32::consts::PI * 440.0 * (i as f32) / (sample_rate as f32)).sin()) as i16;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn build_minimal_hdr_bytes() -> Vec<u8> {
    let mut out = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 2\n".to_vec();
    for _ in 0..4 {
        out.extend_from_slice(&[128u8, 128, 128, 128]);
    }
    out
}

fn http_request(addr: &str, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let mut stream = {
        let mut last_err = None;
        let mut connected = None;
        for _ in 0..25 {
            match TcpStream::connect(addr) {
                Ok(s) => {
                    connected = Some(s);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }
        connected.unwrap_or_else(|| panic!("connect test HTTP server {addr}: {:?}", last_err))
    };
    stream.set_read_timeout(Some(Duration::from_secs(10))).ok();
    let body_bytes = body
        .map(|v| serde_json::to_vec(v).unwrap())
        .unwrap_or_default();
    let req = if body.is_some() {
        format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        )
    } else {
        format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n")
    };
    stream.write_all(req.as_bytes()).unwrap();
    if !body_bytes.is_empty() {
        stream.write_all(&body_bytes).unwrap();
    }
    stream.flush().unwrap();

    let mut raw = Vec::new();
    if let Err(e) = stream.read_to_end(&mut raw) {
        if e.kind() != std::io::ErrorKind::ConnectionReset || raw.is_empty() {
            panic!("read HTTP response from {addr} ({method} {path}): {e}");
        }
    }
    let raw_str = String::from_utf8_lossy(&raw);
    let (hdr, body_str) = raw_str.split_once("\r\n\r\n").unwrap_or((&raw_str, "{}"));
    let status = hdr
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(0);
    let parsed: Value = serde_json::from_str(body_str).unwrap_or_else(|_| json!({ "raw": body_str }));
    (status, parsed)
}

fn open_isolated_session(dir: &Path, allow_network: bool) -> NativeAgentSession {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 128,
        height: 72,
        backend: wgpu::Backends::empty(),
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open stub NativeAgentSession");
    session.set_ai_hub_paths(
        dir.join("ai_accounts.json"),
        dir.join("generated_assets"),
        allow_network,
    );
    session
}

fn open_isolated_gpu_session(dir: &Path, allow_network: bool) -> NativeAgentSession {
    let mut session = NativeAgentSession::open(AppConfig {
        width: 160,
        height: 90,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: true,
    })
    .expect("open Vulkan GPU NativeAgentSession");
    session.set_ai_hub_paths(
        dir.join("ai_accounts.json"),
        dir.join("generated_assets"),
        allow_network,
    );
    session
}

#[test]
fn dpapi_vault_roundtrip_zero_plaintext_and_corrupt_recovery() {
    let dir = TempDirGuard::new("dpapi");
    let vault_path = dir.path().join("ai_accounts.json");
    let cache_dir = dir.path().join("cache");

    let secret_a = "sk-dpapi-sentinel-alpha-9911";
    let secret_b = "msy-dpapi-sentinel-beta-7722";
    {
        let mut hub = AiHub::new_offline_with_paths(vault_path.clone(), cache_dir.clone());
        hub.sign_in("openai_codex", secret_a, None, None).unwrap();
        hub.sign_in("meshy", secret_b, None, None).unwrap();
        assert!(!hub.has_plaintext_keys_on_disk());
    }

    let raw_disk = fs::read_to_string(&vault_path).expect("vault must exist");
    assert!(!raw_disk.contains(secret_a), "plaintext key leaked on disk");
    assert!(!raw_disk.contains(secret_b), "plaintext key leaked on disk");
    assert!(!raw_disk.contains("\"api_key\""), "legacy plaintext key field written");
    #[cfg(windows)]
    assert!(raw_disk.contains("\"api_key_dpapi\""), "expected Windows DPAPI field");

    // Reload from disk and verify round-trip
    let reloaded = AiHub::new_offline_with_paths(vault_path.clone(), cache_dir.clone());
    assert!(!reloaded.has_plaintext_keys_on_disk());
    let listed = reloaded.list_accounts_json();
    let oa = listed["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "openai_codex")
        .unwrap();
    assert_eq!(oa["signed_in"], true);
    assert_eq!(oa["masked_key"], "sk-d••••9911");

    // Legacy plaintext migration -> upgrades to encrypted on save
    let legacy_vault = dir.path().join("legacy_accounts.json");
    let legacy_secret = "legacy-plaintext-key-5544";
    fs::write(
        &legacy_vault,
        json!({
            "version": 1,
            "accounts": {
                "tripo": { "api_key": legacy_secret, "verified": true }
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut migrated = AiHub::new_offline_with_paths(legacy_vault.clone(), cache_dir.clone());
    migrated
        .sign_in("rodin", "rodin-new-secret-1122", None, None)
        .unwrap();
    let migrated_disk = fs::read_to_string(&legacy_vault).unwrap();
    assert!(!migrated_disk.contains(legacy_secret));
    assert!(!migrated_disk.contains("\"api_key\""));

    // Corrupt JSON recovery -> loads empty cleanly, then overwrites with valid encrypted JSON
    let corrupt_vault = dir.path().join("corrupt_accounts.json");
    fs::write(&corrupt_vault, b"{not_valid_json[[[\x00\xff").unwrap();
    let mut recovered = AiHub::new_offline_with_paths(corrupt_vault.clone(), cache_dir);
    assert_eq!(recovered.list_accounts_json()["total_providers"], 11);
    recovered
        .sign_in("openai_codex", "sk-recovered-3344", None, None)
        .unwrap();
    let parsed_recovered: Value =
        serde_json::from_str(&fs::read_to_string(&corrupt_vault).unwrap()).unwrap();
    assert!(parsed_recovered["accounts"]["openai_codex"].is_object());
    assert!(!fs::read_to_string(&corrupt_vault)
        .unwrap()
        .contains("sk-recovered-3344"));
}

#[test]
fn all_11_providers_probe_headers_and_payloads() {
    let dir = TempDirGuard::new("probes11");
    let mock = MockByokServer::start();
    let mut hub = AiHub::new_with_paths(
        dir.path().join("ai_accounts.json"),
        dir.path().join("generated_assets"),
    );

    assert_eq!(PROVIDER_CATALOG.len(), 11);

    let http_providers = [
        "openai_codex",
        "anthropic_claude",
        "google_gemini",
        "local_ollama",
        "meshy",
        "tripo",
        "rodin",
        "elevenlabs",
        "skybox",
    ];
    for prov in http_providers {
        let ep = mock.endpoint_for(prov);
        let key = format!("test-key-{prov}-7788");
        let res = hub.sign_in(prov, &key, Some(&ep), None).expect("sign_in");
        assert_eq!(res["ok"], true);
        assert_eq!(res["provider"]["signed_in"], true);
        assert_eq!(
            res["provider"]["verified"], true,
            "provider {prov} live probe must verify: {res}"
        );
        assert!(!res.to_string().contains(&key));
    }

    // Check antigravity and forge3d_local catalog presence
    assert!(find_provider("antigravity").is_some());
    assert!(find_provider("forge3d_local").is_some());

    let tripo_bal = hub.check_balance("tripo").unwrap();
    assert_eq!(tripo_bal["ok"], true);
    assert_eq!(tripo_bal["credit_balance"], 250);

    let el_bal = hub.check_balance("elevenlabs").unwrap();
    assert_eq!(el_bal["ok"], true);
    assert_eq!(el_bal["credit_balance"]["remaining_characters"], 9880);

    // Verify rodin probe hit POST /status and skybox fell back to GET /imagine/requests/0 after 404 on /skybox/styles
    let rodin_reqs = mock.requests_for("rodin");
    assert!(rodin_reqs.iter().any(|r| {
        r.method == "POST"
            && r.path == "/status"
            && r.headers.get("authorization").map(String::as_str) == Some("Bearer test-key-rodin-7788")
    }));
    let sky_reqs = mock.requests_for("skybox");
    assert!(sky_reqs.iter().any(|r| {
        r.method == "GET"
            && r.path == "/skybox/styles"
            && r.headers.get("x-api-key").map(String::as_str) == Some("test-key-skybox-7788")
    }));
    assert!(sky_reqs.iter().any(|r| r.method == "GET" && r.path == "/imagine/requests/0"));
    assert!(mock.requests_for("anthropic_claude").iter().any(|r| {
        r.headers.get("x-api-key").map(String::as_str) == Some("test-key-anthropic_claude-7788")
            && r.headers.get("anthropic-version").map(String::as_str) == Some("2023-06-01")
    }));
    assert!(mock.requests_for("google_gemini").iter().any(|r| {
        r.headers.get("x-goog-api-key").map(String::as_str) == Some("test-key-google_gemini-7788")
    }));
    assert!(mock.requests_for("elevenlabs").iter().any(|r| {
        r.headers.get("xi-api-key").map(String::as_str) == Some("test-key-elevenlabs-7788")
    }));

    let list = hub.list_accounts_json();
    assert_eq!(list["total_providers"], 11);
    assert_eq!(list["coding_agents"].as_array().unwrap().len(), 5);
    assert_eq!(list["asset_providers"].as_array().unwrap().len(), 6);
}

#[test]
fn async_asset_poll_download_and_scene_import_glb_wav_hdr() {
    let dir = TempDirGuard::new("assets");
    let mock = MockByokServer::start();
    let mut session = open_isolated_gpu_session(dir.path(), true);

    for prov in ["meshy", "tripo", "rodin", "elevenlabs", "skybox"] {
        session
            .call_tool(
                "native_ai_accounts",
                json!({
                    "action": "sign_in",
                    "provider": prov,
                    "api_key": format!("key-{prov}-1234"),
                    "endpoint": mock.endpoint_for(prov),
                }),
            )
            .unwrap();
    }
    mock.clear_requests();

    // 1. Submit-only backward-compat (`auto_spawn: false`, no `wait_and_import`)
    let el_raw = session
        .call_tool(
            "native_ai_generate_asset",
            json!({
                "provider": "elevenlabs",
                "prompt": "laser blast",
                "mode": "sfx",
                "auto_spawn": false
            }),
        )
        .unwrap();
    assert_eq!(el_raw["status"], "completed");
    assert!(el_raw["response"]["raw"]
        .as_str()
        .unwrap_or("")
        .contains("RIFF"));

    // 2. Meshy wait_and_import -> polls twice -> downloads binary .glb -> imports into UnifiedScene
    let meshy_res = session
        .call_tool(
            "native_ai_generate_asset",
            json!({
                "provider": "meshy",
                "prompt": "Sci-fi crate",
                "mode": "text_to_3d",
                "wait_and_import": true,
                "download_and_import": true,
                "name": "MeshyCrate",
                "pos": [2.0, 0.0, 1.0],
                "tags": ["crate"]
            }),
        )
        .unwrap();
    assert_eq!(meshy_res["ok"], true);
    assert_eq!(meshy_res["imported"], true);
    assert_eq!(meshy_res["asset_kind"], "glb");
    let meshy_path = PathBuf::from(meshy_res["downloaded_path"].as_str().unwrap());
    assert!(meshy_path.is_file());
    assert_eq!(&fs::read(&meshy_path).unwrap()[..4], b"glTF");
    assert!(session.unified_bridge().lookup_entity_by_name_or_id(None, Some("MeshyCrate")).is_some());

    // 3. Tripo & Rodin via native_ai_poll_asset -> additive import preserves MeshyCrate!
    let tripo_sub = session
        .call_tool(
            "native_ai_generate_asset",
            json!({ "provider": "tripo", "prompt": "Steel barrel", "auto_spawn": false }),
        )
        .unwrap();
    let tripo_poll = session
        .call_tool(
            "native_ai_poll_asset",
            json!({
                "provider": "tripo",
                "task_id": tripo_sub["task_id"],
                "import_gpu": true,
                "name": "TripoBarrel",
                "pos": [-2.0, 0.0, 0.0]
            }),
        )
        .unwrap();
    assert_eq!(tripo_poll["imported"], true);
    assert!(session.unified_bridge().lookup_entity_by_name_or_id(None, Some("MeshyCrate")).is_some());
    assert!(session.unified_bridge().lookup_entity_by_name_or_id(None, Some("TripoBarrel")).is_some());

    let rodin_sub = session
        .call_tool(
            "native_ai_generate_asset",
            json!({ "provider": "rodin", "prompt": "Iron anvil", "auto_spawn": false }),
        )
        .unwrap();
    let rodin_poll = session
        .call_tool(
            "native_ai_poll_asset",
            json!({
                "provider": "rodin",
                "task_id": rodin_sub["task_id"],
                "import_gpu": true,
                "name": "RodinAnvil"
            }),
        )
        .unwrap();
    assert_eq!(rodin_poll["imported"], true);
    assert!(session.unified_bridge().lookup_entity_by_name_or_id(None, Some("RodinAnvil")).is_some());

    // 4. ElevenLabs wait_and_import -> binary .wav -> AudioEngine source + UnifiedEntity
    let el_import = session
        .call_tool(
            "native_ai_generate_asset",
            json!({
                "provider": "elevenlabs",
                "prompt": "Heavy metallic slam",
                "mode": "sfx",
                "wait_and_import": true,
                "name": "DoorSlamSfx",
                "pos": [0.0, 1.5, -2.0]
            }),
        )
        .unwrap();
    assert_eq!(el_import["imported"], true);
    assert_eq!(el_import["asset_kind"], "wav");
    assert!(!session.audio().sources().is_empty());
    let wav_ent_id = session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("DoorSlamSfx"))
        .unwrap();
    assert!(session.unified_bridge().scene.get(wav_ent_id).unwrap().audio.is_some());

    // 5. Skybox wait_and_import -> .hdr -> Renderer::set_hdr_environment + tx rollback safety
    let tx_id = session
        .call_tool("begin_tx", json!({ "label": "skybox_hdr" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    let sky_import = session
        .call_tool(
            "native_ai_generate_asset",
            json!({
                "provider": "skybox",
                "prompt": "Clear alpine sunset",
                "mode": "hdri_skybox",
                "wait_and_import": true,
                "name": "AlpineSunsetHdr"
            }),
        )
        .unwrap();
    assert_eq!(sky_import["imported"], true);
    assert_eq!(sky_import["asset_kind"], "hdr");
    assert_eq!(sky_import["import_report"]["width"], 2);
    assert_eq!(sky_import["import_report"]["height"], 2);
    session.call_tool("rollback", json!({ "tx_id": tx_id })).unwrap();

    // 6. Local procedural zero-credit path
    let local = session
        .call_tool(
            "native_ai_generate_asset",
            json!({
                "provider": "forge3d_local",
                "prompt": "wooden cabin shelter",
                "wait_and_import": true
            }),
        )
        .unwrap();
    assert_eq!(local["ok"], true);
    assert_eq!(local["estimated_credits"], 0);
    assert_eq!(local["imported"], true);
}

#[test]
fn multi_turn_agent_chat_loop_and_tx_abort_rollback() {
    let dir = TempDirGuard::new("chat");
    let mock = MockByokServer::start();
    let mut session = open_isolated_session(dir.path(), true);

    for prov in ["openai_codex", "anthropic_claude", "google_gemini", "local_ollama"] {
        session
            .call_tool(
                "native_ai_accounts",
                json!({
                    "action": "sign_in",
                    "provider": prov,
                    "api_key": format!("chat-key-{prov}-9999"),
                    "endpoint": mock.endpoint_for(prov),
                }),
            )
            .unwrap();
    }
    mock.clear_requests();

    let hash_before = session.unified_bridge().deterministic_scene_hash();
    let count_before = session.unified_bridge().scene.len();

    // Multi-round loop (`max_tool_rounds: 3`) against OpenAI mock:
    // Round 1 spawns ChatTower -> tool result fed back -> Round 2 returns observe + done=true -> stops!
    let turn = session
        .call_tool(
            "native_ai_agent_chat",
            json!({
                "provider": "openai_codex",
                "session_id": "sess-loop-1",
                "prompt": "Spawn a stone tower at [1, 0, 2]",
                "auto_execute": true,
                "max_tool_rounds": 3,
                "transactional": true
            }),
        )
        .unwrap();
    assert_eq!(turn["ok"], true);
    assert_eq!(turn["mode"], "live_llm");
    assert_eq!(turn["rounds"], 2);
    assert_eq!(turn["executed_tools"].as_array().unwrap().len(), 2);
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("ChatTower"))
        .is_some());

    let oa_posts = mock.requests_for("openai_codex");
    assert_eq!(oa_posts.len(), 2);
    assert!(oa_posts[1].body_json["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["content"].as_str().is_some_and(|s| s.contains("Tool Result: native_scene_graph"))));

    // Rollback the committed chat turn via `native_ai_chat_session` -> restores world_hash & entity count
    let rb = session
        .call_tool(
            "native_ai_chat_session",
            json!({ "action": "rollback", "session_id": "sess-loop-1" }),
        )
        .unwrap();
    assert_eq!(rb["rolled_back"], true);
    assert_eq!(session.unified_bridge().scene.len(), count_before);
    assert_eq!(session.unified_bridge().deterministic_scene_hash(), hash_before);

    // Abort marks session aborted
    let ab = session
        .call_tool(
            "native_ai_agent_chat",
            json!({ "session_id": "sess-loop-1", "abort": true }),
        )
        .unwrap();
    assert_eq!(ab["aborted"], true);

    // Verify anthropic_claude, google_gemini, local_ollama, and antigravity multi-turn sessions
    for prov in ["anthropic_claude", "google_gemini", "local_ollama", "antigravity"] {
        let sid = format!("sess-{prov}");
        let r1 = session
            .call_tool(
                "native_ai_agent_chat",
                json!({
                    "provider": prov,
                    "session_id": sid,
                    "prompt": "add dramatic warm point lights",
                    "auto_execute": true
                }),
            )
            .unwrap();
        assert_eq!(r1["ok"], true);
        let r2 = session
            .call_tool(
                "native_ai_agent_chat",
                json!({
                    "provider": prov,
                    "session_id": sid,
                    "prompt": "inspect the lights",
                    "auto_execute": true
                }),
            )
            .unwrap();
        assert_eq!(r2["ok"], true);
        assert!(r2["message_count"].as_u64().unwrap() >= 4);
    }

    // Also verify default max_tool_rounds=1 behavior across 2 sequential native_ai_agent_chat turns (`T1_F14_05` contract)
    mock.clear_requests();
    let t1 = session
        .call_tool(
            "native_ai_agent_chat",
            json!({
                "provider": "openai_codex",
                "session_id": "t1-f14-05-compat",
                "prompt": "Spawn a stone tower at the origin",
                "auto_execute": true
            }),
        )
        .unwrap();
    assert_eq!(t1["ok"], true);
    let t2 = session
        .call_tool(
            "native_ai_agent_chat",
            json!({
                "provider": "openai_codex",
                "session_id": "t1-f14-05-compat",
                "prompt": "Now inspect the tower we just spawned",
                "auto_execute": true
            }),
        )
        .unwrap();
    assert_eq!(t2["ok"], true);
    let compat_posts: Vec<_> = mock
        .requests_for("openai_codex")
        .into_iter()
        .filter(|r| r.method == "POST")
        .collect();
    assert_eq!(compat_posts.len(), 2);
    let m1 = compat_posts[0].body_json["messages"].as_array().unwrap();
    let m2 = compat_posts[1].body_json["messages"].as_array().unwrap();
    assert_eq!(m1.len(), 2);
    assert!(m2.len() > m1.len());
    assert!(m2
        .iter()
        .any(|m| m.to_string().to_ascii_lowercase().contains("stone tower")));
}

#[test]
fn http_ai_routes_mcp_schemas_and_host_core_facade() {
    // 1. Strict schema verification on new & updated MCP tools
    let defs = mcp_tool_definitions();
    for tool in [
        "native_ai_accounts",
        "native_ai_generate_asset",
        "native_ai_poll_asset",
        "native_ai_agent_chat",
        "native_ai_chat_session",
    ] {
        let def = defs
            .iter()
            .find(|d| d["name"] == tool)
            .unwrap_or_else(|| panic!("missing tool {tool}"));
        assert_eq!(def["inputSchema"]["additionalProperties"], json!(false));
    }
    assert!(McpDispatcher::validate_args(
        "native_ai_poll_asset",
        &json!({ "provider": "meshy", "bogus_field": 1 })
    )
    .is_err());

    // 2. HostCore M4 facade test (isolated paths, async job manager, multi-turn chat, tx)
    let dir = TempDirGuard::new("hostcore");
    let mock = MockByokServer::start();
    {
        let mut core = HostCore::open_with_paths(
            AppConfig {
                width: 128,
                height: 72,
                backend: wgpu::Backends::empty(),
                ray_traced_shadows: false,
                taa: false,
            },
            dir.path().join("hc_vault.json"),
            dir.path().join("hc_cache"),
        )
        .expect("HostCore::open_with_paths");

        core.ai_hub_mut()
            .sign_in("tripo", "tripo-hc-key-1234", Some(&mock.endpoint_for("tripo")), None)
            .unwrap();
        core.ai_hub_mut()
            .sign_in("openai_codex", "oa-hc-key-1234", Some(&mock.endpoint_for("openai_codex")), None)
            .unwrap();

        let job_id = core
            .start_asset_generation(AssetGenRequest {
                provider: "tripo".to_string(),
                prompt: "Bronze shield".to_string(),
                name: Some("FacadeShield".to_string()),
                pos: [3.0, 0.0, -1.0],
                auto_import: true,
                ..Default::default()
            })
            .unwrap();

        let start = Instant::now();
        let mut ready = false;
        while start.elapsed() < Duration::from_secs(10) {
            if let Some(job) = core.poll_asset_job(&job_id) {
                if matches!(job.status, AssetGenJobStatus::ReadyToImport { .. }) {
                    ready = true;
                    break;
                }
                if let AssetGenJobStatus::Failed { error } = job.status {
                    panic!("async asset job failed: {error}");
                }
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(ready, "async asset job should reach ReadyToImport");
        let imported = core.tick_asset_jobs();
        assert_eq!(imported.len(), 1);
        assert_eq!(imported[0]["imported"], true);
        assert!(core
            .unified()
            .lookup_entity_by_name_or_id(None, Some("FacadeShield"))
            .is_some());

        let sess = core.create_chat_session(Some("m4-studio-chat"), "openai_codex", None, None);
        assert_eq!(sess.session_id, "m4-studio-chat");
        let report = core
            .send_chat_turn("m4-studio-chat", None, "Spawn a watchtower", true, 4)
            .unwrap();
        assert!(report.ok);
        assert_eq!(report.rounds, 2);
        assert!(core.chat_session("m4-studio-chat").is_some());
    }

    // 3. Ephemeral HTTP server `/api/ai/*` REST routes
    let dir_http = TempDirGuard::new("http_ai");
    let session = open_isolated_session(dir_http.path(), true);
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap().to_string();
    drop(probe);

    let addr_srv = addr.clone();
    let srv_handle = thread::spawn(move || serve_http(session, &addr_srv));
    wait_for_http_ready(&addr);

    let (st, accts) = http_request(&addr, "GET", "/api/ai/accounts", None);
    assert_eq!(st, 200);
    assert_eq!(accts["total_providers"], 11);

    let (st, si) = http_request(
        &addr,
        "POST",
        "/api/ai/accounts/sign_in",
        Some(&json!({
            "provider": "meshy",
            "api_key": "http-meshy-key-9988",
            "endpoint": mock.endpoint_for("meshy")
        })),
    );
    assert_eq!(st, 200);
    assert_eq!(si["ok"], true);

    let (st, cs) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/sessions",
        Some(&json!({ "session_id": "http-sess-1", "provider": "builtin_planner" })),
    );
    assert_eq!(st, 200);
    assert_eq!(cs["session"]["session_id"], "http-sess-1");

    let (st, turn) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/turn",
        Some(&json!({
            "session_id": "http-sess-1",
            "prompt": "add dramatic warm point lights"
        })),
    );
    assert_eq!(st, 200);
    assert_eq!(turn["ok"], true);

    let (st, got_sess) = http_request(&addr, "GET", "/api/ai/chat/session?session_id=http-sess-1", None);
    assert_eq!(st, 200);
    assert!(got_sess["session"]["messages"].as_array().unwrap().len() >= 2);

    let (st, gen_async) = http_request(
        &addr,
        "POST",
        "/api/ai/assets/generate",
        Some(&json!({ "provider": "meshy", "prompt": "Bronze lamp", "name": "HttpLamp" })),
    );
    assert_eq!(st, 200);
    let jid = gen_async["job_id"].as_str().unwrap().to_string();

    let t0 = Instant::now();
    let mut is_ready = false;
    while t0.elapsed() < Duration::from_secs(10) {
        let (_, status_resp) =
            http_request(&addr, "GET", &format!("/api/ai/assets/status?job_id={jid}"), None);
        if status_resp["job"]["status"].get("ready_to_import").is_some() {
            is_ready = true;
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    assert!(is_ready, "HTTP async asset job did not reach ready_to_import");

    let (st, imp) = http_request(
        &addr,
        "POST",
        "/api/ai/assets/import",
        Some(&json!({ "job_id": jid })),
    );
    assert_eq!(st, 200);
    assert_eq!(imp["imported"], true);

    let _ = http_request(
        &addr,
        "POST",
        "/aether/call",
        Some(&json!({ "tool": "shutdown", "args": {} })),
    );
    srv_handle.join().unwrap().unwrap();
}

fn build_textured_glb_bytes(rgba: [u8; 4]) -> Vec<u8> {
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 1, 1);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().expect("png header");
        writer.write_image_data(&rgba).expect("png data");
    }

    let mut bin_chunk = Vec::with_capacity(104 + png_bytes.len() + 4);
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let indices: [u16; 3] = [0, 1, 2];
    for f in positions {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in normals {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in uvs {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for i in indices {
        bin_chunk.extend_from_slice(&i.to_le_bytes());
    }
    bin_chunk.extend_from_slice(&[0u8, 0u8]);
    let img_offset = bin_chunk.len();
    let img_len = png_bytes.len();
    bin_chunk.extend_from_slice(&png_bytes);
    while bin_chunk.len() % 4 != 0 {
        bin_chunk.push(0);
    }

    let gltf_json = json!({
        "asset": {"version": "2.0", "generator": "aether-m33-textured-glb"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "TexturedTri", "mesh": 0}],
        "meshes": [{
            "name": "TexturedMesh",
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
                "indices": 3,
                "material": 0,
                "mode": 4
            }]
        }],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "textures": [{"source": 0}],
        "materials": [{
            "name": "TexturedMat",
            "pbrMetallicRoughness": {
                "baseColorTexture": {"index": 0},
                "baseColorFactor": [1.0, 1.0, 1.0, 1.0],
                "metallicFactor": 0.1,
                "roughnessFactor": 0.6
            }
        }],
        "buffers": [{"byteLength": bin_chunk.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 72, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 96, "byteLength": 6, "target": 34963},
            {"buffer": 0, "byteOffset": img_offset, "byteLength": img_len}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}
        ]
    });
    let mut json_bytes = serde_json::to_vec(&gltf_json).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total_len = (12 + 8 + json_bytes.len() + 8 + bin_chunk.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\x00");
    out.extend_from_slice(&bin_chunk);
    out
}

#[test]
fn deterministic_planner_single_round_and_aux_only_chat_rollback() {
    // 1. HTTP `/api/ai/chat/turn` (`builtin_planner`, omitted `max_tool_rounds` -> server injects 4)
    //    must complete in `rounds == 1` with 1 tool execution and rollback cleanly even when the
    //    tool only mutates renderer/aux state (`native_generate_pbr_building`).
    let dir_http = TempDirGuard::new("det_http");
    let session = open_isolated_session(dir_http.path(), true);
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap().to_string();
    drop(probe);

    let addr_srv = addr.clone();
    let srv_handle = thread::spawn(move || serve_http(session, &addr_srv));
    wait_for_http_ready(&addr);

    let (st, _) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/sessions",
        Some(&json!({ "session_id": "det-cabin-1", "provider": "builtin_planner" })),
    );
    assert_eq!(st, 200);

    let (st, turn) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/turn",
        Some(&json!({
            "session_id": "det-cabin-1",
            "prompt": "spawn a wooden cabin"
        })),
    );
    assert_eq!(st, 200);
    assert_eq!(turn["ok"], true);
    assert_eq!(turn["rounds"], 1, "deterministic planner must not loop max_tool_rounds times");
    assert_eq!(turn["done"], true);
    let exec = turn["executed_tools"].as_array().unwrap();
    assert_eq!(exec.len(), 1);
    assert_eq!(exec[0]["tool"], "native_generate_pbr_building");

    let (st, rb) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/rollback",
        Some(&json!({ "session_id": "det-cabin-1" })),
    );
    assert_eq!(st, 200);
    assert_eq!(rb["rolled_back"], true, "aux/renderer-only turn must rollback cleanly");

    let _ = http_request(
        &addr,
        "POST",
        "/aether/call",
        Some(&json!({ "tool": "shutdown", "args": {} })),
    );
    srv_handle.join().unwrap().unwrap();

    // 2. In-process check: `legacy_indexed_meshes_active` cleared on rollback, AND
    //    live-LLM round-0 tool execution + round-1 HTTP 500 fallback must NOT re-execute round-0 tools!
    let dir_fb = TempDirGuard::new("llm_fallback");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).ok();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let call_count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count_srv = Arc::clone(&call_count);

    let mock_thread = thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut req_line = String::new();
                    let _ = reader.read_line(&mut req_line);
                    let mut content_len = 0usize;
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0
                            || line == "\r\n"
                            || line == "\n"
                        {
                            break;
                        }
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    if content_len > 0 {
                        let mut body_buf = vec![0u8; content_len];
                        let _ = reader.read_exact(&mut body_buf);
                    }
                    let (status, body) = if req_line.starts_with("GET ") {
                        (
                            "200 OK",
                            json!({ "data": [{ "id": "gpt-5.2-codex" }] }).to_string(),
                        )
                    } else {
                        let idx = count_srv.fetch_add(1, Ordering::SeqCst);
                        if idx == 0 {
                            let plan = json!({
                                "reply": "Adding point light.",
                                "tool_calls": [{
                                    "tool": "native_set_point_lights",
                                    "args": {
                                        "add": {
                                            "position": [1.0, 2.0, 1.0],
                                            "color": [1.0, 0.6, 0.2],
                                            "intensity": 16.0,
                                            "radius": 10.0
                                        }
                                    }
                                }],
                                "done": false
                            });
                            (
                                "200 OK",
                                json!({
                                    "choices": [{"message": {"role": "assistant", "content": plan.to_string()}}]
                                })
                                .to_string(),
                            )
                        } else {
                            ("500 Internal Server Error", "{\"error\":\"upstream outage\"}".to_string())
                        }
                    };
                    let resp = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let mut session = open_isolated_session(dir_fb.path(), true);
    // Verify legacy_indexed_meshes_active flag round-trip on builtin cabin chat turn
    let cabin_turn = session
        .run_agent_chat_turn(
            Some("cabin-local"),
            Some("builtin_planner"),
            None,
            None,
            "spawn a wooden cabin",
            None,
            true,
            4,
            true,
            true,
        )
        .unwrap();
    assert_eq!(cabin_turn["rounds"], 1);
    assert!(session.legacy_indexed_meshes_active());
    let cabin_rb = session.abort_or_rollback_chat_session("cabin-local", false).unwrap();
    assert_eq!(cabin_rb["rolled_back"], true);
    assert!(!session.legacy_indexed_meshes_active());

    // Now test live-LLM round-0 tool call + round-1 HTTP 500 fallback
    session
        .call_tool(
            "native_ai_accounts",
            json!({
                "action": "sign_in",
                "provider": "openai_codex",
                "api_key": "sk-fb-test-1234",
                "endpoint": format!("http://{mock_addr}/v1"),
            }),
        )
        .unwrap();
    let fb_turn = session
        .run_agent_chat_turn(
            Some("fb-sess"),
            Some("openai_codex"),
            None,
            None,
            "add dramatic warm point lights",
            None,
            true,
            4,
            true,
            true,
        )
        .unwrap();
    assert_eq!(fb_turn["ok"], true);
    assert_eq!(fb_turn["fallback"], true);
    assert_eq!(fb_turn["rounds"], 2, "must short-circuit on round 1 after tool already executed");
    assert_eq!(
        fb_turn["executed_tools"].as_array().unwrap().len(),
        1,
        "round-0 tool must not be re-executed on fallback round 1"
    );
    let fb_rb = session.abort_or_rollback_chat_session("fb-sess", false).unwrap();
    assert_eq!(fb_rb["rolled_back"], true);

    stop.store(true, Ordering::Relaxed);
    let _ = mock_thread.join();
}

#[test]
fn curl_bytes_rejects_non_http_schemes_and_file_redirects() {
    let err_file = aether_host::ai_hub::curl_bytes(
        "GET",
        "file:///C:/Windows/win.ini",
        &[],
        None,
        5,
    )
    .expect_err("file:// scheme must be rejected");
    assert!(
        err_file.contains("unsupported URL scheme"),
        "unexpected error for file://: {err_file}"
    );

    let err_ftp = aether_host::ai_hub::curl_bytes(
        "GET",
        "ftp://127.0.0.1/secret.bin",
        &[],
        None,
        5,
    )
    .expect_err("ftp:// scheme must be rejected");
    assert!(err_ftp.contains("unsupported URL scheme"));

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = stream.read(&mut buf);
            let resp = "HTTP/1.1 302 Found\r\nLocation: file:///C:/Windows/win.ini\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });

    let err_redir = aether_host::ai_hub::curl_bytes(
        "GET",
        &format!("http://{addr}/redirect"),
        &[],
        None,
        5,
    )
    .expect_err("HTTP 302 redirect to file:// must be blocked by --proto-redir =http,https");
    assert!(
        !err_redir.is_empty(),
        "redirect to file:// should yield a curl protocol error"
    );
    let _ = srv.join();
}

#[test]
fn wav_and_hdr_tx_rollback_and_post_commit_undo_redo_parity() {
    let dir = TempDirGuard::new("wav_hdr_undo");
    let wav_path = dir.path().join("boom.wav");
    let hdr_path = dir.path().join("sky.hdr");
    fs::write(&wav_path, build_minimal_wav_bytes()).unwrap();
    fs::write(&hdr_path, build_minimal_hdr_bytes()).unwrap();

    let mut session = open_isolated_session(dir.path(), false);
    assert_eq!(session.audio().sources().len(), 0);
    assert!(session.custom_hdr_env().is_none());

    // 1. Explicit begin_tx -> .wav import -> rollback must clear AudioEngine sources & entity
    let tx_id = session
        .call_tool("begin_tx", json!({ "label": "wav_rb_test" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    let wav_rep = session
        .import_generated_asset_to_scene(
            "BoomSfx",
            &wav_path.to_string_lossy(),
            [1.0, 2.0, -1.0],
            vec!["ai_generated".into()],
        )
        .unwrap();
    assert_eq!(wav_rep["imported"], true);
    assert_eq!(session.audio().sources().len(), 1);
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("BoomSfx"))
        .is_some());

    session
        .call_tool("rollback", json!({ "tx_id": tx_id }))
        .unwrap();
    assert_eq!(
        session.audio().sources().len(),
        0,
        "rollback must remove AudioSource added during tx"
    );
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("BoomSfx"))
        .is_none());

    // 2. Standalone .wav & .hdr imports -> unified_undo x2 -> unified_redo x2
    session
        .import_generated_asset_to_scene(
            "StandWav",
            &wav_path.to_string_lossy(),
            [0.0, 1.0, 0.0],
            vec![],
        )
        .unwrap();
    assert_eq!(session.audio().sources().len(), 1);

    session
        .import_generated_asset_to_scene(
            "StandHdr",
            &hdr_path.to_string_lossy(),
            [0.0, 0.0, 0.0],
            vec![],
        )
        .unwrap();
    assert!(session.custom_hdr_env().is_some());

    // Undo HDR
    let u1 = session.call_tool("unified_undo", json!({})).unwrap();
    assert_eq!(u1["applied"], true);
    assert!(
        session.custom_hdr_env().is_none(),
        "unified_undo must clear custom_hdr_env"
    );
    assert_eq!(session.audio().sources().len(), 1);

    // Undo WAV
    let u2 = session.call_tool("unified_undo", json!({})).unwrap();
    assert_eq!(u2["applied"], true);
    assert_eq!(
        session.audio().sources().len(),
        0,
        "unified_undo must remove standalone WAV AudioSource"
    );
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("StandWav"))
        .is_none());

    // Redo WAV
    let r1 = session.call_tool("unified_redo", json!({})).unwrap();
    assert_eq!(r1["applied"], true);
    assert_eq!(session.audio().sources().len(), 1);
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("StandWav"))
        .is_some());
    assert!(session.custom_hdr_env().is_none());

    // Redo HDR
    let r2 = session.call_tool("unified_redo", json!({})).unwrap();
    assert_eq!(r2["applied"], true);
    assert!(
        session.custom_hdr_env().is_some(),
        "unified_redo must restore custom_hdr_env"
    );
}

#[test]
fn additive_glb_preserves_entities_distinct_textures_and_clears_all_on_boot_playable() {
    let dir = TempDirGuard::new("additive_glb_tex");
    let glb_red = dir.path().join("red.glb");
    let glb_blue = dir.path().join("blue.glb");
    fs::write(&glb_red, build_textured_glb_bytes([255, 0, 0, 255])).unwrap();
    fs::write(&glb_blue, build_textured_glb_bytes([0, 0, 255, 255])).unwrap();

    let mut session = open_isolated_session(dir.path(), false);
    session
        .import_generated_asset_to_scene(
            "GlbFirst",
            &glb_red.to_string_lossy(),
            [-1.0, 0.0, 0.0],
            vec!["ai_generated".into()],
        )
        .unwrap();
    session
        .import_generated_asset_to_scene(
            "GlbSecond",
            &glb_blue.to_string_lossy(),
            [1.0, 0.0, 0.0],
            vec!["ai_generated".into()],
        )
        .unwrap();

    let eid1 = session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("GlbFirst"))
        .expect("GlbFirst must still exist");
    let eid2 = session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("GlbSecond"))
        .expect("GlbSecond must exist");
    assert!(
        session.unified_bridge().imported_entity_ids().contains(&eid1),
        "GlbFirst must remain tracked in imported_entity_ids"
    );
    assert!(
        session.unified_bridge().imported_entity_ids().contains(&eid2),
        "GlbSecond must be tracked in imported_entity_ids"
    );

    let tex_key_for = |eid| -> String {
        let mat_id = session.unified_bridge().scene.get(eid).unwrap().material.unwrap();
        session
            .unified_bridge()
            .scene
            .materials
            .get(&mat_id)
            .unwrap()
            .textures
            .get("base_color")
            .unwrap()
            .clone()
    };
    let k1 = tex_key_for(eid1);
    let k2 = tex_key_for(eid2);
    assert_ne!(k1, k2, "sequential additive GLBs must use distinct texture keys");
    assert!(k1.starts_with("imported:batch:"));
    assert!(k2.starts_with("imported:batch:"));

    let t1 = session.unified_bridge().cached_texture(&k1).unwrap();
    let t2 = session.unified_bridge().cached_texture(&k2).unwrap();
    assert_ne!(t1.handle, t2.handle);
    assert_eq!(&t1.rgba[0..4], &[255, 0, 0, 255], "GlbFirst red texture must not be overwritten");
    assert_eq!(&t2.rgba[0..4], &[0, 0, 255, 255], "GlbSecond blue texture must be intact");

    session
        .call_tool("boot_playable", json!({ "goal": "reset arena" }))
        .unwrap();
    assert!(
        session
            .unified_bridge()
            .lookup_entity_by_name_or_id(None, Some("GlbFirst"))
            .is_none(),
        "boot_playable must delete GlbFirst via clear_imported"
    );
    assert!(
        session
            .unified_bridge()
            .lookup_entity_by_name_or_id(None, Some("GlbSecond"))
            .is_none(),
        "boot_playable must delete GlbSecond via clear_imported"
    );
}

#[test]
fn premature_asset_import_409_poll_timeout_error_and_safe_chat_rollback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mock_addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).ok();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let mock_thread = thread::spawn(move || {
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut req_line = String::new();
                    let _ = reader.read_line(&mut req_line);
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0
                            || line == "\r\n"
                            || line == "\n"
                        {
                            break;
                        }
                    }
                    let body = if method == "POST" && path.ends_with("/text-to-3d") {
                        json!({ "result": "slow_task_99" }).to_string()
                    } else {
                        thread::sleep(Duration::from_millis(120));
                        json!({ "status": "IN_PROGRESS" }).to_string()
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });

    let dir = TempDirGuard::new("early_import_and_rb");
    let session = open_isolated_session(dir.path(), true);
    let probe = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = probe.local_addr().unwrap().to_string();
    drop(probe);

    let addr_srv = addr.clone();
    let srv_handle = thread::spawn(move || serve_http(session, &addr_srv));
    wait_for_http_ready(&addr);

    let (st, _) = http_request(
        &addr,
        "POST",
        "/api/ai/accounts/sign_in",
        Some(&json!({
            "provider": "meshy",
            "api_key": "meshy-slow-key-1234",
            "endpoint": format!("http://{mock_addr}/meshy/v2")
        })),
    );
    assert_eq!(st, 200);

    // 1. Start async job with 1s timeout and immediately try POST /api/ai/assets/import -> must return 409!
    let (st, gen_resp) = http_request(
        &addr,
        "POST",
        "/api/ai/assets/generate",
        Some(&json!({
            "provider": "meshy",
            "prompt": "Slow statue",
            "poll_timeout_s": 1
        })),
    );
    assert_eq!(st, 200);
    let jid = gen_resp["job_id"].as_str().unwrap().to_string();

    let (imp_st, imp_resp) = http_request(
        &addr,
        "POST",
        "/api/ai/assets/import",
        Some(&json!({ "job_id": jid })),
    );
    assert_eq!(imp_st, 409, "premature import must return 409 Conflict, got {imp_resp}");
    assert_eq!(imp_resp["ok"], false);
    assert_eq!(imp_resp["pending"], true);
    assert_eq!(imp_resp["imported"], false);

    // 2. Wait for poll timeout -> status must report Failed with "timed out"
    let t0 = Instant::now();
    let mut timed_out_err: Option<String> = None;
    while t0.elapsed() < Duration::from_secs(6) {
        let (_, st_resp) =
            http_request(&addr, "GET", &format!("/api/ai/assets/status?job_id={jid}"), None);
        if let Some(err) = st_resp["job"]["status"]["failed"]["error"].as_str() {
            timed_out_err = Some(err.to_string());
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    let err_msg = timed_out_err.expect("job should transition to failed on poll timeout");
    assert!(
        err_msg.contains("timed out"),
        "timeout error must mention 'timed out', got: {err_msg}"
    );

    // 3. Safe chat rollback guard: chat turn -> newer unrelated scene edit -> rollback must error
    //    and NOT undo the newer scene edit!
    let (st, _) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/sessions",
        Some(&json!({ "session_id": "rb-guard-sess", "provider": "builtin_planner" })),
    );
    assert_eq!(st, 200);
    let (st, _) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/turn",
        Some(&json!({
            "session_id": "rb-guard-sess",
            "prompt": "add dramatic warm point lights"
        })),
    );
    assert_eq!(st, 200);

    let (st, _) = http_request(
        &addr,
        "POST",
        "/aether/call",
        Some(&json!({
            "tool": "native_scene_graph",
            "args": { "action": "spawn", "name": "NewerUnrelatedProp", "pos": [2.0, 0.0, 2.0] }
        })),
    );
    assert_eq!(st, 200);

    let (rb_st, rb_err) = http_request(
        &addr,
        "POST",
        "/api/ai/chat/rollback",
        Some(&json!({ "session_id": "rb-guard-sess" })),
    );
    assert_eq!(rb_st, 400, "rollback after newer edit must fail, got {rb_err}");
    assert_eq!(rb_err["ok"], false);

    // Confirm NewerUnrelatedProp is still present in the scene!
    let (st, inspect) = http_request(
        &addr,
        "POST",
        "/aether/call",
        Some(&json!({
            "tool": "native_scene_graph",
            "args": { "action": "inspect" }
        })),
    );
    assert_eq!(st, 200);
    assert!(
        inspect.to_string().contains("NewerUnrelatedProp"),
        "NewerUnrelatedProp must NOT be undone by stale session rollback"
    );

    let _ = http_request(
        &addr,
        "POST",
        "/aether/call",
        Some(&json!({ "tool": "shutdown", "args": {} })),
    );
    srv_handle.join().unwrap().unwrap();
    stop.store(true, Ordering::Relaxed);
    let _ = mock_thread.join();
}

fn build_skinned_glb_without_normal_texture_bytes() -> Vec<u8> {
    let mut bin_chunk = Vec::with_capacity(304);
    let positions: [f32; 9] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    let normals: [f32; 9] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let uvs: [f32; 6] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0];
    let joints: [u16; 12] = [0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0];
    let weights: [f32; 12] = [
        0.75, 0.25, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 0.25, 0.75, 0.0, 0.0,
    ];
    let indices: [u16; 3] = [0, 1, 2];
    let ibm: [f32; 32] = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];

    for f in positions {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in normals {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for f in uvs {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }
    for j in joints {
        bin_chunk.extend_from_slice(&j.to_le_bytes());
    }
    for w in weights {
        bin_chunk.extend_from_slice(&w.to_le_bytes());
    }
    for i in indices {
        bin_chunk.extend_from_slice(&i.to_le_bytes());
    }
    bin_chunk.extend_from_slice(&[0u8, 0u8]);
    let ibm_offset = bin_chunk.len();
    for f in ibm {
        bin_chunk.extend_from_slice(&f.to_le_bytes());
    }

    let gltf_json = json!({
        "asset": {"version": "2.0", "generator": "aether-m33-skinned-no-norm"},
        "scene": 0,
        "scenes": [{"nodes": [0, 1]}],
        "nodes": [
            {"name": "SkinnedNoNormNode", "mesh": 0, "skin": 0},
            {"name": "RootJoint", "children": [2]},
            {"name": "TipJoint", "translation": [0.0, 1.0, 0.0]}
        ],
        "skins": [{
            "inverseBindMatrices": 6,
            "joints": [1, 2]
        }],
        "meshes": [{
            "name": "SkinnedNoNormMesh",
            "primitives": [{
                "attributes": {
                    "POSITION": 0,
                    "NORMAL": 1,
                    "TEXCOORD_0": 2,
                    "JOINTS_0": 3,
                    "WEIGHTS_0": 4
                },
                "indices": 5,
                "material": 0,
                "mode": 4
            }]
        }],
        "materials": [{
            "name": "SkinnedNoNormMat",
            "pbrMetallicRoughness": {
                "baseColorFactor": [0.3, 0.8, 0.5, 1.0],
                "metallicFactor": 0.1,
                "roughnessFactor": 0.6
            }
        }],
        "buffers": [{"byteLength": bin_chunk.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36, "target": 34962},
            {"buffer": 0, "byteOffset": 72, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 96, "byteLength": 24, "target": 34962},
            {"buffer": 0, "byteOffset": 120, "byteLength": 48, "target": 34962},
            {"buffer": 0, "byteOffset": 168, "byteLength": 6, "target": 34963},
            {"buffer": 0, "byteOffset": ibm_offset, "byteLength": 128}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5123, "count": 3, "type": "VEC4"},
            {"bufferView": 4, "componentType": 5126, "count": 3, "type": "VEC4"},
            {"bufferView": 5, "componentType": 5123, "count": 3, "type": "SCALAR"},
            {"bufferView": 6, "componentType": 5126, "count": 2, "type": "MAT4"}
        ]
    });
    let mut json_bytes = serde_json::to_vec(&gltf_json).unwrap();
    while !json_bytes.len().is_multiple_of(4) {
        json_bytes.push(b' ');
    }
    let total_len = (12 + 8 + json_bytes.len() + 8 + bin_chunk.len()) as u32;
    let mut out = Vec::with_capacity(total_len as usize);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&total_len.to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin_chunk.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\x00");
    out.extend_from_slice(&bin_chunk);
    out
}

#[test]
fn untracked_unified_scene_undo_redo_preserves_prior_aux_state() {
    let dir = TempDirGuard::new("untracked_aux_preserve");
    let mut core = HostCore::open_offline_with_paths(
        AppConfig {
            width: 128,
            height: 72,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        },
        dir.path().join("vault.json"),
        dir.path().join("cache"),
    )
    .expect("HostCore::open_offline_with_paths");

    // 1. Tracked aux-only transaction adding a point light
    let tx_pl = core.begin_tx("add_point_light").unwrap();
    core.call_tool(
        "native_set_point_lights",
        json!({
            "add": {
                "position": [2.0, 3.0, -1.0],
                "color": [1.0, 0.7, 0.3],
                "intensity": 14.0,
                "radius": 12.0
            }
        }),
    )
    .unwrap();
    core.commit_tx(tx_pl).unwrap();
    assert_eq!(
        core.call_tool("native_render_status", json!({})).unwrap()["point_light_count"],
        1
    );

    // 2. Direct untracked UnifiedScene mutation bypassing HostCore::begin_tx
    {
        let scene = &mut core.unified_mut().scene;
        let direct_tx = scene.begin_tx("direct_spawn");
        scene.spawn("DirectPlBox");
        scene.commit(direct_tx).unwrap();
    }
    assert!(core
        .unified()
        .lookup_entity_by_name_or_id(None, Some("DirectPlBox"))
        .is_some());

    // 3. Undo must undo DirectPlBox WITHOUT wiping earlier point_light_count
    let undo_1 = core.undo().unwrap();
    assert_eq!(undo_1["applied"], true);
    assert!(
        core.unified()
            .lookup_entity_by_name_or_id(None, Some("DirectPlBox"))
            .is_none(),
        "DirectPlBox must be undone"
    );
    assert_eq!(
        core.call_tool("native_render_status", json!({})).unwrap()["point_light_count"],
        1,
        "undoing an untracked UnifiedScene edit must preserve prior point_light_count"
    );

    // 4. Redo DirectPlBox must also preserve point_light_count, and two undos reach 0 point lights
    let redo_1 = core.redo().unwrap();
    assert_eq!(redo_1["applied"], true);
    assert!(core
        .unified()
        .lookup_entity_by_name_or_id(None, Some("DirectPlBox"))
        .is_some());
    assert_eq!(
        core.call_tool("native_render_status", json!({})).unwrap()["point_light_count"],
        1
    );
    core.undo().unwrap();
    core.undo().unwrap();
    assert_eq!(
        core.call_tool("native_render_status", json!({})).unwrap()["point_light_count"],
        0
    );

    // 5. Same preservation check for legacy_indexed_meshes_active
    let tx_bldg = core.begin_tx("pbr_cabin").unwrap();
    core.call_tool(
        "native_generate_pbr_building",
        json!({ "kind": "cabin", "upload_gpu": true, "texture_dim": 64 }),
    )
    .unwrap();
    core.commit_tx(tx_bldg).unwrap();
    assert!(core.session().legacy_indexed_meshes_active());

    {
        let scene = &mut core.unified_mut().scene;
        let direct_tx = scene.begin_tx("direct_spawn_after_cabin");
        scene.spawn("DirectCabinBox");
        scene.commit(direct_tx).unwrap();
    }
    core.undo().unwrap();
    assert!(core
        .unified()
        .lookup_entity_by_name_or_id(None, Some("DirectCabinBox"))
        .is_none());
    assert!(
        core.session().legacy_indexed_meshes_active(),
        "undoing untracked UnifiedScene edit must preserve legacy_indexed_meshes_active"
    );
}

#[test]
fn unified_redo_preserves_and_restores_legacy_indexed_meshes() {
    let dir = TempDirGuard::new("redo_legacy_indexed");
    let mut session = open_isolated_gpu_session(dir.path(), false);

    session
        .call_tool(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "BoxBeforeBuilding",
                "pos": [0.0, 0.5, 0.0]
            }),
        )
        .unwrap();
    assert!(!session.legacy_indexed_meshes_active());
    assert!(session.renderer().is_bindless_active());

    let tx = session
        .call_tool("begin_tx", json!({ "label": "cabin_gpu" }))
        .unwrap()["tx_id"]
        .as_u64()
        .unwrap();
    let cabin = session
        .call_tool(
            "native_generate_pbr_building",
            json!({ "kind": "cabin", "upload_gpu": true, "texture_dim": 64 }),
        )
        .unwrap();
    session
        .call_tool("commit", json!({ "tx_id": tx }))
        .unwrap();
    let cabin_parts = cabin["parts"].as_u64().unwrap();
    let cabin_tris = cabin["triangles"].as_u64().unwrap();
    assert_eq!(cabin_parts, 3);
    assert!(cabin_tris > 12);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    // Render, capture PNG, and run capture_diagnostic while cabin is active
    let f1 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(f1["gpu"], true);
    assert_eq!(f1["instances"], cabin_parts);
    assert_eq!(f1["triangles"], cabin_tris);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    let cap1 = session
        .call_tool("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert!(cap1["png_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    let diag1 = session
        .call_tool("capture_diagnostic", json!({ "mode": "beauty" }))
        .unwrap();
    assert_eq!(diag1["ok"], true);
    assert!(diag1["png_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    // Undo cabin -> legacy_indexed_meshes_active becomes false; BoxBeforeBuilding remains (12 tris)
    let u1 = session.call_tool("unified_undo", json!({})).unwrap();
    assert_eq!(u1["applied"], true);
    assert!(!session.legacy_indexed_meshes_active());
    assert!(session.renderer().is_bindless_active());
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("BoxBeforeBuilding"))
        .is_some());
    let f_box = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(f_box["triangles"], 12);

    // Undo BoxBeforeBuilding
    let u2 = session.call_tool("unified_undo", json!({})).unwrap();
    assert_eq!(u2["applied"], true);
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("BoxBeforeBuilding"))
        .is_none());

    // Redo BoxBeforeBuilding
    let r1 = session.call_tool("unified_redo", json!({})).unwrap();
    assert_eq!(r1["applied"], true);
    assert!(session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("BoxBeforeBuilding"))
        .is_some());
    assert!(!session.legacy_indexed_meshes_active());
    assert!(session.renderer().is_bindless_active());

    // Redo cabin -> legacy_indexed_meshes_active & GPU payload restored across render/capture/diag/inspect
    let r2 = session.call_tool("unified_redo", json!({})).unwrap();
    assert_eq!(r2["applied"], true);
    assert!(
        session.legacy_indexed_meshes_active(),
        "unified_redo must preserve legacy_indexed_meshes_active and GPU payload"
    );
    assert!(!session.renderer().is_bindless_active());

    session
        .call_tool("native_scene_graph", json!({ "action": "inspect" }))
        .unwrap();
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    let f2 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(f2["gpu"], true);
    assert_eq!(f2["instances"], cabin_parts);
    assert_eq!(f2["triangles"], cabin_tris);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    let cap2 = session
        .call_tool("native_capture_png", json!({ "frames": 1 }))
        .unwrap();
    assert!(cap2["png_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    let diag2 = session
        .call_tool("capture_diagnostic", json!({ "mode": "albedo" }))
        .unwrap();
    assert_eq!(diag2["ok"], true);
    assert!(diag2["png_bytes"].as_u64().unwrap_or(0) > 0);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());

    // Transition from legacy mode back to UnifiedScene via native_scene_graph("spawn"), then undo/redo
    session
        .call_tool(
            "native_scene_graph",
            json!({
                "action": "spawn",
                "name": "BoxAfterBuilding",
                "pos": [2.0, 0.5, 0.0]
            }),
        )
        .unwrap();
    assert!(!session.legacy_indexed_meshes_active());
    assert!(session.renderer().is_bindless_active());

    let u3 = session.call_tool("unified_undo", json!({})).unwrap();
    assert_eq!(u3["applied"], true);
    assert!(session.legacy_indexed_meshes_active());
    assert!(!session.renderer().is_bindless_active());
    let f3 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(f3["instances"], cabin_parts);
    assert_eq!(f3["triangles"], cabin_tris);

    let r3 = session.call_tool("unified_redo", json!({})).unwrap();
    assert_eq!(r3["applied"], true);
    assert!(!session.legacy_indexed_meshes_active());
    assert!(session.renderer().is_bindless_active());
}

#[test]
fn skinned_glb_without_normal_texture_registers_on_vulkan_gpu() {
    let dir = TempDirGuard::new("skinned_no_norm");
    let glb_path_a = dir.path().join("skinned_no_norm_a.glb");
    let glb_path_b = dir.path().join("skinned_no_norm_b.glb");
    let glb_bytes = build_skinned_glb_without_normal_texture_bytes();
    fs::write(&glb_path_a, &glb_bytes).unwrap();
    fs::write(&glb_path_b, &glb_bytes).unwrap();

    let expected_joints: [[u16; 4]; 3] = [[0, 1, 0, 0], [0, 1, 0, 0], [1, 0, 0, 0]];
    let expected_weights: [[f32; 4]; 3] = [
        [0.75, 0.25, 0.0, 0.0],
        [0.5, 0.5, 0.0, 0.0],
        [0.25, 0.75, 0.0, 0.0],
    ];

    let mut session = open_isolated_gpu_session(dir.path(), false);
    let rep_a = session
        .import_generated_asset_to_scene(
            "SkinNoNormA",
            &glb_path_a.to_string_lossy(),
            [-1.5, 0.0, 0.0],
            vec!["rigged".into()],
        )
        .unwrap();
    assert_eq!(rep_a["imported"], true);

    let rep_b = session
        .import_generated_asset_to_scene(
            "SkinNoNormB",
            &glb_path_b.to_string_lossy(),
            [1.5, 0.0, 0.0],
            vec!["rigged".into()],
        )
        .unwrap();
    assert_eq!(rep_b["imported"], true);

    let eid_a = session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("SkinNoNormA"))
        .expect("imported skinned entity A must exist");
    let eid_b = session
        .unified_bridge()
        .lookup_entity_by_name_or_id(None, Some("SkinNoNormB"))
        .expect("imported skinned entity B must exist");

    for eid in [eid_a, eid_b] {
        assert!(
            session
                .unified_bridge()
                .scene
                .get(eid)
                .unwrap()
                .skeleton_pose
                .is_some(),
            "imported entity must retain skeleton_pose"
        );
        assert!(
            session
                .unified_bridge()
                .registered_skinned_snapshot()
                .contains(&eid.0),
            "skinned GLB without normalTexture must register in GPU skinning set"
        );
        let (joints, weights) = session
            .unified_bridge()
            .stashed_skinned_binding(eid.0)
            .expect("stashed skinning weights must exist");
        assert_eq!(joints, &expected_joints);
        assert_eq!(weights, &expected_weights);
    }

    let frame1 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(frame1["gpu"], true);
    assert_eq!(frame1["triangles"], 2);
    assert_eq!(session.renderer().skinning_stats().active_skinned_meshes, 2);
    assert_eq!(session.renderer().skinning_stats().skinned_vertices, 6);

    // Undo both imports -> GPU skinned meshes unregistered cleanly
    session.call_tool("unified_undo", json!({})).unwrap();
    session.call_tool("unified_undo", json!({})).unwrap();
    assert!(session
        .unified_bridge()
        .registered_skinned_snapshot()
        .is_empty());
    assert_eq!(session.renderer().skinning_stats().active_skinned_meshes, 0);

    // Redo both imports -> exact 1-triangle meshes & real joints/weights restored (NOT 24-tri cube fallback!)
    session.call_tool("unified_redo", json!({})).unwrap();
    session.call_tool("unified_redo", json!({})).unwrap();
    let frame2 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(frame2["gpu"], true);
    assert_eq!(frame2["triangles"], 2);
    assert_eq!(session.renderer().skinning_stats().active_skinned_meshes, 2);
    assert_eq!(session.renderer().skinning_stats().skinned_vertices, 6);
    for eid in [eid_a, eid_b] {
        assert!(session
            .unified_bridge()
            .registered_skinned_snapshot()
            .contains(&eid.0));
        let (joints, weights) = session
            .unified_bridge()
            .stashed_skinned_binding(eid.0)
            .expect("stashed skinning weights must survive undo/redo");
        assert_eq!(joints, &expected_joints);
        assert_eq!(weights, &expected_weights);
    }

    // boot_playable cleans up GPU skinned meshes, and unified_undo restores them cleanly from stash
    session
        .call_tool("boot_playable", json!({ "goal": "cleanup_check" }))
        .unwrap();
    assert!(session
        .unified_bridge()
        .registered_skinned_snapshot()
        .is_empty());
    assert_eq!(session.renderer().skinning_stats().active_skinned_meshes, 0);

    session.call_tool("unified_undo", json!({})).unwrap();
    let frame3 = session
        .call_tool("native_render_frame", json!({ "frames": 1 }))
        .unwrap();
    assert_eq!(frame3["gpu"], true);
    assert_eq!(frame3["triangles"], 2);
    assert_eq!(session.renderer().skinning_stats().active_skinned_meshes, 2);
    assert_eq!(session.renderer().skinning_stats().skinned_vertices, 6);
}
