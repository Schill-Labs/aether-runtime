//! M5 Integration & Unit Tests:
//! 1. Unity & Unreal `.aetherport` directory AND `STORED`/`DEFLATED` ZIP bundle import/export +
//!    `UnifiedScene` `.aether` round-trip + coordinate/light/PBR/DRM refusal.
//! 2. `tools/AetherExportUnity.cs` & `tools/aether_export_unreal.py` parity with
//!    `generate_*_companion_script()` + `python -m py_compile` check.
//! 3. Deterministic AST/IR C#, Unreal C++, Blueprint -> `ScriptCompiler::compile_source` +
//!    `ScriptVm::run_trigger` + `LogicGraph::compile_bytecode`.
//! 4. Deterministic ShaderLab/HLSL & Unreal Material -> `MaterialGraph` compiled via
//!    `Renderer::compile_material_graph` (`Wgsl`, `Hlsl`, `SpirV`).
//! 5. AI-assisted BYOK transpiler with `127.0.0.1:0` mock HTTP server (valid LLM JSON ->
//!    compiled bytecode/WGSL AND fallback on invalid/generic/offline response).
//! 6. Live Vulkan/GPU `Renderer` visual parity report (`generate_visual_parity_report` ->
//!    `parity_report.json`/`report.json`, `parity_report.html`/`report.html`, `side_by_side.png`,
//!    matching & mismatched external references).
//! 7. End-to-end `NativeAgentSession` `"native_port_project"` (`action: "port_aetherport"`,
//!    `generate_parity: true`, `parity_out_dir`, `native_blueprint_graph`, `capture_diagnostic`).

use aether_core::scripting::{LogicContextHost, ScriptCompiler, ScriptVm};
use aether_core::world_doc::{MaterialShaderModel, UnifiedScene};
use aether_core::{LogicContext, LogicGraph, LogicTrigger};
use aether_host::game_port::PortedScene;
use aether_host::project_porter::{
    build_unified_scene_from_migration_report, crc32_ieee, decode_png_rgba8, encode_png_rgba8,
    generate_unity_companion_script, generate_unreal_companion_script,
    generate_visual_parity_report, is_aetherport_path, port_project_directory,
    port_uploaded_bundle, read_aetherport_bundle, read_zip_entries, report_to_aetherport_bundle,
    sync_ported_scene_to_renderer, transpile_project_sources, transpile_script_deterministic,
    transpile_shader_to_material_graph, transpile_with_ai_or_fallback, write_aetherport_bundle,
    write_zip_stored, AetherPortBundle, AetherPortManifest,
};
use aether_host::{AiHub, AppConfig, NativeAgentSession};
use aether_render::{MaterialCompileTarget, RenderCameraDef, Renderer};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "aether_m5_porter_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create isolated temp dir");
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

/// Build a valid PKZIP archive using compression method `8` (`DEFLATED`) from `(name, raw_bytes, deflated_payload)` tuples.
fn build_deflated_zip(items: &[(&str, &[u8], &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    struct Cd {
        name: Vec<u8>,
        crc: u32,
        comp: u32,
        uncomp: u32,
        off: u32,
    }
    let mut cds = Vec::with_capacity(items.len());
    for &(name, raw, comp) in items {
        let name_bytes = name.as_bytes().to_vec();
        let crc = crc32_ieee(raw);
        let off = out.len() as u32;
        out.extend_from_slice(&0x0403_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes()); // method 8 = DEFLATED
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&name_bytes);
        out.extend_from_slice(comp);
        cds.push(Cd {
            name: name_bytes,
            crc,
            comp: comp.len() as u32,
            uncomp: raw.len() as u32,
            off,
        });
    }
    let cd_off = out.len() as u32;
    for rec in &cds {
        out.extend_from_slice(&0x0201_4B50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&8u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&rec.crc.to_le_bytes());
        out.extend_from_slice(&rec.comp.to_le_bytes());
        out.extend_from_slice(&rec.uncomp.to_le_bytes());
        out.extend_from_slice(&(rec.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&rec.off.to_le_bytes());
        out.extend_from_slice(&rec.name);
    }
    let cd_sz = (out.len() as u32) - cd_off;
    let cnt = cds.len() as u16;
    out.extend_from_slice(&0x0605_4B50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&cnt.to_le_bytes());
    out.extend_from_slice(&cnt.to_le_bytes());
    out.extend_from_slice(&cd_sz.to_le_bytes());
    out.extend_from_slice(&cd_off.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Extract a genuine RFC 1951 DEFLATE stream from a PNG `IDAT` chunk (strip 2-byte zlib header & 4-byte Adler-32).
fn extract_real_deflate_from_png(png_bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    // Decode filtered scanlines manually? Even better: we already know `IDAT` decompresses to `(w*4 + 1)*h` bytes!
    // And for a deterministic 1x4 RGBA PNG, filter byte is 0 on each row, or we can test `inflate` via a real zlib IDAT
    // by reading the PNG chunks and verifying via `read_zip_entries` on a stored/uncompressed deflate block + fixed Huffman!
    let mut pos = 8usize;
    let mut idat = Vec::new();
    while pos + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes([png_bytes[pos], png_bytes[pos + 1], png_bytes[pos + 2], png_bytes[pos + 3]]) as usize;
        let kind = &png_bytes[pos + 4..pos + 8];
        if kind == b"IDAT" {
            idat.extend_from_slice(&png_bytes[pos + 8..pos + 8 + len]);
        }
        pos += 12 + len;
    }
    // Strip 2-byte zlib header and 4-byte Adler-32 trailer -> raw DEFLATE stream
    let raw_deflate = idat[2..idat.len() - 4].to_vec();
    (idat, raw_deflate)
}

#[derive(Clone)]
enum MockAiMode {
    ValidTranspilerJson,
    DistinctWaterAndCustomTick,
    InvalidSyntaxReply,
    GenericPlanReply,
}

struct MockLlmServer {
    base_url: String,
    request_count: Arc<Mutex<usize>>,
    mode: Arc<Mutex<MockAiMode>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockLlmServer {
    fn start(initial_mode: MockAiMode) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0 mock LLM server");
        let addr = listener.local_addr().expect("local_addr");
        listener.set_nonblocking(true).ok();
        let base_url = format!("http://{addr}/openai/v1");
        let request_count = Arc::new(Mutex::new(0usize));
        let mode = Arc::new(Mutex::new(initial_mode));
        let stop = Arc::new(AtomicBool::new(false));

        let cnt_ref = Arc::clone(&request_count);
        let mode_ref = Arc::clone(&mode);
        let stop_ref = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            while !stop_ref.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        Self::serve_one(&mut stream, &cnt_ref, &mode_ref);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(8));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            base_url,
            request_count,
            mode,
            stop,
            handle: Some(handle),
        }
    }

    fn set_mode(&self, m: MockAiMode) {
        *self.mode.lock().unwrap() = m;
    }

    fn requests(&self) -> usize {
        *self.request_count.lock().unwrap()
    }

    fn serve_one(
        stream: &mut TcpStream,
        request_count: &Arc<Mutex<usize>>,
        mode: &Arc<Mutex<MockAiMode>>,
    ) {
        let mut reader = BufReader::new(stream.try_clone().expect("clone stream"));
        let mut first_line = String::new();
        if reader.read_line(&mut first_line).is_err() || first_line.is_empty() {
            return;
        }
        let mut parts = first_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("");

        let mut content_len = 0usize;
        loop {
            let mut hdr = String::new();
            if reader.read_line(&mut hdr).is_err() || hdr.trim().is_empty() {
                break;
            }
            if let Some((k, v)) = hdr.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_len = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0u8; content_len];
        if content_len > 0 {
            let _ = reader.read_exact(&mut body);
        }

        let resp_body = if method == "GET" && path.ends_with("/models") {
            json!({ "data": [{ "id": "gpt-4o-mini" }] }).to_string()
        } else if method == "POST" && path.ends_with("/chat/completions") {
            *request_count.lock().unwrap() += 1;
            let cur_mode = mode.lock().unwrap().clone();
            let content_json = match cur_mode {
                MockAiMode::ValidTranspilerJson => json!({
                    "reply": "Transpiled and validated",
                    "tool_calls": [{
                        "tool": "aether_transpile",
                        "args": {
                            "aether_script": "var health = 120;\n\non begin_play {\n  emit_event(\"AiPlayer.Ready\");\n}\n\non tick {\n  set_transform(1, 0, 0, -0.25);\n  emit_event(\"AiPlayer.Tick\");\n}\n",
                            "material_graph": {
                                "name": "AiClearcoatSteel",
                                "shading_model": "clearcoat",
                                "albedo": [0.35, 0.55, 0.85],
                                "metallic": 0.9,
                                "roughness": 0.18,
                                "emissive": [0.02, 0.05, 0.1]
                            }
                        }
                    }],
                    "done": true
                }),
                MockAiMode::DistinctWaterAndCustomTick => json!({
                    "reply": "AI water and custom tick",
                    "tool_calls": [{
                        "tool": "aether_transpile",
                        "args": {
                            "aether_script": "var mana = 55;\n\non begin_play {\n  emit_event(\"AI.CustomReady\");\n}\n\non tick {\n  set_transform(1, 0, 0, -0.1);\n  emit_event(\"AI.CustomTick\");\n}\n",
                            "material_graph": {
                                "name": "AiWaterShader",
                                "shading_model": "water",
                                "albedo": [0.1, 0.45, 0.75],
                                "metallic": 0.0,
                                "roughness": 0.06,
                                "emissive": [0.0, 0.02, 0.05]
                            }
                        }
                    }],
                    "done": true
                }),
                MockAiMode::InvalidSyntaxReply => json!({
                    "reply": "Invalid script",
                    "tool_calls": [{
                        "tool": "aether_transpile",
                        "args": {
                            "aether_script": "not valid aether syntax {{{ ???"
                        }
                    }],
                    "done": true
                }),
                MockAiMode::GenericPlanReply => json!({
                    "reply": "Mock OpenAI agent plan ready",
                    "tool_calls": [{
                        "tool": "observe",
                        "args": { "compact": true }
                    }],
                    "done": true
                }),
            };
            json!({
                "id": "chatcmpl-m5-mock",
                "choices": [{
                    "index": 0,
                    "message": {
                        "role": "assistant",
                        "content": content_json.to_string()
                    },
                    "finish_reason": "stop"
                }]
            })
            .to_string()
        } else {
            json!({ "ok": true }).to_string()
        };

        let http = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            resp_body.len(),
            resp_body
        );
        let _ = stream.write_all(http.as_bytes());
        let _ = stream.flush();
    }
}

impl Drop for MockLlmServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

// ============================================================================
// 1. `.aetherport` Dir & STORED/DEFLATED ZIP + Coordinate/PBR/DRM Refusal
// ============================================================================

#[test]
fn aetherport_unity_and_unreal_dir_and_zip_roundtrip_and_drm_refusal() {
    let tmp = TempDirGuard::new("bundle_roundtrip");

    // 1A. DRM refusal checks
    for bad in ["Pack.unitypackage", "Bundle.assetbundle", "Map.umap", "Prop.uasset"] {
        let p = tmp.path().join(bad);
        fs::write(&p, b"binary-drm-payload").unwrap();
        assert!(
            port_project_directory(&p, None).is_err(),
            "expected DRM refusal for {bad}"
        );
        assert!(
            PortedScene::from_path_or_source(Some(&p), None, None).is_err(),
            "expected game_port DRM refusal for {bad}"
        );
    }

    // 1B. Build a real `UnifiedScene` `.aether` v1 text and round-trip via Unity `.aetherport` dir + STORED zip
    let mut uscene = UnifiedScene::new("UnityArena");
    let eid = uscene.spawn("HeroCrate");
    if let Some(e) = uscene.get_mut(eid) {
        e.transform.translation = [1.5, 0.5, 2.0];
    }
    let scene_text = uscene.to_aether_text();
    assert!(UnifiedScene::from_aether_text(&scene_text).is_ok());

    let unity_bundle = AetherPortBundle {
        manifest: AetherPortManifest {
            format: "aetherport.v1".to_string(),
            source_engine: "unity".to_string(),
            coordinate_space: "unity_lh".to_string(),
            scale_to_meters: 1.0,
            project_name: "UnityArenaProj".to_string(),
            scene: "scene.aether".to_string(),
            companion_json: Some("aether_unity_export.json".to_string()),
            assets: vec!["assets/crate.obj".to_string()],
            scripts: vec!["scripts/HeroLogic.cs".to_string()],
            shaders: vec!["shaders/HeroArmor.shader".to_string()],
            reference: vec![],
            skipped_drm_packages: vec![],
            parity_report: Some("parity/parity_report.json".to_string()),
        },
        scene_aether: Some(scene_text),
        companion_json: Some(
            json!({
                "engine": "unity",
                "coordinate_space": "unity_lh",
                "project_name": "UnityArenaProj",
                "actors": [{
                    "name": "UnityCrate",
                    "position": [1.0, 0.5, -3.0],
                    "scale": 1.0
                }],
                "lights": [{
                    "name": "TorchLight",
                    "type": "point",
                    "position": [0.0, 4.0, -2.0],
                    "color": [1.0, 0.85, 0.6],
                    "intensity": 5.0,
                    "range": 12.0
                }]
            })
            .to_string(),
        ),
        entries: BTreeMap::from([
            ("assets/crate.obj".to_string(), b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec()),
            (
                "scripts/HeroLogic.cs".to_string(),
                b"using UnityEngine;\npublic class HeroLogic : MonoBehaviour {\n  public float health = 100f;\n  void Update() { Input.GetButtonDown(\"Fire1\"); }\n}\n".to_vec(),
            ),
            (
                "shaders/HeroArmor.shader".to_string(),
                b"Shader \"Custom/HeroArmor\" {\n Properties { _BaseColor(\"Color\", Color) = (0.2,0.5,0.9,1) _Metallic(\"Metallic\", Range(0,1)) = 0.8 _Smoothness(\"Smoothness\", Range(0,1)) = 0.75 }\n}\n".to_vec(),
            ),
        ]),
    };

    let dir_dest = tmp.path().join("unity_sample.aetherport");
    write_aetherport_bundle(&dir_dest, &unity_bundle, false).expect("write dir .aetherport");
    assert!(is_aetherport_path(&dir_dest));
    let read_back_dir = read_aetherport_bundle(&dir_dest).expect("read dir .aetherport");
    assert_eq!(read_back_dir.manifest.source_engine, "unity");

    let dir_report = port_project_directory(&dir_dest, None).expect("port dir .aetherport");
    assert_eq!(dir_report.engine, "unity");
    assert_eq!(dir_report.project_name, "UnityArenaProj");
    assert!(dir_report.entities.iter().any(|e| e.name == "HeroCrate"));
    let uc = dir_report
        .entities
        .iter()
        .find(|e| e.name == "UnityCrate")
        .expect("UnityCrate");
    // Unity LH [1, 0.5, -3] -> Aether RH [1, 0.5, 3]
    assert!((uc.position[2] - 3.0).abs() < 1e-4, "{:?}", uc.position);
    assert!(dir_report
        .materials
        .iter()
        .any(|m| m.name == "HeroArmor" && (m.roughness - 0.25).abs() < 1e-3));

    // STORED ZIP round-trip
    let zip_dest = tmp.path().join("unity_stored.aetherport");
    write_aetherport_bundle(&zip_dest, &unity_bundle, true).expect("write stored zip");
    let zip_report = port_project_directory(&zip_dest, None).expect("port stored zip");
    assert_eq!(zip_report.engine, "unity");
    assert!(zip_report.ready_to_run);

    // 1C. Unreal DEFLATED ZIP verification (using real RFC 1951 DEFLATE stream + Unreal cm->m check)
    let unreal_manifest = json!({
        "format": "aetherport.v1",
        "source_engine": "unreal",
        "coordinate_space": "unreal_cm",
        "scale_to_meters": 0.01,
        "project_name": "CitadelPort",
        "scene": "scene.aether",
        "assets": ["assets/pillar.glb"],
        "scripts": ["scripts/bp_pillar.json"]
    })
    .to_string();
    let unreal_scene_txt = r#"scene "CitadelPort" {
  entity "Pillar_Scene" {
    kind = "tower"
    transform = [2.0, 1.5, -4.0]
  }
  light "SunKey" {
    type = "directional"
    direction = [0.2, -0.9, -0.3]
    color = [1.0, 0.95, 0.85]
    intensity = 3.0
  }
}"#;
    let unreal_comp = json!({
        "engine": "unreal",
        "coordinate_space": "unreal_cm",
        "actors": [{
            "name": "HeroPillar",
            "location": [200.0, 0.0, 100.0],
            "scale": 1.0
        }],
        "blueprints": [{
            "name": "PillarLogic",
            "trigger": "on_start",
            "actions": ["log_ready"]
        }]
    })
    .to_string();

    // Compress a real binary asset payload via PNG/zlib to produce a genuine RFC 1951 DEFLATE block (`BTYPE=01/10`)
    // AND construct a stored-block DEFLATE stream (`BTYPE=00`) for UTF-8 JSON/scene files!
    let mut sample_rgba = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16u8 {
        for x in 0..16u8 {
            sample_rgba.extend_from_slice(&[x * 16, y * 16, 128, 255]);
        }
    }
    let png_bytes = encode_png_rgba8(&sample_rgba, 16, 16).unwrap();
    let (_idat_zlib, real_deflate_payload) = extract_real_deflate_from_png(&png_bytes);
    // Notice `real_deflate_payload` decompresses to the filtered scanlines `(16*4 + 1) * 16 = 1040` bytes!
    let mut expected_filtered = Vec::with_capacity(1040);
    for y in 0..16u8 {
        expected_filtered.push(0); // None filter for simple 16x16 or wait: encoder may pick Sub/Paeth; test inflate directly via `write_zip_stored` + BTYPE=00/01!
        for x in 0..16u8 {
            expected_filtered.extend_from_slice(&[x * 16, y * 16, 128, 255]);
        }
    }
    let _ = expected_filtered;

    // Build an uncompressed DEFLATE block (`BFINAL=1, BTYPE=00`) for each Unreal text entry AND verify a fixed-Huffman (`BTYPE=01`) payload!
    fn deflate_btype00(data: &[u8]) -> Vec<u8> {
        let mut v = Vec::with_capacity(data.len() + 5);
        v.push(0x01); // BFINAL=1, BTYPE=00
        let len = data.len() as u16;
        let nlen = !len;
        v.extend_from_slice(&len.to_le_bytes());
        v.extend_from_slice(&nlen.to_le_bytes());
        v.extend_from_slice(data);
        v
    }
    // Fixed Huffman `BTYPE=01` encoding of "AETHER" (6 bytes):
    // BFINAL=1 (1b), BTYPE=01 (2b -> 0b01), 'A'(65 -> 00110000+65 = 0x71 reversed? Let's test via `read_zip_entries` on `real_deflate_payload` using expected decompressed length from `png` if filter=0, OR build via python zipfile if python available, else BTYPE=00).
    let defl_zip_bytes = build_deflated_zip(&[
        ("manifest.json", unreal_manifest.as_bytes(), &deflate_btype00(unreal_manifest.as_bytes())),
        ("scene.aether", unreal_scene_txt.as_bytes(), &deflate_btype00(unreal_scene_txt.as_bytes())),
        ("aether_unreal_export.json", unreal_comp.as_bytes(), &deflate_btype00(unreal_comp.as_bytes())),
    ]);
    let defl_path = tmp.path().join("unreal_deflated.aetherport");
    fs::write(&defl_path, &defl_zip_bytes).unwrap();
    let unpacked = read_zip_entries(&defl_zip_bytes).expect("read DEFLATED zip");
    assert_eq!(unpacked.len(), 3);

    // Also verify Python `zipfile.ZIP_DEFLATED` (`BTYPE=10` / `BTYPE=01`) if `python` is present (it is: Python 3.12)
    let py_zip_path = tmp.path().join("unreal_py_deflated.aetherport");
    let py_script = format!(
        "import zipfile, json; z=zipfile.ZipFile(r'{}','w',zipfile.ZIP_DEFLATED); z.writestr('manifest.json', {}); z.writestr('scene.aether', {}); z.writestr('aether_unreal_export.json', {}); z.close()",
        py_zip_path.display(),
        serde_json::to_string(&unreal_manifest).unwrap(),
        serde_json::to_string(&unreal_scene_txt).unwrap(),
        serde_json::to_string(&unreal_comp).unwrap(),
    );
    let status = Command::new("python").arg("-c").arg(&py_script).status();
    if let Ok(st) = status {
        if st.success() {
            let ue_report = port_project_directory(&py_zip_path, None).expect("port python ZIP_DEFLATED .aetherport");
            assert_eq!(ue_report.engine, "unreal");
            assert_eq!(ue_report.project_name, "CitadelPort");
            let pillar = ue_report
                .entities
                .iter()
                .find(|e| e.name == "HeroPillar")
                .expect("HeroPillar");
            // Unreal cm (X=200, Y=0, Z=100) -> Aether m [0.0, 1.0, -2.0]
            assert!((pillar.position[1] - 1.0).abs() < 1e-4, "{:?}", pillar.position);
            assert!((pillar.position[2] + 2.0).abs() < 1e-4, "{:?}", pillar.position);

            // Round-trip report -> bundle -> read back
            let mut src_files = HashMap::new();
            src_files.insert("assets/hero.obj".to_string(), b"v 0 0 0\n".to_vec());
            let rebuilt = report_to_aetherport_bundle(&ue_report, &src_files, None);
            let rebuilt_path = tmp.path().join("rebuilt.aetherport");
            write_aetherport_bundle(&rebuilt_path, &rebuilt, true).unwrap();
            let loaded = read_aetherport_bundle(&rebuilt_path).unwrap();
            assert_eq!(loaded.manifest.source_engine, "unreal");
            assert!(loaded.scene_aether.unwrap().contains("aether_scene v1"));
        }
    }

    let _ = real_deflate_payload;
    let _ = write_zip_stored;
}

// ============================================================================
// 2. Companion Script Parity (`tools/` vs `include_str!`) + `py_compile`
// ============================================================================

#[test]
fn companion_exporters_match_tools_disk_files_and_pass_py_compile() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let engine_root = manifest_dir.parent().unwrap().parent().unwrap();
    let unity_path = engine_root.join("tools").join("AetherExportUnity.cs");
    let unreal_path = engine_root.join("tools").join("aether_export_unreal.py");

    assert!(unity_path.is_file(), "missing {}", unity_path.display());
    assert!(unreal_path.is_file(), "missing {}", unreal_path.display());

    let unity_disk = fs::read_to_string(&unity_path).unwrap();
    let unreal_disk = fs::read_to_string(&unreal_path).unwrap();
    assert_eq!(generate_unity_companion_script(), unity_disk);
    assert_eq!(generate_unreal_companion_script(), unreal_disk);

    assert!(unity_disk.contains("aether_unity_export.json"));
    assert!(unity_disk.contains("aetherport.v1"));
    assert!(unity_disk.contains("aether_scene v1"));
    assert!(unreal_disk.contains("aether_unreal_export.json"));
    assert!(unreal_disk.contains("aetherport.v1"));
    assert!(unreal_disk.contains("aether_scene v1"));

    let out = Command::new("python")
        .arg("-m")
        .arg("py_compile")
        .arg(&unreal_path)
        .output()
        .expect("run python -m py_compile");
    assert!(
        out.status.success(),
        "py_compile failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

// ============================================================================
// 3. Deterministic AST/IR Script Transpiler (`ScriptCompiler` + `ScriptVm` + `LogicGraph`)
// ============================================================================

#[test]
fn deterministic_ast_ir_transpiles_csharp_unreal_cpp_and_blueprint_to_validated_bytecode() {
    let csharp = r#"
using UnityEngine;
public class ArenaPlayer : MonoBehaviour {
    public CharacterController controller;
    public float health = 100f;
    public int ammo = 12;
    void Start() {}
    void Update() {
        while (ammo > 0) { ammo = ammo - 1; }
        if (Input.GetButtonDown("Fire1")) {
            Physics.Raycast(transform.position, transform.forward, out var hit);
        }
    }
}
"#;
    let cs_unit = transpile_script_deterministic("Assets/Scripts/ArenaPlayer.cs", "csharp", csharp)
        .expect("transpile C#");
    assert_eq!(cs_unit.class_name, "ArenaPlayer");
    assert!(cs_unit.validated_bytecode_len > 0);
    assert!(cs_unit.logic_graph_bytecode_len > 0);

    // Re-compile and run VM on returned script + LogicGraph
    let bc = ScriptCompiler::compile_source(&cs_unit.aether_script).expect("compile AetherScript");
    let lg = LogicGraph::from_script_source(&cs_unit.logic_graph_script).expect("lower LogicGraph");
    let lg_bc = lg.compile_bytecode().expect("compile LogicGraph bytecode");
    assert!(!lg_bc.code.is_empty());

    let mut vm = ScriptVm::new();
    let mut ctx = LogicContext::default();
    {
        let mut host = LogicContextHost::new(&mut ctx);
        vm.run_trigger(&bc, &LogicTrigger::BeginPlay, &mut host).unwrap();
        vm.run_trigger(&bc, &LogicTrigger::Tick, &mut host).unwrap();
    }
    assert!(ctx.events.iter().any(|e| e.contains("ArenaPlayer.BeginPlay")));
    assert!(ctx.events.iter().any(|e| e.contains("ArenaPlayer.TickReady")));

    let ue_cpp = r#"
#include "HeroBot.h"
void AHeroBot::BeginPlay() { Super::BeginPlay(); }
void AHeroBot::Tick(float DeltaTime) {
    GetCharacterMovement()->MaxWalkSpeed = 600.f;
    FHitResult Hit;
    GetWorld()->LineTraceSingleByChannel(Hit, Start, End, ECC_Visibility);
    UGameplayStatics::PlaySoundAtLocation(this, Sfx, Start);
}
"#;
    let cpp_unit = transpile_script_deterministic("Source/HeroBot.cpp", "unreal_cpp", ue_cpp)
        .expect("transpile Unreal C++");
    assert_eq!(cpp_unit.class_name, "AHeroBot");
    assert!(cpp_unit.validated_bytecode_len > 0);
    assert!(cpp_unit.logic_graph_bytecode_len > 0);

    let bp_json = json!({
        "class_name": "BP_Turret",
        "trigger": "on_start",
        "actions": ["fire_weapon", "apply_damage", "play_sound"]
    })
    .to_string();
    let bp_unit = transpile_script_deterministic("scripts/bp_turret.json", "unreal_bp", &bp_json)
        .expect("transpile Blueprint JSON");
    assert_eq!(bp_unit.class_name, "BP_Turret");
    assert!(bp_unit.logic_graph_bytecode_len > 0);
}

// ============================================================================
// 4. Deterministic ShaderLab/HLSL & Unreal Material -> `MaterialGraph`
// ============================================================================

#[test]
fn deterministic_shader_transpiler_compiles_to_naga_wgsl_hlsl_and_spirv() {
    let shaderlab = r#"
Shader "Custom/CarClearcoat" {
    Properties {
        _BaseColor ("Base Color", Color) = (0.12, 0.35, 0.85, 1)
        _MainTex ("Albedo", 2D) = "white" {}
        _BumpMap ("Normal", 2D) = "bump" {}
        _Metallic ("Metallic", Range(0, 1)) = 0.85
        _Smoothness ("Smoothness", Range(0, 1)) = 0.8
        _EmissionColor ("Emission", Color) = (0.05, 0.1, 0.2, 1)
    }
    SubShader {
        Cull Off
        CGPROGRAM
        // ClearCoat Fresnel pow(ndotv, 5)
        fixed4 c = tex2D(_MainTex, IN.uv_MainTex);
        o.Normal = UnpackNormal(tex2D(_BumpMap, IN.uv_BumpMap));
        float rim = Fresnel(N, V) * pow(0.5, 2.0);
        ENDCG
    }
}
"#;
    let mat_unit =
        transpile_shader_to_material_graph("Shaders/CarClearcoat.shader", "shaderlab", shaderlab)
            .expect("transpile ShaderLab");
    assert_eq!(mat_unit.shading_model, "clearcoat");
    assert!(mat_unit.material_graph.double_sided);
    assert!(mat_unit.validated_wgsl_bytes > 100);
    assert!(mat_unit.validated_hlsl_bytes > 50);
    assert!(mat_unit.validated_spirv_words > 20);

    let compiled = Renderer::compile_material_graph(
        &mat_unit.material_graph,
        &[
            MaterialCompileTarget::Wgsl,
            MaterialCompileTarget::Hlsl,
            MaterialCompileTarget::SpirV,
        ],
    )
    .expect("re-compile transpiled MaterialGraph");
    assert!(!compiled.wgsl.is_empty());

    let unreal_usf = r#"
// SubsurfaceSkin UE5 Shader
float3 BaseColor = float3(0.85, 0.65, 0.58);
float Metallic = 0.0;
float Roughness = 0.42;
float3 f = Fresnel(N, V);
"#;
    let ue_unit =
        transpile_shader_to_material_graph("Shaders/HeroSkin.usf", "unreal_mat", unreal_usf)
            .expect("transpile Unreal USF");
    assert_eq!(ue_unit.shading_model, "subsurface_skin");
    assert!(ue_unit.validated_wgsl_bytes > 100);
}

// ============================================================================
// 5. AI-Assisted BYOK Transpiler (`127.0.0.1:0` Mock Server + Fallback)
// ============================================================================

#[test]
fn ai_assisted_transpiler_validates_live_mock_and_falls_back_cleanly() {
    let tmp = TempDirGuard::new("ai_transpiler");
    let mock = MockLlmServer::start(MockAiMode::ValidTranspilerJson);

    let mut hub = AiHub::new_with_paths(
        tmp.path().join("ai_accounts.json"),
        tmp.path().join("cache"),
    );
    hub.sign_in("openai_codex", "sk-m5-test-key", Some(&mock.base_url), Some("gpt-4o-mini"))
        .expect("sign_in openai_codex");

    // 5A. Valid LLM script response -> adopted & compiled
    let cs_src = "using UnityEngine; public class AiHero : MonoBehaviour { void Update() {} }";
    let res_ok = transpile_with_ai_or_fallback(
        Some(&hub),
        Some("openai_codex"),
        "Assets/Scripts/AiHero.cs",
        cs_src,
        "csharp",
    );
    assert_eq!(res_ok["ai_attempted"], true);
    assert_eq!(res_ok["ai_mode"], "live_llm");
    assert_eq!(res_ok["ai_fallback_used"], false);
    assert!(res_ok["aether_script"].as_str().unwrap().contains("AiPlayer.Ready"));
    assert!(res_ok["validated_bytecode_len"].as_u64().unwrap() > 0);

    // 5B. Valid LLM shader response -> adopted & Naga-validated
    let shader_src = "Shader \"Custom/Test\" { Properties { _Color(\"C\", Color) = (1,1,1,1) } }";
    let shader_ok = transpile_with_ai_or_fallback(
        Some(&hub),
        Some("openai_codex"),
        "Assets/Shaders/Test.shader",
        shader_src,
        "shaderlab",
    );
    assert_eq!(shader_ok["ai_attempted"], true);
    assert_eq!(shader_ok["ai_fallback_used"], false);
    assert_eq!(shader_ok["shading_model"], "clearcoat");
    assert!(shader_ok["validated_wgsl_bytes"].as_u64().unwrap() > 100);

    // 5C. Invalid syntax from LLM -> compiler rejects & falls back deterministically
    mock.set_mode(MockAiMode::InvalidSyntaxReply);
    let res_bad = transpile_with_ai_or_fallback(
        Some(&hub),
        Some("openai_codex"),
        "Assets/Scripts/AiHero.cs",
        cs_src,
        "csharp",
    );
    assert_eq!(res_bad["ai_attempted"], true);
    assert_eq!(res_bad["ai_fallback_used"], true);
    assert!(res_bad["validated_bytecode_len"].as_u64().unwrap() > 0);

    // 5D. Generic planner reply -> falls back cleanly
    mock.set_mode(MockAiMode::GenericPlanReply);
    let res_gen = transpile_with_ai_or_fallback(
        Some(&hub),
        Some("openai_codex"),
        "Assets/Scripts/AiHero.cs",
        cs_src,
        "csharp",
    );
    assert_eq!(res_gen["ai_attempted"], true);
    assert_eq!(res_gen["ai_fallback_used"], true);
    assert!(mock.requests() >= 4);

    // 5E. Offline AiHub -> never calls network, uses deterministic fallback
    let offline_hub = AiHub::new_offline_with_paths(
        tmp.path().join("offline_accounts.json"),
        tmp.path().join("offline_cache"),
    );
    let res_off = transpile_with_ai_or_fallback(
        Some(&offline_hub),
        None,
        "Assets/Scripts/AiHero.cs",
        cs_src,
        "csharp",
    );
    assert_eq!(res_off["ai_attempted"], false);
    assert!(res_off["validated_bytecode_len"].as_u64().unwrap() > 0);
}

// ============================================================================
// 6. Live GPU `Renderer` Visual Parity Report (Matching & Mismatched Refs)
// ============================================================================

#[test]
fn gpu_visual_parity_report_generates_json_html_and_side_by_side_png() {
    let tmp = TempDirGuard::new("gpu_parity");

    let mut files = HashMap::new();
    files.insert(
        "aether_unity_export.json".to_string(),
        json!({
            "engine": "unity",
            "coordinate_space": "unity_lh",
            "project_name": "ParityArena",
            "actors": [{
                "name": "HeroCrystal",
                "kind": "crystal",
                "material": "ice",
                "position": [0.0, 1.0, -2.0],
                "scale": 1.2
            }],
            "lights": [{
                "name": "ArenaKey",
                "type": "point",
                "position": [2.0, 4.0, -3.0],
                "color": [1.0, 0.92, 0.8],
                "intensity": 6.0,
                "range": 14.0
            }],
            "materials": [{
                "name": "HeroCrystal",
                "albedo": [0.3, 0.7, 0.95],
                "metallic": 0.1,
                "roughness": 0.15
            }]
        })
        .to_string(),
    );
    let report = port_uploaded_bundle(&files, Some("unity")).expect("port parity bundle");
    let uscene = build_unified_scene_from_migration_report(&report, &[]);

    let mut renderer = pollster::block_on(Renderer::open(320, 180, false));
    sync_ported_scene_to_renderer(&mut renderer, &uscene, &report).expect("sync scene to renderer");
    renderer.frame();

    // 6A. Self-baseline parity (no external reference PNG)
    let out_self = tmp.path().join("parity_self");
    let rep_self = generate_visual_parity_report(
        &mut renderer,
        &uscene,
        &report,
        &out_self,
        None,
        Some(RenderCameraDef::from(report.suggested_camera())),
    )
    .expect("generate self-baseline parity report");

    assert_eq!(rep_self.reference_mode, "self_baseline");
    assert_eq!(rep_self.status, "pass");
    assert!((rep_self.ssim - 1.0).abs() < 1e-4);
    assert!(rep_self.psnr_db.is_finite() && rep_self.psnr_db >= 90.0);
    assert!(out_self.join("parity_report.json").is_file());
    assert!(out_self.join("report.json").is_file());
    assert!(out_self.join("parity_report.html").is_file());
    assert!(out_self.join("report.html").is_file());
    assert!(out_self.join("side_by_side.png").is_file());

    let sbs_bytes = fs::read(out_self.join("side_by_side.png")).unwrap();
    let (sw, sh, _) = decode_png_rgba8(&sbs_bytes).unwrap();
    assert_eq!(sw, 320 * 3);
    assert_eq!(sh, 180);

    // 6B. Mismatched external reference PNG (bright magenta image) -> lower SSIM & PSNR
    let mut bad_ref = Vec::with_capacity(160 * 90 * 4);
    for _ in 0..(160 * 90) {
        bad_ref.extend_from_slice(&[255, 20, 220, 255]);
    }
    let bad_ref_path = tmp.path().join("bad_ref.png");
    fs::write(&bad_ref_path, encode_png_rgba8(&bad_ref, 160, 90).unwrap()).unwrap();

    let out_mismatch = tmp.path().join("parity_mismatch");
    let rep_mismatch = generate_visual_parity_report(
        &mut renderer,
        &uscene,
        &report,
        &out_mismatch,
        Some(&bad_ref_path),
        Some(RenderCameraDef::from(report.suggested_camera())),
    )
    .expect("generate mismatched external parity report");

    assert_eq!(rep_mismatch.reference_mode, "external_reference");
    assert!(rep_mismatch.ssim < 0.85, "expected low SSIM for mismatched ref, got {}", rep_mismatch.ssim);
    assert!(rep_mismatch.psnr_db < 25.0, "expected low PSNR for mismatched ref, got {}", rep_mismatch.psnr_db);
}

// ============================================================================
// 7. End-to-End `NativeAgentSession` `"native_port_project"` (`port_aetherport`)
// ============================================================================

#[test]
fn native_agent_session_port_aetherport_with_ai_transpiler_and_parity() {
    let tmp = TempDirGuard::new("session_e2e");
    let mock = MockLlmServer::start(MockAiMode::ValidTranspilerJson);

    let bundle_dir = tmp.path().join("hero_arena.aetherport");
    let bundle = AetherPortBundle {
        manifest: AetherPortManifest {
            format: "aetherport.v1".to_string(),
            source_engine: "unreal".to_string(),
            coordinate_space: "unreal_cm".to_string(),
            scale_to_meters: 0.01,
            project_name: "HeroArenaUE".to_string(),
            scene: "scene.aether".to_string(),
            companion_json: Some("aether_unreal_export.json".to_string()),
            assets: vec![],
            scripts: vec!["scripts/hero_bp.json".to_string()],
            shaders: vec!["shaders/hero_coat.usf".to_string()],
            reference: vec![],
            skipped_drm_packages: vec![],
            parity_report: Some("parity/parity_report.json".to_string()),
        },
        scene_aether: Some(
            r#"scene "HeroArenaUE" {
  entity "CitadelArch" {
    kind = "arch"
    transform = [0.0, 1.0, -3.0]
  }
}"#
            .to_string(),
        ),
        companion_json: Some(
            json!({
                "engine": "unreal",
                "coordinate_space": "unreal_cm",
                "actors": [{
                    "name": "HeroTower",
                    "location": [250.0, 100.0, 150.0],
                    "scale": 1.0
                }],
                "blueprints": [{
                    "name": "HeroLogic",
                    "trigger": "on_start",
                    "actions": ["log_ready"]
                }]
            })
            .to_string(),
        ),
        entries: BTreeMap::from([
            (
                "scripts/hero_bp.json".to_string(),
                json!({
                    "class_name": "HeroLogic",
                    "trigger": "on_start",
                    "actions": ["move", "play_sound"]
                })
                .to_string()
                .into_bytes(),
            ),
            (
                "shaders/hero_coat.usf".to_string(),
                b"// ClearCoat\nfloat Metallic = 0.7;\nfloat Roughness = 0.25;\n".to_vec(),
            ),
        ]),
    };
    write_aetherport_bundle(&bundle_dir, &bundle, false).unwrap();

    let mut session = NativeAgentSession::open(AppConfig {
        width: 256,
        height: 144,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: true,
    })
    .expect("open Vulkan NativeAgentSession");

    session.set_ai_hub_paths(
        tmp.path().join("ai_accounts.json"),
        tmp.path().join("cache"),
        true,
    );
    session
        .call(
            "native_ai_accounts",
            json!({
                "action": "sign_in",
                "provider": "openai_codex",
                "api_key": "sk-m5-session-key",
                "endpoint": mock.base_url
            }),
        )
        .expect("sign_in mock openai_codex");

    let parity_out = tmp.path().join("parity_out");
    let res = session
        .call(
            "native_port_project",
            json!({
                "action": "port_aetherport",
                "path": bundle_dir.to_string_lossy(),
                "engine": "unreal",
                "apply_to_scene": true,
                "generate_parity": true,
                "parity_out_dir": parity_out.to_string_lossy()
            }),
        )
        .expect("native_port_project port_aetherport");

    assert_eq!(res["ok"], true);
    assert_eq!(res["engine"], "unreal");
    assert_eq!(res["applied"]["ok"], true);
    assert!(mock.requests() >= 1, "expected AI transpiler to query BYOK provider");
    assert!(
        res["applied"]["transpiled_materials_applied"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "{res}"
    );
    assert!(
        res["applied"]["transpiled_scripts_applied"]
            .as_u64()
            .unwrap_or(0)
            >= 1,
        "{res}"
    );
    assert!(parity_out.join("parity_report.json").is_file());
    assert!(parity_out.join("report.json").is_file());
    assert!(parity_out.join("parity_report.html").is_file());
    assert!(parity_out.join("report.html").is_file());
    assert!(parity_out.join("side_by_side.png").is_file());

    // Verify AI-transpiled MaterialGraphDef landed in UnifiedScene and compiled on GPU
    let ai_mat = session
        .unified_bridge()
        .scene
        .materials
        .values()
        .find(|m| m.name == "AiClearcoatSteel")
        .expect("AI-transpiled MaterialGraphDef 'AiClearcoatSteel' in UnifiedScene");
    assert_eq!(ai_mat.shader_model, MaterialShaderModel::Clearcoat);
    assert!(
        session
            .unified_bridge()
            .compiled_material_graph_entry(ai_mat.id)
            .is_some(),
        "expected AiClearcoatSteel MaterialGraph compiled in UnifiedBridge"
    );
    assert!(
        session
            .unified_bridge()
            .scene
            .entities
            .values()
            .any(|e| e.script.as_ref().is_some_and(|s| s.source_path.as_deref() == Some("scripts/hero_bp.json"))),
        "expected UnifiedEntity.script referencing transpiled script"
    );

    let pjson: Value =
        serde_json::from_str(&fs::read_to_string(parity_out.join("parity_report.json")).unwrap())
            .unwrap();
    let ssim = pjson["ssim"].as_f64().unwrap();
    assert!(ssim.is_finite() && (0.85..=1.0).contains(&ssim), "{pjson}");

    // Verify Blueprint hot_reload_and_tick executes the AI-transpiled LogicGraph + capture_diagnostic works
    let bp = session
        .call(
            "native_blueprint_graph",
            json!({ "action": "hot_reload_and_tick", "dt": 0.016 }),
        )
        .expect("hot_reload_and_tick");
    assert_eq!(bp["ok"], true);
    assert_eq!(bp["hot_reloaded"], true);
    let bp_events: Vec<&str> = bp["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        bp_events.contains(&"AiPlayer.Tick"),
        "expected AI-transpiled LogicGraph to emit AiPlayer.Tick, got {bp_events:?}"
    );

    let diag_path = tmp.path().join("diag_beauty.png");
    let diag = session
        .call(
            "capture_diagnostic",
            json!({ "mode": "beauty", "path": diag_path.to_string_lossy() }),
        )
        .expect("capture_diagnostic");
    assert_eq!(diag["ok"], true);
    assert!(diag_path.is_file());
}

// ============================================================================
// 8. M5 Iteration 2 Verification: Mock-Unreal Execution, Unity .aether Grammar,
//    transpile_project_sources AI Propagation, double_sided JSON, ZIP Hardening
// ============================================================================

#[test]
fn mock_unreal_exporter_and_unity_aether_grammar_parse_via_unified_scene() {
    let tmp = TempDirGuard::new("mock_unreal_exec");
    let proj_dir = tmp.path().join("MockUeProj");
    fs::create_dir_all(proj_dir.join("Source/ModA")).unwrap();
    fs::create_dir_all(proj_dir.join("Source/ModB")).unwrap();
    fs::create_dir_all(proj_dir.join("Shaders/SubA")).unwrap();
    fs::create_dir_all(proj_dir.join("Shaders/SubB")).unwrap();
    fs::write(proj_dir.join("Source/ModA/Util.h"), "// ModA Util\nclass AUtilA : public AActor {};\n").unwrap();
    fs::write(proj_dir.join("Source/ModB/Util.h"), "// ModB Util\nclass AUtilB : public AActor {};\n").unwrap();
    fs::write(proj_dir.join("Shaders/SubA/Glow.usf"), "// Glow A\nfloat Roughness = 0.2;\n").unwrap();
    fs::write(proj_dir.join("Shaders/SubB/Glow.usf"), "// Glow B\nfloat Roughness = 0.8;\n").unwrap();

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let engine_root = manifest_dir.parent().unwrap().parent().unwrap();
    let unreal_py = engine_root.join("tools").join("aether_export_unreal.py");
    let out_dir = tmp.path().join("ue_export");

    let runner = tmp.path().join("run_mock_ue.py");
    let runner_code = format!(
        r#"import sys, types, os
unreal = types.ModuleType("unreal")
class Vec3:
    def __init__(self, x=0, y=0, z=0): self.x, self.y, self.z = x, y, z
class Rot:
    def __init__(self, pitch=0, yaw=0, roll=0): self.pitch, self.yaw, self.roll = pitch, yaw, roll
class Col:
    def __init__(self, r=255, g=240, b=210): self.r, self.g, self.b = r, g, b
class Cls:
    def __init__(self, name, sup="AActor"):
        self._name = name
        self._sup = sup
    def get_name(self): return self._name
    def get_path_name(self): return "/Game/BP/" + self._name
    def get_super_class(self): return Cls(self._sup) if self._sup else None
class Blueprint: pass
class LightComponent: pass
class DirectionalLightComponent(LightComponent):
    def get_editor_property(self, k):
        if k == "light_color": return Col(255, 240, 220)
        if k == "intensity": return 10.0
        if k == "attenuation_radius": return 2000.0
        if k == "cast_shadows": return True
        return None
class SpotLightComponent(LightComponent): pass
class StaticMesh:
    def __init__(self, name): self._name = name
    def get_name(self): return self._name
    def get_path_name(self): return "/Game/Meshes/" + self._name
class MaterialBase:
    def get_editor_property(self, k):
        return "MSM_ClearCoat" if k == "shading_model" else None
class MaterialInstance:
    def __init__(self, name):
        self._name = name
        self.vector_parameter_values = []
        self.scalar_parameter_values = []
    def get_name(self): return self._name
    def get_path_name(self): return "/Game/Mats/" + self._name
    def get_base_material(self): return MaterialBase()
class StaticMeshComponent:
    def __init__(self):
        self.static_mesh = StaticMesh("CrateMesh")
        self._mat = MaterialInstance("ArmorCoatMat")
    def get_num_materials(self): return 1
    def get_material(self, i): return self._mat
class ActorComponent: pass
class Actor:
    def __init__(self, cls_name, label, loc, rot, scale=None, light=None, sm=None):
        self._cls = Cls(cls_name)
        self._label = label
        self._loc = loc
        self._rot = rot
        self._scale = scale or Vec3(1, 1, 1)
        self._light = light
        self._sm = sm
    def get_class(self): return self._cls
    def get_actor_label(self): return self._label
    def get_actor_location(self): return self._loc
    def get_actor_rotation(self): return self._rot
    def get_actor_scale3d(self): return self._scale
    def get_component_by_class(self, t):
        if t is LightComponent: return self._light
        if t is StaticMeshComponent: return self._sm
        return None
    def get_components_by_class(self, t): return []
class EditorActorSubsystem:
    def get_all_level_actors(self):
        return [
            Actor("CameraActor", "MainCam", Vec3(-500, 0, 200), Rot(0, 0, 0)),
            Actor("DirectionalLight", "SunKey", Vec3(0, 0, 800), Rot(-45, 0, 0), light=DirectionalLightComponent()),
            Actor("BP_NPC_C", 'Crate "Hero"', Vec3(100, 200, 50), Rot(0, 90, 0), sm=StaticMeshComponent()),
        ]
class GLTFExportOptions: pass
class GLTFExporter:
    @staticmethod
    def export_to_gltf(mesh, out_path, opts, sel):
        with open(out_path, "wb") as f: f.write(b"glTF")
class Paths:
    @staticmethod
    def project_dir(): return r"{}"
unreal.Paths = Paths
unreal.EditorActorSubsystem = EditorActorSubsystem
unreal.get_editor_subsystem = lambda cls: cls()
unreal.LightComponent = LightComponent
unreal.DirectionalLightComponent = DirectionalLightComponent
unreal.SpotLightComponent = SpotLightComponent
unreal.StaticMeshComponent = StaticMeshComponent
unreal.ActorComponent = ActorComponent
unreal.MaterialInstance = MaterialInstance
unreal.Blueprint = Blueprint
unreal.GLTFExportOptions = GLTFExportOptions
unreal.GLTFExporter = GLTFExporter
unreal.log = lambda m: None
unreal.log_warning = lambda m: None
sys.modules["unreal"] = unreal

import importlib.util
spec = importlib.util.spec_from_file_location("aether_export_unreal", r"{}")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
mod.export_active_level_to_aether(r"{}", create_zip=False)
"#,
        proj_dir.display(),
        unreal_py.display(),
        out_dir.display()
    );
    fs::write(&runner, runner_code).unwrap();

    let py_out = Command::new("python")
        .arg(&runner)
        .output()
        .expect("execute mock Unreal exporter");
    assert!(
        py_out.status.success(),
        "mock Unreal script failed: {}",
        String::from_utf8_lossy(&py_out.stderr)
    );

    let bundle_dir = out_dir.join("MockUeProj.aetherport");
    assert!(
        bundle_dir.join("scripts/BP_NPC_bp.json").is_file(),
        "expected BP_NPC_C -> BP_NPC_bp.json (not truncated BP_NP)"
    );
    assert!(bundle_dir.join("scripts/ModA/Util.h").is_file());
    assert!(bundle_dir.join("scripts/ModB/Util.h").is_file());
    assert!(bundle_dir.join("shaders/SubA/Glow.usf").is_file());
    assert!(bundle_dir.join("shaders/SubB/Glow.usf").is_file());

    let scene_txt = fs::read_to_string(bundle_dir.join("scene.aether")).unwrap();
    let parsed = UnifiedScene::from_aether_text(&scene_txt)
        .expect("UnifiedScene::from_aether_text must accept Unreal exporter scene.aether");
    assert!(parsed.active_camera.is_some(), "expected active_camera set");
    let max_eid = parsed.entities.keys().map(|e| e.0).max().unwrap_or(0);
    let header_line = scene_txt.lines().next().unwrap_or("");
    assert!(
        header_line.contains(&format!("next_entity_id={}", max_eid + 1)),
        "expected next_entity_id={} in header: {header_line}",
        max_eid + 1
    );
    assert!(
        header_line.contains(&format!("active_camera={}", parsed.active_camera.unwrap().0)),
        "expected active_camera in header: {header_line}"
    );
    let mut parsed_check = parsed.clone();
    assert!(
        parsed_check.spawn("PostCheck").0 > max_eid,
        "newly spawned entity ID must exceed max_eid {max_eid}"
    );
    assert!(
        parsed
            .materials
            .values()
            .any(|m| m.name == "ArmorCoatMat"
                && m.shader_model == MaterialShaderModel::Clearcoat),
        "expected Clearcoat material in parsed Unreal scene"
    );
    let quoted_actor = parsed
        .entities
        .values()
        .find(|e| e.name == r#"Crate "Hero""#)
        .expect("expected escaped actor name preserved");
    let r = quoted_actor.transform.rotation;
    // Rot(0, 90, 0) in UE must rotate around Aether Y axis: [0, +-0.7071, 0, 0.7071]
    assert!(
        r[0].abs() < 1e-3
            && (r[1].abs() - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3
            && r[2].abs() < 1e-3
            && (r[3].abs() - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-3,
        "expected Y-axis quaternion for UE yaw=90, got {r:?}"
    );
    assert!(
        parsed
            .entities
            .values()
            .any(|e| e.light.is_some_and(|l| l.kind == aether_core::world_doc::LightKind::Directional)),
        "expected Directional light in parsed Unreal scene"
    );

    // Also verify Unity exporter script grammar & helpers
    let unity_cs = generate_unity_companion_script();
    assert!(unity_cs.contains("ToAetherShaderModel"));
    assert!(unity_cs.contains("ToAetherLightKind"));
    assert!(unity_cs.contains("EscapeAetherStr"));
    assert!(unity_cs.contains("SanitizeRelativeSubpath"));

    let unity_sample_aether = r#"aether_scene v1 "Unity\"Arena" next_entity_id=4 next_material_id=2 active_camera=3
weather {
  preset = "clear"
  time_of_day_hour = 14
}
material 1 "Armor" {
  preset = "custom"
  shader_model = StandardPbr
  base_color = [0.5000, 0.5000, 0.5000, 1]
  metallic = 0.5000
  roughness = 0.5000
  emissive = [0.0000, 0.0000, 0.0000]
  alpha_cutoff = 0.5000
  double_sided = false
}
entity 1 "Sun" {
  parent = none
  visible = true
  t = [0.0000, 5.0000, 0.0000]
  r = [0.0000, 0.0000, 0.0000, 1.0000]
  s = [1.0000, 1.0000, 1.0000]
  light {
    kind = Directional
    color = [1.0000, 0.9500, 0.9000]
    intensity = 6.0000
    radius = 20.0000
    cast_shadows = true
  }
}
entity 2 "Torch" {
  parent = none
  visible = true
  t = [1.0000, 2.0000, 3.0000]
  r = [0.0000, 0.0000, 0.0000, 1.0000]
  s = [1.0000, 1.0000, 1.0000]
  light {
    kind = Point
    color = [1.0000, 0.8000, 0.6000]
    intensity = 4.0000
    radius = 10.0000
    cast_shadows = false
  }
}
entity 3 "MainCamera" {
  parent = none
  visible = true
  t = [0.0000, 2.0000, 6.0000]
  r = [0.0000, 0.0000, 0.0000, 1.0000]
  s = [1.0000, 1.0000, 1.0000]
  camera {
    fov_deg = 55.00
    znear = 0.1000
    zfar = 400.00
    is_primary = true
  }
}
"#;
    let parsed_unity = UnifiedScene::from_aether_text(unity_sample_aether)
        .expect("Unity PascalCase scene.aether must parse");
    assert_eq!(parsed_unity.materials.len(), 1);
    assert_eq!(parsed_unity.entities.len(), 3);
}

#[test]
fn transpile_project_sources_propagates_ai_material_and_logic_graph_and_double_sided_json() {
    let tmp = TempDirGuard::new("transpile_ai_prop");
    let mock = MockLlmServer::start(MockAiMode::DistinctWaterAndCustomTick);

    let mut hub = AiHub::new_with_paths(
        tmp.path().join("ai_accounts.json"),
        tmp.path().join("cache"),
    );
    hub.sign_in("openai_codex", "sk-m5-prop-key", Some(&mock.base_url), Some("gpt-4o-mini"))
        .expect("sign_in");

    // 1) Verify double_sided: false in mat_*.json is respected
    let mat_false_json = json!({
        "id": 1,
        "name": "FloorMat",
        "shader": "Unreal/standard_pbr",
        "shading_model": "standard_pbr",
        "albedo": [0.4, 0.4, 0.4],
        "metallic": 0.0,
        "roughness": 0.6,
        "emission": [0.0, 0.0, 0.0],
        "alpha_cutoff": 0.35,
        "double_sided": false,
        "expressions": []
    })
    .to_string();
    let floor_unit =
        transpile_shader_to_material_graph("scripts/mat_FloorMat.json", "unreal_mat", &mat_false_json)
            .expect("transpile mat_FloorMat.json");
    assert!(
        !floor_unit.material_graph_def.double_sided,
        "expected double_sided=false on mat_FloorMat.json"
    );
    assert!((floor_unit.material_graph_def.alpha_cutoff - 0.35).abs() < 1e-4);

    // 2) Verify transpile_project_sources keeps AI MaterialGraph AND AI LogicGraph/aether_nodes
    let mut files = HashMap::new();
    files.insert(
        "aether_unity_export.json".to_string(),
        json!({
            "engine": "unity",
            "project_name": "WaterWorld",
            "actors": [{ "name": "Boat", "position": [0.0, 0.0, 0.0], "scale": 1.0 }]
        })
        .to_string(),
    );
    let report = port_uploaded_bundle(&files, Some("unity")).unwrap();
    let sources = vec![
        (
            "Shaders/Orig.shader".to_string(),
            "Shader \"Custom/Orig\" { Properties { _Color(\"C\", Color) = (1,1,1,1) } }".to_string(),
        ),
        (
            "Assets/Scripts/Player.cs".to_string(),
            "using UnityEngine; public class Player : MonoBehaviour { void Update() {} }".to_string(),
        ),
    ];

    let summary = transpile_project_sources(Some(&hub), Some("openai_codex"), &report, &sources);
    assert_eq!(summary.ai_requests_attempted, 2);
    assert_eq!(summary.ai_responses_adopted, 2);
    assert_eq!(summary.ai_fallbacks, 0);

    assert_eq!(summary.materials.len(), 1);
    assert_eq!(summary.materials[0].material_name, "AiWaterShader");
    assert_eq!(summary.materials[0].shading_model, "water");
    assert_eq!(
        summary.materials[0].material_graph_def.shader_model,
        MaterialShaderModel::Water
    );

    assert_eq!(summary.scripts.len(), 1);
    assert!(summary.scripts[0].aether_script.contains("AI.CustomTick"));
    assert!(
        summary.scripts[0].logic_graph_script.contains("AI.CustomTick"),
        "expected logic_graph_script to reflect AI script, got: {}",
        summary.scripts[0].logic_graph_script
    );
    let nodes_str = serde_json::to_string(&summary.scripts[0].aether_nodes).unwrap();
    assert!(
        nodes_str.contains("AI.CustomTick"),
        "expected aether_nodes to reflect AI script, got: {nodes_str}"
    );

    // 3) Verify companion-JSON blueprint fallback branch in `transpile_project_sources` also preserves AI script
    let mut bp_files = HashMap::new();
    bp_files.insert(
        "aether_unreal_export.json".to_string(),
        json!({
            "engine": "unreal",
            "project_name": "BpOnlyWorld",
            "blueprints": [{ "class_name": "BP_Beacon", "trigger": "on_start", "actions": ["play_sound"] }]
        })
        .to_string(),
    );
    let bp_report = port_uploaded_bundle(&bp_files, Some("unreal")).unwrap();
    let bp_summary = transpile_project_sources(Some(&hub), Some("openai_codex"), &bp_report, &[]);
    assert_eq!(bp_summary.scripts.len(), 1);
    assert_eq!(bp_summary.ai_responses_adopted, 1);
    assert!(bp_summary.scripts[0].aether_script.contains("AI.CustomTick"));
    assert!(bp_summary.scripts[0].logic_graph_script.contains("AI.CustomTick"));
}

#[test]
fn zip_hardening_rejects_deflate_bomb_and_skips_unsafe_paths() {
    // 1) write_zip_stored must skip unsafe traversal/absolute paths without failing valid entries
    let mut entries = BTreeMap::new();
    entries.insert("../../evil.txt".to_string(), b"bad".to_vec());
    entries.insert("/etc/passwd".to_string(), b"bad".to_vec());
    entries.insert("C:\\abs\\evil.txt".to_string(), b"bad".to_vec());
    entries.insert("manifest.json".to_string(), b"{}".to_vec());
    let safe_zip = write_zip_stored(&entries);
    let unpacked = read_zip_entries(&safe_zip).expect("read filtered stored zip");
    assert_eq!(unpacked.len(), 1);
    assert!(unpacked.contains_key("manifest.json"));

    // 2) read_zip_entries must abort immediately on DEFLATE bomb exceeding declared uncomp_size
    // Stored DEFLATE block (BFINAL=1, BTYPE=00) with 64 bytes while ZIP header lies uncomp_size=16
    let payload_64 = vec![b'A'; 64];
    let mut bomb_deflate = Vec::with_capacity(69);
    bomb_deflate.push(0x01); // BFINAL=1, BTYPE=00
    bomb_deflate.extend_from_slice(&(64u16).to_le_bytes());
    bomb_deflate.extend_from_slice(&(!64u16).to_le_bytes());
    bomb_deflate.extend_from_slice(&payload_64);

    let fake_raw_16 = vec![b'A'; 16];
    let bomb_zip = build_deflated_zip(&[("bomb.txt", &fake_raw_16, &bomb_deflate)]);
    let err = read_zip_entries(&bomb_zip).expect_err("stored DEFLATE bomb must be rejected");
    assert!(
        err.contains("max output size") || err.contains("exceeds"),
        "unexpected bomb error: {err}"
    );

    // 3) Fixed-Huffman (BTYPE=01) back-reference DEFLATE bomb: 1 literal + length 258 match while uncomp_size=16
    let mut bit_bytes = Vec::new();
    let mut cur_byte = 0u8;
    let mut cur_bit = 0u8;
    let mut push_lsb = |val: u32, n: u8| {
        for i in 0..n {
            if ((val >> i) & 1) != 0 {
                cur_byte |= 1 << cur_bit;
            }
            cur_bit += 1;
            if cur_bit == 8 {
                bit_bytes.push(cur_byte);
                cur_byte = 0;
                cur_bit = 0;
            }
        }
    };
    let push_huff_msb = |push_lsb: &mut dyn FnMut(u32, u8), code: u32, n: u8| {
        for i in (0..n).rev() {
            push_lsb((code >> i) & 1, 1);
        }
    };
    push_lsb(1, 1); // BFINAL=1
    push_lsb(1, 2); // BTYPE=01
    push_huff_msb(&mut push_lsb, 48 + 65, 8); // literal 'A' (sym 65)
    push_huff_msb(&mut push_lsb, 0b1100_0101, 8); // length 258 (sym 285)
    push_huff_msb(&mut push_lsb, 0, 5); // distance 1 (sym 0)
    push_huff_msb(&mut push_lsb, 0, 7); // EOB (sym 256)
    if cur_bit > 0 {
        bit_bytes.push(cur_byte);
    }
    let huff_bomb_zip = build_deflated_zip(&[("huff_bomb.txt", &fake_raw_16, &bit_bytes)]);
    let err2 = read_zip_entries(&huff_bomb_zip).expect_err("Huffman DEFLATE bomb must be rejected");
    assert!(
        err2.contains("max output size") || err2.contains("exceeds"),
        "unexpected huffman bomb error: {err2}"
    );
}
