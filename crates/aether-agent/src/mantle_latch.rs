//! MantleLatch — agent mantle/ledge seal (not UE Mantle / Unity vault panels).
//!
//! closes-parity: mantle · extends ClimbLatch / VaultLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MantleLatch {
    pub last_hash: Option<String>,
}

impl MantleLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal mantle: id + ledge_key + height → hash.
    pub fn seal(&mut self, id: &str, ledge_key: &str, height: &str) -> Result<Value, String> {
        let id = id.trim();
        let ledge_key = ledge_key.trim();
        let height = height.trim().to_ascii_lowercase();
        if id.is_empty() || ledge_key.is_empty() {
            return Err("id and ledge_key required".into());
        }
        if !matches!(height.as_str(), "low" | "mid" | "high") {
            return Err("height must be low|mid|high".into());
        }
        let payload = format!("mantle|{id}|{ledge_key}|{height}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mantle_hash": hash,
            "id": id,
            "ledge_key": ledge_key,
            "height": height,
            "technique": "mantle_latch",
            "not": "ue_mantle_unity_vault_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MantleLatch::default();
        let out = m.seal("yard_mantle", "ledge.a", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["height"], "mid");
        assert!(out["mantle_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_mantle_unity_vault_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut m = MantleLatch::default();
        assert!(m.seal("", "ledge.a", "mid").is_err());
        assert!(m.seal("x", "ledge.a", "ledge").is_err());
    }
}
