//! CoverFireLatch — agent suppressing fire seal (not UE Suppress / Unity cover-fire panels).
//!
//! closes-parity: suppress · extends AimLatch / CoverLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CoverFireLatch {
    pub last_hash: Option<String>,
}

impl CoverFireLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal cover fire: id + zone_key + density → hash.
    pub fn seal(&mut self, id: &str, zone_key: &str, density: &str) -> Result<Value, String> {
        let id = id.trim();
        let zone_key = zone_key.trim();
        let density = density.trim().to_ascii_lowercase();
        if id.is_empty() || zone_key.is_empty() {
            return Err("id and zone_key required".into());
        }
        if !matches!(density.as_str(), "light" | "heavy" | "wall") {
            return Err("density must be light|heavy|wall".into());
        }
        let payload = format!("cover_fire|{id}|{zone_key}|{density}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cover_fire_hash": hash,
            "id": id,
            "zone_key": zone_key,
            "density": density,
            "technique": "cover_fire_latch",
            "not": "ue_suppress_unity_cover_fire_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CoverFireLatch::default();
        let out = c.seal("yard_cf", "zone.a", "heavy").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["density"], "heavy");
        assert!(out["cover_fire_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_suppress_unity_cover_fire_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut c = CoverFireLatch::default();
        assert!(c.seal("", "zone.a", "heavy").is_err());
        assert!(c.seal("x", "", "heavy").is_err());
        assert!(c.seal("x", "zone.a", "spray").is_err());
    }
}
