//! In-process `aether.agent.v1` tool dispatch (native host path).

use crate::hash::world_hash;
use crate::undo::UndoStack;
use crate::world::World;
use crate::{
    ObserveArgs, PlanStep, PROTOCOL, SetTransformArgs, SimPauseArgs, SimStepArgs, SpawnArgs,
    SpawnKind, UndoCheckpointArgs,
};
use serde_json::{json, Value};

fn round3(n: f32) -> f32 {
    (n * 1000.0).round() / 1000.0
}

fn kind_name(k: &SpawnKind) -> &'static str {
    match k {
        SpawnKind::Monolith => "monolith",
        SpawnKind::Crystal => "crystal",
        SpawnKind::Orb => "orb",
        SpawnKind::Tower => "tower",
        SpawnKind::Knot => "knot",
        SpawnKind::Spire => "spire",
        SpawnKind::Arch => "arch",
        SpawnKind::Drone => "drone",
    }
}

/// Native agent runtime: world + clock + undo. Sub-ms in-process dispatch.
#[derive(Debug)]
pub struct ToolRuntime {
    pub world: World,
    pub elapsed: f32,
    pub paused: bool,
    pub fps: f32,
    undo: UndoStack,
    blackboard: std::collections::BTreeMap<String, Value>,
}

impl Default for ToolRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRuntime {
    pub fn new() -> Self {
        Self {
            world: World::new(),
            elapsed: 0.0,
            paused: false,
            fps: 60.0,
            undo: UndoStack::default(),
            blackboard: std::collections::BTreeMap::new(),
        }
    }

    pub fn protocol(&self) -> &'static str {
        PROTOCOL
    }

    /// Dispatch one tool. Returns JSON-shaped result matching TS AgentRuntime.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        match tool {
            "ping" => Ok(json!({
                "ok": true,
                "protocol": PROTOCOL,
                "runtime": "aether-agent-native",
                "entities": self.world.size(),
            })),
            "observe" => {
                let a: ObserveArgs = serde_json::from_value(args).unwrap_or(ObserveArgs {
                    tag: None,
                    limit: 16,
                    compact: false,
                });
                let limit = a.limit.clamp(1, 64) as usize;
                let compact = a.compact;
                let objects: Vec<Value> = if let Some(ref tag) = a.tag {
                    self.world
                        .tagged(tag)
                        .take(limit)
                        .map(|e| entity_json(e, compact))
                        .collect()
                } else {
                    self.world
                        .values()
                        .take(limit)
                        .map(|e| entity_json(e, compact))
                        .collect()
                };
                if compact {
                    Ok(json!({
                        "t": round3(self.elapsed),
                        "fps": self.fps,
                        "n": self.world.size(),
                        "scene": self.world.scene,
                        "mood": self.world.mood,
                        "objects": objects,
                    }))
                } else {
                    Ok(json!({
                        "time": round3(self.elapsed),
                        "fps": self.fps,
                        "entities": self.world.size(),
                        "instances": self.world.instances,
                        "scene": self.world.scene,
                        "mood": self.world.mood,
                        "objects": objects,
                    }))
                }
            }
            "spawn" => {
                let a: SpawnArgs = serde_json::from_value(args)
                    .map_err(|e| format!("spawn args: {e}"))?;
                let name = kind_name(&a.kind);
                let mut tags = vec![name.to_string()];
                if let Some(t) = a.tag {
                    tags.push(t);
                }
                let id = self.world.spawn(
                    name,
                    tags,
                    a.x,
                    a.y,
                    a.z,
                    a.yaw,
                    a.scale.clamp(0.1, 8.0),
                );
                Ok(json!({ "id": id, "kind": name }))
            }
            "set_transform" => {
                let a: SetTransformArgs = serde_json::from_value(args)
                    .map_err(|e| format!("set_transform args: {e}"))?;
                let e = self
                    .world
                    .get_mut(a.id)
                    .ok_or_else(|| format!("entity {} not found", a.id))?;
                if let Some(x) = a.x {
                    e.x = x;
                }
                if let Some(y) = a.y {
                    e.y = y;
                }
                if let Some(z) = a.z {
                    e.z = z;
                }
                if let Some(yaw) = a.yaw {
                    e.yaw = yaw;
                }
                if let Some(scale) = a.scale {
                    e.scale = scale.clamp(0.1, 8.0);
                }
                Ok(json!({ "id": a.id, "ok": true }))
            }
            "despawn" => {
                let id = args.get("id").and_then(|v| v.as_i64()).map(|i| i as i32);
                let tag = args
                    .get("tag")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if let Some(id) = id {
                    let ok = self.world.remove(id);
                    if !ok {
                        return Err(format!("entity {id} not found"));
                    }
                    return Ok(json!({ "removed": 1, "id": id }));
                }
                if let Some(tag) = tag {
                    let ids: Vec<i32> = self.world.tagged(&tag).map(|e| e.id).collect();
                    let n = ids.len();
                    for id in ids {
                        self.world.remove(id);
                    }
                    return Ok(json!({ "removed": n, "tag": tag }));
                }
                Err("id or tag required".into())
            }
            "clear" => {
                let all = args
                    .get("all")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let removed = if all {
                    self.world.clear_props()
                } else {
                    self.world.clear_ai()
                };
                Ok(json!({ "cleared": true, "all": all, "removed": removed }))
            }
            "world_hash" => {
                let (hash, entity_count) = world_hash(&self.world);
                Ok(json!({ "hash": hash, "entity_count": entity_count }))
            }
            "undo_checkpoint" => {
                let a: UndoCheckpointArgs =
                    serde_json::from_value(args).unwrap_or(UndoCheckpointArgs {
                        label: "checkpoint".into(),
                    });
                self.undo
                    .push(a.label.clone(), self.world.snapshot(self.elapsed));
                Ok(json!({ "depth": self.undo.depth(), "label": a.label }))
            }
            "undo" => {
                let entry = self.undo.pop().ok_or_else(|| "undo stack empty".to_string())?;
                self.elapsed = self.world.restore(entry.snap);
                Ok(json!({
                    "undone": true,
                    "label": entry.label,
                    "entities": self.world.size(),
                }))
            }
            "undo_status" => {
                let (depth, top) = self.undo.status();
                Ok(json!({ "depth": depth, "top": top }))
            }
            "sim_pause" => {
                let a: SimPauseArgs =
                    serde_json::from_value(args).unwrap_or(SimPauseArgs { paused: true });
                self.paused = a.paused;
                Ok(json!({ "paused": self.paused }))
            }
            "sim_resume" => {
                self.paused = false;
                Ok(json!({ "paused": false }))
            }
            "sim_step" => {
                let a: SimStepArgs =
                    serde_json::from_value(args).unwrap_or(SimStepArgs { seconds: 1.0 / 60.0 });
                let secs = a.seconds.clamp(0.0, 2.0);
                self.elapsed += secs;
                Ok(json!({
                    "elapsed": round3(self.elapsed),
                    "stepped": round3(secs),
                }))
            }
            "bb_set" => {
                let key = args
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "key required".to_string())?
                    .to_string();
                let value = args
                    .get("value")
                    .cloned()
                    .ok_or_else(|| "value required".to_string())?;
                self.blackboard.insert(key.clone(), value);
                Ok(json!({ "ok": true, "key": key }))
            }
            "bb_get" => {
                let key = args
                    .get("key")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "key required".to_string())?;
                match self.blackboard.get(key) {
                    Some(v) => Ok(json!({ "key": key, "value": v })),
                    None => Ok(json!({ "key": key, "value": null })),
                }
            }
            "bb_list" => {
                let keys: Vec<&String> = self.blackboard.keys().collect();
                Ok(json!({ "keys": keys, "n": keys.len() }))
            }
            "run_plan" => {
                // Native path: execute explicit steps only (no NL planner yet).
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let steps: Vec<PlanStep> = args
                    .get("steps")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                if steps.is_empty() {
                    return Ok(json!({
                        "goal": goal,
                        "executed": 0,
                        "note": "no steps — NL plan compile is Track A / P1",
                        "results": [],
                    }));
                }
                let mut results = Vec::new();
                for step in &steps {
                    let r = self.call(&step.tool, step.args.clone())?;
                    results.push(json!({ "tool": step.tool, "ok": true, "result": r }));
                }
                Ok(json!({
                    "goal": goal,
                    "executed": results.len(),
                    "results": results,
                }))
            }
            other => Err(format!("tool not implemented on native path: {other}")),
        }
    }

    /// Batch helper: run plan steps without NL compile.
    pub fn run_steps(&mut self, steps: &[PlanStep]) -> Result<Vec<Value>, String> {
        let mut out = Vec::with_capacity(steps.len());
        for step in steps {
            out.push(self.call(&step.tool, step.args.clone())?);
        }
        Ok(out)
    }
}

fn entity_json(e: &crate::world::Entity, compact: bool) -> Value {
    if compact {
        json!({
            "id": e.id,
            "name": e.name,
            "x": round3(e.x),
            "z": round3(e.z),
        })
    } else {
        json!({
            "id": e.id,
            "name": e.name,
            "tags": e.tags.iter().collect::<Vec<_>>(),
            "position": { "x": round3(e.x), "y": round3(e.y), "z": round3(e.z) },
            "yaw": round3(e.yaw),
            "scale": round3(e.scale),
        })
    }
}
