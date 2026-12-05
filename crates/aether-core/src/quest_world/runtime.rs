//! Quest runtime: consumes gameplay events and time, advances steps, applies rewards.
//!
//! Co-op rules:
//! - A quest has one instance per world, per party or per player ([`ScopeKind`]).
//! - An objective is `shared` (one total for everyone in scope) or `each_player` (every connected
//!   player in scope must reach the target; a late joiner is required too while it is open, and a
//!   completed objective stays completed).
//! - Fail rules are checked before completion, and a rule that fired stays quiet until its
//!   conditions have been false once.

use super::defs::{
    seconds_to_us, CompleteWhen, Condition, Credit, FailOutcome, FailRule, FlagTest, Goal,
    ObjectiveDef, QuestDef, QuestLibrary, QuestState, Reward, StepDef, MAX_SECONDS,
};
use super::events::{GameplayEvent, PlayerId, WorldQueries};
use super::state::{Scope, ScopeKind, WorldState};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// Transitions allowed while settling one input before the runtime gives up.
const MAX_SETTLE_PASSES: usize = 64;
const MAX_HISTORY: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlayerRecord {
    pub party: u32,
    pub connected: bool,
    /// Version of the last join, leave or party change.
    pub changed_version: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveState {
    /// Goal type the progress was recorded for.
    pub kind: String,
    pub done: bool,
    pub shared: u64,
    pub per_player: BTreeMap<PlayerId, u64>,
    /// Entities already counted by a distinct interaction (player is `None` when shared).
    pub seen: BTreeSet<(Option<PlayerId>, u64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstanceStatus {
    Active,
    Completed,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestInstance {
    pub quest: String,
    pub owner: Scope,
    pub status: InstanceStatus,
    pub step: String,
    pub step_us: u64,
    pub objectives: BTreeMap<String, ObjectiveState>,
    /// Custom events counted during the current step.
    pub events_seen: BTreeMap<String, u64>,
    /// Remaining microseconds; zero means elapsed.
    pub timers: BTreeMap<String, u64>,
    pub step_timers: BTreeSet<String>,
    pub latched_rules: BTreeSet<String>,
    /// Steps completed, oldest first.
    pub history: VecDeque<String>,
    pub version: u64,
}

/// Something the runtime did or wants the game to do.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum QuestNotice {
    QuestStarted {
        quest: String,
        owner: Scope,
    },
    StepEntered {
        quest: String,
        owner: Scope,
        step: String,
    },
    ObjectiveCompleted {
        quest: String,
        owner: Scope,
        step: String,
        objective: String,
    },
    StepCompleted {
        quest: String,
        owner: Scope,
        step: String,
    },
    FailRuleFired {
        quest: String,
        owner: Scope,
        step: String,
        rule: String,
    },
    QuestCompleted {
        quest: String,
        owner: Scope,
    },
    QuestFailed {
        quest: String,
        owner: Scope,
    },
    GrantItem {
        quest: String,
        owner: Scope,
        players: Vec<PlayerId>,
        item: String,
        count: u32,
    },
    GrantXp {
        quest: String,
        owner: Scope,
        players: Vec<PlayerId>,
        amount: u32,
    },
    Emit {
        quest: String,
        owner: Scope,
        players: Vec<PlayerId>,
        name: String,
        params: BTreeMap<String, Value>,
    },
    Encounter {
        quest: String,
        owner: Scope,
        players: Vec<PlayerId>,
        event: String,
    },
    /// Input that could not be applied.
    Rejected {
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ObjectiveView {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub optional: bool,
    pub each_player: bool,
    pub done: bool,
    /// Shared total (seconds for `survive`).
    pub progress: f64,
    pub target: f64,
    pub per_player: BTreeMap<PlayerId, f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuestView {
    pub quest: String,
    pub title: String,
    pub owner: Scope,
    pub status: InstanceStatus,
    pub step: String,
    pub step_title: String,
    pub objectives: Vec<ObjectiveView>,
    /// Remaining seconds.
    pub timers: BTreeMap<String, f64>,
    pub history: Vec<String>,
    /// The loaded definitions no longer contain this quest; its progress is only kept.
    pub dormant: bool,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeSave {
    pub players: BTreeMap<PlayerId, PlayerRecord>,
    pub instances: Vec<QuestInstance>,
    pub requested: Vec<(String, Scope)>,
}

#[derive(Clone, Debug, Default)]
pub struct QuestRuntime {
    library: Arc<QuestLibrary>,
    players: BTreeMap<PlayerId, PlayerRecord>,
    instances: BTreeMap<(String, Scope), QuestInstance>,
    /// Starts asked for by rewards that wait for prerequisites.
    requested: BTreeSet<(String, Scope)>,
}

/// Mutable surroundings of one runtime call.
pub struct Ctx<'a> {
    pub state: &'a mut WorldState,
    pub queries: &'a dyn WorldQueries,
    pub notices: &'a mut Vec<QuestNotice>,
}

impl QuestRuntime {
    pub fn library(&self) -> &QuestLibrary {
        &self.library
    }

    pub fn players(&self) -> &BTreeMap<PlayerId, PlayerRecord> {
        &self.players
    }

    pub fn instance(&self, quest: &str, owner: Scope) -> Option<&QuestInstance> {
        self.instances.get(&(quest.to_string(), owner))
    }

    pub fn instances(&self) -> impl Iterator<Item = &QuestInstance> {
        self.instances.values()
    }

    pub fn connected(&self) -> Vec<(PlayerId, u32)> {
        self.players
            .iter()
            .filter(|(_, r)| r.connected)
            .map(|(id, r)| (*id, r.party))
            .collect()
    }

    pub fn party_of(&self, player: PlayerId) -> Option<u32> {
        self.players.get(&player).map(|r| r.party)
    }

    /// Connected players in a scope, ascending.
    pub fn members(&self, owner: Scope) -> Vec<PlayerId> {
        self.players
            .iter()
            .filter(|(id, r)| r.connected && owner.visible_to(**id, r.party))
            .map(|(id, _)| *id)
            .collect()
    }

    fn resolve(&self, kind: ScopeKind, owner: Scope) -> Option<Scope> {
        match (kind, owner) {
            (ScopeKind::World, _) => Some(Scope::World),
            (ScopeKind::Party, Scope::Party(p)) => Some(Scope::Party(p)),
            (ScopeKind::Party, Scope::Player(id)) => self.party_of(id).map(Scope::Party),
            (ScopeKind::Player, Scope::Player(id)) => Some(Scope::Player(id)),
            _ => None,
        }
    }

    /// Swap in new definitions and move live instances onto them. Returns what had to change.
    /// Call [`Self::settle`] (or [`Self::advance`]) afterwards.
    pub fn set_library(&mut self, library: Arc<QuestLibrary>, ctx: &mut Ctx<'_>) -> Vec<String> {
        self.library = library;
        self.migrate(ctx)
    }

    fn migrate(&mut self, ctx: &mut Ctx<'_>) -> Vec<String> {
        let mut warnings = Vec::new();
        let lib = self.library.clone();
        let keys: Vec<_> = self.instances.keys().cloned().collect();
        for key in keys {
            let original = self.instances[&key].clone();
            let mut inst = original.clone();
            let Some(def) = lib.quests.get(&inst.quest) else {
                warnings.push(format!(
                    "quest '{}' is not in the loaded definitions; its progress is kept",
                    inst.quest
                ));
                continue;
            };
            if ScopeKind::of(inst.owner) != def.scope {
                warnings.push(format!(
                    "quest '{}' changed scope; the instance for {} is dropped",
                    inst.quest, inst.owner
                ));
                self.instances.remove(&key);
                continue;
            }
            if inst.status != InstanceStatus::Active {
                continue;
            }
            match def.step(&inst.step) {
                None => {
                    warnings.push(format!(
                        "quest '{}' lost step '{}'; restarting at '{}'",
                        inst.quest, inst.step, def.start_step
                    ));
                    let start = def.start_step.clone();
                    self.enter_step(&mut inst, def, &start, ctx);
                }
                Some(step) => {
                    let mut kept = BTreeMap::new();
                    for o in &step.objectives {
                        let state = match inst.objectives.remove(&o.id) {
                            Some(s) if s.kind == o.goal.kind() => s,
                            Some(_) => {
                                warnings.push(format!(
                                    "quest '{}' objective '{}' changed type; progress cleared",
                                    inst.quest, o.id
                                ));
                                fresh_objective(o)
                            }
                            None => fresh_objective(o),
                        };
                        kept.insert(o.id.clone(), state);
                    }
                    inst.objectives = kept;
                }
            }
            if inst != original {
                inst.version = ctx.state.bump_version();
                self.instances.insert(key, inst);
            }
        }
        self.requested
            .retain(|(quest, _)| lib.quests.contains_key(quest));
        warnings
    }

    /// Apply events in order, settling after each. A run of joins and leaves settles once, so
    /// players who arrive together are all present when co-op objectives are judged.
    pub fn apply_all(&mut self, events: &[GameplayEvent], ctx: &mut Ctx<'_>) {
        for (i, event) in events.iter().enumerate() {
            self.apply(event, ctx);
            let batched = is_membership(event) && events.get(i + 1).is_some_and(is_membership);
            if !batched {
                self.settle(ctx);
            }
        }
    }

    fn apply(&mut self, event: &GameplayEvent, ctx: &mut Ctx<'_>) {
        use GameplayEvent as E;
        if !is_membership(event) {
            if let Some(p) = event.player() {
                if !self.players.get(&p).is_some_and(|r| r.connected) {
                    reject(ctx, format!("event from player {p}, who is not connected"));
                    return;
                }
            }
        }
        match event {
            E::PlayerJoined { player, party } => {
                let version = ctx.state.bump_version();
                self.players.insert(
                    *player,
                    PlayerRecord {
                        party: *party,
                        connected: true,
                        changed_version: version,
                    },
                );
            }
            E::PlayerLeft { player } => match self.players.get_mut(player) {
                Some(r) => {
                    r.connected = false;
                    r.changed_version = ctx.state.bump_version();
                }
                None => reject(ctx, format!("player {player} never joined")),
            },
            E::AreaEntered { player, area } => {
                self.credit(Some(*player), ctx, |o, _| match &o.goal {
                    Goal::ReachArea { area: a } if a == area => Some(Change::Set(1)),
                    _ => None,
                });
            }
            E::Interacted {
                player,
                entity,
                tags,
            } => {
                let entity = *entity;
                self.credit(Some(*player), ctx, |o, _| match &o.goal {
                    Goal::Interact { tag, distinct, .. } if tags.contains(tag) => {
                        Some(if *distinct {
                            Change::Distinct(entity)
                        } else {
                            Change::Add(1)
                        })
                    }
                    _ => None,
                });
            }
            E::ItemCollected {
                player,
                item,
                count,
            } => {
                self.credit(Some(*player), ctx, |o, _| match &o.goal {
                    Goal::Collect {
                        item: i,
                        count_held: false,
                        ..
                    } if i == item => Some(Change::Add(u64::from(*count))),
                    _ => None,
                });
            }
            E::PieceBuilt {
                player,
                piece,
                count,
            } => {
                self.credit(Some(*player), ctx, |o, _| match &o.goal {
                    Goal::Build { piece: p, .. } if p == piece => {
                        Some(Change::Add(u64::from(*count)))
                    }
                    _ => None,
                });
            }
            E::PieceRemoved {
                player,
                piece,
                count,
            } => {
                self.credit(Some(*player), ctx, |o, _| match &o.goal {
                    Goal::Build { piece: p, .. } if p == piece => {
                        Some(Change::Subtract(u64::from(*count)))
                    }
                    _ => None,
                });
            }
            E::Killed {
                player, archetype, ..
            } => {
                self.credit(*player, ctx, |o, _| match &o.goal {
                    Goal::Kill { archetype: a, .. } if a == archetype => Some(Change::Add(1)),
                    _ => None,
                });
            }
            E::Custom {
                name,
                player,
                amount,
            } => {
                let keys = self.listening(*player);
                self.hear(keys, name, u64::from(*amount), *player, ctx);
            }
            // Director inputs only.
            E::ShotFired { .. }
            | E::Explosion { .. }
            | E::Noise { .. }
            | E::DamageTaken { .. }
            | E::PlayerDowned { .. } => {}
        }
    }

    /// A custom event for every quest any of `players` takes part in, counted once per quest.
    pub fn announce(&mut self, players: &[PlayerId], name: &str, ctx: &mut Ctx<'_>) {
        let mut keys = BTreeSet::new();
        for p in players {
            if self.players.get(p).is_some_and(|r| r.connected) {
                keys.extend(self.listening(Some(*p)));
            }
        }
        self.hear(keys, name, 1, None, ctx);
        self.settle(ctx);
    }

    /// Count a custom event in the given instances.
    fn hear(
        &mut self,
        keys: impl IntoIterator<Item = (String, Scope)>,
        name: &str,
        amount: u64,
        player: Option<PlayerId>,
        ctx: &mut Ctx<'_>,
    ) {
        for key in keys {
            self.credit_one(&key, player, ctx, &|o, _| match &o.goal {
                Goal::Event { name: n, .. } if n == name => Some(Change::Add(amount)),
                _ => None,
            });
            // Remembering that it was heard changes nothing a replica sees, so the quest's
            // version moves only when an objective or a step does.
            if let Some(inst) = self.instances.get_mut(&key) {
                let seen = inst.events_seen.entry(name.to_string()).or_default();
                *seen = seen.saturating_add(amount);
            }
        }
    }

    /// Active instances an event from `player` (or from nobody in particular) concerns.
    fn listening(&self, player: Option<PlayerId>) -> Vec<(String, Scope)> {
        let who = player.and_then(|p| self.party_of(p).map(|party| (p, party)));
        self.instances
            .iter()
            .filter(|(_, i)| i.status == InstanceStatus::Active)
            .filter(|(_, i)| who.is_none_or(|(p, party)| i.owner.visible_to(p, party)))
            .map(|(k, _)| k.clone())
            .collect()
    }

    fn credit(
        &mut self,
        player: Option<PlayerId>,
        ctx: &mut Ctx<'_>,
        matches: impl Fn(&ObjectiveDef, &QuestInstance) -> Option<Change>,
    ) {
        for key in self.listening(player) {
            self.credit_one(&key, player, ctx, &matches);
        }
    }

    /// Add one input to the matching open objectives of one instance.
    fn credit_one(
        &mut self,
        key: &(String, Scope),
        player: Option<PlayerId>,
        ctx: &mut Ctx<'_>,
        matches: &dyn Fn(&ObjectiveDef, &QuestInstance) -> Option<Change>,
    ) {
        let lib = self.library.clone();
        let members = self.members(key.1);
        let Some(inst) = self.instances.get_mut(key) else {
            return;
        };
        let Some(step) = lib.quests.get(&inst.quest).and_then(|q| q.step(&inst.step)) else {
            return;
        };
        let mut touched = false;
        for o in &step.objectives {
            let Some(change) = matches(o, inst) else {
                continue;
            };
            let Some(state) = inst.objectives.get_mut(&o.id) else {
                continue;
            };
            if state.done {
                continue;
            }
            let targets: Vec<Option<PlayerId>> = match (o.credit, player) {
                (Credit::Shared, _) => vec![None],
                (Credit::EachPlayer, Some(p)) => vec![Some(p)],
                (Credit::EachPlayer, None) => members.iter().copied().map(Some).collect(),
            };
            for who in targets {
                touched |= apply_change(state, who, change);
            }
        }
        if touched {
            inst.version = ctx.state.bump_version();
        }
    }

    /// Move time forward: step clocks, timers and `survive` objectives. Then settle.
    pub fn advance(&mut self, dt_us: u64, ctx: &mut Ctx<'_>) {
        let lib = self.library.clone();
        let keys: Vec<_> = self.instances.keys().cloned().collect();
        for key in keys {
            let members = self.members(key.1);
            // Time stands still for an instance nobody is connected to.
            if members.is_empty() {
                continue;
            }
            let up: Vec<PlayerId> = members
                .iter()
                .copied()
                .filter(|p| !ctx.queries.player(*p).is_some_and(|s| s.downed))
                .collect();
            let Some(inst) = self.instances.get_mut(&key) else {
                continue;
            };
            if inst.status != InstanceStatus::Active {
                continue;
            }
            let Some(step) = lib.quests.get(&inst.quest).and_then(|q| q.step(&inst.step)) else {
                continue;
            };
            let mut visible = false;
            inst.step_us = inst.step_us.saturating_add(dt_us);
            for remaining in inst.timers.values_mut() {
                let next = remaining.saturating_sub(dt_us);
                visible |= whole_seconds(*remaining) != whole_seconds(next);
                *remaining = next;
            }
            for o in &step.objectives {
                let Goal::Survive { seconds } = o.goal else {
                    continue;
                };
                let target = seconds_to_us(seconds);
                let Some(state) = inst.objectives.get_mut(&o.id) else {
                    continue;
                };
                if state.done {
                    continue;
                }
                let mut add = |slot: &mut u64| {
                    let next = slot.saturating_add(dt_us).min(target);
                    visible |= whole_seconds(*slot) != whole_seconds(next) || next == target;
                    *slot = next;
                };
                match o.credit {
                    Credit::Shared => {
                        if !up.is_empty() {
                            add(&mut state.shared);
                        }
                    }
                    Credit::EachPlayer => {
                        for p in &up {
                            add(state.per_player.entry(*p).or_default());
                        }
                    }
                }
            }
            if visible {
                inst.version = ctx.state.bump_version();
            }
        }
        self.settle(ctx);
    }

    /// Start quests and take transitions until nothing more changes.
    pub fn settle(&mut self, ctx: &mut Ctx<'_>) {
        for _ in 0..MAX_SETTLE_PASSES {
            let mut changed = self.start_pending(ctx);
            let keys: Vec<_> = self.instances.keys().cloned().collect();
            for key in keys {
                changed |= self.evaluate(&key, ctx);
            }
            if !changed {
                return;
            }
        }
        reject(
            ctx,
            format!(
                "quests were still changing after {MAX_SETTLE_PASSES} passes; check for a loop"
            ),
        );
    }

    fn start_pending(&mut self, ctx: &mut Ctx<'_>) -> bool {
        let lib = self.library.clone();
        let mut wanted: BTreeSet<(String, Scope)> = self.requested.clone();
        for def in lib.quests.values().filter(|q| q.autostart) {
            for owner in self.owners(def.scope) {
                wanted.insert((def.id.clone(), owner));
            }
        }
        let mut changed = false;
        for key in wanted {
            let Some(def) = lib.quests.get(&key.0) else {
                continue;
            };
            let requested = self.requested.contains(&key);
            match self.instances.get(&key).map(|i| i.status) {
                None => {}
                // A reward may restart a failed quest.
                Some(InstanceStatus::Failed) if requested => {}
                Some(_) => {
                    self.requested.remove(&key);
                    continue;
                }
            }
            if self.prerequisites_hold(def, key.1, ctx) {
                self.requested.remove(&key);
                self.begin(def, key.1, ctx);
                changed = true;
            }
        }
        changed
    }

    /// Owners that currently have at least one connected player.
    fn owners(&self, kind: ScopeKind) -> BTreeSet<Scope> {
        self.connected()
            .into_iter()
            .map(|(player, party)| match kind {
                ScopeKind::World => Scope::World,
                ScopeKind::Party => Scope::Party(party),
                ScopeKind::Player => Scope::Player(player),
            })
            .collect()
    }

    fn prerequisites_hold(&self, def: &QuestDef, owner: Scope, ctx: &Ctx<'_>) -> bool {
        let empty = blank_instance(def, owner);
        def.prerequisites
            .iter()
            .all(|c| self.holds(c, &empty, ctx.state, ctx.queries))
    }

    fn begin(&mut self, def: &QuestDef, owner: Scope, ctx: &mut Ctx<'_>) {
        let mut inst = blank_instance(def, owner);
        ctx.notices.push(QuestNotice::QuestStarted {
            quest: def.id.clone(),
            owner,
        });
        self.enter_step(&mut inst, def, &def.start_step, ctx);
        inst.version = ctx.state.bump_version();
        self.instances.insert((def.id.clone(), owner), inst);
    }

    fn enter_step(
        &mut self,
        inst: &mut QuestInstance,
        def: &QuestDef,
        id: &str,
        ctx: &mut Ctx<'_>,
    ) {
        let Some(step) = def.step(id) else {
            reject(ctx, format!("quest '{}' has no step '{id}'", def.id));
            inst.status = InstanceStatus::Failed;
            return;
        };
        inst.step = step.id.clone();
        inst.step_us = 0;
        inst.events_seen.clear();
        inst.step_timers.clear();
        inst.objectives = step
            .objectives
            .iter()
            .map(|o| (o.id.clone(), fresh_objective(o)))
            .collect();
        ctx.notices.push(QuestNotice::StepEntered {
            quest: inst.quest.clone(),
            owner: inst.owner,
            step: step.id.clone(),
        });
        self.rewards(&step.on_enter, inst, true, ctx);
    }

    fn rewards(
        &mut self,
        rewards: &[Reward],
        inst: &mut QuestInstance,
        entering: bool,
        ctx: &mut Ctx<'_>,
    ) {
        for reward in rewards {
            let quest = inst.quest.clone();
            let owner = inst.owner;
            let players = self.members(owner);
            match reward {
                Reward::SetFlag { id, scope, value } => match self.resolve(*scope, owner) {
                    Some(s) => {
                        if let Err(e) = ctx.state.set(s, id, value.clone()) {
                            reject(ctx, e);
                        }
                    }
                    None => reject(
                        ctx,
                        format!("quest '{quest}': no {scope:?} scope for '{id}'"),
                    ),
                },
                Reward::AddCounter { id, scope, amount } => match self.resolve(*scope, owner) {
                    Some(s) => {
                        if let Err(e) = ctx.state.add(s, id, *amount) {
                            reject(ctx, e);
                        }
                    }
                    None => reject(
                        ctx,
                        format!("quest '{quest}': no {scope:?} scope for '{id}'"),
                    ),
                },
                Reward::StartTimer { timer, seconds } => {
                    inst.timers.insert(timer.clone(), seconds_to_us(*seconds));
                    if entering {
                        inst.step_timers.insert(timer.clone());
                    }
                }
                Reward::CancelTimer { timer } => {
                    inst.timers.remove(timer);
                }
                Reward::StartQuest { quest: target } => {
                    for t in self.start_targets(target, owner) {
                        self.requested.insert((target.clone(), t));
                    }
                }
                Reward::GrantItem { item, count } => ctx.notices.push(QuestNotice::GrantItem {
                    quest,
                    owner,
                    players,
                    item: item.clone(),
                    count: *count,
                }),
                Reward::GrantXp { amount } => ctx.notices.push(QuestNotice::GrantXp {
                    quest,
                    owner,
                    players,
                    amount: *amount,
                }),
                Reward::Emit { name, params } => ctx.notices.push(QuestNotice::Emit {
                    quest,
                    owner,
                    players,
                    name: name.clone(),
                    params: params.clone(),
                }),
                Reward::Encounter { event } => ctx.notices.push(QuestNotice::Encounter {
                    quest,
                    owner,
                    players,
                    event: event.clone(),
                }),
            }
        }
    }

    /// Owners of `quest` reached by a reward given to `from`.
    fn start_targets(&self, quest: &str, from: Scope) -> Vec<Scope> {
        let Some(def) = self.library.quests.get(quest) else {
            return Vec::new();
        };
        match def.scope {
            ScopeKind::World => vec![Scope::World],
            ScopeKind::Party => match from {
                Scope::Party(p) => vec![Scope::Party(p)],
                Scope::Player(id) => self.party_of(id).map(Scope::Party).into_iter().collect(),
                Scope::World => self.owners(ScopeKind::Party).into_iter().collect(),
            },
            ScopeKind::Player => self.members(from).into_iter().map(Scope::Player).collect(),
        }
    }

    fn holds(
        &self,
        c: &Condition,
        inst: &QuestInstance,
        state: &WorldState,
        queries: &dyn WorldQueries,
    ) -> bool {
        match c {
            Condition::Flag { test } => self.flag_holds(test, inst.owner, state),
            Condition::Quest { quest, state: want } => {
                let mut related = self
                    .instances
                    .values()
                    .filter(|i| &i.quest == quest && self.related(inst.owner, i.owner))
                    .peekable();
                if related.peek().is_none() {
                    return *want == QuestState::NotStarted;
                }
                related.any(|i| {
                    matches!(
                        (want, i.status),
                        (QuestState::Active, InstanceStatus::Active)
                            | (QuestState::Completed, InstanceStatus::Completed)
                            | (QuestState::Failed, InstanceStatus::Failed)
                    )
                })
            }
            Condition::TimerElapsed { timer } => inst.timers.get(timer) == Some(&0),
            Condition::StepTime { seconds } => inst.step_us >= seconds_to_us(*seconds),
            Condition::EventSeen { name, count } => {
                inst.events_seen.get(name).copied().unwrap_or(0) >= u64::from(*count)
            }
            Condition::AllPlayersDown => {
                let members = self.members(inst.owner);
                !members.is_empty()
                    && members
                        .iter()
                        .all(|p| queries.player(*p).is_some_and(|s| s.downed))
            }
            Condition::ObjectiveDone { objective } => {
                inst.objectives.get(objective).is_some_and(|o| o.done)
            }
            Condition::Not { condition } => !self.holds(condition, inst, state, queries),
            Condition::Any { conditions } => conditions
                .iter()
                .any(|c| self.holds(c, inst, state, queries)),
        }
    }

    /// Whether an instance owned by `other` is visible from `me` (either one contains the other).
    fn related(&self, me: Scope, other: Scope) -> bool {
        match (me, other) {
            (Scope::World, _) | (_, Scope::World) => true,
            (Scope::Party(a), Scope::Party(b)) => a == b,
            (Scope::Player(a), Scope::Player(b)) => a == b,
            (Scope::Player(p), Scope::Party(party)) | (Scope::Party(party), Scope::Player(p)) => {
                self.party_of(p) == Some(party)
            }
        }
    }

    fn flag_holds(&self, test: &FlagTest, owner: Scope, state: &WorldState) -> bool {
        match self.resolve(test.scope, owner) {
            Some(scope) => test.holds(state.get(scope, &test.id).as_ref()),
            None => false,
        }
    }

    /// Update derived progress for one instance and take at most one transition.
    fn evaluate(&mut self, key: &(String, Scope), ctx: &mut Ctx<'_>) -> bool {
        let lib = self.library.clone();
        let Some(current) = self.instances.get(key) else {
            return false;
        };
        if current.status != InstanceStatus::Active {
            return false;
        }
        let Some(def) = lib.quests.get(&current.quest) else {
            return false;
        };
        let Some(step) = def.step(&current.step) else {
            return false;
        };
        let mut inst = current.clone();
        let members = self.members(inst.owner);
        if members.is_empty() {
            return false;
        }
        self.derive(&mut inst, step, &members, ctx);

        let mut changed = false;
        let rules = def
            .fail_when
            .iter()
            .map(|r| (format!("q:{}", r.id), r))
            .chain(
                step.fail_when
                    .iter()
                    .map(|r| (format!("s:{}:{}", step.id, r.id), r)),
            );
        let mut fired: Option<&FailRule> = None;
        for (latch, rule) in rules {
            let on = rule
                .when
                .iter()
                .all(|c| self.holds(c, &inst, ctx.state, ctx.queries));
            if !on {
                inst.latched_rules.remove(&latch);
            } else if fired.is_none() && !inst.latched_rules.contains(&latch) {
                inst.latched_rules.insert(latch);
                fired = Some(rule);
            }
        }

        if let Some(rule) = fired {
            ctx.notices.push(QuestNotice::FailRuleFired {
                quest: inst.quest.clone(),
                owner: inst.owner,
                step: step.id.clone(),
                rule: rule.id.clone(),
            });
            match &rule.outcome {
                FailOutcome::FailQuest => self.finish(&mut inst, def, InstanceStatus::Failed, ctx),
                FailOutcome::RestartStep => {
                    for timer in std::mem::take(&mut inst.step_timers) {
                        inst.timers.remove(&timer);
                    }
                    self.enter_step(&mut inst, def, &step.id, ctx);
                }
                FailOutcome::Goto(next) => self.enter_step(&mut inst, def, next, ctx),
            }
            changed = true;
        } else {
            for o in &step.objectives {
                let Some(state) = inst.objectives.get_mut(&o.id) else {
                    continue;
                };
                if state.done || !met(o, state, &members) {
                    continue;
                }
                state.done = true;
                changed = true;
                ctx.notices.push(QuestNotice::ObjectiveCompleted {
                    quest: inst.quest.clone(),
                    owner: inst.owner,
                    step: step.id.clone(),
                    objective: o.id.clone(),
                });
            }
            if step_complete(step, &inst) {
                self.complete_step(&mut inst, def, step, ctx);
                changed = true;
            }
        }

        if changed || inst != self.instances[key] {
            inst.version = ctx.state.bump_version();
            self.instances.insert(key.clone(), inst);
        }
        changed
    }

    /// Progress that comes from asking the game rather than from events.
    fn derive(
        &self,
        inst: &mut QuestInstance,
        step: &StepDef,
        members: &[PlayerId],
        ctx: &Ctx<'_>,
    ) {
        for o in &step.objectives {
            if inst.objectives.get(&o.id).is_none_or(|s| s.done) {
                continue;
            }
            let per_player: Vec<(PlayerId, u64)> = match &o.goal {
                Goal::ReachArea { area } => {
                    let Some(area) = self.library.areas.get(area) else {
                        continue;
                    };
                    members
                        .iter()
                        .filter(|p| {
                            ctx.queries
                                .player(**p)
                                .is_some_and(|s| !s.downed && area.contains(s.position))
                        })
                        .map(|p| (*p, 1))
                        .collect()
                }
                Goal::Collect {
                    item,
                    count_held: true,
                    ..
                } => members
                    .iter()
                    .map(|p| (*p, u64::from(ctx.queries.item_count(*p, item))))
                    .collect(),
                Goal::Flag { test } => {
                    let on = u64::from(self.flag_holds(test, inst.owner, ctx.state));
                    if let Some(s) = inst.objectives.get_mut(&o.id) {
                        s.shared = on;
                    }
                    continue;
                }
                Goal::Timer { timer } => {
                    let on = u64::from(inst.timers.get(timer) == Some(&0));
                    if let Some(s) = inst.objectives.get_mut(&o.id) {
                        s.shared = on;
                    }
                    continue;
                }
                _ => continue,
            };
            let Some(state) = inst.objectives.get_mut(&o.id) else {
                continue;
            };
            let held = matches!(o.goal, Goal::Collect { .. });
            match o.credit {
                Credit::Shared => {
                    let total = per_player.iter().map(|(_, n)| n).sum::<u64>();
                    if held {
                        state.shared = total;
                    } else if total > 0 {
                        state.shared = 1;
                    }
                }
                Credit::EachPlayer => {
                    for (p, n) in per_player {
                        state.per_player.insert(p, n);
                    }
                }
            }
        }
    }

    fn complete_step(
        &mut self,
        inst: &mut QuestInstance,
        def: &QuestDef,
        step: &StepDef,
        ctx: &mut Ctx<'_>,
    ) {
        // Branch conditions see the step as it ended, plus whatever its rewards just wrote.
        self.rewards(&step.on_complete, inst, false, ctx);
        let next = step
            .branches
            .iter()
            .find(|b| {
                b.when
                    .iter()
                    .all(|c| self.holds(c, inst, ctx.state, ctx.queries))
            })
            .map_or(step.next.as_ref(), |b| b.next.as_ref());
        ctx.notices.push(QuestNotice::StepCompleted {
            quest: inst.quest.clone(),
            owner: inst.owner,
            step: step.id.clone(),
        });
        if inst.history.len() >= MAX_HISTORY {
            inst.history.pop_front();
        }
        inst.history.push_back(step.id.clone());
        match next {
            Some(next) => self.enter_step(inst, def, next, ctx),
            None => self.finish(inst, def, InstanceStatus::Completed, ctx),
        }
    }

    fn finish(
        &mut self,
        inst: &mut QuestInstance,
        def: &QuestDef,
        status: InstanceStatus,
        ctx: &mut Ctx<'_>,
    ) {
        inst.status = status;
        inst.timers.clear();
        inst.step_timers.clear();
        let (quest, owner) = (inst.quest.clone(), inst.owner);
        if status == InstanceStatus::Completed {
            ctx.notices
                .push(QuestNotice::QuestCompleted { quest, owner });
            self.rewards(&def.on_complete, inst, false, ctx);
        } else {
            ctx.notices.push(QuestNotice::QuestFailed { quest, owner });
            self.rewards(&def.on_fail, inst, false, ctx);
        }
    }

    /// Start a quest by hand. Its prerequisites must hold.
    pub fn start(&mut self, quest: &str, owner: Scope, ctx: &mut Ctx<'_>) -> Result<(), String> {
        let lib = self.library.clone();
        let def = lib
            .quests
            .get(quest)
            .ok_or_else(|| format!("unknown quest '{quest}'"))?;
        if ScopeKind::of(owner) != def.scope {
            return Err(format!(
                "quest '{quest}' is {:?}-scoped; '{owner}' is not",
                def.scope
            ));
        }
        match self.instance(quest, owner).map(|i| i.status) {
            Some(InstanceStatus::Active) => {
                return Err(format!("quest '{quest}' is already active"))
            }
            Some(InstanceStatus::Completed) => {
                return Err(format!("quest '{quest}' is already completed"))
            }
            Some(InstanceStatus::Failed) | None => {}
        }
        if !self.prerequisites_hold(def, owner, ctx) {
            return Err(format!("quest '{quest}': prerequisites do not hold"));
        }
        self.begin(def, owner, ctx);
        self.settle(ctx);
        Ok(())
    }

    fn active(&self, quest: &str, owner: Scope) -> Result<QuestInstance, String> {
        match self.instance(quest, owner) {
            Some(i) if i.status == InstanceStatus::Active => Ok(i.clone()),
            Some(_) => Err(format!("quest '{quest}' for {owner} is not active")),
            None => Err(format!("quest '{quest}' has not started for {owner}")),
        }
    }

    /// Mark one objective of the current step done.
    pub fn complete_objective(
        &mut self,
        quest: &str,
        owner: Scope,
        objective: &str,
        ctx: &mut Ctx<'_>,
    ) -> Result<(), String> {
        let mut inst = self.active(quest, owner)?;
        let state = inst
            .objectives
            .get_mut(objective)
            .ok_or_else(|| format!("step '{}' has no objective '{objective}'", inst.step))?;
        if state.done {
            return Err(format!("objective '{objective}' is already done"));
        }
        state.done = true;
        ctx.notices.push(QuestNotice::ObjectiveCompleted {
            quest: quest.to_string(),
            owner,
            step: inst.step.clone(),
            objective: objective.to_string(),
        });
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    /// Complete the current step whatever its objectives say.
    pub fn skip_step(
        &mut self,
        quest: &str,
        owner: Scope,
        ctx: &mut Ctx<'_>,
    ) -> Result<(), String> {
        let mut inst = self.active(quest, owner)?;
        let lib = self.library.clone();
        let (def, step) = lib
            .quests
            .get(quest)
            .and_then(|d| d.step(&inst.step).map(|s| (d, s)))
            .ok_or_else(|| format!("quest '{quest}' is not in the loaded definitions"))?;
        self.complete_step(&mut inst, def, step, ctx);
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    /// Put a quest that has an instance into any of its steps, reviving it if it had ended.
    pub fn goto_step(
        &mut self,
        quest: &str,
        owner: Scope,
        step: &str,
        ctx: &mut Ctx<'_>,
    ) -> Result<(), String> {
        let lib = self.library.clone();
        let def = lib
            .quests
            .get(quest)
            .ok_or_else(|| format!("quest '{quest}' is not in the loaded definitions"))?;
        if def.step(step).is_none() {
            return Err(format!("quest '{quest}' has no step '{step}'"));
        }
        let mut inst = self
            .instance(quest, owner)
            .cloned()
            .ok_or_else(|| format!("quest '{quest}' has not started for {owner}"))?;
        inst.status = InstanceStatus::Active;
        for timer in std::mem::take(&mut inst.step_timers) {
            inst.timers.remove(&timer);
        }
        inst.latched_rules.clear();
        self.enter_step(&mut inst, def, step, ctx);
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    /// Overwrite the progress of an objective of the current step, in goal units. Goals read
    /// from the game (`flag`, `timer`, held items) are recomputed straight afterwards.
    pub fn set_progress(
        &mut self,
        quest: &str,
        owner: Scope,
        objective: &str,
        player: Option<PlayerId>,
        amount: f64,
        ctx: &mut Ctx<'_>,
    ) -> Result<(), String> {
        let mut inst = self.active(quest, owner)?;
        let lib = self.library.clone();
        let goal = lib
            .quests
            .get(quest)
            .and_then(|d| d.step(&inst.step))
            .and_then(|s| s.objectives.iter().find(|o| o.id == objective))
            .ok_or_else(|| format!("step '{}' has no objective '{objective}'", inst.step))?;
        if !(amount.is_finite() && amount >= 0.0) {
            return Err(format!("amount must not be negative, is {amount}"));
        }
        let scale = if matches!(goal.goal, Goal::Survive { .. }) {
            1e6
        } else {
            1.0
        };
        let target = goal.goal.target();
        let units = ((amount * scale).round() as u64).min(target);
        let state = inst
            .objectives
            .get_mut(objective)
            .ok_or_else(|| format!("objective '{objective}' has no progress"))?;
        match (goal.credit, player) {
            (Credit::EachPlayer, Some(p)) => {
                if !self.members(owner).contains(&p) {
                    return Err(format!("player {p} does not take part for {owner}"));
                }
                state.per_player.insert(p, units);
            }
            (Credit::EachPlayer, None) => {
                return Err(format!("objective '{objective}' needs a player"))
            }
            (Credit::Shared, Some(_)) => return Err(format!("objective '{objective}' is shared")),
            (Credit::Shared, None) => state.shared = units,
        }
        // Lowering progress reopens the objective; settling closes it again if it is met.
        state.done = false;
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    /// Set the remaining time of a quest timer, creating it if needed.
    pub fn set_timer(
        &mut self,
        quest: &str,
        owner: Scope,
        timer: &str,
        seconds: f32,
        ctx: &mut Ctx<'_>,
    ) -> Result<(), String> {
        if !(seconds.is_finite() && (0.0..=MAX_SECONDS).contains(&seconds)) {
            return Err(format!(
                "seconds must be in 0..={MAX_SECONDS}, is {seconds}"
            ));
        }
        let mut inst = self.active(quest, owner)?;
        inst.timers
            .insert(timer.to_string(), seconds_to_us(seconds));
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    pub fn fail(&mut self, quest: &str, owner: Scope, ctx: &mut Ctx<'_>) -> Result<(), String> {
        let mut inst = self.active(quest, owner)?;
        let lib = self.library.clone();
        let def = lib
            .quests
            .get(quest)
            .ok_or_else(|| format!("quest '{quest}' is not in the loaded definitions"))?;
        self.finish(&mut inst, def, InstanceStatus::Failed, ctx);
        inst.version = ctx.state.bump_version();
        self.instances.insert((quest.to_string(), owner), inst);
        self.settle(ctx);
        Ok(())
    }

    /// Forget an instance. An autostart quest begins again at once. Flags are not undone.
    pub fn reset(&mut self, quest: &str, owner: Scope, ctx: &mut Ctx<'_>) -> Result<(), String> {
        let key = (quest.to_string(), owner);
        self.requested.remove(&key);
        self.instances
            .remove(&key)
            .ok_or_else(|| format!("quest '{quest}' has not started for {owner}"))?;
        // Replicas learn about removals through a full resync of the affected players.
        let version = ctx.state.bump_version();
        for (id, r) in self.players.iter_mut() {
            if owner.visible_to(*id, r.party) {
                r.changed_version = version;
            }
        }
        self.settle(ctx);
        Ok(())
    }

    pub fn view(&self, inst: &QuestInstance) -> QuestView {
        let def = self.library.quests.get(&inst.quest);
        let step = def.and_then(|d| d.step(&inst.step));
        let objectives = step
            .map(|s| {
                s.objectives
                    .iter()
                    .filter_map(|o| {
                        let st = inst.objectives.get(&o.id)?;
                        let scale = if matches!(o.goal, Goal::Survive { .. }) {
                            1e-6
                        } else {
                            1.0
                        };
                        let target = o.goal.target();
                        Some(ObjectiveView {
                            id: o.id.clone(),
                            title: o.title.clone(),
                            kind: o.goal.kind().to_string(),
                            optional: o.optional,
                            each_player: o.credit == Credit::EachPlayer,
                            done: st.done,
                            progress: st.shared.min(target) as f64 * scale,
                            target: target as f64 * scale,
                            per_player: st
                                .per_player
                                .iter()
                                .map(|(p, n)| (*p, (*n).min(target) as f64 * scale))
                                .collect(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        QuestView {
            quest: inst.quest.clone(),
            title: def.map(|d| d.title.clone()).unwrap_or_default(),
            owner: inst.owner,
            status: inst.status,
            step: inst.step.clone(),
            step_title: step.map(|s| s.title.clone()).unwrap_or_default(),
            objectives,
            timers: inst
                .timers
                .iter()
                .map(|(k, v)| (k.clone(), *v as f64 * 1e-6))
                .collect(),
            history: inst.history.iter().cloned().collect(),
            dormant: def.is_none(),
            version: inst.version,
        }
    }

    /// Quests a player can see, changed after `since`.
    pub fn views_for(&self, player: PlayerId, since: u64) -> Vec<QuestView> {
        let Some(record) = self.players.get(&player) else {
            return Vec::new();
        };
        self.instances
            .values()
            .filter(|i| i.owner.visible_to(player, record.party) && i.version > since)
            .map(|i| self.view(i))
            .collect()
    }

    pub fn views(&self) -> Vec<QuestView> {
        self.instances.values().map(|i| self.view(i)).collect()
    }

    pub fn save(&self) -> RuntimeSave {
        RuntimeSave {
            players: self.players.clone(),
            instances: self.instances.values().cloned().collect(),
            requested: self.requested.iter().cloned().collect(),
        }
    }

    /// Rebuild from a save under `library`. Players come back disconnected until they rejoin.
    pub fn restore(
        library: Arc<QuestLibrary>,
        save: &RuntimeSave,
        ctx: &mut Ctx<'_>,
    ) -> Result<(Self, Vec<String>), String> {
        let mut out = QuestRuntime {
            library,
            players: save.players.clone(),
            instances: BTreeMap::new(),
            requested: save.requested.iter().cloned().collect(),
        };
        for r in out.players.values_mut() {
            r.connected = false;
        }
        for inst in &save.instances {
            let key = (inst.quest.clone(), inst.owner);
            if out.instances.insert(key, inst.clone()).is_some() {
                return Err(format!(
                    "save holds quest '{}' twice for {}",
                    inst.quest, inst.owner
                ));
            }
        }
        let warnings = out.migrate(ctx);
        Ok((out, warnings))
    }
}

#[derive(Clone, Copy)]
enum Change {
    Set(u64),
    Add(u64),
    Subtract(u64),
    Distinct(u64),
}

fn apply_change(state: &mut ObjectiveState, who: Option<PlayerId>, change: Change) -> bool {
    let amount = match change {
        Change::Distinct(entity) => {
            if !state.seen.insert((who, entity)) {
                return false;
            }
            Change::Add(1)
        }
        other => other,
    };
    let slot = match who {
        None => &mut state.shared,
        Some(p) => state.per_player.entry(p).or_default(),
    };
    let before = *slot;
    *slot = match amount {
        Change::Set(n) => n,
        Change::Add(n) => before.saturating_add(n),
        Change::Subtract(n) => before.saturating_sub(n),
        Change::Distinct(_) => unreachable!("converted above"),
    };
    *slot != before
}

fn fresh_objective(o: &ObjectiveDef) -> ObjectiveState {
    ObjectiveState {
        kind: o.goal.kind().to_string(),
        ..ObjectiveState::default()
    }
}

fn blank_instance(def: &QuestDef, owner: Scope) -> QuestInstance {
    QuestInstance {
        quest: def.id.clone(),
        owner,
        status: InstanceStatus::Active,
        step: def.start_step.clone(),
        step_us: 0,
        objectives: BTreeMap::new(),
        events_seen: BTreeMap::new(),
        timers: BTreeMap::new(),
        step_timers: BTreeSet::new(),
        latched_rules: BTreeSet::new(),
        history: VecDeque::new(),
        version: 0,
    }
}

fn met(o: &ObjectiveDef, state: &ObjectiveState, members: &[PlayerId]) -> bool {
    let target = o.goal.target();
    match o.credit {
        Credit::Shared => state.shared >= target,
        // Never vacuously true: with nobody connected nothing completes.
        Credit::EachPlayer => {
            !members.is_empty()
                && members
                    .iter()
                    .all(|p| state.per_player.get(p).copied().unwrap_or(0) >= target)
        }
    }
}

fn step_complete(step: &StepDef, inst: &QuestInstance) -> bool {
    let mut required = step
        .objectives
        .iter()
        .filter(|o| !o.optional)
        .map(|o| inst.objectives.get(&o.id).is_some_and(|s| s.done));
    match step.complete_when {
        CompleteWhen::All => required.all(|d| d),
        CompleteWhen::Any => required.any(|d| d),
    }
}

fn whole_seconds(us: u64) -> u64 {
    us.div_ceil(1_000_000)
}

fn is_membership(event: &GameplayEvent) -> bool {
    matches!(
        event,
        GameplayEvent::PlayerJoined { .. } | GameplayEvent::PlayerLeft { .. }
    )
}

fn reject(ctx: &mut Ctx<'_>, reason: String) {
    ctx.notices.push(QuestNotice::Rejected { reason });
}
