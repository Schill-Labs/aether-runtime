//! ZoneLatch — agent world-streaming zone seal (not UE World Partition / Unity Addressables scenes).
//!
//! closes-parity: streaming/levels · extends CookSeal / AAA assist / cold_start.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ZoneLatch {
    pub last_hash: Option<String>,
}

impl ZoneLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a zone: id + neighbors CSV + lod → hash.
    pub fn seal(&mut self, id: &str, neighbors: &str, lod: u8) -> Result<Value, String> {
        let id = id.trim();
        let neighbors = neighbors.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if lod > 4 {
            return Err("lod must be 0..=4".into());
        }
        let payload = format!("zone|{id}|{neighbors}|{lod}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "zone_hash": hash,
            "id": id,
            "lod": lod,
            "technique": "zone_latch",
            "not": "world_partition_addressables_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut z = ZoneLatch::default();
        let out = z.seal("yard_a", "yard_b,alley", 1).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["lod"], 1);
    }
}
