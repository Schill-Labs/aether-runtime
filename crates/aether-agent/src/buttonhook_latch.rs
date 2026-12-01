//! ButtonhookLatch — agent buttonhook entry seal (not UE/Unity CQB panels).
//!
//! closes-parity: buttonhook · extends BreachLatch / DoorwedgeLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ButtonhookLatch {
    pub last_hash: Option<String>,
}

impl ButtonhookLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal buttonhook: id + hand + pace → hash.
    pub fn seal(&mut self, id: &str, hand: &str, pace: &str) -> Result<Value, String> {
        let id = id.trim();
        let hand = hand.trim().to_ascii_lowercase();
        let pace = pace.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(hand.as_str(), "left" | "right") {
            return Err("hand must be left|right".into());
        }
        if !matches!(pace.as_str(), "slow" | "flow" | "dynamic") {
            return Err("pace must be slow|flow|dynamic".into());
        }
        let payload = format!("buttonhook|{id}|{hand}|{pace}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "buttonhook_hash": hash,
            "id": id,
            "hand": hand,
            "pace": pace,
            "technique": "buttonhook_latch",
            "not": "ue_unity_cqb_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = ButtonhookLatch::default();
        let out = b.seal("b1", "left", "flow").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["hand"], "left");
        assert!(out["buttonhook_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = ButtonhookLatch::default();
        assert!(b.seal("", "left", "flow").is_err());
        assert!(b.seal("x", "both", "flow").is_err());
        assert!(b.seal("x", "left", "fast").is_err());
    }
}
