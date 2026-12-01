//! ClimbLatch — agent climb/mantle seal (not UE Climb / Unity mantle panels).
//!
//! closes-parity: climbing · extends DriveLatch / CoverLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ClimbLatch {
    pub last_hash: Option<String>,
}

impl ClimbLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal climb: id + surface_key + style → hash.
    pub fn seal(&mut self, id: &str, surface_key: &str, style: &str) -> Result<Value, String> {
        let id = id.trim();
        let surface_key = surface_key.trim();
        let style = style.trim().to_ascii_lowercase();
        if id.is_empty() || surface_key.is_empty() {
            return Err("id and surface_key required".into());
        }
        if !matches!(style.as_str(), "ladder" | "ledge" | "free" | "mantle") {
            return Err("style must be ladder|ledge|free|mantle".into());
        }
        let payload = format!("climb|{id}|{surface_key}|{style}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "climb_hash": hash,
            "id": id,
            "surface_key": surface_key,
            "style": style,
            "technique": "climb_latch",
            "not": "ue_climb_unity_mantle_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = ClimbLatch::default();
        let out = c.seal("yard_wall", "surf.brick", "mantle").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["style"], "mantle");
    }
}
