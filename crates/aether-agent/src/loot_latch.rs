//! LootLatch — agent drop/loot table seal (not UE Loot tables / Unity loot drop panels).
//!
//! closes-parity: loot/drops · extends InvLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LootLatch {
    pub last_hash: Option<String>,
}

impl LootLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a loot table: id + drops CSV + seed → hash.
    pub fn seal(&mut self, id: &str, drops: &str, seed: u64) -> Result<Value, String> {
        let id = id.trim();
        let drops = drops.trim();
        if id.is_empty() || drops.is_empty() {
            return Err("id and drops required".into());
        }
        let payload = format!("loot|{id}|{drops}|{seed}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "loot_hash": hash,
            "id": id,
            "seed": seed,
            "technique": "loot_latch",
            "not": "ue_unity_loot_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut l = LootLatch::default();
        let out = l.seal("chest_a", "orb:0.5,key:0.1", 42).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["seed"], 42);
    }
}
