//! Unified USD layer AST produced by both the USDA text parser and the USDC crate binary reader.

use std::collections::BTreeMap;
use std::path::PathBuf;

/// Stage up-axis metadata (`upAxis`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum UpAxis {
    X,
    #[default]
    Y,
    Z,
}

impl UpAxis {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "X" | "x" => Some(Self::X),
            "Y" | "y" => Some(Self::Y),
            "Z" | "z" => Some(Self::Z),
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

/// Prim specifier (`def`, `over`, `class`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Specifier {
    #[default]
    Def,
    Over,
    Class,
}

/// Primvar / attribute interpolation mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Constant,
    Uniform,
    Varying,
    Vertex,
    FaceVarying,
}

impl Interpolation {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "constant" => Some(Self::Constant),
            "uniform" => Some(Self::Uniform),
            "varying" => Some(Self::Varying),
            "vertex" => Some(Self::Vertex),
            "faceVarying" => Some(Self::FaceVarying),
            _ => None,
        }
    }
}

/// Sublayer entry with optional layer time offset/scale.
#[derive(Clone, Debug, PartialEq)]
pub struct SubLayer {
    pub asset_path: String,
    pub offset: f64,
    pub scale: f64,
}

/// Reference or payload target (`@file.usda@</PrimPath>`, `@file.usda@`, or `</InternalPrim>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetRef {
    pub asset_path: String,
    pub prim_path: Option<String>,
    /// Directory of the layer that authored this reference, used for relative path resolution.
    pub source_dir: Option<PathBuf>,
}

/// USD list-editing operation (`explicit`, `prepend`, `append`, `add`, `delete`, `reorder`).
#[derive(Clone, Debug, PartialEq)]
pub struct ListOp<T> {
    pub explicit: Option<Vec<T>>,
    pub prepended: Vec<T>,
    pub appended: Vec<T>,
    pub added: Vec<T>,
    pub deleted: Vec<T>,
    pub ordered: Vec<T>,
}

impl<T> Default for ListOp<T> {
    fn default() -> Self {
        Self {
            explicit: None,
            prepended: Vec::new(),
            appended: Vec::new(),
            added: Vec::new(),
            deleted: Vec::new(),
            ordered: Vec::new(),
        }
    }
}

impl<T: Clone + PartialEq> ListOp<T> {
    pub fn is_empty(&self) -> bool {
        self.explicit.is_none()
            && self.prepended.is_empty()
            && self.appended.is_empty()
            && self.added.is_empty()
            && self.deleted.is_empty()
            && self.ordered.is_empty()
    }

    pub fn from_explicit(items: Vec<T>) -> Self {
        Self {
            explicit: Some(items),
            ..Self::default()
        }
    }

    /// Merge a weaker `ListOp` into `self` (where `self` is the stronger opinion),
    /// returning the composed list of items in strongest-first order.
    pub fn apply_over(&self, weaker: &[T]) -> Vec<T> {
        if let Some(exp) = &self.explicit {
            return exp.clone();
        }
        let mut out: Vec<T> = Vec::new();
        // Prepended items go first (strongest).
        for item in &self.prepended {
            if !out.contains(item) {
                out.push(item.clone());
            }
        }
        // Weaker items not deleted and not already present.
        for item in weaker {
            if !self.deleted.contains(item) && !out.contains(item) {
                out.push(item.clone());
            }
        }
        // Legacy `add` items behave like append when not already present.
        for item in &self.added {
            if !self.deleted.contains(item) && !out.contains(item) {
                out.push(item.clone());
            }
        }
        // Appended items go last (after moving any earlier duplicate to the end).
        for item in &self.appended {
            out.retain(|existing| existing != item);
            out.push(item.clone());
        }
        // Reorder: move items named in `ordered` to the front in that relative order.
        if !self.ordered.is_empty() {
            let mut reordered = Vec::with_capacity(out.len());
            for item in &self.ordered {
                if out.contains(item) && !reordered.contains(item) {
                    reordered.push(item.clone());
                }
            }
            for item in out {
                if !reordered.contains(&item) {
                    reordered.push(item);
                }
            }
            out = reordered;
        }
        out
    }

    /// Combine a weaker `ListOp` into `self` (stronger) as another `ListOp`.
    pub fn compose_with_weaker(&self, weaker: &Self) -> Self {
        if self.explicit.is_some() {
            return self.clone();
        }
        if let Some(weaker_exp) = &weaker.explicit {
            return Self::from_explicit(self.apply_over(weaker_exp));
        }
        let mut combined = self.clone();
        for item in &weaker.prepended {
            if !self.deleted.contains(item) && !combined.prepended.contains(item) {
                combined.prepended.push(item.clone());
            }
        }
        for item in &weaker.added {
            if !self.deleted.contains(item) && !combined.added.contains(item) {
                combined.added.push(item.clone());
            }
        }
        for item in &weaker.appended {
            if !self.deleted.contains(item) && !combined.appended.contains(item) {
                combined.appended.push(item.clone());
            }
        }
        for item in &weaker.deleted {
            if !combined.deleted.contains(item) {
                combined.deleted.push(item.clone());
            }
        }
        if combined.ordered.is_empty() {
            combined.ordered = weaker.ordered.clone();
        }
        combined
    }

    /// Resolve this `ListOp` on its own (over an empty base).
    pub fn resolve(&self) -> Vec<T> {
        self.apply_over(&[])
    }
}

/// Typed attribute / metadata value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// Explicit USD value block (`None`).
    Block,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    AssetPath(String),
    Vec2([f64; 2]),
    Vec3([f64; 3]),
    Vec4([f64; 4]),
    /// Quaternion stored in USD `(real, i, j, k)` = `(w, x, y, z)` order.
    Quat([f64; 4]),
    /// USD 4x4 row-vector matrix (`rows[row][col]`). Translation is in `rows[3][0..3]`.
    Matrix4([[f64; 4]; 4]),
    BoolArray(Vec<bool>),
    IntArray(Vec<i32>),
    Int64Array(Vec<i64>),
    FloatArray(Vec<f32>),
    DoubleArray(Vec<f64>),
    Vec2Array(Vec<[f32; 2]>),
    Vec3Array(Vec<[f32; 3]>),
    Vec4Array(Vec<[f32; 4]>),
    /// Quaternions in USD `(w, x, y, z)` order.
    QuatArray(Vec<[f32; 4]>),
    /// USD row-vector 4x4 matrices.
    Matrix4Array(Vec<[[f64; 4]; 4]>),
    StringArray(Vec<String>),
    AssetPathArray(Vec<String>),
    Dict(BTreeMap<String, Value>),
}

impl Value {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::Int(i) => Some(*i != 0),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(v) => Some(*v),
            Self::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        self.as_f64().map(|v| v as f32)
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            Self::Float(v) => Some(*v as i64),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) | Self::AssetPath(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_vec2(&self) -> Option<[f64; 2]> {
        match self {
            Self::Vec2(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_vec3(&self) -> Option<[f64; 3]> {
        match self {
            Self::Vec3(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_vec3_f32(&self) -> Option<[f32; 3]> {
        self.as_vec3()
            .map(|v| [v[0] as f32, v[1] as f32, v[2] as f32])
    }

    pub fn as_quat_wxyz(&self) -> Option<[f64; 4]> {
        match self {
            Self::Quat(q) | Self::Vec4(q) => Some(*q),
            _ => None,
        }
    }

    pub fn as_matrix4(&self) -> Option<[[f64; 4]; 4]> {
        match self {
            Self::Matrix4(m) => Some(*m),
            _ => None,
        }
    }

    pub fn to_i32_vec(&self) -> Option<Vec<i32>> {
        match self {
            Self::IntArray(v) => Some(v.clone()),
            Self::Int64Array(v) => Some(v.iter().map(|&x| x as i32).collect()),
            Self::Int(x) => Some(vec![*x as i32]),
            _ => None,
        }
    }

    pub fn to_f32_vec(&self) -> Option<Vec<f32>> {
        match self {
            Self::FloatArray(v) => Some(v.clone()),
            Self::DoubleArray(v) => Some(v.iter().map(|&x| x as f32).collect()),
            Self::Float(v) => Some(vec![*v as f32]),
            Self::Int(v) => Some(vec![*v as f32]),
            _ => None,
        }
    }

    pub fn to_vec2_f32_vec(&self) -> Option<Vec<[f32; 2]>> {
        match self {
            Self::Vec2Array(v) => Some(v.clone()),
            Self::Vec2(v) => Some(vec![[v[0] as f32, v[1] as f32]]),
            _ => None,
        }
    }

    pub fn to_vec3_f32_vec(&self) -> Option<Vec<[f32; 3]>> {
        match self {
            Self::Vec3Array(v) => Some(v.clone()),
            Self::Vec3(v) => Some(vec![[v[0] as f32, v[1] as f32, v[2] as f32]]),
            _ => None,
        }
    }

    pub fn to_quat_wxyz_f32_vec(&self) -> Option<Vec<[f32; 4]>> {
        match self {
            Self::QuatArray(v) | Self::Vec4Array(v) => Some(v.clone()),
            Self::Quat(q) | Self::Vec4(q) => {
                Some(vec![[q[0] as f32, q[1] as f32, q[2] as f32, q[3] as f32]])
            }
            _ => None,
        }
    }

    pub fn to_matrix4_vec(&self) -> Option<Vec<[[f64; 4]; 4]>> {
        match self {
            Self::Matrix4Array(v) => Some(v.clone()),
            Self::Matrix4(m) => Some(vec![*m]),
            _ => None,
        }
    }

    pub fn to_string_vec(&self) -> Option<Vec<String>> {
        match self {
            Self::StringArray(v) | Self::AssetPathArray(v) => Some(v.clone()),
            Self::String(s) | Self::AssetPath(s) => Some(vec![s.clone()]),
            _ => None,
        }
    }
}

/// Attribute specification on a prim.
#[derive(Clone, Debug, Default)]
pub struct AttrSpec {
    pub type_name: String,
    pub name: String,
    pub uniform: bool,
    pub custom: bool,
    pub default_value: Option<Value>,
    pub value_blocked: bool,
    /// Time samples sorted ascending by time code.
    pub time_samples: Vec<(f64, Value)>,
    pub connections: ListOp<String>,
    pub interpolation: Option<Interpolation>,
    pub element_size: Option<usize>,
    /// Directory of the layer that authored `default_value` / `time_samples`.
    pub source_dir: Option<PathBuf>,
}

impl AttrSpec {
    /// Resolve this attribute's value at an optional numeric time code.
    ///
    /// In USD, if `time_samples` exist, numeric evaluation prefers `time_samples` (using the
    /// sample at or before `time`, or the earliest sample if `time` is `None` and no default
    /// exists). If `default_value` exists and `time` is `None`, `default_value` is used; if no
    /// `default_value` is authored, the earliest time sample is returned.
    pub fn sample(&self, time: Option<f64>) -> Option<&Value> {
        if self.value_blocked {
            return None;
        }
        if let Some(t) = time {
            if !self.time_samples.is_empty() {
                return Some(sample_at_time(&self.time_samples, t));
            }
            return self.default_value.as_ref();
        }
        // When evaluating static geometry with no explicit time code:
        // prefer time_samples' first entry if authored without a default, or default if present.
        // Wait: in many DCC exports (e.g. animated xforms), both default and timeSamples may be
        // present, or only timeSamples. If timeSamples exist and default is absent, return earliest.
        if let Some(val) = &self.default_value {
            Some(val)
        } else {
            self.time_samples.first().map(|(_, v)| v)
        }
    }

    /// Resolve value at the stage start time when timeSamples are present, falling back to default.
    pub fn value_at_start(&self, start_time: Option<f64>) -> Option<&Value> {
        if self.value_blocked {
            return None;
        }
        if !self.time_samples.is_empty() {
            let t = start_time.unwrap_or(self.time_samples[0].0);
            return Some(sample_at_time(&self.time_samples, t));
        }
        self.default_value.as_ref()
    }
}

fn sample_at_time(samples: &[(f64, Value)], t: f64) -> &Value {
    // Pick exact match, or the closest earlier sample, or the earliest sample.
    let mut best = &samples[0].1;
    for (st, val) in samples {
        if (*st - t).abs() <= 1e-6 {
            return val;
        }
        if *st <= t {
            best = val;
        } else {
            break;
        }
    }
    best
}

/// Relationship specification on a prim.
#[derive(Clone, Debug, Default)]
pub struct RelSpec {
    pub name: String,
    pub custom: bool,
    pub targets: ListOp<String>,
}

/// Property on a prim (attribute or relationship).
#[derive(Clone, Debug)]
pub enum PropertySpec {
    Attribute(Box<AttrSpec>),
    Relationship(RelSpec),
}

/// Prim specification inside a layer or composed stage.
#[derive(Clone, Debug, Default)]
pub struct PrimSpec {
    pub specifier: Specifier,
    pub type_name: Option<String>,
    pub name: String,
    pub active: Option<bool>,
    pub kind: Option<String>,
    pub references: ListOp<AssetRef>,
    pub payloads: ListOp<AssetRef>,
    pub inherits: ListOp<String>,
    pub specializes: ListOp<String>,
    pub variant_selections: BTreeMap<String, String>,
    pub variant_sets: BTreeMap<String, BTreeMap<String, PrimSpec>>,
    pub properties: BTreeMap<String, PropertySpec>,
    pub children: Vec<PrimSpec>,
    pub source_dir: Option<PathBuf>,
}

impl PrimSpec {
    pub fn new(specifier: Specifier, type_name: Option<String>, name: String) -> Self {
        Self {
            specifier,
            type_name,
            name,
            ..Self::default()
        }
    }

    pub fn attr(&self, name: &str) -> Option<&AttrSpec> {
        match self.properties.get(name)? {
            PropertySpec::Attribute(a) => Some(a),
            PropertySpec::Relationship(_) => None,
        }
    }

    pub fn rel(&self, name: &str) -> Option<&RelSpec> {
        match self.properties.get(name)? {
            PropertySpec::Relationship(r) => Some(r),
            PropertySpec::Attribute(_) => None,
        }
    }

    pub fn child(&self, name: &str) -> Option<&PrimSpec> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut PrimSpec> {
        self.children.iter_mut().find(|c| c.name == name)
    }

    pub fn get_or_insert_child(&mut self, name: &str, specifier: Specifier) -> &mut PrimSpec {
        if let Some(pos) = self.children.iter().position(|c| c.name == name) {
            return &mut self.children[pos];
        }
        self.children
            .push(PrimSpec::new(specifier, None, name.to_string()));
        self.children.last_mut().expect("just pushed")
    }
}

/// One parsed USD layer (from `.usda` or `.usdc`).
#[derive(Clone, Debug, Default)]
pub struct Layer {
    pub source_path: Option<PathBuf>,
    pub up_axis: Option<UpAxis>,
    pub meters_per_unit: Option<f64>,
    pub default_prim: Option<String>,
    pub start_time_code: Option<f64>,
    pub end_time_code: Option<f64>,
    pub time_codes_per_second: Option<f64>,
    pub frames_per_second: Option<f64>,
    pub sub_layers: Vec<SubLayer>,
    pub root_prims: Vec<PrimSpec>,
}

impl Layer {
    pub fn source_dir(&self) -> Option<PathBuf> {
        self.source_path
            .as_ref()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
    }

    /// Look up a prim by absolute path (e.g. `"/World/Cube"`).
    pub fn find_prim(&self, path: &str) -> Option<&PrimSpec> {
        let trimmed = path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        let mut parts = trimmed.split('/');
        let first = parts.next()?;
        let mut cur = self.root_prims.iter().find(|p| p.name == first)?;
        for seg in parts {
            if seg.is_empty() {
                continue;
            }
            cur = cur.child(seg)?;
        }
        Some(cur)
    }

    /// Ensure all prims exist along an absolute path like `"/World/Cube"` and return the leaf.
    pub fn ensure_prim_mut(&mut self, path: &str) -> Option<&mut PrimSpec> {
        let trimmed = path.trim().trim_start_matches('/');
        if trimmed.is_empty() {
            return None;
        }
        let mut parts = trimmed.split('/').filter(|s| !s.is_empty());
        let first = parts.next()?;
        let pos = if let Some(p) = self.root_prims.iter().position(|r| r.name == first) {
            p
        } else {
            self.root_prims
                .push(PrimSpec::new(Specifier::Over, None, first.to_string()));
            self.root_prims.len() - 1
        };
        let mut cur = &mut self.root_prims[pos];
        for seg in parts {
            cur = cur.get_or_insert_child(seg, Specifier::Over);
        }
        Some(cur)
    }
}

/// Resolve an Sdf target path (`</Abs/Path>`, `<Rel/Path>`, `<../Sibling>`) relative to `base_prim_path`.
pub fn resolve_sdf_path(base_prim_path: &str, raw_target: &str) -> String {
    let target = raw_target.trim();
    if target.is_empty() {
        return String::new();
    }
    if target.starts_with('/') {
        return target.to_string();
    }
    // Separate optional `.property` suffix.
    let (path_part, prop_part) = match target.split_once('.') {
        Some((p, prop)) => (p, Some(prop)),
        None => (target, None),
    };
    let mut segs: Vec<&str> = base_prim_path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    for seg in path_part.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other),
        }
    }
    let mut out = format!("/{}", segs.join("/"));
    if let Some(prop) = prop_part {
        out.push('.');
        out.push_str(prop);
    }
    out
}

/// Split an Sdf property path like `"/Mat/Tex.outputs:rgb"` into `("/Mat/Tex", "outputs:rgb")`.
pub fn split_property_path(path: &str) -> Option<(&str, &str)> {
    path.split_once('.')
}
