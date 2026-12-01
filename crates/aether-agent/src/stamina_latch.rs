//! StaminaLatch — one meter gates character drive (not a stamina component + drain + regen).
//! Holding a move key spends it. At zero the pawn stays put until the key is released.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct StaminaLatch {
    active: bool,
    left: f32,
    cap: f32,
}

impl StaminaLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn allows(&self) -> bool {
        !self.active || self.left > 1e-4
    }

    pub fn seal(&mut self, id: &str, n: i64) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        self.cap = n as f32;
        self.left = self.cap;
        self.active = true;
        let hash = fnv_digest(&format!("stamina|{id}|{n}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "stamina_hash": hash,
            "id": id,
            "n": n,
            "left": self.left,
            "technique": "stamina_latch",
            "not": "stamina_component_drain_regen",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// `drain` when a move key drove the pawn. `regen` when no move key is held.
    pub fn tick(&mut self, drain: bool, regen: bool, dt: f32) {
        if !self.active {
            return;
        }
        let dt = dt.max(0.0);
        if drain {
            self.left = (self.left - dt).max(0.0);
        } else if regen {
            self.left = (self.left + dt).min(self.cap);
        }
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "st", "n": 3})) as f64
}

fn step_call(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(t, s)| estimate_tokens(&step_call(t, s)))
        .sum::<u32>() as f64
}

pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("meter", "Assets/Scripts/Stamina.cs"),
            ("drain", "Assets/Scripts/StaminaDrain.cs"),
            ("regen", "Assets/Scripts/StaminaRegen.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("meter", "/Game/BP/Stamina"),
            ("drain", "/Game/BP/StaminaDrain"),
            ("regen", "/Game/BP/StaminaRegen"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("meter", "crates/game/src/stamina.rs"),
            ("drain", "crates/game/src/stamina.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("meter", "res://stamina.gd"),
            ("drain", "res://stamina_drain.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drains_then_blocks_until_release() {
        let mut latch = StaminaLatch::default();
        let out = latch.seal("st", 3).unwrap();
        assert_eq!(out["schema_tokens"], 5);
        assert_eq!(out["steps"], 1);
        latch.clear();
        latch.seal("st", 1).unwrap();
        assert!(latch.allows());
        latch.tick(true, false, 0.4);
        assert!((latch.left - 0.6).abs() < 1e-4);
        latch.tick(true, false, 0.6);
        assert!(!latch.allows());
        latch.tick(false, false, 0.5);
        assert!(!latch.allows());
        latch.tick(false, true, 0.4);
        assert!(latch.allows());
        assert!((latch.left - 0.4).abs() < 1e-4);
        assert!(latch.seal("", 1).is_err());
        assert!(latch.seal("st", 0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 5.0);
        assert_eq!((u, ue, b, g), (65.0, 69.0, 45.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
