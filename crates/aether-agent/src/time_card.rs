//! TimeCard — t|limit in ≤5 tokens (not a timer inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TimeCard {
    pub last_hash: Option<String>,
}

impl TimeCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, t: i32, limit: i32) -> Result<Value, String> {
        if t < 0 || !(1..=86_400).contains(&limit) {
            return Err("t >= 0 and limit 1..=86400 required".into());
        }
        let line = format!("{t}|{limit}");
        let tokens = time_tokens(&line);
        if tokens > 5 {
            return Err("time line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "t": t,
            "limit": limit,
            "line": line,
            "time_tokens": tokens,
            "time_hash": hash,
            "technique": "time_card",
            "not": "timer_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn time_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_time_tokens() -> (f64, f64, f64, f64) {
    (34.0, 32.0, 20.0, 24.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut c = TimeCard::default();
        let out = c.card(30, 90).unwrap();
        assert_eq!(out["line"], "30|90");
        assert_eq!(out["time_tokens"], 2);
    }
}
