//! Minimal entity registry for native agent loops (TS World parity, no Three).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entity {
    pub id: i32,
    pub name: String,
    pub tags: BTreeSet<String>,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub scale: f32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub yaw: f32,
    pub pitch: f32,
}

impl Default for Camera {
    fn default() -> Self {
        // Match TS FlyCamera defaults.
        Self {
            x: 0.0,
            y: 4.5,
            z: 14.0,
            yaw: 0.15,
            pitch: -0.18,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSnap {
    pub entities: BTreeMap<i32, Entity>,
    pub next_id: i32,
    pub scene: String,
    pub mood: String,
    pub instances: u32,
    pub elapsed: f32,
    pub camera: Camera,
    pub quality: String,
    pub accent: String,
}

impl WorldSnap {
    /// Empty pooled snap — capacity filled by `World::snapshot_into`.
    pub fn empty() -> Self {
        Self {
            entities: BTreeMap::new(),
            next_id: 1,
            scene: String::new(),
            mood: String::new(),
            instances: 0,
            elapsed: 0.0,
            camera: Camera::default(),
            quality: String::new(),
            accent: String::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct World {
    entities: BTreeMap<i32, Entity>,
    next_id: i32,
    pub scene: String,
    pub mood: String,
    pub instances: u32,
    pub camera: Camera,
    pub quality: String,
    pub accent: String,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        Self {
            entities: BTreeMap::new(),
            next_id: 1,
            scene: "empty".into(),
            mood: "dusk".into(),
            instances: 0,
            camera: Camera::default(),
            quality: "balanced".into(),
            accent: "#3de0c5".into(),
        }
    }

    pub fn size(&self) -> usize {
        self.entities.len()
    }

    pub fn get(&self, id: i32) -> Option<&Entity> {
        self.entities.get(&id)
    }

    pub fn get_mut(&mut self, id: i32) -> Option<&mut Entity> {
        self.entities.get_mut(&id)
    }

    pub fn values(&self) -> impl Iterator<Item = &Entity> {
        self.entities.values()
    }

    pub fn tagged<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Entity> + 'a {
        self.entities.values().filter(move |e| e.tags.contains(tag))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn spawn(
        &mut self,
        name: impl Into<String>,
        tags: impl IntoIterator<Item = String>,
        x: f32,
        y: f32,
        z: f32,
        yaw: f32,
        scale: f32,
    ) -> i32 {
        let id = self.next_id;
        self.next_id += 1;
        let mut tag_set = BTreeSet::new();
        tag_set.insert("prop".into());
        tag_set.insert("ai".into());
        for t in tags {
            tag_set.insert(t);
        }
        self.entities.insert(
            id,
            Entity {
                id,
                name: name.into(),
                tags: tag_set,
                x,
                y,
                z,
                yaw,
                scale,
            },
        );
        id
    }

    pub fn remove(&mut self, id: i32) -> bool {
        self.entities.remove(&id).is_some()
    }

    /// Upsert an entity with an explicit ID (used when projecting from authoritative `UnifiedScene`).
    pub fn upsert_with_id(&mut self, entity: Entity) {
        if entity.id >= self.next_id {
            self.next_id = entity.id.saturating_add(1);
        }
        self.entities.insert(entity.id, entity);
    }

    /// Retain only entities whose IDs are in `keep`.
    pub fn retain_ids(&mut self, keep: &BTreeSet<i32>) {
        self.entities.retain(|id, _| keep.contains(id));
    }

    /// Align next ID counter with authoritative `UnifiedScene::next_entity_id`.
    pub fn set_next_id(&mut self, next_id: i32) {
        self.next_id = next_id.max(1);
    }

    pub fn clear_ai(&mut self) -> usize {
        let ids: Vec<i32> = self
            .entities
            .values()
            .filter(|e| e.tags.contains("ai"))
            .map(|e| e.id)
            .collect();
        let n = ids.len();
        for id in ids {
            self.entities.remove(&id);
        }
        n
    }

    pub fn clear_props(&mut self) -> usize {
        let ids: Vec<i32> = self
            .entities
            .values()
            .filter(|e| e.tags.contains("prop"))
            .map(|e| e.id)
            .collect();
        let n = ids.len();
        for id in ids {
            self.entities.remove(&id);
        }
        n
    }

    /// Wipe all entities (load_scene). Resets id counter.
    pub fn clear_all(&mut self) -> usize {
        let n = self.entities.len();
        self.entities.clear();
        self.next_id = 1;
        self.instances = 0;
        n
    }

    pub fn snapshot(&self, elapsed: f32) -> WorldSnap {
        let mut snap = WorldSnap::empty();
        self.snapshot_into(&mut snap, elapsed);
        snap
    }

    /// Fill an existing snap (checkpoint pool) — reuses BTreeMap capacity when possible.
    pub fn snapshot_into(&self, snap: &mut WorldSnap, elapsed: f32) {
        snap.entities.clear();
        snap.entities.extend(self.entities.iter().map(|(k, v)| (*k, v.clone())));
        snap.next_id = self.next_id;
        snap.scene.clone_from(&self.scene);
        snap.mood.clone_from(&self.mood);
        snap.instances = self.instances;
        snap.elapsed = elapsed;
        snap.camera = self.camera;
        snap.quality.clone_from(&self.quality);
        snap.accent.clone_from(&self.accent);
    }

    pub fn restore(&mut self, snap: WorldSnap) -> f32 {
        let elapsed = snap.elapsed;
        self.entities = snap.entities;
        self.next_id = snap.next_id;
        self.scene = snap.scene;
        self.mood = snap.mood;
        self.instances = snap.instances;
        self.camera = snap.camera;
        self.quality = snap.quality;
        self.accent = snap.accent;
        elapsed
    }

    /// Restore from a borrowed snap (keeps pooled snap intact for recycle).
    pub fn restore_from(&mut self, snap: &WorldSnap) -> f32 {
        self.entities = snap.entities.clone();
        self.next_id = snap.next_id;
        self.scene.clone_from(&snap.scene);
        self.mood.clone_from(&snap.mood);
        self.instances = snap.instances;
        self.camera = snap.camera;
        self.quality.clone_from(&snap.quality);
        self.accent.clone_from(&snap.accent);
        snap.elapsed
    }
}
