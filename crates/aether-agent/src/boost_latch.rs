//! BoostLatch — agent temporary buff/boost seal (not UE GameplayEffect / Unity buff panels).
//!
//! closes-parity: buffs/boosts · extends AbilitySeal / PerkLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BoostLatch {
    pub last_hash: Option<String>,
}

impl BoostLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a boost: id + effect + duration_s → hash.
    pub fn seal(&mut self, id: &str, effect: &str, duration_s: f32) -> Result<Value, String> {
        let id = id.trim();
        let effect = effect.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !matches!(
            effect.as_str(),
            "speed" | "damage" | "shield" | "regen" | "stealth" | "jump"
        ) {
            return Err("effect must be speed|damage|shield|regen|stealth|jump".into());
        }
        if !(0.1..=600.0).contains(&duration_s) {
            return Err("duration_s must be 0.1..=600".into());
        }
        let payload = format!("boost|{id}|{effect}|{duration_s:.4}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "boost_hash": hash,
            "id": id,
            "effect": effect,
            "duration_s": duration_s,
            "technique": "boost_latch",
            "not": "ue_gameplay_effect_unity_buff_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BoostLatch::default();
        let out = b.seal("sprint", "speed", 12.0).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["effect"], "speed");
    }
}
