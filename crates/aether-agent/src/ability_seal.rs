//! AbilitySeal — agent ability/GAS-class grant+hash (not GameplayAbilities panels).
//!
//! closes-parity: GAS-class abilities · extends game_build.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AbilitySeal {
    pub last_hash: Option<String>,
}

impl AbilitySeal {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn grant(&mut self, actor_id: &str, ability_id: &str, cooldown_ms: u32) -> Result<Value, String> {
        let actor_id = actor_id.trim();
        let ability_id = ability_id.trim();
        if actor_id.is_empty() || ability_id.is_empty() {
            return Err("actor_id and ability_id required".into());
        }
        if cooldown_ms > 600_000 {
            return Err("cooldown_ms out of range".into());
        }
        let payload = format!("ability|{actor_id}|{ability_id}|cd={cooldown_ms}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ability_hash": hash,
            "actor_id": actor_id,
            "ability_id": ability_id,
            "cooldown_ms": cooldown_ms,
            "technique": "ability_seal",
            "not": "gameplay_abilities",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grant_ok() {
        let mut a = AbilitySeal::default();
        let out = a.grant("hero", "dash", 800).unwrap();
        assert_eq!(out["ok"], true);
    }
}
