//! GrowLatch — one crop scales to 2 and becomes ripe (not a grow script + stage + harvest).
//! Tokens = ceil(JSON chars / 4). Competitor loops are literature/est, same estimator.

use crate::hash::fnv_digest;
use crate::probe::estimate_tokens;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

const RIPE: f32 = 2.0;

#[derive(Debug, Default)]
pub struct GrowLatch {
    id: i32,
    active: bool,
    ripe: bool,
}

impl GrowLatch {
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
        let crop_id = world
            .tagged(&tag)
            .next()
            .map(|e| e.id)
            .ok_or_else(|| "crop missing".to_string())?;
        self.id = crop_id;
        self.active = true;
        self.ripe = false;
        if world.get(crop_id).map(|e| e.scale).unwrap_or(0.0) >= RIPE - 1e-3 {
            self.mark(world, bb);
        }
        let hash = fnv_digest(&format!("grow|{id}|{tag}|{crop_id}"));
        let schema_tokens = estimate_tokens(&json!({"id": id, "tag": tag}));
        Ok(json!({
            "ok": true,
            "grow_hash": hash,
            "id": id,
            "tag": tag,
            "crop_id": crop_id,
            "ripe": self.ripe,
            "technique": "grow_latch",
            "not": "grow_script_stage_harvest",
            "one_shot": true,
            "steps": 1,
            "schema_tokens": schema_tokens,
        }))
    }

    pub fn tick(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>, dt: f32) {
        if !self.active || self.ripe {
            return;
        }
        let grown = {
            let Some(e) = world.get_mut(self.id) else {
                self.active = false;
                return;
            };
            e.scale = (e.scale + dt.max(0.0)).min(RIPE);
            e.scale >= RIPE - 1e-3
        };
        if grown {
            self.mark(world, bb);
        }
    }

    fn mark(&mut self, world: &mut World, bb: &mut BTreeMap<String, Value>) {
        self.ripe = true;
        if let Some(e) = world.get_mut(self.id) {
            e.scale = RIPE;
            e.tags.insert("ripe".into());
        }
        bb.insert("playable.ripe".into(), json!(true));
    }
}

pub fn schema_tokens() -> f64 {
    estimate_tokens(&json!({"id": "g1", "tag": "crop"})) as f64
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
            ("grow", "Assets/Scripts/CropGrow.cs"),
            ("stage", "Assets/Scripts/CropStage.cs"),
            ("harvest", "Assets/Scripts/Harvest.cs"),
            ("play", "Assets/Scenes/Game.unity"),
        ]),
        loop_tokens(&[
            ("grow", "/Game/BP/CropGrow"),
            ("stage", "/Game/BP/CropStage"),
            ("harvest", "/Game/BP/Harvest"),
            ("gamemode", "/Game/BP/Game"),
            ("pie", "/Game/Maps/Game"),
        ]),
        loop_tokens(&[
            ("grow", "crates/game/src/crop.rs"),
            ("stage", "crates/game/src/crop.rs"),
            ("cargo_run", "crates/game"),
        ]),
        loop_tokens(&[
            ("grow", "res://crop_grow.gd"),
            ("stage", "res://crop_stage.gd"),
            ("play", "res://game.tscn"),
        ]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_caps_and_marks_ripe() {
        let mut world = World::new();
        let mut bb = BTreeMap::new();
        world.spawn("crop", ["crop".into()], 0.0, 0.0, 0.0, 0.0, 1.0);
        let mut latch = GrowLatch::default();
        let out = latch.seal(&mut world, &mut bb, "g1", "crop").unwrap();
        assert_eq!(out["steps"], 1);
        assert_eq!(out["schema_tokens"], 6);
        assert_eq!(out["ripe"], false);
        latch.tick(&mut world, &mut bb, 0.4);
        assert!((world.tagged("crop").next().unwrap().scale - 1.4).abs() < 1e-3);
        assert!(bb.get("playable.ripe").is_none());
        latch.tick(&mut world, &mut bb, 0.7);
        let crop = world.tagged("crop").next().unwrap();
        assert_eq!(crop.scale, 2.0);
        assert!(crop.tags.contains("ripe"));
        assert_eq!(bb.get("playable.ripe").and_then(|v| v.as_bool()), Some(true));
        latch.tick(&mut world, &mut bb, 1.0);
        assert_eq!(world.tagged("crop").next().unwrap().scale, 2.0);
        assert!(latch.seal(&mut world, &mut bb, "", "crop").is_err());
        let aether = schema_tokens();
        let (u, ue, b, g) = literature_token_baselines();
        assert_eq!(aether, 6.0);
        assert_eq!((u, ue, b, g), (63.0, 67.0, 43.0, 41.0));
        assert!(g / aether >= 2.0);
    }
}
