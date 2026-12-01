//! RadarLatch — agent proximity radar seal (not UE Radar / Unity radar widgets).
//!
//! closes-parity: radar/proximity HUD · extends MapLatch / QueryLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RadarLatch {
    pub last_hash: Option<String>,
}

impl RadarLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a radar: id + radius + filters CSV → hash.
    pub fn seal(&mut self, id: &str, radius: f32, filters: &str) -> Result<Value, String> {
        let id = id.trim();
        let filters = filters.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1.0..=1000.0).contains(&radius) {
            return Err("radius must be 1..=1000".into());
        }
        let payload = format!("radar|{id}|{radius:.4}|{filters}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "radar_hash": hash,
            "id": id,
            "radius": radius,
            "technique": "radar_latch",
            "not": "ue_unity_radar_widgets",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut r = RadarLatch::default();
        let out = r.seal("combat", 50.0, "enemy,ally").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["radius"], 50.0);
    }
}
