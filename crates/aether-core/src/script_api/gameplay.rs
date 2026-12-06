//! The gameplay runtime the simulation owns: Luau scripts attached to entities, the timer wheel,
//! event queue, spawn and despawn handling, hot reload, and the ordered system registry.
//!
//! One instance lives in [`SimRuntimeState::gameplay`](crate::sim::SimRuntimeState). `sim.rs`
//! calls the stage functions at fixed points of every tick (see `docs/scripting/SYSTEMS.md`):
//!
//! ```text
//! PreScripts systems -> scripts (start, timers, on_tick, events) -> PostScripts systems
//!   -> character controller + physics -> overlap events -> PostPhysics systems
//!   -> gameplay state (hazards, pickups) -> Late systems
//! ```
//!
//! Nothing here can fail a tick. A script error is recorded with its source location, the failing
//! instance is parked until its file is edited, and the rest of the world keeps running.

use super::sim_world::{GameplayState, ScriptDiagnostic, SimScriptWorld};
use super::{DefinitionKind, Event, ScriptWorld, Transform};
use crate::physics_parry::ParryPhysicsWorld;
use crate::playtest::SimEvent;
use crate::scene::LogicAction;
use crate::script_luau::{Limits, LuauRuntime, ScriptError, ScriptProject};
use crate::sim::{SimInput, SimRuntimeState};
use crate::world_doc::{EntityId, ScriptComponentRef, UnifiedScene};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

/// Event delivery rounds per tick. Events emitted by handlers wait for the next round; whatever
/// is still queued after the last round is delivered next tick, so a feedback loop costs a
/// bounded amount of work per tick instead of hanging it.
pub const EVENT_ROUNDS_PER_TICK: usize = 8;
const SETTLE_ROUNDS: usize = 4;

/// Where in the tick a system runs. Phases run in the order listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SystemPhase {
    /// Before any script hook. Inputs for gameplay (perception, ability input).
    PreScripts,
    /// After script hooks and event delivery, before physics. Decisions that act on the world.
    PostScripts,
    /// After physics and overlap events. Reactions to where things ended up.
    PostPhysics,
    /// End of tick, before transforms propagate. Bookkeeping and presentation hooks.
    Late,
}

impl SystemPhase {
    pub const ALL: [Self; 4] = [
        Self::PreScripts,
        Self::PostScripts,
        Self::PostPhysics,
        Self::Late,
    ];
}

/// Everything a system may touch during its slot in the tick.
pub struct SystemContext<'a> {
    pub scene: &'a mut UnifiedScene,
    pub parry: &'a mut ParryPhysicsWorld,
    /// Simulation state. `rt.gameplay` is empty while a system runs; use [`Self::state`].
    pub rt: &'a mut SimRuntimeState,
    pub state: &'a mut GameplayState,
    pub input: &'a SimInput,
    pub dt: f32,
    pub phase: SystemPhase,
}

impl SystemContext<'_> {
    /// The same `ScriptWorld` scripts use, so a system spawns, despawns, emits and queries
    /// exactly as a script would.
    pub fn world(&mut self) -> SimScriptWorld<'_> {
        SimScriptWorld::new(self.scene, self.parry, self.rt, self.state, self.input)
    }
}

/// A unit of game logic that runs once per tick in a fixed slot.
pub trait SimSystem: Send {
    fn tick(&mut self, ctx: &mut SystemContext<'_>) -> Result<(), String>;
}

impl<F> SimSystem for F
where
    F: FnMut(&mut SystemContext<'_>) -> Result<(), String> + Send,
{
    fn tick(&mut self, ctx: &mut SystemContext<'_>) -> Result<(), String> {
        self(ctx)
    }
}

#[derive(Clone)]
struct RegisteredSystem {
    name: String,
    phase: SystemPhase,
    order: i32,
    sequence: u64,
    system: Arc<Mutex<Box<dyn SimSystem>>>,
}

/// File identity used to notice edits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    modified: Option<SystemTime>,
    len: u64,
}

fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = std::fs::metadata(path).ok()?;
    meta.is_file().then(|| Stamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

fn fnv(text: &str) -> u32 {
    let mut hash = 0x811c_9dc5_u32;
    for byte in text.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Where script sources come from and how edits are noticed.
#[derive(Clone, Debug, Default)]
struct SourceTracker {
    root: Option<PathBuf>,
    /// Module path -> file that provides it. Polled for edits.
    files: BTreeMap<String, (PathBuf, Option<Stamp>)>,
    /// Sources supplied from memory (a pak, tests). Never polled.
    memory: BTreeSet<String>,
}

/// Outcome of one hot reload, kept for inspection and tests.
#[derive(Clone, Debug, PartialEq)]
pub struct ReloadRecord {
    pub path: String,
    pub instances: usize,
    pub preserved_state: usize,
    pub reset_state: usize,
    pub micros: u128,
    pub error: Option<String>,
}

/// Counts of work done by the last scripted tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TickTally {
    pub scripts_ticked: usize,
    pub events_delivered: usize,
    pub errors: usize,
}

/// The gameplay runtime. See the module docs.
pub struct GameplayRuntime {
    luau: Option<LuauRuntime>,
    limits: Limits,
    pub state: GameplayState,
    sources: SourceTracker,
    systems: Vec<RegisteredSystem>,
    next_sequence: u64,
    /// Instances parked after an error until their module is edited.
    faulted: BTreeSet<EntityId>,
    /// Entities whose attach or `on_start` failed; retried after a successful reload.
    failed_attach: BTreeSet<EntityId>,
    rescan: bool,
    scanned_len: usize,
    seen_inserted: u64,
    seen_deleted: u64,
    /// Run the hot-reload check every this many ticks (0 disables it).
    pub reload_poll_ticks: u32,
    rounds_left: usize,
    pub reloads: Vec<ReloadRecord>,
    pub last_tally: TickTally,
}

impl Default for GameplayRuntime {
    fn default() -> Self {
        Self {
            luau: None,
            limits: Limits::default(),
            state: GameplayState::default(),
            sources: SourceTracker::default(),
            systems: Vec::new(),
            next_sequence: 0,
            faulted: BTreeSet::new(),
            failed_attach: BTreeSet::new(),
            rescan: true,
            scanned_len: 0,
            seen_inserted: 0,
            seen_deleted: 0,
            reload_poll_ticks: 15,
            rounds_left: EVENT_ROUNDS_PER_TICK,
            reloads: Vec::new(),
            last_tally: TickTally::default(),
        }
    }
}

impl fmt::Debug for GameplayRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameplayRuntime")
            .field("scripts", &self.script_count())
            .field("systems", &self.systems.len())
            .field("tick", &self.state.tick)
            .finish()
    }
}

/// Cloning a simulation state keeps its registered systems and source configuration but starts
/// the script world afresh: Luau state cannot be duplicated, so scripts re-attach and run
/// `on_start` again on the first tick of the clone.
impl Clone for GameplayRuntime {
    fn clone(&self) -> Self {
        Self {
            systems: self.systems.clone(),
            sources: SourceTracker {
                root: self.sources.root.clone(),
                ..SourceTracker::default()
            },
            limits: self.limits,
            next_sequence: self.next_sequence,
            reload_poll_ticks: self.reload_poll_ticks,
            ..Self::default()
        }
    }
}

fn diagnostic(tick: u64, entity: Option<EntityId>, error: &ScriptError) -> ScriptDiagnostic {
    ScriptDiagnostic {
        tick,
        entity,
        source: error.path.clone(),
        line: error.line,
        kind: format!("{:?}", error.kind),
        message: error.message.clone(),
    }
}

impl GameplayRuntime {
    // ---- configuration ----

    /// Directory scripts are read from. Entity `source_path`s resolve against it; every `.luau`
    /// file below it is loaded so `require` works, and edits to any of them hot-reload.
    pub fn set_script_root(&mut self, root: impl Into<PathBuf>) {
        self.sources.root = Some(root.into());
        self.luau = None;
        self.sources.files.clear();
        self.rescan = true;
    }

    pub fn script_root(&self) -> Option<&Path> {
        self.sources.root.as_deref()
    }

    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
        self.luau = None;
        self.rescan = true;
    }

    /// Supply a script from memory (a pak entry, a test). Replaces the module and hot-reloads
    /// every instance that loaded it.
    pub fn add_source(&mut self, path: &str, source: &str) -> Result<(), ScriptError> {
        let runtime = self.luau_mut()?;
        let key = if path.ends_with(".luau") {
            path.to_owned()
        } else {
            format!("{path}.luau")
        };
        let affected = runtime.affected_by(&key);
        let started = Instant::now();
        let report = runtime.reload_file(&key, source)?;
        let micros = started.elapsed().as_micros();
        self.sources.memory.insert(key.clone());
        for id in &affected {
            self.faulted.remove(id);
        }
        let retry: Vec<EntityId> = std::mem::take(&mut self.failed_attach).into_iter().collect();
        self.state.pending_attach.extend(retry);
        self.record_reload(&key, &report, micros, None);
        self.rescan = true;
        Ok(())
    }

    pub fn script_count(&self) -> usize {
        self.luau.as_ref().map_or(0, LuauRuntime::script_count)
    }

    pub fn is_faulted(&self, entity: EntityId) -> bool {
        self.faulted.contains(&entity)
    }

    pub fn script_memory_bytes(&self) -> usize {
        self.luau.as_ref().map_or(0, LuauRuntime::used_memory)
    }

    /// Force the next tick to look for newly attached script components.
    pub fn request_rescan(&mut self) {
        self.rescan = true;
    }

    /// Drop all script instances and world state, keeping systems and source configuration.
    pub fn reset_world_state(&mut self) {
        let systems = std::mem::take(&mut self.systems);
        let sources = SourceTracker {
            root: self.sources.root.clone(),
            ..SourceTracker::default()
        };
        let (limits, next, poll) = (self.limits, self.next_sequence, self.reload_poll_ticks);
        *self = Self {
            systems,
            sources,
            limits,
            next_sequence: next,
            reload_poll_ticks: poll,
            ..Self::default()
        };
    }

    // ---- systems ----

    /// Register a system. Within a phase systems run by ascending `order`, ties broken by
    /// registration order. Names are unique.
    pub fn register_system(
        &mut self,
        name: &str,
        phase: SystemPhase,
        order: i32,
        system: impl SimSystem + 'static,
    ) -> Result<(), String> {
        if name.is_empty() || self.systems.iter().any(|s| s.name == name) {
            return Err(format!("system '{name}' is empty or already registered"));
        }
        let sequence = self.next_sequence;
        self.next_sequence += 1;
        self.systems.push(RegisteredSystem {
            name: name.to_owned(),
            phase,
            order,
            sequence,
            system: Arc::new(Mutex::new(Box::new(system))),
        });
        self.systems.sort_by_key(|s| (s.phase, s.order, s.sequence));
        Ok(())
    }

    pub fn unregister_system(&mut self, name: &str) -> bool {
        let before = self.systems.len();
        self.systems.retain(|s| s.name != name);
        self.systems.len() != before
    }

    /// Registered systems in execution order.
    pub fn system_order(&self) -> Vec<(SystemPhase, i32, String)> {
        self.systems
            .iter()
            .map(|s| (s.phase, s.order, s.name.clone()))
            .collect()
    }

    // ---- script world ----

    fn luau_mut(&mut self) -> Result<&mut LuauRuntime, ScriptError> {
        if self.luau.is_none() {
            // Stamp before reading so an edit during startup is seen as a change.
            self.sources.files.clear();
            if let Some(root) = self.sources.root.clone() {
                collect_files(&root, &root, &mut self.sources.files);
            }
            let project = match &self.sources.root {
                Some(root) if root.is_dir() => ScriptProject::from_directory(root)?,
                _ => ScriptProject::default(),
            };
            self.luau = Some(LuauRuntime::new(project, self.limits)?);
        }
        Ok(self.luau.as_mut().expect("runtime was just created"))
    }

    fn record_reload(
        &mut self,
        path: &str,
        report: &crate::script_luau::ReloadReport,
        micros: u128,
        error: Option<String>,
    ) {
        self.state.stats.hot_reloads += 1;
        self.reloads.push(ReloadRecord {
            path: path.to_owned(),
            instances: report.preserved_state.len() + report.reset_state.len(),
            preserved_state: report.preserved_state.len(),
            reset_state: report.reset_state.len(),
            micros,
            error,
        });
        if self.reloads.len() > 64 {
            self.reloads.remove(0);
        }
    }

    /// Module key and optional disk file for an entity's script component.
    fn module_for(&self, script: &ScriptComponentRef) -> (String, Option<PathBuf>) {
        let raw = script
            .source_path
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .unwrap_or(&script.script_id)
            .replace('\\', "/");
        let raw = raw.strip_prefix("./").unwrap_or(&raw).to_owned();
        let with_suffix = |name: String| {
            if name.ends_with(".luau") {
                name
            } else {
                format!("{name}.luau")
            }
        };
        let path = Path::new(&raw);
        let absolute = path.is_absolute() || raw.chars().nth(1) == Some(':');
        if absolute {
            if let Some(root) = &self.sources.root {
                if let Ok(relative) = path.strip_prefix(root) {
                    let key = with_suffix(relative.to_string_lossy().replace('\\', "/"));
                    let file = root.join(&key);
                    return (key, Some(file));
                }
            }
            let name = path
                .file_name()
                .map_or_else(|| "script".to_owned(), |n| n.to_string_lossy().into_owned());
            let parent = path.parent().map_or(String::new(), |p| p.to_string_lossy().into_owned());
            let key = format!("external/{:08x}_{}", fnv(&parent), with_suffix(name));
            (key, Some(PathBuf::from(&raw)))
        } else {
            let key = with_suffix(raw);
            let file = self
                .sources
                .root
                .as_ref()
                .map_or_else(|| PathBuf::from(&key), |root| root.join(&key));
            (key, Some(file))
        }
    }

    // ---- the tick ----

    /// Look for edited script files and restage the instances that loaded them.
    fn poll_hot_reload(&mut self) {
        if self.luau.is_none() {
            return;
        }
        let mut seen = BTreeMap::new();
        if let Some(root) = self.sources.root.clone() {
            collect_files(&root, &root, &mut seen);
        }
        // Files outside the root are tracked one by one.
        for (key, (path, _)) in &self.sources.files {
            if !seen.contains_key(key) && path.is_absolute() && stamp_of(path).is_some() {
                seen.insert(key.clone(), (path.clone(), stamp_of(path)));
            }
        }
        let changed: Vec<(String, PathBuf)> = seen
            .iter()
            .filter(|(key, (_, stamp))| {
                self.sources.files.get(*key).map(|(_, old)| old) != Some(stamp)
            })
            .map(|(key, (path, _))| (key.clone(), path.clone()))
            .collect();
        self.sources.files = seen;
        let mut reloaded = false;
        for (key, file) in changed {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let started = Instant::now();
            let tick = self.state.tick;
            let Some(runtime) = self.luau.as_mut() else {
                continue;
            };
            let affected = runtime.affected_by(&key);
            let result = runtime.reload_file(&key, text.as_str());
            let micros = started.elapsed().as_micros();
            match result {
                Ok(report) => {
                    reloaded = true;
                    for id in &affected {
                        self.faulted.remove(id);
                    }
                    self.record_reload(&key, &report, micros, None);
                }
                Err(error) => {
                    let empty = crate::script_luau::ReloadReport::default();
                    self.record_reload(&key, &empty, micros, Some(error.to_string()));
                    self.state.report(diagnostic(tick, None, &error));
                }
            }
        }
        if reloaded {
            let retry: Vec<EntityId> = std::mem::take(&mut self.failed_attach).into_iter().collect();
            self.state.pending_attach.extend(retry);
        }
    }

    /// `true` when the scene's entity count differs from what this runtime's own spawns and
    /// despawns explain, i.e. something else (editor, agent) added or removed entities.
    fn external_change(&self, scene: &UnifiedScene) -> bool {
        let expected = self.scanned_len as i64 + self.state.inserted as i64
            - self.seen_inserted as i64
            - (self.state.deleted as i64 - self.seen_deleted as i64);
        self.rescan || scene.entities.len() as i64 != expected
    }

    fn mark_scanned(&mut self, scene: &UnifiedScene) {
        self.rescan = false;
        self.scanned_len = scene.entities.len();
        self.seen_inserted = self.state.inserted;
        self.seen_deleted = self.state.deleted;
    }

    /// Queue every entity with an enabled script component that has no instance yet.
    fn scan_attachments(&mut self, scene: &UnifiedScene) {
        let luau = self.luau.as_ref();
        for entity in scene.entities.values() {
            let wants = entity.script.as_ref().is_some_and(|s| s.enabled);
            if wants
                && !luau.is_some_and(|l| l.has_script(entity.id))
                && !self.failed_attach.contains(&entity.id)
                && !self.state.dying.contains(&entity.id)
            {
                self.state.pending_attach.push(entity.id);
            }
        }
    }

    fn fault(&mut self, rt: &mut SimRuntimeState, entity: EntityId, error: &ScriptError) {
        let report = diagnostic(self.state.tick, Some(entity), error);
        rt.push_event(SimEvent {
            tick: rt.tick,
            name: "script_error".to_owned(),
            entity: Some(entity.0.to_string()),
            detail: report.to_string(),
        });
        self.state.report(report);
        self.last_tally.errors += 1;
        self.faulted.insert(entity);
    }

    /// Attach and start every queued entity, including ones spawned by earlier `on_start` hooks.
    fn start_pending(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
    ) {
        for _ in 0..SETTLE_ROUNDS {
            if self.state.pending_attach.is_empty() {
                return;
            }
            let mut batch = std::mem::take(&mut self.state.pending_attach);
            batch.sort();
            batch.dedup();
            let mut to_start = Vec::with_capacity(batch.len());
            for id in batch {
                let Some(script) = scene.get(id).and_then(|e| e.script.clone()) else {
                    continue;
                };
                if !script.enabled || self.state.dying.contains(&id) {
                    continue;
                }
                if self.luau.as_ref().is_some_and(|l| l.has_script(id)) {
                    continue;
                }
                let (key, file) = self.module_for(&script);
                let attached = self.attach(id, &key, file.as_deref());
                match attached {
                    Ok(()) => to_start.push(id),
                    Err(error) => {
                        self.failed_attach.insert(id);
                        let report = diagnostic(self.state.tick, Some(id), &error);
                        self.state.report(report);
                        self.last_tally.errors += 1;
                    }
                }
            }
            let Some(luau) = self.luau.as_mut() else {
                return;
            };
            let mut world = SimScriptWorld::new(scene, parry, rt, &mut self.state, input);
            let failures = luau.start_batch(&mut world, &to_start);
            for (entity, error) in failures {
                self.failed_attach.insert(entity);
                let report = diagnostic(self.state.tick, Some(entity), &error);
                self.state.report(report);
                self.last_tally.errors += 1;
            }
            self.settle_despawns(scene, parry, rt, input);
        }
    }

    fn attach(&mut self, id: EntityId, key: &str, file: Option<&Path>) -> Result<(), ScriptError> {
        let known_file = self.sources.files.contains_key(key);
        let runtime = self.luau_mut()?;
        if !runtime.has_source(key) {
            // Not in the project snapshot: read it from disk (outside the root, or new).
            let Some(file) = file else {
                return Err(ScriptError {
                    path: key.to_owned(),
                    line: 1,
                    kind: crate::script_luau::ErrorKind::Configuration,
                    message: "script source not found".to_owned(),
                });
            };
            let text = std::fs::read_to_string(file).map_err(|error| ScriptError {
                path: key.to_owned(),
                line: 1,
                kind: crate::script_luau::ErrorKind::Configuration,
                message: format!("cannot read script '{}' ({})", file.display(), error.kind()),
            })?;
            runtime.reload_file(key, text.as_str())?;
            self.sources
                .files
                .insert(key.to_owned(), (file.to_path_buf(), stamp_of(file)));
        } else if !known_file {
            if let Some(file) = file {
                if self.sources.memory.contains(key) {
                    // memory sources are not polled
                } else if file.is_file() {
                    self.sources
                        .files
                        .insert(key.to_owned(), (file.to_path_buf(), stamp_of(file)));
                }
            }
        }
        self.luau_mut()?.attach(id, key)
    }

    /// Run queued despawns: `on_destroy` for every scripted entity in the removed subtrees.
    fn settle_despawns(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
    ) {
        if self.state.dying.is_empty() {
            return;
        }
        let tick = self.state.tick;
        let mut errors = Vec::new();
        let mut world = SimScriptWorld::new(scene, parry, rt, &mut self.state, input);
        let luau = &mut self.luau;
        world.flush_despawns(|world, id| {
            if let Some(luau) = luau.as_mut() {
                if let Err(error) = luau.destroy(world, id) {
                    errors.push((id, error));
                }
            }
        });
        let gone: Vec<EntityId> = self
            .faulted
            .iter()
            .copied()
            .filter(|id| !scene.entities.contains_key(id))
            .collect();
        for id in gone {
            self.faulted.remove(&id);
        }
        for (id, error) in errors {
            self.state.report(diagnostic(tick, Some(id), &error));
            self.last_tally.errors += 1;
        }
    }

    /// Deliver queued events in rounds. Returns the number delivered.
    fn pump_events(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
    ) {
        while self.rounds_left > 0 {
            let batch = self.state.take_queue();
            if batch.is_empty() {
                break;
            }
            self.rounds_left -= 1;
            let Some(luau) = self.luau.as_mut() else {
                // No scripts: nobody consumes entity-targeted events.
                return;
            };
            let batch: Vec<Event> = batch
                .into_iter()
                .filter(|e| !self.faulted.contains(&e.entity) && !self.state.dying.contains(&e.entity))
                .collect();
            self.state.stats.events_delivered += batch.len() as u64;
            self.last_tally.events_delivered += batch.len();
            let mut world = SimScriptWorld::new(scene, parry, rt, &mut self.state, input);
            let failures = luau.event_batch(&mut world, batch);
            for (entity, error) in failures {
                self.fault(rt, entity, &error);
            }
            self.settle_despawns(scene, parry, rt, input);
            self.start_pending(scene, parry, rt, input);
        }
    }

    fn settle(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
    ) {
        self.settle_despawns(scene, parry, rt, input);
        self.start_pending(scene, parry, rt, input);
        self.pump_events(scene, parry, rt, input);
    }

    fn run_systems(
        &mut self,
        phase: SystemPhase,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
        dt: f32,
    ) {
        let due: Vec<RegisteredSystem> = self
            .systems
            .iter()
            .filter(|s| s.phase == phase)
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        for registered in due {
            let outcome = match registered.system.lock() {
                Ok(mut system) => {
                    let mut ctx = SystemContext {
                        scene,
                        parry,
                        rt,
                        state: &mut self.state,
                        input,
                        dt,
                        phase,
                    };
                    system.tick(&mut ctx)
                }
                Err(_) => Err("system state poisoned by an earlier panic".to_owned()),
            };
            if let Err(message) = outcome {
                self.state.report(ScriptDiagnostic {
                    tick: self.state.tick,
                    entity: None,
                    source: registered.name.clone(),
                    line: 0,
                    kind: "System".to_owned(),
                    message,
                });
                self.last_tally.errors += 1;
            }
        }
        self.settle(scene, parry, rt, input);
    }

    /// Stage 2: pre-script systems, then scripts, then post-script systems. `legacy_spawns` are
    /// the spawn requests the old VM and graph made this tick; they spawn through the same path.
    pub(crate) fn stage_scripts(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
        dt: f32,
        legacy_spawns: &[LogicAction],
    ) {
        self.state.begin_tick();
        self.last_tally = TickTally::default();
        self.rounds_left = EVENT_ROUNDS_PER_TICK;
        self.apply_legacy_spawns(scene, parry, rt, input, legacy_spawns);
        if self.reload_poll_ticks > 0 && self.state.tick.is_multiple_of(u64::from(self.reload_poll_ticks)) {
            self.poll_hot_reload();
        }
        self.run_systems(SystemPhase::PreScripts, scene, parry, rt, input, dt);
        let external = self.external_change(scene);
        if external {
            self.scan_attachments(scene);
        }
        self.start_pending(scene, parry, rt, input);

        self.state.fire_due_timers();
        if let Some(luau) = self.luau.as_mut() {
            let mut ids = luau.entities();
            ids.retain(|id| !self.faulted.contains(id) && !self.state.dying.contains(id));
            // Entities deleted outside the script world still get `on_destroy`.
            let gone: Vec<EntityId> = if external {
                ids.iter().copied().filter(|id| !scene.entities.contains_key(id)).collect()
            } else {
                Vec::new()
            };
            ids.retain(|id| !gone.contains(id));
            self.last_tally.scripts_ticked = ids.len();
            let mut world = SimScriptWorld::new(scene, parry, rt, &mut self.state, input);
            let failures = luau.tick_batch(&mut world, &ids, f64::from(dt));
            let mut destroy_errors = Vec::new();
            for id in gone {
                if let Err(error) = luau.destroy(&mut world, id) {
                    destroy_errors.push((id, error));
                }
                self.faulted.remove(&id);
            }
            let tick = self.state.tick;
            for (id, error) in destroy_errors {
                self.state.report(diagnostic(tick, Some(id), &error));
            }
            for (entity, error) in failures {
                self.fault(rt, entity, &error);
            }
        }
        if external {
            self.mark_scanned(scene);
        }
        self.settle(scene, parry, rt, input);
        self.run_systems(SystemPhase::PostScripts, scene, parry, rt, input, dt);
    }

    /// After physics: overlap begin/end events, then post-physics systems.
    pub(crate) fn stage_post_physics(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
        dt: f32,
    ) {
        {
            let mut world = SimScriptWorld::new(scene, parry, rt, &mut self.state, input);
            world.dispatch_overlaps();
        }
        self.settle(scene, parry, rt, input);
        self.run_systems(SystemPhase::PostPhysics, scene, parry, rt, input, dt);
    }

    /// End of tick: late systems and a final settle.
    pub(crate) fn stage_late(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
        dt: f32,
    ) {
        self.run_systems(SystemPhase::Late, scene, parry, rt, input, dt);
    }

    /// Apply spawn requests made by the legacy graph and VM, so they are no longer dropped.
    fn apply_legacy_spawns(
        &mut self,
        scene: &mut UnifiedScene,
        parry: &mut ParryPhysicsWorld,
        rt: &mut SimRuntimeState,
        input: &SimInput,
        actions: &[LogicAction],
    ) {
        for action in actions {
            if let LogicAction::SpawnPrefab { prefab, pos } = action {
                let transform = Transform {
                    translation: *pos,
                    ..Transform::default()
                };
                let result = SimScriptWorld::new(scene, parry, rt, &mut self.state, input)
                    .spawn(DefinitionKind::Prefab, prefab, transform);
                if let Err(error) = result {
                    let tick = self.state.tick;
                    self.state.report(ScriptDiagnostic {
                        tick,
                        entity: None,
                        source: "spawn_prefab".to_owned(),
                        line: 0,
                        kind: "Runtime".to_owned(),
                        message: error.to_string(),
                    });
                }
            }
        }
    }
}

/// Walk `dir` for `.luau` files, keyed by root-relative slash paths.
fn collect_files(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, (PathBuf, Option<Stamp>)>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_files(root, &path, out);
        } else if path.extension().is_some_and(|e| e == "luau") {
            if let Ok(relative) = path.strip_prefix(root) {
                let key = relative.to_string_lossy().replace('\\', "/");
                let stamp = stamp_of(&path);
                out.insert(key, (path, stamp));
            }
        }
    }
}

/// Convenience used by the stage functions in `sim.rs`: run `f` with the runtime moved out of
/// the simulation state, so it can borrow the rest of the state mutably.
pub(crate) fn with_gameplay<R>(
    rt: &mut SimRuntimeState,
    f: impl FnOnce(&mut GameplayRuntime, &mut SimRuntimeState) -> R,
) -> R {
    let mut gameplay = std::mem::take(&mut rt.gameplay);
    let result = f(&mut gameplay, rt);
    rt.gameplay = gameplay;
    result
}
