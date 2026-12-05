//! Pure-Rust OpenUSD (`.usda` text and `.usdc` binary Crate) reader for the Aether engine.
//!
//! Parses USDA text layers and USDC binary crate layers (versions 0.4–0.10), composes local
//! `subLayers`, `references`, `payloads`, `inherits`, and `variantSets` with strongest-opinion
//! semantics, converts stage `upAxis` and `metersPerUnit` into Aether's Y-up right-handed metre
//! convention, and extracts triangulated meshes, `UsdPreviewSurface` PBR materials, and
//! `SkelRoot`/`Skeleton`/`SkelAnimation` rigs.

mod compose;
pub mod layer;
mod scene;
mod usda;
mod usdc;
mod xform;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub use layer::{Layer, UpAxis};

/// Errors produced while parsing or composing a USD asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsdError {
    /// Input bytes are neither `#usda` text nor `PXR-USDC` binary crate.
    NotUsd(String),
    /// Syntax error while parsing a USDA text layer.
    Parse { line: usize, message: String },
    /// Binary USDC file ended unexpectedly.
    Truncated(String),
    /// Structurally invalid USDC table, offset, or compressed block.
    Corrupt(String),
    /// Valid USD feature outside the native reader's supported subset (e.g. `.usdz`).
    Unsupported(String),
    /// Filesystem read error on the root or a referenced layer.
    Io { path: String, message: String },
}

impl fmt::Display for UsdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUsd(msg) => write!(f, "not a USD file: {msg}"),
            Self::Parse { line, message } => {
                write!(f, "USDA parse error at line {line}: {message}")
            }
            Self::Truncated(msg) => write!(f, "truncated USDC file: {msg}"),
            Self::Corrupt(msg) => write!(f, "corrupt USDC file: {msg}"),
            Self::Unsupported(msg) => write!(f, "unsupported USD feature: {msg}"),
            Self::Io { path, message } => write!(f, "USD I/O error reading '{path}': {message}"),
        }
    }
}

impl std::error::Error for UsdError {}

/// A scene hierarchy node after unit and up-axis conversion.
#[derive(Clone, Debug)]
pub struct UsdNode {
    pub path: String,
    pub name: String,
    pub type_name: String,
    pub parent: Option<usize>,
    /// Local translation in metres, Y-up.
    pub translation: [f32; 3],
    /// Local rotation quaternion (`[x, y, z, w]`).
    pub rotation: [f32; 4],
    /// Local scale.
    pub scale: [f32; 3],
}

/// Texture file reference resolved from a `UsdUVTexture` shader node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsdTextureRef {
    /// Authored `@...@` asset path.
    pub asset_path: String,
    /// Directory of the USD layer that authored `inputs:file`, for relative resolution.
    pub source_dir: Option<PathBuf>,
    /// Connected shader output channel (`"rgb"`, `"r"`, `"g"`, `"b"`, `"a"`).
    pub channel: String,
}

/// Extracted `UsdPreviewSurface` PBR material.
#[derive(Clone, Debug)]
pub struct UsdMaterial {
    pub path: String,
    pub name: String,
    pub diffuse_color: [f32; 3],
    pub emissive_color: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
    pub opacity: f32,
    pub opacity_threshold: f32,
    pub diffuse_texture: Option<UsdTextureRef>,
    pub metallic_texture: Option<UsdTextureRef>,
    pub roughness_texture: Option<UsdTextureRef>,
    pub emissive_texture: Option<UsdTextureRef>,
    pub opacity_texture: Option<UsdTextureRef>,
    pub normal_texture: Option<UsdTextureRef>,
    pub occlusion_texture: Option<UsdTextureRef>,
}

impl Default for UsdMaterial {
    fn default() -> Self {
        Self {
            path: String::new(),
            name: String::new(),
            // UsdPreviewSurface specification defaults: diffuseColor=(0.18,0.18,0.18),
            // roughness=0.5, metallic=0.0, opacity=1.0, opacityThreshold=0.0.
            diffuse_color: [0.18, 0.18, 0.18],
            emissive_color: [0.0, 0.0, 0.0],
            metallic: 0.0,
            roughness: 0.5,
            opacity: 1.0,
            opacity_threshold: 0.0,
            diffuse_texture: None,
            metallic_texture: None,
            roughness_texture: None,
            emissive_texture: None,
            opacity_texture: None,
            normal_texture: None,
            occlusion_texture: None,
        }
    }
}

/// Triangulated mesh (or `GeomSubset` material partition) in Y-up metres.
#[derive(Clone, Debug)]
pub struct UsdMesh {
    /// Prim path of the source `Mesh`.
    pub path: String,
    /// Part name (includes `GeomSubset` suffix when split).
    pub name: String,
    /// Raw source `Mesh` prim name.
    pub mesh_name: String,
    /// Optional `GeomSubset` prim name when split by material subset.
    pub subset_name: Option<String>,
    /// Index into [`UsdScene::nodes`].
    pub node_index: usize,
    /// Index into [`UsdScene::materials`].
    pub material_index: Option<usize>,
    pub double_sided: bool,
    /// Vertex positions in Y-up metres (baked world transform for static meshes;
    /// mesh-local bind pose for skinned meshes).
    pub positions: Vec<[f32; 3]>,
    /// Unit vertex normals aligned with [`Self::positions`].
    pub normals: Vec<[f32; 3]>,
    /// Authored USD `(s, t)` UVs aligned with [`Self::positions`], or empty when absent.
    pub uvs: Vec<[f32; 2]>,
    /// Optional per-vertex `displayColor` RGB aligned with [`Self::positions`].
    pub colors: Vec<[f32; 3]>,
    /// Average/constant `displayColor` fallback when authored on the mesh.
    pub display_color: Option<[f32; 3]>,
    /// Average/constant `displayOpacity` fallback when authored on the mesh.
    pub display_opacity: Option<f32>,
    /// CCW triangle indices (`indices.len() % 3 == 0`).
    pub indices: Vec<u32>,
    /// Up to 4 joint indices per vertex for skinned meshes.
    pub skin_joints: Vec<[u16; 4]>,
    /// Renormalized bone weights aligned with [`Self::skin_joints`].
    pub skin_weights: Vec<[f32; 4]>,
}

/// Joint extracted from a `UsdSkel` `Skeleton` prim (in Y-up metres).
#[derive(Clone, Debug)]
pub struct UsdJoint {
    pub name: String,
    pub path: String,
    pub parent: Option<usize>,
    pub translation: [f32; 3],
    /// Rest rotation quaternion (`[x, y, z, w]`).
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    /// Column-major 4x4 inverse bind matrix in Y-up metres.
    pub inverse_bind: [[f32; 4]; 4],
}

/// Sampled animation track values.
#[derive(Clone, Debug)]
pub enum UsdSample {
    Translation(Vec<[f32; 3]>),
    /// Quaternions in `[x, y, z, w]` order.
    Rotation(Vec<[f32; 4]>),
    Scale(Vec<[f32; 3]>),
}

/// One animated joint channel sampled in seconds.
#[derive(Clone, Debug)]
pub struct UsdChannel {
    pub joint_index: usize,
    pub times: Vec<f32>,
    pub values: UsdSample,
}

/// Skeletal animation clip extracted from a `SkelAnimation` prim.
#[derive(Clone, Debug)]
pub struct UsdClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<UsdChannel>,
}

/// Complete scene extracted from a USD stage.
#[derive(Clone, Debug)]
pub struct UsdScene {
    pub up_axis: UpAxis,
    pub meters_per_unit: f64,
    pub time_codes_per_second: f64,
    pub nodes: Vec<UsdNode>,
    pub meshes: Vec<UsdMesh>,
    pub materials: Vec<UsdMaterial>,
    pub joints: Vec<UsdJoint>,
    pub clips: Vec<UsdClip>,
    pub notes: Vec<String>,
}

/// Detect whether `bytes` starts with the binary USDC crate magic (`PXR-USDC`).
pub fn is_usdc_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 8 && &bytes[0..8] == usdc::USDC_MAGIC
}

/// Parse a single USD layer (`.usda` text or `.usdc` crate binary) from raw bytes.
pub fn parse_layer_bytes(bytes: &[u8], source_path: Option<PathBuf>) -> Result<Layer, UsdError> {
    if bytes.is_empty() {
        return Err(UsdError::NotUsd("empty USD input (0 bytes)".into()));
    }
    if bytes.len() >= 4 && &bytes[0..4] == b"PK\x03\x04" {
        return Err(UsdError::Unsupported(
            "USDZ zip archives are not natively supported (no zip crate in workspace Cargo.lock)"
                .into(),
        ));
    }
    if is_usdc_bytes(bytes) {
        return usdc::parse_usdc(bytes, source_path);
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| UsdError::NotUsd("input is neither PXR-USDC binary nor UTF-8 USDA".into()))?;
    usda::parse_usda(text, source_path)
}

/// Parse and compose a USD stage from raw bytes (in-memory; external file references require
/// [`load_file`] or `source_path` pointing to a directory on disk).
pub fn parse_bytes(bytes: &[u8], source_path: Option<PathBuf>) -> Result<UsdScene, UsdError> {
    let layer = parse_layer_bytes(bytes, source_path)?;
    let stage = compose::compose_layer(layer)?;
    scene::extract_scene(&stage)
}

/// Load, compose, and extract a `.usd`, `.usda`, or `.usdc` file from disk.
pub fn load_file(path: &Path) -> Result<UsdScene, UsdError> {
    let bytes = fs::read(path).map_err(|e| UsdError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    parse_bytes(&bytes, Some(path.to_path_buf()))
}
