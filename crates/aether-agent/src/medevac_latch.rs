//! MedevacLatch — agent casualty extract seal (not UE/Unity medevac panels).
//!
//! closes-parity: medevac · extends HealLatch / EvacLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MedevacLatch {
    pub last_hash: Option<String>,
}

impl MedevacLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal medevac: id + carry + priority → hash.
    pub fn seal(&mut self, id: &str, carry: &str, priority: &str) -> Result<Value, String> {
        let id = id.trim();
        let carry = carry.trim().to_ascii_lowercase();
        let priority = priority.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(carry.as_str(), "drag" | "litter" | "buddy") {
            return Err("carry must be drag|litter|buddy".into());
        }
        if !matches!(priority.as_str(), "routine" | "urgent" | "critical") {
            return Err("priority must be routine|urgent|critical".into());
        }
        let payload = format!("medevac|{id}|{carry}|{priority}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "medevac_hash": hash,
            "id": id,
            "carry": carry,
            "priority": priority,
            "technique": "medevac_latch",
            "not": "ue_unity_medevac_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = MedevacLatch::default();
        let out = b.seal("cas_2", "litter", "urgent").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["carry"], "litter");
        assert!(out["medevac_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_medevac_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = MedevacLatch::default();
        assert!(b.seal("", "litter", "urgent").is_err());
        assert!(b.seal("x", "stretcher", "urgent").is_err());
        assert!(b.seal("x", "litter", "asap").is_err());
    }
}
