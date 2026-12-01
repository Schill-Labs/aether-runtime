//! LeanLatch — agent peek/lean seal (not UE Lean / Unity peek panels).
//!
//! closes-parity: cover lean · extends CoverLatch / AimLatch / StealthLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LeanLatch {
    pub last_hash: Option<String>,
}

impl LeanLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal lean: id + side + amount → hash.
    pub fn seal(&mut self, id: &str, side: &str, amount: &str) -> Result<Value, String> {
        let id = id.trim();
        let side = side.trim().to_ascii_lowercase();
        let amount = amount.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(side.as_str(), "left" | "right" | "up") {
            return Err("side must be left|right|up".into());
        }
        if !matches!(amount.as_str(), "peek" | "half" | "full") {
            return Err("amount must be peek|half|full".into());
        }
        let payload = format!("lean|{id}|{side}|{amount}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "lean_hash": hash,
            "id": id,
            "side": side,
            "amount": amount,
            "technique": "lean_latch",
            "not": "ue_lean_unity_peek_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut l = LeanLatch::default();
        let out = l.seal("yard_peek", "left", "peek").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["side"], "left");
        assert!(out["lean_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_lean_unity_peek_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut l = LeanLatch::default();
        assert!(l.seal("", "left", "peek").is_err());
        assert!(l.seal("x", "down", "peek").is_err());
        assert!(l.seal("x", "left", "max").is_err());
    }
}
