//! Quest definitions as data: JSON types, validation, a merged library and file hot reload.
//!
//! The published JSON Schema (`docs/quests/quest_pack.schema.json`) is generated from these types.
//! At load time the same types reject unknown or mistyped fields, then [`QuestLibrary::build`]
//! checks every cross reference and reports all problems at once.

use super::state::{validate_id, FlagDecl, ScopeKind, StateValue, ValueType};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

pub const QUEST_SCHEMA_VERSION: u32 = 1;
/// Largest definition file that will be read.
pub const MAX_DEF_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Longest timer or survive duration.
pub const MAX_SECONDS: f32 = 10_000_000.0;

fn one() -> u32 {
    1
}

fn yes() -> bool {
    true
}

fn party_scope() -> ScopeKind {
    ScopeKind::Party
}

fn world_scope() -> ScopeKind {
    ScopeKind::World
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestPack {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flags: Vec<FlagDecl>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub areas: Vec<AreaDef>,
    #[serde(default)]
    pub quests: Vec<QuestDef>,
}

/// A named sphere in world space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AreaDef {
    pub id: String,
    pub center: [f32; 3],
    pub radius: f32,
}

impl AreaDef {
    pub fn contains(&self, p: [f32; 3]) -> bool {
        let d: f32 = (0..3).map(|i| (p[i] - self.center[i]).powi(2)).sum();
        d <= self.radius * self.radius
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct QuestDef {
    pub id: String,
    pub title: String,
    /// One instance for the whole world, per party, or per player.
    #[serde(default = "party_scope")]
    pub scope: ScopeKind,
    /// Start by itself as soon as the prerequisites hold.
    #[serde(default)]
    pub autostart: bool,
    /// All must hold before the quest can start.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prerequisites: Vec<Condition>,
    pub start_step: String,
    pub steps: Vec<StepDef>,
    /// Checked in every step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail_when: Vec<FailRule>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_complete: Vec<Reward>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_fail: Vec<Reward>,
}

impl QuestDef {
    pub fn step(&self, id: &str) -> Option<&StepDef> {
        self.steps.iter().find(|s| s.id == id)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompleteWhen {
    /// Every non-optional objective.
    #[default]
    All,
    /// Any one non-optional objective.
    Any,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StepDef {
    pub id: String,
    #[serde(default)]
    pub title: String,
    pub objectives: Vec<ObjectiveDef>,
    #[serde(default)]
    pub complete_when: CompleteWhen,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_enter: Vec<Reward>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on_complete: Vec<Reward>,
    /// Step that follows. Absent: the quest completes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// Checked in order when the step completes; the first whose conditions all hold wins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<Branch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fail_when: Vec<FailRule>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Credit {
    /// Everyone in the quest's scope adds to one total.
    #[default]
    Shared,
    /// Every connected player in scope must reach the target themselves.
    EachPlayer,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveDef {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub credit: Credit,
    pub goal: Goal,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Goal {
    ReachArea {
        area: String,
    },
    Interact {
        tag: String,
        #[serde(default = "one")]
        count: u32,
        /// Count each entity once.
        #[serde(default = "yes")]
        distinct: bool,
    },
    Collect {
        item: String,
        count: u32,
        /// Progress is what players hold now (asked from the game), not what they pick up.
        #[serde(default)]
        count_held: bool,
    },
    Build {
        piece: String,
        #[serde(default = "one")]
        count: u32,
    },
    /// Time in this step during which the player (or, shared, anyone) is not downed.
    Survive {
        seconds: f32,
    },
    /// A timer started by a reward has run out.
    Timer {
        timer: String,
    },
    Kill {
        archetype: String,
        #[serde(default = "one")]
        count: u32,
    },
    Event {
        name: String,
        #[serde(default = "one")]
        count: u32,
    },
    Flag {
        test: FlagTest,
    },
}

impl Goal {
    /// Amount that completes the objective (microseconds for `survive`).
    pub fn target(&self) -> u64 {
        match self {
            Goal::Interact { count, .. }
            | Goal::Collect { count, .. }
            | Goal::Build { count, .. }
            | Goal::Kill { count, .. }
            | Goal::Event { count, .. } => u64::from(*count),
            Goal::Survive { seconds } => seconds_to_us(*seconds),
            Goal::ReachArea { .. } | Goal::Timer { .. } | Goal::Flag { .. } => 1,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Goal::ReachArea { .. } => "reach_area",
            Goal::Interact { .. } => "interact",
            Goal::Collect { .. } => "collect",
            Goal::Build { .. } => "build",
            Goal::Survive { .. } => "survive",
            Goal::Timer { .. } => "timer",
            Goal::Kill { .. } => "kill",
            Goal::Event { .. } => "event",
            Goal::Flag { .. } => "flag",
        }
    }
}

pub fn seconds_to_us(seconds: f32) -> u64 {
    (f64::from(seconds.max(0.0)) * 1_000_000.0).round() as u64
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    #[default]
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlagTest {
    pub id: String,
    /// Resolved against the quest instance: its party or player.
    #[serde(default = "world_scope")]
    pub scope: ScopeKind,
    #[serde(default)]
    pub op: CompareOp,
    pub value: StateValue,
}

impl FlagTest {
    /// An unset flag compares as `false`, `0` or `""`.
    pub fn holds(&self, actual: Option<&StateValue>) -> bool {
        let zero = match self.value.value_type() {
            ValueType::Flag => StateValue::Flag(false),
            ValueType::Counter => StateValue::Counter(0),
            ValueType::Text => StateValue::Text(String::new()),
        };
        let actual = actual.unwrap_or(&zero);
        match (self.op, actual, &self.value) {
            (CompareOp::Eq, a, b) => a == b,
            (CompareOp::Ne, a, b) => a != b,
            (op, StateValue::Counter(a), StateValue::Counter(b)) => match op {
                CompareOp::Gt => a > b,
                CompareOp::Ge => a >= b,
                CompareOp::Lt => a < b,
                CompareOp::Le => a <= b,
                CompareOp::Eq | CompareOp::Ne => unreachable!("handled above"),
            },
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum QuestState {
    NotStarted,
    Active,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    Flag {
        test: FlagTest,
    },
    /// State of another quest, seen from this instance's scope.
    Quest {
        quest: String,
        state: QuestState,
    },
    TimerElapsed {
        timer: String,
    },
    /// Seconds spent in the current step.
    StepTime {
        seconds: f32,
    },
    /// A custom event arrived during the current step.
    EventSeen {
        name: String,
        #[serde(default = "one")]
        count: u32,
    },
    /// There is at least one connected player in scope and every one is downed.
    AllPlayersDown,
    ObjectiveDone {
        objective: String,
    },
    Not {
        condition: Box<Condition>,
    },
    Any {
        conditions: Vec<Condition>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Branch {
    pub when: Vec<Condition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FailOutcome {
    #[default]
    FailQuest,
    /// Clear objective progress and timers started by the step, then run `on_enter` again.
    RestartStep,
    Goto(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FailRule {
    pub id: String,
    /// All must hold.
    pub when: Vec<Condition>,
    #[serde(default)]
    pub outcome: FailOutcome,
}

/// What a quest does when something happens. Items, experience and `emit` are handed to the game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Reward {
    SetFlag {
        id: String,
        #[serde(default = "world_scope")]
        scope: ScopeKind,
        value: StateValue,
    },
    AddCounter {
        id: String,
        #[serde(default = "world_scope")]
        scope: ScopeKind,
        amount: i64,
    },
    StartTimer {
        timer: String,
        seconds: f32,
    },
    CancelTimer {
        timer: String,
    },
    /// Starts when that quest's prerequisites hold (at once if they already do).
    StartQuest {
        quest: String,
    },
    GrantItem {
        item: String,
        #[serde(default = "one")]
        count: u32,
    },
    GrantXp {
        amount: u32,
    },
    Emit {
        name: String,
        #[serde(default)]
        params: BTreeMap<String, Value>,
    },
    /// Ask the Director to run one of its events for this instance's players.
    Encounter {
        event: String,
    },
}

/// All loaded packs merged and checked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct QuestLibrary {
    pub flags: BTreeMap<String, FlagDecl>,
    pub areas: BTreeMap<String, AreaDef>,
    pub quests: BTreeMap<String, QuestDef>,
}

/// Parse one pack. Unknown fields and wrong types are errors with a line and column.
pub fn parse_pack(source: &str, json: &str) -> Result<QuestPack, String> {
    serde_json::from_str(json).map_err(|e| format!("{source}: {e}"))
}

pub fn quest_pack_schema() -> Value {
    serde_json::to_value(schemars::schema_for!(QuestPack)).expect("schema serialises")
}

impl QuestLibrary {
    /// Merge packs and validate. Returns every problem found.
    pub fn build(packs: &[(String, QuestPack)]) -> Result<Self, Vec<String>> {
        let mut lib = QuestLibrary::default();
        let mut errors = Vec::new();
        for (source, pack) in packs {
            if pack.schema_version != QUEST_SCHEMA_VERSION {
                errors.push(format!(
                    "{source}: schema_version {} is not {QUEST_SCHEMA_VERSION}",
                    pack.schema_version
                ));
            }
            for f in &pack.flags {
                if let Err(e) = f.validate() {
                    errors.push(format!("{source}: {e}"));
                }
                if lib.flags.insert(f.id.clone(), f.clone()).is_some() {
                    errors.push(format!("{source}: flag '{}' is declared twice", f.id));
                }
            }
            for a in &pack.areas {
                if let Err(e) = validate_id(&a.id) {
                    errors.push(format!("{source}: area {e}"));
                }
                if !(a.radius.is_finite() && a.radius > 0.0)
                    || a.center.iter().any(|v| !v.is_finite())
                {
                    errors.push(format!(
                        "{source}: area '{}' needs a finite centre and radius > 0",
                        a.id
                    ));
                }
                if lib.areas.insert(a.id.clone(), a.clone()).is_some() {
                    errors.push(format!("{source}: area '{}' is defined twice", a.id));
                }
            }
            for q in &pack.quests {
                if lib.quests.insert(q.id.clone(), q.clone()).is_some() {
                    errors.push(format!("{source}: quest '{}' is defined twice", q.id));
                }
            }
        }
        for quest in lib.quests.values() {
            Checker {
                lib: &lib,
                quest,
                timers: timers_started(quest),
                errors: &mut errors,
            }
            .run();
        }
        if errors.is_empty() {
            Ok(lib)
        } else {
            Err(errors)
        }
    }

    /// Parse and build from `(source name, JSON text)` pairs.
    pub fn from_json(sources: &[(String, String)]) -> Result<Self, Vec<String>> {
        let mut packs = Vec::new();
        let mut errors = Vec::new();
        for (name, text) in sources {
            match parse_pack(name, text) {
                Ok(p) => packs.push((name.clone(), p)),
                Err(e) => errors.push(e),
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        Self::build(&packs)
    }

    /// Director events named by `encounter` rewards.
    pub fn encounter_refs(&self) -> BTreeSet<(String, String)> {
        let mut out = BTreeSet::new();
        for q in self.quests.values() {
            for r in all_rewards(q) {
                if let Reward::Encounter { event } = r {
                    out.insert((q.id.clone(), event.clone()));
                }
            }
        }
        out
    }
}

fn all_rewards(q: &QuestDef) -> impl Iterator<Item = &Reward> {
    q.on_complete.iter().chain(&q.on_fail).chain(
        q.steps
            .iter()
            .flat_map(|s| s.on_enter.iter().chain(&s.on_complete)),
    )
}

fn timers_started(q: &QuestDef) -> BTreeSet<String> {
    all_rewards(q)
        .filter_map(|r| match r {
            Reward::StartTimer { timer, .. } => Some(timer.clone()),
            _ => None,
        })
        .collect()
}

/// Which conditions make sense at a given place in a quest.
#[derive(Clone, Copy)]
enum Place<'a> {
    Prerequisite,
    QuestRule,
    Step(&'a StepDef),
}

struct Checker<'a> {
    lib: &'a QuestLibrary,
    quest: &'a QuestDef,
    timers: BTreeSet<String>,
    errors: &'a mut Vec<String>,
}

impl<'a> Checker<'a> {
    fn fail(&mut self, at: &str, msg: impl std::fmt::Display) {
        self.errors
            .push(format!("quest '{}'{at}: {msg}", self.quest.id));
    }

    fn id(&mut self, at: &str, what: &str, id: &str) {
        if let Err(e) = validate_id(id) {
            self.fail(at, format!("{what} {e}"));
        }
    }

    fn seconds(&mut self, at: &str, seconds: f32) {
        if !(seconds.is_finite() && seconds > 0.0 && seconds <= MAX_SECONDS) {
            self.fail(
                at,
                format!("seconds {seconds} must be in (0, {MAX_SECONDS}]"),
            );
        }
    }

    fn count(&mut self, at: &str, count: u32) {
        if count == 0 {
            self.fail(at, "count must be at least 1");
        }
    }

    fn flag(&mut self, at: &str, id: &str, scope: ScopeKind, value_type: ValueType) {
        let allowed = match self.quest.scope {
            ScopeKind::World => scope == ScopeKind::World,
            ScopeKind::Party => scope != ScopeKind::Player,
            ScopeKind::Player => true,
        };
        if !allowed {
            self.fail(
                at,
                format!(
                    "a {:?}-scoped quest cannot use the {scope:?}-scoped flag '{id}'",
                    self.quest.scope
                ),
            );
        }
        match self.lib.flags.get(id) {
            None => self.fail(at, format!("flag '{id}' is not declared")),
            Some(d) => {
                let (want_scope, want_type) = (d.scope, d.value_type);
                if want_scope != scope || want_type != value_type {
                    self.fail(
                        at,
                        format!(
                            "flag '{id}' is declared {want_type:?}/{want_scope:?} but used as {value_type:?}/{scope:?}"
                        ),
                    );
                }
            }
        }
    }

    fn flag_test(&mut self, at: &str, t: &FlagTest) {
        self.flag(at, &t.id, t.scope, t.value.value_type());
        if !matches!(t.op, CompareOp::Eq | CompareOp::Ne)
            && t.value.value_type() != ValueType::Counter
        {
            self.fail(at, format!("flag '{}': only counters can be ordered", t.id));
        }
    }

    fn timer(&mut self, at: &str, timer: &str) {
        if !self.timers.contains(timer) {
            self.fail(
                at,
                format!("timer '{timer}' is never started by this quest"),
            );
        }
    }

    fn condition(&mut self, at: &str, c: &Condition, place: Place<'_>) {
        let step_only = |me: &mut Self, name: &str| {
            if matches!(place, Place::Prerequisite) {
                me.fail(at, format!("'{name}' cannot be a prerequisite"));
            }
        };
        match c {
            Condition::Flag { test } => self.flag_test(at, test),
            Condition::Quest { quest, .. } => {
                if !self.lib.quests.contains_key(quest) {
                    self.fail(at, format!("unknown quest '{quest}'"));
                }
            }
            Condition::TimerElapsed { timer } => {
                step_only(self, "timer_elapsed");
                self.timer(at, timer);
            }
            Condition::StepTime { seconds } => {
                step_only(self, "step_time");
                self.seconds(at, *seconds);
            }
            Condition::EventSeen { name, count } => {
                step_only(self, "event_seen");
                self.id(at, "event", name);
                self.count(at, *count);
            }
            Condition::AllPlayersDown => step_only(self, "all_players_down"),
            Condition::ObjectiveDone { objective } => match place {
                Place::Step(s) => {
                    if !s.objectives.iter().any(|o| &o.id == objective) {
                        self.fail(at, format!("unknown objective '{objective}'"));
                    }
                }
                _ => self.fail(at, "'objective_done' only works inside a step"),
            },
            Condition::Not { condition } => self.condition(at, condition, place),
            Condition::Any { conditions } => {
                if conditions.is_empty() {
                    self.fail(at, "'any' needs at least one condition");
                }
                for c in conditions {
                    self.condition(at, c, place);
                }
            }
        }
    }

    fn reward(&mut self, at: &str, r: &Reward) {
        match r {
            Reward::SetFlag { id, scope, value } => self.flag(at, id, *scope, value.value_type()),
            Reward::AddCounter { id, scope, .. } => self.flag(at, id, *scope, ValueType::Counter),
            Reward::StartTimer { timer, seconds } => {
                self.id(at, "timer", timer);
                self.seconds(at, *seconds);
            }
            Reward::CancelTimer { timer } => self.timer(at, timer),
            Reward::StartQuest { quest } => {
                if !self.lib.quests.contains_key(quest) {
                    self.fail(at, format!("unknown quest '{quest}'"));
                }
            }
            Reward::GrantItem { item, count } => {
                self.id(at, "item", item);
                self.count(at, *count);
            }
            Reward::GrantXp { .. } => {}
            Reward::Emit { name, .. } => self.id(at, "event", name),
            Reward::Encounter { event } => self.id(at, "encounter", event),
        }
    }

    fn fail_rules(&mut self, at: &str, rules: &[FailRule], place: Place<'_>) {
        let mut seen = BTreeSet::new();
        for rule in rules {
            let at = format!("{at} fail rule '{}'", rule.id);
            self.id(&at, "fail rule", &rule.id);
            if !seen.insert(&rule.id) {
                self.fail(&at, "duplicate id");
            }
            if rule.when.is_empty() {
                self.fail(&at, "'when' needs at least one condition");
            }
            for c in &rule.when {
                self.condition(&at, c, place);
            }
            if let FailOutcome::Goto(step) = &rule.outcome {
                if self.quest.step(step).is_none() {
                    self.fail(&at, format!("goto unknown step '{step}'"));
                }
            }
        }
    }

    fn run(mut self) {
        let q = self.quest;
        self.id("", "quest", &q.id);
        if q.autostart && q.steps.is_empty() {
            self.fail("", "has no steps");
        }
        if q.step(&q.start_step).is_none() {
            self.fail("", format!("start_step '{}' does not exist", q.start_step));
        }
        for c in &q.prerequisites {
            self.condition(" prerequisites", c, Place::Prerequisite);
        }
        self.fail_rules("", &q.fail_when, Place::QuestRule);
        for r in q.on_complete.iter().chain(&q.on_fail) {
            self.reward(" rewards", r);
        }
        let mut step_ids = BTreeSet::new();
        for step in &q.steps {
            let at = format!(" step '{}'", step.id);
            self.id(&at, "step", &step.id);
            if !step_ids.insert(&step.id) {
                self.fail(&at, "duplicate step id");
            }
            if !step.objectives.iter().any(|o| !o.optional) {
                self.fail(&at, "needs at least one objective that is not optional");
            }
            let mut objective_ids = BTreeSet::new();
            for o in &step.objectives {
                let at = format!("{at} objective '{}'", o.id);
                self.id(&at, "objective", &o.id);
                if !objective_ids.insert(&o.id) {
                    self.fail(&at, "duplicate objective id");
                }
                match &o.goal {
                    Goal::ReachArea { area } => {
                        if !self.lib.areas.contains_key(area) {
                            self.fail(&at, format!("unknown area '{area}'"));
                        }
                    }
                    Goal::Interact { tag, count, .. } => {
                        self.id(&at, "tag", tag);
                        self.count(&at, *count);
                    }
                    Goal::Collect { item, count, .. } => {
                        self.id(&at, "item", item);
                        self.count(&at, *count);
                    }
                    Goal::Build { piece, count } => {
                        self.id(&at, "piece", piece);
                        self.count(&at, *count);
                    }
                    Goal::Survive { seconds } => self.seconds(&at, *seconds),
                    Goal::Timer { timer } => self.timer(&at, timer),
                    Goal::Kill { archetype, count } => {
                        self.id(&at, "archetype", archetype);
                        self.count(&at, *count);
                    }
                    Goal::Event { name, count } => {
                        self.id(&at, "event", name);
                        self.count(&at, *count);
                    }
                    Goal::Flag { test } => self.flag_test(&at, test),
                }
                if o.credit == Credit::EachPlayer
                    && matches!(o.goal, Goal::Timer { .. } | Goal::Flag { .. })
                {
                    self.fail(&at, "timer and flag goals are always shared");
                }
            }
            for r in step.on_enter.iter().chain(&step.on_complete) {
                self.reward(&at, r);
            }
            self.fail_rules(&at, &step.fail_when, Place::Step(step));
            if let Some(next) = &step.next {
                if q.step(next).is_none() {
                    self.fail(&at, format!("next step '{next}' does not exist"));
                }
            }
            for b in &step.branches {
                if b.when.is_empty() {
                    self.fail(&at, "a branch needs at least one condition");
                }
                for c in &b.when {
                    self.condition(&at, c, Place::Step(step));
                }
                if let Some(next) = &b.next {
                    if q.step(next).is_none() {
                        self.fail(&at, format!("branch target '{next}' does not exist"));
                    }
                }
            }
        }
        self.reachability();
    }

    fn reachability(&mut self) {
        let q = self.quest;
        let mut reached = BTreeSet::new();
        let mut open = vec![q.start_step.as_str()];
        let mut ends = false;
        let quest_gotos = || {
            q.fail_when.iter().filter_map(|r| match &r.outcome {
                FailOutcome::Goto(s) => Some(s.as_str()),
                _ => None,
            })
        };
        open.extend(quest_gotos());
        while let Some(id) = open.pop() {
            let Some(step) = q.step(id) else { continue };
            if !reached.insert(step.id.as_str()) {
                continue;
            }
            let exits = step
                .branches
                .iter()
                .map(|b| b.next.as_deref())
                .chain([step.next.as_deref()]);
            for exit in exits {
                match exit {
                    Some(s) => open.push(s),
                    None => ends = true,
                }
            }
            open.extend(step.fail_when.iter().filter_map(|r| match &r.outcome {
                FailOutcome::Goto(s) => Some(s.as_str()),
                _ => None,
            }));
        }
        let lost: Vec<&str> = q
            .steps
            .iter()
            .map(|s| s.id.as_str())
            .filter(|s| !reached.contains(s))
            .collect();
        if !lost.is_empty() {
            self.fail("", format!("steps never reached: {}", lost.join(", ")));
        }
        if !reached.is_empty() && !ends {
            self.fail("", "no path completes the quest");
        }
    }
}

/// `(file name, contents)` pairs.
type Sources = Vec<(String, String)>;

/// Definition files on disk, re-read when their contents change.
#[derive(Clone, Debug, Default)]
pub struct WatchedFiles {
    /// Files, or directories whose `*.json` files are all read.
    roots: Vec<PathBuf>,
    digest: [u8; 32],
}

impl WatchedFiles {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        Self {
            roots,
            digest: [0; 32],
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    fn files(&self) -> Result<Vec<PathBuf>, String> {
        let mut out = Vec::new();
        for root in &self.roots {
            if root.is_dir() {
                let mut found: Vec<PathBuf> = std::fs::read_dir(root)
                    .map_err(|e| format!("{}: {e}", root.display()))?
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|p| p.extension().is_some_and(|x| x == "json") && p.is_file())
                    .collect();
                found.sort();
                out.extend(found);
            } else {
                out.push(root.clone());
            }
        }
        if out.is_empty() {
            return Err("no definition files found".to_string());
        }
        Ok(out)
    }

    fn read(&self) -> Result<(Sources, [u8; 32]), String> {
        let mut sources = Vec::new();
        let mut hash = Sha256::new();
        for path in self.files()? {
            let text = read_def_file(&path)?;
            let name = path.display().to_string();
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text.as_bytes());
            sources.push((name, text));
        }
        Ok((sources, hash.finalize().into()))
    }

    /// Read all files now.
    pub fn load(&mut self) -> Result<Vec<(String, String)>, String> {
        let (sources, digest) = self.read()?;
        self.digest = digest;
        Ok(sources)
    }

    /// `Some` when the contents differ from the last read. A file that is unreadable (for
    /// instance mid-save) is an error and is retried on the next poll.
    pub fn poll(&mut self) -> Result<Option<Vec<(String, String)>>, String> {
        let (sources, digest) = self.read()?;
        if digest == self.digest {
            return Ok(None);
        }
        self.digest = digest;
        Ok(Some(sources))
    }
}

pub fn read_def_file(path: &Path) -> Result<String, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_DEF_FILE_BYTES {
        return Err(format!(
            "{}: larger than {MAX_DEF_FILE_BYTES} bytes",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text
        .strip_prefix('\u{feff}')
        .map(str::to_string)
        .unwrap_or(text))
}
