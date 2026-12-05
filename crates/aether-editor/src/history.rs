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

/// Bytes of scene images the undo stack may hold before the oldest steps are dropped.
pub const DEFAULT_MAX_BYTES: usize = 256 * 1024 * 1024;

fn entity_bytes(e: &UnifiedEntity) -> usize {
    let tags: usize = e.tags.iter().map(|t| t.len() + 32).sum();
    let pose = e
        .skeleton_pose
        .as_ref()
        .map_or(0, |p| p.bone_matrices.len() * 64 + p.skeleton_asset.len());
    let overrides: usize = e.prefab_instance.as_ref().map_or(0, |p| {
        p.overrides
            .iter()
            .map(|(k, v)| k.len() + v.len() + 48)
            .sum()
    });
    let mesh = e.mesh.as_ref().map_or(0, |m| m.asset_path.len());
    // The last term stands for the short strings inside the other components.
    std::mem::size_of::<UnifiedEntity>()
        + e.name.len()
        + e.children.len() * 8
        + tags
        + pose
        + overrides
        + mesh
        + 128
}

fn serialized_bytes(value: &impl serde::Serialize) -> usize {
    serde_json::to_vec(value).map_or(0, |v| v.len())
}

impl HistoryEntry {
    /// An estimate of the memory this step holds.
    pub fn approx_bytes(&self) -> usize {
        let c = &self.changes;
        let entities: usize = c
            .entities
            .iter()
            .flat_map(|c| c.before.iter().chain(&c.after))
            .map(|e| entity_bytes(e))
            .sum();
        let materials: usize = c
            .materials
            .iter()
            .flat_map(|c| c.before.iter().chain(&c.after))
            .map(|m| serialized_bytes(m.as_ref()))
            .sum();
        let prefabs: usize = c
            .prefabs
            .iter()
            .flat_map(|c| c.before.iter().chain(&c.after))
            .map(serialized_bytes)
            .sum();
        let meta = c.meta.as_ref().map_or(0, |(a, b)| {
            [a, b]
                .iter()
                .map(|m| m.name.len() + 256 + serialized_bytes(&m.narrative))
                .sum()
        });
        let selection = (self.selection_before.len() + self.selection_after.len()) * 8;
        entities + materials + prefabs + meta + selection + self.label.len()
    }
}

#[derive(Clone, Debug)]
pub struct History {
    undo: std::collections::VecDeque<HistoryEntry>,
    /// `approx_bytes` of each entry of `undo`, and their sum.
    sizes: std::collections::VecDeque<usize>,
    bytes: usize,
    redo: Vec<HistoryEntry>,
    max_depth: usize,
    max_bytes: usize,
}

impl Default for History {
    fn default() -> Self {
        Self::with_max_depth(1000)
    }
}

impl History {
    pub fn with_max_depth(max_depth: usize) -> Self {
        Self::with_limits(max_depth, DEFAULT_MAX_BYTES)
    }

    /// At most `max_depth` steps and about `max_bytes` of images. The newest step is always
    /// kept, however large, so the last edit can be undone.
    pub fn with_limits(max_depth: usize, max_bytes: usize) -> Self {
        Self {
            undo: Default::default(),
            sizes: Default::default(),
            bytes: 0,
            redo: Vec::new(),
            max_depth: max_depth.max(1),
            max_bytes,
        }
    }

    /// Approximate memory held by the undo steps.
    pub fn undo_bytes(&self) -> usize {
        self.bytes
    }

    fn append(&mut self, entry: HistoryEntry) {
        let size = entry.approx_bytes();
        self.undo.push_back(entry);
        self.sizes.push_back(size);
        self.bytes += size;
        while self.undo.len() > 1
            && (self.undo.len() > self.max_depth || self.bytes > self.max_bytes)
        {
            self.undo.pop_front();
            self.bytes -= self.sizes.pop_front().unwrap_or(0);
        }
    }

    pub fn push(&mut self, entry: HistoryEntry) {
        self.append(entry);
        self.redo.clear();
    }

    pub(crate) fn pop_undo(&mut self) -> Option<HistoryEntry> {
        let entry = self.undo.pop_back()?;
        self.bytes -= self.sizes.pop_back().unwrap_or(0);
        Some(entry)
    }

    pub(crate) fn pop_redo(&mut self) -> Option<HistoryEntry> {
        self.redo.pop()
    }

    pub(crate) fn stash_redo(&mut self, entry: HistoryEntry) {
        self.redo.push(entry);
    }

    pub(crate) fn stash_undo(&mut self, entry: HistoryEntry) {
        self.append(entry);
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
        self.sizes.clear();
        self.bytes = 0;
        self.redo.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str) -> HistoryEntry {
        HistoryEntry {
            label: label.to_string(),
            changes: ChangeSet::default(),
            selection_before: vec![EntityId(0); 1000],
            selection_after: Vec::new(),
        }
    }

    /// Catches: large edits growing the undo stack without limit, the byte count drifting
    /// through undo and redo, and the last edit being dropped because it alone is too large.
    #[test]
    fn undo_history_stays_within_its_byte_budget() {
        let one = entry("a").approx_bytes();
        assert!(one >= 8000);
        let mut history = History::with_limits(1000, one * 3);
        for label in ["a", "b", "c", "d", "e"] {
            history.push(entry(label));
        }
        assert_eq!(history.undo_labels().collect::<Vec<_>>(), ["e", "d", "c"]);
        assert_eq!(history.undo_bytes(), one * 3);
        let taken = history.pop_undo().unwrap();
        assert_eq!(history.undo_bytes(), one * 2);
        history.stash_undo(taken);
        assert_eq!(history.undo_bytes(), one * 3);
        history.clear();
        assert_eq!(history.undo_bytes(), 0);
        let mut tiny = History::with_limits(1000, 1);
        tiny.push(entry("a"));
        tiny.push(entry("b"));
        assert_eq!(tiny.undo_labels().collect::<Vec<_>>(), ["b"]);
    }
}
