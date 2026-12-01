//! CrouchLatch — agent crouch/prone seal (not UE Crouch / Unity stance panels).
//!
//! closes-parity: crouch/prone · extends StealthLatch / SprintLatch / AimLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CrouchLatch {
    pub last_hash: Option<String>,
}

impl CrouchLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal stance: id + stance + hold → hash.
    pub fn seal(&mut self, id: &str, stance: &str, hold: &str) -> Result<Value, String> {
        let id = id.trim();
        let stance = stance.trim().to_ascii_lowercase();
        let hold = hold.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(stance.as_str(), "stand" | "crouch" | "prone") {
            return Err("stance must be stand|crouch|prone".into());
        }
        if !matches!(hold.as_str(), "tap" | "hold" | "toggle") {
            return Err("hold must be tap|hold|toggle".into());
        }
        let payload = format!("crouch|{id}|{stance}|{hold}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "crouch_hash": hash,
            "id": id,
            "stance": stance,
            "hold": hold,
            "technique": "crouch_latch",
            "not": "ue_crouch_unity_stance_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CrouchLatch::default();
        let out = c.seal("yard_duck", "crouch", "toggle").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["stance"], "crouch");
        assert!(out["crouch_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_crouch_unity_stance_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut c = CrouchLatch::default();
        assert!(c.seal("", "crouch", "toggle").is_err());
        assert!(c.seal("x", "sit", "toggle").is_err());
        assert!(c.seal("x", "crouch", "press").is_err());
    }
}
