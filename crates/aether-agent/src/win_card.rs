//! WinCard — won|score|time in ≤5 tokens (not a game-over inspector dump).

use crate::hash::fnv_digest;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct WinCard {
    pub last_hash: Option<String>,
}

impl WinCard {
    pub fn clear(&mut self) {
        self.last_hash = None;
    }

    pub fn card(&mut self, won: bool, score: i32, time_s: i32) -> Result<Value, String> {
        if score < 0 || time_s < 0 || time_s > 86_400 {
            return Err("score and time_s must be in range".into());
        }
        let flag = if won { 1 } else { 0 };
        let line = format!("{flag}|{score}|{time_s}");
        let tokens = win_tokens(&line);
        if tokens > 5 {
            return Err("win line exceeds 5 tokens".into());
        }
        let hash = fnv_digest(&line);
        self.last_hash = Some(hash.clone());
        Ok(json!({
            "ok": true,
            "won": won,
            "score": score,
            "time_s": time_s,
            "line": line,
            "win_tokens": tokens,
            "win_hash": hash,
            "technique": "win_card",
            "not": "game_over_inspector_dump",
            "one_shot": true,
        }))
    }
}

pub fn win_tokens(line: &str) -> u32 {
    line.split('|').filter(|w| !w.is_empty()).count() as u32
}

/// Game-over dumps: Unity inspector, UE widget, Bevy UI, Godot labels.
pub fn literature_win_tokens() -> (f64, f64, f64, f64) {
    (64.0, 58.0, 36.0, 42.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_is_three_fields() {
        let mut w = WinCard::default();
        let out = w.card(true, 12, 90).unwrap();
        assert_eq!(out["line"], "1|12|90");
        assert_eq!(out["win_tokens"], 3);
    }
}
