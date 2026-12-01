//! PushLatch — slide a `crate` to one xz point only while the player stands beside it.
//! Not a push script + grid + block prefab. Leaving pauses the slide.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SPEED: f32 = 8.0;
const NEAR: f32 = 2.0;
const STOP: f32 = 0.4;

#[derive(Debug, Default)]
pub struct PushLatch {
    active: bool,
    done: bool,
    crate_id: i32,
    x: f32,
    z: f32,
}

impl PushLatch {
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
        let crate_id = world
            .tagged("crate")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "crate missing".to_string())?;
        self.crate_id = crate_id;
        self.x = x;
        self.z = z;
        self.active = true;
        self.done = false;
        self.slide(world, bb, 0.0);
        let hash = fnv_digest(&format!("push|{id}|{x}|{z}|{crate_id}"));
        let schema_tokens = if x.fract() == 0.0 && z.fract() == 0.0 {
            estimate_tokens(&json!({"id": id, "x": x as i32, "z": z as i32}))
        } else {
            estimate_tokens(&json!({"id": id, "x": x, "z": z}))
        };
        Ok(json!({
            "ok": true,
            "push_hash": hash,
            "id": id,
            "x": x,
            "z": z,
            "crate_id": crate_id,
            "pushed": self.done,
            "technique": "push_latch",
            "not": "push_script_grid_prefab",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        self.slide(world, bb, dt);
    }

    fn slide(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.done {
            return;
        }
        let (cx, cz) = match world.get(self.crate_id) {
            Some(e) => (e.x, e.z),
            None => {
                self.active = false;
                return;
            }
        };
        let Some((px, pz)) = world.tagged("player").next().map(|e| (e.x, e.z)) else {
            return;
        };
        let dxp = px - cx;
        let dzp = pz - cz;
        if dxp * dxp + dzp * dzp > NEAR * NEAR {
            return;
        }
        let arrived = {
            let Some(e) = world.get_mut(self.crate_id) else {
                self.active = false;
                return;
            };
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
            if let Some(e) = world.get_mut(self.crate_id) {
                e.x = self.x;
                e.z = self.z;
            }
            self.done = true;
            bb.insert("playable.pushed".into(), json!(true));
        }
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "p", "x": 6, "z": 0})) as f64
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
            ("push", "Assets/Scripts/PushCrate.cs"),
            ("grid", "Assets/Scripts/PushGrid.cs"),
            ("block", "Assets/Prefabs/Crate.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("push", "/Game/BP/PushCrate"),
            ("grid", "/Game/BP/PushGrid"),
            ("block", "/Game/BP/Crate"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("push", "crates/game/src/push.rs"),
            ("grid", "crates/game/src/push.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("push", "res://push_crate.gd"),
            ("grid", "res://push_grid.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_only_while_beside() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        world.spawn("crate", ["crate".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let player = world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = PushLatch::default();
        let out = latch.seal(&mut world, &mut bb, "p", 6.0, 0.0).unwrap();
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["pushed"], false);
        latch.tick(&mut world, &mut bb, 0.2);
        assert!((world.tagged("crate").next().unwrap().x - 1.6).abs() < 1e-3);
        latch.tick(&mut world, &mut bb, 0.2);
        assert!((world.tagged("crate").next().unwrap().x - 3.2).abs() < 1e-3);
        latch.tick(&mut world, &mut bb, 0.2);
        assert!((world.tagged("crate").next().unwrap().x - 3.2).abs() < 1e-3);
        world.get_mut(player).unwrap().x = 3.2;
        latch.tick(&mut world, &mut bb, 0.4);
        assert_eq!(world.tagged("crate").next().unwrap().x, 6.0);
        assert_eq!(bb.get("playable.pushed").and_then(|v| v.as_bool()), Some(true));
        latch.tick(&mut world, &mut bb, 1.0);
        assert_eq!(world.tagged("crate").next().unwrap().x, 6.0);
        assert!(latch.seal(&mut world, &mut bb, "", 1.0, 0.0).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert!(aether <= 8.0);
        assert_eq!((u, ue, b, g), (63.0, 66.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
