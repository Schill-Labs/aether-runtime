//! QuestLatch — agent objective/quest seal (not UE Quest Framework / Unity Quest System panels).
//!
//! closes-parity: quest/objective systems · extends agent_game_build / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct QuestLatch {
    pub last_hash: Option<String>,
}

impl QuestLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a quest: id + objectives CSV + state → hash.
    pub fn seal(
        &mut self,
        id: &str,
        objectives: &str,
        state: &str,
    ) -> Result<Value, String> {
        let id = id.trim();
        let objectives = objectives.trim();
        let state = state.trim().to_ascii_lowercase();
        if id.is_empty() || objectives.is_empty() {
            return Err("id and objectives required".into());
        }
        if !matches!(
            state.as_str(),
            "locked" | "active" | "complete" | "failed"
        ) {
            return Err("state must be locked|active|complete|failed".into());
        }
        let payload = format!("quest|{id}|{objectives}|{state}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "quest_hash": hash,
            "id": id,
            "state": state,
            "technique": "quest_latch",
            "not": "ue_quest_unity_quest_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut q = QuestLatch::default();
        let out = q
            .seal("neon_intro", "reach_yard,collect_orb", "active")
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["state"], "active");
    }
}
