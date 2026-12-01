//! ChargeCard — chg|n in ≤5 tokens (not a charge-bar inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ChargeCard {
    pub last_hash: Option<String>,
}

impl ChargeCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, chg: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&chg) || !(0..=99).contains(&n) {
            return Err("chg 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{chg}|{n}");
        let tokens = charge_tokens(&line);
        if tokens > 5 {
            return Err("charge line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "chg": chg,
            "n": n,
            "line": line,
            "charge_tokens": tokens,
            "charge_hash": hash,
            "technique": "charge_card",
            "not": "charge_bar_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn charge_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_charge_tokens() -> (f64, f64, f64, f64) {
    (56.0, 48.0, 32.0, 38.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = ChargeCard::default();
        let out = c.card(5, 2).unwrap();
        assert_eq!(out["line"], "5|2");
        assert_eq!(out["charge_tokens"], 2);
    }
}
