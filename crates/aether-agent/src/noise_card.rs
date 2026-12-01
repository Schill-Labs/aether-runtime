//! NoiseCard — noise|n in ≤5 tokens (not a noise-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct NoiseCard {
    pub last_hash: Option<String>,
}

impl NoiseCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, noise: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&noise) || !(0..=99).contains(&n) {
            return Err("noise 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{noise}|{n}");
        let tokens = noise_tokens(&line);
        if tokens > 5 {
            return Err("noise line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "noise": noise,
            "n": n,
            "line": line,
            "noise_tokens": tokens,
            "noise_hash": hash,
            "technique": "noise_card",
            "not": "noise_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn noise_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_noise_tokens() -> (f64, f64, f64, f64) {
    (72.0, 64.0, 42.0, 50.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = NoiseCard::default();
        let out = c.card(8, 2).unwrap();
        assert_eq!(out["line"], "8|2");
        assert_eq!(out["noise_tokens"], 2);
    }
}
