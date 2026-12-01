//! DroneLatch — agent recon-drone seal (not UE/Unity drone panels).
//!
//! closes-parity: drone · extends ReconLatch / ScanLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DroneLatch {
    pub last_hash: Option<String>,
}

impl DroneLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal drone: id + flight + feed → hash.
    pub fn seal(&mut self, id: &str, flight: &str, feed: &str) -> Result<Value, String> {
        let id = id.trim();
        let flight = flight.trim().to_ascii_lowercase();
        let feed = feed.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(flight.as_str(), "hover" | "orbit" | "trail") {
            return Err("flight must be hover|orbit|trail".into());
        }
        if !matches!(feed.as_str(), "video" | "thermal" | "scan") {
            return Err("feed must be video|thermal|scan".into());
        }
        let payload = format!("drone|{id}|{flight}|{feed}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "drone_hash": hash,
            "id": id,
            "flight": flight,
            "feed": feed,
            "technique": "drone_latch",
            "not": "ue_unity_drone_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = DroneLatch::default();
        let out = b.seal("uav_1", "orbit", "thermal").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["flight"], "orbit");
        assert!(out["drone_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_drone_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = DroneLatch::default();
        assert!(b.seal("", "orbit", "thermal").is_err());
        assert!(b.seal("x", "dive", "thermal").is_err());
        assert!(b.seal("x", "orbit", "lidar").is_err());
    }
}
