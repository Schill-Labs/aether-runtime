//! VaultLatch — agent vault/mantle-over seal (not UE Vault / Unity obstacle panels).
//!
//! closes-parity: vault over · extends ClimbLatch / DashLatch / DriveLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct VaultLatch {
    pub last_hash: Option<String>,
}

impl VaultLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal vault: id + obstacle_key + height → hash.
    pub fn seal(&mut self, id: &str, obstacle_key: &str, height: &str) -> Result<Value, String> {
        let id = id.trim();
        let obstacle_key = obstacle_key.trim();
        let height = height.trim().to_ascii_lowercase();
        if id.is_empty() || obstacle_key.is_empty() {
            return Err("id and obstacle_key required".into());
        }
        if !matches!(height.as_str(), "low" | "mid" | "high" | "ledge") {
            return Err("height must be low|mid|high|ledge".into());
        }
        let payload = format!("vault|{id}|{obstacle_key}|{height}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "vault_hash": hash,
            "id": id,
            "obstacle_key": obstacle_key,
            "height": height,
            "technique": "vault_latch",
            "not": "ue_vault_unity_obstacle_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut v = VaultLatch::default();
        let out = v.seal("yard_fence", "obs.fence", "mid").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["height"], "mid");
        assert!(out["vault_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_vault_unity_obstacle_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut v = VaultLatch::default();
        assert!(v.seal("", "obs.fence", "mid").is_err());
        assert!(v.seal("v", "obs.fence", "tall").is_err());
    }
}
