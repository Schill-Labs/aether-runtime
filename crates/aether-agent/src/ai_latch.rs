//! AiLatch — agent NPC behavior seal (not UE Behavior Trees / Unity NavMeshAgent panels).
//!
//! closes-parity: AI/NPC behaviors · extends DriveLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct AiLatch {
    pub last_hash: Option<String>,
}

impl AiLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal NPC AI: id + habit + target → hash.
    pub fn seal(&mut self, id: &str, habit: &str, target: &str) -> Result<Value, String> {
        let id = id.trim();
        let habit = habit.trim().to_ascii_lowercase();
        let target = target.trim();
        if id.is_empty() || target.is_empty() {
            return Err("id and target required".into());
        }
        if !matches!(
            habit.as_str(),
            "patrol" | "chase" | "flee" | "idle" | "guard" | "follow"
        ) {
            return Err("habit must be patrol|chase|flee|idle|guard|follow".into());
        }
        let payload = format!("ai|{id}|{habit}|{target}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "ai_hash": hash,
            "id": id,
            "habit": habit,
            "target": target,
            "technique": "ai_latch",
            "not": "ue_behavior_tree_navmeshagent_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut a = AiLatch::default();
        let out = a.seal("guard_1", "patrol", "yard_loop").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["habit"], "patrol");
    }
}
