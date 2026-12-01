//! BarkLatch — one-shot NPC bark (who + line). Not VO banks or dialogue trees.
//!
//! Schema tokens = `estimate_tokens` on `{"who":"a","line":"hi"}` (JSON chars/4). ≤15.
//! Competitor totals = `steps_literature` × the same estimator on one editor step.

use crate::ease::steps_literature;
use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BarkLatch {
    pub last_hash: Option<String>,
}

pub fn canonical_args() -> Value {
    json!({"who": "a", "line": "hi"})
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&canonical_args()) as f64
}

fn editor_step_tokens() -> f64 {
    estimate_tokens(&json!({"tool": "open_bark_bank", "id": "a"})) as f64
}

/// Unity/Unreal/Bevy/Godot bark-bank editor loops (published step counts).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    let (u, ue, b, g) = steps_literature();
    let per = editor_step_tokens();
    (u * per, ue * per, b * per, g * per)
}

impl BarkLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal one speaker bark. No editor bank.
    pub fn seal(&mut self, who: &str, line: &str) -> Result<Value, String> {
        let who = who.trim();
        let line = line.trim();
        if who.is_empty() {
            return Err("who required".into());
        }
        if line.is_empty() {
            return Err("line required".into());
        }
        let payload = format!("bark|{who}|{line}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        let schema_tokens = estimate_tokens(&json!({"who": who, "line": line}));
        Ok(json!({
            "ok": true,
            "bark_hash": hash,
            "who": who,
            "line": line,
            "steps": 1,
            "schema_tokens": schema_tokens,
            "one_shot": true,
            "technique": "bark_latch",
            "not": "bark_bank_editor",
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
        let mut b = BarkLatch::default();
        let out = b.seal("a", "hi").unwrap();
        assert_eq!(out["ok"], true);
        assert!(b.seal("", "hi").is_err());
    }
}
