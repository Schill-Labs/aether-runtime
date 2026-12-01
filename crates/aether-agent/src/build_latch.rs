//! BuildLatch — agent modular construction seal (not UE Building System / Unity ProBuilder panels).
//!
//! closes-parity: modular build/place · extends PrefabSeal / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BuildLatch {
    pub last_hash: Option<String>,
}

impl BuildLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a build piece: id + kit + snap → hash.
    pub fn seal(&mut self, id: &str, kit: &str, snap: &str) -> Result<Value, String> {
        let id = id.trim();
        let kit = kit.trim();
        let snap = snap.trim().to_ascii_lowercase();
        if id.is_empty() || kit.is_empty() {
            return Err("id and kit required".into());
        }
        if !matches!(snap.as_str(), "grid" | "free" | "socket" | "surface") {
            return Err("snap must be grid|free|socket|surface".into());
        }
        let payload = format!("build|{id}|{kit}|{snap}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "build_hash": hash,
            "id": id,
            "kit": kit,
            "snap": snap,
            "technique": "build_latch",
            "not": "ue_building_probuilder_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BuildLatch::default();
        let out = b.seal("wall_a", "neon_kit", "grid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["snap"], "grid");
    }
}
