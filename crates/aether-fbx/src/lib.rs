//! Pure-Rust binary FBX reader for versions 7.1 through 7.7.
//!
//! Static meshes are in scene space (metres, Y up) after the model world transform.
//! Skinned meshes stay mesh-local so joint inverse binds match the bind pose.

mod binary;
mod scene;
mod xform;

use std::fmt;

use aether_diag::codes::{self, CodeInfo};

/// Why a binary FBX could not be read.
#[derive(Debug)]
pub enum FbxError {
    /// The bytes are not a Kaydara binary FBX.
    BadMagic,
    /// The file ended inside the header or a node the reader had started.
    Truncated { offset: usize, needed: usize },
    /// Version is outside 7.1–7.7. Import may fall back to Blender.
    Unsupported { version: u32 },
    /// A node record, index, or array length is inconsistent.
    Corrupt {
        offset: usize,
        message: &'static str,
    },
    /// A zlib-compressed array did not inflate to its declared size.
    Inflate {
        offset: usize,
        message: &'static str,
    },
}

impl FbxError {
    /// Registered diagnostic for this failure.
    pub fn code(&self) -> &'static CodeInfo {
        match self {
            Self::Truncated { .. } => &codes::FBX_TRUNCATED,
            Self::BadMagic | Self::Corrupt { .. } => &codes::FBX_CORRUPT,
            Self::Unsupported { .. } => &codes::FBX_UNSUPPORTED,
            Self::Inflate { .. } => &codes::FBX_INFLATE,
        }
    }

    /// Version is outside the native reader. Callers should try another path.
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::Unsupported { .. })
    }

    fn detail(&self) -> String {
        match self {
            Self::BadMagic => "not a binary FBX".to_string(),
            Self::Truncated { offset, needed } => {
                format!("binary FBX truncated at {offset}, need {needed} more bytes")
            }
            Self::Unsupported { version } => format!("unsupported binary FBX version {version}"),
            Self::Corrupt { offset, message } => {
                format!("corrupt binary FBX at {offset}: {message}")
            }
            Self::Inflate { offset, message } => {
                format!("binary FBX deflate failed at {offset}: {message}")
            }
        }
    }
}

impl fmt::Display for FbxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code().code, self.detail())
    }
}

impl std::error::Error for FbxError {}

/// One authored model node after unit and up-axis conversion.
#[derive(Clone, Debug)]
pub struct FbxModel {
    /// FBX object id.
    pub id: i64,
    /// Name before the `\0\x01` class separator.
    pub name: String,
    /// `Mesh`, `LimbNode`, `Null`, `Root`, or another subclass.
    pub class: String,
    /// Index into [`FbxScene::nodes`].
    pub parent: Option<usize>,
    /// Composed local translation in metres, Y up.
    pub translation: [f32; 3],
    /// Composed local rotation quaternion, xyzw.
    pub rotation: [f32; 4],
    /// Composed local scale.
    pub scale: [f32; 3],
    /// FBX `RotationOrder` (`0` XYZ … `5` ZYX).
    pub rotation_order: i32,
    /// Authored pre-rotation in degrees (XYZ). Not axis-converted.
    pub pre_rotation_deg: [f32; 3],
    /// Authored post-rotation in degrees (XYZ). Not axis-converted.
    pub post_rotation_deg: [f32; 3],
    /// Rotation offset in metres, Y up.
    pub rotation_offset: [f32; 3],
    /// Rotation pivot in metres, Y up.
    pub rotation_pivot: [f32; 3],
    /// Scaling offset in metres, Y up.
    pub scaling_offset: [f32; 3],
    /// Scaling pivot in metres, Y up.
    pub scaling_pivot: [f32; 3],
    /// Geometry connected as a child of this model, when there is one.
    pub geometry_id: Option<i64>,
    /// Materials in connection order. Polygon material indices index this list.
    pub material_ids: Vec<i64>,
}

impl FbxModel {
    /// Identity transform. Scale is 1 and rotation is the unit quaternion.
    pub fn new(id: i64, name: impl Into<String>, class: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            class: class.into(),
            parent: None,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
            rotation_order: 0,
            pre_rotation_deg: [0.0; 3],
            post_rotation_deg: [0.0; 3],
            rotation_offset: [0.0; 3],
            rotation_pivot: [0.0; 3],
            scaling_offset: [0.0; 3],
            scaling_pivot: [0.0; 3],
            geometry_id: None,
            material_ids: Vec::new(),
        }
    }
}

/// UV channel aligned with [`FbxGeometry::positions`].
#[derive(Clone, Debug)]
pub struct FbxUvSet {
    /// Layer name, or `UVMap` when the file omits one.
    pub name: String,
    /// One coordinate per expanded corner.
    pub coords: Vec<[f32; 2]>,
}

/// Triangulated mesh. Vertices are one per polygon corner (hard edges stay split).
#[derive(Clone, Debug)]
pub struct FbxGeometry {
    /// FBX object id.
    pub id: i64,
    /// Geometry name.
    pub name: String,
    /// Model this geometry is parented to.
    pub model_id: Option<i64>,
    /// Metres, Y up. Static meshes include the model world transform. Skinned meshes stay mesh-local.
    pub positions: Vec<[f32; 3]>,
    /// One normal per position.
    pub normals: Vec<[f32; 3]>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// UV channels. Empty when the file has none.
    pub uv_sets: Vec<FbxUvSet>,
    /// xyz + handedness. Empty when the file has no tangent layer.
    pub tangents: Vec<[f32; 4]>,
    /// Material index per source polygon, into the model's material list.
    pub polygon_materials: Vec<i32>,
    /// Material index per triangle, same numbering as [`Self::polygon_materials`].
    pub triangle_materials: Vec<i32>,
    /// Up to four joints per corner, indexing [`FbxScene::joints`]. Empty if unskinned.
    pub skin_joints: Vec<[u16; 4]>,
    /// Weights matching [`Self::skin_joints`], renormalized to sum to 1.
    pub skin_weights: Vec<[f32; 4]>,
}

/// Phong or Lambert material with a rough metallic approximation.
#[derive(Clone, Debug)]
pub struct FbxMaterial {
    /// FBX object id.
    pub id: i64,
    /// Material name.
    pub name: String,
    /// `Phong`, `Lambert`, or the file's shading-model string.
    pub shading: String,
    /// Diffuse color, 0–1.
    pub base_color: [f32; 3],
    /// Emissive color, 0–1.
    pub emissive: [f32; 3],
    /// 0 for Lambert. For Phong, specular luminance gated by reflection.
    pub metallic: f32,
    /// 1 for Lambert. For Phong, `sqrt(2 / (shininess + 2))`.
    pub roughness: f32,
    /// 1 is opaque.
    pub opacity: f32,
    /// Diffuse texture path from `RelativeFilename` or `FileName`. The file is not opened.
    pub diffuse_texture: Option<String>,
}

/// A texture or video node that names a file.
#[derive(Clone, Debug)]
pub struct FbxTexture {
    /// FBX object id.
    pub id: i64,
    /// Texture name.
    pub name: String,
    /// `FileName`, possibly absolute.
    pub file_name: String,
    /// `RelativeFilename` when the file has one.
    pub relative_file_name: String,
}

/// One skin cluster (bone influences plus bind matrices).
#[derive(Clone, Debug)]
pub struct FbxCluster {
    /// Cluster object id.
    pub id: i64,
    /// Limb or null this cluster drives.
    pub bone_id: i64,
    /// Control-point indices.
    pub indices: Vec<u32>,
    /// One weight per index, as authored (not renormalized).
    pub weights: Vec<f32>,
    /// Mesh bind matrix, metres, Y up.
    pub transform: [[f32; 4]; 4],
    /// Bone bind matrix, metres, Y up.
    pub transform_link: [[f32; 4]; 4],
}

/// Skin deformer attached to one geometry.
#[derive(Clone, Debug)]
pub struct FbxSkin {
    /// Deformer object id.
    pub id: i64,
    /// Geometry that owns the skin.
    pub geometry_id: i64,
    /// Clusters in connection order.
    pub clusters: Vec<FbxCluster>,
}

/// A joint in [`FbxScene::joints`], parents before children.
#[derive(Clone, Debug)]
pub struct FbxJoint {
    /// Model object id.
    pub id: i64,
    /// Bone name.
    pub name: String,
    /// Parent joint index. Mesh nodes are not joints, so a bone under a mesh has no parent here.
    pub parent: Option<usize>,
    /// Local translation in metres, Y up.
    pub translation: [f32; 3],
    /// Local rotation quaternion, xyzw.
    pub rotation: [f32; 4],
    /// Local scale.
    pub scale: [f32; 3],
    /// Inverse of the joint's rest world matrix. Rest skinning is identity in mesh-local space.
    pub inverse_bind: [[f32; 4]; 4],
}

/// Sampled curves for one property on one node.
#[derive(Clone, Debug)]
pub enum FbxSample {
    /// Local translation in metres, Y up.
    Translation(Vec<[f32; 3]>),
    /// Local rotation quaternion, xyzw.
    Rotation(Vec<[f32; 4]>),
    /// Local scale.
    Scale(Vec<[f32; 3]>),
}

/// One sampled channel. Times are seconds from the stack's local start.
#[derive(Clone, Debug)]
pub struct FbxChannel {
    /// Animated model id.
    pub node_id: i64,
    /// True when every key on the source curves is constant.
    pub step: bool,
    /// Sample times in seconds.
    pub times: Vec<f32>,
    /// Values aligned with [`Self::times`].
    pub values: FbxSample,
}

/// One animation stack, sampled at the union of its key times.
#[derive(Clone, Debug)]
pub struct FbxClip {
    /// Stack name.
    pub name: String,
    /// Last sample time, in seconds.
    pub duration: f32,
    /// Channels in layer order. A later layer replaces the same node and property.
    pub channels: Vec<FbxChannel>,
}

/// Everything the reader keeps from one binary FBX document.
#[derive(Clone, Debug)]
pub struct FbxScene {
    /// File version, for example `7400`.
    pub version: u32,
    /// `GlobalSettings` `UnitScaleFactor` (centimetres per file unit).
    pub unit_scale_factor: f64,
    /// `0` X, `1` Y, `2` Z.
    pub up_axis: i32,
    /// `1` or `-1`.
    pub up_axis_sign: i32,
    /// `unit_scale_factor / 100`.
    pub meters_per_unit: f64,
    /// Model nodes in file order.
    pub nodes: Vec<FbxModel>,
    /// Mesh geometries.
    pub geometries: Vec<FbxGeometry>,
    /// Materials.
    pub materials: Vec<FbxMaterial>,
    /// Texture and video file references.
    pub textures: Vec<FbxTexture>,
    /// Skin deformers.
    pub skins: Vec<FbxSkin>,
    /// Bones used by skins, plus Null/Root ancestors.
    pub joints: Vec<FbxJoint>,
    /// Animation stacks sampled to linear (or step) keys.
    pub clips: Vec<FbxClip>,
    /// Short notes such as `fbx_unit_cm_to_m` or `fbx_up_z_to_y`.
    pub notes: Vec<String>,
}

/// Read a binary FBX document. ASCII FBX returns [`FbxError::BadMagic`].
pub fn parse(bytes: &[u8]) -> Result<FbxScene, FbxError> {
    let (version, roots) = binary::parse_tree(bytes)?;
    scene::build(version, &roots)
}
