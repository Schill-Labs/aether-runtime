//! In-process `aether.agent.v1` tool dispatch (native host path).

use crate::catalog::{
    agent_scorecard, apply_scene, get_scene, list_catalog, list_scene_names, BenchMetrics, MOODS,
};
use crate::compose::compose;
use crate::hash::world_hash;
use crate::plan::plan_goal;
use crate::undo::UndoStack;
use crate::world::World;
use crate::{
    ObserveArgs, PlanStep, PROTOCOL, SetTransformArgs, SimPauseArgs, SimStepArgs, SpawnArgs,
    SpawnKind, UndoCheckpointArgs, NATIVE_DONE,
};
use aether_core::{FlowField, GridNav, NavMesh, NavPoint, PathFollower, SoaStore};
use glam::Vec3;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

const QUALITY_TIERS: &[&str] = &["ultra", "high", "balanced", "fast", "auto"];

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

/// Native agent runtime: world + clock + undo + SoA physics + grid/navmesh. Sub-ms in-process dispatch.
#[derive(Debug)]
pub struct ToolRuntime {
    pub world: World,
    pub elapsed: f32,
    pub paused: bool,
    pub fps: f32,
    undo: UndoStack,
    blackboard: std::collections::BTreeMap<String, Value>,
    last_bench: BenchMetrics,
    physics: SoaStore,
    nav: GridNav,
    navmesh: NavMesh,
    flow: FlowField,
    paths: PathFollower,
    flow_followers: HashSet<i32>,
    flow_speed: f32,
    last_contact_checks: u32,
}

impl Default for ToolRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRuntime {
    pub fn new() -> Self {
        let nav = GridNav::new(64, 1.0);
        let flow = FlowField::new(&nav);
        Self {
            world: World::new(),
            elapsed: 0.0,
            paused: false,
            fps: 60.0,
            undo: UndoStack::default(),
            blackboard: std::collections::BTreeMap::new(),
            last_bench: BenchMetrics::default(),
            physics: SoaStore::new(),
            nav,
            navmesh: NavMesh::new(),
            flow,
            paths: PathFollower::new(),
            flow_followers: HashSet::new(),
            flow_speed: 4.0,
            last_contact_checks: 0,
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
                        "quality": self.world.quality,
                        "accent": self.world.accent,
                        "camera": {
                            "x": round3(self.world.camera.x),
                            "y": round3(self.world.camera.y),
                            "z": round3(self.world.camera.z),
                            "yaw": round3(self.world.camera.yaw),
                            "pitch": round3(self.world.camera.pitch),
                        },
                        "objects": objects,
                    }))
                }
            }
            "compose" => {
                let prompt = args
                    .get("prompt")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if prompt.is_empty() {
                    return Err("prompt required".into());
                }
                let mut accent = self.world.accent.clone();
                let result = compose(&prompt, &mut self.world, &mut accent)?;
                self.world.accent = accent;
                Ok(result)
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
                    self.detach_entity(id);
                    return Ok(json!({ "removed": 1, "id": id }));
                }
                if let Some(tag) = tag {
                    let ids: Vec<i32> = self.world.tagged(&tag).map(|e| e.id).collect();
                    let n = ids.len();
                    for id in ids {
                        self.world.remove(id);
                        self.detach_entity(id);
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
                    let n = self.world.clear_props();
                    self.world.instances = 0; // TS: burstSpawn(0, 1)
                    n
                } else {
                    self.world.clear_ai()
                };
                self.physics.clear();
                self.paths.clear(None);
                self.flow_followers.clear();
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
                let checks = self.tick_sim(secs);
                Ok(json!({
                    "elapsed": round3(self.elapsed),
                    "stepped": round3(secs),
                    "contact_checks": checks,
                    "physics": self.physics.alive_count(),
                    "path_followers": self.paths.active(),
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
            "list_catalog" => Ok(list_catalog(NATIVE_DONE)),
            "list_scenes" => Ok(json!({ "scenes": list_scene_names() })),
            "load_scene" => {
                let name = args
                    .get("name")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "name required".to_string())?;
                let doc = get_scene(name).ok_or_else(|| format!("unknown scene: {name}"))?;
                let n = apply_scene(&mut self.world, doc);
                self.blackboard
                    .insert("scene".into(), json!(doc.name.clone()));
                self.blackboard
                    .insert("entity_count".into(), json!(n));
                Ok(json!({ "loaded": true, "scene": doc.name, "entities": n }))
            }
            "scorecard" => Ok(agent_scorecard(
                self.last_bench,
                NATIVE_DONE.len(),
                false, // native binary path — browser zero-install is Track A
            )),
            "benchmark" => {
                let instances = args
                    .get("instances")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(5000)
                    .clamp(100, 20_000) as u32;

                let mut observe_samples = Vec::with_capacity(50);
                for _ in 0..50 {
                    let t0 = Instant::now();
                    let _ = self.call("observe", json!({ "limit": 16, "compact": true }))?;
                    observe_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }
                let mut ping_samples = Vec::with_capacity(50);
                for _ in 0..50 {
                    let t0 = Instant::now();
                    let _ = self.call("ping", json!({}))?;
                    ping_samples.push(t0.elapsed().as_secs_f64() * 1000.0);
                }

                // Honest: no GPU InstancedField on native — time entity registry fill.
                let t0 = Instant::now();
                self.world.clear_all();
                for i in 0..instances {
                    let a = (i as f32) * 0.01;
                    self.world.spawn(
                        "bench",
                        ["orb".into()],
                        a.sin() * 20.0,
                        0.0,
                        a.cos() * 20.0,
                        0.0,
                        1.0,
                    );
                }
                self.world.instances = instances;
                let fill_ms = round3_f64(t0.elapsed().as_secs_f64() * 1000.0);
                let burst5k = fill_ms * (5000.0 / instances as f64);

                let observe_ms = round3_f64(mean(&observe_samples));
                let ping_ms = round3_f64(mean(&ping_samples));
                self.last_bench = BenchMetrics {
                    observe_ms,
                    ping_ms,
                    burst5k_ms: round3_f64(burst5k),
                };

                let targets = json!({
                    "observe_ms_p50": 0.5,
                    "ping_ms_p50": 0.2,
                    "instanced_fill_5k_ms": 8,
                });
                let obs_p50 = round3_f64(percentile(&observe_samples, 0.5));
                let ping_p50 = round3_f64(percentile(&ping_samples, 0.5));
                Ok(json!({
                    "observe_ms": observe_ms,
                    "observe_ms_p50": obs_p50,
                    "observe_ms_p99": round3_f64(percentile(&observe_samples, 0.99)),
                    "ping_ms": ping_ms,
                    "ping_ms_p50": ping_p50,
                    "ping_ms_p99": round3_f64(percentile(&ping_samples, 0.99)),
                    "instanced_fill": {
                        "count": instances,
                        "drawCalls": 0,
                        "ms": fill_ms,
                        "backend": "entity_registry",
                    },
                    "measured_via": "call",
                    "targets": targets,
                    "beats_targets": {
                        "observe": obs_p50 <= 0.5,
                        "ping": ping_p50 <= 0.2,
                        "instanced_fill": fill_ms
                            <= 8.0 * (instances as f64 / 5000.0),
                    },
                    "scorecard": agent_scorecard(
                        self.last_bench,
                        NATIVE_DONE.len(),
                        false,
                    ),
                    "note": "Full call() latency. Instanced fill is entity spawn (no GPU field on native).",
                }))
            }
            "set_mood" => {
                let name = args
                    .get("mood")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| "mood required".to_string())?;
                if !MOODS.iter().any(|m| *m == name) {
                    return Err(format!("unknown mood: {name}"));
                }
                self.world.mood = name.into();
                Ok(json!({ "mood": name }))
            }
            "set_camera" => {
                let c = &mut self.world.camera;
                if let Some(x) = args.get("x").and_then(|v| v.as_f64()) {
                    c.x = x as f32;
                }
                if let Some(y) = args.get("y").and_then(|v| v.as_f64()) {
                    c.y = y as f32;
                }
                if let Some(z) = args.get("z").and_then(|v| v.as_f64()) {
                    c.z = z as f32;
                }
                if let Some(yaw) = args.get("yaw").and_then(|v| v.as_f64()) {
                    c.yaw = yaw as f32;
                }
                if let Some(pitch) = args.get("pitch").and_then(|v| v.as_f64()) {
                    c.pitch = pitch as f32;
                }
                Ok(json!({
                    "x": round3(c.x),
                    "y": round3(c.y),
                    "z": round3(c.z),
                    "yaw": round3(c.yaw),
                    "pitch": round3(c.pitch),
                }))
            }
            "set_quality" => {
                let tier = args
                    .get("tier")
                    .and_then(|v| v.as_str())
                    .unwrap_or("auto");
                if !QUALITY_TIERS.iter().any(|t| *t == tier) {
                    return Err(format!("unknown tier: {tier}"));
                }
                // auto → balanced base (TS FrameBudget starts high+auto; native stores resolved tier)
                let resolved = if tier == "auto" { "balanced" } else { tier };
                self.world.quality = resolved.into();
                Ok(json!({
                    "tier": resolved,
                    "auto": tier == "auto",
                    "requested": tier,
                }))
            }
            "burst_spawn" => {
                let count = args
                    .get("count")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(2000)
                    .clamp(1, 20_000) as u32;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(18.0)
                    .clamp(2.0, 80.0) as f32;
                let t0 = Instant::now();
                // Honest: no GPU InstancedField — mark instance count; optional clear via count path on clear(all).
                // Time a transform fill loop so ms reflects bulk authoring cost without entity spam.
                let mut scratch = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let a = i as f32 * 0.618_034;
                    let r = radius * (0.2 + (i % 7) as f32 * 0.1);
                    scratch.push((a.cos() * r, 0.0_f32, a.sin() * r));
                }
                let ms = round3_f64(t0.elapsed().as_secs_f64() * 1000.0);
                let n = scratch.len() as u32;
                drop(scratch);
                self.world.instances = n;
                Ok(json!({
                    "count": n,
                    "drawCalls": 0,
                    "ms": ms,
                    "backend": "transform_fill",
                    "note": "No GPU InstancedField on native — instances counter + CPU fill timing.",
                }))
            }
            "optimize" => {
                let fps = self.fps;
                let mut tier = self.world.quality.clone();
                if fps > 0.0 && fps < 40.0 {
                    tier = "fast".into();
                } else if fps > 0.0 && fps < 55.0 {
                    tier = "balanced".into();
                }
                self.world.quality = tier.clone();
                let report = json!({
                    "fps": fps,
                    "tier": tier,
                    "culled_anims": 0,
                    "draws": 0,
                    "entities": self.world.size(),
                    "instances": self.world.instances,
                    "note": "Native: quality from fps only; no anim cull / draw counts.",
                });
                self.blackboard
                    .insert("last_optimize".into(), report.clone());
                Ok(report)
            }
            "enable_physics" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let radius = args
                    .get("radius")
                    .and_then(|v| v.as_f64())
                    .map(|r| r as f32)
                    .unwrap_or(0.55)
                    .clamp(0.1, 5.0);
                if !self.enable_physics(id, radius) {
                    return Err(format!("entity {id} not found"));
                }
                Ok(json!({ "id": id, "physics": true }))
            }
            "impulse" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let x = args.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let y = args.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                let z = args.get("z").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
                if self.world.get(id).is_none() {
                    return Err(format!("entity {id} not found"));
                }
                if self.physics.index_of(id).is_none() {
                    self.enable_physics(id, 0.55);
                }
                if !self.physics.impulse(id, x, y, z) {
                    return Err(format!("entity {id} not found"));
                }
                Ok(json!({ "id": id, "ok": true }))
            }
            "sim_stats" => Ok(json!({
                "physics_backend": "soa_native",
                "worker_physics": false,
                "soa_slots": self.physics.alive_count(),
                "scripts": 0,
                "gtao": false,
                "navmesh_polys": self.navmesh.poly_count(),
                "path_followers": self.paths.active(),
                "flow_followers": self.flow_followers.len(),
                "contact_checks": self.last_contact_checks,
            })),
            "pathfind" => {
                let fx = num_f32(&args, "fx").ok_or_else(|| "fx required".to_string())?;
                let fz = num_f32(&args, "fz").ok_or_else(|| "fz required".to_string())?;
                let tx = num_f32(&args, "tx").ok_or_else(|| "tx required".to_string())?;
                let tz = num_f32(&args, "tz").ok_or_else(|| "tz required".to_string())?;
                let found = self.find_path(fx, fz, tx, tz);
                let Some(path) = found.path else {
                    return Err("no path".into());
                };
                Ok(json!({
                    "path": path_json(&path),
                    "length": path.len(),
                    "via": found.via,
                }))
            }
            "path_follow" => {
                let id = args
                    .get("id")
                    .and_then(|v| v.as_i64())
                    .map(|i| i as i32)
                    .ok_or_else(|| "id required".to_string())?;
                let fx = num_f32(&args, "fx").unwrap_or(0.0);
                let fz = num_f32(&args, "fz").unwrap_or(0.0);
                let tx = num_f32(&args, "tx").unwrap_or(0.0);
                let tz = num_f32(&args, "tz").unwrap_or(0.0);
                let speed = num_f32(&args, "speed").unwrap_or(4.0).clamp(0.1, 40.0);
                let found = self.find_path(fx, fz, tx, tz);
                let Some(path) = found.path else {
                    return Err("path_follow failed".into());
                };
                if self.world.get(id).is_none() {
                    return Err("path_follow failed".into());
                }
                let len = path.len();
                self.paths.follow(id, path, speed);
                self.blackboard.insert(
                    "path_follow".into(),
                    json!({ "id": id, "length": len, "speed": speed }),
                );
                Ok(json!({ "ok": true, "length": len, "waypoints": len }))
            }
            "flow_build" => {
                let x = num_f32(&args, "x").ok_or_else(|| "x required".to_string())?;
                let z = num_f32(&args, "z").ok_or_else(|| "z required".to_string())?;
                let ok = self.flow.build(&self.nav, NavPoint::new(x, z));
                self.blackboard
                    .insert("flow_goal".into(), json!({ "x": x, "z": z, "ok": ok }));
                if !ok {
                    return Err("flow_build failed (blocked goal)".into());
                }
                Ok(json!({ "ok": true, "goal": { "x": x, "z": z } }))
            }
            "flow_follow" => {
                let ids = args
                    .get("ids")
                    .and_then(|v| v.as_array())
                    .ok_or_else(|| "ids required".to_string())?;
                let ids: Vec<i32> = ids
                    .iter()
                    .filter_map(|v| v.as_i64().map(|i| i as i32))
                    .collect();
                if ids.is_empty() {
                    return Err("ids required".into());
                }
                self.flow_speed = num_f32(&args, "speed").unwrap_or(4.0).clamp(0.1, 40.0);
                for id in ids {
                    if self.world.get(id).is_some() {
                        self.flow_followers.insert(id);
                    }
                }
                Ok(json!({ "following": self.flow_followers.len() }))
            }
            "navmesh_path" => {
                let fx = num_f32(&args, "fx").unwrap_or(0.0);
                let fz = num_f32(&args, "fz").unwrap_or(0.0);
                let tx = num_f32(&args, "tx").unwrap_or(0.0);
                let tz = num_f32(&args, "tz").unwrap_or(0.0);
                let path = self
                    .navmesh
                    .path(NavPoint::new(fx, fz), NavPoint::new(tx, tz));
                Ok(json!({
                    "path": path.as_ref().map(|p| path_json(p)),
                    "length": path.as_ref().map(|p| p.len()).unwrap_or(0),
                    "polys": self.navmesh.poly_count(),
                }))
            }
            "build_navmesh" => {
                let r = self.rebuild_nav();
                Ok(json!({
                    "polys": r.navmesh_polys,
                    "bake": r.bake,
                }))
            }
            "rebuild_nav" => {
                let r = self.rebuild_nav();
                Ok(json!({
                    "blocked": r.blocked,
                    "navmesh_polys": r.navmesh_polys,
                    "bake": r.bake,
                }))
            }
            "plan" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Ok(plan_goal(&goal))
            }
            "run_plan" => {
                let goal = args
                    .get("goal")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let explicit: Vec<PlanStep> = args
                    .get("steps")
                    .cloned()
                    .and_then(|v| serde_json::from_value(v).ok())
                    .unwrap_or_default();
                let (planned, steps) = if explicit.is_empty() {
                    let planned = plan_goal(&goal);
                    let steps: Vec<PlanStep> = planned
                        .get("steps")
                        .cloned()
                        .and_then(|v| serde_json::from_value(v).ok())
                        .unwrap_or_default();
                    (Some(planned), steps)
                } else {
                    (None, explicit)
                };
                let mut results = Vec::new();
                for step in &steps {
                    let r = self.call(&step.tool, step.args.clone())?;
                    results.push(json!({ "tool": step.tool, "ok": true, "result": r }));
                }
                Ok(json!({
                    "goal": goal,
                    "plan": planned,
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

    fn detach_entity(&mut self, id: i32) {
        self.physics.free_entity(id);
        self.paths.clear(Some(id));
        self.flow_followers.remove(&id);
    }

    fn enable_physics(&mut self, id: i32, radius: f32) -> bool {
        let Some(e) = self.world.get(id) else {
            return false;
        };
        if self.physics.index_of(id).is_some() {
            return true;
        }
        self.physics
            .alloc(id, Vec3::new(e.x, e.y, e.z), radius, 1.0)
            .is_ok()
    }

    fn find_path(&mut self, fx: f32, fz: f32, tx: f32, tz: f32) -> FoundPath {
        let from = NavPoint::new(fx, fz);
        let to = NavPoint::new(tx, tz);
        if let Some(path) = self.navmesh.path(from, to) {
            self.blackboard
                .insert("last_path_len".into(), json!(path.len()));
            self.blackboard
                .insert("last_path_via".into(), json!("navmesh"));
            return FoundPath {
                path: Some(path),
                via: "navmesh",
            };
        }
        let path = self.nav.path(from, to, 4000);
        self.blackboard.insert(
            "last_path_len".into(),
            json!(path.as_ref().map(|p| p.len()).unwrap_or(0)),
        );
        self.blackboard
            .insert("last_path_via".into(), json!("grid"));
        FoundPath { path, via: "grid" }
    }

    fn rebuild_nav(&mut self) -> RebuildNavResult {
        self.nav.clear();
        let mut blocked = 0usize;
        for e in self.world.values() {
            if !e.tags.contains("prop") {
                continue;
            }
            if e.tags.contains("drone") || e.tags.contains("orb") {
                continue;
            }
            self.nav.block_world(e.x, e.z, 1.2);
            blocked += 1;
        }
        // No mesh tris on native yet — demo arena polys (honest stub vs heightfield bake).
        let polys = self.navmesh.build_demo_arena(14.0, 4);
        let bake = json!({
            "mode": "demo_arena",
            "polys": polys,
            "tris": 0,
            "note": "native stub: no CollectTris/heightfield; grid blocks + demo navmesh",
        });
        self.blackboard.insert("nav_blocked".into(), json!(blocked));
        self.blackboard
            .insert("navmesh_polys".into(), json!(polys));
        self.blackboard.insert("nav_bake".into(), bake.clone());
        RebuildNavResult {
            blocked,
            navmesh_polys: polys,
            bake,
        }
    }

    fn tick_sim(&mut self, dt: f32) -> u32 {
        let checks = self.physics.step(dt, -18.0, 0.35, 0.12, 2.5);
        self.last_contact_checks = checks;
        let mut phys_pos = Vec::new();
        self.physics
            .for_each_alive(|id, x, y, z| phys_pos.push((id, x, y, z)));
        for (id, x, y, z) in phys_pos {
            if let Some(e) = self.world.get_mut(id) {
                e.x = x;
                e.y = y;
                e.z = z;
            }
        }

        let positions: HashMap<i32, (f32, f32)> = self
            .world
            .values()
            .map(|e| (e.id, (e.x, e.z)))
            .collect();
        let path_moves = self.paths.tick(dt, &positions);
        for (id, x, z, yaw) in path_moves {
            if let Some(e) = self.world.get_mut(id) {
                e.x = x;
                e.z = z;
                e.yaw = yaw;
            }
        }

        if self.flow.goal.is_some() && !self.flow_followers.is_empty() {
            let ids: Vec<i32> = self.flow_followers.iter().copied().collect();
            let mut finished = Vec::new();
            let mut moves = Vec::new();
            for id in ids {
                let Some((ex, ez)) = self.world.get(id).map(|e| (e.x, e.z)) else {
                    finished.push(id);
                    continue;
                };
                let Some((dx, dz, cost)) = self.flow.sample(&self.nav, ex, ez) else {
                    continue;
                };
                if cost < 0.35 {
                    finished.push(id);
                    continue;
                }
                moves.push((
                    id,
                    ex + dx * self.flow_speed * dt,
                    ez + dz * self.flow_speed * dt,
                    dx.atan2(dz),
                ));
            }
            for id in finished {
                self.flow_followers.remove(&id);
            }
            for (id, x, z, yaw) in moves {
                if let Some(e) = self.world.get_mut(id) {
                    e.x = x;
                    e.z = z;
                    e.yaw = yaw;
                }
            }
        }
        checks
    }
}

struct FoundPath {
    path: Option<Vec<NavPoint>>,
    via: &'static str,
}

struct RebuildNavResult {
    blocked: usize,
    navmesh_polys: usize,
    bake: Value,
}

fn num_f32(args: &Value, key: &str) -> Option<f32> {
    args.get(key).and_then(|v| v.as_f64()).map(|n| n as f32)
}

fn path_json(path: &[NavPoint]) -> Vec<Value> {
    path.iter()
        .map(|p| json!({ "x": round3(p.x), "z": round3(p.z) }))
        .collect()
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

fn mean(xs: &[f64]) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.iter().sum::<f64>() / xs.len() as f64
}

fn percentile(xs: &[f64], p: f64) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    let mut sorted = xs.to_vec();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let i = ((sorted.len() as f64) * p).floor() as usize;
    sorted[i.min(sorted.len() - 1)]
}

fn round3_f64(n: f64) -> f64 {
    (n * 1000.0).round() / 1000.0
}
