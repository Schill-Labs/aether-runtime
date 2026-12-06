//! Agent tools for jiggle physics: the `aether.jiggle.v1` authoring schema, validation against a
//! character's skeleton, the scene component an entity carries, and a headless settle simulation.
//!
//! Reads (`jiggle_schema`, `jiggle_validate`, `jiggle_get`, `jiggle_presets`, `jiggle_simulate`)
//! take the scene by shared reference. Writes (`jiggle_set`, `jiggle_remove`) take it mutably and
//! change nothing when they fail; the host wraps them in one undo step.

use aether_core::jiggle::{
    authoring_schema_json, JiggleBoneParams, JiggleCollider, JiggleConfig, JigglePreset, JiggleReport,
    EDITOR_PARAMS,
};
use aether_core::jiggle_runtime::{
    simulate_headless, skeleton_of_entity, skeleton_parents, validate_for_skeleton, HeadlessScript,
    JiggleComponent, JiggleRig,
};
use aether_core::animation::{Joint, Skeleton};
use aether_core::world_doc::{EntityId, UnifiedEntity, UnifiedScene};
use glam::{Mat4, Quat, Vec3};
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Component, Path};

/// Every tool name this module serves.
pub const TOOLS: &[&str] = &[
    "jiggle_schema",
    "jiggle_validate",
    "jiggle_set",
    "jiggle_get",
    "jiggle_remove",
    "jiggle_presets",
    "jiggle_simulate",
];

/// Tools that change the scene (the host wraps these in an undo step).
pub fn is_write(tool: &str) -> bool {
    matches!(tool, "jiggle_set" | "jiggle_remove")
}

const MAX_SIM_FRAMES: u32 = 6000;
const MAX_SCALE: f32 = 8.0;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleSchemaArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleValidateArgs {
    /// An `aether.jiggle.v1` JSON document to check. Omit to check the entity's own component.
    pub document: Option<String>,
    /// Entity whose skeleton the document is also checked against (bone count and parent order).
    pub entity: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleSetArgs {
    /// Entity that receives (or already has) the jiggle component.
    pub entity: u64,
    /// Inline `aether.jiggle.v1` JSON document (validated against the entity's skeleton).
    pub document: Option<String>,
    /// Project-relative document file instead of an inline document.
    pub asset: Option<String>,
    /// Turn the simulation on or off without losing the document.
    pub enabled: Option<bool>,
    /// Per-character simulation speed, 0..=8 (0 freezes the secondary motion).
    pub time_scale: Option<f32>,
    /// Multiplier on the weather wind the character feels, 0..=8.
    pub wind_scale: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleGetArgs {
    /// Entity whose jiggle component to read.
    pub entity: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleRemoveArgs {
    /// Entity whose jiggle component to remove.
    pub entity: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JigglePresetsArgs {}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JiggleSimulateArgs {
    /// Document to simulate. Omit to use the entity's component.
    pub document: Option<String>,
    /// Entity whose skeleton (and component, when no document is given) is used. Without it the
    /// document runs on a straight synthetic skeleton.
    pub entity: Option<u64>,
    /// Frames to run, 1..=6000 (default 240).
    pub frames: Option<u32>,
    /// Frames the character walks along +X before it stops (default 60).
    pub move_frames: Option<u32>,
    /// Walking speed in m/s (default 2).
    pub speed: Option<f32>,
    /// Wind in m/s replacing the document wind.
    pub wind: Option<[f32; 3]>,
    /// Frame time in seconds (default 1/60).
    pub dt: Option<f32>,
    /// Chain whose tip is measured (default 0).
    pub chain: Option<usize>,
}

fn parse<T: DeserializeOwned>(tool: &str, args: &Value) -> Result<T, String> {
    serde_json::from_value(args.clone()).map_err(|e| format!("{tool} args: {e}"))
}

fn report_json(report: &JiggleReport) -> Value {
    serde_json::to_value(report).unwrap_or(Value::Null)
}

fn report_error(what: &str, report: &JiggleReport) -> String {
    format!("{what}: {}", report_json(report))
}

fn entity_of(scene: &UnifiedScene, id: u64) -> Result<&UnifiedEntity, String> {
    if id == 0 {
        return Err("entity 0 not found".into());
    }
    scene
        .get(EntityId(id))
        .ok_or_else(|| format!("entity {id} not found"))
}

/// Skeleton of an entity when its animation preset names a built-in rig.
fn entity_skeleton(ent: &UnifiedEntity) -> Option<Skeleton> {
    skeleton_of_entity(ent)
}

/// Reads a project-relative document file (no `..`, no absolute paths, no drive letters).
fn load_asset(raw: &str) -> Option<String> {
    let path = Path::new(raw);
    let plain = !raw.trim().is_empty()
        && path.components().all(|c| match c {
            Component::Normal(part) => !part.to_string_lossy().contains(':'),
            Component::CurDir => true,
            _ => false,
        });
    if !plain {
        return None;
    }
    let root = crate::agent_eyes::project_root().ok()?;
    std::fs::read_to_string(root.join(path)).ok()
}

/// Validation of a component, against `skeleton` when the entity has a known one.
fn check_component(
    comp: &JiggleComponent,
    skeleton: Option<&Skeleton>,
) -> Result<JiggleConfig, JiggleReport> {
    match skeleton {
        Some(s) => comp.resolve_for_skeleton(s, &load_asset),
        None => comp.resolve(&load_asset),
    }
}

fn chain_summary(cfg: &JiggleConfig) -> Value {
    json!({
        "chains": cfg.chains.iter().map(|c| json!({
            "name": c.name,
            "bones": c.bones,
            "lod_distance": c.lod_distance,
            "stiffness": c.params.stiffness,
            "damping": c.params.damping,
        })).collect::<Vec<_>>(),
        "colliders": cfg.colliders.len(),
        "cross_links": cfg.cross_links.len(),
        "wind": cfg.wind,
    })
}

fn presets_json() -> Value {
    json!({
        "presets": JigglePreset::ALL.iter().map(|p| {
            let b = JiggleBoneParams::from_preset(*p);
            json!({
                "name": p.as_str(),
                "stiffness": b.stiffness,
                "damping": b.damping,
                "drag": b.drag,
                "inertia": b.inertia,
                "gravity_scale": b.gravity_scale,
                "angle_limit_deg": b.angle_limit_deg,
                "distance_slack": b.distance_slack,
            })
        }).collect::<Vec<_>>(),
        "editor_params": EDITOR_PARAMS.iter().map(|p| json!({
            "field": p.field, "min": p.min, "max": p.max, "default": p.default, "unit": p.unit,
        })).collect::<Vec<_>>(),
    })
}

/// A straight chain of joints (root at 1.5 m, 10 cm segments) big enough for every bone index in
/// `cfg`, for simulating a document with no entity behind it.
fn synthetic_skeleton(cfg: &JiggleConfig) -> Skeleton {
    let max_chain = cfg.chains.iter().flat_map(|c| c.bones.iter()).copied().max();
    let max_coll = cfg.colliders
        .iter()
        .map(|c| match *c {
            JiggleCollider::Sphere { bone, .. }
            | JiggleCollider::Capsule { bone, .. }
            | JiggleCollider::Plane { bone, .. } => bone,
        })
        .max();
    let n = max_chain.into_iter().chain(max_coll).max().map_or(1, |m| m + 1);
    let joints: Vec<Joint> = (0..n)
        .map(|i| Joint {
            name: format!("joint_{i}"),
            parent: if i == 0 { None } else { Some(i - 1) },
            rest_translation: if i == 0 {
                Vec3::new(0.0, 1.5, 0.0)
            } else {
                Vec3::new(0.0, -0.1, 0.0)
            },
            rest_rotation: Quat::IDENTITY,
            rest_scale: Vec3::ONE,
        })
        .collect();
    let mut s = Skeleton {
        joints,
        inverse_bind_matrices: Vec::new(),
    };
    let w = s.compute_world_matrices(&s.rest_poses());
    s.inverse_bind_matrices = w.iter().map(Mat4::inverse).collect();
    s
}

/// Run a read-only tool.
pub fn call_read(tool: &str, args: &Value, scene: &UnifiedScene) -> Result<Value, String> {
    match tool {
        "jiggle_schema" => {
            let _: JiggleSchemaArgs = parse(tool, args)?;
            let schema: Value = serde_json::from_str(&authoring_schema_json())
                .map_err(|e| format!("schema: {e}"))?;
            Ok(json!({ "schema_id": "aether.jiggle.v1", "schema": schema }))
        }
        "jiggle_presets" => {
            let _: JigglePresetsArgs = parse(tool, args)?;
            Ok(presets_json())
        }
        "jiggle_validate" => validate(args, scene),
        "jiggle_get" => get(args, scene),
        "jiggle_simulate" => simulate(args, scene),
        other => Err(format!("unknown jiggle tool '{other}'")),
    }
}

/// Run a tool that changes the scene. The scene is untouched on `Err`.
pub fn call_write(tool: &str, args: &Value, scene: &mut UnifiedScene) -> Result<Value, String> {
    match tool {
        "jiggle_set" => set(args, scene),
        "jiggle_remove" => remove(args, scene),
        other => Err(format!("unknown jiggle tool '{other}'")),
    }
}

fn validate(args: &Value, scene: &UnifiedScene) -> Result<Value, String> {
    let a: JiggleValidateArgs = parse("jiggle_validate", args)?;
    let ent = match a.entity {
        Some(id) => Some(entity_of(scene, id)?),
        None => None,
    };
    let skeleton = ent.and_then(entity_skeleton);
    let comp = match (&a.document, ent) {
        (Some(doc), _) => JiggleComponent {
            document: Some(doc.clone()),
            ..JiggleComponent::default()
        },
        (None, Some(e)) => e
            .jiggle
            .clone()
            .ok_or_else(|| format!("entity {} has no jiggle component", e.id.0))?,
        (None, None) => return Err("jiggle_validate needs `document`, `entity` or both".into()),
    };
    Ok(match check_component(&comp, skeleton.as_ref()) {
        Ok(cfg) => json!({
            "ok": true,
            "checked_against_skeleton": skeleton.is_some(),
            "summary": chain_summary(&cfg),
            "diagnostics": [],
        }),
        Err(report) => json!({
            "ok": false,
            "checked_against_skeleton": skeleton.is_some(),
            "diagnostics": report_json(&report)["diagnostics"].clone(),
        }),
    })
}

fn get(args: &Value, scene: &UnifiedScene) -> Result<Value, String> {
    let a: JiggleGetArgs = parse("jiggle_get", args)?;
    let ent = entity_of(scene, a.entity)?;
    let Some(comp) = &ent.jiggle else {
        return Ok(json!({ "entity": a.entity, "has_jiggle": false }));
    };
    let skeleton = entity_skeleton(ent);
    let (valid, summary, diagnostics) = match check_component(comp, skeleton.as_ref()) {
        Ok(cfg) => (true, chain_summary(&cfg), Value::Array(Vec::new())),
        Err(r) => (false, Value::Null, report_json(&r)["diagnostics"].clone()),
    };
    let document: Value = comp
        .document
        .as_deref()
        .and_then(|d| serde_json::from_str(d).ok())
        .unwrap_or(Value::Null);
    Ok(json!({
        "entity": a.entity,
        "has_jiggle": true,
        "enabled": comp.enabled,
        "asset": comp.asset,
        "time_scale": comp.time_scale,
        "wind_scale": comp.wind_scale,
        "document": document,
        "valid": valid,
        "summary": summary,
        "diagnostics": diagnostics,
    }))
}

fn set(args: &Value, scene: &mut UnifiedScene) -> Result<Value, String> {
    let a: JiggleSetArgs = parse("jiggle_set", args)?;
    for (name, v) in [("time_scale", a.time_scale), ("wind_scale", a.wind_scale)] {
        if let Some(v) = v {
            if !v.is_finite() || !(0.0..=MAX_SCALE).contains(&v) {
                return Err(format!("{name} must be a number from 0 to {MAX_SCALE}"));
            }
        }
    }
    let ent = entity_of(scene, a.entity)?;
    let skeleton = entity_skeleton(ent);
    let mut comp = ent.jiggle.clone().unwrap_or_default();
    if a.document.is_none()
        && a.asset.is_none()
        && a.enabled.is_none()
        && a.time_scale.is_none()
        && a.wind_scale.is_none()
        && ent.jiggle.is_some()
    {
        return Err("jiggle_set needs at least one of document, asset, enabled, time_scale, wind_scale".into());
    }
    if let Some(doc) = a.document {
        comp.document = Some(doc);
        if a.asset.is_none() {
            comp.asset = None;
        }
    }
    if let Some(asset) = a.asset {
        comp.asset = Some(asset);
        comp.document = None;
    }
    if let Some(v) = a.enabled {
        comp.enabled = v;
    }
    if let Some(v) = a.time_scale {
        comp.time_scale = v;
    }
    if let Some(v) = a.wind_scale {
        comp.wind_scale = v;
    }
    let cfg = check_component(&comp, skeleton.as_ref())
        .map_err(|r| report_error("jiggle document rejected, nothing changed", &r))?;
    let summary = chain_summary(&cfg);
    let ent = scene
        .get_mut(EntityId(a.entity))
        .ok_or_else(|| format!("entity {} not found", a.entity))?;
    ent.jiggle = Some(comp);
    Ok(json!({
        "entity": a.entity,
        "ok": true,
        "checked_against_skeleton": skeleton.is_some(),
        "summary": summary,
    }))
}

fn remove(args: &Value, scene: &mut UnifiedScene) -> Result<Value, String> {
    let a: JiggleRemoveArgs = parse("jiggle_remove", args)?;
    entity_of(scene, a.entity)?;
    let ent = scene
        .get_mut(EntityId(a.entity))
        .ok_or_else(|| format!("entity {} not found", a.entity))?;
    let had = ent.jiggle.take().is_some();
    Ok(json!({ "entity": a.entity, "removed": had }))
}

fn simulate(args: &Value, scene: &UnifiedScene) -> Result<Value, String> {
    let a: JiggleSimulateArgs = parse("jiggle_simulate", args)?;
    let ent = match a.entity {
        Some(id) => Some(entity_of(scene, id)?),
        None => None,
    };
    let comp = match (&a.document, ent) {
        (Some(doc), _) => JiggleComponent {
            document: Some(doc.clone()),
            ..JiggleComponent::default()
        },
        (None, Some(e)) => e
            .jiggle
            .clone()
            .ok_or_else(|| format!("entity {} has no jiggle component", e.id.0))?,
        (None, None) => return Err("jiggle_simulate needs `document`, `entity` or both".into()),
    };
    let entity_skel = ent.and_then(entity_skeleton);
    let cfg = check_component(&comp, entity_skel.as_ref())
        .map_err(|r| report_error("jiggle document rejected", &r))?;
    let skeleton = match entity_skel {
        Some(s) => s,
        None => synthetic_skeleton(&cfg),
    };
    let report = validate_for_skeleton(&cfg, &skeleton);
    if !report.ok {
        return Err(report_error("document does not fit the skeleton", &report));
    }
    let mut rig = JiggleRig::new(cfg, skeleton_parents(&skeleton))
        .map_err(|r| report_error("rig rejected", &r))?;
    rig.set_time_scale(comp.time_scale);
    rig.set_wind_scale(comp.wind_scale);
    let defaults = HeadlessScript::default();
    let frames = a.frames.unwrap_or(defaults.frames);
    if frames == 0 || frames > MAX_SIM_FRAMES {
        return Err(format!("frames must be 1..={MAX_SIM_FRAMES}"));
    }
    let dt = a.dt.unwrap_or(defaults.dt);
    if !dt.is_finite() || !(1.0e-4..=0.25).contains(&dt) {
        return Err("dt must be 0.0001..=0.25 seconds".into());
    }
    let speed = a.speed.unwrap_or(defaults.speed);
    if !speed.is_finite() || speed.abs() > 50.0 {
        return Err("speed must be a finite number within 50 m/s".into());
    }
    if let Some(w) = a.wind {
        if w.iter().any(|v| !v.is_finite() || v.abs() > 200.0) {
            return Err("wind components must be finite and within 200 m/s".into());
        }
    }
    let script = HeadlessScript {
        frames,
        move_frames: a.move_frames.unwrap_or(defaults.move_frames).min(frames),
        speed,
        wind: a.wind,
        dt,
        chain: a.chain.unwrap_or(0),
    };
    let result = simulate_headless(&mut rig, &skeleton, &script)
        .map_err(|r| report_error("simulation rejected", &r))?;
    Ok(json!({
        "ok": true,
        "script": {
            "frames": script.frames,
            "move_frames": script.move_frames,
            "speed": script.speed,
            "wind": script.wind,
            "dt": script.dt,
            "chain": script.chain,
        },
        "result": serde_json::to_value(&result).unwrap_or(Value::Null),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::jiggle_demo_rig::{demo_scene, ponytail_document, DEMO_CHARACTER};

    fn hero_args(extra: Value) -> Value {
        let mut v = json!({ "entity": DEMO_CHARACTER.0 });
        if let (Some(o), Some(e)) = (v.as_object_mut(), extra.as_object()) {
            for (k, val) in e {
                o.insert(k.clone(), val.clone());
            }
        }
        v
    }

    #[test]
    fn every_tool_has_a_strict_schema_that_rejects_unknown_fields() {
        for (tool, args) in [
            ("jiggle_schema", json!({ "extra": 1 })),
            ("jiggle_presets", json!({ "extra": 1 })),
            ("jiggle_validate", json!({ "document": "{}", "extra": 1 })),
            ("jiggle_get", json!({ "entity": 2, "extra": 1 })),
            ("jiggle_simulate", json!({ "document": "{}", "extra": 1 })),
        ] {
            let err = call_read(tool, &args, &demo_scene()).unwrap_err();
            assert!(err.contains("unknown field"), "{tool}: {err}");
        }
        let mut scene = demo_scene();
        for (tool, args) in [
            ("jiggle_set", json!({ "entity": 2, "extra": 1 })),
            ("jiggle_remove", json!({ "entity": 2, "extra": 1 })),
        ] {
            let err = call_write(tool, &args, &mut scene).unwrap_err();
            assert!(err.contains("unknown field"), "{tool}: {err}");
        }
        assert_eq!(TOOLS.len(), 7);
        assert!(TOOLS.iter().filter(|t| is_write(t)).count() == 2);
    }

    #[test]
    fn schema_and_presets_describe_the_document() {
        let scene = demo_scene();
        let schema = call_read("jiggle_schema", &json!({}), &scene).unwrap();
        assert_eq!(schema["schema_id"], "aether.jiggle.v1");
        assert!(schema["schema"].is_object());
        let presets = call_read("jiggle_presets", &json!({}), &scene).unwrap();
        let names: Vec<&str> = presets["presets"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["name"].as_str())
            .collect();
        assert!(names.contains(&"hair") && names.contains(&"cape"));
        assert!(presets["editor_params"].as_array().unwrap().len() >= 6);
    }

    #[test]
    fn validate_checks_the_document_against_the_entity_skeleton() {
        let scene = demo_scene();
        let ok = call_read(
            "jiggle_validate",
            &hero_args(json!({ "document": ponytail_document() })),
            &scene,
        )
        .unwrap();
        assert_eq!(ok["ok"], true, "{ok}");
        assert_eq!(ok["checked_against_skeleton"], true);
        // bone 400 does not exist on the 28 joint character
        let bad_doc = ponytail_document().replace("22", "400");
        let bad = call_read(
            "jiggle_validate",
            &hero_args(json!({ "document": bad_doc })),
            &scene,
        )
        .unwrap();
        assert_eq!(bad["ok"], false);
        assert!(!bad["diagnostics"].as_array().unwrap().is_empty());
        // without the entity the same document is only parsed
        let loose = call_read(
            "jiggle_validate",
            &json!({ "document": ponytail_document() }),
            &scene,
        )
        .unwrap();
        assert_eq!(loose["checked_against_skeleton"], false);
        // the entity's own component validates too
        let own = call_read("jiggle_validate", &hero_args(json!({})), &scene).unwrap();
        assert_eq!(own["ok"], true, "{own}");
        assert!(call_read("jiggle_validate", &json!({}), &scene).is_err());
        assert!(call_read("jiggle_validate", &json!({ "entity": 999 }), &scene).is_err());
    }

    #[test]
    fn set_get_remove_round_trip_and_reject_bad_documents_without_changes() {
        let mut scene = demo_scene();
        let before = scene.entities[&DEMO_CHARACTER].jiggle.clone();
        let rejected = call_write(
            "jiggle_set",
            &hero_args(json!({ "document": ponytail_document().replace("22", "400") })),
            &mut scene,
        )
        .unwrap_err();
        assert!(rejected.contains("nothing changed"), "{rejected}");
        assert_eq!(scene.entities[&DEMO_CHARACTER].jiggle, before);
        assert!(call_write("jiggle_set", &hero_args(json!({ "time_scale": 99.0 })), &mut scene).is_err());

        let ok = call_write(
            "jiggle_set",
            &hero_args(json!({ "time_scale": 0.5, "wind_scale": 2.0, "enabled": false })),
            &mut scene,
        )
        .unwrap();
        assert_eq!(ok["ok"], true, "{ok}");
        let got = call_read("jiggle_get", &hero_args(json!({})), &scene).unwrap();
        assert_eq!(got["has_jiggle"], true);
        assert_eq!(got["enabled"], false);
        assert_eq!(got["time_scale"], 0.5);
        assert_eq!(got["wind_scale"], 2.0);
        assert_eq!(got["valid"], true);
        assert_eq!(got["document"]["schema"], "aether.jiggle.v1");

        let removed = call_write("jiggle_remove", &hero_args(json!({})), &mut scene).unwrap();
        assert_eq!(removed["removed"], true);
        let gone = call_read("jiggle_get", &hero_args(json!({})), &scene).unwrap();
        assert_eq!(gone["has_jiggle"], false);
        let again = call_write("jiggle_remove", &hero_args(json!({})), &mut scene).unwrap();
        assert_eq!(again["removed"], false);

        // add it back on an entity that has none, then the scene text carries it
        let added = call_write(
            "jiggle_set",
            &hero_args(json!({ "document": ponytail_document() })),
            &mut scene,
        )
        .unwrap();
        assert_eq!(added["ok"], true, "{added}");
        let text = scene.to_aether_text();
        let reloaded = UnifiedScene::from_aether_text(&text).unwrap();
        assert!(reloaded.entities[&DEMO_CHARACTER].jiggle.is_some());
    }

    #[test]
    fn simulate_reports_lag_overshoot_settle_and_is_deterministic() {
        let scene = demo_scene();
        let args = hero_args(json!({ "frames": 600, "move_frames": 60, "speed": 2.0 }));
        let a = call_read("jiggle_simulate", &args, &scene).unwrap();
        let b = call_read("jiggle_simulate", &args, &scene).unwrap();
        let c = call_read("jiggle_simulate", &args, &scene).unwrap();
        assert_eq!(a, b);
        assert_eq!(a, c);
        let r = &a["result"];
        assert_eq!(r["finite"], true);
        assert!(r["peak_lag"].as_f64().unwrap() > 0.02, "{r}");
        assert!(r["settle_frame"].is_number(), "{r}");
        assert!(r["max_segment_error"].as_f64().unwrap() < 0.02, "{r}");
        // wind pushes the settled tip
        let windy = call_read(
            "jiggle_simulate",
            &hero_args(json!({ "frames": 400, "move_frames": 0, "wind": [0.0, 0.0, 9.0] })),
            &scene,
        )
        .unwrap();
        assert!(windy["result"]["final_offset"][2].as_f64().unwrap().abs() > 0.02, "{windy}");
        // bad arguments are errors, never panics
        assert!(call_read("jiggle_simulate", &hero_args(json!({ "frames": 0 })), &scene).is_err());
        assert!(call_read("jiggle_simulate", &hero_args(json!({ "frames": 999999 })), &scene).is_err());
        assert!(call_read("jiggle_simulate", &hero_args(json!({ "dt": 0.0 })), &scene).is_err());
        assert!(call_read("jiggle_simulate", &hero_args(json!({ "chain": 9 })), &scene).is_err());
    }

    #[test]
    fn simulate_a_document_without_an_entity_uses_a_synthetic_skeleton() {
        let doc = r#"{"schema":"aether.jiggle.v1","wind":[0,0,0],"chains":[{"name":"t","bones":[0,1,2,3,4,5],"stiffness":0.08,"damping":1.5,"drag":1.0,"inertia":0.95,"angle_limit_deg":85.0}]}"#;
        let out = call_read(
            "jiggle_simulate",
            &json!({ "document": doc, "frames": 300 }),
            &demo_scene(),
        )
        .unwrap();
        assert_eq!(out["ok"], true, "{out}");
        assert_eq!(out["result"]["finite"], true);
    }

    /// Through the live session: the schema is listed, a set is one undo step, an invalid set
    /// changes nothing and leaves no history entry, and removal undoes too.
    #[test]
    fn session_tools_are_listed_and_undoable() {
        use crate::app::{AppConfig, NativeAgentSession};
        use aether_core::jiggle_demo_rig::PRESET;
        use aether_core::world_doc::SmartAnimComponent;
        let mut session = match NativeAgentSession::open(AppConfig {
            width: 64,
            height: 64,
            ..AppConfig::default()
        }) {
            Ok(s) => s,
            Err(e) if e.contains("no wgpu adapter") => {
                eprintln!("SKIPPED: no wgpu adapter ({e})");
                return;
            }
            Err(e) => panic!("open session: {e}"),
        };
        let listed = crate::McpDispatcher::tool_definitions();
        for tool in TOOLS {
            let def = listed
                .iter()
                .find(|d| d["name"] == *tool)
                .unwrap_or_else(|| panic!("{tool} is not exposed"));
            assert!(def["inputSchema"].is_object(), "{tool} has no schema");
        }
        let id = session
            .call("spawn", json!({ "kind": "monolith", "x": 0.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_u64()
            .unwrap();
        session
            .unified_bridge_mut()
            .scene
            .get_mut(EntityId(id))
            .unwrap()
            .smart_anim = Some(SmartAnimComponent {
            preset: PRESET.into(),
            ..SmartAnimComponent::default()
        });
        let has = |s: &mut NativeAgentSession| {
            s.call("jiggle_get", json!({ "entity": id })).unwrap()["has_jiggle"] == true
        };
        assert!(!has(&mut session));
        let bad = session.call(
            "jiggle_set",
            json!({ "entity": id, "document": ponytail_document().replace("22", "400") }),
        );
        assert!(bad.is_err());
        assert!(!has(&mut session));
        session
            .call("jiggle_set", json!({ "entity": id, "document": ponytail_document() }))
            .unwrap();
        assert!(has(&mut session));
        session.call("native_scene_graph", json!({ "action": "undo" })).unwrap();
        assert!(!has(&mut session), "one undo removes what jiggle_set added");
        session.call("native_scene_graph", json!({ "action": "redo" })).unwrap();
        assert!(has(&mut session), "redo brings it back");
        session.call("jiggle_remove", json!({ "entity": id })).unwrap();
        assert!(!has(&mut session));
        session.call("native_scene_graph", json!({ "action": "undo" })).unwrap();
        assert!(has(&mut session), "undo of jiggle_remove restores the component");
    }
}
