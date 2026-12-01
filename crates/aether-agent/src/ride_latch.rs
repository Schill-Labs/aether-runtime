//! RideLatch — mount or dismount in one call (not a mount script + dismount + ride anim).
//! While mounted, sim_step keeps the player on the mount. The next call steps off.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const SEAT: f32 = 1.0;
const STEP_OFF: f32 = 1.5;

#[derive(Debug, Default)]
pub struct RideLatch {
    active: bool,
    latch_id: String,
    mount_id: i32,
}

impl RideLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn seal(
        &mut self,
        world: &mut World,
        bb: &mut BTreeMap<String, Value>,
        id: &str,
        tag: &str,
    ) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
            return Err("tag required".into());
        }
        if self.active && self.latch_id == id {
            self.dismount(world, bb)?;
        } else {
            self.mount(world, bb, id, &tag)?;
        }
        let hash = fnv_digest(&format!("ride|{id}|{tag}|{}", self.mount_id));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "ride_hash": hash,
            "id": id,
            "tag": tag,
            "mount_id": self.mount_id,
            "mounted": self.active,
            "technique": "ride_latch",
            "not": "mount_script_dismount_anim",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World) {
        if !self.active {
            return;
        }
        let Some(mount) = world.get(self.mount_id).map(|e| (e.x, e.y, e.z)) else {
            self.active = false;
            return;
        };
        let Some(pid) = world.tagged("player").next().map(|e| e.id) else {
            return;
        };
        if let Some(p) = world.get_mut(pid) {
            p.x = mount.0;
            p.y = mount.1 + SEAT;
            p.z = mount.2;
        }
    }

    fn mount(
        &mut self,
        world: &mut World,
        bb: &mut BTreeMap<String, Value>,
        id: &str,
        tag: &str,
    ) -> Result<(), String> {
        let mount_id = world
            .tagged(tag)
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "mount missing".to_string())?;
        let seat = world
            .get(mount_id)
            .map(|e| (e.x, e.y, e.z))
            .ok_or_else(|| "mount missing".to_string())?;
        let pid = world
            .tagged("player")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "player missing".to_string())?;
        if pid == mount_id {
            return Err("tag required".into());
        }
        let p = world.get_mut(pid).ok_or_else(|| "player missing".to_string())?;
        p.x = seat.0;
        p.y = seat.1 + SEAT;
        p.z = seat.2;
        self.active = true;
        self.latch_id = id.to_string();
        self.mount_id = mount_id;
        bb.insert("playable.mounted".into(), json!(true));
        Ok(())
    }

    fn dismount(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>) -> Result<(), String> {
        let seat = world
            .get(self.mount_id)
            .map(|e| (e.x, e.y, e.z))
            .ok_or_else(|| "mount missing".to_string())?;
        let pid = world
            .tagged("player")
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "player missing".to_string())?;
        let p = world.get_mut(pid).ok_or_else(|| "player missing".to_string())?;
        p.x = seat.0 + STEP_OFF;
        p.y = seat.1;
        p.z = seat.2;
        self.active = false;
        bb.insert("playable.mounted".into(), json!(false));
        Ok(())
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "r1", "tag": "horse"})) as f64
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
            ("mount", "Assets/Scripts/Mount.cs"),
            ("dismount", "Assets/Scripts/Dismount.cs"),
            ("anim", "Assets/Scripts/RideAnim.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("mount", "/Game/BP/Mount"),
            ("dismount", "/Game/BP/Dismount"),
            ("anim", "/Game/BP/RideAnim"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("mount", "crates/game/src/ride.rs"),
            ("seat", "crates/game/src/ride.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("mount", "res://mount.gd"),
            ("dismount", "res://dismount.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_sticks_then_dismounts() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        let horse = world.spawn("horse", ["horse".into()], 4.0, 0.0, 0.0, 0.0, 1.0);
        world.spawn("player", ["player".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = RideLatch::default();
        let on = latch.seal(&mut world, &mut bb, "r1", "horse").unwrap();
        assert_eq!(on["schema_tokens"], 7);
        assert_eq!(on["mounted"], true);
        assert_eq!(world.tagged("player").next().unwrap().x, 4.0);
        assert_eq!(world.tagged("player").next().unwrap().y, 1.0);
        world.get_mut(horse).unwrap().x = 7.0;
        latch.tick(&mut world);
        assert_eq!(world.tagged("player").next().unwrap().x, 7.0);
        let off = latch.seal(&mut world, &mut bb, "r1", "horse").unwrap();
        assert_eq!(off["mounted"], false);
        assert_eq!(off["schema_tokens"], 7);
        let p = world.tagged("player").next().unwrap();
        assert_eq!(p.x, 8.5);
        assert_eq!(p.y, 0.0);
        latch.tick(&mut world);
        assert_eq!(world.tagged("player").next().unwrap().x, 8.5);
        assert_eq!(bb.get("playable.mounted").and_then(|v| v.as_bool()), Some(false));
        assert!(latch.seal(&mut world, &mut bb, "", "horse").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 7.0);
        assert_eq!((u, ue, b, g), (63.0, 66.0, 43.0, 40.0));
        assert!(g / aether >= 2.0);
    }
}
