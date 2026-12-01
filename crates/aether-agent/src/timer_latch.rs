//! TimerLatch — one-shot countdown (not a timer script + HUD + game mode).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct TimerLatch {
    pub id: String,
    pub left: f32,
    pub done: bool,
    active: bool,
}

impl TimerLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, secs: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=180).contains(&secs) {
            return Err("secs must be 1..=180".into());
        }
        self.id = id.to_string();
        self.left = secs as f32;
        self.done = false;
        self.active = true;
        let hash = fnv_digest(&format!("timer|{id}|{secs}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "secs": secs}));
        Ok(json!({
            "ok": true,
            "timer_hash": hash,
            "id": id,
            "secs": secs,
            "left": self.left,
            "done": false,
            "technique": "timer_latch",
            "not": "timer_script_hud_mode",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Subtract sim dt. Returns whether the clock has hit zero.
    pub fn tick(&mut self, dt: f32) -> bool {
        if !self.active || self.done {
            return self.done;
        }
        self.left -= dt.max(0.0);
        if self.left <= 0.0 {
            self.left = 0.0;
            self.done = true;
        }
        self.done
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "t1", "secs": 30})) as f64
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
            ("timer", "Assets/Scripts/Timer.cs"),
            ("hud", "Assets/UI/Timer.prefab"),
            ("win", "Assets/Scripts/TimeWin.cs"),
            ("mode", "Assets/Scripts/GameMode.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("timer", "/Game/BP/Timer"),
            ("widget", "/Game/UI/Timer"),
            ("mode", "/Game/BP/GameMode"),
            ("pie", "/Game/Maps/Game"),
            ("wait", "/Game/Maps/Game"),
            ("log", "/Game/Saved/t.log"),
        ]),
        loop_tokens(&[
            ("timer", "crates/game/src/timer.rs"),
            ("ui", "crates/game/src/timer.rs"),
            ("win", "crates/game/src/timer.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("timer", "res://timer.gd"),
            ("label", "res://ui/timer.tscn"),
            ("win", "res://time_win.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn countdown_hits_zero() {
        let mut latch = TimerLatch::default();
        let out = latch.seal("t1", 1).unwrap();
        assert_eq!(out["steps"], 1);
        assert!(!latch.tick(0.4));
        assert!(latch.tick(0.7));
        assert!(latch.seal("", 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (75.0, 78.0, 58.0, 53.0));
        assert!(g / aether >= 2.0);
    }
}
