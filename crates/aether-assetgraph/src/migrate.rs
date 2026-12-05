use std::fs;
use std::path::Path;

use aether_core::world_doc::{MeshRef, UnifiedScene};
use aether_diag::codes;
use aether_diag::{Diagnostic, Report};
use serde_json::{Map, Value};

use crate::catalog::{self, Catalog};
use crate::graph::report;
use crate::paths::{self, rel_of};
use crate::scan::is_path_like;

#[derive(Clone, Debug)]
pub struct MigrateReport {
    pub updated: Vec<String>,
    pub unresolved: Vec<String>,
    pub report: Report,
}

pub fn migrate_guids(project: &Path) -> Result<MigrateReport, String> {
    let project_abs = paths::project_abs(project)?;
    if !project_abs.is_dir() {
        return Err(format!("project is not a directory: {}", project.display()));
    }
    let cat = catalog::open(&project_abs)?;
    let mut updated = Vec::new();
    let mut unresolved = Vec::new();
    let mut diagnostics = cat.diagnostics.clone();
    for path in paths::walk_files(&project_abs)? {
        if paths::is_meta(&path) {
            continue;
        }
        let rel = rel_of(&project_abs, &path)?;
        let changed = if rel.ends_with(".scene.json")
            || rel.ends_with(".mat.json")
            || rel.ends_with(".prefab.json")
        {
            migrate_json(&path, &rel, &cat, &mut unresolved)?
        } else if rel.ends_with(".aether") {
            migrate_aether(&path, &rel, &cat, &mut unresolved, &mut diagnostics)?
        } else {
            false
        };
        if changed {
            updated.push(rel);
        }
    }
    unresolved.sort();
    unresolved.dedup();
    for item in &unresolved {
        diagnostics.push(
            Diagnostic::new(
                &codes::REF_UNRESOLVED,
                format!("path reference was not migrated: {item}"),
            )
            .with_span(item.clone())
            .with_fix_args(serde_json::json!({ "path": item })),
        );
    }
    updated.sort();
    Ok(MigrateReport {
        updated,
        unresolved,
        report: report::finish(diagnostics),
    })
}

fn migrate_json(
    path: &Path,
    rel: &str,
    cat: &Catalog,
    unresolved: &mut Vec<String>,
) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {rel}: {e}"))?;
    let mut value: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(err) => {
            unresolved.push(format!("{rel} -> invalid JSON ({err})"));
            return Ok(false);
        }
    };
    let before = unresolved.len();
    let changed = migrate_value(&mut value, cat, rel, unresolved);
    if unresolved.len() == before && !changed {
        return Ok(false);
    }
    if !changed {
        return Ok(false);
    }
    let mut pretty =
        serde_json::to_string_pretty(&value).map_err(|e| format!("cannot serialize {rel}: {e}"))?;
    pretty.push('\n');
    if pretty == text {
        return Ok(false);
    }
    atomic_write(path, pretty.as_bytes())?;
    Ok(true)
}

fn migrate_value(
    value: &mut Value,
    cat: &Catalog,
    owner: &str,
    unresolved: &mut Vec<String>,
) -> bool {
    match value {
        Value::Array(items) => {
            let mut changed = false;
            for item in items {
                changed |= migrate_value(item, cat, owner, unresolved);
            }
            changed
        }
        Value::Object(map) => {
            let mut changed = false;
            let keys: Vec<String> = map.keys().cloned().collect();
            for key in keys {
                if let Some(child) = map.get_mut(&key) {
                    changed |= migrate_value(child, cat, owner, unresolved);
                }
            }
            changed | stamp_guid(map, cat, owner, unresolved)
        }
        _ => false,
    }
}

fn stamp_guid(
    map: &mut Map<String, Value>,
    cat: &Catalog,
    owner: &str,
    unresolved: &mut Vec<String>,
) -> bool {
    if has_guid(map) {
        return false;
    }
    let Some(path) = ref_field(map) else {
        return false;
    };
    if !is_path_like(&path) {
        return false;
    }
    if let Some(id) = cat.resolve(owner, &path) {
        map.insert("guid".to_string(), Value::String(id.to_string()));
        true
    } else {
        unresolved.push(format!("{owner} -> {path}"));
        false
    }
}

fn has_guid(map: &Map<String, Value>) -> bool {
    ["guid", "asset_id"].iter().any(|key| {
        map.get(*key)
            .and_then(|v| v.as_str())
            .is_some_and(|text| !text.is_empty())
    })
}

fn ref_field(map: &Map<String, Value>) -> Option<String> {
    for key in ["path", "asset_path", "clip", "clip_or_preset"] {
        if let Some(text) = map.get(key).and_then(|v| v.as_str()) {
            if !text.is_empty() {
                return Some(text.to_string());
            }
        }
    }
    None
}

fn migrate_aether(
    path: &Path,
    rel: &str,
    cat: &Catalog,
    unresolved: &mut Vec<String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read {rel}: {e}"))?;
    let mut scene = match UnifiedScene::from_aether_text(&text) {
        Ok(scene) => scene,
        Err(err) => {
            diagnostics.push(
                Diagnostic::new(&codes::REF_PARSE, format!("cannot parse {rel}: {err}"))
                    .with_asset(rel),
            );
            return Ok(false);
        }
    };
    // shortcut: .aether audio cannot store a guid (AudioSourceRef has no asset_id, and unknown keys fail parse). Upgrade when world_doc grows an audio asset_id without editing app.rs.
    let changed = fill_scene(&mut scene, cat, rel, unresolved);
    if !changed {
        return Ok(false);
    }
    let next = scene.to_aether_text();
    if next == text {
        return Ok(false);
    }
    atomic_write(path, next.as_bytes())?;
    Ok(true)
}

fn fill_scene(
    scene: &mut UnifiedScene,
    cat: &Catalog,
    owner: &str,
    unresolved: &mut Vec<String>,
) -> bool {
    let mut changed = false;
    for mat in scene.materials.values_mut() {
        let slots: Vec<(String, String)> = mat
            .textures
            .iter()
            .map(|(slot, path)| (slot.clone(), path.clone()))
            .collect();
        for (slot, path) in slots {
            if mat
                .texture_asset_ids
                .get(&slot)
                .is_some_and(|id| !id.is_empty())
            {
                continue;
            }
            if let Some(id) = take_id(cat, owner, &path, unresolved) {
                mat.texture_asset_ids.insert(slot, id);
                changed = true;
            }
        }
    }
    for prefab in scene.prefabs.values_mut() {
        for spec in &mut prefab.entities {
            if let Some(mesh) = spec.mesh.as_mut() {
                changed |= fill_mesh(mesh, cat, owner, unresolved);
            }
        }
    }
    for ent in scene.entities.values_mut() {
        if let Some(mesh) = ent.mesh.as_mut() {
            changed |= fill_mesh(mesh, cat, owner, unresolved);
        }
        if let Some(skel) = ent.skeleton_pose.as_mut() {
            if skel.asset_id.as_ref().is_none_or(|id| id.is_empty()) {
                if let Some(id) = take_id(cat, owner, &skel.skeleton_asset, unresolved) {
                    skel.asset_id = Some(id);
                    changed = true;
                }
            }
        }
        if let Some(decal) = ent.decal.as_mut() {
            if decal.asset_id.as_ref().is_none_or(|id| id.is_empty()) {
                if let Some(path) = decal.texture_path.clone() {
                    if let Some(id) = take_id(cat, owner, &path, unresolved) {
                        decal.asset_id = Some(id);
                        changed = true;
                    }
                }
            }
        }
        if let Some(script) = ent.script.as_mut() {
            if script.asset_id.as_ref().is_none_or(|id| id.is_empty()) {
                if let Some(path) = script.source_path.clone() {
                    if let Some(id) = take_id(cat, owner, &path, unresolved) {
                        script.asset_id = Some(id);
                        changed = true;
                    }
                }
            }
        }
    }
    changed
}

fn fill_mesh(mesh: &mut MeshRef, cat: &Catalog, owner: &str, unresolved: &mut Vec<String>) -> bool {
    if mesh.asset_id.as_ref().is_some_and(|id| !id.is_empty()) {
        return false;
    }
    if let Some(id) = take_id(cat, owner, &mesh.asset_path, unresolved) {
        mesh.asset_id = Some(id);
        true
    } else {
        false
    }
}

fn take_id(cat: &Catalog, owner: &str, path: &str, unresolved: &mut Vec<String>) -> Option<String> {
    if !is_path_like(path) {
        return None;
    }
    if let Some(id) = cat.resolve(owner, path) {
        Some(id.to_string())
    } else {
        unresolved.push(format!("{owner} -> {path}"));
        None
    }
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut tmp_name = path.as_os_str().to_os_string();
    tmp_name.push(".agtmp");
    let tmp = std::path::PathBuf::from(tmp_name);
    fs::write(&tmp, bytes).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("cannot replace {}: {err}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    use aether_core::asset_meta::AssetId;
    use aether_core::world_doc::{AudioSourceRef, MaterialGraphDef, MeshRef, UnifiedScene};
    use std::collections::BTreeMap;

    use super::migrate_guids;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "aether-assetgraph-aether-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_asset(root: &Path, rel: &str, kind: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"x").unwrap();
        let id = AssetId::deterministic_from_path(rel);
        let meta = format!(
            "{{\n  \"schema_version\": 1,\n  \"asset_id\": \"{id}\",\n  \"kind\": \"{kind}\",\n  \"source_hash\": \"0123456789abcdef\"\n}}\n"
        );
        let mut side = path.into_os_string();
        side.push(".aether.meta");
        fs::write(side, meta).unwrap();
    }

    #[test]
    fn path_only_aether_loads_and_migrate_is_idempotent() {
        let tmp = Tmp::new();
        write_asset(&tmp.0, "assets/hero.glb", "mesh");
        write_asset(&tmp.0, "assets/albedo.png", "texture");
        write_asset(&tmp.0, "assets/step.wav", "audio");
        let mut scene = UnifiedScene::new("Room");
        let mid = scene.insert_material(MaterialGraphDef {
            textures: BTreeMap::from([("base_color".to_string(), "assets/albedo.png".to_string())]),
            ..MaterialGraphDef::default()
        });
        let eid = scene.spawn("hero");
        {
            let ent = scene.get_mut(eid).unwrap();
            ent.material = Some(mid);
            ent.mesh = Some(MeshRef {
                asset_path: "assets/hero.glb".to_string(),
                ..MeshRef::default()
            });
            ent.audio = Some(AudioSourceRef {
                clip_or_preset: "assets/step.wav".to_string(),
                ..AudioSourceRef::default()
            });
        }
        let text = scene.to_aether_text();
        UnifiedScene::from_aether_text(&text).expect("path-only scene loads");
        let scene_path = tmp.0.join("scenes/room.aether");
        fs::create_dir_all(scene_path.parent().unwrap()).unwrap();
        fs::write(&scene_path, &text).unwrap();

        let first = migrate_guids(&tmp.0).unwrap();
        assert_eq!(first.updated, vec!["scenes/room.aether".to_string()]);
        let migrated = fs::read(&scene_path).unwrap();
        let parsed =
            UnifiedScene::from_aether_text(std::str::from_utf8(&migrated).unwrap()).unwrap();
        let mesh_id = AssetId::deterministic_from_path("assets/hero.glb").to_string();
        let tex_id = AssetId::deterministic_from_path("assets/albedo.png").to_string();
        let ent = parsed.entities.values().next().unwrap();
        let mesh = ent.mesh.as_ref().unwrap();
        assert_eq!(mesh.asset_path, "assets/hero.glb");
        assert_eq!(mesh.asset_id.as_deref(), Some(mesh_id.as_str()));
        assert_eq!(
            ent.audio.as_ref().unwrap().clip_or_preset,
            "assets/step.wav"
        );
        let mat = parsed.materials.values().next().unwrap();
        assert_eq!(
            mat.textures.get("base_color").map(String::as_str),
            Some("assets/albedo.png")
        );
        assert_eq!(
            mat.texture_asset_ids.get("base_color").map(String::as_str),
            Some(tex_id.as_str())
        );
        let second = migrate_guids(&tmp.0).unwrap();
        assert!(second.updated.is_empty());
        assert_eq!(fs::read(&scene_path).unwrap(), migrated);
    }
}
