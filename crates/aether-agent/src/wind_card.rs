//! WindCard — wind|n in ≤5 tokens (not a wind-zone inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WindCard {
    pub last_hash: Option<String>,
}

impl WindCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, wind: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&wind) || !(0..=99).contains(&n) {
            return Err("wind 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{wind}|{n}");
        let tokens = wind_tokens(&line);
        if tokens > 5 {
            return Err("wind line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "wind": wind,
            "n": n,
            "line": line,
            "wind_tokens": tokens,
            "wind_hash": hash,
            "technique": "wind_card",
            "not": "wind_zone_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn wind_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_wind_tokens() -> (f64, f64, f64, f64) {
    (68.0, 58.0, 40.0, 48.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = WindCard::default();
        let out = c.card(12, 3).unwrap();
        assert_eq!(out["line"], "12|3");
        assert_eq!(out["wind_tokens"], 2);
    }
}
