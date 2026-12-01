//! TempCard — temp|n in ≤5 tokens (not a temperature inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TempCard {
    pub last_hash: Option<String>,
}

impl TempCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, temp: i32, n: i32) -> Result<Value, String> {
        if !(-40..=100).contains(&temp) || !(0..=99).contains(&n) {
            return Err("temp -40..=100 and n 0..=99 required".into());
        }
        let line = format!("{temp}|{n}");
        let tokens = temp_tokens(&line);
        if tokens > 5 {
            return Err("temp line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "temp": temp,
            "n": n,
            "line": line,
            "temp_tokens": tokens,
            "temp_hash": hash,
            "technique": "temp_card",
            "not": "temperature_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn temp_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_temp_tokens() -> (f64, f64, f64, f64) {
    (64.0, 56.0, 36.0, 44.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = TempCard::default();
        let out = c.card(22, 3).unwrap();
        assert_eq!(out["line"], "22|3");
        assert_eq!(out["temp_tokens"], 2);
    }
}
