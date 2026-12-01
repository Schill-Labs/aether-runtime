//! HeatCard — heat|n in ≤5 tokens (not a heat-gauge inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HeatCard {
    pub last_hash: Option<String>,
}

impl HeatCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, heat: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&heat) || !(0..=99).contains(&n) {
            return Err("heat 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{heat}|{n}");
        let tokens = heat_tokens(&line);
        if tokens > 5 {
            return Err("heat line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "heat": heat,
            "n": n,
            "line": line,
            "heat_tokens": tokens,
            "heat_hash": hash,
            "technique": "heat_card",
            "not": "heat_gauge_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn heat_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_heat_tokens() -> (f64, f64, f64, f64) {
    (52.0, 46.0, 28.0, 34.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = HeatCard::default();
        let out = c.card(70, 2).unwrap();
        assert_eq!(out["line"], "70|2");
        assert_eq!(out["heat_tokens"], 2);
    }
}
