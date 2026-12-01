//! StaminaCard — cur|max in ≤5 tokens (not a stamina-bar inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StaminaCard {
    pub last_hash: Option<String>,
}

impl StaminaCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, cur: i32, max: i32) -> Result<Value, String> {
        if !(1..=9_999).contains(&max) || !(0..=max).contains(&cur) {
            return Err("cur 0..=max and max 1..=9999 required".into());
        }
        let line = format!("{cur}|{max}");
        let tokens = stamina_tokens(&line);
        if tokens > 5 {
            return Err("stamina line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cur": cur,
            "max": max,
            "line": line,
            "stamina_tokens": tokens,
            "stamina_hash": hash,
            "technique": "stamina_card",
            "not": "stamina_bar_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn stamina_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_stamina_tokens() -> (f64, f64, f64, f64) {
    (42.0, 38.0, 24.0, 28.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut s = StaminaCard::default();
        let out = s.card(40, 100).unwrap();
        assert_eq!(out["line"], "40|100");
        assert_eq!(out["stamina_tokens"], 2);
    }
}
