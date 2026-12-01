//! TargetCard — id|dist in ≤5 tokens (not a target-lock inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TargetCard {
    pub last_hash: Option<String>,
}

impl TargetCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, id: i32, dist: i32) -> Result<Value, String> {
        if id < 0 || !(0..=9_999).contains(&dist) {
            return Err("id >= 0 and dist 0..=9999 required".into());
        }
        let line = format!("{id}|{dist}");
        let tokens = target_tokens(&line);
        if tokens > 5 {
            return Err("target line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "id": id,
            "dist": dist,
            "line": line,
            "target_tokens": tokens,
            "target_hash": hash,
            "technique": "target_card",
            "not": "target_lock_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn target_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_target_tokens() -> (f64, f64, f64, f64) {
    (58.0, 52.0, 34.0, 40.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut t = TargetCard::default();
        let out = t.card(7, 4).unwrap();
        assert_eq!(out["line"], "7|4");
        assert_eq!(out["target_tokens"], 2);
    }
}
