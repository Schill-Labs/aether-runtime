//! ScoreCard — score|goal in ≤5 tokens (not a scoreboard inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ScoreCard {
    pub last_hash: Option<String>,
}

impl ScoreCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, score: i32, goal: i32) -> Result<Value, String> {
        if score < 0 || !(1..=9_999).contains(&goal) {
            return Err("score >= 0 and goal 1..=9999 required".into());
        }
        let line = format!("{score}|{goal}");
        let tokens = score_tokens(&line);
        if tokens > 5 {
            return Err("score line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "score": score,
            "goal": goal,
            "line": line,
            "score_tokens": tokens,
            "score_hash": hash,
            "technique": "score_card",
            "not": "scoreboard_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn score_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

pub fn literature_score_tokens() -> (f64, f64, f64, f64) {
    (40.0, 36.0, 24.0, 28.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_two_fields() {
        let mut s = ScoreCard::default();
        let out = s.card(12, 20).unwrap();
        assert_eq!(out["line"], "12|20");
        assert_eq!(out["score_tokens"], 2);
    }
}
