//! CraftLatch — agent crafting recipe seal (not UE Crafting Framework / Unity crafting panels).
//!
//! closes-parity: crafting · extends InvLatch / QuestLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CraftLatch {
    pub last_hash: Option<String>,
}

impl CraftLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a craft recipe: id + inputs CSV + output → hash.
    pub fn seal(&mut self, id: &str, inputs: &str, output: &str) -> Result<Value, String> {
        let id = id.trim();
        let inputs = inputs.trim();
        let output = output.trim();
        if id.is_empty() || inputs.is_empty() || output.is_empty() {
            return Err("id, inputs, and output required".into());
        }
        let payload = format!("craft|{id}|{inputs}|{output}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "craft_hash": hash,
            "id": id,
            "output": output,
            "technique": "craft_latch",
            "not": "ue_unity_crafting_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CraftLatch::default();
        let out = c.seal("medkit", "cloth,herb", "medkit_item").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["output"], "medkit_item");
    }
}
