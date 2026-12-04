//! QuestLatch — agent objective/quest seal backed by `aether_core::narrative::QuestGraph`.
//!
//! closes-parity: quest/objective systems · extends agent_game_build / AAA assist.

use aether_core::narrative::{QuestGraph, QuestStatus};
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct QuestLatch {
    pub last_hash: Option<String>,
    pub graph: QuestGraph,
}

impl QuestLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
        self.graph = QuestGraph::default();
    }

    fn current_digest(&self) -> String {
        format!("{:016x}", self.graph.deterministic_hash())
    }

    /// Seal a quest: id + objectives CSV + state → validated `QuestGraph` update + deterministic hash.
    pub fn seal(
        &mut self,
        id: &str,
        objectives: &str,
        state: &str,
    ) -> Result<Value, String> {
        let id = id.trim();
        let objectives_raw = objectives.trim();
        let state = state.trim().to_ascii_lowercase();
        if id.is_empty() || objectives_raw.is_empty() {
            return Err("id and objectives required".into());
        }
        let parsed_objectives: Vec<String> = objectives_raw
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();
        if parsed_objectives.is_empty() {
            return Err("id and objectives required".into());
        }
        let target_status = QuestStatus::from_str(&state)
            .map_err(|_| "state must be locked|active|complete|completed|failed".to_string())?;

        if let Some(existing) = self.graph.quests.get(id).map(|q| q.status) {
            self.graph
                .add_quest(id, id, parsed_objectives, existing)?;
            self.graph.advance(id, target_status)?;
        } else {
            self.graph
                .add_quest(id, id, parsed_objectives, target_status)?;
        }

        let hash = self.current_digest();
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "quest_hash": hash,
            "id": id,
            "state": state,
            "quest_count": self.graph.quests.len(),
            "technique": "quest_latch",
            "not": "ue_quest_unity_quest_panels",
            "one_shot": true,
        }))
    }

    /// Add a directed prerequisite edge `from -> to` in `QuestGraph`, rejecting cycles.
    pub fn add_edge(&mut self, from: &str, to: &str) -> Result<Value, String> {
        self.graph.add_edge(from, to)?;
        let hash = self.current_digest();
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "quest_hash": hash,
            "from": from.trim(),
            "to": to.trim(),
            "quest_count": self.graph.quests.len(),
        }))
    }

    /// Advance an existing quest in `QuestGraph`, rejecting unknown IDs or unmet prerequisites.
    pub fn advance(&mut self, quest_id: &str, status: &str) -> Result<Value, String> {
        self.graph.advance_str(quest_id, status)?;
        let hash = self.current_digest();
        self.last_hash = Some(hash.clone());
        let resolved = self
            .graph
            .quests
            .get(quest_id.trim())
            .map(|q| q.status.as_str())
            .unwrap_or("unknown");
        Ok(json!({
            "ok": true,
            "quest_hash": hash,
            "quest_id": quest_id.trim(),
            "status": resolved,
            "graph": self.state_json(),
        }))
    }

    pub fn state_json(&self) -> Value {
        json!({
            "quest_hash": self.current_digest(),
            "quests": self.graph.quests,
            "edges": self.graph.edges,
        })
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
        assert!(out["quest_hash"].as_str().unwrap().len() >= 8);
        assert_eq!(q.graph.quests["neon_intro"].objectives.len(), 2);
    }

    #[test]
    fn quest_latch_enforces_dag_cycles_and_progression() {
        let mut q = QuestLatch::default();
        q.seal("q_intro", "inspect_relay", "active").unwrap();
        q.seal("q_vault", "unlock_gate", "locked").unwrap();
        q.add_edge("q_intro", "q_vault").unwrap();

        // Self-loop and back-edge cycle rejected
        assert!(q.add_edge("q_cycle", "q_cycle").is_err());
        assert!(q.add_edge("q_vault", "q_intro").is_err());

        // Unknown quest and unmet prerequisite rejected
        assert!(q.advance("missing", "completed").is_err());
        assert!(q.advance("q_vault", "active").is_err());

        // Completing q_intro unlocks q_vault
        let res = q.advance("q_intro", "completed").unwrap();
        assert_eq!(res["status"], "completed");
        assert_eq!(q.graph.quests["q_vault"].status, QuestStatus::Active);
        assert!(q.state_json()["quests"]["q_vault"].is_object());
    }
}
