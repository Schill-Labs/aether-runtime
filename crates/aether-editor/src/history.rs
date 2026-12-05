//! Undo history made of per-object changes.

use aether_core::narrative::NarrativeState;
use aether_core::world_doc::{
    EntityId, MaterialGraphDef, MaterialId, PrefabDef, UnifiedEntity, UnifiedScene, WeatherState,
};

/// Scene-level state that is not an entity, material or prefab.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneMeta {
    pub name: String,
    pub weather: WeatherState,
    pub active_camera: Option<EntityId>,
    pub narrative: NarrativeState,
}

impl SceneMeta {
    pub fn of(scene: &UnifiedScene) -> Self {
        Self {
            name: scene.name.clone(),
            weather: scene.weather.clone(),
            active_camera: scene.active_camera,
            narrative: scene.narrative.clone(),
        }
    }

    fn apply(&self, scene: &mut UnifiedScene) {
        scene.name = self.name.clone();
        scene.weather = self.weather.clone();
        scene.active_camera = self.active_camera;
        scene.narrative = self.narrative.clone();
    }
}

/// `before == None` means the object did not exist; `after == None` means it was removed.
#[derive(Clone, Debug)]
pub struct Change<K, V> {
    pub key: K,
    pub before: Option<V>,
    pub after: Option<V>,
}

#[derive(Clone, Debug, Default)]
pub struct ChangeSet {
    pub entities: Vec<Change<EntityId, Box<UnifiedEntity>>>,
    pub materials: Vec<Change<MaterialId, Box<MaterialGraphDef>>>,
    pub prefabs: Vec<Change<String, PrefabDef>>,
    pub meta: Option<(Box<SceneMeta>, Box<SceneMeta>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

impl ChangeSet {
    pub fn is_empty(&self) -> bool {
        self.entities.is_empty()
            && self.materials.is_empty()
            && self.prefabs.is_empty()
            && self.meta.is_none()
    }

    /// Write one side of every change into `scene` and recompute world matrices.
    pub fn apply(&self, scene: &mut UnifiedScene, side: Side) {
        fn pick<V>(before: &Option<V>, after: &Option<V>, side: Side) -> Option<V>
        where
            V: Clone,
        {
            match side {
                Side::Before => before.clone(),
                Side::After => after.clone(),
            }
        }
        // Removals first: `delete` rewrites parent/child links, which the images written below
        // then restore exactly.
        for c in &self.entities {
            if pick(&c.before, &c.after, side).is_none() {
                scene.delete(c.key);
            }
        }
        for c in &self.entities {
            if let Some(image) = pick(&c.before, &c.after, side) {
                scene.entities.insert(c.key, *image);
                // `get_mut` marks the entity dirty and bumps the scene revision.
                let _ = scene.get_mut(c.key);
            }
        }
        for c in &self.materials {
            match pick(&c.before, &c.after, side) {
                Some(m) => {
                    scene.insert_material(*m);
                }
                None => {
                    scene.materials.remove(&c.key);
                }
            }
        }
        for c in &self.prefabs {
            match pick(&c.before, &c.after, side) {
                Some(p) => {
                    scene.prefabs.insert(c.key.clone(), p);
                }
                None => {
                    scene.prefabs.remove(&c.key);
                }
            }
        }
        if let Some((before, after)) = &self.meta {
            match side {
                Side::Before => before.apply(scene),
                Side::After => after.apply(scene),
            }
        }
        scene.propagate_transforms();
    }
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub label: String,
    pub changes: ChangeSet,
    pub selection_before: Vec<EntityId>,
    pub selection_after: Vec<EntityId>,
}

#[derive(Clone, Debug)]
pub struct History {
    undo: std::collections::VecDeque<HistoryEntry>,
    redo: Vec<HistoryEntry>,
    max_depth: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::with_max_depth(1000)
    }
}

impl History {
    pub fn with_max_depth(max_depth: usize) -> Self {
        Self {
            undo: Default::default(),
            redo: Vec::new(),
            max_depth: max_depth.max(1),
        }
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        if self.undo.len() >= self.max_depth {
            self.undo.pop_front();
        }
        self.undo.push_back(entry);
        self.redo.clear();
    }

    pub(crate) fn pop_undo(&mut self) -> Option<HistoryEntry> {
        self.undo.pop_back()
    }

    pub(crate) fn pop_redo(&mut self) -> Option<HistoryEntry> {
        self.redo.pop()
    }

    pub(crate) fn stash_redo(&mut self, entry: HistoryEntry) {
        self.redo.push(entry);
    }

    pub(crate) fn stash_undo(&mut self, entry: HistoryEntry) {
        self.undo.push_back(entry);
    }

    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Labels, newest first.
    pub fn undo_labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().rev().map(|e| e.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}
