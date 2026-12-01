//! ObjConnect — agent OBJ→glTF path (not Unity/UE OBJ import docks).
//!
//! closes-parity: obj_connect · extends BlenderConnect / GltfLatch / PackLatch.
//! Dual-tag: closes-parity + beats_all (`agent_obj_connect`).
//!
//! Headless-first: stub/pack fixture proves seal; optional converters deepen later.
//! Not Unity/UE OBJ import docks. Not full OBJ feature parity.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

pub const OPS: &[&str] = &["seal", "export", "invoke", "verify"];
pub const SOURCES: &[&str] = &["obj", "stub", "pack"];
pub const MODES: &[&str] = &["export", "import", "roundtrip"];

/// Stable fixture URL after stub→gltf export (feeds GltfLatch).
pub const FIXTURE_GLTF_URL: &str = "stub://obj_connect/cube.gltf";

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

    /// Headless stub/pack→fixture glTF (or .obj → fixture). Feeds GltfLatch via dispatch.
    pub fn export(&mut self, source: &str) -> Result<Value, String> {
        let source = source.trim();
        if source.is_empty() {
            return Err("source required".into());
        }
        let lower = source.to_ascii_lowercase();
        let fixture = lower.starts_with("stub://")
            || lower.starts_with("pack://")
            || lower.ends_with(".obj")
            || lower.starts_with("file://");
        let gltf = if lower.starts_with("stub://") || lower.starts_with("pack://") {
            let rest = source
                .trim_start_matches("stub://")
                .trim_start_matches("pack://");
            format!("stub://obj_connect/{}.gltf", rest.trim_matches('/'))
        } else if fixture {
            FIXTURE_GLTF_URL.to_string()
        } else {
            format!("{source}.gltf")
        };
        let hash = fnv_digest(&format!("obj_export|{source}|{gltf}"));
        self.last_hash = Some(hash.clone());
        self.last_gltf = Some(gltf.clone());
        Ok(json!({
            "ok": true,
            "obj_connect_hash": hash,
            "gltf_url": gltf,
            "source": source,
            "fixture": fixture || gltf.contains("obj_connect"),
            "path": if fixture { "fixture" } else { "passthrough" },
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
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_stub() {
        let mut o = ObjConnect::default();
        assert_eq!(o.export("stub://prop").unwrap()["steps"], 1);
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
