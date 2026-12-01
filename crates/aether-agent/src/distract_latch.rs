//! DistractLatch — agent distraction seal (not UE/Unity distract panels).
//!
//! closes-parity: distract · extends DecoyLatch / SmokeLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DistractLatch {
    pub last_hash: Option<String>,
}

impl DistractLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal distract: id + bait + range → hash.
    pub fn seal(&mut self, id: &str, bait: &str, range: &str) -> Result<Value, String> {
        let id = id.trim();
        let bait = bait.trim().to_ascii_lowercase();
        let range = range.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(bait.as_str(), "noise" | "light" | "object") {
            return Err("bait must be noise|light|object".into());
        }
        if !matches!(range.as_str(), "near" | "mid" | "far") {
            return Err("range must be near|mid|far".into());
        }
        let payload = format!("distract|{id}|{bait}|{range}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "distract_hash": hash,
            "id": id,
            "bait": bait,
            "range": range,
            "technique": "distract_latch",
            "not": "ue_unity_distract_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = DistractLatch::default();
        let out = b.seal("d1", "noise", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["bait"], "noise");
        assert!(out["distract_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_distract_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = DistractLatch::default();
        assert!(b.seal("", "noise", "mid").is_err());
        assert!(b.seal("x", "smoke", "mid").is_err());
        assert!(b.seal("x", "noise", "wide").is_err());
    }
}
