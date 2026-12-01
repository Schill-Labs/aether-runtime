//! DialogueLatch — one-shot line+branch seal. Not dialogue-tree editors.
//!
//! Schema tokens = `estimate_tokens` on `{"line":"hi","pick":1}` (JSON chars/4). ≤15.
//! Competitor totals = `steps_literature` × the same estimator on one editor step.

use crate::ease::steps_literature;
use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DialogueLatch {
    pub last_hash: Option<String>,
}

/// Canonical agent args. Tool name is the opcode, not part of the payload.
pub fn canonical_args() -> Value {
    json!({"line": "hi", "pick": 1})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&canonical_args()) as f64
}

fn editor_step_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "open_dialogue_tree", "node": "start"})) as f64
}

/// Unity/Unreal/Bevy/Godot dialogue-tree editor loops (published step counts).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    let per = editor_step_tokens();
    (u * per, ue * per, b * per, g * per)
}

impl DialogueLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal one spoken line and a branch pick. No editor tree.
    pub fn seal(&mut self, line: &str, pick: u32) -> Result<Value, String> {
        let line = line.trim();
        if line.is_empty() {
            return Err("line required".into());
        }
        if pick > 8 {
            return Err("pick out of range".into());
        }
        let payload = format!("dlg|{line}|{pick}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"line": line, "pick": pick}));
        Ok(json!({
            "ok": true,
            "dialogue_hash": hash,
            "line": line,
            "pick": pick,
            "steps": 1,
            "schema_tokens": schema_tokens,
            "one_shot": true,
            "technique": "dialogue_latch",
            "not": "dialogue_tree_editor",
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_schema_is_at_most_15() {
        let tokens = schema_tokens();
        assert!(tokens <= 15.0, "tokens {tokens}");
        let (u, ue, b, g) = literature_token_baselines();
        let best = u.min(ue).min(b).min(g);
        assert!(best / tokens >= 2.0, "margin {best}/{tokens}");
        let mut d = DialogueLatch::default();
        let out = d.seal("hi", 1).unwrap();
        assert_eq!(out["ok"], true);
        assert!(d.seal("", 0).is_err());
    }
}
