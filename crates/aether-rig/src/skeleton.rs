//! Skeleton, joint hierarchy, local pose, and forward-kinematics workspace.
//!
//! Designed to be glTF-safe (handles parent indices appearing after child indices via topological
//! ordering), validator-safe (never panics on cycles or out-of-range parents so broken assets can
//! be inspected and reported), and engine-agnostic via [`SkeletonSource`].

use crate::math::{sanitize_quat, AxisConvention, Transform};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Single joint in a [`RigSkeleton`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
}

impl Joint {
    pub fn new(name: impl Into<String>, parent: Option<usize>, rest: Transform) -> Self {
        Self {
            name: name.into(),
            parent,
            rest,
        }
    }
}

/// Engine-agnostic skeleton representation with axis convention metadata and precomputed
/// parent-before-child topological evaluation order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RigSkeleton {
    pub name: String,
    pub axis: AxisConvention,
    pub joints: Vec<Joint>,
    #[serde(skip)]
    topo_order: Vec<usize>,
    #[serde(skip)]
    has_cycle: bool,
    #[serde(skip)]
    has_invalid_parent: bool,
}

impl RigSkeleton {
    /// Create a skeleton with canonical Aether axis convention (`RightHandedYUpPosZ`).
    pub fn new(name: impl Into<String>, joints: Vec<Joint>) -> Self {
        Self::with_axis(name, AxisConvention::RightHandedYUpPosZ, joints)
    }

    /// Create a skeleton with an explicit [`AxisConvention`].
    ///
    /// Never panics even if `joints` contains cycles or out-of-range parent links; those
    /// anomalies are recorded so [`crate::validate::validate_skeleton`] can report them.
    pub fn with_axis(name: impl Into<String>, axis: AxisConvention, joints: Vec<Joint>) -> Self {
        let mut skel = Self {
            name: name.into(),
            axis,
            joints,
            topo_order: Vec::new(),
            has_cycle: false,
            has_invalid_parent: false,
        };
        skel.rebuild_topology();
        skel
    }

    /// Recompute cached topological order and structural flags (call after mutating `joints`
    /// or deserializing from JSON).
    pub fn rebuild_topology(&mut self) {
        let n = self.joints.len();
        self.topo_order.clear();
        self.topo_order.reserve(n);
        self.has_cycle = false;
        self.has_invalid_parent = false;

        // Validate parent bounds / self-parenting first.
        for (i, j) in self.joints.iter().enumerate() {
            if let Some(p) = j.parent {
                if p >= n || p == i {
                    self.has_invalid_parent = true;
                }
            }
        }

        // Kahn / iterative parent-first ordering that gracefully handles cycles.
        let mut placed = vec![false; n];
        while self.topo_order.len() < n {
            let before = self.topo_order.len();
            for i in 0..n {
                if placed[i] {
                    continue;
                }
                let ready = match self.joints[i].parent {
                    None => true,
                    Some(p) if p >= n || p == i => true,
                    Some(p) => placed[p],
                };
                if ready {
                    placed[i] = true;
                    self.topo_order.push(i);
                }
            }
            if self.topo_order.len() == before {
                self.has_cycle = true;
                for (i, &was_placed) in placed.iter().enumerate() {
                    if !was_placed {
                        self.topo_order.push(i);
                    }
                }
                break;
            }
        }
    }

    /// Ensure topology cache is populated (handles deserialized skeletons).
    fn ensure_topo(&self) -> Vec<usize> {
        if self.topo_order.len() == self.joints.len() {
            return self.topo_order.clone();
        }
        let mut tmp = self.clone();
        tmp.rebuild_topology();
        tmp.topo_order
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.joints.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    #[inline]
    pub fn parent(&self, joint: usize) -> Option<usize> {
        let p = self.joints.get(joint)?.parent?;
        if p < self.joints.len() && p != joint {
            Some(p)
        } else {
            None
        }
    }

    #[inline]
    pub fn topo_order(&self) -> &[usize] {
        &self.topo_order
    }

    #[inline]
    pub fn has_cycle(&self) -> bool {
        self.has_cycle
    }

    #[inline]
    pub fn has_invalid_parent(&self) -> bool {
        self.has_invalid_parent
    }

    /// Find the first joint matching `name` (exact case-sensitive match).
    pub fn find_joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// Find the first joint matching `name` case-insensitively.
    pub fn find_joint_ignore_ascii_case(&self, name: &str) -> Option<usize> {
        self.joints
            .iter()
            .position(|j| j.name.eq_ignore_ascii_case(name))
    }

    /// Direct children of `joint` in joint-array order.
    pub fn children(&self, joint: usize) -> Vec<usize> {
        self.joints
            .iter()
            .enumerate()
            .filter_map(|(i, j)| (j.parent == Some(joint) && i != joint).then_some(i))
            .collect()
    }

    /// True if `ancestor` is a strict ancestor of `descendant` in the parent chain.
    /// Terminates safely even if a cycle exists.
    pub fn is_ancestor(&self, ancestor: usize, descendant: usize) -> bool {
        let n = self.joints.len();
        if ancestor >= n || descendant >= n || ancestor == descendant {
            return false;
        }
        let mut cur = descendant;
        let mut steps = 0usize;
        while let Some(p) = self.parent(cur) {
            if p == ancestor {
                return true;
            }
            cur = p;
            steps += 1;
            if steps > n {
                break;
            }
        }
        false
    }

    /// Depth of `joint` from its root (`0` for root joints). Terminates safely on cycles.
    pub fn depth(&self, joint: usize) -> usize {
        let n = self.joints.len();
        let mut cur = joint;
        let mut d = 0usize;
        while let Some(p) = self.parent(cur) {
            d += 1;
            cur = p;
            if d > n {
                break;
            }
        }
        d
    }

    /// Chain of joint indices from `ancestor` down to `descendant` (inclusive), if connected.
    pub fn chain_between(&self, ancestor: usize, descendant: usize) -> Option<Vec<usize>> {
        let n = self.joints.len();
        if ancestor >= n || descendant >= n {
            return None;
        }
        if ancestor == descendant {
            return Some(vec![ancestor]);
        }
        let mut rev = vec![descendant];
        let mut cur = descendant;
        let mut steps = 0usize;
        while let Some(p) = self.parent(cur) {
            rev.push(p);
            if p == ancestor {
                rev.reverse();
                return Some(rev);
            }
            cur = p;
            steps += 1;
            if steps > n {
                return None;
            }
        }
        None
    }

    /// Build a [`RigPose`] initialized to the skeleton's rest transforms.
    pub fn rest_pose(&self) -> RigPose {
        RigPose {
            locals: self.joints.iter().map(|j| j.rest).collect(),
        }
    }

    /// Compute native-space world transforms via forward kinematics.
    pub fn compute_world_transforms(&self, pose: &RigPose) -> WorldTransforms {
        let mut out = WorldTransforms::new(self.len());
        self.compute_world_transforms_into(pose, &mut out);
        out
    }

    /// Compute native-space world transforms into an existing buffer without reallocating.
    pub fn compute_world_transforms_into(&self, pose: &RigPose, out: &mut WorldTransforms) {
        let n = self.len();
        if out.transforms.len() != n {
            out.transforms.resize(n, Transform::IDENTITY);
        }
        let order = if self.topo_order.len() == n {
            self.topo_order.as_slice()
        } else {
            // Fallback for deserialized skeletons whose topo_order wasn't rebuilt.
            let rebuilt = self.ensure_topo();
            for &idx in &rebuilt {
                let local = pose
                    .locals
                    .get(idx)
                    .copied()
                    .unwrap_or(Transform::IDENTITY)
                    .sanitized();
                let world = match self.parent(idx) {
                    Some(p) => out.transforms[p].mul_transform(local),
                    None => local,
                };
                out.transforms[idx] = world;
            }
            return;
        };

        for &idx in order {
            let local = pose
                .locals
                .get(idx)
                .copied()
                .unwrap_or(Transform::IDENTITY)
                .sanitized();
            let world = match self.parent(idx) {
                Some(p) => out.transforms[p].mul_transform(local),
                None => local,
            };
            out.transforms[idx] = world;
        }
    }

    /// Compute world-space joint positions converted into Aether canonical space
    /// (right-handed, `+X` anatomical left, `+Y` up, `+Z` forward).
    pub fn compute_canonical_world_positions(&self, pose: &RigPose) -> Vec<Vec3> {
        let world = self.compute_world_transforms(pose);
        world
            .transforms
            .iter()
            .map(|tf| self.axis.point_to_canonical(tf.translation))
            .collect()
    }

    /// Compute world-space joint rotations converted into Aether canonical space.
    pub fn compute_canonical_world_rotations(&self, pose: &RigPose) -> Vec<Quat> {
        let world = self.compute_world_transforms(pose);
        world
            .transforms
            .iter()
            .map(|tf| self.axis.quat_to_canonical(tf.rotation))
            .collect()
    }

    /// Compute canonical-space world transforms (positions + rotations + preserved scale) for FK.
    pub fn compute_canonical_world_transforms(&self, pose: &RigPose) -> Vec<Transform> {
        let world = self.compute_world_transforms(pose);
        world
            .transforms
            .iter()
            .map(|tf| Transform {
                translation: self.axis.point_to_canonical(tf.translation),
                rotation: self.axis.quat_to_canonical(tf.rotation),
                scale: tf.scale,
            })
            .collect()
    }

    /// Compute inverse bind matrices (`world_rest^-1`) for every joint.
    pub fn compute_inverse_bind_matrices(&self) -> Vec<Mat4> {
        let world = self.compute_world_transforms(&self.rest_pose());
        world
            .transforms
            .iter()
            .map(|tf| tf.to_mat4().inverse())
            .collect()
    }
}

/// Local-space transforms for every joint in a [`RigSkeleton`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RigPose {
    pub locals: Vec<Transform>,
}

impl RigPose {
    pub fn new(joint_count: usize) -> Self {
        Self {
            locals: vec![Transform::IDENTITY; joint_count],
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.locals.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.locals.is_empty()
    }

    /// Blend `self` toward `other` by `weight` in `[0, 1]`.
    pub fn blend(&self, other: &RigPose, weight: f32) -> RigPose {
        let n = self.locals.len().min(other.locals.len());
        let mut locals = Vec::with_capacity(n);
        for i in 0..n {
            locals.push(self.locals[i].blend(other.locals[i], weight));
        }
        RigPose { locals }
    }
}

/// Cached world-space joint transforms from forward kinematics.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldTransforms {
    pub transforms: Vec<Transform>,
}

impl WorldTransforms {
    pub fn new(joint_count: usize) -> Self {
        Self {
            transforms: vec![Transform::IDENTITY; joint_count],
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.transforms.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.transforms.is_empty()
    }

    #[inline]
    pub fn position(&self, joint: usize) -> Vec3 {
        self.transforms
            .get(joint)
            .map_or(Vec3::ZERO, |t| t.translation)
    }

    #[inline]
    pub fn rotation(&self, joint: usize) -> Quat {
        self.transforms
            .get(joint)
            .map_or(Quat::IDENTITY, |t| sanitize_quat(t.rotation))
    }

    /// Convert a desired native-space world rotation for `joint` into a local rotation
    /// relative to its parent's current world rotation.
    #[inline]
    pub fn world_to_local_rotation(
        &self,
        skeleton: &RigSkeleton,
        joint: usize,
        desired_world: Quat,
    ) -> Quat {
        let parent_w = match skeleton.parent(joint) {
            Some(p) => self.rotation(p),
            None => Quat::IDENTITY,
        };
        sanitize_quat(parent_w.conjugate() * sanitize_quat(desired_world))
    }
}

/// Adapter trait allowing any engine skeleton type (e.g., `aether_core::animation::Skeleton`,
/// `wp/anim::RigTopology`, `aether_fbx::FbxScene`, `aether_ik::IkSkeleton`) to build a
/// [`RigSkeleton`] cleanly without coupling `aether-rig` to engine internals.
pub trait SkeletonSource {
    fn skeleton_name(&self) -> &str;
    fn axis_convention(&self) -> AxisConvention {
        AxisConvention::RightHandedYUpPosZ
    }
    fn joint_count(&self) -> usize;
    fn joint_name(&self, index: usize) -> &str;
    fn joint_parent(&self, index: usize) -> Option<usize>;
    fn joint_rest_transform(&self, index: usize) -> Transform;

    /// Materialize a [`RigSkeleton`] from this source.
    fn to_rig_skeleton(&self) -> RigSkeleton {
        let n = self.joint_count();
        let mut joints = Vec::with_capacity(n);
        for i in 0..n {
            joints.push(Joint {
                name: self.joint_name(i).to_string(),
                parent: self.joint_parent(i),
                rest: self.joint_rest_transform(i),
            });
        }
        RigSkeleton::with_axis(self.skeleton_name(), self.axis_convention(), joints)
    }
}

impl SkeletonSource for RigSkeleton {
    fn skeleton_name(&self) -> &str {
        &self.name
    }

    fn axis_convention(&self) -> AxisConvention {
        self.axis
    }

    fn joint_count(&self) -> usize {
        self.joints.len()
    }

    fn joint_name(&self, index: usize) -> &str {
        &self.joints[index].name
    }

    fn joint_parent(&self, index: usize) -> Option<usize> {
        self.joints[index].parent
    }

    fn joint_rest_transform(&self, index: usize) -> Transform {
        self.joints[index].rest
    }
}
