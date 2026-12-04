//! Integration tests for M2 (`P06`, `P07`, `P08`) in `aether-host`.

use aether_core::asset_meta::{AssetId, AssetRegistry};
use aether_host::app::{AppConfig, NativeAgentSession};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct TestDir {
    path: PathBuf,
}

impl TestDir {
    fn new(label: &str) -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let id = SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target-test")
            });
        let dir = base
            .join("m2_pipeline_tests")
            .join(format!("{label}_{}_{}", std::process::id(), id));
        fs::create_dir_all(&dir).expect("create test dir");
        Self { path: dir }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn minimal_glb_bytes() -> Vec<u8> {
    let mut bin = Vec::new();
    for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&f.to_le_bytes());
    }
    let doc = json!({
        "asset": { "version": "2.0" },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "mesh": 0 }],
        "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 } }] }],
        "buffers": [{ "byteLength": bin.len() }],
        "bufferViews": [{ "buffer": 0, "byteOffset": 0, "byteLength": bin.len(), "target": 34962 }],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": 3,
            "type": "VEC3",
            "min": [0.0, 0.0, 0.0],
            "max": [1.0, 1.0, 0.0]
        }]
    });
    let mut jb = serde_json::to_vec(&doc).unwrap();
    while !jb.len().is_multiple_of(4) {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&jb);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    glb
}

#[test]
fn asset_registry_and_save_load_aether_survive_rename_and_move() {
    let dir = TestDir::new("uuid_move");
    let assets_dir = dir.path.join("assets");
    fs::create_dir_all(&assets_dir).unwrap();
    let orig = assets_dir.join("crate.glb");
    fs::write(&orig, minimal_glb_bytes()).unwrap();

    let mut session = NativeAgentSession::open(AppConfig {
        width: 128,
        height: 128,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open session");

    let imp = session
        .call("native_import_asset", json!({ "path": orig.to_string_lossy() }))
        .expect("import crate.glb");
    let uid = imp["asset_id"].as_str().expect("asset_id").to_string();
    assert!(!uid.is_empty());

    let scene_file = dir.path.join("world.aether");
    session
        .call("native_save_aether", json!({ "path": scene_file.to_string_lossy() }))
        .expect("save .aether");

    let dest_dir = assets_dir.join("props").join("level1");
    fs::create_dir_all(&dest_dir).unwrap();
    let moved = dest_dir.join("crate_moved.glb");
    fs::rename(&orig, &moved).unwrap();
    fs::rename(
        AssetRegistry::sidecar_path(&orig),
        AssetRegistry::sidecar_path(&moved),
    )
    .unwrap();

    let resolved = session
        .call(
            "native_asset_registry",
            json!({
                "action": "resolve",
                "asset_id": uid,
                "root": assets_dir.to_string_lossy(),
            }),
        )
        .expect("resolve moved asset");
    assert!(
        resolved["path"].as_str().unwrap().contains("crate_moved.glb"),
        "{resolved}"
    );

    let loaded = session
        .call("native_load_aether", json!({ "path": scene_file.to_string_lossy() }))
        .expect("load .aether");
    assert_eq!(loaded["ok"], true);
    let aid: AssetId = uid.parse().unwrap();
    let _ = aid;
}

#[test]
fn cook_and_package_validate_orm_rejects_srgb_and_accepts_linear() {
    let dir = TestDir::new("validate_orm");
    let tex = dir.path.join("material_orm.png");
    fs::write(&tex, b"dummy").unwrap();
    let meta = AssetRegistry::sidecar_path(&tex);
    fs::write(
        &meta,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "asset_id": AssetId::new_v4().to_string(),
            "kind": "texture",
            "source_hash": "deadbeef01234567",
            "import_settings": {
                "channel_role": "orm",
                "color_space": "srgb"
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let mut session = NativeAgentSession::open(AppConfig {
        width: 64,
        height: 64,
        backend: wgpu::Backends::VULKAN,
        ray_traced_shadows: false,
        taa: false,
    })
    .expect("open session");

    let out_dir = dir.path.join("cook_out");
    let err = session
        .call(
            "native_cook_and_package",
            json!({
                "output_dir": out_dir.to_string_lossy(),
                "texture_dim": 16,
                "target": "windows",
                "validate_orm": true,
            }),
        )
        .err();
    // validate_orm checks CWD and out_dir.parent() (dir.path), so dir.path's bad meta is caught!
    let msg = err.expect("expected validate_orm error on sRGB ORM meta").to_ascii_lowercase();
    assert!(msg.contains("orm") && msg.contains("srgb"), "{msg}");

    // Fix color_space to linear -> cook succeeds
    fs::write(
        &meta,
        serde_json::to_string_pretty(&json!({
            "schema_version": 1,
            "asset_id": AssetId::new_v4().to_string(),
            "kind": "texture",
            "source_hash": "deadbeef01234567",
            "import_settings": {
                "channel_role": "orm",
                "color_space": "linear"
            }
        }))
        .unwrap(),
    )
    .unwrap();

    let ok = session
        .call(
            "native_cook_and_package",
            json!({
                "output_dir": out_dir.to_string_lossy(),
                "texture_dim": 16,
                "target": "windows",
                "validate_orm": true,
            }),
        )
        .expect("linear ORM cook succeeds");
    assert_eq!(ok["ok"], true);
}

#[test]
fn aether_cook_cli_accepts_provenance_rejects_file_output_and_cooks_apak() {
    let dir = TestDir::new("aether_cook_cli");
    let in_dir = dir.path.join("in");
    fs::create_dir_all(&in_dir).unwrap();
    fs::write(in_dir.join("tri.glb"), minimal_glb_bytes()).unwrap();

    let cook_bin = Path::new(env!("CARGO_BIN_EXE_aether-cook"));

    // 1. --provenance IS accepted in M5 (env.py:917 M5 gate), while unknown probe flag fails
    let probe = Command::new(cook_bin)
        .args(["--provenance", "--__e2e_probe_invalid__"])
        .output()
        .expect("run aether-cook probe");
    assert!(!probe.status.success());
    let probe_err = String::from_utf8_lossy(&probe.stderr).to_ascii_lowercase();
    assert!(!probe_err.contains("unknown flag '--provenance'"), "{probe_err}");
    assert!(probe_err.contains("unknown flag '--__e2e_probe_invalid__'"), "{probe_err}");

    // 2. Output pointing to existing regular file must fail
    let blocking = dir.path.join("blocking_file");
    fs::write(&blocking, b"not a dir").unwrap();
    let bad_out = Command::new(cook_bin)
        .args([
            "--input",
            &in_dir.to_string_lossy(),
            "--output",
            &blocking.to_string_lossy(),
        ])
        .output()
        .expect("run aether-cook bad out");
    assert!(!bad_out.status.success());

    // 3. Valid cook writes checksum-verified .apak
    let out_dir = dir.path.join("out");
    let ok = Command::new(cook_bin)
        .args([
            "--input",
            &in_dir.to_string_lossy(),
            "--output",
            &out_dir.to_string_lossy(),
            "--texture-dim",
            "32",
        ])
        .output()
        .expect("run aether-cook");
    assert!(
        ok.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let summary: Value = serde_json::from_slice(&ok.stdout).expect("json stdout");
    assert_eq!(summary["ok"], true);
    assert!(summary["apak_entries"].as_u64().unwrap() >= 2);
    let apak_bytes = fs::read(out_dir.join("cooked.apak")).expect("read cooked.apak");
    let reader = aether_render::ApakReader::open(&apak_bytes).expect("open apak");
    reader.verify_all().expect("verify apak checksums");
}
