//! Node-Based Material Graph IR, DAG Validator, Multi-Target Compiler (WGSL, SPIR-V, HLSL, DXIL),
//! Deferred OBB G-Buffer Decals, and Volumetric Water Refraction & Caustics Pass.

use crate::{
    bindless::{BindlessDrawItem, RenderEntityId, RenderSceneSnapshot, RenderWaterVolumeDesc},
    environment::EnvironmentGpu,
    pbr::{instance_layout, unit_cube, vertex_layout, DrawVertex, InstanceGpu},
    temporal::{prior_instance_layout, HDR_FORMAT, MOTION_FORMAT},
    texture::RgbaMap,
    RenderError,
};
use bytemuck::{bytes_of, cast_slice, Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fmt,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;

pub const MAX_GRAPH_TEXTURES: usize = 4;
pub const MAX_GRAPH_PARAMS: usize = 16;
pub const MAX_WORLD_DECALS: usize = 64;
const DXBC_MAGIC: &[u8; 4] = b"DXBC";
const SPIRV_MAGIC: u32 = 0x0723_0203;

static DXC_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub type MaterialNodeId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MaterialGraphHandle(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialPinType {
    Float,
    Vec2,
    Vec3,
    Vec4,
    Texture2D,
}

impl MaterialPinType {
    fn is_numeric(self) -> bool {
        !matches!(self, Self::Texture2D)
    }

    fn wgsl_type(self) -> &'static str {
        match self {
            Self::Float => "f32",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
            Self::Texture2D => "texture_2d<f32>",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialShadingModel {
    StandardPbr,
    SubsurfaceSkin,
    SubsurfaceFoliage,
    MarschnerHair,
    ClothSheen,
    Clearcoat,
    DeferredDecal,
    Water,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MaterialCompileTarget {
    Wgsl,
    SpirV,
    Hlsl,
    Dxil,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MaterialParam {
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
    TextureIndex(u32),
}

impl MaterialParam {
    pub fn pin_type(&self) -> MaterialPinType {
        match self {
            Self::Float(_) | Self::TextureIndex(_) => MaterialPinType::Float,
            Self::Vec2(_) => MaterialPinType::Vec2,
            Self::Vec3(_) => MaterialPinType::Vec3,
            Self::Vec4(_) => MaterialPinType::Vec4,
        }
    }

    fn is_finite(&self) -> bool {
        match self {
            Self::Float(v) => v.is_finite(),
            Self::Vec2(v) => v.iter().all(|x| x.is_finite()),
            Self::Vec3(v) => v.iter().all(|x| x.is_finite()),
            Self::Vec4(v) => v.iter().all(|x| x.is_finite()),
            Self::TextureIndex(_) => true,
        }
    }

    fn to_vec4(&self) -> [f32; 4] {
        match *self {
            Self::Float(x) => [x, 0.0, 0.0, 0.0],
            Self::Vec2(v) => [v[0], v[1], 0.0, 0.0],
            Self::Vec3(v) => [v[0], v[1], v[2], 0.0],
            Self::Vec4(v) => v,
            Self::TextureIndex(idx) => [idx as f32, 0.0, 0.0, 0.0],
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MaterialNodeKind {
    // Constants & Uniform Parameters
    ConstFloat(f32),
    ConstVec2([f32; 2]),
    ConstVec3([f32; 3]),
    ConstVec4([f32; 4]),
    Parameter {
        name: String,
        default: MaterialParam,
    },

    // Geometry / Vertex / Frame Inputs
    InputUv,
    InputWorldPos,
    InputWorldNormal,
    InputTangent,
    InputViewDir,
    InputTime,

    // Texture Sampling
    Texture2DAsset {
        slot: u32,
        srgb: bool,
    },
    TextureSample {
        srgb: bool,
    },
    UnpackNormal {
        scale: f32,
    },

    // Math & Vector Ops
    Add,
    Sub,
    Mul,
    Div,
    Dot,
    Cross,
    Normalize,
    Pow,
    Sin,
    Cos,
    Abs,
    Fract,
    Floor,
    Lerp,
    Clamp {
        min: f32,
        max: f32,
    },
    Remap {
        in_min: f32,
        in_max: f32,
        out_min: f32,
        out_max: f32,
    },
    SplitRgba,
    CombineVec3,
    CombineVec4,

    // Procedural & Lighting Helpers
    Fresnel {
        power: f32,
        f0: f32,
    },
    Noise2D {
        scale: f32,
        octaves: u32,
    },
    Gradient {
        color_a: [f32; 3],
        color_b: [f32; 3],
    },

    // Root Terminal Output
    MaterialOutput {
        shading_model: MaterialShadingModel,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialEdge {
    pub from_node: MaterialNodeId,
    pub from_pin: String,
    pub to_node: MaterialNodeId,
    pub to_pin: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialNode {
    pub id: MaterialNodeId,
    pub kind: MaterialNodeKind,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaterialGraph {
    pub name: String,
    pub shading_model: MaterialShadingModel,
    pub nodes: Vec<MaterialNode>,
    pub edges: Vec<MaterialEdge>,
    pub double_sided: bool,
    pub alpha_blend: bool,
}

#[derive(Clone, Debug)]
pub struct CompiledMaterial {
    pub name: String,
    pub shading_model: MaterialShadingModel,
    pub wgsl: String,
    pub spirv: Option<Vec<u32>>,
    pub hlsl: Option<String>,
    pub dxil: Option<Vec<u8>>,
    pub param_layout: Vec<(String, MaterialParam)>,
    pub texture_slots: Vec<u32>,
    pub double_sided: bool,
    pub alpha_blend: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialCompileError {
    DuplicateNodeId(MaterialNodeId),
    MissingOutputNode,
    MultipleOutputNodes(Vec<MaterialNodeId>),
    UnknownNode(MaterialNodeId),
    UnknownPin {
        node: MaterialNodeId,
        pin: String,
        is_input: bool,
    },
    TypeMismatch {
        from_node: MaterialNodeId,
        from_pin: String,
        expected: MaterialPinType,
        actual: MaterialPinType,
    },
    MissingRequiredInput {
        node: MaterialNodeId,
        pin: String,
    },
    DuplicateInputEdge {
        node: MaterialNodeId,
        pin: String,
    },
    CycleDetected(Vec<MaterialNodeId>),
    NonFiniteConstant {
        node: MaterialNodeId,
    },
    EmptyParameterName {
        node: MaterialNodeId,
    },
    DuplicateParameterName {
        name: String,
    },
    TooManyParameters {
        count: usize,
        max: usize,
    },
    InvalidTextureSlot {
        node: MaterialNodeId,
        slot: u32,
    },
    WgslParseError(String),
    NagaValidationError(String),
    SpirvEmitError(String),
    HlslEmitError(String),
    DxcNotFound(String),
    DxilCompileError(String),
}

impl fmt::Display for MaterialCompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateNodeId(id) => write!(f, "duplicate material node id {id}"),
            Self::MissingOutputNode => write!(f, "material graph has no MaterialOutput node"),
            Self::MultipleOutputNodes(ids) => {
                write!(f, "material graph has multiple MaterialOutput nodes: {ids:?}")
            }
            Self::UnknownNode(id) => write!(f, "edge references unknown node id {id}"),
            Self::UnknownPin {
                node,
                pin,
                is_input,
            } => write!(
                f,
                "unknown {} pin '{pin}' on node {node}",
                if *is_input { "input" } else { "output" }
            ),
            Self::TypeMismatch {
                from_node,
                from_pin,
                expected,
                actual,
            } => write!(
                f,
                "type mismatch from node {from_node}.{from_pin}: expected {expected:?}, got {actual:?}"
            ),
            Self::MissingRequiredInput { node, pin } => {
                write!(f, "missing required input pin '{pin}' on node {node}")
            }
            Self::DuplicateInputEdge { node, pin } => {
                write!(f, "multiple edges connected to input pin '{pin}' on node {node}")
            }
            Self::CycleDetected(cycle) => write!(f, "cycle detected in material graph: {cycle:?}"),
            Self::NonFiniteConstant { node } => {
                write!(f, "non-finite constant or parameter on node {node}")
            }
            Self::EmptyParameterName { node } => {
                write!(f, "empty parameter name on node {node}")
            }
            Self::DuplicateParameterName { name } => {
                write!(f, "duplicate parameter name '{name}'")
            }
            Self::TooManyParameters { count, max } => {
                write!(f, "parameter count {count} exceeds limit {max}")
            }
            Self::InvalidTextureSlot { node, slot } => {
                write!(f, "texture slot {slot} on node {node} exceeds max {MAX_GRAPH_TEXTURES}")
            }
            Self::WgslParseError(e) => write!(f, "WGSL parse error: {e}"),
            Self::NagaValidationError(e) => write!(f, "Naga validation error: {e}"),
            Self::SpirvEmitError(e) => write!(f, "SPIR-V emit error: {e}"),
            Self::HlslEmitError(e) => write!(f, "HLSL emit error: {e}"),
            Self::DxcNotFound(e) => write!(f, "dxc.exe not found: {e}"),
            Self::DxilCompileError(e) => write!(f, "DXIL compilation error: {e}"),
        }
    }
}

impl std::error::Error for MaterialCompileError {}

/// World-space OBB projected decal descriptor for `DeferredDecalPass`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldDecalDesc {
    /// World-space OBB transform mapping unit cube `[-0.5, 0.5]^3` into world space.
    pub transform: [[f32; 4]; 4],
    /// Linear base color RGB + opacity alpha in `[0, 1]`.
    pub base_color: [f32; 4],
    /// Linear emissive RGB.
    pub emissive: [f32; 3],
    /// Roughness override in `[0.04, 1.0]`.
    pub roughness: f32,
    /// Metallic override in `[0.0, 1.0]`.
    pub metallic: f32,
    /// Normal blend weight `[0.0, 1.0]`.
    pub normal_strength: f32,
    /// Minimum dot(surface_normal, decal_up) fade threshold.
    pub normal_angle_fade: f32,
    /// Optional compiled `DeferredDecal` material graph handle.
    pub graph_handle: Option<MaterialGraphHandle>,
}

impl Default for WorldDecalDesc {
    fn default() -> Self {
        Self {
            transform: Mat4::IDENTITY.to_cols_array_2d(),
            base_color: [0.85, 0.15, 0.12, 0.9],
            emissive: [0.0; 3],
            roughness: 0.45,
            metallic: 0.0,
            normal_strength: 0.5,
            normal_angle_fade: 0.15,
            graph_handle: None,
        }
    }
}

fn validate_node_constants(node: &MaterialNode) -> Result<(), MaterialCompileError> {
    let ok = match &node.kind {
        MaterialNodeKind::ConstFloat(v) => v.is_finite(),
        MaterialNodeKind::ConstVec2(v) => v.iter().all(|x| x.is_finite()),
        MaterialNodeKind::ConstVec3(v) => v.iter().all(|x| x.is_finite()),
        MaterialNodeKind::ConstVec4(v) => v.iter().all(|x| x.is_finite()),
        MaterialNodeKind::Parameter { name, default } => {
            if name.trim().is_empty() {
                return Err(MaterialCompileError::EmptyParameterName { node: node.id });
            }
            default.is_finite()
        }
        MaterialNodeKind::Texture2DAsset { slot, .. } => {
            if (*slot as usize) >= MAX_GRAPH_TEXTURES {
                return Err(MaterialCompileError::InvalidTextureSlot {
                    node: node.id,
                    slot: *slot,
                });
            }
            true
        }
        MaterialNodeKind::UnpackNormal { scale } => scale.is_finite(),
        MaterialNodeKind::Clamp { min, max } => min.is_finite() && max.is_finite() && min <= max,
        MaterialNodeKind::Remap {
            in_min,
            in_max,
            out_min,
            out_max,
        } => {
            in_min.is_finite()
                && in_max.is_finite()
                && out_min.is_finite()
                && out_max.is_finite()
        }
        MaterialNodeKind::Fresnel { power, f0 } => power.is_finite() && f0.is_finite(),
        MaterialNodeKind::Noise2D { scale, .. } => scale.is_finite(),
        MaterialNodeKind::Gradient { color_a, color_b } => {
            color_a.iter().chain(color_b.iter()).all(|x| x.is_finite())
        }
        _ => true,
    };
    if !ok {
        return Err(MaterialCompileError::NonFiniteConstant { node: node.id });
    }
    Ok(())
}

fn valid_output_pin(kind: &MaterialNodeKind, pin: &str) -> bool {
    match kind {
        MaterialNodeKind::ConstFloat(_)
        | MaterialNodeKind::ConstVec2(_)
        | MaterialNodeKind::ConstVec3(_)
        | MaterialNodeKind::ConstVec4(_)
        | MaterialNodeKind::Parameter { .. }
        | MaterialNodeKind::Dot
        | MaterialNodeKind::Cross
        | MaterialNodeKind::Normalize
        | MaterialNodeKind::Pow
        | MaterialNodeKind::Sin
        | MaterialNodeKind::Cos
        | MaterialNodeKind::Abs
        | MaterialNodeKind::Fract
        | MaterialNodeKind::Floor
        | MaterialNodeKind::Lerp
        | MaterialNodeKind::Clamp { .. }
        | MaterialNodeKind::Remap { .. }
        | MaterialNodeKind::Fresnel { .. }
        | MaterialNodeKind::Noise2D { .. } => pin == "value",
        MaterialNodeKind::InputUv => pin == "uv",
        MaterialNodeKind::InputWorldPos => pin == "world_pos",
        MaterialNodeKind::InputWorldNormal => pin == "world_normal",
        MaterialNodeKind::InputTangent => pin == "tangent",
        MaterialNodeKind::InputViewDir => pin == "view_dir",
        MaterialNodeKind::InputTime => pin == "time",
        MaterialNodeKind::Texture2DAsset { .. } => pin == "tex",
        MaterialNodeKind::TextureSample { .. } | MaterialNodeKind::SplitRgba => {
            matches!(pin, "rgba" | "rgb" | "r" | "g" | "b" | "a")
        }
        MaterialNodeKind::UnpackNormal { .. } => pin == "normal",
        MaterialNodeKind::Add
        | MaterialNodeKind::Sub
        | MaterialNodeKind::Mul
        | MaterialNodeKind::Div => pin == "result",
        MaterialNodeKind::CombineVec3 => pin == "xyz",
        MaterialNodeKind::CombineVec4 => pin == "xyzw",
        MaterialNodeKind::Gradient { .. } => pin == "color",
        MaterialNodeKind::MaterialOutput { .. } => false,
    }
}

fn valid_input_pin(kind: &MaterialNodeKind, pin: &str) -> bool {
    match kind {
        MaterialNodeKind::TextureSample { .. } => matches!(pin, "tex" | "uv"),
        MaterialNodeKind::UnpackNormal { .. } => pin == "encoded",
        MaterialNodeKind::Add
        | MaterialNodeKind::Sub
        | MaterialNodeKind::Mul
        | MaterialNodeKind::Div
        | MaterialNodeKind::Dot
        | MaterialNodeKind::Cross => matches!(pin, "a" | "b"),
        MaterialNodeKind::Normalize => pin == "v",
        MaterialNodeKind::Pow => matches!(pin, "base" | "exp"),
        MaterialNodeKind::Sin
        | MaterialNodeKind::Cos
        | MaterialNodeKind::Abs
        | MaterialNodeKind::Fract
        | MaterialNodeKind::Floor
        | MaterialNodeKind::Clamp { .. }
        | MaterialNodeKind::Remap { .. } => pin == "x",
        MaterialNodeKind::Lerp => matches!(pin, "a" | "b" | "t"),
        MaterialNodeKind::SplitRgba => pin == "rgba",
        MaterialNodeKind::CombineVec3 => matches!(pin, "x" | "y" | "z"),
        MaterialNodeKind::CombineVec4 => matches!(pin, "xyz" | "w"),
        MaterialNodeKind::Fresnel { .. } => matches!(pin, "normal" | "view_dir"),
        MaterialNodeKind::Noise2D { .. } => pin == "uv",
        MaterialNodeKind::Gradient { .. } => pin == "t",
        MaterialNodeKind::MaterialOutput { .. } => output_pin_expected_type(pin).is_some(),
        _ => false,
    }
}

fn required_input_pins(kind: &MaterialNodeKind) -> &'static [&'static str] {
    match kind {
        MaterialNodeKind::TextureSample { .. } => &["tex", "uv"],
        MaterialNodeKind::UnpackNormal { .. } => &["encoded"],
        MaterialNodeKind::Add
        | MaterialNodeKind::Sub
        | MaterialNodeKind::Mul
        | MaterialNodeKind::Div
        | MaterialNodeKind::Dot
        | MaterialNodeKind::Cross => &["a", "b"],
        MaterialNodeKind::Normalize => &["v"],
        MaterialNodeKind::Pow => &["base", "exp"],
        MaterialNodeKind::Sin
        | MaterialNodeKind::Cos
        | MaterialNodeKind::Abs
        | MaterialNodeKind::Fract
        | MaterialNodeKind::Floor
        | MaterialNodeKind::Clamp { .. }
        | MaterialNodeKind::Remap { .. } => &["x"],
        MaterialNodeKind::Lerp => &["a", "b", "t"],
        MaterialNodeKind::SplitRgba => &["rgba"],
        MaterialNodeKind::CombineVec3 => &["x", "y", "z"],
        MaterialNodeKind::CombineVec4 => &["xyz", "w"],
        MaterialNodeKind::Noise2D { .. } => &["uv"],
        MaterialNodeKind::Gradient { .. } => &["t"],
        _ => &[],
    }
}

fn output_pin_expected_type(pin: &str) -> Option<MaterialPinType> {
    match pin {
        "base_color" | "normal" | "emissive" | "subsurface_color" | "sheen_color"
        | "water_absorption" => Some(MaterialPinType::Vec3),
        "metallic"
        | "roughness"
        | "ao"
        | "opacity"
        | "alpha_cutoff"
        | "subsurface_radius"
        | "subsurface_wrap"
        | "hair_melanin"
        | "hair_roughness"
        | "hair_primary_shift"
        | "hair_secondary_shift"
        | "hair_scatter"
        | "sheen_roughness"
        | "sheen_strength"
        | "clearcoat"
        | "clearcoat_roughness"
        | "ior"
        | "refraction_ior"
        | "caustic_strength"
        | "wave_scale"
        | "wave_speed"
        | "decal_blend"
        | "decal_normal_strength" => Some(MaterialPinType::Float),
        _ => None,
    }
}

struct ValidatedGraph<'a> {
    output_id: MaterialNodeId,
    output_shading: MaterialShadingModel,
    nodes: HashMap<MaterialNodeId, &'a MaterialNode>,
    in_edges: HashMap<(MaterialNodeId, String), &'a MaterialEdge>,
    topo_order: Vec<MaterialNodeId>,
    node_out_types: HashMap<MaterialNodeId, MaterialPinType>,
    param_slots: HashMap<MaterialNodeId, usize>,
    param_layout: Vec<(String, MaterialParam)>,
    texture_slots: Vec<u32>,
}

fn validate_graph(graph: &MaterialGraph) -> Result<ValidatedGraph<'_>, MaterialCompileError> {
    let mut nodes: HashMap<MaterialNodeId, &MaterialNode> = HashMap::new();
    let mut output_nodes = Vec::new();
    let mut param_names = HashSet::new();
    let mut param_layout = Vec::new();
    let mut param_slots = HashMap::new();
    let mut tex_slot_set = HashSet::new();

    for node in &graph.nodes {
        if nodes.insert(node.id, node).is_some() {
            return Err(MaterialCompileError::DuplicateNodeId(node.id));
        }
        validate_node_constants(node)?;
        match &node.kind {
            MaterialNodeKind::MaterialOutput { shading_model } => {
                output_nodes.push((node.id, *shading_model));
            }
            MaterialNodeKind::Parameter { name, default } => {
                if !param_names.insert(name.clone()) {
                    return Err(MaterialCompileError::DuplicateParameterName { name: name.clone() });
                }
                let slot = param_layout.len();
                if slot >= MAX_GRAPH_PARAMS {
                    return Err(MaterialCompileError::TooManyParameters {
                        count: slot + 1,
                        max: MAX_GRAPH_PARAMS,
                    });
                }
                param_slots.insert(node.id, slot);
                param_layout.push((name.clone(), default.clone()));
            }
            MaterialNodeKind::Texture2DAsset { slot, .. } => {
                tex_slot_set.insert(*slot);
            }
            _ => {}
        }
    }

    if output_nodes.is_empty() {
        return Err(MaterialCompileError::MissingOutputNode);
    }
    if output_nodes.len() > 1 {
        return Err(MaterialCompileError::MultipleOutputNodes(
            output_nodes.into_iter().map(|(id, _)| id).collect(),
        ));
    }
    let (output_id, output_shading) = output_nodes[0];

    let mut in_edges: HashMap<(MaterialNodeId, String), &MaterialEdge> = HashMap::new();
    let mut adj: HashMap<MaterialNodeId, Vec<MaterialNodeId>> = HashMap::new();
    for edge in &graph.edges {
        let from_node = nodes
            .get(&edge.from_node)
            .ok_or(MaterialCompileError::UnknownNode(edge.from_node))?;
        let to_node = nodes
            .get(&edge.to_node)
            .ok_or(MaterialCompileError::UnknownNode(edge.to_node))?;
        if !valid_output_pin(&from_node.kind, &edge.from_pin) {
            return Err(MaterialCompileError::UnknownPin {
                node: edge.from_node,
                pin: edge.from_pin.clone(),
                is_input: false,
            });
        }
        if !valid_input_pin(&to_node.kind, &edge.to_pin) {
            return Err(MaterialCompileError::UnknownPin {
                node: edge.to_node,
                pin: edge.to_pin.clone(),
                is_input: true,
            });
        }
        let key = (edge.to_node, edge.to_pin.clone());
        if in_edges.insert(key, edge).is_some() {
            return Err(MaterialCompileError::DuplicateInputEdge {
                node: edge.to_node,
                pin: edge.to_pin.clone(),
            });
        }
        adj.entry(edge.from_node).or_default().push(edge.to_node);
    }

    // 3-color DFS for exact cycle path extraction + topological ordering
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        White,
        Gray,
        Black,
    }
    let mut color: HashMap<MaterialNodeId, Color> =
        graph.nodes.iter().map(|n| (n.id, Color::White)).collect();
    let mut stack: Vec<MaterialNodeId> = Vec::new();
    let mut post_order: Vec<MaterialNodeId> = Vec::with_capacity(graph.nodes.len());

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        u: MaterialNodeId,
        adj: &HashMap<MaterialNodeId, Vec<MaterialNodeId>>,
        color: &mut HashMap<MaterialNodeId, Color>,
        stack: &mut Vec<MaterialNodeId>,
        post_order: &mut Vec<MaterialNodeId>,
    ) -> Result<(), MaterialCompileError> {
        color.insert(u, Color::Gray);
        stack.push(u);
        if let Some(neighbors) = adj.get(&u) {
            for &v in neighbors {
                match color.get(&v).copied().unwrap_or(Color::White) {
                    Color::Gray => {
                        let pos = stack.iter().position(|&id| id == v).unwrap_or(0);
                        return Err(MaterialCompileError::CycleDetected(stack[pos..].to_vec()));
                    }
                    Color::White => dfs(v, adj, color, stack, post_order)?,
                    Color::Black => {}
                }
            }
        }
        stack.pop();
        color.insert(u, Color::Black);
        post_order.push(u);
        Ok(())
    }

    for node in &graph.nodes {
        if color.get(&node.id) == Some(&Color::White) {
            dfs(node.id, &adj, &mut color, &mut stack, &mut post_order)?;
        }
    }
    post_order.reverse();
    let topo_order = post_order;

    for node in &graph.nodes {
        for req in required_input_pins(&node.kind) {
            if !in_edges.contains_key(&(node.id, (*req).to_string())) {
                return Err(MaterialCompileError::MissingRequiredInput {
                    node: node.id,
                    pin: (*req).to_string(),
                });
            }
        }
    }

    // Resolve and validate pin types along topological order
    let mut node_out_types: HashMap<MaterialNodeId, MaterialPinType> = HashMap::new();
    let resolve_pin_out = |base_ty: MaterialPinType, pin: &str| -> MaterialPinType {
        match pin {
            "rgb" => MaterialPinType::Vec3,
            "r" | "g" | "b" | "a" => MaterialPinType::Float,
            _ => base_ty,
        }
    };

    for &nid in &topo_order {
        let node = nodes[&nid];
        let get_in_type = |pin: &str| -> Option<(&MaterialEdge, MaterialPinType)> {
            in_edges.get(&(nid, pin.to_string())).map(|&e| {
                let src_base = node_out_types[&e.from_node];
                (e, resolve_pin_out(src_base, &e.from_pin))
            })
        };
        let out_ty = match &node.kind {
            MaterialNodeKind::ConstFloat(_) | MaterialNodeKind::InputTime => {
                MaterialPinType::Float
            }
            MaterialNodeKind::ConstVec2(_) | MaterialNodeKind::InputUv => MaterialPinType::Vec2,
            MaterialNodeKind::ConstVec3(_)
            | MaterialNodeKind::InputWorldPos
            | MaterialNodeKind::InputWorldNormal
            | MaterialNodeKind::InputTangent
            | MaterialNodeKind::InputViewDir => MaterialPinType::Vec3,
            MaterialNodeKind::ConstVec4(_) => MaterialPinType::Vec4,
            MaterialNodeKind::Parameter { default, .. } => default.pin_type(),
            MaterialNodeKind::Texture2DAsset { .. } => MaterialPinType::Texture2D,
            MaterialNodeKind::TextureSample { .. } => {
                let (et, ty_t) = get_in_type("tex").expect("validated required");
                if ty_t != MaterialPinType::Texture2D {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: et.from_node,
                        from_pin: et.from_pin.clone(),
                        expected: MaterialPinType::Texture2D,
                        actual: ty_t,
                    });
                }
                let (eu, ty_u) = get_in_type("uv").expect("validated required");
                if ty_u != MaterialPinType::Vec2 {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: eu.from_node,
                        from_pin: eu.from_pin.clone(),
                        expected: MaterialPinType::Vec2,
                        actual: ty_u,
                    });
                }
                MaterialPinType::Vec4
            }
            MaterialNodeKind::UnpackNormal { .. } => {
                let (e, ty) = get_in_type("encoded").expect("validated required");
                if !matches!(ty, MaterialPinType::Vec3 | MaterialPinType::Vec4) {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Vec3,
                        actual: ty,
                    });
                }
                MaterialPinType::Vec3
            }
            MaterialNodeKind::Add
            | MaterialNodeKind::Sub
            | MaterialNodeKind::Mul
            | MaterialNodeKind::Div => {
                let (ea, ta) = get_in_type("a").expect("validated required");
                if !ta.is_numeric() {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: ea.from_node,
                        from_pin: ea.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: ta,
                    });
                }
                let (eb, tb) = get_in_type("b").expect("validated required");
                if !tb.is_numeric() {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: eb.from_node,
                        from_pin: eb.from_pin.clone(),
                        expected: ta,
                        actual: tb,
                    });
                }
                if ta == tb {
                    ta
                } else if ta == MaterialPinType::Float {
                    tb
                } else if tb == MaterialPinType::Float {
                    ta
                } else {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: eb.from_node,
                        from_pin: eb.from_pin.clone(),
                        expected: ta,
                        actual: tb,
                    });
                }
            }
            MaterialNodeKind::Dot => {
                for p in ["a", "b"] {
                    let (e, ty) = get_in_type(p).expect("validated required");
                    if ty != MaterialPinType::Vec3 {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: e.from_node,
                            from_pin: e.from_pin.clone(),
                            expected: MaterialPinType::Vec3,
                            actual: ty,
                        });
                    }
                }
                MaterialPinType::Float
            }
            MaterialNodeKind::Cross => {
                for p in ["a", "b"] {
                    let (e, ty) = get_in_type(p).expect("validated required");
                    if ty != MaterialPinType::Vec3 {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: e.from_node,
                            from_pin: e.from_pin.clone(),
                            expected: MaterialPinType::Vec3,
                            actual: ty,
                        });
                    }
                }
                MaterialPinType::Vec3
            }
            MaterialNodeKind::Normalize => {
                let (e, ty) = get_in_type("v").expect("validated required");
                if ty != MaterialPinType::Vec3 {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Vec3,
                        actual: ty,
                    });
                }
                MaterialPinType::Vec3
            }
            MaterialNodeKind::Pow => {
                let (eb, tb) = get_in_type("base").expect("validated required");
                if !tb.is_numeric() {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: eb.from_node,
                        from_pin: eb.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: tb,
                    });
                }
                let (ee, te) = get_in_type("exp").expect("validated required");
                if te != MaterialPinType::Float {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: ee.from_node,
                        from_pin: ee.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: te,
                    });
                }
                tb
            }
            MaterialNodeKind::Sin
            | MaterialNodeKind::Cos
            | MaterialNodeKind::Abs
            | MaterialNodeKind::Fract
            | MaterialNodeKind::Floor
            | MaterialNodeKind::Clamp { .. }
            | MaterialNodeKind::Remap { .. } => {
                let (e, ty) = get_in_type("x").expect("validated required");
                if !ty.is_numeric() {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: ty,
                    });
                }
                ty
            }
            MaterialNodeKind::Lerp => {
                let (ea, ta) = get_in_type("a").expect("validated required");
                if !ta.is_numeric() {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: ea.from_node,
                        from_pin: ea.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: ta,
                    });
                }
                let (eb, tb) = get_in_type("b").expect("validated required");
                if tb != ta {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: eb.from_node,
                        from_pin: eb.from_pin.clone(),
                        expected: ta,
                        actual: tb,
                    });
                }
                let (et, tt) = get_in_type("t").expect("validated required");
                if tt != MaterialPinType::Float {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: et.from_node,
                        from_pin: et.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: tt,
                    });
                }
                ta
            }
            MaterialNodeKind::SplitRgba => {
                let (e, ty) = get_in_type("rgba").expect("validated required");
                if ty != MaterialPinType::Vec4 {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Vec4,
                        actual: ty,
                    });
                }
                MaterialPinType::Vec4
            }
            MaterialNodeKind::CombineVec3 => {
                for p in ["x", "y", "z"] {
                    let (e, ty) = get_in_type(p).expect("validated required");
                    if ty != MaterialPinType::Float {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: e.from_node,
                            from_pin: e.from_pin.clone(),
                            expected: MaterialPinType::Float,
                            actual: ty,
                        });
                    }
                }
                MaterialPinType::Vec3
            }
            MaterialNodeKind::CombineVec4 => {
                let (exyz, txyz) = get_in_type("xyz").expect("validated required");
                if txyz != MaterialPinType::Vec3 {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: exyz.from_node,
                        from_pin: exyz.from_pin.clone(),
                        expected: MaterialPinType::Vec3,
                        actual: txyz,
                    });
                }
                let (ew, tw) = get_in_type("w").expect("validated required");
                if tw != MaterialPinType::Float {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: ew.from_node,
                        from_pin: ew.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: tw,
                    });
                }
                MaterialPinType::Vec4
            }
            MaterialNodeKind::Fresnel { .. } => {
                if let Some((e, ty)) = get_in_type("normal") {
                    if ty != MaterialPinType::Vec3 {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: e.from_node,
                            from_pin: e.from_pin.clone(),
                            expected: MaterialPinType::Vec3,
                            actual: ty,
                        });
                    }
                }
                if let Some((e, ty)) = get_in_type("view_dir") {
                    if ty != MaterialPinType::Vec3 {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: e.from_node,
                            from_pin: e.from_pin.clone(),
                            expected: MaterialPinType::Vec3,
                            actual: ty,
                        });
                    }
                }
                MaterialPinType::Float
            }
            MaterialNodeKind::Noise2D { .. } => {
                let (e, ty) = get_in_type("uv").expect("validated required");
                if ty != MaterialPinType::Vec2 {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Vec2,
                        actual: ty,
                    });
                }
                MaterialPinType::Float
            }
            MaterialNodeKind::Gradient { .. } => {
                let (e, ty) = get_in_type("t").expect("validated required");
                if ty != MaterialPinType::Float {
                    return Err(MaterialCompileError::TypeMismatch {
                        from_node: e.from_node,
                        from_pin: e.from_pin.clone(),
                        expected: MaterialPinType::Float,
                        actual: ty,
                    });
                }
                MaterialPinType::Vec3
            }
            MaterialNodeKind::MaterialOutput { .. } => {
                for ((edge_to, pin), &edge) in &in_edges {
                    if *edge_to != nid {
                        continue;
                    }
                    let expected = output_pin_expected_type(pin).expect("validated pin");
                    let actual = resolve_pin_out(node_out_types[&edge.from_node], &edge.from_pin);
                    if actual != expected {
                        return Err(MaterialCompileError::TypeMismatch {
                            from_node: edge.from_node,
                            from_pin: edge.from_pin.clone(),
                            expected,
                            actual,
                        });
                    }
                }
                MaterialPinType::Vec4
            }
        };
        node_out_types.insert(nid, out_ty);
    }

    let mut texture_slots: Vec<u32> = tex_slot_set.into_iter().collect();
    texture_slots.sort_unstable();

    Ok(ValidatedGraph {
        output_id,
        output_shading,
        nodes,
        in_edges,
        topo_order,
        node_out_types,
        param_slots,
        param_layout,
        texture_slots,
    })
}

fn fmt_f32(v: f32) -> String {
    if v.fract() == 0.0 {
        format!("{v:.1}")
    } else {
        format!("{v}")
    }
}

fn emit_wgsl(v: &ValidatedGraph<'_>, graph: &MaterialGraph) -> String {
    let mut exprs = String::new();
    let resolve_expr = |src_id: MaterialNodeId, pin: &str| -> String {
        let base = format!("n_{src_id}");
        match pin {
            "rgb" => format!("{base}.rgb"),
            "r" => format!("{base}.r"),
            "g" => format!("{base}.g"),
            "b" => format!("{base}.b"),
            "a" => format!("{base}.a"),
            _ => base,
        }
    };

    let get_in = |nid: MaterialNodeId, pin: &str| -> Option<(String, MaterialPinType)> {
        v.in_edges.get(&(nid, pin.to_string())).map(|&e| {
            let base_ty = v.node_out_types[&e.from_node];
            let actual_ty = match e.from_pin.as_str() {
                "rgb" => MaterialPinType::Vec3,
                "r" | "g" | "b" | "a" => MaterialPinType::Float,
                _ => base_ty,
            };
            (resolve_expr(e.from_node, &e.from_pin), actual_ty)
        })
    };

    let mut tex_node_slots: HashMap<MaterialNodeId, u32> = HashMap::new();
    for &nid in &v.topo_order {
        let node = v.nodes[&nid];
        if let MaterialNodeKind::Texture2DAsset { slot, .. } = node.kind {
            tex_node_slots.insert(nid, slot);
        }
    }

    for &nid in &v.topo_order {
        let node = v.nodes[&nid];
        if nid == v.output_id {
            continue;
        }
        let line = match &node.kind {
            MaterialNodeKind::ConstFloat(x) => {
                format!("    let n_{nid}: f32 = {};\n", fmt_f32(*x))
            }
            MaterialNodeKind::ConstVec2(c) => {
                format!(
                    "    let n_{nid}: vec2<f32> = vec2<f32>({}, {});\n",
                    fmt_f32(c[0]),
                    fmt_f32(c[1])
                )
            }
            MaterialNodeKind::ConstVec3(c) => {
                format!(
                    "    let n_{nid}: vec3<f32> = vec3<f32>({}, {}, {});\n",
                    fmt_f32(c[0]),
                    fmt_f32(c[1]),
                    fmt_f32(c[2])
                )
            }
            MaterialNodeKind::ConstVec4(c) => {
                format!(
                    "    let n_{nid}: vec4<f32> = vec4<f32>({}, {}, {}, {});\n",
                    fmt_f32(c[0]),
                    fmt_f32(c[1]),
                    fmt_f32(c[2]),
                    fmt_f32(c[3])
                )
            }
            MaterialNodeKind::Parameter { default, .. } => {
                let slot = v.param_slots[&nid];
                match default.pin_type() {
                    MaterialPinType::Float => {
                        format!("    let n_{nid}: f32 = graph_params.params[{slot}].x;\n")
                    }
                    MaterialPinType::Vec2 => {
                        format!("    let n_{nid}: vec2<f32> = graph_params.params[{slot}].xy;\n")
                    }
                    MaterialPinType::Vec3 => {
                        format!("    let n_{nid}: vec3<f32> = graph_params.params[{slot}].xyz;\n")
                    }
                    MaterialPinType::Vec4 => {
                        format!("    let n_{nid}: vec4<f32> = graph_params.params[{slot}];\n")
                    }
                    MaterialPinType::Texture2D => String::new(),
                }
            }
            MaterialNodeKind::InputUv => format!("    let n_{nid}: vec2<f32> = surf_uv;\n"),
            MaterialNodeKind::InputWorldPos => {
                format!("    let n_{nid}: vec3<f32> = surf_world_pos;\n")
            }
            MaterialNodeKind::InputWorldNormal => {
                format!("    let n_{nid}: vec3<f32> = surf_geom_n;\n")
            }
            MaterialNodeKind::InputTangent => {
                format!("    let n_{nid}: vec3<f32> = surf_tangent;\n")
            }
            MaterialNodeKind::InputViewDir => {
                format!("    let n_{nid}: vec3<f32> = surf_view_dir;\n")
            }
            MaterialNodeKind::InputTime => {
                format!("    let n_{nid}: f32 = frame.weather_params.x;\n")
            }
            MaterialNodeKind::Texture2DAsset { .. } => String::new(),
            MaterialNodeKind::TextureSample { srgb } => {
                let tex_edge = v.in_edges[&(nid, "tex".to_string())];
                let slot = tex_node_slots
                    .get(&tex_edge.from_node)
                    .copied()
                    .unwrap_or(0);
                let (uv_expr, _) = get_in(nid, "uv").expect("validated");
                let samp = format!(
                    "textureSample(mat_tex{slot}, mat_sampler, {uv_expr})"
                );
                if *srgb {
                    format!(
                        "    let n_{nid}_raw = {samp};\n    let n_{nid}: vec4<f32> = vec4<f32>(pow(max(n_{nid}_raw.rgb, vec3<f32>(0.0)), vec3<f32>(2.2)), n_{nid}_raw.a);\n"
                    )
                } else {
                    format!("    let n_{nid}: vec4<f32> = {samp};\n")
                }
            }
            MaterialNodeKind::UnpackNormal { scale } => {
                let (enc, _) = get_in(nid, "encoded").expect("validated");
                format!(
                    "    let n_{nid}_enc = {enc}.xyz * 2.0 - vec3<f32>(1.0);\n    let n_{nid}: vec3<f32> = normalize(vec3<f32>(n_{nid}_enc.xy * {}, max(n_{nid}_enc.z, 0.001)));\n",
                    fmt_f32(*scale)
                )
            }
            MaterialNodeKind::Add
            | MaterialNodeKind::Sub
            | MaterialNodeKind::Mul
            | MaterialNodeKind::Div => {
                let (a, ta) = get_in(nid, "a").expect("validated");
                let (b, tb) = get_in(nid, "b").expect("validated");
                let out_ty = v.node_out_types[&nid];
                let op = match node.kind {
                    MaterialNodeKind::Add => "+",
                    MaterialNodeKind::Sub => "-",
                    MaterialNodeKind::Mul => "*",
                    MaterialNodeKind::Div => "/",
                    _ => "+",
                };
                let cast = |expr: &str, ty: MaterialPinType| -> String {
                    if ty == out_ty {
                        expr.to_string()
                    } else {
                        format!("{}({expr})", out_ty.wgsl_type())
                    }
                };
                let lhs = cast(&a, ta);
                let rhs = if matches!(node.kind, MaterialNodeKind::Div) {
                    format!(
                        "select({}, {}(1.0), abs({}) < {}(1.0e-6))",
                        cast(&b, tb),
                        out_ty.wgsl_type(),
                        cast(&b, tb),
                        out_ty.wgsl_type()
                    )
                } else {
                    cast(&b, tb)
                };
                format!(
                    "    let n_{nid}: {} = {lhs} {op} {rhs};\n",
                    out_ty.wgsl_type()
                )
            }
            MaterialNodeKind::Dot => {
                let (a, _) = get_in(nid, "a").expect("validated");
                let (b, _) = get_in(nid, "b").expect("validated");
                format!("    let n_{nid}: f32 = dot({a}, {b});\n")
            }
            MaterialNodeKind::Cross => {
                let (a, _) = get_in(nid, "a").expect("validated");
                let (b, _) = get_in(nid, "b").expect("validated");
                format!("    let n_{nid}: vec3<f32> = cross({a}, {b});\n")
            }
            MaterialNodeKind::Normalize => {
                let (vec, _) = get_in(nid, "v").expect("validated");
                format!(
                    "    let n_{nid}: vec3<f32> = select(vec3<f32>(0.0, 1.0, 0.0), normalize({vec}), dot({vec}, {vec}) > 1.0e-10);\n"
                )
            }
            MaterialNodeKind::Pow => {
                let (base, tb) = get_in(nid, "base").expect("validated");
                let (exp, _) = get_in(nid, "exp").expect("validated");
                let exp_cast = if tb == MaterialPinType::Float {
                    exp
                } else {
                    format!("{}({exp})", tb.wgsl_type())
                };
                format!(
                    "    let n_{nid}: {} = pow(max({base}, {}(1.0e-5)), {exp_cast});\n",
                    tb.wgsl_type(),
                    tb.wgsl_type()
                )
            }
            MaterialNodeKind::Sin
            | MaterialNodeKind::Cos
            | MaterialNodeKind::Abs
            | MaterialNodeKind::Fract
            | MaterialNodeKind::Floor => {
                let (x, tx) = get_in(nid, "x").expect("validated");
                let func = match node.kind {
                    MaterialNodeKind::Sin => "sin",
                    MaterialNodeKind::Cos => "cos",
                    MaterialNodeKind::Abs => "abs",
                    MaterialNodeKind::Fract => "fract",
                    MaterialNodeKind::Floor => "floor",
                    _ => "abs",
                };
                format!("    let n_{nid}: {} = {func}({x});\n", tx.wgsl_type())
            }
            MaterialNodeKind::Lerp => {
                let (a, ta) = get_in(nid, "a").expect("validated");
                let (b, _) = get_in(nid, "b").expect("validated");
                let (t, _) = get_in(nid, "t").expect("validated");
                format!(
                    "    let n_{nid}: {} = mix({a}, {b}, {t});\n",
                    ta.wgsl_type()
                )
            }
            MaterialNodeKind::Clamp { min, max } => {
                let (x, tx) = get_in(nid, "x").expect("validated");
                let t = tx.wgsl_type();
                format!(
                    "    let n_{nid}: {t} = clamp({x}, {t}({}), {t}({}));\n",
                    fmt_f32(*min),
                    fmt_f32(*max)
                )
            }
            MaterialNodeKind::Remap {
                in_min,
                in_max,
                out_min,
                out_max,
            } => {
                let (x, tx) = get_in(nid, "x").expect("validated");
                let t = tx.wgsl_type();
                let denom = if (in_max - in_min).abs() < 1.0e-6 {
                    1.0e-6
                } else {
                    in_max - in_min
                };
                format!(
                    "    let n_{nid}: {t} = mix({t}({}), {t}({}), ({x} - {t}({})) / {t}({}));\n",
                    fmt_f32(*out_min),
                    fmt_f32(*out_max),
                    fmt_f32(*in_min),
                    fmt_f32(denom)
                )
            }
            MaterialNodeKind::SplitRgba => {
                let (rgba, _) = get_in(nid, "rgba").expect("validated");
                format!("    let n_{nid}: vec4<f32> = {rgba};\n")
            }
            MaterialNodeKind::CombineVec3 => {
                let (x, _) = get_in(nid, "x").expect("validated");
                let (y, _) = get_in(nid, "y").expect("validated");
                let (z, _) = get_in(nid, "z").expect("validated");
                format!("    let n_{nid}: vec3<f32> = vec3<f32>({x}, {y}, {z});\n")
            }
            MaterialNodeKind::CombineVec4 => {
                let (xyz, _) = get_in(nid, "xyz").expect("validated");
                let (w, _) = get_in(nid, "w").expect("validated");
                format!("    let n_{nid}: vec4<f32> = vec4<f32>({xyz}, {w});\n")
            }
            MaterialNodeKind::Fresnel { power, f0 } => {
                let n_expr = get_in(nid, "normal")
                    .map_or_else(|| "surf_geom_n".to_string(), |(e, _)| e);
                let v_expr = get_in(nid, "view_dir")
                    .map_or_else(|| "surf_view_dir".to_string(), |(e, _)| e);
                format!(
                    "    let n_{nid}: f32 = {} + (1.0 - {}) * pow(clamp(1.0 - abs(dot({n_expr}, {v_expr})), 0.0, 1.0), {});\n",
                    fmt_f32(*f0),
                    fmt_f32(*f0),
                    fmt_f32(*power)
                )
            }
            MaterialNodeKind::Noise2D { scale, octaves } => {
                let (uv, _) = get_in(nid, "uv").expect("validated");
                let oct = (*octaves).clamp(1, 8);
                format!(
                    "    let n_{nid}: f32 = mat_fbm_noise2d({uv} * {}, {oct}u);\n",
                    fmt_f32(*scale)
                )
            }
            MaterialNodeKind::Gradient { color_a, color_b } => {
                let (t, _) = get_in(nid, "t").expect("validated");
                format!(
                    "    let n_{nid}: vec3<f32> = mix(vec3<f32>({}, {}, {}), vec3<f32>({}, {}, {}), clamp({t}, 0.0, 1.0));\n",
                    fmt_f32(color_a[0]),
                    fmt_f32(color_a[1]),
                    fmt_f32(color_a[2]),
                    fmt_f32(color_b[0]),
                    fmt_f32(color_b[1]),
                    fmt_f32(color_b[2]),
                )
            }
            MaterialNodeKind::MaterialOutput { .. } => String::new(),
        };
        exprs.push_str(&line);
    }

    let out_pin = |pin: &str, default: &str| -> String {
        get_in(v.output_id, pin).map_or_else(|| default.to_string(), |(e, _)| e)
    };

    let base_color = out_pin("base_color", "vec3<f32>(0.8, 0.8, 0.8)");
    let metallic = out_pin("metallic", "0.0");
    let roughness = out_pin("roughness", "0.5");
    let has_normal_pin = get_in(v.output_id, "normal").is_some();
    let normal_ts = out_pin("normal", "vec3<f32>(0.0, 0.0, 1.0)");
    let emissive = out_pin("emissive", "vec3<f32>(0.0, 0.0, 0.0)");
    let ao = out_pin("ao", "1.0");
    let opacity = out_pin("opacity", "1.0");
    let alpha_cutoff = out_pin("alpha_cutoff", "0.0");

    let sss_default_color = if v.output_shading == MaterialShadingModel::SubsurfaceFoliage {
        "vec3<f32>(0.42, 0.85, 0.16)"
    } else {
        "vec3<f32>(0.95, 0.25, 0.14)"
    };
    let sss_default_wrap = if v.output_shading == MaterialShadingModel::SubsurfaceFoliage {
        "0.65"
    } else {
        "0.55"
    };
    let sss_color = out_pin("subsurface_color", sss_default_color);
    let sss_radius = out_pin("subsurface_radius", "0.75");
    let sss_wrap = out_pin("subsurface_wrap", sss_default_wrap);

    let hair_melanin = out_pin("hair_melanin", "0.5");
    let hair_roughness = out_pin("hair_roughness", "0.35");
    let hair_primary_shift = out_pin("hair_primary_shift", "-0.08");
    let hair_secondary_shift = out_pin("hair_secondary_shift", "0.16");
    let hair_scatter = out_pin("hair_scatter", "0.45");

    let sheen_color = out_pin("sheen_color", "vec3<f32>(0.95, 0.92, 1.0)");
    let sheen_roughness = out_pin("sheen_roughness", "0.3");
    let sheen_strength = out_pin("sheen_strength", "0.85");

    let clearcoat = out_pin("clearcoat", "1.0");
    let clearcoat_roughness = out_pin("clearcoat_roughness", "0.04");
    let ior = out_pin("ior", "1.5");

    let refr_ior = out_pin("refraction_ior", "1.333");
    let water_abs = out_pin("water_absorption", "vec3<f32>(0.48, 0.16, 0.07)");
    let caustic_str = out_pin("caustic_strength", "1.0");
    let wave_scale = out_pin("wave_scale", "3.0");
    let wave_speed = out_pin("wave_speed", "1.2");

    let decal_blend = out_pin("decal_blend", &opacity);
    let decal_normal_str = out_pin("decal_normal_strength", "0.5");

    let model_id: u32 = match v.output_shading {
        MaterialShadingModel::StandardPbr => 0,
        MaterialShadingModel::SubsurfaceSkin => 1,
        MaterialShadingModel::SubsurfaceFoliage => 2,
        MaterialShadingModel::MarschnerHair => 3,
        MaterialShadingModel::ClothSheen => 4,
        MaterialShadingModel::Clearcoat => 5,
        MaterialShadingModel::DeferredDecal => 6,
        MaterialShadingModel::Water => 7,
    };
    let double_sided_u: u32 = u32::from(
        graph.double_sided || v.output_shading == MaterialShadingModel::SubsurfaceFoliage,
    );
    let normal_pin_u: u32 = u32::from(has_normal_pin);
    let alpha_blend_u: u32 = u32::from(
        graph.alpha_blend || v.output_shading == MaterialShadingModel::Water,
    );
    let has_melanin_override: u32 = u32::from(get_in(v.output_id, "hair_melanin").is_some());

    format!(
        r#"// Auto-generated by AetherEngine MaterialGraph Compiler
struct FrameUniforms {{
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
}};

struct PointLightGpu {{
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
}};

struct PointLightBlock {{
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
}};

struct GraphParamsBlock {{
    params: array<vec4<f32>, 16>,
}};

struct EnvLightGpu {{
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
}};

struct EnvLightBlock {{
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
}};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var mat_tex0: texture_2d<f32>;
@group(1) @binding(1) var mat_tex1: texture_2d<f32>;
@group(1) @binding(2) var mat_tex2: texture_2d<f32>;
@group(1) @binding(3) var mat_tex3: texture_2d<f32>;
@group(1) @binding(4) var mat_sampler: sampler;
@group(1) @binding(5) var<uniform> graph_params: GraphParamsBlock;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

struct VsIn {{
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) i_model0: vec4<f32>,
    @location(3) i_model1: vec4<f32>,
    @location(4) i_model2: vec4<f32>,
    @location(5) i_model3: vec4<f32>,
    @location(6) albedo_metallic: vec4<f32>,
    @location(7) roughness_pad: vec4<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
}};

struct PriorIn {{
    @location(8) model0: vec4<f32>,
    @location(9) model1: vec4<f32>,
    @location(10) model2: vec4<f32>,
    @location(11) model3: vec4<f32>,
    @location(12) valid: f32,
}};

struct VsOut {{
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) albedo_metallic: vec4<f32>,
    @location(3) roughness: f32,
    @location(4) previous_clip: vec4<f32>,
    @location(5) @interpolate(flat) history_valid: f32,
    @location(6) @interpolate(flat) emission: vec3<f32>,
    @location(7) uv: vec2<f32>,
    @location(8) tangent: vec3<f32>,
    @location(9) @interpolate(flat) tangent_sign: f32,
}};

struct FsOut {{
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
}};

struct TemporalOut {{
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
}};

struct RestirFsOut {{
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) albedo_metallic: vec4<f32>,
}};

struct RestirTemporalOut {{
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
    @location(4) albedo_metallic: vec4<f32>,
}};

struct GraphEvalOut {{
    base_color: vec3<f32>,
    metallic: f32,
    roughness: f32,
    normal_ts: vec3<f32>,
    emissive: vec3<f32>,
    ao: f32,
    opacity: f32,
    alpha_cutoff: f32,
    sss_color: vec3<f32>,
    sss_radius: f32,
    sss_wrap: f32,
    hair_melanin: f32,
    hair_roughness: f32,
    hair_primary_shift: f32,
    hair_secondary_shift: f32,
    hair_scatter: f32,
    sheen_color: vec3<f32>,
    sheen_roughness: f32,
    sheen_strength: f32,
    clearcoat: f32,
    clearcoat_roughness: f32,
    ior: f32,
    refraction_ior: f32,
    water_absorption: vec3<f32>,
    caustic_strength: f32,
    wave_scale: f32,
    wave_speed: f32,
    decal_blend: f32,
    decal_normal_strength: f32,
}};

struct ShadeCoreOut {{
    color: vec4<f32>,
    aux: vec4<f32>,
    hdr: vec4<f32>,
    motion: vec2<f32>,
    albedo_metallic: vec4<f32>,
    discard_px: bool,
}};

const PI: f32 = 3.14159265359;
const SHADING_MODEL: u32 = {model_id}u;
const GRAPH_DOUBLE_SIDED: u32 = {double_sided_u}u;
const HAS_NORMAL_PIN: u32 = {normal_pin_u}u;
const GRAPH_ALPHA_BLEND: u32 = {alpha_blend_u}u;
const HAS_HAIR_MELANIN: u32 = {has_melanin_override}u;

fn build_vertex(in: VsIn) -> VsOut {{
    let model = mat4x4<f32>(in.i_model0, in.i_model1, in.i_model2, in.i_model3);
    let world = model * vec4<f32>(in.position, 1.0);
    var out: VsOut;
    out.clip = frame.view_proj * world;
    out.world_pos = world.xyz;
    let wn = (model * vec4<f32>(in.normal, 0.0)).xyz;
    out.normal = select(vec3<f32>(0.0, 1.0, 0.0), normalize(wn), dot(wn, wn) > 1.0e-10);
    out.albedo_metallic = in.albedo_metallic;
    out.uv = in.uv;
    out.tangent = (model * vec4<f32>(in.tangent.xyz, 0.0)).xyz;
    out.tangent_sign = in.tangent.w;
    if in.tangent.w != 0.0 {{
        let handedness = dot(cross(in.i_model0.xyz, in.i_model1.xyz), in.i_model2.xyz);
        out.tangent_sign *= sign(handedness);
    }}
    out.roughness = in.roughness_pad.x;
    out.emission = in.roughness_pad.yzw;
    out.previous_clip = vec4<f32>(0.0);
    out.history_valid = 0.0;
    return out;
}}

@vertex
fn vs_main(in: VsIn) -> VsOut {{
    return build_vertex(in);
}}

@vertex
fn vs_temporal(in: VsIn, prior: PriorIn) -> VsOut {{
    var out = build_vertex(in);
    let model = mat4x4<f32>(prior.model0, prior.model1, prior.model2, prior.model3);
    out.previous_clip = frame.previous_view_proj * model * vec4<f32>(in.position, 1.0);
    out.history_valid = prior.valid;
    return out;
}}

fn mat_hash21(p: vec2<f32>) -> f32 {{
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}}

fn mat_value_noise2d(p: vec2<f32>) -> f32 {{
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (vec2<f32>(3.0) - 2.0 * f);
    let a = mat_hash21(i);
    let b = mat_hash21(i + vec2<f32>(1.0, 0.0));
    let c = mat_hash21(i + vec2<f32>(0.0, 1.0));
    let d = mat_hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}}

fn mat_fbm_noise2d(p: vec2<f32>, octaves: u32) -> f32 {{
    var sum = 0.0;
    var amp = 0.5;
    var freq = 1.0;
    var norm = 0.0;
    for (var i = 0u; i < octaves; i += 1u) {{
        sum += amp * mat_value_noise2d(p * freq);
        norm += amp;
        freq *= 2.03;
        amp *= 0.5;
    }}
    return sum / max(norm, 1.0e-5);
}}

fn eval_graph(
    surf_uv: vec2<f32>,
    surf_world_pos: vec3<f32>,
    surf_geom_n: vec3<f32>,
    surf_tangent: vec3<f32>,
    surf_view_dir: vec3<f32>,
) -> GraphEvalOut {{
{exprs}
    var g: GraphEvalOut;
    g.base_color = {base_color};
    g.metallic = clamp({metallic}, 0.0, 1.0);
    g.roughness = clamp({roughness}, 0.04, 1.0);
    g.normal_ts = {normal_ts};
    g.emissive = max({emissive}, vec3<f32>(0.0));
    g.ao = clamp({ao}, 0.0, 1.0);
    g.opacity = clamp({opacity}, 0.0, 1.0);
    g.alpha_cutoff = clamp({alpha_cutoff}, 0.0, 1.0);
    g.sss_color = max({sss_color}, vec3<f32>(0.0));
    g.sss_radius = clamp({sss_radius}, 0.0, 2.0);
    g.sss_wrap = clamp({sss_wrap}, 0.05, 0.95);
    g.hair_melanin = clamp({hair_melanin}, 0.0, 1.0);
    g.hair_roughness = clamp({hair_roughness}, 0.04, 1.0);
    g.hair_primary_shift = {hair_primary_shift};
    g.hair_secondary_shift = {hair_secondary_shift};
    g.hair_scatter = clamp({hair_scatter}, 0.0, 1.0);
    g.sheen_color = max({sheen_color}, vec3<f32>(0.0));
    g.sheen_roughness = clamp({sheen_roughness}, 0.04, 1.0);
    g.sheen_strength = clamp({sheen_strength}, 0.0, 2.0);
    g.clearcoat = clamp({clearcoat}, 0.0, 1.0);
    g.clearcoat_roughness = clamp({clearcoat_roughness}, 0.02, 1.0);
    g.ior = max({ior}, 1.01);
    g.refraction_ior = max({refr_ior}, 1.01);
    g.water_absorption = max({water_abs}, vec3<f32>(0.01));
    g.caustic_strength = max({caustic_str}, 0.0);
    g.wave_scale = max({wave_scale}, 0.05);
    g.wave_speed = {wave_speed};
    g.decal_blend = clamp({decal_blend}, 0.0, 1.0);
    g.decal_normal_strength = clamp({decal_normal_str}, 0.0, 1.0);
    return g;
}}

fn D_GGX(NoH: f32, roughness: f32) -> f32 {{
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1.0e-7);
}}

fn V_SmithGGXCorrelated(NoV: f32, NoL: f32, roughness: f32) -> f32 {{
    let a = roughness * roughness;
    let a2 = a * a;
    let ggx_v = NoL * sqrt(NoV * NoV * (1.0 - a2) + a2);
    let ggx_l = NoV * sqrt(NoL * NoL * (1.0 - a2) + a2);
    return 0.5 / max(ggx_v + ggx_l, 1.0e-7);
}}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {{
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
}}

fn hair_gaussian(x: f32, mu: f32, sigma: f32) -> f32 {{
    let s = max(sigma, 0.015);
    let d = (x - mu) / s;
    return exp(-0.5 * d * d) / (s * 2.5066283);
}}

fn eval_marschner_hair(
    t_strand: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    roughness: f32,
    alpha_r: f32,
    shift_sec: f32,
    scatter: f32,
    melanin: f32,
) -> vec3<f32> {{
    let t = normalize(t_strand);
    let sin_ti = clamp(dot(t, l), -0.999, 0.999);
    let sin_tr = clamp(dot(t, v), -0.999, 0.999);
    let theta_i = asin(sin_ti);
    let theta_r = asin(sin_tr);
    let theta_h = 0.5 * (theta_i + theta_r);
    let theta_d = 0.5 * (theta_r - theta_i);
    let cos_td = max(cos(theta_d), 0.15);
    let cos2_td = cos_td * cos_td;

    let alpha_tt = -0.5 * alpha_r;
    let alpha_trt = -1.5 * alpha_r + shift_sec * 0.25;
    let beta_r = clamp(roughness * roughness + 0.04, 0.03, 0.65);
    let beta_tt = 0.5 * beta_r;
    let beta_trt = 2.0 * beta_r;

    let m_r = hair_gaussian(theta_h, alpha_r, beta_r);
    let m_tt = hair_gaussian(theta_h, alpha_tt, beta_tt);
    let m_trt = hair_gaussian(theta_h, alpha_trt, beta_trt);

    let l_proj = l - t * sin_ti;
    let v_proj = v - t * sin_tr;
    let l_len = length(l_proj);
    let v_len = length(v_proj);
    var cos_phi = 1.0;
    if l_len > 1.0e-5 && v_len > 1.0e-5 {{
        cos_phi = clamp(dot(l_proj / l_len, v_proj / v_len), -1.0, 1.0);
    }}
    let phi = acos(cos_phi);

    let f_cos = clamp(cos_td * sqrt(0.5 + 0.5 * cos_phi), 0.0, 1.0);
    let f_om = 1.0 - f_cos;
    let f_hair = 0.0465 + (1.0 - 0.0465) * (f_om * f_om * f_om * f_om * f_om);

    let n_r = 0.25 * sqrt(0.5 + 0.5 * cos_phi) * f_hair;
    let n_tt = hair_gaussian(phi, PI, 0.35) * (1.0 - f_hair) * (1.0 - f_hair);
    let caustic = 0.65 * exp(-0.5 * pow((phi - 2.35) / 0.28, 2.0));
    let n_trt = (0.17 + caustic) * (1.0 - f_hair) * (1.0 - f_hair) * f_hair;

    let melanin_rgb = exp(-melanin * vec3<f32>(0.419, 0.697, 1.37) * 2.2);
    let base_hair = select(albedo, albedo * melanin_rgb, HAS_HAIR_MELANIN != 0u);
    let sigma_a = -log(clamp(base_hair, vec3<f32>(0.015), vec3<f32>(0.99)));
    let a_tt = exp(-sigma_a * 0.9);
    let a_trt = exp(-sigma_a * 1.8);

    let lobes = (vec3<f32>(m_r * n_r) + a_tt * (m_tt * n_tt) + a_trt * (m_trt * n_trt)) / cos2_td;
    let scatter_diff = base_hair * (clamp((dot(n, l) + 0.55) / 1.55, 0.0, 1.0) / PI) * (0.35 + 0.65 * scatter);
    return scatter_diff + lobes * (0.65 + 0.75 * scatter);
}}

fn eval_sss_contrib(
    n: vec3<f32>,
    v: vec3<f32>,
    l: vec3<f32>,
    albedo: vec3<f32>,
    sss_color: vec3<f32>,
    radius: f32,
    wrap: f32,
    foliage: bool,
) -> vec3<f32> {{
    let w = clamp(wrap, 0.05, 0.95);
    let ndl_wrap = clamp((dot(n, l) + w) / ((1.0 + w) * (1.0 + w)), 0.0, 1.0);
    let burley_near = exp(-3.6 * (1.0 - ndl_wrap)) * 0.35;
    let burley_far = ndl_wrap * 0.65;
    let scatter_tint = mix(sss_color, sss_color * vec3<f32>(1.0, 0.55, 0.35), 0.3 * radius);
    let scatter_wrap = scatter_tint * albedo * ((burley_near + burley_far) * 0.55 / PI);
    let h_back = normalize(l + n * (0.35 + 0.45 * w));
    let v_dot_back = pow(clamp(dot(v, -h_back), 0.0, 1.0), 3.0);
    let thin_boost = select(1.0, 1.45, foliage);
    let back_trans = sss_color * (v_dot_back * (0.65 + 0.35 * radius) * thin_boost);
    return (scatter_wrap + back_trans) * clamp(radius, 0.1, 1.2);
}}

fn eval_charlie_sheen(
    NoV: f32,
    NoL: f32,
    NoH: f32,
    sheen_color: vec3<f32>,
    sheen_roughness: f32,
    sheen_strength: f32,
) -> vec3<f32> {{
    let r = clamp(sheen_roughness, 0.04, 1.0);
    let inv_r = 1.0 / r;
    let cos2h = NoH * NoH;
    let sin2h = max(1.0 - cos2h, 0.0078125);
    let d_charlie = (2.0 + inv_r) * pow(sin2h, inv_r * 0.5) / (2.0 * PI);
    let v_charlie = 1.0 / (4.0 * (NoL + NoV - NoL * NoV) + 1.0e-4);
    return sheen_color * (sheen_strength * d_charlie * v_charlie);
}}

fn water_wave_height(xz: vec2<f32>, t: f32) -> f32 {{
    let w1 = sin(xz.x * 1.9 + t * 1.7 + cos(xz.y * 1.4 - t * 1.2)) * 0.5;
    let w2 = sin(xz.y * 3.1 - t * 2.3 + sin(xz.x * 2.7 + t * 1.6)) * 0.3;
    let w3 = cos((xz.x + xz.y) * 5.2 + t * 3.1) * 0.15;
    return w1 + w2 + w3;
}}

fn water_caustics_rgb(xz: vec2<f32>, t: f32) -> vec3<f32> {{
    let c_r = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 + vec2<f32>(0.06, 0.0), t * 1.15), 0.0, 1.0), 5.0);
    let c_g = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45, t * 1.15), 0.0, 1.0), 5.0);
    let c_b = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 - vec2<f32>(0.06, 0.04), t * 1.15), 0.0, 1.0), 5.0);
    return vec3<f32>(c_r, c_g, c_b) * 1.35;
}}

fn panorama_direction(dir: vec3<f32>) -> vec3<f32> {{
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {{
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {{
        let a = 2.51;
        let b = 0.03;
        let d = 2.43;
        let e = 0.59;
        let f = 0.14;
        return clamp((c * (a * c + b)) / (c * (d * c + e) + f), vec3<f32>(0.0), vec3<f32>(1.0));
    }}
    return c / (c + vec3<f32>(1.0));
}}

fn env_radiance(n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32, f0_dielectric: f32) -> vec3<f32> {{
    let NoV = clamp(dot(n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(roughness, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let kd = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - FssEss, vec3<f32>(0.0));
    if frame.environment.w != 0.0 {{
        let irradiance = textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb;
        let refl_dir = reflect(-v, n);
        let env_spec = textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(refl_dir), roughness * frame.environment.z).rgb;
        return (kd * irradiance + FssEss * env_spec) * frame.ibl_sky.w;
    }}
    let up = frame.ibl_sky.xyz;
    let down = frame.ibl_ground.xyz;
    let hemi = mix(down, up, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let spec_env = mix(down, up, r.y * 0.5 + 0.5) * (1.0 - roughness * 0.85) * mix(0.35, 1.0, metallic);
    return (kd * hemi + FssEss * spec_env) * frame.ibl_sky.w;
}}

fn shade_brdf_core(
    world_pos: vec3<f32>,
    geometric_in: vec3<f32>,
    tangent_in: vec3<f32>,
    tangent_sign: f32,
    uv: vec2<f32>,
    front_facing: bool,
) -> ShadeCoreOut {{
    var geometric = select(vec3<f32>(0.0, 1.0, 0.0), normalize(geometric_in), dot(geometric_in, geometric_in) > 1.0e-10);
    if !front_facing && GRAPH_DOUBLE_SIDED != 0u {{
        geometric = -geometric;
    }}
    let v = normalize(frame.camera_pos.xyz - world_pos);
    var strand_tangent = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(geometric.x) > 0.9));
    if dot(tangent_in, tangent_in) > 1.0e-10 {{
        let t_orth = tangent_in - geometric * dot(tangent_in, geometric);
        if dot(t_orth, t_orth) > 1.0e-10 {{
            strand_tangent = normalize(t_orth);
        }}
    }}

    let g = eval_graph(uv, world_pos, geometric, strand_tangent, v);
    var out: ShadeCoreOut;
    out.discard_px = g.alpha_cutoff > 0.0 && g.opacity < g.alpha_cutoff;

    var n = geometric;
    if HAS_NORMAL_PIN != 0u {{
        let sign_v = select(1.0, tangent_sign, tangent_sign != 0.0);
        let bitangent = cross(geometric, strand_tangent) * sign_v;
        let mapped = strand_tangent * g.normal_ts.x + bitangent * g.normal_ts.y + geometric * g.normal_ts.z;
        if dot(mapped, mapped) > 1.0e-10 {{
            n = normalize(mapped);
        }}
    }}

    var albedo = max(g.base_color, vec3<f32>(0.0));
    var metallic = g.metallic;
    var roughness = g.roughness;
    var water_caustic = vec3<f32>(0.0);
    if SHADING_MODEL == 7u {{
        let wt = frame.weather_params.x * g.wave_speed;
        let pxz = world_pos.xz * g.wave_scale;
        let eps = 0.06;
        let h0 = water_wave_height(pxz, wt);
        let hx = water_wave_height(pxz + vec2<f32>(eps, 0.0), wt);
        let hz = water_wave_height(pxz + vec2<f32>(0.0, eps), wt);
        let ripple_n = normalize(vec3<f32>((h0 - hx) * 0.45, 1.0, (h0 - hz) * 0.45));
        n = normalize(mix(n, ripple_n, 0.85));
        water_caustic = water_caustics_rgb(pxz, wt) * g.caustic_strength;
        roughness = min(roughness, 0.05);
    }}

    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 1.0e-4);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);

    let active_ior = select(g.ior, g.refraction_ior, SHADING_MODEL == 7u);
    let r0 = (active_ior - 1.0) / (active_ior + 1.0);
    let f0_dielectric = clamp(r0 * r0, 0.005, 0.5);
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);

    let is_sss = SHADING_MODEL == 1u || SHADING_MODEL == 2u;
    let is_foliage = SHADING_MODEL == 2u;
    let is_hair = SHADING_MODEL == 3u;
    let is_sheen = SHADING_MODEL == 4u;
    let is_clearcoat = SHADING_MODEL == 5u;

    let sheen_diff_scale = select(
        1.0,
        max(
            1.0 - max(g.sheen_color.r, max(g.sheen_color.g, g.sheen_color.b)) * clamp(g.sheen_strength, 0.0, 1.0) * 0.25,
            0.65,
        ),
        is_sheen,
    );
    let sss_diff_scale = select(1.0, 1.0 - clamp(g.sss_radius * 0.35, 0.0, 0.5), is_sss);

    if SHADING_MODEL == 7u {{
        let beer = exp(-g.water_absorption * (0.65 / max(NoV, 0.2)));
        albedo = albedo * beer + water_caustic * beer * 0.35;
    }}

    let radiance = frame.light_color.xyz * frame.light_dir.w;
    var direct = vec3<f32>(0.0);
    if frame.light_dir.w != 0.0 {{
        if NoL > 0.0 || is_hair {{
            let D = D_GGX(NoH, roughness);
            let V = V_SmithGGXCorrelated(NoV, NoL, roughness);
            let F = F_Schlick(VoH, f0);
            let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic) * sheen_diff_scale * sss_diff_scale;
            var brdf = (kd * albedo / PI + D * V * F) * NoL;
            if is_hair {{
                brdf = eval_marschner_hair(
                    strand_tangent,
                    n,
                    v,
                    l,
                    albedo,
                    g.hair_roughness,
                    g.hair_primary_shift,
                    g.hair_secondary_shift,
                    g.hair_scatter,
                    g.hair_melanin,
                ) * max(NoL, 0.25);
            }} else if is_sheen && NoL > 0.0 {{
                brdf += eval_charlie_sheen(NoV, NoL, NoH, g.sheen_color, g.sheen_roughness, g.sheen_strength) * NoL;
            }} else if is_clearcoat && g.clearcoat > 0.001 && NoL > 0.0 {{
                let D_c = D_GGX(NoH, g.clearcoat_roughness);
                let V_c = V_SmithGGXCorrelated(NoV, NoL, g.clearcoat_roughness);
                let F_c = F_Schlick(VoH, vec3<f32>(f0_dielectric)).x * g.clearcoat;
                brdf = brdf * (1.0 - F_c) + vec3<f32>(D_c * V_c * F_c * NoL);
            }}
            direct += brdf * radiance;
        }}
        if is_sss {{
            direct += eval_sss_contrib(n, v, l, albedo, g.sss_color, g.sss_radius, g.sss_wrap, is_foliage) * radiance;
        }}
        if SHADING_MODEL == 7u && NoL > 0.0 {{
            direct += water_caustic * radiance * (NoL * 0.28);
        }}
    }}

    let light_count = min(point_lights.count_flags.x, 128u);
    for (var li = 0u; li < light_count; li += 1u) {{
        let pl = point_lights.lights[li];
        let to_light = pl.position_radius.xyz - world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {{
            continue;
        }}
        let dist = sqrt(dist_sq);
        let l_p = to_light / dist;
        let NoL_p = max(dot(n, l_p), 0.0);
        if NoL_p <= 0.0 && !is_sss && !is_hair {{
            continue;
        }}
        var cone_atten = 1.0;
        let outer_cos = pl.direction_cone.w;
        if outer_cos > -0.999 {{
            let cos_theta = dot(-l_p, normalize(pl.direction_cone.xyz));
            if cos_theta <= outer_cos {{
                continue;
            }}
            cone_atten = smoothstep(outer_cos, min(outer_cos + 0.12, 0.999), cos_theta);
        }}
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        let atten = (window * window) / max(dist_sq, 0.001) * cone_atten;
        let rad_p = pl.color_intensity.rgb * pl.color_intensity.w * atten;
        if NoL_p > 0.0 || is_hair {{
            let h_p = normalize(v + l_p);
            let NoH_p = max(dot(n, h_p), 0.0);
            let VoH_p = max(dot(v, h_p), 0.0);
            let D_p = D_GGX(NoH_p, roughness);
            let V_p = V_SmithGGXCorrelated(NoV, NoL_p, roughness);
            let F_p = F_Schlick(VoH_p, f0);
            let kd_p = (vec3<f32>(1.0) - F_p) * (1.0 - metallic) * sheen_diff_scale * sss_diff_scale;
            var pt_brdf = (kd_p * albedo / PI + D_p * V_p * F_p) * NoL_p;
            if is_hair {{
                pt_brdf = eval_marschner_hair(
                    strand_tangent,
                    n,
                    v,
                    l_p,
                    albedo,
                    g.hair_roughness,
                    g.hair_primary_shift,
                    g.hair_secondary_shift,
                    g.hair_scatter,
                    g.hair_melanin,
                ) * max(NoL_p, 0.25);
            }} else if is_sheen && NoL_p > 0.0 {{
                pt_brdf += eval_charlie_sheen(NoV, NoL_p, NoH_p, g.sheen_color, g.sheen_roughness, g.sheen_strength) * NoL_p;
            }} else if is_clearcoat && g.clearcoat > 0.001 && NoL_p > 0.0 {{
                let D_cp = D_GGX(NoH_p, g.clearcoat_roughness);
                let V_cp = V_SmithGGXCorrelated(NoV, NoL_p, g.clearcoat_roughness);
                let F_cp = F_Schlick(VoH_p, vec3<f32>(f0_dielectric)).x * g.clearcoat;
                pt_brdf = pt_brdf * (1.0 - F_cp) + vec3<f32>(D_cp * V_cp * F_cp * NoL_p);
            }}
            direct += pt_brdf * rad_p;
        }}
        if is_sss {{
            direct += eval_sss_contrib(n, v, l_p, albedo, g.sss_color, g.sss_radius, g.sss_wrap, is_foliage) * rad_p;
        }}
    }}

    var ibl = env_radiance(n, v, albedo, metallic, roughness, f0_dielectric) * g.ao;
    if is_sss {{
        let hemi = mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, n.y * 0.5 + 0.5);
        ibl += g.sss_color * albedo * hemi * (0.22 * g.sss_radius * frame.ibl_sky.w);
    }}
    if is_hair {{
        let hemi_dir = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.5));
        let hair_ibl = eval_marschner_hair(
            strand_tangent,
            n,
            v,
            hemi_dir,
            albedo,
            g.hair_roughness,
            g.hair_primary_shift,
            g.hair_secondary_shift,
            g.hair_scatter,
            g.hair_melanin,
        );
        ibl = mix(ibl, hair_ibl * frame.ibl_sky.xyz * frame.ibl_sky.w, 0.65);
    }}
    if is_sheen {{
        let graz = pow(clamp(1.0 - NoV, 0.0, 1.0), 3.0) * g.sheen_strength;
        let charlie_ibl = eval_charlie_sheen(NoV, max(NoV, 0.2), sqrt(max(0.5 * (1.0 + NoV), 0.01)), g.sheen_color, g.sheen_roughness, g.sheen_strength);
        ibl += (g.sheen_color * (graz * 0.32) + charlie_ibl * 0.14) * frame.ibl_sky.w;
    }}
    if is_clearcoat && g.clearcoat > 0.001 {{
        let coat_f = F_Schlick(NoV, vec3<f32>(f0_dielectric)).x * g.clearcoat;
        let r_coat = reflect(-v, n);
        let coat_env = select(
            mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, r_coat.y * 0.5 + 0.5),
            textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(r_coat), g.clearcoat_roughness * frame.environment.z).rgb,
            frame.environment.w != 0.0,
        );
        ibl = ibl * (1.0 - coat_f * 0.5) + coat_env * (coat_f * frame.ibl_sky.w);
    }}

    let hdr_rgb = direct + ibl + g.emissive;
    let out_alpha = select(1.0, g.opacity, GRAPH_ALPHA_BLEND != 0u);
    let mapped = tone_map(hdr_rgb, frame.ibl_ground.w);

    out.color = vec4<f32>(mapped, out_alpha);
    out.aux = vec4<f32>(n * 0.5 + 0.5, roughness);
    out.hdr = vec4<f32>(hdr_rgb, out_alpha);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(albedo, vec3<f32>(0.0), vec3<f32>(1.0)), clamp(metallic, 0.0, 1.0));
    return out;
}}

fn finish_temporal(in: VsOut, shaded: ShadeCoreOut) -> ShadeCoreOut {{
    var out = shaded;
    if in.history_valid > 0.5 && in.previous_clip.w > 1.0e-4 {{
        let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
        let previous_px = (previous_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let current_px = in.clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(previous_px - current_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(in.previous_clip.w, 0.0, 65504.0);
    }} else {{
        out.hdr.a = 0.0;
    }}
    return out;
}}

@fragment
fn fs_main(in: VsOut, @builtin(front_facing) front_facing: bool) -> FsOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    return FsOut(s.color, s.aux);
}}

@fragment
fn fs_temporal(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    let t = finish_temporal(in, s);
    return TemporalOut(t.color, t.aux, t.hdr, t.motion);
}}

@fragment
fn fs_temporal_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> TemporalOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    return TemporalOut(s.color, s.aux, s.hdr, s.motion);
}}

@fragment
fn fs_main_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirFsOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    return RestirFsOut(s.color, s.aux, s.albedo_metallic);
}}

@fragment
fn fs_temporal_restir(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    let t = finish_temporal(in, s);
    return RestirTemporalOut(t.color, t.aux, t.hdr, t.motion, t.albedo_metallic);
}}

@fragment
fn fs_temporal_restir_blend(in: VsOut, @builtin(front_facing) front_facing: bool) -> RestirTemporalOut {{
    let s = shade_brdf_core(in.world_pos, in.normal, in.tangent, in.tangent_sign, in.uv, front_facing);
    if s.discard_px {{
        discard;
    }}
    return RestirTemporalOut(s.color, s.aux, s.hdr, s.motion, s.albedo_metallic);
}}
"#
    )
}

fn build_hlsl_binding_options(module: &naga::Module) -> naga::back::hlsl::Options {
    use naga::back::hlsl::{BindTarget, BindingMap, Options, SamplerIndexBufferBindingMap, SamplerIndexBufferKey, ShaderModel};
    use naga::{AddressSpace, StorageAccess, TypeInner};

    let mut binding_map = BindingMap::default();
    let mut sampler_buf_map = SamplerIndexBufferBindingMap::default();

    let mut cbv_reg: BTreeMap<u32, u32> = BTreeMap::new();
    let mut srv_reg: BTreeMap<u32, u32> = BTreeMap::new();
    let mut uav_reg: BTreeMap<u32, u32> = BTreeMap::new();
    let mut sampler_idx: BTreeMap<u32, u32> = BTreeMap::new();

    // Sort deterministically by (group, binding)
    let mut globals: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, gv)| gv.binding.map(|rb| (rb, gv)))
        .collect();
    globals.sort_by_key(|(rb, _)| (rb.group, rb.binding));

    for (rb, gv) in globals {
        let g = rb.group;
        let ty_inner = &module.types[gv.ty].inner;
        let (is_sampler, array_len) = match ty_inner {
            TypeInner::Sampler { .. } => (true, None),
            TypeInner::BindingArray { base, size } => {
                let is_samp = matches!(module.types[*base].inner, TypeInner::Sampler { .. });
                let count = match size {
                    naga::ArraySize::Constant(n) => Some(n.get()),
                    _ => Some(1024),
                };
                (is_samp, count)
            }
            _ => (false, None),
        };

        if is_sampler {
            let slot = sampler_idx.entry(g).or_insert(0);
            let reg = *slot;
            *slot += array_len.unwrap_or(1);
            binding_map.insert(
                rb,
                BindTarget {
                    space: g as u8,
                    register: reg,
                    binding_array_size: array_len,
                    dynamic_storage_buffer_offsets_index: None,
                    restrict_indexing: false,
                },
            );
            continue;
        }

        let target = match gv.space {
            AddressSpace::Uniform => {
                let slot = cbv_reg.entry(g).or_insert(0);
                let reg = *slot;
                *slot += array_len.unwrap_or(1);
                BindTarget {
                    space: g as u8,
                    register: reg,
                    binding_array_size: array_len,
                    dynamic_storage_buffer_offsets_index: None,
                    restrict_indexing: false,
                }
            }
            AddressSpace::Storage { access } if access.contains(StorageAccess::STORE) => {
                let slot = uav_reg.entry(g).or_insert(0);
                let reg = *slot;
                *slot += array_len.unwrap_or(1);
                BindTarget {
                    space: g as u8,
                    register: reg,
                    binding_array_size: array_len,
                    dynamic_storage_buffer_offsets_index: None,
                    restrict_indexing: false,
                }
            }
            _ => {
                let slot = srv_reg.entry(g).or_insert(0);
                let reg = *slot;
                *slot += array_len.unwrap_or(1);
                BindTarget {
                    space: g as u8,
                    register: reg,
                    binding_array_size: array_len,
                    dynamic_storage_buffer_offsets_index: None,
                    restrict_indexing: false,
                }
            }
        };
        binding_map.insert(rb, target);
    }

    for (g, _) in sampler_idx {
        let slot = srv_reg.entry(g).or_insert(0);
        let reg = *slot;
        *slot += 1;
        sampler_buf_map.insert(
            SamplerIndexBufferKey { group: g },
            BindTarget {
                space: g as u8,
                register: reg,
                binding_array_size: None,
                dynamic_storage_buffer_offsets_index: None,
                restrict_indexing: false,
            },
        );
    }

    Options {
        shader_model: ShaderModel::V6_0,
        binding_map,
        sampler_buffer_binding_map: sampler_buf_map,
        fake_missing_bindings: false,
        immediates_target: None,
        ..Options::default()
    }
}

/// Discover Windows SDK / Vulkan SDK `dxc.exe` for HLSL SM 6.0+ -> DXIL compilation.
pub fn find_windows_dxc_exe() -> Option<PathBuf> {
    if let Some(env_path) = std::env::var_os("AETHER_DXC_EXE") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(dxc_path) = std::env::var_os("DXC_PATH") {
        let p = PathBuf::from(dxc_path);
        if p.is_file() {
            return Some(p);
        }
        let joined = p.join("dxc.exe");
        if joined.is_file() {
            return Some(joined);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("dxc.exe");
            if local.is_file() {
                return Some(local);
            }
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(if cfg!(windows) { "dxc.exe" } else { "dxc" });
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(vk) = std::env::var_os("VULKAN_SDK") {
        let vk_dir = PathBuf::from(vk);
        for sub in ["Bin", "bin"] {
            let candidate = vk_dir.join(sub).join("dxc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    #[cfg(windows)]
    {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            "x64"
        };
        let kits_bin = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
        if let Ok(entries) = std::fs::read_dir(&kits_bin) {
            let mut versions: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect();
            versions.sort();
            for ver_dir in versions.into_iter().rev() {
                let exe = ver_dir.join(arch).join("dxc.exe");
                if exe.is_file() {
                    return Some(exe);
                }
            }
        }
    }
    None
}

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn dxc_scratch_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let p = PathBuf::from(dir).join("aether_dxc_scratch");
        if std::fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    std::env::temp_dir()
}

pub fn compile_hlsl_to_dxil(
    hlsl: &str,
    entry_point: &str,
    profile: &str,
) -> Result<Vec<u8>, MaterialCompileError> {
    let dxc = find_windows_dxc_exe().ok_or_else(|| {
        MaterialCompileError::DxcNotFound(
            "dxc.exe not found in AETHER_DXC_EXE, DXC_PATH, PATH, VULKAN_SDK, or Windows Kits 10"
                .into(),
        )
    })?;
    let seq = DXC_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = dxc_scratch_dir();
    let hlsl_path = dir.join(format!("aether_mat_{pid}_{seq}.hlsl"));
    let dxil_path = dir.join(format!("aether_mat_{pid}_{seq}.dxil"));
    let _hlsl_guard = TempFileGuard(hlsl_path.clone());
    let _dxil_guard = TempFileGuard(dxil_path.clone());

    std::fs::write(&hlsl_path, hlsl.as_bytes())
        .map_err(|e| MaterialCompileError::DxilCompileError(format!("write HLSL failed: {e}")))?;

    let output = Command::new(&dxc)
        .arg("-E")
        .arg(entry_point)
        .arg("-T")
        .arg(profile)
        .arg("-HV")
        .arg("2018")
        .arg("-no-warnings")
        .arg("-Fo")
        .arg(&dxil_path)
        .arg(&hlsl_path)
        .output()
        .map_err(|e| MaterialCompileError::DxilCompileError(format!("spawn dxc failed: {e}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(MaterialCompileError::DxilCompileError(format!(
            "dxc exited with {}: {stderr} {stdout}",
            output.status
        )));
    }

    let bytes = std::fs::read(&dxil_path)
        .map_err(|e| MaterialCompileError::DxilCompileError(format!("read DXIL failed: {e}")))?;
    if bytes.len() < 8 || &bytes[0..4] != DXBC_MAGIC {
        return Err(MaterialCompileError::DxilCompileError(
            "DXC output missing DXBC container header".into(),
        ));
    }
    Ok(bytes)
}

/// Compile a `MaterialGraph` to WGSL (always validated with `naga`) and any requested binary/text targets.
pub fn compile_material_graph(
    graph: &MaterialGraph,
    targets: &[MaterialCompileTarget],
) -> Result<CompiledMaterial, MaterialCompileError> {
    let validated = validate_graph(graph)?;
    let wgsl = emit_wgsl(&validated, graph);

    let module = naga::front::wgsl::parse_str(&wgsl)
        .map_err(|e| MaterialCompileError::WgslParseError(e.emit_to_string(&wgsl)))?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::default(),
    );
    let info = validator
        .validate(&module)
        .map_err(|e| MaterialCompileError::NagaValidationError(e.emit_to_string(&wgsl)))?;

    let want_spirv = targets.contains(&MaterialCompileTarget::SpirV);
    let want_hlsl = targets.contains(&MaterialCompileTarget::Hlsl);
    let want_dxil = targets.contains(&MaterialCompileTarget::Dxil);

    let spirv = if want_spirv {
        let spv_opts = naga::back::spv::Options::default();
        let words = naga::back::spv::write_vec(&module, &info, &spv_opts, None)
            .map_err(|e| MaterialCompileError::SpirvEmitError(e.to_string()))?;
        if words.first().copied() != Some(SPIRV_MAGIC) {
            return Err(MaterialCompileError::SpirvEmitError(
                "emitted SPIR-V missing 0x07230203 magic word".into(),
            ));
        }
        Some(words)
    } else {
        None
    };

    let hlsl_opts = (want_hlsl || want_dxil).then(|| build_hlsl_binding_options(&module));

    let hlsl = if want_hlsl {
        let opts = hlsl_opts.as_ref().expect("hlsl options");
        let pipe_opts = naga::back::hlsl::PipelineOptions {
            entry_point: Some((naga::ShaderStage::Fragment, "fs_main".to_string())),
        };
        let mut out = String::new();
        let mut writer = naga::back::hlsl::Writer::new(&mut out, opts, &pipe_opts);
        writer
            .write(&module, &info, None)
            .map_err(|e| MaterialCompileError::HlslEmitError(e.to_string()))?;
        Some(out)
    } else {
        None
    };

    let dxil = if want_dxil {
        let hlsl_src = if let Some(existing) = &hlsl {
            existing.clone()
        } else {
            let opts = hlsl_opts.as_ref().expect("hlsl options");
            let pipe_opts = naga::back::hlsl::PipelineOptions {
                entry_point: Some((naga::ShaderStage::Fragment, "fs_main".to_string())),
            };
            let mut out = String::new();
            let mut writer = naga::back::hlsl::Writer::new(&mut out, opts, &pipe_opts);
            writer
                .write(&module, &info, None)
                .map_err(|e| MaterialCompileError::HlslEmitError(e.to_string()))?;
            out
        };
        Some(compile_hlsl_to_dxil(&hlsl_src, "fs_main", "ps_6_0")?)
    } else {
        None
    };

    Ok(CompiledMaterial {
        name: graph.name.clone(),
        shading_model: validated.output_shading,
        wgsl,
        spirv,
        hlsl,
        dxil,
        param_layout: validated.param_layout,
        texture_slots: validated.texture_slots,
        double_sided: graph.double_sided
            || validated.output_shading == MaterialShadingModel::SubsurfaceFoliage,
        alpha_blend: graph.alpha_blend || validated.output_shading == MaterialShadingModel::Water,
    })
}

// ============================================================================
// GPU Runtime: MaterialGraph Pipelines, DeferredDecalPass, WaterVolumePass
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GraphParamsGpu {
    params: [[f32; 4]; MAX_GRAPH_PARAMS],
}

pub(crate) struct MaterialGraphRuntime {
    pub compiled: CompiledMaterial,
    pub param_values: [[f32; 4]; MAX_GRAPH_PARAMS],
    pub param_indices: HashMap<String, (usize, MaterialPinType)>,
    pub gpu: Option<MaterialGraphGpu>,
}

pub(crate) struct MaterialGraphGpu {
    pub params_buf: wgpu::Buffer,
    pub tex_views: [wgpu::TextureView; MAX_GRAPH_TEXTURES],
    pub bind_group: wgpu::BindGroup,
    pub pipeline: wgpu::RenderPipeline,
    pub pipeline_double_sided: wgpu::RenderPipeline,
    pub pipeline_blend: wgpu::RenderPipeline,
    pub pipeline_temporal: Option<wgpu::RenderPipeline>,
    pub pipeline_temporal_ds: Option<wgpu::RenderPipeline>,
    pub pipeline_temporal_blend: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt_ds: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt_blend: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt_temporal: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt_temporal_ds: Option<wgpu::RenderPipeline>,
    pub pipeline_mrt_temporal_blend: Option<wgpu::RenderPipeline>,
    pub water_pipeline: Option<wgpu::RenderPipeline>,
    pub water_pipeline_temporal: Option<wgpu::RenderPipeline>,
    pub decal_pipeline: Option<wgpu::RenderPipeline>,
    pub decal_pipeline_temporal: Option<wgpu::RenderPipeline>,
    pub decal_pipeline_mrt: Option<wgpu::RenderPipeline>,
    pub decal_pipeline_mrt_temporal: Option<wgpu::RenderPipeline>,
}

pub(crate) struct MaterialGraphDeviceCtx<'a> {
    pub device: &'a wgpu::Device,
    pub frame_bgl: &'a wgpu::BindGroupLayout,
    pub env_gpu: &'a EnvironmentGpu,
    pub white_view: &'a wgpu::TextureView,
    pub decal_bgl: Option<&'a wgpu::BindGroupLayout>,
    pub water_bgl: Option<&'a wgpu::BindGroupLayout>,
}

pub(crate) struct MaterialGraphRegistry {
    next_id: u32,
    pub entries: HashMap<MaterialGraphHandle, MaterialGraphRuntime>,
    pub bgl: Option<wgpu::BindGroupLayout>,
    pub default_bg: Option<wgpu::BindGroup>,
    pub default_white_view: Option<wgpu::TextureView>,
    pub sampler: Option<wgpu::Sampler>,
}

impl Default for MaterialGraphRegistry {
    fn default() -> Self {
        Self {
            next_id: 1,
            entries: HashMap::new(),
            bgl: None,
            default_bg: None,
            default_white_view: None,
            sampler: None,
        }
    }
}

impl MaterialGraphRegistry {
    pub fn ensure_layout(
        &mut self,
        device: &wgpu::Device,
        white_view: &wgpu::TextureView,
    ) {
        if self.bgl.is_some() {
            return;
        }
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-mat-graph-bgl"),
            entries: &[
                tex_entry(0),
                tex_entry(1),
                tex_entry(2),
                tex_entry(3),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-mat-graph-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let default_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-mat-graph-default-params"),
            contents: bytes_of(&GraphParamsGpu::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let default_bg = create_graph_bind_group(
            device,
            &bgl,
            &sampler,
            [white_view, white_view, white_view, white_view],
            &default_buf,
        );
        self.bgl = Some(bgl);
        self.default_bg = Some(default_bg);
        self.default_white_view = Some(white_view.clone());
        self.sampler = Some(sampler);
    }

    pub fn register(
        &mut self,
        compiled: CompiledMaterial,
        device_ctx: Option<MaterialGraphDeviceCtx<'_>>,
    ) -> Result<MaterialGraphHandle, RenderError> {
        let mut param_values = [[0.0f32; 4]; MAX_GRAPH_PARAMS];
        let mut param_indices = HashMap::new();
        for (idx, (name, param)) in compiled.param_layout.iter().enumerate() {
            if idx < MAX_GRAPH_PARAMS {
                param_values[idx] = param.to_vec4();
                param_indices.insert(name.clone(), (idx, param.pin_type()));
            }
        }

        let gpu = if let Some(MaterialGraphDeviceCtx {
            device,
            frame_bgl,
            env_gpu,
            white_view,
            decal_bgl,
            water_bgl,
        }) = device_ctx
        {
            self.ensure_layout(device, white_view);
            let bgl = self.bgl.as_ref().expect("bgl initialized");
            let sampler = self.sampler.as_ref().expect("sampler initialized");
            let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-mat-graph-params"),
                contents: bytes_of(&GraphParamsGpu {
                    params: param_values,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
            let tex_views = [
                white_view.clone(),
                white_view.clone(),
                white_view.clone(),
                white_view.clone(),
            ];
            let bind_group = create_graph_bind_group(
                device,
                bgl,
                sampler,
                [&tex_views[0], &tex_views[1], &tex_views[2], &tex_views[3]],
                &params_buf,
            );
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(&compiled.name),
                source: wgpu::ShaderSource::Wgsl(compiled.wgsl.as_str().into()),
            });
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("aether-mat-graph-pl"),
                bind_group_layouts: &[Some(frame_bgl), Some(bgl), Some(&env_gpu.layout)],
                immediate_size: 0,
            });
            let make_pipe = |label: &str,
                             cull: Option<wgpu::Face>,
                             blend: bool,
                             temporal: bool,
                             mrt: bool| {
                let mut vertex_buffers = vec![Some(vertex_layout()), Some(instance_layout())];
                let target = |format| {
                    Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                };
                let mut color_targets = vec![
                    target(wgpu::TextureFormat::Rgba8UnormSrgb),
                    target(wgpu::TextureFormat::Rgba8Unorm),
                ];
                if temporal {
                    vertex_buffers.push(Some(prior_instance_layout()));
                    color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
                }
                if mrt {
                    color_targets.push(target(HDR_FORMAT));
                }
                let alpha_rgb_preserve_a = wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                };
                if blend {
                    if let Some(Some(t0)) = color_targets.get_mut(0) {
                        t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                    if temporal {
                        if let Some(Some(t2)) = color_targets.get_mut(2) {
                            t2.blend = Some(alpha_rgb_preserve_a);
                        }
                        if let Some(Some(t3)) = color_targets.get_mut(3) {
                            t3.write_mask = wgpu::ColorWrites::empty();
                        }
                        if mrt {
                            if let Some(Some(t4)) = color_targets.get_mut(4) {
                                t4.write_mask = wgpu::ColorWrites::empty();
                            }
                        }
                    }
                }
                let fs_ep = match (temporal, mrt, blend) {
                    (false, false, _) => "fs_main",
                    (true, false, false) => "fs_temporal",
                    (true, false, true) => "fs_temporal_blend",
                    (false, true, _) => "fs_main_restir",
                    (true, true, false) => "fs_temporal_restir",
                    (true, true, true) => "fs_temporal_restir_blend",
                };
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pl),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(if temporal { "vs_temporal" } else { "vs_main" }),
                        compilation_options: Default::default(),
                        buffers: &vertex_buffers,
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(fs_ep),
                        compilation_options: Default::default(),
                        targets: &color_targets,
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode: cull,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(!blend),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };

            let pipeline = make_pipe("aether-mat-graph-pipe", Some(wgpu::Face::Back), false, false, false);
            let pipeline_double_sided = make_pipe("aether-mat-graph-pipe-ds", None, false, false, false);
            let pipeline_blend = make_pipe("aether-mat-graph-pipe-blend", None, true, false, false);
            let pipeline_temporal = Some(make_pipe("aether-mat-graph-pipe-t", Some(wgpu::Face::Back), false, true, false));
            let pipeline_temporal_ds = Some(make_pipe("aether-mat-graph-pipe-t-ds", None, false, true, false));
            let pipeline_temporal_blend = Some(make_pipe("aether-mat-graph-pipe-t-blend", None, true, true, false));
            let pipeline_mrt = Some(make_pipe("aether-mat-graph-pipe-mrt", Some(wgpu::Face::Back), false, false, true));
            let pipeline_mrt_ds = Some(make_pipe("aether-mat-graph-pipe-mrt-ds", None, false, false, true));
            let pipeline_mrt_blend = Some(make_pipe("aether-mat-graph-pipe-mrt-blend", None, true, false, true));
            let pipeline_mrt_temporal = Some(make_pipe("aether-mat-graph-pipe-mrt-t", Some(wgpu::Face::Back), false, true, true));
            let pipeline_mrt_temporal_ds = Some(make_pipe("aether-mat-graph-pipe-mrt-t-ds", None, false, true, true));
            let pipeline_mrt_temporal_blend = Some(make_pipe("aether-mat-graph-pipe-mrt-t-blend", None, true, true, true));

            let (decal_pipeline, decal_pipeline_temporal, decal_pipeline_mrt, decal_pipeline_mrt_temporal) =
                if compiled.shading_model == MaterialShadingModel::DeferredDecal {
                    if let Some(d_bgl) = decal_bgl {
                        build_graph_decal_pipelines(device, frame_bgl, bgl, env_gpu, d_bgl, &compiled.wgsl)
                    } else {
                        (None, None, None, None)
                    }
                } else {
                    (None, None, None, None)
                };

            let (water_pipeline, water_pipeline_temporal) =
                if compiled.shading_model == MaterialShadingModel::Water {
                    if let Some(w_bgl) = water_bgl {
                        build_graph_water_pipelines(device, frame_bgl, bgl, env_gpu, w_bgl, &compiled.wgsl)
                    } else {
                        (None, None)
                    }
                } else {
                    (None, None)
                };

            Some(MaterialGraphGpu {
                params_buf,
                tex_views,
                bind_group,
                pipeline,
                pipeline_double_sided,
                pipeline_blend,
                pipeline_temporal,
                pipeline_temporal_ds,
                pipeline_temporal_blend,
                pipeline_mrt,
                pipeline_mrt_ds,
                pipeline_mrt_blend,
                pipeline_mrt_temporal,
                pipeline_mrt_temporal_ds,
                pipeline_mrt_temporal_blend,
                water_pipeline,
                water_pipeline_temporal,
                decal_pipeline,
                decal_pipeline_temporal,
                decal_pipeline_mrt,
                decal_pipeline_mrt_temporal,
            })
        } else {
            None
        };

        let handle = MaterialGraphHandle(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.entries.insert(
            handle,
            MaterialGraphRuntime {
                compiled,
                param_values,
                param_indices,
                gpu,
            },
        );
        Ok(handle)
    }

    pub fn update_params(
        &mut self,
        handle: MaterialGraphHandle,
        params: &[(String, MaterialParam)],
        queue: Option<&wgpu::Queue>,
    ) -> Result<(), RenderError> {
        let entry = self
            .entries
            .get_mut(&handle)
            .ok_or(RenderError::Geometry("unknown MaterialGraphHandle"))?;
        let mut updates = Vec::with_capacity(params.len());
        for (name, val) in params {
            if !val.is_finite() {
                return Err(RenderError::Geometry("MaterialParam must be finite"));
            }
            let &(slot, expected_pin_type) = entry
                .param_indices
                .get(name)
                .ok_or(RenderError::Geometry("unknown MaterialGraph parameter name"))?;
            if val.pin_type() != expected_pin_type {
                return Err(RenderError::Geometry(
                    "MaterialParam type does not match declared Parameter type",
                ));
            }
            updates.push((slot, val.to_vec4()));
        }
        for (slot, vec_val) in updates {
            entry.param_values[slot] = vec_val;
        }
        if let (Some(q), Some(gpu)) = (queue, entry.gpu.as_ref()) {
            q.write_buffer(
                &gpu.params_buf,
                0,
                bytes_of(&GraphParamsGpu {
                    params: entry.param_values,
                }),
            );
        }
        Ok(())
    }

    pub fn set_textures(
        &mut self,
        handle: MaterialGraphHandle,
        textures: &[Option<RgbaMap<'_>>],
        device_queue: Option<(&wgpu::Device, &wgpu::Queue)>,
    ) -> Result<(), RenderError> {
        let entry = self
            .entries
            .get_mut(&handle)
            .ok_or(RenderError::Geometry("unknown MaterialGraphHandle"))?;
        let Some((device, queue)) = device_queue else {
            for map in textures.iter().flatten() {
                if map.width == 0 || map.height == 0 || map.rgba.len() != (map.width * map.height * 4) as usize {
                    return Err(RenderError::Geometry("invalid material texture size"));
                }
            }
            return Ok(());
        };
        let bgl = self.bgl.as_ref().expect("bgl");
        let sampler = self.sampler.as_ref().expect("sampler");
        let white = self.default_white_view.as_ref().expect("white");
        let gpu = entry.gpu.as_mut().expect("gpu entry");
        let max_dim = device.limits().max_texture_dimension_2d;
        for (slot, opt_map) in textures.iter().take(MAX_GRAPH_TEXTURES).enumerate() {
            match opt_map {
                Some(map) => {
                    if map.width == 0
                        || map.height == 0
                        || map.width > max_dim
                        || map.height > max_dim
                        || map.rgba.len() != (map.width * map.height * 4) as usize
                    {
                        return Err(RenderError::Geometry("invalid material graph texture"));
                    }
                    let size = wgpu::Extent3d {
                        width: map.width,
                        height: map.height,
                        depth_or_array_layers: 1,
                    };
                    let tex = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("aether-mat-graph-tex"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    queue.write_texture(
                        tex.as_image_copy(),
                        map.rgba,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(map.width * 4),
                            rows_per_image: None,
                        },
                        size,
                    );
                    gpu.tex_views[slot] = tex.create_view(&Default::default());
                }
                None => {
                    gpu.tex_views[slot] = white.clone();
                }
            }
        }
        gpu.bind_group = create_graph_bind_group(
            device,
            bgl,
            sampler,
            [
                &gpu.tex_views[0],
                &gpu.tex_views[1],
                &gpu.tex_views[2],
                &gpu.tex_views[3],
            ],
            &gpu.params_buf,
        );
        Ok(())
    }
}

fn create_graph_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    views: [&wgpu::TextureView; MAX_GRAPH_TEXTURES],
    params_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-mat-graph-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(views[0]),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(views[1]),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(views[2]),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(views[3]),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: params_buf.as_entire_binding(),
            },
        ],
    })
}

// ============================================================================
// Deferred OBB G-Buffer Decal Pass (`DeferredDecalPass`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DecalCtxUniforms {
    inv_view_proj: [[f32; 4]; 4],
    flags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WorldDecalGpu {
    transform: [[f32; 4]; 4],
    inv_transform: [[f32; 4]; 4],
    world_up_fade: [f32; 4],
    base_color: [f32; 4],
    emissive_roughness: [f32; 4],
    metallic_normal_pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WorldDecalBlockGpu {
    decals: [WorldDecalGpu; MAX_WORLD_DECALS],
}

pub(crate) struct DeferredDecalPass {
    pub bgl: wgpu::BindGroupLayout,
    ctx_buf: wgpu::Buffer,
    decals_buf: wgpu::Buffer,
    cube_vb: wgpu::Buffer,
    cube_vcount: u32,
    aux_snapshot_tex: wgpu::Texture,
    aux_snapshot_view: wgpu::TextureView,
    width: u32,
    height: u32,
    bound_depth_epoch: u64,
    bind_group: wgpu::BindGroup,
    pipe_std: wgpu::RenderPipeline,
    pipe_temporal: wgpu::RenderPipeline,
    pipe_mrt: wgpu::RenderPipeline,
    pipe_mrt_temporal: wgpu::RenderPipeline,
}

fn decal_color_targets(temporal: bool, mrt: bool) -> Vec<Option<wgpu::ColorTargetState>> {
    let alpha_rgb_preserve_a = wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        },
    };
    let mut targets = vec![
        Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            blend: Some(alpha_rgb_preserve_a),
            write_mask: wgpu::ColorWrites::ALL,
        }),
        Some(wgpu::ColorTargetState {
            format: wgpu::TextureFormat::Rgba8Unorm,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        }),
    ];
    if temporal {
        targets.push(Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(alpha_rgb_preserve_a),
            write_mask: wgpu::ColorWrites::ALL,
        }));
        targets.push(Some(wgpu::ColorTargetState {
            format: MOTION_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::empty(),
        }));
    }
    if mrt {
        targets.push(Some(wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(alpha_rgb_preserve_a),
            write_mask: wgpu::ColorWrites::ALL,
        }));
    }
    targets
}

fn build_graph_decal_pipelines(
    device: &wgpu::Device,
    frame_bgl: &wgpu::BindGroupLayout,
    mat_graph_bgl: &wgpu::BindGroupLayout,
    env_gpu: &EnvironmentGpu,
    decal_bgl: &wgpu::BindGroupLayout,
    graph_wgsl: &str,
) -> (
    Option<wgpu::RenderPipeline>,
    Option<wgpu::RenderPipeline>,
    Option<wgpu::RenderPipeline>,
    Option<wgpu::RenderPipeline>,
) {
    let combined = format!("{graph_wgsl}\n{DECAL_GRAPH_EXT_WGSL}");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-decal-graph-shader"),
        source: wgpu::ShaderSource::Wgsl(combined.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-decal-graph-pl"),
        bind_group_layouts: &[
            Some(frame_bgl),
            Some(mat_graph_bgl),
            Some(&env_gpu.layout),
            Some(decal_bgl),
        ],
        immediate_size: 0,
    });
    let make = |label: &str, temporal: bool, mrt: bool| {
        let targets = decal_color_targets(temporal, mrt);
        let ep = match (temporal, mrt) {
            (false, false) => "fs_decal_main",
            (true, false) => "fs_decal_temporal",
            (false, true) => "fs_decal_restir",
            (true, true) => "fs_decal_temporal_restir",
        };
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_decal_main"),
                compilation_options: Default::default(),
                buffers: &[Some(vertex_layout())],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(ep),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Front),
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    (
        Some(make("aether-decal-g-std", false, false)),
        Some(make("aether-decal-g-temp", true, false)),
        Some(make("aether-decal-g-mrt", false, true)),
        Some(make("aether-decal-g-mrt-temp", true, true)),
    )
}

impl DeferredDecalPass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        mat_graph_bgl: &wgpu::BindGroupLayout,
        env_gpu: &EnvironmentGpu,
        depth_view: &wgpu::TextureView,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-decal-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let ctx_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-decal-ctx"),
            size: std::mem::size_of::<DecalCtxUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let decals_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-decal-list"),
            size: std::mem::size_of::<WorldDecalBlockGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cube: Vec<DrawVertex> = unit_cube().into_iter().map(DrawVertex::from).collect();
        let cube_vcount = cube.len() as u32;
        let cube_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-decal-cube-vb"),
            contents: cast_slice(&cube),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let _ = queue;
        let (aux_snapshot_tex, aux_snapshot_view) = Self::create_aux_snapshot(device, width, height);
        let bind_group = Self::create_bg(device, &bgl, &ctx_buf, &decals_buf, depth_view, &aux_snapshot_view);

        let src = format!("{STANDALONE_DECAL_BASE_WGSL}\n{DECAL_COMMON_WGSL}\n{DECAL_BUILTIN_EXT_WGSL}");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-decal-builtin-shader"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-decal-pl"),
            bind_group_layouts: &[
                Some(frame_bgl),
                Some(mat_graph_bgl),
                Some(&env_gpu.layout),
                Some(&bgl),
            ],
            immediate_size: 0,
        });
        let make = |label: &str, temporal: bool, mrt: bool| {
            let targets = decal_color_targets(temporal, mrt);
            let ep = match (temporal, mrt) {
                (false, false) => "fs_decal_main",
                (true, false) => "fs_decal_temporal",
                (false, true) => "fs_decal_restir",
                (true, true) => "fs_decal_temporal_restir",
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_decal_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(ep),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Front),
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        Self {
            bgl,
            ctx_buf,
            decals_buf,
            cube_vb,
            cube_vcount,
            aux_snapshot_tex,
            aux_snapshot_view,
            width,
            height,
            bound_depth_epoch: 0,
            bind_group,
            pipe_std: make("aether-decal-std", false, false),
            pipe_temporal: make("aether-decal-temp", true, false),
            pipe_mrt: make("aether-decal-mrt", false, true),
            pipe_mrt_temporal: make("aether-decal-mrt-temp", true, true),
        }
    }

    fn create_aux_snapshot(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-decal-aux-snapshot"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        (tex, view)
    }

    fn create_bg(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        ctx_buf: &wgpu::Buffer,
        decals_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        aux_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-decal-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ctx_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: decals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(aux_view),
                },
            ],
        })
    }

    pub fn rebind_targets(
        &mut self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        depth_view: &wgpu::TextureView,
        depth_epoch: u64,
    ) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width != width || self.height != height {
            let (tex, view) = Self::create_aux_snapshot(device, width, height);
            self.aux_snapshot_tex = tex;
            self.aux_snapshot_view = view;
            self.width = width;
            self.height = height;
        }
        self.bind_group = Self::create_bg(
            device,
            &self.bgl,
            &self.ctx_buf,
            &self.decals_buf,
            depth_view,
            &self.aux_snapshot_view,
        );
        self.bound_depth_epoch = depth_epoch;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute<'a>(
        &'a mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        inv_vp: Mat4,
        decals: &[WorldDecalDesc],
        scene_aux_tex: &wgpu::Texture,
        depth_view: &wgpu::TextureView,
        depth_epoch: u64,
        color_attachments: &[Option<wgpu::RenderPassColorAttachment<'a>>],
        frame_bg: &'a wgpu::BindGroup,
        env_bg: &'a wgpu::BindGroup,
        graphs: &'a MaterialGraphRegistry,
        temporal: bool,
        mrt: bool,
    ) {
        if decals.is_empty() {
            return;
        }
        if self.bound_depth_epoch != depth_epoch {
            self.rebind_targets(device, self.width, self.height, depth_view, depth_epoch);
        }
        let count = decals.len().min(MAX_WORLD_DECALS);
        let mut block = WorldDecalBlockGpu::zeroed();
        for (i, d) in decals.iter().take(count).enumerate() {
            let m = Mat4::from_cols_array_2d(&d.transform);
            let inv_m = if m.determinant().abs() > 1.0e-8 {
                m.inverse()
            } else {
                Mat4::IDENTITY
            };
            let up = (m * glam::Vec4::new(0.0, 1.0, 0.0, 0.0))
                .truncate()
                .try_normalize()
                .unwrap_or(Vec3::Y);
            block.decals[i] = WorldDecalGpu {
                transform: d.transform,
                inv_transform: inv_m.to_cols_array_2d(),
                world_up_fade: [up.x, up.y, up.z, d.normal_angle_fade.clamp(-1.0, 0.99)],
                base_color: d.base_color,
                emissive_roughness: [
                    d.emissive[0],
                    d.emissive[1],
                    d.emissive[2],
                    d.roughness.clamp(0.04, 1.0),
                ],
                metallic_normal_pad: [
                    d.metallic.clamp(0.0, 1.0),
                    d.normal_strength.clamp(0.0, 1.0),
                    0.0,
                    0.0,
                ],
            };
        }
        let ctx = DecalCtxUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            flags: [count as u32, u32::from(temporal), u32::from(mrt), 0],
        };
        queue.write_buffer(&self.ctx_buf, 0, bytes_of(&ctx));
        queue.write_buffer(&self.decals_buf, 0, bytes_of(&block));

        encoder.copy_texture_to_texture(
            scene_aux_tex.as_image_copy(),
            self.aux_snapshot_tex.as_image_copy(),
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );

        let Some(default_bg) = graphs.default_bg.as_ref() else {
            return;
        };

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-deferred-decal-pass"),
            color_attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(2, env_bg, &[]);
        pass.set_bind_group(3, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.cube_vb.slice(..));

        let default_pipe = match (temporal, mrt) {
            (false, false) => &self.pipe_std,
            (true, false) => &self.pipe_temporal,
            (false, true) => &self.pipe_mrt,
            (true, true) => &self.pipe_mrt_temporal,
        };

        for (i, d) in decals.iter().take(count).enumerate() {
            let mut used_graph = false;
            if let Some(h) = d.graph_handle {
                if let Some(entry) = graphs.entries.get(&h) {
                    if let Some(g) = &entry.gpu {
                        let gp = match (temporal, mrt) {
                            (false, false) => g.decal_pipeline.as_ref(),
                            (true, false) => g.decal_pipeline_temporal.as_ref(),
                            (false, true) => g.decal_pipeline_mrt.as_ref(),
                            (true, true) => g.decal_pipeline_mrt_temporal.as_ref(),
                        };
                        if let Some(pipe) = gp {
                            pass.set_pipeline(pipe);
                            pass.set_bind_group(1, &g.bind_group, &[]);
                            used_graph = true;
                        }
                    }
                }
            }
            if !used_graph {
                pass.set_pipeline(default_pipe);
                pass.set_bind_group(1, default_bg, &[]);
            }
            let idx = i as u32;
            pass.draw(0..self.cube_vcount, idx..idx + 1);
        }
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height) * 4
            + std::mem::size_of::<WorldDecalBlockGpu>() as u64
    }
}

// ============================================================================
// Volumetric Water Refraction & Caustics Pass (`WaterVolumePass`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WaterCtxUniforms {
    inv_view_proj: [[f32; 4]; 4],
    flags: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WaterVolumeGpu {
    bounds_min_scale: [f32; 4],
    bounds_max_speed: [f32; 4],
    tint_absorption: [f32; 4],
    ior_pad: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct MatGraphPriorGpu {
    model: [[f32; 4]; 4],
    valid: f32,
}

pub(crate) type MatGraphEntityDraw = (
    BindlessDrawItem,
    Option<[[f32; 4]; 4]>,
    MaterialGraphHandle,
);
pub(crate) type MatGraphIndexedDraw = (
    std::ops::Range<u32>,
    i32,
    InstanceGpu,
    MaterialGraphHandle,
    usize,
);

pub(crate) struct WaterVolumePass {
    pub bgl: wgpu::BindGroupLayout,
    ctx_buf: wgpu::Buffer,
    volumes_buf: wgpu::Buffer,
    volumes_capacity: usize,
    vb: wgpu::Buffer,
    ib: wgpu::Buffer,
    vb_bytes: u64,
    ib_bytes: u64,
    inst_buf: wgpu::Buffer,
    inst_capacity: usize,
    prior_buf: wgpu::Buffer,
    prior_capacity: usize,
    bg_srgb_tex: wgpu::Texture,
    bg_srgb_view: wgpu::TextureView,
    bg_hdr_tex: wgpu::Texture,
    bg_hdr_view: wgpu::TextureView,
    depth_copy_tex: wgpu::Texture,
    depth_copy_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    width: u32,
    height: u32,
    bind_group: wgpu::BindGroup,
    pipe_std: wgpu::RenderPipeline,
    pipe_temporal: wgpu::RenderPipeline,
}

fn build_graph_water_pipelines(
    device: &wgpu::Device,
    frame_bgl: &wgpu::BindGroupLayout,
    mat_graph_bgl: &wgpu::BindGroupLayout,
    env_gpu: &EnvironmentGpu,
    water_bgl: &wgpu::BindGroupLayout,
    graph_wgsl: &str,
) -> (Option<wgpu::RenderPipeline>, Option<wgpu::RenderPipeline>) {
    let combined = format!("{graph_wgsl}\n{WATER_GRAPH_EXT_WGSL}");
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("aether-water-graph-shader"),
        source: wgpu::ShaderSource::Wgsl(combined.into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("aether-water-graph-pl"),
        bind_group_layouts: &[
            Some(frame_bgl),
            Some(mat_graph_bgl),
            Some(&env_gpu.layout),
            Some(water_bgl),
        ],
        immediate_size: 0,
    });
    let make = |label: &str, temporal: bool| {
        let mut vertex_buffers = vec![Some(vertex_layout()), Some(instance_layout())];
        let mut targets = vec![
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
            Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }),
        ];
        if temporal {
            vertex_buffers.push(Some(prior_instance_layout()));
            targets.push(Some(wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
            targets.push(Some(wgpu::ColorTargetState {
                format: MOTION_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            }));
        }
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pl),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(if temporal { "vs_temporal" } else { "vs_main" }),
                compilation_options: Default::default(),
                buffers: &vertex_buffers,
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(if temporal {
                    "fs_water_graph_temporal"
                } else {
                    "fs_water_graph_main"
                }),
                compilation_options: Default::default(),
                targets: &targets,
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    (
        Some(make("aether-water-g-std", false)),
        Some(make("aether-water-g-temp", true)),
    )
}

impl WaterVolumePass {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        frame_bgl: &wgpu::BindGroupLayout,
        mat_graph_bgl: &wgpu::BindGroupLayout,
        env_gpu: &EnvironmentGpu,
    ) -> Self {
        let width = width.max(1);
        let height = height.max(1);
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-water-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let ctx_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-ctx"),
            size: std::mem::size_of::<WaterCtxUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let volumes_capacity = 16usize;
        let volumes_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-volumes"),
            size: (volumes_capacity * std::mem::size_of::<WaterVolumeGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vb_bytes = 4096u64;
        let vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-vb"),
            size: vb_bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let ib_bytes = 1024u64;
        let ib = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-ib"),
            size: ib_bytes,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let inst_capacity = 64usize;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-inst"),
            size: (inst_capacity * std::mem::size_of::<InstanceGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let prior_capacity = 64usize;
        let prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-water-prior-vb"),
            size: (prior_capacity * std::mem::size_of::<MatGraphPriorGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-water-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let (bg_srgb_tex, bg_srgb_view, bg_hdr_tex, bg_hdr_view, depth_copy_tex, depth_copy_view) =
            Self::create_snapshots(device, width, height);
        let bind_group = Self::create_bg(
            device,
            &bgl,
            &ctx_buf,
            &volumes_buf,
            &bg_srgb_view,
            &bg_hdr_view,
            &depth_copy_view,
            &sampler,
        );

        let src = format!("{STANDALONE_DECAL_BASE_WGSL}\n{WATER_BUILTIN_EXT_WGSL}");
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-water-builtin-shader"),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-water-pl"),
            bind_group_layouts: &[
                Some(frame_bgl),
                Some(mat_graph_bgl),
                Some(&env_gpu.layout),
                Some(&bgl),
            ],
            immediate_size: 0,
        });
        let make = |label: &str, temporal: bool| {
            let mut targets = vec![
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
            ];
            if temporal {
                targets.push(Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }));
                targets.push(Some(wgpu::ColorTargetState {
                    format: MOTION_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }));
            }
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_water_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if temporal {
                        "fs_water_temporal"
                    } else {
                        "fs_water_main"
                    }),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        Self {
            bgl,
            ctx_buf,
            volumes_buf,
            volumes_capacity,
            vb,
            ib,
            vb_bytes,
            ib_bytes,
            inst_buf,
            inst_capacity,
            prior_buf,
            prior_capacity,
            bg_srgb_tex,
            bg_srgb_view,
            bg_hdr_tex,
            bg_hdr_view,
            depth_copy_tex,
            depth_copy_view,
            sampler,
            width,
            height,
            bind_group,
            pipe_std: make("aether-water-std", false),
            pipe_temporal: make("aether-water-temp", true),
        }
    }

    fn create_snapshots(
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
        wgpu::Texture,
        wgpu::TextureView,
    ) {
        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let srgb = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-water-bg-srgb"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let srgb_view = srgb.create_view(&Default::default());
        let hdr = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-water-bg-hdr"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let hdr_view = hdr.create_view(&Default::default());
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-water-depth-copy"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&Default::default());
        (srgb, srgb_view, hdr, hdr_view, depth, depth_view)
    }

    #[allow(clippy::too_many_arguments)]
    fn create_bg(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        ctx_buf: &wgpu::Buffer,
        volumes_buf: &wgpu::Buffer,
        bg_srgb_view: &wgpu::TextureView,
        bg_hdr_view: &wgpu::TextureView,
        depth_copy_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-water-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ctx_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: volumes_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(bg_srgb_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(bg_hdr_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(depth_copy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height {
            return;
        }
        let (srgb, srgb_view, hdr, hdr_view, depth, depth_view) =
            Self::create_snapshots(device, width, height);
        self.bg_srgb_tex = srgb;
        self.bg_srgb_view = srgb_view;
        self.bg_hdr_tex = hdr;
        self.bg_hdr_view = hdr_view;
        self.depth_copy_tex = depth;
        self.depth_copy_view = depth_view;
        self.width = width;
        self.height = height;
        self.bind_group = Self::create_bg(
            device,
            &self.bgl,
            &self.ctx_buf,
            &self.volumes_buf,
            &self.bg_srgb_view,
            &self.bg_hdr_view,
            &self.depth_copy_view,
            &self.sampler,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute<'a>(
        &'a mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        inv_vp: Mat4,
        water_volumes: &[RenderWaterVolumeDesc],
        water_entity_draws: &[MatGraphEntityDraw],
        water_indexed_draws: &[MatGraphIndexedDraw],
        indexed_vb: Option<&'a wgpu::Buffer>,
        indexed_ib: Option<&'a wgpu::Buffer>,
        bindless_vb: Option<&'a wgpu::Buffer>,
        bindless_ib: Option<&'a wgpu::Buffer>,
        legacy_prior_buf: Option<&'a wgpu::Buffer>,
        scene_color_tex: &wgpu::Texture,
        temporal_color_tex: Option<&wgpu::Texture>,
        temporal_history_valid: bool,
        depth_tex: &wgpu::Texture,
        depth_view: &'a wgpu::TextureView,
        color_attachments: &[Option<wgpu::RenderPassColorAttachment<'a>>],
        frame_bg: &'a wgpu::BindGroup,
        env_bg: &'a wgpu::BindGroup,
        graphs: &'a MaterialGraphRegistry,
    ) {
        if water_volumes.is_empty() && water_entity_draws.is_empty() && water_indexed_draws.is_empty()
        {
            return;
        }
        let temporal = temporal_color_tex.is_some();
        let extent = wgpu::Extent3d {
            width: self.width,
            height: self.height,
            depth_or_array_layers: 1,
        };
        encoder.copy_texture_to_texture(
            scene_color_tex.as_image_copy(),
            self.bg_srgb_tex.as_image_copy(),
            extent,
        );
        if let Some(t_tex) = temporal_color_tex {
            encoder.copy_texture_to_texture(
                t_tex.as_image_copy(),
                self.bg_hdr_tex.as_image_copy(),
                extent,
            );
        }
        encoder.copy_texture_to_texture(
            depth_tex.as_image_copy(),
            self.depth_copy_tex.as_image_copy(),
            extent,
        );

        let ctx = WaterCtxUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            flags: [
                u32::from(temporal),
                water_volumes.len() as u32,
                u32::from(temporal_history_valid),
                0,
            ],
        };
        queue.write_buffer(&self.ctx_buf, 0, bytes_of(&ctx));

        if !water_volumes.is_empty() {
            if water_volumes.len() > self.volumes_capacity {
                self.volumes_capacity = water_volumes.len().next_power_of_two().max(16);
                self.volumes_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-water-volumes"),
                    size: (self.volumes_capacity * std::mem::size_of::<WaterVolumeGpu>()) as u64,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.bind_group = Self::create_bg(
                    device,
                    &self.bgl,
                    &self.ctx_buf,
                    &self.volumes_buf,
                    &self.bg_srgb_view,
                    &self.bg_hdr_view,
                    &self.depth_copy_view,
                    &self.sampler,
                );
            }
            let mut gpu_vols = Vec::with_capacity(water_volumes.len());
            let mut verts = Vec::with_capacity(water_volumes.len() * 4);
            let mut indices = Vec::with_capacity(water_volumes.len() * 6);
            for w in water_volumes {
                gpu_vols.push(WaterVolumeGpu {
                    bounds_min_scale: [w.bounds_min[0], w.bounds_min[1], w.bounds_min[2], w.wave_scale],
                    bounds_max_speed: [w.bounds_max[0], w.bounds_max[1], w.bounds_max[2], w.wave_speed],
                    tint_absorption: [w.color_tint[0], w.color_tint[1], w.color_tint[2], w.absorption],
                    ior_pad: [w.ior.max(1.01), 0.0, 0.0, 0.0],
                });
                let y = w.bounds_max[1];
                let x0 = w.bounds_min[0];
                let x1 = w.bounds_max[0];
                let z0 = w.bounds_min[2];
                let z1 = w.bounds_max[2];
                let base = verts.len() as u32;
                let n = [0.0, 1.0, 0.0];
                let pos = [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
                let uvs = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
                for (p, uv) in pos.into_iter().zip(uvs) {
                    verts.push(DrawVertex {
                        vertex: crate::Vertex {
                            position: p,
                            normal: n,
                        },
                        uv,
                        tangent: [1.0, 0.0, 0.0, 1.0],
                    });
                }
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
            queue.write_buffer(&self.volumes_buf, 0, cast_slice(&gpu_vols));
            let v_bytes = cast_slice::<DrawVertex, u8>(&verts);
            if v_bytes.len() as u64 > self.vb_bytes {
                self.vb_bytes = (v_bytes.len() as u64).next_power_of_two().max(4096);
                self.vb = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-water-vb"),
                    size: self.vb_bytes,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(&self.vb, 0, v_bytes);
            let i_bytes = cast_slice::<u32, u8>(&indices);
            if i_bytes.len() as u64 > self.ib_bytes {
                self.ib_bytes = (i_bytes.len() as u64).next_power_of_two().max(1024);
                self.ib = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-water-ib"),
                    size: self.ib_bytes,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(&self.ib, 0, i_bytes);
        }

        // Upload instance transforms for any graph-based water entities/draws
        let total_graph_insts = water_entity_draws.len() + water_indexed_draws.len();
        if total_graph_insts > 0 {
            if total_graph_insts > self.inst_capacity {
                self.inst_capacity = total_graph_insts.next_power_of_two().max(64);
                self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-water-inst"),
                    size: (self.inst_capacity * std::mem::size_of::<InstanceGpu>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            let mut insts = Vec::with_capacity(total_graph_insts);
            for (d, _, _) in water_entity_draws {
                insts.push(InstanceGpu {
                    model: d.transform,
                    albedo_metallic: [1.0, 1.0, 1.0, 0.0],
                    roughness_pad: [0.04, 0.0, 0.0, 0.0],
                });
            }
            for (_, _, inst, _, _) in water_indexed_draws {
                insts.push(*inst);
            }
            queue.write_buffer(&self.inst_buf, 0, cast_slice(&insts));
        }

        if temporal && !water_entity_draws.is_empty() {
            if water_entity_draws.len() > self.prior_capacity {
                self.prior_capacity = water_entity_draws.len().next_power_of_two().max(64);
                self.prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-water-prior-vb"),
                    size: (self.prior_capacity * std::mem::size_of::<MatGraphPriorGpu>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            let priors: Vec<MatGraphPriorGpu> = water_entity_draws
                .iter()
                .map(|(d, prev_xform, _)| match prev_xform {
                    Some(pm) => MatGraphPriorGpu {
                        model: *pm,
                        valid: 1.0,
                    },
                    None => MatGraphPriorGpu {
                        model: d.transform,
                        valid: 0.0,
                    },
                })
                .collect();
            queue.write_buffer(&self.prior_buf, 0, cast_slice(&priors));
        }

        let Some(default_bg) = graphs.default_bg.as_ref() else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-water-volume-pass"),
            color_attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(1, default_bg, &[]);
        pass.set_bind_group(2, env_bg, &[]);
        pass.set_bind_group(3, &self.bind_group, &[]);

        if !water_volumes.is_empty() {
            pass.set_pipeline(if temporal {
                &self.pipe_temporal
            } else {
                &self.pipe_std
            });
            pass.set_vertex_buffer(0, self.vb.slice(..));
            pass.set_index_buffer(self.ib.slice(..), wgpu::IndexFormat::Uint32);
            for wi in 0..water_volumes.len() as u32 {
                let start = wi * 6;
                pass.draw_indexed(start..start + 6, 0, wi..wi + 1);
            }
        }

        if !water_entity_draws.is_empty() {
            if let (Some(vb), Some(ib)) = (bindless_vb, bindless_ib) {
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_buf.slice(..));
                if temporal {
                    pass.set_vertex_buffer(2, self.prior_buf.slice(..));
                }
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                for (slot, (d, _, handle)) in water_entity_draws.iter().enumerate() {
                    if let Some(entry) = graphs.entries.get(handle) {
                        if let Some(g) = &entry.gpu {
                            let pipe = if temporal {
                                g.water_pipeline_temporal.as_ref()
                            } else {
                                g.water_pipeline.as_ref()
                            };
                            if let Some(p) = pipe {
                                pass.set_pipeline(p);
                                pass.set_bind_group(1, &g.bind_group, &[]);
                                let s = slot as u32;
                                pass.draw_indexed(d.indices.clone(), d.base_vertex, s..s + 1);
                            }
                        }
                    }
                }
            }
        }

        if !water_indexed_draws.is_empty() {
            if let (Some(vb), Some(ib)) = (indexed_vb, indexed_ib) {
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                let base_slot = water_entity_draws.len();
                let inst_stride = std::mem::size_of::<InstanceGpu>() as u64;
                let prior_stride = std::mem::size_of::<MatGraphPriorGpu>() as u64;
                for (i, (indices, base_v, _, handle, draw_idx)) in water_indexed_draws.iter().enumerate() {
                    if let Some(entry) = graphs.entries.get(handle) {
                        if let Some(g) = &entry.gpu {
                            let pipe = if temporal {
                                g.water_pipeline_temporal.as_ref()
                            } else {
                                g.water_pipeline.as_ref()
                            };
                            if let Some(p) = pipe {
                                pass.set_pipeline(p);
                                pass.set_bind_group(1, &g.bind_group, &[]);
                                let inst_off = ((base_slot + i) as u64) * inst_stride;
                                pass.set_vertex_buffer(
                                    1,
                                    self.inst_buf.slice(inst_off..inst_off + inst_stride),
                                );
                                if let (true, Some(pb)) = (temporal, legacy_prior_buf) {
                                    let prior_off = (*draw_idx as u64) * prior_stride;
                                    if prior_off + prior_stride <= pb.size() {
                                        pass.set_vertex_buffer(
                                            2,
                                            pb.slice(prior_off..prior_off + prior_stride),
                                        );
                                    }
                                }
                                pass.draw_indexed(indices.clone(), *base_v, 0..1);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn tracked_vram_bytes(&self) -> u64 {
        let px = u64::from(self.width) * u64::from(self.height);
        // srgb(4) + hdr(8) + depth(4)
        px * 16 + self.vb_bytes + self.ib_bytes
    }
}

/// Helper to execute custom non-Water MaterialGraph entities/indexed draws in `aether-mat-graph-pass`.
pub(crate) struct MatGraphDrawPass {
    inst_buf: wgpu::Buffer,
    inst_capacity: usize,
    prior_buf: wgpu::Buffer,
    prior_capacity: usize,
}

impl MatGraphDrawPass {
    pub fn new(device: &wgpu::Device) -> Self {
        let inst_capacity = 64usize;
        let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mat-graph-inst-vb"),
            size: (inst_capacity * std::mem::size_of::<InstanceGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let prior_capacity = 64usize;
        let prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-mat-graph-prior-vb"),
            size: (prior_capacity * std::mem::size_of::<MatGraphPriorGpu>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            inst_buf,
            inst_capacity,
            prior_buf,
            prior_capacity,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute<'a>(
        &'a mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        entity_draws: &[MatGraphEntityDraw],
        indexed_draws: &[MatGraphIndexedDraw],
        indexed_vb: Option<&'a wgpu::Buffer>,
        indexed_ib: Option<&'a wgpu::Buffer>,
        bindless_vb: Option<&'a wgpu::Buffer>,
        bindless_ib: Option<&'a wgpu::Buffer>,
        legacy_prior_buf: Option<&'a wgpu::Buffer>,
        depth_view: &'a wgpu::TextureView,
        color_attachments: &[Option<wgpu::RenderPassColorAttachment<'a>>],
        frame_bg: &'a wgpu::BindGroup,
        env_bg: &'a wgpu::BindGroup,
        graphs: &'a MaterialGraphRegistry,
        temporal: bool,
        mrt: bool,
    ) {
        let total = entity_draws.len() + indexed_draws.len();
        if total == 0 {
            return;
        }
        if total > self.inst_capacity {
            self.inst_capacity = total.next_power_of_two().max(64);
            self.inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-mat-graph-inst-vb"),
                size: (self.inst_capacity * std::mem::size_of::<InstanceGpu>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let mut insts = Vec::with_capacity(total);
        for (d, _, _) in entity_draws {
            insts.push(InstanceGpu {
                model: d.transform,
                albedo_metallic: [1.0, 1.0, 1.0, 0.0],
                roughness_pad: [0.5, 0.0, 0.0, 0.0],
            });
        }
        for (_, _, inst, _, _) in indexed_draws {
            insts.push(*inst);
        }
        queue.write_buffer(&self.inst_buf, 0, cast_slice(&insts));

        if temporal && !entity_draws.is_empty() {
            if entity_draws.len() > self.prior_capacity {
                self.prior_capacity = entity_draws.len().next_power_of_two().max(64);
                self.prior_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-mat-graph-prior-vb"),
                    size: (self.prior_capacity * std::mem::size_of::<MatGraphPriorGpu>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            let priors: Vec<MatGraphPriorGpu> = entity_draws
                .iter()
                .map(|(d, prev_xform, _)| match prev_xform {
                    Some(pm) => MatGraphPriorGpu {
                        model: *pm,
                        valid: 1.0,
                    },
                    None => MatGraphPriorGpu {
                        model: d.transform,
                        valid: 0.0,
                    },
                })
                .collect();
            queue.write_buffer(&self.prior_buf, 0, cast_slice(&priors));
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-mat-graph-pass"),
            color_attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_bind_group(0, frame_bg, &[]);
        pass.set_bind_group(2, env_bg, &[]);

        let pick_pipe = |g: &'a MaterialGraphGpu, ds: bool, blend: bool| -> &'a wgpu::RenderPipeline {
            if mrt {
                if temporal {
                    if blend {
                        g.pipeline_mrt_temporal_blend.as_ref()
                    } else if ds {
                        g.pipeline_mrt_temporal_ds.as_ref()
                    } else {
                        g.pipeline_mrt_temporal.as_ref()
                    }
                } else if blend {
                    g.pipeline_mrt_blend.as_ref()
                } else if ds {
                    g.pipeline_mrt_ds.as_ref()
                } else {
                    g.pipeline_mrt.as_ref()
                }
                .unwrap_or(&g.pipeline)
            } else if temporal {
                if blend {
                    g.pipeline_temporal_blend.as_ref().unwrap_or(&g.pipeline)
                } else if ds {
                    g.pipeline_temporal_ds.as_ref().unwrap_or(&g.pipeline)
                } else {
                    g.pipeline_temporal.as_ref().unwrap_or(&g.pipeline)
                }
            } else if blend {
                &g.pipeline_blend
            } else if ds {
                &g.pipeline_double_sided
            } else {
                &g.pipeline
            }
        };

        if !entity_draws.is_empty() {
            if let (Some(vb), Some(ib)) = (bindless_vb, bindless_ib) {
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_vertex_buffer(1, self.inst_buf.slice(..));
                if temporal {
                    pass.set_vertex_buffer(2, self.prior_buf.slice(..));
                }
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                for (slot, (d, _, handle)) in entity_draws.iter().enumerate() {
                    if let Some(entry) = graphs.entries.get(handle) {
                        if let Some(g) = &entry.gpu {
                            let pipe = pick_pipe(
                                g,
                                entry.compiled.double_sided || d.double_sided,
                                entry.compiled.alpha_blend || d.alpha_blend,
                            );
                            pass.set_pipeline(pipe);
                            pass.set_bind_group(1, &g.bind_group, &[]);
                            let s = slot as u32;
                            pass.draw_indexed(d.indices.clone(), d.base_vertex, s..s + 1);
                        }
                    }
                }
            }
        }

        if !indexed_draws.is_empty() {
            if let (Some(vb), Some(ib)) = (indexed_vb, indexed_ib) {
                pass.set_vertex_buffer(0, vb.slice(..));
                pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
                let base_slot = entity_draws.len();
                let inst_stride = std::mem::size_of::<InstanceGpu>() as u64;
                let prior_stride = std::mem::size_of::<MatGraphPriorGpu>() as u64;
                for (i, (indices, base_v, _, handle, draw_idx)) in indexed_draws.iter().enumerate() {
                    if let Some(entry) = graphs.entries.get(handle) {
                        if let Some(g) = &entry.gpu {
                            let pipe = pick_pipe(
                                g,
                                entry.compiled.double_sided,
                                entry.compiled.alpha_blend,
                            );
                            pass.set_pipeline(pipe);
                            pass.set_bind_group(1, &g.bind_group, &[]);
                            let inst_off = ((base_slot + i) as u64) * inst_stride;
                            pass.set_vertex_buffer(
                                1,
                                self.inst_buf.slice(inst_off..inst_off + inst_stride),
                            );
                            if let (true, Some(pb)) = (temporal, legacy_prior_buf) {
                                let prior_off = (*draw_idx as u64) * prior_stride;
                                if prior_off + prior_stride <= pb.size() {
                                    pass.set_vertex_buffer(
                                        2,
                                        pb.slice(prior_off..prior_off + prior_stride),
                                    );
                                }
                            }
                            pass.draw_indexed(indices.clone(), *base_v, 0..1);
                        }
                    }
                }
            }
        }
    }
}

pub(crate) fn copy_snapshot_filtered(
    snapshot: &RenderSceneSnapshot,
    hidden_entities: &HashSet<RenderEntityId>,
) -> RenderSceneSnapshot {
    let mut out = snapshot.clone();
    out.water_volumes.clear();
    if !hidden_entities.is_empty() {
        for e in &mut out.entities {
            if hidden_entities.contains(&e.id) {
                e.visible = false;
            }
        }
    }
    out
}

const STANDALONE_DECAL_BASE_WGSL: &str = r#"
struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ibl_sky: vec4<f32>,
    ibl_ground: vec4<f32>,
    environment: vec4<f32>,
    previous_view_proj: mat4x4<f32>,
    viewport_jitter: vec4<f32>,
    rt_params: vec4<f32>,
    weather_params: vec4<f32>,
};

struct PointLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct PointLightBlock {
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
};

struct GraphParamsBlock {
    params: array<vec4<f32>, 16>,
};

struct EnvLightGpu {
    dir_sin_half: vec4<f32>,
    flux_pad: vec4<f32>,
};

struct EnvLightBlock {
    count_pad: vec4<u32>,
    lights: array<EnvLightGpu, 8>,
};

@group(0) @binding(0) var<uniform> frame: FrameUniforms;
@group(0) @binding(1) var<uniform> point_lights: PointLightBlock;

@group(1) @binding(0) var mat_tex0: texture_2d<f32>;
@group(1) @binding(1) var mat_tex1: texture_2d<f32>;
@group(1) @binding(2) var mat_tex2: texture_2d<f32>;
@group(1) @binding(3) var mat_tex3: texture_2d<f32>;
@group(1) @binding(4) var mat_sampler: sampler;
@group(1) @binding(5) var<uniform> graph_params: GraphParamsBlock;

@group(2) @binding(0) var environment_diffuse: texture_cube<f32>;
@group(2) @binding(1) var environment_reflection: texture_cube<f32>;
@group(2) @binding(2) var environment_sampler: sampler;
@group(2) @binding(3) var brdf_lut: texture_2d<f32>;
@group(2) @binding(4) var brdf_sampler: sampler;
@group(2) @binding(5) var<uniform> env_lights: EnvLightBlock;

const PI: f32 = 3.14159265359;

fn D_GGX(NoH: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = (NoH * a2 - NoH) * NoH + 1.0;
    return a2 / (PI * d * d + 1.0e-7);
}

fn V_SmithGGXCorrelated(NoV: f32, NoL: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let ggx_v = NoL * sqrt(NoV * NoV * (1.0 - a2) + a2);
    let ggx_l = NoV * sqrt(NoL * NoL * (1.0 - a2) + a2);
    return 0.5 / max(ggx_v + ggx_l, 1.0e-7);
}

fn F_Schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let om = clamp(1.0 - cos_theta, 0.0, 1.0);
    let om2 = om * om;
    return f0 + (vec3<f32>(1.0) - f0) * (om2 * om2 * om);
}

fn panorama_direction(dir: vec3<f32>) -> vec3<f32> {
    let c = frame.environment.x;
    let s = frame.environment.y;
    return vec3<f32>(c * dir.x - s * dir.z, dir.y, s * dir.x + c * dir.z);
}

fn tone_map(hdr: vec3<f32>, mode_exposure: f32) -> vec3<f32> {
    let c = max(hdr, vec3<f32>(0.0)) * abs(mode_exposure);
    if mode_exposure < 0.0 {
        let a = 2.51;
        let b = 0.03;
        let d = 2.43;
        let e = 0.59;
        let f = 0.14;
        return clamp((c * (a * c + b)) / (c * (d * c + e) + f), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    return c / (c + vec3<f32>(1.0));
}

fn env_radiance(n: vec3<f32>, v: vec3<f32>, albedo: vec3<f32>, metallic: f32, roughness: f32, f0_dielectric: f32) -> vec3<f32> {
    let NoV = clamp(dot(n, v), 1.0e-4, 1.0);
    let f0 = mix(vec3<f32>(f0_dielectric), albedo, metallic);
    let dfg = textureSampleLevel(brdf_lut, brdf_sampler, vec2<f32>(NoV, clamp(roughness, 0.01, 1.0)), 0.0).rg;
    let FssEss = f0 * dfg.x + vec3<f32>(dfg.y);
    let kd = albedo * (1.0 - metallic) * max(vec3<f32>(1.0) - FssEss, vec3<f32>(0.0));
    if frame.environment.w != 0.0 {
        let irradiance = textureSampleLevel(environment_diffuse, environment_sampler, panorama_direction(n), 0.0).rgb;
        let refl_dir = reflect(-v, n);
        let env_spec = textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(refl_dir), roughness * frame.environment.z).rgb;
        return (kd * irradiance + FssEss * env_spec) * frame.ibl_sky.w;
    }
    let up = frame.ibl_sky.xyz;
    let down = frame.ibl_ground.xyz;
    let hemi = mix(down, up, n.y * 0.5 + 0.5);
    let r = reflect(-v, n);
    let spec_env = mix(down, up, r.y * 0.5 + 0.5) * (1.0 - roughness * 0.85) * mix(0.35, 1.0, metallic);
    return (kd * hemi + FssEss * spec_env) * frame.ibl_sky.w;
}

fn water_wave_height(xz: vec2<f32>, t: f32) -> f32 {
    let w1 = sin(xz.x * 1.9 + t * 1.7 + cos(xz.y * 1.4 - t * 1.2)) * 0.5;
    let w2 = sin(xz.y * 3.1 - t * 2.3 + sin(xz.x * 2.7 + t * 1.6)) * 0.3;
    let w3 = cos((xz.x + xz.y) * 5.2 + t * 3.1) * 0.15;
    return w1 + w2 + w3;
}

fn water_caustics_rgb(xz: vec2<f32>, t: f32) -> vec3<f32> {
    let c_r = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 + vec2<f32>(0.06, 0.0), t * 1.15), 0.0, 1.0), 5.0);
    let c_g = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45, t * 1.15), 0.0, 1.0), 5.0);
    let c_b = pow(clamp(0.5 + 0.5 * water_wave_height(xz * 1.45 - vec2<f32>(0.06, 0.04), t * 1.15), 0.0, 1.0), 5.0);
    return vec3<f32>(c_r, c_g, c_b) * 1.35;
}
"#;

const DECAL_COMMON_WGSL: &str = r#"
struct DecalCtxUniforms {
    inv_view_proj: mat4x4<f32>,
    flags: vec4<u32>,
};

struct WorldDecalGpu {
    transform: mat4x4<f32>,
    inv_transform: mat4x4<f32>,
    world_up_fade: vec4<f32>,
    base_color: vec4<f32>,
    emissive_roughness: vec4<f32>,
    metallic_normal_pad: vec4<f32>,
};

@group(3) @binding(0) var<uniform> decal_ctx: DecalCtxUniforms;
@group(3) @binding(1) var<storage, read> decals_buf: array<WorldDecalGpu>;
@group(3) @binding(2) var decal_depth_tex: texture_depth_2d;
@group(3) @binding(3) var decal_aux_tex: texture_2d<f32>;

struct DecalVsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct DecalVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) decal_idx: u32,
};

@vertex
fn vs_decal_main(in: DecalVsIn, @builtin(instance_index) inst: u32) -> DecalVsOut {
    let d = decals_buf[inst];
    let world = d.transform * vec4<f32>(in.position, 1.0);
    var out: DecalVsOut;
    out.clip = frame.view_proj * world;
    out.decal_idx = inst;
    return out;
}

fn shade_decal_lit(
    world_pos: vec3<f32>,
    n: vec3<f32>,
    v: vec3<f32>,
    albedo: vec3<f32>,
    metallic: f32,
    roughness: f32,
    emissive: vec3<f32>,
) -> vec3<f32> {
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 1.0e-4);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);
    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    var direct = vec3<f32>(0.0);
    if frame.light_dir.w != 0.0 && NoL > 0.0 {
        let D = D_GGX(NoH, roughness);
        let V = V_SmithGGXCorrelated(NoV, NoL, roughness);
        let F = F_Schlick(VoH, f0);
        let kd = (vec3<f32>(1.0) - F) * (1.0 - metallic);
        direct += (kd * albedo / PI + D * V * F) * (frame.light_color.xyz * frame.light_dir.w) * NoL;
    }
    let light_count = min(point_lights.count_flags.x, 128u);
    for (var li = 0u; li < light_count; li += 1u) {
        let pl = point_lights.lights[li];
        let to_light = pl.position_radius.xyz - world_pos;
        let dist_sq = dot(to_light, to_light);
        let radius = pl.position_radius.w;
        if dist_sq >= radius * radius || dist_sq < 1.0e-6 {
            continue;
        }
        let dist = sqrt(dist_sq);
        let l_p = to_light / dist;
        let NoL_p = max(dot(n, l_p), 0.0);
        if NoL_p <= 0.0 {
            continue;
        }
        let ratio = dist / radius;
        let r2 = ratio * ratio;
        let window = max(1.0 - r2 * r2, 0.0);
        let atten = (window * window) / max(dist_sq, 0.001);
        let h_p = normalize(v + l_p);
        let NoH_p = max(dot(n, h_p), 0.0);
        let VoH_p = max(dot(v, h_p), 0.0);
        let D_p = D_GGX(NoH_p, roughness);
        let V_p = V_SmithGGXCorrelated(NoV, NoL_p, roughness);
        let F_p = F_Schlick(VoH_p, f0);
        let kd_p = (vec3<f32>(1.0) - F_p) * (1.0 - metallic);
        direct += (kd_p * albedo / PI + D_p * V_p * F_p) * (pl.color_intensity.rgb * pl.color_intensity.w * atten) * NoL_p;
    }
    let ibl = env_radiance(n, v, albedo, metallic, roughness, 0.04);
    return direct + ibl + emissive;
}
"#;

const DECAL_BUILTIN_EXT_WGSL: &str = concat!(
    r#"
struct DecalFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};
struct DecalTempOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};
struct DecalRestirOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) albedo_metallic: vec4<f32>,
};
struct DecalTempRestirOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
    @location(4) albedo_metallic: vec4<f32>,
};
"#,
    r#"
fn eval_decal_core(in: DecalVsOut) -> DecalTempRestirOut {
    let dims_i = vec2<i32>(textureDimensions(decal_depth_tex));
    let coord = clamp(vec2<i32>(in.clip.xy), vec2<i32>(0), dims_i - vec2<i32>(1));
    let depth = textureLoad(decal_depth_tex, coord, 0);
    if depth >= 0.9999 {
        discard;
    }
    let uv_scr = vec2<f32>(coord) + vec2<f32>(0.5);
    let ndc_uv = uv_scr / vec2<f32>(dims_i);
    let ndc = vec4<f32>(ndc_uv.x * 2.0 - 1.0, (1.0 - ndc_uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp4 = decal_ctx.inv_view_proj * ndc;
    let world_pos = wp4.xyz / select(wp4.w, 1.0e-5, abs(wp4.w) < 1.0e-5);

    let d = decals_buf[in.decal_idx];
    let local_pos = (d.inv_transform * vec4<f32>(world_pos, 1.0)).xyz;
    if any(abs(local_pos) > vec3<f32>(0.5)) {
        discard;
    }
    let gbuf_aux = textureLoad(decal_aux_tex, coord, 0);
    let gbuf_n = normalize(gbuf_aux.xyz * 2.0 - vec3<f32>(1.0));
    let gbuf_rough = gbuf_aux.w;
    let angle_cos = dot(gbuf_n, normalize(d.world_up_fade.xyz));
    let angle_fade = smoothstep(d.world_up_fade.w, d.world_up_fade.w + 0.15, angle_cos);
    let y_fade = 1.0 - smoothstep(0.36, 0.5, abs(local_pos.y));
    let blend = clamp(d.base_color.a * angle_fade * y_fade, 0.0, 1.0);
    if blend <= 0.002 {
        discard;
    }

    let decal_up = normalize(d.world_up_fade.xyz);
    let new_n = normalize(mix(gbuf_n, decal_up, d.metallic_normal_pad.y * 0.5));
    let new_rough = clamp(d.emissive_roughness.w, 0.04, 1.0);
    let v = normalize(frame.camera_pos.xyz - world_pos);
    let hdr = shade_decal_lit(world_pos, new_n, v, d.base_color.rgb, d.metallic_normal_pad.x, new_rough, d.emissive_roughness.xyz);
    let mapped = tone_map(hdr, frame.ibl_ground.w);
    let blended_aux = mix(gbuf_aux, vec4<f32>(new_n * 0.5 + 0.5, new_rough), blend);

    var out: DecalTempRestirOut;
    out.color = vec4<f32>(mapped, blend);
    out.aux = blended_aux;
    out.hdr = vec4<f32>(hdr, blend);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(d.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)), blend);
    return out;
}

@fragment
fn fs_decal_main(in: DecalVsOut) -> DecalFsOut {
    let o = eval_decal_core(in);
    return DecalFsOut(o.color, o.aux);
}
@fragment
fn fs_decal_temporal(in: DecalVsOut) -> DecalTempOut {
    let o = eval_decal_core(in);
    return DecalTempOut(o.color, o.aux, o.hdr, o.motion);
}
@fragment
fn fs_decal_restir(in: DecalVsOut) -> DecalRestirOut {
    let o = eval_decal_core(in);
    return DecalRestirOut(o.color, o.aux, o.albedo_metallic);
}
@fragment
fn fs_decal_temporal_restir(in: DecalVsOut) -> DecalTempRestirOut {
    return eval_decal_core(in);
}
"#
);

const DECAL_GRAPH_EXT_WGSL: &str = concat!(
    r#"
struct DecalCtxUniforms {
    inv_view_proj: mat4x4<f32>,
    flags: vec4<u32>,
};

struct WorldDecalGpu {
    transform: mat4x4<f32>,
    inv_transform: mat4x4<f32>,
    world_up_fade: vec4<f32>,
    base_color: vec4<f32>,
    emissive_roughness: vec4<f32>,
    metallic_normal_pad: vec4<f32>,
};

@group(3) @binding(0) var<uniform> decal_ctx: DecalCtxUniforms;
@group(3) @binding(1) var<storage, read> decals_buf: array<WorldDecalGpu>;
@group(3) @binding(2) var decal_depth_tex: texture_depth_2d;
@group(3) @binding(3) var decal_aux_tex: texture_2d<f32>;

struct DecalVsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct DecalVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) decal_idx: u32,
};

@vertex
fn vs_decal_main(in: DecalVsIn, @builtin(instance_index) inst: u32) -> DecalVsOut {
    let d = decals_buf[inst];
    let world = d.transform * vec4<f32>(in.position, 1.0);
    var out: DecalVsOut;
    out.clip = frame.view_proj * world;
    out.decal_idx = inst;
    return out;
}
"#,
    r#"
fn eval_decal_graph_core(in: DecalVsOut) -> RestirTemporalOut {
    let dims_i = vec2<i32>(textureDimensions(decal_depth_tex));
    let coord = clamp(vec2<i32>(in.clip.xy), vec2<i32>(0), dims_i - vec2<i32>(1));
    let depth = textureLoad(decal_depth_tex, coord, 0);
    let valid_depth = depth < 0.9999;
    let uv_scr = vec2<f32>(coord) + vec2<f32>(0.5);
    let ndc_uv = uv_scr / vec2<f32>(dims_i);
    let ndc = vec4<f32>(ndc_uv.x * 2.0 - 1.0, (1.0 - ndc_uv.y) * 2.0 - 1.0, depth, 1.0);
    let wp4 = decal_ctx.inv_view_proj * ndc;
    let world_pos = wp4.xyz / select(wp4.w, 1.0e-5, abs(wp4.w) < 1.0e-5);

    let d = decals_buf[in.decal_idx];
    let local_pos = (d.inv_transform * vec4<f32>(world_pos, 1.0)).xyz;
    let valid_box = all(abs(local_pos) <= vec3<f32>(0.5));
    let gbuf_aux = textureLoad(decal_aux_tex, coord, 0);
    let gbuf_n = normalize(gbuf_aux.xyz * 2.0 - vec3<f32>(1.0));
    let decal_up = normalize(d.world_up_fade.xyz);
    let decal_t = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(decal_up.x) > 0.9));
    let v = normalize(frame.camera_pos.xyz - world_pos);
    let decal_uv = local_pos.xz + vec2<f32>(0.5);

    let g = eval_graph(decal_uv, world_pos, gbuf_n, decal_t, v);
    let angle_cos = dot(gbuf_n, decal_up);
    let angle_fade = smoothstep(d.world_up_fade.w, d.world_up_fade.w + 0.15, angle_cos);
    let y_fade = 1.0 - smoothstep(0.36, 0.5, abs(local_pos.y));
    let blend = clamp(g.decal_blend * angle_fade * y_fade, 0.0, 1.0);
    if !valid_depth || !valid_box || blend <= 0.002 || (g.alpha_cutoff > 0.0 && g.opacity < g.alpha_cutoff) {
        discard;
    }

    var new_n = gbuf_n;
    if HAS_NORMAL_PIN != 0u {
        let bitan = cross(gbuf_n, decal_t);
        let mapped_n = normalize(decal_t * g.normal_ts.x + bitan * g.normal_ts.y + gbuf_n * g.normal_ts.z);
        new_n = normalize(mix(gbuf_n, mapped_n, g.decal_normal_strength));
    }
    let new_rough = g.roughness;
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(new_n, v), 1.0e-4);
    let NoL = max(dot(new_n, l), 0.0);
    let NoH = max(dot(new_n, h), 0.0);
    let VoH = max(dot(v, h), 0.0);
    let f0 = mix(vec3<f32>(0.04), g.base_color, g.metallic);
    var direct = vec3<f32>(0.0);
    if frame.light_dir.w != 0.0 && NoL > 0.0 {
        let D = D_GGX(NoH, new_rough);
        let V = V_SmithGGXCorrelated(NoV, NoL, new_rough);
        let F = F_Schlick(VoH, f0);
        let kd = (vec3<f32>(1.0) - F) * (1.0 - g.metallic);
        direct += (kd * g.base_color / PI + D * V * F) * (frame.light_color.xyz * frame.light_dir.w) * NoL;
    }
    let ibl = env_radiance(new_n, v, g.base_color, g.metallic, new_rough, 0.04) * g.ao;
    let hdr = direct + ibl + g.emissive;
    let mapped = tone_map(hdr, frame.ibl_ground.w);
    let blended_aux = mix(gbuf_aux, vec4<f32>(new_n * 0.5 + 0.5, new_rough), blend);

    var out: RestirTemporalOut;
    out.color = vec4<f32>(mapped, blend);
    out.aux = blended_aux;
    out.hdr = vec4<f32>(hdr, blend);
    out.motion = vec2<f32>(0.0);
    out.albedo_metallic = vec4<f32>(clamp(g.base_color, vec3<f32>(0.0), vec3<f32>(1.0)), blend);
    return out;
}

@fragment
fn fs_decal_main(in: DecalVsOut) -> FsOut {
    let o = eval_decal_graph_core(in);
    return FsOut(o.color, o.aux);
}
@fragment
fn fs_decal_temporal(in: DecalVsOut) -> TemporalOut {
    let o = eval_decal_graph_core(in);
    return TemporalOut(o.color, o.aux, o.hdr, o.motion);
}
@fragment
fn fs_decal_restir(in: DecalVsOut) -> RestirFsOut {
    let o = eval_decal_graph_core(in);
    return RestirFsOut(o.color, o.aux, o.albedo_metallic);
}
@fragment
fn fs_decal_temporal_restir(in: DecalVsOut) -> RestirTemporalOut {
    return eval_decal_graph_core(in);
}
"#
);

const WATER_BUILTIN_EXT_WGSL: &str = concat!(
    r#"
struct WaterCtxUniforms {
    inv_view_proj: mat4x4<f32>,
    flags: vec4<u32>,
};

struct WaterVolumeGpu {
    bounds_min_scale: vec4<f32>,
    bounds_max_speed: vec4<f32>,
    tint_absorption: vec4<f32>,
    ior_pad: vec4<f32>,
};

@group(3) @binding(0) var<uniform> water_ctx: WaterCtxUniforms;
@group(3) @binding(1) var<storage, read> water_vols: array<WaterVolumeGpu>;
@group(3) @binding(2) var water_bg_srgb: texture_2d<f32>;
@group(3) @binding(3) var water_bg_hdr: texture_2d<f32>;
@group(3) @binding(4) var water_depth_copy: texture_depth_2d;
@group(3) @binding(5) var water_sampler: sampler;

struct WaterVsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

struct WaterVsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) vol_idx: u32,
    @location(3) previous_clip: vec4<f32>,
};

struct WaterFsOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
};

struct WaterTempOut {
    @location(0) color: vec4<f32>,
    @location(1) aux: vec4<f32>,
    @location(2) hdr: vec4<f32>,
    @location(3) motion: vec2<f32>,
};

@vertex
fn vs_water_main(in: WaterVsIn, @builtin(instance_index) inst: u32) -> WaterVsOut {
    var out: WaterVsOut;
    out.clip = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = in.normal;
    out.vol_idx = inst;
    out.previous_clip = frame.previous_view_proj * vec4<f32>(in.position, 1.0);
    return out;
}
"#,
    r#"
fn eval_water_volume_core(in: WaterVsOut) -> WaterTempOut {
    let w = water_vols[in.vol_idx];
    let wave_scale = max(w.bounds_min_scale.w, 0.05);
    let wave_speed = w.bounds_max_speed.w;
    let color_tint = w.tint_absorption.xyz;
    let absorption = max(w.tint_absorption.w, 0.05);
    let ior = max(w.ior_pad.x, 1.01);
    let vol_thickness = max(w.bounds_max_speed.y - w.bounds_min_scale.y, 0.25);

    let wt = frame.weather_params.x * wave_speed;
    let pxz = in.world_pos.xz * wave_scale;
    let eps = 0.06;
    let h0 = water_wave_height(pxz, wt);
    let hx = water_wave_height(pxz + vec2<f32>(eps, 0.0), wt);
    let hz = water_wave_height(pxz + vec2<f32>(0.0, eps), wt);
    let n = normalize(vec3<f32>((h0 - hx) * 0.45, 1.0, (h0 - hz) * 0.45));

    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 1.0e-4);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);

    let dims = vec2<f32>(textureDimensions(water_depth_copy));
    let dims_i = vec2<i32>(dims);
    let base_uv = clamp(in.clip.xy / dims, vec2<f32>(0.001), vec2<f32>(0.999));

    let refr_ray = refract(-v, n, 1.0 / ior);
    let refr_offset = vec2<f32>(n.x, -n.z) * 0.035 + refr_ray.xz * 0.008;
    let cand_uv = clamp(base_uv + refr_offset, vec2<f32>(0.002), vec2<f32>(0.998));
    let cand_px = clamp(vec2<i32>(cand_uv * dims), vec2<i32>(0), dims_i - vec2<i32>(1));
    let cand_depth = textureLoad(water_depth_copy, cand_px, 0);
    let base_px = clamp(vec2<i32>(base_uv * dims), vec2<i32>(0), dims_i - vec2<i32>(1));
    let base_depth = textureLoad(water_depth_copy, base_px, 0);

    // Foreground depth rejection: do not refract objects that sit in front of the water plane.
    let use_cand = cand_depth >= in.clip.z;
    let sample_uv = select(base_uv, cand_uv, use_cand);
    let sample_px = select(base_px, cand_px, use_cand);
    let bg_depth = select(base_depth, cand_depth, use_cand);

    let bg_srgb = textureSampleLevel(water_bg_srgb, water_sampler, sample_uv, 0.0).rgb;
    let bg_hdr_raw = textureSampleLevel(water_bg_hdr, water_sampler, sample_uv, 0.0).rgb;
    let inv_tone_bg = bg_srgb / max(vec3<f32>(1.0) - bg_srgb, vec3<f32>(0.08));
    let bg_hdr = select(inv_tone_bg, bg_hdr_raw, water_ctx.flags.x != 0u);

    let sun_radiance = frame.light_color.xyz * frame.light_dir.w;
    var water_depth = max(vol_thickness / max(NoV, 0.25), 1.2);
    var caustics = vec3<f32>(0.0);
    if bg_depth < 0.9999 {
        let ndc = vec4<f32>(sample_uv.x * 2.0 - 1.0, (1.0 - sample_uv.y) * 2.0 - 1.0, bg_depth, 1.0);
        let wp4 = water_ctx.inv_view_proj * ndc;
        let bed_world = wp4.xyz / select(wp4.w, 1.0e-5, abs(wp4.w) < 1.0e-5);
        water_depth = max(length(bed_world - in.world_pos), 0.02);
        let c1 = water_caustics_rgb(bed_world.xz * wave_scale, wt);
        let c2 = water_caustics_rgb(bed_world.xz * (wave_scale * 1.37) + vec2<f32>(3.1, -1.7), -wt * 0.85);
        let sun_att = max(l.y * 0.7 + 0.3, 0.15);
        caustics = (c1 + c2) * (0.55 * exp(-water_depth * 0.14) * sun_att) * sun_radiance;
    }

    let bg_lit = bg_hdr + caustics;
    let sigma = vec3<f32>(0.48, 0.16, 0.07) * absorption * (vec3<f32>(1.5) - clamp(color_tint, vec3<f32>(0.0), vec3<f32>(1.0)));
    let transmittance = exp(-sigma * water_depth);
    let volume_scatter = 1.0 - exp(-max(absorption, 0.25) * water_depth * 1.8);
    let scatter_in_water = color_tint * (0.45 + 0.55 * max(NoL, 0.1)) * (sun_radiance * 0.45 + frame.ibl_sky.w * 0.55);
    let body_color = bg_lit * transmittance + scatter_in_water * volume_scatter;

    let r0 = (ior - 1.0) / (ior + 1.0);
    let f0_w = r0 * r0;
    let fresnel = f0_w + (1.0 - f0_w) * pow(clamp(1.0 - NoV, 0.0, 1.0), 5.0);
    let r_dir = reflect(-v, n);
    let sky_refl = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, r_dir.y * 0.5 + 0.5) * frame.ibl_sky.w,
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(r_dir), 0.04 * frame.environment.z).rgb * frame.ibl_sky.w,
        frame.environment.w != 0.0,
    );
    let sun_spec = D_GGX(NoH, 0.035) * V_SmithGGXCorrelated(NoV, NoL, 0.035) * fresnel * sun_radiance * NoL;
    let foam_mask = smoothstep(0.45, 0.03, water_depth) * (0.45 + 0.55 * clamp(length(caustics), 0.0, 1.0));
    let foam_col = vec3<f32>(0.92, 0.96, 1.0) * (sun_radiance * 0.35 + frame.ibl_sky.w * 0.45);
    let water_base = mix(body_color, sky_refl, clamp(fresnel, 0.02, 0.92)) + sun_spec;
    let final_hdr = mix(water_base, foam_col, clamp(foam_mask * 0.55, 0.0, 0.65));
    let mapped = tone_map(final_hdr, frame.ibl_ground.w);

    var out: WaterTempOut;
    out.color = vec4<f32>(mapped, 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, 0.04);
    out.hdr = vec4<f32>(final_hdr, 0.0);
    out.motion = vec2<f32>(0.0);
    if water_ctx.flags.z != 0u && in.previous_clip.w > 1.0e-4 {
        let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
        let previous_px = (previous_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let current_px = in.clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(previous_px - current_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(in.previous_clip.w, 0.0, 65504.0);
    }
    return out;
}

@fragment
fn fs_water_main(in: WaterVsOut) -> WaterFsOut {
    let o = eval_water_volume_core(in);
    return WaterFsOut(o.color, o.aux);
}
@fragment
fn fs_water_temporal(in: WaterVsOut) -> WaterTempOut {
    return eval_water_volume_core(in);
}
"#
);

const WATER_GRAPH_EXT_WGSL: &str = r#"
struct WaterCtxUniforms {
    inv_view_proj: mat4x4<f32>,
    flags: vec4<u32>,
};

struct WaterVolumeGpu {
    bounds_min_scale: vec4<f32>,
    bounds_max_speed: vec4<f32>,
    tint_absorption: vec4<f32>,
    ior_pad: vec4<f32>,
};

@group(3) @binding(0) var<uniform> water_ctx: WaterCtxUniforms;
@group(3) @binding(1) var<storage, read> water_vols: array<WaterVolumeGpu>;
@group(3) @binding(2) var water_bg_srgb: texture_2d<f32>;
@group(3) @binding(3) var water_bg_hdr: texture_2d<f32>;
@group(3) @binding(4) var water_depth_copy: texture_depth_2d;
@group(3) @binding(5) var water_sampler: sampler;

fn eval_water_graph_core(in: VsOut) -> TemporalOut {
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let geom = normalize(in.normal);
    let tan_v = normalize(select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(geom.x) > 0.9));
    let g = eval_graph(in.uv, in.world_pos, geom, tan_v, v);

    let wt = frame.weather_params.x * g.wave_speed;
    let pxz = in.world_pos.xz * g.wave_scale;
    let eps = 0.06;
    let h0 = water_wave_height(pxz, wt);
    let hx = water_wave_height(pxz + vec2<f32>(eps, 0.0), wt);
    let hz = water_wave_height(pxz + vec2<f32>(0.0, eps), wt);
    let n = normalize(mix(geom, vec3<f32>((h0 - hx) * 0.45, 1.0, (h0 - hz) * 0.45), 0.85));

    let l = normalize(frame.light_dir.xyz);
    let h = normalize(v + l);
    let NoV = max(dot(n, v), 1.0e-4);
    let NoL = max(dot(n, l), 0.0);
    let NoH = max(dot(n, h), 0.0);

    let dims = vec2<f32>(textureDimensions(water_depth_copy));
    let dims_i = vec2<i32>(dims);
    let base_uv = clamp(in.clip.xy / dims, vec2<f32>(0.001), vec2<f32>(0.999));

    let refr_ray = refract(-v, n, 1.0 / g.refraction_ior);
    let refr_offset = vec2<f32>(n.x, -n.z) * 0.035 + refr_ray.xz * 0.008;
    let cand_uv = clamp(base_uv + refr_offset, vec2<f32>(0.002), vec2<f32>(0.998));
    let cand_px = clamp(vec2<i32>(cand_uv * dims), vec2<i32>(0), dims_i - vec2<i32>(1));
    let cand_depth = textureLoad(water_depth_copy, cand_px, 0);
    let base_px = clamp(vec2<i32>(base_uv * dims), vec2<i32>(0), dims_i - vec2<i32>(1));
    let base_depth = textureLoad(water_depth_copy, base_px, 0);

    let use_cand = cand_depth >= in.clip.z;
    let sample_uv = select(base_uv, cand_uv, use_cand);
    let bg_depth = select(base_depth, cand_depth, use_cand);

    let bg_srgb = textureSampleLevel(water_bg_srgb, water_sampler, sample_uv, 0.0).rgb;
    let bg_hdr_raw = textureSampleLevel(water_bg_hdr, water_sampler, sample_uv, 0.0).rgb;
    let inv_tone_bg = bg_srgb / max(vec3<f32>(1.0) - bg_srgb, vec3<f32>(0.08));
    let bg_hdr = select(inv_tone_bg, bg_hdr_raw, water_ctx.flags.x != 0u);

    let sun_radiance = frame.light_color.xyz * frame.light_dir.w;
    var water_depth = 1.2 / max(NoV, 0.25);
    var caustics = vec3<f32>(0.0);
    if bg_depth < 0.9999 {
        let ndc = vec4<f32>(sample_uv.x * 2.0 - 1.0, (1.0 - sample_uv.y) * 2.0 - 1.0, bg_depth, 1.0);
        let wp4 = water_ctx.inv_view_proj * ndc;
        let bed_world = wp4.xyz / select(wp4.w, 1.0e-5, abs(wp4.w) < 1.0e-5);
        water_depth = max(length(bed_world - in.world_pos), 0.02);
        let c1 = water_caustics_rgb(bed_world.xz * g.wave_scale, wt);
        let c2 = water_caustics_rgb(bed_world.xz * (g.wave_scale * 1.37) + vec2<f32>(3.1, -1.7), -wt * 0.85);
        let sun_att = max(l.y * 0.7 + 0.3, 0.15);
        caustics = (c1 + c2) * (0.55 * g.caustic_strength * exp(-water_depth * 0.14) * sun_att) * sun_radiance;
    }

    let bg_lit = bg_hdr + caustics;
    let transmittance = exp(-g.water_absorption * water_depth);
    let volume_scatter = 1.0 - exp(-max(g.water_absorption.x, 0.25) * water_depth * 1.4);
    let scatter_in_water = g.base_color * (0.45 + 0.55 * max(NoL, 0.1)) * (sun_radiance * 0.45 + frame.ibl_sky.w * 0.55);
    let body_color = bg_lit * transmittance + scatter_in_water * volume_scatter;

    let r0 = (g.refraction_ior - 1.0) / (g.refraction_ior + 1.0);
    let f0_w = r0 * r0;
    let fresnel = f0_w + (1.0 - f0_w) * pow(clamp(1.0 - NoV, 0.0, 1.0), 5.0);
    let r_dir = reflect(-v, n);
    let sky_refl = select(
        mix(frame.ibl_ground.xyz, frame.ibl_sky.xyz, r_dir.y * 0.5 + 0.5) * frame.ibl_sky.w,
        textureSampleLevel(environment_reflection, environment_sampler, panorama_direction(r_dir), 0.04 * frame.environment.z).rgb * frame.ibl_sky.w,
        frame.environment.w != 0.0,
    );
    let sun_spec = D_GGX(NoH, 0.035) * V_SmithGGXCorrelated(NoV, NoL, 0.035) * fresnel * sun_radiance * NoL;
    let final_hdr = mix(body_color, sky_refl, clamp(fresnel, 0.02, 0.92)) + sun_spec + g.emissive;
    let mapped = tone_map(final_hdr, frame.ibl_ground.w);

    var out: TemporalOut;
    out.color = vec4<f32>(mapped, 1.0);
    out.aux = vec4<f32>(n * 0.5 + 0.5, 0.04);
    out.hdr = vec4<f32>(final_hdr, 0.0);
    out.motion = vec2<f32>(0.0);
    if in.history_valid > 0.5 && in.previous_clip.w > 1.0e-4 {
        let previous_ndc = in.previous_clip.xy / in.previous_clip.w;
        let previous_px = (previous_ndc * vec2<f32>(0.5, -0.5) + 0.5) * frame.viewport_jitter.xy;
        let current_px = in.clip.xy - frame.viewport_jitter.zw;
        out.motion = clamp(previous_px - current_px, vec2<f32>(-65504.0), vec2<f32>(65504.0));
        out.hdr.a = clamp(in.previous_clip.w, 0.0, 65504.0);
    }
    return out;
}

@fragment
fn fs_water_graph_main(in: VsOut) -> FsOut {
    let o = eval_water_graph_core(in);
    return FsOut(o.color, o.aux);
}
@fragment
fn fs_water_graph_temporal(in: VsOut) -> TemporalOut {
    return eval_water_graph_core(in);
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn base_pbr_graph(shading_model: MaterialShadingModel) -> MaterialGraph {
        MaterialGraph {
            name: "test_pbr".into(),
            shading_model,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::InputUv,
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::Noise2D {
                        scale: 4.0,
                        octaves: 3,
                    },
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::Gradient {
                        color_a: [0.1, 0.2, 0.8],
                        color_b: [0.9, 0.4, 0.1],
                    },
                },
                MaterialNode {
                    id: 4,
                    kind: MaterialNodeKind::Parameter {
                        name: "roughness".into(),
                        default: MaterialParam::Float(0.35),
                    },
                },
                MaterialNode {
                    id: 5,
                    kind: MaterialNodeKind::MaterialOutput { shading_model },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 1,
                    from_pin: "uv".into(),
                    to_node: 2,
                    to_pin: "uv".into(),
                },
                MaterialEdge {
                    from_node: 2,
                    from_pin: "value".into(),
                    to_node: 3,
                    to_pin: "t".into(),
                },
                MaterialEdge {
                    from_node: 3,
                    from_pin: "color".into(),
                    to_node: 5,
                    to_pin: "base_color".into(),
                },
                MaterialEdge {
                    from_node: 4,
                    from_pin: "value".into(),
                    to_node: 5,
                    to_pin: "roughness".into(),
                },
            ],
            double_sided: false,
            alpha_blend: false,
        }
    }

    #[test]
    fn mat_graph_rejects_cycles_with_exact_path() {
        let g = MaterialGraph {
            name: "cycle".into(),
            shading_model: MaterialShadingModel::StandardPbr,
            nodes: vec![
                MaterialNode {
                    id: 10,
                    kind: MaterialNodeKind::Sin,
                },
                MaterialNode {
                    id: 20,
                    kind: MaterialNodeKind::Cos,
                },
                MaterialNode {
                    id: 30,
                    kind: MaterialNodeKind::Abs,
                },
                MaterialNode {
                    id: 40,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 10,
                    from_pin: "value".into(),
                    to_node: 20,
                    to_pin: "x".into(),
                },
                MaterialEdge {
                    from_node: 20,
                    from_pin: "value".into(),
                    to_node: 30,
                    to_pin: "x".into(),
                },
                MaterialEdge {
                    from_node: 30,
                    from_pin: "value".into(),
                    to_node: 10,
                    to_pin: "x".into(),
                },
                MaterialEdge {
                    from_node: 30,
                    from_pin: "value".into(),
                    to_node: 40,
                    to_pin: "roughness".into(),
                },
            ],
            double_sided: false,
            alpha_blend: false,
        };
        let err = compile_material_graph(&g, &[MaterialCompileTarget::Wgsl]).unwrap_err();
        assert_eq!(err, MaterialCompileError::CycleDetected(vec![10, 20, 30]));
    }

    #[test]
    fn mat_graph_validation_rejects_invalid_graphs() {
        // 1. Pin type mismatch (Vec3 -> Float)
        let mut mismatch = base_pbr_graph(MaterialShadingModel::StandardPbr);
        mismatch.edges[2].to_pin = "roughness".into();
        mismatch.edges.pop();
        assert!(matches!(
            compile_material_graph(&mismatch, &[MaterialCompileTarget::Wgsl]),
            Err(MaterialCompileError::TypeMismatch {
                expected: MaterialPinType::Float,
                actual: MaterialPinType::Vec3,
                ..
            })
        ));

        // 2. Missing required input
        let mut missing_req = base_pbr_graph(MaterialShadingModel::StandardPbr);
        missing_req.edges.remove(0);
        assert_eq!(
            compile_material_graph(&missing_req, &[MaterialCompileTarget::Wgsl]).unwrap_err(),
            MaterialCompileError::MissingRequiredInput {
                node: 2,
                pin: "uv".into()
            }
        );

        // 3. Duplicate node ID
        let mut dup_id = base_pbr_graph(MaterialShadingModel::StandardPbr);
        dup_id.nodes.push(MaterialNode {
            id: 1,
            kind: MaterialNodeKind::InputTime,
        });
        assert_eq!(
            compile_material_graph(&dup_id, &[MaterialCompileTarget::Wgsl]).unwrap_err(),
            MaterialCompileError::DuplicateNodeId(1)
        );

        // 4. Missing output node
        let mut no_out = base_pbr_graph(MaterialShadingModel::StandardPbr);
        no_out.nodes.pop();
        assert_eq!(
            compile_material_graph(&no_out, &[MaterialCompileTarget::Wgsl]).unwrap_err(),
            MaterialCompileError::MissingOutputNode
        );

        // 5. Non-finite constant
        let mut nan_const = base_pbr_graph(MaterialShadingModel::StandardPbr);
        nan_const.nodes.push(MaterialNode {
            id: 99,
            kind: MaterialNodeKind::ConstFloat(f32::NAN),
        });
        assert_eq!(
            compile_material_graph(&nan_const, &[MaterialCompileTarget::Wgsl]).unwrap_err(),
            MaterialCompileError::NonFiniteConstant { node: 99 }
        );
    }

    #[test]
    fn mat_graph_compiles_procedural_and_textured_to_wgsl_spirv_hlsl_and_dxil() {
        let has_dxc = find_windows_dxc_exe().is_some();
        let mut targets = vec![
            MaterialCompileTarget::Wgsl,
            MaterialCompileTarget::SpirV,
            MaterialCompileTarget::Hlsl,
        ];
        if has_dxc {
            targets.push(MaterialCompileTarget::Dxil);
        }
        // 1. Procedural graph
        let proc_graph = base_pbr_graph(MaterialShadingModel::Clearcoat);
        let compiled_proc =
            compile_material_graph(&proc_graph, &targets).expect("compile procedural graph");
        assert!(compiled_proc.wgsl.contains("fn fs_main"));
        let spv = compiled_proc.spirv.as_ref().expect("spirv");
        assert_eq!(spv.first().copied(), Some(SPIRV_MAGIC));
        assert!(spv.len() > 32);
        let hlsl = compiled_proc.hlsl.as_ref().expect("hlsl");
        assert!(hlsl.contains("fs_main"));
        if has_dxc {
            let dxil = compiled_proc.dxil.as_ref().expect("dxil");
            assert_eq!(&dxil[0..4], DXBC_MAGIC);
            assert!(dxil.windows(4).any(|w| w == b"DXIL"));
        }

        // 2. Textured graph (TextureSample + UnpackNormal + Parameter)
        let tex_graph = MaterialGraph {
            name: "textured_pbr".into(),
            shading_model: MaterialShadingModel::StandardPbr,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::InputUv,
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::Texture2DAsset {
                        slot: 0,
                        srgb: true,
                    },
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::TextureSample { srgb: true },
                },
                MaterialNode {
                    id: 4,
                    kind: MaterialNodeKind::Texture2DAsset {
                        slot: 1,
                        srgb: false,
                    },
                },
                MaterialNode {
                    id: 5,
                    kind: MaterialNodeKind::TextureSample { srgb: false },
                },
                MaterialNode {
                    id: 6,
                    kind: MaterialNodeKind::UnpackNormal { scale: 1.0 },
                },
                MaterialNode {
                    id: 7,
                    kind: MaterialNodeKind::Parameter {
                        name: "tint".into(),
                        default: MaterialParam::Vec3([1.0, 0.9, 0.8]),
                    },
                },
                MaterialNode {
                    id: 8,
                    kind: MaterialNodeKind::Mul,
                },
                MaterialNode {
                    id: 9,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 2,
                    from_pin: "tex".into(),
                    to_node: 3,
                    to_pin: "tex".into(),
                },
                MaterialEdge {
                    from_node: 1,
                    from_pin: "uv".into(),
                    to_node: 3,
                    to_pin: "uv".into(),
                },
                MaterialEdge {
                    from_node: 4,
                    from_pin: "tex".into(),
                    to_node: 5,
                    to_pin: "tex".into(),
                },
                MaterialEdge {
                    from_node: 1,
                    from_pin: "uv".into(),
                    to_node: 5,
                    to_pin: "uv".into(),
                },
                MaterialEdge {
                    from_node: 5,
                    from_pin: "rgba".into(),
                    to_node: 6,
                    to_pin: "encoded".into(),
                },
                MaterialEdge {
                    from_node: 3,
                    from_pin: "rgb".into(),
                    to_node: 8,
                    to_pin: "a".into(),
                },
                MaterialEdge {
                    from_node: 7,
                    from_pin: "value".into(),
                    to_node: 8,
                    to_pin: "b".into(),
                },
                MaterialEdge {
                    from_node: 8,
                    from_pin: "result".into(),
                    to_node: 9,
                    to_pin: "base_color".into(),
                },
                MaterialEdge {
                    from_node: 6,
                    from_pin: "normal".into(),
                    to_node: 9,
                    to_pin: "normal".into(),
                },
            ],
            double_sided: false,
            alpha_blend: false,
        };
        let compiled_tex =
            compile_material_graph(&tex_graph, &targets).expect("compile textured graph");
        assert_eq!(compiled_tex.texture_slots, vec![0, 1]);
        assert_eq!(compiled_tex.spirv.as_ref().unwrap()[0], SPIRV_MAGIC);
        if has_dxc {
            let tex_dxil = compiled_tex.dxil.as_ref().expect("textured dxil");
            assert_eq!(&tex_dxil[0..4], DXBC_MAGIC);
            assert!(tex_dxil.windows(4).any(|w| w == b"DXIL"));
        }
    }

    #[test]
    fn mat_graph_all_shading_models_compile_cleanly() {
        for model in [
            MaterialShadingModel::StandardPbr,
            MaterialShadingModel::SubsurfaceSkin,
            MaterialShadingModel::SubsurfaceFoliage,
            MaterialShadingModel::MarschnerHair,
            MaterialShadingModel::ClothSheen,
            MaterialShadingModel::Clearcoat,
            MaterialShadingModel::DeferredDecal,
            MaterialShadingModel::Water,
        ] {
            let g = base_pbr_graph(model);
            let c = compile_material_graph(
                &g,
                &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
            )
            .expect("shading model compile");
            assert_eq!(c.shading_model, model);
            assert_eq!(c.spirv.as_ref().unwrap()[0], SPIRV_MAGIC);
        }
    }

    #[test]
    fn mat_graph_runtime_decal_and_water_shaders_validate_with_naga() {
        let validate_wgsl = |label: &str, src: &str| {
            let m = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{label} parse error:\n{}", e.emit_to_string(src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::default(),
            )
            .validate(&m)
            .unwrap_or_else(|e| panic!("{label} validation error:\n{}", e.emit_to_string(src)));
        };

        let decal_builtin = format!(
            "{STANDALONE_DECAL_BASE_WGSL}\n{DECAL_COMMON_WGSL}\n{DECAL_BUILTIN_EXT_WGSL}"
        );
        validate_wgsl("decal_builtin", &decal_builtin);

        let water_builtin = format!("{STANDALONE_DECAL_BASE_WGSL}\n{WATER_BUILTIN_EXT_WGSL}");
        validate_wgsl("water_builtin", &water_builtin);

        let decal_c = compile_material_graph(
            &base_pbr_graph(MaterialShadingModel::DeferredDecal),
            &[MaterialCompileTarget::Wgsl],
        )
        .unwrap();
        validate_wgsl(
            "decal_graph",
            &format!("{}\n{DECAL_GRAPH_EXT_WGSL}", decal_c.wgsl),
        );

        let water_c = compile_material_graph(
            &base_pbr_graph(MaterialShadingModel::Water),
            &[MaterialCompileTarget::Wgsl],
        )
        .unwrap();
        validate_wgsl(
            "water_graph",
            &format!("{}\n{WATER_GRAPH_EXT_WGSL}", water_c.wgsl),
        );
    }

    #[test]
    fn mat_graph_update_params_rejects_type_mismatch() {
        let mut reg = MaterialGraphRegistry::default();
        let compiled = compile_material_graph(
            &base_pbr_graph(MaterialShadingModel::StandardPbr),
            &[MaterialCompileTarget::Wgsl],
        )
        .unwrap();
        let handle = reg.register(compiled, None).unwrap();

        // Matching Float update succeeds
        assert!(reg
            .update_params(handle, &[("roughness".into(), MaterialParam::Float(0.6))], None)
            .is_ok());

        // Mismatched Vec3 update for a Float parameter must fail without mutating stored value
        assert!(reg
            .update_params(
                handle,
                &[("roughness".into(), MaterialParam::Vec3([0.1, 0.2, 0.3]))],
                None
            )
            .is_err());
        let entry = reg.entries.get(&handle).unwrap();
        assert!((entry.param_values[0][0] - 0.6).abs() < 1e-6);
    }
}
