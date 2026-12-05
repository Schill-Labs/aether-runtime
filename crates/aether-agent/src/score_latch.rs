//! ScoreLatch — one-shot score + win threshold (not a score manager + event + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ScoreLatch {
    pub id: String,
    pub goal: u32,
    pub points: u32,
    pub won: bool,
}

impl ScoreLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Add points toward `goal`. Same id keeps the running total.
    pub fn seal(&mut self, id: &str, goal: u32, add: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=999).contains(&goal) {
            return Err("goal must be 1..=999".into());
        }
        if add > 999 {
            return Err("add must be 0..=999".into());
        }
        if self.id != id {
            self.id = id.to_string();
            self.points = 0;
            self.won = false;
        }
        self.goal = goal;
        self.points = self.points.saturating_add(add);
        if self.points >= self.goal {
            self.won = true;
        }
        let hash = fnv_digest(&format!("score|{id}|{goal}|{}", self.points));
        let schema_tokens = estimate_tokens(&json!({"id": id, "goal": goal, "add": add}));
        Ok(json!({
            "ok": true,
            "score_hash": hash,
            "id": id,
            "goal": goal,
            "add": add,
            "points": self.points,
            "won": self.won,
            "technique": "score_latch",
            "not": "score_manager_event_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}





