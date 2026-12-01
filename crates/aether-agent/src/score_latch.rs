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

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "s1", "goal": 10, "add": 1})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("score_mgr", "Assets/Scripts/Score.cs"),
            ("event", "Assets/Scripts/Score.cs"),
            ("hud", "Assets/UI/Score.prefab"),
            ("win", "Assets/Scripts/ScoreWin.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("score", "/Game/BP/Score"),
            ("widget", "/Game/UI/Score"),
            ("event", "/Game/BP/Score"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
            ("log", "/Game/Saved/s.log"),
        ]),
        loop_tokens(&[
            ("resource", "crates/game/src/score.rs"),
            ("ui", "crates/game/src/score.rs"),
            ("win", "crates/game/src/score.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("score", "res://score.gd"),
            ("label", "res://ui/score.tscn"),
            ("win", "res://score_win.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_reaches_goal() {
        let mut latch = ScoreLatch::default();
        let first = latch.seal("s1", 2, 1).unwrap();
        assert_eq!(first["won"], false);
        assert_eq!(first["steps"], 1);
        let second = latch.seal("s1", 2, 1).unwrap();
        assert_eq!(second["points"], 2);
        assert_eq!(second["won"], true);
        assert!(latch.seal("", 2, 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 8.0);
        assert_eq!((u, ue, b, g), (75.0, 78.0, 59.0, 53.0));
        assert!(g / aether >= 2.0);
    }
}
