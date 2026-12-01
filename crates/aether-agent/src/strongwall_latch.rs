//! StrongwallLatch — agent strong-wall seal (not UE/Unity CQB panels).
//!
//! closes-parity: strongwall · extends CoverLatch / StackupLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StrongwallLatch {
    pub last_hash: Option<String>,
}

impl StrongwallLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal strongwall: id + side + hold → hash.
    pub fn seal(&mut self, id: &str, side: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim();
        let side = side.trim().to_ascii_lowercase();
        let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(side.as_str(), "left" | "right" | "center") {
            return Err("side must be left|right|center".into());
        }
        if !matches!(hold.as_str(), "brief" | "firm" | "long") {
            return Err("hold must be brief|firm|long".into());
        }
        let payload = format!("strongwall|{id}|{side}|{hold}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "strongwall_hash": hash,
            "id": id,
            "side": side,
            "hold": hold,
            "technique": "strongwall_latch",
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
        let mut b = StrongwallLatch::default();
        let out = b.seal("s1", "left", "firm").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["side"], "left");
        assert!(out["strongwall_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = StrongwallLatch::default();
        assert!(b.seal("", "left", "firm").is_err());
        assert!(b.seal("x", "front", "firm").is_err());
        assert!(b.seal("x", "left", "hard").is_err());
    }
}
