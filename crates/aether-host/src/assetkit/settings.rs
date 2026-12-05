//! Effective import settings and the layer that won each field.
//!
//! Precedence matches `aether_core::import_preset`: override, asset settings,
//! folder `_import.json`, preset, type default. `derived_key` hashes the sidecar
//! (or the type default when there is no sidecar), not the path.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use aether_core::asset_meta::{AssetId, AssetMeta, AssetRegistry, ASSET_META_SCHEMA_VERSION};
use aether_core::import_preset::{
    self, builtin_preset, canonical_preset_name, derived_key, effective_stored, read_object,
    setting_values, type_preset_name, ImportSettings, SETTING_KEYS,
};
use crate::assetkit::rel_json;
use aether_diag::codes;
use aether_diag::Diagnostic;
use serde::Serialize;
use serde_json::Value;

/// One effective field and the layer that supplied it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SettingRow {
    /// `SETTING_KEYS` name.
    pub field: String,
    /// Effective value. `null` when the preset leaves `srgb` unset.
    pub value: Value,
    /// `override`, `asset`, `folder`, `preset`, or `default`.
    pub source: String,
}

/// Sidecar view used by inspect and by a dry-run import.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// Meta `kind` (`mesh`, `texture`, `audio`, `level`).
    pub kind: String,
    /// Fields in [`SETTING_KEYS`] order.
    pub settings: Vec<SettingRow>,
    /// Lowercase hex [`derived_key`].
    pub derived_key: String,
    /// Preset and setting faults. Warnings do not fail inspect.
    pub diagnostics: Vec<Diagnostic>,
}

/// Read `path`'s sidecar (if any) and resolve settings. Does not write.
pub fn resolve(path: &Path) -> Result<Resolved, String> {
    let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
    let meta = read_meta(path)?;
    let kind = kind_of(path, meta.as_ref());
    let map = meta
        .as_ref()
        .map(|m| m.import_settings.clone())
        .unwrap_or_default();
    let parsed = effective_stored(&kind, &map);
    let values = setting_values(&parsed.settings);
    let folder = folder_overlay(path);
    let preset_name = choose_preset(meta.as_ref(), &folder, path, &kind);
    let (preset_values, mut diagnostics) = preset_values(path, &preset_name, &kind);
    diagnostics.extend(faults(path, &parsed));
    let overrides = read_object(&map, "overrides");
    let asset = read_object(&map, "asset_settings");
    let defaults =
        setting_values(&builtin_preset(type_preset_name(&kind)).unwrap_or_else(mesh_fallback));
    let mut settings = Vec::with_capacity(SETTING_KEYS.len());
    for key in SETTING_KEYS {
        let value = values.get(*key).cloned().unwrap_or(Value::Null);
        let source = source_of(
            key,
            &value,
            &overrides,
            &asset,
            &folder,
            &preset_values,
            &defaults,
        );
        settings.push(SettingRow {
            field: (*key).to_string(),
            value,
            source,
        });
    }
    let key_meta = meta.clone().unwrap_or_else(|| synthetic(&kind, &bytes));
    Ok(Resolved {
        kind,
        settings,
        derived_key: crate::assetkit::hex32(&derived_key(&key_meta, &bytes)),
        diagnostics,
    })
}

fn read_meta(path: &Path) -> Result<Option<AssetMeta>, String> {
    let sidecar = AssetRegistry::sidecar_path(path);
    if !sidecar.is_file() {
        return Ok(None);
    }
    AssetRegistry::validate_meta_file(&sidecar).map(Some)
}

fn synthetic(kind: &str, bytes: &[u8]) -> AssetMeta {
    AssetMeta {
        schema_version: ASSET_META_SCHEMA_VERSION,
        asset_id: AssetId::deterministic_from_path("aether-assetkit-unbound"),
        kind: kind.to_string(),
        source_hash: AssetRegistry::compute_source_hash(bytes),
        import_settings: BTreeMap::new(),
        ai_provenance: None,
    }
}

fn mesh_fallback() -> ImportSettings {
    builtin_preset("mesh").expect("mesh preset")
}

fn kind_of(path: &Path, meta: Option<&AssetMeta>) -> String {
    if let Some(meta) = meta {
        if !meta.kind.trim().is_empty() {
            return meta.kind.clone();
        }
    }
    match crate::assetkit::ext_of(path).as_str() {
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "exr" | "webp" | "ktx2" | "ppm" => {
            "texture".to_string()
        }
        "wav" | "flac" | "ogg" | "opus" => "audio".to_string(),
        "map" | "ldtk" | "tmj" | "tmx" => "level".to_string(),
        "mtl" => "material".to_string(),
        _ => "mesh".to_string(),
    }
}

fn source_of(
    key: &str,
    value: &Value,
    overrides: &BTreeMap<String, Value>,
    asset: &BTreeMap<String, Value>,
    folder: &BTreeMap<String, Value>,
    preset: &BTreeMap<String, Value>,
    defaults: &BTreeMap<String, Value>,
) -> String {
    if same_layer(overrides, key, value) {
        "override".to_string()
    } else if same_layer(asset, key, value) {
        "asset".to_string()
    } else if same_layer(folder, key, value) {
        "folder".to_string()
    } else if preset.get(key) != defaults.get(key) && same_value(preset.get(key), Some(value)) {
        "preset".to_string()
    } else if same_value(defaults.get(key), Some(value)) {
        "default".to_string()
    } else {
        "preset".to_string()
    }
}

fn same_layer(layer: &BTreeMap<String, Value>, key: &str, value: &Value) -> bool {
    layer.get(key).is_some_and(|v| same_json(v, value))
}

fn same_value(layer: Option<&Value>, value: Option<&Value>) -> bool {
    match (layer, value) {
        (Some(a), Some(b)) => same_json(a, b),
        _ => false,
    }
}

fn same_json(a: &Value, b: &Value) -> bool {
    a == b || (a.as_f64().is_some() && a.as_f64() == b.as_f64())
}

fn choose_preset(
    meta: Option<&AssetMeta>,
    folder: &BTreeMap<String, Value>,
    path: &Path,
    kind: &str,
) -> String {
    let named = |value: &Value| {
        value
            .as_str()
            .map(canonical_preset_name)
            .filter(|s| !s.is_empty())
    };
    if let Some(meta) = meta {
        let overrides = read_object(&meta.import_settings, "overrides");
        if let Some(name) = overrides.get("preset").and_then(named) {
            return name;
        }
        let asset = read_object(&meta.import_settings, "asset_settings");
        if let Some(name) = asset.get("preset").and_then(named) {
            return name;
        }
        if let Some(name) = meta.import_settings.get("preset").and_then(named) {
            return name;
        }
    }
    if let Some(name) = folder.get("preset").and_then(named) {
        return name;
    }
    if let Some(root) = find_preset_root(path) {
        if let Some(doc) = read_object_file(&root.join("presets/import/default.json")) {
            if let Some(name) = doc.get("preset").and_then(named) {
                return name;
            }
        }
    }
    type_preset_name(kind).to_string()
}

fn preset_values(
    path: &Path,
    name: &str,
    kind: &str,
) -> (BTreeMap<String, Value>, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let asset = rel_json(&path);
    if let Some(root) = find_preset_root(path) {
        let file = root.join("presets/import").join(format!("{name}.json"));
        if file.is_file() {
            match fs::read_to_string(&file).map_err(|err| err.to_string()) {
                Ok(text) => match import_preset::parse_preset_json(&text) {
                    Ok(mut settings) => {
                        settings.preset = name.to_string();
                        return (setting_values(&settings), diagnostics);
                    }
                    Err(err) => diagnostics.push(
                        Diagnostic::new(
                            &codes::PRESET_UNREADABLE,
                            format!(
                                "preset '{name}' could not be read ({err}); using the built-in"
                            ),
                        )
                        .with_asset(asset.clone()),
                    ),
                },
                Err(err) => diagnostics.push(
                    Diagnostic::new(
                        &codes::PRESET_UNREADABLE,
                        format!("preset '{name}' could not be read ({err}); using the built-in"),
                    )
                    .with_asset(asset.clone()),
                ),
            }
        }
    }
    match builtin_preset(name) {
        Some(settings) => (setting_values(&settings), diagnostics),
        None => {
            diagnostics.push(
                Diagnostic::new(
                    &codes::UNKNOWN_PRESET,
                    format!("unknown import preset '{name}'; using the type default"),
                )
                .with_asset(asset),
            );
            let fallback = builtin_preset(type_preset_name(kind)).unwrap_or_else(mesh_fallback);
            (setting_values(&fallback), diagnostics)
        }
    }
}

fn faults(path: &Path, parsed: &import_preset::ParsedSettings) -> Vec<Diagnostic> {
    let asset = rel_json(&path);
    parsed
        .faults
        .iter()
        .map(|fault| {
            let info = if fault.field == "preset" && !fault.error {
                &codes::UNKNOWN_PRESET
            } else {
                &codes::BAD_IMPORT_SETTING
            };
            Diagnostic::new(
                info,
                format!("import setting '{}': {}", fault.field, fault.message),
            )
            .with_asset(asset.clone())
            .with_span(fault.field.clone())
        })
        .collect()
}

fn folder_overlay(path: &Path) -> BTreeMap<String, Value> {
    let Some(start) = path.parent() else {
        return BTreeMap::new();
    };
    let stop = find_preset_root(path);
    let mut dir = start.to_path_buf();
    loop {
        if let Some(doc) = read_object_file(&dir.join("_import.json")) {
            return doc;
        }
        if stop.as_ref().is_some_and(|root| &dir == root) || !dir.pop() {
            return BTreeMap::new();
        }
    }
}

fn find_preset_root(path: &Path) -> Option<PathBuf> {
    let mut dir = if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()?.to_path_buf()
    };
    loop {
        if dir.join("presets/import").is_dir() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

fn read_object_file(path: &Path) -> Option<BTreeMap<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let obj = value.as_object()?;
    Some(obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// Kind string for a path with no sidecar. Used by plan.
pub fn kind_for_path(path: &Path) -> String {
    kind_of(path, None)
}
