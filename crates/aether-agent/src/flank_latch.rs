//! FlankLatch — agent flank-route seal (not UE/Unity flank AI panels).
//!
//! closes-parity: flank · extends CoverLatch / SpotLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FlankLatch {
    pub last_hash: Option<String>,
}

impl FlankLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal flank: id + side + pace → hash.
    pub fn seal(&mut self, id: &str, side: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim();
        let side = side.trim().to_ascii_lowercase();
        let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(side.as_str(), "left" | "right" | "wide") {
            return Err("side must be left|right|wide".into());
        }
        if !matches!(pace.as_str(), "crawl" | "jog" | "sprint") {
            return Err("pace must be crawl|jog|sprint".into());
        }
        let payload = format!("flank|{id}|{side}|{pace}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "flank_hash": hash,
            "id": id,
            "side": side,
            "pace": pace,
            "technique": "flank_latch",
            "not": "ue_unity_flank_ai_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = FlankLatch::default();
        let out = b.seal("yard_flank", "left", "jog").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["side"], "left");
        assert!(out["flank_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_flank_ai_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = FlankLatch::default();
        assert!(b.seal("", "left", "jog").is_err());
        assert!(b.seal("x", "center", "jog").is_err());
        assert!(b.seal("x", "left", "walk").is_err());
    }
}
