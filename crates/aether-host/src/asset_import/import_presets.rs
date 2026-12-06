//! Read `.aether.meta` import settings and apply them in `import_asset`.
//!
//! Reimport is the path that reads `presets/import/*.json` and `_import.json`, then writes
//! the resolved values into the sidecar. Import after that is a function of the sidecar
//! and the source bytes, which is what [`derived_key`](aether_core::import_preset::derived_key)
//! hashes. shortcut: a caller `ImportOptions` field equal to [`ImportOptions::default`]
//! is not an explicit override (the struct cannot tell "unset" from "default"); pass
//! [`ImportRequest::overrides`] when the explicit value is the default.

use super::{import_asset, ImportOptions, ImportedScene};
use aether_core::asset_meta::{AssetMeta, AssetRegistry, ASSET_META_SCHEMA_VERSION};
use aether_core::import_preset::{
    self, builtin_preset, read_object, resolve_layers, setting_values, type_preset_name,
    write_resolved, ImportSettings, ParsedSettings, UpAxis,
};
use aether_diag::codes;
use aether_diag::{Diagnostic, Severity};
use glam::{Mat3, Vec3};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// Explicit preset, asset settings, and overrides for one import or reimport.
#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub options: ImportOptions,
    /// Wins the preset-name chain when non-empty. `hero character` is accepted.
    pub preset: String,
    /// Asset-settings layer. Beats the preset, loses to overrides.
    pub asset_settings: BTreeMap<String, Value>,
    /// Explicit overrides. Beat asset settings, the preset, and stored editor overrides.
    pub overrides: BTreeMap<String, Value>,
}

impl ImportRequest {
    pub fn from_options(options: &ImportOptions) -> Self {
        Self {
            options: options.clone(),
            preset: String::new(),
            asset_settings: BTreeMap::new(),
            overrides: BTreeMap::new(),
        }
    }
}

/// Import options after the sidecar and built-in preset have been applied.
#[derive(Clone, Debug)]
pub struct PreparedImport {
    pub options: ImportOptions,
    pub up_axis: UpAxis,
    pub diagnostics: Vec<Diagnostic>,
}

impl PreparedImport {
    pub fn error_message(&self) -> Option<String> {
        self.diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .map(|d| d.to_string())
    }
}

/// Scene plus the sidecar reimport wrote.
#[derive(Clone, Debug)]
pub struct ReimportResult {
    pub scene: ImportedScene,
    pub meta: AssetMeta,
    pub diagnostics: Vec<Diagnostic>,
}

impl ImportOptions {
    /// Options for `meta`, using built-in presets for fields the sidecar leaves out.
    /// Non-default fields on `self` win.
    pub fn from_meta(&self, meta: &AssetMeta) -> Result<ImportOptions, String> {
        let prepared = prepared_from_stored(self, Some(meta), None)?;
        match prepared.error_message() {
            Some(message) => Err(message),
            None => Ok(prepared.options),
        }
    }
}

pub fn bind_stored(path: &Path, options: &ImportOptions) -> Result<PreparedImport, String> {
    let meta = read_sidecar(path)?;
    prepared_from_stored(options, meta.as_ref(), Some(path))
}

/// Reimport `path`, keep editor overrides, and write the resolved sidecar.
pub fn reimport_asset(path: &Path, options: &ImportOptions) -> Result<ReimportResult, String> {
    reimport_asset_with(path, &ImportRequest::from_options(options))
}

pub fn reimport_asset_with(path: &Path, request: &ImportRequest) -> Result<ReimportResult, String> {
    if !path.is_file() {
        return Err(format!("asset path does not exist: {}", path.display()));
    }
    let bytes = fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let sidecar = AssetRegistry::sidecar_path(path);
    let mut diagnostics = Vec::new();
    let migrated_from = if sidecar.is_file() {
        let existing = AssetRegistry::validate_meta_file(&sidecar)?;
        (existing.schema_version < ASSET_META_SCHEMA_VERSION).then_some(existing.schema_version)
    } else {
        None
    };
    let mut meta = AssetRegistry::load_or_create_meta(path, kind_for(path, None), None)?;
    if let Some(from) = migrated_from {
        diagnostics.push(
            Diagnostic::new(
                &codes::META_MIGRATED,
                format!("migrated .aether.meta schema {from} to {ASSET_META_SCHEMA_VERSION}"),
            )
            .with_asset(path.display().to_string()),
        );
    }
    let old_source = read_object(&meta.import_settings, "source_values");
    let parsed = resolve_on_disk(path, request, &meta, &mut diagnostics)?;
    if parsed.faults.iter().any(|f| f.error) {
        return Err(fault_diagnostics(path, &parsed)[0].to_string());
    }
    diagnostics.extend(override_diagnostics(path, &old_source, &parsed));
    diagnostics.extend(fault_diagnostics(path, &parsed));
    let asset_layer = merged_asset_layer(&meta, request);
    meta.import_settings
        .insert("asset_settings".to_string(), object_value(&asset_layer));
    write_resolved(&mut meta.import_settings, &parsed);
    meta.source_hash = AssetRegistry::compute_source_hash(&bytes);
    AssetRegistry::write_meta_file(&sidecar, &meta)?;
    let opts = ImportOptions {
        normalize_extent: request.options.normalize_extent,
        ..ImportOptions::default()
    };
    let scene = import_asset(path, &opts)?;
    Ok(ReimportResult {
        scene,
        meta,
        diagnostics,
    })
}

/// Rotate positions and normals into Y-up. Uniform scale has already been applied.
///
/// shortcut: bind pose and joint rotations are left alone; rotate those when a skinned
/// X-up or Z-up asset is imported.
pub fn apply_up_axis(scene: &mut ImportedScene, up: UpAxis) {
    // Native binary FBX is already metres and Y-up. A Z-up preset must not rotate it again.
    if scene.format == "fbx_binary" {
        if up != UpAxis::Y {
            scene
                .conversions_applied
                .push("fbx_preset_up_axis_skipped".into());
        }
        return;
    }
    let rot = match up {
        UpAxis::Y => return,
        UpAxis::Z => Mat3::from_rotation_x(-std::f32::consts::FRAC_PI_2),
        UpAxis::X => Mat3::from_rotation_z(std::f32::consts::FRAC_PI_2),
    };
    for part in &mut scene.parts {
        for v in &mut part.mesh.vertices {
            v.position = rot.mul_vec3(Vec3::from_array(v.position)).to_array();
            let n = rot.mul_vec3(Vec3::from_array(v.normal));
            v.normal = n.try_normalize().unwrap_or(Vec3::Y).to_array();
        }
    }
    if scene.parts.is_empty() {
        return;
    }
    let (min, max, _, _) = super::compute_scene_stats(&scene.parts);
    scene.bounds_min = min;
    scene.bounds_max = max;
}

fn prepared_from_stored(
    options: &ImportOptions,
    meta: Option<&AssetMeta>,
    path: Option<&Path>,
) -> Result<PreparedImport, String> {
    let kind = meta
        .map(|m| m.kind.as_str())
        .filter(|k| !k.trim().is_empty())
        .unwrap_or_else(|| path.map(kind_for_path).unwrap_or("mesh"));
    let map = meta.map(|m| &m.import_settings);
    let empty = BTreeMap::new();
    let mut parsed = import_preset::effective_stored(kind, map.unwrap_or(&empty));
    let caller = caller_overrides(options);
    if !caller.is_empty() {
        let layered = resolve_layers(&parsed.settings, &empty, &empty, &caller);
        parsed.faults.extend(layered.faults);
        parsed.settings = layered.settings;
    }
    let asset = path.map(|p| p.display().to_string()).unwrap_or_default();
    let diagnostics = fault_diagnostics_owned(asset, &parsed);
    Ok(PreparedImport {
        options: options_from_settings(options, &parsed.settings),
        up_axis: parsed.settings.up_axis,
        diagnostics,
    })
}

fn resolve_on_disk(
    path: &Path,
    request: &ImportRequest,
    meta: &AssetMeta,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<ParsedSettings, String> {
    let kind = kind_for(path, Some(meta));
    let folder = read_folder_overlay(path);
    let mut folder_map = folder.unwrap_or_default();
    let folder_preset = folder_map
        .remove("preset")
        .and_then(|v| v.as_str().map(|s| s.to_string()));
    let asset_layer = merged_asset_layer(meta, request);
    let mut overrides = read_object(&meta.import_settings, "overrides");
    for (k, v) in &request.overrides {
        overrides.insert(k.clone(), v.clone());
    }
    for (k, v) in caller_overrides(&request.options) {
        overrides.insert(k, v);
    }
    let preset_name =
        choose_preset_name(path, request, &asset_layer, folder_preset.as_deref(), kind);
    let preset = load_preset(path, &preset_name, kind, diagnostics);
    let mut parsed = resolve_layers(&preset, &folder_map, &asset_layer, &overrides);
    if parsed.settings.preset.is_empty() {
        parsed.settings.preset = preset_name;
    }
    Ok(parsed)
}

fn choose_preset_name(
    path: &Path,
    request: &ImportRequest,
    asset: &BTreeMap<String, Value>,
    folder_preset: Option<&str>,
    kind: &str,
) -> String {
    let named = |value: &Value| {
        value.as_str().and_then(|s| {
            let name = import_preset::canonical_preset_name(s);
            (!name.is_empty()).then_some(name)
        })
    };
    if let Some(name) = (!request.preset.trim().is_empty())
        .then(|| import_preset::canonical_preset_name(&request.preset))
    {
        return name;
    }
    if let Some(name) = request.overrides.get("preset").and_then(named) {
        return name;
    }
    if let Some(name) = request.asset_settings.get("preset").and_then(named) {
        return name;
    }
    if let Some(name) = asset.get("preset").and_then(named) {
        return name;
    }
    if let Some(name) = folder_preset.and_then(|s| named(&Value::String(s.to_string()))) {
        return name;
    }
    if let Some(name) = project_default_preset(path) {
        return name;
    }
    type_preset_name(kind).to_string()
}

fn project_default_preset(path: &Path) -> Option<String> {
    let root = project_root(path)?;
    let text = fs::read_to_string(root.join("presets/import/default.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("preset")
        .and_then(|v| v.as_str())
        .map(import_preset::canonical_preset_name)
        .filter(|s| !s.is_empty())
}

fn load_preset(
    path: &Path,
    name: &str,
    kind: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> ImportSettings {
    let asset = path.display().to_string();
    if let Some(root) = project_root(path) {
        let file = root.join("presets/import").join(format!("{name}.json"));
        if file.is_file() {
            match fs::read_to_string(&file).and_then(|text| {
                import_preset::parse_preset_json(&text).map_err(std::io::Error::other)
            }) {
                Ok(mut settings) => {
                    settings.preset = name.to_string();
                    return settings;
                }
                Err(err) => {
                    diagnostics.push(
                        Diagnostic::new(
                            &codes::PRESET_UNREADABLE,
                            format!(
                                "preset '{name}' could not be read ({err}); using the built-in"
                            ),
                        )
                        .with_asset(asset.clone()),
                    );
                }
            }
        }
    }
    match builtin_preset(name) {
        Some(mut settings) => {
            settings.preset = name.to_string();
            settings
        }
        None => {
            diagnostics.push(
                Diagnostic::new(
                    &codes::UNKNOWN_PRESET,
                    format!("unknown import preset '{name}'; using the type default"),
                )
                .with_asset(asset),
            );
            let mut fallback = builtin_preset(type_preset_name(kind))
                .unwrap_or_else(|| builtin_preset("mesh").expect("mesh preset"));
            fallback.preset = name.to_string();
            fallback
        }
    }
}

fn merged_asset_layer(meta: &AssetMeta, request: &ImportRequest) -> BTreeMap<String, Value> {
    let mut asset = if meta.import_settings.contains_key("asset_settings") {
        read_object(&meta.import_settings, "asset_settings")
    } else {
        read_object(&meta.import_settings, "source_values")
    };
    for (k, v) in &request.asset_settings {
        asset.insert(k.clone(), v.clone());
    }
    asset
}

fn caller_overrides(options: &ImportOptions) -> BTreeMap<String, Value> {
    let defaults = ImportOptions::default();
    let mut map = BTreeMap::new();
    if (options.scale - defaults.scale).abs() > 1e-6 {
        map.insert("scale".to_string(), Value::from(options.scale));
    }
    if options.flip_normal_y != defaults.flip_normal_y {
        map.insert("flip_green".to_string(), Value::Bool(options.flip_normal_y));
    }
    if options.convention != defaults.convention {
        map.insert(
            "channel_convention".to_string(),
            Value::String(options.convention.as_str().to_string()),
        );
    }
    if options.max_texture_dim != defaults.max_texture_dim {
        map.insert(
            "tex_max_px".to_string(),
            Value::from(options.max_texture_dim),
        );
    }
    map
}

fn options_from_settings(base: &ImportOptions, settings: &ImportSettings) -> ImportOptions {
    let mut out = base.clone();
    out.scale = settings.scale;
    out.flip_normal_y = settings.flip_green;
    out.convention = super::ChannelConvention::parse(Some(&settings.channel_convention));
    out.max_texture_dim = settings.tex_max_px;
    out.normalize_extent = base.normalize_extent;
    out
}

fn override_diagnostics(
    path: &Path,
    old_source: &BTreeMap<String, Value>,
    parsed: &ParsedSettings,
) -> Vec<Diagnostic> {
    if old_source.is_empty() {
        return Vec::new();
    }
    let new_source = setting_values(&parsed.source);
    let asset = path.display().to_string();
    let mut out = Vec::new();
    for (field, override_value) in &parsed.settings.overrides {
        let Some(old_value) = old_source.get(field) else {
            continue;
        };
        let new_value = new_source.get(field);
        if Some(old_value) != new_value && Some(override_value) != new_value {
            out.push(
                Diagnostic::new(
                    &codes::IMPORT_OVERRIDE,
                    format!("reimport kept override '{field}'; the source value changed under it"),
                )
                .with_asset(asset.clone())
                .with_span(field.clone())
                .with_fix_args(serde_json::json!({
                    "field": field,
                    "override": override_value,
                    "was": old_value,
                    "source": new_value,
                })),
            );
        }
    }
    out
}

fn fault_diagnostics(path: &Path, parsed: &ParsedSettings) -> Vec<Diagnostic> {
    fault_diagnostics_owned(path.display().to_string(), parsed)
}

fn fault_diagnostics_owned(asset: String, parsed: &ParsedSettings) -> Vec<Diagnostic> {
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

fn read_sidecar(path: &Path) -> Result<Option<AssetMeta>, String> {
    if path.is_dir() {
        return Ok(None);
    }
    let sidecar = AssetRegistry::sidecar_path(path);
    if !sidecar.is_file() {
        return Ok(None);
    }
    AssetRegistry::validate_meta_file(&sidecar).map(Some)
}

fn kind_for<'a>(path: &Path, meta: Option<&'a AssetMeta>) -> &'a str {
    if let Some(meta) = meta {
        if !meta.kind.trim().is_empty() {
            return meta.kind.as_str();
        }
    }
    kind_for_path(path)
}

fn kind_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "exr" | "webp" | "ktx2" => "texture",
        "wav" | "flac" | "ogg" | "opus" => "audio",
        "map" | "ldtk" | "tmj" | "tmx" => "level",
        _ => "mesh",
    }
}

fn project_root(path: &Path) -> Option<PathBuf> {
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

fn read_folder_overlay(path: &Path) -> Option<BTreeMap<String, Value>> {
    let start = path.parent()?;
    let stop = project_root(path);
    let mut dir = start.to_path_buf();
    loop {
        let file = dir.join("_import.json");
        if file.is_file() {
            let text = fs::read_to_string(&file).ok()?;
            let value: Value = serde_json::from_str(&text).ok()?;
            let obj = value.as_object()?;
            return Some(obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        }
        if stop.as_ref().is_none_or(|root| &dir == root) || !dir.pop() {
            return None;
        }
    }
}

fn object_value(map: &BTreeMap<String, Value>) -> Value {
    let obj: Map<String, Value> = map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    Value::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_import::import_asset;
    use aether_core::import_preset::{derived_key, read_object, set_import_override};

    const TRI: &str = "v 1 0 0\nv 0 1 0\nv 0 0 1\nf 1 2 3\n";

    struct Temp {
        path: PathBuf,
    }

    impl Temp {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "aether-c4-{name}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn first_pos(scene: &ImportedScene) -> [f32; 3] {
        scene.parts[0].mesh.vertices[0].position
    }

    #[test]
    fn same_source_and_meta_keep_the_same_output_and_derived_key() {
        let dir = Temp::new("stable");
        let obj = dir.path.join("tri.obj");
        fs::write(&obj, TRI).unwrap();
        let mut settings = BTreeMap::new();
        settings.insert("scale".to_string(), Value::from(2.0));
        settings.insert("up_axis".to_string(), Value::from("Z"));
        let meta = AssetRegistry::load_or_create_meta(&obj, "mesh", Some(settings)).unwrap();
        let bytes = fs::read(&obj).unwrap();
        let key = derived_key(&meta, &bytes);
        assert_eq!(key, derived_key(&meta, &bytes));
        let a = import_asset(&obj, &ImportOptions::default()).unwrap();
        let b = import_asset(&obj, &ImportOptions::default()).unwrap();
        assert_eq!(first_pos(&a), first_pos(&b));
        let z_up = a.parts[0].mesh.vertices[2].position;
        assert!(
            (z_up[0]).abs() < 1e-4 && (z_up[1] - 2.0).abs() < 1e-4 && z_up[2].abs() < 1e-4,
            "Z-up (0,0,1) scaled by 2 lands on Y, got {z_up:?}"
        );
        let mut other = meta.clone();
        other.asset_id = aether_core::asset_meta::AssetId::new_v4();
        assert_eq!(key, derived_key(&other, &bytes));
    }

    #[test]
    fn reimport_keeps_override_and_emits_0301() {
        let dir = Temp::new("reimport");
        let obj = dir.path.join("tri.obj");
        fs::write(&obj, TRI).unwrap();
        let mut settings = BTreeMap::new();
        settings.insert("scale".to_string(), Value::from(1.0));
        let mut meta = AssetRegistry::load_or_create_meta(&obj, "mesh", Some(settings)).unwrap();
        let id = meta.asset_id;
        set_import_override(&mut meta, "scale", Value::from(2.0)).unwrap();
        let sidecar = AssetRegistry::sidecar_path(&obj);
        AssetRegistry::write_meta_file(&sidecar, &meta).unwrap();
        fs::write(&obj, format!("# rev\n{TRI}")).unwrap();
        let mut request = ImportRequest::from_options(&ImportOptions::default());
        request
            .asset_settings
            .insert("scale".to_string(), Value::from(4.0));
        let result = reimport_asset_with(&obj, &request).unwrap();
        assert_eq!(result.meta.asset_id, id);
        assert!(
            result.diagnostics.iter().any(|d| d.code == "AE-IMP-0301"),
            "{:?}",
            result.diagnostics
        );
        assert!(
            (first_pos(&result.scene)[0] - 2.0).abs() < 1e-4,
            "{:?}",
            first_pos(&result.scene)
        );
        let again = import_asset(&obj, &ImportOptions::default()).unwrap();
        assert_eq!(first_pos(&again), first_pos(&result.scene));
        let overrides = read_object(&result.meta.import_settings, "overrides");
        assert_eq!(overrides.get("scale"), Some(&Value::from(2.0)));
    }

    #[test]
    fn reimport_reads_project_preset_and_folder_file() {
        let dir = Temp::new("preset");
        fs::create_dir_all(dir.path.join("presets/import")).unwrap();
        fs::write(
            dir.path.join("presets/import/prop.json"),
            r#"{"preset":"prop","scale":7.0,"up_axis":"Y","flip_green":false,"channel_convention":"gltf","lods":[1.0],"collision":"box","uv2":false,"tex_max_px":2048,"compress":"bc7","srgb":null}"#,
        )
        .unwrap();
        let models = dir.path.join("models");
        fs::create_dir_all(&models).unwrap();
        fs::write(models.join("_import.json"), r#"{"preset":"prop"}"#).unwrap();
        let obj = models.join("tri.obj");
        fs::write(&obj, TRI).unwrap();
        let result = reimport_asset(&obj, &ImportOptions::default()).unwrap();
        assert!(
            (first_pos(&result.scene)[0] - 7.0).abs() < 1e-4,
            "{:?}",
            first_pos(&result.scene)
        );
        assert_eq!(
            result
                .meta
                .import_settings
                .get("preset")
                .and_then(|v| v.as_str()),
            Some("prop")
        );
    }

    #[test]
    fn v1_sidecar_migrates_on_reimport() {
        let dir = Temp::new("migrate");
        let obj = dir.path.join("tri.obj");
        fs::write(&obj, TRI).unwrap();
        let id = aether_core::asset_meta::AssetId::new_v4();
        let sidecar = AssetRegistry::sidecar_path(&obj);
        fs::write(
            &sidecar,
            format!(
                r#"{{"schema_version":1,"asset_id":"{id}","kind":"mesh","source_hash":"deadbeef12345678","import_settings":{{"scale":1.0,"color_space":"linear"}}}}"#
            ),
        )
        .unwrap();
        let result = reimport_asset(&obj, &ImportOptions::default()).unwrap();
        assert_eq!(result.meta.schema_version, ASSET_META_SCHEMA_VERSION);
        assert_eq!(result.meta.asset_id, id);
        assert_eq!(
            result
                .meta
                .import_settings
                .get("color_space")
                .and_then(|v| v.as_str()),
            Some("linear")
        );
        assert!(result.diagnostics.iter().any(|d| d.code == "AE-IMP-0305"));
    }
}
