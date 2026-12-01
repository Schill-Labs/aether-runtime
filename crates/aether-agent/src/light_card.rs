//! LightCard — lux|n in ≤5 tokens (not a light-probe inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LightCard {
    pub last_hash: Option<String>,
}

impl LightCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, lux: i32, n: i32) -> Result<Value, String> {
        if !(0..=100).contains(&lux) || !(0..=99).contains(&n) {
            return Err("lux 0..=100 and n 0..=99 required".into());
        }
        let line = format!("{lux}|{n}");
        let tokens = light_tokens(&line);
        if tokens > 5 {
            return Err("light line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "lux": lux,
            "n": n,
            "line": line,
            "light_tokens": tokens,
            "light_hash": hash,
            "technique": "light_card",
            "not": "light_probe_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn light_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_light_tokens() -> (f64, f64, f64, f64) {
    (46.0, 38.0, 24.0, 30.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = LightCard::default();
        let out = c.card(40, 2).unwrap();
        assert_eq!(out["line"], "40|2");
        assert_eq!(out["light_tokens"], 2);
    }
}
