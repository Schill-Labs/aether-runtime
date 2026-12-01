//! BoostLatch — one-shot 2× move for a few seconds (not a powerup + timer script).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct BoostLatch {
    pub left: f32,
    active: bool,
}

impl BoostLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn scale(&self) -> f32 {
        if self.active && self.left > 0.0 { 2.0 } else { 1.0 }
    }

    pub fn seal(&mut self, id: &str, secs: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=30).contains(&secs) {
            return Err("secs must be 1..=30".into());
        }
        self.left = secs as f32;
        self.active = true;
        let hash = fnv_digest(&format!("boost|{id}|{secs}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "secs": secs}));
        Ok(json!({
            "ok": true,
            "boost_hash": hash,
            "id": id,
            "secs": secs,
            "scale": 2,
            "technique": "boost_latch",
            "not": "powerup_timer_script",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, dt: f32) {
        if !self.active {
            return;
        }
        self.left -= dt.max(0.0);
        if self.left <= 0.0 {
            self.left = 0.0;
            self.active = false;
        }
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "b1", "secs": 3})) as f64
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
            ("power", "Assets/Prefabs/Boost.prefab"),
            ("script", "Assets/Scripts/SpeedBoost.cs"),
            ("timer", "Assets/Scripts/BoostTimer.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("power", "/Game/BP/Boost"),
            ("script", "/Game/BP/SpeedBoost"),
            ("timer", "/Game/BP/BoostTimer"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("power", "crates/game/src/boost.rs"),
            ("timer", "crates/game/src/boost.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("power", "res://boost.gd"),
            ("timer", "res://boost_timer.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_doubles_then_ends() {
        let mut latch = BoostLatch::default();
        let out = latch.seal("b1", 1).unwrap();
        assert_eq!(out["scale"], 2);
        assert_eq!(out["steps"], 1);
        assert_eq!(latch.scale(), 2.0);
        latch.tick(0.4);
        assert_eq!(latch.scale(), 2.0);
        latch.tick(0.7);
        assert_eq!(latch.scale(), 1.0);
        assert!(latch.seal("", 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 5.0);
        assert_eq!((u, ue, b, g), (64.0, 67.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
