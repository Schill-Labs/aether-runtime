//! GlideLatch — agent glide/soar seal (not UE Glide / Unity flight panels).
//!
//! closes-parity: gliding · extends DriveLatch / SwimLatch / ClimbLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct GlideLatch {
    pub last_hash: Option<String>,
}

impl GlideLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal glide: id + wing_key + lift → hash.
    pub fn seal(&mut self, id: &str, wing_key: &str, lift: &str) -> Result<Value, String> {
        let id = id.trim();
        let wing_key = wing_key.trim();
        let lift = lift.trim().to_ascii_lowercase();
        if id.is_empty() || wing_key.is_empty() {
            return Err("id and wing_key required".into());
        }
        if !matches!(lift.as_str(), "soar" | "dive" | "hover" | "stall") {
            return Err("lift must be soar|dive|hover|stall".into());
        }
        let payload = format!("glide|{id}|{wing_key}|{lift}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "glide_hash": hash,
            "id": id,
            "wing_key": wing_key,
            "lift": lift,
            "technique": "glide_latch",
            "not": "ue_glide_unity_flight_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut g = GlideLatch::default();
        let out = g.seal("yard_wings", "wing.neon", "soar").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["lift"], "soar");
    }
}
