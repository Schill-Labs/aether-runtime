//! HpCard — hp|max in ≤5 tokens (not a health-bar inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HpCard {
    pub last_hash: Option<String>,
}

impl HpCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, hp: i32, max: i32) -> Result<Value, String> {
        if !(0..=9_999).contains(&hp) || !(1..=9_999).contains(&max) || hp > max {
            return Err("hp 0..=max and max 1..=9999 required".into());
        }
        let line = format!("{hp}|{max}");
        let tokens = hp_tokens(&line);
        if tokens > 5 {
            return Err("hp line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "hp": hp,
            "max": max,
            "line": line,
            "hp_tokens": tokens,
            "hp_hash": hash,
            "technique": "hp_card",
            "not": "health_bar_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn hp_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_hp_tokens() -> (f64, f64, f64, f64) {
    (48.0, 44.0, 30.0, 36.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut h = HpCard::default();
        let out = h.card(80, 100).unwrap();
        assert_eq!(out["line"], "80|100");
        assert_eq!(out["hp_tokens"], 2);
    }
}
