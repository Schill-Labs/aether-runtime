//! Single deterministic fixed-timestep simulation engine shared by `sim_step`,
//! `playtest_run`, and `playtest_replay`.
//!
//! Fixed execution order per tick (`step_sim_tick`):
//! 1. **Input**: resolve player entity, capture held keys / axis / yaw / jump / one-shot events,
//!    ensure `ParryPhysicsWorld` matches `UnifiedScene`.
//! 2. **Scripts and Logic Graph**: tick enabled `UnifiedScene::scripts` (`BeginPlay` once, then
//!    `Tick` and active `InputAction`s) via [`WorldScriptHost`] and tick `UnifiedScene::logic_graph`
//!    over the shared `UnifiedScene::game_vars`, applying emitted actions directly to `UnifiedScene`
//!    and `ParryPhysicsWorld`.
//! 3. **Character Controller and Physics**: move the player via swept micro-step collision against
//!    `ParryPhysicsWorld` using the scene's declared `player_speed`, then step dynamic rigid bodies
//!    in the same single `ParryPhysicsWorld` and sync positions back to `UnifiedScene`.
//! 4. **Gameplay State**: apply explicit damage/heal/events, evaluate fall-kill / hazards /
//!    health pickups / triggers (and built-in goal-tag win only when no scene scripts are attached),
//!    mirror win/lose flags into `UnifiedScene::game_vars`, propagate transforms, advance counters.
//! 5. **Caller Sync**: `aether-host` projects `UnifiedScene` to `ToolRuntime::world`, `EditorState`,
//!    and the GPU renderer (`UnifiedBridge::sync_to_renderer`).

use crate::greybox::register_greybox_brush_in_parry;
use crate::physics_parry::ParryPhysicsWorld;
use crate::playtest::{PlaytestOutcome, SimEvent};
use crate::scene::{LogicAction, LogicContext, LogicTrigger};
use crate::scripting::{CompiledScript, ScriptHost, ScriptValue};
use crate::world_doc::{
    EntityId, GameVarValue, PhysicsComponentRef, Transform, UnifiedEntity, UnifiedScene,
};
use glam::{EulerRot, Quat, Vec3};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Canonical fixed simulation timestep (60 Hz).
pub const FIXED_DT: f32 = 1.0 / 60.0;

/// Deterministic SplitMix64 PRNG seeded from simulation `seed`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimRng {
    state: u64,
}

impl SimRng {
    pub fn new(seed: u64) -> Self {
        Self {
            state: seed ^ 0x9e37_79b9_7f4a_7c15,
        }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Deterministic float in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        let bits = (self.next_u64() >> 40) as u32;
        (bits as f32) / ((1u32 << 24) as f32)
    }

    /// Deterministic float in `[lo, hi)`.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        if !lo.is_finite() || !hi.is_finite() || hi <= lo {
            return lo;
        }
        lo + self.next_f32() * (hi - lo)
    }
}

/// Active input snapshot for a single deterministic simulation tick.
#[derive(Clone, Debug, Default)]
pub struct SimInput {
    pub keys: BTreeSet<String>,
    pub move_axis: Option<[f32; 2]>,
    pub yaw_rad: Option<f32>,
    pub jump: bool,
    pub control_mode: String,
    pub possess_entity: Option<EntityId>,
    pub damage_targets: Vec<(String, f32)>,
    pub heal_targets: Vec<(String, f32)>,
    pub custom_events: Vec<String>,
}

/// Ephemeral runtime state accompanying `UnifiedScene` and `ParryPhysicsWorld` during simulation.
#[derive(Clone, Debug)]
pub struct SimRuntimeState {
    pub tick: u32,
    pub elapsed: f32,
    pub seed: u64,
    pub rng: SimRng,
    pub outcome: PlaytestOutcome,
    pub velocities: BTreeMap<u64, [f32; 3]>,
    pub compiled_scripts: Vec<(String, u64, CompiledScript)>,
    pub active_triggers: BTreeSet<u64>,
    pub active_collisions: BTreeSet<u64>,
    pub events: Vec<SimEvent>,
    pub collected_pickups: BTreeSet<u64>,
    pub parry_dirty: bool,
    pub goal_radius: f32,
    pub gravity: f32,
    pub fall_kill_y: f32,
    pub player_override: Option<String>,
    pub logic_begin_play_ran: bool,
}

impl SimRuntimeState {
    pub fn new(seed: u64) -> Self {
        Self {
            tick: 0,
            elapsed: 0.0,
            seed,
            rng: SimRng::new(seed),
            outcome: PlaytestOutcome::Playing,
            velocities: BTreeMap::new(),
            compiled_scripts: Vec::new(),
            active_triggers: BTreeSet::new(),
            active_collisions: BTreeSet::new(),
            events: Vec::new(),
            collected_pickups: BTreeSet::new(),
            parry_dirty: true,
            goal_radius: 1.5,
            gravity: -9.81,
            fall_kill_y: -20.0,
            player_override: None,
            logic_begin_play_ran: false,
        }
    }

    pub fn reset(&mut self, seed: u64) {
        *self = Self::new(seed);
    }

    pub fn mark_parry_dirty(&mut self) {
        self.parry_dirty = true;
    }

    pub fn invalidate_scripts(&mut self) {
        self.compiled_scripts.clear();
    }
}

/// Telemetry returned by a single `step_sim_tick` or batched `step_sim_duration`.
#[derive(Clone, Debug, Default)]
pub struct SimStepReport {
    pub ticks: u32,
    pub elapsed: f32,
    pub contacts: usize,
    pub scripts_executed: usize,
    pub logic_graph_nodes_executed: usize,
    pub player_id: Option<u64>,
    pub player_pos: Option<[f32; 3]>,
    pub outcome: PlaytestOutcome,
    pub emitted_actions: Vec<LogicAction>,
}

/// Returns `true` if `ent` is the scene's synthetic `World` root node.
pub fn is_root_entity(ent: &UnifiedEntity) -> bool {
    ent.parent.is_none()
        && (ent.tags.contains("root")
            || (ent.name.eq_ignore_ascii_case("World")
                && ent.mesh.is_none()
                && ent.physics.is_none()))
}

/// Resolve the active player entity in `UnifiedScene` deterministically.
pub fn resolve_player_entity(
    scene: &UnifiedScene,
    possess_entity: Option<EntityId>,
    player_override: Option<&str>,
) -> Option<EntityId> {
    if let Some(pid) = possess_entity {
        if scene.entities.contains_key(&pid) {
            return Some(pid);
        }
    }
    if let Some(target) = player_override {
        if let Ok(raw_id) = target.parse::<u64>() {
            let eid = EntityId(raw_id);
            if scene.entities.contains_key(&eid) {
                return Some(eid);
            }
        }
        return scene
            .entities
            .values()
            .find(|e| !is_root_entity(e) && e.name.eq_ignore_ascii_case(target))
            .map(|e| e.id);
    }
    scene
        .entities
        .values()
        .find(|e| {
            !is_root_entity(e)
                && (e.tags.iter().any(|t| t.eq_ignore_ascii_case("player"))
                    || e.name.eq_ignore_ascii_case("player")
                    || e.name.eq_ignore_ascii_case("player_start"))
        })
        .map(|e| e.id)
}

/// Resolve an entity by numeric ID, tag, or case-insensitive name (deterministic ascending `EntityId`).
pub fn find_entity_by_ref(scene: &UnifiedScene, name_or_tag_or_id: &str) -> Option<EntityId> {
    let trimmed = name_or_tag_or_id.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Ok(id) = trimmed.parse::<u64>() {
        let eid = EntityId(id);
        if scene.entities.contains_key(&eid) {
            return Some(eid);
        }
    }
    // Exact name match first (non-root)
    if let Some(ent) = scene
        .entities
        .values()
        .find(|e| !is_root_entity(e) && e.name.eq_ignore_ascii_case(trimmed))
    {
        return Some(ent.id);
    }
    // Tag match (non-root)
    scene
        .entities
        .values()
        .find(|e| {
            !is_root_entity(e) && e.tags.iter().any(|t| t.eq_ignore_ascii_case(trimmed))
        })
        .map(|e| e.id)
}

fn entity_world_pos(ent: &UnifiedEntity) -> Vec3 {
    Vec3::from_array(ent.transform.translation)
}

fn entity_half_extents(ent: &UnifiedEntity) -> [f32; 3] {
    let scale = Vec3::from_array(ent.transform.scale).abs();
    if let Some(phys) = &ent.physics {
        [
            phys.half_extents[0].abs().max(0.05),
            phys.half_extents[1].abs().max(0.05),
            phys.half_extents[2].abs().max(0.05),
        ]
    } else if let Some(mesh) = &ent.mesh {
        [
            ((mesh.bounds_max[0] - mesh.bounds_min[0]).abs() * 0.5 * scale.x).max(0.2),
            ((mesh.bounds_max[1] - mesh.bounds_min[1]).abs() * 0.5 * scale.y).max(0.2),
            ((mesh.bounds_max[2] - mesh.bounds_min[2]).abs() * 0.5 * scale.z).max(0.2),
        ]
    } else {
        [
            (0.5 * scale.x).max(0.2),
            (0.5 * scale.y).max(0.2),
            (0.5 * scale.z).max(0.2),
        ]
    }
}

/// Determine whether a non-greybox entity should have a solid collider in `ParryPhysicsWorld`.
pub fn entity_is_solid(ent: &UnifiedEntity) -> bool {
    if !ent.visible || is_root_entity(ent) {
        return false;
    }
    let has_tag = |needle: &str| ent.tags.iter().any(|t| t.eq_ignore_ascii_case(needle));
    if has_tag("player") {
        return false;
    }
    if let Some(phys) = &ent.physics {
        return !phys.is_trigger;
    }
    has_tag("solid")
        || has_tag("wall")
        || has_tag("obstacle")
        || has_tag("blocker")
        || has_tag("barrier")
        || has_tag("pillar")
        || has_tag("door")
        || has_tag("gate")
        || has_tag("prop_solid")
}

/// Rebuild the single `ParryPhysicsWorld` deterministically from `UnifiedScene`.
pub fn rebuild_parry_from_scene(
    scene: &UnifiedScene,
    parry: &mut ParryPhysicsWorld,
    extra_tris: &[[Vec3; 3]],
) -> Result<(), String> {
    parry.clear();

    if let Some(gy) = scene.ground_plane_y {
        if gy.is_finite() {
            parry.add_ground_plane([0.0, 1.0, 0.0], gy)?;
        }
    }

    let mut greybox_entity_ids: BTreeSet<EntityId> = BTreeSet::new();
    for brush in &scene.greybox_brushes {
        let matched = scene
            .entities
            .values()
            .find(|e| !is_root_entity(e) && e.name == brush.id);
        let (eid, solid) = match matched {
            Some(e) => {
                greybox_entity_ids.insert(e.id);
                let s = e.visible && !e.physics.as_ref().is_some_and(|p| p.is_trigger);
                (Some(e.id.0), s)
            }
            None => (None, true),
        };
        let _ = register_greybox_brush_in_parry(parry, brush, eid, solid)?;
    }

    if !extra_tris.is_empty() {
        let _ = parry.add_entity_trimesh(None, "imported_scene", extra_tris, true)?;
    }

    for ent in scene.entities.values() {
        if is_root_entity(ent) || greybox_entity_ids.contains(&ent.id) {
            continue;
        }
        if ent.tags.iter().any(|t| t.eq_ignore_ascii_case("player")) {
            continue;
        }
        if !ent.visible {
            continue;
        }
        let pos = ent.transform.translation;
        if let Some(phys) = &ent.physics {
            let solid = !phys.is_trigger;
            let mass = if phys.body_type.eq_ignore_ascii_case("dynamic") {
                phys.mass.max(0.0)
            } else {
                0.0
            };
            if phys.collider_shape.eq_ignore_ascii_case("sphere") {
                let r = phys.radius.max(0.05);
                let _ = parry.add_entity_sphere(Some(ent.id.0), &ent.name, pos, r, mass, solid);
            } else {
                let he = entity_half_extents(ent);
                let _ = parry.add_entity_box(Some(ent.id.0), &ent.name, pos, he, mass, solid);
            }
        } else if entity_is_solid(ent) {
            let he = entity_half_extents(ent);
            let _ = parry.add_entity_box(Some(ent.id.0), &ent.name, pos, he, 0.0, true);
        }
    }

    Ok(())
}

/// Real [`ScriptHost`] binding `ScriptVm` directly to `&mut UnifiedScene`,
/// `&mut ParryPhysicsWorld`, `&SimInput`, and `&mut SimRuntimeState`.
pub struct WorldScriptHost<'a> {
    pub scene: &'a mut UnifiedScene,
    pub parry: &'a mut ParryPhysicsWorld,
    pub rt: &'a mut SimRuntimeState,
    pub input: &'a SimInput,
    pub dt: f32,
    pub emitted_actions: Vec<LogicAction>,
    pub mutated_world: bool,
}

impl<'a> WorldScriptHost<'a> {
    pub fn new(
        scene: &'a mut UnifiedScene,
        parry: &'a mut ParryPhysicsWorld,
        rt: &'a mut SimRuntimeState,
        input: &'a SimInput,
        dt: f32,
    ) -> Self {
        Self {
            scene,
            parry,
            rt,
            input,
            dt,
            emitted_actions: Vec::new(),
            mutated_world: false,
        }
    }

    fn resolve_arg_entity(&self, arg: &ScriptValue) -> Option<EntityId> {
        match arg {
            ScriptValue::Number(n) => {
                if !n.is_finite() || *n <= 0.0 {
                    return None;
                }
                let eid = EntityId(n.round() as u64);
                self.scene.entities.contains_key(&eid).then_some(eid)
            }
            ScriptValue::Str(s) => find_entity_by_ref(self.scene, s),
            ScriptValue::Bool(_) => None,
        }
    }

    fn active_tagged_ids(&self, tag: &str) -> Vec<EntityId> {
        self.scene
            .entities
            .values()
            .filter(|e| {
                !is_root_entity(e)
                    && e.visible
                    && e.tags.iter().any(|t| t.eq_ignore_ascii_case(tag))
            })
            .map(|e| e.id)
            .collect()
    }
}

impl ScriptHost for WorldScriptHost<'_> {
    fn call_native(
        &mut self,
        name: &str,
        args: &[ScriptValue],
        vm_vars: &mut HashMap<String, f32>,
    ) -> Result<ScriptValue, String> {
        match name {
            // ---- Entity queries ----
            "find_entity" if args.len() == 1 => {
                let id = self.resolve_arg_entity(&args[0]).map_or(0.0, |e| e.0 as f32);
                Ok(ScriptValue::Number(id))
            }
            "count_tagged" if args.len() == 1 => {
                let tag = args[0].as_str().unwrap_or("");
                Ok(ScriptValue::Number(self.active_tagged_ids(tag).len() as f32))
            }
            "nth_tagged" if args.len() == 2 => {
                let tag = args[0].as_str().unwrap_or("");
                let idx = args[1].as_f32().max(0.0).round() as usize;
                let ids = self.active_tagged_ids(tag);
                let id = ids.get(idx).map_or(0.0, |e| e.0 as f32);
                Ok(ScriptValue::Number(id))
            }
            "entity_exists" if args.len() == 1 => {
                let exists = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .is_some_and(|e| e.visible);
                Ok(ScriptValue::Bool(exists))
            }
            "has_tag" if args.len() == 2 => {
                let tag = args[1].as_str().unwrap_or("");
                let hit = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .is_some_and(|e| e.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)));
                Ok(ScriptValue::Bool(hit))
            }
            "add_tag" if args.len() == 2 => {
                let tag = args[1].as_str().unwrap_or("").trim().to_string();
                if tag.is_empty() {
                    return Ok(ScriptValue::Bool(false));
                }
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.tags.insert(tag);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "remove_tag" if args.len() == 2 => {
                let tag = args[1].as_str().unwrap_or("");
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        let removed = ent.tags.remove(tag);
                        if removed {
                            self.mutated_world = true;
                        }
                        return Ok(ScriptValue::Bool(removed));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "get_x" if args.len() == 1 => {
                let v = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .map_or(0.0, |e| e.transform.translation[0]);
                Ok(ScriptValue::Number(v))
            }
            "get_y" if args.len() == 1 => {
                let v = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .map_or(0.0, |e| e.transform.translation[1]);
                Ok(ScriptValue::Number(v))
            }
            "get_z" if args.len() == 1 => {
                let v = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .map_or(0.0, |e| e.transform.translation[2]);
                Ok(ScriptValue::Number(v))
            }
            "distance" if args.len() == 2 => {
                let dist = match (
                    self.resolve_arg_entity(&args[0]).and_then(|id| self.scene.get(id)),
                    self.resolve_arg_entity(&args[1]).and_then(|id| self.scene.get(id)),
                ) {
                    (Some(a), Some(b)) => entity_world_pos(a).distance(entity_world_pos(b)),
                    _ => 1.0e9,
                };
                Ok(ScriptValue::Number(dist))
            }
            "distance_xz" if args.len() == 2 => {
                let dist = match (
                    self.resolve_arg_entity(&args[0]).and_then(|id| self.scene.get(id)),
                    self.resolve_arg_entity(&args[1]).and_then(|id| self.scene.get(id)),
                ) {
                    (Some(a), Some(b)) => {
                        let dx = a.transform.translation[0] - b.transform.translation[0];
                        let dz = a.transform.translation[2] - b.transform.translation[2];
                        (dx * dx + dz * dz).sqrt()
                    }
                    _ => 1.0e9,
                };
                Ok(ScriptValue::Number(dist))
            }
            "overlap" if args.len() == 2 || args.len() == 3 => {
                let hit = match (
                    self.resolve_arg_entity(&args[0]).and_then(|id| self.scene.get(id)),
                    self.resolve_arg_entity(&args[1]).and_then(|id| self.scene.get(id)),
                ) {
                    (Some(a), Some(b)) if a.visible && b.visible => {
                        let radius = if args.len() == 3 {
                            args[2].as_f32().max(0.0)
                        } else {
                            let ha = entity_half_extents(a);
                            let hb = entity_half_extents(b);
                            ha[0].max(ha[2]) + hb[0].max(hb[2])
                        };
                        entity_world_pos(a).distance(entity_world_pos(b)) <= radius
                    }
                    _ => false,
                };
                Ok(ScriptValue::Bool(hit))
            }
            "nearest_tagged" if args.len() == 3 => {
                let Some(from_id) = self.resolve_arg_entity(&args[0]) else {
                    return Ok(ScriptValue::Number(0.0));
                };
                let Some(from_pos) = self.scene.get(from_id).map(entity_world_pos) else {
                    return Ok(ScriptValue::Number(0.0));
                };
                let tag = args[1].as_str().unwrap_or("");
                let max_dist = args[2].as_f32().max(0.0);
                let mut best: Option<(EntityId, f32)> = None;
                for ent in self.scene.entities.values() {
                    if ent.id == from_id || !ent.visible || is_root_entity(ent) {
                        continue;
                    }
                    if !ent.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) {
                        continue;
                    }
                    let d = entity_world_pos(ent).distance(from_pos);
                    if d <= max_dist && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((ent.id, d));
                    }
                }
                Ok(ScriptValue::Number(best.map_or(0.0, |(id, _)| id.0 as f32)))
            }

            // ---- Input, timing, RNG, player speed ----
            "key_down" if args.len() == 1 => {
                let code = args[0].as_str().unwrap_or("");
                Ok(ScriptValue::Bool(self.input.keys.contains(code)))
            }
            "dt" if args.is_empty() => Ok(ScriptValue::Number(self.dt)),
            "rand" if args.is_empty() => Ok(ScriptValue::Number(self.rt.rng.next_f32())),
            "rand_range" if args.len() == 2 => Ok(ScriptValue::Number(
                self.rt.rng.range(args[0].as_f32(), args[1].as_f32()),
            )),
            "get_player_speed" if args.is_empty() => {
                Ok(ScriptValue::Number(self.scene.player_speed))
            }
            "set_player_speed" if args.len() == 1 => {
                let s = args[0].as_f32();
                if s.is_finite() && (0.0..=200.0).contains(&s) {
                    self.scene.player_speed = s;
                    self.mutated_world = true;
                    Ok(ScriptValue::Bool(true))
                } else {
                    Ok(ScriptValue::Bool(false))
                }
            }

            // ---- Game variables ----
            "get_var" if args.len() == 1 => {
                let key = args[0].as_str().unwrap_or("");
                let val = self
                    .scene
                    .game_vars
                    .get(key)
                    .map(GameVarValue::as_f32)
                    .or_else(|| vm_vars.get(key).copied())
                    .unwrap_or(0.0);
                Ok(ScriptValue::Number(val))
            }
            "set_var" if args.len() == 2 => {
                let key = args[0].as_str().unwrap_or("").trim().to_string();
                if key.is_empty() {
                    return Ok(ScriptValue::Bool(false));
                }
                let gv = match &args[1] {
                    ScriptValue::Bool(b) => {
                        vm_vars.insert(key.clone(), if *b { 1.0 } else { 0.0 });
                        GameVarValue::Bool(*b)
                    }
                    ScriptValue::Number(n) => {
                        let f = if n.is_finite() { *n } else { 0.0 };
                        vm_vars.insert(key.clone(), f);
                        GameVarValue::Number(f)
                    }
                    ScriptValue::Str(s) => GameVarValue::Str(s.clone()),
                };
                self.scene.game_vars.insert(key, gv);
                self.mutated_world = true;
                Ok(ScriptValue::Bool(true))
            }

            // ---- Health ----
            "get_health" if args.len() == 1 => {
                let hp = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .map_or(0.0, |e| e.health.unwrap_or(100.0));
                Ok(ScriptValue::Number(hp))
            }
            "set_health" if args.len() == 2 => {
                let hp = args[1].as_f32().max(0.0);
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.health = Some(hp);
                        if ent.max_health.is_none_or(|m| hp > m) {
                            ent.max_health = Some(hp.max(100.0));
                        }
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "damage" if args.len() == 2 => {
                let amt = args[1].as_f32().max(0.0);
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        let cur = ent.health.unwrap_or(100.0);
                        let next = (cur - amt).max(0.0);
                        ent.health = Some(next);
                        let ename = ent.name.clone();
                        self.rt.events.push(SimEvent {
                            tick: self.rt.tick,
                            name: "entity_damaged".to_string(),
                            entity: Some(ename),
                            detail: format!("script dealt {amt:.2} damage (hp={next:.2})"),
                        });
                        self.mutated_world = true;
                        return Ok(ScriptValue::Number(next));
                    }
                }
                Ok(ScriptValue::Number(0.0))
            }

            // ---- Entity & collider mutation ----
            "despawn" if args.len() == 1 => {
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if self.scene.delete(eid).is_some() {
                        self.parry.remove_entity(eid.0);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "deactivate" if args.len() == 1 => {
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.visible = false;
                        self.parry.set_entity_solid(eid.0, false);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "set_active" if args.len() == 2 => {
                let active = args[1].as_bool();
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.visible = active;
                        let solid = active && !ent.physics.as_ref().is_some_and(|p| p.is_trigger);
                        self.parry.set_entity_solid(eid.0, solid);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "set_solid" if args.len() == 2 => {
                let solid = args[1].as_bool();
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        let he = entity_half_extents(ent);
                        let phys = ent.physics.get_or_insert_with(|| PhysicsComponentRef {
                            body_type: "Static".to_string(),
                            half_extents: he,
                            is_trigger: !solid,
                            ..Default::default()
                        });
                        phys.is_trigger = !solid;
                        self.parry.set_entity_solid(eid.0, solid);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "is_solid" if args.len() == 1 => {
                let solid = self
                    .resolve_arg_entity(&args[0])
                    .and_then(|id| self.scene.get(id))
                    .is_some_and(entity_is_solid);
                Ok(ScriptValue::Bool(solid))
            }
            "set_pos" if args.len() == 4 => {
                let pos = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                if !Vec3::from_array(pos).is_finite() {
                    return Ok(ScriptValue::Bool(false));
                }
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.transform.translation = pos;
                        self.parry.set_entity_position(eid.0, pos);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "move_entity" | "set_transform" if args.len() == 4 => {
                let delta = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                if !Vec3::from_array(delta).is_finite() {
                    return Ok(ScriptValue::Bool(false));
                }
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    if let Some(ent) = self.scene.get_mut(eid) {
                        ent.transform.translation[0] += delta[0];
                        ent.transform.translation[1] += delta[1];
                        ent.transform.translation[2] += delta[2];
                        let pos = ent.transform.translation;
                        self.parry.set_entity_position(eid.0, pos);
                        self.mutated_world = true;
                        return Ok(ScriptValue::Bool(true));
                    }
                }
                Ok(ScriptValue::Bool(false))
            }
            "move_toward" if args.len() == 3 => {
                let max_step = args[2].as_f32().max(0.0);
                let (Some(eid), Some(tid)) = (
                    self.resolve_arg_entity(&args[0]),
                    self.resolve_arg_entity(&args[1]),
                ) else {
                    return Ok(ScriptValue::Bool(false));
                };
                let (Some(from_p), Some(to_p)) = (
                    self.scene.get(eid).map(|e| e.transform.translation),
                    self.scene.get(tid).map(|e| e.transform.translation),
                ) else {
                    return Ok(ScriptValue::Bool(false));
                };
                let dx = to_p[0] - from_p[0];
                let dz = to_p[2] - from_p[2];
                let dist = (dx * dx + dz * dz).sqrt();
                if dist <= 1.0e-5 {
                    return Ok(ScriptValue::Bool(false));
                }
                let step = max_step.min(dist);
                let nx = from_p[0] + (dx / dist) * step;
                let nz = from_p[2] + (dz / dist) * step;
                if let Some(ent) = self.scene.get_mut(eid) {
                    ent.transform.translation[0] = nx;
                    ent.transform.translation[2] = nz;
                    let pos = ent.transform.translation;
                    self.parry.set_entity_position(eid.0, pos);
                    self.mutated_world = true;
                    return Ok(ScriptValue::Bool(true));
                }
                Ok(ScriptValue::Bool(false))
            }
            "apply_impulse" if args.len() == 4 => {
                let imp = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                if let Some(eid) = self.resolve_arg_entity(&args[0]) {
                    let applied = self.parry.apply_entity_impulse(eid.0, imp);
                    return Ok(ScriptValue::Bool(applied));
                }
                Ok(ScriptValue::Bool(false))
            }

            // ---- Outcome & events ----
            "set_win" if args.len() <= 1 => {
                let flag = args.first().map(|v| v.as_bool()).unwrap_or(true);
                self.scene
                    .game_vars
                    .insert("won".to_string(), GameVarValue::Bool(flag));
                self.scene
                    .game_vars
                    .insert("playable.won".to_string(), GameVarValue::Bool(flag));
                vm_vars.insert("won".to_string(), if flag { 1.0 } else { 0.0 });
                if flag {
                    self.rt.outcome = PlaytestOutcome::Won;
                    self.rt.events.push(SimEvent {
                        tick: self.rt.tick,
                        name: "win".to_string(),
                        entity: None,
                        detail: "script set win state".to_string(),
                    });
                }
                self.mutated_world = true;
                Ok(ScriptValue::Bool(true))
            }
            "set_lose" if args.len() <= 1 => {
                let flag = args.first().map(|v| v.as_bool()).unwrap_or(true);
                self.scene
                    .game_vars
                    .insert("lost".to_string(), GameVarValue::Bool(flag));
                self.scene
                    .game_vars
                    .insert("playable.lost".to_string(), GameVarValue::Bool(flag));
                vm_vars.insert("lost".to_string(), if flag { 1.0 } else { 0.0 });
                if flag {
                    self.rt.outcome = PlaytestOutcome::Lost;
                    self.rt.events.push(SimEvent {
                        tick: self.rt.tick,
                        name: "lose".to_string(),
                        entity: None,
                        detail: "script set lose state".to_string(),
                    });
                }
                self.mutated_world = true;
                Ok(ScriptValue::Bool(true))
            }
            "emit_event" if args.len() == 1 => {
                let ev = args[0].as_str().unwrap_or("event").to_string();
                self.rt.events.push(SimEvent {
                    tick: self.rt.tick,
                    name: ev.clone(),
                    entity: None,
                    detail: format!("script emitted '{ev}'"),
                });
                self.emitted_actions.push(LogicAction::EmitEvent(ev));
                Ok(ScriptValue::Bool(true))
            }
            "play_sound" if args.len() == 1 => {
                let preset = args[0].as_str().unwrap_or("default").to_string();
                self.emitted_actions.push(LogicAction::PlaySound { preset });
                Ok(ScriptValue::Bool(true))
            }
            "set_weather" if args.len() == 1 => {
                let preset = args[0].as_str().unwrap_or("Clear").to_string();
                self.emitted_actions.push(LogicAction::SetWeather { preset });
                Ok(ScriptValue::Bool(true))
            }
            "spawn_prefab" if args.len() == 4 => {
                let prefab = args[0].as_str().unwrap_or("default").to_string();
                let pos = [args[1].as_f32(), args[2].as_f32(), args[3].as_f32()];
                self.emitted_actions
                    .push(LogicAction::SpawnPrefab { prefab, pos });
                Ok(ScriptValue::Bool(true))
            }
            other => Err(format!("unknown script world binding '{other}'")),
        }
    }
}

fn fnv1a_str(s: &str) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    for &b in s.as_bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Synchronize `rt.compiled_scripts` against `scene.scripts` (recompiling only when source changed).
fn ensure_scripts_compiled(
    scene: &UnifiedScene,
    rt: &mut SimRuntimeState,
) -> Result<(), String> {
    let mut next_compiled = Vec::with_capacity(scene.scripts.len());
    for sc in &scene.scripts {
        let src_hash = fnv1a_str(&sc.source);
        if let Some(pos) = rt
            .compiled_scripts
            .iter()
            .position(|(id, h, _)| id == &sc.id && *h == src_hash)
        {
            let (_, _, mut compiled) = rt.compiled_scripts.remove(pos);
            for (k, v) in &sc.vars {
                compiled.vm.vars.insert(k.clone(), *v);
            }
            next_compiled.push((sc.id.clone(), src_hash, compiled));
        } else {
            let mut compiled = CompiledScript::from_source(&sc.source)
                .map_err(|e| format!("script '{}' compile error: {e}", sc.id))?;
            for (k, v) in &sc.vars {
                compiled.vm.vars.insert(k.clone(), *v);
            }
            next_compiled.push((sc.id.clone(), src_hash, compiled));
        }
    }
    rt.compiled_scripts = next_compiled;
    Ok(())
}

/// Advance the world by **one deterministic fixed tick** in the documented 5-stage order.
pub fn step_sim_tick(
    scene: &mut UnifiedScene,
    parry: &mut ParryPhysicsWorld,
    extra_tris: &[[Vec3; 3]],
    rt: &mut SimRuntimeState,
    input: &SimInput,
    dt: f32,
) -> Result<SimStepReport, String> {
    if !dt.is_finite() || dt <= 0.0 {
        return Err(format!("sim tick dt must be finite and > 0 (got {dt})"));
    }

    // ---- Stage 1: Input & Parry sync ----
    if rt.parry_dirty {
        rebuild_parry_from_scene(scene, parry, extra_tris)?;
        rt.parry_dirty = false;
    }

    let mut report = SimStepReport {
        ticks: 1,
        outcome: rt.outcome,
        ..Default::default()
    };

    // ---- Stage 2: Scripts & Logic Graph ----
    if !scene.scripts.is_empty() {
        ensure_scripts_compiled(scene, rt)?;
        let script_count = scene.scripts.len();
        for idx in 0..script_count {
            if !scene.scripts[idx].enabled {
                continue;
            }
            let begin_play_needed = !scene.scripts[idx].begin_play_ran;
            let mut compiled = rt.compiled_scripts[idx].2.clone();
            {
                let mut host = WorldScriptHost::new(scene, parry, rt, input, dt);
                if begin_play_needed {
                    compiled
                        .run_trigger(&LogicTrigger::BeginPlay, &mut host)
                        .map_err(|e| format!("script BeginPlay error: {e}"))?;
                    host.scene.scripts[idx].begin_play_ran = true;
                }
                compiled
                    .run_trigger(&LogicTrigger::Tick, &mut host)
                    .map_err(|e| format!("script Tick error: {e}"))?;
                for key in &input.keys {
                    compiled
                        .run_trigger(&LogicTrigger::InputAction(key.clone()), &mut host)
                        .map_err(|e| format!("script InputAction('{key}') error: {e}"))?;
                }
                report.emitted_actions.extend(host.emitted_actions);
            }
            // Persist live VM vars back into scene.scripts[idx].vars
            scene.scripts[idx].vars.clear();
            for (k, v) in &compiled.vm.vars {
                scene.scripts[idx].vars.insert(k.clone(), *v);
            }
            rt.compiled_scripts[idx].2 = compiled;
            report.scripts_executed += 1;
        }
    }

    if !scene.logic_graph.is_empty() {
        let mut ctx = LogicContext {
            accumulator: dt,
            condition: true,
            ..LogicContext::default()
        };
        ctx.vars.insert("dt".to_string(), dt);
        for (k, v) in &scene.game_vars {
            ctx.vars.insert(k.clone(), v.as_f32());
        }
        let mut exec_nodes = 0usize;
        if !rt.logic_begin_play_ran {
            exec_nodes += scene
                .logic_graph
                .execute_event(&LogicTrigger::BeginPlay, &mut ctx);
            rt.logic_begin_play_ran = true;
        }
        exec_nodes += scene
            .logic_graph
            .execute_event(&LogicTrigger::Tick, &mut ctx);
        for key in &input.keys {
            exec_nodes += scene
                .logic_graph
                .execute_event(&LogicTrigger::InputAction(key.clone()), &mut ctx);
        }
        report.logic_graph_nodes_executed = exec_nodes;

        for action in ctx.actions.drain(..) {
            match &action {
                LogicAction::SetTransform { entity, delta_pos } => {
                    let eid = EntityId(u64::from(*entity));
                    if let Some(ent) = scene.get_mut(eid) {
                        ent.transform.translation[0] += delta_pos[0];
                        ent.transform.translation[1] += delta_pos[1];
                        ent.transform.translation[2] += delta_pos[2];
                        let pos = ent.transform.translation;
                        parry.set_entity_position(eid.0, pos);
                    }
                }
                LogicAction::ApplyImpulse { entity, impulse } => {
                    let _ = parry.apply_entity_impulse(u64::from(*entity), *impulse);
                }
                LogicAction::EmitEvent(ev) => {
                    rt.events.push(SimEvent {
                        tick: rt.tick,
                        name: ev.clone(),
                        entity: None,
                        detail: format!("logic_graph emitted '{ev}'"),
                    });
                }
                LogicAction::SpawnPrefab { .. }
                | LogicAction::PlaySound { .. }
                | LogicAction::SetWeather { .. } => {}
            }
            report.emitted_actions.push(action);
        }
        for (k, v) in ctx.vars {
            if k == "dt" {
                continue;
            }
            let keep_bool = matches!(scene.game_vars.get(&k), Some(GameVarValue::Bool(_)));
            if !keep_bool {
                scene.game_vars.insert(k, GameVarValue::Number(v));
            }
        }
    }

    // ---- Stage 3: Character Controller & Single ParryPhysicsWorld ----
    let player_id = resolve_player_entity(
        scene,
        input.possess_entity,
        rt.player_override.as_deref(),
    );
    report.player_id = player_id.map(|id| id.0);

    if let Some(pid) = player_id {
        let player_alive = scene
            .get(pid)
            .is_some_and(|p| p.visible && p.health.unwrap_or(100.0) > 0.0);
        if input.control_mode == "character"
            && player_alive
            && rt.outcome == PlaytestOutcome::Playing
        {
            if let Some(player) = scene.get(pid).cloned() {
                let mut vel = rt.velocities.get(&pid.0).copied().unwrap_or([0.0; 3]);
                let (_, mut yaw, _) = Quat::from_array(player.transform.rotation)
                    .normalize()
                    .to_euler(EulerRot::YXZ);
                if let Some(y_ovr) = input.yaw_rad {
                    if y_ovr.is_finite() {
                        yaw = y_ovr;
                    }
                }
                let fx = -yaw.sin();
                let fz = -yaw.cos();
                let rx = yaw.cos();
                let rz = -yaw.sin();

                let mut move_x = 0.0_f32;
                let mut move_z = 0.0_f32;
                if input.keys.contains("KeyW")
                    || input.keys.contains("W")
                    || input.keys.contains("Up")
                {
                    move_x += fx;
                    move_z += fz;
                }
                if input.keys.contains("KeyS")
                    || input.keys.contains("S")
                    || input.keys.contains("Down")
                {
                    move_x -= fx;
                    move_z -= fz;
                }
                if input.keys.contains("KeyD")
                    || input.keys.contains("D")
                    || input.keys.contains("Right")
                {
                    move_x += rx;
                    move_z += rz;
                }
                if input.keys.contains("KeyA")
                    || input.keys.contains("A")
                    || input.keys.contains("Left")
                {
                    move_x -= rx;
                    move_z -= rz;
                }
                if let Some(axis) = input.move_axis {
                    move_x += rx * axis[0].clamp(-1.0, 1.0) + fx * axis[1].clamp(-1.0, 1.0);
                    move_z += rz * axis[0].clamp(-1.0, 1.0) + fz * axis[1].clamp(-1.0, 1.0);
                }

                let sprint = if input.keys.contains("ShiftLeft")
                    || input.keys.contains("ShiftRight")
                {
                    1.6_f32
                } else {
                    1.0_f32
                };
                let speed = if scene.player_speed.is_finite() {
                    scene.player_speed.clamp(0.0, 200.0)
                } else {
                    crate::world_doc::DEFAULT_SCENE_PLAYER_SPEED
                };
                let horiz_len = (move_x * move_x + move_z * move_z).sqrt();
                if horiz_len > 1.0e-6 {
                    vel[0] = (move_x / horiz_len) * speed * sprint;
                    vel[2] = (move_z / horiz_len) * speed * sprint;
                } else {
                    vel[0] = 0.0;
                    vel[2] = 0.0;
                }

                // Vertical velocity + jump (only jump if supported)
                let start_pos = player.transform.translation;
                let (_, standing_grounded, _) =
                    parry.resolve_character_sweep(start_pos, [0.0, -0.02, 0.0], [0.35, 0.9, 0.35], Some(pid.0));
                if (input.jump || (scene.scripts.is_empty() && input.keys.contains("Space")))
                    && standing_grounded
                {
                    vel[1] = 6.0;
                }
                vel[1] += rt.gravity * dt;

                let delta = [vel[0] * dt, vel[1] * dt, vel[2] * dt];
                let (resolved_pos, grounded, hit_contacts) = parry.resolve_character_sweep(
                    start_pos,
                    delta,
                    [0.35, 0.9, 0.35],
                    Some(pid.0),
                );
                if grounded && vel[1] < 0.0 {
                    vel[1] = 0.0;
                }

                let mut new_collisions = BTreeSet::new();
                for (oid_opt, label) in hit_contacts {
                    report.contacts += 1;
                    let key = oid_opt.unwrap_or_else(|| fnv1a_str(&label));
                    new_collisions.insert(key);
                    if !rt.active_collisions.contains(&key) {
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: "collision".to_string(),
                            entity: Some(label.clone()),
                            detail: format!("player collided with solid '{label}'"),
                        });
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: format!("collision:{label}"),
                            entity: Some(label),
                            detail: "player collided with solid".to_string(),
                        });
                    }
                }
                rt.active_collisions = new_collisions;
                rt.velocities.insert(pid.0, vel);

                if let Some(ent_mut) = scene.get_mut(pid) {
                    ent_mut.transform = Transform::from_trs(
                        Vec3::from_array(resolved_pos),
                        Quat::from_rotation_y(yaw),
                        Vec3::from_array(ent_mut.transform.scale),
                    );
                }
                report.player_pos = Some(resolved_pos);
            }
        } else if let Some(p) = scene.get(pid) {
            report.player_pos = Some(p.transform.translation);
        }
    }

    // Step dynamic rigid bodies in the single ParryPhysicsWorld and sync back to UnifiedScene
    let phys_contacts = parry.step(dt);
    report.contacts += phys_contacts;
    for (eid_raw, pos, vel) in parry.dynamic_entity_positions() {
        let eid = EntityId(eid_raw);
        if let Some(ent) = scene.get_mut(eid) {
            ent.transform.translation = pos;
        }
        rt.velocities.insert(eid_raw, vel);
    }

    // ---- Stage 4: Gameplay State ----
    for (target, amount) in &input.damage_targets {
        if amount.is_finite() && *amount > 0.0 {
            if let Some(eid) = find_entity_by_ref(scene, target) {
                if let Some(ent) = scene.get_mut(eid) {
                    let cur = ent.health.unwrap_or(100.0);
                    if cur > 0.0 {
                        let next = (cur - *amount).max(0.0);
                        ent.health = Some(next);
                        let ename = ent.name.clone();
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: "entity_damaged".to_string(),
                            entity: Some(ename.clone()),
                            detail: format!("{ename} took {amount:.2} damage (hp={next:.2})"),
                        });
                        if next <= 0.0 {
                            rt.events.push(SimEvent {
                                tick: rt.tick,
                                name: "entity_died".to_string(),
                                entity: Some(ename.clone()),
                                detail: format!("{ename} died"),
                            });
                            if Some(eid) == player_id && rt.outcome == PlaytestOutcome::Playing {
                                rt.outcome = PlaytestOutcome::Lost;
                                rt.events.push(SimEvent {
                                    tick: rt.tick,
                                    name: "lose".to_string(),
                                    entity: Some(ename),
                                    detail: "player health reached 0".to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    for (target, amount) in &input.heal_targets {
        if amount.is_finite() && *amount > 0.0 {
            if let Some(eid) = find_entity_by_ref(scene, target) {
                if let Some(ent) = scene.get_mut(eid) {
                    let cur = ent.health.unwrap_or(100.0);
                    let max_hp = ent.max_health.unwrap_or(100.0);
                    if cur > 0.0 {
                        let next = (cur + *amount).min(max_hp);
                        ent.health = Some(next);
                        let ename = ent.name.clone();
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: "entity_healed".to_string(),
                            entity: Some(ename.clone()),
                            detail: format!("{ename} healed {amount:.2} (hp={next:.2})"),
                        });
                    }
                }
            }
        }
    }
    for ev_name in &input.custom_events {
        if !ev_name.trim().is_empty() {
            rt.events.push(SimEvent {
                tick: rt.tick,
                name: ev_name.trim().to_string(),
                entity: None,
                detail: format!("timeline emitted '{}'", ev_name.trim()),
            });
        }
    }

    // Built-in spatial interactions (fall-kill, hazards, health pickups, triggers; goal-tag win
    // only when no scene scripts own win/lose rules).
    if let Some(pid) = player_id {
        if let Some(player_snap) = scene.get(pid).cloned() {
            let ppos = Vec3::from_array(player_snap.transform.translation);
            let p_hp = player_snap.health.unwrap_or(100.0);

            if p_hp > 0.0 && ppos.y < rt.fall_kill_y {
                if let Some(p) = scene.get_mut(pid) {
                    p.health = Some(0.0);
                }
                rt.events.push(SimEvent {
                    tick: rt.tick,
                    name: "entity_died".to_string(),
                    entity: Some(player_snap.name.clone()),
                    detail: "fell below fall_kill_y".to_string(),
                });
                if rt.outcome == PlaytestOutcome::Playing {
                    rt.outcome = PlaytestOutcome::Lost;
                    rt.events.push(SimEvent {
                        tick: rt.tick,
                        name: "lose".to_string(),
                        entity: Some(player_snap.name.clone()),
                        detail: "player fell out of world".to_string(),
                    });
                }
            }

            // Hazards (tag: hazard / damage / trap; when no scripts own combat, also enemy)
            let scripts_active = !scene.scripts.is_empty();
            let hazard_hits: Vec<(EntityId, String)> = scene
                .entities
                .values()
                .filter(|e| {
                    e.id != pid
                        && e.visible
                        && !is_root_entity(e)
                        && (e.tags.iter().any(|t| {
                            t.eq_ignore_ascii_case("hazard")
                                || t.eq_ignore_ascii_case("damage")
                                || t.eq_ignore_ascii_case("trap")
                                || (!scripts_active && t.eq_ignore_ascii_case("enemy"))
                        }))
                })
                .filter(|e| {
                    let d = entity_world_pos(e).distance(ppos);
                    let he = entity_half_extents(e);
                    d <= he[0].max(he[2]) + 0.35 + 0.25
                })
                .map(|e| (e.id, e.name.clone()))
                .collect();
            for (_hid, hname) in hazard_hits {
                let dmg = 30.0 * dt;
                if let Some(p) = scene.get_mut(pid) {
                    let cur = p.health.unwrap_or(100.0);
                    if cur > 0.0 {
                        let next = (cur - dmg).max(0.0);
                        p.health = Some(next);
                        let pname = p.name.clone();
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: "entity_damaged".to_string(),
                            entity: Some(pname.clone()),
                            detail: format!("hazard '{hname}' dealt {dmg:.2} (hp={next:.2})"),
                        });
                        if next <= 0.0 {
                            rt.events.push(SimEvent {
                                tick: rt.tick,
                                name: "entity_died".to_string(),
                                entity: Some(pname.clone()),
                                detail: format!("killed by hazard '{hname}'"),
                            });
                            if rt.outcome == PlaytestOutcome::Playing {
                                rt.outcome = PlaytestOutcome::Lost;
                                rt.events.push(SimEvent {
                                    tick: rt.tick,
                                    name: "lose".to_string(),
                                    entity: Some(pname),
                                    detail: format!("player killed by '{hname}'"),
                                });
                            }
                        }
                    }
                }
            }

            // Built-in health pickups (medkit / health / pickup when no scripts)
            let pickup_hits: Vec<(EntityId, String)> = scene
                .entities
                .values()
                .filter(|e| {
                    e.id != pid
                        && e.visible
                        && !is_root_entity(e)
                        && !rt.collected_pickups.contains(&e.id.0)
                        && e.tags.iter().any(|t| {
                            t.eq_ignore_ascii_case("medkit")
                                || t.eq_ignore_ascii_case("health")
                                || (!scripts_active && t.eq_ignore_ascii_case("pickup"))
                        })
                })
                .filter(|e| {
                    let d = entity_world_pos(e).distance(ppos);
                    let he = entity_half_extents(e);
                    d <= he[0].max(he[2]) + 0.35 + 0.5
                })
                .map(|e| (e.id, e.name.clone()))
                .collect();
            for (pk_id, pk_name) in pickup_hits {
                rt.collected_pickups.insert(pk_id.0);
                if let Some(p) = scene.get_mut(pid) {
                    let cur = p.health.unwrap_or(100.0);
                    let max_hp = p.max_health.unwrap_or(100.0);
                    if cur > 0.0 {
                        p.health = Some((cur + 25.0).min(max_hp));
                    }
                }
                rt.events.push(SimEvent {
                    tick: rt.tick,
                    name: "pickup_collected".to_string(),
                    entity: Some(pk_name.clone()),
                    detail: format!("collected pickup '{pk_name}'"),
                });
                rt.events.push(SimEvent {
                    tick: rt.tick,
                    name: format!("pickup_collected:{pk_name}"),
                    entity: Some(pk_name),
                    detail: "pickup collected".to_string(),
                });
            }

            // Triggers
            let mut now_triggers = BTreeSet::new();
            for e in scene.entities.values().filter(|e| {
                e.id != pid
                    && e.visible
                    && !is_root_entity(e)
                    && (e.tags
                        .iter()
                        .any(|t| t.eq_ignore_ascii_case("trigger") || t.eq_ignore_ascii_case("zone"))
                        || e.physics.as_ref().is_some_and(|p| p.is_trigger))
            }) {
                let d = entity_world_pos(e).distance(ppos);
                let he = entity_half_extents(e);
                if d <= he[0].max(he[2]) + 0.35 + 0.25 {
                    now_triggers.insert(e.id.0);
                    if !rt.active_triggers.contains(&e.id.0) {
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: "trigger_entered".to_string(),
                            entity: Some(e.name.clone()),
                            detail: format!("entered trigger '{}'", e.name),
                        });
                        rt.events.push(SimEvent {
                            tick: rt.tick,
                            name: format!("trigger_entered:{}", e.name),
                            entity: Some(e.name.clone()),
                            detail: "trigger entered".to_string(),
                        });
                    }
                }
            }
            rt.active_triggers = now_triggers;

            // Built-in goal-tag win check (only when no scene scripts own win/lose rules).
            // Strictly checks the explicit "goal" tag (never name substring).
            if !scripts_active
                && rt.outcome == PlaytestOutcome::Playing
                && scene.get(pid).is_some_and(|p| p.health.unwrap_or(100.0) > 0.0)
            {
                let cur_ppos = Vec3::from_array(scene.entities[&pid].transform.translation);
                let goal_hit = scene.entities.values().find(|e| {
                    if e.id == pid || !e.visible || is_root_entity(e) {
                        return false;
                    }
                    if !e.tags.iter().any(|t| t.eq_ignore_ascii_case("goal")) {
                        return false;
                    }
                    let gpos = Vec3::from_array(e.transform.translation);
                    let dx = cur_ppos.x - gpos.x;
                    let dz = cur_ppos.z - gpos.z;
                    let dy = (cur_ppos.y - gpos.y).abs();
                    (dx * dx + dz * dz).sqrt() <= rt.goal_radius && dy <= (rt.goal_radius + 1.5)
                });
                if let Some(goal) = goal_hit {
                    let gname = goal.name.clone();
                    rt.outcome = PlaytestOutcome::Won;
                    rt.events.push(SimEvent {
                        tick: rt.tick,
                        name: "goal_reached".to_string(),
                        entity: Some(gname.clone()),
                        detail: format!("player reached goal '{gname}'"),
                    });
                    rt.events.push(SimEvent {
                        tick: rt.tick,
                        name: "win".to_string(),
                        entity: Some(gname),
                        detail: "goal reached".to_string(),
                    });
                }
            }
        }
    }

    // Mirror outcome into scene.game_vars
    match rt.outcome {
        PlaytestOutcome::Won => {
            scene
                .game_vars
                .insert("won".to_string(), GameVarValue::Bool(true));
            scene
                .game_vars
                .insert("playable.won".to_string(), GameVarValue::Bool(true));
        }
        PlaytestOutcome::Lost => {
            scene
                .game_vars
                .insert("lost".to_string(), GameVarValue::Bool(true));
            scene
                .game_vars
                .insert("playable.lost".to_string(), GameVarValue::Bool(true));
        }
        PlaytestOutcome::Playing => {}
    }

    scene.propagate_transforms();
    rt.tick = rt.tick.saturating_add(1);
    rt.elapsed += dt;
    report.elapsed = rt.elapsed;
    report.outcome = rt.outcome;

    Ok(report)
}

/// Advance the world by `seconds` (clamped to `[0.0, 2.0]`) using deterministic fixed sub-steps
/// (`<= FIXED_DT`), calling [`step_sim_tick`] for each sub-step.
pub fn step_sim_duration(
    scene: &mut UnifiedScene,
    parry: &mut ParryPhysicsWorld,
    extra_tris: &[[Vec3; 3]],
    rt: &mut SimRuntimeState,
    input: &SimInput,
    seconds: f32,
) -> Result<SimStepReport, String> {
    let clamped = if seconds.is_finite() {
        seconds.clamp(0.0, 2.0)
    } else {
        0.0
    };
    if clamped <= 0.0 {
        return Ok(SimStepReport {
            ticks: 0,
            elapsed: rt.elapsed,
            outcome: rt.outcome,
            ..Default::default()
        });
    }
    let substeps = ((clamped / FIXED_DT).ceil() as u32).clamp(1, 240);
    let sub_dt = clamped / (substeps as f32);

    let mut total = SimStepReport::default();
    for _ in 0..substeps {
        let rep = step_sim_tick(scene, parry, extra_tris, rt, input, sub_dt)?;
        total.ticks += rep.ticks;
        total.elapsed = rep.elapsed;
        total.contacts += rep.contacts;
        total.scripts_executed += rep.scripts_executed;
        total.logic_graph_nodes_executed += rep.logic_graph_nodes_executed;
        total.player_id = rep.player_id;
        total.player_pos = rep.player_pos;
        total.outcome = rep.outcome;
        total.emitted_actions.extend(rep.emitted_actions);
    }
    Ok(total)
}
