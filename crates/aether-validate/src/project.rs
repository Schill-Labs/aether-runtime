//! Read a project directory into [`ProjectAsset`] values.
//!
//! shortcut: OBJ + PPM carry geometry and pixels; PNG is dimensions only; glTF/FBX
//! are named but not measured. Skip symlinks. Pixel rules skip images over 8 megapixels.
//! Upgrade when C3 passes host-importer measurements for those formats.

use crate::rules::{self, meta_class, Rules};
use crate::UsageError;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

const READ_CAP: u64 = 32 * 1024 * 1024;
const PIXEL_CAP: u64 = 8_000_000;

/// Kind of file the checker knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssetKind {
    /// A mesh. Geometry fields are set for OBJ.
    Mesh,
    /// A texture. Pixel fields are set for PPM.
    Texture,
    /// A material library.
    Material,
}

/// Which pixel rules apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextureRole {
    /// Not a texture.
    None,
    /// sRGB color. Mean is checked against the albedo range.
    Albedo,
    /// Metalness in the red channel.
    Metal,
    /// Roughness in the red channel.
    Roughness,
    /// glTF ORM: roughness in G, metalness in B.
    Orm,
    /// Normal map. Dimensions only.
    Normal,
}

/// One asset, measured as far as this crate can without the host importer.
///
/// Construct with [`ProjectAsset::new`] and fill the `Option` fields you measured.
/// `None` means "not measured", and the matching rule is skipped.
#[derive(Clone, Debug)]
pub struct ProjectAsset {
    /// Project-relative path, `/` separators, no `./` prefix.
    pub path: String,
    /// File kind.
    pub kind: AssetKind,
    /// Stem with no directory and no extension.
    pub stem: String,
    /// `Name_LOD<digits>` sibling, not a LOD source.
    pub is_lod: bool,
    /// Class from the `.aether.meta` sidecar.
    pub meta_class: Option<String>,
    /// Parser failure. Other measurements are ignored when this is set.
    pub parse_error: Option<String>,
    /// Triangle count, including degenerate triangles.
    pub triangles: Option<u64>,
    /// Distinct materials used by at least one face. Implicit 1 when faces exist and none are named.
    pub materials: Option<u32>,
    /// Degenerate triangle count.
    pub degenerate_tris: Option<u64>,
    /// Edges whose face count is not 2, after degenerate triangles are dropped.
    pub nonmanifold_edges: Option<u64>,
    /// Axis extents in metres, longest-minus-shortest, rounded to 6 decimals.
    pub extent_m: Option<[f64; 3]>,
    /// Texture width.
    pub width: Option<u32>,
    /// Texture height.
    pub height: Option<u32>,
    /// Pixel rule to apply.
    pub role: TextureRole,
    /// Mean albedo luminance in sRGB bytes.
    pub albedo_mean: Option<f64>,
    /// Metal texels farther than the tolerance from both 0 and 1.
    pub metal_outside: Option<u64>,
    /// Metal texels sampled.
    pub metal_texels: Option<u64>,
    /// Population variance of roughness in 0..=1.
    pub roughness_variance: Option<f64>,
    /// Pearson r of albedo luminance vs the up-component of the normal.
    pub baked_r: Option<f64>,
    /// Project-relative paths this asset references that exist.
    pub refs: Vec<String>,
    /// References that do not resolve inside the project.
    pub missing_refs: Vec<String>,
    /// Source mesh plus consecutive `_LOD1`, `_LOD2`, … files.
    pub lod_levels: Option<u32>,
}

impl ProjectAsset {
    /// Empty measurements for `path`.
    pub fn new(path: impl Into<String>, kind: AssetKind) -> Self {
        let path = norm_path(&path.into());
        let stem = stem_of(&path);
        let is_lod = is_lod_stem(&stem);
        Self {
            path,
            kind,
            stem,
            is_lod,
            meta_class: None,
            parse_error: None,
            triangles: None,
            materials: None,
            degenerate_tris: None,
            nonmanifold_edges: None,
            extent_m: None,
            width: None,
            height: None,
            role: TextureRole::None,
            albedo_mean: None,
            metal_outside: None,
            metal_texels: None,
            roughness_variance: None,
            baked_r: None,
            refs: Vec::new(),
            missing_refs: Vec::new(),
            lod_levels: None,
        }
    }
}

struct Image {
    w: u32,
    h: u32,
    rgb: Vec<u8>,
}

struct Mat {
    albedo: Option<String>,
}

/// Scan `project` for obj, mtl, ppm, and png files.
pub fn load_assets(project: &Path, rules: &Rules) -> Result<Vec<ProjectAsset>, UsageError> {
    if !project.is_dir() {
        return Err(UsageError::new(format!(
            "project is not a directory: {}",
            project.display()
        )));
    }
    let files = walk(project)?;
    let mut images: BTreeMap<String, Image> = BTreeMap::new();
    let mut libs: BTreeMap<String, BTreeMap<String, Mat>> = BTreeMap::new();
    let mut partials: Vec<Partial> = Vec::new();
    for file in &files {
        let ext = ext_of(&file.rel);
        match ext {
            "ppm" => match read_capped(&file.abs) {
                Ok(bytes) => match parse_ppm(&bytes) {
                    Ok(image) => {
                        let asset = texture_shell(&file.rel, image.w, image.h);
                        images.insert(file.rel.clone(), image);
                        partials.push(Partial { asset, obj: None });
                    }
                    Err(err) => partials.push(Partial::failed(file, AssetKind::Texture, err)),
                },
                Err(err) => partials.push(Partial::failed(file, AssetKind::Texture, err)),
            },
            "png" => match read_prefix(&file.abs, 64) {
                Ok(bytes) => match png_size(&bytes) {
                    Ok((w, h)) => partials.push(Partial {
                        asset: texture_shell(&file.rel, w, h),
                        obj: None,
                    }),
                    Err(err) => partials.push(Partial::failed(file, AssetKind::Texture, err)),
                },
                Err(err) => partials.push(Partial::failed(file, AssetKind::Texture, err)),
            },
            "mtl" => match read_capped(&file.abs) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    let (lib, refs, missing) = parse_mtl(project, &file.abs, &text);
                    libs.insert(file.rel.clone(), lib);
                    let mut asset = ProjectAsset::new(&file.rel, AssetKind::Material);
                    asset.refs = refs;
                    asset.missing_refs = missing;
                    asset.meta_class = meta_class(&file.abs);
                    partials.push(Partial { asset, obj: None });
                }
                Err(err) => partials.push(Partial::failed(file, AssetKind::Material, err)),
            },
            "obj" => match read_capped(&file.abs) {
                Ok(bytes) => {
                    let text = String::from_utf8_lossy(&bytes);
                    match parse_obj(&text) {
                        Ok(obj) => partials.push(Partial {
                            asset: ProjectAsset::new(&file.rel, AssetKind::Mesh),
                            obj: Some(obj),
                        }),
                        Err(err) => partials.push(Partial::failed(file, AssetKind::Mesh, err)),
                    }
                }
                Err(err) => partials.push(Partial::failed(file, AssetKind::Mesh, err)),
            },
            _ => {}
        }
    }
    let mesh_paths: BTreeSet<String> = files
        .iter()
        .filter(|f| ext_of(&f.rel) == "obj")
        .map(|f| f.rel.clone())
        .collect();
    let mut assets = Vec::with_capacity(partials.len());
    for mut partial in partials {
        if partial.asset.kind == AssetKind::Texture && partial.asset.parse_error.is_none() {
            if let (Some(w), Some(h)) = (partial.asset.width, partial.asset.height) {
                if u64::from(w) * u64::from(h) <= PIXEL_CAP {
                    if let Some(image) = images.get(&partial.asset.path) {
                        if !image.rgb.is_empty() {
                            fill_pixels(&mut partial.asset, image, rules.metal_tolerance);
                        }
                    }
                }
            }
        }
        if let Some(obj) = partial.obj.take() {
            let rel = partial.asset.path.clone();
            let abs = files_abs(&files, &rel);
            finish_mesh(
                &mut partial.asset,
                &obj,
                &abs,
                &MeshEnv {
                    project,
                    libs: &libs,
                    images: &images,
                    mesh_paths: &mesh_paths,
                    rules,
                },
            );
        }
        partial.asset.meta_class = partial
            .asset
            .meta_class
            .take()
            .or_else(|| meta_for(&files, &partial.asset.path));
        assets.push(partial.asset);
    }
    assets.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(assets)
}

struct Found {
    abs: PathBuf,
    rel: String,
}

struct Partial {
    asset: ProjectAsset,
    obj: Option<ObjData>,
}

impl Partial {
    fn failed(file: &Found, kind: AssetKind, err: String) -> Self {
        let mut asset = ProjectAsset::new(&file.rel, kind);
        asset.parse_error = Some(one_line(err));
        Self { asset, obj: None }
    }
}

fn texture_shell(rel: &str, w: u32, h: u32) -> ProjectAsset {
    let mut asset = ProjectAsset::new(rel, AssetKind::Texture);
    asset.width = Some(w);
    asset.height = Some(h);
    asset.role = role_of(&asset.stem);
    asset
}

fn fill_pixels(asset: &mut ProjectAsset, image: &Image, metal_tol: f64) {
    match asset.role {
        TextureRole::Albedo => asset.albedo_mean = Some(mean_luma(image)),
        TextureRole::Metal => {
            let (outside, total, _) = channel_stats(image, 0, metal_tol);
            asset.metal_outside = Some(outside);
            asset.metal_texels = Some(total);
        }
        TextureRole::Roughness => {
            let (_, _, variance) = channel_stats(image, 0, metal_tol);
            asset.roughness_variance = Some(variance);
        }
        TextureRole::Orm => {
            let (outside, total, _) = channel_stats(image, 2, metal_tol);
            let (_, _, variance) = channel_stats(image, 1, metal_tol);
            asset.metal_outside = Some(outside);
            asset.metal_texels = Some(total);
            asset.roughness_variance = Some(variance);
        }
        TextureRole::Normal | TextureRole::None => {}
    }
}

struct MeshEnv<'a> {
    project: &'a Path,
    libs: &'a BTreeMap<String, BTreeMap<String, Mat>>,
    images: &'a BTreeMap<String, Image>,
    mesh_paths: &'a BTreeSet<String>,
    rules: &'a Rules,
}

fn finish_mesh(asset: &mut ProjectAsset, obj: &ObjData, obj_abs: &Path, env: &MeshEnv<'_>) {
    let mut mats = BTreeMap::new();
    for mtllib in &obj.mtllibs {
        match resolve_ref(env.project, obj_abs, mtllib) {
            Ok(rel) if env.project.join(&rel).is_file() => {
                asset.refs.push(rel.clone());
                if let Some(lib) = env.libs.get(&rel) {
                    mats.extend(lib.iter().map(|(k, v)| (k.clone(), v.albedo.clone())));
                }
            }
            Ok(rel) => asset.missing_refs.push(rel),
            Err(raw) => asset.missing_refs.push(raw),
        }
    }
    asset.missing_refs.sort();
    asset.missing_refs.dedup();
    asset.refs.sort();
    asset.refs.dedup();

    let tris = triangulate(obj);
    asset.triangles = Some(tris.len() as u64);
    let mut degenerate = 0u64;
    let mut edges: BTreeMap<(usize, usize), u32> = BTreeMap::new();
    let mut samples: Vec<(f64, f64)> = Vec::new();
    let mut named = BTreeSet::new();
    for tri in &tris {
        if let Some(name) = &tri.material {
            named.insert(name.clone());
        }
        let degenerate_tri = is_degenerate(&obj.positions, tri);
        if degenerate_tri {
            degenerate += 1;
            continue;
        }
        for edge in [
            (tri.pos[0], tri.pos[1]),
            (tri.pos[1], tri.pos[2]),
            (tri.pos[2], tri.pos[0]),
        ] {
            let key = if edge.0 < edge.1 {
                (edge.0, edge.1)
            } else {
                (edge.1, edge.0)
            };
            *edges.entry(key).or_default() += 1;
        }
        if let Some(name) = &tri.material {
            if let Some(Some(albedo)) = mats.get(name) {
                if let Some(image) = env.images.get(albedo) {
                    for corner in &tri.corners {
                        let (Some(uv_i), Some(n_i)) = (corner.uv, corner.normal) else {
                            continue;
                        };
                        let uv = obj.uvs[uv_i];
                        let normal = obj.normals[n_i];
                        let rgb = sample(image, uv[0], uv[1]);
                        let luma =
                            (f64::from(rgb[0]) + f64::from(rgb[1]) + f64::from(rgb[2])) / 3.0;
                        let up = match env.rules.up_axis {
                            rules::Axis::X => normal[0],
                            rules::Axis::Y => normal[1],
                            rules::Axis::Z => normal[2],
                        };
                        samples.push((luma, up));
                    }
                }
            }
        }
    }
    asset.degenerate_tris = Some(degenerate);
    asset.nonmanifold_edges = Some(edges.values().filter(|count| **count != 2).count() as u64);
    asset.materials = Some(if tris.is_empty() {
        0
    } else if named.is_empty() {
        1
    } else {
        named.len() as u32
    });
    if !obj.positions.is_empty() {
        asset.extent_m = Some(extents(&obj.positions));
    }
    if !asset.is_lod {
        asset.lod_levels = Some(lod_count(&asset.path, env.mesh_paths));
    }
    if let Some(r) = pearson(&samples) {
        asset.baked_r = Some((r * 100.0).round() / 100.0);
    }
}

fn lod_count(path: &str, meshes: &BTreeSet<String>) -> u32 {
    let stem = stem_of(path);
    let dir = match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "",
    };
    let mut count = 1u32;
    let mut level = 1u32;
    loop {
        let candidate = format!("{dir}{stem}_LOD{level}.obj");
        if !meshes.contains(&candidate) || level > 16 {
            break;
        }
        count += 1;
        level += 1;
    }
    count
}

fn files_abs(files: &[Found], rel: &str) -> PathBuf {
    files
        .iter()
        .find(|f| f.rel == rel)
        .map(|f| f.abs.clone())
        .unwrap_or_default()
}

fn meta_for(files: &[Found], rel: &str) -> Option<String> {
    let abs = files.iter().find(|f| f.rel == rel)?.abs.as_path();
    meta_class(abs)
}

struct ObjData {
    positions: Vec<[f64; 3]>,
    normals: Vec<[f64; 3]>,
    uvs: Vec<[f64; 2]>,
    faces: Vec<RawFace>,
    mtllibs: Vec<String>,
}

struct RawFace {
    corners: Vec<Corner>,
    material: Option<String>,
}

struct Corner {
    pos: usize,
    uv: Option<usize>,
    normal: Option<usize>,
}

struct Tri {
    pos: [usize; 3],
    corners: [Corner; 3],
    material: Option<String>,
}

fn parse_obj(text: &str) -> Result<ObjData, String> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut faces = Vec::new();
    let mut mtllibs = Vec::new();
    let mut material = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = line.split_whitespace().next().unwrap_or("");
        match key {
            "v" => positions.push(parse_floats(line, 3)?),
            "vn" => normals.push(parse_floats(line, 3)?),
            "vt" => {
                let uv = parse_floats::<2>(line, 2)?;
                uvs.push([uv[0], uv[1]]);
            }
            "f" => {
                let mut corners = Vec::new();
                for tok in line.split_whitespace().skip(1) {
                    corners.push(parse_corner(
                        tok,
                        positions.len(),
                        uvs.len(),
                        normals.len(),
                    )?);
                }
                if corners.len() < 3 {
                    return Err(format!("face has {} corners", corners.len()));
                }
                faces.push(RawFace {
                    corners,
                    material: material.clone(),
                });
            }
            "usemtl" => material = Some(rest(line, "usemtl").to_string()),
            "mtllib" => mtllibs.push(rest(line, "mtllib").to_string()),
            _ => {}
        }
    }
    Ok(ObjData {
        positions,
        normals,
        uvs,
        faces,
        mtllibs,
    })
}

fn parse_floats<const N: usize>(line: &str, n: usize) -> Result<[f64; N], String> {
    let mut out = [0.0; N];
    let mut count = 0;
    for tok in line.split_whitespace().skip(1) {
        if count >= n {
            break;
        }
        out[count] = tok.parse().map_err(|_| format!("bad number in '{line}'"))?;
        count += 1;
    }
    if count < n {
        return Err(format!("expected {n} numbers in '{line}'"));
    }
    Ok(out)
}

fn parse_corner(tok: &str, npos: usize, nuv: usize, nnorm: usize) -> Result<Corner, String> {
    let mut bits = tok.split('/');
    let pos = resolve_index(bits.next().unwrap_or(""), npos)?;
    let uv = match bits.next() {
        Some("") | None => None,
        Some(text) => Some(resolve_index(text, nuv)?),
    };
    let normal = match bits.next() {
        Some("") | None => None,
        Some(text) => Some(resolve_index(text, nnorm)?),
    };
    Ok(Corner { pos, uv, normal })
}

fn resolve_index(text: &str, len: usize) -> Result<usize, String> {
    let idx: i32 = text.parse().map_err(|_| format!("bad index '{text}'"))?;
    if idx > 0 {
        let i = idx as usize - 1;
        if i < len {
            return Ok(i);
        }
    } else if idx < 0 {
        let i = len as i32 + idx;
        if i >= 0 {
            return Ok(i as usize);
        }
    }
    Err(format!("index {text} is out of range"))
}

fn rest<'a>(line: &'a str, key: &str) -> &'a str {
    line[key.len()..].trim()
}

fn triangulate(obj: &ObjData) -> Vec<Tri> {
    let mut tris = Vec::new();
    for face in &obj.faces {
        for i in 1..face.corners.len() - 1 {
            tris.push(Tri {
                pos: [
                    face.corners[0].pos,
                    face.corners[i].pos,
                    face.corners[i + 1].pos,
                ],
                corners: [
                    copy_corner(&face.corners[0]),
                    copy_corner(&face.corners[i]),
                    copy_corner(&face.corners[i + 1]),
                ],
                material: face.material.clone(),
            });
        }
    }
    tris
}

fn copy_corner(corner: &Corner) -> Corner {
    Corner {
        pos: corner.pos,
        uv: corner.uv,
        normal: corner.normal,
    }
}

fn is_degenerate(positions: &[[f64; 3]], tri: &Tri) -> bool {
    let [a, b, c] = tri.pos;
    if a == b || b == c || c == a {
        return true;
    }
    let (Some(pa), Some(pb), Some(pc)) = (positions.get(a), positions.get(b), positions.get(c))
    else {
        return true;
    };
    let ux = pb[0] - pa[0];
    let uy = pb[1] - pa[1];
    let uz = pb[2] - pa[2];
    let vx = pc[0] - pa[0];
    let vy = pc[1] - pa[1];
    let vz = pc[2] - pa[2];
    let cx = uy * vz - uz * vy;
    let cy = uz * vx - ux * vz;
    let cz = ux * vy - uy * vx;
    (cx * cx + cy * cy + cz * cz).sqrt() * 0.5 < 1e-12
}

fn extents(positions: &[[f64; 3]]) -> [f64; 3] {
    let mut min = [f64::MAX; 3];
    let mut max = [f64::MIN; 3];
    for p in positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    [
        round6(max[0] - min[0]),
        round6(max[1] - min[1]),
        round6(max[2] - min[2]),
    ]
}

fn round6(v: f64) -> f64 {
    (v * 1_000_000.0).round() / 1_000_000.0
}

fn pearson(samples: &[(f64, f64)]) -> Option<f64> {
    if samples.len() < 6 {
        return None;
    }
    let n = samples.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for (x, y) in samples {
        sx += x;
        sy += y;
    }
    let mx = sx / n;
    let my = sy / n;
    let mut num = 0.0;
    let mut dx = 0.0;
    let mut dy = 0.0;
    for (x, y) in samples {
        let a = x - mx;
        let b = y - my;
        num += a * b;
        dx += a * a;
        dy += b * b;
    }
    if dx < 1e-12 || dy < 1e-12 {
        return None;
    }
    Some(num / dx.sqrt() / dy.sqrt())
}

fn parse_mtl(
    project: &Path,
    mtl_abs: &Path,
    text: &str,
) -> (BTreeMap<String, Mat>, Vec<String>, Vec<String>) {
    let mut lib = BTreeMap::new();
    let mut refs = Vec::new();
    let mut missing = Vec::new();
    let mut current: Option<String> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = line.split_whitespace().next().unwrap_or("");
        if key == "newmtl" {
            let name = rest(line, "newmtl").to_string();
            lib.insert(name.clone(), Mat { albedo: None });
            current = Some(name);
            continue;
        }
        let Some(name) = &current else {
            continue;
        };
        let Some(path) = map_path(line) else {
            continue;
        };
        if !matches!(
            key,
            "map_Kd"
                | "map_Ka"
                | "map_Pm"
                | "map_Pr"
                | "map_ORM"
                | "map_Bump"
                | "map_bump"
                | "bump"
                | "norm"
        ) {
            continue;
        }
        match resolve_ref(project, mtl_abs, path) {
            Ok(rel) if project.join(&rel).is_file() => {
                refs.push(rel.clone());
                if key == "map_Kd" || key == "map_Ka" {
                    if let Some(mat) = lib.get_mut(name) {
                        mat.albedo = Some(rel);
                    }
                }
            }
            Ok(rel) => missing.push(rel),
            Err(raw) => missing.push(raw),
        }
    }
    refs.sort();
    refs.dedup();
    missing.sort();
    missing.dedup();
    (lib, refs, missing)
}

fn map_path(line: &str) -> Option<&str> {
    let mut last = None;
    for tok in line.split_whitespace().skip(1) {
        if !tok.starts_with('-') {
            last = Some(tok);
        }
    }
    last
}

fn resolve_ref(project: &Path, from: &Path, raw: &str) -> Result<String, String> {
    let raw = raw.trim().replace('\\', "/");
    if raw.is_empty() || raw.starts_with('/') || raw.chars().nth(1) == Some(':') {
        return Err(raw);
    }
    let base = from.parent().unwrap_or(project);
    let rel_base = base.strip_prefix(project).map_err(|_| raw.clone())?;
    let mut parts: Vec<String> = Vec::new();
    for component in rel_base.components() {
        if let Component::Normal(text) = component {
            parts.push(text.to_string_lossy().into_owned());
        }
    }
    for component in Path::new(&raw).components() {
        match component {
            Component::Normal(text) => parts.push(text.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.pop().is_none() {
                    return Err(raw);
                }
            }
            _ => return Err(raw),
        }
    }
    Ok(parts.join("/"))
}

fn role_of(stem: &str) -> TextureRole {
    if stem.ends_with("_ORM") {
        TextureRole::Orm
    } else if stem.ends_with("_N") || stem.ends_with("_Normal") {
        TextureRole::Normal
    } else if stem.ends_with("_M") {
        TextureRole::Metal
    } else if stem.ends_with("_R") {
        TextureRole::Roughness
    } else {
        TextureRole::Albedo
    }
}

fn mean_luma(image: &Image) -> f64 {
    if image.rgb.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0;
    for px in image.rgb.chunks(3) {
        sum += (f64::from(px[0]) + f64::from(px[1]) + f64::from(px[2])) / 3.0;
    }
    sum / (image.rgb.len() / 3) as f64
}

fn channel_stats(image: &Image, channel: usize, tol: f64) -> (u64, u64, f64) {
    let mut values = Vec::new();
    for px in image.rgb.chunks(3) {
        values.push(f64::from(px[channel]) / 255.0);
    }
    let total = values.len() as u64;
    let outside = values
        .iter()
        .filter(|v| (**v - 0.0).abs() > tol && (**v - 1.0).abs() > tol)
        .count() as u64;
    let mean = if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    };
    let variance = if values.is_empty() {
        0.0
    } else {
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / values.len() as f64
    };
    (outside, total, variance)
}

fn sample(image: &Image, u: f64, v: f64) -> [u8; 3] {
    if image.w == 0 || image.h == 0 || image.rgb.len() < 3 {
        return [0, 0, 0];
    }
    let u = u.clamp(0.0, 0.999_999);
    let v = v.clamp(0.0, 0.999_999);
    let x = ((u * f64::from(image.w)) as u32).min(image.w - 1);
    let y = (((1.0 - v) * f64::from(image.h)) as u32).min(image.h - 1);
    let i = ((y * image.w + x) * 3) as usize;
    [image.rgb[i], image.rgb[i + 1], image.rgb[i + 2]]
}

fn parse_ppm(bytes: &[u8]) -> Result<Image, String> {
    let mut cur = Cur { b: bytes, i: 0 };
    let magic = cur.token()?;
    let w: u32 = cur.token()?.parse().map_err(|_| "bad ppm width")?;
    let h: u32 = cur.token()?.parse().map_err(|_| "bad ppm height")?;
    let maxval: u32 = cur.token()?.parse().map_err(|_| "bad ppm maxval")?;
    if w == 0 || h == 0 || maxval == 0 || maxval > 255 {
        return Err("ppm size or maxval is out of range".into());
    }
    let count = w as usize * h as usize * 3;
    let mut rgb = vec![0u8; count];
    if magic == "P6" {
        if cur.i < bytes.len() && bytes[cur.i].is_ascii_whitespace() {
            cur.i += 1;
        }
        if bytes.len() < cur.i + count {
            return Err("truncated ppm".into());
        }
        for (dst, src) in rgb.iter_mut().zip(bytes[cur.i..].iter()) {
            *dst = scale_sample(u32::from(*src), maxval);
        }
    } else if magic == "P3" {
        for dst in &mut rgb {
            let sample: u32 = cur.token()?.parse().map_err(|_| "bad ppm sample")?;
            *dst = scale_sample(sample, maxval);
        }
    } else {
        return Err(format!("unsupported ppm magic {magic}"));
    }
    if u64::from(w) * u64::from(h) > PIXEL_CAP {
        return Ok(Image {
            w,
            h,
            rgb: Vec::new(),
        });
    }
    Ok(Image { w, h, rgb })
}

fn scale_sample(sample: u32, maxval: u32) -> u8 {
    if maxval == 255 {
        sample.min(255) as u8
    } else {
        (sample.min(maxval) * 255 / maxval) as u8
    }
}

struct Cur<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Cur<'a> {
    fn token(&mut self) -> Result<String, String> {
        loop {
            while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.i < self.b.len() && self.b[self.i] == b'#' {
                while self.i < self.b.len() && self.b[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            break;
        }
        let start = self.i;
        while self.i < self.b.len()
            && !self.b[self.i].is_ascii_whitespace()
            && self.b[self.i] != b'#'
        {
            self.i += 1;
        }
        if start == self.i {
            return Err("truncated ppm".into());
        }
        String::from_utf8(self.b[start..self.i].to_vec()).map_err(|_| "ppm is not utf-8".into())
    }
}

fn png_size(bytes: &[u8]) -> Result<(u32, u32), String> {
    const SIG: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if bytes.len() < 24 || bytes[..8] != SIG || &bytes[12..16] != b"IHDR" {
        return Err("png header is not IHDR".into());
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    if w == 0 || h == 0 {
        return Err("png size is zero".into());
    }
    Ok((w, h))
}

fn walk(project: &Path) -> Result<Vec<Found>, UsageError> {
    let mut out = Vec::new();
    walk_dir(project, project, &mut out)?;
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

fn walk_dir(project: &Path, dir: &Path, out: &mut Vec<Found>) -> Result<(), UsageError> {
    let entries = fs::read_dir(dir)
        .map_err(|err| UsageError::new(format!("cannot read {}: {err}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|err| UsageError::new(format!("cannot read directory: {err}")))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let file_type = entry.file_type().map_err(|err| {
            UsageError::new(format!("cannot stat {}: {err}", entry.path().display()))
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            if name == "target" {
                continue;
            }
            walk_dir(project, &path, out)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let rel = path
            .strip_prefix(project)
            .map_err(|_| UsageError::new(format!("path escaped project: {}", path.display())))?;
        let rel = rel.to_string_lossy().replace('\\', "/");
        if matches!(ext_of(&rel), "obj" | "mtl" | "ppm" | "png") {
            out.push(Found { abs: path, rel });
        }
    }
    Ok(())
}

fn read_capped(path: &Path) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|err| err.to_string())?;
    if meta.len() > READ_CAP {
        return Err(format!(
            "file is {} bytes; validate reads at most {READ_CAP}",
            meta.len()
        ));
    }
    fs::read(path).map_err(|err| err.to_string())
}

fn read_prefix(path: &Path, n: usize) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut handle = std::io::Read::take(file, n as u64);
    let mut buf = Vec::new();
    std::io::Read::read_to_end(&mut handle, &mut buf).map_err(|err| err.to_string())?;
    Ok(buf)
}

fn ext_of(path: &str) -> &str {
    path.rsplit_once('.')
        .map(|(_, ext)| ext)
        .unwrap_or("")
        .split('/')
        .next()
        .unwrap_or("")
}

fn stem_of(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    file.rsplit_once('.')
        .map(|(stem, _)| stem.to_string())
        .unwrap_or_else(|| file.to_string())
}

fn is_lod_stem(stem: &str) -> bool {
    let Some(idx) = stem.rfind("_LOD") else {
        return false;
    };
    let rest = &stem[idx + 4..];
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

fn norm_path(path: &str) -> String {
    let mut out = path.trim().replace('\\', "/");
    while let Some(rest) = out.strip_prefix("./") {
        out = rest.to_string();
    }
    out
}

fn one_line(text: String) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
