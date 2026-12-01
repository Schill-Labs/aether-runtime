//! RageCard — rage|ok in ≤5 tokens (not a rage-meter inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct RageCard {
    pub last_hash: Option<String>,
}

impl RageCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, rage: &str, ok: bool) -> Result<Value, String> {
        let rage = rage.trim();
        if rage.is_empty()
            || rage.len() > 16
            || !rage.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("rage ident required".into());
        }
        let flag = if ok { 1 } else { 0 };
        let line = format!("{rage}|{flag}");
        let tokens = rage_tokens(&line);
        if tokens > 5 {
            return Err("rage line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": ok,
            "rage": rage,
            "line": line,
            "rage_tokens": tokens,
            "rage_hash": hash,
            "technique": "rage_card",
            "not": "rage_meter_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn rage_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_rage_tokens() -> (f64, f64, f64, f64) {
    (48.0, 42.0, 26.0, 32.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = RageCard::default();
        let out = c.card("high", true).unwrap();
        assert_eq!(out["line"], "high|1");
        assert_eq!(out["rage_tokens"], 2);
    }
}
