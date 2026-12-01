//! CoverLatch — agent take-cover seal (not UE/Unity cover panels).
//!
//! closes-parity: cover · extends FortifyLatch / SuppressLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CoverLatch {
    pub last_hash: Option<String>,
}

impl CoverLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal cover: id + stance + exposure → hash.
    pub fn seal(&mut self, id: &str, stance: &str, exposure: &str) -> Result<Value, String> {
        let id = id.trim();
        let stance = stance.trim().to_ascii_lowercase();
        let exposure = exposure.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(stance.as_str(), "crouch" | "prone" | "stand") {
            return Err("stance must be crouch|prone|stand".into());
        }
        if !matches!(exposure.as_str(), "full" | "half" | "blind") {
            return Err("exposure must be full|half|blind".into());
        }
        let payload = format!("cover|{id}|{stance}|{exposure}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cover_hash": hash,
            "id": id,
            "stance": stance,
            "exposure": exposure,
            "technique": "cover_latch",
            "not": "ue_unity_cover_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = CoverLatch::default();
        let out = b.seal("c1", "crouch", "half").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["stance"], "crouch");
        assert!(out["cover_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_cover_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = CoverLatch::default();
        assert!(b.seal("", "crouch", "half").is_err());
        assert!(b.seal("x", "kneel", "half").is_err());
        assert!(b.seal("x", "crouch", "peek").is_err());
    }
}
