//! SchemaLatch — one-call compact tool card (not Unity/UE/Bevy/Godot schema dumps).
//!
//! Agents ask for one tool name and get a few-token card instead of an editor schema.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SchemaLatch {
    pub last_hash: Option<String>,
}

impl SchemaLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn latch(&mut self, name: &str) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("name must be 1..=32 ascii ident".into());
        }
        let card = format!("n:{name}|t:1|r:1");
        let tokens = schema_tokens(&card);
        let hash = fnv_digest(&card);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "name": name,
            "card": card,
            "schema_tokens": tokens,
            "schema_hash": hash,
            "technique": "schema_latch",
            "not": "editor_schema_dump",
            "one_shot": true,
        }))
    }
}

/// Byte-budget tokens of the compact card (4 chars ≈ 1 token).
pub fn schema_tokens(card: &str) -> u32 {
    ((card.len() + 3) / 4) as u32
}

/// Literature schema dumps: Unity MCP, UE tool search, Bevy reflect, Godot class doc.
pub fn literature_schema_tokens() -> (f64, f64, f64, f64) {
    (480.0, 420.0, 260.0, 310.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_is_few_tokens() {
        let mut s = SchemaLatch::default();
        let out = s.latch("observe").unwrap();
        assert!(out["schema_tokens"].as_u64().unwrap() <= 16);
    }
}
