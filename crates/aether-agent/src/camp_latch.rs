//! CampLatch — agent rest/camp site seal (not UE Camp / Unity rest panels).
//!
//! closes-parity: camp/rest sites · extends SaveLatch / ZoneLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CampLatch {
    pub last_hash: Option<String>,
}

impl CampLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a camp: id + services CSV + safe → hash.
    pub fn seal(&mut self, id: &str, services: &str, safe: bool) -> Result<Value, String> {
        let id = id.trim();
        let services = services.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        let payload = format!("camp|{id}|{services}|{}", if safe { "1" } else { "0" });
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "camp_hash": hash,
            "id": id,
            "safe": safe,
            "technique": "camp_latch",
            "not": "ue_camp_unity_rest_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CampLatch::default();
        let out = c.seal("yard_rest", "save,craft", true).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["safe"], true);
    }
}
