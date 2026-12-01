//! JamLatch — agent radio/sensor jam seal (not UE/Unity jam panels).
//!
//! closes-parity: jam · extends SignalLatch / LockdownLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct JamLatch {
    pub last_hash: Option<String>,
}

impl JamLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal jam: id + band + radius → hash.
    pub fn seal(&mut self, id: &str, band: &str, radius: &str) -> Result<Value, String> {
        let id = id.trim();
        let band = band.trim().to_ascii_lowercase();
        let radius = radius.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(band.as_str(), "radio" | "gps" | "sensor") {
            return Err("band must be radio|gps|sensor".into());
        }
        if !matches!(radius.as_str(), "near" | "mid" | "wide") {
            return Err("radius must be near|mid|wide".into());
        }
        let payload = format!("jam|{id}|{band}|{radius}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "jam_hash": hash,
            "id": id,
            "band": band,
            "radius": radius,
            "technique": "jam_latch",
            "not": "ue_unity_jam_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = JamLatch::default();
        let out = b.seal("j1", "radio", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["band"], "radio");
        assert!(out["jam_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_jam_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = JamLatch::default();
        assert!(b.seal("", "radio", "mid").is_err());
        assert!(b.seal("x", "wifi", "mid").is_err());
        assert!(b.seal("x", "radio", "far").is_err());
    }
}
