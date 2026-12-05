//! A recording transaction: every object is imaged before its first mutation.

use crate::history::{Change, ChangeSet, SceneMeta, Side};
use aether_core::world_doc::{
    EntityId, MaterialGraphDef, MaterialId, PrefabDef, UnifiedEntity, UnifiedScene,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct Images {
    entities: BTreeMap<EntityId, Option<Box<UnifiedEntity>>>,
    materials: BTreeMap<MaterialId, Option<Box<MaterialGraphDef>>>,
    prefabs: BTreeMap<String, Option<PrefabDef>>,
    meta: Option<Box<SceneMeta>>,
    created: usize,
}

pub struct Tx<'a> {
    scene: &'a mut UnifiedScene,
    images: Images,
}

fn same_entity(a: &UnifiedEntity, b: &UnifiedEntity) -> bool {
    a == b
}

impl<'a> Tx<'a> {
    pub fn new(scene: &'a mut UnifiedScene) -> Self {
        Self {
            scene,
            images: Images::default(),
        }
    }

    pub(crate) fn resume(scene: &'a mut UnifiedScene, images: Images) -> Self {
        Self { scene, images }
    }

    pub(crate) fn suspend(self) -> Images {
        self.images
    }

    pub fn scene(&self) -> &UnifiedScene {
        self.scene
    }

    /// Entities spawned by this transaction so far.
    pub(crate) fn created(&self) -> usize {
        self.images.created
    }

    /// `false` when any entity this transaction touched now holds a non-finite transform.
    pub(crate) fn transforms_finite(&self) -> bool {
        self.images.entities.keys().all(|id| {
            self.scene.entities.get(id).is_none_or(|e| {
                let t = &e.transform;
                t.translation
                    .iter()
                    .chain(&t.rotation)
                    .chain(&t.scale)
                    .all(|v| v.is_finite())
            })
        })
    }

    pub fn touch(&mut self, id: EntityId) {
        let scene = &*self.scene;
        self.images
            .entities
            .entry(id)
            .or_insert_with(|| scene.entities.get(&id).cloned().map(Box::new));
    }

    pub fn entity(&mut self, id: EntityId) -> Result<&mut UnifiedEntity, String> {
        self.touch(id);
        self.scene
            .get_mut(id)
            .ok_or_else(|| format!("entity {} does not exist", id.0))
    }

    pub fn spawn(&mut self, name: &str) -> EntityId {
        let id = self.scene.spawn(name);
        self.images.entities.entry(id).or_insert(None);
        self.images.created += 1;
        id
    }

    /// Insert a fully formed entity under a fresh id. Hierarchy links are cleared; use
    /// [`Tx::attach`] afterwards.
    pub fn insert_copy(&mut self, mut entity: UnifiedEntity) -> EntityId {
        let id = self.spawn(&entity.name);
        entity.id = id;
        entity.parent = None;
        entity.children.clear();
        self.scene.entities.insert(id, entity);
        id
    }

    /// Set `child`'s parent without moving it in local space. Rejects cycles.
    pub fn attach(&mut self, child: EntityId, parent: Option<EntityId>) -> Result<(), String> {
        self.touch(child);
        if let Some(old) = self.scene.entities.get(&child).and_then(|e| e.parent) {
            self.touch(old);
        }
        if let Some(p) = parent {
            self.touch(p);
        }
        if self.scene.reparent(child, parent) {
            Ok(())
        } else {
            Err(format!(
                "cannot parent entity {} under {:?}: missing entity or the move would create a cycle",
                child.0,
                parent.map(|p| p.0)
            ))
        }
    }

    pub fn remove(&mut self, id: EntityId) -> Result<(), String> {
        let (parent, children) = match self.scene.entities.get(&id) {
            Some(e) => (e.parent, e.children.clone()),
            None => return Err(format!("entity {} does not exist", id.0)),
        };
        self.touch(id);
        if let Some(p) = parent {
            self.touch(p);
        }
        for c in children {
            self.touch(c);
        }
        if self.scene.active_camera == Some(id) {
            self.touch_meta();
        }
        self.scene.delete(id);
        Ok(())
    }

    fn touch_material(&mut self, id: MaterialId) {
        let scene = &*self.scene;
        self.images
            .materials
            .entry(id)
            .or_insert_with(|| scene.materials.get(&id).cloned().map(Box::new));
    }

    pub fn material(&mut self, id: MaterialId) -> Result<&mut MaterialGraphDef, String> {
        self.touch_material(id);
        self.scene
            .materials
            .get_mut(&id)
            .ok_or_else(|| format!("material {} does not exist", id.0))
    }

    pub fn add_material(&mut self, mut mat: MaterialGraphDef) -> MaterialId {
        mat.id = MaterialId(0);
        let id = self.scene.insert_material(mat);
        self.images.materials.entry(id).or_insert(None);
        id
    }

    pub fn remove_material(&mut self, id: MaterialId) {
        self.touch_material(id);
        self.scene.materials.remove(&id);
    }

    pub fn set_prefab(&mut self, name: &str, def: Option<PrefabDef>) {
        let scene = &*self.scene;
        self.images
            .prefabs
            .entry(name.to_string())
            .or_insert_with(|| scene.prefabs.get(name).cloned());
        match def {
            Some(d) => {
                self.scene.prefabs.insert(name.to_string(), d);
            }
            None => {
                self.scene.prefabs.remove(name);
            }
        }
    }

    fn touch_meta(&mut self) {
        if self.images.meta.is_none() {
            self.images.meta = Some(Box::new(SceneMeta::of(self.scene)));
        }
    }

    /// Scene-level fields (name, weather, active camera). Edits are recorded.
    pub fn scene_meta(&mut self, f: impl FnOnce(&mut UnifiedScene)) {
        self.touch_meta();
        f(self.scene);
    }

    pub fn propagate(&mut self) {
        self.scene.propagate_transforms();
    }

    fn changes(&mut self) -> ChangeSet {
        self.scene.propagate_transforms();
        let images = std::mem::take(&mut self.images);
        let scene = &*self.scene;
        let mut set = ChangeSet::default();
        for (key, before) in images.entities {
            let after = scene.entities.get(&key).cloned().map(Box::new);
            let unchanged = match (&before, &after) {
                (Some(a), Some(b)) => same_entity(a, b),
                (None, None) => true,
                _ => false,
            };
            if !unchanged {
                set.entities.push(Change { key, before, after });
            }
        }
        for (key, before) in images.materials {
            let after = scene.materials.get(&key).cloned().map(Box::new);
            if before != after {
                set.materials.push(Change { key, before, after });
            }
        }
        for (key, before) in images.prefabs {
            let after = scene.prefabs.get(&key).cloned();
            if before != after {
                set.prefabs.push(Change { key, before, after });
            }
        }
        if let Some(before) = images.meta {
            let after = Box::new(SceneMeta::of(scene));
            if *before != *after {
                set.meta = Some((before, after));
            }
        }
        set
    }

    /// Finish the transaction, returning what changed.
    pub fn commit(mut self) -> ChangeSet {
        self.changes()
    }

    /// Restore the scene to its state before this transaction.
    pub fn rollback(mut self) {
        let set = self.changes();
        set.apply(self.scene, Side::Before);
    }
}
