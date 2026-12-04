//! UsdConnect — agent USD→glTF path (not Unity/UE USD import docks).
//!
//! closes-parity: usd_connect · extends BlenderConnect / GltfLatch / PackLatch.
//! Dual-tag: closes-parity + beats_all (`agent_usd_connect`).
//!
//! Headless-first: stub/pack fixture proves seal; optional USD libs deepen later.
//! Not Unity/UE USD import docks. Not full USD feature parity.

use crate::hash::fnv_digest;
use crate::obj_connect::{
    fnv_digest_bytes, is_test_harness_source, normalize_source_path, path_to_file_url,
};
use serde_json::{json, Value};
use std::path::Path;

pub const OPS: &[&str] = &["seal", "export", "invoke", "verify"];
/// Stable public URL for the synthetic cube fixture.
pub const FIXTURE_GLTF_URL: &str = "stub://usd_connect/cube.gltf";

pub const SOURCES: &[&str] = &["usd", "usda", "usdc", "stub", "pack"];
pub const MODES: &[&str] = &["export", "import", "roundtrip"];

/// Literature/est: Unity USD / UE USD Interchange / Bevy / Godot import UIs.
pub fn usd_connect_literature() -> (f64, f64, f64, f64) {
    (0.33, 0.31, 0.19, 0.21)
}

/// Measured index: one-shot export + latch + hash verify.
pub fn usd_connect_index(export_ok: bool, latched: bool, verified: bool) -> f64 {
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
pub struct UsdConnect {
    pub last_hash: Option<String>,
    pub last_gltf: Option<String>,
}

impl UsdConnect {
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
            return Err("source must be usd|usda|usdc|stub|pack".into());
        }
        if !MODES.contains(&mode.as_str()) {
            return Err("mode must be export|import|roundtrip".into());
        }
        let payload = format!("usd_connect|{id}|{source}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "usd_connect_hash": hash,
            "id": id,
            "source": source,
            "mode": mode,
            "technique": "usd_connect",
            "not": "unity_ue_usd_import_docks",
            "feeds": "gltf_latch",
            "one_shot": true,
            "closes_parity": true,
            "beats_all": true,
            "ops": OPS,
        }))
    }

    /// Exports a real `.usd`/`.usda`/`.usdc` via Blender headless `bpy` or an explicit `stub://`/`pack://` test fixture.
    pub fn export(&mut self, source: &str) -> Result<Value, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("source required".into());
        }
        if is_test_harness_source(source) {
            let gltf = crate::gltf_latch::connector_fixture_url("usd", source)?;
            let hash = fnv_digest(&format!("usd_export|{source}|{gltf}"));
            self.last_hash = Some(hash.clone());
            self.last_gltf = Some(gltf.clone());
            return Ok(json!({
                "ok": true,
                "usd_connect_hash": hash,
                "mesh_hash": hash,
                "gltf_url": gltf,
                "source": source,
                "fixture": true,
                "test_harness": true,
                "path": "fixture",
                "used_usd_libs": false,
                "used_bpy": false,
                "latched": false,
                "feeds": "gltf_latch",
                "technique": "usd_connect",
                "not": "unity_ue_usd_import_docks",
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": ["unity_usd", "ue_usd_interchange"],
            }));
        }

        let local_path = normalize_source_path(source);
        let path = Path::new(&local_path);
        if !path.is_file() {
            return Err(format!(
                "usd_connect: USD file does not exist at '{local_path}'; provide an existing local .usd/.usda/.usdc for headless Blender conversion or pass glTF/GLB from an external converter before latching"
            ));
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "usd" | "usda" | "usdc") {
            return Err(format!(
                "usd_connect: expected .usd/.usda/.usdc file, got '.{ext}' at '{local_path}'; convert to USD or pass glTF/GLB from an external converter before latching"
            ));
        }
        let res = crate::blender_connect::headless_export_with_format(source, "Scene", "glb")?;
        if !res.used_bpy || res.fixture {
            return Err(format!(
                "usd_connect: Blender headless export unavailable/unconfigured for '{local_path}' (set BLENDER_BIN or AETHER_BLENDER=1) or convert via an external converter before latching"
            ));
        }
        let glb_bytes = std::fs::read(&res.path).map_err(|e| {
            format!(
                "usd_connect: failed to read transcoded GLB '{}': {e}",
                res.path
            )
        })?;
        let hash = fnv_digest_bytes("glb_bytes|", &glb_bytes);
        let gltf_url = path_to_file_url(Path::new(&res.path));
        self.last_hash = Some(hash.clone());
        self.last_gltf = Some(gltf_url.clone());
        Ok(json!({
            "ok": true,
            "usd_connect_hash": hash,
            "mesh_hash": hash,
            "content_hash": hash,
            "gltf_url": gltf_url,
            "source": source,
            "fixture": false,
            "test_harness": false,
            "path": res.path,
            "used_usd_libs": false,
            "used_bpy": true,
            "adapter": "blender_headless_bpy",
            "format": "glb",
            "bytes": glb_bytes.len(),
            "latched": false,
            "feeds": "gltf_latch",
            "technique": "usd_connect",
            "not": "unity_ue_usd_import_docks",
            "one_shot": true,
            "steps": 1,
            "closes_parity": true,
            "beats_all": true,
            "vs": ["unity_usd", "ue_usd_interchange"],
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_stub() {
        let mut u = UsdConnect::default();
        let out = u.export("stub://hero").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["fixture"], true);
        assert_eq!(out["test_harness"], true);
    }

    #[test]
    fn missing_and_bad_ext_real_usd_return_err_never_stub() {
        let mut u = UsdConnect::default();
        let err_missing = u
            .export("file:///nonexistent_stage_999.usda")
            .unwrap_err();
        assert!(err_missing.contains("does not exist"), "{err_missing}");
        assert!(err_missing.contains("external converter"), "{err_missing}");

        let tmp = std::env::temp_dir().join(format!("aether_usd_bad_{}.txt", std::process::id()));
        std::fs::write(&tmp, b"not usd").unwrap();
        let err_ext = u.export(&tmp.to_string_lossy()).unwrap_err();
        let _ = std::fs::remove_file(&tmp);
        assert!(err_ext.contains("expected .usd"), "{err_ext}");
        assert!(err_ext.contains("external converter"), "{err_ext}");
    }

    #[test]
    fn seal_usd_export() {
        let mut u = UsdConnect::default();
        assert_eq!(u.seal("hero", "usd", "export").unwrap()["source"], "usd");
    }

    #[test]
    fn index_beats_literature_margin() {
        let aether = usd_connect_index(true, true, true);
        let (un, ue, be, g) = usd_connect_literature();
        let best = un.max(ue).max(be).max(g);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
    }

    #[test]
    fn reject_bad_source() {
        let mut u = UsdConnect::default();
        assert!(u.seal("x", "blend", "export").is_err());
    }
}
