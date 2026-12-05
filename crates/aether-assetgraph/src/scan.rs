use std::fs;
use std::path::Path;
use std::str::FromStr;

use aether_core::asset_meta::AssetId;
use aether_core::world_doc::UnifiedScene;
use aether_diag::codes;
use aether_diag::Diagnostic;
use serde_json::Value;

use crate::catalog::Catalog;
use crate::paths::{self, rel_of};

const MAX_DOC: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct RawRef {
    pub owner: String,
    pub via: String,
    pub kind: String,
    pub path: Option<String>,
    pub guid: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MissingRef {
    pub from_path: String,
    pub from_id: Option<AssetId>,
    pub ref_path: String,
    pub guid: Option<String>,
    pub kind: String,
}

pub struct Found {
    pub refs: Vec<RawRef>,
    pub missing: Vec<MissingRef>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn scan(project_abs: &Path, cat: &Catalog) -> Result<Found, String> {
    let mut refs = Vec::new();
    let mut missing = Vec::new();
    let mut diagnostics = Vec::new();
    for link in &cat.links {
        refs.push(RawRef {
            owner: link.owner.clone(),
            via: "Content/library.json".to_string(),
            kind: "texture".to_string(),
            path: Some(link.target.clone()),
            guid: None,
        });
    }
    for path in paths::walk_files(project_abs)? {
        let rel = rel_of(project_abs, &path)?;
        let Some(role) = role(&rel) else {
            continue;
        };
        let len = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if len > MAX_DOC {
            diagnostics.push(
                Diagnostic::new(&codes::REF_PARSE, "document is larger than 32 MiB")
                    .with_asset(&rel),
            );
            continue;
        }
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                diagnostics.push(
                    Diagnostic::new(&codes::REF_PARSE, format!("cannot read {rel}: {err}"))
                        .with_asset(&rel),
                );
                continue;
            }
        };
        match role {
            Role::Json => match serde_json::from_str::<Value>(&text) {
                Ok(value) => walk_json(&value, "", &rel, &mut refs),
                Err(err) => diagnostics.push(
                    Diagnostic::new(&codes::REF_PARSE, format!("invalid JSON in {rel}: {err}"))
                        .with_asset(&rel),
                ),
            },
            Role::Gltf => match serde_json::from_str::<Value>(&text) {
                Ok(value) => gltf_refs(&value, &rel, &mut refs),
                Err(err) => diagnostics.push(
                    Diagnostic::new(
                        &codes::REF_PARSE,
                        format!("invalid glTF JSON in {rel}: {err}"),
                    )
                    .with_asset(&rel),
                ),
            },
            Role::Aether => match UnifiedScene::from_aether_text(&text) {
                Ok(scene) => aether_refs(&scene, &rel, &mut refs),
                Err(err) => diagnostics.push(
                    Diagnostic::new(&codes::REF_PARSE, format!("cannot parse {rel}: {err}"))
                        .with_asset(&rel),
                ),
            },
        }
    }
    fold_validate(project_abs, cat, &mut refs, &mut missing)?;
    Ok(Found {
        refs,
        missing,
        diagnostics,
    })
}

enum Role {
    Json,
    Gltf,
    Aether,
}

fn role(rel: &str) -> Option<Role> {
    if rel.ends_with(".aether.meta") {
        None
    } else if rel.ends_with(".scene.json")
        || rel.ends_with(".mat.json")
        || rel.ends_with(".prefab.json")
    {
        Some(Role::Json)
    } else if rel.ends_with(".gltf") {
        Some(Role::Gltf)
    } else if rel.ends_with(".aether") {
        Some(Role::Aether)
    } else {
        None
    }
}

fn walk_json(value: &Value, hint: &str, owner: &str, out: &mut Vec<RawRef>) {
    match value {
        Value::Array(items) => {
            for item in items {
                walk_json(item, hint, owner, out);
            }
        }
        Value::Object(map) => {
            let path = first_str(map, &["path", "asset_path", "clip", "clip_or_preset"]);
            let guid = first_str(map, &["guid", "asset_id"]);
            if path.is_some() || guid.is_some() {
                out.push(RawRef {
                    owner: owner.to_string(),
                    via: owner.to_string(),
                    kind: ref_kind(hint, path.as_deref().unwrap_or("")),
                    path,
                    guid,
                });
            }
            for (key, child) in map {
                walk_json(child, key, owner, out);
            }
        }
        _ => {}
    }
}

fn first_str(map: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(text) = map.get(*key).and_then(|v| v.as_str()) {
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
    }
    None
}

fn gltf_refs(value: &Value, owner: &str, out: &mut Vec<RawRef>) {
    if let Some(images) = value.get("images").and_then(|v| v.as_array()) {
        for image in images {
            if let Some(uri) = image.get("uri").and_then(|v| v.as_str()) {
                if !uri.is_empty() && !uri.starts_with("data:") {
                    out.push(raw(owner, "texture", uri));
                }
            }
        }
    }
    if let Some(buffers) = value.get("buffers").and_then(|v| v.as_array()) {
        for buffer in buffers {
            if let Some(uri) = buffer.get("uri").and_then(|v| v.as_str()) {
                if !uri.is_empty() && !uri.starts_with("data:") {
                    out.push(raw(owner, "buffer", uri));
                }
            }
        }
    }
}

fn raw(owner: &str, kind: &str, path: &str) -> RawRef {
    RawRef {
        owner: owner.to_string(),
        via: owner.to_string(),
        kind: kind.to_string(),
        path: Some(path.to_string()),
        guid: None,
    }
}

fn aether_refs(scene: &UnifiedScene, owner: &str, out: &mut Vec<RawRef>) {
    for mat in scene.materials.values() {
        for (slot, path) in &mat.textures {
            out.push(RawRef {
                owner: owner.to_string(),
                via: owner.to_string(),
                kind: "texture".to_string(),
                path: Some(path.clone()),
                guid: mat.texture_asset_ids.get(slot).cloned(),
            });
        }
        for (slot, guid) in &mat.texture_asset_ids {
            if mat.textures.contains_key(slot) {
                continue;
            }
            out.push(RawRef {
                owner: owner.to_string(),
                via: owner.to_string(),
                kind: "texture".to_string(),
                path: None,
                guid: Some(guid.clone()),
            });
        }
    }
    for prefab in scene.prefabs.values() {
        for spec in &prefab.entities {
            if let Some(mesh) = &spec.mesh {
                push_mesh(owner, mesh, out);
            }
        }
    }
    for ent in scene.entities.values() {
        if let Some(mesh) = &ent.mesh {
            push_mesh(owner, mesh, out);
        }
        if let Some(skel) = &ent.skeleton_pose {
            out.push(RawRef {
                owner: owner.to_string(),
                via: owner.to_string(),
                kind: "mesh".to_string(),
                path: Some(skel.skeleton_asset.clone()),
                guid: skel.asset_id.clone(),
            });
        }
        if let Some(decal) = &ent.decal {
            if decal.texture_path.is_some() || decal.asset_id.is_some() {
                out.push(RawRef {
                    owner: owner.to_string(),
                    via: owner.to_string(),
                    kind: "texture".to_string(),
                    path: decal.texture_path.clone(),
                    guid: decal.asset_id.clone(),
                });
            }
        }
        if let Some(script) = &ent.script {
            if script.source_path.is_some() || script.asset_id.is_some() {
                out.push(RawRef {
                    owner: owner.to_string(),
                    via: owner.to_string(),
                    kind: "asset".to_string(),
                    path: script.source_path.clone(),
                    guid: script.asset_id.clone(),
                });
            }
        }
        if let Some(audio) = &ent.audio {
            out.push(RawRef {
                owner: owner.to_string(),
                via: owner.to_string(),
                kind: "audio".to_string(),
                path: Some(audio.clip_or_preset.clone()),
                guid: None,
            });
        }
    }
}

fn push_mesh(owner: &str, mesh: &aether_core::world_doc::MeshRef, out: &mut Vec<RawRef>) {
    out.push(RawRef {
        owner: owner.to_string(),
        via: owner.to_string(),
        kind: "mesh".to_string(),
        path: Some(mesh.asset_path.clone()),
        guid: mesh.asset_id.clone(),
    });
}

fn fold_validate(
    project_abs: &Path,
    cat: &Catalog,
    refs: &mut Vec<RawRef>,
    missing: &mut Vec<MissingRef>,
) -> Result<(), String> {
    let rules = aether_validate::load_rules(project_abs, None).map_err(|e| e.to_string())?;
    let assets = aether_validate::load_assets(project_abs, &rules).map_err(|e| e.to_string())?;
    for asset in assets {
        for reference in asset.refs {
            refs.push(RawRef {
                owner: asset.path.clone(),
                via: asset.path.clone(),
                kind: ext_kind(&reference),
                path: Some(reference),
                guid: None,
            });
        }
        for reference in asset.missing_refs {
            missing.push(MissingRef {
                from_path: asset.path.clone(),
                from_id: cat.by_path.get(&asset.path).copied(),
                ref_path: reference.clone(),
                guid: None,
                kind: ext_kind(&reference),
            });
        }
    }
    Ok(())
}

pub fn classify(raw: &RawRef, cat: &Catalog) -> Class {
    if let Some(guid) = raw.guid.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return match AssetId::from_str(guid) {
            Ok(id) if cat.contains(id) => Class::Edge(id),
            _ => Class::Missing,
        };
    }
    let Some(path) = raw.path.as_deref() else {
        return Class::Skip;
    };
    if !is_path_like(path) {
        return Class::Skip;
    }
    match cat.resolve(&raw.owner, path) {
        Some(id) => Class::Edge(id),
        None => Class::Missing,
    }
}

pub enum Class {
    Edge(AssetId),
    Missing,
    Skip,
}

pub fn is_path_like(path: &str) -> bool {
    if path.starts_with("primitive:") || path.starts_with("data:") {
        return false;
    }
    if path.starts_with("content:") {
        return true;
    }
    let normal = path.replace('\\', "/");
    normal.contains('/') || ext_kind(&normal) != "asset"
}

pub fn ref_kind(hint: &str, path: &str) -> String {
    let hint = hint.to_ascii_lowercase();
    if hint.contains("buffer") {
        return "buffer".to_string();
    }
    if hint.contains("audio") || hint.contains("clip") {
        return "audio".to_string();
    }
    if hint.contains("prefab") {
        return "prefab".to_string();
    }
    if hint.contains("material") || hint == "mtl" {
        return "material".to_string();
    }
    if hint.contains("mesh") {
        return "mesh".to_string();
    }
    if hint.contains("texture") || hint.contains("image") || hint.contains("uri") {
        return "texture".to_string();
    }
    ext_kind(path)
}

pub fn ext_kind(path: &str) -> String {
    let path = path.to_ascii_lowercase();
    if path.ends_with(".prefab.json") {
        "prefab"
    } else if path.ends_with(".mat.json") || path.ends_with(".mtl") {
        "material"
    } else if path.ends_with(".scene.json") || path.ends_with(".aether") {
        "scene"
    } else if path.ends_with(".gltf")
        || path.ends_with(".glb")
        || path.ends_with(".fbx")
        || path.ends_with(".obj")
    {
        "mesh"
    } else if path.ends_with(".wav") || path.ends_with(".ogg") || path.ends_with(".flac") {
        "audio"
    } else if path.ends_with(".png")
        || path.ends_with(".jpg")
        || path.ends_with(".jpeg")
        || path.ends_with(".ppm")
        || path.ends_with(".tga")
        || path.ends_with(".hdr")
        || path.ends_with(".exr")
    {
        "texture"
    } else {
        "asset"
    }
    .to_string()
}
