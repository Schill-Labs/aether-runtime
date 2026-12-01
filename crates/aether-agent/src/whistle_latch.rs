//! WhistleLatch — agent whistle/call seal (not UE Whistle / Unity callout panels).
//!
//! closes-parity: whistle · extends PingLatch / PetLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WhistleLatch {
    pub last_hash: Option<String>,
}

impl WhistleLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal whistle: id + call + range → hash.
    pub fn seal(&mut self, id: &str, call: &str, range: &str) -> Result<Value, String> {
        let id = id.trim();
        let call = call.trim().to_ascii_lowercase();
        let range = range.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(call.as_str(), "short" | "long" | "pattern") {
            return Err("call must be short|long|pattern".into());
        }
        if !matches!(range.as_str(), "near" | "mid" | "far") {
            return Err("range must be near|mid|far".into());
        }
        let payload = format!("whistle|{id}|{call}|{range}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "whistle_hash": hash,
            "id": id,
            "call": call,
            "range": range,
            "technique": "whistle_latch",
            "not": "ue_whistle_unity_callout_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut w = WhistleLatch::default();
        let out = w.seal("yard_call", "short", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["call"], "short");
        assert!(out["whistle_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_whistle_unity_callout_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut w = WhistleLatch::default();
        assert!(w.seal("", "short", "mid").is_err());
        assert!(w.seal("x", "blast", "mid").is_err());
        assert!(w.seal("x", "short", "max").is_err());
    }
}
