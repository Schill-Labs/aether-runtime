//! StealthLatch — agent stealth/detection seal (not UE Stealth / Unity detection panels).
//!
//! closes-parity: stealth · extends CoverLatch / AiLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StealthLatch {
    pub last_hash: Option<String>,
}

impl StealthLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal stealth: id + posture + noise → hash.
    pub fn seal(&mut self, id: &str, posture: &str, noise: &str) -> Result<Value, String> {
        let id = id.trim();
        let posture = posture.trim().to_ascii_lowercase();
        let noise = noise.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(posture.as_str(), "stand" | "crouch" | "prone" | "hide") {
            return Err("posture must be stand|crouch|prone|hide".into());
        }
        if !matches!(noise.as_str(), "silent" | "soft" | "loud") {
            return Err("noise must be silent|soft|loud".into());
        }
        let payload = format!("stealth|{id}|{posture}|{noise}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "stealth_hash": hash,
            "id": id,
            "posture": posture,
            "noise": noise,
            "technique": "stealth_latch",
            "not": "ue_stealth_unity_detection_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = StealthLatch::default();
        let out = s.seal("yard_sneak", "crouch", "soft").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["posture"], "crouch");
    }
}
