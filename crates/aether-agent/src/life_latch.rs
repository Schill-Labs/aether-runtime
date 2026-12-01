//! LifeLatch — one-shot health + hazard fail (not a health component + volume + UI loop).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! shortcut: one HP per overlapping sim_step, add i-frames when combat is a system.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

const HAZARD_X: f32 = 6.0;
const RADIUS: f32 = 1.5;

#[derive(Debug, Default)]
pub struct LifeLatch {
    pub id: String,
    pub hurt: String,
    pub hp: i32,
    pub max_hp: i32,
    pub lost: bool,
}

impl LifeLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, hp: i32, hurt: &str) -> Result<Value, String> {
        let id = id.trim();
        let hurt = hurt.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if hurt.is_empty() || hurt.len() > 16 || hurt.contains(' ') {
            return Err("hurt tag required".into());
        }
        if !(1..=20).contains(&hp) {
            return Err("hp must be 1..=20".into());
        }
        let spawned = if world.tagged(&hurt).next().is_none() {
            world.spawn(hurt.clone(), [hurt.clone()], HAZARD_X, 0.0, 0.0, 0.0, 1.0);
            1
        } else {
            0
        };
        self.id = id.to_string();
        self.hurt = hurt.clone();
        self.hp = hp;
        self.max_hp = hp;
        self.lost = false;
        let hash = fnv_digest(&format!("life|{id}|{hp}|{hurt}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "hp": hp, "hurt": hurt}));
        Ok(json!({
            "ok": true,
            "life_hash": hash,
            "id": id,
            "hp": hp,
            "hurt": hurt,
            "spawned": spawned,
            "technique": "life_latch",
            "not": "health_component_damage_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// Hazard overlap this step. Returns whether the player has failed.
    pub fn tick(&mut self, world: &World) -> bool {
        if self.max_hp == 0 || self.lost {
            return self.lost;
        }
        let Some(player) = world.tagged("player").next() else {
            return false;
        };
        let (px, py, pz) = (player.x, player.y, player.z);
        let r2 = RADIUS * RADIUS;
        let hit = world.tagged(&self.hurt).any(|e| {
            let dx = e.x - px;
            let dy = e.y - py;
            let dz = e.z - pz;
            dx * dx + dy * dy + dz * dz <= r2
        });
        if hit {
            self.hp -= 1;
            if self.hp <= 0 {
                self.hp = 0;
                self.lost = true;
            }
        }
        self.lost
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "p1", "hp": 3, "hurt": "hazard"})) as f64
}

fn step(tool: &str, scene: &str) -> Value {
    json!({"tool": tool, "args": {"scene": scene}})
}

fn loop_tokens(steps: &[(&str, &str)]) -> f64 {
    steps
        .iter()
        .map(|(t, s)| estimate_tokens(&step(t, s)))
        .sum::<u32>() as f64
}

/// Unity / Unreal / Bevy / Godot health+fail loops (literature/est).
pub fn literature_token_baselines() -> (f64, f64, f64, f64) {
    (
        loop_tokens(&[
            ("health", "Assets/Scripts/Health.cs"),
            ("damage_volume", "Assets/Hazards/Pit.prefab"),
            ("hud_hp", "Assets/UI/Health.prefab"),
            ("death", "Assets/Scripts/Death.cs"),
            ("respawn", "Assets/Scripts/Respawn.cs"),
            ("play", "Assets/Scenes/Arena.unity"),
        ]),
        loop_tokens(&[
            ("health", "/Game/Blueprints/Health"),
            ("damage", "/Game/Hazards/Pit"),
            ("widget", "/Game/UI/Health"),
            ("death", "/Game/Blueprints/Death"),
            ("respawn", "/Game/Blueprints/Respawn"),
            ("gamemode", "/Game/Blueprints/Arena"),
            ("pie", "/Game/Maps/Arena"),
        ]),
        loop_tokens(&[
            ("health", "crates/game/src/life.rs"),
            ("hurt", "crates/game/src/life.rs"),
            ("ui", "crates/game/src/life.rs"),
            ("death", "crates/game/src/life.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("health", "res://player/health.gd"),
            ("hurt", "res://hazards/pit.tscn"),
            ("hud", "res://ui/health.tscn"),
            ("death", "res://player/death.gd"),
            ("play", "res://arena.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hazard_overlap_fails() {
        let mut world = World::new();
        let mut latch = LifeLatch::default();
        let out = latch.seal(&mut world, "p1", 1, "hazard").unwrap();
        assert_eq!(out["schema_tokens"], 9);
        assert_eq!(out["spawned"], 1);
        assert_eq!(out["steps"], 1);
        world.spawn("player", ["player".into()], HAZARD_X, 0.0, 0.0, 0.0, 1.0);
        assert!(latch.tick(&world));
        assert_eq!(latch.hp, 0);
        assert!(latch.seal(&mut world, "", 1, "hazard").is_err());
        assert!(latch.seal(&mut world, "p1", 0, "hazard").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 9.0);
        assert_eq!((u, ue, b, g), (95.0, 102.0, 72.0, 72.0));
        assert!(b / aether >= 2.0);
    }
}
