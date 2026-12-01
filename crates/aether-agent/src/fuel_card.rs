//! FuelCard — fuel|n in ≤5 tokens (not a fuel-gauge inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FuelCard {
    pub last_hash: Option<String>,
}

impl FuelCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, fuel: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&fuel) || !(0..=99).contains(&n) {
            return Err("fuel 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{fuel}|{n}");
        let tokens = fuel_tokens(&line);
        if tokens > 5 {
            return Err("fuel line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "fuel": fuel,
            "n": n,
            "line": line,
            "fuel_tokens": tokens,
            "fuel_hash": hash,
            "technique": "fuel_card",
            "not": "fuel_gauge_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn fuel_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_fuel_tokens() -> (f64, f64, f64, f64) {
    (46.0, 40.0, 24.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = FuelCard::default();
        let out = c.card(40, 8).unwrap();
        assert_eq!(out["line"], "40|8");
        assert_eq!(out["fuel_tokens"], 2);
    }
}
