//! WallrunLatch — agent wall-run seal (not UE WallRun / Unity parkour panels).
//!
//! closes-parity: wall run · extends ClimbLatch / DashLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WallrunLatch {
    pub last_hash: Option<String>,
}

impl WallrunLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal wallrun: id + wall_key + side → hash.
    pub fn seal(&mut self, id: &str, wall_key: &str, side: &str) -> Result<Value, String> {
        let id = id.trim();
        let wall_key = wall_key.trim();
        let side = side.trim().to_ascii_lowercase();
        if id.is_empty() || wall_key.is_empty() {
            return Err("id and wall_key required".into());
        }
        if !matches!(side.as_str(), "left" | "right" | "any") {
            return Err("side must be left|right|any".into());
        }
        let payload = format!("wallrun|{id}|{wall_key}|{side}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "wallrun_hash": hash,
            "id": id,
            "wall_key": wall_key,
            "side": side,
            "technique": "wallrun_latch",
            "not": "ue_wallrun_unity_parkour_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut w = WallrunLatch::default();
        let out = w.seal("yard_wr", "prop.wall", "left").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["side"], "left");
        assert!(out["wallrun_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_wallrun_unity_parkour_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut w = WallrunLatch::default();
        assert!(w.seal("", "prop.wall", "left").is_err());
        assert!(w.seal("x", "prop.wall", "up").is_err());
    }
}
