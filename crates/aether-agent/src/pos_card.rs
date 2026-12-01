//! PosCard — x|y|z in ≤5 tokens (not a transform inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PosCard {
    pub last_hash: Option<String>,
}

impl PosCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, x: i32, y: i32, z: i32) -> Result<Value, String> {
        if !(-9_999..=9_999).contains(&x) || !(-9_999..=9_999).contains(&y) || !(-9_999..=9_999).contains(&z) {
            return Err("x/y/z out of range".into());
        }
        let line = format!("{x}|{y}|{z}");
        let tokens = pos_tokens(&line);
        if tokens > 5 {
            return Err("pos line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "x": x,
            "y": y,
            "z": z,
            "line": line,
            "pos_tokens": tokens,
            "pos_hash": hash,
            "technique": "pos_card",
            "not": "transform_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn pos_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_pos_tokens() -> (f64, f64, f64, f64) {
    (52.0, 48.0, 30.0, 36.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut p = PosCard::default();
        let out = p.card(1, 2, 3).unwrap();
        assert_eq!(out["line"], "1|2|3");
        assert_eq!(out["pos_tokens"], 3);
    }
}
