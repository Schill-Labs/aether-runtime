//! CodexLatch — agent lore/codex seal (not UE Codex / Unity encyclopedia panels).
//!
//! closes-parity: lore/codex · extends LocaleLatch / HintLatch / AAA assist.

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CodexLatch {
    pub last_hash: Option<String>,
}

impl CodexLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    /// Seal a codex entry: id + entry_key + category → hash.
    pub fn seal(&mut self, id: &str, entry_key: &str, category: &str) -> Result<Value, String> {
        let id = id.trim();
        let entry_key = entry_key.trim();
        let category = category.trim().to_ascii_lowercase();
        if id.is_empty() || entry_key.is_empty() {
            return Err("id and entry_key required".into());
        }
        if !matches!(
            category.as_str(),
            "lore" | "bestiary" | "item" | "character" | "place"
        ) {
            return Err("category must be lore|bestiary|item|character|place".into());
        }
        let payload = format!("codex|{id}|{entry_key}|{category}");
        let hash = fnv_digest(&payload);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "codex_hash": hash,
            "id": id,
            "entry_key": entry_key,
            "category": category,
            "technique": "codex_latch",
            "not": "ue_codex_unity_encyclopedia_panels",
            "one_shot": true,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_ok() {
        let mut c = CodexLatch::default();
        let out = c.seal("orb_myth", "lore.orb", "lore").unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(out["category"], "lore");
        assert!(out["codex_hash"].as_str().unwrap().len() > 4);
        assert_eq!(out["not"], "ue_codex_unity_encyclopedia_panels");
    }

    #[test]
    fn refuse_bad() {
        let mut c = CodexLatch::default();
        assert!(c.seal("", "lore.orb", "lore").is_err());
        assert!(c.seal("x", "lore.orb", "wiki").is_err());
    }
}
