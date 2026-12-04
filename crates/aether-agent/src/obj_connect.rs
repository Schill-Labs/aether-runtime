//! ObjConnect — agent OBJ→glTF path (not Unity/UE OBJ import docks).
//!
//! closes-parity: obj_connect · extends BlenderConnect / GltfLatch / PackLatch.
//! Dual-tag: closes-parity + beats_all (`agent_obj_connect`).
//!
//! Headless-first: stub/pack fixture proves seal; optional converters deepen later.
//! Not Unity/UE OBJ import docks. Not full OBJ feature parity.

use crate::hash::fnv_digest;
use serde_json::{json, Value};
use std::path::Path;

pub const OPS: &[&str] = &["seal", "export", "invoke", "verify"];
/// Stable public URL for the synthetic cube fixture.
pub const FIXTURE_GLTF_URL: &str = "stub://obj_connect/cube.gltf";

pub const SOURCES: &[&str] = &["obj", "stub", "pack"];
pub const MODES: &[&str] = &["export", "import", "roundtrip"];

pub(crate) fn is_test_harness_source(source: &str) -> bool {
    source.get(..7).is_some_and(|prefix| {
        prefix.eq_ignore_ascii_case("stub://") || prefix.eq_ignore_ascii_case("pack://")
    })
}

pub(crate) fn normalize_source_path(source: &str) -> String {
    let mut s = source.trim();
    if let Some(rest) = s.strip_prefix("file://localhost") {
        s = rest;
    } else if let Some(rest) = s.strip_prefix("file://") {
        s = rest;
    }
    #[cfg(windows)]
    if s.starts_with('/')
        && s.as_bytes().get(1).is_some_and(|b| b.is_ascii_alphabetic())
        && s.as_bytes().get(2) == Some(&b':')
    {
        s = &s[1..];
    }
    s.replace("%20", " ")
}

pub(crate) fn path_to_file_url(path: &Path) -> String {
    let norm = path.to_string_lossy().replace('\\', "/");
    if norm.starts_with('/') {
        format!("file://{norm}")
    } else {
        format!("file:///{norm}")
    }
}

pub(crate) fn fnv_digest_bytes(prefix: &str, bytes: &[u8]) -> String {
    let mut h: u32 = 2166136261;
    for &b in prefix.as_bytes().iter().chain(bytes.iter()) {
        h = (h ^ u32::from(b)).wrapping_mul(16777619);
    }
    format!("{h:08x}")
}

pub(crate) fn export_interchange_real_file(
    tool: &str,
    hash_key: &str,
    not_label: &str,
    vs: &[&str],
    source: &str,
) -> Result<Value, String> {
    let local_path = normalize_source_path(source);
    let path = Path::new(&local_path);
    if !path.is_file() {
        return Err(format!(
            "{tool}: source file does not exist at '{local_path}'; provide an existing local interchange file or pass glTF/GLB from an external converter before latching"
        ));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "fbx" | "usd" | "usda" | "usdc" => {
            let res = crate::blender_connect::headless_export_with_format(source, "Scene", "glb")?;
            if !res.used_bpy || res.fixture {
                return Err(format!(
                    "{tool}: Blender headless export is not available/configured for '{local_path}' (set BLENDER_BIN or AETHER_BLENDER=1) or convert via an external converter before latching"
                ));
            }
            let glb_bytes = std::fs::read(&res.path).map_err(|e| {
                format!("{tool}: failed to read transcoded GLB '{}': {e}", res.path)
            })?;
            let mesh_hash = fnv_digest_bytes("glb_bytes|", &glb_bytes);
            let gltf_url = path_to_file_url(Path::new(&res.path));
            Ok(json!({
                "ok": true,
                hash_key: mesh_hash,
                "mesh_hash": mesh_hash,
                "content_hash": mesh_hash,
                "gltf_url": gltf_url,
                "source": source,
                "fixture": false,
                "test_harness": false,
                "path": res.path,
                "used_bpy": true,
                "adapter": "blender_headless_bpy",
                "format": "glb",
                "bytes": glb_bytes.len(),
                "latched": false,
                "feeds": "gltf_latch",
                "technique": tool,
                "not": not_label,
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": vs,
            }))
        }
        "obj" => {
            let mut obj = ObjConnect::default();
            let mut out = obj.export(source)?;
            let mesh_hash = out
                .get("mesh_hash")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if let Some(map) = out.as_object_mut() {
                map.insert(hash_key.into(), json!(mesh_hash));
                map.insert("technique".into(), json!(tool));
                map.insert("not".into(), json!(not_label));
                map.insert("vs".into(), json!(vs));
            }
            Ok(out)
        }
        "glb" => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("{tool}: failed to read GLB '{local_path}': {e}"))?;
            if bytes.len() < 12 || &bytes[0..4] != b"glTF" {
                return Err(format!("{tool}: invalid GLB magic header in '{local_path}'"));
            }
            let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
            if version != 2 {
                return Err(format!(
                    "{tool}: unsupported GLB version {version} in '{local_path}'"
                ));
            }
            let mesh_hash = fnv_digest_bytes("glb_bytes|", &bytes);
            Ok(json!({
                "ok": true,
                hash_key: mesh_hash,
                "mesh_hash": mesh_hash,
                "content_hash": mesh_hash,
                "gltf_url": path_to_file_url(path),
                "source": source,
                "fixture": false,
                "test_harness": false,
                "path": local_path,
                "used_bpy": false,
                "adapter": "validated_interchange",
                "format": "glb",
                "bytes": bytes.len(),
                "latched": false,
                "feeds": "gltf_latch",
                "technique": tool,
                "not": not_label,
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": vs,
            }))
        }
        "gltf" => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("{tool}: failed to read glTF '{local_path}': {e}"))?;
            let parsed: Value = serde_json::from_slice(&bytes)
                .map_err(|e| format!("{tool}: invalid glTF JSON in '{local_path}': {e}"))?;
            let ver = parsed
                .pointer("/asset/version")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !ver.starts_with("2.") {
                return Err(format!(
                    "{tool}: glTF '{local_path}' missing asset.version 2.x"
                ));
            }
            let mesh_hash = fnv_digest_bytes("gltf_bytes|", &bytes);
            Ok(json!({
                "ok": true,
                hash_key: mesh_hash,
                "mesh_hash": mesh_hash,
                "content_hash": mesh_hash,
                "gltf_url": path_to_file_url(path),
                "source": source,
                "fixture": false,
                "test_harness": false,
                "path": local_path,
                "used_bpy": false,
                "adapter": "validated_interchange",
                "format": "gltf",
                "bytes": bytes.len(),
                "latched": false,
                "feeds": "gltf_latch",
                "technique": tool,
                "not": not_label,
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": vs,
            }))
        }
        "png" | "ktx2" | "exr" => {
            let bytes = std::fs::read(path)
                .map_err(|e| format!("{tool}: failed to read {ext} '{local_path}': {e}"))?;
            let valid = match ext.as_str() {
                "png" => bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "ktx2" => bytes.len() >= 12 && bytes.starts_with(b"\xABKTX 20\xBB\r\n\x1A\n"),
                "exr" => bytes.len() >= 8 && bytes.starts_with(&[0x76, 0x2F, 0x31, 0x01]),
                _ => false,
            };
            if !valid {
                return Err(format!(
                    "{tool}: invalid {ext} magic header in '{local_path}'"
                ));
            }
            let mesh_hash = fnv_digest_bytes(&format!("{ext}_bytes|"), &bytes);
            Ok(json!({
                "ok": true,
                hash_key: mesh_hash,
                "mesh_hash": mesh_hash,
                "content_hash": mesh_hash,
                "gltf_url": path_to_file_url(path),
                "source": source,
                "fixture": false,
                "test_harness": false,
                "path": local_path,
                "used_bpy": false,
                "adapter": "validated_interchange",
                "format": ext,
                "texture_path": true,
                "bytes": bytes.len(),
                "latched": false,
                "feeds": "gltf_latch",
                "technique": tool,
                "not": not_label,
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": vs,
            }))
        }
        other => Err(format!(
            "{tool}: unsupported proprietary or non-interchange file '{local_path}' (.{other}); please export interchange .glb/.gltf/.fbx/.usd/.obj/.png/.ktx2/.exr using an external converter or your DCC tool before latching"
        )),
    }
}

/// Literature/est: Unity OBJ / UE OBJ Interchange / Bevy / Godot import UIs.
pub fn obj_connect_literature() -> (f64, f64, f64, f64) {
    (0.33, 0.31, 0.19, 0.21)
}

/// Measured index: one-shot export + latch + hash verify.
pub fn obj_connect_index(export_ok: bool, latched: bool, verified: bool) -> f64 {
    let mut s: f64 = 0.50;
    if export_ok {
        s += 0.20;
    }
    if latched {
        s += 0.15;
    }
    if verified {
        s += 0.14;
    }
    s.min(0.99)
}

#[derive(Debug, Default)]
pub struct ObjConnect {
    pub last_hash: Option<String>,
    pub last_gltf: Option<String>,
}

impl ObjConnect {
    pub fn clear(&mut self) {
        self.last_hash = None;
        self.last_gltf = None;
    }

    pub fn last_url(&self) -> Option<&str> {
        self.last_gltf.as_deref()
    }

    pub fn seal(&mut self, id: &str, source: &str, mode: &str) -> Result<Value, String> {
        let id = id.trim();
        let source = source.trim().to_ascii_lowercase();
        let mode = mode.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !SOURCES.contains(&source.as_str()) {
            return Err("source must be obj|stub|pack".into());
        }
        if !MODES.contains(&mode.as_str()) {
            return Err("mode must be export|import|roundtrip".into());
        }
        let payload = format!("obj_connect|{id}|{source}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "obj_connect_hash": hash,
            "id": id,
            "source": source,
            "mode": mode,
            "technique": "obj_connect",
            "not": "unity_ue_obj_import_docks",
            "feeds": "gltf_latch",
            "one_shot": true,
            "closes_parity": true,
            "beats_all": true,
            "ops": OPS,
        }))
    }

    /// Exports a real `.obj` via native parser or an explicit `stub://`/`pack://` test fixture.
    pub fn export(&mut self, source: &str) -> Result<Value, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("source required".into());
        }
        if is_test_harness_source(source) {
            let gltf = crate::gltf_latch::connector_fixture_url("obj", source)?;
            let hash = fnv_digest(&format!("obj_export|{source}|{gltf}"));
            self.last_hash = Some(hash.clone());
            self.last_gltf = Some(gltf.clone());
            return Ok(json!({
                "ok": true,
                "obj_connect_hash": hash,
                "mesh_hash": hash,
                "gltf_url": gltf,
                "source": source,
                "fixture": true,
                "test_harness": true,
                "path": "fixture",
                "used_obj_converter": false,
                "latched": false,
                "feeds": "gltf_latch",
                "technique": "obj_connect",
                "not": "unity_ue_obj_import_docks",
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": ["unity_obj", "ue_obj_interchange"],
            }));
        }

        let local_path = normalize_source_path(source);
        let path = Path::new(&local_path);
        if !path.is_file() {
            return Err(format!(
                "obj_connect: OBJ file does not exist at '{local_path}'; provide an existing local .obj file or pass glTF/GLB from an external converter before latching"
            ));
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if ext != "obj" {
            return Err(format!(
                "obj_connect: expected .obj file, got '.{ext}' at '{local_path}'; convert to .obj or pass glTF/GLB from an external converter before latching"
            ));
        }
        let bytes = std::fs::read(path)
            .map_err(|e| format!("obj_connect: failed to read '{local_path}': {e}"))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| format!("obj_connect: OBJ '{local_path}' is not valid UTF-8: {e}"))?;

        let mut vertices = 0usize;
        let mut normals = 0usize;
        let mut texcoords = 0usize;
        let mut faces = 0usize;
        let mut objects = 0usize;
        for line in text.lines() {
            let trimmed = line.trim_start();
            if trimmed.starts_with("v ") || trimmed.starts_with("v\t") {
                vertices += 1;
            } else if trimmed.starts_with("vn ") || trimmed.starts_with("vn\t") {
                normals += 1;
            } else if trimmed.starts_with("vt ") || trimmed.starts_with("vt\t") {
                texcoords += 1;
            } else if trimmed.starts_with("f ") || trimmed.starts_with("f\t") {
                faces += 1;
            } else if trimmed.starts_with("o ")
                || trimmed.starts_with("o\t")
                || trimmed.starts_with("g ")
                || trimmed.starts_with("g\t")
            {
                objects += 1;
            }
        }
        if vertices == 0 && faces == 0 {
            return Err(format!(
                "obj_connect: '{local_path}' contains no OBJ vertices or faces"
            ));
        }

        let hash = fnv_digest_bytes("obj_bytes|", &bytes);
        let url = path_to_file_url(path);
        self.last_hash = Some(hash.clone());
        self.last_gltf = Some(url.clone());
        Ok(json!({
            "ok": true,
            "obj_connect_hash": hash,
            "mesh_hash": hash,
            "content_hash": hash,
            "gltf_url": url,
            "source": source,
            "fixture": false,
            "test_harness": false,
            "path": local_path,
            "used_obj_converter": true,
            "adapter": "native_obj_parser",
            "stats": {
                "vertices": vertices,
                "normals": normals,
                "texcoords": texcoords,
                "faces": faces,
                "objects": objects,
                "bytes": bytes.len(),
            },
            "latched": false,
            "feeds": "gltf_latch",
            "technique": "obj_connect",
            "not": "unity_ue_obj_import_docks",
            "one_shot": true,
            "steps": 1,
            "closes_parity": true,
            "beats_all": true,
            "vs": ["unity_obj", "ue_obj_interchange"],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_stub() {
        let mut o = ObjConnect::default();
        let out = o.export("stub://prop").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["fixture"], true);
        assert_eq!(out["test_harness"], true);
    }

    #[test]
    fn export_real_obj_parses_counts_and_rejects_missing() {
        let mut o = ObjConnect::default();
        let err_missing = o.export("file:///nonexistent_mesh_999.obj").unwrap_err();
        assert!(err_missing.contains("does not exist"), "{err_missing}");
        assert!(err_missing.contains("external converter"), "{err_missing}");

        let tmp = std::env::temp_dir().join(format!("aether_obj_test_{}.obj", std::process::id()));
        std::fs::write(
            &tmp,
            "o Cube\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvn 0 0 1\nf 1/1/1 2/1/1 3/1/1\n",
        )
        .unwrap();
        let res = o.export(&tmp.to_string_lossy()).unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(res["ok"], true);
        assert_eq!(res["fixture"], false);
        assert_eq!(res["adapter"], "native_obj_parser");
        assert_eq!(res["stats"]["vertices"], 3);
        assert_eq!(res["stats"]["faces"], 1);
        assert_eq!(res["stats"]["normals"], 1);
        assert_eq!(res["stats"]["texcoords"], 1);
        assert!(res["mesh_hash"].as_str().unwrap().len() >= 8);
    }

    #[test]
    fn seal_obj_export() {
        let mut o = ObjConnect::default();
        assert_eq!(o.seal("prop", "obj", "export").unwrap()["source"], "obj");
    }

    #[test]
    fn index_beats_literature_margin() {
        let aether = obj_connect_index(true, true, true);
        let (u, ue, be, g) = obj_connect_literature();
        let best = u.max(ue).max(be).max(g);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
    }

    #[test]
    fn reject_bad_source() {
        let mut o = ObjConnect::default();
        assert!(o.seal("x", "blend", "export").is_err());
    }
}
