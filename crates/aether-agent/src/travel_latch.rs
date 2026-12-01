//! TravelLatch — agent fast-travel seal (not UE Fast Travel / Unity warp panels).
//!
//! closes-parity: fast travel · extends ZoneLatch / GateLatch / MapLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TravelLatch {
    pub last_hash: Option<String>,
}

impl TravelLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal travel: id + from_key + to_key → hash.
    pub fn seal(&mut self, id: &str, from_key: &str, to_key: &str) -> Result<Value, String> {
        let id = id.trim();
        let from_key = from_key.trim();
        let to_key = to_key.trim();
        if id.is_empty() || from_key.is_empty() || to_key.is_empty() {
            return Err("id, from_key, and to_key required".into());
        }
        let payload = format!("travel|{id}|{from_key}|{to_key}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "travel_hash": hash,
            "id": id,
            "from_key": from_key,
            "to_key": to_key,
            "technique": "travel_latch",
            "not": "ue_fast_travel_unity_warp_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = TravelLatch::default();
        let out = t.seal("yard_hop", "zone.gate", "zone.neon").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["to_key"], "zone.neon");
    }
}
