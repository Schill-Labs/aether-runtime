//! ObjectiveCard — name|pct in ≤5 tokens (not an objective tracker dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ObjectiveCard {
    pub last_hash: Option<String>,
}

impl ObjectiveCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, name: &str, pct: i32) -> Result<Value, String> {
        let name = name.trim();
        if name.is_empty()
            || name.len() > 16
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || !(0..=100).contains(&pct)
        {
            return Err("name ident and pct 0..=100 required".into());
        }
        let line = format!("{name}|{pct}");
        let tokens = objective_tokens(&line);
        if tokens > 5 {
            return Err("objective line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "name": name,
            "pct": pct,
            "line": line,
            "objective_tokens": tokens,
            "objective_hash": hash,
            "technique": "objective_card",
            "not": "objective_tracker_dump",
            "one_shot": true,
        }))
    }
}

pub fn objective_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_objective_tokens() -> (f64, f64, f64, f64) {
    (64.0, 58.0, 36.0, 42.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut o = ObjectiveCard::default();
        let out = o.card("door", 80).unwrap();
        assert_eq!(out["line"], "door|80");
        assert_eq!(out["objective_tokens"], 2);
    }
}
