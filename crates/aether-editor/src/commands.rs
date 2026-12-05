//! The command registry. A command is a name, typed arguments and, if it changes the scene, one
//! undo entry. Panels, the palette and agent tools all call [`crate::EditorSession::execute`].

use crate::fields;
use crate::math::{local_for_world, position, quat_from_euler_deg, snap, world_matrix};
use crate::pick;
use crate::session::{EditorSession, SnapSettings, Space, TransformOp, TransformStart};
use crate::tx::Tx;
use aether_core::world_doc::{
    CameraDef, EntityId, LightDef, LightKind, MaterialGraphDef, MaterialId, MeshRef, PrefabDef,
    PrefabEntitySpec, PrefabInstance, Transform, UnifiedEntity, UnifiedScene,
};
use glam::{Mat4, Quat, Vec3};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// One entity id.
    Id,
    /// A list of entity ids.
    Ids,
    Number,
    Integer,
    Vec3,
    Vec4,
    Bool,
    Text,
    Enum(&'static [&'static str]),
    Array,
    Any,
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub kind: ParamKind,
    pub required: bool,
    pub doc: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandKind {
    /// Changes the scene; one undo entry.
    Edit,
    /// Changes editor state only (selection, clipboard, snapping, view).
    Session,
    /// Moves along the undo history.
    History,
    /// Reads only.
    Query,
}

#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub doc: &'static str,
    pub kind: CommandKind,
    pub params: &'static [Param],
}

const fn p(name: &'static str, kind: ParamKind, doc: &'static str) -> Param {
    Param {
        name,
        kind,
        required: false,
        doc,
    }
}
const fn req(name: &'static str, kind: ParamKind, doc: &'static str) -> Param {
    Param {
        name,
        kind,
        required: true,
        doc,
    }
}

use CommandKind::{Edit, History, Query, Session};
use ParamKind::{Any, Array, Bool, Id, Ids, Integer, Number, Text, Vec4};
const V3: ParamKind = ParamKind::Vec3;

const SPAWN_KINDS: &[&str] = &[
    "cube",
    "sphere",
    "orb",
    "plane",
    "monolith",
    "crystal",
    "tower",
    "spire",
    "empty",
    "point_light",
    "spot_light",
    "directional_light",
    "camera",
];
const JIGGLE_PRESETS: &[&str] = &["hair", "tail", "soft_body", "accessory", "cape", "ear", "strap"];
const SPACES: ParamKind = ParamKind::Enum(&["world", "local"]);
const MODES: ParamKind = ParamKind::Enum(&["replace", "add", "remove", "toggle"]);
const IDS: Param = p("ids", Ids, "Entities to act on; defaults to the selection");

macro_rules! cmd {
    ($name:literal, $title:literal, $cat:literal, $kind:expr, $doc:literal, [$($param:expr),* $(,)?]) => {
        CommandSpec {
            name: $name,
            title: $title,
            category: $cat,
            doc: $doc,
            kind: $kind,
            params: &[$($param),*],
        }
    };
}

const REGISTRY: &[CommandSpec] = &[
    cmd!("spawn", "Place actor", "Actor", Edit, "Create a primitive, light, camera or empty and select it.", [
        req("kind", ParamKind::Enum(SPAWN_KINDS), "What to create"),
        p("name", Text, "Name; generated if omitted"),
        p("position", V3, "World position in metres"),
        p("rotation_deg", V3, "Pitch, yaw, roll in degrees"),
        p("scale", V3, "Scale factors"),
        p("parent", Id, "Parent entity; defaults to the scene root"),
    ]),
    cmd!("delete", "Delete", "Edit", Edit, "Delete entities and their children.", [IDS]),
    cmd!("duplicate", "Duplicate", "Edit", Edit, "Copy entities with their children beside the originals.", [
        IDS,
        p("offset", V3, "World offset per copy in metres (default 1, 0, 0)"),
        p("count", Integer, "Number of copies, 1 to 10000"),
    ]),
    cmd!("copy", "Copy", "Edit", Session, "Copy entities with their children to the editor clipboard.", [IDS]),
    cmd!("cut", "Cut", "Edit", Edit, "Copy to the clipboard, then delete.", [IDS]),
    cmd!("paste", "Paste", "Edit", Edit, "Paste the clipboard and select the result.", [
        p("offset", V3, "World offset in metres (default 1, 0, 0)"),
        p("parent", Id, "Parent for pasted roots; defaults to the scene root"),
    ]),
    cmd!("group", "Group", "Outliner", Edit, "Parent entities under a new empty at their centre without moving them.", [
        IDS,
        p("name", Text, "Group name"),
    ]),
    cmd!("ungroup", "Ungroup", "Outliner", Edit, "Move children up one level and delete the group.", [IDS]),
    cmd!("set_parent", "Attach to", "Outliner", Edit, "Re-parent entities, keeping their world transform.", [
        IDS,
        req("parent", Any, "Parent entity id, or null for the scene root"),
    ]),
    cmd!("rename", "Rename", "Outliner", Edit, "Rename one entity.", [
        p("id", Id, "Entity; defaults to the primary selection"),
        req("name", Text, "New name"),
    ]),
    cmd!("set_visible", "Show or hide", "Outliner", Edit, "Set visibility.", [
        IDS,
        req("visible", Bool, "Visible"),
    ]),
    cmd!("set", "Set property", "Details", Edit, "Set any component or material field (see `get`). Values are range checked.", [
        IDS,
        req("field", Text, "Field path, for example light.intensity"),
        req("value", Any, "New value"),
    ]),
    cmd!("add_component", "Add component", "Details", Edit, "Add a component with default values.", [
        IDS,
        req("component", ParamKind::Enum(fields::COMPONENTS), "Component"),
    ]),
    cmd!("remove_component", "Remove component", "Details", Edit, "Remove a component.", [
        IDS,
        req("component", ParamKind::Enum(fields::COMPONENTS), "Component"),
    ]),
    cmd!("jiggle_add_chain", "Add jiggle chain", "Details", Edit, "Add a jiggle chain over the picked bones (root first, in skeleton parent order).", [
        IDS,
        req("bones", Array, "Joint indices, root first"),
        p("preset", ParamKind::Enum(JIGGLE_PRESETS), "Preset (default hair)"),
        p("name", Text, "Chain name"),
    ]),
    cmd!("jiggle_remove_chain", "Remove jiggle chain", "Details", Edit, "Remove one jiggle chain by index.", [
        IDS,
        req("chain", Integer, "Chain index"),
    ]),
    cmd!("jiggle_add_collider", "Add jiggle collider", "Details", Edit, "Add a sphere or capsule collider on a joint.", [
        IDS,
        req("bone", Integer, "Joint index"),
        p("kind", ParamKind::Enum(&["sphere", "capsule"]), "Shape (default sphere)"),
        p("radius", Number, "Radius in metres (default 0.1)"),
    ]),
    cmd!("jiggle_remove_collider", "Remove jiggle collider", "Details", Edit, "Remove one jiggle collider by index.", [
        IDS,
        req("collider", Integer, "Collider index"),
    ]),
    cmd!("translate", "Move", "Transform", Edit, "Move by a delta in metres. Children follow.", [
        IDS,
        req("delta", V3, "Metres"),
        p("space", SPACES, "world (default) or local"),
        p("snap", Bool, "Snap to the grid; defaults to the snap setting"),
    ]),
    cmd!("rotate", "Rotate", "Transform", Edit, "Rotate about an axis.", [
        IDS,
        req("axis", ParamKind::Enum(&["x", "y", "z"]), "Axis"),
        req("degrees", Number, "Angle"),
        p("space", SPACES, "world (default) or local"),
        p("pivot", ParamKind::Enum(&["primary", "individual"]), "Rotate about the primary selection (default) or each origin"),
        p("snap", Bool, "Snap the angle"),
    ]),
    cmd!("scale", "Scale", "Transform", Edit, "Multiply scale along each entity's own axes.", [
        IDS,
        req("factor", V3, "Positive factors"),
        p("pivot", ParamKind::Enum(&["primary", "individual"]), "Spacing pivot"),
        p("snap", Bool, "Snap the factors"),
    ]),
    cmd!("align_to_grid", "Snap to grid", "Transform", Edit, "Move world positions onto the grid.", [
        IDS,
        p("step", Number, "Grid step in metres; defaults to the snap setting"),
    ]),
    cmd!("arrange_grid", "Arrange in grid", "Transform", Edit, "Lay entities out in rows on the XZ plane.", [
        IDS,
        req("columns", Integer, "Entities per row"),
        req("spacing", Number, "Metres between neighbours"),
        p("origin", V3, "World position of the first entity"),
    ]),
    cmd!("scatter", "Scatter", "Foliage", Edit, "Place seeded random copies of the sources in a disc, under one new group.", [
        IDS,
        req("count", Integer, "Copies, 1 to 20000"),
        req("radius", Number, "Disc radius in metres"),
        p("center", V3, "Disc centre"),
        p("seed", Integer, "Random seed (default 1)"),
        p("scale_min", Number, "Smallest uniform scale multiplier"),
        p("scale_max", Number, "Largest uniform scale multiplier"),
        p("random_yaw", Bool, "Random yaw (default true)"),
        p("min_spacing", Number, "Reject positions closer than this, in metres"),
    ]),
    cmd!("material_create", "New material", "Material", Edit, "Create a material asset, optionally assigning it.", [
        req("name", Text, "Material name"),
        p("base_color", Vec4, "Linear RGBA"),
        p("metallic", Number, "0 to 1"),
        p("roughness", Number, "0 to 1"),
        p("emissive", V3, "Emitted light"),
        p("assign", Ids, "Entities to assign it to"),
    ]),
    cmd!("material_assign", "Assign material", "Material", Edit, "Assign a material asset.", [
        IDS,
        req("material", Integer, "Material id"),
    ]),
    cmd!("material_set", "Edit material", "Material", Edit, "Set one field of a material asset.", [
        req("material", Integer, "Material id"),
        req("field", Text, "Field name"),
        req("value", Any, "New value"),
    ]),
    cmd!("material_delete", "Delete material", "Material", Edit, "Delete an unused material.", [
        req("material", Integer, "Material id"),
    ]),
    cmd!("prefab_create", "Create prefab", "Prefab", Edit, "Make a prefab from entities and their children; the sources become its first instance.", [
        IDS,
        req("name", Text, "Prefab name"),
    ]),
    cmd!("prefab_spawn", "Place prefab", "Prefab", Edit, "Instantiate a prefab.", [
        req("name", Text, "Prefab name"),
        p("position", V3, "World position of the first node"),
    ]),
    cmd!("prefab_revert", "Revert override", "Prefab", Edit, "Restore overridden fields from the prefab.", [
        IDS,
        p("field", Text, "One field; all overrides if omitted"),
    ]),
    cmd!("prefab_apply", "Apply to prefab", "Prefab", Edit, "Write an instance back to its prefab and update other instances where they have no override.", [
        p("id", Id, "An entity of the instance; defaults to the primary selection"),
    ]),
    cmd!("weather_set", "Set weather", "World", Edit, "Set one weather or time-of-day field.", [
        req("field", Text, "Field name"),
        req("value", Any, "New value"),
    ]),
    cmd!("camera_from_view", "Camera from view", "Camera", Edit, "Create a camera matching the editor view and make it active.", [
        p("name", Text, "Camera name"),
    ]),
    cmd!("camera_activate", "Set active camera", "Camera", Edit, "Choose the scene's shot camera.", [
        p("id", Id, "Camera; defaults to the primary selection"),
    ]),
    cmd!("select", "Select", "Select", Session, "Change the selection.", [
        req("ids", Ids, "Entities"),
        p("mode", MODES, "replace (default), add, remove or toggle"),
    ]),
    cmd!("select_all", "Select all", "Select", Session, "Select every entity except the root.", []),
    cmd!("select_none", "Deselect all", "Select", Session, "Clear the selection.", []),
    cmd!("select_children", "Select children", "Select", Session, "Extend the selection to all descendants.", []),
    cmd!("pick", "Pick under cursor", "Select", Session, "Select the nearest entity under a view pixel (bounds test).", [
        req("x", Number, "Pixels from the left"),
        req("y", Number, "Pixels from the top"),
        p("mode", MODES, "Selection mode"),
    ]),
    cmd!("select_box", "Box select", "Select", Session, "Select entities whose bounds touch a view rectangle.", [
        req("x0", Number, "Left"),
        req("y0", Number, "Top"),
        req("x1", Number, "Right"),
        req("y1", Number, "Bottom"),
        p("mode", MODES, "Selection mode"),
    ]),
    cmd!("snap_set", "Snapping", "View", Session, "Configure grid and angle snapping.", [
        p("enabled", Bool, "On or off"),
        p("translate_m", Number, "Grid step in metres"),
        p("rotate_deg", Number, "Angle step"),
        p("scale", Number, "Scale step"),
    ]),
    cmd!("view_set", "Set view", "View", Session, "Position the editor view camera.", [
        p("eye", V3, "Camera position"),
        p("target", V3, "Look-at point"),
        p("fovy_deg", Number, "Vertical field of view"),
        p("width", Number, "View width in pixels"),
        p("height", Number, "View height in pixels"),
    ]),
    cmd!("view_focus", "Frame selection", "View", Session, "Move the view to frame entities.", [IDS]),
    cmd!("view_from_camera", "Look through camera", "View", Session, "Copy a camera entity into the view.", [
        p("id", Id, "Camera; defaults to the active camera"),
    ]),
    cmd!("undo", "Undo", "History", History, "Undo edits.", [p("count", Integer, "Steps (default 1)")]),
    cmd!("redo", "Redo", "History", History, "Redo edits.", [p("count", Integer, "Steps (default 1)")]),
    cmd!("history", "History", "History", Query, "List undo entries, newest first.", [p("limit", Integer, "Entries")]),
    cmd!("get", "Inspect", "Query", Query, "Read an entity's fields with units and valid ranges.", [
        p("id", Id, "Entity; defaults to the primary selection"),
        p("field", Text, "One field"),
    ]),
    cmd!("find", "Find", "Query", Query, "Find entities by name, tag or component.", [
        p("name", Text, "Case-insensitive part of the name"),
        p("tag", Text, "Exact tag"),
        p("component", Text, "Component that must be present"),
        p("limit", Integer, "Maximum results (default 200)"),
    ]),
    cmd!("scene_info", "Scene summary", "Query", Query, "Counts, selection, materials, prefabs and undo depth.", []),
    cmd!("batch", "Batch", "Edit", Edit, "Run several commands as one undo entry; all or nothing.", [
        req("commands", Array, "List of {name, args}"),
        p("label", Text, "Undo label"),
    ]),
];

/// Every command the headless editor core provides.
pub fn registry() -> &'static [CommandSpec] {
    REGISTRY
}

pub fn spec(name: &str) -> Option<&'static CommandSpec> {
    REGISTRY.iter().find(|c| c.name == name)
}

#[derive(Clone)]
pub(crate) struct ClipNode {
    entity: UnifiedEntity,
    parent: Option<usize>,
    world: Mat4,
}

#[derive(Clone)]
pub struct Clipboard {
    nodes: Vec<ClipNode>,
    materials: BTreeMap<MaterialId, MaterialGraphDef>,
}

pub(crate) fn is_root(scene: &UnifiedScene, id: EntityId) -> bool {
    scene
        .get(id)
        .is_some_and(|e| e.parent.is_none() && e.tags.contains("root"))
}

pub fn root_of(scene: &UnifiedScene) -> Option<EntityId> {
    scene
        .entities
        .values()
        .find(|e| e.parent.is_none() && e.tags.contains("root"))
        .map(|e| e.id)
}

/// The ids that have no ancestor in the set, de-duplicated, in the given order.
pub fn topmost(scene: &UnifiedScene, ids: &[EntityId]) -> Vec<EntityId> {
    let set: BTreeSet<EntityId> = ids.iter().copied().collect();
    let mut seen = BTreeSet::new();
    ids.iter()
        .copied()
        .filter(|&id| scene.entities.contains_key(&id) && seen.insert(id))
        .filter(|&id| {
            let mut cur = scene.get(id).and_then(|e| e.parent);
            let mut steps = 0;
            while let Some(a) = cur {
                if set.contains(&a) {
                    return false;
                }
                steps += 1;
                if steps > scene.entities.len() {
                    break;
                }
                cur = scene.get(a).and_then(|e| e.parent);
            }
            true
        })
        .collect()
}

fn subtree(scene: &UnifiedScene, id: EntityId, out: &mut Vec<EntityId>) {
    let mut stack = vec![id];
    let mut seen = BTreeSet::new();
    while let Some(i) = stack.pop() {
        if let Some(e) = scene.get(i) {
            if seen.insert(i) {
                out.push(i);
                stack.extend(e.children.iter().rev().copied());
            }
        }
    }
}

// ---- argument access -------------------------------------------------------

struct Args<'a>(&'a Map<String, Value>);

fn check_kind(name: &str, kind: ParamKind, v: &Value) -> Result<(), String> {
    let nums = |n: usize| {
        v.as_array().is_some_and(|a| {
            a.len() == n && a.iter().all(|x| x.as_f64().is_some_and(f64::is_finite))
        })
    };
    let ok = match kind {
        Id => v.as_u64().is_some(),
        Ids => v
            .as_array()
            .is_some_and(|a| a.iter().all(|x| x.as_u64().is_some())),
        Number => v.as_f64().is_some_and(f64::is_finite),
        Integer => v.as_i64().is_some(),
        ParamKind::Vec3 => nums(3),
        Vec4 => nums(4),
        Bool => v.is_boolean(),
        Text => v.is_string(),
        ParamKind::Enum(options) => v.as_str().is_some_and(|s| options.contains(&s)),
        Array => v.is_array(),
        Any => true,
    };
    if ok {
        return Ok(());
    }
    let want = match kind {
        Id => "an entity id".to_string(),
        Ids => "a list of entity ids".to_string(),
        Number => "a number".to_string(),
        Integer => "a whole number".to_string(),
        ParamKind::Vec3 => "[x, y, z]".to_string(),
        Vec4 => "[r, g, b, a]".to_string(),
        Bool => "true or false".to_string(),
        Text => "text".to_string(),
        ParamKind::Enum(o) => format!("one of {}", o.join(", ")),
        Array => "a list".to_string(),
        Any => "a value".to_string(),
    };
    Err(format!("argument '{name}' must be {want}, got {v}"))
}

/// Largest magnitude accepted for a fractional number. Larger ones overflow `f32` or its
/// products to infinity, which a saved scene cannot hold.
const MAX_NUMBER: f64 = 1.0e9;

/// Most entities one command (or one batch) may create.
const MAX_CREATED: usize = 200_000;

fn out_of_range(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) if n.is_f64() => n.as_f64().filter(|x| x.abs() > MAX_NUMBER),
        Value::Array(a) => a.iter().find_map(out_of_range),
        Value::Object(m) => m.values().find_map(out_of_range),
        _ => None,
    }
}

/// Reject unknown, missing and mistyped arguments.
pub fn validate_args(spec: &CommandSpec, args: &Value) -> Result<(), String> {
    let empty = Map::new();
    let map = match args {
        Value::Null => &empty,
        Value::Object(m) => m,
        other => return Err(format!("arguments must be an object, got {other}")),
    };
    for (key, value) in map {
        let Some(param) = spec.params.iter().find(|p| p.name == key) else {
            return Err(format!("{}: unknown argument '{key}'", spec.name));
        };
        if value.is_null() && !param.required {
            continue;
        }
        check_kind(key, param.kind, value).map_err(|e| format!("{}: {e}", spec.name))?;
        if let Some(n) = out_of_range(value) {
            return Err(format!(
                "{}: argument '{key}' holds {n:e}; numbers must be within +/-{MAX_NUMBER:e}",
                spec.name
            ));
        }
    }
    for param in spec.params {
        if param.required && !map.contains_key(param.name) {
            return Err(format!("{}: missing argument '{}'", spec.name, param.name));
        }
    }
    Ok(())
}

impl Args<'_> {
    fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }
    fn f32(&self, k: &str) -> Option<f32> {
        self.get(k).and_then(Value::as_f64).map(|v| v as f32)
    }
    fn int(&self, k: &str) -> Option<i64> {
        self.get(k).and_then(Value::as_i64)
    }
    fn bool(&self, k: &str) -> Option<bool> {
        self.get(k).and_then(Value::as_bool)
    }
    fn str(&self, k: &str) -> Option<&str> {
        self.get(k).and_then(Value::as_str)
    }
    fn vec3(&self, k: &str) -> Option<Vec3> {
        let a = self.get(k)?.as_array()?;
        Some(Vec3::new(
            a.first()?.as_f64()? as f32,
            a.get(1)?.as_f64()? as f32,
            a.get(2)?.as_f64()? as f32,
        ))
    }
    fn id(&self, k: &str) -> Option<EntityId> {
        self.get(k).and_then(Value::as_u64).map(EntityId)
    }
    fn ids(&self, k: &str) -> Option<Vec<EntityId>> {
        self.get(k)?
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_u64).map(EntityId).collect())
    }
    fn req_str(&self, k: &str) -> Result<&str, String> {
        self.str(k).ok_or_else(|| format!("missing '{k}'"))
    }
    fn req_value(&self, k: &str) -> Result<&Value, String> {
        self.0.get(k).ok_or_else(|| format!("missing '{k}'"))
    }
}

fn exists(scene: &UnifiedScene, id: EntityId) -> Result<EntityId, String> {
    if scene.entities.contains_key(&id) {
        Ok(id)
    } else {
        Err(format!("entity {} does not exist", id.0))
    }
}

/// Explicit `ids` or the selection; unknown ids are errors; the root is never an edit target.
fn targets(
    session: &EditorSession,
    scene: &UnifiedScene,
    a: &Args<'_>,
    key: &str,
) -> Result<Vec<EntityId>, String> {
    let explicit = a.ids(key);
    let from_selection = explicit.is_none();
    let ids = explicit.unwrap_or_else(|| session.selection.clone());
    let mut out = Vec::new();
    for id in ids {
        exists(scene, id)?;
        if is_root(scene, id) {
            if from_selection {
                continue;
            }
            return Err("the scene root cannot be edited this way".into());
        }
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if out.is_empty() {
        return Err("nothing is selected".into());
    }
    Ok(out)
}

fn one_target(
    session: &EditorSession,
    scene: &UnifiedScene,
    a: &Args<'_>,
) -> Result<EntityId, String> {
    let id = a
        .id("id")
        .or_else(|| session.primary())
        .ok_or("nothing is selected")?;
    exists(scene, id)
}

fn ids_json(ids: &[EntityId]) -> Value {
    json!(ids.iter().map(|i| i.0).collect::<Vec<_>>())
}

fn unique_name(scene: &UnifiedScene, base: &str) -> String {
    let names: BTreeSet<&str> = scene.entities.values().map(|e| e.name.as_str()).collect();
    if !names.contains(base) {
        return base.to_string();
    }
    let stem = base
        .rsplit_once('_')
        .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
        .map_or(base, |(s, _)| s);
    (2..)
        .map(|n| format!("{stem}_{n}"))
        .find(|c| !names.contains(c.as_str()))
        .expect("unbounded")
}

/// Names in use, so bulk copies do not rescan the scene for every new entity.
struct Namer {
    used: BTreeSet<String>,
    next: BTreeMap<String, u64>,
}

impl Namer {
    fn new(scene: &UnifiedScene) -> Self {
        Self {
            used: scene.entities.values().map(|e| e.name.clone()).collect(),
            next: BTreeMap::new(),
        }
    }

    fn take(&mut self, base: &str) -> String {
        if self.used.insert(base.to_string()) {
            return base.to_string();
        }
        let stem = base
            .rsplit_once('_')
            .filter(|(_, n)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
            .map_or(base, |(s, _)| s)
            .to_string();
        let n = self.next.entry(stem.clone()).or_insert(2);
        loop {
            let candidate = format!("{stem}_{n}");
            *n += 1;
            if self.used.insert(candidate.clone()) {
                return candidate;
            }
        }
    }
}

fn capture_nodes(scene: &UnifiedScene, roots: &[EntityId]) -> Clipboard {
    let mut nodes = Vec::new();
    let mut materials = BTreeMap::new();
    for &root in roots {
        let mut ids = Vec::new();
        subtree(scene, root, &mut ids);
        let base = nodes.len();
        for (i, &id) in ids.iter().enumerate() {
            let e = scene.entities[&id].clone();
            if let Some(m) = e.material.and_then(|m| scene.materials.get(&m)) {
                materials.insert(m.id, m.clone());
            }
            let parent = (i > 0)
                .then(|| {
                    e.parent
                        .and_then(|p| ids.iter().position(|&x| x == p))
                        .map(|p| base + p)
                })
                .flatten();
            nodes.push(ClipNode {
                world: world_matrix(scene, id),
                entity: e,
                parent,
            });
        }
    }
    Clipboard { nodes, materials }
}

/// Instantiate captured nodes. Roots are placed at their captured world transform plus `offset`,
/// under `parent_for(root_index)`.
fn instantiate(
    tx: &mut Tx<'_>,
    clip: &Clipboard,
    offset: Vec3,
    namer: &mut Namer,
    parent_for: &dyn Fn(&UnifiedScene, &UnifiedEntity) -> Option<EntityId>,
) -> Result<Vec<EntityId>, String> {
    if tx.created().saturating_add(clip.nodes.len()) > MAX_CREATED {
        return Err(format!(
            "that would create more than {MAX_CREATED} entities in one step"
        ));
    }
    let mut ids = Vec::with_capacity(clip.nodes.len());
    let mut roots = Vec::new();
    let mut material_map = BTreeMap::new();
    let mut instance_map = BTreeMap::new();
    for node in &clip.nodes {
        let mut e = node.entity.clone();
        e.name = namer.take(&e.name);
        if let Some(m) = e.material {
            // Keep the shared asset when it is still the same; otherwise bring the copy along.
            let mapped = match material_map.get(&m) {
                Some(&n) => Some(n),
                None => match clip.materials.get(&m) {
                    Some(def) if tx.scene().materials.get(&m) != Some(def) => {
                        let n = tx.add_material(def.clone());
                        material_map.insert(m, n);
                        Some(n)
                    }
                    _ => Some(m).filter(|m| tx.scene().materials.contains_key(m)),
                },
            };
            e.material = mapped;
        }
        if let Some(pi) = &mut e.prefab_instance {
            let key = (pi.prefab_name.clone(), pi.instance_index);
            let index = *instance_map
                .entry(key.clone())
                .or_insert_with(|| next_instance(tx.scene(), &key.0));
            pi.instance_index = index;
        }
        let parent = match node.parent {
            Some(i) => Some(ids[i]),
            None => parent_for(tx.scene(), &node.entity),
        };
        let local = node.entity.transform;
        let id = tx.insert_copy(e);
        tx.attach(id, parent)?;
        if node.parent.is_none() {
            let mut world = node.world;
            world.w_axis += offset.extend(0.0);
            let pw = parent.map_or(Mat4::IDENTITY, |p| world_matrix(tx.scene(), p));
            tx.entity(id)?.transform = local_for_world(pw, world).0;
            roots.push(id);
        } else {
            tx.entity(id)?.transform = local;
        }
        ids.push(id);
    }
    Ok(roots)
}

fn next_instance(scene: &UnifiedScene, prefab: &str) -> u32 {
    scene
        .entities
        .values()
        .filter_map(|e| e.prefab_instance.as_ref())
        .filter(|p| p.prefab_name == prefab)
        .map(|p| p.instance_index + 1)
        .max()
        .unwrap_or(0)
}

const NODE_KEY: &str = "@node";

fn prefab_node(pi: &PrefabInstance) -> Option<usize> {
    pi.overrides.get(NODE_KEY).and_then(|v| v.parse().ok())
}

fn spec_of(e: &UnifiedEntity, parent_index: Option<usize>) -> PrefabEntitySpec {
    PrefabEntitySpec {
        name: e.name.clone(),
        parent_index,
        transform: e.transform,
        tags: e.tags.clone(),
        mesh: e.mesh.clone(),
        material: e.material,
        light: e.light,
        physics: e.physics.clone(),
    }
}

/// Components a [`PrefabEntitySpec`] cannot hold.
fn unstorable(e: &UnifiedEntity) -> Vec<&'static str> {
    [
        "camera",
        "skeleton_pose",
        "decal",
        "water_volume",
        "nav",
        "audio",
        "script",
        "network",
    ]
    .into_iter()
    .filter(|c| fields::has_component(e, c))
    .collect()
}

fn restore_from_spec(e: &mut UnifiedEntity, s: &PrefabEntitySpec, field: &str) {
    match field.split('.').next().unwrap_or(field) {
        "name" => e.name = s.name.clone(),
        "tags" => e.tags = s.tags.clone(),
        "transform" => {
            let part = field.split('.').nth(1).unwrap_or("");
            match part {
                "translation" => e.transform.translation = s.transform.translation,
                "rotation_deg" => e.transform.rotation = s.transform.rotation,
                "scale" => e.transform.scale = s.transform.scale,
                _ => e.transform = s.transform,
            }
        }
        "mesh" => e.mesh = s.mesh.clone(),
        "material" => e.material = s.material,
        "light" => e.light = s.light,
        "physics" => e.physics = s.physics.clone(),
        "visible" => e.visible = true,
        _ => {}
    }
}

/// Record that `field` of a prefab instance now differs from the prefab, giving the instance its
/// own material before a material edit.
fn note_override(tx: &mut Tx<'_>, id: EntityId, field: &str, value: &Value) -> Result<(), String> {
    let Some(e) = tx.scene().get(id) else {
        return Ok(());
    };
    let Some(pi) = &e.prefab_instance else {
        return Ok(());
    };
    if field.starts_with("material.") {
        let shared = prefab_node(pi)
            .and_then(|n| tx.scene().prefabs.get(&pi.prefab_name)?.entities.get(n))
            .and_then(|s| s.material);
        if let Some(m) = shared.filter(|&m| e.material == Some(m)) {
            if let Some(mut def) = tx.scene().materials.get(&m).cloned() {
                def.name = format!("{}_{}", def.name, id.0);
                let own = tx.add_material(def);
                tx.entity(id)?.material = Some(own);
            }
        }
    }
    if let Some(pi) = &mut tx.entity(id)?.prefab_instance {
        pi.overrides.insert(field.to_string(), value.to_string());
    }
    Ok(())
}

// ---- execution -------------------------------------------------------------

fn apply_selection(session: &mut EditorSession, ids: &[EntityId], mode: &str) {
    match mode {
        "add" => {
            session.selection.retain(|i| !ids.contains(i));
            session.selection.extend_from_slice(ids);
        }
        "remove" => session.selection.retain(|i| !ids.contains(i)),
        "toggle" => {
            for id in ids {
                if let Some(at) = session.selection.iter().position(|x| x == id) {
                    session.selection.remove(at);
                } else {
                    session.selection.push(*id);
                }
            }
        }
        _ => {
            session.selection.clear();
            for id in ids {
                if !session.selection.contains(id) {
                    session.selection.push(*id);
                }
            }
        }
    }
}

fn snapping(session: &EditorSession, a: &Args<'_>) -> Option<SnapSettings> {
    a.bool("snap")
        .unwrap_or(session.snap.enabled)
        .then_some(session.snap)
}

fn spawn(tx: &mut Tx<'_>, session: &mut EditorSession, a: &Args<'_>) -> Result<Value, String> {
    let kind = a.req_str("kind")?;
    let root = root_of(tx.scene());
    let parent = match a.id("parent") {
        Some(p) => Some(exists(tx.scene(), p)?),
        None => root,
    };
    let label = kind
        .split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<String>();
    let name = match a.str("name") {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        Some(_) => return Err("name must not be empty".into()),
        None => unique_name(tx.scene(), &label),
    };
    let id = tx.spawn(&name);
    tx.attach(id, parent)?;
    let mesh_half = match kind {
        "cube" => Some([0.5, 0.5, 0.5]),
        "sphere" | "orb" => Some([0.5, 0.5, 0.5]),
        "plane" => Some([1.0, 0.04, 1.0]),
        "monolith" => Some([0.45, 1.0, 0.25]),
        "crystal" => Some([0.36, 0.72, 0.36]),
        "tower" => Some([0.65, 1.4, 0.65]),
        "spire" => Some([0.42, 1.6, 0.42]),
        _ => None,
    };
    let mut default_pos = match kind {
        "plane" => Vec3::ZERO,
        "point_light" | "spot_light" | "directional_light" => Vec3::new(0.0, 3.0, 0.0),
        "camera" => Vec3::new(0.0, 2.0, 6.0),
        "empty" => Vec3::ZERO,
        _ => Vec3::new(0.0, mesh_half.map_or(0.5, |h| h[1]), 0.0),
    };
    if let Some(p) = a.vec3("position") {
        default_pos = p;
    }
    if session.snap.enabled {
        default_pos = Vec3::from_array(
            default_pos
                .to_array()
                .map(|v| snap(v, session.snap.translate_m)),
        );
    }
    let material = mesh_half.map(|_| {
        tx.add_material(MaterialGraphDef {
            name: format!("{name}_Mat"),
            preset: format!("{name}_Mat"),
            ..Default::default()
        })
    });
    let rotation = a
        .vec3("rotation_deg")
        .map(|r| quat_from_euler_deg(r.to_array()));
    let scale = a.vec3("scale");
    if let Some(s) = scale {
        if s.min_element() < 0.0001 {
            return Err("scale factors must be positive".into());
        }
    }
    let parent_world = parent.map_or(Mat4::IDENTITY, |p| world_matrix(tx.scene(), p));
    let e = tx.entity(id)?;
    e.material = material;
    if let Some(h) = mesh_half {
        e.mesh = Some(MeshRef {
            asset_path: format!("primitive:{kind}"),
            bounds_min: [-h[0], -h[1], -h[2]],
            bounds_max: h,
            ..Default::default()
        });
    }
    match kind {
        "point_light" | "spot_light" | "directional_light" => {
            e.tags.insert("light".into());
            e.light = Some(LightDef {
                kind: match kind {
                    "spot_light" => LightKind::Spot,
                    "directional_light" => LightKind::Directional,
                    _ => LightKind::Point,
                },
                ..Default::default()
            });
        }
        "camera" => {
            e.tags.insert("camera".into());
            e.camera = Some(CameraDef::default());
        }
        _ => {}
    }
    let world = Mat4::from_scale_rotation_translation(
        scale.unwrap_or(Vec3::ONE),
        rotation.unwrap_or(match kind {
            "spot_light" => Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            "directional_light" => quat_from_euler_deg([-50.0, 30.0, 0.0]),
            _ => Quat::IDENTITY,
        }),
        default_pos,
    );
    e.transform = local_for_world(parent_world, world).0;
    session.selection = vec![id];
    Ok(json!({ "id": id.0, "name": name }))
}

fn scatter(tx: &mut Tx<'_>, session: &mut EditorSession, a: &Args<'_>) -> Result<Value, String> {
    let sources = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
    let count = a.int("count").unwrap_or(0);
    if !(1..=20_000).contains(&count) {
        return Err("count must be 1 to 20000".into());
    }
    let radius = a.f32("radius").unwrap_or(0.0);
    if !(radius > 0.0 && radius <= 100_000.0) {
        return Err("radius must be greater than 0".into());
    }
    let (lo, hi) = (
        a.f32("scale_min").unwrap_or(1.0),
        a.f32("scale_max").unwrap_or(1.0),
    );
    if !(lo > 0.0 && hi >= lo && hi <= 1000.0) {
        return Err("need 0 < scale_min <= scale_max <= 1000".into());
    }
    let spacing = a.f32("min_spacing").unwrap_or(0.0).max(0.0);
    let center = a.vec3("center").unwrap_or(Vec3::ZERO);
    let yaw = a.bool("random_yaw").unwrap_or(true);
    let mut state = a.int("seed").unwrap_or(1) as u64;
    let mut random = move || {
        // splitmix64
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    };
    let clips: Vec<Clipboard> = sources
        .iter()
        .map(|&s| capture_nodes(tx.scene(), &[s]))
        .collect();
    let largest = clips.iter().map(|c| c.nodes.len()).max().unwrap_or(0);
    if largest.saturating_mul(count as usize) > 100_000 {
        return Err("that would create more than 100000 entities".into());
    }
    let group_name = unique_name(tx.scene(), "Scatter");
    let group = tx.spawn(&group_name);
    let root = root_of(tx.scene());
    tx.attach(group, root)?;
    let root_world = root.map_or(Mat4::IDENTITY, |r| world_matrix(tx.scene(), r));
    tx.entity(group)?.transform = local_for_world(root_world, Mat4::from_translation(center)).0;
    let mut namer = Namer::new(tx.scene());
    let mut placed: Vec<Vec3> = Vec::new();
    let mut attempts = 0i64;
    while (placed.len() as i64) < count && attempts < count * 20 {
        attempts += 1;
        let r = radius * random().sqrt();
        let theta = random() * std::f32::consts::TAU;
        let pos = center + Vec3::new(r * theta.cos(), 0.0, r * theta.sin());
        let s = lo + (hi - lo) * random();
        let angle = if yaw {
            random() * std::f32::consts::TAU
        } else {
            0.0
        };
        let which = (random() * clips.len() as f32) as usize % clips.len();
        if spacing > 0.0 && placed.iter().any(|p| p.distance(pos) < spacing) {
            continue;
        }
        let made = instantiate(tx, &clips[which], Vec3::ZERO, &mut namer, &|_, _| {
            Some(group)
        })?;
        for id in made {
            let src = clips[which].nodes[0].world;
            let (src_s, src_r, src_p) = src.to_scale_rotation_translation();
            let world = Mat4::from_scale_rotation_translation(
                src_s * s,
                Quat::from_rotation_y(angle) * src_r,
                Vec3::new(pos.x, src_p.y, pos.z),
            );
            let gw = Mat4::from_translation(center);
            tx.entity(id)?.transform = local_for_world(gw, world).0;
        }
        placed.push(pos);
    }
    session.selection = vec![group];
    Ok(json!({ "group": group.0, "placed": placed.len(), "requested": count }))
}

fn run(
    session: &mut EditorSession,
    tx: &mut Tx<'_>,
    name: &str,
    a: &Args<'_>,
) -> Result<Value, String> {
    match name {
        "spawn" => spawn(tx, session, a),
        "delete" | "cut" => {
            let roots = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            if name == "cut" {
                session.clipboard = Some(capture_nodes(tx.scene(), &roots));
            }
            let mut doomed = Vec::new();
            for r in roots {
                subtree(tx.scene(), r, &mut doomed);
            }
            for &id in doomed.iter().rev() {
                tx.remove(id)?;
            }
            session.selection.retain(|i| !doomed.contains(i));
            Ok(json!({ "deleted": doomed.len() }))
        }
        "duplicate" => {
            let roots = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let count = a.int("count").unwrap_or(1);
            if !(1..=10_000).contains(&count) {
                return Err("count must be 1 to 10000".into());
            }
            let offset = a.vec3("offset").unwrap_or(Vec3::X);
            let clip = capture_nodes(tx.scene(), &roots);
            if clip.nodes.len() as i64 * count > 100_000 {
                return Err("that would create more than 100000 entities".into());
            }
            let mut namer = Namer::new(tx.scene());
            let mut made = Vec::new();
            for k in 1..=count {
                made.extend(instantiate(
                    tx,
                    &clip,
                    offset * k as f32,
                    &mut namer,
                    &|_, e| e.parent,
                )?);
            }
            session.selection = made.clone();
            Ok(json!({ "ids": ids_json(&made) }))
        }
        "paste" => {
            let clip = session.clipboard.take().ok_or("the clipboard is empty")?;
            let parent = match a.id("parent") {
                Some(p) => exists(tx.scene(), p).map(Some),
                None => Ok(root_of(tx.scene())),
            };
            let result = parent.and_then(|parent| {
                let mut namer = Namer::new(tx.scene());
                instantiate(
                    tx,
                    &clip,
                    a.vec3("offset").unwrap_or(Vec3::X),
                    &mut namer,
                    &|_, _| parent,
                )
            });
            session.clipboard = Some(clip);
            let made = result?;
            session.selection = made.clone();
            Ok(json!({ "ids": ids_json(&made) }))
        }
        "group" => {
            let ids = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let centre = ids
                .iter()
                .map(|&i| position(world_matrix(tx.scene(), i)))
                .sum::<Vec3>()
                / ids.len() as f32;
            let first_parent = tx.scene().entities[&ids[0]].parent;
            let parent = if ids
                .iter()
                .all(|i| tx.scene().entities[i].parent == first_parent)
            {
                first_parent
            } else {
                root_of(tx.scene())
            };
            let name = a
                .str("name")
                .map(str::to_string)
                .unwrap_or_else(|| unique_name(tx.scene(), "Group"));
            let group = tx.spawn(&name);
            tx.attach(group, parent)?;
            let pw = parent.map_or(Mat4::IDENTITY, |p| world_matrix(tx.scene(), p));
            tx.entity(group)?.transform = local_for_world(pw, Mat4::from_translation(centre)).0;
            tx.entity(group)?.tags.insert("group".into());
            let mut sheared = false;
            for id in ids {
                sheared |= attach_keep_world(tx, id, Some(group))?;
            }
            session.selection = vec![group];
            Ok(json!({ "id": group.0, "shear_dropped": sheared }))
        }
        "ungroup" => {
            let ids = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let mut freed = Vec::new();
            for id in ids {
                let (parent, children) = {
                    let e = &tx.scene().entities[&id];
                    (e.parent, e.children.clone())
                };
                if children.is_empty() {
                    return Err(format!("entity {} has no children to ungroup", id.0));
                }
                for c in children {
                    attach_keep_world(tx, c, parent)?;
                    freed.push(c);
                }
                let e = &tx.scene().entities[&id];
                if e.mesh.is_none() && e.light.is_none() && e.camera.is_none() {
                    tx.remove(id)?;
                }
            }
            session.selection = freed.clone();
            Ok(json!({ "ids": ids_json(&freed) }))
        }
        "set_parent" => {
            let ids = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let v = a.req_value("parent")?;
            let parent = if v.is_null() {
                root_of(tx.scene())
            } else {
                let id = v.as_u64().ok_or("parent must be an entity id or null")?;
                Some(exists(tx.scene(), EntityId(id))?)
            };
            let mut sheared = false;
            for id in ids {
                sheared |= attach_keep_world(tx, id, parent)?;
            }
            Ok(json!({ "parent": parent.map(|p| p.0), "shear_dropped": sheared }))
        }
        "rename" => {
            let id = one_target(session, tx.scene(), a)?;
            let new = a.req_str("name")?.trim().to_string();
            fields::set(tx, id, "name", &json!(new))?;
            note_override(tx, id, "name", &json!(new))?;
            Ok(json!({ "id": id.0, "name": new }))
        }
        "set_visible" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let v = json!(a.bool("visible").ok_or("missing 'visible'")?);
            for &id in &ids {
                fields::set(tx, id, "visible", &v)?;
            }
            Ok(json!({ "count": ids.len() }))
        }
        "set" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let field = a.req_str("field")?;
            let value = a.req_value("value")?;
            for &id in &ids {
                note_override(tx, id, field, value)?;
                fields::set(tx, id, field, value)?;
            }
            Ok(json!({ "count": ids.len(), "field": field }))
        }
        "add_component" | "remove_component" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let component = a.req_str("component")?;
            for &id in &ids {
                if name == "add_component" {
                    fields::add_component(tx, id, component)?;
                } else {
                    fields::remove_component(tx, id, component)?;
                }
            }
            Ok(json!({ "count": ids.len() }))
        }
        "jiggle_add_chain" | "jiggle_remove_chain" | "jiggle_add_collider" | "jiggle_remove_collider" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let mut made = Vec::new();
            for &id in &ids {
                let e = tx.entity(id)?;
                if e.jiggle.is_none() {
                    return Err(format!("entity {} has no jiggle component", id.0));
                }
                match name {
                    "jiggle_add_chain" => {
                        let bones: Vec<usize> = a
                            .req_value("bones")?
                            .as_array()
                            .ok_or("bones must be a list of joint indices")?
                            .iter()
                            .map(|v| v.as_u64().map(|v| v as usize).ok_or("bones must be joint indices"))
                            .collect::<Result<_, _>>()?;
                        made.push(crate::jiggle_fields::add_chain(
                            e,
                            &bones,
                            a.str("preset").unwrap_or("hair"),
                            a.str("name"),
                        )?);
                    }
                    "jiggle_remove_chain" => {
                        let n = a.int("chain").filter(|n| *n >= 0).ok_or("chain must be an index")?;
                        crate::jiggle_fields::remove_chain(e, n as usize)?;
                    }
                    "jiggle_add_collider" => {
                        let bone = a.int("bone").filter(|n| *n >= 0).ok_or("bone must be a joint index")?;
                        made.push(crate::jiggle_fields::add_collider(
                            e,
                            a.str("kind").unwrap_or("sphere"),
                            bone as usize,
                            a.f32("radius").unwrap_or(0.1),
                        )?);
                    }
                    _ => {
                        let n = a.int("collider").filter(|n| *n >= 0).ok_or("collider must be an index")?;
                        crate::jiggle_fields::remove_collider(e, n as usize)?;
                    }
                }
            }
            Ok(json!({ "count": ids.len(), "index": made }))
        }
        "translate" | "rotate" | "scale" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let space = if a.str("space") == Some("local") {
                Space::Local
            } else {
                Space::World
            };
            let op = match name {
                "translate" => TransformOp::Translate(a.vec3("delta").ok_or("missing 'delta'")?),
                "scale" => TransformOp::Scale(a.vec3("factor").ok_or("missing 'factor'")?),
                _ => TransformOp::Rotate {
                    axis: match a.req_str("axis")? {
                        "x" => Vec3::X,
                        "z" => Vec3::Z,
                        _ => Vec3::Y,
                    },
                    degrees: a.f32("degrees").ok_or("missing 'degrees'")?,
                },
            };
            let individual = a.str("pivot") == Some("individual");
            let start = TransformStart::capture(tx.scene(), &ids, session.primary());
            let sheared = start.apply(tx, op, space, snapping(session, a), individual)?;
            Ok(json!({ "count": start.len(), "shear_dropped": sheared }))
        }
        "align_to_grid" | "arrange_grid" => {
            let ids = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let step = a.f32("step").unwrap_or(session.snap.translate_m);
            if name == "align_to_grid" && step <= 0.0 {
                return Err("step must be positive".into());
            }
            let columns = a.int("columns").unwrap_or(1);
            let spacing = a.f32("spacing").unwrap_or(1.0);
            if name == "arrange_grid" && columns < 1 {
                return Err("columns must be at least 1".into());
            }
            let origin = a
                .vec3("origin")
                .unwrap_or_else(|| position(world_matrix(tx.scene(), ids[0])));
            for (i, &id) in ids.iter().enumerate() {
                let p = position(world_matrix(tx.scene(), id));
                let target = if name == "align_to_grid" {
                    Vec3::from_array(p.to_array().map(|v| snap(v, step)))
                } else {
                    let i = i as i64;
                    origin + Vec3::new((i % columns) as f32, 0.0, (i / columns) as f32) * spacing
                };
                let pw = crate::math::parent_world(tx.scene(), id);
                let local = pw.inverse().transform_point3(target);
                tx.entity(id)?.transform.translation = local.to_array();
            }
            Ok(json!({ "count": ids.len() }))
        }
        "scatter" => scatter(tx, session, a),
        "material_create" => {
            let mat_name = a.req_str("name")?.trim();
            if mat_name.is_empty() {
                return Err("name must not be empty".into());
            }
            let id = tx.add_material(MaterialGraphDef {
                name: mat_name.to_string(),
                preset: mat_name.to_string(),
                ..Default::default()
            });
            for field in ["base_color", "metallic", "roughness", "emissive"] {
                if let Some(v) = a.get(field) {
                    fields::set_material(tx, id, field, v)?;
                }
            }
            if let Some(ids) = a.ids("assign") {
                for e in ids {
                    exists(tx.scene(), e)?;
                    tx.entity(e)?.material = Some(id);
                }
            }
            Ok(json!({ "material": id.0 }))
        }
        "material_assign" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let m = MaterialId(a.int("material").unwrap_or(0) as u64);
            if !tx.scene().materials.contains_key(&m) {
                return Err(format!("material {} does not exist", m.0));
            }
            for &id in &ids {
                note_override(tx, id, "material", &json!(m.0))?;
                tx.entity(id)?.material = Some(m);
            }
            Ok(json!({ "count": ids.len() }))
        }
        "material_set" => {
            let m = MaterialId(a.int("material").unwrap_or(0) as u64);
            let field = a.req_str("field")?;
            fields::set_material(tx, m, field, a.req_value("value")?)?;
            Ok(json!({ "material": m.0 }))
        }
        "material_delete" => {
            let m = MaterialId(a.int("material").unwrap_or(0) as u64);
            let scene = tx.scene();
            if !scene.materials.contains_key(&m) {
                return Err(format!("material {} does not exist", m.0));
            }
            let users = scene
                .entities
                .values()
                .filter(|e| e.material == Some(m))
                .count();
            let in_prefab = scene
                .prefabs
                .values()
                .any(|p| p.entities.iter().any(|s| s.material == Some(m)));
            if users > 0 || in_prefab {
                return Err(format!(
                    "material {} is used by {users} entities or a prefab",
                    m.0
                ));
            }
            tx.remove_material(m);
            Ok(json!({ "material": m.0 }))
        }
        "prefab_create" => {
            let prefab = a.req_str("name")?.trim().to_string();
            if prefab.is_empty() {
                return Err("name must not be empty".into());
            }
            if tx.scene().prefabs.contains_key(&prefab) {
                return Err(format!("prefab '{prefab}' already exists"));
            }
            let roots = topmost(tx.scene(), &targets(session, tx.scene(), a, "ids")?);
            let mut ids = Vec::new();
            for r in &roots {
                subtree(tx.scene(), *r, &mut ids);
            }
            let origin = position(world_matrix(tx.scene(), roots[0]));
            let mut specs = Vec::new();
            let mut dropped = BTreeSet::new();
            for (i, &id) in ids.iter().enumerate() {
                let e = tx.scene().entities[&id].clone();
                let parent_index = e.parent.and_then(|p| ids.iter().position(|&x| x == p));
                let mut s = spec_of(&e, parent_index);
                if parent_index.is_none() {
                    let mut w = world_matrix(tx.scene(), id);
                    w.w_axis -= origin.extend(0.0);
                    s.transform = Transform::from_mat4(w);
                }
                dropped.extend(unstorable(&e).into_iter().map(|c| format!("{i}:{c}")));
                specs.push(s);
            }
            tx.set_prefab(
                &prefab,
                Some(PrefabDef {
                    name: prefab.clone(),
                    entities: specs,
                }),
            );
            let index = next_instance(tx.scene(), &prefab);
            for (i, &id) in ids.iter().enumerate() {
                tx.entity(id)?.prefab_instance = Some(PrefabInstance {
                    prefab_name: prefab.clone(),
                    instance_index: index,
                    overrides: BTreeMap::from([(NODE_KEY.to_string(), i.to_string())]),
                });
            }
            Ok(json!({ "name": prefab, "nodes": ids.len(), "components_not_stored": dropped }))
        }
        "prefab_spawn" => {
            let prefab = a.req_str("name")?;
            let def = tx
                .scene()
                .prefabs
                .get(prefab)
                .cloned()
                .ok_or_else(|| format!("unknown prefab '{prefab}'"))?;
            let at = a.vec3("position").unwrap_or(Vec3::ZERO);
            let index = next_instance(tx.scene(), prefab);
            let root = root_of(tx.scene());
            let mut namer = Namer::new(tx.scene());
            let mut ids = Vec::new();
            for (i, s) in def.entities.iter().enumerate() {
                let mut e = UnifiedEntity::new(EntityId(0), namer.take(&s.name));
                e.tags = s.tags.clone();
                e.mesh = s.mesh.clone();
                e.material = s.material.filter(|m| tx.scene().materials.contains_key(m));
                e.light = s.light;
                e.physics = s.physics.clone();
                e.prefab_instance = Some(PrefabInstance {
                    prefab_name: prefab.to_string(),
                    instance_index: index,
                    overrides: BTreeMap::from([(NODE_KEY.to_string(), i.to_string())]),
                });
                ids.push(tx.insert_copy(e));
            }
            let mut tops = Vec::new();
            for (i, s) in def.entities.iter().enumerate() {
                match s.parent_index.and_then(|p| ids.get(p).copied()) {
                    Some(p) => {
                        tx.attach(ids[i], Some(p))?;
                        tx.entity(ids[i])?.transform = s.transform;
                    }
                    None => {
                        tx.attach(ids[i], root)?;
                        let mut w = s.transform.local_matrix();
                        w.w_axis += at.extend(0.0);
                        let pw = root.map_or(Mat4::IDENTITY, |r| world_matrix(tx.scene(), r));
                        tx.entity(ids[i])?.transform = local_for_world(pw, w).0;
                        tops.push(ids[i]);
                    }
                }
            }
            session.selection = tops;
            Ok(json!({ "ids": ids_json(&ids), "instance": index }))
        }
        "prefab_revert" => {
            let ids = targets(session, tx.scene(), a, "ids")?;
            let mut reverted = 0;
            for id in ids {
                let Some(pi) = tx.scene().entities[&id].prefab_instance.clone() else {
                    return Err(format!("entity {} is not a prefab instance", id.0));
                };
                let node = prefab_node(&pi).ok_or("instance has no node index")?;
                let s = tx
                    .scene()
                    .prefabs
                    .get(&pi.prefab_name)
                    .and_then(|d| d.entities.get(node))
                    .cloned()
                    .ok_or("the prefab no longer has this node")?;
                let wanted: Vec<String> = match a.str("field") {
                    Some(f) if pi.overrides.contains_key(f) => vec![f.to_string()],
                    Some(f) => return Err(format!("'{f}' is not overridden")),
                    None => pi
                        .overrides
                        .keys()
                        .filter(|k| *k != NODE_KEY)
                        .cloned()
                        .collect(),
                };
                let e = tx.entity(id)?;
                for f in wanted {
                    restore_from_spec(e, &s, &f);
                    if let Some(p) = &mut e.prefab_instance {
                        p.overrides.remove(&f);
                    }
                    reverted += 1;
                }
            }
            Ok(json!({ "reverted": reverted }))
        }
        "prefab_apply" => {
            let id = one_target(session, tx.scene(), a)?;
            let pi = tx.scene().entities[&id]
                .prefab_instance
                .clone()
                .ok_or("not a prefab instance")?;
            let mut def = tx
                .scene()
                .prefabs
                .get(&pi.prefab_name)
                .cloned()
                .ok_or("the prefab no longer exists")?;
            let members: Vec<(EntityId, u32, usize)> = tx
                .scene()
                .entities
                .values()
                .filter_map(|e| {
                    let p = e.prefab_instance.as_ref()?;
                    (p.prefab_name == pi.prefab_name)
                        .then(|| prefab_node(p).map(|n| (e.id, p.instance_index, n)))
                        .flatten()
                })
                .collect();
            for &(eid, index, node) in &members {
                if index != pi.instance_index || node >= def.entities.len() {
                    continue;
                }
                let e = tx.scene().entities[&eid].clone();
                let old = def.entities[node].clone();
                let mut s = spec_of(&e, old.parent_index);
                if old.parent_index.is_none() {
                    // A root's placement belongs to the instance, not the prefab.
                    s.transform = old.transform;
                }
                s.name = old.name;
                def.entities[node] = s;
                if let Some(p) = &mut tx.entity(eid)?.prefab_instance {
                    p.overrides.retain(|k, _| k == NODE_KEY);
                }
            }
            let mut updated = 0;
            for &(eid, index, node) in &members {
                if index == pi.instance_index {
                    continue;
                }
                let Some(s) = def.entities.get(node) else {
                    continue;
                };
                let e = tx.entity(eid)?;
                let over: BTreeSet<String> = e
                    .prefab_instance
                    .as_ref()
                    .map(|p| {
                        p.overrides
                            .keys()
                            .map(|k| k.split('.').next().unwrap_or(k).to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                for field in ["tags", "mesh", "material", "light", "physics"] {
                    if !over.contains(field) {
                        restore_from_spec(e, s, field);
                    }
                }
                if s.parent_index.is_some() && !over.contains("transform") {
                    e.transform = s.transform;
                }
                updated += 1;
            }
            tx.set_prefab(&pi.prefab_name, Some(def));
            Ok(json!({ "prefab": pi.prefab_name, "updated": updated }))
        }
        "weather_set" => {
            let field = a.req_str("field")?;
            fields::set_weather(tx, field, a.req_value("value")?)?;
            Ok(json!({ "field": field }))
        }
        "camera_from_view" => {
            let view = session.view;
            let cam_name = a
                .str("name")
                .map(str::to_string)
                .unwrap_or_else(|| unique_name(tx.scene(), "Camera"));
            let world = glam::camera::rh::view::look_at_mat4(
                Vec3::from_array(view.eye),
                Vec3::from_array(view.target),
                Vec3::from_array(view.up),
            )
            .inverse();
            if !world.is_finite() {
                return Err("the view has no direction".into());
            }
            let root = root_of(tx.scene());
            let id = tx.spawn(&cam_name);
            tx.attach(id, root)?;
            let pw = root.map_or(Mat4::IDENTITY, |r| world_matrix(tx.scene(), r));
            let e = tx.entity(id)?;
            e.transform = local_for_world(pw, world).0;
            e.tags.insert("camera".into());
            e.camera = Some(CameraDef {
                fov_deg: view.fovy_deg,
                znear: view.znear,
                zfar: view.zfar,
                focus_distance: Vec3::from_array(view.eye).distance(Vec3::from_array(view.target)),
                is_primary: true,
                ..Default::default()
            });
            tx.scene_meta(|s| s.active_camera = Some(id));
            session.selection = vec![id];
            Ok(json!({ "id": id.0 }))
        }
        "camera_activate" => {
            let id = one_target(session, tx.scene(), a)?;
            if tx.scene().entities[&id].camera.is_none() {
                return Err(format!("entity {} has no camera", id.0));
            }
            tx.scene_meta(|s| s.active_camera = Some(id));
            Ok(json!({ "id": id.0 }))
        }
        "batch" => {
            let list = a
                .get("commands")
                .and_then(Value::as_array)
                .ok_or("missing 'commands'")?;
            if list.len() > 100_000 {
                return Err("batch is limited to 100000 commands".into());
            }
            let mut results = Vec::with_capacity(list.len());
            for (i, item) in list.iter().enumerate() {
                let inner = item["name"]
                    .as_str()
                    .ok_or_else(|| format!("command {i} has no name"))?;
                let spec =
                    spec(inner).ok_or_else(|| format!("command {i}: unknown command '{inner}'"))?;
                if inner == "batch" || spec.kind == History {
                    return Err(format!(
                        "command {i}: '{inner}' is not allowed inside a batch"
                    ));
                }
                let args = item.get("args").cloned().unwrap_or_else(|| json!({}));
                validate_args(spec, &args).map_err(|e| format!("command {i}: {e}"))?;
                let empty = Map::new();
                let map = args.as_object().unwrap_or(&empty);
                let out = match spec.kind {
                    Edit => run(session, tx, inner, &Args(map)),
                    Session => run_session(session, tx.scene(), inner, &Args(map)),
                    _ => run_query(session, tx.scene(), inner, &Args(map)),
                }
                .map_err(|e| format!("command {i} ({inner}): {e}"))?;
                results.push(out);
            }
            Ok(json!({ "results": results }))
        }
        other => Err(format!("unknown command '{other}'")),
    }
}

fn attach_keep_world(
    tx: &mut Tx<'_>,
    id: EntityId,
    parent: Option<EntityId>,
) -> Result<bool, String> {
    let world = world_matrix(tx.scene(), id);
    tx.attach(id, parent)?;
    let pw = parent.map_or(Mat4::IDENTITY, |p| world_matrix(tx.scene(), p));
    let (local, sheared) = local_for_world(pw, world);
    tx.entity(id)?.transform = local;
    Ok(sheared)
}

fn run_session(
    session: &mut EditorSession,
    scene: &UnifiedScene,
    name: &str,
    a: &Args<'_>,
) -> Result<Value, String> {
    let mode = a.str("mode").unwrap_or("replace");
    match name {
        "select" => {
            let ids = a.ids("ids").ok_or("missing 'ids'")?;
            for &id in &ids {
                exists(scene, id)?;
            }
            apply_selection(session, &ids, mode);
        }
        "select_all" => {
            session.selection = scene
                .entities
                .keys()
                .copied()
                .filter(|&i| !is_root(scene, i))
                .collect();
        }
        "select_none" => session.selection.clear(),
        "select_children" => {
            let mut all = Vec::new();
            for &id in &session.selection {
                subtree(scene, id, &mut all);
            }
            apply_selection(session, &all, "add");
        }
        "pick" => {
            let hit = pick::pick_point(
                scene,
                &session.view,
                a.f32("x").unwrap_or(0.0),
                a.f32("y").unwrap_or(0.0),
            );
            match hit {
                Some((id, _)) => apply_selection(session, &[id], mode),
                None if mode == "replace" => session.selection.clear(),
                None => {}
            }
        }
        "select_box" => {
            let rect = ["x0", "y0", "x1", "y1"].map(|k| a.f32(k).unwrap_or(0.0));
            let ids = pick::pick_box(scene, &session.view, rect);
            apply_selection(session, &ids, mode);
        }
        "copy" => {
            let roots = topmost(scene, &targets(session, scene, a, "ids")?);
            let clip = capture_nodes(scene, &roots);
            let n = clip.nodes.len();
            session.clipboard = Some(clip);
            return Ok(json!({ "copied": n }));
        }
        "snap_set" => {
            let mut s = session.snap;
            if let Some(e) = a.bool("enabled") {
                s.enabled = e;
            }
            for (key, slot) in [
                ("translate_m", &mut s.translate_m),
                ("rotate_deg", &mut s.rotate_deg),
                ("scale", &mut s.scale),
            ] {
                if let Some(v) = a.f32(key) {
                    if v <= 0.0 {
                        return Err(format!("{key} must be positive"));
                    }
                    *slot = v;
                }
            }
            session.snap = s;
            return Ok(json!(s));
        }
        "view_set" => {
            let mut v = session.view;
            if let Some(e) = a.vec3("eye") {
                v.eye = e.to_array();
            }
            if let Some(t) = a.vec3("target") {
                v.target = t.to_array();
            }
            if let Some(f) = a.f32("fovy_deg") {
                v.fovy_deg = f.clamp(1.0, 170.0);
            }
            if let Some(w) = a.f32("width") {
                v.width = w.max(1.0);
            }
            if let Some(h) = a.f32("height") {
                v.height = h.max(1.0);
            }
            if Vec3::from_array(v.eye).distance(Vec3::from_array(v.target)) < 1e-4 {
                return Err("eye and target must differ".into());
            }
            session.view = v;
            return Ok(json!(v));
        }
        "view_focus" => {
            let ids = targets(session, scene, a, "ids")?;
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for id in ids {
                let (a, b) = crate::math::world_aabb(&scene.entities[&id], world_matrix(scene, id));
                lo = lo.min(a);
                hi = hi.max(b);
            }
            let centre = (lo + hi) * 0.5;
            let radius = ((hi - lo).length() * 0.5).max(0.25);
            let v = &mut session.view;
            let dir = (Vec3::from_array(v.eye) - Vec3::from_array(v.target))
                .try_normalize()
                .unwrap_or(Vec3::Z);
            let distance = radius / (v.fovy_deg.to_radians() * 0.5).sin() * 1.1;
            v.target = centre.to_array();
            v.eye = (centre + dir * distance).to_array();
            return Ok(json!(session.view));
        }
        "view_from_camera" => {
            let id = a
                .id("id")
                .or(scene.active_camera)
                .ok_or("there is no active camera")?;
            let e = scene.get(id).ok_or("camera does not exist")?;
            let cam = e.camera.ok_or("that entity has no camera")?;
            let w = world_matrix(scene, id);
            let eye = position(w);
            let (_, rot, _) = w.to_scale_rotation_translation();
            let v = &mut session.view;
            v.eye = eye.to_array();
            v.target = (eye + rot * Vec3::NEG_Z * cam.focus_distance.max(0.5)).to_array();
            v.fovy_deg = cam.fov_deg;
            return Ok(json!(session.view));
        }
        other => return Err(format!("unknown command '{other}'")),
    }
    Ok(json!({ "selection": ids_json(&session.selection) }))
}

fn run_query(
    session: &EditorSession,
    scene: &UnifiedScene,
    name: &str,
    a: &Args<'_>,
) -> Result<Value, String> {
    match name {
        "history" => {
            let limit = a.int("limit").unwrap_or(50).max(0) as usize;
            Ok(json!({
                "undo": session.history.undo_labels().take(limit).collect::<Vec<_>>(),
                "undo_depth": session.history.undo_len(),
                "redo_depth": session.history.redo_len(),
            }))
        }
        "get" => {
            let id = one_target(session, scene, a)?;
            if let Some(f) = a.str("field") {
                return Ok(json!({ "id": id.0, "field": f, "value": fields::get(scene, id, f)? }));
            }
            let e = &scene.entities[&id];
            let list: Vec<Value> = fields::describe(scene, id)
                .into_iter()
                .map(|(path, spec, value)| {
                    let mut o = json!({ "field": path, "label": spec.label, "unit": spec.unit, "value": value });
                    match spec.kind {
                        fields::FieldKind::Float { min, max } => o["range"] = json!([min, max]),
                        fields::FieldKind::Vector { min, max, .. } => o["range"] = json!([min, max]),
                        fields::FieldKind::Enum(opts) => o["options"] = json!(opts),
                        fields::FieldKind::ReadOnly => o["read_only"] = json!(true),
                        _ => {}
                    }
                    o
                })
                .collect();
            Ok(json!({
                "id": id.0,
                "name": e.name,
                "parent": e.parent.map(|p| p.0),
                "children": ids_json(&e.children),
                "world_position": position(world_matrix(scene, id)).to_array(),
                "material_id": e.material.map(|m| m.0),
                "fields": list,
            }))
        }
        "find" => {
            let needle = a.str("name").map(str::to_lowercase);
            let limit = a.int("limit").unwrap_or(200).max(0) as usize;
            let mut total = 0usize;
            let mut found = Vec::new();
            for e in scene.entities.values() {
                if needle
                    .as_ref()
                    .is_some_and(|n| !e.name.to_lowercase().contains(n))
                    || a.str("tag").is_some_and(|t| !e.tags.contains(t))
                    || a.str("component")
                        .is_some_and(|c| !fields::has_component(e, c))
                {
                    continue;
                }
                total += 1;
                if found.len() < limit {
                    found.push(json!({ "id": e.id.0, "name": e.name }));
                }
            }
            Ok(json!({ "total": total, "entities": found }))
        }
        "scene_info" => Ok(json!({
            "name": scene.name,
            "entities": scene.len(),
            "selection": ids_json(&session.selection),
            "active_camera": scene.active_camera.map(|c| c.0),
            "materials": scene.materials.values().map(|m| json!({"id": m.id.0, "name": m.name})).collect::<Vec<_>>(),
            "prefabs": scene.prefabs.keys().collect::<Vec<_>>(),
            "undo_depth": session.history.undo_len(),
            "redo_depth": session.history.redo_len(),
            "unsaved_changes": session.is_dirty(),
            "snap": session.snap,
            "view": session.view,
        })),
        other => Err(format!("unknown command '{other}'")),
    }
}

fn label_for(spec: &CommandSpec, a: &Args<'_>) -> String {
    if spec.name == "batch" {
        if let Some(l) = a.str("label") {
            return l.to_string();
        }
    }
    match (spec.name, a.str("field")) {
        ("set" | "material_set" | "weather_set", Some(f)) => format!("{} {f}", spec.title),
        _ => spec.title.to_string(),
    }
}

pub(crate) fn execute(
    session: &mut EditorSession,
    scene: &mut UnifiedScene,
    name: &str,
    args: &Value,
) -> Result<Value, String> {
    let spec = spec(name).ok_or_else(|| format!("unknown command '{name}'"))?;
    validate_args(spec, args)?;
    if session.is_dragging() {
        return Err("finish or cancel the current drag first".into());
    }
    if scene.active_tx_depth() > 0 && matches!(spec.kind, Edit | History) {
        return Err("a scene transaction is open; commit or roll it back first".into());
    }
    session.before_command(scene);
    let empty = Map::new();
    let a = Args(args.as_object().unwrap_or(&empty));
    match spec.kind {
        Query => run_query(session, scene, name, &a),
        Session => run_session(session, scene, name, &a),
        History => {
            let count = a.int("count").unwrap_or(1).max(0);
            let mut done = 0;
            while done < count {
                let moved = if name == "undo" {
                    session.undo(scene)
                } else {
                    session.redo(scene)
                };
                if !moved {
                    break;
                }
                done += 1;
            }
            Ok(json!({
                "applied": done,
                "undo_depth": session.history.undo_len(),
                "redo_depth": session.history.redo_len(),
            }))
        }
        Edit => {
            let selection_before = session.selection.clone();
            // A batch or a cut may change editor state that the transaction does not hold.
            let outside_tx = matches!(spec.name, "batch" | "cut")
                .then(|| (session.snap, session.view, session.clipboard.clone()));
            let label = label_for(spec, &a);
            let mut tx = Tx::new(scene);
            let result = run(session, &mut tx, name, &a).and_then(|out| {
                if tx.transforms_finite() {
                    Ok(out)
                } else {
                    Err("that would leave a transform that is not a finite number".into())
                }
            });
            match result {
                Ok(out) => {
                    let changes = tx.commit();
                    session.prune_selection(scene);
                    session.finish(scene.revision(), label, changes, selection_before);
                    Ok(out)
                }
                Err(e) => {
                    tx.rollback();
                    session.selection = selection_before;
                    if let Some((snap, view, clipboard)) = outside_tx {
                        session.snap = snap;
                        session.view = view;
                        session.clipboard = clipboard;
                    }
                    session.finish(scene.revision(), label, Default::default(), Vec::new());
                    Err(e)
                }
            }
        }
    }
}
