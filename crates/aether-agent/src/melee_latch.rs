//! MeleeLatch — agent melee strike seal (not UE Melee / Unity attack panels).
//!
//! closes-parity: melee · extends ComboLatch / ParryLatch / AimLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct MeleeLatch {
    pub last_hash: Option<String>,
}

impl MeleeLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal melee: id + weapon_key + strike → hash.
    pub fn seal(&mut self, id: &str, weapon_key: &str, strike: &str) -> Result<Value, String> {
        let id = id.trim();
        let weapon_key = weapon_key.trim();
        let strike = strike.trim().to_ascii_lowercase();
        if id.is_empty() || weapon_key.is_empty() {
            return Err("id and weapon_key required".into());
        }
        if !matches!(strike.as_str(), "light" | "heavy" | "thrust" | "slam") {
            return Err("strike must be light|heavy|thrust|slam".into());
        }
        let payload = format!("melee|{id}|{weapon_key}|{strike}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "melee_hash": hash,
            "id": id,
            "weapon_key": weapon_key,
            "strike": strike,
            "technique": "melee_latch",
            "not": "ue_melee_unity_attack_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut m = MeleeLatch::default();
        let out = m.seal("yard_slash", "wpn.blade", "light").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["strike"], "light");
    }
}
