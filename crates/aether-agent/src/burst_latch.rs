//! BurstLatch — agent burst-fire seal (not UE Burst / Unity firemode panels).
//!
//! closes-parity: burst · extends AimLatch / ReloadLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BurstLatch {
    pub last_hash: Option<String>,
}

impl BurstLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal burst: id + count + cadence → hash.
    pub fn seal(&mut self, id: &str, count: &str, cadence: &str) -> Result<Value, String> {
        let id = id.trim();
        let count = count.trim().to_ascii_lowercase();
        let cadence = cadence.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(count.as_str(), "2" | "3" | "5") {
            return Err("count must be 2|3|5".into());
        }
        if !matches!(cadence.as_str(), "tight" | "normal" | "loose") {
            return Err("cadence must be tight|normal|loose".into());
        }
        let payload = format!("burst|{id}|{count}|{cadence}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "burst_hash": hash,
            "id": id,
            "count": count,
            "cadence": cadence,
            "technique": "burst_latch",
            "not": "ue_burst_unity_firemode_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BurstLatch::default();
        let out = b.seal("yard_burst", "3", "tight").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["count"], "3");
        assert!(out["burst_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_burst_unity_firemode_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = BurstLatch::default();
        assert!(b.seal("", "3", "tight").is_err());
        assert!(b.seal("x", "4", "tight").is_err());
        assert!(b.seal("x", "3", "spam").is_err());
    }
}
