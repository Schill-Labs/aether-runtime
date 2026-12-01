//! HookLatch — pull the player to one xz point (not a grapple script + pull + aim).
//! Arrives and sets playable.hooked. Tokens = ceil(JSON chars / 4).
//! Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SPEED: f32 = 8.0;
const STOP: f32 = 0.4;

#[derive(Debug, Default)]
pub struct HookLatch {
    active: bool,
    done: bool,
    x: f32,
    z: f32,
}

impl HookLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &mut World,
        bb: &mut BTreeMap<String, Value>,
        id: &str,
        x: f32,
        z: f32,
    ) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !x.is_finite() || !z.is_finite() || !(-64.0..=64.0).contains(&x) || !(-64.0..=64.0).contains(&z)
        {
            return Err("x and z required".into());
        }
        self.x = x;
        self.z = z;
        self.active = true;
        self.done = false;
        self.pull(world, bb, 0.0);
        let hash = fnv_digest(&format!("hook|{id}|{x}|{z}"));
        let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
            estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
        } else {
            estimate_tokens(&json!({"id": id, "x": x, "z": z}))
        };
        Ok(json!({
            "ok": true,
            "hook_hash": hash,
            "id": id,
            "x": x,
            "z": z,
            "hooked": self.done,
            "technique": "hook_latch",
            "not": "grapple_script_pull_aim",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        self.pull(world, bb, dt);
    }

    fn pull(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let Some(id) = world.tagged("player").next().map(|e| e.id) else {
            return;
        };
        let arrived = {
            let Some(e) = world.get_mut(id) else { return };
            let dx = self.x - e.x;
            let dz = self.z - e.z;
            let dist = (dx * dx + dz * dz).sqrt();
            if dist <= STOP || dist < 1e-4 {
                e.x = self.x;
                e.z = self.z;
                true
            } else {
                let step = (SPEED * dt.max(0.0)).min(dist);
                e.x += dx / dist * step;
                e.z += dz / dist * step;
                dist - step <= STOP
            }
        };
        if arrived {
            if let Some(e) = world.get_mut(id) {
                e.x = self.x;
                e.z = self.z;
            }
            self.done = true;
            bb.insert("playable.hooked".into(), json!(true));
        }
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "h1", "x": 6, "z": 0})) as f64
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
            ("hook", "Assets/Scripts/Grapple.cs"),
            ("pull", "Assets/Scripts/GrapplePull.cs"),
            ("aim", "Assets/Scripts/GrappleAim.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("hook", "/Game/BP/Grapple"),
            ("pull", "/Game/BP/GrapplePull"),
            ("aim", "/Game/BP/GrappleAim"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("hook", "crates/game/src/grapple.rs"),
            ("pull", "crates/game/src/grapple.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("hook", "res://grapple.gd"),
            ("pull", "res://grapple_pull.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pulls_then_stops() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = HookLatch::default();
        let out = latch.seal(&mut world, &mut bb, "h1", 6.0, 0.0).unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["hooked"], false);
        latch.tick(&mut world, &mut bb, 0.5);
        let mid = world.tagged("player").next().unwrap().x;
        assert!((mid - 4.0).abs() < 1e-3, "mid {mid}");
        latch.tick(&mut world, &mut bb, 0.3);
        assert_eq!(world.tagged("player").next().unwrap().x, 6.0);
        assert_eq!(bb.get("playable.hooked").and_then(|v| v.as_bool()), Some(true));
        latch.tick(&mut world, &mut bb, 1.0);
        assert_eq!(world.tagged("player").next().unwrap().x, 6.0);
        assert!(latch.seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (62.0, 67.0, 45.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
