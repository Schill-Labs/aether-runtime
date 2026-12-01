//! PingCard — x|z in ≤5 tokens (not a minimap/ping inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct PingCard {
    pub last_hash: Option<String>,
}

impl PingCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, x: i32, z: i32) -> Result<Value, String> {
        if !(-9_999..=9_999).contains(&x) || !(-9_999..=9_999).contains(&z) {
            return Err("x/z out of range".into());
        }
        let line = format!("{x}|{z}");
        let tokens = ping_tokens(&line);
        if tokens > 5 {
            return Err("ping line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "x": x,
            "z": z,
            "line": line,
            "ping_tokens": tokens,
            "ping_hash": hash,
            "technique": "ping_card",
            "not": "minimap_ping_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn ping_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_ping_tokens() -> (f64, f64, f64, f64) {
    (54.0, 48.0, 30.0, 36.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut p = PingCard::default();
        let out = p.card(1, 4).unwrap();
        assert_eq!(out["line"], "1|4");
        assert_eq!(out["ping_tokens"], 2);
    }
}
