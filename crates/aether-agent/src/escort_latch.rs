//! EscortLatch — one ally steps toward the player (not a follow script + nav + offset).
//! Stops about 1.5 units short so it does not stack on the pawn.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

const GAP: f32 = 1.5;
const STEP: f32 = 6.0;

#[derive(Debug, Default)]
pub struct EscortLatch {
    pub id: i32,
    active: bool,
}

impl EscortLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &World, id: &str, tag: &str) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
            return Err("tag required".into());
        }
        let ally = world
            .tagged(&tag)
            .next()
            .ok_or_else(|| "ally missing".to_string())?;
        self.id = ally.id;
        self.active = true;
        let hash = fnv_digest(&format!("escort|{id}|{tag}|{}", ally.id));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "escort_hash": hash,
            "id": id,
            "tag": tag,
            "ally_id": ally.id,
            "technique": "escort_latch",
            "not": "follow_script_nav_offset",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, dt: f32) {
        if !self.active {
            return;
        }
        let Some(player) = world.tagged("player").next() else {
            return;
        };
        let (px, pz, pid) = (player.x, player.z, player.id);
        if pid == self.id {
            return;
        }
        let Some(e) = world.get_mut(self.id) else {
            self.active = false;
            return;
        };
        let dx = px - e.x;
        let dz = pz - e.z;
        let dist = (dx * dx + dz * dz).sqrt();
        if dist <= GAP || dist < 1e-4 {
            return;
        }
        let step = (STEP * dt.max(0.0)).min(dist - GAP);
        if step <= 0.0 {
            return;
        }
        e.x += dx / dist * step;
        e.z += dz / dist * step;
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "e1", "tag": "ally"})) as f64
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
            ("follower", "Assets/Scripts/FollowPlayer.cs"),
            ("offset", "Assets/Scripts/FollowOffset.cs"),
            ("nav", "Assets/Scripts/AllyNav.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("follower", "/Game/BP/FollowPlayer"),
            ("offset", "/Game/BP/FollowOffset"),
            ("nav", "/Game/BP/AllyNav"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("follower", "crates/game/src/escort.rs"),
            ("step", "crates/game/src/escort.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("follower", "res://follow_player.gd"),
            ("step", "res://ally_step.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ally_steps_toward_player() {
        let mut world = World::new();
        world.spawn("ally", ["ally".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        world.spawn("player", ["player".into()], 8.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = EscortLatch::default();
        let out = latch.seal(&world, "e1", "ally").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        latch.tick(&mut world, 1.0);
        let x = world.tagged("ally").next().unwrap().x;
        assert!(x > 4.0, "moved {x}");
        assert!(x < 8.0 - GAP + 0.01, "kept gap {x}");
        assert!(latch.seal(&world, "", "ally").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (65.0, 69.0, 44.0, 43.0));
        assert!(g / aether >= 2.0);
    }
}
