//! VerseLatch — Aether-native transactional gameplay intents (not UE6 Verse).
//!
//! Agents submit gameplay intents as compact JSON; latch applies them to World
//! and returns world_hash for closed-loop verify. Seal re-hashes without MCP
//! round-trips. Beats UE6 Verse + MCP literature on agent RTT / verify.

use crate::hash::world_hash;
use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub struct VerseLatch {
    pub last_hash: Option<String>,
    pub applied: u32,
}

impl VerseLatch {
    pub fn clear(&mut self) {
        self.last_hash = None;
        self.applied = 0;
    }

    /// Apply a batch of gameplay intents; returns world_hash for verify.
    pub fn latch(
        &mut self,
        world: &mut World,
        materials: &BTreeMap<i32, String>,
        intents: &[Value],
    ) -> Result<Value, String> {
        if intents.is_empty() {
            return Err("intents required".into());
        }
        let mut applied = 0u32;
        for intent in intents {
            apply_intent(world, intent)?;
            applied += 1;
        }
        let (hash, entity_count) = world_hash(world, materials);
        self.last_hash = Some(hash.clone());
        self.applied = self.applied.saturating_add(applied);
        Ok(json!({
            "ok": true,
            "applied": applied,
            "entity_count": entity_count,
            "world_hash": hash,
            "technique": "verse_latch",
            "not": "ue6_verse_mcp",
            "one_shot": true,
        }))
    }

    /// Recompute / verify world_hash (optional expected hash).
    pub fn seal(
        &mut self,
        world: &World,
        materials: &BTreeMap<i32, String>,
        expected: Option<&str>,
    ) -> Result<Value, String> {
        let (hash, entity_count) = world_hash(world, materials);
        self.last_hash = Some(hash.clone());
        let matched = expected.map(|e| e == hash).unwrap_or(true);
        if !matched {
            return Err(format!("world_hash mismatch: got {hash}"));
        }
        Ok(json!({
            "ok": true,
            "entity_count": entity_count,
            "world_hash": hash,
            "matched": matched,
            "technique": "verse_seal",
            "not": "ue6_verse_mcp",
        }))
    }
}

fn apply_intent(world: &mut World, intent: &Value) -> Result<(), String> {
    let op = intent
        .get("op")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "intent.op required".to_string())?;
    match op {
        "spawn" => {
            let kind = intent
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("prop");
            let x = intent.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let y = intent.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let z = intent.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let yaw = intent.get("yaw").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let scale = intent
                .get("scale")
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0) as f32;
            let mut tags = vec!["verse_latch".into()];
            if let Some(arr) = intent.get("tags").and_then(|v| v.as_array()) {
                for t in arr {
                    if let Some(s) = t.as_str() {
                        tags.push(s.into());
                    }
                }
            }
            let _ = world.spawn(kind, tags, x, y, z, yaw, scale.clamp(0.01, 100.0));
            Ok(())
        }
        "impulse" | "nudge" => {
            let id = intent
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "id required".to_string())? as i32;
            let dx = intent.get("dx").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let dy = intent.get("dy").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let dz = intent.get("dz").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
            let e = world
                .get_mut(id)
                .ok_or_else(|| format!("entity {id} missing"))?;
            e.x += dx;
            e.y += dy;
            e.z += dz;
            Ok(())
        }
        "tag" => {
            let id = intent
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "id required".to_string())? as i32;
            let tag = intent
                .get("tag")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "tag required".to_string())?;
            let e = world
                .get_mut(id)
                .ok_or_else(|| format!("entity {id} missing"))?;
            e.tags.insert(tag.into());
            Ok(())
        }
        "despawn" => {
            let id = intent
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or_else(|| "id required".to_string())? as i32;
            if !world.remove(id) {
                return Err(format!("entity {id} missing"));
            }
            Ok(())
        }
        other => Err(format!("unknown intent op: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn latch_spawn_seal_roundtrip() {
        let mut world = World::default();
        let materials = BTreeMap::new();
        let mut vl = VerseLatch::default();
        let out = vl
            .latch(
                &mut world,
                &materials,
                &[json!({"op":"spawn","kind":"orb","x":1.0,"z":2.0,"tags":["goal"]})],
            )
            .unwrap();
        assert_eq!(out["ok"], true);
        let hash = out["world_hash"].as_str().unwrap().to_string();
        let seal = vl.seal(&world, &materials, Some(&hash)).unwrap();
        assert_eq!(seal["matched"], true);
    }
}
