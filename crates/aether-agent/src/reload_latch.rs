//! ReloadLatch — agent reload/ammo seal (not UE Reload / Unity ammo panels).
//!
//! closes-parity: reload · extends AimLatch / SlotLatch / InvLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReloadLatch {
    pub last_hash: Option<String>,
}

impl ReloadLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal reload: id + weapon_key + mode → hash.
    pub fn seal(&mut self, id: &str, weapon_key: &str, mode: &str) -> Result<Value, String> {
        let id = id.trim();
        let weapon_key = weapon_key.trim();
        let mode = mode.trim().to_ascii_lowercase();
        if id.is_empty() || weapon_key.is_empty() {
            return Err("id and weapon_key required".into());
        }
        if !matches!(mode.as_str(), "mag" | "single" | "drum" | "empty") {
            return Err("mode must be mag|single|drum|empty".into());
        }
        let payload = format!("reload|{id}|{weapon_key}|{mode}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "reload_hash": hash,
            "id": id,
            "weapon_key": weapon_key,
            "mode": mode,
            "technique": "reload_latch",
            "not": "ue_reload_unity_ammo_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut r = ReloadLatch::default();
        let out = r.seal("yard_clip", "wpn.rifle", "mag").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["mode"], "mag");
    }
}
