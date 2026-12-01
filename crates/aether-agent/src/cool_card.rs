//! CoolCard — cd|sec in ≤5 tokens (not a cooldown inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct CoolCard {
    pub last_hash: Option<String>,
}

impl CoolCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, cd: &str, sec: i32) -> Result<Value, String> {
        let cd = cd.trim();
        if cd.is_empty()
            || cd.len() > 16
            || !cd.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || !(0..=999).contains(&sec)
        {
            return Err("cd ident and sec 0..=999 required".into());
        }
        let line = format!("{cd}|{sec}");
        let tokens = cool_tokens(&line);
        if tokens > 5 {
            return Err("cool line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "cd": cd,
            "sec": sec,
            "line": line,
            "cool_tokens": tokens,
            "cool_hash": hash,
            "technique": "cool_card",
            "not": "cooldown_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn cool_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_cool_tokens() -> (f64, f64, f64, f64) {
    (44.0, 38.0, 22.0, 28.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = CoolCard::default();
        let out = c.card("dash", 3).unwrap();
        assert_eq!(out["line"], "dash|3");
        assert_eq!(out["cool_tokens"], 2);
    }
}
