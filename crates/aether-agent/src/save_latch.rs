//! SaveLatch — one-shot slot save/load (not a save script + load script + UI).
//! First call stores the player spot. The same call later puts the player back.
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SaveLatch {
    slots: [Option<(f32, f32)>; 4],
}

impl SaveLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn apply(&mut self, world: &mut World, id: &str, slot: u32) -> Result<Value, String> {
        let id = id.trim();
        if id.is_empty() {
            return Err("id required".into());
        }
        if !(1..=3).contains(&slot) {
            return Err("slot must be 1..=3".into());
        }
        let idx = slot as usize;
        let (x, z, loaded) = if let Some((x, z)) = self.slots[idx] {
            put_player(world, x, z);
            (x, z, true)
        } else {
            let (x, z) = player_xz(world);
            self.slots[idx] = Some((x, z));
            (x, z, false)
        };
        let hash = fnv_digest(&format!("save|{id}|{slot}|{x}|{z}|{loaded}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "slot": slot}));
        Ok(json!({
            "ok": true,
            "save_hash": hash,
            "id": id,
            "slot": slot,
            "x": x,
            "z": z,
            "loaded": loaded,
            "technique": "save_latch",
            "not": "save_script_load_ui",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

fn player_xz(world: &World) -> (f32, f32) {
    world
        .tagged("player")
        .next()
        .map(|e| (e.x, e.z))
        .unwrap_or((0.0, 0.0))
}

fn put_player(world: &mut World, x: f32, z: f32) {
    let existing = world.tagged("player").next().map(|e| e.id);
    let pid = if let Some(pid) = existing {
        pid
    } else {
        world.spawn("player", ["player".into()], x, 0.0, z, 0.0, 1.0)
    };
    if let Some(e) = world.get_mut(pid) {
        e.x = x;
        e.y = 0.0;
        e.z = z;
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "sv", "slot": 1})) as f64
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
            ("slot", "Assets/Scripts/SaveSlot.cs"),
            ("write", "Assets/Scripts/SaveGame.cs"),
            ("load", "Assets/Scripts/LoadGame.cs"),
            ("ui", "Assets/UI/Save.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("slot", "/Game/BP/SaveSlot"),
            ("write", "/Game/BP/SaveGame"),
            ("load", "/Game/BP/LoadGame"),
            ("widget", "/Game/UI/Save"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("slot", "crates/game/src/save.rs"),
            ("load", "crates/game/src/save.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("slot", "res://save_slot.gd"),
            ("load", "res://load_game.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_then_load_restores() {
        let mut world = World::new();
        world.spawn("player", ["player".into()], 3.0, 0.0, 5.0, 0.0, 1.0);
        let mut latch = SaveLatch::default();
        let saved = latch.apply(&mut world, "sv", 1).unwrap();
        assert_eq!(saved["loaded"], false);
        assert_eq!(saved["schema_tokens"], 5);
        let pid = world.tagged("player").next().unwrap().id;
        world.get_mut(pid).unwrap().x = 9.0;
        world.get_mut(pid).unwrap().z = 9.0;
        let loaded = latch.apply(&mut world, "sv", 1).unwrap();
        assert_eq!(loaded["loaded"], true);
        let p = world.tagged("player").next().unwrap();
        assert_eq!(p.x, 3.0);
        assert_eq!(p.z, 5.0);
        assert!(latch.apply(&mut world, "", 1).is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 5.0);
        assert_eq!((u, ue, b, g), (77.0, 79.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
