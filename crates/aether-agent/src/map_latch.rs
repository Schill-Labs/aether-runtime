//! MapLatch — agent minimap/marker seal (not UE MiniMap / Unity minimap widgets).
//!
//! closes-parity: minimap/markers · extends HudBind / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MapLatch {
    pub last_hash: Option<String>,
}

impl MapLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a map view: id + markers CSV + zoom → hash.
    pub fn seal(&mut self, id: &str, markers: &str, zoom: f32) -> Result<Value, String> {
        let id = id.trim();
        let markers = markers.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(0.1..=32.0).contains(&zoom) {
            return Err("zoom must be 0.1..=32".into());
        }
        let payload = format!("map|{id}|{markers}|{zoom:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "map_hash": hash,
            "id": id,
            "zoom": zoom,
            "technique": "map_latch",
            "not": "ue_unity_minimap_widgets",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MapLatch::default();
        let out = m.seal("world", "yard,orb,exit", 2.0).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["zoom"], 2.0);
    }
}
