//! PartyLatch — agent party/squad seal (not UE Party / Unity Multiplayer Lobby party panels).
//!
//! closes-parity: party/squad · extends MatchLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PartyLatch {
    pub last_hash: Option<String>,
}

impl PartyLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a party: id + members CSV + leader → hash.
    pub fn seal(&mut self, id: &str, members: &str, leader: &str) -> Result<Value, String> {
        let id = id.trim();
        let members = members.trim();
        let leader = leader.trim();
        if id.is_empty() || members.is_empty() || leader.is_empty() {
            return Err("id, members, and leader required".into());
        }
        let payload = format!("party|{id}|{members}|{leader}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "party_hash": hash,
            "id": id,
            "leader": leader,
            "technique": "party_latch",
            "not": "ue_party_unity_lobby_party_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut p = PartyLatch::default();
        let out = p.seal("squad_1", "p1,p2,p3", "p1").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["leader"], "p1");
    }
}
