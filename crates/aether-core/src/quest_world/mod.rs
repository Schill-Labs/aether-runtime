//! World flags, quests as data and the encounter Director behind one small surface.
//!
//! A game (host, dedicated server or play mode) integrates with three calls:
//! - tick: [`QuestWorld::step`] with the gameplay events of the frame and a [`WorldQueries`];
//! - save: [`QuestWorld`] is a [`SaveSection`];
//! - agents: an [`AgentSpawner`] that the AI system implements ([`AgentRoster`] by default).
//!
//! Everything here is host-authoritative. Replicas get [`QuestWorld::replication_since`].
//! Definitions are JSON files; see `docs/quests/README.md`.

pub mod defs;
pub mod director;
pub mod director_config;
pub mod editor;
pub mod events;
pub mod runtime;
pub mod save;
pub mod state;

pub use defs::{QuestLibrary, QuestPack, WatchedFiles};
pub use director::{Director, DirectorNotice, DirectorState, EventOutcome, TensionState};
pub use director_config::DirectorConfig;
pub use editor::{edit_schema, Definitions, Edit, EditOutcome, FlagRow, Inspection, Revision};
pub use events::{
    AgentRoster, AgentSpawner, AgentStatus, EnemySnapshot, GameplayEvent, Occluder, PlayerId,
    PlayerSnapshot, SimWorld, SpawnRequest, WorldQueries,
};
pub use runtime::{InstanceStatus, QuestNotice, QuestRuntime, QuestView, RuntimeSave};
pub use save::{read_section_file, write_section_file, SaveSection, SectionEnvelope};
pub use state::{Scope, ScopeKind, StateChange, StateDelta, StateSnapshot, StateValue, WorldState};

use director::DirectorCtx;
use runtime::Ctx;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

/// Longest time one `step` call may cover.
pub const MAX_STEP_SECONDS: f32 = 3600.0;
/// `step` walks longer spans in slices of this size so timers and ticks interleave in order.
const SLICE_US: u64 = 500_000;
const SAVE_VERSION: u32 = 1;

/// What one call did.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StepReport {
    pub quests: Vec<QuestNotice>,
    pub director: Vec<DirectorNotice>,
    /// World flag changes, oldest first.
    pub changes: Vec<StateChange>,
}

impl StepReport {
    /// Reasons for any input that was refused.
    pub fn rejections(&self) -> Vec<&str> {
        let quests = self.quests.iter().filter_map(|n| match n {
            QuestNotice::Rejected { reason } => Some(reason.as_str()),
            _ => None,
        });
        let director = self.director.iter().filter_map(|n| match n {
            DirectorNotice::Rejected { reason } => Some(reason.as_str()),
            _ => None,
        });
        quests.chain(director).collect()
    }
}

/// Everything a replica needs after version `since`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Replication {
    pub state: StateDelta,
    /// Visible quests that changed (all of them when `state.full`: drop the old copies).
    pub quests: Vec<QuestView>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveData {
    seed: u64,
    state: StateSnapshot,
    quests: RuntimeSave,
    director: Option<DirectorState>,
}

#[derive(Debug, Default)]
pub struct ReloadReport {
    pub quests: bool,
    pub director: bool,
    pub warnings: Vec<String>,
}

pub struct QuestWorld<S: AgentSpawner = AgentRoster> {
    state: WorldState,
    quests: QuestRuntime,
    director: Option<Director>,
    spawner: S,
    seed: u64,
    quest_files: Option<WatchedFiles>,
    director_file: Option<WatchedFiles>,
    revision: Revision,
}

impl QuestWorld<AgentRoster> {
    pub fn new(seed: u64) -> Self {
        Self::with_spawner(seed, AgentRoster::default())
    }
}

fn check_encounters(library: &QuestLibrary, config: &DirectorConfig) -> Result<(), Vec<String>> {
    let missing: Vec<String> = library
        .encounter_refs()
        .into_iter()
        .filter(|(_, event)| config.event(event).is_none())
        .map(|(quest, event)| format!("quest '{quest}' asks for unknown director event '{event}'"))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(missing)
    }
}

fn parse_director(sources: &[(String, String)]) -> Result<DirectorConfig, Vec<String>> {
    match sources {
        [(name, text)] => DirectorConfig::from_json(name, text),
        _ => Err(vec!["director tuning must be exactly one file".to_string()]),
    }
}

impl<S: AgentSpawner> QuestWorld<S> {
    pub fn with_spawner(seed: u64, spawner: S) -> Self {
        Self {
            state: WorldState::new(),
            quests: QuestRuntime::default(),
            director: None,
            spawner,
            seed,
            quest_files: None,
            director_file: None,
            revision: Revision::default(),
        }
    }

    pub fn state(&self) -> &WorldState {
        &self.state
    }

    pub fn quests(&self) -> &QuestRuntime {
        &self.quests
    }

    pub fn director(&self) -> Option<&Director> {
        self.director.as_ref()
    }

    pub fn director_mut(&mut self) -> Option<&mut Director> {
        self.touch();
        self.director.as_mut()
    }

    pub fn spawner(&self) -> &S {
        &self.spawner
    }

    pub fn spawner_mut(&mut self) -> &mut S {
        &mut self.spawner
    }

    fn touch(&mut self) {
        self.revision.runtime += 1;
    }

    fn definitions_changed(&mut self) {
        self.revision.definitions += 1;
        self.touch();
    }

    fn apply_library(&mut self, library: QuestLibrary) -> Result<Vec<String>, Vec<String>> {
        let library = Arc::new(library);
        self.state
            .set_declarations(library.flags.clone())
            .map_err(|e| vec![e])?;
        let mut notices = Vec::new();
        let queries = SimWorld::default();
        let mut ctx = Ctx {
            state: &mut self.state,
            queries: &queries,
            notices: &mut notices,
        };
        let warnings = self.quests.set_library(library, &mut ctx);
        self.definitions_changed();
        Ok(warnings)
    }

    /// Replace the quest definitions. Live progress moves over; the returned warnings say what
    /// could not. Quests start on the next `step`.
    pub fn load_quests(&mut self, library: QuestLibrary) -> Result<Vec<String>, Vec<String>> {
        if let Some(d) = &self.director {
            check_encounters(&library, d.config())?;
        }
        self.apply_library(library)
    }

    fn apply_director(&mut self, config: DirectorConfig) -> StepReport {
        let config = Arc::new(config);
        let mut report = StepReport::default();
        match &mut self.director {
            Some(d) => d.set_config(config, &mut report.director),
            None => self.director = Some(Director::new(config, self.seed)),
        }
        self.definitions_changed();
        report
    }

    /// Install or retune the Director.
    pub fn load_director(&mut self, config: DirectorConfig) -> Result<StepReport, Vec<String>> {
        config.validate()?;
        check_encounters(self.quests.library(), &config)?;
        Ok(self.apply_director(config))
    }

    /// Replace quest definitions, Director tuning or both as one change: they are checked
    /// against each other and nothing changes on error. Replaced parts stop being watched.
    pub fn load_definitions(
        &mut self,
        library: Option<QuestLibrary>,
        config: Option<DirectorConfig>,
    ) -> Result<ReloadReport, Vec<String>> {
        let (quests, director) = (library.is_some(), config.is_some());
        let report = self.apply_definitions(library, config)?;
        if quests {
            self.quest_files = None;
        }
        if director {
            self.director_file = None;
        }
        Ok(report)
    }

    fn apply_definitions(
        &mut self,
        library: Option<QuestLibrary>,
        config: Option<DirectorConfig>,
    ) -> Result<ReloadReport, Vec<String>> {
        if let Some(c) = &config {
            c.validate()?;
        }
        if let Some(c) = config
            .as_ref()
            .or_else(|| self.director.as_ref().map(Director::config))
        {
            check_encounters(library.as_ref().unwrap_or_else(|| self.quests.library()), c)?;
        }
        let mut report = ReloadReport::default();
        if let Some(library) = library {
            report.warnings = self.apply_library(library)?;
            report.quests = true;
        }
        if let Some(config) = config {
            let r = self.apply_director(config);
            report
                .warnings
                .extend(r.director.iter().map(|n| format!("{n:?}")));
            report.director = true;
        }
        Ok(report)
    }

    /// Load definitions from files (a quest path may be a directory) and remember them for
    /// [`Self::poll_reload`]. Nothing changes on error.
    pub fn watch_definitions(
        &mut self,
        quest_paths: Option<Vec<PathBuf>>,
        director_path: Option<PathBuf>,
    ) -> Result<ReloadReport, Vec<String>> {
        let mut library = None;
        let mut quest_files = None;
        if let Some(paths) = quest_paths {
            let mut files = WatchedFiles::new(paths);
            library = Some(QuestLibrary::from_json(
                &files.load().map_err(|e| vec![e])?,
            )?);
            quest_files = Some(files);
        }
        let mut config = None;
        let mut director_file = None;
        if let Some(path) = director_path {
            let mut files = WatchedFiles::new(vec![path]);
            config = Some(parse_director(&files.load().map_err(|e| vec![e])?)?);
            director_file = Some(files);
        }
        let report = self.apply_definitions(library, config)?;
        if quest_files.is_some() {
            self.quest_files = quest_files;
        }
        if director_file.is_some() {
            self.director_file = director_file;
        }
        Ok(report)
    }

    pub fn watch_quest_files(&mut self, paths: Vec<PathBuf>) -> Result<Vec<String>, Vec<String>> {
        Ok(self.watch_definitions(Some(paths), None)?.warnings)
    }

    pub fn watch_director_file(&mut self, path: PathBuf) -> Result<ReloadReport, Vec<String>> {
        self.watch_definitions(None, Some(path))
    }

    /// Re-read watched definition files that changed. A change is only taken when everything
    /// that changed is valid; until then the running definitions stay, every poll reports the
    /// errors, and nothing is forgotten.
    pub fn poll_reload(&mut self) -> Result<ReloadReport, Vec<String>> {
        let mut quest_files = self.quest_files.clone();
        let mut director_file = self.director_file.clone();
        let mut errors = Vec::new();
        let mut library = None;
        if let Some(files) = &mut quest_files {
            match files.poll() {
                Ok(Some(sources)) => match QuestLibrary::from_json(&sources) {
                    Ok(v) => library = Some(v),
                    Err(e) => errors.extend(e),
                },
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        let mut config = None;
        if let Some(files) = &mut director_file {
            match files.poll() {
                Ok(Some(sources)) => match parse_director(&sources) {
                    Ok(v) => config = Some(v),
                    Err(e) => errors.extend(e),
                },
                Ok(None) => {}
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        let report = self.apply_definitions(library, config)?;
        self.quest_files = quest_files;
        self.director_file = director_file;
        Ok(report)
    }

    /// The tick hook: apply this frame's events, then let `dt` seconds pass.
    pub fn step(
        &mut self,
        dt: f32,
        events: &[GameplayEvent],
        queries: &dyn WorldQueries,
    ) -> StepReport {
        let mut report = StepReport::default();
        let mut accepted = Vec::with_capacity(events.len());
        // Who is connected as the batch unfolds: a join counts for the events after it.
        let mut connected: BTreeSet<PlayerId> = self
            .quests
            .connected()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        for event in events {
            let mut event = event.clone();
            match &event {
                GameplayEvent::PlayerJoined { player, .. } => {
                    connected.insert(*player);
                }
                GameplayEvent::PlayerLeft { player } => {
                    connected.remove(player);
                }
                _ => {}
            }
            let stranger = event.player().is_some_and(|p| !connected.contains(&p));
            if let Some(director) = &mut self.director {
                // The tracked agent knows its own archetype.
                if let GameplayEvent::Killed {
                    agent: Some(id),
                    archetype,
                    ..
                } = &mut event
                {
                    if let Some(a) = director.agent(*id) {
                        archetype.clone_from(&a.archetype);
                    }
                }
                // The Director takes nothing from a player who is not connected (the quests
                // report it). A tracked agent reported dead is still gone, credited to nobody.
                let heard = match &event {
                    GameplayEvent::Killed {
                        agent, archetype, ..
                    } if stranger => Some(GameplayEvent::Killed {
                        player: None,
                        archetype: archetype.clone(),
                        agent: *agent,
                    }),
                    _ if stranger => None,
                    _ => Some(event.clone()),
                };
                if let Some(heard) = heard {
                    if !director.ingest(&heard, &mut self.spawner, &mut report.director) {
                        continue;
                    }
                }
            }
            accepted.push(event);
        }
        self.with_quests(queries, &mut report, |quests, ctx| {
            quests.apply_all(&accepted, ctx)
        });
        let mut total = if dt.is_finite() && (0.0..=MAX_STEP_SECONDS).contains(&dt) {
            defs::seconds_to_us(dt)
        } else {
            report.quests.push(QuestNotice::Rejected {
                reason: format!("dt must be in 0..={MAX_STEP_SECONDS} seconds, got {dt}"),
            });
            0
        };
        loop {
            let slice = total.min(SLICE_US);
            total -= slice;
            self.with_quests(queries, &mut report, |quests, ctx| {
                quests.advance(slice, ctx)
            });
            self.run_director(slice, queries, &mut report);
            if total == 0 {
                break;
            }
        }
        report.changes = self.state.drain_changes();
        if !events.is_empty() || dt > 0.0 {
            self.touch();
        }
        report
    }

    /// Run a quest operation and pass the encounters it asked for to the Director.
    fn with_quests<T>(
        &mut self,
        queries: &dyn WorldQueries,
        report: &mut StepReport,
        f: impl FnOnce(&mut QuestRuntime, &mut Ctx<'_>) -> T,
    ) -> T {
        let from = report.quests.len();
        let mut ctx = Ctx {
            state: &mut self.state,
            queries,
            notices: &mut report.quests,
        };
        let out = f(&mut self.quests, &mut ctx);
        let mut refused = Vec::new();
        for notice in &report.quests[from..] {
            if let QuestNotice::Encounter {
                quest,
                players,
                event,
                ..
            } = notice
            {
                let result = match &mut self.director {
                    Some(d) => d.request(event, players.clone()),
                    None => Err("no director tuning is loaded".to_string()),
                };
                if let Err(e) = result {
                    refused.push(QuestNotice::Rejected {
                        reason: format!("quest '{quest}' encounter '{event}': {e}"),
                    });
                }
            }
        }
        report.quests.extend(refused);
        out
    }

    fn run_director(&mut self, dt_us: u64, queries: &dyn WorldQueries, report: &mut StepReport) {
        let Some(director) = &mut self.director else {
            return;
        };
        let players = self.quests.connected();
        let from = report.director.len();
        director.advance(
            dt_us,
            &mut DirectorCtx {
                queries,
                world: &self.state,
                players: &players,
                spawner: &mut self.spawner,
                notices: &mut report.director,
            },
        );
        self.relay(from, queries, report);
    }

    /// Quests hear what happened to encounters (director notices from `from` on) as custom
    /// events.
    fn relay(&mut self, from: usize, queries: &dyn WorldQueries, report: &mut StepReport) {
        let heard: Vec<(Vec<PlayerId>, String)> = report.director[from..]
            .iter()
            .filter_map(|n| match n {
                DirectorNotice::EventStarted { event, players, .. } => {
                    Some((players.clone(), format!("encounter.started.{event}")))
                }
                DirectorNotice::EventCancelled { event, players, .. } => {
                    Some((players.clone(), format!("encounter.cancelled.{event}")))
                }
                DirectorNotice::EventEnded {
                    event,
                    players,
                    outcome,
                    ..
                } => {
                    let how = match outcome {
                        EventOutcome::Cleared => "cleared",
                        EventOutcome::Abandoned => "abandoned",
                        EventOutcome::Expired => "expired",
                    };
                    Some((players.clone(), format!("encounter.{how}.{event}")))
                }
                _ => None,
            })
            .collect();
        for (players, name) in heard {
            self.with_quests(queries, report, |quests, ctx| {
                quests.announce(&players, &name, ctx)
            });
        }
    }

    fn control(
        &mut self,
        queries: &dyn WorldQueries,
        f: impl FnOnce(&mut QuestRuntime, &mut Ctx<'_>) -> Result<(), String>,
    ) -> Result<StepReport, String> {
        let mut report = StepReport::default();
        self.with_quests(queries, &mut report, f)?;
        report.changes = self.state.drain_changes();
        self.touch();
        Ok(report)
    }

    pub fn start_quest(
        &mut self,
        quest: &str,
        owner: Scope,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.control(queries, |q, ctx| q.start(quest, owner, ctx))
    }

    pub fn complete_objective(
        &mut self,
        quest: &str,
        owner: Scope,
        objective: &str,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.control(queries, |q, ctx| {
            q.complete_objective(quest, owner, objective, ctx)
        })
    }

    pub fn skip_step(
        &mut self,
        quest: &str,
        owner: Scope,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.control(queries, |q, ctx| q.skip_step(quest, owner, ctx))
    }

    pub fn fail_quest(
        &mut self,
        quest: &str,
        owner: Scope,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.control(queries, |q, ctx| q.fail(quest, owner, ctx))
    }

    pub fn reset_quest(
        &mut self,
        quest: &str,
        owner: Scope,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.control(queries, |q, ctx| q.reset(quest, owner, ctx))
    }

    pub fn set_flag(
        &mut self,
        scope: Scope,
        id: &str,
        value: StateValue,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.state.set(scope, id, value)?;
        self.control(queries, |q, ctx| {
            q.settle(ctx);
            Ok(())
        })
    }

    pub fn add_counter(
        &mut self,
        scope: Scope,
        id: &str,
        amount: i64,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        self.state.add(scope, id, amount)?;
        self.control(queries, |q, ctx| {
            q.settle(ctx);
            Ok(())
        })
    }

    pub fn remove_flag(
        &mut self,
        scope: Scope,
        id: &str,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        if !self.state.remove(scope, id) {
            return Err(format!("flag '{id}' is not set in {scope}"));
        }
        self.control(queries, |q, ctx| {
            q.settle(ctx);
            Ok(())
        })
    }

    /// What `player` needs after version `since`. Use 0 for a joiner.
    pub fn replication_since(&self, player: PlayerId, since: u64) -> Result<Replication, String> {
        let record = self
            .quests
            .players()
            .get(&player)
            .ok_or_else(|| format!("player {player} never joined"))?;
        // Joining, changing party or losing a quest changes what is visible: start over.
        let since = if record.changed_version > since {
            0
        } else {
            since
        };
        let party = record.party;
        let state = self
            .state
            .delta_since(since, |scope| scope.visible_to(player, party));
        let quests = self.quests.views_for(player, state.since);
        Ok(Replication { state, quests })
    }
}

impl<S: AgentSpawner> SaveSection for QuestWorld<S> {
    fn section_id(&self) -> &'static str {
        "quest_world"
    }

    fn section_version(&self) -> u32 {
        SAVE_VERSION
    }

    fn write_section(&self) -> Result<Value, String> {
        serde_json::to_value(SaveData {
            seed: self.seed,
            state: self.state.snapshot(),
            quests: self.quests.save(),
            director: self.director.as_ref().map(|d| d.state().clone()),
        })
        .map_err(|e| e.to_string())
    }

    /// Definitions must be loaded first. Players come back disconnected: send their joins.
    fn read_section(&mut self, version: u32, data: &Value) -> Result<Vec<String>, String> {
        if version != SAVE_VERSION {
            return Err(format!(
                "quest_world save version {version} is not supported (expected {SAVE_VERSION})"
            ));
        }
        let saved: SaveData =
            serde_json::from_value(data.clone()).map_err(|e| format!("quest_world save: {e}"))?;
        if saved.director.is_some() && self.director.is_none() {
            return Err(
                "the save holds Director state; load the director tuning first".to_string(),
            );
        }
        if saved.state.version > director::MAX_SAVED_COUNTER
            || saved.state.epoch > director::MAX_SAVED_COUNTER
        {
            return Err("quest_world save is damaged: a state counter is out of range".to_string());
        }
        if let (Some(d), Some(current)) = (&saved.director, &self.director) {
            Director::check_saved(current.config(), d)?;
        }
        let library = Arc::new(self.quests.library().clone());
        let mut state = WorldState::from_snapshot(&saved.state, library.flags.clone())?;
        // A new version history: replicas of the old one must resync.
        state.set_epoch(self.state.epoch().max(saved.state.epoch) + 1);
        let queries = SimWorld::default();
        let mut notices = Vec::new();
        let (quests, mut warnings) = QuestRuntime::restore(
            library,
            &saved.quests,
            &mut Ctx {
                state: &mut state,
                queries: &queries,
                notices: &mut notices,
            },
        )?;
        state.drain_changes();
        // Nothing below can fail.
        self.seed = saved.seed;
        self.state = state;
        self.quests = quests;
        self.touch();
        if let Some(current) = self.director.take() {
            current.release_agents(&mut self.spawner);
            let config = Arc::new(current.config().clone());
            self.director = Some(match saved.director {
                Some(d) => Director::restore(config, d, &mut self.spawner, &mut warnings),
                None => {
                    warnings.push("the save has no Director state; it starts fresh".to_string());
                    Director::new(config, saved.seed)
                }
            });
        }
        Ok(warnings)
    }
}
