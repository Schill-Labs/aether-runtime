//! TrailLatch — agent trail/breadcrumb seal (not UE Trail / Unity trail renderer panels).
//!
//! closes-parity: trails/breadcrumbs · extends DriveLatch / MapLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TrailLatch {
    pub last_hash: Option<String>,
}

impl TrailLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a trail: id + points CSV + fade → hash.
    pub fn seal(&mut self, id: &str, points: &str, fade: f32) -> Result<Value, String> {
        let id = id.trim();
        let points = points.trim();
        if id.is_empty() || points.is_empty() {
            return Err("id and points required".into());
        }
        if !(0.0..=60.0).contains(&fade) {
            return Err("fade must be 0..=60 seconds".into());
        }
        let payload = format!("trail|{id}|{points}|{fade:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "trail_hash": hash,
            "id": id,
            "fade": fade,
            "technique": "trail_latch",
            "not": "ue_trail_unity_trail_renderer_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = TrailLatch::default();
        let out = t.seal("footprints", "a,b,c", 8.0).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["fade"], 8.0);
        assert!(out["trail_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_trail_unity_trail_renderer_panels");
    }

    #[test]
    fn refuse_bad_fade() {
        let mut t = TrailLatch::default();
        assert!(t.seal("x", "a", 99.0).is_err());
    }
}
