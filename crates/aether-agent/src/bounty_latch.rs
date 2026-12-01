//! BountyLatch — agent bounty/contract seal (not UE Bounty / Unity contract panels).
//!
//! closes-parity: bounties/contracts · extends QuestLatch / RankLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BountyLatch {
    pub last_hash: Option<String>,
}

impl BountyLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a bounty: id + target_key + reward_key → hash.
    pub fn seal(&mut self, id: &str, target_key: &str, reward_key: &str) -> Result<Value, String> {
        let id = id.trim();
        let target_key = target_key.trim();
        let reward_key = reward_key.trim();
        if id.is_empty() || target_key.is_empty() || reward_key.is_empty() {
            return Err("id, target_key, and reward_key required".into());
        }
        let payload = format!("bounty|{id}|{target_key}|{reward_key}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "bounty_hash": hash,
            "id": id,
            "target_key": target_key,
            "reward_key": reward_key,
            "technique": "bounty_latch",
            "not": "ue_bounty_unity_contract_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut b = BountyLatch::default();
        let out = b.seal("orb_hunter", "npc.thief", "reward.gem").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["target_key"], "npc.thief");
    }
}
