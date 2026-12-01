//! AimLatch — agent aim/ADS seal (not UE Aim / Unity ADS panels).
//!
//! closes-parity: aim-down-sights · extends CamLatch / ParryLatch / ComboLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AimLatch {
    pub last_hash: Option<String>,
}

impl AimLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal aim: id + zoom + stance → hash.
    pub fn seal(&mut self, id: &str, zoom: &str, stance: &str) -> Result<Value, String> {
        let id = id.trim();
        let zoom = zoom.trim().to_ascii_lowercase();
        let stance = stance.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(zoom.as_str(), "hip" | "ads" | "scope" | "iron") {
            return Err("zoom must be hip|ads|scope|iron".into());
        }
        if !matches!(stance.as_str(), "stand" | "crouch" | "prone") {
            return Err("stance must be stand|crouch|prone".into());
        }
        let payload = format!("aim|{id}|{zoom}|{stance}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "aim_hash": hash,
            "id": id,
            "zoom": zoom,
            "stance": stance,
            "technique": "aim_latch",
            "not": "ue_aim_unity_ads_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut a = AimLatch::default();
        let out = a.seal("yard_rifle", "ads", "crouch").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["zoom"], "ads");
    }
}
