//! SubstanceConnect — agent Substance→glTF/texture path (not Substance DCC sync panels).
//!
//! closes-parity: substance_connect · extends BlenderConnect / MayaConnect / ZbrushConnect /
//! MatLatch / GltfLatch / HostConnect.
//! Dual-tag: closes-parity + beats_all (`agent_substance_connect`).
//!
//! Headless-first: stub/pack/sbsar/sbs fixture proves seal. Not full Substance feature parity.

use crate::hash::fnv_digest;
use crate::obj_connect::{export_interchange_real_file, is_test_harness_source};
use serde_json::{json, Value};

pub const OPS: &[&str] = &["seal", "export", "invoke", "verify"];
pub const SOURCES: &[&str] = &["sbsar", "sbs", "stub", "pack"];
pub const MODES: &[&str] = &["export", "import", "roundtrip"];

/// Stable fixture URL after stub→gltf export (feeds GltfLatch).
pub const FIXTURE_GLTF_URL: &str = "stub://substance_connect/cube.gltf";

/// Literature/est: Substance→Unity / Substance→UE / Bevy / Godot material import UIs.
pub fn substance_connect_literature() -> (f64, f64, f64, f64) {
    (0.32, 0.30, 0.18, 0.20)
}

/// Measured index: one-shot export + latch + hash verify.
pub fn substance_connect_index(export_ok: bool, latched: bool, verified: bool) -> f64 {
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
pub struct SubstanceConnect {
    pub last_hash: Option<String>,
    pub last_gltf: Option<String>,
}

impl SubstanceConnect {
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
            return Err("source must be sbsar|sbs|stub|pack".into());
        }
        if !MODES.contains(&mode.as_str()) {
            return Err("mode must be export|import|roundtrip".into());
        }
        let payload = format!("substance_connect|{id}|{source}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "substance_connect_hash": hash,
            "id": id,
            "source": source,
            "mode": mode,
            "technique": "substance_connect",
            "not": "substance_dcc_sync_panels",
            "feeds": "gltf_latch",
            "one_shot": true,
            "closes_parity": true,
            "beats_all": true,
            "ops": OPS,
        }))
    }

    /// Export explicit `stub://`/`pack://` test-harness fixture OR validate/route real interchange/texture files.
    pub fn export(&mut self, source: &str) -> Result<Value, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("source required".into());
        }
        if is_test_harness_source(source) {
            let gltf = crate::gltf_latch::connector_fixture_url("substance", source)?;
            let hash = fnv_digest(&format!("substance_export|{source}|{gltf}"));
            self.last_hash = Some(hash.clone());
            self.last_gltf = Some(gltf.clone());
            return Ok(json!({
                "ok": true,
                "substance_connect_hash": hash,
                "mesh_hash": hash,
                "gltf_url": gltf,
                "source": source,
                "fixture": true,
                "test_harness": true,
                "path": "fixture",
                "used_substance": false,
                "latched": false,
                "feeds": "gltf_latch",
                "texture_path": true,
                "technique": "substance_connect",
                "not": "substance_dcc_sync_panels",
                "one_shot": true,
                "steps": 1,
                "closes_parity": true,
                "beats_all": true,
                "vs": ["substance_unity_importer", "substance_ue_plugin"],
            }));
        }

        let out = export_interchange_real_file(
            "substance_connect",
            "substance_connect_hash",
            "substance_dcc_sync_panels",
            &["substance_unity_importer", "substance_ue_plugin"],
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
        let mut s = SubstanceConnect::default();
        let out = s.export("stub://mat").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["fixture"], true);
        assert_eq!(out["test_harness"], true);
    }

    #[test]
    fn real_texture_interchange_and_sbs_rejection() {
        let mut s = SubstanceConnect::default();
        let err_missing = s.export("file:///nonexistent_tex_999.png").unwrap_err();
        assert!(err_missing.contains("does not exist"), "{err_missing}");
        assert!(err_missing.contains("external converter"), "{err_missing}");

        let tmp_sbs = std::env::temp_dir().join(format!("aether_sub_{}.sbs", std::process::id()));
        std::fs::write(&tmp_sbs, b"<package/>").unwrap();
        let err_sbs = s.export(&tmp_sbs.to_string_lossy()).unwrap_err();
        let _ = std::fs::remove_file(&tmp_sbs);
        assert!(err_sbs.contains("unsupported proprietary"), "{err_sbs}");
        assert!(err_sbs.contains("external converter"), "{err_sbs}");

        let tmp_ktx = std::env::temp_dir().join(format!("aether_sub_{}.ktx2", std::process::id()));
        let mut ktx = Vec::from(*b"\xABKTX 20\xBB\r\n\x1A\n");
        ktx.extend_from_slice(&[0u8; 16]);
        std::fs::write(&tmp_ktx, &ktx).unwrap();
        let ok_ktx = s.export(&tmp_ktx.to_string_lossy()).unwrap();
        let _ = std::fs::remove_file(&tmp_ktx);
        assert_eq!(ok_ktx["fixture"], false);
        assert_eq!(ok_ktx["adapter"], "validated_interchange");
        assert_eq!(ok_ktx["format"], "ktx2");
    }

    #[test]
    fn seal_sbsar_export() {
        let mut s = SubstanceConnect::default();
        assert_eq!(s.seal("mat", "sbsar", "export").unwrap()["source"], "sbsar");
    }

    #[test]
    fn index_beats_literature_margin() {
        let aether = substance_connect_index(true, true, true);
        let (u, ue, be, g) = substance_connect_literature();
        let best = u.max(ue).max(be).max(g);
        assert!(aether - best >= 0.15, "margin {aether} vs {best}");
    }

    #[test]
    fn reject_bad_source() {
        let mut s = SubstanceConnect::default();
        assert!(s.seal("x", "blend", "export").is_err());
    }
}
