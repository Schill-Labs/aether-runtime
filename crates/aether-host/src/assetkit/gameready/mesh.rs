//! In-memory mesh the game-ready gate reads and, with `--apply`, writes back.

use std::path::Path;

/// Source up axis. The gate rotates X and Z into Y.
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
    /// `X`, `Y`, or `Z`.
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim() {
            "X" | "x" => Some(Self::X),
            "Y" | "y" => Some(Self::Y),
            "Z" | "z" => Some(Self::Z),
            _ => None,
        }
    }

    /// `X`, `Y`, or `Z`.
    pub fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

/// One mesh, optional albedo samples, and an optional rig.
///
/// `albedo` and `weights` are parallel to `positions` when present.
/// Empty means that check is skipped.
#[derive(Clone, Debug)]
pub struct GameAsset {
    /// Asset path or a fixture name. Copied onto diagnostics.
    pub name: String,
    /// Vertex positions, metres after normalize.
    pub positions: Vec<[f32; 3]>,
    /// Vertex normals. Empty until a step fills them.
    pub normals: Vec<[f32; 3]>,
    /// Texture UVs.
    pub uvs: Vec<[f32; 2]>,
    /// Lightmap UVs. Empty when [`super::uv2`] refused to ship them.
    pub uv2: Vec<[f32; 2]>,
    /// Triangle indices.
    pub indices: Vec<u32>,
    /// Up axis of the positions before normalize.
    pub source_up: Axis,
    /// Per-vertex albedo, sRGB bytes.
    pub albedo: Vec<[u8; 3]>,
    /// Bone names. Mixamo prefixes are accepted.
    pub bones: Vec<String>,
    /// Up to four skin weights per vertex. Unused slots are zero.
    pub weights: Vec<[f32; 4]>,
}

impl GameAsset {
    /// Empty mesh named `name`, Y-up.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            positions: Vec::new(),
            normals: Vec::new(),
            uvs: Vec::new(),
            uv2: Vec::new(),
            indices: Vec::new(),
            source_up: Axis::Y,
            albedo: Vec::new(),
            bones: Vec::new(),
            weights: Vec::new(),
        }
    }

    /// Triangle count, ignoring a trailing partial triangle.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// Axis-aligned bounds. `None` when there are no finite positions.
pub fn bounds(positions: &[[f32; 3]]) -> Option<([f32; 3], [f32; 3])> {
    let mut min = [f32::MAX; 3];
    let mut max = [f32::MIN; 3];
    let mut any = false;
    for p in positions {
        if !p.iter().all(|c| c.is_finite()) {
            continue;
        }
        any = true;
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    any.then_some((min, max))
}

/// Largest axis extent, in the same units as `positions`.
pub fn largest_extent(positions: &[[f32; 3]]) -> f64 {
    let Some((min, max)) = bounds(positions) else {
        return 0.0;
    };
    (0..3)
        .map(|i| f64::from(max[i] - min[i]))
        .fold(0.0, f64::max)
}

/// Six-decimal rounding used on wire numbers.
pub fn round6(value: f64) -> f64 {
    (value * 1_000_000.0).round() / 1_000_000.0
}

pub fn fmt_num(value: f64) -> String {
    format!("{:.6}", round6(value))
}

/// `Name.obj` → `Name_LOD1.obj`. Validate counts these siblings.
pub fn lod_path(path: &Path, level: u32) -> std::path::PathBuf {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mesh");
    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("obj");
    path.with_file_name(format!("{stem}_LOD{level}.{ext}"))
}

/// `Name.obj` → `Name.obj.collision.json`.
pub fn collision_path(path: &Path) -> std::path::PathBuf {
    let mut name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    name.push(".collision.json");
    path.with_file_name(name)
}

/// `Name_LOD1` is a generated sibling, not a source.
pub fn is_lod_file(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(rest) = stem.rsplit_once("_LOD").map(|(_, rest)| rest) else {
        return false;
    };
    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
}

/// OBJ with `v`, `vn`, `vt`, and `f`. Other records are kept out; this is the fix path.
pub fn read_obj(name: &str, bytes: &[u8]) -> Result<GameAsset, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut asset = GameAsset::new(name);
    let mut faces: Vec<Vec<Corner>> = Vec::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let key = line.split_whitespace().next().unwrap_or("");
        match key {
            "v" => asset.positions.push(parse3(line)?),
            "vn" => asset.normals.push(parse3(line)?),
            "vt" => asset.uvs.push(parse2(line)?),
            "f" => {
                let mut corners = Vec::new();
                for tok in line.split_whitespace().skip(1) {
                    corners.push(parse_corner(
                        tok,
                        asset.positions.len(),
                        asset.uvs.len(),
                        asset.normals.len(),
                    )?);
                }
                if corners.len() < 3 {
                    return Err(format!("face has {} corners", corners.len()));
                }
                faces.push(corners);
            }
            _ => {}
        }
    }
    for corners in faces {
        for i in 1..corners.len() - 1 {
            let tri = [corners[0], corners[i], corners[i + 1]];
            for corner in tri {
                asset.indices.push(corner.pos as u32);
            }
        }
    }
    if asset.normals.len() != asset.positions.len() {
        asset.normals.clear();
    }
    if asset.uvs.len() != asset.positions.len() {
        asset.uvs.clear();
    }
    Ok(asset)
}

#[derive(Clone, Copy)]
struct Corner {
    pos: usize,
}

fn parse2(line: &str) -> Result<[f32; 2], String> {
    let mut out = [0.0; 2];
    let mut n = 0;
    for tok in line.split_whitespace().skip(1) {
        if n >= 2 {
            break;
        }
        out[n] = tok
            .parse::<f32>()
            .map_err(|_| format!("bad number in '{line}'"))?;
        n += 1;
    }
    if n < 2 {
        return Err(format!("expected 2 numbers in '{line}'"));
    }
    Ok(out)
}

fn parse3(line: &str) -> Result<[f32; 3], String> {
    let mut out = [0.0; 3];
    let mut n = 0;
    for tok in line.split_whitespace().skip(1) {
        if n >= 3 {
            break;
        }
        out[n] = tok
            .parse::<f32>()
            .map_err(|_| format!("bad number in '{line}'"))?;
        n += 1;
    }
    if n < 3 {
        return Err(format!("expected 3 numbers in '{line}'"));
    }
    Ok(out)
}

fn parse_corner(tok: &str, npos: usize, nuv: usize, nnorm: usize) -> Result<Corner, String> {
    let mut bits = tok.split('/');
    let pos = resolve_index(bits.next().unwrap_or(""), npos)?;
    if let Some(text) = bits.next() {
        if !text.is_empty() {
            let _ = resolve_index(text, nuv)?;
        }
    }
    if let Some(text) = bits.next() {
        if !text.is_empty() {
            let _ = resolve_index(text, nnorm)?;
        }
    }
    Ok(Corner { pos })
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
        if i >= 0 && (i as usize) < len {
            return Ok(i as usize);
        }
    }
    Err(format!("index {text} is out of range"))
}

/// Wavefront OBJ. One triangle per face. Floats are six decimals.
pub fn write_obj(asset: &GameAsset) -> Vec<u8> {
    let mut out = String::new();
    for p in &asset.positions {
        out.push_str(&format!(
            "v {} {} {}\n",
            fmt_num(f64::from(p[0])),
            fmt_num(f64::from(p[1])),
            fmt_num(f64::from(p[2]))
        ));
    }
    let write_uv = asset.uvs.len() == asset.positions.len();
    let write_n = asset.normals.len() == asset.positions.len();
    if write_uv {
        for uv in &asset.uvs {
            out.push_str(&format!(
                "vt {} {}\n",
                fmt_num(f64::from(uv[0])),
                fmt_num(f64::from(uv[1]))
            ));
        }
    }
    if write_n {
        for n in &asset.normals {
            out.push_str(&format!(
                "vn {} {} {}\n",
                fmt_num(f64::from(n[0])),
                fmt_num(f64::from(n[1])),
                fmt_num(f64::from(n[2]))
            ));
        }
    }
    for tri in asset.indices.as_chunks::<3>().0.iter() {
        if write_uv && write_n {
            out.push_str(&format!(
                "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}\n",
                a = tri[0] + 1,
                b = tri[1] + 1,
                c = tri[2] + 1
            ));
        } else if write_n {
            out.push_str(&format!(
                "f {a}//{a} {b}//{b} {c}//{c}\n",
                a = tri[0] + 1,
                b = tri[1] + 1,
                c = tri[2] + 1
            ));
        } else {
            out.push_str(&format!("f {} {} {}\n", tri[0] + 1, tri[1] + 1, tri[2] + 1));
        }
    }
    out.into_bytes()
}
