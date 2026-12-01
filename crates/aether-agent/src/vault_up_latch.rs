//! VaultUpLatch — agent vault-up seal (not UE Vault / Unity climb panels).
//!
//! closes-parity: vault-up · extends VaultLatch / MantleLatch / AAA assist.
//! Distinct from VaultLatch (over-obstacle); this seals vault-*up* onto a ledge.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct VaultUpLatch {
    pub last_hash: Option<String>,
}

impl VaultUpLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal vault-up: id + ledge_key + speed → hash.
    pub fn seal(&mut self, id: &str, ledge_key: &str, speed: &str) -> Result<Value, String> {
        let id = id.trim();
        let ledge_key = ledge_key.trim();
        let speed = speed.trim().to_ascii_lowercase();
        if id.is_empty() || ledge_key.is_empty() {
            return Err("id and ledge_key required".into());
        }
        if !matches!(speed.as_str(), "slow" | "normal" | "fast") {
            return Err("speed must be slow|normal|fast".into());
        }
        let payload = format!("vault_up|{id}|{ledge_key}|{speed}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "vault_up_hash": hash,
            "id": id,
            "ledge_key": ledge_key,
            "speed": speed,
            "technique": "vault_up_latch",
            "not": "ue_vault_unity_climb_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut v = VaultUpLatch::default();
        let out = v.seal("yard_vu", "ledge.b", "fast").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["speed"], "fast");
        assert!(out["vault_up_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_vault_unity_climb_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut v = VaultUpLatch::default();
        assert!(v.seal("", "ledge.b", "fast").is_err());
        assert!(v.seal("x", "", "fast").is_err());
        assert!(v.seal("x", "ledge.b", "turbo").is_err());
    }
}
