//! Unified read model over [`AssetRegistry`] and `Content/library.json`.
//!
//! shortcut: the content registry is the index `ContentLibrary::save_index` writes.
//! Linking `aether-host` to iterate `ContentLibrary` pulls wgpu. Upgrade when this
//! crate already links the host and `entries()` is public.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use aether_core::asset_meta::{AssetId, AssetRegistry};
use aether_diag::codes;
use aether_diag::Diagnostic;
use serde::Deserialize;

use crate::paths::{self, rel_of, walk_files};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRecord {
    pub id: AssetId,
    pub path: String,
    pub kind: String,
    pub sources: Vec<String>,
    pub content_id: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ContentLink {
    pub owner: String,
    pub target: String,
}

pub struct Catalog {
    pub registry: AssetRegistry,
    pub assets: Vec<AssetRecord>,
    pub by_path: BTreeMap<String, AssetId>,
    pub links: Vec<ContentLink>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Catalog {
    pub fn contains(&self, id: AssetId) -> bool {
        self.registry.get_meta(id).is_some()
    }

    pub fn resolve(&self, owner_rel: &str, raw: &str) -> Option<AssetId> {
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with("primitive:") || raw.starts_with("data:") {
            return None;
        }
        if let Some(rest) = raw.strip_prefix("content:") {
            let id = rest.split_once('#').map(|(id, _)| id).unwrap_or(rest);
            let path = content_rel(id)?;
            return self.by_path.get(&path).copied();
        }
        if let Some(rel) = paths::norm_rel(raw) {
            if let Some(id) = self.by_path.get(&rel) {
                return Some(*id);
            }
        }
        let joined = paths::join_rel(&paths::parent_rel(owner_rel), raw)?;
        self.by_path.get(&joined).copied()
    }
}

pub fn open(project: &Path) -> Result<Catalog, String> {
    let project_abs = paths::project_abs(project)?;
    if !project_abs.is_dir() {
        return Err(format!("project is not a directory: {}", project.display()));
    }
    let mut registry = AssetRegistry::new();
    let mut assets = Vec::new();
    let mut by_path = BTreeMap::new();
    let mut diagnostics = Vec::new();
    let mut seen: BTreeMap<AssetId, String> = BTreeMap::new();

    let mut metas = Vec::new();
    for path in walk_files(&project_abs)? {
        if paths::is_meta(&path) {
            metas.push(path);
        }
    }
    for meta_path in metas {
        let Some(asset_path) = AssetRegistry::asset_path_from_sidecar(&meta_path) else {
            continue;
        };
        let rel = match rel_of(&project_abs, &asset_path) {
            Ok(rel) => rel,
            Err(err) => {
                diagnostics.push(parse_diag(&meta_path.display().to_string(), &err));
                continue;
            }
        };
        let meta = match AssetRegistry::validate_meta_file(&meta_path) {
            Ok(meta) => meta,
            Err(err) => {
                diagnostics.push(parse_diag(&rel, &err));
                continue;
            }
        };
        if let Some(first) = seen.get(&meta.asset_id) {
            diagnostics.push(
                Diagnostic::new(
                    &codes::REF_DUPLICATE,
                    format!("asset id {} is also {first}", meta.asset_id),
                )
                .with_asset(rel)
                .with_span(meta.asset_id.to_string()),
            );
            continue;
        }
        seen.insert(meta.asset_id, rel.clone());
        let id = meta.asset_id;
        let kind = meta.kind.clone();
        registry.register(&asset_path, meta);
        by_path.insert(rel.clone(), id);
        assets.push(AssetRecord {
            id,
            path: rel,
            kind,
            sources: vec!["asset_meta".to_string()],
            content_id: None,
        });
    }

    let mut links = Vec::new();
    if let Err(err) = join_content(
        &project_abs,
        &mut assets,
        &by_path,
        &mut links,
        &mut diagnostics,
    ) {
        diagnostics.push(parse_diag("Content/library.json", &err));
    }
    for asset in &mut assets {
        asset.sources.sort();
        asset.sources.dedup();
    }
    assets.sort_by_key(|asset| asset.id.to_string());
    Ok(Catalog {
        registry,
        assets,
        by_path,
        links,
        diagnostics,
    })
}

fn join_content(
    project_abs: &Path,
    assets: &mut [AssetRecord],
    by_path: &BTreeMap<String, AssetId>,
    links: &mut Vec<ContentLink>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), String> {
    let index = project_abs.join("Content").join("library.json");
    if !index.is_file() {
        return Ok(());
    }
    let text =
        fs::read_to_string(&index).map_err(|e| format!("cannot read {}: {e}", index.display()))?;
    let file: IndexFile =
        serde_json::from_str(&text).map_err(|e| format!("Content/library.json is damaged: {e}"))?;
    let mut by_rel: BTreeMap<String, usize> = BTreeMap::new();
    for (i, asset) in assets.iter().enumerate() {
        by_rel.insert(asset.path.clone(), i);
    }
    for entry in file.entries {
        let Some(rel) = content_rel(&entry.id) else {
            diagnostics.push(
                Diagnostic::new(
                    &codes::REF_UNKEYED,
                    format!("content id '{}' is not a project path", entry.id),
                )
                .with_asset(entry.id),
            );
            continue;
        };
        let Some(&idx) = by_rel.get(&rel) else {
            diagnostics.push(
                Diagnostic::new(
                    &codes::REF_UNKEYED,
                    format!("content entry '{rel}' has no .aether.meta UUID"),
                )
                .with_asset(rel),
            );
            continue;
        };
        if by_path.get(&rel).is_none() {
            continue;
        }
        assets[idx].sources.push("content".to_string());
        assets[idx].content_id = Some(entry.id);
        for part in entry.parts {
            for target in part.textures.values() {
                let Some(id) = target.strip_prefix("content:") else {
                    continue;
                };
                let id = id.split_once('#').map(|(id, _)| id).unwrap_or(id);
                let Some(target_rel) = content_rel(id) else {
                    continue;
                };
                links.push(ContentLink {
                    owner: rel.clone(),
                    target: target_rel,
                });
            }
        }
    }
    Ok(())
}

fn content_rel(id: &str) -> Option<String> {
    if id.is_empty()
        || id.contains(':')
        || id.starts_with('/')
        || id.contains('\\')
        || id.split('/').any(|p| p.is_empty() || p == "." || p == "..")
    {
        return None;
    }
    paths::norm_rel(&format!("Content/{id}"))
}

fn parse_diag(asset: &str, err: &str) -> Diagnostic {
    Diagnostic::new(&codes::REF_PARSE, err).with_asset(asset)
}

#[derive(Deserialize)]
struct IndexFile {
    #[serde(default)]
    entries: Vec<ContentRow>,
}

#[derive(Deserialize)]
struct ContentRow {
    id: String,
    #[serde(default)]
    parts: Vec<PartRow>,
}

#[derive(Deserialize)]
struct PartRow {
    #[serde(default)]
    textures: BTreeMap<String, String>,
}
