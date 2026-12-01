//! FailCard — e|code|step in ≤5 tokens (not a console/stack dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct FailCard {
    pub last_hash: Option<String>,
}

impl FailCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, code: &str, step: i32) -> Result<Value, String> {
        let code = code.trim();
        if code.is_empty()
            || code.len() > 16
            || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || !(0..=99).contains(&step)
        {
            return Err("code ident and step 0..=99 required".into());
        }
        let line = format!("e|{code}|{step}");
        let tokens = fail_tokens(&line);
        if tokens > 5 {
            return Err("fail line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": false,
            "code": code,
            "step": step,
            "line": line,
            "fail_tokens": tokens,
            "fail_hash": hash,
            "technique": "fail_card",
            "not": "console_stack_dump",
            "one_shot": true,
        }))
    }
}

pub fn fail_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Failure dumps: Unity console, UE message log, Bevy panic, Godot error dock.
pub fn literature_fail_tokens() -> (f64, f64, f64, f64) {
    (110.0, 95.0, 60.0, 72.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut f = FailCard::default();
        let out = f.card("nav", 2).unwrap();
        assert_eq!(out["line"], "e|nav|2");
        assert_eq!(out["fail_tokens"], 3);
        assert_eq!(out["ok"], false);
    }
}
