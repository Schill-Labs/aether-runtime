//! Builtin entity scripts — spin/bob/seek/pulse. `script_batch` binds many ids (agent-native).

use crate::world::World;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const BUILTIN_SCRIPTS: &[&str] = &["spin_y", "bob", "seek_origin", "pulse_scale"];

#[derive(Debug, Default)]
pub struct ScriptSystem {
    attached: BTreeMap<i32, String>,
    bob_base: BTreeMap<i32, f32>,
}

impl ScriptSystem {
    pub fn list(&self) -> Vec<&'static str> {
        BUILTIN_SCRIPTS.to_vec()
    }

    pub fn attach(&mut self, id: i32, name: &str, world: &World) -> Result<Value, String> {
        if world.get(id).is_none() {
            return Err(format!("entity {id} not found"));
        }
        if !BUILTIN_SCRIPTS.contains(&name) {
            return Err(format!("unknown script: {name}"));
        }
        self.attached.insert(id, name.to_string());
        if name == "bob" {
            if let Some(e) = world.get(id) {
                self.bob_base.insert(id, e.y);
            }
        }
        Ok(json!({ "id": id, "script": name }))
    }

    pub fn batch(&mut self, ids: &[i32], name: &str, world: &World) -> Result<Value, String> {
        if !BUILTIN_SCRIPTS.contains(&name) {
            return Err(format!("unknown script: {name}"));
        }
        let mut attached = Vec::new();
        let mut missing = Vec::new();
        for &id in ids {
            if world.get(id).is_none() {
                missing.push(id);
                continue;
            }
            self.attached.insert(id, name.to_string());
            if name == "bob" {
                if let Some(e) = world.get(id) {
                    self.bob_base.insert(id, e.y);
                }
            }
            attached.push(id);
        }
        Ok(json!({
            "script": name,
            "attached": attached,
            "missing": missing,
            "n": attached.len(),
        }))
    }

    pub fn clear(&mut self) {
        self.attached.clear();
        self.bob_base.clear();
    }

    pub fn detach_missing(&mut self, world: &World) {
        self.attached.retain(|id, _| world.get(*id).is_some());
        self.bob_base.retain(|id, _| world.get(*id).is_some());
    }

    pub fn tick(&mut self, dt: f32, time: f32, world: &mut World) {
        let ids: Vec<(i32, String)> = self
            .attached
            .iter()
            .map(|(id, name)| (*id, name.clone()))
            .collect();
        for (id, name) in ids {
            if world.get(id).is_none() {
                self.attached.remove(&id);
                self.bob_base.remove(&id);
                continue;
            }
            match name.as_str() {
                "spin_y" => {
                    if let Some(e) = world.get_mut(id) {
                        e.yaw += dt * 1.2;
                    }
                }
                "bob" => {
                    let base = *self
                        .bob_base
                        .entry(id)
                        .or_insert_with(|| world.get(id).map(|e| e.y).unwrap_or(0.0));
                    if let Some(e) = world.get_mut(id) {
                        e.y = base + (time * 2.0 + id as f32).sin() * 0.25;
                    }
                }
                "seek_origin" => {
                    if let Some(e) = world.get_mut(id) {
                        let k = (dt * 0.4).min(1.0);
                        e.x += (0.0 - e.x) * k;
                        e.z += (0.0 - e.z) * k;
                    }
                }
                "pulse_scale" => {
                    if let Some(e) = world.get_mut(id) {
                        e.scale = 1.0 + (time * 3.0 + id as f32).sin() * 0.1;
                    }
                }
                _ => {}
            }
        }
    }
}
