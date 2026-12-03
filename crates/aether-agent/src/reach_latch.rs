//! ReachLatch — one-shot reach-the-point win (not a goal prefab + trigger + objective HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! Invent-native rename of draft #335 so AAA MarkLatch (enemy tag) stays.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct ReachLatch {
    pub id: String,
    pub x: f32,
    pub z: f32,
    pub r: f32,
    pub won: bool,
    active: bool,
}

impl ReachLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, x: i32, z: i32, r: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(-64..=64).contains(&x) || !(-64..=64).contains(&z) {
            return Err("x and z must be -64..=64".into());
        }
        if !(1..=16).contains(&r) {
            return Err("r must be 1..=16".into());
        }
        world.spawn("reach", ["reach".into()], x as f32, 0.0, z as f32, 0.0, 1.0);
        self.id = id.to_string();
        self.x = x as f32;
        self.z = z as f32;
        self.r = r as f32;
        self.won = false;
        self.active = true;
        let hash = fnv_digest(&format!("reach|{id}|{x}|{z}|{r}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "x": x, "z": z, "r": r}));
        Ok(json!({
            "ok": true,
            "reach_hash": hash,
            "id": id,
            "x": x,
            "z": z,
            "r": r,
            "technique": "reach_latch",
            "not": "goal_prefab_trigger_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Player inside the disk around the mark wins.
    #[allow(dead_code)]
    pub fn tick(&mut self, world: &World) -> bool {
        if !self.active || self.won {
            return self.won;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let dx = player.x - self.x;
        let dz = player.z - self.z;
        if dx * dx + dz * dz <= self.r * self.r {
            self.won = true;
        }
        self.won
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "m1", "x": 4, "z": 0, "r": 2})) as f64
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
            ("marker", "Assets/Prefabs/Goal.prefab"),
            ("trigger", "Assets/Scripts/ReachGoal.cs"),
            ("hud", "Assets/UI/Objective.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("marker", "/Game/BP/Goal"),
            ("overlap", "/Game/BP/ReachGoal"),
            ("widget", "/Game/UI/Objective"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("marker", "crates/game/src/goal.rs"),
            ("reach", "crates/game/src/goal.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("marker", "res://goal.tscn"),
            ("reach", "res://reach_goal.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reach_mark_wins() {
        let mut world = World::new();
        let mut latch = ReachLatch::default();
        let out = latch.seal(&mut world, "m1", 4, 0, 2).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], schema_tokens());
        assert!(!latch.tick(&world));
        world.spawn("player", ["player".into()], 4.0, 0.0, 0.0, 0.0, 1.0);
        assert!(latch.tick(&world));
        assert!(latch.seal(&mut world, "", 4, 0, 2).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert!(g / aether >= 2.0, "{g}/{aether} u={u} ue={ue} b={b}");
    }
}
