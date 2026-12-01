//! ArmorCard — arm|n in ≤5 tokens (not an armor-bar inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ArmorCard {
    pub last_hash: Option<String>,
}

impl ArmorCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, arm: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&arm) || !(0..=99).contains(&n) {
            return Err("arm 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{arm}|{n}");
        let tokens = armor_tokens(&line);
        if tokens > 5 {
            return Err("armor line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "arm": arm,
            "n": n,
            "line": line,
            "armor_tokens": tokens,
            "armor_hash": hash,
            "technique": "armor_card",
            "not": "armor_bar_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn armor_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_armor_tokens() -> (f64, f64, f64, f64) {
    (58.0, 50.0, 34.0, 40.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ArmorCard::default();
        let out = c.card(50, 3).unwrap();
        assert_eq!(out["line"], "50|3");
        assert_eq!(out["armor_tokens"], 2);
    }
}
