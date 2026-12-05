//! Automatic change tracking for replicated state (`net.push_model`, `net.dormancy`).
//!
//! Unreal's push model needs a hand-written `MARK_PROPERTY_DIRTY` call per property; forgetting
//! one silently desyncs clients. `TrackedMap` removes that failure mode: the only way to mutate
//! an entry is through methods that stamp it, so the replication scheduler always knows exactly
//! which entities changed since any earlier point (a monotonically increasing stamp).
//!
//! Reads go through `Deref` to the inner `BTreeMap`, so existing read-only code is unchanged.
//! Every mutable access (`insert`, `get_mut`, `values_mut`, `iter_mut`, `remove`) stamps the
//! entry; there is no way to change a value without leaving a change record.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::ops::Deref;

/// Ordered map with an automatic per-entry change log.
#[derive(Clone, Debug)]
pub struct TrackedMap<K: Ord + Copy + Hash, V> {
    map: BTreeMap<K, V>,
    /// Latest stamp per key (also kept for removed keys until pruned: a tombstone).
    stamps: HashMap<K, u64>,
    /// Change log ordered by stamp. One entry per key (the newest stamp).
    log: BTreeMap<u64, K>,
    seq: u64,
}

impl<K: Ord + Copy + Hash, V> Default for TrackedMap<K, V> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            stamps: HashMap::new(),
            log: BTreeMap::new(),
            seq: 0,
        }
    }
}

impl<K: Ord + Copy + Hash, V: PartialEq> PartialEq for TrackedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.map == other.map
    }
}

impl<K: Ord + Copy + Hash, V> Deref for TrackedMap<K, V> {
    type Target = BTreeMap<K, V>;
    fn deref(&self) -> &Self::Target {
        &self.map
    }
}

impl<'a, K: Ord + Copy + Hash, V> IntoIterator for &'a TrackedMap<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = std::collections::btree_map::Iter<'a, K, V>;
    fn into_iter(self) -> Self::IntoIter {
        self.map.iter()
    }
}

impl<K: Ord + Copy + Hash, V> FromIterator<(K, V)> for TrackedMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        let mut m = Self::default();
        for (k, v) in iter {
            m.insert(k, v);
        }
        m
    }
}

impl<K: Ord + Copy + Hash, V> TrackedMap<K, V> {
    fn touch(&mut self, key: K) {
        self.seq += 1;
        if let Some(old) = self.stamps.insert(key, self.seq) {
            self.log.remove(&old);
        }
        self.log.insert(self.seq, key);
    }

    /// Insert or replace `key` and record the change.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.touch(key);
        self.map.insert(key, value)
    }

    /// Insert or replace `key` only when the stored value differs; returns whether it changed.
    /// Producers that rebuild state every tick use this so unchanged entities stay dormant.
    pub fn insert_if_changed(&mut self, key: K, value: V) -> bool
    where
        V: PartialEq,
    {
        if self.map.get(&key) == Some(&value) {
            return false;
        }
        self.insert(key, value);
        true
    }

    /// Remove `key`, leaving a tombstone in the change log.
    pub fn remove(&mut self, key: &K) -> Option<V> {
        let old = self.map.remove(key);
        if old.is_some() {
            self.touch(*key);
        }
        old
    }

    /// Mutable access. The entry is stamped as changed (a mutable borrow is a change).
    pub fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if self.map.contains_key(key) {
            self.touch(*key);
        }
        self.map.get_mut(key)
    }

    /// Mutable iteration; every visited entry is stamped.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        let keys: Vec<K> = self.map.keys().copied().collect();
        for k in keys {
            self.touch(k);
        }
        self.map.values_mut()
    }

    /// Mutable key/value iteration; every visited entry is stamped.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        let keys: Vec<K> = self.map.keys().copied().collect();
        for k in keys {
            self.touch(k);
        }
        self.map.iter_mut()
    }

    /// Remove everything (each key leaves a tombstone).
    pub fn clear(&mut self) {
        let keys: Vec<K> = self.map.keys().copied().collect();
        self.map.clear();
        for k in keys {
            self.touch(k);
        }
    }

    /// Highest stamp handed out so far (0 when nothing ever changed).
    pub fn seq(&self) -> u64 {
        self.seq
    }

    /// Stamp of the last change to `key`, if it was ever written.
    pub fn stamp_of(&self, key: &K) -> Option<u64> {
        self.stamps.get(key).copied()
    }

    /// Keys changed after `since`, oldest change first. A key absent from the map is a removal.
    pub fn changed_since(&self, since: u64) -> impl Iterator<Item = (u64, K)> + '_ {
        self.log
            .range(since.saturating_add(1)..)
            .map(|(s, k)| (*s, *k))
    }

    /// Forget tombstones whose removal is at or before `keep_after` (every consumer has seen it).
    pub fn prune_tombstones(&mut self, keep_after: u64) {
        let dead: Vec<(u64, K)> = self
            .log
            .range(..=keep_after)
            .filter(|(_, k)| !self.map.contains_key(*k))
            .map(|(s, k)| (*s, *k))
            .collect();
        for (s, k) in dead {
            self.log.remove(&s);
            self.stamps.remove(&k);
        }
    }

    /// Number of change-log entries (live keys plus unpruned tombstones).
    pub fn log_len(&self) -> usize {
        self.log.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mutation_path_leaves_a_change_record() {
        let mut m: TrackedMap<u32, i32> = TrackedMap::default();
        m.insert(1, 10);
        m.insert(2, 20);
        let base = m.seq();
        assert!(m.changed_since(base).next().is_none());

        *m.get_mut(&1).unwrap() += 1;
        let changed: Vec<u32> = m.changed_since(base).map(|(_, k)| k).collect();
        assert_eq!(changed, vec![1]);

        let mark = m.seq();
        for v in m.values_mut() {
            *v += 1;
        }
        let changed: Vec<u32> = m.changed_since(mark).map(|(_, k)| k).collect();
        assert_eq!(changed.len(), 2);

        let mark = m.seq();
        m.remove(&2);
        let changed: Vec<u32> = m.changed_since(mark).map(|(_, k)| k).collect();
        assert_eq!(changed, vec![2]);
        assert!(!m.contains_key(&2));
    }

    #[test]
    fn insert_if_changed_keeps_unchanged_entries_dormant() {
        let mut m: TrackedMap<u32, i32> = TrackedMap::default();
        assert!(m.insert_if_changed(7, 1));
        let mark = m.seq();
        assert!(!m.insert_if_changed(7, 1));
        assert!(m.changed_since(mark).next().is_none());
        assert!(m.insert_if_changed(7, 2));
        assert_eq!(m.changed_since(mark).count(), 1);
    }

    #[test]
    fn log_holds_one_entry_per_key_and_prunes_tombstones() {
        let mut m: TrackedMap<u32, i32> = TrackedMap::default();
        for _ in 0..1000 {
            m.insert(1, 1);
        }
        assert_eq!(m.log_len(), 1);
        m.remove(&1);
        assert_eq!(m.log_len(), 1);
        m.prune_tombstones(m.seq());
        assert_eq!(m.log_len(), 0);
        assert!(m.stamp_of(&1).is_none());
    }
}
