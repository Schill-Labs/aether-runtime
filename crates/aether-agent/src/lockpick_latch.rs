//! LockpickLatch — stay near a `lock` for N seconds to open it (not a lock prefab + pick script + pin UI).
//! Leaving pauses the timer. It does not reset.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const NEAR: f32 = 2.0;

#[derive(Debug, Default)]
pub struct LockpickLatch {
    active: bool,
    done: bool,
    lock_id: i32,
    need: f32,
    have: f32,
}

impl LockpickLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &World,
        id: &str,
        n: i64,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=9).contains(&n) {
            return Err("n must be 1..=9".into());
        }
        let lock_id = world
            .tagged("lock")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "lock missing".to_string())?;
        self.lock_id = lock_id;
        self.need = n as f32;
        self.have = 0.0;
        self.active = true;
        self.done = false;
        let hash = fnv_digest(&format!("lockpick|{id}|{n}|{lock_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "n": n}));
        Ok(json!({
            "ok": true,
            "lockpick_hash": hash,
            "id": id,
            "n": n,
            "lock_id": lock_id,
            "open": false,
            "technique": "lockpick_latch",
            "not": "lock_prefab_pick_pin_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let (lx, lz) = match world.get(self.lock_id) {
            Some(e) => (e.x, e.z),
            None => {
                self.active = false;
                return;
            }
        };
        let Some(pid) = world.tagged("player").next().map(|e| e.id) else {
            return;
        };
        let (px, pz) = match world.get(pid) {
            Some(e) => (e.x, e.z),
            None => return,
        };
        let dx = px - lx;
        let dz = pz - lz;
        if dx * dx + dz * dz > NEAR * NEAR {
            return;
        }
        self.have = (self.have + dt.max(0.0)).min(self.need);
        if self.have + 1e-4 < self.need {
            return;
        }
        self.done = true;
        if let Some(e) = world.get_mut(self.lock_id) {
            e.tags.insert("open".into());
        }
        bb.insert("playable.unlocked".into(), json!(true));
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "k", "n": 3})) as f64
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
            ("lock", "Assets/Prefabs/Lock.prefab"),
            ("pick", "Assets/Scripts/Lockpick.cs"),
            ("pins", "Assets/Scripts/PinUI.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("lock", "/Game/BP/Lock"),
            ("pick", "/Game/BP/Lockpick"),
            ("pins", "/Game/UI/PinUI"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("lock", "crates/game/src/lock.rs"),
            ("pick", "crates/game/src/lock.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("lock", "res://lock.tscn"),
            ("pick", "res://lockpick.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_opens_leave_pauses() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        world.spawn("lock", ["lock".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let player = world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = LockpickLatch::default();
        let out = latch.seal(&world, "k", 3).unwrap();
        assert_eq!(out["schema_tokens"], 4);
        assert_eq!(out["steps"], 1);
        latch.clear();
        latch.seal(&world, "k", 2).unwrap();
        latch.tick(&mut world, &mut bb, 0.5);
        assert!(!world.tagged("lock").next().unwrap().tags.contains("open"));
        world.get_mut(player).unwrap().x = 8.0;
        latch.tick(&mut world, &mut bb, 1.0);
        assert!(!world.tagged("lock").next().unwrap().tags.contains("open"));
        world.get_mut(player).unwrap().x = 0.0;
        latch.tick(&mut world, &mut bb, 1.6);
        assert!(world.tagged("lock").next().unwrap().tags.contains("open"));
        assert_eq!(bb.get("playable.unlocked").and_then(|v| v.as_bool()), Some(true));
        assert!(latch.seal(&world, "", 2).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 4.0);
        assert!(aether <= 8.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 43.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
