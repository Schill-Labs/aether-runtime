//! NavCard — goal|dist|ok in ≤5 tokens (not a pathfinding inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct NavCard {
    pub last_hash: Option<String>,
}

impl NavCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, goal: &str, dist: i32, ok: bool) -> Result<Value, String> {
        let goal = goal.trim();
        if goal.is_empty()
            || goal.len() > 16
            || !goal.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            || !(0..=9_999).contains(&dist)
        {
            return Err("goal ident and dist 0..=9999 required".into());
        }
        let flag = if ok { 1 } else { 0 };
        let line = format!("{goal}|{dist}|{flag}");
        let tokens = nav_tokens(&line);
        if tokens > 5 {
            return Err("nav line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": ok,
            "goal": goal,
            "dist": dist,
            "line": line,
            "nav_tokens": tokens,
            "nav_hash": hash,
            "technique": "nav_card",
            "not": "nav_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn nav_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_nav_tokens() -> (f64, f64, f64, f64) {
    (76.0, 68.0, 42.0, 50.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut n = NavCard::default();
        let out = n.card("door", 4, true).unwrap();
        assert_eq!(out["line"], "door|4|1");
        assert_eq!(out["nav_tokens"], 3);
    }
}
