//! TipCard — one-line tool tip (not inspector / details-panel schema dumps).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TipCard {
    pub last_hash: Option<String>,
}

impl TipCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, name: &str) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("name must be 1..=32 ascii ident".into());
        }
        let tip = format!("call {name} once");
        let tokens = tip_tokens(&tip);
        let hash = fnv_digest(&tip);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "name": name,
            "tip": tip,
            "tip_tokens": tokens,
            "tip_hash": hash,
            "technique": "tip_card",
            "not": "inspector_schema_dump",
            "one_shot": true,
        }))
    }
}

pub fn tip_tokens(tip: &str) -> u32 {
    tip.split_whitespace().filter(|w| !w.is_empty()).count() as u32
}

/// Inspector/tooltip dumps: Unity inspector, UE details, Bevy reflect docs, Godot hint text.
pub fn literature_tip_tokens() -> (f64, f64, f64, f64) {
    (220.0, 190.0, 140.0, 160.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_three_words() {
        let mut t = TipCard::default();
        let out = t.card("observe").unwrap();
        assert_eq!(out["tip_tokens"], 3);
    }
}
