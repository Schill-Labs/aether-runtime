//! Same acceptance check as `src/engine/world/SceneLoader.ts`, then the engine scene graph
//! and greybox mesh builder.

use std::collections::BTreeSet;

use aether_core::{build_greybox_mesh, EntityNode, GreyboxBrush, SceneGraph};
use glam::Vec3;
use serde_json::Value;

pub struct LoadedScene {
    pub graph: SceneGraph,
    pub brushes: usize,
    pub triangles: usize,
}

/// Load scene JSON the way the engine loader does: `version == 1`, a name, and an entities array.
/// Brushes, when present, must build through [`build_greybox_mesh`].
pub fn load_scene_json(text: &str) -> Result<LoadedScene, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| format!("scene json: {e}"))?;
    if value.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("scene version must be 1".into());
    }
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or("scene name is missing")?;
    let entities = value
        .get("entities")
        .and_then(|v| v.as_array())
        .ok_or("scene entities must be an array")?;
    if entities.is_empty() {
        return Err("scene entities is empty".into());
    }

    let mut rows = Vec::new();
    for (index, entity) in entities.iter().enumerate() {
        let entity_name = entity
            .get("name")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("entity {index} name is missing"))?;
        let prefab = entity
            .get("prefab")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("entity {index} prefab is missing"))?;
        rows.push((entity_name.to_string(), prefab.to_string(), entity));
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    let mut graph = SceneGraph::new();
    let mut used = BTreeSet::new();
    for (entity_name, prefab, entity) in rows {
        let id = stable_id(&entity_name, &mut used);
        let mut node = EntityNode::new(id, entity_name);
        node.prefab_source = Some(prefab);
        node.material_preset = entity
            .get("material")
            .and_then(|v| v.as_str())
            .unwrap_or("default")
            .to_string();
        if let Some(position) = entity.get("position").and_then(|v| v.as_array()) {
            if position.len() == 3 {
                node.local_pos = Vec3::new(num(&position[0]), num(&position[1]), num(&position[2]));
            }
        }
        if let Some(scale) = entity.get("scale").and_then(|v| v.as_f64()) {
            node.local_scale = Vec3::splat(scale as f32);
        }
        if let Some(tags) = entity.get("tags").and_then(|v| v.as_array()) {
            node.tags = tags
                .iter()
                .filter_map(|tag| tag.as_str().map(|s| s.to_string()))
                .collect();
        }
        graph.insert_node(node);
    }

    let brushes: Vec<GreyboxBrush> = match value.get("brushes") {
        Some(brushes) => {
            serde_json::from_value(brushes.clone()).map_err(|e| format!("brushes: {e}"))?
        }
        None => Vec::new(),
    };
    let mut triangles = 0usize;
    for brush in &brushes {
        let mesh = build_greybox_mesh(brush)?;
        if mesh.triangle_count() == 0 {
            return Err(format!("brush {} produced no triangles", brush.id));
        }
        triangles += mesh.triangle_count();
    }
    let _ = name;
    Ok(LoadedScene {
        graph,
        brushes: brushes.len(),
        triangles,
    })
}

fn num(value: &Value) -> f32 {
    value.as_f64().unwrap_or(0.0) as f32
}

fn stable_id(name: &str, used: &mut BTreeSet<u32>) -> u32 {
    let mut hash: u32 = 2_166_136_261;
    for byte in name.bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    let mut id = (hash & 0x7fff_ffff).max(1);
    while !used.insert(id) {
        id = id.wrapping_add(1).max(1);
    }
    id
}
