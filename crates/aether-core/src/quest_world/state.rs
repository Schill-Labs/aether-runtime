//! Typed world flags and counters with scoping, change events and a versioned snapshot.
//!
//! Every mutation takes the next value of one monotonically increasing version number. That gives
//! save files a deterministic snapshot and gives a network layer "everything that changed since
//! version N". Removals are kept as tombstones so a delta can carry them.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

/// Longest accepted identifier.
pub const MAX_ID_LEN: usize = 96;
/// Longest accepted text value.
pub const MAX_TEXT_LEN: usize = 512;
/// Undrained change events kept before the oldest are dropped (the drop count is reported).
pub const MAX_PENDING_CHANGES: usize = 4096;

/// Identifiers are lowercase ASCII, digits, `_ . -`, so they stay stable across files and saves.
pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID_LEN {
        return Err(format!("id '{id}' must be 1..={MAX_ID_LEN} characters"));
    }
    if !id
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-'))
    {
        return Err(format!("id '{id}' may only use a-z, 0-9, '_', '.' and '-'"));
    }
    Ok(())
}

/// Who a value (or a quest instance) belongs to.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    World,
    Party(u32),
    Player(u32),
}

impl Scope {
    /// Visible to a player of `party`: world values, that party's values and the player's own.
    pub fn visible_to(self, player: u32, party: u32) -> bool {
        match self {
            Scope::World => true,
            Scope::Party(p) => p == party,
            Scope::Player(p) => p == player,
        }
    }
}

impl std::fmt::Display for Scope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Scope::World => f.write_str("world"),
            Scope::Party(p) => write!(f, "party:{p}"),
            Scope::Player(p) => write!(f, "player:{p}"),
        }
    }
}

impl std::str::FromStr for Scope {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let bad = || format!("scope '{s}' must be 'world', 'party:<n>' or 'player:<n>'");
        match s.split_once(':') {
            None if s == "world" => Ok(Scope::World),
            Some(("party", n)) => n.parse().map(Scope::Party).map_err(|_| bad()),
            Some(("player", n)) => n.parse().map(Scope::Player).map_err(|_| bad()),
            _ => Err(bad()),
        }
    }
}

/// A typed value. A flag never silently turns into a counter or text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StateValue {
    Flag(bool),
    Counter(i64),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Flag,
    Counter,
    Text,
}

impl StateValue {
    pub fn value_type(&self) -> ValueType {
        match self {
            StateValue::Flag(_) => ValueType::Flag,
            StateValue::Counter(_) => ValueType::Counter,
            StateValue::Text(_) => ValueType::Text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    World,
    Party,
    Player,
}

impl ScopeKind {
    pub fn of(scope: Scope) -> Self {
        match scope {
            Scope::World => ScopeKind::World,
            Scope::Party(_) => ScopeKind::Party,
            Scope::Player(_) => ScopeKind::Player,
        }
    }
}

/// Declared type, scope and default of one flag id (comes from definition files).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FlagDecl {
    pub id: String,
    #[serde(rename = "type")]
    pub value_type: ValueType,
    pub scope: ScopeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<StateValue>,
}

impl FlagDecl {
    pub fn validate(&self) -> Result<(), String> {
        validate_id(&self.id)?;
        if let Some(d) = &self.default {
            if d.value_type() != self.value_type {
                return Err(format!("flag '{}': default has the wrong type", self.id));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Slot {
    /// `None` is a tombstone.
    value: Option<StateValue>,
    version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateEntry {
    pub scope: Scope,
    pub id: String,
    /// `None` means the value was removed.
    pub value: Option<StateValue>,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateChange {
    pub version: u64,
    pub scope: Scope,
    pub id: String,
    pub old: Option<StateValue>,
    pub new: Option<StateValue>,
}

/// Full store contents, sorted by (scope, id), so equal stores serialise identically.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateSnapshot {
    pub epoch: u64,
    pub version: u64,
    pub tombstone_floor: u64,
    pub entries: Vec<StateEntry>,
}

/// Changes after `since`. When `full` is set the receiver must drop its copy first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StateDelta {
    pub epoch: u64,
    pub since: u64,
    pub version: u64,
    pub full: bool,
    pub entries: Vec<StateEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorldState {
    decls: BTreeMap<String, FlagDecl>,
    slots: BTreeMap<(Scope, String), Slot>,
    version: u64,
    /// Identifies one history of versions. A restore starts a new one.
    epoch: u64,
    tombstone_floor: u64,
    changes: VecDeque<StateChange>,
    dropped_changes: u64,
}

impl WorldState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn epoch(&self) -> u64 {
        self.epoch
    }

    /// A network layer may pick its own session epoch.
    pub fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
    }

    /// Take the next version number, for state kept outside the store (quest instances).
    pub fn bump_version(&mut self) -> u64 {
        self.version += 1;
        self.version
    }

    /// Replace the declarations. Fails, changing nothing, if a stored value contradicts them.
    pub fn set_declarations(&mut self, decls: BTreeMap<String, FlagDecl>) -> Result<(), String> {
        self.check_declarations(&decls)?;
        self.decls = decls;
        Ok(())
    }

    pub fn check_declarations(&self, decls: &BTreeMap<String, FlagDecl>) -> Result<(), String> {
        for ((scope, id), slot) in &self.slots {
            if let (Some(value), Some(decl)) = (&slot.value, decls.get(id)) {
                if value.value_type() != decl.value_type || ScopeKind::of(*scope) != decl.scope {
                    return Err(format!(
                        "flag '{id}' is stored as {:?} in scope {scope}, which contradicts its declaration",
                        value.value_type()
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn declarations(&self) -> &BTreeMap<String, FlagDecl> {
        &self.decls
    }

    /// The stored value, without declaration defaults.
    pub fn stored(&self, scope: Scope, id: &str) -> Option<&StateValue> {
        self.slots
            .get(&(scope, id.to_string()))
            .and_then(|s| s.value.as_ref())
    }

    /// The stored value, else the declared default for that scope kind.
    pub fn get(&self, scope: Scope, id: &str) -> Option<StateValue> {
        if let Some(v) = self.stored(scope, id) {
            return Some(v.clone());
        }
        let decl = self.decls.get(id)?;
        (decl.scope == ScopeKind::of(scope))
            .then(|| decl.default.clone())
            .flatten()
    }

    fn check_write(&self, scope: Scope, id: &str, value: &StateValue) -> Result<(), String> {
        validate_id(id)?;
        if let StateValue::Text(t) = value {
            if t.len() > MAX_TEXT_LEN {
                return Err(format!("flag '{id}': text is longer than {MAX_TEXT_LEN}"));
            }
        }
        if let Some(decl) = self.decls.get(id) {
            if decl.value_type != value.value_type() {
                return Err(format!(
                    "flag '{id}' is declared {:?}, not {:?}",
                    decl.value_type,
                    value.value_type()
                ));
            }
            if decl.scope != ScopeKind::of(scope) {
                return Err(format!(
                    "flag '{id}' is declared {:?}-scoped, not {scope}",
                    decl.scope
                ));
            }
        } else if let Some(old) = self.stored(scope, id) {
            if old.value_type() != value.value_type() {
                return Err(format!(
                    "flag '{id}' in {scope} holds {:?}, not {:?}",
                    old.value_type(),
                    value.value_type()
                ));
            }
        }
        Ok(())
    }

    /// Store a value. Returns `false` (and takes no version) when nothing changed.
    pub fn set(&mut self, scope: Scope, id: &str, value: StateValue) -> Result<bool, String> {
        self.check_write(scope, id, &value)?;
        if self.stored(scope, id) == Some(&value) {
            return Ok(false);
        }
        self.write(scope, id, Some(value));
        Ok(true)
    }

    /// Add to a counter, saturating. A missing counter starts at its default, else 0.
    pub fn add(&mut self, scope: Scope, id: &str, amount: i64) -> Result<i64, String> {
        let current = match self.get(scope, id) {
            None => 0,
            Some(StateValue::Counter(n)) => n,
            Some(other) => {
                return Err(format!(
                    "flag '{id}' in {scope} is {:?}, not a counter",
                    other.value_type()
                ))
            }
        };
        let next = current.saturating_add(amount);
        self.set(scope, id, StateValue::Counter(next))?;
        Ok(next)
    }

    /// Remove a stored value (declared defaults apply again).
    pub fn remove(&mut self, scope: Scope, id: &str) -> bool {
        if self.stored(scope, id).is_none() {
            return false;
        }
        self.write(scope, id, None);
        true
    }

    fn write(&mut self, scope: Scope, id: &str, value: Option<StateValue>) {
        let version = self.bump_version();
        let old = self
            .slots
            .insert(
                (scope, id.to_string()),
                Slot {
                    value: value.clone(),
                    version,
                },
            )
            .and_then(|s| s.value);
        if self.changes.len() >= MAX_PENDING_CHANGES {
            self.changes.pop_front();
            self.dropped_changes += 1;
        }
        self.changes.push_back(StateChange {
            version,
            scope,
            id: id.to_string(),
            old,
            new: value,
        });
    }

    /// Change events since the last drain, oldest first.
    pub fn drain_changes(&mut self) -> Vec<StateChange> {
        std::mem::take(&mut self.changes).into()
    }

    pub fn dropped_changes(&self) -> u64 {
        self.dropped_changes
    }

    fn entry(key: &(Scope, String), slot: &Slot) -> StateEntry {
        StateEntry {
            scope: key.0,
            id: key.1.clone(),
            value: slot.value.clone(),
            version: slot.version,
        }
    }

    /// Stored values (not tombstones), sorted.
    pub fn entries(&self) -> Vec<StateEntry> {
        self.slots
            .iter()
            .filter(|(_, s)| s.value.is_some())
            .map(|(k, s)| Self::entry(k, s))
            .collect()
    }

    pub fn snapshot(&self) -> StateSnapshot {
        StateSnapshot {
            epoch: self.epoch,
            version: self.version,
            tombstone_floor: self.tombstone_floor,
            entries: self.slots.iter().map(|(k, s)| Self::entry(k, s)).collect(),
        }
    }

    /// Rebuild from a snapshot under the given declarations. Validates everything first.
    pub fn from_snapshot(
        snap: &StateSnapshot,
        decls: BTreeMap<String, FlagDecl>,
    ) -> Result<Self, String> {
        let mut slots = BTreeMap::new();
        for e in &snap.entries {
            validate_id(&e.id)?;
            if e.version > snap.version {
                return Err(format!("flag '{}' is newer than its snapshot", e.id));
            }
            let slot = Slot {
                value: e.value.clone(),
                version: e.version,
            };
            if slots.insert((e.scope, e.id.clone()), slot).is_some() {
                return Err(format!("flag '{}' appears twice in {}", e.id, e.scope));
            }
        }
        let mut out = Self {
            decls: BTreeMap::new(),
            slots,
            version: snap.version,
            epoch: snap.epoch,
            tombstone_floor: snap.tombstone_floor,
            changes: VecDeque::new(),
            dropped_changes: 0,
        };
        out.set_declarations(decls)?;
        Ok(out)
    }

    /// Entries changed after `since` that pass `visible`. Falls back to a full delta when `since`
    /// is 0, older than the compaction floor or newer than this store.
    pub fn delta_since(&self, since: u64, visible: impl Fn(Scope) -> bool) -> StateDelta {
        let full = since == 0 || since < self.tombstone_floor || since > self.version;
        let entries = self
            .slots
            .iter()
            .filter(|((scope, _), slot)| {
                visible(*scope)
                    && if full {
                        slot.value.is_some()
                    } else {
                        slot.version > since
                    }
            })
            .map(|(k, s)| Self::entry(k, s))
            .collect();
        StateDelta {
            epoch: self.epoch,
            since: if full { 0 } else { since },
            version: self.version,
            full,
            entries,
        }
    }

    /// Apply a delta to a replica. A gap or another epoch is refused; ask for a full delta then.
    pub fn apply_delta(&mut self, delta: &StateDelta) -> Result<(), String> {
        if !delta.full {
            if delta.epoch != self.epoch {
                return Err(format!(
                    "delta epoch {} does not match replica epoch {}",
                    delta.epoch, self.epoch
                ));
            }
            if delta.since > self.version {
                return Err(format!(
                    "delta starts at version {} but the replica is at {}",
                    delta.since, self.version
                ));
            }
            if delta.version < self.version {
                return Err("delta is older than the replica".to_string());
            }
        }
        for e in &delta.entries {
            validate_id(&e.id)?;
        }
        if delta.full {
            self.slots.clear();
            self.epoch = delta.epoch;
            self.tombstone_floor = 0;
        }
        for e in &delta.entries {
            self.slots.insert(
                (e.scope, e.id.clone()),
                Slot {
                    value: e.value.clone(),
                    version: e.version,
                },
            );
        }
        self.version = delta.version;
        Ok(())
    }

    /// Forget tombstones at or below `before`. Older delta requests then get a full delta.
    pub fn compact(&mut self, before: u64) {
        let before = before.min(self.version);
        self.slots
            .retain(|_, s| s.value.is_some() || s.version > before);
        self.tombstone_floor = self.tombstone_floor.max(before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flag(b: bool) -> StateValue {
        StateValue::Flag(b)
    }

    #[test]
    fn values_keep_their_type_and_scope() {
        let mut s = WorldState::new();
        s.set(Scope::World, "gate.open", flag(true)).unwrap();
        assert!(s
            .set(Scope::World, "gate.open", StateValue::Counter(1))
            .is_err());
        assert!(s.add(Scope::World, "gate.open", 1).is_err());
        assert!(s.set(Scope::World, "Bad Id", flag(true)).is_err());
        s.set(Scope::Player(2), "gate.open", flag(false)).unwrap();
        assert_eq!(s.get(Scope::World, "gate.open"), Some(flag(true)));
        assert_eq!(s.get(Scope::Player(2), "gate.open"), Some(flag(false)));
        assert_eq!(s.get(Scope::Player(3), "gate.open"), None);
    }

    #[test]
    fn declarations_constrain_writes_and_supply_defaults() {
        let mut s = WorldState::new();
        let decl = FlagDecl {
            id: "score".into(),
            value_type: ValueType::Counter,
            scope: ScopeKind::Party,
            default: Some(StateValue::Counter(10)),
        };
        s.set_declarations(BTreeMap::from([("score".to_string(), decl.clone())]))
            .unwrap();
        assert_eq!(
            s.get(Scope::Party(1), "score"),
            Some(StateValue::Counter(10))
        );
        assert_eq!(s.get(Scope::World, "score"), None);
        assert_eq!(s.add(Scope::Party(1), "score", 5).unwrap(), 15);
        assert!(s
            .set(Scope::World, "score", StateValue::Counter(1))
            .is_err());
        assert!(s.set(Scope::Party(1), "score", flag(true)).is_err());

        let mut other = WorldState::new();
        other.set(Scope::World, "score", flag(true)).unwrap();
        assert!(other
            .set_declarations(BTreeMap::from([("score".to_string(), decl)]))
            .is_err());
        assert!(other.declarations().is_empty());
    }

    #[test]
    fn unchanged_writes_take_no_version_and_emit_nothing() {
        let mut s = WorldState::new();
        assert!(s.set(Scope::World, "a", flag(true)).unwrap());
        assert!(!s.set(Scope::World, "a", flag(true)).unwrap());
        assert_eq!(s.version(), 1);
        let changes = s.drain_changes();
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].old, None);
        assert_eq!(changes[0].new, Some(flag(true)));
        assert!(s.drain_changes().is_empty());
    }

    #[test]
    fn deltas_carry_changes_and_removals_and_rebuild_the_store() {
        let mut host = WorldState::new();
        host.set(Scope::World, "a", flag(true)).unwrap();
        host.set(Scope::World, "b", StateValue::Counter(3)).unwrap();
        let mut replica = WorldState::new();
        replica.apply_delta(&host.delta_since(0, |_| true)).unwrap();
        let seen = replica.version();

        host.remove(Scope::World, "a");
        host.add(Scope::World, "b", 4).unwrap();
        let delta = host.delta_since(seen, |_| true);
        assert!(!delta.full);
        assert_eq!(delta.entries.len(), 2);
        replica.apply_delta(&delta).unwrap();
        assert_eq!(replica.entries(), host.entries());
        assert_eq!(replica.version(), host.version());
    }

    #[test]
    fn a_replica_refuses_gaps_and_other_epochs() {
        let mut host = WorldState::new();
        for i in 0..4 {
            host.add(Scope::World, "n", i + 1).unwrap();
        }
        let mut replica = WorldState::new();
        assert!(replica.apply_delta(&host.delta_since(2, |_| true)).is_err());
        replica.apply_delta(&host.delta_since(0, |_| true)).unwrap();
        host.set_epoch(1);
        host.add(Scope::World, "n", 1).unwrap();
        assert!(replica
            .apply_delta(&host.delta_since(replica.version(), |_| true))
            .is_err());
    }

    #[test]
    fn compaction_forces_a_full_delta_for_old_readers() {
        let mut s = WorldState::new();
        s.set(Scope::World, "a", flag(true)).unwrap();
        s.set(Scope::World, "b", flag(true)).unwrap();
        s.remove(Scope::World, "a");
        s.compact(s.version());
        let d = s.delta_since(1, |_| true);
        assert!(d.full);
        assert_eq!(d.entries.len(), 1);
        assert!(!s.delta_since(s.version(), |_| true).full);
    }

    #[test]
    fn visibility_hides_other_parties_and_players() {
        let mut s = WorldState::new();
        s.set(Scope::World, "w", flag(true)).unwrap();
        s.set(Scope::Party(1), "p", flag(true)).unwrap();
        s.set(Scope::Party(2), "p", flag(true)).unwrap();
        s.set(Scope::Player(7), "me", flag(true)).unwrap();
        s.set(Scope::Player(8), "me", flag(true)).unwrap();
        let d = s.delta_since(0, |scope| scope.visible_to(7, 1));
        let scopes: Vec<Scope> = d.entries.iter().map(|e| e.scope).collect();
        assert_eq!(
            scopes,
            vec![Scope::World, Scope::Party(1), Scope::Player(7)]
        );
    }

    #[test]
    fn snapshots_are_independent_of_write_order() {
        let mut a = WorldState::new();
        let mut b = WorldState::new();
        a.set(Scope::World, "x", flag(true)).unwrap();
        a.set(Scope::World, "y", flag(true)).unwrap();
        b.set(Scope::World, "y", flag(true)).unwrap();
        b.set(Scope::World, "x", flag(true)).unwrap();
        let ids = |s: &WorldState| -> Vec<String> {
            s.snapshot().entries.into_iter().map(|e| e.id).collect()
        };
        assert_eq!(ids(&a), ids(&b));
        let back = WorldState::from_snapshot(&a.snapshot(), BTreeMap::new()).unwrap();
        assert_eq!(back.snapshot(), a.snapshot());
    }
}
