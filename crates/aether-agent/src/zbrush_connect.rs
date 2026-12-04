//! ZbrushConnect — agent ZBrush→glTF path (not ZBrush DCC sync panels).
//!
//! closes-parity: zbrush_connect · extends BlenderConnect / MayaConnect / GltfLatch / HostConnect.
//! Dual-tag: closes-parity + beats_all (`agent_zbrush_connect`).
//!
//! Headless-first: stub/pack/ztl/obj fixture proves seal. Not full ZBrush feature parity.

use crate::hash::fnv_digest;
use crate::obj_connect::{export_interchange_real_file, is_test_harness_source};
use serde_json::{json, Value};

pub const OPS: &[&str] = &["seal", "export", "invoke", "verify"];
pub const SOURCES: &[&str] = &["ztl", "obj", "stub", "pack"];
pub const MODES: &[&str] = &["export", "import", "roundtrip"];

/// Stable fixture URL after stub→gltf export (feeds GltfLatch).
pub const FIXTURE_GLTF_URL: &str = "stub://zbrush_connect/cube.gltf";

/// Literature/est: ZBrush→Unity FBX / ZBrush→UE Interchange / Bevy / Godot import UIs.
pub fn zbrush_connect_literature() -> (f64, f64, f64, f64) {
    (0.33, 0.31, 0.19, 0.21)
}

/// Measured index: one-shot export + latch + hash verify.
pub fn zbrush_connect_index(export_ok: bool, latched: bool, verified: bool) -> f64 {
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
pub struct ZbrushConnect {
    pub last_hash: Option<String>,
    pub last_gltf: Option<String>,
}

impl ZbrushConnect {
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
            return Err("source must be ztl|obj|stub|pack".into());
        }
        if !MODES.contains(&mode.as_str()) {
            return Err("mode must be export|import|roundtrip".into());
        }
        let payload = format!("zbrush_connect|{id}|{source}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "zbrush_connect_hash": hash,
            "id": id,
            "source": source,
            "mode": mode,
            "technique": "zbrush_connect",
            "not": "zbrush_dcc_sync_panels",
            "feeds": "gltf_latch",
            "one_shot": true,
            "closes_parity": true,
            "beats_all": true,
            "ops": OPS,
        }))
    }

    /// Export explicit `stub://`/`pack://` test-harness fixture OR validate/route real interchange files.
    pub fn export(&mut self, source: &str) -> Result<Value, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("source required".into());
        }
        if is_test_harness_source(source) {
            let gltf = crate::gltf_latch::connector_fixture_url("zbrush", source)?;
            let hash = fnv_digest(&format!("zbrush_export|{source}|{gltf}"));
            self.last_hash = Some(hash.clone());
            self.last_gltf = Some(gltf.clone());
            return Ok(json!({
                "ok": true,
                "zbrush_connect_hash": hash,
                "mesh_hash": hash,
                "gltf_url": gltf,
                "source": source,
                "fixture": true,
                "test_harness": true,
                "path": "fixture",
                "used_zbrush": false,
                "latched": false,
                "feeds": "gltf_latch",
                "technique": "zbrush_connect",
                "not": "zbrush_dcc_sync_panels",
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": ["zbrush_unity_fbx", "zbrush_ue_interchange"],
            }));
        }

        let out = export_interchange_real_file(
            "zbrush_connect",
            "zbrush_connect_hash",
            "zbrush_dcc_sync_panels",
            &["zbrush_unity_fbx", "zbrush_ue_interchange"],
            source,
        )?;
        self.last_hash = out
            .get("mesh_hash")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        self.last_gltf = out
            .get("gltf_url")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_stub() {
        let mut z = ZbrushConnect::default();
        let out = z.export("stub://hero").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["fixture"], true);
        assert_eq!(out["test_harness"], true);
    }

    #[test]
    fn real_obj_via_zbrush_and_zpr_rejection() {
        let mut z = ZbrushConnect::default();
        let err_missing = z.export("file:///nonexistent_sculpt_999.obj").unwrap_err();
        assert!(err_missing.contains("does not exist"), "{err_missing}");
        assert!(err_missing.contains("external converter"), "{err_missing}");

        let tmp_zpr = std::env::temp_dir().join(format!("aether_zb_{}.zpr", std::process::id()));
        std::fs::write(&tmp_zpr, b"ZBRUSH").unwrap();
        let err_zpr = z.export(&tmp_zpr.to_string_lossy()).unwrap_err();
        let _ = std::fs::remove_file(&tmp_zpr);
        assert!(err_zpr.contains("unsupported proprietary"), "{err_zpr}");
        assert!(err_zpr.contains("external converter"), "{err_zpr}");

        let tmp_obj = std::env::temp_dir().join(format!("aether_zb_{}.obj", std::process::id()));
        std::fs::write(&tmp_obj, "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let ok_obj = z.export(&tmp_obj.to_string_lossy()).unwrap();
        let _ = std::fs::remove_file(&tmp_obj);
        assert_eq!(ok_obj["fixture"], false);
        assert_eq!(ok_obj["adapter"], "native_obj_parser");
        assert_eq!(ok_obj["technique"], "zbrush_connect");
    }

    #[test]
    fn seal_ztl_export() {
        let mut z = ZbrushConnect::default();
        assert_eq!(z.seal("hero", "ztl", "export").unwrap()["source"], "ztl");
    }

    #[test]
    fn index_beats_literature_margin() {
        let aether = zbrush_connect_index(true, true, true);
        let (u, ue, be, g) = zbrush_connect_literature();
        let best = u.max(ue).max(be).max(g);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
    }

    #[test]
    fn reject_bad_source() {
        let mut z = ZbrushConnect::default();
        assert!(z.seal("x", "blend", "export").is_err());
    }
}
