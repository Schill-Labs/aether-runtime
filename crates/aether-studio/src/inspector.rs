use aether_core::world_doc::{EntityId, LightDef, MaterialGraphDef, Transform};
use aether_host::HostCore;
use glam::{EulerRot, Quat};
use serde_json::{json, Value};

/// Component edits by entity, for scripted callers. Each call is one batch of editor commands,
/// so it is validated and undone like any other edit.
#[derive(Clone, Debug, Default)]
pub struct InspectorState;

impl InspectorState {
    pub fn new() -> Self {
        Self
    }

    pub fn set_entity_translation(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        translation: [f32; 3],
    ) -> Result<(), String> {
        let commands = vec![set(id, "transform.translation", json!(translation))];
        batch(host, "inspector_translate", commands)
    }

    pub fn set_entity_euler_deg(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        euler_deg: [f32; 3],
    ) -> Result<(), String> {
        let commands = vec![set(id, "transform.rotation_deg", json!(euler_deg))];
        batch(host, "inspector_rotate", commands)
    }

    pub fn set_entity_scale(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        scale: [f32; 3],
    ) -> Result<(), String> {
        let commands = vec![set(
            id,
            "transform.scale",
            json!(scale.map(|v| v.max(0.01))),
        )];
        batch(host, "inspector_scale", commands)
    }

    pub fn set_entity_transform(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        transform: Transform,
    ) -> Result<(), String> {
        let commands = vec![
            set(id, "transform.translation", json!(transform.translation)),
            set(
                id,
                "transform.rotation_deg",
                json!(quat_to_euler_deg(transform.rotation)),
            ),
            set(id, "transform.scale", json!(transform.scale)),
        ];
        batch(host, "inspector_transform", commands)
    }

    pub fn edit_entity_material(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        mut edit: impl FnMut(&mut MaterialGraphDef),
    ) -> Result<(), String> {
        let commands = material_commands(host, id, &mut edit)?;
        batch(host, "inspector_material", commands)
    }

    pub fn edit_entity_light(
        &mut self,
        host: &mut HostCore,
        id: EntityId,
        mut edit: impl FnMut(&mut LightDef),
    ) -> Result<(), String> {
        let current = host
            .unified()
            .scene
            .get(id)
            .ok_or_else(|| format!("entity {} not found", id.0))?
            .light;
        let before = current.unwrap_or_default();
        let mut after = before;
        edit(&mut after);
        let mut changed = changed_fields(&before, &after, current.is_none())?;
        // The cone angles are checked against each other, so widen before narrowing.
        if after.outer_cone_deg >= before.outer_cone_deg {
            changed.sort_by_key(|(key, _)| key != "outer_cone_deg");
        } else {
            changed.sort_by_key(|(key, _)| key != "inner_cone_deg");
        }
        let mut commands = Vec::new();
        if current.is_none() {
            commands.push(json!({
                "name": "add_component",
                "args": {"ids": [id.0], "component": "light"},
            }));
        }
        commands.extend(
            changed
                .into_iter()
                .map(|(key, value)| set(id, &format!("light.{key}"), value)),
        );
        batch(host, "inspector_light", commands)
    }

    /// Apply a single atomic batch transform delta across multiple selected entities.
    pub fn apply_batch_translation_delta(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        delta: [f32; 3],
    ) -> Result<usize, String> {
        let found = existing(host, ids);
        if found.is_empty() {
            return Ok(0);
        }
        let raw: Vec<u64> = found.iter().map(|id| id.0).collect();
        let commands = vec![json!({"name": "translate", "args": {"ids": raw, "delta": delta}})];
        batch(host, "inspector_batch_translate", commands)?;
        Ok(found.len())
    }

    /// Apply a single atomic batch material update across multiple selected entities.
    pub fn apply_batch_material_with(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        mut edit: impl FnMut(&mut MaterialGraphDef),
    ) -> Result<usize, String> {
        let found = existing(host, ids);
        if found.is_empty() {
            return Ok(0);
        }
        let mut commands = Vec::new();
        for &id in &found {
            commands.extend(material_commands(host, id, &mut edit)?);
        }
        batch(host, "inspector_batch_material", commands)?;
        Ok(found.len())
    }

    /// Apply a single atomic batch material update across multiple selected entities.
    pub fn apply_batch_material_edit(
        &mut self,
        host: &mut HostCore,
        ids: &[EntityId],
        base_color: [f32; 4],
        metallic: f32,
        roughness: f32,
    ) -> Result<usize, String> {
        let m_clamped = metallic.clamp(0.0, 1.0);
        let r_clamped = roughness.clamp(0.02, 1.0);
        self.apply_batch_material_with(host, ids, |mat| {
            mat.base_color = base_color;
            mat.metallic = m_clamped;
            mat.roughness = r_clamped;
        })
    }
}

fn set(id: EntityId, field: &str, value: Value) -> Value {
    json!({"name": "set", "args": {"ids": [id.0], "field": field, "value": value}})
}

fn batch(host: &mut HostCore, label: &str, commands: Vec<Value>) -> Result<(), String> {
    host.user_editor_command("batch", json!({"label": label, "commands": commands}))
        .map(|_| ())
}

fn existing(host: &HostCore, ids: &[EntityId]) -> Vec<EntityId> {
    let scene = &host.unified().scene;
    ids.iter()
        .copied()
        .filter(|&id| scene.get(id).is_some())
        .collect()
}

/// The serialised fields of `after` that differ from `before`, or all of them.
fn changed_fields<T: serde::Serialize>(
    before: &T,
    after: &T,
    all: bool,
) -> Result<Vec<(String, Value)>, String> {
    let before = serde_json::to_value(before).map_err(|e| e.to_string())?;
    let after = serde_json::to_value(after).map_err(|e| e.to_string())?;
    let Value::Object(after) = after else {
        return Err("component is not a record".to_string());
    };
    Ok(after
        .into_iter()
        .filter(|(key, value)| (all && !value.is_null()) || before.get(key) != Some(value))
        .collect())
}

/// Commands that turn the material of `id` (created if it has none) into the edited one.
fn material_commands(
    host: &HostCore,
    id: EntityId,
    edit: &mut impl FnMut(&mut MaterialGraphDef),
) -> Result<Vec<Value>, String> {
    let scene = &host.unified().scene;
    let entity = scene
        .get(id)
        .ok_or_else(|| format!("entity {} not found", id.0))?;
    let current = entity.material.and_then(|m| scene.materials.get(&m));
    let before = current.cloned().unwrap_or_else(|| {
        let name = format!("{}_Mat", entity.name);
        MaterialGraphDef {
            name: name.clone(),
            preset: name,
            ..Default::default()
        }
    });
    let mut after = before.clone();
    edit(&mut after);
    let mut changed = changed_fields(&before, &after, false)?;
    if current.is_none() && changed.is_empty() {
        changed.push(("roughness".to_string(), json!(before.roughness)));
    }
    Ok(changed
        .into_iter()
        .map(|(key, value)| set(id, &format!("material.{key}"), value))
        .collect())
}

pub fn quat_to_euler_deg(q_xyzw: [f32; 4]) -> [f32; 3] {
    let raw = Quat::from_array(q_xyzw);
    let q = if raw.is_finite() && raw.length_squared() > 1e-12 {
        raw.normalize()
    } else {
        Quat::IDENTITY
    };
    let (ry, rx, rz) = q.to_euler(EulerRot::YXZ);
    [rx.to_degrees(), ry.to_degrees(), rz.to_degrees()]
}

pub fn euler_deg_to_quat(deg: [f32; 3]) -> [f32; 4] {
    if !deg[0].is_finite() || !deg[1].is_finite() || !deg[2].is_finite() {
        return Quat::IDENTITY.to_array();
    }
    let q = Quat::from_euler(
        EulerRot::YXZ,
        deg[1].to_radians(),
        deg[0].to_radians(),
        deg[2].to_radians(),
    );
    if q.is_finite() && q.length_squared() > 1e-12 {
        q.normalize().to_array()
    } else {
        Quat::IDENTITY.to_array()
    }
}
