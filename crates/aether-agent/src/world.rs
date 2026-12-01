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
        WorldSnap {
            entities: self.entities.clone(),
            next_id: self.next_id,
            scene: self.scene.clone(),
            mood: self.mood.clone(),
            instances: self.instances,
            elapsed,
            camera: self.camera,
            quality: self.quality.clone(),
            accent: self.accent.clone(),
        }
    }

    pub fn restore(&mut self, snap: WorldSnap) -> f32 {
        self.entities = snap.entities;
        self.next_id = snap.next_id;
        self.scene = snap.scene;
        self.mood = snap.mood;
        self.instances = snap.instances;
        self.camera = snap.camera;
        self.quality = snap.quality;
        self.accent = snap.accent;
        snap.elapsed
    }
}
