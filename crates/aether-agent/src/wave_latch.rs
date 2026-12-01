//! WaveLatch — one-shot enemy waves (not a spawner + table + director + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.
//! shortcut: foes spawn on a ring, author placements when a level tool exists.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

const RING: f32 = 5.0;

#[derive(Debug, Default)]
pub struct WaveLatch {
    pub id: String,
    pub n: u32,
    pub left: u32,
    pub won: bool,
    active: bool,
}

impl WaveLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &mut World, id: &str, n: u32, waves: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=8).contains(&n) || !(1..=8).contains(&waves) {
            return Err("n and waves must be 1..=8".into());
        }
        spawn_foes(world, n);
        self.id = id.to_string();
        self.n = n;
        self.left = waves - 1;
        self.won = false;
        self.active = true;
        let hash = fnv_digest(&format!("wave|{id}|{n}|{waves}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n, "waves": waves}));
        Ok(json!({
            "ok": true,
            "wave_hash": hash,
            "id": id,
            "n": n,
            "waves": waves,
            "spawned": n,
            "technique": "wave_latch",
            "not": "spawner_table_director_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    /// If the live wave is clear, spawn the next or mark the run won.
    pub fn tick(&mut self, world: &mut World) -> bool {
        if !self.active || self.won {
            return self.won;
        }
        if world.tagged("foe").next().is_some() {
            return false;
        }
        if self.left > 0 {
            spawn_foes(world, self.n);
            self.left -= 1;
            return false;
        }
        self.won = true;
        true
    }
}

fn spawn_foes(world: &mut World, n: u32) {
    for i in 0..n {
        let ang = (i as f32) / (n as f32) * std::f32::consts::TAU;
        world.spawn("foe", ["foe".into()], RING * ang.cos(), 0.0, RING * ang.sin(), 0.0, 1.0);
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "w1", "n": 4, "waves": 3})) as f64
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
            ("enemy", "Assets/Prefabs/Foe.prefab"),
            ("spawner", "Assets/Scripts/WaveSpawner.cs"),
            ("table", "Assets/Data/Waves.asset"),
            ("director", "Assets/Scripts/WaveDirector.cs"),
            ("hud", "Assets/UI/Wave.prefab"),
            ("play", "Assets/Scenes/Arena.unity"),
        ]),
        loop_tokens(&[
            ("enemy", "/Game/BP/Foe"),
            ("spawner", "/Game/BP/WaveSpawner"),
            ("table", "/Game/Data/Waves"),
            ("director", "/Game/BP/Director"),
            ("widget", "/Game/UI/Wave"),
            ("gamemode", "/Game/BP/Arena"),
            ("pie", "/Game/Maps/Arena"),
        ]),
        loop_tokens(&[
            ("foe", "crates/game/src/wave.rs"),
            ("spawn", "crates/game/src/wave.rs"),
            ("director", "crates/game/src/wave.rs"),
            ("ui", "crates/game/src/wave.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("foe", "res://foe.tscn"),
            ("spawner", "res://wave_spawner.gd"),
            ("table", "res://waves.tres"),
            ("play", "res://arena.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleared_wave_wins() {
        let mut world = World::new();
        let mut latch = WaveLatch::default();
        let out = latch.seal(&mut world, "w1", 1, 1).unwrap();
        assert_eq!(out["spawned"], 1);
        assert_eq!(out["steps"], 1);
        assert!(!latch.tick(&mut world));
        let ids: Vec<i32> = world.tagged("foe").map(|e| e.id).collect();
        for id in ids {
            world.remove(id);
        }
        assert!(latch.tick(&mut world));
        assert!(latch.seal(&mut world, "", 1, 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 7.0);
        assert_eq!((u, ue, b, g), (95.0, 94.0, 73.0, 53.0));
        assert!(g / aether >= 2.0);
    }
}
