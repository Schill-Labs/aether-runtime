//! HungerCard — hung|n in ≤5 tokens (not a hunger-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HungerCard {
    pub last_hash: Option<String>,
}

impl HungerCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, hung: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&hung) || !(0..=99).contains(&n) {
            return Err("hung 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{hung}|{n}");
        let tokens = hunger_tokens(&line);
        if tokens > 5 {
            return Err("hunger line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "hung": hung,
            "n": n,
            "line": line,
            "hunger_tokens": tokens,
            "hunger_hash": hash,
            "technique": "hunger_card",
            "not": "hunger_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn hunger_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_hunger_tokens() -> (f64, f64, f64, f64) {
    (66.0, 58.0, 40.0, 46.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = HungerCard::default();
        let out = c.card(20, 6).unwrap();
        assert_eq!(out["line"], "20|6");
        assert_eq!(out["hunger_tokens"], 2);
    }
}
