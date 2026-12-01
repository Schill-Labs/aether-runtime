//! Agent-mutation undo stack — restores prior WorldSnap.

use crate::world::WorldSnap;

#[derive(Debug, Clone)]
pub struct UndoEntry {
    pub label: String,
    pub snap: WorldSnap,
}

#[derive(Debug)]
pub struct UndoStack {
    stack: Vec<UndoEntry>,
    max: usize,
}

impl Default for UndoStack {
    fn default() -> Self {
        Self::new(32)
    }
}

impl UndoStack {
    pub fn new(max: usize) -> Self {
        Self {
            stack: Vec::new(),
            max: max.max(1),
        }
    }

    pub fn push(&mut self, label: impl Into<String>, snap: WorldSnap) {
        self.stack.push(UndoEntry {
            label: label.into(),
            snap,
        });
        while self.stack.len() > self.max {
            self.stack.remove(0);
        }
    }

    pub fn pop(&mut self) -> Option<UndoEntry> {
        self.stack.pop()
    }

    pub fn peek_label(&self) -> Option<&str> {
        self.stack.last().map(|e| e.label.as_str())
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn status(&self) -> (usize, Option<String>) {
        (self.depth(), self.peek_label().map(|s| s.to_string()))
    }
}
