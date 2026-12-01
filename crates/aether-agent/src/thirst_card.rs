//! ThirstCard — thirst|n in ≤5 tokens (not a thirst-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ThirstCard {
    pub last_hash: Option<String>,
}

impl ThirstCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, thirst: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&thirst) || !(0..=99).contains(&n) {
            return Err("thirst 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{thirst}|{n}");
        let tokens = thirst_tokens(&line);
        if tokens > 5 {
            return Err("thirst line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "thirst": thirst,
            "n": n,
            "line": line,
            "thirst_tokens": tokens,
            "thirst_hash": hash,
            "technique": "thirst_card",
            "not": "thirst_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn thirst_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_thirst_tokens() -> (f64, f64, f64, f64) {
    (44.0, 38.0, 22.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ThirstCard::default();
        let out = c.card(15, 4).unwrap();
        assert_eq!(out["line"], "15|4");
        assert_eq!(out["thirst_tokens"], 2);
    }
}
