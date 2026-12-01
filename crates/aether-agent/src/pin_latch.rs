//! PinLatch — agent pin/hold seal (not UE Pin / Unity grapple panels).
//!
//! closes-parity: pin · extends GrappleLatch / MeleeLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PinLatch {
    pub last_hash: Option<String>,
}

impl PinLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal pin: id + hold + escape → hash.
    pub fn seal(&mut self, id: &str, hold: &str, escape: &str) -> Result<Value, String> {
        let id = id.trim();
        let hold = hold.trim().to_ascii_lowercase();
        let escape = escape.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(hold.as_str(), "ground" | "wall" | "choke") {
            return Err("hold must be ground|wall|choke".into());
        }
        if !matches!(escape.as_str(), "mash" | "timing" | "strength") {
            return Err("escape must be mash|timing|strength".into());
        }
        let payload = format!("pin|{id}|{hold}|{escape}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "pin_hash": hash,
            "id": id,
            "hold": hold,
            "escape": escape,
            "technique": "pin_latch",
            "not": "ue_pin_unity_grapple_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PinLatch::default();
        let out = p.seal("yard_pin", "ground", "timing").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["hold"], "ground");
        assert!(out["pin_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_pin_unity_grapple_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut p = PinLatch::default();
        assert!(p.seal("", "ground", "timing").is_err());
        assert!(p.seal("x", "air", "timing").is_err());
        assert!(p.seal("x", "ground", "spam").is_err());
    }
}
