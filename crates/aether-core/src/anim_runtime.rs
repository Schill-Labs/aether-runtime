//! Authored characters in the running game.
//!
//! [`AuthoredCharacter`] turns a glTF/GLB (skeleton, skinned mesh, clips, morph targets) plus an
//! [`AnimGraphAsset`] JSON into everything the player needs: a compiled graph and a skinned mesh
//! blueprint. [`AnimRuntime`] owns one [`AnimGraphInstance`] per entity and registers a fixed-step
//! system (`SystemPhase::PostPhysics`) that feeds kinematic parameters from the entity's motion,
//! evaluates every instance on the worker pool, moves entities with the extracted root motion and
//! forwards animation notifies to scripts as `anim.notify` events.
//!
//! Kinematic parameters set automatically when the graph declares them (`Float`): `speed`
//! (horizontal m/s), `move_x` (local right), `move_z` (local forward), `vel_y`, `yaw_rate`
//! (rad/s) and `grounded` (1 when vertical speed is small). Everything else is set by gameplay
//! through [`AnimRuntime::with_actor`].

use crate::anim_clip::AuthoredClip;
use crate::anim_gltf::{load_gltf_character, map_morph_targets_to_channels};
use crate::anim_graph::{compile_graph, AnimGraphAsset, CompileInputs, CompiledGraph};
use crate::anim_graph_rt::{AnimEvent, AnimGraphInstance};
use crate::anim_pose_search::{PoseSearchDb, PoseSearchSchema};
use crate::animation::Skeleton;
use crate::script_api::{GameplayRuntime, ScriptWorld, SimSystem, SystemContext, SystemPhase, Value};
use crate::skinned_primitives::{SkinnedMeshBlueprint, SkinnedMorphDelta};
use crate::world_doc::{EntityId, UnifiedScene};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub const ANIM_SYSTEM_NAME: &str = "anim.authored";
pub const ANIM_SYSTEM_ORDER: i32 = 50;

/// Everything built from one glTF + graph pair.
#[derive(Clone)]
pub struct AuthoredCharacter {
    pub name: String,
    pub skeleton: Skeleton,
    pub graph: Arc<CompiledGraph>,
    pub mesh: Option<SkinnedMeshBlueprint>,
    pub warnings: Vec<String>,
}

impl AuthoredCharacter {
    pub fn load(name: &str, glb: &[u8], graph_json: &str, resolve: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Self, String> {
        let ch = load_gltf_character(glb, resolve).map_err(|e| format!("{name}: {e}"))?;
        let clips = AuthoredClip::library_from_gltf(&ch);
        let asset = AnimGraphAsset::from_json(graph_json).map_err(|e| format!("{name}: {e}"))?;
        let joint = |n: &str| ch.skeleton.joints.iter().position(|j| j.name == n).ok_or_else(|| format!("{name}: joint '{n}' not found"));
        let mut dbs = Vec::new();
        for d in &asset.motion_databases {
            let sel = d
                .clips
                .iter()
                .map(|c| clips.iter().find(|x| &x.name == c).cloned().ok_or_else(|| format!("{name}: motion database '{}' clip '{c}' not found", d.name)))
                .collect::<Result<Vec<_>, _>>()?;
            let bones = d.bones.iter().map(|b| joint(b)).collect::<Result<Vec<_>, _>>()?;
            let db = PoseSearchDb::build(PoseSearchSchema::locomotion(joint(&d.root_joint)?, bones), &ch.skeleton, &sel, &[]).map_err(|e| format!("{name}: {e}"))?;
            dbs.push((d.name.clone(), Arc::new(db)));
        }
        let graph = compile_graph(&asset, &CompileInputs { skeleton: &ch.skeleton, clips: &clips, search_dbs: dbs }).map_err(|e| format!("{name}: {e}"))?;
        let mesh = ch.mesh.as_ref().map(|m| {
            let map = map_morph_targets_to_channels(&ch.morph_target_names);
            let morph_deltas = m
                .morph_deltas
                .iter()
                .filter_map(|d| {
                    let channel = (*map.get(d.target)?)? as u16;
                    Some(SkinnedMorphDelta { channel, vertex_index: d.vertex, pos_delta: d.pos, normal_delta: d.normal })
                })
                .collect();
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &m.positions {
                for a in 0..3 {
                    lo[a] = lo[a].min(p[a]);
                    hi[a] = hi[a].max(p[a]);
                }
            }
            SkinnedMeshBlueprint {
                name: name.to_string(),
                positions: m.positions.clone(),
                normals: m.normals.clone(),
                uvs: m.uvs.clone(),
                tangents: m.tangents.clone(),
                indices: m.indices.clone(),
                joints: m.joints.clone(),
                weights: m.weights.clone(),
                morph_deltas,
                bounds_min: lo,
                bounds_max: hi,
            }
        });
        Ok(Self { name: name.to_string(), skeleton: ch.skeleton, graph: Arc::new(graph), mesh, warnings: ch.warnings })
    }
}

/// Gather the authored animation files every `SmartAnimComponent` of `scene` names, read from
/// `root` (the project folder), keyed by their pak entry name (`anim/<file name>`). Each model +
/// graph pair is loaded once to validate it, so a broken asset fails the cook, not the player.
pub fn collect_anim_assets(scene: &UnifiedScene, root: &std::path::Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let entry = |n: &str| format!("anim/{}", std::path::Path::new(n).file_name().and_then(|f| f.to_str()).unwrap_or(n));
    let read = |n: &str| -> Result<Vec<u8>, String> {
        let p = std::path::Path::new(n);
        let candidates = [root.join(p), root.join(p.file_name().unwrap_or(p.as_os_str()))];
        for c in &candidates {
            if let Ok(b) = std::fs::read(c) {
                return Ok(b);
            }
        }
        Err(format!("animation asset '{n}' not found under {}", root.display()))
    };
    let mut out = BTreeMap::new();
    // jiggle documents referenced by name are cooked next to the animation assets
    for ent in scene.entities.values() {
        let Some(j) = ent.jiggle.as_ref().filter(|j| j.enabled && j.document.is_none()) else { continue };
        let Some(name) = &j.asset else { continue };
        let bytes = read(name)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("jiggle asset '{name}': {e}"))?;
        crate::jiggle::JiggleConfig::from_json(text)
            .map_err(|r| format!("entity '{}' jiggle asset '{name}': {}", ent.name, r.diagnostics.first().map_or(String::new(), |d| format!("{} {}", d.code, d.message))))?;
        out.insert(entry(name), bytes);
    }
    for ent in scene.entities.values() {
        let Some(sa) = ent.smart_anim.as_ref().filter(|s| s.enabled) else { continue };
        let Some(model) = &sa.anim_model else { continue };
        let graph = sa.anim_graph.as_deref().ok_or_else(|| format!("entity '{}' names anim_model '{model}' but no anim_graph", ent.name))?;
        let glb = read(model)?;
        let graph_bytes = read(graph)?;
        let json = std::str::from_utf8(&graph_bytes).map_err(|e| format!("graph '{graph}': {e}"))?;
        // external glTF buffers sit next to the model; include them
        let mut extra: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        let resolve = |uri: &str| -> Option<Vec<u8>> { read(uri).ok() };
        AuthoredCharacter::load(&ent.name, &glb, json, &resolve)?;
        if model.to_ascii_lowercase().ends_with(".gltf") {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&glb) {
                for b in v.get("buffers").and_then(|b| b.as_array()).into_iter().flatten() {
                    if let Some(uri) = b.get("uri").and_then(|u| u.as_str()).filter(|u| !u.starts_with("data:")) {
                        extra.insert(entry(uri), read(uri)?);
                    }
                }
            }
        }
        out.insert(entry(model), glb);
        out.insert(entry(graph), graph_bytes);
        out.extend(extra);
    }
    Ok(out)
}

struct Actor {
    inst: AnimGraphInstance,
    root_motion: bool,
    prev_pos: Option<Vec3>,
    prev_yaw: f32,
    p_speed: Option<usize>,
    p_move_x: Option<usize>,
    p_move_z: Option<usize>,
    p_vel_y: Option<usize>,
    p_yaw_rate: Option<usize>,
    p_grounded: Option<usize>,
}

#[derive(Default)]
struct Inner {
    actors: BTreeMap<EntityId, Actor>,
    events: Vec<(EntityId, AnimEvent)>,
    ticks: u64,
}

/// Shared handle: one clone is registered as a simulation system, another is held by whoever
/// renders (the player's character system) or drives parameters (gameplay).
#[derive(Clone, Default)]
pub struct AnimRuntime {
    inner: Arc<Mutex<Inner>>,
}

fn yaw_of(rot: Quat) -> f32 {
    let f = rot * Vec3::Z;
    f.x.atan2(f.z)
}

impl AnimRuntime {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_actor(&self, id: EntityId, graph: Arc<CompiledGraph>, root_motion: bool) {
        let inst = AnimGraphInstance::new(graph);
        let idx = |n: &str| inst.param_index(n);
        let actor = Actor {
            root_motion,
            prev_pos: None,
            prev_yaw: 0.0,
            p_speed: idx("speed"),
            p_move_x: idx("move_x"),
            p_move_z: idx("move_z"),
            p_vel_y: idx("vel_y"),
            p_yaw_rate: idx("yaw_rate"),
            p_grounded: idx("grounded"),
            inst,
        };
        self.inner.lock().unwrap().actors.insert(id, actor);
    }

    pub fn actor_count(&self) -> usize {
        self.inner.lock().unwrap().actors.len()
    }

    pub fn has_actor(&self, id: EntityId) -> bool {
        self.inner.lock().unwrap().actors.contains_key(&id)
    }

    /// Gameplay access to one instance: set parameters, fire triggers, play montages, warp.
    pub fn with_actor<R>(&self, id: EntityId, f: impl FnOnce(&mut AnimGraphInstance) -> R) -> Option<R> {
        self.inner.lock().unwrap().actors.get_mut(&id).map(|a| f(&mut a.inst))
    }

    /// Install the jiggle rig of one actor (see [`AnimGraphInstance::set_jiggle`]).
    pub fn set_jiggle(&self, id: EntityId, rig: Option<crate::jiggle_runtime::JiggleRig>) -> bool {
        self.with_actor(id, |inst| inst.set_jiggle(rig)).unwrap_or(false)
    }

    /// Per-frame world inputs (weather wind at the character, camera distance) for one actor's rig.
    pub fn set_jiggle_env(&self, id: EntityId, env: crate::jiggle_runtime::JiggleEnv) {
        self.with_actor(id, |inst| {
            if let Some(r) = inst.jiggle_mut() {
                r.env = env;
            }
        });
    }

    pub fn skin_matrices(&self, id: EntityId) -> Option<Vec<[[f32; 4]; 4]>> {
        self.inner.lock().unwrap().actors.get(&id).map(|a| a.inst.skin_matrices().to_vec())
    }

    pub fn morph_weights(&self, id: EntityId) -> Option<[f32; 52]> {
        self.inner.lock().unwrap().actors.get(&id).map(|a| *a.inst.morph_weights())
    }

    /// Notifies and montage/state events not yet forwarded to scripts (cleared on read).
    pub fn drain_events(&self) -> Vec<(EntityId, AnimEvent)> {
        std::mem::take(&mut self.inner.lock().unwrap().events)
    }

    pub fn tick_count(&self) -> u64 {
        self.inner.lock().unwrap().ticks
    }

    /// Register the evaluation system in `gameplay` (once per simulation).
    pub fn register(&self, gameplay: &mut GameplayRuntime) -> Result<(), String> {
        gameplay.register_system(ANIM_SYSTEM_NAME, SystemPhase::PostPhysics, ANIM_SYSTEM_ORDER, AnimSystem { rt: self.clone() })
    }

    /// Step all actors against `scene` without the scheduler (tests, tools).
    pub fn step(&self, scene: &mut UnifiedScene, dt: f32) -> Vec<(EntityId, AnimEvent)> {
        let mut inner = self.inner.lock().unwrap();
        Self::step_inner(&mut inner, scene, dt)
    }

    fn step_inner(inner: &mut Inner, scene: &mut UnifiedScene, dt: f32) -> Vec<(EntityId, AnimEvent)> {
        let dt = dt.clamp(1.0e-4, 0.25);
        for (id, a) in inner.actors.iter_mut() {
            let Some(ent) = scene.entities.get(id) else { continue };
            let pos = Vec3::from_array(ent.transform.translation);
            let q = Quat::from_array(ent.transform.rotation);
            let rot = if q.is_finite() && q.length_squared() > 1.0e-6 { q.normalize() } else { Quat::IDENTITY };
            let yaw = yaw_of(rot);
            let vel = a.prev_pos.map_or(Vec3::ZERO, |p| (pos - p) / dt);
            let local = rot.inverse() * vel;
            let yaw_rate = if a.prev_pos.is_some() { wrap(yaw - a.prev_yaw) / dt } else { 0.0 };
            a.prev_pos = Some(pos);
            a.prev_yaw = yaw;
            let set = |a: &mut Actor, p: Option<usize>, v: f32| {
                if let Some(i) = p {
                    a.inst.set_float_idx(i, v);
                }
            };
            set(a, a.p_speed, (vel.x * vel.x + vel.z * vel.z).sqrt());
            set(a, a.p_move_x, local.x);
            set(a, a.p_move_z, local.z);
            set(a, a.p_vel_y, vel.y);
            set(a, a.p_yaw_rate, yaw_rate);
            set(a, a.p_grounded, if vel.y.abs() < 0.5 { 1.0 } else { 0.0 });
            a.inst.set_actor_transform(pos, yaw);
        }
        // evaluate everyone on the worker pool, in place
        {
            let mut refs: Vec<&mut AnimGraphInstance> = inner.actors.values_mut().map(|a| &mut a.inst).collect();
            batch_tick(&mut refs, dt);
        }
        let mut out = Vec::new();
        for (id, a) in inner.actors.iter_mut() {
            for e in a.inst.drain_events() {
                out.push((*id, e));
            }
            let rm = a.inst.take_root_motion();
            if a.root_motion {
                if let Some(ent) = scene.entities.get_mut(id) {
                    let q = Quat::from_array(ent.transform.rotation);
                    let rot = if q.is_finite() && q.length_squared() > 1.0e-6 { q.normalize() } else { Quat::IDENTITY };
                    let p = Vec3::from_array(ent.transform.translation) + rot * rm.t;
                    ent.transform.translation = p.to_array();
                    ent.transform.rotation = (rot * rm.r).normalize().to_array();
                    // the move is the animation's own: keep the velocity estimate honest
                    a.prev_pos = Some(p);
                    a.prev_yaw = yaw_of(rot * rm.r);
                }
            }
        }
        inner.ticks += 1;
        out
    }
}

fn wrap(a: f32) -> f32 {
    (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

fn batch_tick(refs: &mut [&mut AnimGraphInstance], dt: f32) {
    use rayon::prelude::*;
    refs.par_iter_mut().for_each(|i| i.tick(dt));
}

struct AnimSystem {
    rt: AnimRuntime,
}

impl SimSystem for AnimSystem {
    fn tick(&mut self, ctx: &mut SystemContext<'_>) -> Result<(), String> {
        let events = {
            let mut inner = self.rt.inner.lock().map_err(|_| "animation runtime poisoned".to_string())?;
            let ev = AnimRuntime::step_inner(&mut inner, ctx.scene, ctx.dt);
            inner.events.extend(ev.iter().cloned());
            ev
        };
        if !events.is_empty() {
            let mut world = ctx.world();
            for (id, e) in events {
                let mut m = BTreeMap::new();
                m.insert("entity".to_string(), Value::Entity(id));
                m.insert("name".to_string(), Value::String(e.name));
                m.insert("payload".to_string(), Value::String(e.payload));
                m.insert("source".to_string(), Value::String(e.source));
                m.insert("kind".to_string(), Value::String(format!("{:?}", e.kind)));
                world.emit("anim.notify", Value::Map(m)).map_err(|e| e.0)?;
            }
        }
        Ok(())
    }
}
