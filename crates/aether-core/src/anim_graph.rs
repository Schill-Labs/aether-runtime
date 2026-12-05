//! Unified animation graph: authored asset format and compiler.
//!
//! An [`AnimGraphAsset`] is plain serialisable data (JSON): parameters, a node table, montages,
//! pose assets, linked layers and additive clip definitions. [`compile_graph`] resolves every name
//! (parameters, clips, bones, curves, states, slots, sync groups) against a skeleton and a clip
//! library into an immutable [`CompiledGraph`] that any number of runtime instances share
//! (`anim_graph_rt::AnimGraphInstance`).
//!
//! Node families: clip, 1D / 2D blend space (Delaunay triangulated), blend, layered (masked
//! blend or additive per layer), additive, hierarchical state machine (conduits, priorities,
//! exit time, parameter / curve / notify / time conditions, inertial / crossfade / cut
//! transitions), montage slot, linked layer, inertialization, two-bone IK, control rig (including
//! full-body IK), foot placement, aim offset (pose based or procedural), pose asset, curve
//! injection and motion matching.

use crate::anim_clip::{skeleton_order, AdditiveSpace, AuthoredClip, ClipNotify};
use crate::animation::{JointPose, Skeleton};
use crate::anim_pose_search::PoseSearchDb;
use crate::control_rig::{CompiledRig, ControlRigDef, FootPlacement, JointLimit, RigTopology};
use glam::{Mat4, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

// ---------------------------------------------------------------------------------------------
// asset definitions
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ParamKind {
    #[default]
    Float,
    Bool,
    Int,
    Trigger,
    Vec3,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParamDef {
    pub name: String,
    #[serde(default)]
    pub kind: ParamKind,
    #[serde(default)]
    pub default: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmpOp {
    Gt,
    Ge,
    Lt,
    Le,
    Eq,
    Ne,
}

impl CmpOp {
    pub fn test(self, a: f32, b: f32) -> bool {
        match self {
            Self::Gt => a > b,
            Self::Ge => a >= b,
            Self::Lt => a < b,
            Self::Le => a <= b,
            Self::Eq => (a - b).abs() < 1.0e-5,
            Self::Ne => (a - b).abs() >= 1.0e-5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Condition {
    Param { name: String, op: CmpOp, value: f32 },
    Flag { name: String, value: bool },
    Trigger { name: String },
    Curve { name: String, op: CmpOp, value: f32 },
    StateTime { op: CmpOp, seconds: f32 },
    NormalizedTime { op: CmpOp, value: f32 },
    /// A notify with this name fired during the previous tick.
    Notify { name: String },
    AnyOf(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum TransitionMode {
    #[default]
    Inertial,
    Crossfade,
    Cut,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransitionDef {
    /// `None` = from any state.
    #[serde(default)]
    pub from: Option<String>,
    pub to: String,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default = "default_transition_time")]
    pub duration: f32,
    #[serde(default)]
    pub mode: TransitionMode,
    #[serde(default)]
    pub priority: i32,
    /// Require the source state to have played this fraction of its length.
    #[serde(default)]
    pub exit_time: Option<f32>,
}

fn default_transition_time() -> f32 {
    0.2
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateDef {
    pub name: String,
    /// Node played in this state. `None` makes the state a conduit.
    #[serde(default)]
    pub node: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateMachineDef {
    pub states: Vec<StateDef>,
    pub transitions: Vec<TransitionDef>,
    pub entry: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SyncRole {
    Leader,
    Follower,
    #[default]
    Either,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyncRef {
    pub group: String,
    #[serde(default)]
    pub role: SyncRole,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MaskDef {
    /// Bone subtrees included (empty = all bones).
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Weight ramps from 0 at the include root to 1 over this many bones.
    #[serde(default)]
    pub feather: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerDef {
    pub input: usize,
    #[serde(default)]
    pub mask: MaskDef,
    #[serde(default = "one")]
    pub weight: f32,
    #[serde(default)]
    pub weight_param: Option<String>,
    #[serde(default)]
    pub additive: bool,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample1D {
    pub pos: f32,
    pub clip: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sample2D {
    pub x: f32,
    pub y: f32,
    pub clip: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum NodeDef {
    Clip {
        clip: String,
        #[serde(default = "one")]
        rate: f32,
        #[serde(default)]
        rate_param: Option<String>,
        #[serde(default = "yes")]
        looping: bool,
        #[serde(default)]
        sync: Option<SyncRef>,
        #[serde(default)]
        root_motion: bool,
        #[serde(default)]
        start_normalized: f32,
    },
    BlendSpace1D {
        param: String,
        samples: Vec<Sample1D>,
        #[serde(default)]
        smoothing: f32,
        #[serde(default)]
        sync: Option<SyncRef>,
        #[serde(default)]
        root_motion: bool,
    },
    BlendSpace2D {
        x_param: String,
        y_param: String,
        samples: Vec<Sample2D>,
        #[serde(default)]
        smoothing: f32,
        #[serde(default)]
        sync: Option<SyncRef>,
        #[serde(default)]
        root_motion: bool,
    },
    Blend {
        a: usize,
        b: usize,
        #[serde(default)]
        alpha: f32,
        #[serde(default)]
        alpha_param: Option<String>,
    },
    Layered {
        base: usize,
        layers: Vec<LayerDef>,
    },
    Additive {
        base: usize,
        add: usize,
        #[serde(default = "one")]
        weight: f32,
        #[serde(default)]
        weight_param: Option<String>,
    },
    StateMachine(StateMachineDef),
    Slot {
        name: String,
        input: usize,
        #[serde(default)]
        mask: Option<MaskDef>,
    },
    Linked {
        layer: String,
        default: usize,
    },
    Inertialize {
        input: usize,
        #[serde(default = "default_halflife")]
        halflife: f32,
        #[serde(default)]
        trigger: Option<String>,
    },
    TwoBoneIk {
        input: usize,
        chain: [String; 3],
        target_param: String,
        #[serde(default)]
        pole_param: Option<String>,
        #[serde(default)]
        weight_param: Option<String>,
        #[serde(default = "one")]
        weight: f32,
    },
    ControlRig {
        input: usize,
        rig: ControlRigDef,
        /// `(effector name, vec3 parameter)` pairs (model-space targets).
        #[serde(default)]
        effectors: Vec<(String, String)>,
        #[serde(default)]
        poles: Vec<(String, String)>,
        #[serde(default)]
        full_body: bool,
        #[serde(default = "one")]
        weight: f32,
    },
    FootPlacement {
        input: usize,
        pelvis: String,
        left_leg: [String; 3],
        right_leg: [String; 3],
        /// Float parameters holding the ground height below each foot (model space).
        ground_left: String,
        ground_right: String,
        #[serde(default)]
        foot_height: f32,
        #[serde(default = "default_drop")]
        max_pelvis_drop: f32,
        #[serde(default = "one")]
        weight: f32,
    },
    AimOffset {
        input: usize,
        yaw_param: String,
        pitch_param: String,
        /// `(bone, weight)` distribution for the procedural aim.
        #[serde(default)]
        bones: Vec<(String, f32)>,
        #[serde(default = "default_aim")]
        max_yaw_deg: f32,
        #[serde(default = "default_aim")]
        max_pitch_deg: f32,
        /// Optional authored aim poses (additive clips at yaw/pitch in degrees); when present they
        /// replace the procedural aim.
        #[serde(default)]
        samples: Vec<Sample2D>,
        #[serde(default = "one")]
        weight: f32,
    },
    PoseAsset {
        input: usize,
        asset: String,
        /// `(pose name, driving curve or parameter name)`.
        drivers: Vec<(String, String)>,
    },
    SetCurve {
        input: usize,
        curve: String,
        param: String,
    },
    MotionMatch {
        database: String,
        velocity_param: String,
        #[serde(default)]
        facing_param: Option<String>,
        #[serde(default = "default_mm_interval")]
        search_interval: f32,
        #[serde(default = "default_halflife")]
        blend_halflife: f32,
    },
}

fn yes() -> bool {
    true
}
fn default_halflife() -> f32 {
    0.1
}
fn default_drop() -> f32 {
    0.3
}
fn default_aim() -> f32 {
    60.0
}
fn default_mm_interval() -> f32 {
    0.1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MontageSection {
    pub name: String,
    pub start: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MontageDef {
    pub name: String,
    pub clip: String,
    pub slot: String,
    #[serde(default = "default_blend")]
    pub blend_in: f32,
    #[serde(default = "default_blend")]
    pub blend_out: f32,
    #[serde(default = "one")]
    pub rate: f32,
    #[serde(default)]
    pub root_motion: bool,
    #[serde(default)]
    pub sections: Vec<MontageSection>,
    /// `(from section, to section)` branching (a section may link to itself to loop).
    #[serde(default)]
    pub links: Vec<(String, String)>,
    #[serde(default)]
    pub notifies: Vec<ClipNotify>,
}

fn default_blend() -> f32 {
    0.15
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseDef {
    pub name: String,
    pub clip: String,
    pub time: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PoseAssetDef {
    pub name: String,
    pub poses: Vec<PoseDef>,
    /// Pose blended against: weights add on top of this clip pose at `base_time`.
    #[serde(default)]
    pub additive_base: Option<PoseDef>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdditiveClipDef {
    pub name: String,
    pub source: String,
    #[serde(default)]
    pub reference: Option<String>,
    #[serde(default)]
    pub ref_time: f32,
    #[serde(default)]
    pub mesh_space: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LinkedLayerDef {
    pub layer: String,
    /// Named alternatives (e.g. per weapon) -> node.
    pub options: Vec<(String, usize)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveBinding {
    pub curve: String,
    #[serde(default)]
    pub scale: f32,
    #[serde(default)]
    pub bias: f32,
    /// Output name (gameplay parameter or material parameter).
    pub output: String,
}

/// A pose search database authored in the graph asset; built from its clips at load time.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionDbDef {
    pub name: String,
    pub clips: Vec<String>,
    /// Joint whose motion defines the trajectory (usually the hips).
    pub root_joint: String,
    /// Joints whose position and velocity are matched (feet, hands).
    pub bones: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimGraphAsset {
    pub name: String,
    #[serde(default)]
    pub version: u32,
    pub params: Vec<ParamDef>,
    pub nodes: Vec<NodeDef>,
    pub root: usize,
    #[serde(default)]
    pub montages: Vec<MontageDef>,
    #[serde(default)]
    pub pose_assets: Vec<PoseAssetDef>,
    #[serde(default)]
    pub additive_clips: Vec<AdditiveClipDef>,
    #[serde(default)]
    pub linked_layers: Vec<LinkedLayerDef>,
    #[serde(default)]
    pub bindings: Vec<CurveBinding>,
    #[serde(default)]
    pub motion_databases: Vec<MotionDbDef>,
}

impl AnimGraphAsset {
    pub const CURRENT_VERSION: u32 = 1;

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string_pretty(self).map_err(|e| e.to_string())
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let a: Self = serde_json::from_str(s).map_err(|e| format!("anim graph JSON: {e}"))?;
        if a.version > Self::CURRENT_VERSION {
            return Err(format!("anim graph version {} is newer than supported {}", a.version, Self::CURRENT_VERSION));
        }
        Ok(a)
    }
}

// ---------------------------------------------------------------------------------------------
// compiled form
// ---------------------------------------------------------------------------------------------

pub const MORPH_PREFIX: &str = "morph:";

#[derive(Clone, Debug)]
pub struct CSync {
    pub group: usize,
    pub role: SyncRole,
}

#[derive(Clone, Debug)]
pub struct CLayer {
    pub input: usize,
    pub mask: usize,
    pub weight: f32,
    pub wparam: Option<usize>,
    pub additive: bool,
}

#[derive(Clone, Debug)]
pub struct CTransition {
    pub from: Option<usize>,
    pub to: usize,
    pub conditions: Vec<CCond>,
    pub duration: f32,
    pub mode: TransitionMode,
    pub priority: i32,
    pub exit_time: Option<f32>,
}

#[derive(Clone, Debug)]
pub enum CCond {
    Param(usize, CmpOp, f32),
    Flag(usize, bool),
    Trigger(usize),
    Curve(usize, CmpOp, f32),
    StateTime(CmpOp, f32),
    NormalizedTime(CmpOp, f32),
    Notify(String),
    AnyOf(Vec<CCond>),
    Not(Box<CCond>),
}

#[derive(Clone, Debug)]
pub struct CSm {
    /// `(name, node)`; node `None` = conduit.
    pub states: Vec<(String, Option<usize>)>,
    pub transitions: Vec<CTransition>,
    pub entry: usize,
}

#[derive(Clone, Debug)]
pub struct Bs2Tri {
    pub tris: Vec<[usize; 3]>,
    pub pts: Vec<Vec2>,
    pub scale: Vec2,
}

/// Source of a pose weight: a parameter or a curve slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driver {
    Param(usize),
    Curve(usize),
}

#[derive(Clone, Debug)]
pub enum CNode {
    Clip { clip: usize, rate: f32, rate_param: Option<usize>, looping: bool, sync: Option<CSync>, start: f32 },
    Bs1 { param: usize, samples: Vec<(f32, usize)>, smooth: f32, sync: Option<CSync> },
    Bs2 { px: usize, py: usize, clips: Vec<usize>, tri: Bs2Tri, smooth: f32, sync: Option<CSync> },
    Blend { a: usize, b: usize, alpha: f32, alpha_param: Option<usize> },
    Layered { base: usize, layers: Vec<CLayer> },
    Additive { base: usize, add: usize, weight: f32, wparam: Option<usize> },
    Sm(CSm),
    Slot { slot: usize, input: usize, mask: Option<usize> },
    Linked { layer: usize, default: usize },
    Inertialize { input: usize, halflife: f32, trigger: Option<usize> },
    TwoBone { input: usize, bones: [usize; 3], target: usize, pole: Option<usize>, wparam: Option<usize>, weight: f32 },
    Rig { input: usize, rig: usize, eff: Vec<(String, usize)>, poles: Vec<(String, usize)>, full_body: bool, weight: f32 },
    Foot { input: usize, fp: FootPlacement, limits: [Vec<Option<JointLimit>>; 2], gl: usize, gr: usize, weight: f32 },
    Aim { input: usize, yaw: usize, pitch: usize, bones: Vec<usize>, weights: Vec<f32>, max_yaw: f32, max_pitch: f32, weight: f32 },
    PoseAsset { input: usize, asset: usize, drivers: Vec<(usize, Driver)> },
    SetCurve { input: usize, curve: usize, param: usize },
    MotionMatch { db: usize, clips: Vec<usize>, vel: usize, facing: Option<usize>, interval: f32, halflife: f32 },
}

#[derive(Clone, Debug)]
pub struct CMontageSection {
    pub name: String,
    pub start: f32,
    pub end: f32,
    pub next: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct CMontage {
    pub name: String,
    pub clip: usize,
    pub slot: usize,
    pub blend_in: f32,
    pub blend_out: f32,
    pub rate: f32,
    pub root_motion: bool,
    pub sections: Vec<CMontageSection>,
    pub notifies: Vec<ClipNotify>,
}

#[derive(Clone, Debug)]
pub struct CPoseAsset {
    pub name: String,
    /// per pose: local TRS
    pub poses: Vec<(String, Vec<JointPose>)>,
    pub base: Option<Vec<JointPose>>,
}

/// A linked layer slot: layer name, (option name, root node) choices, active node (`usize::MAX` = none).
pub type LinkedSlot = (String, Vec<(String, usize)>, usize);

/// Immutable compiled graph shared by all instances of one character type.
pub struct CompiledGraph {
    pub asset: AnimGraphAsset,
    pub nodes: Vec<CNode>,
    pub param_names: Vec<String>,
    pub param_kinds: Vec<ParamKind>,
    pub param_defaults: Vec<[f32; 3]>,
    pub clips: Vec<AuthoredClip>,
    /// For each clip, the curve-table slot of each of its curves.
    pub clip_curve_slots: Vec<Vec<usize>>,
    pub curve_names: Vec<String>,
    pub parents: Vec<i32>,
    pub order: Vec<usize>,
    pub joint_names: Vec<String>,
    pub rest: Vec<JointPose>,
    pub inverse_bind: Vec<Mat4>,
    pub masks: Vec<Vec<f32>>,
    pub sync_groups: Vec<String>,
    pub slots: Vec<String>,
    pub montages: Vec<CMontage>,
    pub linked: Vec<LinkedSlot>,
    pub rigs: Vec<CompiledRig>,
    pub topo: RigTopology,
    pub pose_assets: Vec<CPoseAsset>,
    pub search_dbs: Vec<Arc<PoseSearchDb>>,
    /// `(curve slot, ARKit channel)` for `morph:*` curves.
    pub morph_slots: Vec<(usize, usize)>,
    pub bindings: Vec<(usize, f32, f32, String)>,
    /// Depth of each node (for stable debug ordering) and parent links for tree validation.
    pub node_parent: Vec<Option<usize>>,
}

impl CompiledGraph {
    pub fn joint_count(&self) -> usize {
        self.parents.len()
    }
    pub fn param_index(&self, name: &str) -> Option<usize> {
        self.param_names.iter().position(|n| n == name)
    }
    pub fn joint_index(&self, name: &str) -> Option<usize> {
        self.joint_names.iter().position(|n| n == name)
    }
    pub fn curve_index(&self, name: &str) -> Option<usize> {
        self.curve_names.iter().position(|n| n == name)
    }
    pub fn clip_index(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }
}

/// Inputs the compiler needs besides the asset.
pub struct CompileInputs<'a> {
    pub skeleton: &'a Skeleton,
    pub clips: &'a [AuthoredClip],
    pub search_dbs: Vec<(String, Arc<PoseSearchDb>)>,
}

fn build_mask(def: &MaskDef, names: &[String], parents: &[i32], find: &dyn Fn(&str) -> Option<usize>) -> Result<Vec<f32>, String> {
    let n = names.len();
    let depth_under = |root: usize, j: usize| -> Option<u32> {
        let mut d = 0u32;
        let mut cur = j as i32;
        while cur >= 0 {
            if cur as usize == root {
                return Some(d);
            }
            cur = parents[cur as usize];
            d += 1;
        }
        None
    };
    let mut w: Vec<f32> = vec![if def.include.is_empty() { 1.0 } else { 0.0 }; n];
    for inc in &def.include {
        let r = find(inc).ok_or_else(|| format!("mask bone '{inc}' not in skeleton"))?;
        for (j, wj) in w.iter_mut().enumerate() {
            if let Some(d) = depth_under(r, j) {
                let v: f32 = if def.feather == 0 { 1.0 } else { ((d + 1) as f32 / (def.feather + 1) as f32).min(1.0) };
                *wj = wj.max(v);
            }
        }
    }
    for exc in &def.exclude {
        let r = find(exc).ok_or_else(|| format!("mask exclude bone '{exc}' not in skeleton"))?;
        for (j, wj) in w.iter_mut().enumerate() {
            if depth_under(r, j).is_some() {
                *wj = 0.0;
            }
        }
    }
    Ok(w)
}

fn triangulate(pts: &[Vec2]) -> Vec<[usize; 3]> {
    // Bowyer-Watson Delaunay triangulation.
    let n = pts.len();
    if n < 3 {
        return Vec::new();
    }
    let mut all: Vec<Vec2> = pts.to_vec();
    let (mut mn, mut mx) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for p in pts {
        mn = mn.min(*p);
        mx = mx.max(*p);
    }
    let d = (mx - mn).max_element().max(1.0e-3) * 20.0;
    let mid = (mn + mx) * 0.5;
    all.push(mid + Vec2::new(-d, -d));
    all.push(mid + Vec2::new(d, -d));
    all.push(mid + Vec2::new(0.0, d));
    let mut tris: Vec<[usize; 3]> = vec![[n, n + 1, n + 2]];
    let circum = |t: &[usize; 3], all: &[Vec2]| -> (Vec2, f32) {
        let (a, b, c) = (all[t[0]], all[t[1]], all[t[2]]);
        let dd = 2.0 * (a.x * (b.y - c.y) + b.x * (c.y - a.y) + c.x * (a.y - b.y));
        if dd.abs() < 1.0e-12 {
            return (a, f32::MAX);
        }
        let ux = ((a.length_squared()) * (b.y - c.y) + b.length_squared() * (c.y - a.y) + c.length_squared() * (a.y - b.y)) / dd;
        let uy = ((a.length_squared()) * (c.x - b.x) + b.length_squared() * (a.x - c.x) + c.length_squared() * (b.x - a.x)) / dd;
        let u = Vec2::new(ux, uy);
        (u, (a - u).length_squared())
    };
    for i in 0..n {
        let p = all[i];
        let mut bad = Vec::new();
        for (ti, t) in tris.iter().enumerate() {
            let (c, r2) = circum(t, &all);
            if (p - c).length_squared() <= r2 * (1.0 + 1.0e-6) {
                bad.push(ti);
            }
        }
        let mut edges: Vec<(usize, usize)> = Vec::new();
        for &ti in &bad {
            let t = tris[ti];
            for e in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let shared = bad.iter().any(|&tj| {
                    tj != ti && {
                        let u = tris[tj];
                        [(u[0], u[1]), (u[1], u[2]), (u[2], u[0])].iter().any(|&f| f == (e.1, e.0) || f == e)
                    }
                });
                if !shared {
                    edges.push(e);
                }
            }
        }
        for &ti in bad.iter().rev() {
            tris.swap_remove(ti);
        }
        for e in edges {
            tris.push([e.0, e.1, i]);
        }
    }
    tris.retain(|t| t.iter().all(|&v| v < n));
    tris
}

fn clip_variant(clips: &mut Vec<AuthoredClip>, base: &[AuthoredClip], idx: usize, root_motion: bool, cache: &mut HashMap<(usize, bool), usize>) -> usize {
    if let Some(&i) = cache.get(&(idx, root_motion)) {
        return i;
    }
    let mut c = base[idx].clone();
    c.root_motion.enabled = root_motion;
    clips.push(c);
    let i = clips.len() - 1;
    cache.insert((idx, root_motion), i);
    i
}

/// Compile an asset. Every unresolved name is a hard error that names the node.
pub fn compile_graph(asset: &AnimGraphAsset, inp: &CompileInputs<'_>) -> Result<CompiledGraph, String> {
    let skel = inp.skeleton;
    let (parents, order) = skeleton_order(skel);
    let joint_names: Vec<String> = skel.joints.iter().map(|j| j.name.clone()).collect();
    let find_bone = |n: &str| -> Option<usize> {
        joint_names.iter().position(|b| b == n).or_else(|| {
            let norm = crate::mixamo::normalize_mixamo_bone_name(n);
            joint_names.iter().position(|b| crate::mixamo::normalize_mixamo_bone_name(b) == norm)
        })
    };
    // clip library: base clips (with additive variants) first
    let mut base: Vec<AuthoredClip> = inp.clips.to_vec();
    for a in &asset.additive_clips {
        let src = base.iter().position(|c| c.name == a.source).ok_or_else(|| format!("additive clip '{}': source '{}' not found", a.name, a.source))?;
        let reference = match &a.reference {
            Some(r) => Some(base.iter().find(|c| &c.name == r).ok_or_else(|| format!("additive clip '{}': reference '{r}' not found", a.name))?.clone()),
            None => None,
        };
        let mut c = base[src].clone();
        c.name = a.name.clone();
        c.make_additive(reference.as_ref(), a.ref_time, if a.mesh_space { AdditiveSpace::Mesh } else { AdditiveSpace::Local });
        base.push(c);
    }
    let base_index = |name: &str, ctx: &str| -> Result<usize, String> { base.iter().position(|c| c.name == name).ok_or_else(|| format!("{ctx}: clip '{name}' not found")) };

    let mut curve_names: Vec<String> = Vec::new();
    fn slot_of(n: &str, names: &mut Vec<String>) -> usize {
        names.iter().position(|c| c == n).unwrap_or_else(|| {
            names.push(n.to_string());
            names.len() - 1
        })
    }
    fn cond_curves(c: &Condition, names: &mut Vec<String>) {
        match c {
            Condition::Curve { name, .. } => {
                slot_of(name, names);
            }
            Condition::AnyOf(v) => v.iter().for_each(|c| cond_curves(c, names)),
            Condition::Not(b) => cond_curves(b, names),
            _ => {}
        }
    }
    for c in &base {
        for cv in &c.curves {
            slot_of(&cv.name, &mut curve_names);
        }
    }
    for nd in &asset.nodes {
        match nd {
            NodeDef::SetCurve { curve, .. } => {
                slot_of(curve, &mut curve_names);
            }
            NodeDef::StateMachine(sm) => sm.transitions.iter().flat_map(|t| t.conditions.iter()).for_each(|c| cond_curves(c, &mut curve_names)),
            NodeDef::PoseAsset { drivers, .. } => {
                for (_, d) in drivers {
                    if !asset.params.iter().any(|p| &p.name == d) {
                        slot_of(d, &mut curve_names);
                    }
                }
            }
            _ => {}
        }
    }
    for b in &asset.bindings {
        slot_of(&b.curve, &mut curve_names);
    }
    let param_idx = |name: &str, ctx: &str| -> Result<usize, String> { asset.params.iter().position(|p| p.name == name).ok_or_else(|| format!("{ctx}: parameter '{name}' not declared")) };
    let mut clips: Vec<AuthoredClip> = Vec::new();
    let mut cache: HashMap<(usize, bool), usize> = HashMap::new();
    let mut sync_groups: Vec<String> = Vec::new();
    let mut sync_of = |s: &Option<SyncRef>| -> Option<CSync> {
        s.as_ref().map(|s| {
            let g = sync_groups.iter().position(|n| n == &s.group).unwrap_or_else(|| {
                sync_groups.push(s.group.clone());
                sync_groups.len() - 1
            });
            CSync { group: g, role: s.role }
        })
    };
    let mut masks: Vec<Vec<f32>> = Vec::new();
    let mut slots: Vec<String> = Vec::new();
    let mut rigs: Vec<CompiledRig> = Vec::new();
    let mut nodes: Vec<CNode> = Vec::with_capacity(asset.nodes.len());
    let mut linked_names: Vec<String> = Vec::new();
    let mut search_dbs: Vec<Arc<PoseSearchDb>> = Vec::new();
    let node_count = asset.nodes.len();
    let child_ok = |c: usize, ctx: &str| -> Result<usize, String> {
        if c >= node_count {
            Err(format!("{ctx}: child node {c} out of range"))
        } else {
            Ok(c)
        }
    };
    let add_mask = |def: &MaskDef, masks: &mut Vec<Vec<f32>>| -> Result<usize, String> {
        masks.push(build_mask(def, &joint_names, &parents, &find_bone)?);
        Ok(masks.len() - 1)
    };
    let mut extra_nodes: Vec<CNode> = Vec::new();

    for (ni, nd) in asset.nodes.iter().enumerate() {
        let ctx = format!("node {ni}");
        let cn = match nd {
            NodeDef::Clip { clip, rate, rate_param, looping, sync, root_motion, start_normalized } => {
                let bi = base_index(clip, &ctx)?;
                let ci = clip_variant(&mut clips, &base, bi, *root_motion, &mut cache);
                CNode::Clip {
                    clip: ci,
                    rate: *rate,
                    rate_param: rate_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
                    looping: *looping,
                    sync: sync_of(sync),
                    start: *start_normalized,
                }
            }
            NodeDef::BlendSpace1D { param, samples, smoothing, sync, root_motion } => {
                if samples.is_empty() {
                    return Err(format!("{ctx}: blend space has no samples"));
                }
                let mut s: Vec<(f32, usize)> = Vec::new();
                for smp in samples {
                    let bi = base_index(&smp.clip, &ctx)?;
                    s.push((smp.pos, clip_variant(&mut clips, &base, bi, *root_motion, &mut cache)));
                }
                s.sort_by(|a, b| a.0.total_cmp(&b.0));
                CNode::Bs1 { param: param_idx(param, &ctx)?, samples: s, smooth: *smoothing, sync: sync_of(sync) }
            }
            NodeDef::BlendSpace2D { x_param, y_param, samples, smoothing, sync, root_motion } => {
                if samples.is_empty() {
                    return Err(format!("{ctx}: blend space has no samples"));
                }
                let mut cl = Vec::new();
                let mut pts = Vec::new();
                for smp in samples {
                    let bi = base_index(&smp.clip, &ctx)?;
                    cl.push(clip_variant(&mut clips, &base, bi, *root_motion, &mut cache));
                    pts.push(Vec2::new(smp.x, smp.y));
                }
                let tri = make_bs2(&pts);
                CNode::Bs2 { px: param_idx(x_param, &ctx)?, py: param_idx(y_param, &ctx)?, clips: cl, tri, smooth: *smoothing, sync: sync_of(sync) }
            }
            NodeDef::Blend { a, b, alpha, alpha_param } => CNode::Blend {
                a: child_ok(*a, &ctx)?,
                b: child_ok(*b, &ctx)?,
                alpha: *alpha,
                alpha_param: alpha_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
            },
            NodeDef::Layered { base: b, layers } => {
                let mut cl = Vec::new();
                for l in layers {
                    cl.push(CLayer {
                        input: child_ok(l.input, &ctx)?,
                        mask: add_mask(&l.mask, &mut masks)?,
                        weight: l.weight,
                        wparam: l.weight_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
                        additive: l.additive,
                    });
                }
                CNode::Layered { base: child_ok(*b, &ctx)?, layers: cl }
            }
            NodeDef::Additive { base: b, add, weight, weight_param } => CNode::Additive {
                base: child_ok(*b, &ctx)?,
                add: child_ok(*add, &ctx)?,
                weight: *weight,
                wparam: weight_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
            },
            NodeDef::StateMachine(sm) => {
                let names: Vec<&str> = sm.states.iter().map(|s| s.name.as_str()).collect();
                let find = |n: &str| names.iter().position(|x| *x == n).ok_or_else(|| format!("{ctx}: state '{n}' not found"));
                let entry = find(&sm.entry)?;
                let mut states = Vec::new();
                for s in &sm.states {
                    states.push((s.name.clone(), s.node.map(|n| child_ok(n, &ctx)).transpose()?));
                }
                let mut trs = Vec::new();
                for t in &sm.transitions {
                    let mut conds = Vec::new();
                    for c in &t.conditions {
                        conds.push(compile_cond(c, asset, &curve_names, &ctx)?);
                    }
                    trs.push(CTransition {
                        from: t.from.as_deref().map(find).transpose()?,
                        to: find(&t.to)?,
                        conditions: conds,
                        duration: t.duration.max(0.0),
                        mode: t.mode,
                        priority: t.priority,
                        exit_time: t.exit_time,
                    });
                }
                CNode::Sm(CSm { states, transitions: trs, entry })
            }
            NodeDef::Slot { name, input, mask } => {
                let si = slots.iter().position(|s| s == name).unwrap_or_else(|| {
                    slots.push(name.clone());
                    slots.len() - 1
                });
                let m = match mask {
                    Some(m) => Some(add_mask(m, &mut masks)?),
                    None => None,
                };
                CNode::Slot { slot: si, input: child_ok(*input, &ctx)?, mask: m }
            }
            NodeDef::Linked { layer, default } => {
                let li = linked_names.iter().position(|s| s == layer).unwrap_or_else(|| {
                    linked_names.push(layer.clone());
                    linked_names.len() - 1
                });
                CNode::Linked { layer: li, default: child_ok(*default, &ctx)? }
            }
            NodeDef::Inertialize { input, halflife, trigger } => CNode::Inertialize {
                input: child_ok(*input, &ctx)?,
                halflife: halflife.max(1.0e-3),
                trigger: trigger.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
            },
            NodeDef::TwoBoneIk { input, chain, target_param, pole_param, weight_param, weight } => {
                let mut bones = [0usize; 3];
                for (k, b) in chain.iter().enumerate() {
                    bones[k] = find_bone(b).ok_or_else(|| format!("{ctx}: IK bone '{b}' not in skeleton"))?;
                }
                if parents[bones[1]] != bones[0] as i32 || parents[bones[2]] != bones[1] as i32 {
                    return Err(format!("{ctx}: IK chain must be root->mid->tip parent chain"));
                }
                CNode::TwoBone {
                    input: child_ok(*input, &ctx)?,
                    bones,
                    target: param_idx(target_param, &ctx)?,
                    pole: pole_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
                    wparam: weight_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
                    weight: *weight,
                }
            }
            NodeDef::ControlRig { input, rig, effectors, poles, full_body, weight } => {
                rigs.push(CompiledRig::compile(rig, skel).map_err(|e| format!("{ctx}: {e}"))?);
                let mut eff = Vec::new();
                for (e, p) in effectors {
                    eff.push((e.clone(), param_idx(p, &ctx)?));
                }
                let mut pol = Vec::new();
                for (e, p) in poles {
                    pol.push((e.clone(), param_idx(p, &ctx)?));
                }
                CNode::Rig { input: child_ok(*input, &ctx)?, rig: rigs.len() - 1, eff, poles: pol, full_body: *full_body, weight: *weight }
            }
            NodeDef::FootPlacement { input, pelvis, left_leg, right_leg, ground_left, ground_right, foot_height, max_pelvis_drop, weight } => {
                let pel = find_bone(pelvis).ok_or_else(|| format!("{ctx}: pelvis '{pelvis}' missing"))?;
                let mut legs: [Vec<usize>; 2] = [Vec::new(), Vec::new()];
                for (l, names) in [left_leg, right_leg].iter().enumerate() {
                    for b in names.iter() {
                        legs[l].push(find_bone(b).ok_or_else(|| format!("{ctx}: leg bone '{b}' missing"))?);
                    }
                }
                CNode::Foot {
                    input: child_ok(*input, &ctx)?,
                    fp: FootPlacement { pelvis: pel, legs, foot_height: *foot_height, max_pelvis_drop: *max_pelvis_drop },
                    limits: [vec![None, None, None], vec![None, None, None]],
                    gl: param_idx(ground_left, &ctx)?,
                    gr: param_idx(ground_right, &ctx)?,
                    weight: *weight,
                }
            }
            NodeDef::AimOffset { input, yaw_param, pitch_param, bones, max_yaw_deg, max_pitch_deg, samples, weight } => {
                let input = child_ok(*input, &ctx)?;
                if samples.is_empty() {
                    let mut bi = Vec::new();
                    let mut bw = Vec::new();
                    for (b, w) in bones {
                        bi.push(find_bone(b).ok_or_else(|| format!("{ctx}: aim bone '{b}' missing"))?);
                        bw.push(*w);
                    }
                    CNode::Aim {
                        input,
                        yaw: param_idx(yaw_param, &ctx)?,
                        pitch: param_idx(pitch_param, &ctx)?,
                        bones: bi,
                        weights: bw,
                        max_yaw: max_yaw_deg.to_radians(),
                        max_pitch: max_pitch_deg.to_radians(),
                        weight: *weight,
                    }
                } else {
                    // authored aim poses: additive blend space over (yaw, pitch) added on the input
                    let mut cl = Vec::new();
                    let mut pts = Vec::new();
                    for smp in samples {
                        let bi = base_index(&smp.clip, &ctx)?;
                        if !base[bi].is_additive() {
                            return Err(format!("{ctx}: aim sample '{}' must be an additive clip (declare it in additive_clips)", smp.clip));
                        }
                        cl.push(clip_variant(&mut clips, &base, bi, false, &mut cache));
                        pts.push(Vec2::new(smp.x, smp.y));
                    }
                    extra_nodes.push(CNode::Bs2 { px: param_idx(yaw_param, &ctx)?, py: param_idx(pitch_param, &ctx)?, clips: cl, tri: make_bs2(&pts), smooth: 0.0, sync: None });
                    let add_id = node_count + extra_nodes.len() - 1;
                    CNode::Additive { base: input, add: add_id, weight: *weight, wparam: None }
                }
            }
            NodeDef::PoseAsset { input, asset: pa, drivers } => {
                let ai = asset.pose_assets.iter().position(|p| &p.name == pa).ok_or_else(|| format!("{ctx}: pose asset '{pa}' not found"))?;
                let mut d = Vec::new();
                for (pose, driver) in drivers {
                    let pi = asset.pose_assets[ai].poses.iter().position(|p| &p.name == pose).ok_or_else(|| format!("{ctx}: pose '{pose}' not in asset '{pa}'"))?;
                    let di = match asset.params.iter().position(|p| &p.name == driver) {
                        Some(i) => Driver::Param(i),
                        None => Driver::Curve(slot_of(driver, &mut curve_names)),
                    };
                    d.push((pi, di));
                }
                CNode::PoseAsset { input: child_ok(*input, &ctx)?, asset: ai, drivers: d }
            }
            NodeDef::SetCurve { input, curve, param } => {
                CNode::SetCurve { input: child_ok(*input, &ctx)?, curve: slot_of(curve, &mut curve_names), param: param_idx(param, &ctx)? }
            }
            NodeDef::MotionMatch { database, velocity_param, facing_param, search_interval, blend_halflife } => {
                let db = inp.search_dbs.iter().find(|(n, _)| n == database).ok_or_else(|| format!("{ctx}: pose search database '{database}' not provided"))?;
                search_dbs.push(db.1.clone());
                let mut mm_clips = Vec::new();
                for name in &db.1.clip_names {
                    let bi = base_index(name, &ctx)?;
                    mm_clips.push(clip_variant(&mut clips, &base, bi, true, &mut cache));
                }
                CNode::MotionMatch {
                    db: search_dbs.len() - 1,
                    clips: mm_clips,
                    vel: param_idx(velocity_param, &ctx)?,
                    facing: facing_param.as_ref().map(|p| param_idx(p, &ctx)).transpose()?,
                    interval: *search_interval,
                    halflife: *blend_halflife,
                }
            }
        };
        nodes.push(cn);
    }
    nodes.extend(extra_nodes);
    if asset.root >= nodes.len() {
        return Err("root node out of range".into());
    }

    // variants used by montages and pose assets
    let mut montages = Vec::new();
    for m in &asset.montages {
        let bi = base_index(&m.clip, &format!("montage '{}'", m.name))?;
        let ci = clip_variant(&mut clips, &base, bi, m.root_motion, &mut cache);
        let slot = slots.iter().position(|s| s == &m.slot).unwrap_or_else(|| {
            slots.push(m.slot.clone());
            slots.len() - 1
        });
        let dur = clips[ci].duration;
        let mut secs: Vec<(String, f32)> = m.sections.iter().map(|s| (s.name.clone(), s.start)).collect();
        if secs.is_empty() {
            secs.push(("default".into(), 0.0));
        }
        secs.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut csec = Vec::new();
        for i in 0..secs.len() {
            let end = secs.get(i + 1).map_or(dur, |s| s.1);
            let link = m.links.iter().find(|(f, _)| f == &secs[i].0).map(|(_, t)| t.clone());
            let next = match link {
                Some(t) => Some(secs.iter().position(|s| s.0 == t).ok_or_else(|| format!("montage '{}': link target section '{t}' not found", m.name))?),
                None => (i + 1 < secs.len()).then_some(i + 1),
            };
            csec.push(CMontageSection { name: secs[i].0.clone(), start: secs[i].1, end, next });
        }
        let mut notifies = clips[ci].notifies.clone();
        notifies.extend(m.notifies.iter().cloned());
        montages.push(CMontage { name: m.name.clone(), clip: ci, slot, blend_in: m.blend_in.max(0.0), blend_out: m.blend_out.max(0.0), rate: m.rate, root_motion: m.root_motion, sections: csec, notifies });
    }
    let mut pose_assets = Vec::new();
    for pa in &asset.pose_assets {
        let mut poses = Vec::new();
        let sample = |pd: &PoseDef| -> Result<Vec<JointPose>, String> {
            let bi = base_index(&pd.clip, &format!("pose asset '{}'", pa.name))?;
            Ok((0..skel.joints.len()).map(|j| base[bi].sample_joint_raw(j, pd.time)).collect())
        };
        for p in &pa.poses {
            poses.push((p.name.clone(), sample(p)?));
        }
        let b = match &pa.additive_base {
            Some(pd) => Some(sample(pd)?),
            None => None,
        };
        pose_assets.push(CPoseAsset { name: pa.name.clone(), poses, base: b });
    }

    let clip_curve_slots: Vec<Vec<usize>> = clips.iter().map(|c| c.curves.iter().map(|cv| slot_of(&cv.name, &mut curve_names)).collect()).collect();
    let bindings: Vec<(usize, f32, f32, String)> = asset
        .bindings
        .iter()
        .map(|b| (slot_of(&b.curve, &mut curve_names), if b.scale == 0.0 { 1.0 } else { b.scale }, b.bias, b.output.clone()))
        .collect();
    let morph_slots: Vec<(usize, usize)> = curve_names
        .iter()
        .enumerate()
        .filter_map(|(i, n)| {
            let ch = n.strip_prefix(MORPH_PREFIX)?;
            crate::character_ai::FACS_CHANNELS.iter().position(|c| c.eq_ignore_ascii_case(ch)).map(|c| (i, c))
        })
        .collect();

    let mut linked: Vec<LinkedSlot> = linked_names.iter().map(|n| (n.clone(), Vec::new(), usize::MAX)).collect();
    for l in &asset.linked_layers {
        let li = linked.iter().position(|(n, _, _)| n == &l.layer).ok_or_else(|| format!("linked layer '{}' has no Linked node", l.layer))?;
        for (_, n) in &l.options {
            if *n >= nodes.len() {
                return Err(format!("linked layer '{}': option node {n} out of range", l.layer));
            }
        }
        linked[li].1 = l.options.clone();
    }
    for n in &nodes {
        if let CNode::Linked { layer, default } = n {
            linked[*layer].2 = *default;
        }
    }

    // tree validation: every node has at most one parent, no cycles
    let mut node_parent: Vec<Option<usize>> = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        for c in children_of(n, &linked) {
            if let Some(p) = node_parent[c] {
                return Err(format!("node {c} is used by both node {p} and node {i}: graphs must be trees (duplicate the node)"));
            }
            node_parent[c] = Some(i);
        }
    }
    {
        let mut seen = vec![false; nodes.len()];
        let mut stack = vec![asset.root];
        while let Some(n) = stack.pop() {
            if seen[n] {
                return Err(format!("cycle through node {n}"));
            }
            seen[n] = true;
            stack.extend(children_of(&nodes[n], &linked));
        }
    }

    Ok(CompiledGraph {
        asset: asset.clone(),
        nodes,
        param_names: asset.params.iter().map(|p| p.name.clone()).collect(),
        param_kinds: asset.params.iter().map(|p| p.kind).collect(),
        param_defaults: asset.params.iter().map(|p| p.default).collect(),
        clips,
        clip_curve_slots,
        curve_names,
        parents,
        order,
        joint_names,
        rest: skel.rest_poses(),
        inverse_bind: skel.inverse_bind_matrices.clone(),
        masks,
        sync_groups,
        slots,
        montages,
        linked,
        rigs,
        topo: RigTopology::new(skel),
        pose_assets,
        search_dbs,
        morph_slots,
        bindings,
        node_parent,
    })
}

fn make_bs2(pts: &[Vec2]) -> Bs2Tri {
    let (mut mn, mut mx) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
    for p in pts {
        mn = mn.min(*p);
        mx = mx.max(*p);
    }
    let scale = (mx - mn).max(Vec2::splat(1.0e-4));
    let norm: Vec<Vec2> = pts.iter().map(|p| *p / scale).collect();
    let mut tris = triangulate(&norm);
    if tris.is_empty() && norm.len() >= 3 {
        // collinear: fall back to a fan so evaluation still has triangles (degenerate = edges)
        tris = (1..norm.len() - 1).map(|i| [0, i, i + 1]).collect();
    }
    if tris.is_empty() && norm.len() == 2 {
        tris.push([0, 1, 1]);
    }
    if tris.is_empty() {
        tris.push([0, 0, 0]);
    }
    Bs2Tri { tris, pts: norm, scale }
}

fn compile_cond(c: &Condition, asset: &AnimGraphAsset, curves: &[String], ctx: &str) -> Result<CCond, String> {
    let p = |name: &str| asset.params.iter().position(|x| x.name == name).ok_or_else(|| format!("{ctx}: condition parameter '{name}' not declared"));
    Ok(match c {
        Condition::Param { name, op, value } => CCond::Param(p(name)?, *op, *value),
        Condition::Flag { name, value } => CCond::Flag(p(name)?, *value),
        Condition::Trigger { name } => CCond::Trigger(p(name)?),
        Condition::Curve { name, op, value } => CCond::Curve(curves.iter().position(|c| c == name).ok_or_else(|| format!("{ctx}: curve '{name}' unknown"))?, *op, *value),
        Condition::StateTime { op, seconds } => CCond::StateTime(*op, *seconds),
        Condition::NormalizedTime { op, value } => CCond::NormalizedTime(*op, *value),
        Condition::Notify { name } => CCond::Notify(name.clone()),
        Condition::AnyOf(v) => CCond::AnyOf(v.iter().map(|c| compile_cond(c, asset, curves, ctx)).collect::<Result<_, _>>()?),
        Condition::Not(b) => CCond::Not(Box::new(compile_cond(b, asset, curves, ctx)?)),
    })
}

/// Child node ids of a node (for tree validation and traversal).
pub fn children_of(n: &CNode, linked: &[LinkedSlot]) -> Vec<usize> {
    match n {
        CNode::Clip { .. } | CNode::Bs1 { .. } | CNode::Bs2 { .. } | CNode::MotionMatch { .. } => vec![],
        CNode::Blend { a, b, .. } => vec![*a, *b],
        CNode::Layered { base, layers } => std::iter::once(*base).chain(layers.iter().map(|l| l.input)).collect(),
        CNode::Additive { base, add, .. } => vec![*base, *add],
        CNode::Sm(sm) => sm.states.iter().filter_map(|s| s.1).collect(),
        CNode::Slot { input, .. }
        | CNode::Inertialize { input, .. }
        | CNode::TwoBone { input, .. }
        | CNode::Rig { input, .. }
        | CNode::Foot { input, .. }
        | CNode::Aim { input, .. }
        | CNode::PoseAsset { input, .. }
        | CNode::SetCurve { input, .. } => vec![*input],
        CNode::Linked { layer, default } => {
            let mut v = vec![*default];
            if let Some(l) = linked.get(*layer) {
                v.extend(l.1.iter().map(|o| o.1));
            }
            v.sort_unstable();
            v.dedup();
            v
        }
    }
}
