//! PrefabSeal — agent prefab instance bind+hash (not Prefab/Blueprint panels).
//!
//! closes-parity: prefab / packed scene · extends pack_seal.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PrefabSeal {
    pub last_hash: Option<String>,
}

impl PrefabSeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn seal(&mut self, prefab_id: &str, instance_id: &str, x: f32, y: f32, z: f32) -> Result<Value, String> {
        let prefab_id = prefab_id.trim();
        let instance_id = instance_id.trim();
        if prefab_id.is_empty() || instance_id.is_empty() {
            return Err("prefab_id and instance_id required".into());
        }
        let payload = format!("prefab|{prefab_id}|{instance_id}|{x:.4}|{y:.4}|{z:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "prefab_hash": hash,
            "prefab_id": prefab_id,
            "instance_id": instance_id,
            "pos": [x, y, z],
            "technique": "prefab_seal",
            "not": "unity_prefab",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PrefabSeal::default();
        let out = p.seal("crate_v1", "c0", 1.0, 0.0, 2.0).unwrap();
        assert_eq!(out["ok"], true);
    }
}
