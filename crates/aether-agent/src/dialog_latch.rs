//! DialogLatch — agent branching dialogue seal (not UE Dialogue / Unity Dialogue System panels).
//!
//! closes-parity: dialogue trees · extends LineLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DialogLatch {
    pub last_hash: Option<String>,
}

impl DialogLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a dialogue graph: id + nodes CSV + start → hash.
    pub fn seal(&mut self, id: &str, nodes: &str, start: &str) -> Result<Value, String> {
        let id = id.trim();
        let nodes = nodes.trim();
        let start = start.trim();
        if id.is_empty() || nodes.is_empty() || start.is_empty() {
            return Err("id, nodes, and start required".into());
        }
        let payload = format!("dialog|{id}|{nodes}|{start}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "dialog_hash": hash,
            "id": id,
            "start": start,
            "technique": "dialog_latch",
            "not": "ue_unity_dialogue_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut d = DialogLatch::default();
        let out = d
            .seal("intro", "greet,choice_a,choice_b,end", "greet")
            .unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["start"], "greet");
    }
}
