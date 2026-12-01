//! DoorwedgeLatch — agent door-wedge seal (not UE/Unity door panels).
//!
//! closes-parity: doorwedge · extends BreachLatch / StackupLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DoorwedgeLatch {
    pub last_hash: Option<String>,
}

impl DoorwedgeLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal doorwedge: id + side + hold → hash.
    pub fn seal(&mut self, id: &str, side: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim();
        let side = side.trim().to_ascii_lowercase();
        let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(side.as_str(), "hinge" | "latch" | "both") {
            return Err("side must be hinge|latch|both".into());
        }
        if !matches!(hold.as_str(), "soft" | "hard" | "kick") {
            return Err("hold must be soft|hard|kick".into());
        }
        let payload = format!("doorwedge|{id}|{side}|{hold}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "doorwedge_hash": hash,
            "id": id,
            "side": side,
            "hold": hold,
            "technique": "doorwedge_latch",
            "not": "ue_unity_door_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = DoorwedgeLatch::default();
        let out = b.seal("d1", "hinge", "hard").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["side"], "hinge");
        assert!(out["doorwedge_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_door_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = DoorwedgeLatch::default();
        assert!(b.seal("", "hinge", "hard").is_err());
        assert!(b.seal("x", "frame", "hard").is_err());
        assert!(b.seal("x", "hinge", "tape").is_err());
    }
}
