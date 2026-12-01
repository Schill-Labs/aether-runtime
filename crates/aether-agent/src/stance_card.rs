//! StanceCard — stance|ok in ≤5 tokens (not a stance/pose inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StanceCard {
    pub last_hash: Option<String>,
}

impl StanceCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, stance: &str, ok: bool) -> Result<Value, String> {
        let stance = stance.trim();
        if stance.is_empty()
            || stance.len() > 16
            || !stance.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("stance ident required".into());
        }
        let flag = if ok { 1 } else { 0 };
        let line = format!("{stance}|{flag}");
        let tokens = stance_tokens(&line);
        if tokens > 5 {
            return Err("stance line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": ok,
            "stance": stance,
            "line": line,
            "stance_tokens": tokens,
            "stance_hash": hash,
            "technique": "stance_card",
            "not": "stance_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn stance_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_stance_tokens() -> (f64, f64, f64, f64) {
    (46.0, 40.0, 28.0, 32.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut s = StanceCard::default();
        let out = s.card("crouch", true).unwrap();
        assert_eq!(out["line"], "crouch|1");
        assert_eq!(out["stance_tokens"], 2);
    }
}
