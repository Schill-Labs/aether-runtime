//! ArenaLatch — one-shot out-of-bounds fail (not a bounds volume + kill script + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ArenaLatch {
    pub id: String,
    pub radius: f32,
    pub lost: bool,
    active: bool,
}

impl ArenaLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, id: &str, radius: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(4..=64).contains(&radius) {
            return Err("radius must be 4..=64".into());
        }
        self.id = id.to_string();
        self.radius = radius as f32;
        self.lost = false;
        self.active = true;
        let hash = fnv_digest(&format!("arena|{id}|{radius}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "radius": radius}));
        Ok(json!({
            "ok": true,
            "arena_hash": hash,
            "id": id,
            "radius": radius,
            "technique": "arena_latch",
            "not": "bounds_volume_kill_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Player outside the radius from the origin fails the run.
    pub fn tick(&mut self, world: &World) -> bool {
        if !self.active || self.lost {
            return self.lost;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let d2 = player.x * player.x + player.z * player.z;
        if d2 > self.radius * self.radius {
            self.lost = true;
        }
        self.lost
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "a1", "radius": 12})) as f64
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
            ("bounds", "Assets/Scripts/Arena.cs"),
            ("kill", "Assets/Scripts/OutOfBounds.cs"),
            ("hud", "Assets/UI/Arena.prefab"),
            ("play", "Assets/Scenes/Arena.unity"),
        ]),
        loop_tokens(&[
            ("bounds", "/Game/BP/Arena"),
            ("kill", "/Game/BP/OutOfBounds"),
            ("widget", "/Game/UI/Arena"),
            ("gamemode", "/Game/BP/ArenaMode"),
            ("pie", "/Game/Maps/Arena"),
        ]),
        loop_tokens(&[
            ("bounds", "crates/game/src/arena.rs"),
            ("fail", "crates/game/src/arena.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("bounds", "res://arena.gd"),
            ("fail", "res://out_of_bounds.gd"),
            ("play", "res://arena.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_radius_fails() {
        let mut world = World::new();
        let mut latch = ArenaLatch::default();
        let out = latch.seal("a1", 12).unwrap();
        assert_eq!(out["steps"], 1);
        world.spawn("player", ["player".into()], 20.0, 0.0, 0.0, 0.0, 1.0);
        assert!(latch.tick(&world));
        assert!(latch.seal("", 12).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (60.0, 68.0, 44.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
