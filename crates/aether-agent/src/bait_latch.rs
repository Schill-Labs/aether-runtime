//! BaitLatch — agent bait/lure seal (not UE/Unity bait panels).
//!
//! closes-parity: bait · extends DistractLatch / DecoyLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BaitLatch {
    pub last_hash: Option<String>,
}

impl BaitLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal bait: id + lure + pull → hash.
    pub fn seal(&mut self, id: &str, lure: &str, pull: &str) -> Result<Value, String> {
        let id = id.trim();
        let lure = lure.trim().to_ascii_lowercase();
        let pull = pull.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(lure.as_str(), "loot" | "distress" | "idle") {
            return Err("lure must be loot|distress|idle".into());
        }
        if !matches!(pull.as_str(), "soft" | "strong" | "forced") {
            return Err("pull must be soft|strong|forced".into());
        }
        let payload = format!("bait|{id}|{lure}|{pull}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "bait_hash": hash,
            "id": id,
            "lure": lure,
            "pull": pull,
            "technique": "bait_latch",
            "not": "ue_unity_bait_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BaitLatch::default();
        let out = b.seal("b1", "loot", "soft").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["lure"], "loot");
        assert!(out["bait_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_bait_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = BaitLatch::default();
        assert!(b.seal("", "loot", "soft").is_err());
        assert!(b.seal("x", "food", "soft").is_err());
        assert!(b.seal("x", "loot", "hard").is_err());
    }
}
