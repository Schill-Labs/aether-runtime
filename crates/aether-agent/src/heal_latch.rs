//! HealLatch — agent heal/revive seal (not UE Heal / Unity health panels).
//!
//! closes-parity: heal/revive · extends BoostLatch / SlotLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HealLatch {
    pub last_hash: Option<String>,
}

impl HealLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal heal: id + target_key + kind → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, kind: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let kind = kind.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() {
            return Err("id and target_key required".into());
        }
        if !matches!(kind.as_str(), "potion" | "band" | "revive" | "aura") {
            return Err("kind must be potion|band|revive|aura".into());
        }
        let payload = format!("heal|{id}|{target_key}|{kind}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "heal_hash": hash,
            "id": id,
            "target_key": target_key,
            "kind": kind,
            "technique": "heal_latch",
            "not": "ue_heal_unity_health_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut h = HealLatch::default();
        let out = h.seal("yard_med", "player.self", "potion").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["kind"], "potion");
    }
}
