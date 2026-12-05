//! Control Rig: data-driven IK and full-body solve over real skeletons.
//!
//! A [`ControlRigDef`] names bone chains, limits, effectors, controls and an optional full-body
//! IK setup. It is serialisable data that is resolved against a [`Skeleton`] into a
//! [`CompiledRig`], which solves directly on a graph [`Pose`] (local-space TRS, model-space
//! solves). Nothing here knows about any particular skeleton: chains are lists of bone *names*.
//!
//! Solvers: analytic two-bone with pole vector, CCD and FABRIK with per-joint Euler limits,
//! multi-effector full-body IK (limbs + spine, pelvis participation), foot placement and aim
//! distribution. The legacy [`ControlRig`] (standalone preset rig used by the host tool and the
//! studio panel) is a thin facade over the same FABRIK solver; its limb chains are derived from
//! the joint hierarchy and bone names, not from hard-coded bone indices.

use crate::anim_clip::Pose;
use crate::animation::Skeleton;
use crate::metahuman::{CharacterDna, SynthesizedCharacter};
use glam::{EulerRot, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// data definitions
// ---------------------------------------------------------------------------------------------

/// Euler (XYZ, degrees) range of a joint relative to its rest rotation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct JointLimit {
    pub min_deg: [f32; 3],
    pub max_deg: [f32; 3],
}

impl JointLimit {
    pub fn hinge_x(min: f32, max: f32) -> Self {
        Self { min_deg: [min, -2.0, -2.0], max_deg: [max, 2.0, 2.0] }
    }
    /// Hinge about the local Y axis (arms in a T-pose bend about Y); other axes get a small slack.
    pub fn hinge_y(min: f32, max: f32) -> Self {
        Self { min_deg: [-2.0, min, -2.0], max_deg: [2.0, max, 2.0] }
    }
    pub fn ball(deg: f32) -> Self {
        Self { min_deg: [-deg; 3], max_deg: [deg; 3] }
    }
    pub fn clamp(&self, rest: Quat, local: Quat) -> Quat {
        let rel = rest.inverse() * local;
        let (x, y, z) = rel.to_euler(EulerRot::XYZ);
        let c = |v: f32, i: usize| v.clamp(self.min_deg[i].to_radians(), self.max_deg[i].to_radians());
        (rest * Quat::from_euler(EulerRot::XYZ, c(x, 0), c(y, 1), c(z, 2))).normalize()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigChainDef {
    pub name: String,
    /// Bone names from the chain root to the tip.
    pub bones: Vec<String>,
    /// Optional limits per bone (same length as `bones` or empty).
    #[serde(default)]
    pub limits: Vec<Option<JointLimit>>,
    /// Per-bone stiffness 0..1 (how much a joint resists being moved by full-body solves).
    #[serde(default)]
    pub stiffness: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SolverKind {
    #[default]
    TwoBone,
    Ccd,
    Fabrik,
}

fn one() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigEffectorDef {
    pub name: String,
    pub chain: String,
    #[serde(default)]
    pub solver: SolverKind,
    /// Name of the pole target (model-space position) used to pick the bend direction.
    #[serde(default)]
    pub pole: Option<String>,
    #[serde(default = "one")]
    pub weight: f32,
    /// Match the tip orientation to the target rotation.
    #[serde(default)]
    pub match_rotation: bool,
}

fn half() -> f32 {
    0.5
}
fn default_iters() -> u32 {
    8
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FbikDef {
    /// Pelvis / root bone moved to help limbs reach.
    pub pelvis: String,
    /// Optional spine chain (pelvis to head) solved toward the effector named `spine_effector`.
    #[serde(default)]
    pub spine_chain: Option<String>,
    #[serde(default)]
    pub spine_effector: Option<String>,
    /// How much of the unreached distance moves the pelvis (0..1).
    #[serde(default = "half")]
    pub pelvis_influence: f32,
    #[serde(default = "default_iters")]
    pub iterations: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ControlSpace {
    #[default]
    Parent,
    Model,
}

/// A control: an animator handle bound to a bone in a given space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlDef {
    pub name: String,
    pub bone: String,
    #[serde(default)]
    pub space: ControlSpace,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlRigDef {
    pub name: String,
    pub chains: Vec<RigChainDef>,
    pub effectors: Vec<RigEffectorDef>,
    #[serde(default)]
    pub controls: Vec<ControlDef>,
    #[serde(default)]
    pub fbik: Option<FbikDef>,
}

impl ControlRigDef {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        serde_json::from_str(s).map_err(|e| e.to_string())
    }

    /// Humanoid rig definition from canonical Mixamo-style bone names. Limits are anatomical
    /// defaults; every name is data and can be edited or replaced per character.
    pub fn humanoid() -> Self {
        let chain = |name: &str, bones: &[&str], limits: Vec<Option<JointLimit>>, stiffness: Vec<f32>| RigChainDef {
            name: name.into(),
            bones: bones.iter().map(|b| (*b).to_string()).collect(),
            limits,
            stiffness,
        };
        let leg_lim = vec![Some(JointLimit { min_deg: [-120.0, -45.0, -45.0], max_deg: [60.0, 45.0, 45.0] }), Some(JointLimit::hinge_x(0.0, 150.0)), None];
        // T-pose arms run along X, so the elbow flexes about Y; the sign differs per side.
        let arm_lim_l = vec![Some(JointLimit::ball(120.0)), Some(JointLimit::hinge_y(0.0, 150.0)), None];
        let arm_lim_r = vec![Some(JointLimit::ball(120.0)), Some(JointLimit::hinge_y(-150.0, 0.0)), None];
        Self {
            name: "humanoid".into(),
            chains: vec![
                chain("leg_l", &["LeftUpLeg", "LeftLeg", "LeftFoot"], leg_lim.clone(), vec![]),
                chain("leg_r", &["RightUpLeg", "RightLeg", "RightFoot"], leg_lim, vec![]),
                chain("arm_l", &["LeftArm", "LeftForeArm", "LeftHand"], arm_lim_l, vec![]),
                chain("arm_r", &["RightArm", "RightForeArm", "RightHand"], arm_lim_r, vec![]),
                chain(
                    "spine",
                    &["Hips", "Spine", "Spine2", "Neck", "Head"],
                    vec![None, Some(JointLimit::ball(35.0)), Some(JointLimit::ball(35.0)), Some(JointLimit::ball(45.0)), None],
                    vec![0.0, 0.3, 0.3, 0.1, 0.0],
                ),
            ],
            effectors: ["leg_l", "leg_r", "arm_l", "arm_r"]
                .iter()
                .map(|c| RigEffectorDef { name: format!("{c}_ik"), chain: (*c).into(), solver: SolverKind::TwoBone, pole: Some(format!("{c}_pole")), weight: 1.0, match_rotation: false })
                .chain(std::iter::once(RigEffectorDef { name: "head_ik".into(), chain: "spine".into(), solver: SolverKind::Fabrik, pole: None, weight: 1.0, match_rotation: false }))
                .collect(),
            controls: vec![ControlDef { name: "pelvis_ctl".into(), bone: "Hips".into(), space: ControlSpace::Model }],
            fbik: Some(FbikDef { pelvis: "Hips".into(), spine_chain: Some("spine".into()), spine_effector: Some("head_ik".into()), pelvis_influence: 0.6, iterations: 8 }),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// chain kinematics
// ---------------------------------------------------------------------------------------------

/// Shared skeleton topology for solving.
#[derive(Clone, Debug)]
pub struct RigTopology {
    pub parents: Vec<i32>,
    pub order: Vec<usize>,
    pub names: Vec<String>,
    pub rest: Vec<crate::animation::JointPose>,
}

impl RigTopology {
    pub fn new(skel: &Skeleton) -> Self {
        let (parents, order) = crate::anim_clip::skeleton_order(skel);
        Self { parents, order, names: skel.joints.iter().map(|j| j.name.clone()).collect(), rest: skel.rest_poses() }
    }

    pub fn find(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|n| n == name).or_else(|| {
            let norm = crate::mixamo::normalize_mixamo_bone_name(name);
            self.names.iter().position(|n| crate::mixamo::normalize_mixamo_bone_name(n) == norm)
        })
    }

    pub fn world(&self, pose: &Pose, j: usize) -> Mat4 {
        let mut stack = [0usize; 64];
        let mut n = 0;
        let mut cur = j as i32;
        while cur >= 0 && n < 64 {
            stack[n] = cur as usize;
            n += 1;
            cur = self.parents[cur as usize];
        }
        let mut m = Mat4::IDENTITY;
        for k in (0..n).rev() {
            let i = stack[k];
            m *= Mat4::from_scale_rotation_translation(pose.s[i], pose.r[i], pose.t[i]);
        }
        m
    }

    pub fn world_pos(&self, pose: &Pose, j: usize) -> Vec3 {
        self.world(pose, j).w_axis.truncate()
    }

    pub fn parent_world_rot(&self, pose: &Pose, j: usize) -> Quat {
        let mut q = Quat::IDENTITY;
        let mut stack = [0usize; 64];
        let mut n = 0;
        let mut cur = self.parents[j];
        while cur >= 0 && n < 64 {
            stack[n] = cur as usize;
            n += 1;
            cur = self.parents[cur as usize];
        }
        for k in (0..n).rev() {
            q *= pose.r[stack[k]];
        }
        q
    }
}

/// A chain resolved to joint indices plus limits.
#[derive(Clone, Debug)]
pub struct ResolvedChain {
    pub name: String,
    pub bones: Vec<usize>,
    pub limits: Vec<Option<JointLimit>>,
    pub stiffness: Vec<f32>,
}

/// Forward-kinematics state of one chain.
struct ChainFk {
    origin_pos: Vec3,
    origin_rot: Quat,
    local_rot: Vec<Quat>,
    /// translation of bone i in the frame of bone i-1 (index 0: in the origin frame)
    off: Vec<Vec3>,
    pos: Vec<Vec3>,
    rot: Vec<Quat>,
}

impl ChainFk {
    fn from_pose(topo: &RigTopology, pose: &Pose, bones: &[usize]) -> Self {
        let root = bones[0];
        let pm = if topo.parents[root] >= 0 { topo.world(pose, topo.parents[root] as usize) } else { Mat4::IDENTITY };
        let (_, origin_rot, origin_pos) = pm.to_scale_rotation_translation();
        let mut fk = Self {
            origin_pos,
            origin_rot,
            local_rot: bones.iter().map(|&b| pose.r[b]).collect(),
            off: bones.iter().map(|&b| pose.t[b]).collect(),
            pos: vec![Vec3::ZERO; bones.len()],
            rot: vec![Quat::IDENTITY; bones.len()],
        };
        fk.forward();
        fk
    }

    fn forward(&mut self) {
        let mut p = self.origin_pos;
        let mut q = self.origin_rot;
        for i in 0..self.local_rot.len() {
            p += q * self.off[i];
            q = (q * self.local_rot[i]).normalize();
            self.pos[i] = p;
            self.rot[i] = q;
        }
    }

    fn parent_rot(&self, i: usize) -> Quat {
        if i == 0 {
            self.origin_rot
        } else {
            self.rot[i - 1]
        }
    }

    /// Re-aim joints so the chain's bones pass through `target` positions (tip orientation kept).
    fn aim_at_positions(&mut self, target: &[Vec3], limits: &[Option<JointLimit>], rest: &[Quat]) {
        let n = self.local_rot.len();
        let tip_world = self.rot[n - 1];
        let mut parent_q = self.origin_rot;
        for i in 0..n - 1 {
            let q_i = (parent_q * self.local_rot[i]).normalize();
            let child_dir_old = q_i * self.off[i + 1];
            let want = target[i + 1] - target[i];
            if child_dir_old.length_squared() > 1.0e-12 && want.length_squared() > 1.0e-12 {
                let delta = Quat::from_rotation_arc(child_dir_old.normalize(), want.normalize());
                let q_new = (delta * q_i).normalize();
                let mut l = (parent_q.inverse() * q_new).normalize();
                if let Some(Some(lim)) = limits.get(i) {
                    l = lim.clamp(rest[i], l);
                }
                self.local_rot[i] = l;
            }
            parent_q = (parent_q * self.local_rot[i]).normalize();
        }
        self.local_rot[n - 1] = (parent_q.inverse() * tip_world).normalize();
        self.forward();
    }

    fn write_back(&self, pose: &mut Pose, bones: &[usize], weight: f32) {
        for (i, &b) in bones.iter().enumerate() {
            pose.r[b] = pose.r[b].slerp(self.local_rot[i], weight.clamp(0.0, 1.0)).normalize();
        }
    }
}

/// Direction in which the middle joint of a 3-bone chain protrudes when the chain flexes within
/// its hinge limit (knee forward, elbow back). `None` when the mid joint is not a clear hinge.
fn hinge_bend_hint(fk: &ChainFk, limits: &[Option<JointLimit>], rest: &[Quat]) -> Option<Vec3> {
    let lim = limits.get(1).copied().flatten()?;
    let range = |i: usize| lim.max_deg[i] - lim.min_deg[i];
    let axis = (0..3).max_by(|&a, &b| range(a).total_cmp(&range(b)))?;
    if range(axis) < 30.0 || (0..3).any(|i| i != axis && range(i) > 10.0) {
        return None;
    }
    let sign = if lim.max_deg[axis] >= -lim.min_deg[axis] { 1.0 } else { -1.0 };
    let mut unit = Vec3::ZERO;
    unit[axis] = 1.0;
    let axis_world = fk.rot[0] * (rest[1] * unit);
    let moved = axis_world.cross(fk.pos[2] - fk.pos[1]) * sign;
    (-moved).try_normalize()
}

fn clamp_all(fk: &mut ChainFk, limits: &[Option<JointLimit>], rest: &[Quat]) {
    let mut changed = false;
    for (i, rest_i) in rest.iter().enumerate().take(fk.local_rot.len()) {
        if let Some(Some(l)) = limits.get(i) {
            let c = l.clamp(*rest_i, fk.local_rot[i]);
            if c.dot(fk.local_rot[i]).abs() < 0.999_999 {
                fk.local_rot[i] = c;
                changed = true;
            }
        }
    }
    if changed {
        fk.forward();
    }
}

/// Analytic two-bone solve on positions: returns the new middle joint and tip positions.
pub fn two_bone_positions(root: Vec3, mid: Vec3, tip: Vec3, target: Vec3, pole: Option<Vec3>) -> (Vec3, Vec3) {
    let l1 = (mid - root).length().max(1.0e-5);
    let l2 = (tip - mid).length().max(1.0e-5);
    let to_t = target - root;
    let dist = to_t.length().min((l1 + l2) * 0.9999).max((l1 - l2).abs() + 1.0e-4);
    let dir = to_t.try_normalize().unwrap_or(Vec3::Y);
    let cos_a = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
    let along = l1 * cos_a;
    let h = (l1 * l1 - along * along).max(0.0).sqrt();
    let pole_dir = match pole {
        Some(p) => p - root,
        None => mid - root,
    };
    let bend = (pole_dir - dir * pole_dir.dot(dir)).try_normalize().unwrap_or_else(|| dir.any_orthonormal_vector());
    (root + dir * along + bend * h, root + dir * dist)
}

/// FABRIK on positions with a fixed root. Returns the residual distance of the tip to `target`.
pub fn fabrik_positions(pts: &mut [Vec3], target: Vec3, iterations: u32) -> f32 {
    let n = pts.len();
    if n < 2 {
        return 0.0;
    }
    let lengths: Vec<f32> = pts.windows(2).map(|w| w[0].distance(w[1]).max(1.0e-5)).collect();
    let root = pts[0];
    let total: f32 = lengths.iter().sum();
    if root.distance(target) >= total {
        let dir = (target - root).try_normalize().unwrap_or(Vec3::Y);
        for i in 1..n {
            pts[i] = pts[i - 1] + dir * lengths[i - 1];
        }
        return pts[n - 1].distance(target);
    }
    for _ in 0..iterations.max(1) {
        pts[n - 1] = target;
        for i in (0..n - 1).rev() {
            let d = (pts[i] - pts[i + 1]).try_normalize().unwrap_or(Vec3::Y);
            pts[i] = pts[i + 1] + d * lengths[i];
        }
        pts[0] = root;
        for i in 1..n {
            let d = (pts[i] - pts[i - 1]).try_normalize().unwrap_or(Vec3::Y);
            pts[i] = pts[i - 1] + d * lengths[i - 1];
        }
        if pts[n - 1].distance(target) < 1.0e-4 {
            break;
        }
    }
    pts[n - 1].distance(target)
}

// ---------------------------------------------------------------------------------------------
// compiled rig
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct RigTargets {
    /// Effector name -> model-space position.
    pub pos: HashMap<String, Vec3>,
    pub rot: HashMap<String, Quat>,
    /// Pole positions (model space), keyed by pole name.
    pub poles: HashMap<String, Vec3>,
    pub weights: HashMap<String, f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigSolveStats {
    pub max_error_m: f32,
    pub iterations: u32,
}

#[derive(Clone, Debug)]
pub struct CompiledRig {
    pub def: ControlRigDef,
    pub topo: RigTopology,
    pub chains: Vec<ResolvedChain>,
    pub pelvis: Option<usize>,
    pub controls: Vec<(String, usize, ControlSpace)>,
}

impl CompiledRig {
    pub fn compile(def: &ControlRigDef, skel: &Skeleton) -> Result<Self, String> {
        let topo = RigTopology::new(skel);
        let mut chains = Vec::new();
        for c in &def.chains {
            let mut bones = Vec::new();
            for b in &c.bones {
                bones.push(topo.find(b).ok_or_else(|| format!("rig '{}' chain '{}': bone '{b}' not in skeleton", def.name, c.name))?);
            }
            for w in bones.windows(2) {
                if topo.parents[w[1]] != w[0] as i32 {
                    return Err(format!("rig chain '{}': '{}' is not a child of '{}'", c.name, topo.names[w[1]], topo.names[w[0]]));
                }
            }
            let mut limits = c.limits.clone();
            limits.resize(bones.len(), None);
            let mut stiffness = c.stiffness.clone();
            stiffness.resize(bones.len(), 0.0);
            chains.push(ResolvedChain { name: c.name.clone(), bones, limits, stiffness });
        }
        for e in &def.effectors {
            if !chains.iter().any(|c| c.name == e.chain) {
                return Err(format!("effector '{}' references unknown chain '{}'", e.name, e.chain));
            }
        }
        let pelvis = match &def.fbik {
            Some(f) => Some(topo.find(&f.pelvis).ok_or_else(|| format!("fbik pelvis '{}' not in skeleton", f.pelvis))?),
            None => None,
        };
        let mut controls = Vec::new();
        for c in &def.controls {
            controls.push((c.name.clone(), topo.find(&c.bone).ok_or_else(|| format!("control '{}' bone '{}' missing", c.name, c.bone))?, c.space));
        }
        Ok(Self { def: def.clone(), topo, chains, pelvis, controls })
    }

    pub fn chain(&self, name: &str) -> Option<&ResolvedChain> {
        self.chains.iter().find(|c| c.name == name)
    }

    /// Solve one effector; returns the remaining tip-to-target distance.
    pub fn solve_effector(&self, pose: &mut Pose, e: &RigEffectorDef, targets: &RigTargets, iterations: u32) -> f32 {
        let Some(&target) = targets.pos.get(&e.name) else { return 0.0 };
        let w = e.weight * targets.weights.get(&e.name).copied().unwrap_or(1.0);
        if w <= 1.0e-4 {
            return 0.0;
        }
        let Some(chain) = self.chain(&e.chain) else { return 0.0 };
        let bones = &chain.bones;
        let n = bones.len();
        if n < 2 {
            return 0.0;
        }
        let rest: Vec<Quat> = bones.iter().map(|&b| self.topo.rest[b].rotation).collect();
        let mut fk = ChainFk::from_pose(&self.topo, pose, bones);
        let tip_world_rot = fk.rot[n - 1];
        let pole = e.pole.as_ref().and_then(|p| targets.poles.get(p)).copied();
        let hint = if n == 3 { hinge_bend_hint(&fk, &chain.limits, &rest) } else { None };
        match e.solver {
            // a hinged three-bone chain has a unique two-segment solution, so FABRIK on it is the
            // analytic solve in the hinge's plane
            SolverKind::TwoBone | SolverKind::Fabrik if n == 3 && (e.solver == SolverKind::TwoBone || hint.is_some()) => {
                let pole = pole.or_else(|| hint.map(|h| fk.pos[0] + h));
                let (m, t) = two_bone_positions(fk.pos[0], fk.pos[1], fk.pos[2], target, pole);
                let tp = [fk.pos[0], m, t];
                fk.aim_at_positions(&tp, &chain.limits, &rest);
            }
            SolverKind::Ccd => {
                for _ in 0..iterations.max(1) {
                    for i in (0..n - 1).rev() {
                        let tip = fk.pos[n - 1];
                        let jp = fk.pos[i];
                        if let (Some(a), Some(b)) = ((tip - jp).try_normalize(), (target - jp).try_normalize()) {
                            let q_new = (Quat::from_rotation_arc(a, b) * fk.rot[i]).normalize();
                            let l = (fk.parent_rot(i).inverse() * q_new).normalize();
                            fk.local_rot[i] = match chain.limits[i] {
                                Some(lim) => lim.clamp(rest[i], l),
                                None => l,
                            };
                            fk.forward();
                        }
                    }
                    if fk.pos[n - 1].distance(target) < 1.0e-3 {
                        break;
                    }
                }
            }
            _ => {
                let mut pts = fk.pos.clone();
                for _ in 0..iterations.clamp(1, 12) {
                    fabrik_positions(&mut pts, target, 3);
                    fk.aim_at_positions(&pts, &chain.limits, &rest);
                    pts.clone_from(&fk.pos);
                }
            }
        }
        clamp_all(&mut fk, &chain.limits, &rest);
        let tip_local = match (e.match_rotation, targets.rot.get(&e.name)) {
            (true, Some(&tr)) => (fk.parent_rot(n - 1).inverse() * tr).normalize(),
            _ => (fk.parent_rot(n - 1).inverse() * tip_world_rot).normalize(),
        };
        fk.local_rot[n - 1] = tip_local;
        fk.forward();
        fk.write_back(pose, bones, w);
        self.topo.world_pos(pose, bones[n - 1]).distance(target)
    }

    /// Solve every effector independently (no pelvis participation).
    pub fn solve(&self, pose: &mut Pose, targets: &RigTargets, iterations: u32) -> RigSolveStats {
        let mut max_err = 0.0f32;
        for e in &self.def.effectors {
            max_err = max_err.max(self.solve_effector(pose, e, targets, iterations));
        }
        RigSolveStats { max_error_m: max_err, iterations }
    }

    /// Full-body IK: limb effectors, spine/head effector, and pelvis translation relieving
    /// unreachable limb targets. Joint limits and per-bone stiffness apply.
    pub fn solve_full_body(&self, pose: &mut Pose, targets: &RigTargets) -> RigSolveStats {
        let (Some(fb), Some(pelvis)) = (&self.def.fbik, self.pelvis) else {
            return self.solve(pose, targets, 8);
        };
        let iters = fb.iterations.clamp(1, 32);
        let mut max_err = 0.0f32;
        let mut done = 0;
        for _ in 0..iters {
            done += 1;
            max_err = 0.0;
            let mut residual = Vec3::ZERO;
            let mut wsum = 0.0f32;
            for e in &self.def.effectors {
                if Some(&e.name) == fb.spine_effector.as_ref() {
                    continue;
                }
                max_err = max_err.max(self.solve_effector(pose, e, targets, 4));
                if let (Some(&t), Some(c)) = (targets.pos.get(&e.name), self.chain(&e.chain)) {
                    let tip = self.topo.world_pos(pose, *c.bones.last().unwrap());
                    let w = e.weight * targets.weights.get(&e.name).copied().unwrap_or(1.0);
                    residual += (t - tip) * w;
                    wsum += w;
                }
            }
            if wsum > 0.0 {
                let stiff = fb
                    .spine_chain
                    .as_ref()
                    .and_then(|n| self.chain(n))
                    .and_then(|c| c.stiffness.first().copied())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let shift = residual / wsum * fb.pelvis_influence * (1.0 - stiff);
                let pr = self.topo.parent_world_rot(pose, pelvis);
                pose.t[pelvis] += pr.inverse() * shift;
            }
            if let (Some(sc), Some(se)) = (&fb.spine_chain, &fb.spine_effector) {
                if let Some(e) = self.def.effectors.iter().find(|e| &e.name == se && e.chain == *sc) {
                    max_err = max_err.max(self.solve_effector(pose, e, targets, 4));
                }
            }
            if max_err < 1.0e-3 {
                break;
            }
        }
        RigSolveStats { max_error_m: max_err, iterations: done }
    }

    /// Forward solve: write control transforms (position, rotation) into the pose.
    pub fn controls_to_pose(&self, pose: &mut Pose, values: &HashMap<String, (Vec3, Quat)>) {
        for (name, bone, space) in &self.controls {
            let Some(&(p, q)) = values.get(name) else { continue };
            match space {
                ControlSpace::Parent => {
                    pose.t[*bone] = p;
                    pose.r[*bone] = q;
                }
                ControlSpace::Model => {
                    let pm = if self.topo.parents[*bone] >= 0 { self.topo.world(pose, self.topo.parents[*bone] as usize) } else { Mat4::IDENTITY };
                    let (_, r, t) = (pm.inverse() * Mat4::from_rotation_translation(q, p)).to_scale_rotation_translation();
                    pose.t[*bone] = t;
                    pose.r[*bone] = r;
                }
            }
        }
    }

    /// Backward solve: read control values from a pose (to key a rig from an existing pose).
    pub fn pose_to_controls(&self, pose: &Pose) -> HashMap<String, (Vec3, Quat)> {
        self.controls
            .iter()
            .map(|(name, bone, space)| {
                let v = match space {
                    ControlSpace::Parent => (pose.t[*bone], pose.r[*bone]),
                    ControlSpace::Model => {
                        let (_, r, t) = self.topo.world(pose, *bone).to_scale_rotation_translation();
                        (t, r)
                    }
                };
                (name.clone(), v)
            })
            .collect()
    }
}

/// Two-bone IK on any root -> mid -> tip parent chain; returns the remaining tip distance.
pub fn solve_two_bone_chain(topo: &RigTopology, pose: &mut Pose, bones: [usize; 3], target: Vec3, pole: Option<Vec3>, weight: f32, limits: &[Option<JointLimit>]) -> f32 {
    let rest: Vec<Quat> = bones.iter().map(|&b| topo.rest[b].rotation).collect();
    let mut fk = ChainFk::from_pose(topo, pose, &bones);
    let tip_rot = fk.rot[2];
    let (m, t) = two_bone_positions(fk.pos[0], fk.pos[1], fk.pos[2], target, pole);
    fk.aim_at_positions(&[fk.pos[0], m, t], limits, &rest);
    fk.local_rot[2] = (fk.parent_rot(2).inverse() * tip_rot).normalize();
    fk.forward();
    fk.write_back(pose, &bones, weight);
    topo.world_pos(pose, bones[2]).distance(target)
}

/// Foot placement: lowers the pelvis to the lowest required foot height and plants both feet on
/// their own ground heights with two-bone leg IK. `ground` are model-space heights of the ground
/// below each foot; `foot_height` is the ankle height above the sole.
#[derive(Clone, Debug)]
pub struct FootPlacement {
    pub pelvis: usize,
    pub legs: [Vec<usize>; 2],
    pub foot_height: f32,
    pub max_pelvis_drop: f32,
}

impl FootPlacement {
    /// Returns the worst remaining ankle-height error.
    pub fn solve(&self, topo: &RigTopology, pose: &mut Pose, ground: [f32; 2], weight: f32, limits: [&[Option<JointLimit>]; 2]) -> f32 {
        let feet = [topo.world_pos(pose, self.legs[0][2]).y, topo.world_pos(pose, self.legs[1][2]).y];
        let desired = [ground[0] + self.foot_height, ground[1] + self.foot_height];
        // The pelvis drops by the most negative foot offset so the lower leg can still reach the ground.
        let need = ((desired[0] - feet[0]).min(desired[1] - feet[1])).min(0.0).max(-self.max_pelvis_drop) * weight;
        let pr = topo.parent_world_rot(pose, self.pelvis);
        pose.t[self.pelvis] += pr.inverse() * Vec3::new(0.0, need, 0.0);
        let mut worst = 0.0f32;
        for l in 0..2 {
            let bones = &self.legs[l];
            let rest: Vec<Quat> = bones.iter().map(|&b| topo.rest[b].rotation).collect();
            let mut fk = ChainFk::from_pose(topo, pose, bones);
            let cur = fk.pos[2];
            let target = cur.lerp(Vec3::new(cur.x, desired[l], cur.z), weight);
            let tip_rot = fk.rot[2];
            let (m, t) = two_bone_positions(fk.pos[0], fk.pos[1], fk.pos[2], target, None);
            let tp = [fk.pos[0], m, t];
            fk.aim_at_positions(&tp, limits[l], &rest);
            fk.local_rot[2] = (fk.parent_rot(2).inverse() * tip_rot).normalize();
            fk.forward();
            fk.write_back(pose, bones, 1.0);
            worst = worst.max((topo.world_pos(pose, bones[2]).y - target.y).abs());
        }
        worst
    }
}

/// Aim: distribute a yaw/pitch aim over a spine chain with per-bone weights and limits.
#[allow(clippy::too_many_arguments)]
pub fn apply_aim(pose: &mut Pose, bones: &[usize], weights: &[f32], yaw_rad: f32, pitch_rad: f32, max_yaw: f32, max_pitch: f32, weight: f32) {
    let yaw = yaw_rad.clamp(-max_yaw, max_yaw) * weight;
    let pitch = pitch_rad.clamp(-max_pitch, max_pitch) * weight;
    let total: f32 = weights.iter().sum::<f32>().max(1.0e-5);
    for (&b, &w) in bones.iter().zip(weights) {
        let f = w / total;
        pose.r[b] = (Quat::from_euler(EulerRot::YXZ, yaw * f, pitch * f, 0.0) * pose.r[b]).normalize();
    }
}

// ---------------------------------------------------------------------------------------------
// legacy standalone rig (host tool + studio panel)
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ControlRigPreset {
    #[default]
    BipedLocomotion,
    RifleAiming,
    ClimbingReach,
    SeatedCockpit,
}

impl ControlRigPreset {
    pub const ALL: [Self; 4] = [
        Self::BipedLocomotion,
        Self::RifleAiming,
        Self::ClimbingReach,
        Self::SeatedCockpit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::BipedLocomotion => "Locomotion",
            Self::RifleAiming => "RifleAim",
            Self::ClimbingReach => "Climb",
            Self::SeatedCockpit => "Cockpit",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "rifle" | "aim" | "rifle_aiming" => Self::RifleAiming,
            "climb" | "climbing" | "climbing_reach" => Self::ClimbingReach,
            "cockpit" | "seated" | "seated_cockpit" => Self::SeatedCockpit,
            _ => Self::BipedLocomotion,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigEffector {
    pub name: String,
    pub bone_index: usize,
    pub target_pos: [f32; 3],
    pub pole_pos: Option<[f32; 3]>,
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ControlRigJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_offset: [f32; 3],
    pub world_pos: [f32; 3],
    pub min_y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ControlRigSolveReport {
    pub iterations: u32,
    pub max_effector_error_m: f32,
    pub foot_locked_left: bool,
    pub foot_locked_right: bool,
}

/// Standalone preset rig solved with FABRIK limb chains and ground foot-locking. The limb chain
/// of an effector is its bone plus two ancestors, found from the joint hierarchy.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ControlRig {
    pub preset: ControlRigPreset,
    pub joints: Vec<ControlRigJoint>,
    pub effectors: Vec<RigEffector>,
}

impl Default for ControlRig {
    fn default() -> Self {
        Self::from_preset(ControlRigPreset::BipedLocomotion)
    }
}

impl ControlRig {
    pub fn from_preset(preset: ControlRigPreset) -> Self {
        let synth = SynthesizedCharacter::from_dna("ControlRigBase", CharacterDna::default());
        let mut joints = Vec::with_capacity(synth.bones.len());
        for b in &synth.bones {
            let parent_pos = b.parent.and_then(|p| synth.bones.get(p)).map_or(Vec3::ZERO, |pb| Vec3::from_array(pb.rest_pos));
            let wp = Vec3::from_array(b.rest_pos);
            joints.push(ControlRigJoint { name: b.name.clone(), parent: b.parent, rest_offset: (wp - parent_pos).to_array(), world_pos: b.rest_pos, min_y: 0.0 });
        }
        // (effector bone name, target, pole, weight) per preset; bones are resolved by name.
        type Spec = (&'static str, [f32; 3], Option<[f32; 3]>, f32);
        let specs: [Spec; 4] = match preset {
            ControlRigPreset::BipedLocomotion => [
                ("Foot_L", [-0.14, 0.08, 0.12], Some([-0.14, 0.5, 0.6]), 1.0),
                ("Foot_R", [0.14, 0.08, -0.10], Some([0.14, 0.5, 0.6]), 1.0),
                ("Hand_L", [-0.36, 1.15, 0.18], None, 0.7),
                ("Hand_R", [0.36, 1.15, -0.12], None, 0.7),
            ],
            ControlRigPreset::RifleAiming => [
                ("Hand_R", [0.16, 1.38, 0.36], Some([0.45, 1.15, 0.1]), 1.0),
                ("Hand_L", [0.06, 1.39, 0.58], Some([-0.35, 1.12, 0.25]), 1.0),
                ("Foot_L", [-0.18, 0.08, 0.20], None, 1.0),
                ("Foot_R", [0.22, 0.08, -0.18], None, 1.0),
            ],
            ControlRigPreset::ClimbingReach => [
                ("Hand_L", [-0.28, 1.92, 0.28], None, 1.0),
                ("Hand_R", [0.32, 1.78, 0.26], None, 1.0),
                ("Foot_L", [-0.18, 0.35, 0.22], None, 1.0),
                ("Foot_R", [0.20, 0.14, 0.18], None, 1.0),
            ],
            ControlRigPreset::SeatedCockpit => [
                ("Hand_L", [-0.26, 1.18, 0.42], None, 1.0),
                ("Hand_R", [0.26, 1.18, 0.42], None, 1.0),
                ("Foot_L", [-0.16, 0.24, 0.55], None, 1.0),
                ("Foot_R", [0.16, 0.24, 0.55], None, 1.0),
            ],
        };
        let effectors = specs
            .iter()
            .filter_map(|(name, target, pole, weight)| {
                let bone_index = joints.iter().position(|j| j.name == *name)?;
                Some(RigEffector { name: (*name).into(), bone_index, target_pos: *target, pole_pos: *pole, weight: *weight })
            })
            .collect();
        Self { preset, joints, effectors }
    }

    pub fn set_effector(&mut self, name: &str, target_pos: [f32; 3], weight: f32) -> bool {
        if let Some(eff) = self.effectors.iter_mut().find(|e| e.name.eq_ignore_ascii_case(name)) {
            eff.target_pos = target_pos;
            eff.weight = weight.clamp(0.0, 1.0);
            true
        } else {
            false
        }
    }

    /// Limb chain of an effector derived from the hierarchy: bone plus two ancestors.
    fn limb_chain(&self, bone: usize) -> Vec<usize> {
        let mut chain = vec![bone];
        let mut cur = bone;
        for _ in 0..2 {
            match self.joints.get(cur).and_then(|j| j.parent) {
                Some(p) => {
                    chain.push(p);
                    cur = p;
                }
                None => break,
            }
        }
        chain.reverse();
        chain
    }

    fn is_foot(&self, bone: usize) -> bool {
        self.joints.get(bone).is_some_and(|j| j.name.to_ascii_lowercase().contains("foot"))
    }

    fn solve_limb_fabrik(&mut self, chain: &[usize], target: Vec3, weight: f32, iters: u32) {
        if chain.len() < 2 || weight <= 0.001 {
            return;
        }
        let mut pts: Vec<Vec3> = chain.iter().map(|&idx| Vec3::from_array(self.joints[idx].world_pos)).collect();
        let end = pts[pts.len() - 1];
        let blended = end.lerp(target, weight.clamp(0.0, 1.0));
        fabrik_positions(&mut pts, blended, iters.clamp(1, 16));
        for (&idx, &p) in chain.iter().zip(pts.iter()) {
            self.joints[idx].world_pos = p.to_array();
        }
    }

    /// Solve every effector's limb chain with ground foot-locking.
    pub fn solve_full_body_ik(&mut self, ground_y: f32, iterations: u32) -> ControlRigSolveReport {
        let iters = iterations.clamp(1, 16);
        let effectors = self.effectors.clone();
        let foot_floor = ground_y + 0.04;
        for eff in &effectors {
            if eff.bone_index >= self.joints.len() {
                continue;
            }
            let mut tgt = Vec3::from_array(eff.target_pos);
            if self.is_foot(eff.bone_index) {
                tgt.y = tgt.y.max(foot_floor);
            }
            let chain = self.limb_chain(eff.bone_index);
            self.solve_limb_fabrik(&chain, tgt, eff.weight, iters);
        }
        let feet: Vec<usize> = (0..self.joints.len()).filter(|&i| self.is_foot(i)).collect();
        for &f in &feet {
            if self.joints[f].world_pos[1] < foot_floor {
                self.joints[f].world_pos[1] = foot_floor;
            }
        }
        let mut max_err = 0.0f32;
        for eff in &self.effectors {
            if eff.weight > 0.01 && eff.bone_index < self.joints.len() {
                let actual = Vec3::from_array(self.joints[eff.bone_index].world_pos);
                let mut tgt = Vec3::from_array(eff.target_pos);
                if self.is_foot(eff.bone_index) {
                    tgt.y = tgt.y.max(foot_floor);
                }
                max_err = max_err.max(actual.distance(tgt));
            }
        }
        let locked = |tags: &[&str]| {
            feet.iter().any(|&f| {
                let n = self.joints[f].name.to_ascii_lowercase();
                tags.iter().any(|t| n.contains(t)) && self.joints[f].world_pos[1] <= ground_y + 0.16
            })
        };
        ControlRigSolveReport {
            iterations: iters,
            max_effector_error_m: max_err,
            foot_locked_left: locked(&["_l", "left"]),
            foot_locked_right: locked(&["_r", "right"]),
        }
    }
}

/// Locomotion clip tags indexed by `MotionMatchingRig`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MotionClipTag {
    Idle,
    WalkFwd,
    RunFwd,
    StrafeLeft,
    StrafeRight,
    TurnInPlace,
    CrouchWalk,
}

impl MotionClipTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::WalkFwd => "WalkFwd",
            Self::RunFwd => "RunFwd",
            Self::StrafeLeft => "StrafeLeft",
            Self::StrafeRight => "StrafeRight",
            Self::TurnInPlace => "TurnInPlace",
            Self::CrouchWalk => "CrouchWalk",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionDatabaseEntry {
    pub clip: MotionClipTag,
    pub frame_time_s: f32,
    pub velocity_xz: [f32; 2],
    pub facing_yaw_rad: f32,
    pub left_foot_offset: [f32; 3],
    pub right_foot_offset: [f32; 3],
    pub crouch: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionMatchQueryResult {
    pub clip: MotionClipTag,
    pub frame_time_s: f32,
    pub cost: f32,
    pub blend_time_s: f32,
}

/// Tag-level motion matching authoring preview used by the studio panel. The runtime motion
/// matcher over real clips is `anim_pose_search::PoseSearchDb`; this table only describes the
/// nominal velocity of each locomotion tag and is not clip data.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MotionMatchingRig {
    pub entries: Vec<MotionDatabaseEntry>,
    pub last_match: Option<MotionMatchQueryResult>,
}

impl Default for MotionMatchingRig {
    fn default() -> Self {
        let mut entries = Vec::new();
        let specs = [
            (MotionClipTag::Idle, [0.0, 0.0], 0.0, 0.0),
            (MotionClipTag::WalkFwd, [0.0, 1.8], 0.0, 0.0),
            (MotionClipTag::RunFwd, [0.0, 5.6], 0.0, 0.0),
            (MotionClipTag::StrafeLeft, [-2.4, 0.0], 0.0, 0.0),
            (MotionClipTag::StrafeRight, [2.4, 0.0], 0.0, 0.0),
            (MotionClipTag::TurnInPlace, [0.0, 0.0], 1.2, 0.0),
            (MotionClipTag::CrouchWalk, [0.0, 1.3], 0.0, 1.0),
        ];
        for (clip, vel, yaw, crouch) in specs {
            for f in 0..8 {
                let t = f as f32 * 0.125;
                let phase = (t * std::f32::consts::TAU).sin();
                entries.push(MotionDatabaseEntry {
                    clip,
                    frame_time_s: t,
                    velocity_xz: vel,
                    facing_yaw_rad: yaw,
                    left_foot_offset: [-0.14, 0.08, phase * 0.28],
                    right_foot_offset: [0.14, 0.08, -phase * 0.28],
                    crouch,
                });
            }
        }
        Self { entries, last_match: None }
    }
}

impl MotionMatchingRig {
    pub fn query_best_pose(&mut self, desired_vel_xz: [f32; 2], desired_yaw_rad: f32, crouch: f32) -> MotionMatchQueryResult {
        let crouch = crouch.clamp(0.0, 1.0);
        let mut best = MotionMatchQueryResult { clip: MotionClipTag::Idle, frame_time_s: 0.0, cost: f32::INFINITY, blend_time_s: 0.14 };
        for e in &self.entries {
            let dvx = e.velocity_xz[0] - desired_vel_xz[0];
            let dvz = e.velocity_xz[1] - desired_vel_xz[1];
            let vel_cost = (dvx * dvx + dvz * dvz) * 1.4;
            let yaw_cost = (e.facing_yaw_rad - desired_yaw_rad).sin().abs() * 2.5;
            let crouch_cost = (e.crouch - crouch).abs() * 6.0;
            let cost = vel_cost + yaw_cost + crouch_cost;
            if cost < best.cost {
                best = MotionMatchQueryResult { clip: e.clip, frame_time_s: e.frame_time_s, cost, blend_time_s: (0.08 + cost.min(2.0) * 0.05).clamp(0.08, 0.22) };
            }
        }
        self.last_match = Some(best);
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, ProceduralGlb};

    fn humanoid() -> (Skeleton, CompiledRig, Pose) {
        let ch = load_gltf_character(&ProceduralGlb::humanoid(1.0).to_glb(), &|_| None).unwrap();
        let rig = CompiledRig::compile(&ControlRigDef::humanoid(), &ch.skeleton).unwrap();
        let mut pose = Pose::new(ch.skeleton.joints.len(), 0);
        pose.set_rest(&ch.skeleton.rest_poses());
        (ch.skeleton, rig, pose)
    }

    #[test]
    fn control_rig_presets_solve_ik_and_lock_feet() {
        for preset in ControlRigPreset::ALL {
            let mut rig = ControlRig::from_preset(preset);
            assert_eq!(rig.effectors.len(), 4, "every effector must resolve by bone name");
            let rep = rig.solve_full_body_ik(0.0, 8);
            assert!(rep.max_effector_error_m.is_finite());
            for e in &rig.effectors {
                if e.name.starts_with("Foot") {
                    assert!(rig.joints[e.bone_index].world_pos[1] >= 0.04);
                }
            }
        }
    }

    #[test]
    fn motion_matching_selects_expected_clips() {
        let mut mm = MotionMatchingRig::default();
        assert_eq!(mm.query_best_pose([0.0, 0.0], 0.0, 0.0).clip, MotionClipTag::Idle);
        assert_eq!(mm.query_best_pose([0.0, 5.5], 0.0, 0.0).clip, MotionClipTag::RunFwd);
        assert_eq!(mm.query_best_pose([-2.3, 0.0], 0.0, 0.0).clip, MotionClipTag::StrafeLeft);
        assert_eq!(mm.query_best_pose([0.0, 1.2], 0.0, 1.0).clip, MotionClipTag::CrouchWalk);
    }

    #[test]
    fn two_bone_reaches_target_and_respects_pole() {
        let (_s, rig, mut pose) = humanoid();
        let foot = rig.chain("leg_l").unwrap().bones[2];
        let start = rig.topo.world_pos(&pose, foot);
        let target = start + Vec3::new(0.05, 0.12, 0.2);
        let mut t = RigTargets::default();
        t.pos.insert("leg_l_ik".into(), target);
        t.poles.insert("leg_l_pole".into(), Vec3::new(-0.1, 0.6, 3.0));
        let e = rig.def.effectors.iter().find(|e| e.name == "leg_l_ik").unwrap().clone();
        let err = rig.solve_effector(&mut pose, &e, &t, 4);
        assert!(err < 0.01, "residual {err}");
        let knee = rig.topo.world_pos(&pose, rig.chain("leg_l").unwrap().bones[1]);
        assert!(knee.z > rig.topo.world_pos(&pose, rig.chain("leg_l").unwrap().bones[0]).z, "knee must bend toward the pole");
    }

    #[test]
    fn ccd_and_fabrik_reach_and_joint_limits_hold() {
        let (_s, rig, base) = humanoid();
        for solver in [SolverKind::Ccd, SolverKind::Fabrik] {
            let mut pose = base.clone();
            let hand = rig.chain("arm_l").unwrap().bones[2];
            let start = rig.topo.world_pos(&pose, hand);
            let mut t = RigTargets::default();
            t.pos.insert("e".into(), start + Vec3::new(0.2, 0.2, 0.2));
            let e = RigEffectorDef { name: "e".into(), chain: "arm_l".into(), solver, pole: None, weight: 1.0, match_rotation: false };
            let err = rig.solve_effector(&mut pose, &e, &t, 12);
            assert!(err < 0.06, "{solver:?} residual {err}");
        }
        // an elbow hinge limit [0,150] on Y must never produce a negative bend
        let mut pose = base.clone();
        let hand = rig.chain("arm_l").unwrap().bones[2];
        let mut t = RigTargets::default();
        t.pos.insert("e".into(), rig.topo.world_pos(&pose, hand) + Vec3::new(0.0, 0.0, -0.4));
        let e = RigEffectorDef { name: "e".into(), chain: "arm_l".into(), solver: SolverKind::Ccd, pole: None, weight: 1.0, match_rotation: false };
        rig.solve_effector(&mut pose, &e, &t, 12);
        let elbow = rig.chain("arm_l").unwrap().bones[1];
        let rel = rig.topo.rest[elbow].rotation.inverse() * pose.r[elbow];
        let (x, y, z) = rel.to_euler(EulerRot::XYZ);
        assert!(y >= -1.0_f32.to_radians() && x.abs() < 3.0_f32.to_radians() && z.abs() < 3.0_f32.to_radians(), "limit violated {x} {y} {z}");
    }

    #[test]
    fn full_body_ik_moves_pelvis_to_reach_low_target() {
        let (_s, rig, mut pose) = humanoid();
        let hips = rig.pelvis.unwrap();
        let before = pose.t[hips];
        let lf = rig.chain("leg_l").unwrap().bones[2];
        let rf = rig.chain("leg_r").unwrap().bones[2];
        let mut t = RigTargets::default();
        t.pos.insert("leg_l_ik".into(), rig.topo.world_pos(&pose, lf));
        t.pos.insert("leg_r_ik".into(), rig.topo.world_pos(&pose, rf));
        let lh = rig.chain("arm_l").unwrap().bones[2];
        let hand = rig.topo.world_pos(&pose, lh);
        t.pos.insert("arm_l_ik".into(), Vec3::new(hand.x, hand.y - 0.3, hand.z));
        let stats = rig.solve_full_body(&mut pose, &t);
        assert!(pose.t[hips].y < before.y - 0.02, "pelvis should drop: {} vs {}", pose.t[hips].y, before.y);
        assert!(stats.max_error_m < 0.12, "residual {}", stats.max_error_m);
        assert!(rig.topo.world_pos(&pose, lf).distance(t.pos["leg_l_ik"]) < 0.08);
    }

    #[test]
    fn foot_placement_plants_feet_on_uneven_ground() {
        let (_s, rig, mut pose) = humanoid();
        let fp = FootPlacement {
            pelvis: rig.pelvis.unwrap(),
            legs: [rig.chain("leg_l").unwrap().bones.clone(), rig.chain("leg_r").unwrap().bones.clone()],
            foot_height: 0.0,
            max_pelvis_drop: 0.3,
        };
        let l0 = rig.topo.world_pos(&pose, fp.legs[0][2]).y;
        let ll = rig.chain("leg_l").unwrap().limits.clone();
        let lr = rig.chain("leg_r").unwrap().limits.clone();
        let err = fp.solve(&rig.topo, &mut pose, [l0 - 0.12, l0], 1.0, [&ll, &lr]);
        assert!(err < 0.03, "{err}");
        let ly = rig.topo.world_pos(&pose, fp.legs[0][2]).y;
        assert!((ly - (l0 - 0.12)).abs() < 0.04, "left foot at {ly}");
    }

    #[test]
    fn rig_def_is_serialisable_data_and_unknown_bones_error() {
        let d = ControlRigDef::humanoid();
        let back = ControlRigDef::from_json(&d.to_json()).unwrap();
        assert_eq!(d, back);
        let mut bad = d.clone();
        bad.chains[0].bones[0] = "NoSuchBone".into();
        let ch = load_gltf_character(&ProceduralGlb::humanoid(1.0).to_glb(), &|_| None).unwrap();
        assert!(CompiledRig::compile(&bad, &ch.skeleton).is_err());
    }

    #[test]
    fn controls_forward_and_backward_roundtrip() {
        let (_s, rig, mut pose) = humanoid();
        let mut vals = rig.pose_to_controls(&pose);
        let (p, q) = vals["pelvis_ctl"];
        vals.insert("pelvis_ctl".into(), (p + Vec3::new(0.0, -0.1, 0.2), q));
        rig.controls_to_pose(&mut pose, &vals);
        let back = rig.pose_to_controls(&pose);
        assert!((back["pelvis_ctl"].0 - (p + Vec3::new(0.0, -0.1, 0.2))).length() < 1e-4);
    }
}
