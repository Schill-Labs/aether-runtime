//! SanityCard — san|n in ≤5 tokens (not a sanity-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SanityCard {
    pub last_hash: Option<String>,
}

impl SanityCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, san: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&san) || !(0..=99).contains(&n) {
            return Err("san 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{san}|{n}");
        let tokens = sanity_tokens(&line);
        if tokens > 5 {
            return Err("sanity line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "san": san,
            "n": n,
            "line": line,
            "sanity_tokens": tokens,
            "sanity_hash": hash,
            "technique": "sanity_card",
            "not": "sanity_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn sanity_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_sanity_tokens() -> (f64, f64, f64, f64) {
    (70.0, 62.0, 48.0, 54.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = SanityCard::default();
        let out = c.card(80, 2).unwrap();
        assert_eq!(out["line"], "80|2");
        assert_eq!(out["sanity_tokens"], 2);
    }
}
