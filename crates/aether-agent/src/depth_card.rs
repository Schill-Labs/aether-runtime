//! DepthCard — depth|n in ≤5 tokens (not a depth-volume inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct DepthCard {
    pub last_hash: Option<String>,
}

impl DepthCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, depth: i32, n: i32) -> Result<Value, String> {
        if !(0..=999).contains(&depth) || !(0..=99).contains(&n) {
            return Err("depth 0..=999 and n 0..=99 required".into());
        }
        let line = format!("{depth}|{n}");
        let tokens = depth_tokens(&line);
        if tokens > 5 {
            return Err("depth line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "depth": depth,
            "n": n,
            "line": line,
            "depth_tokens": tokens,
            "depth_hash": hash,
            "technique": "depth_card",
            "not": "depth_volume_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn depth_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_depth_tokens() -> (f64, f64, f64, f64) {
    (76.0, 66.0, 44.0, 54.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = DepthCard::default();
        let out = c.card(30, 5).unwrap();
        assert_eq!(out["line"], "30|5");
        assert_eq!(out["depth_tokens"], 2);
    }
}
