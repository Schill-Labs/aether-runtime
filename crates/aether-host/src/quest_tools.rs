//! Agent tools for world flags, quests and the encounter Director.
//!
//! The session owns its own [`QuestWorld`] and a [`SimWorld`] that answers its questions (listed
//! players on flat ground among box occluders). These tools do not read scene entities, and their
//! state is not part of the scene's undo, hash or project files: use `quest_save`.

use aether_core::quest_world::{
    edit_schema, read_section_file, write_section_file, DirectorConfig, Edit, EnemySnapshot,
    GameplayEvent, Occluder, PlayerSnapshot, QuestLibrary, QuestWorld, Scope, SimWorld, StateValue,
    StepReport,
};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

/// Every tool name this module serves.
pub const TOOLS: &[&str] = &[
    "quest_load",
    "quest_reload",
    "quest_inspect",
    "quest_advance",
    "quest_control",
    "world_flags",
    "director_inspect",
    "director_control",
    "quest_save",
    "quest_restore",
    "quest_snapshot",
    "quest_edit",
];

const DEFAULT_SEED: u64 = 1;
/// The only extension `quest_save` writes and `quest_restore` reads.
pub const SAVE_EXTENSION: &str = ".questsave";
const QUEST_FILE_SUFFIX: &str = ".quests.json";
const DIRECTOR_FILE_SUFFIX: &str = ".director.json";

#[derive(Clone, Copy)]
enum PathUse {
    Save,
    /// A quest pack file or a directory of them.
    QuestSource,
    DirectorSource,
    QuestOutput,
    DirectorOutput,
}

/// A tool path is relative to the project folder, stays inside it (also through links), and
/// has the extension its use calls for.
fn project_path(raw: &str, field: &str, usage: PathUse) -> Result<PathBuf, String> {
    let refuse = |why: &str| Err(format!("{field}: '{raw}' refused: {why}"));
    let path = Path::new(raw);
    if raw.trim().is_empty() || raw.contains('\0') {
        return refuse("not a file path");
    }
    let plain = path.components().all(|c| match c {
        Component::Normal(part) => !part.to_string_lossy().contains(':'),
        Component::CurDir => true,
        Component::ParentDir | Component::RootDir | Component::Prefix(_) => false,
    });
    if !plain {
        return refuse("use a relative path inside the project folder, without '..'");
    }
    let root = crate::agent_eyes::project_root()?;
    let full = root.join(path);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let (fits, wanted) = match usage {
        PathUse::Save => (name.ends_with(SAVE_EXTENSION), SAVE_EXTENSION),
        PathUse::QuestSource => (
            name.ends_with(".json") || full.is_dir(),
            ".json or a directory",
        ),
        PathUse::DirectorSource => (name.ends_with(".json"), ".json"),
        PathUse::QuestOutput => (name.ends_with(QUEST_FILE_SUFFIX), QUEST_FILE_SUFFIX),
        PathUse::DirectorOutput => (name.ends_with(DIRECTOR_FILE_SUFFIX), DIRECTOR_FILE_SUFFIX),
    };
    if !fits {
        return refuse(&format!("the name must end in {wanted}"));
    }
    // The deepest part that exists, with links resolved, must still be inside the project.
    let existing = full
        .ancestors()
        .find(|p| p.symlink_metadata().is_ok())
        .ok_or_else(|| format!("{field}: '{raw}' refused: no such folder"))?;
    let inside = |p: &Path| {
        p.canonicalize()
            .map_err(|e| format!("{field}: '{raw}': {e}"))
    };
    if !inside(existing)?.starts_with(inside(&root)?) {
        return refuse("it leads outside the project folder");
    }
    Ok(full)
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestLoadArgs {
    /// Quest pack files or directories, relative to the project folder (watched for
    /// `quest_reload`).
    quest_paths: Option<Vec<String>>,
    /// One inline quest pack instead of files.
    quests: Option<Value>,
    /// Director tuning file (watched for `quest_reload`).
    director_path: Option<String>,
    /// Inline Director tuning instead of a file.
    director: Option<Value>,
    /// Start from an empty world first.
    reset: Option<bool>,
    /// Director random seed; implies `reset`.
    seed: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestInspectArgs {
    /// Include the definition of this quest.
    quest: Option<String>,
    /// Only what this player can see.
    player: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestAdvanceArgs {
    /// Seconds to simulate (0..=3600).
    dt: Option<f32>,
    /// Gameplay events, e.g. `{"type":"player_joined","player":1}`.
    events: Option<Vec<Value>>,
    /// Replaces the simulated players: `{id, position, health?, ammo?, downed?, sheltered?}`.
    players: Option<Vec<Value>>,
    /// Replaces the sight blockers: `{min, max}` boxes.
    occluders: Option<Vec<Value>>,
    /// Replaces hostiles the Director did not spawn: `{position, aware?}`.
    enemies: Option<Vec<Value>>,
    conditions: Option<Vec<String>>,
    region: Option<String>,
    /// Replaces named world signal levels.
    signals: Option<Value>,
    /// Replaces possession rows `[player, item, count]`.
    items: Option<Vec<Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestControlArgs {
    /// start | complete_objective | skip_step | fail | reset
    action: String,
    quest: String,
    /// "world", "party:<n>" or "player:<n>".
    owner: String,
    objective: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WorldFlagsArgs {
    /// list (default) | get | set | add | remove | declarations | delta
    action: Option<String>,
    /// "world" (default), "party:<n>" or "player:<n>".
    scope: Option<String>,
    id: Option<String>,
    /// For `set`: true/false, an integer or a string.
    value: Option<Value>,
    /// For `add`.
    amount: Option<i64>,
    /// For `delta`.
    player: Option<u32>,
    /// For `delta`: the last version the replica has (0 for a joiner).
    since: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DirectorControlArgs {
    /// request | set_tier | set_difficulty | set_tension
    action: String,
    event: Option<String>,
    /// For `request`; every connected player when omitted.
    players: Option<Vec<u32>>,
    tier: Option<u32>,
    difficulty: Option<String>,
    player: Option<u32>,
    tension: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestFileArgs {
    /// A `.questsave` file, relative to the project folder.
    path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestSnapshotArgs {
    /// Include the running quest packs and Director tuning.
    definitions: Option<bool>,
    /// Include the JSON Schema of `quest_edit` edits.
    schema: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestEditArgs {
    /// One edit, e.g. `{"op":"set_tension","player":1,"value":50}`.
    edit: Option<Value>,
    /// Afterwards, write the running quest packs (merged) to this `.quests.json` file.
    save_quests: Option<String>,
    /// Afterwards, write the running Director tuning to this `.director.json` file.
    save_director: Option<String>,
}

pub struct QuestToolState {
    world: QuestWorld,
    sim: SimWorld,
}

impl Default for QuestToolState {
    fn default() -> Self {
        Self {
            world: QuestWorld::new(DEFAULT_SEED),
            sim: SimWorld::default(),
        }
    }
}

fn parse<T: DeserializeOwned>(what: &str, value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("{what}: {e}"))
}

fn parse_list<T: DeserializeOwned>(what: &str, list: &[Value]) -> Result<Vec<T>, String> {
    list.iter()
        .enumerate()
        .map(|(i, v)| parse(&format!("{what}[{i}]"), v))
        .collect()
}

fn joined(errors: Vec<String>) -> String {
    errors.join("; ")
}

fn need<T>(value: Option<T>, name: &str, action: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("action '{action}' needs '{name}'"))
}

fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

fn report_json(report: &StepReport) -> Result<Value, String> {
    let mut out = to_value(report)?;
    out["rejections"] = json!(report.rejections());
    out["ok"] = json!(report.rejections().is_empty());
    Ok(out)
}

impl QuestToolState {
    /// The session's quest world, for an editor panel hosted in the same process.
    pub fn world_mut(&mut self) -> (&mut QuestWorld, &SimWorld) {
        (&mut self.world, &self.sim)
    }

    pub fn call(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        let args = if args.is_null() {
            json!({})
        } else {
            args.clone()
        };
        match tool {
            "quest_load" => self.load(parse(tool, &args)?),
            "quest_reload" => self.reload(),
            "quest_inspect" => self.inspect(parse(tool, &args)?),
            "quest_advance" => self.advance(parse(tool, &args)?),
            "quest_control" => self.control(parse(tool, &args)?),
            "world_flags" => self.flags(parse(tool, &args)?),
            "director_inspect" => self.director_inspect(),
            "director_control" => self.director_control(parse(tool, &args)?),
            "quest_save" => {
                let a: QuestFileArgs = parse(tool, &args)?;
                let path = project_path(&a.path, "path", PathUse::Save)?;
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", a.path))?;
                }
                let bytes = write_section_file(&path, &self.world)?;
                Ok(json!({ "ok": true, "path": a.path, "bytes": bytes }))
            }
            "quest_restore" => {
                let a: QuestFileArgs = parse(tool, &args)?;
                let path = project_path(&a.path, "path", PathUse::Save)?;
                let warnings = read_section_file(&path, &mut self.world)?;
                Ok(json!({
                    "ok": true,
                    "warnings": warnings,
                    "state_version": self.world.state().version(),
                    "note": "players come back disconnected; send player_joined events",
                }))
            }
            "quest_snapshot" => self.snapshot(parse(tool, &args)?),
            "quest_edit" => self.edit(parse(tool, &args)?),
            other => Err(format!("unknown quest tool '{other}'")),
        }
    }

    fn load(&mut self, a: QuestLoadArgs) -> Result<Value, String> {
        if a.quest_paths.is_some() && a.quests.is_some() {
            return Err("give 'quest_paths' or 'quests', not both".to_string());
        }
        if a.director_path.is_some() && a.director.is_some() {
            return Err("give 'director_path' or 'director', not both".to_string());
        }
        let reset = a.reset.unwrap_or(false) || a.seed.is_some();
        let any = a.quest_paths.is_some()
            || a.quests.is_some()
            || a.director_path.is_some()
            || a.director.is_some();
        if !any && !reset {
            return Err("nothing to load".to_string());
        }
        let library = match &a.quests {
            Some(v) => Some(
                QuestLibrary::from_json(&[("inline".to_string(), v.to_string())])
                    .map_err(joined)?,
            ),
            None => None,
        };
        let config = match &a.director {
            Some(v) => Some(DirectorConfig::from_json("inline", &v.to_string()).map_err(joined)?),
            None => None,
        };
        let paths = a
            .quest_paths
            .map(|list| {
                list.iter()
                    .map(|p| project_path(p, "quest_paths", PathUse::QuestSource))
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?;
        let director_path = a
            .director_path
            .map(|p| project_path(&p, "director_path", PathUse::DirectorSource))
            .transpose()?;
        // A fresh world is only swapped in once everything has loaded.
        let mut fresh = reset.then(|| QuestWorld::new(a.seed.unwrap_or(DEFAULT_SEED)));
        let world = fresh.as_mut().unwrap_or(&mut self.world);
        let mut warnings = Vec::new();
        if library.is_some() || config.is_some() {
            if paths.is_some() || director_path.is_some() {
                return Err("load files and inline definitions in separate calls".to_string());
            }
            warnings = world
                .load_definitions(library, config)
                .map_err(joined)?
                .warnings;
        } else if paths.is_some() || director_path.is_some() {
            warnings = world
                .watch_definitions(paths, director_path)
                .map_err(joined)?
                .warnings;
        }
        if let Some(world) = fresh {
            self.world = world;
            self.sim = SimWorld::default();
        }
        let mut out = self.summary();
        out["warnings"] = json!(warnings);
        Ok(out)
    }

    fn summary(&self) -> Value {
        let library = self.world.quests().library();
        json!({
            "ok": true,
            "quests": library.quests.keys().collect::<Vec<_>>(),
            "director_loaded": self.world.director().is_some(),
            "state_version": self.world.state().version(),
        })
    }

    fn reload(&mut self) -> Result<Value, String> {
        let report = self.world.poll_reload().map_err(joined)?;
        let mut out = self.summary();
        out["quests_reloaded"] = json!(report.quests);
        out["director_reloaded"] = json!(report.director);
        out["warnings"] = json!(report.warnings);
        Ok(out)
    }

    fn inspect(&mut self, a: QuestInspectArgs) -> Result<Value, String> {
        let runtime = self.world.quests();
        let mut views = match a.player {
            Some(p) => {
                if !runtime.players().contains_key(&p) {
                    return Err(format!("player {p} never joined"));
                }
                runtime.views_for(p, 0)
            }
            None => runtime.views(),
        };
        let mut out = self.summary();
        if let Some(id) = &a.quest {
            let def = runtime
                .library()
                .quests
                .get(id)
                .ok_or_else(|| format!("unknown quest '{id}'"))?;
            out["definition"] = to_value(def)?;
            views.retain(|v| &v.quest == id);
        }
        out["instances"] = to_value(&views)?;
        out["players"] = to_value(runtime.players())?;
        Ok(out)
    }

    fn advance(&mut self, a: QuestAdvanceArgs) -> Result<Value, String> {
        // Parse everything before touching anything.
        let events: Vec<GameplayEvent> = parse_list("events", a.events.as_deref().unwrap_or(&[]))?;
        let mut sim = self.sim.clone();
        if let Some(list) = &a.players {
            let players: Vec<PlayerSnapshot> = parse_list("players", list)?;
            sim.players = players.into_iter().map(|p| (p.id, p)).collect();
        }
        if let Some(list) = &a.occluders {
            sim.occluders = parse_list::<Occluder>("occluders", list)?;
        }
        if let Some(list) = &a.enemies {
            sim.enemies = parse_list::<EnemySnapshot>("enemies", list)?;
        }
        if let Some(c) = a.conditions {
            sim.conditions = c;
        }
        if let Some(r) = a.region {
            sim.region = Some(r);
        }
        if let Some(s) = &a.signals {
            sim.signals = parse::<BTreeMap<String, f32>>("signals", s)?;
        }
        if let Some(list) = &a.items {
            sim.items = parse_list("items", list)?;
        }
        self.sim = sim;
        let report = self.world.step(a.dt.unwrap_or(0.0), &events, &self.sim);
        let mut out = report_json(&report)?;
        out["state_version"] = json!(self.world.state().version());
        Ok(out)
    }

    fn control(&mut self, a: QuestControlArgs) -> Result<Value, String> {
        let owner: Scope = a.owner.parse()?;
        let report = match a.action.as_str() {
            "start" => self.world.start_quest(&a.quest, owner, &self.sim)?,
            "complete_objective" => {
                let objective = need(a.objective, "objective", "complete_objective")?;
                self.world
                    .complete_objective(&a.quest, owner, &objective, &self.sim)?
            }
            "skip_step" => self.world.skip_step(&a.quest, owner, &self.sim)?,
            "fail" => self.world.fail_quest(&a.quest, owner, &self.sim)?,
            "reset" => self.world.reset_quest(&a.quest, owner, &self.sim)?,
            other => {
                return Err(format!(
                    "unknown action '{other}' (start, complete_objective, skip_step, fail, reset)"
                ))
            }
        };
        let mut out = report_json(&report)?;
        out["instance"] = match self.world.quests().instance(&a.quest, owner) {
            Some(i) => to_value(&self.world.quests().view(i))?,
            None => Value::Null,
        };
        Ok(out)
    }

    fn flags(&mut self, a: WorldFlagsArgs) -> Result<Value, String> {
        let action = a.action.unwrap_or_else(|| "list".to_string());
        let scope: Scope = a.scope.as_deref().unwrap_or("world").parse()?;
        match action.as_str() {
            "list" => {
                let mut entries = self.world.state().entries();
                if a.scope.is_some() {
                    entries.retain(|e| e.scope == scope);
                }
                Ok(json!({
                    "ok": true,
                    "version": self.world.state().version(),
                    "entries": to_value(&entries)?,
                }))
            }
            "get" => {
                let id = need(a.id, "id", "get")?;
                let value = self.world.state().get(scope, &id);
                Ok(json!({
                    "ok": true,
                    "scope": scope.to_string(),
                    "id": id,
                    "stored": self.world.state().stored(scope, &id).is_some(),
                    "value": to_value(&value)?,
                }))
            }
            "set" => {
                let id = need(a.id, "id", "set")?;
                let value: StateValue = parse("value", &need(a.value, "value", "set")?)?;
                report_json(&self.world.set_flag(scope, &id, value, &self.sim)?)
            }
            "add" => {
                let id = need(a.id, "id", "add")?;
                let amount = need(a.amount, "amount", "add")?;
                report_json(&self.world.add_counter(scope, &id, amount, &self.sim)?)
            }
            "remove" => {
                let id = need(a.id, "id", "remove")?;
                report_json(&self.world.remove_flag(scope, &id, &self.sim)?)
            }
            "declarations" => Ok(json!({
                "ok": true,
                "declarations": to_value(self.world.state().declarations())?,
            })),
            "delta" => {
                let player = need(a.player, "player", "delta")?;
                let r = self.world.replication_since(player, a.since.unwrap_or(0))?;
                Ok(json!({ "ok": true, "replication": to_value(&r)? }))
            }
            other => Err(format!(
                "unknown action '{other}' (list, get, set, add, remove, declarations, delta)"
            )),
        }
    }

    fn director_inspect(&mut self) -> Result<Value, String> {
        let director = self
            .world
            .director()
            .ok_or("no director tuning is loaded")?;
        let config = director.config();
        Ok(json!({
            "ok": true,
            "state": to_value(director.state())?,
            "events": config.events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            "tiers": config.tiers.iter().map(|t| t.tier).collect::<Vec<_>>(),
            "difficulties": config.difficulties.keys().collect::<Vec<_>>(),
            "tick_s": config.tick_s,
        }))
    }

    fn snapshot(&mut self, a: QuestSnapshotArgs) -> Result<Value, String> {
        let mut out = json!({ "ok": true, "inspection": to_value(&self.world.inspect())? });
        if a.definitions.unwrap_or(false) {
            out["definitions"] = to_value(&self.world.definitions())?;
        }
        if a.schema.unwrap_or(false) {
            out["edit_schema"] = edit_schema();
        }
        Ok(out)
    }

    fn edit(&mut self, a: QuestEditArgs) -> Result<Value, String> {
        let save = a.save_quests.is_some() || a.save_director.is_some();
        if a.edit.is_none() && !save {
            return Err("give 'edit', 'save_quests' or 'save_director'".to_string());
        }
        // Check where to save before changing anything.
        let quests = a
            .save_quests
            .map(|p| project_path(&p, "save_quests", PathUse::QuestOutput))
            .transpose()?;
        let director = a
            .save_director
            .map(|p| project_path(&p, "save_director", PathUse::DirectorOutput))
            .transpose()?;
        let mut out = json!({ "ok": true });
        if let Some(v) = &a.edit {
            let edit: Edit = parse("edit", v)?;
            let outcome = self.world.edit(&edit, &self.sim).map_err(joined)?;
            out = report_json(&outcome.report)?;
            out["warnings"] = json!(outcome.warnings);
        }
        if save {
            let applied = if a.edit.is_some() {
                "the edit was applied, but saving failed: "
            } else {
                ""
            };
            self.world
                .save_definitions(quests.as_deref(), director.as_deref())
                .map_err(|e| format!("{applied}{}", joined(e)))?;
            out["saved"] = json!(true);
        }
        out["revision"] = to_value(&self.world.revision())?;
        Ok(out)
    }

    fn director_control(&mut self, a: DirectorControlArgs) -> Result<Value, String> {
        let connected: Vec<u32> = self
            .world
            .quests()
            .connected()
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        let director = self
            .world
            .director_mut()
            .ok_or("no director tuning is loaded")?;
        let action = a.action.as_str();
        match action {
            "request" => {
                let event = need(a.event, "event", action)?;
                let players = a.players.unwrap_or_else(|| connected.clone());
                if let Some(p) = players.iter().find(|p| !connected.contains(p)) {
                    return Err(format!("player {p} is not connected"));
                }
                director.request(&event, players)?;
            }
            "set_tier" => director.set_tier(need(a.tier, "tier", action)?)?,
            "set_difficulty" => director.set_difficulty(a.difficulty.as_deref())?,
            "set_tension" => director.set_tension(
                need(a.player, "player", action)?,
                need(a.tension, "tension", action)?,
            )?,
            other => {
                return Err(format!(
                    "unknown action '{other}' (request, set_tier, set_difficulty, set_tension)"
                ))
            }
        }
        self.director_inspect()
    }
}
