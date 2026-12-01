//! HoldLatch — stay inside a radius to win (not a zone prefab + timer script + HUD).
//! Leaving the disk resets the timer. Tokens = ceil(JSON chars / 4).
//! Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct HoldLatch {
    pub r: f32,
    pub need: f32,
    pub acc: f32,
    pub won: bool,
    active: bool,
}

impl HoldLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, r: u32, secs: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=32).contains(&r) {
            return Err("r must be 1..=32".into());
        }
        if !(1..=30).contains(&secs) {
            return Err("secs must be 1..=30".into());
        }
        self.r = r as f32;
        self.need = secs as f32;
        self.acc = 0.0;
        self.won = false;
        self.active = true;
        let hash = fnv_digest(&format!("hold|{id}|{r}|{secs}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "r": r, "secs": secs}));
        Ok(json!({
            "ok": true,
            "hold_hash": hash,
            "id": id,
            "r": r,
            "secs": secs,
            "technique": "hold_latch",
            "not": "zone_prefab_timer_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Accumulate time only while the player is inside the disk around the origin.
    pub fn tick(&mut self, world: &World, dt: f32) -> bool {
        if !self.active || self.won {
            return self.won;
        }
        let inside = world.tagged("player").next().is_some_and(|p| {
            let d2 = p.x * p.x + p.z * p.z;
            d2 <= self.r * self.r
        });
        if inside {
            self.acc += dt.max(0.0);
            if self.acc >= self.need {
                self.won = true;
            }
        } else {
            self.acc = 0.0;
        }
        self.won
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "h1", "r": 4, "secs": 2})) as f64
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
            ("zone", "Assets/Prefabs/HoldZone.prefab"),
            ("script", "Assets/Scripts/StayInZone.cs"),
            ("timer", "Assets/Scripts/HoldTimer.cs"),
            ("hud", "Assets/UI/Hold.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("zone", "/Game/BP/HoldZone"),
            ("script", "/Game/BP/StayInZone"),
            ("timer", "/Game/BP/HoldTimer"),
            ("widget", "/Game/UI/Hold"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("zone", "crates/game/src/hold.rs"),
            ("timer", "crates/game/src/hold.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("zone", "res://hold_zone.tscn"),
            ("timer", "res://hold_timer.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stay_inside_wins_leave_resets() {
        let mut world = World::new();
        world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = HoldLatch::default();
        let out = latch.seal("h1", 4, 1).unwrap();
        assert_eq!(out["steps"], 1);
        assert!(!latch.tick(&world, 0.4));
        let pid = world.tagged("player").next().unwrap().id;
        world.get_mut(pid).unwrap().x = 20.0;
        assert!(!latch.tick(&world, 0.4));
        assert_eq!(latch.acc, 0.0);
        world.get_mut(pid).unwrap().x = 0.0;
        assert!(!latch.tick(&world, 0.6));
        assert!(latch.tick(&world, 0.5));
        assert!(latch.seal("", 4, 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 7.0);
        assert_eq!((u, ue, b, g), (79.0, 80.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
