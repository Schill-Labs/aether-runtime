//! Minimal skeleton, local pose, and world-space forward-kinematics abstraction.
//!
//! Designed to be lightweight and allocation-free on steady-state evaluation while
//! adapting cleanly to both AoS (`aether_core::animation::Skeleton` / `JointPose`)
//! and SoA (`wp/anim` `Pose` / `RigTopology`) engine representations.
//!
//! Supports arbitrary joint ordering (including glTF skins where a parent joint
//! appears at a higher index than its child) via a precomputed topological order.

use crate::error::{codes, IkError, IkResult};
use crate::math::{sanitize_f32, sanitize_quat, sanitize_vec3, slerp_shortest};
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

/// Local or world rigid-plus-scale transform (TRS).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    #[inline]
    pub fn from_trs(translation: Vec3, rotation: Quat, scale: Vec3) -> Self {
        Self {
            translation: sanitize_vec3(translation, Vec3::ZERO),
            rotation: sanitize_quat(rotation),
            scale: sanitize_vec3(scale, Vec3::ONE),
        }
    }

    #[inline]
    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation: sanitize_vec3(translation, Vec3::ZERO),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }

    #[inline]
    pub fn from_rotation_translation(rotation: Quat, translation: Vec3) -> Self {
        Self {
            translation: sanitize_vec3(translation, Vec3::ZERO),
            rotation: sanitize_quat(rotation),
            scale: Vec3::ONE,
        }
    }

    /// Compose `self * child` (applying `child` inside `self`'s coordinate frame).
    #[inline]
    pub fn mul_transform(self, child: Self) -> Self {
        let rot = sanitize_quat(self.rotation);
        let child_rot = sanitize_quat(child.rotation);
        Self {
            translation: self.translation + rot * (self.scale * child.translation),
            rotation: sanitize_quat(rot * child_rot),
            scale: self.scale * child.scale,
        }
    }

    /// Transform a point from this transform's local space to parent/world space.
    #[inline]
    pub fn transform_point(self, p: Vec3) -> Vec3 {
        self.translation + self.rotation * (self.scale * p)
    }

    /// Transform a point from parent/world space into this transform's local space.
    #[inline]
    pub fn inverse_transform_point(self, p: Vec3) -> Vec3 {
        let inv_scale = Vec3::new(
            if self.scale.x.abs() > 1.0e-6 {
                1.0 / self.scale.x
            } else {
                0.0
            },
            if self.scale.y.abs() > 1.0e-6 {
                1.0 / self.scale.y
            } else {
                0.0
            },
            if self.scale.z.abs() > 1.0e-6 {
                1.0 / self.scale.z
            } else {
                0.0
            },
        );
        inv_scale * (self.rotation.conjugate() * (p - self.translation))
    }

    /// Transform a direction vector (rotation only, unit-preserving).
    #[inline]
    pub fn transform_direction(self, dir: Vec3) -> Vec3 {
        self.rotation * dir
    }

    /// Transform a direction vector from parent/world space to local space.
    #[inline]
    pub fn inverse_transform_direction(self, dir: Vec3) -> Vec3 {
        self.rotation.conjugate() * dir
    }

    /// Convert to a column-major 4x4 matrix.
    #[inline]
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(
            self.scale,
            sanitize_quat(self.rotation),
            self.translation,
        )
    }

    /// Blend `self` toward `other` by `weight` in `[0, 1]`.
    #[inline]
    pub fn blend(self, other: Self, weight: f32) -> Self {
        let w = sanitize_f32(weight, 0.0).clamp(0.0, 1.0);
        Self {
            translation: self.translation.lerp(other.translation, w),
            rotation: slerp_shortest(self.rotation, other.rotation, w),
            scale: self.scale.lerp(other.scale, w),
        }
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }
}

/// Single bone definition inside an [`IkSkeleton`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IkJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Transform,
}

impl IkJoint {
    pub fn new(name: impl Into<String>, parent: Option<usize>, rest: Transform) -> Self {
        Self {
            name: name.into(),
            parent,
            rest,
        }
    }
}

/// Minimal immutable skeleton topology and rest pose for IK solvers.
///
/// Precomputes a guaranteed parent-before-child topological evaluation order so
/// forward kinematics runs in a single linear pass even for out-of-order glTF rigs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IkSkeleton {
    joints: Vec<IkJoint>,
    topo_order: Vec<usize>,
}

impl IkSkeleton {
    /// Construct and validate a skeleton, rejecting out-of-bounds parents and cycles.
    pub fn new(joints: Vec<IkJoint>) -> IkResult<Self> {
        let n = joints.len();
        for (idx, joint) in joints.iter().enumerate() {
            if !joint.rest.is_finite() {
                return Err(IkError::error(
                    codes::NON_FINITE_INPUT,
                    format!(
                        "joint {} ('{}') has non-finite rest transform",
                        idx, joint.name
                    ),
                )
                .with_span(format!("joints[{idx}]")));
            }
            if let Some(p) = joint.parent {
                if p >= n {
                    return Err(IkError::error(
                        codes::JOINT_OUT_OF_RANGE,
                        format!(
                            "joint {} ('{}') references parent {} outside joint count {}",
                            idx, joint.name, p, n
                        ),
                    )
                    .with_span(format!("joints[{idx}].parent")));
                }
                if p == idx {
                    return Err(IkError::error(
                        codes::SKELETON_CYCLE,
                        format!("joint {} ('{}') is its own parent", idx, joint.name),
                    )
                    .with_span(format!("joints[{idx}].parent")));
                }
            }
        }

        // Compute parent-before-child topological order using iterative DFS with 3-color cycle detection.
        // 0 = unvisited, 1 = visiting (on stack), 2 = visited
        let mut color = vec![0u8; n];
        let mut topo_order = Vec::with_capacity(n);
        let mut stack = Vec::with_capacity(16);

        for start in 0..n {
            if color[start] == 2 {
                continue;
            }
            stack.clear();
            let mut cur = start;
            loop {
                if color[cur] == 1 {
                    return Err(IkError::error(
                        codes::SKELETON_CYCLE,
                        format!("parent cycle detected involving joint {}", cur),
                    )
                    .with_span(format!("joints[{cur}]")));
                }
                if color[cur] == 2 {
                    break;
                }
                color[cur] = 1;
                stack.push(cur);
                match joints[cur].parent {
                    Some(p) => cur = p,
                    None => break,
                }
            }
            while let Some(j) = stack.pop() {
                color[j] = 2;
                topo_order.push(j);
            }
        }

        Ok(Self { joints, topo_order })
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
    pub fn joints(&self) -> &[IkJoint] {
        &self.joints
    }

    #[inline]
    pub fn joint(&self, index: usize) -> Option<&IkJoint> {
        self.joints.get(index)
    }

    #[inline]
    pub fn parent(&self, index: usize) -> Option<usize> {
        self.joints.get(index).and_then(|j| j.parent)
    }

    /// Guaranteed parent-before-child evaluation order.
    #[inline]
    pub fn topo_order(&self) -> &[usize] {
        &self.topo_order
    }

    /// Look up a joint index by exact name, falling back to ASCII case-insensitive match.
    pub fn find_joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name).or_else(|| {
            self.joints
                .iter()
                .position(|j| j.name.eq_ignore_ascii_case(name))
        })
    }

    /// Return `true` if `ancestor` is a direct or indirect parent of `joint`.
    pub fn is_ancestor(&self, ancestor: usize, mut joint: usize) -> bool {
        while let Some(p) = self.parent(joint) {
            if p == ancestor {
                return true;
            }
            joint = p;
        }
        false
    }

    /// Build a [`Pose`] initialized to the skeleton's rest transforms.
    pub fn rest_pose(&self) -> Pose {
        Pose {
            locals: self.joints.iter().map(|j| j.rest).collect(),
        }
    }

    /// Compute the rest-pose distance between two joints in model space.
    pub fn rest_distance(&self, a: usize, b: usize) -> Option<f32> {
        if a >= self.len() || b >= self.len() {
            return None;
        }
        let pose = self.rest_pose();
        let mut world = WorldPose::new(self.len());
        world.compute_from_pose(self, &pose);
        Some(
            world
                .transform(a)
                .translation
                .distance(world.transform(b).translation),
        )
    }

    /// Validate that a pose matches this skeleton's joint count.
    pub fn validate_pose(&self, pose: &Pose) -> IkResult<()> {
        if pose.len() != self.len() {
            return Err(IkError::error(
                codes::POSE_LENGTH_MISMATCH,
                format!(
                    "pose has {} joints but skeleton expects {}",
                    pose.len(),
                    self.len()
                ),
            ));
        }
        Ok(())
    }
}

/// Local-space skeletal pose (one [`Transform`] per joint in skeleton index order).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Pose {
    pub locals: Vec<Transform>,
}

impl Pose {
    pub fn new(joint_count: usize) -> Self {
        Self {
            locals: vec![Transform::IDENTITY; joint_count],
        }
    }

    pub fn from_locals(locals: Vec<Transform>) -> Self {
        Self { locals }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.locals.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.locals.is_empty()
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&Transform> {
        self.locals.get(index)
    }

    #[inline]
    pub fn get_mut(&mut self, index: usize) -> Option<&mut Transform> {
        self.locals.get_mut(index)
    }

    /// Copy transforms from `other` into `self` without reallocating if lengths match.
    pub fn copy_from(&mut self, other: &Pose) {
        self.locals.clear();
        self.locals.extend_from_slice(&other.locals);
    }

    /// Blend `self` toward `other` in-place by `weight` in `[0, 1]`.
    pub fn blend_in_place(&mut self, other: &Pose, weight: f32) {
        let w = sanitize_f32(weight, 0.0).clamp(0.0, 1.0);
        if w <= 0.0 {
            return;
        }
        if w >= 1.0 {
            self.copy_from(other);
            return;
        }
        for (dst, src) in self.locals.iter_mut().zip(other.locals.iter()) {
            *dst = dst.blend(*src, w);
        }
    }

    /// Blend only the listed `joint_indices` from `base` toward `self` by `weight`:
    /// at `weight == 0`, those joints revert to `base`; at `weight == 1`, they keep `self`.
    pub fn blend_joints_from_base(&mut self, base: &Pose, joint_indices: &[usize], weight: f32) {
        let w = sanitize_f32(weight, 0.0).clamp(0.0, 1.0);
        if w >= 1.0 {
            return;
        }
        for &idx in joint_indices {
            if let (Some(dst), Some(&b)) = (self.locals.get_mut(idx), base.locals.get(idx)) {
                *dst = if w <= 0.0 { b } else { b.blend(*dst, w) };
            }
        }
    }
}

/// Pre-allocated model-space (or world-space) forward kinematics cache.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldPose {
    pub transforms: Vec<Transform>,
}

impl WorldPose {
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
    pub fn transform(&self, joint: usize) -> Transform {
        self.transforms
            .get(joint)
            .copied()
            .unwrap_or(Transform::IDENTITY)
    }

    #[inline]
    pub fn position(&self, joint: usize) -> Vec3 {
        self.transform(joint).translation
    }

    #[inline]
    pub fn rotation(&self, joint: usize) -> Quat {
        self.transform(joint).rotation
    }

    /// Compute model-space transforms for every joint in topological order.
    /// Does not allocate once `self.transforms.len() == skeleton.len()`.
    pub fn compute_from_pose(&mut self, skeleton: &IkSkeleton, pose: &Pose) {
        self.compute_from_pose_with_root(skeleton, pose, Transform::IDENTITY);
    }

    /// Compute world-space transforms given a character `root_transform`.
    pub fn compute_from_pose_with_root(
        &mut self,
        skeleton: &IkSkeleton,
        pose: &Pose,
        root_transform: Transform,
    ) {
        let n = skeleton.len();
        if self.transforms.len() != n {
            self.transforms.resize(n, Transform::IDENTITY);
        }
        for &idx in skeleton.topo_order() {
            let local = pose.locals.get(idx).copied().unwrap_or(Transform::IDENTITY);
            let world = match skeleton.parent(idx) {
                Some(p) => self.transforms[p].mul_transform(local),
                None => root_transform.mul_transform(local),
            };
            self.transforms[idx] = world;
        }
    }

    /// Recompute world transforms strictly along an ancestor-to-descendant `chain` slice.
    pub fn update_chain(&mut self, skeleton: &IkSkeleton, pose: &Pose, chain: &[usize]) {
        self.update_chain_with_root(skeleton, pose, chain, Transform::IDENTITY);
    }

    /// Recompute world transforms strictly along an ancestor-to-descendant `chain` slice
    /// under `root_transform`.
    pub fn update_chain_with_root(
        &mut self,
        skeleton: &IkSkeleton,
        pose: &Pose,
        chain: &[usize],
        root_transform: Transform,
    ) {
        for &idx in chain {
            if idx >= self.transforms.len() {
                continue;
            }
            let local = pose.locals.get(idx).copied().unwrap_or(Transform::IDENTITY);
            let world = match skeleton.parent(idx) {
                Some(p) if p < self.transforms.len() => self.transforms[p].mul_transform(local),
                _ => root_transform.mul_transform(local),
            };
            self.transforms[idx] = world;
        }
    }

    /// Convert a desired world-space rotation for `joint` into its local rotation
    /// relative to its current parent world rotation in `self`.
    #[inline]
    pub fn world_to_local_rotation(
        &self,
        skeleton: &IkSkeleton,
        joint: usize,
        desired_world_rot: Quat,
        root_rot: Quat,
    ) -> Quat {
        let parent_rot = match skeleton.parent(joint) {
            Some(p) => self.rotation(p),
            None => sanitize_quat(root_rot),
        };
        sanitize_quat(parent_rot.conjugate() * sanitize_quat(desired_world_rot))
    }

    /// Export column-major 4x4 matrices into `out` without reallocating.
    pub fn write_matrices(&self, out: &mut Vec<Mat4>) {
        out.clear();
        out.reserve(self.transforms.len());
        for t in &self.transforms {
            out.push(t.to_mat4());
        }
    }
}
