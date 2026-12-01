//! FishLatch — stay by `water` for N seconds to catch (not a rod + bobber + bite UI).
//! Leaving resets the timer. It does not pause.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NEAR: f32 = 2.0;

#[derive(Debug, Default)]
pub struct FishLatch {
    active: bool,
    done: bool,
    water_id: i32,
    need: f32,
    have: f32,
}

impl FishLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(&mut self, world: &World, id: &str, n: i64) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        let water_id = world
            .tagged("water")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "water missing".to_string())?;
        self.water_id = water_id;
        self.need = n as f32;
        self.have = 0.0;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("fish|{id}|{n}|{water_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "fish_hash": hash,
            "id": id,
            "n": n,
            "water_id": water_id,
            "caught": false,
            "technique": "fish_latch",
            "not": "rod_bobber_bite_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let (wx, wz) = match world.get(self.water_id) {
            Some(e) => (e.x, e.z),
            None => {
                self.active = false;
                return;
            }
        };
        let near = world.tagged("player").next().is_some_and(|p| {
            let dx = p.x - wx;
            let dz = p.z - wz;
            dx * dx + dz * dz <= NEAR * NEAR
        });
        if !near {
            self.have = 0.0;
            return;
        }
        self.have = (self.have + dt.max(0.0)).min(self.need);
        if self.have + 1e-4 < self.need {
            return;
        }
        self.done = true;
        if let Some(e) = world.get_mut(self.water_id) {
            e.tags.insert("caught".into());
        }
        bb.insert("playable.caught".into(), json!(true));
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "f", "n": 3})) as f64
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
            ("rod", "Assets/Prefabs/Rod.prefab"),
            ("bobber", "Assets/Scripts/Bobber.cs"),
            ("bite", "Assets/Scripts/BiteUI.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("rod", "/Game/BP/Rod"),
            ("bobber", "/Game/BP/Bobber"),
            ("bite", "/Game/UI/Bite"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("rod", "crates/game/src/fish.rs"),
            ("bite", "crates/game/src/fish.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("rod", "res://rod.tscn"),
            ("bite", "res://fish.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leave_resets_then_catch() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        world.spawn("water", ["water".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let player = world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = FishLatch::default();
        let out = latch.seal(&world, "f", 3).unwrap();
        assert_eq!(out["schema_tokens"], 4);
        assert_eq!(out["steps"], 1);
        latch.clear();
        latch.seal(&world, "f", 2).unwrap();
        latch.tick(&mut world, &mut bb, 0.5);
        assert!(!world.tagged("water").next().unwrap().tags.contains("caught"));
        world.get_mut(player).unwrap().x = 8.0;
        latch.tick(&mut world, &mut bb, 0.5);
        assert!((latch.have - 0.0).abs() < 1e-4);
        world.get_mut(player).unwrap().x = 0.0;
        latch.tick(&mut world, &mut bb, 0.5);
        assert!(!world.tagged("water").next().unwrap().tags.contains("caught"));
        latch.tick(&mut world, &mut bb, 1.6);
        assert!(world.tagged("water").next().unwrap().tags.contains("caught"));
        assert_eq!(bb.get("playable.caught").and_then(|v| v.as_bool()), Some(true));
        assert!(latch.seal(&world, "", 2).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 4.0);
        assert!(aether <= 8.0);
        assert_eq!((u, ue, b, g), (61.0, 63.0, 43.0, 37.0));
        assert!(g / aether >= 2.0);
    }
}
