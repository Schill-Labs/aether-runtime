//! Pooled agent-mutation undo stack — restores prior WorldSnap + materials without per-loop alloc churn.

use crate::world::{World, WorldSnap};
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone)]
pub struct UndoEntry {
    pub label: String,
    pub snap: WorldSnap,
    pub materials: BTreeMap<i32, String>,
}

#[derive(Debug)]
pub struct UndoStack {
    stack: VecDeque<UndoEntry>,
    pool: Vec<WorldSnap>,
    max: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(32)
    }
}

impl UndoStack {
    pub fn new(max: usize) -> Self {
        let max = max.max(1);
        Self {
            stack: VecDeque::with_capacity(max),
            pool: Vec::with_capacity(max),
            max,
        }
    }

    /// Acquire a snap slot (pooled) and fill from `world` + materials — agent-first checkpoint.
    pub fn checkpoint(
        &mut self,
        label: impl Into<String>,
        world: &World,
        elapsed: f32,
        materials: BTreeMap<i32, String>,
    ) {
        let mut snap = self.pool.pop().unwrap_or_else(WorldSnap::empty);
        world.snapshot_into(&mut snap, elapsed);
        while self.stack.len() >= self.max {
            if let Some(old) = self.stack.pop_front() {
                self.recycle(old.snap);
            }
        }
        self.stack.push_back(UndoEntry {
            label: label.into(),
            snap,
            materials,
        });
    }

    /// Legacy push path (owned snap + materials). Prefer `checkpoint` for hot verify loops.
    pub fn push(
        &mut self,
        label: impl Into<String>,
        snap: WorldSnap,
        materials: BTreeMap<i32, String>,
    ) {
        while self.stack.len() >= self.max {
            if let Some(old) = self.stack.pop_front() {
                self.recycle(old.snap);
            }
        }
        self.stack.push_back(UndoEntry {
            label: label.into(),
            snap,
            materials,
        });
    }

    pub fn pop(&mut self) -> Option<UndoEntry> {
        self.stack.pop_back()
    }

    /// Return a consumed snap to the pool (clears entity map, keeps alloc capacity).
    pub fn recycle(&mut self, mut snap: WorldSnap) {
        snap.entities.clear();
        if self.pool.len() < self.max {
            self.pool.push(snap);
        }
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.stack.back().map(|e| e.label.as_str())
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn pool_len(&self) -> usize {
        self.pool.len()
    }

    pub fn status(&self) -> (usize, Option<String>) {
        (self.depth(), self.peek_label().map(|s| s.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_reuses_after_undo() {
        let mut world = World::new();
        world.spawn("orb", None::<String>, 0.0, 1.0, 0.0, 0.0, 1.0);
        let mut undo = UndoStack::new(4);
        undo.checkpoint("a", &world, 0.0, BTreeMap::new());
        assert_eq!(undo.depth(), 1);
        let entry = undo.pop().unwrap();
        let _ = world.restore_from(&entry.snap);
        undo.recycle(entry.snap);
        assert_eq!(undo.pool_len(), 1);
        undo.checkpoint("b", &world, 1.0, BTreeMap::new());
        assert_eq!(undo.pool_len(), 0);
        assert_eq!(undo.depth(), 1);
    }
}
