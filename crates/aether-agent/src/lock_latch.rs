//! LockLatch — agent target-lock seal (not UE Lock-On / Unity soft-lock panels).
//!
//! closes-parity: target lock · extends AimLatch / CamLatch / AiLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LockLatch {
    pub last_hash: Option<String>,
}

impl LockLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal lock: id + target_key + strength → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, strength: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let strength = strength.trim().to_ascii_lowercase();
        if id.is_empty() || target_key.is_empty() {
            return Err("id and target_key required".into());
        }
        if !matches!(strength.as_str(), "soft" | "hard" | "assist" | "free") {
            return Err("strength must be soft|hard|assist|free".into());
        }
        let payload = format!("lock|{id}|{target_key}|{strength}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "lock_hash": hash,
            "id": id,
            "target_key": target_key,
            "strength": strength,
            "technique": "lock_latch",
            "not": "ue_lockon_unity_softlock_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut l = LockLatch::default();
        let out = l.seal("yard_focus", "npc.boss", "hard").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["strength"], "hard");
        assert!(out["lock_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_lockon_unity_softlock_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut l = LockLatch::default();
        assert!(l.seal("", "npc.boss", "hard").is_err());
        assert!(l.seal("x", "npc.boss", "sticky").is_err());
    }
}
