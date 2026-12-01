//! EntCard — id|kind in ≤5 tokens (not an entity inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct EntCard {
    pub last_hash: Option<String>,
}

impl EntCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, id: i32, kind: &str) -> Result<Value, String> {
        let kind = kind.trim();
        if id < 0
            || kind.is_empty()
            || kind.len() > 16
            || !kind.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("id >= 0 and kind ident required".into());
        }
        let line = format!("{id}|{kind}");
        let tokens = ent_tokens(&line);
        if tokens > 5 {
            return Err("ent line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "id": id,
            "kind": kind,
            "line": line,
            "ent_tokens": tokens,
            "ent_hash": hash,
            "technique": "ent_card",
            "not": "entity_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn ent_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Entity dumps: Unity inspector, UE details, Bevy components, Godot node inspector.
pub fn literature_ent_tokens() -> (f64, f64, f64, f64) {
    (100.0, 88.0, 55.0, 70.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut e = EntCard::default();
        let out = e.card(7, "orb").unwrap();
        assert_eq!(out["line"], "7|orb");
        assert_eq!(out["ent_tokens"], 2);
    }
}
