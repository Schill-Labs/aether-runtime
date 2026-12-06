use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Stable within one graph body. Function bodies have independent node ID spaces.
pub type NodeId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueType {
    Float,
    Vec2,
    Vec3,
    Vec4,
}

impl ValueType {
    pub(crate) fn lanes(self) -> usize {
        match self {
            Self::Float => 1,
            Self::Vec2 => 2,
            Self::Vec3 => 3,
            Self::Vec4 => 4,
        }
    }

    pub(crate) fn from_lanes(lanes: usize) -> Option<Self> {
        [Self::Float, Self::Vec2, Self::Vec3, Self::Vec4]
            .get(lanes.checked_sub(1)?)
            .copied()
    }

    pub(crate) fn wgsl(self) -> &'static str {
        match self {
            Self::Float => "f32",
            Self::Vec2 => "vec2<f32>",
            Self::Vec3 => "vec3<f32>",
            Self::Vec4 => "vec4<f32>",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Float(f32),
    Vec2([f32; 2]),
    Vec3([f32; 3]),
    Vec4([f32; 4]),
}

impl Value {
    pub(crate) fn from_lanes(lanes: &[f32]) -> Self {
        match lanes {
            [x] => Self::Float(*x),
            [x, y] => Self::Vec2([*x, *y]),
            [x, y, z] => Self::Vec3([*x, *y, *z]),
            [x, y, z, w] => Self::Vec4([*x, *y, *z, *w]),
            _ => unreachable!("validated lane count"),
        }
    }

    pub fn value_type(self) -> ValueType {
        match self {
            Self::Float(_) => ValueType::Float,
            Self::Vec2(_) => ValueType::Vec2,
            Self::Vec3(_) => ValueType::Vec3,
            Self::Vec4(_) => ValueType::Vec4,
        }
    }

    pub(crate) fn lanes(&self) -> &[f32] {
        match self {
            Self::Float(x) => std::slice::from_ref(x),
            Self::Vec2(x) => x,
            Self::Vec3(x) => x,
            Self::Vec4(x) => x,
        }
    }

    pub(crate) fn finite(&self) -> bool {
        self.lanes().iter().all(|x| x.is_finite())
    }
}

/// Values supplied by the renderer at the fragment being shaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Uv0,
    Uv1,
    WorldPosition,
    WorldNormal,
    WorldTangent,
    ViewDirection,
    VertexColor,
    Time,
}

impl Input {
    pub(crate) const ALL: [Self; 8] = [
        Self::Uv0,
        Self::Uv1,
        Self::WorldPosition,
        Self::WorldNormal,
        Self::WorldTangent,
        Self::ViewDirection,
        Self::VertexColor,
        Self::Time,
    ];

    pub(crate) fn info(self) -> (&'static str, ValueType) {
        use ValueType::*;
        match self {
            Self::Uv0 => ("uv0", Vec2),
            Self::Uv1 => ("uv1", Vec2),
            Self::WorldPosition => ("world_position", Vec3),
            Self::WorldNormal => ("world_normal", Vec3),
            Self::WorldTangent => ("world_tangent", Vec3),
            Self::ViewDirection => ("view_direction", Vec3),
            Self::VertexColor => ("vertex_color", Vec4),
            Self::Time => ("time", Float),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnaryOp {
    Negate,
    Abs,
    Floor,
    Fract,
    Saturate,
    Normalize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Min,
    Max,
    Pow,
    Dot,
    Cross,
}

/// A single-output node. Every connection names a node in the same body.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Node {
    Constant(Value),
    Input(Input),
    Parameter(String),
    Argument(usize),
    Unary {
        op: UnaryOp,
        value: NodeId,
    },
    Binary {
        op: BinaryOp,
        inputs: [NodeId; 2],
    },
    Lerp {
        inputs: [NodeId; 3],
    },
    /// Normal, view direction (surface to camera), base reflectance, exponent.
    Fresnel {
        inputs: [NodeId; 4],
    },
    /// UV, UV velocity per second, and time in seconds.
    Panner {
        inputs: [NodeId; 3],
    },
    /// Sample normalized UVs with implicit fragment LOD.
    TextureSample {
        texture: String,
        uv: NodeId,
    },
    /// Select one to four components by name (x, y, z, w).
    Swizzle {
        value: NodeId,
        components: String,
    },
    /// Construct a vector from two to four scalars.
    Compose(Vec<NodeId>),
    Call {
        function: String,
        arguments: Vec<NodeId>,
    },
    /// Branches in true, false order.
    StaticSwitch {
        parameter: String,
        branches: [NodeId; 2],
    },
}

impl Node {
    pub(crate) fn dependencies(&self) -> &[NodeId] {
        match self {
            Self::Constant(_) | Self::Input(_) | Self::Parameter(_) | Self::Argument(_) => &[],
            Self::Unary { value, .. } | Self::Swizzle { value, .. } => std::slice::from_ref(value),
            Self::TextureSample { uv, .. } => std::slice::from_ref(uv),
            Self::Binary { inputs, .. }
            | Self::StaticSwitch {
                branches: inputs, ..
            } => inputs,
            Self::Lerp { inputs } | Self::Panner { inputs } => inputs,
            Self::Fresnel { inputs } => inputs,
            Self::Compose(inputs) => inputs,
            Self::Call { arguments, .. } => arguments,
        }
    }
}

/// A reusable typed subgraph. It may call other material functions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialFunction {
    pub inputs: Vec<ValueType>,
    pub output_type: ValueType,
    pub nodes: BTreeMap<NodeId, Node>,
    pub output: NodeId,
}

/// The expected texture view encoding. Sampling an sRGB view decodes RGB in hardware.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    Linear,
    Srgb,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextureParameter {
    /// Opaque texture asset ID, resolved by the caller.
    pub asset: String,
    pub color_space: ColorSpace,
}

/// Standard PBR output sockets in WGSL ABI order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PbrSlot {
    BaseColor,
    Metallic,
    Roughness,
    NormalTs,
    Emissive,
    Ao,
    Opacity,
    AlphaCutoff,
}

impl PbrSlot {
    pub const ALL: [Self; 8] = [
        Self::BaseColor,
        Self::Metallic,
        Self::Roughness,
        Self::NormalTs,
        Self::Emissive,
        Self::Ao,
        Self::Opacity,
        Self::AlphaCutoff,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::BaseColor => "base_color",
            Self::Metallic => "metallic",
            Self::Roughness => "roughness",
            Self::NormalTs => "normal_ts",
            Self::Emissive => "emissive",
            Self::Ao => "ao",
            Self::Opacity => "opacity",
            Self::AlphaCutoff => "alpha_cutoff",
        }
    }

    pub fn default_value(self) -> Value {
        use Value::*;
        match self {
            Self::BaseColor => Vec3([0.8; 3]),
            Self::Metallic | Self::AlphaCutoff => Float(0.0),
            Self::Roughness => Float(0.5),
            Self::NormalTs => Vec3([0.0, 0.0, 1.0]),
            Self::Emissive => Vec3([0.0; 3]),
            Self::Ao | Self::Opacity => Float(1.0),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialGraph {
    pub nodes: BTreeMap<NodeId, Node>,
    /// Omitted outputs use their Standard PBR defaults.
    pub outputs: BTreeMap<PbrSlot, NodeId>,
    pub parameters: BTreeMap<String, Value>,
    pub textures: BTreeMap<String, TextureParameter>,
    pub switches: BTreeMap<String, bool>,
    pub functions: BTreeMap<String, MaterialFunction>,
}
