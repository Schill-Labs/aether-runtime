//! SwitchLatch — one-shot toggle a tagged prop (not a lamp prefab + toggle script + HUD).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};

#[derive(Debug, Default)]
pub struct SwitchLatch {
    on: bool,
}

impl SwitchLatch {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn flip(&mut self, world: &mut World, id: &str, tag: &str) -> Result<Value, String> {
        let id = id.trim();
        let tag = tag.trim().to_ascii_lowercase();
        if id.is_empty() {
            return Err("id required".into());
        }
        if tag.is_empty() || tag.len() > 16 || tag.contains(' ') || tag == "player" {
            return Err("tag required".into());
        }
        let ids: Vec<i32> = world.tagged(&tag).map(|e| e.id).collect();
        if ids.is_empty() {
            return Err("tag missing".into());
        }
        self.on = !self.on;
        let y = if self.on { 3.0 } else { 0.0 };
        for eid in &ids {
            if let Some(e) = world.get_mut(*eid) {
                e.y = y;
            }
        }
        let hash = fnv_digest(&format!("switch|{id}|{tag}|{}", self.on));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "switch_hash": hash,
            "id": id,
            "tag": tag,
            "on": self.on,
            "y": y,
            "flipped": ids.len(),
            "technique": "switch_latch",
            "not": "lamp_prefab_toggle_hud",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "sw", "tag": "lamp"})) as f64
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
            ("prop", "Assets/Prefabs/Lamp.prefab"),
            ("script", "Assets/Scripts/Toggle.cs"),
            ("hud", "Assets/UI/Switch.prefab"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("prop", "/Game/BP/Lamp"),
            ("script", "/Game/BP/Toggle"),
            ("widget", "/Game/UI/Switch"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("prop", "crates/game/src/switch.rs"),
            ("toggle", "crates/game/src/switch.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("prop", "res://lamp.tscn"),
            ("toggle", "res://toggle.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flips_up_then_down() {
        let mut world = World::new();
        world.spawn("lamp", ["lamp".into()], 1.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = SwitchLatch::default();
        let up = latch.flip(&mut world, "sw", "lamp").unwrap();
        assert_eq!(up["on"], true);
        assert_eq!(up["schema_tokens"], 6);
        assert_eq!(world.tagged("lamp").next().unwrap().y, 3.0);
        let down = latch.flip(&mut world, "sw", "lamp").unwrap();
        assert_eq!(down["on"], false);
        assert_eq!(world.tagged("lamp").next().unwrap().y, 0.0);
        assert!(latch.flip(&mut world, "", "lamp").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (62.0, 64.0, 44.0, 39.0));
        assert!(g / aether >= 2.0);
    }
}
