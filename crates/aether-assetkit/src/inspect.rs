//! `inspect`: type, counts, materials, textures, LODs, bounds, settings, derived_key.
//!
//! glTF and GLB triangle counts come from [`aether_host::asset_import::import_asset`].
//! [`fill_gltf_triangles`] writes that count onto a [`ProjectAsset`] so validate no
//! longer leaves it `None`.

use std::fs;
use std::path::{Path, PathBuf};

use aether_diag::{Diagnostic, Report};
use aether_host::asset_import::{
    classify_import_error, decode_image_file, import_asset, ImportOptions, ImportedScene,
};
use aether_validate::{AssetKind, ProjectAsset};
use serde::Serialize;
use serde_json::{json, Value};

use crate::settings::{self, SettingRow};
use crate::{code_for, ext_of, one_line, pretty, Output, UsageError, EXIT_ERRORS, SCHEMA};

/// Inspect one asset file.
pub fn run(path: &Path, json: bool) -> Result<Output, UsageError> {
    if !path.is_file() {
        return Err(UsageError::new(format!(
            "asset path does not exist: {}",
            path.display()
        )));
    }
    let doc = inspect_doc(path)?;
    let code = if doc.ok {
        code_for(&doc.report)
    } else {
        EXIT_ERRORS
    };
    let text = format!(
        "inspect {} type={} triangles={} vertices={}\n",
        path.display(),
        doc.kind,
        fmt_opt(doc.triangles),
        fmt_opt(doc.vertices),
    );
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code,
    })
}

fn fmt_opt(value: Option<u64>) -> String {
    value
        .map(|n| n.to_string())
        .unwrap_or_else(|| "none".into())
}

#[derive(Serialize)]
struct InspectDoc {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    asset: String,
    #[serde(rename = "type")]
    kind: String,
    triangles: Option<u64>,
    vertices: Option<u64>,
    materials: Vec<String>,
    textures: Vec<TextureRow>,
    lods: Vec<LodRow>,
    bounds: Bounds,
    settings: Vec<SettingRow>,
    derived_key: String,
    report: Report,
}

#[derive(Serialize)]
struct TextureRow {
    name: String,
    width: u32,
    height: u32,
}

#[derive(Serialize)]
struct LodRow {
    level: u32,
    path: String,
    triangles: Option<u64>,
}

#[derive(Serialize)]
struct Bounds {
    min: [Value; 3],
    max: [Value; 3],
}

fn inspect_doc(path: &Path) -> Result<InspectDoc, UsageError> {
    let resolved = settings::resolve(path).map_err(UsageError::new)?;
    let mut diagnostics = resolved.diagnostics;
    let ext = ext_of(path);
    let measured = measure(path, &ext, &mut diagnostics);
    let ok = !diagnostics
        .iter()
        .any(|d| d.severity == aether_diag::Severity::Error);
    Ok(InspectDoc {
        schema: SCHEMA,
        command: "inspect",
        ok,
        asset: path.display().to_string(),
        kind: resolved.kind,
        triangles: measured.triangles,
        vertices: measured.vertices,
        materials: measured.materials,
        textures: measured.textures,
        lods: measured.lods,
        bounds: measured.bounds,
        settings: resolved.settings,
        derived_key: resolved.derived_key,
        report: Report::from_diagnostics(diagnostics),
    })
}

struct Measured {
    triangles: Option<u64>,
    vertices: Option<u64>,
    materials: Vec<String>,
    textures: Vec<TextureRow>,
    lods: Vec<LodRow>,
    bounds: Bounds,
}

fn measure(path: &Path, ext: &str, diagnostics: &mut Vec<Diagnostic>) -> Measured {
    if is_image(ext) {
        return measure_image(path, diagnostics);
    }
    if is_importable_mesh(ext) || is_audio(ext) {
        return match import_asset(path, &ImportOptions::default()) {
            Ok(scene) => from_scene(path, &scene),
            Err(err) => {
                push_import_error(path, &err, diagnostics);
                empty_measured()
            }
        };
    }
    push_import_error(
        path,
        &format!("unsupported extension '.{ext}'"),
        diagnostics,
    );
    empty_measured()
}

fn from_scene(path: &Path, scene: &ImportedScene) -> Measured {
    let mut materials: Vec<String> = scene
        .parts
        .iter()
        .map(|part| part.name.clone())
        .filter(|name| !name.is_empty())
        .collect();
    materials.sort();
    materials.dedup();
    let textures = scene
        .images
        .iter()
        .enumerate()
        .map(|(index, image)| TextureRow {
            name: format!("image[{index}]"),
            width: image.width,
            height: image.height,
        })
        .collect();
    let triangles = Some(scene.total_triangles as u64);
    let lods = lod_rows(path, triangles);
    Measured {
        triangles,
        vertices: Some(scene.total_vertices as u64),
        materials,
        textures,
        lods,
        bounds: Bounds {
            min: scene.bounds_min.map(num),
            max: scene.bounds_max.map(num),
        },
    }
}

fn measure_image(path: &Path, diagnostics: &mut Vec<Diagnostic>) -> Measured {
    match decode_image_file(path) {
        Ok(image) => {
            let mut measured = empty_measured();
            measured.triangles = Some(0);
            measured.vertices = Some(0);
            measured.textures.push(TextureRow {
                name: path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("image")
                    .to_string(),
                width: image.width,
                height: image.height,
            });
            measured.lods = lod_rows(path, Some(0));
            measured
        }
        Err(err) => {
            push_import_error(path, &err, diagnostics);
            empty_measured()
        }
    }
}

fn push_import_error(path: &Path, err: &str, diagnostics: &mut Vec<Diagnostic>) {
    let info = classify_import_error(err);
    diagnostics.push(Diagnostic::new(&info, one_line(err)).with_asset(path.display().to_string()));
}

fn empty_measured() -> Measured {
    Measured {
        triangles: None,
        vertices: None,
        materials: Vec::new(),
        textures: Vec::new(),
        lods: Vec::new(),
        bounds: Bounds {
            min: [json!(null), json!(null), json!(null)],
            max: [json!(null), json!(null), json!(null)],
        },
    }
}

fn lod_rows(path: &Path, primary: Option<u64>) -> Vec<LodRow> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("asset")
        .to_string();
    let mut rows = vec![LodRow {
        level: 0,
        path: name,
        triangles: primary,
    }];
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("asset");
    let ext = ext_of(path);
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    if stem_is_lod(stem) {
        return rows;
    }
    for level in 1u32..=16 {
        let sibling = dir.join(format!("{stem}_LOD{level}.{ext}"));
        if !sibling.is_file() {
            break;
        }
        rows.push(LodRow {
            level,
            path: sibling
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string(),
            triangles: None,
        });
    }
    rows
}

fn stem_is_lod(stem: &str) -> bool {
    let Some(index) = stem.rfind("_LOD") else {
        return false;
    };
    let rest = &stem[index + 4..];
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

fn is_image(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "tga" | "bmp" | "hdr" | "exr" | "webp" | "ktx2"
    )
}

fn is_audio(ext: &str) -> bool {
    matches!(ext, "wav" | "flac" | "ogg" | "opus")
}

pub(crate) fn is_importable_mesh(ext: &str) -> bool {
    matches!(
        ext,
        "gltf"
            | "glb"
            | "obj"
            | "fbx"
            | "usd"
            | "usda"
            | "usdc"
            | "stl"
            | "ply"
            | "map"
            | "ldtk"
            | "tmj"
            | "tmx"
    )
}

fn num(value: f32) -> Value {
    if !value.is_finite() {
        return json!(null);
    }
    let rounded = (f64::from(value) * 1_000_000.0).round() / 1_000_000.0;
    serde_json::Number::from_f64(rounded)
        .map(Value::Number)
        .unwrap_or(json!(0))
}

/// Set [`ProjectAsset::triangles`] from the host importer for a glTF or GLB.
///
/// Other measurements stay `None`. A failed import sets `parse_error` and leaves
/// the count unset. OBJ counts already come from `aether-validate`.
pub fn fill_gltf_triangles(asset: &mut ProjectAsset, abs: &Path) {
    if asset.triangles.is_some() || asset.kind != AssetKind::Mesh {
        return;
    }
    let ext = ext_of(abs);
    if ext != "gltf" && ext != "glb" {
        return;
    }
    match import_asset(abs, &ImportOptions::default()) {
        Ok(scene) => asset.triangles = Some(scene.total_triangles as u64),
        Err(err) => {
            if asset.parse_error.is_none() {
                asset.parse_error = Some(one_line(&err));
            }
        }
    }
}

/// Project-relative glTF/GLB files under `root`, skipping symlinks.
pub fn gltf_rels(root: &Path) -> Result<Vec<String>, UsageError> {
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), UsageError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| UsageError::new(format!("read {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| UsageError::new(format!("read dir entry: {err}")))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|err| UsageError::new(format!("stat {}: {err}", path.display())))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if entry.file_name() == ".git" {
                continue;
            }
            walk(root, &path, out)?;
            continue;
        }
        let ext = ext_of(&path);
        if ext == "gltf" || ext == "glb" {
            let rel = path.strip_prefix(root).unwrap_or(&path);
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

/// Files the single-file importer accepts, relative to `root`.
pub fn importable_rels(root: &Path) -> Result<Vec<PathBuf>, UsageError> {
    let mut out = Vec::new();
    walk_importable(root, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk_importable(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), UsageError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| UsageError::new(format!("read {}: {err}", dir.display())))?;
    for entry in entries {
        let entry = entry.map_err(|err| UsageError::new(format!("read dir entry: {err}")))?;
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)
            .map_err(|err| UsageError::new(format!("stat {}: {err}", path.display())))?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            if entry.file_name() == ".git" {
                continue;
            }
            walk_importable(&path, out)?;
            continue;
        }
        let ext = ext_of(&path);
        if is_importable_mesh(&ext) || is_audio(&ext) {
            out.push(path);
        }
    }
    Ok(())
}
