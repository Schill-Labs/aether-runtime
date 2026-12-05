//! `aether.rules.json` ([`RULES_SCHEMA`]) and the resolved [`Rules`] the checks read.
//!
//! A file is merged onto [`Rules::standard`]. Missing keys keep the AAA defaults.
//! Per-asset and per-folder scalars beat the class map. Class comes from the asset
//! entry, then the sidecar tag, then the longest folder prefix, then the kind.

use crate::UsageError;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

/// Wire id for [`load_rules`].
pub const RULES_SCHEMA: &str = "aether.rules.v1";

/// `off` skips the check. `warn` and `error` both run it.
///
/// The catalog owns the severity. A rules file cannot retarget `AE-VAL-0401`
/// from warning to error; `error` here only means the check is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Do not emit this code.
    Off,
    /// Emit the catalog severity.
    On,
}

/// Project up axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// +X is up.
    X,
    /// +Y is up.
    Y,
    /// +Z is up.
    Z,
}

impl Axis {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }

    fn parse(text: &str) -> Result<Self, UsageError> {
        match text {
            "X" | "x" => Ok(Self::X),
            "Y" | "y" => Ok(Self::Y),
            "Z" | "z" => Ok(Self::Z),
            other => Err(UsageError::new(format!(
                "up_axis must be X, Y, or Z, got {other}"
            ))),
        }
    }
}

/// Where an asset's budget class comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClassFrom {
    /// `import_settings.class`, else `import_settings.tags[0]`, else `tags[0]`.
    MetaTags,
    /// Folder `class` only.
    Folder,
}

/// One folder prefix or one asset path.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scope {
    /// Budget class when this scope is the class source.
    pub class: Option<String>,
    /// Replaces the class triangle cap.
    pub tris: Option<u64>,
    /// Replaces the class texture cap, in pixels on the long side.
    pub texture_px: Option<u32>,
    /// Replaces the minimum LOD count.
    pub lod_min: Option<u32>,
    /// Replaces the material cap.
    pub materials_max: Option<u32>,
}

/// Resolved rules. Maps and scalars are already merged with the defaults.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Always [`RULES_SCHEMA`] for rules this crate produced.
    pub schema: String,
    /// Class → maximum triangles. Includes a `default` key.
    pub tris_max: BTreeMap<String, u64>,
    /// Class → maximum texture pixels on the long side.
    pub texture_px: BTreeMap<String, u32>,
    /// Minimum LOD files for a source mesh (the mesh plus `_LOD1`…).
    pub lod_min: u32,
    /// Maximum distinct materials on one mesh.
    pub materials_max: u32,
    /// Longest-prefix map. Keys end with `/`.
    pub folders: BTreeMap<String, Scope>,
    /// Project-relative path → override.
    pub assets: BTreeMap<String, Scope>,
    /// `None` turns naming off.
    pub naming: Option<NamePattern>,
    /// Inclusive sRGB byte range for albedo mean.
    pub albedo_range: [f64; 2],
    /// Metal texel must be within this distance of 0 or 1.
    pub metal_tolerance: f64,
    /// When true, a constant roughness map is a finding.
    pub roughness_nonflat: bool,
    /// Non-manifold edges.
    pub manifold: Gate,
    /// Degenerate triangles.
    pub degenerate_tris: Gate,
    /// Inclusive metres for the largest axis extent.
    pub scale_m: [f64; 2],
    /// Expected up axis.
    pub up_axis: Axis,
    /// Missing reference gate.
    pub missing_refs: Gate,
    /// Unreferenced texture or material.
    pub unused_refs: Gate,
    /// Class source.
    pub class_from: ClassFrom,
}

impl Rules {
    /// AAA-ish defaults from the pipeline plan: 20k prop tris, 120k hero, 80k character.
    pub fn standard() -> Self {
        let mut tris_max = BTreeMap::new();
        tris_max.insert("default".into(), 20_000);
        tris_max.insert("prop".into(), 20_000);
        tris_max.insert("hero".into(), 120_000);
        tris_max.insert("character".into(), 80_000);
        tris_max.insert("foliage".into(), 8_000);
        tris_max.insert("ui".into(), 2_000);
        let mut texture_px = BTreeMap::new();
        texture_px.insert("default".into(), 2048);
        texture_px.insert("prop".into(), 2048);
        texture_px.insert("hero".into(), 4096);
        texture_px.insert("character".into(), 4096);
        texture_px.insert("ui".into(), 4096);
        texture_px.insert("foliage".into(), 2048);
        Self {
            schema: RULES_SCHEMA.into(),
            tris_max,
            texture_px,
            lod_min: 3,
            materials_max: 4,
            folders: BTreeMap::new(),
            assets: BTreeMap::new(),
            naming: Some(NamePattern::parse(DEFAULT_PATTERN).expect("default pattern")),
            albedo_range: [30.0, 240.0],
            metal_tolerance: 0.1,
            roughness_nonflat: true,
            manifold: Gate::On,
            degenerate_tris: Gate::On,
            scale_m: [0.01, 500.0],
            up_axis: Axis::Y,
            missing_refs: Gate::On,
            unused_refs: Gate::On,
            class_from: ClassFrom::MetaTags,
        }
    }
}

const DEFAULT_PATTERN: &str = "^(SM|SK|T|M|A|VO)_[A-Za-z0-9_]+$";

/// Anchored name pattern. See the shortcut on [`NamePattern::parse`].
#[derive(Clone, Debug, PartialEq)]
pub struct NamePattern {
    raw: String,
    pieces: Vec<Piece>,
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Lit(char),
    Alt(Vec<String>),
    Class {
        ranges: Vec<(char, char)>,
        repeat: Repeat,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Repeat {
    One,
    Plus,
    Star,
}

impl NamePattern {
    /// The pattern text, for diagnostics.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// shortcut: anchors, literals, one `(a|b)` group, and `[...]` with `+` or `*`; upgrade to the regex crate when a project needs more.
    pub fn parse(pattern: &str) -> Result<Self, UsageError> {
        if !pattern.starts_with('^') || !pattern.ends_with('$') || pattern.len() < 2 {
            return Err(UsageError::new(
                "naming pattern must be anchored with ^ and $",
            ));
        }
        let body: Vec<char> = pattern[1..pattern.len() - 1].chars().collect();
        let mut pieces = Vec::new();
        let mut i = 0;
        while i < body.len() {
            match body[i] {
                '(' => {
                    let end =
                        body.iter().skip(i).position(|c| *c == ')').ok_or_else(|| {
                            UsageError::new("naming pattern has an unclosed group")
                        })?;
                    let end = i + end;
                    let inner: String = body[i + 1..end].iter().collect();
                    if inner.is_empty() || inner.contains('(') || inner.contains('[') {
                        return Err(UsageError::new(
                            "naming groups only support literal alternatives",
                        ));
                    }
                    let alts: Vec<String> = inner.split('|').map(|s| s.to_string()).collect();
                    if alts.iter().any(|s| s.is_empty()) {
                        return Err(UsageError::new("naming group has an empty alternative"));
                    }
                    pieces.push(Piece::Alt(alts));
                    i = end + 1;
                }
                '[' => {
                    let end =
                        body.iter().skip(i).position(|c| *c == ']').ok_or_else(|| {
                            UsageError::new("naming pattern has an unclosed class")
                        })?;
                    let end = i + end;
                    let ranges = parse_class(&body[i + 1..end])?;
                    i = end + 1;
                    let repeat = if i < body.len() && body[i] == '+' {
                        i += 1;
                        Repeat::Plus
                    } else if i < body.len() && body[i] == '*' {
                        i += 1;
                        Repeat::Star
                    } else {
                        Repeat::One
                    };
                    pieces.push(Piece::Class { ranges, repeat });
                }
                '+' | '*' | '?' | '.' | '\\' | ')' | ']' => {
                    return Err(UsageError::new(format!(
                        "unsupported naming syntax near '{}'",
                        body[i]
                    )));
                }
                c => {
                    pieces.push(Piece::Lit(c));
                    i += 1;
                }
            }
        }
        Ok(Self {
            raw: pattern.to_string(),
            pieces,
        })
    }

    pub(crate) fn matches(&self, stem: &str) -> bool {
        let chars: Vec<char> = stem.chars().collect();
        match_at(&self.pieces, &chars)
    }
}

fn parse_class(body: &[char]) -> Result<Vec<(char, char)>, UsageError> {
    if body.is_empty() {
        return Err(UsageError::new("naming class is empty"));
    }
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let start = body[i];
        if i + 2 < body.len() && body[i + 1] == '-' {
            let end = body[i + 2];
            if end < start {
                return Err(UsageError::new("naming class range is reversed"));
            }
            ranges.push((start, end));
            i += 3;
        } else {
            ranges.push((start, start));
            i += 1;
        }
    }
    Ok(ranges)
}

fn in_class(ranges: &[(char, char)], c: char) -> bool {
    ranges.iter().any(|(a, b)| c >= *a && c <= *b)
}

fn match_at(pieces: &[Piece], s: &[char]) -> bool {
    let Some(piece) = pieces.first() else {
        return s.is_empty();
    };
    match piece {
        Piece::Lit(c) => s.first() == Some(c) && match_at(&pieces[1..], &s[1..]),
        Piece::Alt(opts) => {
            let text: String = s.iter().collect();
            opts.iter().any(|opt| {
                text.starts_with(opt.as_str()) && match_at(&pieces[1..], &s[opt.chars().count()..])
            })
        }
        Piece::Class { ranges, repeat } => match repeat {
            Repeat::One => {
                s.first().is_some_and(|c| in_class(ranges, *c)) && match_at(&pieces[1..], &s[1..])
            }
            Repeat::Plus | Repeat::Star => {
                let mut n = 0;
                while n < s.len() && in_class(ranges, s[n]) {
                    n += 1;
                }
                let min = if *repeat == Repeat::Star { 0 } else { 1 };
                if n < min {
                    return false;
                }
                (min..=n).rev().any(|k| match_at(&pieces[1..], &s[k..]))
            }
        },
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesFile {
    schema: String,
    #[serde(default)]
    budgets: BudgetsFile,
    #[serde(default)]
    folders: BTreeMap<String, ScopeFile>,
    #[serde(default)]
    assets: BTreeMap<String, ScopeFile>,
    #[serde(default)]
    naming: NamingFile,
    #[serde(default)]
    pbr: PbrFile,
    #[serde(default)]
    mesh: MeshFile,
    #[serde(default)]
    refs: RefsFile,
    #[serde(default)]
    class_from: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct BudgetsFile {
    #[serde(default, rename = "mesh.tris.max")]
    tris: Option<BTreeMap<String, u64>>,
    #[serde(default, rename = "texture.max_px")]
    texture_px: Option<BTreeMap<String, u32>>,
    #[serde(default, rename = "lod.min_levels")]
    lod_min: Option<u32>,
    #[serde(default, rename = "materials.per_mesh.max")]
    materials_max: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct ScopeFile {
    #[serde(default)]
    class: Option<String>,
    #[serde(default)]
    budgets: OverrideFile,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct OverrideFile {
    #[serde(default, rename = "mesh.tris.max")]
    tris: Option<u64>,
    #[serde(default, rename = "texture.max_px")]
    texture_px: Option<u32>,
    #[serde(default, rename = "lod.min_levels")]
    lod_min: Option<u32>,
    #[serde(default, rename = "materials.per_mesh.max")]
    materials_max: Option<u32>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct NamingFile {
    #[serde(default)]
    pattern: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct PbrFile {
    #[serde(default)]
    albedo_srgb_range: Option<[f64; 2]>,
    #[serde(default)]
    metal_binary_tolerance: Option<f64>,
    #[serde(default)]
    roughness_nonflat: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MeshFile {
    #[serde(default)]
    manifold: Option<String>,
    #[serde(default)]
    degenerate_tris: Option<String>,
    #[serde(default)]
    scale_m: Option<[f64; 2]>,
    #[serde(default)]
    up_axis: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RefsFile {
    #[serde(default)]
    missing: Option<String>,
    #[serde(default)]
    unused: Option<String>,
}

/// Load `explicit`, or `<project>/aether.rules.json`, or [`Rules::standard`] when that file is absent.
///
/// An explicit path that is missing is a usage error. A present file with the wrong schema is too.
pub fn load_rules(project: &Path, explicit: Option<&Path>) -> Result<Rules, UsageError> {
    if let Some(explicit) = explicit {
        if !explicit.is_file() {
            return Err(UsageError::new(format!(
                "rules file does not exist: {}",
                explicit.display()
            )));
        }
        return read_rules(explicit);
    }
    let path = project.join("aether.rules.json");
    if !path.is_file() {
        return Ok(Rules::standard());
    }
    read_rules(&path)
}

fn read_rules(path: &Path) -> Result<Rules, UsageError> {
    let text = fs::read_to_string(path)
        .map_err(|err| UsageError::new(format!("cannot read rules {}: {err}", path.display())))?;
    let file: RulesFile = serde_json::from_str(&text)
        .map_err(|err| UsageError::new(format!("rules file is not {RULES_SCHEMA}: {err}")))?;
    merge_rules(file)
}

fn merge_rules(file: RulesFile) -> Result<Rules, UsageError> {
    if file.schema != RULES_SCHEMA {
        return Err(UsageError::new(format!(
            "unsupported rules schema {}; want {RULES_SCHEMA}",
            file.schema
        )));
    }
    let mut rules = Rules::standard();
    if let Some(map) = file.budgets.tris {
        for (key, value) in map {
            rules.tris_max.insert(norm_class(&key)?, value);
        }
    }
    if let Some(map) = file.budgets.texture_px {
        for (key, value) in map {
            rules.texture_px.insert(norm_class(&key)?, value);
        }
    }
    if let Some(lod) = file.budgets.lod_min {
        rules.lod_min = lod;
    }
    if let Some(max) = file.budgets.materials_max {
        rules.materials_max = max;
    }
    for (key, scope) in file.folders {
        rules.folders.insert(norm_prefix(&key), scope_from(scope)?);
    }
    for (key, scope) in file.assets {
        rules
            .assets
            .insert(norm_asset_key(&key)?, scope_from(scope)?);
    }
    if let Some(pattern) = file.naming.pattern {
        rules.naming = if pattern.is_empty() {
            None
        } else {
            Some(NamePattern::parse(&pattern)?)
        };
    }
    if let Some(range) = file.pbr.albedo_srgb_range {
        if range[0] < 0.0 || range[1] > 255.0 || range[0] >= range[1] {
            return Err(UsageError::new(
                "albedo_srgb_range must be two ascending values inside 0..=255",
            ));
        }
        rules.albedo_range = range;
    }
    if let Some(tol) = file.pbr.metal_binary_tolerance {
        if !(0.0..=1.0).contains(&tol) {
            return Err(UsageError::new(
                "metal_binary_tolerance must be inside 0..=1",
            ));
        }
        rules.metal_tolerance = tol;
    }
    if let Some(flag) = file.pbr.roughness_nonflat {
        rules.roughness_nonflat = flag;
    }
    if let Some(gate) = file.mesh.manifold {
        rules.manifold = parse_gate(&gate)?;
    }
    if let Some(gate) = file.mesh.degenerate_tris {
        rules.degenerate_tris = parse_gate(&gate)?;
    }
    if let Some(scale) = file.mesh.scale_m {
        if scale[0] <= 0.0 || scale[0] >= scale[1] {
            return Err(UsageError::new(
                "scale_m must be two ascending positive metres",
            ));
        }
        rules.scale_m = scale;
    }
    if let Some(axis) = file.mesh.up_axis {
        rules.up_axis = Axis::parse(&axis)?;
    }
    if let Some(gate) = file.refs.missing {
        rules.missing_refs = parse_gate(&gate)?;
    }
    if let Some(gate) = file.refs.unused {
        rules.unused_refs = parse_gate(&gate)?;
    }
    if let Some(source) = file.class_from {
        rules.class_from = match source.as_str() {
            "meta.tags" => ClassFrom::MetaTags,
            "folder" => ClassFrom::Folder,
            other => {
                return Err(UsageError::new(format!(
                    "class_from must be meta.tags or folder, got {other}"
                )))
            }
        };
    }
    Ok(rules)
}

fn scope_from(file: ScopeFile) -> Result<Scope, UsageError> {
    Ok(Scope {
        class: file.class.map(|c| norm_class(&c)).transpose()?,
        tris: file.budgets.tris,
        texture_px: file.budgets.texture_px,
        lod_min: file.budgets.lod_min,
        materials_max: file.budgets.materials_max,
    })
}

fn parse_gate(text: &str) -> Result<Gate, UsageError> {
    match text {
        "off" => Ok(Gate::Off),
        "warn" | "error" => Ok(Gate::On),
        other => Err(UsageError::new(format!(
            "expected off, warn, or error, got {other}"
        ))),
    }
}

pub(crate) fn norm_class(text: &str) -> Result<String, UsageError> {
    let class = text.trim().to_ascii_lowercase();
    if class.is_empty()
        || !class
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(UsageError::new(format!("bad class name {text}")));
    }
    Ok(class)
}

fn norm_prefix(text: &str) -> String {
    let mut prefix = norm_slashes(text);
    if !prefix.ends_with('/') {
        prefix.push('/');
    }
    prefix
}

fn norm_asset_key(text: &str) -> Result<String, UsageError> {
    let key = norm_slashes(text);
    if key.is_empty() || key.ends_with('/') || key.starts_with('/') {
        return Err(UsageError::new(format!("bad asset rule path {text}")));
    }
    Ok(key)
}

fn norm_slashes(text: &str) -> String {
    let mut out = text.trim().replace('\\', "/");
    while let Some(rest) = out.strip_prefix("./") {
        out = rest.to_string();
    }
    out
}

pub(crate) fn best_folder<'a>(rules: &'a Rules, path: &str) -> Option<&'a Scope> {
    rules
        .folders
        .iter()
        .filter(|(prefix, _)| path.starts_with(prefix.as_str()))
        .max_by_key(|(prefix, _)| prefix.len())
        .map(|(_, scope)| scope)
}

pub(crate) fn asset_scope<'a>(rules: &'a Rules, path: &str) -> Option<&'a Scope> {
    rules.assets.get(path)
}

/// Class used for map lookups.
pub fn resolve_class(rules: &Rules, path: &str, meta_class: Option<&str>, mesh: bool) -> String {
    if let Some(class) = asset_scope(rules, path).and_then(|s| s.class.clone()) {
        return class;
    }
    if rules.class_from == ClassFrom::MetaTags {
        if let Some(class) = meta_class {
            return class.to_string();
        }
    }
    if let Some(class) = best_folder(rules, path).and_then(|s| s.class.clone()) {
        return class;
    }
    if mesh {
        "prop".to_string()
    } else {
        "default".to_string()
    }
}

pub(crate) fn resolve_u64(
    asset: Option<u64>,
    folder: Option<u64>,
    map: &BTreeMap<String, u64>,
    class: &str,
    fallback: u64,
) -> u64 {
    asset
        .or(folder)
        .or_else(|| map.get(class).copied())
        .or_else(|| map.get("default").copied())
        .unwrap_or(fallback)
}

pub(crate) fn resolve_u32(
    asset: Option<u32>,
    folder: Option<u32>,
    map: &BTreeMap<String, u32>,
    class: &str,
    fallback: u32,
) -> u32 {
    asset
        .or(folder)
        .or_else(|| map.get(class).copied())
        .or_else(|| map.get("default").copied())
        .unwrap_or(fallback)
}

/// Read `import_settings.class`, else the first tag, from `<file>.aether.meta`.
///
/// `AssetMeta` has no tags field. The class lives in the free-form `import_settings`
/// map, so this reads the sidecar JSON directly instead of linking `aether-core`.
pub fn meta_class(asset_file: &Path) -> Option<String> {
    let mut sidecar = asset_file.as_os_str().to_owned();
    sidecar.push(".aether.meta");
    let text = fs::read_to_string(sidecar).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let settings = &value["import_settings"];
    let raw = settings["class"]
        .as_str()
        .or_else(|| settings["tags"].get(0).and_then(Value::as_str))
        .or_else(|| value["tags"].get(0).and_then(Value::as_str))?;
    norm_class(raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_pattern_matches_pipeline_prefixes() {
        let pat = NamePattern::parse(DEFAULT_PATTERN).unwrap();
        for ok in [
            "SM_Crate",
            "SK_Knight",
            "T_Dark",
            "T_Crate_ORM",
            "M_Broken",
            "A_Boom",
            "VO_Line_01",
        ] {
            assert!(pat.matches(ok), "{ok}");
        }
        for bad in ["tiny", "sm_Crate", "SM_", "LOD_Crate", ""] {
            assert!(!pat.matches(bad), "{bad}");
        }
    }

    #[test]
    fn partial_file_keeps_defaults_and_overrides_win() {
        let file: RulesFile = serde_json::from_str(
            r#"{"schema":"aether.rules.v1","budgets":{"lod.min_levels":1},"folders":{"props/":{"class":"prop","budgets":{"mesh.tris.max":10}}},"assets":{"props/A.obj":{"budgets":{"mesh.tris.max":4}}}}"#,
        )
        .unwrap();
        let rules = merge_rules(file).unwrap();
        assert_eq!(rules.lod_min, 1);
        assert_eq!(rules.materials_max, 4);
        assert_eq!(rules.tris_max["hero"], 120_000);
        assert_eq!(rules.folders["props/"].tris, Some(10));
        assert_eq!(rules.assets["props/A.obj"].tris, Some(4));
        assert_eq!(
            resolve_u64(Some(4), Some(10), &rules.tris_max, "prop", 1),
            4
        );
        assert_eq!(
            resolve_class(&rules, "props/A.obj", Some("hero"), true),
            "hero"
        );
        assert_eq!(resolve_class(&rules, "props/B.obj", None, true), "prop");
    }
}
