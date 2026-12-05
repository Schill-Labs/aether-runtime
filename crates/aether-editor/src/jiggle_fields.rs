//! Editing the jiggle component from the details panel and the `set` command.
//!
//! The component stores the `aether.jiggle.v1` document as JSON text. The panel edits it through
//! typed fields (`jiggle.chain.N.stiffness`, `jiggle.collider.N.radius`, `jiggle.wind`) and a few
//! structural operations (add or remove a chain or a collider). Every edit parses the document,
//! changes it, re-validates it against the entity's skeleton when that is known, and only then
//! stores it, so a rejected edit leaves the component as it was and the details panel shows the
//! diagnostic.

use crate::fields::{FieldKind, FieldSpec};
use aether_core::jiggle::{JiggleConfig, JigglePreset, EDITOR_PARAMS};
use aether_core::jiggle_runtime::{skeleton_of_entity, JiggleComponent};
use aether_core::world_doc::UnifiedEntity;
use serde_json::{json, Value};
use std::sync::OnceLock;

/// Chains and colliders the panel can address by index.
pub const MAX_CHAINS: usize = 16;
pub const MAX_COLLIDERS: usize = 32;

const PRESET_NAMES: &[&str] = &["hair", "tail", "soft_body", "accessory", "cape", "ear", "strap"];
const COLLIDER_KINDS: &[&str] = &["sphere", "capsule"];
/// Chain fields that live in `EDITOR_PARAMS` but are not per-chain.
const GLOBAL_PARAMS: &[&str] = &["fixed_dt"];

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn pool() -> &'static Vec<FieldSpec> {
    static POOL: OnceLock<Vec<FieldSpec>> = OnceLock::new();
    POOL.get_or_init(|| {
        let mut out = vec![FieldSpec {
            path: "jiggle.wind",
            label: "Wind",
            unit: "m/s",
            kind: FieldKind::Vector {
                len: 3,
                min: -200.0,
                max: 200.0,
            },
        }];
        for n in 0..MAX_CHAINS {
            out.push(FieldSpec {
                path: leak(format!("jiggle.chain.{n}.name")),
                label: leak(format!("Chain {n} name")),
                unit: "",
                kind: FieldKind::Text,
            });
            out.push(FieldSpec {
                path: leak(format!("jiggle.chain.{n}.preset")),
                label: leak(format!("Chain {n} preset")),
                unit: "",
                kind: FieldKind::Enum(PRESET_NAMES),
            });
            for p in EDITOR_PARAMS.iter().filter(|p| !GLOBAL_PARAMS.contains(&p.field)) {
                out.push(FieldSpec {
                    path: leak(format!("jiggle.chain.{n}.{}", p.field)),
                    label: leak(format!("Chain {n} {}", p.field.replace('_', " "))),
                    unit: p.unit,
                    kind: FieldKind::Float {
                        min: f64::from(p.min),
                        max: f64::from(p.max),
                    },
                });
            }
        }
        for n in 0..MAX_COLLIDERS {
            out.push(FieldSpec {
                path: leak(format!("jiggle.collider.{n}.bone")),
                label: leak(format!("Collider {n} bone")),
                unit: "",
                kind: FieldKind::Int { min: 0, max: 4096 },
            });
            out.push(FieldSpec {
                path: leak(format!("jiggle.collider.{n}.radius")),
                label: leak(format!("Collider {n} radius")),
                unit: "m",
                kind: FieldKind::Float {
                    min: 0.001,
                    max: 10.0,
                },
            });
        }
        out
    })
}

const NEW_CHAIN: FieldSpec = FieldSpec {
    path: "jiggle.new_chain",
    label: "Add chain: bones, root first (names or numbers)",
    unit: "",
    kind: FieldKind::Text,
};
const NEW_COLLIDER: FieldSpec = FieldSpec {
    path: "jiggle.new_collider",
    label: "Add collider: bone [sphere|capsule] [radius]",
    unit: "",
    kind: FieldKind::Text,
};

/// Spec of a dynamic jiggle field (`jiggle.chain.N.*`, `jiggle.collider.N.*`, `jiggle.wind`).
pub fn spec(path: &str) -> Option<&'static FieldSpec> {
    match path {
        "jiggle.new_chain" => Some(&NEW_CHAIN),
        "jiggle.new_collider" => Some(&NEW_COLLIDER),
        _ => pool().iter().find(|s| s.path == path),
    }
}

/// True for paths this module serves.
pub fn handles(path: &str) -> bool {
    matches!(path, "jiggle.wind" | "jiggle.new_chain" | "jiggle.new_collider")
        || path.starts_with("jiggle.chain.")
        || path.starts_with("jiggle.collider.")
}

/// A joint given by index or by (case-insensitive) name.
fn resolve_bone(names: &[String], token: &str) -> Result<usize, String> {
    let token = token.trim();
    if let Ok(i) = token.parse::<usize>() {
        return Ok(i);
    }
    names
        .iter()
        .position(|n| n.eq_ignore_ascii_case(token))
        .ok_or_else(|| {
            if names.is_empty() {
                format!("'{token}' is not a joint number (this rig has no named skeleton here)")
            } else {
                format!("no joint named '{token}'")
            }
        })
}

fn parse_index(path: &str, prefix: &str) -> Option<(usize, String)> {
    let rest = path.strip_prefix(prefix)?;
    let (n, field) = rest.split_once('.')?;
    Some((n.parse().ok()?, field.to_string()))
}

fn diagnostics_text(report: &aether_core::jiggle::JiggleReport) -> String {
    let msgs: Vec<String> = report
        .diagnostics
        .iter()
        .filter(|d| d.severity == aether_core::jiggle::JiggleSeverity::Error)
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect();
    if msgs.is_empty() {
        "jiggle document is invalid".into()
    } else {
        msgs.join("; ")
    }
}

fn empty_document() -> Value {
    json!({ "schema": "aether.jiggle.v1", "chains": [], "colliders": [] })
}

fn component(e: &UnifiedEntity) -> Result<&JiggleComponent, String> {
    e.jiggle
        .as_ref()
        .ok_or_else(|| format!("entity {} has no jiggle component", e.id.0))
}

fn document(e: &UnifiedEntity) -> Result<Value, String> {
    let c = component(e)?;
    match &c.document {
        Some(text) => serde_json::from_str(text).map_err(|err| format!("jiggle document: {err}")),
        None if c.asset.is_some() => {
            Err("the component uses an asset file; clear jiggle.asset to edit chains here".into())
        }
        None => Ok(empty_document()),
    }
}

/// Run `edit` on the document and store the result if it validates. Documents without chains are
/// allowed (a fresh component), anything else must pass the full check.
fn edit_document(
    e: &mut UnifiedEntity,
    edit: impl FnOnce(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    let mut doc = document(e)?;
    edit(&mut doc)?;
    let has_chains = doc["chains"].as_array().is_some_and(|c| !c.is_empty());
    let mut next = component(e)?.clone();
    next.document = Some(doc.to_string());
    next.asset = None;
    if has_chains {
        let res = match skeleton_of_entity(e) {
            Some(s) => next.resolve_for_skeleton(&s, &|_| None),
            None => next.resolve(&|_| None),
        };
        res.map_err(|r| diagnostics_text(&r))?;
    }
    e.jiggle = Some(next);
    Ok(())
}

fn chain_mut(doc: &mut Value, n: usize) -> Result<&mut serde_json::Map<String, Value>, String> {
    doc["chains"]
        .as_array_mut()
        .and_then(|c| c.get_mut(n))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("chain {n} does not exist"))
}

fn collider_mut(doc: &mut Value, n: usize) -> Result<&mut serde_json::Map<String, Value>, String> {
    doc["colliders"]
        .as_array_mut()
        .and_then(|c| c.get_mut(n))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| format!("collider {n} does not exist"))
}

fn resolved(e: &UnifiedEntity) -> Result<JiggleConfig, String> {
    component(e)?
        .resolve(&|_| None)
        .map_err(|r| diagnostics_text(&r))
}

/// Current value of a dynamic jiggle field. Chain numbers come from the resolved document, so a
/// preset's values show even where the document leaves them out.
pub fn get(e: &UnifiedEntity, path: &str) -> Result<Value, String> {
    spec(path).ok_or_else(|| format!("unknown field '{path}'"))?;
    if path == "jiggle.new_chain" || path == "jiggle.new_collider" {
        return Ok(json!(""));
    }
    if path == "jiggle.wind" {
        return Ok(json!(resolved(e)?.wind));
    }
    if let Some((n, field)) = parse_index(path, "jiggle.chain.") {
        let doc = document(e)?;
        let raw = doc["chains"]
            .get(n)
            .ok_or_else(|| format!("chain {n} does not exist"))?;
        match field.as_str() {
            "name" => return Ok(raw.get("name").cloned().unwrap_or_else(|| json!(""))),
            "preset" => {
                return Ok(raw.get("preset").cloned().unwrap_or_else(|| json!("hair")));
            }
            _ => {}
        }
        let cfg = resolved(e)?;
        let chain = cfg
            .chains
            .get(n)
            .ok_or_else(|| format!("chain {n} does not exist"))?;
        let p = chain.params;
        return Ok(match field.as_str() {
            "stiffness" => json!(p.stiffness),
            "damping" => json!(p.damping),
            "drag" => json!(p.drag),
            "inertia" => json!(p.inertia),
            "gravity_scale" => json!(p.gravity_scale),
            "angle_limit_deg" => json!(p.angle_limit_deg),
            "distance_slack" => json!(p.distance_slack),
            "rest_length" => json!(p.rest_length),
            "weight" => json!(chain.weight),
            "lod_distance" => json!(chain.lod_distance),
            other => return Err(format!("unknown field 'jiggle.chain.{n}.{other}'")),
        });
    }
    if let Some((n, field)) = parse_index(path, "jiggle.collider.") {
        let doc = document(e)?;
        let raw = doc["colliders"]
            .get(n)
            .ok_or_else(|| format!("collider {n} does not exist"))?;
        return match field.as_str() {
            "bone" => Ok(raw.get("bone").cloned().unwrap_or(json!(0))),
            "radius" => Ok(raw.get("radius").cloned().unwrap_or(json!(0.0))),
            other => Err(format!("unknown field 'jiggle.collider.{n}.{other}'")),
        };
    }
    Err(format!("unknown field '{path}'"))
}

/// Write a dynamic jiggle field. Setting `preset` drops the chain's explicit numbers so the preset
/// takes over (the preset picker means "use this preset").
pub fn set(e: &mut UnifiedEntity, path: &str, value: &Value) -> Result<(), String> {
    spec(path).ok_or_else(|| format!("unknown field '{path}'"))?;
    if path == "jiggle.new_chain" {
        let names = bone_names(e);
        let text = value.as_str().unwrap_or("");
        let bones = text
            .split([',', ' ', ';'])
            .filter(|t| !t.trim().is_empty())
            .map(|t| resolve_bone(&names, t))
            .collect::<Result<Vec<_>, _>>()?;
        return add_chain(e, &bones, "hair", None).map(|_| ());
    }
    if path == "jiggle.new_collider" {
        let names = bone_names(e);
        let text = value.as_str().unwrap_or("");
        let mut parts = text.split_whitespace();
        let bone = resolve_bone(&names, parts.next().ok_or("name a joint first")?)?;
        let mut kind = "sphere";
        let mut radius = 0.1f32;
        for p in parts {
            if COLLIDER_KINDS.contains(&p) {
                kind = if p == "capsule" { "capsule" } else { "sphere" };
            } else {
                radius = p.parse().map_err(|_| format!("'{p}' is not a radius or a shape"))?;
            }
        }
        return add_collider(e, kind, bone, radius).map(|_| ());
    }
    if path == "jiggle.wind" {
        return edit_document(e, |doc| {
            doc["wind"] = value.clone();
            Ok(())
        });
    }
    if let Some((n, field)) = parse_index(path, "jiggle.chain.") {
        return edit_document(e, |doc| {
            let chain = chain_mut(doc, n)?;
            if field == "preset" {
                for p in EDITOR_PARAMS.iter().filter(|p| !GLOBAL_PARAMS.contains(&p.field)) {
                    if !matches!(p.field, "weight" | "lod_distance") {
                        chain.remove(p.field);
                    }
                }
                chain.remove("per_bone");
            }
            chain.insert(field.clone(), value.clone());
            Ok(())
        });
    }
    if let Some((n, field)) = parse_index(path, "jiggle.collider.") {
        return edit_document(e, |doc| {
            collider_mut(doc, n)?.insert(field.clone(), value.clone());
            Ok(())
        });
    }
    Err(format!("unknown field '{path}'"))
}

/// Dynamic rows for the details panel: wind, every chain's fields, every collider's fields.
pub fn describe_into(e: &UnifiedEntity, out: &mut Vec<(String, &'static FieldSpec, Value)>) {
    if e.jiggle.is_none() {
        return;
    }
    let Ok(doc) = document(e) else {
        return;
    };
    let chains = doc["chains"].as_array().map_or(0, Vec::len).min(MAX_CHAINS);
    let colliders = doc["colliders"].as_array().map_or(0, Vec::len).min(MAX_COLLIDERS);
    let mut push = |path: String| {
        if let (Some(s), Ok(v)) = (spec(&path), get(e, &path)) {
            out.push((path, s, v));
        }
    };
    if chains > 0 {
        push("jiggle.wind".into());
    }
    for n in 0..chains {
        push(format!("jiggle.chain.{n}.name"));
        push(format!("jiggle.chain.{n}.preset"));
        for p in EDITOR_PARAMS.iter().filter(|p| !GLOBAL_PARAMS.contains(&p.field)) {
            push(format!("jiggle.chain.{n}.{}", p.field));
        }
    }
    for n in 0..colliders {
        push(format!("jiggle.collider.{n}.bone"));
        push(format!("jiggle.collider.{n}.radius"));
    }
    push("jiggle.new_chain".into());
    push("jiggle.new_collider".into());
}

/// Names of the entity's skeleton joints (empty when the rig is authored, not a built-in preset).
pub fn bone_names(e: &UnifiedEntity) -> Vec<String> {
    skeleton_of_entity(e)
        .map(|s| s.joints.iter().map(|j| j.name.clone()).collect())
        .unwrap_or_default()
}

/// Chains as `(name, bones)` for the panel's list.
pub fn chain_list(e: &UnifiedEntity) -> Vec<(String, Vec<usize>)> {
    let Ok(doc) = document(e) else {
        return Vec::new();
    };
    doc["chains"]
        .as_array()
        .map(|cs| {
            cs.iter()
                .map(|c| {
                    let name = c["name"].as_str().unwrap_or("").to_string();
                    let bones = c["bones"]
                        .as_array()
                        .map(|b| b.iter().filter_map(|v| v.as_u64().map(|v| v as usize)).collect())
                        .unwrap_or_default();
                    (name, bones)
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Colliders as `(kind, bone)` for the panel's list.
pub fn collider_list(e: &UnifiedEntity) -> Vec<(String, usize)> {
    let Ok(doc) = document(e) else {
        return Vec::new();
    };
    doc["colliders"]
        .as_array()
        .map(|cs| {
            cs.iter()
                .map(|c| {
                    (
                        c["kind"].as_str().unwrap_or("sphere").to_string(),
                        c["bone"].as_u64().unwrap_or(0) as usize,
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Add a chain over `bones` (root first, following the skeleton's parent order) with a preset.
pub fn add_chain(
    e: &mut UnifiedEntity,
    bones: &[usize],
    preset: &str,
    name: Option<&str>,
) -> Result<usize, String> {
    if JigglePreset::parse(preset).is_none() {
        return Err(format!(
            "unknown preset '{preset}'; expected one of {}",
            PRESET_NAMES.join(", ")
        ));
    }
    if bones.len() < 2 {
        return Err("a chain needs at least 2 bones (pinned root plus one simulated bone)".into());
    }
    let mut index = 0;
    edit_document(e, |doc| {
        if !doc["chains"].is_array() {
            doc["chains"] = json!([]);
        }
        let chains = doc["chains"].as_array_mut().ok_or("chains is not a list")?;
        if chains.len() >= MAX_CHAINS {
            return Err(format!("at most {MAX_CHAINS} chains can be edited here"));
        }
        index = chains.len();
        chains.push(json!({
            "name": name.map_or_else(|| format!("chain_{index}"), str::to_string),
            "preset": JigglePreset::parse(preset).map_or("hair", JigglePreset::as_str),
            "bones": bones,
        }));
        Ok(())
    })?;
    Ok(index)
}

/// Remove chain `n`. Cross links that mention chains are dropped with it.
pub fn remove_chain(e: &mut UnifiedEntity, n: usize) -> Result<(), String> {
    edit_document(e, |doc| {
        let chains = doc["chains"].as_array_mut().ok_or("chains is not a list")?;
        if n >= chains.len() {
            return Err(format!("chain {n} does not exist"));
        }
        chains.remove(n);
        if let Some(links) = doc.get_mut("cross_links").and_then(Value::as_array_mut) {
            links.clear();
        }
        Ok(())
    })
}

/// Add a collider on `bone`: a sphere at the joint, or a short capsule along +Y.
pub fn add_collider(e: &mut UnifiedEntity, kind: &str, bone: usize, radius: f32) -> Result<usize, String> {
    if !COLLIDER_KINDS.contains(&kind) {
        return Err(format!(
            "unknown collider kind '{kind}'; expected one of {}",
            COLLIDER_KINDS.join(", ")
        ));
    }
    if !radius.is_finite() || !(0.001..=10.0).contains(&radius) {
        return Err("radius must be 0.001 to 10 m".into());
    }
    let mut index = 0;
    edit_document(e, |doc| {
        if !doc["colliders"].is_array() {
            doc["colliders"] = json!([]);
        }
        let list = doc["colliders"].as_array_mut().ok_or("colliders is not a list")?;
        if list.len() >= MAX_COLLIDERS {
            return Err(format!("at most {MAX_COLLIDERS} colliders can be edited here"));
        }
        index = list.len();
        list.push(match kind {
            "capsule" => json!({
                "kind": "capsule", "bone": bone,
                "a": [0.0, 0.0, 0.0], "b": [0.0, 0.12, 0.0], "radius": radius,
            }),
            _ => json!({
                "kind": "sphere", "bone": bone, "center": [0.0, 0.0, 0.0], "radius": radius,
            }),
        });
        Ok(())
    })?;
    Ok(index)
}

/// Remove collider `n`.
pub fn remove_collider(e: &mut UnifiedEntity, n: usize) -> Result<(), String> {
    edit_document(e, |doc| {
        let list = doc["colliders"].as_array_mut().ok_or("colliders is not a list")?;
        if n >= list.len() {
            return Err(format!("collider {n} does not exist"));
        }
        list.remove(n);
        Ok(())
    })
}

/// A fresh component for `add_component`: an empty document the chain editor fills in.
pub fn new_component() -> JiggleComponent {
    JiggleComponent {
        document: Some(empty_document().to_string()),
        ..JiggleComponent::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aether_core::jiggle_demo_rig::{demo_scene, DEMO_CHARACTER};
    use aether_core::world_doc::UnifiedScene;

    fn hero(scene: &mut UnifiedScene) -> &mut UnifiedEntity {
        scene.get_mut(DEMO_CHARACTER).unwrap()
    }

    #[test]
    fn chain_fields_read_the_resolved_values_and_write_back_validated() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        assert_eq!(get(e, "jiggle.chain.0.name").unwrap(), json!("ponytail"));
        assert_eq!(get(e, "jiggle.chain.0.preset").unwrap(), json!("hair"));
        assert!((get(e, "jiggle.chain.0.stiffness").unwrap().as_f64().unwrap() - 0.03).abs() < 1e-6);
        set(e, "jiggle.chain.0.stiffness", &json!(0.3)).unwrap();
        assert!((get(e, "jiggle.chain.0.stiffness").unwrap().as_f64().unwrap() - 0.3).abs() < 1e-6);
        set(e, "jiggle.wind", &json!([1.0, 0.0, 2.0])).unwrap();
        assert_eq!(get(e, "jiggle.wind").unwrap(), json!([1.0, 0.0, 2.0]));
        // bad chain / bad range / unknown field are errors that leave the component alone
        let before = e.jiggle.clone();
        assert!(set(e, "jiggle.chain.5.stiffness", &json!(0.3)).is_err());
        assert!(set(e, "jiggle.chain.0.damping", &json!(-5.0)).is_err());
        assert!(set(e, "jiggle.chain.0.nope", &json!(1.0)).is_err());
        assert_eq!(e.jiggle, before);
    }

    #[test]
    fn preset_picker_replaces_the_explicit_numbers() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        set(e, "jiggle.chain.0.preset", &json!("tail")).unwrap();
        let tail = JiggleConfig::from_json("{\"schema\":\"aether.jiggle.v1\",\"chains\":[{\"name\":\"t\",\"bones\":[0,1],\"preset\":\"tail\"}]}")
            .unwrap();
        let want = tail.chains[0].params.stiffness as f64;
        let got = get(e, "jiggle.chain.0.stiffness").unwrap().as_f64().unwrap();
        assert!((got - want).abs() < 1e-6, "preset values take over: {got} vs {want}");
        assert!(set(e, "jiggle.chain.0.preset", &json!("not_a_preset")).is_err());
    }

    #[test]
    fn add_and_remove_chains_and_colliders() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        // arm chain: bones must follow the skeleton's parent order (and not reuse the ponytail's)
        let bad = add_chain(e, &[3, 5], "cape", None);
        assert!(bad.is_err(), "bones 3 and 5 are not parent and child");
        let before = chain_list(e).len();
        assert_eq!(before, 1);
        // reusing a ponytail bone is rejected as a duplicate
        assert!(add_chain(e, &[22, 23], "hair", None).is_err());
        let c = add_collider(e, "sphere", 4, 0.1).unwrap();
        assert_eq!(c, 3);
        assert_eq!(collider_list(e).len(), 4);
        set(e, "jiggle.collider.3.radius", &json!(0.2)).unwrap();
        assert!((get(e, "jiggle.collider.3.radius").unwrap().as_f64().unwrap() - 0.2).abs() < 1e-6);
        remove_collider(e, 3).unwrap();
        assert_eq!(collider_list(e).len(), 3);
        assert!(remove_collider(e, 9).is_err());
        assert!(add_collider(e, "box", 1, 0.1).is_err());
        assert!(add_collider(e, "sphere", 1, 0.0).is_err());
        assert!(remove_chain(e, 4).is_err());
        remove_chain(e, 0).unwrap();
        assert!(chain_list(e).is_empty());
        // a component with no chain is allowed, the next chain makes it valid again
        let idx = add_chain(e, &[22, 23, 24], "hair", Some("pony")).unwrap();
        assert_eq!(idx, 0);
        assert_eq!(get(e, "jiggle.chain.0.name").unwrap(), json!("pony"));
    }

    #[test]
    fn describe_lists_the_panel_rows() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        let mut rows = Vec::new();
        describe_into(e, &mut rows);
        let paths: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert!(paths.contains(&"jiggle.wind"));
        assert!(paths.contains(&"jiggle.chain.0.stiffness"));
        assert!(paths.contains(&"jiggle.chain.0.preset"));
        assert!(paths.contains(&"jiggle.collider.2.radius"));
        assert!(!paths.contains(&"jiggle.chain.1.name"));
        assert!(paths.contains(&"jiggle.new_chain"));
        assert!(bone_names(e).iter().any(|n| n == "Pony_0"));
    }

    #[test]
    fn typed_bone_names_add_chains_and_colliders() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        // Head and its child Pony_0 are parent and child, but Pony_0 is already in the ponytail
        assert!(set(e, "jiggle.new_chain", &json!("Head, Pony_0")).is_err());
        assert!(set(e, "jiggle.new_chain", &json!("Head, Nonexistent")).is_err());
        set(e, "jiggle.new_collider", &json!("Head capsule 0.07")).unwrap();
        let cols = collider_list(e);
        assert_eq!(cols.last().unwrap(), &("capsule".to_string(), 4));
        assert!(set(e, "jiggle.new_collider", &json!("Head cube")).is_err());
        assert!(set(e, "jiggle.new_collider", &json!("")).is_err());
        set(e, "jiggle.chain.0.name", &json!("tail")).unwrap();
        assert_eq!(chain_list(e)[0].0, "tail");
    }

    #[test]
    fn asset_backed_components_refuse_chain_edits() {
        let mut scene = demo_scene();
        let e = hero(&mut scene);
        e.jiggle = Some(JiggleComponent {
            document: None,
            asset: Some("anim/pony.jiggle.json".into()),
            ..JiggleComponent::default()
        });
        assert!(set(e, "jiggle.chain.0.stiffness", &json!(0.2)).is_err());
        assert!(add_chain(e, &[22, 23], "hair", None).is_err());
    }
}
