//! Thin, zero-bloat adapters between `aether-ik` types and Aether engine animation/jiggle types.
//!
//! Keeping `aether-ik` free of heavy workspace dependencies (`aether-core`, `parry3d`, `mlua`,
//! `wgpu`) lets it stay a fast-compiling leaf crate that `aether-core`, `aether-player`, and
//! `aether-studio` can all depend on without dependency cycles.
//!
//! Supported layouts:
//! - AoS local poses (`aether_core::animation::JointPose` slices via closure mapping)
//! - SoA local poses (`wp/anim` `Pose { t, r, s }` via [`SoaPoseView`])
//! - Jiggle world-space bone poses ([`WorldBone`], identical layout to `aether_core::jiggle::BoneWorld`)
//! - Ergonomic skeleton construction from `Option<usize>` or `i32` parent tables ([`SkeletonBuilder`])

use crate::error::IkResult;
use crate::math::sanitize_quat;
use crate::skeleton::{IkJoint, IkSkeleton, Pose, Transform, WorldPose};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

/// World-space bone translation and rotation matching `aether_core::jiggle::BoneWorld`.
///
/// Designed for zero-friction conversion between `aether-ik` post-IK world poses and
/// `JiggleSim::step` (`JiggleStep { animated, .. }`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WorldBone {
    pub translation: Vec3,
    pub rotation: Quat,
}

impl WorldBone {
    #[inline]
    pub fn from_transform(tf: Transform) -> Self {
        Self {
            translation: tf.translation,
            rotation: sanitize_quat(tf.rotation),
        }
    }

    #[inline]
    pub fn is_finite(self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite()
    }
}

/// Export all joints from a solved [`WorldPose`] into a reusable [`WorldBone`] buffer
/// (allocation-free after warm-up).
pub fn export_world_bones(world: &WorldPose, out: &mut Vec<WorldBone>) {
    out.clear();
    out.reserve(world.len());
    for tf in &world.transforms {
        out.push(WorldBone::from_transform(*tf));
    }
}

/// Write jiggle-driven world rotations back into local `pose` rotations, leaving non-driven
/// bones (such as IK-solved limbs) untouched. Mirrors `JiggleSim::write_local_rotations`.
pub fn write_driven_world_rotations_to_pose(
    skeleton: &IkSkeleton,
    post_ik_world: &[WorldBone],
    driven: &[bool],
    driven_world_rotations: &[Quat],
    root_rotation: Quat,
    pose: &mut Pose,
) -> bool {
    let n = skeleton.len();
    if post_ik_world.len() < n
        || driven.len() < n
        || driven_world_rotations.len() < n
        || pose.len() < n
    {
        return false;
    }
    let root_r = sanitize_quat(root_rotation);
    for i in 0..n {
        if !driven[i] {
            continue;
        }
        let parent_rot = match skeleton.parent(i) {
            Some(p) if p < n && driven[p] => sanitize_quat(driven_world_rotations[p]),
            Some(p) if p < n => sanitize_quat(post_ik_world[p].rotation),
            _ => root_r,
        };
        let target_world = sanitize_quat(driven_world_rotations[i]);
        pose.locals[i].rotation = sanitize_quat(parent_rot.conjugate() * target_world);
    }
    true
}

/// Mutable view over a Structure-of-Arrays (SoA) pose buffer (e.g. `wp/anim` `Pose { t, r, s }`).
pub struct SoaPoseView<'a> {
    pub translations: &'a mut [Vec3],
    pub rotations: &'a mut [Quat],
    pub scales: &'a mut [Vec3],
}

impl<'a> SoaPoseView<'a> {
    pub fn len(&self) -> usize {
        self.translations
            .len()
            .min(self.rotations.len())
            .min(self.scales.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Copy SoA buffers into an `aether-ik` [`Pose`] without reallocating when already sized.
    pub fn read_into_pose(&self, dst: &mut Pose) {
        let n = self.len();
        dst.locals.clear();
        dst.locals.reserve(n);
        for i in 0..n {
            dst.locals.push(Transform::from_trs(
                self.translations[i],
                self.rotations[i],
                self.scales[i],
            ));
        }
    }

    /// Write an `aether-ik` [`Pose`] back into the SoA buffers.
    pub fn write_from_pose(&mut self, src: &Pose) {
        let n = self.len().min(src.len());
        for i in 0..n {
            let tf = src.locals[i];
            self.translations[i] = tf.translation;
            self.rotations[i] = tf.rotation;
            self.scales[i] = tf.scale;
        }
    }
}

/// Copy any AoS joint slice (such as `&[aether_core::animation::JointPose]`) into a [`Pose`].
pub fn read_aos_pose<T, F>(src: &[T], dst: &mut Pose, mut extract: F)
where
    F: FnMut(&T) -> Transform,
{
    dst.locals.clear();
    dst.locals.reserve(src.len());
    for item in src {
        dst.locals.push(extract(item));
    }
}

/// Write a solved [`Pose`] back into any AoS joint slice (such as `&mut [JointPose]`).
pub fn write_aos_pose<T, F>(src: &Pose, dst: &mut [T], mut apply: F)
where
    F: FnMut(&mut T, Transform),
{
    for (slot, &tf) in dst.iter_mut().zip(src.locals.iter()) {
        apply(slot, tf);
    }
}

/// Ergonomic builder for creating an [`IkSkeleton`] from engine skeleton tables.
#[derive(Clone, Debug, Default)]
pub struct SkeletonBuilder {
    joints: Vec<IkJoint>,
}

impl SkeletonBuilder {
    pub fn new() -> Self {
        Self { joints: Vec::new() }
    }

    /// Append a joint with an explicit parent index (`None` for root joints) and return its index.
    pub fn add_joint(
        &mut self,
        name: impl Into<String>,
        parent: Option<usize>,
        rest: Transform,
    ) -> usize {
        let idx = self.joints.len();
        self.joints.push(IkJoint::new(name, parent, rest));
        idx
    }

    /// Build from signed parent indices (`-1` = root), matching `wp/anim::RigTopology`.
    pub fn from_signed_parents(
        names: &[String],
        parents: &[i32],
        rest: &[Transform],
    ) -> IkResult<IkSkeleton> {
        let n = names.len().min(parents.len()).min(rest.len());
        let mut joints = Vec::with_capacity(n);
        for i in 0..n {
            let parent = if parents[i] >= 0 {
                Some(parents[i] as usize)
            } else {
                None
            };
            joints.push(IkJoint::new(names[i].clone(), parent, rest[i]));
        }
        IkSkeleton::new(joints)
    }

    /// Validate topology (including cycle detection and topological sort) and produce [`IkSkeleton`].
    pub fn build(self) -> IkResult<IkSkeleton> {
        IkSkeleton::new(self.joints)
    }
}
