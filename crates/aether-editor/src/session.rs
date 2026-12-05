//! The editor session: selection, clipboard, snapping, the view camera and the one undo history.

use crate::commands::{self, Clipboard};
use crate::history::{Change, ChangeSet, History, HistoryEntry, SceneMeta, Side};
use crate::math::{local_for_world, position, snap, world_matrix};
use crate::pick::ViewCamera;
use crate::tx::{Images, Tx};
use aether_core::world_doc::{EntityId, SceneSnapshot, Transform, UnifiedEntity, UnifiedScene};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SnapSettings {
    pub enabled: bool,
    /// Grid step in metres.
    pub translate_m: f32,
    pub rotate_deg: f32,
    pub scale: f32,
}

impl Default for SnapSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            translate_m: 0.25,
            rotate_deg: 15.0,
            scale: 0.1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Space {
    #[default]
    World,
    Local,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformOp {
    /// Metres, along the axes of the chosen space.
    Translate(Vec3),
    Rotate {
        axis: Vec3,
        degrees: f32,
    },
    Scale(Vec3),
}

#[derive(Clone, Copy, Debug)]
struct Start {
    id: EntityId,
    world: Mat4,
    parent: Mat4,
    local: Transform,
}

/// Captured starting transforms; applying an op is always relative to them, so an interactive drag
/// does not accumulate error.
#[derive(Clone, Debug)]
pub(crate) struct TransformStart {
    items: Vec<Start>,
    pivot: Vec3,
}

impl TransformStart {
    pub(crate) fn capture(
        scene: &UnifiedScene,
        ids: &[EntityId],
        pivot_of: Option<EntityId>,
    ) -> Self {
        let ids = commands::topmost(scene, ids);
        let items: Vec<Start> = ids
            .iter()
            .filter_map(|&id| {
                let e = scene.get(id)?;
                let parent = match e.parent {
                    Some(p) => world_matrix(scene, p),
                    None => Mat4::IDENTITY,
                };
                Some(Start {
                    id,
                    world: parent * e.transform.local_matrix(),
                    parent,
                    local: e.transform,
                })
            })
            .collect();
        let pivot = pivot_of
            .filter(|p| scene.entities.contains_key(p))
            .map(|p| position(world_matrix(scene, p)))
            .or_else(|| items.first().map(|s| position(s.world)))
            .unwrap_or(Vec3::ZERO);
        Self { items, pivot }
    }

    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }

    /// Returns `true` if any result had to drop shear.
    pub(crate) fn apply(
        &self,
        tx: &mut Tx<'_>,
        op: TransformOp,
        space: Space,
        snapping: Option<SnapSettings>,
        individual_pivots: bool,
    ) -> Result<bool, String> {
        let mut sheared = false;
        for s in &self.items {
            let (_, world_rot, _) = s.world.to_scale_rotation_translation();
            let pos = position(s.world);
            let pivot = if individual_pivots { pos } else { self.pivot };
            let mut next = s.local;
            match op {
                TransformOp::Translate(mut d) => {
                    if space == Space::Local {
                        if let Some(sn) = snapping {
                            d = Vec3::from_array(d.to_array().map(|v| snap(v, sn.translate_m)));
                        }
                        d = world_rot * d;
                    }
                    let mut target = pos + d;
                    if let (Some(sn), Space::World) = (snapping, space) {
                        // Moved axes land on the grid; untouched axes keep their value.
                        for i in 0..3 {
                            if d[i] != 0.0 {
                                target[i] = snap(target[i], sn.translate_m);
                            }
                        }
                    }
                    next.translation = s.parent.inverse().transform_point3(target).to_array();
                }
                TransformOp::Rotate { axis, mut degrees } => {
                    if let Some(sn) = snapping {
                        degrees = snap(degrees, sn.rotate_deg);
                    }
                    let mut axis = axis.normalize_or_zero();
                    if axis == Vec3::ZERO {
                        return Err("rotation axis must not be zero".into());
                    }
                    if space == Space::Local {
                        axis = world_rot * axis;
                    }
                    let r = Quat::from_axis_angle(axis, degrees.to_radians());
                    let world = Mat4::from_translation(pivot)
                        * Mat4::from_quat(r)
                        * Mat4::from_translation(-pivot)
                        * s.world;
                    let (t, shear) = local_for_world(s.parent, world);
                    sheared |= shear;
                    next.translation = t.translation;
                    next.rotation = t.rotation;
                }
                TransformOp::Scale(mut f) => {
                    if let Some(sn) = snapping {
                        f = Vec3::from_array(f.to_array().map(|v| snap(v, sn.scale).max(sn.scale)));
                    }
                    if !f.is_finite() || f.min_element() <= 0.0 {
                        return Err("scale factors must be positive".into());
                    }
                    // Scale is applied along the entity's own axes (TRS cannot express a world
                    // axis scale on a rotated object without shear).
                    next.scale = (Vec3::from_array(s.local.scale) * f)
                        .clamp(Vec3::splat(0.0001), Vec3::splat(10000.0))
                        .to_array();
                    let target = pivot + (pos - pivot) * f;
                    next.translation = s.parent.inverse().transform_point3(target).to_array();
                }
            }
            if next.translation.iter().any(|v| !v.is_finite()) {
                return Err("transform produced a non-finite position".into());
            }
            tx.entity(s.id)?.transform = next;
        }
        tx.propagate();
        Ok(sheared)
    }
}

struct Drag {
    label: String,
    start: TransformStart,
    images: Images,
    selection_before: Vec<EntityId>,
}

#[derive(Default)]
pub struct EditorSession {
    pub history: History,
    /// Selected entities; the last one is the primary selection.
    pub selection: Vec<EntityId>,
    pub snap: SnapSettings,
    pub view: ViewCamera,
    pub(crate) clipboard: Option<Clipboard>,
    drag: Option<Drag>,
    mirror: Option<Box<SceneSnapshot>>,
    seen_revision: u64,
    /// Bumped on every recorded change, undo or redo; front ends use it to refresh.
    pub change_serial: u64,
    saved_serial: u64,
}

fn authoring_eq(a: &UnifiedEntity, b: &UnifiedEntity) -> bool {
    if a == b {
        return true;
    }
    let mut a = a.clone();
    a.world_matrix = b.world_matrix;
    a == *b
}

fn diff_snapshot(before: &SceneSnapshot, scene: &UnifiedScene) -> ChangeSet {
    let mut set = ChangeSet::default();
    for (id, e) in &scene.entities {
        match before.entities.get(id) {
            Some(old) if authoring_eq(old, e) => {}
            old => set.entities.push(Change {
                key: *id,
                before: old.cloned().map(Box::new),
                after: Some(Box::new(e.clone())),
            }),
        }
    }
    for (id, old) in &before.entities {
        if !scene.entities.contains_key(id) {
            set.entities.push(Change {
                key: *id,
                before: Some(Box::new(old.clone())),
                after: None,
            });
        }
    }
    for (id, m) in &scene.materials {
        if before.materials.get(id) != Some(m) {
            set.materials.push(Change {
                key: *id,
                before: before.materials.get(id).cloned().map(Box::new),
                after: Some(Box::new(m.clone())),
            });
        }
    }
    for (id, old) in &before.materials {
        if !scene.materials.contains_key(id) {
            set.materials.push(Change {
                key: *id,
                before: Some(Box::new(old.clone())),
                after: None,
            });
        }
    }
    for (name, p) in &scene.prefabs {
        if before.prefabs.get(name) != Some(p) {
            set.prefabs.push(Change {
                key: name.clone(),
                before: before.prefabs.get(name).cloned(),
                after: Some(p.clone()),
            });
        }
    }
    for (name, old) in &before.prefabs {
        if !scene.prefabs.contains_key(name) {
            set.prefabs.push(Change {
                key: name.clone(),
                before: Some(old.clone()),
                after: None,
            });
        }
    }
    let old_meta = SceneMeta {
        name: before.name.clone(),
        weather: before.weather.clone(),
        active_camera: before.active_camera,
        narrative: before.narrative.clone(),
    };
    let new_meta = SceneMeta::of(scene);
    if old_meta != new_meta {
        set.meta = Some((Box::new(old_meta), Box::new(new_meta)));
    }
    set
}

fn update_mirror(mirror: &mut SceneSnapshot, set: &ChangeSet, side: Side) {
    fn put<K: Ord + Clone, V: Clone>(
        map: &mut std::collections::BTreeMap<K, V>,
        key: &K,
        v: Option<V>,
    ) {
        match v {
            Some(v) => {
                map.insert(key.clone(), v);
            }
            None => {
                map.remove(key);
            }
        }
    }
    let after = side == Side::After;
    for c in &set.entities {
        let v = if after { &c.after } else { &c.before };
        put(&mut mirror.entities, &c.key, v.as_deref().cloned());
    }
    for c in &set.materials {
        let v = if after { &c.after } else { &c.before };
        put(&mut mirror.materials, &c.key, v.as_deref().cloned());
    }
    for c in &set.prefabs {
        let v = if after { &c.after } else { &c.before };
        put(&mut mirror.prefabs, &c.key, v.clone());
    }
    if let Some((b, a)) = &set.meta {
        let m = if after { a } else { b };
        mirror.name = m.name.clone();
        mirror.weather = m.weather.clone();
        mirror.active_camera = m.active_camera;
        mirror.narrative = m.narrative.clone();
    }
}

impl EditorSession {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forget history, selection and clipboard-independent state. Call after replacing the scene.
    pub fn reset(&mut self) {
        let tracking = self.mirror.is_some();
        self.history.clear();
        self.selection.clear();
        self.drag = None;
        self.mirror = None;
        self.change_serial += 1;
        self.saved_serial = self.change_serial;
        if tracking {
            // Re-armed by the next `track_external`.
            self.seen_revision = 0;
        }
    }

    pub fn primary(&self) -> Option<EntityId> {
        self.selection.last().copied()
    }

    pub fn is_dirty(&self) -> bool {
        self.change_serial != self.saved_serial
    }

    pub fn mark_saved(&mut self) {
        self.saved_serial = self.change_serial;
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Start mirroring `scene` so later direct writes can be recorded by
    /// [`EditorSession::absorb_external`].
    pub fn track_external(&mut self, scene: &UnifiedScene) {
        if self.mirror.is_none() {
            self.mirror = Some(Box::new(scene.snapshot()));
            self.seen_revision = scene.revision();
        }
    }

    /// Record any change made to `scene` outside the command system as one undoable entry.
    pub fn absorb_external(&mut self, scene: &UnifiedScene, label: &str) -> bool {
        if self.drag.is_some() || scene.active_tx_depth() > 0 {
            return false;
        }
        let Some(mirror) = self.mirror.as_deref() else {
            self.track_external(scene);
            return false;
        };
        let set = diff_snapshot(mirror, scene);
        self.seen_revision = scene.revision();
        if set.is_empty() {
            return false;
        }
        update_mirror(
            self.mirror.as_deref_mut().expect("mirror"),
            &set,
            Side::After,
        );
        let before = self.selection.clone();
        self.prune_selection(scene);
        self.record(label.to_string(), set, before);
        true
    }

    /// `true` when the scene's revision moved without the session knowing.
    pub fn has_unseen_changes(&self, scene: &UnifiedScene) -> bool {
        self.mirror.is_some() && scene.revision() != self.seen_revision
    }

    fn record(&mut self, label: String, changes: ChangeSet, selection_before: Vec<EntityId>) {
        self.history.push(HistoryEntry {
            label,
            changes,
            selection_before,
            selection_after: self.selection.clone(),
        });
        self.change_serial += 1;
    }

    pub(crate) fn finish(
        &mut self,
        scene_revision: u64,
        label: String,
        changes: ChangeSet,
        selection_before: Vec<EntityId>,
    ) {
        self.seen_revision = scene_revision;
        if changes.is_empty() {
            return;
        }
        if let Some(m) = self.mirror.as_deref_mut() {
            update_mirror(m, &changes, Side::After);
        }
        self.record(label, changes, selection_before);
    }

    pub fn prune_selection(&mut self, scene: &UnifiedScene) {
        self.selection.retain(|id| scene.entities.contains_key(id));
    }

    pub fn undo(&mut self, scene: &mut UnifiedScene) -> bool {
        self.cancel_drag(scene);
        self.before_command(scene);
        let Some(entry) = self.history.pop_undo() else {
            return false;
        };
        entry.changes.apply(scene, Side::Before);
        if let Some(m) = self.mirror.as_deref_mut() {
            update_mirror(m, &entry.changes, Side::Before);
        }
        self.selection = entry.selection_before.clone();
        self.prune_selection(scene);
        self.history.stash_redo(entry);
        self.seen_revision = scene.revision();
        self.change_serial += 1;
        true
    }

    pub fn redo(&mut self, scene: &mut UnifiedScene) -> bool {
        self.cancel_drag(scene);
        self.before_command(scene);
        let Some(entry) = self.history.pop_redo() else {
            return false;
        };
        entry.changes.apply(scene, Side::After);
        if let Some(m) = self.mirror.as_deref_mut() {
            update_mirror(m, &entry.changes, Side::After);
        }
        self.selection = entry.selection_after.clone();
        self.prune_selection(scene);
        self.history.stash_undo(entry);
        self.seen_revision = scene.revision();
        self.change_serial += 1;
        true
    }

    pub(crate) fn before_command(&mut self, scene: &UnifiedScene) {
        if self.has_unseen_changes(scene) {
            self.absorb_external(scene, "external edit");
        }
        self.prune_selection(scene);
    }

    /// Run a caller-supplied edit as one undoable entry. Used by operations that need data the
    /// command registry does not have, such as placing an imported asset. A failed edit is rolled
    /// back completely.
    pub fn edit<T>(
        &mut self,
        scene: &mut UnifiedScene,
        label: &str,
        f: impl FnOnce(&mut Tx<'_>, &mut Vec<EntityId>) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.drag.is_some() {
            return Err("finish or cancel the drag first".into());
        }
        if scene.active_tx_depth() > 0 {
            return Err("a scene transaction is already open".into());
        }
        self.before_command(scene);
        let before = self.selection.clone();
        let mut selection = before.clone();
        let mut tx = Tx::new(scene);
        let result = f(&mut tx, &mut selection).and_then(|value| {
            if tx.transforms_finite() {
                Ok(value)
            } else {
                Err("that would leave a transform that is not a finite number".into())
            }
        });
        match result {
            Ok(value) => {
                let changes = tx.commit();
                self.selection = selection;
                self.prune_selection(scene);
                self.finish(scene.revision(), label.to_string(), changes, before);
                Ok(value)
            }
            Err(e) => {
                tx.rollback();
                self.seen_revision = scene.revision();
                Err(e)
            }
        }
    }

    /// Run a named command. See [`crate::registry`].
    pub fn execute(
        &mut self,
        scene: &mut UnifiedScene,
        name: &str,
        args: &Value,
    ) -> Result<Value, String> {
        commands::execute(self, scene, name, args)
    }

    /// Start an interactive transform of `ids` (the viewport gizmo).
    pub fn begin_drag(
        &mut self,
        scene: &UnifiedScene,
        ids: &[EntityId],
        label: &str,
    ) -> Result<(), String> {
        if self.drag.is_some() {
            return Err("a drag is already in progress".into());
        }
        self.before_command(scene);
        let ids: Vec<EntityId> = ids
            .iter()
            .copied()
            .filter(|&id| !commands::is_root(scene, id))
            .collect();
        let start = TransformStart::capture(scene, &ids, self.primary());
        if start.len() == 0 {
            return Err("nothing to transform".into());
        }
        self.drag = Some(Drag {
            label: label.to_string(),
            start,
            images: Images::default(),
            selection_before: self.selection.clone(),
        });
        Ok(())
    }

    /// Apply `op` measured from the drag's start.
    pub fn update_drag(
        &mut self,
        scene: &mut UnifiedScene,
        op: TransformOp,
        space: Space,
    ) -> Result<(), String> {
        let snapping = self.snap.enabled.then_some(self.snap);
        let drag = self.drag.as_mut().ok_or("no drag in progress")?;
        let mut tx = Tx::resume(scene, std::mem::take(&mut drag.images));
        let result = drag.start.apply(&mut tx, op, space, snapping, false);
        drag.images = tx.suspend();
        self.seen_revision = scene.revision();
        result.map(|_| ())
    }

    pub fn end_drag(&mut self, scene: &mut UnifiedScene) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let changes = Tx::resume(scene, drag.images).commit();
        let changed = !changes.is_empty();
        self.finish(scene.revision(), drag.label, changes, drag.selection_before);
        changed
    }

    pub fn cancel_drag(&mut self, scene: &mut UnifiedScene) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        Tx::resume(scene, drag.images).rollback();
        self.seen_revision = scene.revision();
        true
    }
}
