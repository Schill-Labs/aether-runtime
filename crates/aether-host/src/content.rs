//! Project content library: import into `<project>/Content/`, index, thumbnails, reimport, search
//! and placement.
//!
//! An import has two halves so the editor never blocks on one:
//! [`prepare`] is pure CPU and file work and runs on a worker thread ([`ImportQueue`]);
//! [`ContentLibrary::commit`] uploads the decoded result into the bridge caches on the caller's
//! thread and is the only writer of `library.json`.
//!
//! Scenes reference content through stable keys (`content:<id>#<part>`), so a saved scene finds
//! its geometry and textures again after reopening ([`ContentLibrary::rehydrate`]).

use crate::asset_import::{self, DecodedImage, ImportOptions, ImportedScene};
use crate::unified_bridge::UnifiedBridge;
use aether_core::world_doc::{EntityId, MaterialGraphDef, MaterialId, MeshRef, UnifiedScene};
use aether_editor::EditorSession;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

pub const KEY_PREFIX: &str = "content:";
pub const ENV_TAG_PREFIX: &str = "env:content:";
pub const THUMB_SIZE: u32 = 128;
const MAX_ENV_WIDTH: u32 = 1024;
const MAX_RUNNING_IMPORTS: usize = 2;

pub const MESH_EXTENSIONS: &[&str] = &["gltf", "glb", "fbx", "obj"];
pub const TEXTURE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "tga", "bmp"];
pub const ENVIRONMENT_EXTENSIONS: &[&str] = &["hdr", "exr"];
pub const TEXTURE_SLOTS: &[&str] = &["base_color", "metallic_roughness", "normal", "emissive"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentKind {
    Mesh,
    Texture,
    /// High dynamic range image: usable as sky environment and (tonemapped) as a texture.
    Environment,
}

impl ContentKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mesh => "mesh",
            Self::Texture => "texture",
            Self::Environment => "environment",
        }
    }

    pub fn of_path(path: &Path) -> Option<Self> {
        let ext = extension(path);
        let e = ext.as_str();
        if MESH_EXTENSIONS.contains(&e) {
            Some(Self::Mesh)
        } else if TEXTURE_EXTENSIONS.contains(&e) {
            Some(Self::Texture)
        } else if ENVIRONMENT_EXTENSIONS.contains(&e) {
            Some(Self::Environment)
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PartInfo {
    pub name: String,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub base_color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    pub alpha_cutoff: f32,
    pub double_sided: bool,
    pub alpha_blend: bool,
    pub normal_scale: f32,
    /// Material slot to texture key.
    pub textures: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContentEntry {
    /// `<folder>/<file name>` below `Content/`.
    pub id: String,
    pub name: String,
    pub kind: ContentKind,
    /// The file it was imported from; watched for reimport.
    pub source: String,
    pub source_len: u64,
    pub source_mtime_ms: u64,
    /// PNG path below `Content/`.
    pub thumbnail: String,
    #[serde(default)]
    pub parts: Vec<PartInfo>,
    #[serde(default)]
    pub triangles: u64,
    #[serde(default)]
    pub vertices: u64,
    #[serde(default)]
    pub images: u32,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Things the importer could not carry over, shown to the user.
    #[serde(default)]
    pub notes: Vec<String>,
    /// Incremented on every successful reimport.
    pub revision: u32,
}

#[derive(Clone)]
pub struct EnvImage {
    pub width: u32,
    pub height: u32,
    /// Linear RGB.
    pub rgb: Vec<f32>,
}

pub enum Payload {
    Mesh(Box<ImportedScene>),
    Texture(DecodedImage),
    Environment {
        env: EnvImage,
        preview: DecodedImage,
    },
}

pub struct Prepared {
    pub entry: ContentEntry,
    pub payload: Payload,
}

#[derive(Clone, Debug)]
pub struct ImportRequest {
    pub source: PathBuf,
    /// The project's `Content` directory.
    pub content_dir: PathBuf,
    pub id: String,
    pub revision: u32,
}

#[derive(Default, Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    entries: Vec<ContentEntry>,
}

#[derive(Default)]
pub struct ContentLibrary {
    root: Option<PathBuf>,
    entries: BTreeMap<String, ContentEntry>,
    /// Ids being imported right now, each with its source file.
    reserved: BTreeMap<String, String>,
    /// Revision of each asset this project has uploaded to the bridge. The bridge caches are
    /// keyed by content id, which another project may reuse, so a cache hit alone proves nothing.
    uploaded: BTreeMap<String, u32>,
    environments: BTreeMap<String, EnvImage>,
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

fn sanitize(raw: &str) -> String {
    let s: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let s = s.trim_matches('.').to_string();
    if s.is_empty() {
        "asset".into()
    } else {
        s
    }
}

fn stamp(path: &Path) -> Result<(u64, u64), String> {
    let meta = fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64);
    Ok((meta.len(), mtime))
}

fn safe_relative(raw: &str) -> Option<PathBuf> {
    let p = PathBuf::from(raw.replace('\\', "/"));
    // ':' is refused on every platform: a drive or stream path written on one OS
    // must not become a plain name on another.
    if p.as_os_str().is_empty() || p.is_absolute() || raw.contains(':') {
        return None;
    }
    p.components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        .then_some(p)
}

/// A content id is `folder/file`, both plain names.
fn valid_id(id: &str) -> bool {
    safe_relative(id).is_some_and(|p| {
        id.split('/').count() == 2
            && p.components().count() == 2
            && p.components().all(|c| matches!(c, Component::Normal(_)))
    })
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn gltf_uris(json: &[u8]) -> Vec<String> {
    let Ok(doc) = serde_json::from_slice::<serde_json::Value>(json) else {
        return Vec::new();
    };
    ["buffers", "images"]
        .iter()
        .filter_map(|k| doc.get(*k).and_then(|v| v.as_array()))
        .flatten()
        .filter_map(|v| v.get("uri").and_then(|u| u.as_str()))
        .filter(|u| !u.starts_with("data:"))
        .map(percent_decode)
        .collect()
}

/// Files the source refers to by relative path, which must travel with it into the project.
pub fn referenced_files(source: &Path) -> Vec<String> {
    let Ok(bytes) = fs::read(source) else {
        return Vec::new();
    };
    match extension(source).as_str() {
        "gltf" => gltf_uris(&bytes),
        "glb" => {
            if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
                return Vec::new();
            }
            let len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            bytes.get(20..20 + len).map(gltf_uris).unwrap_or_default()
        }
        "obj" => {
            let text = String::from_utf8_lossy(&bytes);
            let mut out = Vec::new();
            for lib in text
                .lines()
                .filter_map(|l| l.trim().strip_prefix("mtllib "))
            {
                let lib = lib.trim().to_string();
                if let Some(rel) = safe_relative(&lib) {
                    let mtl = source.parent().unwrap_or(Path::new(".")).join(&rel);
                    let dir = rel.parent().map(Path::to_path_buf).unwrap_or_default();
                    let mtl_dir = source.parent().unwrap_or(Path::new(".")).join(&dir);
                    for line in fs::read_to_string(mtl).unwrap_or_default().lines() {
                        let line = line.split('#').next().unwrap_or("").trim();
                        let Some((key, rest)) = line.split_once(char::is_whitespace) else {
                            continue;
                        };
                        let key = key.to_ascii_lowercase();
                        if !(key.starts_with("map_") || key == "bump" || key == "norm") {
                            continue;
                        }
                        // The rest is a file name that may hold spaces, unless options such as
                        // `-s 1 1 1` come first; then the file name is the last word.
                        let whole = rest.trim();
                        let file = if mtl_dir.join(whole).is_file() {
                            Some(whole)
                        } else {
                            rest.split_whitespace().next_back()
                        };
                        if let Some(file) = file {
                            out.push(dir.join(file).to_string_lossy().replace('\\', "/"));
                        }
                    }
                }
                out.push(lib);
            }
            out
        }
        "fbx" if !bytes.starts_with(b"Kaydara FBX Binary") => String::from_utf8_lossy(&bytes)
            .lines()
            .filter(|l| l.trim_start().starts_with("RelativeFilename:"))
            .filter_map(|l| l.split('"').nth(1))
            .map(|s| s.replace('\\', "/"))
            .collect(),
        _ => Vec::new(),
    }
}

fn downsample(img: &DecodedImage, max: u32) -> DecodedImage {
    let scale = (max as f32 / img.width.max(img.height).max(1) as f32).min(1.0);
    let w = ((img.width as f32 * scale).round() as u32).max(1);
    let h = ((img.height as f32 * scale).round() as u32).max(1);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let y0 = y * img.height / h;
        let y1 = ((y + 1) * img.height / h).max(y0 + 1).min(img.height);
        for x in 0..w {
            let x0 = x * img.width / w;
            let x1 = ((x + 1) * img.width / w).max(x0 + 1).min(img.width);
            let mut sum = [0u64; 4];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * img.width + sx) * 4) as usize;
                    #[allow(clippy::needless_range_loop)]
                    for c in 0..4 {
                        sum[c] += u64::from(img.rgba[i + c]);
                    }
                }
            }
            let n = u64::from((x1 - x0) * (y1 - y0));
            rgba.extend(sum.map(|s| (s / n) as u8));
        }
    }
    DecodedImage {
        width: w,
        height: h,
        rgba,
    }
}

fn linear_to_srgb8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0 + 0.5) as u8
}

/// Software render of the imported geometry from a three-quarter view, so thumbnails need no GPU
/// and can be produced on the import worker.
pub fn mesh_thumbnail(scene: &ImportedScene, size: u32) -> DecodedImage {
    let n = (size * size) as usize;
    let mut rgba: Vec<u8> = [30u8, 32, 38, 255].repeat(n);
    let mut depth = vec![f32::NEG_INFINITY; n];
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for part in &scene.parts {
        for v in &part.mesh.vertices {
            lo = lo.min(Vec3::from_array(v.position));
            hi = hi.max(Vec3::from_array(v.position));
        }
    }
    if !lo.is_finite() || !hi.is_finite() {
        return DecodedImage {
            width: size,
            height: size,
            rgba,
        };
    }
    let center = (lo + hi) * 0.5;
    let view = Mat4::from_rotation_x(0.42) * Mat4::from_rotation_y(-0.6);
    let radius = ((hi - lo).length() * 0.5).max(1e-4);
    let scale = size as f32 * 0.48 / radius;
    let light = Vec3::new(0.4, 0.7, 0.6).normalize();
    for part in &scene.parts {
        let tex = part.base_color.and_then(|i| scene.images.get(i));
        let pts: Vec<Vec3> = part
            .mesh
            .vertices
            .iter()
            .map(|v| view.transform_point3(Vec3::from_array(v.position) - center))
            .collect();
        for tri in part.mesh.indices.as_chunks::<3>().0 {
            let ids = [tri[0] as usize, tri[1] as usize, tri[2] as usize];
            if ids.iter().any(|&i| i >= pts.len()) {
                continue;
            }
            let p = ids.map(|i| pts[i]);
            let normal = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let shade = 0.28 + 0.72 * normal.dot(light).abs();
            let s = p.map(|q| {
                (
                    size as f32 * 0.5 + q.x * scale,
                    size as f32 * 0.5 - q.y * scale,
                    q.z,
                )
            });
            let area =
                (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
            if area.abs() < 1e-9 {
                continue;
            }
            let min_x = s
                .iter()
                .map(|v| v.0)
                .fold(f32::INFINITY, f32::min)
                .floor()
                .max(0.0) as u32;
            let max_x = s
                .iter()
                .map(|v| v.0)
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil() as u32;
            let min_y = s
                .iter()
                .map(|v| v.1)
                .fold(f32::INFINITY, f32::min)
                .floor()
                .max(0.0) as u32;
            let max_y = s
                .iter()
                .map(|v| v.1)
                .fold(f32::NEG_INFINITY, f32::max)
                .ceil() as u32;
            for y in min_y..=max_y.min(size - 1) {
                for x in min_x..=max_x.min(size - 1) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let w0 = ((s[1].0 - px) * (s[2].1 - py) - (s[2].0 - px) * (s[1].1 - py)) / area;
                    let w1 = ((s[2].0 - px) * (s[0].1 - py) - (s[0].0 - px) * (s[2].1 - py)) / area;
                    let w2 = 1.0 - w0 - w1;
                    if w0 < -1e-3 || w1 < -1e-3 || w2 < -1e-3 {
                        continue;
                    }
                    let z = w0 * s[0].2 + w1 * s[1].2 + w2 * s[2].2;
                    let at = (y * size + x) as usize;
                    if z <= depth[at] {
                        continue;
                    }
                    depth[at] = z;
                    let mut color = part.base_color_factor.map(linear_to_srgb8).map(f32::from);
                    if let Some(img) = tex {
                        if part.texcoords.len() == pts.len() && img.width > 0 && img.height > 0 {
                            let uv = |c: usize| {
                                w0 * part.texcoords[ids[0]][c]
                                    + w1 * part.texcoords[ids[1]][c]
                                    + w2 * part.texcoords[ids[2]][c]
                            };
                            let tx = ((uv(0).rem_euclid(1.0) * img.width as f32) as u32)
                                .min(img.width - 1);
                            let ty = ((uv(1).rem_euclid(1.0) * img.height as f32) as u32)
                                .min(img.height - 1);
                            let i = ((ty * img.width + tx) * 4) as usize;
                            #[allow(clippy::needless_range_loop)]
                            for c in 0..3 {
                                color[c] *= f32::from(img.rgba[i + c]) / 255.0;
                            }
                        }
                    }
                    for c in 0..3 {
                        rgba[at * 4 + c] = (color[c] * shade).min(255.0) as u8;
                    }
                }
            }
        }
    }
    DecodedImage {
        width: size,
        height: size,
        rgba,
    }
}

fn decode_environment(bytes: &[u8], ext: &str) -> Result<EnvImage, String> {
    let format = if ext == "exr" {
        image::ImageFormat::OpenExr
    } else {
        image::ImageFormat::Hdr
    };
    let img = image::load_from_memory_with_format(bytes, format)
        .map_err(|e| format!("{} decode error: {e}", ext.to_ascii_uppercase()))?
        .to_rgb32f();
    let (sw, sh) = img.dimensions();
    if sw < 4 || sh < 4 {
        return Err(format!("environment image {sw}x{sh} is smaller than 4x4"));
    }
    let w = (sw.min(MAX_ENV_WIDTH) / 4) * 4;
    let h = ((u64::from(sh) * u64::from(w) / u64::from(sw)) as u32 / 4).max(1) * 4;
    let src = img.as_raw();
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        let y0 = y * sh / h;
        let y1 = ((y + 1) * sh / h).max(y0 + 1).min(sh);
        for x in 0..w {
            let x0 = x * sw / w;
            let x1 = ((x + 1) * sw / w).max(x0 + 1).min(sw);
            let mut sum = [0.0f64; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let i = ((sy * sw + sx) * 3) as usize;
                    for c in 0..3 {
                        let v = src[i + c];
                        sum[c] += if v.is_finite() {
                            f64::from(v.max(0.0))
                        } else {
                            0.0
                        };
                    }
                }
            }
            let n = f64::from((x1 - x0) * (y1 - y0));
            rgb.extend(sum.map(|s| (s / n).min(65000.0) as f32));
        }
    }
    Ok(EnvImage {
        width: w,
        height: h,
        rgb,
    })
}

fn tonemap(env: &EnvImage) -> DecodedImage {
    let mut rgba = Vec::with_capacity((env.width * env.height * 4) as usize);
    for px in env.rgb.as_chunks::<3>().0 {
        for &c in px {
            rgba.push(linear_to_srgb8(c / (1.0 + c)));
        }
        rgba.push(255);
    }
    DecodedImage {
        width: env.width,
        height: env.height,
        rgba,
    }
}

fn part_infos(id: &str, scene: &ImportedScene) -> Vec<PartInfo> {
    scene
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let mut lo = Vec3::splat(f32::INFINITY);
            let mut hi = Vec3::splat(f32::NEG_INFINITY);
            for v in &p.mesh.vertices {
                lo = lo.min(Vec3::from_array(v.position));
                hi = hi.max(Vec3::from_array(v.position));
            }
            if !lo.is_finite() {
                lo = Vec3::ZERO;
                hi = Vec3::ZERO;
            }
            let mut textures = BTreeMap::new();
            for (slot, idx, srgb) in image_slots(p) {
                if idx < scene.images.len() {
                    textures.insert(slot.to_string(), image_key(id, idx, srgb));
                }
            }
            PartInfo {
                name: if p.name.trim().is_empty() {
                    format!("part{i}")
                } else {
                    p.name.clone()
                },
                bounds_min: lo.to_array(),
                bounds_max: hi.to_array(),
                base_color: p.base_color_factor,
                metallic: p.metallic_factor,
                roughness: p.roughness_factor,
                emissive: p.mesh.emission,
                alpha_cutoff: p.alpha_cutoff,
                double_sided: p.double_sided,
                alpha_blend: p.alpha_blend,
                normal_scale: p.normal_scale,
                textures,
            }
        })
        .collect()
}

fn image_slots(
    p: &asset_import::ImportedPart,
) -> impl Iterator<Item = (&'static str, usize, bool)> {
    [
        ("base_color", p.base_color, true),
        ("metallic_roughness", p.metallic_roughness, false),
        ("emissive", p.emissive, true),
        ("normal", p.normal, false),
    ]
    .into_iter()
    .filter_map(|(s, i, srgb)| i.map(|i| (s, i, srgb)))
}

pub fn mesh_key(id: &str, part: usize) -> String {
    format!("{KEY_PREFIX}{id}#{part}")
}

fn image_key(id: &str, index: usize, srgb: bool) -> String {
    format!(
        "{KEY_PREFIX}{id}#img{index}:{}",
        if srgb { "srgb" } else { "lin" }
    )
}

pub fn texture_key(id: &str, slot: &str) -> String {
    let srgb = matches!(slot, "base_color" | "emissive");
    format!("{KEY_PREFIX}{id}#tex:{}", if srgb { "srgb" } else { "lin" })
}

/// The content id inside a `content:<id>#...` key.
pub fn id_of_key(key: &str) -> Option<&str> {
    key.strip_prefix(KEY_PREFIX)
        .map(|rest| rest.split_once('#').map_or(rest, |(id, _)| id))
}

/// Run `work`, turning a panic in a decoder into an error the caller can report.
fn contained<T>(what: &str, work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|_| Err(format!("the importer crashed on {what}")))
}

fn check_pixels(img: &DecodedImage) -> Result<(), String> {
    let wanted = u64::from(img.width) * u64::from(img.height) * 4;
    if wanted == 0 || img.rgba.len() as u64 != wanted {
        return Err(format!(
            "a {}x{} image decoded to {} bytes instead of {wanted}",
            img.width,
            img.height,
            img.rgba.len()
        ));
    }
    Ok(())
}

fn decode(kind: ContentKind, file: &Path) -> Result<Payload, String> {
    let payload = contained("this file", || decode_unchecked(kind, file))?;
    match &payload {
        Payload::Mesh(scene) => scene.images.iter().try_for_each(check_pixels)?,
        Payload::Texture(img) => check_pixels(img)?,
        Payload::Environment { preview, .. } => check_pixels(preview)?,
    }
    Ok(payload)
}

fn decode_unchecked(kind: ContentKind, file: &Path) -> Result<Payload, String> {
    match kind {
        ContentKind::Mesh => {
            let scene = asset_import::import_asset(file, &ImportOptions::default())?;
            if scene.parts.is_empty() || scene.total_triangles == 0 {
                return Err("the file contains no triangle meshes".into());
            }
            Ok(Payload::Mesh(Box::new(scene)))
        }
        ContentKind::Texture => {
            let bytes = fs::read(file).map_err(|e| e.to_string())?;
            let img = asset_import::decode_image_bytes(&bytes, Some(&extension(file)))?;
            Ok(Payload::Texture(img))
        }
        ContentKind::Environment => {
            let bytes = fs::read(file).map_err(|e| e.to_string())?;
            let env = decode_environment(&bytes, &extension(file))?;
            let preview = tonemap(&env);
            Ok(Payload::Environment { env, preview })
        }
    }
}

/// Copy the source (and the files it refers to) into the project, decode it and draw its
/// thumbnail. The new files replace an earlier import only after decoding succeeded, so a broken
/// source never destroys good content.
pub fn prepare(req: &ImportRequest, progress: &dyn Fn(f32, &str)) -> Result<Prepared, String> {
    let kind = ContentKind::of_path(&req.source)
        .ok_or_else(|| format!("unsupported file type: {}", req.source.display()))?;
    let (len, mtime) = stamp(&req.source)?;
    let (folder, file_name) = req
        .id
        .split_once('/')
        .ok_or_else(|| format!("bad content id '{}'", req.id))?;
    // Unique per job: two imports of the same name must never share (or delete) a folder.
    static JOB: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let job = JOB.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let staging = req
        .content_dir
        .join(".staging")
        .join(format!("{folder}.{}.{job}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let result = contained("this file", || {
        fs::create_dir_all(&staging).map_err(|e| format!("create staging folder: {e}"))?;
        progress(0.05, "copying");
        let mut copied = vec![PathBuf::from(file_name)];
        let mut notes = Vec::new();
        fs::copy(&req.source, staging.join(file_name))
            .map_err(|e| format!("copy {}: {e}", req.source.display()))?;
        let source_dir = req.source.parent().unwrap_or(Path::new("."));
        for raw in referenced_files(&req.source) {
            let Some(rel) = safe_relative(&raw) else {
                notes.push(format!(
                    "reference '{raw}' points outside the asset folder and was not copied"
                ));
                continue;
            };
            let from = source_dir.join(&rel);
            if !from.is_file() {
                notes.push(format!("referenced file '{raw}' is missing"));
                continue;
            }
            let to = staging.join(&rel);
            if let Some(p) = to.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            fs::copy(&from, &to).map_err(|e| format!("copy {raw}: {e}"))?;
            copied.push(rel);
        }
        progress(0.25, "decoding");
        let payload = decode(kind, &staging.join(file_name))?;
        progress(0.75, "thumbnail");
        let mut entry = ContentEntry {
            id: req.id.clone(),
            name: Path::new(file_name)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| file_name.to_string()),
            kind,
            source: req.source.to_string_lossy().into_owned(),
            source_len: len,
            source_mtime_ms: mtime,
            thumbnail: format!("{folder}/{file_name}.thumb.png"),
            parts: Vec::new(),
            triangles: 0,
            vertices: 0,
            images: 0,
            width: 0,
            height: 0,
            notes,
            revision: req.revision,
        };
        let thumb = match &payload {
            Payload::Mesh(scene) => {
                entry.parts = part_infos(&req.id, scene);
                entry.triangles = scene.total_triangles as u64;
                entry.vertices = scene.total_vertices as u64;
                entry.images = scene.images.len() as u32;
                if !scene.skeleton_joints.is_empty() {
                    entry.notes.push(
                        "skinned mesh: placed in its bind pose; animation is not imported by the content browser"
                            .into(),
                    );
                }
                mesh_thumbnail(scene, THUMB_SIZE)
            }
            Payload::Texture(img) => {
                entry.width = img.width;
                entry.height = img.height;
                entry.images = 1;
                downsample(img, THUMB_SIZE)
            }
            Payload::Environment { preview, .. } => {
                entry.width = preview.width;
                entry.height = preview.height;
                entry.images = 1;
                downsample(preview, THUMB_SIZE)
            }
        };
        let thumb_name = format!("{file_name}.thumb.png");
        crate::app::write_rgba8_png(
            &staging.join(&thumb_name),
            thumb.width,
            thumb.height,
            &thumb.rgba,
        )?;
        copied.push(PathBuf::from(thumb_name));
        progress(0.9, "installing");
        let dest = req.content_dir.join(folder);
        for rel in &copied {
            let to = dest.join(rel);
            if let Some(p) = to.parent() {
                fs::create_dir_all(p).map_err(|e| e.to_string())?;
            }
            let from = staging.join(rel);
            if from.is_file() {
                let _ = fs::remove_file(&to);
                fs::rename(&from, &to).map_err(|e| format!("install {}: {e}", to.display()))?;
            }
        }
        progress(1.0, "ready");
        Ok(Prepared { entry, payload })
    });
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_dir(req.content_dir.join(".staging"));
    result
}

impl ContentLibrary {
    /// Open (or create on first import) the library of the project at `root`.
    pub fn open(&mut self, root: &Path) -> Result<(), String> {
        let index = root.join("Content").join("library.json");
        let mut entries = BTreeMap::new();
        if index.is_file() {
            let text = fs::read_to_string(&index).map_err(|e| e.to_string())?;
            let file: IndexFile = serde_json::from_str(&text)
                .map_err(|e| format!("{} is damaged: {e}", index.display()))?;
            // The file is data from disk: its ids and paths are joined into folders.
            if let Some(bad) = file
                .entries
                .iter()
                .find(|e| !valid_id(&e.id) || safe_relative(&e.thumbnail).is_none())
            {
                return Err(format!(
                    "{} is damaged: unsafe content id '{}'",
                    index.display(),
                    bad.id
                ));
            }
            entries = file
                .entries
                .into_iter()
                .map(|e| (e.id.clone(), e))
                .collect();
        }
        if self.root.as_deref() != Some(root) {
            // Imports still running for this same project keep their reservations.
            self.reserved.clear();
        }
        self.root = Some(root.to_path_buf());
        self.entries = entries;
        self.uploaded.clear();
        self.environments.clear();
        Ok(())
    }

    /// The nearest ancestor of `path` that holds a content library.
    pub fn find_root(path: &Path) -> Option<PathBuf> {
        path.ancestors()
            .skip(1)
            .find(|a| a.join("Content").join("library.json").is_file())
            .map(Path::to_path_buf)
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn content_dir(&self) -> Result<PathBuf, String> {
        self.root
            .as_ref()
            .map(|r| r.join("Content"))
            .ok_or_else(|| "no project is open; open a project folder first".to_string())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&ContentEntry> {
        self.entries.get(id)
    }

    /// Resolve an id, or a unique asset name, to an id.
    pub fn resolve(&self, what: &str) -> Result<String, String> {
        if self.entries.contains_key(what) {
            return Ok(what.to_string());
        }
        let hits: Vec<&String> = self
            .entries
            .values()
            .filter(|e| e.name.eq_ignore_ascii_case(what))
            .map(|e| &e.id)
            .collect();
        match hits.as_slice() {
            [one] => Ok((*one).clone()),
            [] => Err(format!("no asset '{what}' in the content library")),
            many => Err(format!(
                "'{what}' is ambiguous: {}",
                many.iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
        }
    }

    /// Case-insensitive search: every word of `query` must occur in the name, id or kind.
    pub fn search(&self, query: &str, kind: Option<ContentKind>) -> Vec<&ContentEntry> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        self.entries
            .values()
            .filter(|e| kind.is_none_or(|k| e.kind == k))
            .filter(|e| {
                let hay = format!("{} {} {}", e.name, e.id, e.kind.as_str()).to_ascii_lowercase();
                words.iter().all(|w| hay.contains(w))
            })
            .collect()
    }

    pub fn thumbnail(&self, id: &str) -> Option<DecodedImage> {
        let e = self.entries.get(id)?;
        let bytes = fs::read(self.content_dir().ok()?.join(&e.thumbnail)).ok()?;
        asset_import::decode_image_bytes(&bytes, Some("png")).ok()
    }

    /// Reserve a destination for importing `source`. Importing a file that is already in the
    /// library reimports it under the same id.
    pub fn plan(&mut self, source: &Path) -> Result<ImportRequest, String> {
        let content_dir = self.content_dir()?;
        if ContentKind::of_path(source).is_none() {
            return Err(format!(
                "unsupported file type '.{}'; supported: {}",
                extension(source),
                [MESH_EXTENSIONS, TEXTURE_EXTENSIONS, ENVIRONMENT_EXTENSIONS]
                    .concat()
                    .join(", ")
            ));
        }
        if !source.is_file() {
            return Err(format!("file not found: {}", source.display()));
        }
        let source = std::path::absolute(source).map_err(|e| e.to_string())?;
        let text = source.to_string_lossy().into_owned();
        if let Some((id, _)) = self.reserved.iter().find(|(_, s)| **s == text) {
            return Err(format!("'{id}' is already being imported"));
        }
        if let Some(e) = self.entries.values().find(|e| e.source == text) {
            let (id, revision) = (e.id.clone(), e.revision + 1);
            self.reserved.insert(id.clone(), text);
            return Ok(ImportRequest {
                source,
                content_dir,
                id,
                revision,
            });
        }
        let file = sanitize(
            &source
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let stem = sanitize(
            &source
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        let taken =
            |folder: &str, lib: &Self| {
                let prefix = format!("{folder}/");
                lib.entries.keys().chain(lib.reserved.keys()).any(|k| {
                    k.len() >= prefix.len() && k[..prefix.len()].eq_ignore_ascii_case(&prefix)
                }) || content_dir.join(folder).exists()
            };
        let mut folder = stem.clone();
        let mut n = 2;
        while taken(&folder, self) {
            folder = format!("{stem}_{n}");
            n += 1;
        }
        let id = format!("{folder}/{file}");
        self.reserved.insert(id.clone(), text);
        Ok(ImportRequest {
            source,
            content_dir,
            id,
            revision: 1,
        })
    }

    /// Give up a reservation made by [`ContentLibrary::plan`] after a failed import.
    pub fn release(&mut self, id: &str) {
        self.reserved.remove(id);
    }

    fn save_index(&self) -> Result<(), String> {
        let dir = self.content_dir()?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let file = IndexFile {
            version: 1,
            entries: self.entries.values().cloned().collect(),
        };
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        let tmp = dir.join("library.json.tmp");
        fs::write(&tmp, text).map_err(|e| e.to_string())?;
        fs::rename(&tmp, dir.join("library.json")).map_err(|e| e.to_string())
    }

    fn upload(&mut self, bridge: &mut UnifiedBridge, id: &str, payload: Payload) {
        if let Some(e) = self.entries.get(id) {
            self.uploaded.insert(id.to_string(), e.revision);
        }
        match payload {
            Payload::Mesh(scene) => {
                let mut wanted: BTreeSet<(usize, bool)> = BTreeSet::new();
                for (i, part) in scene.parts.iter().enumerate() {
                    bridge.upsert_mesh_asset(
                        mesh_key(id, i),
                        part.mesh.vertices.clone(),
                        part.mesh.indices.clone(),
                        part.texcoords.clone(),
                        part.tangents.clone(),
                        part.mesh.emission,
                    );
                    wanted.extend(image_slots(part).map(|(_, idx, srgb)| (idx, srgb)));
                }
                for (idx, srgb) in wanted {
                    if let Some(img) = scene.images.get(idx) {
                        bridge.upsert_texture_asset(
                            image_key(id, idx, srgb),
                            img.width,
                            img.height,
                            img.rgba.clone(),
                            srgb,
                        );
                    }
                }
            }
            Payload::Texture(img) => upload_texture(bridge, id, img),
            Payload::Environment { env, preview } => {
                upload_texture(bridge, id, preview);
                self.environments.insert(id.to_string(), env);
            }
        }
    }

    /// Install a prepared import: upload to the bridge caches and record it in the index.
    pub fn commit(
        &mut self,
        bridge: &mut UnifiedBridge,
        prepared: Prepared,
    ) -> Result<ContentEntry, String> {
        let entry = prepared.entry;
        self.reserved.remove(&entry.id);
        self.entries.insert(entry.id.clone(), entry.clone());
        self.upload(bridge, &entry.id, prepared.payload);
        self.save_index()?;
        Ok(entry)
    }

    /// Import on the calling thread (agents and scripts; the editor UI uses [`ImportQueue`]).
    pub fn import_now(
        &mut self,
        bridge: &mut UnifiedBridge,
        source: &Path,
    ) -> Result<ContentEntry, String> {
        let req = self.plan(source)?;
        match prepare(&req, &|_, _| {}) {
            Ok(p) => self.commit(bridge, p),
            Err(e) => {
                self.release(&req.id);
                Err(e)
            }
        }
    }

    /// Entries whose source file changed since they were imported.
    pub fn stale(&self) -> Vec<String> {
        self.entries
            .values()
            .filter(|e| {
                stamp(Path::new(&e.source))
                    .is_ok_and(|(len, mtime)| len != e.source_len || mtime != e.source_mtime_ms)
            })
            .map(|e| e.id.clone())
            .collect()
    }

    /// Upload an asset's geometry, textures or sky unless the bridge already holds them.
    pub fn ensure_loaded(&mut self, bridge: &mut UnifiedBridge, id: &str) -> Result<(), String> {
        let e = self
            .entries
            .get(id)
            .ok_or_else(|| format!("no asset '{id}' in the content library"))?;
        let current = self.uploaded.get(id) == Some(&e.revision);
        let cached = match e.kind {
            ContentKind::Mesh => bridge.has_mesh_asset(&mesh_key(id, 0)),
            ContentKind::Texture => bridge
                .cached_texture(&texture_key(id, "base_color"))
                .is_some(),
            ContentKind::Environment => self.environments.contains_key(id),
        };
        if current && cached {
            return Ok(());
        }
        let payload = decode(e.kind, &self.content_dir()?.join(&e.id))?;
        self.upload(bridge, id, payload);
        Ok(())
    }

    pub fn environment(&self, id: &str) -> Option<&EnvImage> {
        self.environments.get(id)
    }

    /// Content ids the scene refers to.
    pub fn referenced_ids(scene: &UnifiedScene) -> BTreeSet<String> {
        let meshes = scene
            .entities
            .values()
            .filter_map(|e| e.mesh.as_ref())
            .map(|m| m.asset_path.as_str());
        let textures = scene
            .materials
            .values()
            .flat_map(|m| m.textures.values())
            .map(String::as_str);
        let mut ids: BTreeSet<String> = meshes
            .chain(textures)
            .filter_map(id_of_key)
            .map(str::to_string)
            .collect();
        if let Some(env) = environment_of(scene) {
            ids.insert(env);
        }
        ids
    }

    /// Load every asset the bridge's scene refers to from the project's own copies. Returns the
    /// ids that could not be loaded, each with the reason.
    pub fn rehydrate(&mut self, bridge: &mut UnifiedBridge) -> Vec<(String, String)> {
        let mut failed = Vec::new();
        for id in Self::referenced_ids(&bridge.scene) {
            let loaded = self
                .entries
                .get(&id)
                .cloned()
                .ok_or_else(|| "not in the content library".to_string())
                .and_then(|e| {
                    let file = self.content_dir()?.join(&e.id);
                    decode(e.kind, &file)
                });
            match loaded {
                Ok(payload) => self.upload(bridge, &id, payload),
                Err(e) => failed.push((id, e)),
            }
        }
        failed
    }
}

fn upload_texture(bridge: &mut UnifiedBridge, id: &str, img: DecodedImage) {
    for (slot, srgb) in [("base_color", true), ("normal", false)] {
        bridge.upsert_texture_asset(
            texture_key(id, slot),
            img.width,
            img.height,
            img.rgba.clone(),
            srgb,
        );
    }
}

fn root_entity(scene: &UnifiedScene) -> Option<EntityId> {
    scene
        .entities
        .values()
        .find(|e| e.parent.is_none() && e.tags.contains("root"))
        .map(|e| e.id)
}

fn part_material(
    tx: &mut aether_editor::Tx<'_>,
    id: &str,
    index: usize,
    info: &PartInfo,
) -> MaterialId {
    let marker = mesh_key(id, index);
    if let Some(m) = tx.scene().materials.values().find(|m| m.preset == marker) {
        return m.id;
    }
    tx.add_material(MaterialGraphDef {
        name: format!("{}_mat", info.name),
        preset: marker,
        base_color: [
            info.base_color[0],
            info.base_color[1],
            info.base_color[2],
            1.0,
        ],
        metallic: info.metallic,
        roughness: info.roughness,
        emissive: info.emissive,
        alpha_cutoff: info.alpha_cutoff,
        double_sided: info.double_sided,
        alpha_blend: info.alpha_blend,
        detail_bump: info.normal_scale,
        textures: info.textures.clone(),
        ..Default::default()
    })
}

/// Put a mesh asset into the scene as one undoable edit. Placements of the same asset share its
/// materials. Returns the top entity, which becomes the selection.
pub fn place(
    session: &mut EditorSession,
    scene: &mut UnifiedScene,
    entry: &ContentEntry,
    position: [f32; 3],
    scale: f32,
) -> Result<EntityId, String> {
    if entry.kind != ContentKind::Mesh {
        return Err(format!(
            "'{}' is a {}, not a mesh",
            entry.name,
            entry.kind.as_str()
        ));
    }
    if position.iter().any(|v| !v.is_finite()) || !scale.is_finite() || scale <= 0.0 {
        return Err("position must be finite and scale greater than zero".into());
    }
    let root = root_entity(scene);
    session.edit(scene, &format!("place {}", entry.name), |tx, selection| {
        let group = (entry.parts.len() > 1).then(|| tx.spawn(&entry.name));
        let mut top = None;
        for (i, info) in entry.parts.iter().enumerate() {
            let material = part_material(tx, &entry.id, i, info);
            let name = if group.is_some() {
                &info.name
            } else {
                &entry.name
            };
            let e = tx.spawn(name);
            {
                let ent = tx.entity(e)?;
                ent.tags.insert("content".into());
                ent.material = Some(material);
                ent.mesh = Some(MeshRef {
                    asset_path: mesh_key(&entry.id, i),
                    submesh_index: i as u32,
                    bounds_min: info.bounds_min,
                    bounds_max: info.bounds_max,
                    ..Default::default()
                });
            }
            match group {
                Some(g) => tx.attach(e, Some(g))?,
                None => top = Some(e),
            }
        }
        let top = group.or(top).ok_or("the asset has no parts")?;
        tx.attach(top, root)?;
        {
            let t = &mut tx.entity(top)?.transform;
            t.translation = position;
            t.scale = [scale; 3];
        }
        *selection = vec![top];
        Ok(top)
    })
}

/// Assign a texture or environment asset to a material slot.
pub fn assign_texture(
    session: &mut EditorSession,
    scene: &mut UnifiedScene,
    material: MaterialId,
    slot: &str,
    entry: Option<&ContentEntry>,
) -> Result<(), String> {
    if !TEXTURE_SLOTS.contains(&slot) {
        return Err(format!(
            "unknown texture slot '{slot}'; slots: {}",
            TEXTURE_SLOTS.join(", ")
        ));
    }
    if let Some(e) = entry {
        if e.kind == ContentKind::Mesh {
            return Err(format!("'{}' is a mesh, not a texture", e.name));
        }
    }
    session.edit(scene, &format!("texture {slot}"), |tx, _| {
        let m = tx.material(material)?;
        match entry {
            Some(e) => {
                m.textures
                    .insert(slot.to_string(), texture_key(&e.id, slot));
            }
            None => {
                m.textures.remove(slot);
            }
        }
        Ok(())
    })
}

pub fn environment_of(scene: &UnifiedScene) -> Option<String> {
    let root = root_entity(scene)?;
    scene.entities[&root]
        .tags
        .iter()
        .find_map(|t| t.strip_prefix(ENV_TAG_PREFIX))
        .map(str::to_string)
}

/// Choose the scene's sky environment (stored on the scene root), or clear it.
pub fn set_environment(
    session: &mut EditorSession,
    scene: &mut UnifiedScene,
    entry: Option<&ContentEntry>,
) -> Result<(), String> {
    if let Some(e) = entry {
        if e.kind != ContentKind::Environment {
            return Err(format!("'{}' is not an HDR or EXR environment", e.name));
        }
    }
    let root = root_entity(scene).ok_or("the scene has no root entity")?;
    session.edit(scene, "environment", |tx, _| {
        let ent = tx.entity(root)?;
        ent.tags.retain(|t| !t.starts_with(ENV_TAG_PREFIX));
        if let Some(e) = entry {
            ent.tags.insert(format!("{ENV_TAG_PREFIX}{}", e.id));
        }
        Ok(())
    })
}

struct Running {
    job: u64,
    request: ImportRequest,
    status: Arc<Mutex<(f32, String)>>,
    handle: std::thread::JoinHandle<Result<Prepared, String>>,
}

pub struct JobStatus {
    pub job: u64,
    pub id: String,
    pub fraction: f32,
    pub stage: String,
}

pub struct Finished {
    pub job: u64,
    pub id: String,
    pub result: Result<Prepared, String>,
}

/// Background imports. Nothing here blocks the caller: [`ImportQueue::poll`] only collects jobs
/// that have already finished.
#[derive(Default)]
pub struct ImportQueue {
    next: u64,
    waiting: VecDeque<(u64, ImportRequest)>,
    running: Vec<Running>,
}

impl ImportQueue {
    pub fn submit(&mut self, request: ImportRequest) -> u64 {
        self.next += 1;
        self.waiting.push_back((self.next, request));
        self.start_waiting();
        self.next
    }

    fn start_waiting(&mut self) {
        while self.running.len() < MAX_RUNNING_IMPORTS {
            let Some((job, request)) = self.waiting.pop_front() else {
                return;
            };
            let status = Arc::new(Mutex::new((0.0, "starting".to_string())));
            let (shared, req) = (status.clone(), request.clone());
            let handle = std::thread::spawn(move || {
                prepare(&req, &|fraction, stage| {
                    if let Ok(mut s) = shared.lock() {
                        *s = (fraction, stage.to_string());
                    }
                })
            });
            self.running.push(Running {
                job,
                request,
                status,
                handle,
            });
        }
    }

    pub fn pending(&self) -> usize {
        self.running.len() + self.waiting.len()
    }

    pub fn status(&self) -> Vec<JobStatus> {
        let running = self.running.iter().map(|r| {
            let (fraction, stage) = r
                .status
                .lock()
                .map(|s| s.clone())
                .unwrap_or((0.0, "unknown".into()));
            JobStatus {
                job: r.job,
                id: r.request.id.clone(),
                fraction,
                stage,
            }
        });
        let waiting = self.waiting.iter().map(|(job, r)| JobStatus {
            job: *job,
            id: r.id.clone(),
            fraction: 0.0,
            stage: "queued".into(),
        });
        running.chain(waiting).collect()
    }

    pub fn poll(&mut self) -> Vec<Finished> {
        let mut done = Vec::new();
        let mut i = 0;
        while i < self.running.len() {
            if !self.running[i].handle.is_finished() {
                i += 1;
                continue;
            }
            let r = self.running.remove(i);
            let result = r
                .handle
                .join()
                .unwrap_or_else(|_| Err("the importer crashed on this file".to_string()));
            done.push(Finished {
                job: r.job,
                id: r.request.id,
                result,
            });
        }
        self.start_waiting();
        done
    }
}

/// A neutral test model: a textured, gently waved grid of `cells`×`cells` quads written as a
/// self-contained binary glTF. Used by tests and by the import benchmark.
pub fn write_test_glb(path: &Path, cells: u32, texture_size: u32) -> Result<u64, String> {
    let side = cells + 1;
    let mut bin: Vec<u8> = Vec::new();
    let mut lo = [f32::INFINITY; 3];
    let mut hi = [f32::NEG_INFINITY; 3];
    let height = |x: u32, z: u32| ((x as f32 * 0.35).sin() * (z as f32 * 0.35).cos()) * 0.1;
    let step = 4.0 / cells as f32;
    for z in 0..side {
        for x in 0..side {
            let p = [x as f32 * step - 2.0, height(x, z), z as f32 * step - 2.0];
            for c in 0..3 {
                lo[c] = lo[c].min(p[c]);
                hi[c] = hi[c].max(p[c]);
                bin.extend_from_slice(&p[c].to_le_bytes());
            }
        }
    }
    let positions = bin.len();
    for _ in 0..side * side {
        for v in [0.0f32, 1.0, 0.0] {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let normals = bin.len() - positions;
    for z in 0..side {
        for x in 0..side {
            for v in [x as f32 / cells as f32, z as f32 / cells as f32] {
                bin.extend_from_slice(&v.to_le_bytes());
            }
        }
    }
    let uvs = bin.len() - positions - normals;
    let index_start = bin.len();
    for z in 0..cells {
        for x in 0..cells {
            let a = z * side + x;
            for i in [a, a + side, a + 1, a + 1, a + side, a + side + 1] {
                bin.extend_from_slice(&i.to_le_bytes());
            }
        }
    }
    let indices = bin.len() - index_start;
    let mut pixels = Vec::with_capacity((texture_size * texture_size * 4) as usize);
    let tile = (texture_size / 8).max(1);
    for y in 0..texture_size {
        for x in 0..texture_size {
            let c = if (x / tile + y / tile).is_multiple_of(2) {
                [220, 60, 40, 255]
            } else {
                [40, 90, 210, 255]
            };
            pixels.extend_from_slice(&c);
        }
    }
    let tmp = path.with_extension("tex.tmp.png");
    crate::app::write_rgba8_png(&tmp, texture_size, texture_size, &pixels)?;
    let png = fs::read(&tmp).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&tmp);
    let png_start = bin.len();
    bin.extend_from_slice(&png);
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": "grid"}],
        "meshes": [{"name": "grid", "primitives": [{
            "attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2},
            "indices": 3, "material": 0}]}],
        "materials": [{"name": "checker", "pbrMetallicRoughness": {
            "baseColorTexture": {"index": 0}, "metallicFactor": 0.1, "roughnessFactor": 0.7}}],
        "textures": [{"source": 0}],
        "images": [{"bufferView": 4, "mimeType": "image/png"}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": positions},
            {"buffer": 0, "byteOffset": positions, "byteLength": normals},
            {"buffer": 0, "byteOffset": positions + normals, "byteLength": uvs},
            {"buffer": 0, "byteOffset": index_start, "byteLength": indices},
            {"buffer": 0, "byteOffset": png_start, "byteLength": png.len()}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": side * side, "type": "VEC3", "min": lo, "max": hi},
            {"bufferView": 1, "componentType": 5126, "count": side * side, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": side * side, "type": "VEC2"},
            {"bufferView": 3, "componentType": 5125, "count": cells * cells * 6, "type": "SCALAR"}
        ]
    });
    let mut json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    fs::write(path, &out).map_err(|e| e.to_string())?;
    Ok(out.len() as u64)
}

#[cfg(test)]
mod tests {
    /// Catches: a decoder panic taking the calling thread (and the editor) down with it.
    #[test]
    fn a_panicking_decoder_is_an_error() {
        let out: Result<(), String> = super::contained("test.glb", || panic!("boom"));
        assert!(out.unwrap_err().contains("test.glb"));
    }
}
