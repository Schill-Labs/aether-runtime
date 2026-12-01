//! ReputationCard — rep|n in ≤5 tokens (not a reputation-panel inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReputationCard {
    pub last_hash: Option<String>,
}

impl ReputationCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, rep: i32, n: i32) -> Result<Value, String> {
        if !(-99..=100).contains(&rep) || !(0..=99).contains(&n) {
            return Err("rep -99..=100 and n 0..=99 required".into());
        }
        let line = format!("{rep}|{n}");
        let tokens = reputation_tokens(&line);
        if tokens > 5 {
            return Err("reputation line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "rep": rep,
            "n": n,
            "line": line,
            "reputation_tokens": tokens,
            "reputation_hash": hash,
            "technique": "reputation_card",
            "not": "reputation_panel_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn reputation_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_reputation_tokens() -> (f64, f64, f64, f64) {
    (74.0, 68.0, 52.0, 60.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ReputationCard::default();
        let out = c.card(12, 7).unwrap();
        assert_eq!(out["line"], "12|7");
        assert_eq!(out["reputation_tokens"], 2);
    }
}
