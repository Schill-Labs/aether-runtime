//! `ScriptWorld` over the live simulation: `UnifiedScene` + `ParryPhysicsWorld` + `SimRuntimeState`.
//!
//! One implementation serves the player, PIE and the host. Everything a script mutates is applied
//! directly to the scene and the physics world; deferred work (despawn, script attachment, event
//! delivery) is queued in [`GameplayState`] and drained at fixed points of the tick so the order
//! is deterministic: ascending entity id, then queue order.

use super::physics_events::{overlap_sphere, raycast_solid};
use super::{
    validate_transform, DefinitionKind, EntityId, Event, RayHit, ScriptWorld, TimerId, Transform,
    Value, WorldError, WorldResult,
};
use crate::playtest::SimEvent;
use crate::scene::LogicAction;
use crate::sim::{entity_has_body, register_entity_body, resolve_player_entity, SimInput, SimRuntimeState};
use crate::world_doc::{
    GameVarValue, PrefabEntitySpec, PrefabInstance, ScriptComponentRef, UnifiedEntity, UnifiedScene,
};
use crate::physics_parry::ParryPhysicsWorld;
use glam::Vec3;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Maximum entities a script may grow the scene to.
pub const MAX_ENTITIES: usize = 200_000;
/// Maximum pending event deliveries.
pub const EVENT_QUEUE_CAPACITY: usize = 65_536;
/// Maximum live timers.
pub const TIMER_CAPACITY: usize = 262_144;
/// Diagnostics kept for inspection (oldest are dropped).
pub const DIAGNOSTIC_CAPACITY: usize = 128;
const LOG_CAPACITY: usize = 256;
const ACTION_CAPACITY: usize = 256;
const BROADCAST_CAPACITY: usize = 1024;
/// Tag on a prefab root that routes spawn and despawn through a free list.
pub const POOLED_TAG: &str = "pooled";
/// Tag prefix that attaches a script to a spawned entity (`script:enemies/grunt.luau`).
pub const SCRIPT_TAG_PREFIX: &str = "script:";

/// One reported script or system problem, with its source location.
#[derive(Clone, Debug, PartialEq)]
pub struct ScriptDiagnostic {
    pub tick: u64,
    pub entity: Option<EntityId>,
    /// Script path (`enemies/grunt.luau`) or system name.
    pub source: String,
    pub line: usize,
    pub kind: String,
    pub message: String,
}

impl std::fmt::Display for ScriptDiagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {} ({})", self.source, self.line, self.message, self.kind)
    }
}

/// Counters the tests and benchmarks read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameplayStats {
    pub spawned: u64,
    pub pool_reuses: u64,
    pub despawned: u64,
    pub timers_fired: u64,
    pub events_delivered: u64,
    pub script_errors: u64,
    pub hot_reloads: u64,
}

#[derive(Clone, Debug)]
struct Timer {
    entity: EntityId,
    interval: Option<u32>,
    event: String,
}

struct PoolGroup {
    definition: String,
    members: Vec<EntityId>,
}

/// Deterministic mutable state shared by all scripts and systems of one simulation.
#[derive(Default)]
pub struct GameplayState {
    /// Scripted ticks run so far; the clock for timers.
    pub tick: u64,
    next_timer: u32,
    timers: BTreeMap<TimerId, Timer>,
    due: BTreeMap<u64, Vec<TimerId>>,
    listeners: BTreeMap<String, BTreeSet<EntityId>>,
    queue: VecDeque<Event>,
    pub(crate) dying: BTreeSet<EntityId>,
    pub(crate) pending_attach: Vec<EntityId>,
    /// Entity templates for [`DefinitionKind::Entity`] spawns.
    pub definitions: BTreeMap<String, UnifiedEntity>,
    pool_names: BTreeSet<String>,
    free: BTreeMap<String, Vec<EntityId>>,
    free_members: BTreeSet<EntityId>,
    groups: BTreeMap<EntityId, PoolGroup>,
    next_instance: u32,
    overlaps: BTreeSet<(u64, u64)>,
    /// Sound and weather requests made this tick, for the host to act on.
    pub actions: Vec<LogicAction>,
    broadcast: Vec<(String, Value)>,
    pub diagnostics: VecDeque<ScriptDiagnostic>,
    pub logs: VecDeque<(u64, EntityId, String)>,
    pub stats: GameplayStats,
    /// Entities this runtime inserted into / deleted from the scene (not pool recycling).
    pub(crate) inserted: u64,
    pub(crate) deleted: u64,
    /// Suppress the stderr echo of reported diagnostics (they are still recorded).
    pub quiet_errors: bool,
}

impl GameplayState {
    /// Route spawns of this prefab or definition through a free list, as if its root carried
    /// the `pooled` tag.
    pub fn enable_pooling(&mut self, definition: &str) {
        self.pool_names.insert(definition.to_owned());
    }

    /// Register an entity template spawnable with `aether.spawn_definition(name, transform)`.
    pub fn register_definition(&mut self, name: &str, template: UnifiedEntity) {
        self.definitions.insert(name.to_owned(), template);
    }

    pub fn pending_events(&self) -> usize {
        self.queue.len()
    }

    pub fn live_timers(&self) -> usize {
        self.timers.len()
    }

    pub fn free_pool_entities(&self) -> usize {
        self.free_members.len()
    }

    /// Events emitted with `emit_event` during the current tick, in emission order.
    pub fn emitted_this_tick(&self) -> &[(String, Value)] {
        &self.broadcast
    }

    pub(crate) fn begin_tick(&mut self) {
        self.tick += 1;
        self.actions.clear();
        self.broadcast.clear();
    }

    pub fn report(&mut self, diagnostic: ScriptDiagnostic) {
        self.stats.script_errors += 1;
        if !self.quiet_errors {
            eprintln!("aether script error (tick {}): {diagnostic}", diagnostic.tick);
        }
        if self.diagnostics.len() >= DIAGNOSTIC_CAPACITY {
            self.diagnostics.pop_front();
        }
        self.diagnostics.push_back(diagnostic);
    }

    fn push_event(&mut self, event: Event) -> WorldResult<()> {
        if self.queue.len() >= EVENT_QUEUE_CAPACITY {
            return Err(WorldError("event queue capacity exceeded".into()));
        }
        self.queue.push_back(event);
        Ok(())
    }

    /// Queue an event for one entity directly (overlaps, lifecycle notifications).
    pub fn send(&mut self, entity: EntityId, name: &str, payload: Value) -> WorldResult<()> {
        self.push_event(Event {
            entity,
            name: name.to_owned(),
            payload,
        })
    }

    /// Move every timer that is due this tick into the event queue, in (due tick, timer id) order.
    pub(crate) fn fire_due_timers(&mut self) {
        let tick = self.tick;
        let later = self.due.split_off(&(tick + 1));
        let due = std::mem::replace(&mut self.due, later);
        for (_, ids) in due {
            for id in ids {
                let Some(timer) = self.timers.get(&id) else {
                    continue;
                };
                let event = Event {
                    entity: timer.entity,
                    name: timer.event.clone(),
                    payload: Value::Integer(i64::from(id.0)),
                };
                let interval = timer.interval;
                self.stats.timers_fired += 1;
                // A full queue drops this firing rather than the whole tick.
                let _ = self.push_event(event);
                match interval {
                    Some(interval) => {
                        self.due
                            .entry(tick + u64::from(interval))
                            .or_default()
                            .push(id);
                    }
                    None => {
                        self.timers.remove(&id);
                    }
                }
            }
        }
    }

    pub(crate) fn take_queue(&mut self) -> Vec<Event> {
        self.queue.drain(..).collect()
    }

    pub(crate) fn clear_schedule(&mut self, entity: EntityId) {
        self.timers.retain(|_, timer| timer.entity != entity);
        for subscribers in self.listeners.values_mut() {
            subscribers.remove(&entity);
        }
        self.listeners.retain(|_, subscribers| !subscribers.is_empty());
        self.queue.retain(|event| event.entity != entity);
        self.pending_attach.retain(|&id| id != entity);
    }

    pub(crate) fn take_overlaps(&mut self) -> BTreeSet<(u64, u64)> {
        std::mem::take(&mut self.overlaps)
    }

    pub(crate) fn set_overlaps(&mut self, pairs: BTreeSet<(u64, u64)>) {
        self.overlaps = pairs;
    }
}

/// The live-world implementation of [`ScriptWorld`].
pub struct SimScriptWorld<'a> {
    pub scene: &'a mut UnifiedScene,
    pub parry: &'a mut ParryPhysicsWorld,
    pub rt: &'a mut SimRuntimeState,
    pub state: &'a mut GameplayState,
    pub input: &'a SimInput,
}

fn unknown(entity: EntityId) -> WorldError {
    WorldError(format!("unknown entity {}", entity.0))
}

fn script_tag_path(entity: &UnifiedEntity) -> Option<&str> {
    entity
        .tags
        .iter()
        .find_map(|tag| tag.strip_prefix(SCRIPT_TAG_PREFIX))
        .filter(|path| !path.is_empty())
}

fn game_var_value(value: &GameVarValue) -> Value {
    match value {
        GameVarValue::Bool(value) => Value::Bool(*value),
        GameVarValue::Number(value) => Value::Number(f64::from(*value)),
        GameVarValue::Str(value) => Value::String(value.clone()),
    }
}

fn number_of(value: &Value) -> WorldResult<f32> {
    let number = match value {
        Value::Number(n) => *n as f32,
        Value::Integer(n) => *n as f32,
        _ => return Err(WorldError("expected a number".into())),
    };
    if number.is_finite() {
        Ok(number)
    } else {
        Err(WorldError("expected a finite number".into()))
    }
}

fn bool_of(value: &Value) -> WorldResult<bool> {
    match value {
        Value::Bool(value) => Ok(*value),
        _ => Err(WorldError("expected a boolean".into())),
    }
}

impl<'a> SimScriptWorld<'a> {
    pub fn new(
        scene: &'a mut UnifiedScene,
        parry: &'a mut ParryPhysicsWorld,
        rt: &'a mut SimRuntimeState,
        state: &'a mut GameplayState,
        input: &'a SimInput,
    ) -> Self {
        Self {
            scene,
            parry,
            rt,
            state,
            input,
        }
    }

    fn live(&self, entity: EntityId) -> bool {
        self.scene.entities.contains_key(&entity)
            && !self.state.dying.contains(&entity)
            && !self.state.free_members.contains(&entity)
    }

    /// Reads and writes of an entity's own data work until it is really removed, including
    /// during its `on_destroy`.
    fn present(&self, entity: EntityId) -> WorldResult<()> {
        if self.scene.entities.contains_key(&entity) {
            Ok(())
        } else {
            Err(unknown(entity))
        }
    }

    fn require(&self, entity: EntityId) -> WorldResult<()> {
        if self.live(entity) {
            Ok(())
        } else {
            Err(unknown(entity))
        }
    }

    fn player(&self) -> Option<EntityId> {
        resolve_player_entity(
            self.scene,
            self.input.possess_entity,
            self.rt.player_override.as_deref(),
        )
    }

    /// Entity ids of `root` and all its descendants, parents before children.
    fn subtree(&self, root: EntityId) -> Vec<EntityId> {
        let mut out = vec![root];
        let mut next = 0;
        while next < out.len() {
            if let Some(entity) = self.scene.get(out[next]) {
                out.extend(entity.children.iter().copied());
            }
            next += 1;
            if out.len() > MAX_ENTITIES {
                break;
            }
        }
        out
    }

    /// Templates for a spawn: one entity per prefab entry, or the single registered definition.
    fn templates(
        &mut self,
        kind: DefinitionKind,
        definition: &str,
    ) -> WorldResult<Vec<(UnifiedEntity, Option<usize>)>> {
        match kind {
            DefinitionKind::Entity => {
                let template = self
                    .state
                    .definitions
                    .get(definition)
                    .ok_or_else(|| WorldError(format!("unknown entity definition '{definition}'")))?;
                Ok(vec![(template.clone(), None)])
            }
            DefinitionKind::Prefab => {
                let prefab = self
                    .scene
                    .prefabs
                    .get(definition)
                    .ok_or_else(|| WorldError(format!("unknown prefab '{definition}'")))?;
                if prefab.entities.is_empty() {
                    return Err(WorldError(format!("prefab '{definition}' has no entities")));
                }
                self.state.next_instance = self.state.next_instance.wrapping_add(1);
                let instance = self.state.next_instance;
                let name = prefab.name.clone();
                Ok(prefab
                    .entities
                    .iter()
                    .map(|spec| (entity_from_spec(spec, &name, instance), spec.parent_index))
                    .collect())
            }
        }
    }

    fn is_pooled(&self, definition: &str, root: &UnifiedEntity) -> bool {
        self.state.pool_names.contains(definition) || root.tags.contains(POOLED_TAG)
    }

    fn queue_attach(&mut self, id: EntityId) {
        let Some(entity) = self.scene.get_mut(id) else {
            return;
        };
        if entity.script.is_none() {
            if let Some(path) = script_tag_path(entity).map(str::to_owned) {
                entity.script = Some(ScriptComponentRef {
                    script_id: path.clone(),
                    source_path: Some(path),
                    ..ScriptComponentRef::default()
                });
            }
        }
        if entity.script.as_ref().is_some_and(|script| script.enabled) {
            self.state.pending_attach.push(id);
        }
    }

    fn spawn_inner(
        &mut self,
        kind: DefinitionKind,
        definition: &str,
        transform: Transform,
    ) -> WorldResult<EntityId> {
        validate_transform(transform)?;
        let templates = self.templates(kind, definition)?;
        let pooled = self.is_pooled(definition, &templates[0].0);
        if pooled {
            if let Some(root) = self.state.free.get_mut(definition).and_then(Vec::pop) {
                return self.reuse(root, templates, transform);
            }
        }
        if self.scene.entities.len() + templates.len() > MAX_ENTITIES {
            return Err(WorldError("entity capacity exceeded".into()));
        }
        let mut ids = Vec::with_capacity(templates.len());
        for (index, (mut entity, _)) in templates.iter().cloned().enumerate() {
            entity.id = EntityId(0);
            entity.parent = None;
            entity.children.clear();
            if index == 0 {
                entity.transform = transform;
            }
            ids.push(self.scene.insert_entity(entity));
            self.state.inserted += 1;
        }
        for (index, (_, parent)) in templates.iter().enumerate() {
            if let Some(parent) = parent.and_then(|p| ids.get(p).copied()) {
                self.scene.reparent(ids[index], Some(parent));
            }
        }
        for &id in &ids {
            if let Some(entity) = self.scene.get(id) {
                register_entity_body(self.parry, entity);
            }
            self.queue_attach(id);
        }
        let root = ids[0];
        if pooled {
            self.state.groups.insert(
                root,
                PoolGroup {
                    definition: definition.to_owned(),
                    members: ids,
                },
            );
        }
        self.state.stats.spawned += 1;
        Ok(root)
    }

    /// Re-initialise a released pool group in place and make it live again.
    fn reuse(
        &mut self,
        root: EntityId,
        templates: Vec<(UnifiedEntity, Option<usize>)>,
        transform: Transform,
    ) -> WorldResult<EntityId> {
        let members = self
            .state
            .groups
            .get(&root)
            .map(|group| group.members.clone())
            .ok_or_else(|| unknown(root))?;
        for (index, (&id, (template, _))) in members.iter().zip(templates).enumerate() {
            self.state.free_members.remove(&id);
            if let Some(entity) = self.scene.get_mut(id) {
                let (parent, children) = (entity.parent, std::mem::take(&mut entity.children));
                *entity = template;
                entity.id = id;
                entity.parent = parent;
                entity.children = children;
                if index == 0 {
                    entity.transform = transform;
                }
            }
            if let Some(entity) = self.scene.get(id) {
                register_entity_body(self.parry, entity);
            }
            self.queue_attach(id);
        }
        self.state.stats.pool_reuses += 1;
        Ok(root)
    }

    /// Run every queued despawn: `on_destroy` while the entity still exists, then remove it (or
    /// return it to its pool). `destroy` is called once per scripted entity of each subtree.
    pub fn flush_despawns(&mut self, mut destroy: impl FnMut(&mut Self, EntityId)) {
        for _ in 0..8 {
            let batch: Vec<EntityId> = std::mem::take(&mut self.state.dying).into_iter().collect();
            if batch.is_empty() {
                return;
            }
            for root in batch {
                if !self.scene.entities.contains_key(&root) {
                    continue;
                }
                let tree = self.subtree(root);
                for &id in &tree {
                    destroy(self, id);
                    self.state.clear_schedule(id);
                }
                self.finish_removal(root, &tree);
            }
        }
        // Cascading despawns past the round limit finish next tick.
    }

    fn finish_removal(&mut self, root: EntityId, tree: &[EntityId]) {
        self.state.stats.despawned += 1;
        let pooled = self.state.groups.get(&root).map(|group| group.definition.clone());
        for &id in tree.iter().rev() {
            self.parry.remove_entity(id.0);
            if pooled.is_some() {
                if let Some(entity) = self.scene.get_mut(id) {
                    entity.visible = false;
                    entity.script = None;
                }
                self.state.free_members.insert(id);
            } else {
                self.scene.delete(id);
                self.state.deleted += 1;
            }
        }
        if let Some(definition) = pooled {
            self.state.free.entry(definition).or_default().push(root);
        }
    }

    /// Diff this tick's overlaps against the last and queue begin/end events for both sides.
    pub fn dispatch_overlaps(&mut self) {
        let player = self.player();
        let now = super::physics_events::overlap_pairs(self.parry, self.scene, player);
        let before = self.state.take_overlaps();
        let names = |entity: u64| {
            self.scene
                .get(EntityId(entity))
                .map(|e| e.name.clone())
                .unwrap_or_default()
        };
        let mut notices: Vec<(bool, u64, u64)> = Vec::new();
        notices.extend(now.difference(&before).map(|&(t, o)| (true, t, o)));
        notices.extend(before.difference(&now).map(|&(t, o)| (false, t, o)));
        for &(begin, trigger, other) in &notices {
            let name = if begin { "overlap_begin" } else { "overlap_end" };
            let sim_name = if begin { "trigger_begin" } else { "trigger_exited" };
            let trigger_name = names(trigger);
            let payload = |entity: u64| {
                Value::Map([("other".to_owned(), Value::Entity(EntityId(entity)))].into())
            };
            let _ = self.state.send(EntityId(trigger), name, payload(other));
            let _ = self.state.send(EntityId(other), name, payload(trigger));
            self.rt.push_event(SimEvent {
                tick: self.rt.tick,
                name: sim_name.to_owned(),
                entity: Some(trigger_name.clone()),
                detail: format!("{sim_name} '{trigger_name}' with entity {other}"),
            });
        }
        self.state.set_overlaps(now);
    }
}

fn entity_from_spec(spec: &PrefabEntitySpec, prefab: &str, instance: u32) -> UnifiedEntity {
    let mut entity = UnifiedEntity::new(EntityId(0), spec.name.clone());
    entity.transform = spec.transform;
    entity.tags = spec.tags.clone();
    entity.mesh = spec.mesh.clone();
    entity.material = spec.material;
    entity.light = spec.light;
    entity.physics = spec.physics.clone();
    entity.prefab_instance = Some(PrefabInstance {
        prefab_name: prefab.to_owned(),
        instance_index: instance,
        overrides: BTreeMap::new(),
    });
    entity
}

impl ScriptWorld for SimScriptWorld<'_> {
    fn entity_exists(&self, entity: EntityId) -> bool {
        self.live(entity)
    }

    fn find_entity(&self, name: &str) -> Option<EntityId> {
        self.scene
            .entities
            .values()
            .find(|e| e.name == name && self.live(e.id))
            .map(|e| e.id)
    }

    fn entities_with_tag(&self, tag: &str) -> Vec<EntityId> {
        self.scene
            .entities
            .values()
            .filter(|e| {
                e.tags.iter().any(|t| t.eq_ignore_ascii_case(tag)) && self.live(e.id)
            })
            .map(|e| e.id)
            .collect()
    }

    fn transform(&self, entity: EntityId) -> WorldResult<Transform> {
        self.present(entity)?;
        Ok(self.scene.entities[&entity].transform)
    }

    fn set_transform(&mut self, entity: EntityId, transform: Transform) -> WorldResult<()> {
        validate_transform(transform)?;
        self.present(entity)?;
        let Some(target) = self.scene.get_mut(entity) else {
            return Err(unknown(entity));
        };
        target.transform = transform;
        let needs_body = entity_has_body(target);
        if needs_body {
            self.parry.set_entity_position(entity.0, transform.translation);
        }
        Ok(())
    }

    fn read_field(&self, entity: EntityId, component: &str, field: &str) -> WorldResult<Value> {
        self.present(entity)?;
        let target = &self.scene.entities[&entity];
        let missing = || WorldError(format!("unknown field {component}.{field}"));
        Ok(match (component, field) {
            ("health", "current") => Value::Number(f64::from(target.health.unwrap_or(100.0))),
            ("health", "max") => Value::Number(f64::from(target.max_health.unwrap_or(100.0))),
            ("entity", "visible") => Value::Bool(target.visible),
            ("entity", "name") => Value::String(target.name.clone()),
            ("light", "intensity") => {
                Value::Number(f64::from(target.light.as_ref().ok_or_else(missing)?.intensity))
            }
            ("audio", "volume") => {
                Value::Number(f64::from(target.audio.as_ref().ok_or_else(missing)?.volume))
            }
            ("audio", "pitch") => {
                Value::Number(f64::from(target.audio.as_ref().ok_or_else(missing)?.pitch))
            }
            ("audio", "looping") => Value::Bool(target.audio.as_ref().ok_or_else(missing)?.looping),
            ("vars", name) => Value::Number(f64::from(
                *target
                    .script
                    .as_ref()
                    .and_then(|script| script.vars.get(name))
                    .ok_or_else(missing)?,
            )),
            _ => return Err(missing()),
        })
    }

    fn write_field(
        &mut self,
        entity: EntityId,
        component: &str,
        field: &str,
        value: Value,
    ) -> WorldResult<()> {
        self.present(entity)?;
        let wrong = || WorldError(format!("wrong type for {component}.{field}"));
        let missing = || WorldError(format!("unknown field {component}.{field}"));
        let target = self.scene.get_mut(entity).ok_or_else(|| unknown(entity))?;
        match (component, field) {
            ("health", "current") => target.health = Some(number_of(&value)?.max(0.0)),
            ("health", "max") => target.max_health = Some(number_of(&value)?.max(0.0)),
            ("entity", "visible") => {
                let visible = bool_of(&value)?;
                target.visible = visible;
                let solid = visible && !target.physics.as_ref().is_some_and(|p| p.is_trigger);
                self.parry.set_entity_solid(entity.0, solid);
            }
            ("light", "intensity") => {
                target.light.as_mut().ok_or_else(missing)?.intensity = number_of(&value)?;
            }
            ("audio", "volume") => {
                target.audio.as_mut().ok_or_else(missing)?.volume = number_of(&value)?.max(0.0);
            }
            ("audio", "pitch") => {
                target.audio.as_mut().ok_or_else(missing)?.pitch = number_of(&value)?.max(0.0);
            }
            ("audio", "looping") => target.audio.as_mut().ok_or_else(missing)?.looping = bool_of(&value)?,
            ("vars", name) => {
                let number = number_of(&value).map_err(|_| wrong())?;
                target
                    .script
                    .as_mut()
                    .ok_or_else(missing)?
                    .vars
                    .insert(name.to_owned(), number);
            }
            _ => return Err(missing()),
        }
        Ok(())
    }

    fn spawn(
        &mut self,
        kind: DefinitionKind,
        definition: &str,
        transform: Transform,
    ) -> WorldResult<EntityId> {
        self.spawn_inner(kind, definition, transform)
    }

    fn despawn(&mut self, entity: EntityId) -> WorldResult<()> {
        if self.state.dying.contains(&entity) {
            return Ok(());
        }
        self.require(entity)?;
        self.state.dying.insert(entity);
        Ok(())
    }

    fn raycast(
        &self,
        origin: Vec3,
        direction: Vec3,
        max_distance: f32,
    ) -> WorldResult<Option<RayHit>> {
        raycast_solid(self.parry, origin, direction, max_distance)
    }

    fn overlap(&self, center: Vec3, radius: f32) -> WorldResult<Vec<EntityId>> {
        let player = resolve_player_entity(
            self.scene,
            self.input.possess_entity,
            self.rt.player_override.as_deref(),
        );
        Ok(overlap_sphere(self.parry, self.scene, player, center, radius)
            .into_iter()
            .filter(|&id| self.live(id))
            .collect())
    }

    fn emit(&mut self, name: &str, payload: Value) -> WorldResult<()> {
        if self.state.broadcast.len() < BROADCAST_CAPACITY {
            self.state.broadcast.push((name.to_owned(), payload.clone()));
        }
        let subscribers: Vec<EntityId> = self
            .state
            .listeners
            .get(name)
            .map(|set| set.iter().copied().collect())
            .unwrap_or_default();
        for entity in subscribers {
            self.state.push_event(Event {
                entity,
                name: name.to_owned(),
                payload: payload.clone(),
            })?;
        }
        Ok(())
    }

    fn listen(&mut self, entity: EntityId, name: &str) -> WorldResult<()> {
        self.require(entity)?;
        if name.is_empty() || name.len() > 128 {
            return Err(WorldError("event names are 1 to 128 bytes".into()));
        }
        self.state
            .listeners
            .entry(name.to_owned())
            .or_default()
            .insert(entity);
        Ok(())
    }

    fn set_timer(
        &mut self,
        entity: EntityId,
        ticks: u32,
        repeating: bool,
        event: &str,
    ) -> WorldResult<TimerId> {
        self.require(entity)?;
        if ticks == 0 {
            return Err(WorldError("expected a positive timer interval".into()));
        }
        if self.state.timers.len() >= TIMER_CAPACITY {
            return Err(WorldError("timer capacity exceeded".into()));
        }
        self.state.next_timer = self
            .state
            .next_timer
            .checked_add(1)
            .ok_or_else(|| WorldError("timer ids exhausted".into()))?;
        let id = TimerId(self.state.next_timer);
        self.state.timers.insert(
            id,
            Timer {
                entity,
                interval: repeating.then_some(ticks),
                event: event.to_owned(),
            },
        );
        let due = self.state.tick + u64::from(ticks);
        self.state.due.entry(due).or_default().push(id);
        Ok(id)
    }

    fn cancel_timer(&mut self, entity: EntityId, timer: TimerId) -> bool {
        match self.state.timers.get(&timer) {
            Some(existing) if existing.entity == entity => {
                self.state.timers.remove(&timer);
                true
            }
            _ => false,
        }
    }

    fn clear_script_schedule(&mut self, entity: EntityId) {
        self.state.clear_schedule(entity);
    }

    fn game_var(&self, name: &str) -> Value {
        self.scene
            .game_vars
            .get(name)
            .map_or(Value::Nil, game_var_value)
    }

    fn set_game_var(&mut self, name: &str, value: Value) -> WorldResult<()> {
        if name.trim().is_empty() {
            return Err(WorldError("game variable names cannot be empty".into()));
        }
        let converted = match value {
            Value::Nil => {
                self.scene.game_vars.remove(name);
                return Ok(());
            }
            Value::Bool(value) => GameVarValue::Bool(value),
            Value::Number(_) | Value::Integer(_) => GameVarValue::Number(number_of(&value)?),
            Value::String(value) => GameVarValue::Str(value),
            _ => {
                return Err(WorldError(
                    "game variables hold booleans, numbers or strings".into(),
                ))
            }
        };
        self.scene.game_vars.insert(name.to_owned(), converted);
        Ok(())
    }

    fn input_action(&self, _entity: EntityId, action: &str) -> f32 {
        let axis = self.input.move_axis.unwrap_or([0.0, 0.0]);
        match action {
            "move_x" => axis[0].clamp(-1.0, 1.0),
            "move_y" => axis[1].clamp(-1.0, 1.0),
            "jump" if self.input.jump => 1.0,
            _ if self.input.keys.contains(action) => 1.0,
            _ => 0.0,
        }
    }

    fn log(&mut self, entity: EntityId, message: &str) -> WorldResult<()> {
        if self.state.logs.len() >= LOG_CAPACITY {
            self.state.logs.pop_front();
        }
        self.state
            .logs
            .push_back((self.state.tick, entity, message.chars().take(512).collect()));
        Ok(())
    }

    fn random(&mut self) -> f64 {
        f64::from(self.rt.rng.next_f32())
    }

    fn apply_impulse(&mut self, entity: EntityId, impulse: Vec3) -> WorldResult<()> {
        self.require(entity)?;
        if self.parry.apply_entity_impulse(entity.0, impulse.to_array()) {
            Ok(())
        } else {
            Err(WorldError(format!("entity {} has no dynamic body", entity.0)))
        }
    }

    fn play_sound(&mut self, preset: &str) -> WorldResult<()> {
        if self.state.actions.len() < ACTION_CAPACITY {
            self.state.actions.push(LogicAction::PlaySound {
                preset: preset.to_owned(),
            });
        }
        Ok(())
    }

    fn set_weather(&mut self, preset: &str) -> WorldResult<()> {
        if self.state.actions.len() < ACTION_CAPACITY {
            self.state.actions.push(LogicAction::SetWeather {
                preset: preset.to_owned(),
            });
        }
        Ok(())
    }
}
