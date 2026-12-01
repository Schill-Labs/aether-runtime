//! TrophyLatch — agent achievement/trophy seal (not UE Achievements / Unity trophy panels).
//!
//! closes-parity: achievements · extends RankLatch / GateLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TrophyLatch {
    pub last_hash: Option<String>,
}

impl TrophyLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a trophy: id + trophy_key + rarity → hash.
    pub fn seal(&mut self, id: &str, trophy_key: &str, rarity: &str) -> Result<Value, String> {
        let id = id.trim();
        let trophy_key = trophy_key.trim();
        let rarity = rarity.trim().to_ascii_lowercase();
        if id.is_empty() || trophy_key.is_empty() {
            return Err("id and trophy_key required".into());
        }
        if !matches!(rarity.as_str(), "bronze" | "silver" | "gold" | "platinum") {
            return Err("rarity must be bronze|silver|gold|platinum".into());
        }
        let payload = format!("trophy|{id}|{trophy_key}|{rarity}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "trophy_hash": hash,
            "id": id,
            "trophy_key": trophy_key,
            "rarity": rarity,
            "technique": "trophy_latch",
            "not": "ue_achievements_unity_trophy_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut t = TrophyLatch::default();
        let out = t.seal("first_orb", "trophy.orb", "bronze").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["rarity"], "bronze");
    }
}
