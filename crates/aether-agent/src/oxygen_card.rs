//! OxygenCard — o2|n in ≤5 tokens (not an oxygen-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct OxygenCard {
    pub last_hash: Option<String>,
}

impl OxygenCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, o2: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&o2) || !(0..=99).contains(&n) {
            return Err("o2 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{o2}|{n}");
        let tokens = oxygen_tokens(&line);
        if tokens > 5 {
            return Err("oxygen line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "o2": o2,
            "n": n,
            "line": line,
            "oxygen_tokens": tokens,
            "oxygen_hash": hash,
            "technique": "oxygen_card",
            "not": "oxygen_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn oxygen_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_oxygen_tokens() -> (f64, f64, f64, f64) {
    (48.0, 40.0, 26.0, 32.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = OxygenCard::default();
        let out = c.card(90, 4).unwrap();
        assert_eq!(out["line"], "90|4");
        assert_eq!(out["oxygen_tokens"], 2);
    }
}
