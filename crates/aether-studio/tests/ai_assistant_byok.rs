use aether_host::{AiHub, AssetGenJobStatus, PROVIDER_CATALOG};
use aether_studio::{
    AiAssistantSubsystem, AiFocusField, BackendPreference, MockDialogBridge, StudioApp,
    StudioConfig, StudioTab, UiInputState,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn temp_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "aether_studio_test_{name}_{}_{}",
        std::process::id(),
        nanos
    ));
    std::fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[derive(Debug, Clone)]
struct RecordedReq {
    provider: String,
    method: String,
    path: String,
    body: Value,
}

struct MockByokServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedReq>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockByokServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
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
                        Self::serve(&mut stream, &base_clone, &reqs_ref, &mut meshy_polls);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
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
        let p = match provider {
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
        format!("{}{p}", self.base_url)
    }

    fn serve(
        stream: &mut TcpStream,
        base_url: &str,
        reqs: &Arc<Mutex<Vec<RecordedReq>>>,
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
        let path = full_path.split('?').next().unwrap_or(&full_path).to_string();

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
        let mut body_bytes = vec![0u8; content_len];
        if content_len > 0 {
            let _ = reader.read_exact(&mut body_bytes);
        }
        let body: Value = serde_json::from_slice(&body_bytes).unwrap_or(Value::Null);
        let _ = headers;

        let provider = if path.starts_with("/openai") {
            "openai_codex"
        } else if path.starts_with("/anthropic") {
            "anthropic_claude"
        } else if path.starts_with("/gemini") {
            "google_gemini"
        } else if path.starts_with("/ollama") {
            "local_ollama"
        } else if path.starts_with("/meshy") {
            "meshy"
        } else if path.starts_with("/tripo") {
            "tripo"
        } else if path.starts_with("/rodin") {
            "rodin"
        } else if path.starts_with("/elevenlabs") {
            "elevenlabs"
        } else if path.starts_with("/skybox") {
            "skybox"
        } else {
            "files"
        }
        .to_string();

        reqs.lock().unwrap().push(RecordedReq {
            provider: provider.clone(),
            method: method.clone(),
            path: path.clone(),
            body: body.clone(),
        });

        let mut content_type = "application/json";
        let resp_bytes: Vec<u8> = match (provider.as_str(), method.as_str(), path.as_str()) {
            ("openai_codex", "GET", "/openai/v1/models") => {
                serde_json::to_vec(&json!({ "data": [{"id": "gpt-5.2-codex"}] })).unwrap()
            }
            ("openai_codex", "POST", "/openai/v1/chat/completions") => {
                let has_tool_result = body["messages"].as_array().is_some_and(|arr| {
                    arr.iter().any(|m| {
                        m["content"]
                            .as_str()
                            .is_some_and(|c| c.contains("[Tool Result:"))
                    })
                });
                if !has_tool_result {
                    serde_json::to_vec(&json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": serde_json::to_string(&json!({
                                    "reply": "Spawning crate and grounding it.",
                                    "done": false,
                                    "tool_calls": [
                                        {
                                            "tool": "native_scene_graph",
                                            "args": {
                                                "action": "spawn",
                                                "name": "AiMockCrate",
                                                "kind": "primitive:cube",
                                                "pos": [1.5, 2.0, 0.0]
                                            }
                                        },
                                        {
                                            "tool": "place_on_ground",
                                            "args": {
                                                "name": "AiMockCrate"
                                            }
                                        }
                                    ]
                                })).unwrap()
                            }
                        }]
                    }))
                    .unwrap()
                } else {
                    serde_json::to_vec(&json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": "{\"reply\":\"AiMockCrate spawned and placed on ground.\",\"done\":true,\"tool_calls\":[]}"
                            }
                        }]
                    }))
                    .unwrap()
                }
            }
            ("anthropic_claude", "GET", "/anthropic/v1/models") => {
                serde_json::to_vec(&json!({ "data": [{"id": "claude-sonnet-4-5"}] })).unwrap()
            }
            ("anthropic_claude", "POST", "/anthropic/v1/messages") => serde_json::to_vec(&json!({
                "content": [{
                    "type": "text",
                    "text": "{\"reply\":\"Claude turn complete.\",\"tool_calls\":[]}"
                }]
            }))
            .unwrap(),
            ("google_gemini", "GET", "/gemini/v1beta/models") => {
                serde_json::to_vec(&json!({ "models": [{"name": "models/gemini-2.5-pro"}] }))
                    .unwrap()
            }
            ("google_gemini", "POST", p) if p.contains(":generateContent") => {
                serde_json::to_vec(&json!({
                    "candidates": [{
                        "content": {
                            "parts": [{
                                "text": "{\"reply\":\"Gemini turn complete.\",\"tool_calls\":[]}"
                            }]
                        }
                    }]
                }))
                .unwrap()
            }
            ("local_ollama", "GET", "/ollama/v1/models") => {
                serde_json::to_vec(&json!({ "data": [{"id": "qwen2.5-coder"}] })).unwrap()
            }
            ("local_ollama", "POST", "/ollama/v1/chat/completions") => serde_json::to_vec(&json!({
                "choices": [{
                    "message": {
                        "role": "assistant",
                        "content": "{\"reply\":\"Ollama turn complete.\",\"tool_calls\":[]}"
                    }
                }]
            }))
            .unwrap(),
            ("meshy", "POST", p) if p.ends_with("/text-to-3d") || p.ends_with("/image-to-3d") => {
                serde_json::to_vec(&json!({ "result": "meshy_task_1" })).unwrap()
            }
            ("meshy", "GET", p) if p.contains("/text-to-3d/") => {
                *meshy_polls += 1;
                if *meshy_polls < 2 {
                    serde_json::to_vec(&json!({ "status": "IN_PROGRESS", "progress": 50 })).unwrap()
                } else {
                    serde_json::to_vec(&json!({
                        "status": "SUCCEEDED",
                        "model_urls": { "glb": format!("{base_url}/files/mesh.glb") }
                    }))
                    .unwrap()
                }
            }
            ("tripo", "GET", "/tripo/v2/openapi/user/balance") => {
                serde_json::to_vec(&json!({ "code": 0, "data": { "balance": 1200 } })).unwrap()
            }
            ("tripo", "POST", "/tripo/v2/openapi/task") => {
                serde_json::to_vec(&json!({ "code": 0, "data": { "task_id": "tripo_1" } })).unwrap()
            }
            ("tripo", "GET", p) if p.contains("/task/") => serde_json::to_vec(&json!({
                "code": 0,
                "data": {
                    "status": "success",
                    "output": { "model": format!("{base_url}/files/mesh.glb") }
                }
            }))
            .unwrap(),
            ("rodin", "POST", "/rodin/v2/rodin") => {
                serde_json::to_vec(&json!({ "uuid": "rodin_1", "jobs": { "subscription_key": "sub_1" } })).unwrap()
            }
            ("rodin", "POST", "/rodin/v2/status") => {
                serde_json::to_vec(&json!({ "status": "Done", "jobs": [{"status": "Done"}] }))
                    .unwrap()
            }
            ("rodin", "POST", "/rodin/v2/download") => serde_json::to_vec(&json!({
                "list": [{ "name": "model.glb", "url": format!("{base_url}/files/mesh.glb") }]
            }))
            .unwrap(),
            ("elevenlabs", "GET", "/elevenlabs/v1/user/subscription") => {
                serde_json::to_vec(&json!({ "character_count": 100, "character_limit": 10000 }))
                    .unwrap()
            }
            ("elevenlabs", "POST", "/elevenlabs/v1/sound-generation") => {
                content_type = "audio/wav";
                build_minimal_wav()
            }
            ("skybox", "GET", "/skybox/v1/skybox/styles") => {
                serde_json::to_vec(&json!([{ "id": 1, "name": "Studio" }])).unwrap()
            }
            ("skybox", "POST", "/skybox/v1/skybox") => {
                serde_json::to_vec(&json!({ "id": 77, "status": "pending" })).unwrap()
            }
            ("skybox", "GET", p) if p.contains("/imagine/requests/") => serde_json::to_vec(&json!({
                "request": {
                    "id": 77,
                    "status": "complete",
                    "file_url": format!("{base_url}/files/sky.hdr")
                }
            }))
            .unwrap(),
            ("files", "GET", "/files/mesh.glb") => {
                content_type = "model/gltf-binary";
                build_minimal_glb()
            }
            ("files", "GET", "/files/sky.hdr") => {
                content_type = "application/octet-stream";
                build_minimal_hdr()
            }
            _ => serde_json::to_vec(&json!({ "ok": true })).unwrap(),
        };

        let header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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

fn build_minimal_glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for pos in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for f in pos {
            bin.extend_from_slice(&f.to_le_bytes());
        }
    }
    for idx in [0u16, 1, 2] {
        bin.extend_from_slice(&idx.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let json_str = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":6}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},{{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],"meshes":[{{"name":"AiGlb","primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}],"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}],"scene":0}}"#,
        bin.len()
    );
    let mut json_bytes = json_str.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    let total_len = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total_len);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total_len as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

fn build_minimal_wav() -> Vec<u8> {
    let samples = aether_core::audio::synth_sfx(aether_core::audio::SfxPreset::Chime, 48_000);
    let pcm: Vec<i16> = samples
        .iter()
        .take(2400)
        .flat_map(|&s| {
            let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
            [v, v]
        })
        .collect();
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&2u16.to_le_bytes()); // stereo
    out.extend_from_slice(&48_000u32.to_le_bytes());
    out.extend_from_slice(&(48_000u32 * 4).to_le_bytes());
    out.extend_from_slice(&4u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for s in pcm {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

fn build_minimal_hdr() -> Vec<u8> {
    let mut hdr = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 4 +X 8\n".to_vec();
    for _ in 0..(4 * 8) {
        hdr.extend_from_slice(&[140, 128, 120, 128]);
    }
    hdr
}

#[test]
fn ai_assistant_multi_turn_chat_11_providers_dpapi_and_async_byok_assets() {
    assert_eq!(PROVIDER_CATALOG.len(), 11);
    let server = MockByokServer::start();
    let dir = temp_test_dir("ai_assistant_byok");
    let vault_path = dir.join("vault.json");
    let cache_dir = dir.join("cache");

    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: false,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        &vault_path,
        &cache_dir,
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp with isolated vault");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");

    // 1. DPAPI Vault Sign-In across HTTP providers -> clear key buffer -> zero plaintext on disk
    let secrets = [
        ("openai_codex", "sk-test-openai-9911"),
        ("anthropic_claude", "sk-ant-test-8822"),
        ("google_gemini", "AIza-test-7733"),
        ("local_ollama", ""),
        ("meshy", "msy_test_6644"),
        ("tripo", "tsk_test_5533"),
        ("rodin", "rod_test_4422"),
        ("elevenlabs", "el_test_3311"),
        ("skybox", "sbx_test_2200"),
    ];
    app.with_ai_assistant(|ai_sub, host, ai_state| {
        assert_eq!(AiAssistantSubsystem::provider_catalog_ids().len(), 11);

        for (prov, secret) in secrets {
            ai_sub.key_input_buf = secret.to_string();
            let ep = server.endpoint_for(prov);
            ai_sub
                .sign_in_provider(host, prov, secret, Some(&ep), None, ai_state)
                .unwrap_or_else(|e| panic!("sign_in {prov}: {e}"));
            assert!(
                ai_sub.key_input_buf.is_empty(),
                "plaintext key buffer must be cleared immediately after sign_in"
            );
        }
        let bal = ai_sub
            .check_provider_balance(host, "tripo", ai_state)
            .expect("check tripo balance");
        assert_eq!(bal["ok"].as_bool(), Some(true));
    })
    .expect("AiAssistantSubsystem");

    assert!(vault_path.exists());
    assert!(
        !app.host.ai_hub().has_plaintext_keys_on_disk(),
        "DPAPI vault must contain zero plaintext API keys on disk"
    );
    let raw_vault = std::fs::read_to_string(&vault_path).expect("read vault");
    for (_, secret) in secrets {
        if !secret.is_empty() {
            assert!(
                !raw_vault.contains(secret),
                "raw secret '{secret}' leaked to vault on disk"
            );
        }
    }
    // Reload vault from disk in a fresh AiHub instance to confirm DPAPI round-trip
    let reloaded_hub = AiHub::new_with_paths(vault_path.clone(), cache_dir.clone());
    assert!(reloaded_hub.list_accounts_json()["providers"]
        .as_array()
        .is_some_and(|arr| arr.len() == 11));

    // 2. Multi-turn Agentic Chat + Tool Execution + Scene Sync + Rollback
    app.active_tab = StudioTab::AiAssistant;
    let pre_hash = app.host.unified().deterministic_scene_hash();
    let pre_count = app.host.unified().scene.len();

    // Type prompt via UiInputState::typed_chars on AiAssistant tab
    app.with_ai_assistant(|ai_sub, _host, ai_state| {
        ai_sub.select_provider("openai_codex", ai_state);
        ai_sub.focus_field = AiFocusField::Prompt;
    })
    .expect("AiAssistantSubsystem");
    let _ = app
        .step_headless_frame(
            UiInputState {
                typed_chars: "spawn crate".chars().collect(),
                enter: true,
                ..Default::default()
            },
            1.0 / 60.0,
        )
        .expect("submit typed prompt via enter");

    assert_eq!(
        app.host.unified().scene.len(),
        pre_count + 1,
        "2-round OpenAI mock tool call must spawn AiMockCrate"
    );
    let crate_ent = app
        .host
        .unified()
        .scene
        .entities
        .values()
        .find(|e| e.name == "AiMockCrate")
        .expect("AiMockCrate in UnifiedScene");
    assert!(
        (crate_ent.transform.translation[1] - 0.125).abs() < 0.25,
        "place_on_ground must place crate near ground_y=-0.375 (y={})",
        crate_ent.transform.translation[1]
    );
    assert!(
        app.outliner
            .build_rows(&app.host.unified().scene)
            .iter()
            .any(|r| r.name == "AiMockCrate"),
        "outliner must resync after AI chat scene mutation"
    );

    // Verify Rollback restores exact pre-turn hash
    app.with_ai_assistant(|ai_sub, host, ai_state| {
        ai_sub
            .rollback_chat_turn(host, ai_state)
            .expect("rollback chat turn");
    })
    .expect("AiAssistantSubsystem");
    assert_eq!(app.host.unified().deterministic_scene_hash(), pre_hash);

    // Also exercise Claude, Gemini, and Ollama turns cleanly
    for prov in ["anthropic_claude", "google_gemini", "local_ollama"] {
        app.with_ai_assistant(|ai_sub, host, ai_state| {
            ai_sub.select_provider(prov, ai_state);
            ai_state.pending_prompt = format!("hello {prov}");
            let report = ai_sub
                .send_chat_prompt(host, ai_state)
                .unwrap_or_else(|e| panic!("send_chat_prompt {prov}: {e}"));
            assert!(report.ok);
            assert!(!report.fallback, "{prov} should use mock HTTP server, not fallback");
        })
        .expect("AiAssistantSubsystem");
    }

    // 3. 1-Click Async BYOK Asset Generation (.glb Meshy, .wav ElevenLabs, .hdr Skybox) -> Scene & GPU sync
    let mut job_ids = Vec::new();
    app.with_ai_assistant(|ai_sub, host, ai_state| {
        for (prov, mode, prompt, pos) in [
            ("meshy", "text_to_3d", "battle helmet", [1.0, 0.5, 1.0]),
            ("elevenlabs", "sfx", "plasma chime", [-1.0, 0.5, 1.0]),
            ("skybox", "hdri_skybox", "alpine dusk", [0.0, 0.0, 0.0]),
        ] {
            ai_sub.select_provider(prov, ai_state);
            ai_sub.selected_asset_mode = mode.to_string();
            ai_sub.asset_prompt = prompt.to_string();
            let jid = ai_sub
                .start_asset_generation(host, ai_state, pos)
                .unwrap_or_else(|e| panic!("start_asset_generation {prov}: {e}"));
            job_ids.push(jid);
        }
    })
    .expect("AiAssistantSubsystem");

    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        let _ = app
            .step_headless_frame(UiInputState::default(), 1.0 / 60.0)
            .expect("step polling frame");
        let all_imported = job_ids.iter().all(|jid| {
            matches!(
                app.host.poll_asset_job(jid).map(|j| j.status),
                Some(AssetGenJobStatus::Imported { .. })
            )
        });
        if all_imported {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }

    for jid in &job_ids {
        let job = app.host.poll_asset_job(jid).expect("job exists");
        assert!(
            matches!(job.status, AssetGenJobStatus::Imported { .. }),
            "asset job {jid} did not finish importing: {:?}",
            job.status
        );
    }

    assert!(
        !app.host.session().audio().sources().is_empty(),
        "ElevenLabs .wav must register in AudioEngine"
    );
    assert!(
        app.host.session().custom_hdr_env().is_some(),
        "Skybox .hdr must populate custom_hdr_env"
    );
    app.sync_gpu().expect("sync HDRI & assets to GPU");

    // Validate UI hit regions on AiAssistant tab at 320x240..3840x2160
    for &[rw, rh] in &[[320u32, 240u32], [1280, 720], [1920, 1080], [3840, 2160]] {
        let layout = app.build_ui_and_handle_input(rw, rh, UiInputState::default(), 1.0 / 60.0);
        layout.validate().expect("layout valid");
        app.ui
            .validate_hit_regions_for_layout(&layout)
            .unwrap_or_else(|e| panic!("AiAssistant hit regions failed at {rw}x{rh}: {e}"));
        app.ui
            .validate_hit_regions()
            .unwrap_or_else(|e| panic!("AiAssistant self hit regions failed at {rw}x{rh}: {e}"));
    }

    // Sign out one provider cleanly
    app.with_ai_assistant(|ai_sub, host, ai_state| {
        ai_sub
            .sign_out_provider(host, "openai_codex", ai_state)
            .expect("sign out openai_codex");
    })
    .expect("AiAssistantSubsystem");

    // Verify mock server actually received multi-round OpenAI, Claude, Gemini, Ollama, Meshy, ElevenLabs, Skybox HTTP calls
    {
        let recorded = server.requests.lock().unwrap();
        let openai_posts = recorded
            .iter()
            .filter(|r| r.provider == "openai_codex" && r.method == "POST" && r.path == "/openai/v1/chat/completions")
            .count();
        assert!(openai_posts >= 2, "expected >=2 OpenAI multi-turn tool rounds, got {openai_posts}");
        assert!(recorded.iter().any(|r| r.provider == "anthropic_claude" && r.method == "POST"));
        assert!(recorded.iter().any(|r| r.provider == "google_gemini" && r.method == "POST"));
        assert!(recorded.iter().any(|r| r.provider == "local_ollama" && r.method == "POST"));
        assert!(recorded.iter().any(|r| r.provider == "meshy" && r.method == "POST" && r.body["prompt"].is_string()));
        assert!(recorded.iter().any(|r| r.provider == "elevenlabs" && r.method == "POST"));
        assert!(recorded.iter().any(|r| r.provider == "skybox" && r.method == "POST"));
    }

    drop(app);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ai_assistant_vault_targets_last_selected_provider_across_coding_and_asset() {
    let server = MockByokServer::start();
    let dir = temp_test_dir("ai_vault_target");
    let vault_path = dir.join("vault.json");
    let cache_dir = dir.join("cache");

    let cfg = StudioConfig {
        width: 1280,
        height: 720,
        backend: BackendPreference::Auto,
        workspace_dir: dir.clone(),
        offline: false,
        ..Default::default()
    };
    let mut app = StudioApp::new_with_paths(
        cfg,
        &vault_path,
        &cache_dir,
        Arc::new(MockDialogBridge::new()),
    )
    .expect("create StudioApp");
    app.viewport
        .open_offscreen(&app.config)
        .expect("open offscreen");
    app.active_tab = StudioTab::AiAssistant;

    app.with_ai_assistant(|ai_sub, host, ai_state| {
        ai_sub
            .sign_in_provider(
                host,
                "openai_codex",
                "sk-test-openai-1111",
                Some(&server.endpoint_for("openai_codex")),
                None,
                ai_state,
            )
            .expect("sign_in openai_codex");
        ai_sub
            .sign_in_provider(
                host,
                "tripo",
                "tsk-test-tripo-2222",
                Some(&server.endpoint_for("tripo")),
                None,
                ai_state,
            )
            .expect("sign_in tripo");
    })
    .expect("AiAssistantSubsystem");

    // Render AiAssistant tab to populate UI button hit regions
    app.step_headless_frame(UiInputState::default(), 1.0 / 60.0)
        .expect("render AiAssistant panel");

    let click_btn = |app: &mut StudioApp, id: &str| {
        let rect = app
            .ui
            .hit_regions
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("missing hit region {id}"))
            .rect;
        app.step_headless_frame(
            UiInputState {
                mouse_x: rect.x + 4.0,
                mouse_y: rect.y + 4.0,
                left_clicked: true,
                left_down: true,
                ..Default::default()
            },
            1.0 / 60.0,
        )
        .unwrap_or_else(|e| panic!("click {id}: {e}"));
    };

    // Click CodingAgent chip ("openai_codex"), then AssetGen chip ("tripo"), then Balance & Sign Out
    click_btn(&mut app, "ai.prov.openai_codex");
    click_btn(&mut app, "ai.prov.tripo");
    assert_eq!(
        app.subsystem::<AiAssistantSubsystem>()
            .expect("AiAssistantSubsystem")
            .selected_target_provider_for_vault(),
        "tripo"
    );
    click_btn(&mut app, "ai.vault.balance");
    click_btn(&mut app, "ai.vault.sign_out");

    let accounts = app.host.ai_hub().list_accounts_json();
    let providers = accounts["providers"].as_array().expect("providers array");
    let openai_signed = providers
        .iter()
        .find(|p| p["id"].as_str() == Some("openai_codex"))
        .and_then(|p| p["signed_in"].as_bool())
        .expect("openai_codex entry");
    let tripo_signed = providers
        .iter()
        .find(|p| p["id"].as_str() == Some("tripo"))
        .and_then(|p| p["signed_in"].as_bool())
        .expect("tripo entry");

    assert!(
        openai_signed,
        "openai_codex must remain signed in when tripo was selected before ai.vault.sign_out"
    );
    assert!(
        !tripo_signed,
        "tripo must be signed out when selected right before ai.vault.sign_out"
    );
    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|r| r.provider == "tripo" && r.path == "/tripo/v2/openapi/user/balance"),
        "ai.vault.balance must query tripo when tripo is selected"
    );

    // Now select openai_codex and click sign_out -> signs out openai_codex
    click_btn(&mut app, "ai.prov.openai_codex");
    click_btn(&mut app, "ai.vault.sign_out");
    let accounts_after = app.host.ai_hub().list_accounts_json();
    let openai_signed_after = accounts_after["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"].as_str() == Some("openai_codex"))
        .and_then(|p| p["signed_in"].as_bool())
        .unwrap();
    assert!(!openai_signed_after, "openai_codex must sign out after selecting openai_codex");

    drop(app);
    drop(server);
    let _ = std::fs::remove_dir_all(&dir);
}
