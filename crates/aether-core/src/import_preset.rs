//! Import presets, reimport overrides, and the cook `derived_key`.
//!
//! Value precedence, first match wins: explicit override, asset settings, preset, type default.
//! `derived_key` hashes the stored settings and the source bytes. It does not read the
//! filesystem. Preset JSON on disk is copied into the meta by reimport; until then the
//! built-in table fills gaps. shortcut: edited `presets/import/*.json` moves the key only
//! after reimport writes those values into the sidecar.

use crate::asset_meta::{AssetMeta, ASSET_META_SCHEMA_VERSION};
use serde_json::{Number, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Bump when the same settings start producing different imported bytes.
pub const IMPORTER_VERSION: u32 = 1;

const LAYER_KEYS: &[&str] = &["asset_settings", "overrides", "source_values"];

/// Keys the importer and the cook key understand. Unknown keys stay as extras (`color_space`).
pub const SETTING_KEYS: &[&str] = &[
    "preset",
    "scale",
    "up_axis",
    "flip_green",
    "channel_convention",
    "lods",
    "collision",
    "uv2",
    "tex_max_px",
    "compress",
    "srgb",
];

const PRESET_FILES: &[&str] = &[
    "mesh",
    "texture",
    "audio",
    "level",
    "material",
    "prop",
    "hero",
    "character",
    "foliage",
    "ui",
    "environment",
    "ui_texture",
    "normal_map",
];

/// Source up axis. Import rotates X-up and Z-up into Y-up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpAxis {
    X,
    Y,
    Z,
}

impl UpAxis {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            "z" => Some(Self::Z),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

/// Collision policy recorded for the cook. Import does not build the hull.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollisionMode {
    None,
    Box,
    Sphere,
    Capsule,
    Convex,
}

impl CollisionMode {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "box" => Some(Self::Box),
            "sphere" => Some(Self::Sphere),
            "capsule" => Some(Self::Capsule),
            "convex" => Some(Self::Convex),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Box => "box",
            Self::Sphere => "sphere",
            Self::Capsule => "capsule",
            Self::Convex => "convex",
        }
    }
}

/// Texture compression policy recorded for the cook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TexFormat {
    Raw,
    Bc1,
    Bc5,
    Bc7,
}

impl TexFormat {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "raw" => Some(Self::Raw),
            "bc1" => Some(Self::Bc1),
            "bc5" => Some(Self::Bc5),
            "bc7" => Some(Self::Bc7),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Raw => "raw",
            Self::Bc1 => "bc1",
            Self::Bc5 => "bc5",
            Self::Bc7 => "bc7",
        }
    }
}

/// One bad value in a settings object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingFault {
    pub field: String,
    pub message: String,
    /// False when the importer kept going with the previous layer's value.
    pub error: bool,
}

/// Typed view of `import_settings`. Extras hold keys cook already reads (`color_space`).
#[derive(Clone, Debug, PartialEq)]
pub struct ImportSettings {
    pub preset: String,
    pub scale: f32,
    pub up_axis: UpAxis,
    pub flip_green: bool,
    pub channel_convention: String,
    pub lods: Vec<f32>,
    pub collision: CollisionMode,
    pub uv2: bool,
    pub tex_max_px: u32,
    pub compress: TexFormat,
    pub srgb: Option<bool>,
    pub overrides: BTreeMap<String, Value>,
    pub extras: BTreeMap<String, Value>,
}

/// Preset plus layers, and any values that could not be parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedSettings {
    pub settings: ImportSettings,
    pub source: ImportSettings,
    pub faults: Vec<SettingFault>,
}

/// Built-in name for a meta `kind` when the sidecar does not name a preset.
pub fn type_preset_name(kind: &str) -> &'static str {
    match kind.trim().to_ascii_lowercase().as_str() {
        "texture" | "image" | "atlas" => "texture",
        "audio" | "sound" | "cue" => "audio",
        "level" | "map" | "world" => "level",
        "material" => "material",
        "environment" => "environment",
        _ => "mesh",
    }
}

/// `hero character`, `UI texture`, and `normal map` spellings land on the catalog id.
pub fn canonical_preset_name(name: &str) -> String {
    let folded = name.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    match folded.as_str() {
        "hero_character" => "hero".to_string(),
        "uitexture" => "ui_texture".to_string(),
        "normal" | "normalmap" => "normal_map".to_string(),
        "staticmesh" | "static_mesh" => "mesh".to_string(),
        _ => folded,
    }
}

pub fn preset_file_names() -> &'static [&'static str] {
    PRESET_FILES
}

pub fn is_setting_key(key: &str) -> bool {
    SETTING_KEYS.contains(&key)
}

/// Built-in preset. `None` when `name` is not in the catalog.
pub fn builtin_preset(name: &str) -> Option<ImportSettings> {
    let name = canonical_preset_name(name);
    let mut s = mesh_defaults();
    s.preset = name.clone();
    match name.as_str() {
        "mesh" | "prop" => {}
        "texture" | "ui" | "ui_texture" => {
            s.lods.clear();
            s.collision = CollisionMode::None;
            s.srgb = Some(true);
        }
        "audio" => {
            s.lods.clear();
            s.collision = CollisionMode::None;
            s.compress = TexFormat::Raw;
        }
        "level" | "material" => {
            s.lods.clear();
            s.collision = CollisionMode::None;
        }
        "hero" => {
            s.lods = vec![1.0, 0.5, 0.25, 0.125];
            s.collision = CollisionMode::Convex;
            s.uv2 = true;
            s.tex_max_px = 4096;
        }
        "character" => {
            s.collision = CollisionMode::Capsule;
        }
        "foliage" => {
            s.lods = vec![1.0, 0.25];
            s.collision = CollisionMode::None;
        }
        "environment" => {
            s.lods = vec![1.0, 0.5];
            s.uv2 = true;
            s.tex_max_px = 4096;
        }
        "normal_map" => {
            s.lods.clear();
            s.collision = CollisionMode::None;
            s.flip_green = true;
            s.compress = TexFormat::Bc5;
            s.srgb = Some(false);
        }
        _ => return None,
    }
    Some(s)
}

fn mesh_defaults() -> ImportSettings {
    ImportSettings {
        preset: "mesh".to_string(),
        scale: 1.0,
        up_axis: UpAxis::Y,
        flip_green: false,
        channel_convention: "gltf".to_string(),
        lods: vec![1.0, 0.5, 0.25],
        collision: CollisionMode::Box,
        uv2: false,
        tex_max_px: 2048,
        compress: TexFormat::Bc7,
        srgb: None,
        overrides: BTreeMap::new(),
        extras: BTreeMap::new(),
    }
}

/// Pretty JSON for `presets/import/<name>.json`. Key order is fixed.
pub fn preset_file_json(name: &str) -> Option<String> {
    let s = builtin_preset(name)?;
    let srgb = match s.srgb {
        None => "null".to_string(),
        Some(true) => "true".to_string(),
        Some(false) => "false".to_string(),
    };
    let lods = s
        .lods
        .iter()
        .map(|v| {
            let n = *v as f64;
            if n.fract() == 0.0 {
                format!("{n:.1}")
            } else {
                format!("{n}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    Some(format!(
        "{{\n  \"channel_convention\": \"{channel}\",\n  \"collision\": \"{collision}\",\n  \"compress\": \"{compress}\",\n  \"flip_green\": {flip},\n  \"lods\": [{lods}],\n  \"preset\": \"{preset}\",\n  \"scale\": {scale},\n  \"srgb\": {srgb},\n  \"tex_max_px\": {tex},\n  \"up_axis\": \"{up}\",\n  \"uv2\": {uv2}\n}}\n",
        channel = s.channel_convention,
        collision = s.collision.as_str(),
        compress = s.compress.as_str(),
        flip = s.flip_green,
        preset = s.preset,
        scale = s.scale as f64,
        tex = s.tex_max_px,
        up = s.up_axis.as_str(),
        uv2 = s.uv2,
    ))
}

/// Parse a preset JSON object. Missing keys keep the type default for `mesh` and are then overwritten.
pub fn parse_preset_json(text: &str) -> Result<ImportSettings, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let obj = value.as_object().ok_or("preset must be a JSON object")?;
    let mut map = BTreeMap::new();
    for (k, v) in obj {
        map.insert(k.clone(), v.clone());
    }
    let mut settings = mesh_defaults();
    let faults = apply_fields(&mut settings, &map, true);
    if let Some(fault) = faults.into_iter().next() {
        return Err(format!("{}: {}", fault.field, fault.message));
    }
    if settings.preset.is_empty() {
        settings.preset = "mesh".to_string();
    }
    Ok(settings)
}

/// Settings import will apply for this sidecar, using built-ins for gaps. No disk reads.
pub fn effective_stored(kind: &str, map: &BTreeMap<String, Value>) -> ParsedSettings {
    let overrides = read_object(map, "overrides");
    let sealed = map.contains_key("source_values");
    let sparse = if sealed {
        snapshot_known(map)
    } else if map.contains_key("asset_settings") {
        read_object(map, "asset_settings")
    } else {
        snapshot_known(map)
    };
    let preset_name = sparse
        .get("preset")
        .and_then(|v| v.as_str())
        .map(canonical_preset_name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| type_preset_name(kind).to_string());
    let mut faults = Vec::new();
    let mut base = match builtin_preset(&preset_name) {
        Some(p) => p,
        None => {
            faults.push(SettingFault {
                field: "preset".to_string(),
                message: format!("unknown import preset '{preset_name}'"),
                error: false,
            });
            let mut fallback = builtin_preset(type_preset_name(kind)).unwrap_or_else(mesh_defaults);
            fallback.preset = preset_name;
            fallback
        }
    };
    base.extras = extras_of(map);
    if sealed {
        faults.extend(apply_fields(&mut base, &sparse, true));
        let source = base.clone();
        base.overrides = overrides;
        return ParsedSettings {
            settings: base,
            source,
            faults,
        };
    }
    faults.extend(apply_fields(&mut base, &sparse, true));
    let source = base.clone();
    faults.extend(apply_fields(&mut base, &overrides, true));
    base.overrides = overrides;
    ParsedSettings {
        settings: base,
        source,
        faults,
    }
}

/// Layer merge used by reimport. `preset` is the already chosen built-in or disk preset.
pub fn resolve_layers(
    preset: &ImportSettings,
    folder: &BTreeMap<String, Value>,
    asset: &BTreeMap<String, Value>,
    overrides: &BTreeMap<String, Value>,
) -> ParsedSettings {
    let mut source = preset.clone();
    let mut faults = apply_fields(&mut source, folder, true);
    faults.extend(apply_fields(&mut source, asset, true));
    source.overrides.clear();
    let mut effective = source.clone();
    faults.extend(apply_fields(&mut effective, overrides, true));
    effective.overrides = overrides.clone();
    ParsedSettings {
        settings: effective,
        source,
        faults,
    }
}

/// SHA-256 of the effective settings. Same bytes on every machine. No paths.
pub fn settings_hash(settings: &ImportSettings) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"aether.import_settings.v1");
    hash_str(&mut hasher, &settings.preset);
    hasher.update(settings.scale.to_bits().to_le_bytes());
    hash_str(&mut hasher, settings.up_axis.as_str());
    hasher.update([u8::from(settings.flip_green)]);
    hash_str(&mut hasher, &settings.channel_convention);
    hasher.update((settings.lods.len() as u64).to_le_bytes());
    for lod in &settings.lods {
        hasher.update(lod.to_bits().to_le_bytes());
    }
    hash_str(&mut hasher, settings.collision.as_str());
    hasher.update([u8::from(settings.uv2)]);
    hasher.update(settings.tex_max_px.to_le_bytes());
    hash_str(&mut hasher, settings.compress.as_str());
    hasher.update([match settings.srgb {
        None => 0,
        Some(false) => 1,
        Some(true) => 2,
    }]);
    hasher.update((settings.extras.len() as u64).to_le_bytes());
    for (k, v) in &settings.extras {
        hash_str(&mut hasher, k);
        hash_value(&mut hasher, v);
    }
    hasher.finalize().into()
}

/// Content key for a later cook cache: importer version, settings, source bytes.
///
/// `source` is the asset bytes, not a path. Two metas with the same effective settings
/// and the same bytes produce the same key even when their asset ids differ.
pub fn derived_key(meta: &AssetMeta, source: &[u8]) -> [u8; 32] {
    let parsed = effective_stored(&meta.kind, &meta.import_settings);
    let mut hasher = Sha256::new();
    hasher.update(b"aether.derived_key.v1");
    hasher.update(IMPORTER_VERSION.to_le_bytes());
    hasher.update(settings_hash(&parsed.settings));
    hasher.update(Sha256::digest(source));
    hasher.finalize().into()
}

/// Lift a v1 sidecar. Keeps `color_space`, the asset id, and any keys already stored.
/// Returns the previous schema version when it was older than the current one.
pub fn migrate_meta(meta: &mut AssetMeta) -> Option<u32> {
    let from = (meta.schema_version < ASSET_META_SCHEMA_VERSION).then_some(meta.schema_version);
    if !meta.import_settings.contains_key("asset_settings") {
        let known = snapshot_known(&meta.import_settings);
        meta.import_settings
            .insert("asset_settings".to_string(), object_value(&known));
    }
    if !meta.import_settings.contains_key("source_values") {
        let known = read_object(&meta.import_settings, "asset_settings");
        meta.import_settings
            .insert("source_values".to_string(), object_value(&known));
    }
    if meta.schema_version < ASSET_META_SCHEMA_VERSION {
        meta.schema_version = ASSET_META_SCHEMA_VERSION;
    }
    from
}

/// Record an editor override. The previous source snapshot is kept so reimport can see it.
pub fn set_import_override(meta: &mut AssetMeta, field: &str, value: Value) -> Result<(), String> {
    if !is_setting_key(field) {
        return Err(format!("import setting '{field}' is not a known field"));
    }
    let mut probe = mesh_defaults();
    let mut one = BTreeMap::new();
    one.insert(field.to_string(), value.clone());
    let faults = apply_fields(&mut probe, &one, true);
    if let Some(fault) = faults.into_iter().find(|f| f.error) {
        return Err(format!(
            "import setting '{}': {}",
            fault.field, fault.message
        ));
    }
    if !meta.import_settings.contains_key("source_values") {
        let known = snapshot_known(&meta.import_settings);
        if !meta.import_settings.contains_key("asset_settings") {
            meta.import_settings
                .insert("asset_settings".to_string(), object_value(&known));
        }
        meta.import_settings
            .insert("source_values".to_string(), object_value(&known));
    }
    insert_layer(&mut meta.import_settings, "overrides", field, value.clone());
    meta.import_settings.insert(field.to_string(), value);
    Ok(())
}

/// Merge a caller map into the sidecar. Known keys are asset settings. Extras such as
/// `color_space` stay at the top level. An existing override is not overwritten.
pub fn merge_caller_settings(meta: &mut AssetMeta, incoming: &BTreeMap<String, Value>) -> bool {
    migrate_meta(meta);
    let mut changed = false;
    for (k, v) in incoming {
        if LAYER_KEYS.contains(&k.as_str()) {
            continue;
        }
        if is_setting_key(k) {
            let prev = read_object(&meta.import_settings, "asset_settings");
            if prev.get(k) != Some(v) {
                insert_layer(&mut meta.import_settings, "asset_settings", k, v.clone());
                changed = true;
            }
            let overridden = read_object(&meta.import_settings, "overrides").contains_key(k);
            if !overridden && meta.import_settings.get(k) != Some(v) {
                meta.import_settings.insert(k.clone(), v.clone());
                changed = true;
            }
        } else if meta.import_settings.get(k) != Some(v) {
            meta.import_settings.insert(k.clone(), v.clone());
            changed = true;
        }
    }
    changed
}

/// Write source and effective layers back onto the sidecar map. Extras already stored are kept.
pub fn write_resolved(map: &mut BTreeMap<String, Value>, parsed: &ParsedSettings) {
    let extras = extras_of(map);
    write_fields(map, &parsed.settings);
    for (k, v) in extras {
        map.entry(k).or_insert(v);
    }
    for (k, v) in &parsed.settings.extras {
        map.insert(k.clone(), v.clone());
    }
    map.insert(
        "source_values".to_string(),
        object_value(&fields_map(&parsed.source)),
    );
    if parsed.settings.overrides.is_empty() {
        map.remove("overrides");
    } else {
        map.insert(
            "overrides".to_string(),
            object_value(&parsed.settings.overrides),
        );
    }
}

pub fn read_object(map: &BTreeMap<String, Value>, key: &str) -> BTreeMap<String, Value> {
    match map.get(key).and_then(Value::as_object) {
        Some(obj) => obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        None => BTreeMap::new(),
    }
}

fn snapshot_known(map: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    SETTING_KEYS
        .iter()
        .filter_map(|key| map.get(*key).map(|v| ((*key).to_string(), v.clone())))
        .collect()
}

fn extras_of(map: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    map.iter()
        .filter(|(k, _)| !is_setting_key(k) && !LAYER_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn write_fields(map: &mut BTreeMap<String, Value>, settings: &ImportSettings) {
    let fields = fields_map(settings);
    for (k, v) in fields {
        map.insert(k, v);
    }
}

pub fn setting_values(settings: &ImportSettings) -> BTreeMap<String, Value> {
    fields_map(settings)
}

fn fields_map(settings: &ImportSettings) -> BTreeMap<String, Value> {
    let mut map = BTreeMap::new();
    map.insert("preset".to_string(), Value::String(settings.preset.clone()));
    map.insert("scale".to_string(), number_value(settings.scale as f64));
    map.insert(
        "up_axis".to_string(),
        Value::String(settings.up_axis.as_str().to_string()),
    );
    map.insert("flip_green".to_string(), Value::Bool(settings.flip_green));
    map.insert(
        "channel_convention".to_string(),
        Value::String(settings.channel_convention.clone()),
    );
    map.insert(
        "lods".to_string(),
        Value::Array(
            settings
                .lods
                .iter()
                .copied()
                .map(|v| number_value(v as f64))
                .collect(),
        ),
    );
    map.insert(
        "collision".to_string(),
        Value::String(settings.collision.as_str().to_string()),
    );
    map.insert("uv2".to_string(), Value::Bool(settings.uv2));
    map.insert(
        "tex_max_px".to_string(),
        Value::Number(Number::from(settings.tex_max_px)),
    );
    map.insert(
        "compress".to_string(),
        Value::String(settings.compress.as_str().to_string()),
    );
    map.insert(
        "srgb".to_string(),
        match settings.srgb {
            None => Value::Null,
            Some(v) => Value::Bool(v),
        },
    );
    map
}

fn number_value(n: f64) -> Value {
    Value::Number(Number::from_f64(n).unwrap_or_else(|| Number::from(0)))
}

fn object_value(map: &BTreeMap<String, Value>) -> Value {
    Value::Object(map.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
}

fn insert_layer(map: &mut BTreeMap<String, Value>, layer: &str, key: &str, value: Value) {
    let mut obj = read_object(map, layer);
    obj.insert(key.to_string(), value);
    map.insert(layer.to_string(), object_value(&obj));
}

fn apply_fields(
    settings: &mut ImportSettings,
    map: &BTreeMap<String, Value>,
    error: bool,
) -> Vec<SettingFault> {
    let mut faults = Vec::new();
    for key in SETTING_KEYS {
        let Some(value) = map.get(*key) else { continue };
        if let Err(message) = apply_one(settings, key, value) {
            faults.push(SettingFault {
                field: (*key).to_string(),
                message,
                error,
            });
        }
    }
    faults
}

fn apply_one(settings: &mut ImportSettings, key: &str, value: &Value) -> Result<(), String> {
    match key {
        "preset" => {
            let s = value.as_str().ok_or("preset must be a string")?;
            let name = canonical_preset_name(s);
            if name.is_empty() {
                return Err("preset must be a non-empty string".into());
            }
            settings.preset = name;
        }
        "scale" => {
            settings.scale = finite_f32(value).ok_or("scale must be a finite number")?;
        }
        "up_axis" => {
            let s = value.as_str().ok_or("up_axis must be a string")?;
            settings.up_axis = UpAxis::parse(s).ok_or("up_axis must be X, Y, or Z")?;
        }
        "flip_green" => {
            settings.flip_green = value.as_bool().ok_or("flip_green must be a bool")?;
        }
        "channel_convention" => {
            let s = value
                .as_str()
                .ok_or("channel_convention must be a string")?
                .trim()
                .to_ascii_lowercase();
            if !matches!(
                s.as_str(),
                "gltf" | "unity" | "unreal" | "blender" | "generic"
            ) {
                return Err(
                    "channel_convention must be gltf, unity, unreal, blender, or generic".into(),
                );
            }
            settings.channel_convention = s;
        }
        "lods" => {
            let arr = value.as_array().ok_or("lods must be an array of numbers")?;
            let mut lods = Vec::with_capacity(arr.len());
            for item in arr {
                lods.push(finite_f32(item).ok_or("lods must be finite numbers")?);
            }
            settings.lods = lods;
        }
        "collision" => {
            let s = value.as_str().ok_or("collision must be a string")?;
            settings.collision = CollisionMode::parse(s)
                .ok_or("collision must be none, box, sphere, capsule, or convex")?;
        }
        "uv2" => settings.uv2 = value.as_bool().ok_or("uv2 must be a bool")?,
        "tex_max_px" => {
            let n = value
                .as_u64()
                .ok_or("tex_max_px must be a positive integer")?;
            if n == 0 || n > 16384 {
                return Err("tex_max_px must be in 1..=16384".into());
            }
            settings.tex_max_px = n as u32;
        }
        "compress" => {
            let s = value.as_str().ok_or("compress must be a string")?;
            settings.compress =
                TexFormat::parse(s).ok_or("compress must be raw, bc1, bc5, or bc7")?;
        }
        "srgb" => {
            settings.srgb = match value {
                Value::Null => None,
                Value::Bool(v) => Some(*v),
                _ => return Err("srgb must be true, false, or null".into()),
            };
        }
        _ => {}
    }
    Ok(())
}

fn finite_f32(value: &Value) -> Option<f32> {
    let n = value.as_f64()?;
    let f = n as f32;
    f.is_finite().then_some(f)
}

fn hash_str(hasher: &mut Sha256, text: &str) {
    hasher.update((text.len() as u64).to_le_bytes());
    hasher.update(text.as_bytes());
}

fn hash_value(hasher: &mut Sha256, value: &Value) {
    match value {
        Value::Null => hasher.update([0]),
        Value::Bool(v) => hasher.update([1, u8::from(*v)]),
        Value::Number(n) => {
            hasher.update([2]);
            if let Some(u) = n.as_u64() {
                hasher.update([0]);
                hasher.update(u.to_le_bytes());
            } else if let Some(i) = n.as_i64() {
                hasher.update([1]);
                hasher.update(i.to_le_bytes());
            } else {
                hasher.update([2]);
                hasher.update(n.as_f64().unwrap_or(0.0).to_bits().to_le_bytes());
            }
        }
        Value::String(s) => {
            hasher.update([3]);
            hash_str(hasher, s);
        }
        Value::Array(items) => {
            hasher.update([4]);
            hasher.update((items.len() as u64).to_le_bytes());
            for item in items {
                hash_value(hasher, item);
            }
        }
        Value::Object(obj) => {
            hasher.update([5]);
            let mut keys: Vec<_> = obj.keys().cloned().collect();
            keys.sort();
            hasher.update((keys.len() as u64).to_le_bytes());
            for key in keys {
                hash_str(hasher, &key);
                hash_value(hasher, &obj[&key]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_meta::{AssetId, AssetRegistry};

    fn meta_with(kind: &str, map: BTreeMap<String, Value>) -> AssetMeta {
        AssetMeta {
            schema_version: 1,
            asset_id: AssetId::new_v4(),
            kind: kind.to_string(),
            source_hash: "deadbeef12345678".to_string(),
            import_settings: map,
            ai_provenance: None,
        }
    }

    #[test]
    fn precedence_is_override_then_asset_then_preset_then_default() {
        let preset = builtin_preset("hero").unwrap();
        assert_eq!(preset.tex_max_px, 4096);
        assert_eq!(builtin_preset("mesh").unwrap().tex_max_px, 2048);

        let mut folder = BTreeMap::new();
        folder.insert("tex_max_px".to_string(), Value::from(1024));
        let mut asset = BTreeMap::new();
        asset.insert("scale".to_string(), Value::from(3.0));
        asset.insert("tex_max_px".to_string(), Value::from(512));
        let mut over = BTreeMap::new();
        over.insert("scale".to_string(), Value::from(9.0));

        let parsed = resolve_layers(&preset, &folder, &asset, &over);
        assert!(parsed.faults.is_empty(), "{:?}", parsed.faults);
        assert_eq!(parsed.settings.scale, 9.0, "override wins");
        assert_eq!(parsed.source.scale, 3.0, "source keeps the asset value");
        assert_eq!(
            parsed.settings.tex_max_px, 512,
            "asset beats folder and preset"
        );
        assert_eq!(parsed.settings.uv2, true, "preset fills gaps");
        assert_eq!(parsed.settings.collision, CollisionMode::Convex);

        let asset_only = resolve_layers(&preset, &BTreeMap::new(), &asset, &BTreeMap::new());
        assert_eq!(asset_only.settings.scale, 3.0);
        assert_eq!(asset_only.settings.tex_max_px, 512);

        let preset_only = resolve_layers(
            &preset,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(preset_only.settings.tex_max_px, 4096);
        assert_eq!(preset_only.settings.scale, 1.0);

        let defaults = builtin_preset("mesh").unwrap();
        assert_eq!(defaults.tex_max_px, 2048);
        assert_eq!(defaults.scale, 1.0);
        assert!(!defaults.flip_green);
    }

    #[test]
    fn aliases_and_each_catalog_name_roundtrip() {
        assert_eq!(canonical_preset_name("Hero Character"), "hero");
        assert_eq!(canonical_preset_name("UI texture"), "ui_texture");
        assert_eq!(canonical_preset_name("normal map"), "normal_map");
        for name in preset_file_names() {
            let builtin = builtin_preset(name).unwrap();
            let text = preset_file_json(name).unwrap();
            let parsed = parse_preset_json(&text).unwrap();
            assert_eq!(parsed.preset, builtin.preset, "{name}");
            assert_eq!(parsed.scale, builtin.scale);
            assert_eq!(parsed.up_axis, builtin.up_axis);
            assert_eq!(parsed.flip_green, builtin.flip_green);
            assert_eq!(parsed.lods, builtin.lods);
            assert_eq!(parsed.collision, builtin.collision);
            assert_eq!(parsed.uv2, builtin.uv2);
            assert_eq!(parsed.tex_max_px, builtin.tex_max_px);
            assert_eq!(parsed.compress, builtin.compress);
            assert_eq!(parsed.srgb, builtin.srgb);
            assert_eq!(parsed.channel_convention, builtin.channel_convention);
            assert_eq!(settings_hash(&parsed), settings_hash(&builtin), "{name}");
        }
    }

    #[test]
    fn shipped_preset_files_match_builtins() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../presets/import");
        if std::env::var_os("AETHER_WRITE_PRESETS").is_some() {
            std::fs::create_dir_all(&dir).unwrap();
            for name in preset_file_names() {
                std::fs::write(
                    dir.join(format!("{name}.json")),
                    preset_file_json(name).unwrap(),
                )
                .unwrap();
            }
        }
        for name in preset_file_names() {
            let text = std::fs::read_to_string(dir.join(format!("{name}.json")))
                .unwrap_or_else(|e| panic!("presets/import/{name}.json: {e}"));
            let parsed = parse_preset_json(&text).unwrap();
            let builtin = builtin_preset(name).unwrap();
            assert_eq!(parsed.preset, builtin.preset, "{name}");
            assert_eq!(parsed.scale, builtin.scale, "{name}");
            assert_eq!(parsed.up_axis, builtin.up_axis, "{name}");
            assert_eq!(parsed.flip_green, builtin.flip_green, "{name}");
            assert_eq!(parsed.lods, builtin.lods, "{name}");
            assert_eq!(parsed.collision, builtin.collision, "{name}");
            assert_eq!(parsed.uv2, builtin.uv2, "{name}");
            assert_eq!(parsed.tex_max_px, builtin.tex_max_px, "{name}");
            assert_eq!(parsed.compress, builtin.compress, "{name}");
            assert_eq!(parsed.srgb, builtin.srgb, "{name}");
            assert_eq!(
                parsed.channel_convention, builtin.channel_convention,
                "{name}"
            );
        }
    }

    #[test]
    fn derived_key_is_stable_and_changes_with_every_field() {
        let base = builtin_preset("mesh").unwrap();
        let bytes = b"glTF-bytes";
        let mut meta = meta_with("mesh", BTreeMap::new());
        write_resolved(
            &mut meta.import_settings,
            &ParsedSettings {
                settings: base.clone(),
                source: base.clone(),
                faults: Vec::new(),
            },
        );
        let key = derived_key(&meta, bytes);
        assert_eq!(key, derived_key(&meta, bytes));
        let mut other_id = meta.clone();
        other_id.asset_id = AssetId::new_v4();
        assert_eq!(
            key,
            derived_key(&other_id, bytes),
            "asset id is not in the key"
        );
        assert_ne!(key, derived_key(&meta, b"glTF-bytes-2"));

        let mut mutated = Vec::new();
        let mut s = base.clone();
        s.preset = "hero".into();
        mutated.push(("preset", s));
        let mut s = base.clone();
        s.scale = 2.5;
        mutated.push(("scale", s));
        let mut s = base.clone();
        s.up_axis = UpAxis::Z;
        mutated.push(("up_axis", s));
        let mut s = base.clone();
        s.flip_green = true;
        mutated.push(("flip_green", s));
        let mut s = base.clone();
        s.channel_convention = "unity".into();
        mutated.push(("channel_convention", s));
        let mut s = base.clone();
        s.lods = vec![1.0, 0.2];
        mutated.push(("lods", s));
        let mut s = base.clone();
        s.collision = CollisionMode::Sphere;
        mutated.push(("collision", s));
        let mut s = base.clone();
        s.uv2 = true;
        mutated.push(("uv2", s));
        let mut s = base.clone();
        s.tex_max_px = 1024;
        mutated.push(("tex_max_px", s));
        let mut s = base.clone();
        s.compress = TexFormat::Bc5;
        mutated.push(("compress", s));
        let mut s = base.clone();
        s.srgb = Some(false);
        mutated.push(("srgb", s));
        let mut s = base.clone();
        s.extras.insert("color_space".into(), Value::from("linear"));
        mutated.push(("extras", s));

        for (field, settings) in mutated {
            let mut copy = meta.clone();
            write_resolved(
                &mut copy.import_settings,
                &ParsedSettings {
                    settings: settings.clone(),
                    source: settings,
                    faults: Vec::new(),
                },
            );
            assert_ne!(derived_key(&copy, bytes), key, "{field}");
            assert_ne!(
                settings_hash(&effective_stored("mesh", &copy.import_settings).settings),
                settings_hash(&effective_stored("mesh", &meta.import_settings).settings),
                "{field}"
            );
        }
    }

    #[test]
    fn v1_meta_migrates_without_dropping_cook_keys() {
        let raw = format!(
            r#"{{"schema_version":1,"asset_id":"{}","kind":"texture","source_hash":"deadbeef1234","import_settings":{{"scale":2.5,"color_space":"linear","channel_role":"orm"}}}}"#,
            AssetId::new_v4()
        );
        let mut meta = AssetRegistry::validate_meta_str(&raw, "hero.png.aether.meta").unwrap();
        assert_eq!(meta.schema_version, 1);
        let from = migrate_meta(&mut meta).unwrap();
        assert_eq!(from, 1);
        assert_eq!(meta.schema_version, ASSET_META_SCHEMA_VERSION);
        assert_eq!(
            meta.import_settings
                .get("color_space")
                .and_then(|v| v.as_str()),
            Some("linear")
        );
        assert_eq!(
            meta.import_settings
                .get("channel_role")
                .and_then(|v| v.as_str()),
            Some("orm")
        );
        assert_eq!(meta.import_settings.get("scale"), Some(&Value::from(2.5)));
        assert!(migrate_meta(&mut meta).is_none());
        let parsed = effective_stored("texture", &meta.import_settings);
        assert_eq!(parsed.settings.scale, 2.5);
        assert_eq!(
            parsed
                .settings
                .extras
                .get("color_space")
                .and_then(|v| v.as_str()),
            Some("linear")
        );
    }
}
