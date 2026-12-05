//! Every editable component field, with its unit and valid range. The details panel, the
//! `set` command and agent tools all validate against this one table.

use crate::math::{euler_deg_from_quat, quat_from_euler_deg};
use crate::tx::Tx;
use aether_core::world_doc::{
    AudioSourceRef, CameraDef, DecalDef, EntityId, LightDef, MaterialGraphDef, MaterialId, MeshRef,
    NavAgentRef, NetworkReplicationComponent, PhysicsComponentRef, ScriptComponentRef,
    SkeletonPoseRef, UnifiedEntity, UnifiedScene, WaterVolumeDef, WeatherState,
};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FieldKind {
    Float {
        min: f64,
        max: f64,
    },
    Int {
        min: i64,
        max: i64,
    },
    Bool,
    Text,
    OptionalText,
    Enum(&'static [&'static str]),
    /// Fixed-length array of numbers.
    Vector {
        len: usize,
        min: f64,
        max: f64,
    },
    OptionalVector {
        len: usize,
        min: f64,
        max: f64,
    },
    StringList,
    /// Structured value validated by decoding into the component type.
    Json,
    ReadOnly,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldSpec {
    pub path: &'static str,
    pub label: &'static str,
    /// SI unit, or `""` for dimensionless values. `"engine"` marks renderer-relative units that
    /// have no physical calibration yet.
    pub unit: &'static str,
    pub kind: FieldKind,
}

const BIG: f64 = 1.0e6;

macro_rules! f {
    ($p:literal, $l:literal, $u:literal, $k:expr) => {
        FieldSpec {
            path: $p,
            label: $l,
            unit: $u,
            kind: $k,
        }
    };
}
const fn num(min: f64, max: f64) -> FieldKind {
    FieldKind::Float { min, max }
}
const fn int(min: i64, max: i64) -> FieldKind {
    FieldKind::Int { min, max }
}
const fn vecn(len: usize, min: f64, max: f64) -> FieldKind {
    FieldKind::Vector { len, min, max }
}
use FieldKind::{Bool, Enum, Json, OptionalText, ReadOnly, StringList, Text};

const LIGHT_KINDS: &[&str] = &["Directional", "Point", "Spot", "Area"];
const BODY_TYPES: &[&str] = &["Static", "Dynamic", "Kinematic"];
const COLLIDERS: &[&str] = &["Box", "Sphere", "Capsule", "Mesh"];
const SHADERS: &[&str] = &[
    "StandardPbr",
    "SubsurfaceSkin",
    "SubsurfaceFoliage",
    "MarschnerHair",
    "ClothSheen",
    "Clearcoat",
    "Water",
];
const WEATHER_PRESETS: &[&str] = &[
    "Clear",
    "PartlyCloudy",
    "Overcast",
    "Fog",
    "Rain",
    "Thunderstorm",
    "Snow",
    "Blizzard",
];

/// Fields of an entity, grouped by the component prefix before the first `.`.
pub const ENTITY_FIELDS: &[FieldSpec] = &[
    f!("name", "Name", "", Text),
    f!("visible", "Visible", "", Bool),
    f!("tags", "Tags", "", StringList),
    f!("transform.translation", "Location", "m", vecn(3, -BIG, BIG)),
    f!(
        "transform.rotation_deg",
        "Rotation",
        "deg",
        vecn(3, -BIG, BIG)
    ),
    f!("transform.scale", "Scale", "x", vecn(3, 0.0001, 10000.0)),
    f!("mesh.asset_path", "Mesh", "", Text),
    f!("mesh.asset_id", "Mesh asset id", "", OptionalText),
    f!("mesh.submesh_index", "Submesh", "", int(0, 65535)),
    f!("mesh.lod_bias", "LOD bias", "", num(-8.0, 8.0)),
    f!("mesh.cast_shadows", "Casts shadows", "", Bool),
    f!("mesh.receive_shadows", "Receives shadows", "", Bool),
    f!("mesh.bounds_min", "Bounds min", "m", vecn(3, -BIG, BIG)),
    f!("mesh.bounds_max", "Bounds max", "m", vecn(3, -BIG, BIG)),
    f!("light.kind", "Light type", "", Enum(LIGHT_KINDS)),
    f!(
        "light.color",
        "Light colour",
        "linear RGB",
        vecn(3, 0.0, 100.0)
    ),
    f!("light.intensity", "Intensity", "engine", num(0.0, BIG)),
    f!(
        "light.radius",
        "Attenuation radius",
        "m",
        num(0.01, 100000.0)
    ),
    f!("light.inner_cone_deg", "Inner cone", "deg", num(0.0, 89.9)),
    f!("light.outer_cone_deg", "Outer cone", "deg", num(0.1, 90.0)),
    f!("light.cast_shadows", "Light shadows", "", Bool),
    f!(
        "light.temperature_kelvin",
        "Temperature",
        "K",
        num(1000.0, 40000.0)
    ),
    f!(
        "light.area_extent",
        "Area size",
        "m",
        vecn(2, 0.001, 1000.0)
    ),
    f!("camera.fov_deg", "Vertical FOV", "deg", num(1.0, 170.0)),
    f!("camera.znear", "Near plane", "m", num(0.001, 1000.0)),
    f!("camera.zfar", "Far plane", "m", num(0.01, 1.0e7)),
    f!("camera.aperture", "Aperture", "f-number", num(0.0, 64.0)),
    f!(
        "camera.focus_distance",
        "Focus distance",
        "m",
        num(0.01, BIG)
    ),
    f!("camera.exposure", "Exposure", "x", num(0.0, 64.0)),
    f!("camera.is_primary", "Primary", "", Bool),
    f!("skeleton_pose.skeleton_asset", "Skeleton", "", Text),
    f!(
        "skeleton_pose.asset_id",
        "Skeleton asset id",
        "",
        OptionalText
    ),
    f!("skeleton_pose.active_clip", "Clip", "", OptionalText),
    f!("skeleton_pose.clip_time", "Clip time", "s", num(0.0, BIG)),
    f!("skeleton_pose.bone_matrices", "Bone palette", "", ReadOnly),
    f!("skeleton_pose.morph_weights", "Morph weights", "", ReadOnly),
    f!("decal.radius", "Decal radius", "m", num(0.001, 10000.0)),
    f!("decal.normal", "Decal normal", "", vecn(3, -1.0, 1.0)),
    f!("decal.opacity", "Opacity", "", num(0.0, 1.0)),
    f!(
        "decal.color",
        "Decal colour",
        "linear RGB",
        vecn(3, 0.0, 1.0)
    ),
    f!("decal.emissive", "Emissive", "engine", num(0.0, 1000.0)),
    f!("decal.texture_path", "Texture", "", OptionalText),
    f!("decal.asset_id", "Texture asset id", "", OptionalText),
    f!(
        "water_volume.half_extents",
        "Half size",
        "m",
        vecn(3, 0.001, BIG)
    ),
    f!(
        "water_volume.wave_scale",
        "Wave scale",
        "x",
        num(0.0, 100.0)
    ),
    f!(
        "water_volume.wave_speed",
        "Wave speed",
        "x",
        num(0.0, 100.0)
    ),
    f!(
        "water_volume.absorption",
        "Absorption",
        "1/m",
        num(0.0, 100.0)
    ),
    f!("water_volume.ior", "Refraction index", "", num(1.0, 3.0)),
    f!(
        "water_volume.caustic_strength",
        "Caustics",
        "",
        num(0.0, 100.0)
    ),
    f!(
        "water_volume.fluid_density",
        "Density",
        "kg/m3",
        num(0.0, 30000.0)
    ),
    f!("prefab_instance.prefab_name", "Prefab", "", ReadOnly),
    f!("prefab_instance.instance_index", "Instance", "", ReadOnly),
    f!("prefab_instance.overrides", "Overrides", "", ReadOnly),
    f!("physics.body_type", "Body type", "", Enum(BODY_TYPES)),
    f!("physics.collider_shape", "Collider", "", Enum(COLLIDERS)),
    f!(
        "physics.half_extents",
        "Collider half size",
        "m",
        vecn(3, 0.001, 100000.0)
    ),
    f!(
        "physics.radius",
        "Collider radius",
        "m",
        num(0.001, 100000.0)
    ),
    f!("physics.mass", "Mass", "kg", num(0.0, 1.0e9)),
    f!("physics.restitution", "Restitution", "", num(0.0, 1.0)),
    f!("physics.friction", "Friction", "", num(0.0, 10.0)),
    f!("physics.is_trigger", "Trigger", "", Bool),
    f!("nav.radius", "Agent radius", "m", num(0.01, 100.0)),
    f!("nav.height", "Agent height", "m", num(0.01, 100.0)),
    f!("nav.max_speed", "Max speed", "m/s", num(0.0, 1000.0)),
    f!("nav.carves_navmesh", "Carves navmesh", "", Bool),
    f!(
        "nav.target",
        "Target",
        "m",
        FieldKind::OptionalVector {
            len: 3,
            min: -BIG,
            max: BIG
        }
    ),
    f!("audio.clip_or_preset", "Clip", "", Text),
    f!("audio.volume", "Volume", "gain", num(0.0, 16.0)),
    f!("audio.pitch", "Pitch", "x", num(0.01, 16.0)),
    f!("audio.min_dist", "Full volume within", "m", num(0.0, BIG)),
    f!("audio.max_dist", "Silent beyond", "m", num(0.0, BIG)),
    f!("audio.looping", "Loops", "", Bool),
    f!("audio.spatialized", "Spatialised", "", Bool),
    f!("script.script_id", "Script", "", Text),
    f!("script.source_path", "Source", "", OptionalText),
    f!("script.asset_id", "Script asset id", "", OptionalText),
    f!("script.enabled", "Enabled", "", Bool),
    f!("script.vars", "Variables", "", Json),
    f!("network.replicated", "Replicated", "", Bool),
    f!(
        "network.owner_peer",
        "Owner peer",
        "",
        int(0, u32::MAX as i64)
    ),
    f!("network.sync_transform", "Sync transform", "", Bool),
    f!("network.sync_rate_hz", "Send rate", "Hz", int(1, 240)),
    f!(
        "network.interpolation_ms",
        "Interpolation",
        "ms",
        num(0.0, 2000.0)
    ),
    f!("jiggle.enabled", "Jiggle enabled", "", Bool),
    f!("jiggle.time_scale", "Jiggle time scale", "x", num(0.0, 16.0)),
    f!("jiggle.wind_scale", "Jiggle wind scale", "x", num(0.0, 16.0)),
    f!("jiggle.asset", "Jiggle asset", "", OptionalText),
    f!("jiggle.document", "Jiggle document", "", ReadOnly),
];

pub const MATERIAL_FIELDS: &[FieldSpec] = &[
    f!("id", "Id", "", ReadOnly),
    f!("name", "Material name", "", Text),
    f!("preset", "Preset", "", Text),
    f!("shader_model", "Shading model", "", Enum(SHADERS)),
    f!(
        "base_color",
        "Base colour",
        "linear RGBA",
        vecn(4, 0.0, 1.0)
    ),
    f!("metallic", "Metallic", "", num(0.0, 1.0)),
    f!("roughness", "Roughness", "", num(0.0, 1.0)),
    f!("emissive", "Emissive", "engine", vecn(3, 0.0, 1000.0)),
    f!("ior", "Refraction index", "", num(1.0, 3.0)),
    f!(
        "sss_color",
        "Subsurface colour",
        "linear RGB",
        vecn(3, 0.0, 1.0)
    ),
    f!("sss_strength", "Subsurface", "", num(0.0, 1.0)),
    f!("sss_wrap", "Subsurface wrap", "", num(0.0, 1.0)),
    f!("clearcoat", "Clear coat", "", num(0.0, 1.0)),
    f!("clearcoat_roughness", "Coat roughness", "", num(0.0, 1.0)),
    f!("hair_strength", "Hair strength", "", num(0.0, 1.0)),
    f!(
        "hair_primary_shift",
        "Hair primary shift",
        "",
        num(-1.0, 1.0)
    ),
    f!(
        "hair_secondary_shift",
        "Hair secondary shift",
        "",
        num(-1.0, 1.0)
    ),
    f!("hair_scatter", "Hair scatter", "", num(0.0, 1.0)),
    f!("sheen_strength", "Sheen", "", num(0.0, 1.0)),
    f!("water_strength", "Water", "", num(0.0, 1.0)),
    f!("water_wave_scale", "Wave scale", "x", num(0.0, 100.0)),
    f!("water_wave_speed", "Wave speed", "x", num(0.0, 100.0)),
    f!(
        "water_absorption",
        "Water absorption",
        "1/m",
        num(0.0, 100.0)
    ),
    f!("detail_bump", "Normal strength", "x", num(0.0, 8.0)),
    f!("alpha_cutoff", "Alpha cutoff", "", num(0.0, 1.0)),
    f!("double_sided", "Two sided", "", Bool),
    f!("alpha_blend", "Alpha blend", "", Bool),
    f!("textures", "Textures", "", Json),
    f!("texture_asset_ids", "Texture asset ids", "", Json),
    f!("graph_nodes", "Graph nodes", "", Json),
    f!("graph_edges", "Graph edges", "", Json),
];

pub const WEATHER_FIELDS: &[FieldSpec] = &[
    f!("preset", "Preset", "", Enum(WEATHER_PRESETS)),
    f!("time_of_day_hour", "Time of day", "h", num(0.0, 24.0)),
    f!("latitude_deg", "Latitude", "deg", num(-90.0, 90.0)),
    f!("day_of_year", "Day of year", "day", int(1, 366)),
    f!("cloud_coverage", "Cloud coverage", "", num(0.0, 1.0)),
    f!("cloud_density", "Cloud density", "", num(0.0, 1.0)),
    f!("fog_density", "Fog density", "1/m", num(0.0, 10.0)),
    f!(
        "fog_height_falloff",
        "Fog height falloff",
        "1/m",
        num(0.0, 10.0)
    ),
    f!("fog_color", "Fog colour", "linear RGB", vecn(3, 0.0, 10.0)),
    f!("rain_intensity", "Rain", "", num(0.0, 1.0)),
    f!("snow_intensity", "Snow", "", num(0.0, 1.0)),
    f!(
        "wind_direction_xz",
        "Wind direction",
        "",
        vecn(2, -1.0, 1.0)
    ),
    f!("wind_speed", "Wind speed", "m/s", num(0.0, 150.0)),
    f!("gust_strength", "Gusts", "", num(0.0, 10.0)),
    f!("surface_wetness", "Wetness", "", num(0.0, 1.0)),
    f!("puddle_level", "Puddles", "", num(0.0, 1.0)),
    f!("snow_coverage", "Snow cover", "", num(0.0, 1.0)),
    f!("temperature_c", "Temperature", "degC", num(-90.0, 60.0)),
    f!("humidity", "Humidity", "", num(0.0, 1.0)),
];

pub const COMPONENTS: &[&str] = &[
    "mesh",
    "light",
    "camera",
    "skeleton_pose",
    "decal",
    "water_volume",
    "physics",
    "nav",
    "audio",
    "script",
    "network",
    "jiggle",
];

pub fn field_specs() -> &'static [FieldSpec] {
    ENTITY_FIELDS
}

pub fn find_spec(table: &'static [FieldSpec], path: &str) -> Result<&'static FieldSpec, String> {
    table
        .iter()
        .find(|s| s.path == path)
        .ok_or_else(|| format!("unknown field '{path}'"))
}

fn number(v: &Value, spec: &FieldSpec, min: f64, max: f64) -> Result<f64, String> {
    let n = v
        .as_f64()
        .ok_or_else(|| format!("{}: expected a number, got {v}", spec.path))?;
    if !n.is_finite() || n < min || n > max {
        let unit = if spec.unit.is_empty() {
            String::new()
        } else {
            format!(" {}", spec.unit)
        };
        return Err(format!(
            "{}: {n} is outside the valid range {min} to {max}{unit}",
            spec.path
        ));
    }
    Ok(n)
}

/// Check `v` against the field's type and range.
pub fn validate(spec: &FieldSpec, v: &Value) -> Result<(), String> {
    match spec.kind {
        FieldKind::Float { min, max } => {
            number(v, spec, min, max)?;
        }
        FieldKind::Int { min, max } => {
            let n = v
                .as_i64()
                .ok_or_else(|| format!("{}: expected a whole number, got {v}", spec.path))?;
            if n < min || n > max {
                return Err(format!("{}: {n} is outside {min} to {max}", spec.path));
            }
        }
        FieldKind::Bool => {
            if !v.is_boolean() {
                return Err(format!("{}: expected true or false, got {v}", spec.path));
            }
        }
        FieldKind::Text => {
            if v.as_str().is_none_or(str::is_empty) {
                return Err(format!("{}: expected non-empty text, got {v}", spec.path));
            }
        }
        FieldKind::OptionalText => {
            if !(v.is_null() || v.is_string()) {
                return Err(format!("{}: expected text or null, got {v}", spec.path));
            }
        }
        FieldKind::Enum(options) => {
            if !v.as_str().is_some_and(|s| options.contains(&s)) {
                return Err(format!(
                    "{}: expected one of {}, got {v}",
                    spec.path,
                    options.join(", ")
                ));
            }
        }
        FieldKind::Vector { len, min, max } | FieldKind::OptionalVector { len, min, max } => {
            if v.is_null() && matches!(spec.kind, FieldKind::OptionalVector { .. }) {
                return Ok(());
            }
            let a = v
                .as_array()
                .filter(|a| a.len() == len)
                .ok_or_else(|| format!("{}: expected {len} numbers, got {v}", spec.path))?;
            for item in a {
                number(item, spec, min, max)?;
            }
        }
        FieldKind::StringList => {
            if !v
                .as_array()
                .is_some_and(|a| a.iter().all(|s| s.as_str().is_some_and(|s| !s.is_empty())))
            {
                return Err(format!(
                    "{}: expected a list of non-empty strings",
                    spec.path
                ));
            }
        }
        FieldKind::Json => {}
        FieldKind::ReadOnly => return Err(format!("{} is read-only", spec.path)),
    }
    Ok(())
}

fn patch<T: Serialize + DeserializeOwned>(
    target: &mut T,
    key: &str,
    v: &Value,
) -> Result<(), String> {
    let mut json = serde_json::to_value(&*target).map_err(|e| e.to_string())?;
    json.as_object_mut()
        .ok_or_else(|| "component is not an object".to_string())?
        .insert(key.to_string(), v.clone());
    *target = serde_json::from_value(json).map_err(|e| format!("{key}: {e}"))?;
    Ok(())
}

fn component_value(e: &UnifiedEntity, component: &str) -> Value {
    let v = match component {
        "mesh" => serde_json::to_value(&e.mesh),
        "light" => serde_json::to_value(e.light),
        "camera" => serde_json::to_value(e.camera),
        "skeleton_pose" => serde_json::to_value(&e.skeleton_pose),
        "decal" => serde_json::to_value(&e.decal),
        "water_volume" => serde_json::to_value(e.water_volume),
        "prefab_instance" => serde_json::to_value(&e.prefab_instance),
        "physics" => serde_json::to_value(&e.physics),
        "nav" => serde_json::to_value(&e.nav),
        "audio" => serde_json::to_value(&e.audio),
        "script" => serde_json::to_value(&e.script),
        "network" => serde_json::to_value(&e.network),
        "jiggle" => serde_json::to_value(&e.jiggle),
        _ => Ok(Value::Null),
    };
    v.unwrap_or(Value::Null)
}

/// Current value of an entity field, or an error naming the missing component.
pub fn get(scene: &UnifiedScene, id: EntityId, path: &str) -> Result<Value, String> {
    let e = scene
        .get(id)
        .ok_or_else(|| format!("entity {} does not exist", id.0))?;
    if let Some(field) = path.strip_prefix("material.") {
        let mid = e
            .material
            .ok_or_else(|| format!("entity {} has no material", id.0))?;
        return get_material(scene, mid, field);
    }
    if crate::jiggle_fields::handles(path) {
        return crate::jiggle_fields::get(e, path);
    }
    find_spec(ENTITY_FIELDS, path)?;
    Ok(match path {
        "name" => json!(e.name),
        "visible" => json!(e.visible),
        "tags" => json!(e.tags),
        "transform.translation" => json!(e.transform.translation),
        "transform.rotation_deg" => json!(euler_deg_from_quat(e.transform.rotation)),
        "transform.scale" => json!(e.transform.scale),
        _ => {
            let (component, key) = path.split_once('.').unwrap_or((path, ""));
            let c = component_value(e, component);
            if c.is_null() {
                return Err(format!("entity {} has no {component} component", id.0));
            }
            c.get(key).cloned().unwrap_or(Value::Null)
        }
    })
}

pub fn get_material(scene: &UnifiedScene, id: MaterialId, field: &str) -> Result<Value, String> {
    find_spec(MATERIAL_FIELDS, field)?;
    let m = scene
        .materials
        .get(&id)
        .ok_or_else(|| format!("material {} does not exist", id.0))?;
    let v = serde_json::to_value(m).map_err(|e| e.to_string())?;
    Ok(v.get(field).cloned().unwrap_or_else(|| json!({})))
}

pub fn set_material(
    tx: &mut Tx<'_>,
    id: MaterialId,
    field: &str,
    value: &Value,
) -> Result<(), String> {
    let spec = find_spec(MATERIAL_FIELDS, field)?;
    validate(spec, value)?;
    let m: &mut MaterialGraphDef = tx.material(id)?;
    patch(m, field, value)
}

macro_rules! patch_component {
    ($e:expr, $slot:ident, $key:expr, $value:expr, $name:expr) => {{
        let c = $e
            .$slot
            .as_mut()
            .ok_or_else(|| format!("entity has no {} component", $name))?;
        patch(c, $key, $value)?;
    }};
}

fn cross_check(e: &UnifiedEntity) -> Result<(), String> {
    if let Some(l) = &e.light {
        if l.inner_cone_deg > l.outer_cone_deg {
            return Err("light.inner_cone_deg must not exceed light.outer_cone_deg".into());
        }
    }
    if let Some(c) = &e.camera {
        if c.znear >= c.zfar {
            return Err("camera.znear must be less than camera.zfar".into());
        }
    }
    if let Some(a) = &e.audio {
        if a.min_dist > a.max_dist {
            return Err("audio.min_dist must not exceed audio.max_dist".into());
        }
    }
    if let Some(m) = &e.mesh {
        if (0..3).any(|i| m.bounds_min[i] > m.bounds_max[i]) {
            return Err("mesh.bounds_min must not exceed mesh.bounds_max".into());
        }
    }
    Ok(())
}

/// Validate and write one field. `material.*` edits the entity's material asset (shared by every
/// entity that uses it), creating one if the entity has none.
pub fn set(tx: &mut Tx<'_>, id: EntityId, path: &str, value: &Value) -> Result<(), String> {
    if let Some(field) = path.strip_prefix("material.") {
        let current = tx
            .scene()
            .get(id)
            .ok_or_else(|| format!("entity {} does not exist", id.0))?
            .material
            .filter(|m| tx.scene().materials.contains_key(m));
        let mid = match current {
            Some(m) => m,
            None => {
                let name = format!("{}_Mat", tx.scene().entities[&id].name);
                let m = tx.add_material(MaterialGraphDef {
                    name: name.clone(),
                    preset: name,
                    ..Default::default()
                });
                tx.entity(id)?.material = Some(m);
                m
            }
        };
        return set_material(tx, mid, field, value);
    }
    if crate::jiggle_fields::handles(path) {
        let spec = crate::jiggle_fields::spec(path).ok_or_else(|| format!("unknown field '{path}'"))?;
        validate(spec, value)?;
        return crate::jiggle_fields::set(tx.entity(id)?, path, value);
    }
    let spec = find_spec(ENTITY_FIELDS, path)?;
    validate(spec, value)?;
    let e = tx.entity(id)?;
    match path {
        "name" => e.name = value.as_str().unwrap_or_default().to_string(),
        "visible" => e.visible = value.as_bool().unwrap_or(true),
        "tags" => {
            e.tags = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        }
        "transform.translation" => {
            e.transform.translation =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        }
        "transform.rotation_deg" => {
            let d: [f32; 3] = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            e.transform.rotation = quat_from_euler_deg(d).to_array();
        }
        "transform.scale" => {
            e.transform.scale = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        }
        _ => {
            let (component, key) = path.split_once('.').unwrap_or((path, ""));
            match component {
                "mesh" => patch_component!(e, mesh, key, value, component),
                "light" => patch_component!(e, light, key, value, component),
                "camera" => patch_component!(e, camera, key, value, component),
                "skeleton_pose" => patch_component!(e, skeleton_pose, key, value, component),
                "decal" => patch_component!(e, decal, key, value, component),
                "water_volume" => patch_component!(e, water_volume, key, value, component),
                "physics" => patch_component!(e, physics, key, value, component),
                "nav" => patch_component!(e, nav, key, value, component),
                "audio" => patch_component!(e, audio, key, value, component),
                "script" => patch_component!(e, script, key, value, component),
                "network" => patch_component!(e, network, key, value, component),
                "jiggle" => patch_component!(e, jiggle, key, value, component),
                _ => return Err(format!("unknown component '{component}'")),
            }
        }
    }
    cross_check(e)
}

pub fn set_weather(tx: &mut Tx<'_>, field: &str, value: &Value) -> Result<(), String> {
    let spec = find_spec(WEATHER_FIELDS, field)?;
    validate(spec, value)?;
    let mut w: WeatherState = tx.scene().weather.clone();
    patch(&mut w, field, value)?;
    tx.scene_meta(|s| s.weather = w);
    Ok(())
}

pub fn has_component(e: &UnifiedEntity, component: &str) -> bool {
    !component_value(e, component).is_null()
}

pub fn add_component(tx: &mut Tx<'_>, id: EntityId, component: &str) -> Result<(), String> {
    if !COMPONENTS.contains(&component) {
        return Err(format!(
            "unknown component '{component}'; expected one of {}",
            COMPONENTS.join(", ")
        ));
    }
    let e = tx.entity(id)?;
    if has_component(e, component) {
        return Err(format!(
            "entity {} already has a {component} component",
            id.0
        ));
    }
    match component {
        "mesh" => e.mesh = Some(MeshRef::default()),
        "light" => e.light = Some(LightDef::default()),
        "camera" => e.camera = Some(CameraDef::default()),
        "skeleton_pose" => e.skeleton_pose = Some(SkeletonPoseRef::default()),
        "decal" => e.decal = Some(DecalDef::default()),
        "water_volume" => e.water_volume = Some(WaterVolumeDef::default()),
        "physics" => e.physics = Some(PhysicsComponentRef::default()),
        "nav" => e.nav = Some(NavAgentRef::default()),
        "audio" => e.audio = Some(AudioSourceRef::default()),
        "script" => {
            e.script = Some(ScriptComponentRef {
                script_id: "script".into(),
                ..Default::default()
            })
        }
        "jiggle" => e.jiggle = Some(crate::jiggle_fields::new_component()),
        _ => e.network = Some(NetworkReplicationComponent::default()),
    }
    Ok(())
}

pub fn remove_component(tx: &mut Tx<'_>, id: EntityId, component: &str) -> Result<(), String> {
    let e = tx.entity(id)?;
    if !COMPONENTS.contains(&component) || !has_component(e, component) {
        return Err(format!("entity {} has no {component} component", id.0));
    }
    match component {
        "mesh" => e.mesh = None,
        "light" => e.light = None,
        "camera" => e.camera = None,
        "skeleton_pose" => e.skeleton_pose = None,
        "decal" => e.decal = None,
        "water_volume" => e.water_volume = None,
        "physics" => e.physics = None,
        "nav" => e.nav = None,
        "audio" => e.audio = None,
        "script" => e.script = None,
        "jiggle" => e.jiggle = None,
        _ => e.network = None,
    }
    Ok(())
}

/// The fields a details panel shows for this entity: entity fields for present components,
/// followed by `material.*` fields.
pub fn describe(scene: &UnifiedScene, id: EntityId) -> Vec<(String, &'static FieldSpec, Value)> {
    let Some(e) = scene.get(id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for spec in ENTITY_FIELDS {
        if let Ok(v) = get(scene, id, spec.path) {
            out.push((spec.path.to_string(), spec, v));
        }
    }
    crate::jiggle_fields::describe_into(e, &mut out);
    if let Some(mid) = e.material {
        for spec in MATERIAL_FIELDS {
            if let Ok(v) = get_material(scene, mid, spec.path) {
                out.push((format!("material.{}", spec.path), spec, v));
            }
        }
    }
    out
}
