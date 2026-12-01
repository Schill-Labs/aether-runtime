//! KeyCard — required-arg names only (not inspector / pin / export schemas).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct KeyCard {
    pub last_hash: Option<String>,
}

impl KeyCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, name: &str) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 32 || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("name must be 1..=32 ascii ident".into());
        }
        let keys = required_keys(name);
        let card = format!("k:{keys}");
        let tokens = arg_tokens(&card);
        let hash = fnv_digest(&card);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "name": name,
            "keys": keys,
            "card": card,
            "arg_tokens": tokens,
            "key_hash": hash,
            "technique": "key_card",
            "not": "required_field_schema_dump",
            "one_shot": true,
        }))
    }
}

fn required_keys(name: &str) -> &'static str {
    match name {
        "spawn" => "kind",
        "impulse" | "set_transform" => "id",
        "set_mood" => "mood",
        _ => "name",
    }
}

pub fn arg_tokens(card: &str) -> u32 {
    card.split(|c: char| c == ',' || c.is_whitespace()).filter(|w| !w.is_empty()).count() as u32
}

/// Required-field schema dumps: Unity serialized fields, UE pins, Bevy params, Godot exports.
pub fn literature_arg_tokens() -> (f64, f64, f64, f64) {
    (96.0, 84.0, 60.0, 72.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_is_one_key() {
        let mut k = KeyCard::default();
        let out = k.card("spawn").unwrap();
        assert_eq!(out["arg_tokens"], 1);
        assert_eq!(out["keys"], "kind");
    }
}
