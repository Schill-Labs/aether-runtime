//! ComboCard — hits|n in ≤5 tokens (not a combo-counter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ComboCard {
    pub last_hash: Option<String>,
}

impl ComboCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, hits: i32, n: i32) -> Result<Value, String> {
        if !(0..=99).contains(&hits) || !(1..=99).contains(&n) {
            return Err("hits 0..=99 and n 1..=99 required".into());
        }
        let line = format!("{hits}|{n}");
        let tokens = combo_tokens(&line);
        if tokens > 5 {
            return Err("combo line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "hits": hits,
            "n": n,
            "line": line,
            "combo_tokens": tokens,
            "combo_hash": hash,
            "technique": "combo_card",
            "not": "combo_counter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn combo_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_combo_tokens() -> (f64, f64, f64, f64) {
    (60.0, 52.0, 36.0, 42.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ComboCard::default();
        let out = c.card(3, 5).unwrap();
        assert_eq!(out["line"], "3|5");
        assert_eq!(out["combo_tokens"], 2);
    }
}
