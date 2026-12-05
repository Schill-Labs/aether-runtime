//! The data API for tools and editor panels: read everything, change things while it runs.
//!
//! - [`QuestWorld::revision`] says cheaply whether anything needs redrawing;
//! - [`QuestWorld::inspect`] is the live state, [`QuestWorld::definitions`] the authored data;
//! - every change is one [`Edit`], applied by [`QuestWorld::edit`] entirely or not at all;
//! - [`QuestWorld::save_definitions`] writes edited definitions back to files.
//!
//! Both views and edits are plain serde data, so a panel may live in another process.

use super::defs::{AreaDef, QuestDef, QuestPack, QUEST_SCHEMA_VERSION};
use super::director::{DirectorNotice, DirectorState};
use super::director_config::DirectorConfig;
use super::events::{AgentSpawner, PlayerId, WorldQueries};
use super::runtime::{PlayerRecord, QuestView};
use super::state::{validate_id, FlagDecl, Scope, ScopeKind, StateValue, ValueType};
use super::{QuestLibrary, QuestWorld, StepReport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Both numbers only grow. A change may be reported when nothing visible moved, never missed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// Flags, quests, players or Director state.
    pub runtime: u64,
    /// Quest packs or Director tuning.
    pub definitions: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlagRow {
    pub scope: Scope,
    pub id: String,
    /// Stored value, or the declared default.
    pub value: Option<StateValue>,
    /// False when the row only shows a default.
    pub stored: bool,
    /// The declared type, if the definitions declare this id.
    pub declared: Option<ValueType>,
}

/// The live state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Inspection {
    pub revision: Revision,
    /// Sorted by scope, then id. Declared world flags appear even when never set.
    pub flags: Vec<FlagRow>,
    pub players: BTreeMap<PlayerId, PlayerRecord>,
    pub quests: Vec<QuestView>,
    pub director: Option<DirectorState>,
}

/// The authored data as it is running now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Definitions {
    pub revision: u64,
    /// All loaded packs merged into one.
    pub quests: QuestPack,
    pub director: Option<DirectorConfig>,
    /// Files still watched for hot reload; empty after an in-memory edit.
    pub quest_paths: Vec<PathBuf>,
    pub director_path: Option<PathBuf>,
}

/// One change made by a person or an agent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    SetFlag {
        scope: Scope,
        id: String,
        value: StateValue,
    },
    AddCounter {
        scope: Scope,
        id: String,
        amount: i64,
    },
    RemoveFlag {
        scope: Scope,
        id: String,
    },
    StartQuest {
        quest: String,
        owner: Scope,
    },
    CompleteObjective {
        quest: String,
        owner: Scope,
        objective: String,
    },
    SkipStep {
        quest: String,
        owner: Scope,
    },
    /// Jump to any step, reviving a finished quest. Its `on_enter` rewards run.
    GotoStep {
        quest: String,
        owner: Scope,
        step: String,
    },
    /// Set an objective of the current step, in goal units (seconds for `survive`).
    SetProgress {
        quest: String,
        owner: Scope,
        objective: String,
        /// For `each_player` objectives.
        #[serde(default)]
        player: Option<PlayerId>,
        amount: f64,
    },
    SetTimer {
        quest: String,
        owner: Scope,
        timer: String,
        seconds: f32,
    },
    FailQuest {
        quest: String,
        owner: Scope,
    },
    ResetQuest {
        quest: String,
        owner: Scope,
    },
    RequestEvent {
        event: String,
        /// Every connected player when empty.
        #[serde(default)]
        players: Vec<PlayerId>,
    },
    /// End an active encounter now and remove its agents.
    CancelEvent {
        event_id: u64,
    },
    DespawnAgent {
        agent: u64,
    },
    SetTension {
        player: PlayerId,
        value: f32,
    },
    ClearCooldowns {
        player: PlayerId,
    },
    SetTier {
        tier: u32,
    },
    SetDifficulty {
        #[serde(default)]
        difficulty: Option<String>,
    },
    /// Change one value of the Director tuning, addressed by JSON pointer (`/roll/span`).
    SetTuning {
        pointer: String,
        value: Value,
    },
    ReplaceTuning {
        tuning: Value,
    },
    /// Add a quest or replace the one with the same id.
    PutQuest {
        quest: Box<QuestDef>,
    },
    RemoveQuest {
        id: String,
    },
    PutFlag {
        flag: FlagDecl,
    },
    PutArea {
        area: AreaDef,
    },
}

/// JSON Schema of [`Edit`], for building forms.
pub fn edit_schema() -> Value {
    serde_json::to_value(schemars::schema_for!(Edit)).expect("schema serialises")
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EditOutcome {
    pub report: StepReport,
    /// Progress that could not be carried over to edited definitions.
    pub warnings: Vec<String>,
}

fn pack_of(library: &QuestLibrary) -> QuestPack {
    QuestPack {
        schema_version: QUEST_SCHEMA_VERSION,
        flags: library.flags.values().cloned().collect(),
        areas: library.areas.values().cloned().collect(),
        quests: library.quests.values().cloned().collect(),
    }
}

fn set_pointer(root: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    if let Some(slot) = root.pointer_mut(pointer) {
        *slot = value;
        return Ok(());
    }
    // An optional field that is currently absent. Unknown names are refused when re-read.
    let (parent, key) = pointer
        .rsplit_once('/')
        .ok_or_else(|| format!("'{pointer}' is not a JSON pointer"))?;
    match root.pointer_mut(parent) {
        Some(Value::Object(map)) => {
            map.insert(key.replace("~1", "/").replace("~0", "~"), value);
            Ok(())
        }
        _ => Err(format!("nothing at '{pointer}'")),
    }
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("{}: not a file path", path.display()))?
        .to_os_string();
    name.push(".tmp");
    let temp = path.with_file_name(name);
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let mut file = std::fs::File::create(&temp).map_err(fail)?;
    file.write_all(text.as_bytes()).map_err(fail)?;
    file.sync_all().map_err(fail)?;
    drop(file);
    std::fs::rename(&temp, path).map_err(fail)
}

impl<S: AgentSpawner> QuestWorld<S> {
    pub fn revision(&self) -> Revision {
        self.revision
    }

    pub fn inspect(&self) -> Inspection {
        let state = self.state();
        let mut rows: BTreeMap<(Scope, String), FlagRow> = state
            .declarations()
            .values()
            .filter(|d| d.scope == ScopeKind::World)
            .map(|d| (Scope::World, d.id.clone()))
            .chain(state.entries().into_iter().map(|e| (e.scope, e.id)))
            .map(|(scope, id)| {
                let row = FlagRow {
                    scope,
                    id: id.clone(),
                    value: state.get(scope, &id),
                    stored: state.stored(scope, &id).is_some(),
                    declared: state.declarations().get(&id).map(|d| d.value_type),
                };
                ((scope, id), row)
            })
            .collect();
        Inspection {
            revision: self.revision,
            flags: std::mem::take(&mut rows).into_values().collect(),
            players: self.quests().players().clone(),
            quests: self.quests().views(),
            director: self.director().map(|d| d.state().clone()),
        }
    }

    pub fn definitions(&self) -> Definitions {
        Definitions {
            revision: self.revision.definitions,
            quests: pack_of(self.quests().library()),
            director: self.director().map(|d| d.config().clone()),
            quest_paths: self
                .quest_files
                .as_ref()
                .map(|f| f.roots().to_vec())
                .unwrap_or_default(),
            director_path: self
                .director_file
                .as_ref()
                .and_then(|f| f.roots().first().cloned()),
        }
    }

    /// Write the running definitions to files and watch those files from now on. The quest file
    /// receives every loaded pack merged into one; a directory of packs is not rewritten.
    pub fn save_definitions(
        &mut self,
        quest_file: Option<&Path>,
        director_file: Option<&Path>,
    ) -> Result<(), Vec<String>> {
        let definitions = self.definitions();
        if director_file.is_some() && definitions.director.is_none() {
            return Err(vec!["no director tuning is loaded".to_string()]);
        }
        if quest_file.is_some() && quest_file == director_file {
            return Err(vec![
                "quests and director tuning need different files".to_string()
            ]);
        }
        for path in [quest_file, director_file].into_iter().flatten() {
            if path.is_dir() {
                return Err(vec![format!("{}: is a directory", path.display())]);
            }
        }
        let text = |v: Result<String, serde_json::Error>| v.map_err(|e| vec![e.to_string()]);
        if let Some(path) = quest_file {
            let json = text(serde_json::to_string_pretty(&definitions.quests))?;
            write_file(path, &(json + "\n")).map_err(|e| vec![e])?;
        }
        if let (Some(path), Some(config)) = (director_file, &definitions.director) {
            let json = text(serde_json::to_string_pretty(config))?;
            write_file(path, &(json + "\n")).map_err(|e| vec![e])?;
        }
        self.watch_definitions(
            quest_file.map(|p| vec![p.to_path_buf()]),
            director_file.map(Path::to_path_buf),
        )?;
        Ok(())
    }

    fn edit_quests(
        &mut self,
        change: impl FnOnce(&mut QuestPack) -> Result<(), String>,
    ) -> Result<EditOutcome, Vec<String>> {
        let mut pack = pack_of(self.quests().library());
        change(&mut pack).map_err(|e| vec![e])?;
        let library = QuestLibrary::build(&[("edit".to_string(), pack)])?;
        let r = self.load_definitions(Some(library), None)?;
        Ok(EditOutcome {
            report: StepReport::default(),
            warnings: r.warnings,
        })
    }

    fn edit_tuning(&mut self, tuning: &Value) -> Result<EditOutcome, Vec<String>> {
        let config = DirectorConfig::from_json("edit", &tuning.to_string())?;
        let r = self.load_definitions(None, Some(config))?;
        Ok(EditOutcome {
            report: StepReport::default(),
            warnings: r.warnings,
        })
    }

    /// Apply one change, entirely or not at all. `queries` answers any question a quest asks
    /// while reacting.
    pub fn edit(
        &mut self,
        edit: &Edit,
        queries: &dyn WorldQueries,
    ) -> Result<EditOutcome, Vec<String>> {
        let one = |e: String| vec![e];
        let report = match edit {
            Edit::SetFlag { scope, id, value } => self.set_flag(*scope, id, value.clone(), queries),
            Edit::AddCounter { scope, id, amount } => {
                self.add_counter(*scope, id, *amount, queries)
            }
            Edit::RemoveFlag { scope, id } => self.remove_flag(*scope, id, queries),
            Edit::StartQuest { quest, owner } => self.start_quest(quest, *owner, queries),
            Edit::CompleteObjective {
                quest,
                owner,
                objective,
            } => self.complete_objective(quest, *owner, objective, queries),
            Edit::SkipStep { quest, owner } => self.skip_step(quest, *owner, queries),
            Edit::GotoStep { quest, owner, step } => {
                self.control(queries, |q, ctx| q.goto_step(quest, *owner, step, ctx))
            }
            Edit::SetProgress {
                quest,
                owner,
                objective,
                player,
                amount,
            } => self.control(queries, |q, ctx| {
                q.set_progress(quest, *owner, objective, *player, *amount, ctx)
            }),
            Edit::SetTimer {
                quest,
                owner,
                timer,
                seconds,
            } => {
                validate_id(timer).map_err(one)?;
                self.control(queries, |q, ctx| {
                    q.set_timer(quest, *owner, timer, *seconds, ctx)
                })
            }
            Edit::FailQuest { quest, owner } => self.fail_quest(quest, *owner, queries),
            Edit::ResetQuest { quest, owner } => self.reset_quest(quest, *owner, queries),
            Edit::RequestEvent { event, players } => {
                let connected: Vec<PlayerId> = self
                    .quests()
                    .connected()
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect();
                if let Some(p) = players.iter().find(|p| !connected.contains(p)) {
                    return Err(vec![format!("player {p} is not connected")]);
                }
                let players = if players.is_empty() {
                    connected
                } else {
                    players.clone()
                };
                self.with_director(|d| d.request(event, players))
            }
            Edit::CancelEvent { event_id } => self.cancel_event(*event_id, queries),
            Edit::DespawnAgent { agent } => self.despawn_agent(*agent),
            Edit::SetTension { player, value } => {
                self.with_director(|d| d.set_tension(*player, *value))
            }
            Edit::ClearCooldowns { player } => self.with_director(|d| d.clear_cooldowns(*player)),
            Edit::SetTier { tier } => self.with_director(|d| d.set_tier(*tier)),
            Edit::SetDifficulty { difficulty } => {
                self.with_director(|d| d.set_difficulty(difficulty.as_deref()))
            }
            Edit::SetTuning { pointer, value } => {
                let config = self
                    .director()
                    .map(|d| d.config().clone())
                    .ok_or_else(|| one("no director tuning is loaded".to_string()))?;
                let mut tuning = serde_json::to_value(config).map_err(|e| vec![e.to_string()])?;
                set_pointer(&mut tuning, pointer, value.clone()).map_err(one)?;
                return self.edit_tuning(&tuning);
            }
            Edit::ReplaceTuning { tuning } => return self.edit_tuning(tuning),
            Edit::PutQuest { quest } => {
                return self.edit_quests(|pack| {
                    pack.quests.retain(|q| q.id != quest.id);
                    pack.quests.push((**quest).clone());
                    Ok(())
                })
            }
            Edit::RemoveQuest { id } => {
                return self.edit_quests(|pack| {
                    let before = pack.quests.len();
                    pack.quests.retain(|q| &q.id != id);
                    (pack.quests.len() < before)
                        .then_some(())
                        .ok_or_else(|| format!("unknown quest '{id}'"))
                })
            }
            Edit::PutFlag { flag } => {
                return self.edit_quests(|pack| {
                    pack.flags.retain(|f| f.id != flag.id);
                    pack.flags.push(flag.clone());
                    Ok(())
                })
            }
            Edit::PutArea { area } => {
                return self.edit_quests(|pack| {
                    pack.areas.retain(|a| a.id != area.id);
                    pack.areas.push(area.clone());
                    Ok(())
                })
            }
        };
        Ok(EditOutcome {
            report: report.map_err(one)?,
            warnings: Vec::new(),
        })
    }

    fn with_director(
        &mut self,
        f: impl FnOnce(&mut super::Director) -> Result<(), String>,
    ) -> Result<StepReport, String> {
        let director = self
            .director
            .as_mut()
            .ok_or("no director tuning is loaded")?;
        f(director)?;
        self.touch();
        Ok(StepReport::default())
    }

    fn cancel_event(
        &mut self,
        event_id: u64,
        queries: &dyn WorldQueries,
    ) -> Result<StepReport, String> {
        let director = self
            .director
            .as_mut()
            .ok_or("no director tuning is loaded")?;
        let mut report = StepReport::default();
        director.cancel_event(event_id, &mut self.spawner, &mut report.director)?;
        self.relay(0, queries, &mut report);
        report.changes = self.state.drain_changes();
        self.touch();
        Ok(report)
    }

    fn despawn_agent(&mut self, agent: u64) -> Result<StepReport, String> {
        let director = self
            .director
            .as_mut()
            .ok_or("no director tuning is loaded")?;
        let mut notices: Vec<DirectorNotice> = Vec::new();
        director.despawn_agent(agent, &mut self.spawner, &mut notices)?;
        self.touch();
        Ok(StepReport {
            director: notices,
            ..StepReport::default()
        })
    }
}
