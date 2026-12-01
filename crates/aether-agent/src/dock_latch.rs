//! DockLatch — agent vehicle dock/garage seal (not UE Hangar / Unity garage panels).
//!
//! closes-parity: vehicle docks · extends WheelLatch / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DockLatch {
    pub last_hash: Option<String>,
}

impl DockLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a dock: id + vehicle + berth → hash.
    pub fn seal(&mut self, id: &str, vehicle: &str, berth: &str) -> Result<Value, String> {
        let id = id.trim();
        let vehicle = vehicle.trim();
        let berth = berth.trim();
        if id.is_empty() || vehicle.is_empty() || berth.is_empty() {
            return Err("id, vehicle, and berth required".into());
        }
        let payload = format!("dock|{id}|{vehicle}|{berth}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "dock_hash": hash,
            "id": id,
            "vehicle": vehicle,
            "berth": berth,
            "technique": "dock_latch",
            "not": "ue_hangar_unity_garage_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut d = DockLatch::default();
        let out = d.seal("garage_1", "hover_bike", "b2").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["berth"], "b2");
    }
}
