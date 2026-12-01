//! SwimLatch — agent swim/dive seal (not UE Swim / Unity water panels).
//!
//! closes-parity: swimming · extends DriveLatch / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SwimLatch {
    pub last_hash: Option<String>,
}

impl SwimLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal swim: id + medium + depth → hash.
    pub fn seal(&mut self, id: &str, medium: &str, depth: &str) -> Result<Value, String> {
        let id = id.trim();
        let medium = medium.trim().to_ascii_lowercase();
        let depth = depth.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(medium.as_str(), "water" | "lava" | "acid" | "void") {
            return Err("medium must be water|lava|acid|void".into());
        }
        if !matches!(depth.as_str(), "surface" | "shallow" | "deep" | "abyss") {
            return Err("depth must be surface|shallow|deep|abyss".into());
        }
        let payload = format!("swim|{id}|{medium}|{depth}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "swim_hash": hash,
            "id": id,
            "medium": medium,
            "depth": depth,
            "technique": "swim_latch",
            "not": "ue_swim_unity_water_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut s = SwimLatch::default();
        let out = s.seal("yard_pool", "water", "shallow").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["depth"], "shallow");
    }
}
