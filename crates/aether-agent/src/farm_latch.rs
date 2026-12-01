//! FarmLatch — agent gather/farm node seal (not UE Harvest / Unity gather panels).
//!
//! closes-parity: gathering/farming · extends InvLatch / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FarmLatch {
    pub last_hash: Option<String>,
}

impl FarmLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a farm node: id + resource + respawn_s → hash.
    pub fn seal(&mut self, id: &str, resource: &str, respawn_s: u32) -> Result<Value, String> {
        let id = id.trim();
        let resource = resource.trim();
        if id.is_empty() || resource.is_empty() {
            return Err("id and resource required".into());
        }
        if respawn_s == 0 {
            return Err("respawn_s must be > 0".into());
        }
        let payload = format!("farm|{id}|{resource}|{respawn_s}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "farm_hash": hash,
            "id": id,
            "resource": resource,
            "respawn_s": respawn_s,
            "technique": "farm_latch",
            "not": "ue_harvest_unity_gather_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut f = FarmLatch::default();
        let out = f.seal("herb_a", "neon_herb", 120).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["respawn_s"], 120);
    }
}
