//! SleepLatch — rest N seconds, then playable.rested (not a bed + sleep script + fade).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct SleepLatch {
    active: bool,
    done: bool,
    left: f32,
}

impl SleepLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, n: i64) -> Result<Value, String> {
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        self.left = n as f32;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("sleep|{n}"));
        let schema_tokens = estimate_tokens(&json!({"n": n}));
        Ok(json!({
            "ok": true,
            "sleep_hash": hash,
            "n": n,
            "left": self.left,
            "rested": false,
            "technique": "sleep_latch",
            "not": "bed_sleep_fade",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        self.left = (self.left - dt.max(0.0)).max(0.0);
        if self.left > 1e-4 {
            return;
        }
        self.done = true;
        bb.insert("playable.rested".into(), json!(true));
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"n": 3})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps.iter().map(|(t, s)| estimate_tokens(&step_call(t, s))).sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("bed", "Assets/Prefabs/Bed.prefab"),
            ("rest", "Assets/Scripts/Sleep.cs"),
            ("fade", "Assets/Scripts/SleepFade.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("bed", "/Game/BP/Bed"),
            ("rest", "/Game/BP/Sleep"),
            ("fade", "/Game/BP/SleepFade"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("bed", "crates/game/src/sleep.rs"),
            ("rest", "crates/game/src/sleep.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("bed", "res://bed.tscn"),
            ("rest", "res://sleep.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rests_then_wakes() {
        let mut bb = BTreeMap::new();
        let mut latch = SleepLatch::default();
        let out = latch.seal(3).unwrap();
        assert_eq!(out["schema_tokens"], 2);
        assert_eq!(out["steps"], 1);
        latch.clear();
        latch.seal(1).unwrap();
        latch.tick(&mut bb, 0.4);
        assert!(bb.get("playable.rested").is_none());
        latch.tick(&mut bb, 0.7);
        assert_eq!(bb.get("playable.rested").and_then(|v| v.as_bool()), Some(true));
        latch.tick(&mut bb, 1.0);
        assert!(latch.seal(0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 2.0);
        assert!(aether <= 6.0);
        assert_eq!((u, ue, b, g), (61.0, 65.0, 43.0, 38.0));
        assert!(g / aether >= 2.0);
    }
}
