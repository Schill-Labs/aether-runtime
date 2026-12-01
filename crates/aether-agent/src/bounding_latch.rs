//! BoundingLatch — agent bounding-overwatch seal (not UE/Unity CQB panels).
//!
//! closes-parity: bounding · extends OverwatchLatch / DeliberateLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BoundingLatch {
    pub last_hash: Option<String>,
}

impl BoundingLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal bounding-overwatch: id + role + distance → hash.
    pub fn seal(&mut self, id: &str, role: &str, distance: &str) -> Result<Value, String> {
        let id = id.trim();
        let role = role.trim().to_ascii_lowercase();
        let distance = distance.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(role.as_str(), "bound" | "cover" | "leapfrog") {
            return Err("role must be bound|cover|leapfrog".into());
        }
        if !matches!(distance.as_str(), "short" | "mid" | "long") {
            return Err("distance must be short|mid|long".into());
        }
        let payload = format!("bounding|{id}|{role}|{distance}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "bounding_hash": hash,
            "id": id,
            "role": role,
            "distance": distance,
            "technique": "bounding_latch",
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
        let mut b = BoundingLatch::default();
        let out = b.seal("b1", "leapfrog", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["role"], "leapfrog");
        assert!(out["bounding_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_unity_cqb_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut b = BoundingLatch::default();
        assert!(b.seal("", "bound", "short").is_err());
        assert!(b.seal("x", "sprint", "mid").is_err());
        assert!(b.seal("x", "bound", "far").is_err());
    }
}
