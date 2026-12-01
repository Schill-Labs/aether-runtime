//! LoadCard — pct|state in ≤5 tokens (not a loading-screen inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct LoadCard {
    pub last_hash: Option<String>,
}

impl LoadCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, pct: i32, state: &str) -> Result<Value, String> {
        let state = state.trim();
        if !(0..=100).contains(&pct)
            || state.is_empty()
            || state.len() > 16
            || !state.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err("pct 0..=100 and state ident required".into());
        }
        let line = format!("{pct}|{state}");
        let tokens = load_tokens(&line);
        if tokens > 5 {
            return Err("load line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "pct": pct,
            "state": state,
            "line": line,
            "load_tokens": tokens,
            "load_hash": hash,
            "technique": "load_card",
            "not": "loading_screen_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn load_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_load_tokens() -> (f64, f64, f64, f64) {
    (50.0, 46.0, 28.0, 34.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut l = LoadCard::default();
        let out = l.card(80, "ready").unwrap();
        assert_eq!(out["line"], "80|ready");
        assert_eq!(out["load_tokens"], 2);
    }
}
