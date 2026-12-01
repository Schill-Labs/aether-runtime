//! ManaCard — mp|n in ≤5 tokens (not a mana-bar inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ManaCard {
    pub last_hash: Option<String>,
}

impl ManaCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, mp: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&mp) || !(0..=99).contains(&n) {
            return Err("mp 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{mp}|{n}");
        let tokens = mana_tokens(&line);
        if tokens > 5 {
            return Err("mana line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "mp": mp,
            "n": n,
            "line": line,
            "mana_tokens": tokens,
            "mana_hash": hash,
            "technique": "mana_card",
            "not": "mana_bar_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn mana_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_mana_tokens() -> (f64, f64, f64, f64) {
    (42.0, 36.0, 20.0, 26.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ManaCard::default();
        let out = c.card(30, 9).unwrap();
        assert_eq!(out["line"], "30|9");
        assert_eq!(out["mana_tokens"], 2);
    }
}
