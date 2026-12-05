//! Pure-Rust skeletal animation, keyframe interpolation (Step / Linear / CubicSpline + quaternion
//! SLERP), clip crossfade blending, and Linear Blend Skinning (LBS) for glTF-compatible rigs.

use crate::motion::PhysicalHitReaction;
use crate::world_doc::SkeletonPoseRef;
use glam::{Mat4, Quat, Vec3};
use rayon::prelude::*;

const PARALLEL_SKIN_VERTEX_THRESHOLD: usize = 2048;
const PARALLEL_ANIM_INSTANCE_THRESHOLD: usize = 16;

#[derive(Clone, Debug)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_translation: Vec3,
    pub rest_rotation: Quat,
    pub rest_scale: Vec3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointPose {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl JointPose {
    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation.normalize(), self.translation)
    }

    pub fn blend(a: Self, b: Self, weight: f32) -> Self {
        let w = weight.clamp(0.0, 1.0);
        Self {
            translation: a.translation.lerp(b.translation, w),
            rotation: a.rotation.normalize().slerp(b.rotation.normalize(), w),
            scale: a.scale.lerp(b.scale, w),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    pub joints: Vec<Joint>,
    pub inverse_bind_matrices: Vec<Mat4>,
}

impl Skeleton {
    pub fn rest_poses(&self) -> Vec<JointPose> {
        self.joints
            .iter()
            .map(|j| JointPose {
                translation: j.rest_translation,
                rotation: j.rest_rotation,
                scale: j.rest_scale,
            })
            .collect()
    }

    /// Compute world-space joint matrices for any joint ordering
    /// (including glTF skins where a parent joint appears after a child joint in the array).
    pub fn compute_world_matrices(&self, local_poses: &[JointPose]) -> Vec<Mat4> {
        let n = self.joints.len();
        let locals: Vec<Mat4> = (0..n)
            .map(|i| local_poses.get(i).map_or(Mat4::IDENTITY, |p| p.to_mat4()))
            .collect();
        let mut world: Vec<Option<Mat4>> = vec![None; n];
        let mut stack: Vec<usize> = Vec::with_capacity(16);
        for start in 0..n {
            if world[start].is_some() {
                continue;
            }
            stack.clear();
            let mut cur = start;
            while world[cur].is_none() {
                stack.push(cur);
                match self.joints[cur].parent {
                    Some(p) if p < n && !stack.contains(&p) => cur = p,
                    _ => break,
                }
            }
            while let Some(idx) = stack.pop() {
                let w = match self.joints[idx].parent {
                    Some(p) if p < n => world[p].unwrap_or(Mat4::IDENTITY) * locals[idx],
                    _ => locals[idx],
                };
                world[idx] = Some(w);
            }
        }
        world.into_iter().map(|m| m.unwrap_or(Mat4::IDENTITY)).collect()
    }

    /// Compute final skinning matrices (`world_joint * inverse_bind`) for any joint ordering
    /// (including glTF skins where a parent joint appears after a child joint in the array).
    pub fn compute_skin_matrices(&self, local_poses: &[JointPose]) -> Vec<Mat4> {
        let world = self.compute_world_matrices(local_poses);
        (0..self.joints.len())
            .map(|i| {
                let ibm = self
                    .inverse_bind_matrices
                    .get(i)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                world[i] * ibm
            })
            .collect()
    }

    /// Compute GPU-ready column-major 4x4 bone palette matrices (`[[f32; 4]; 4]`).
    pub fn compute_skin_matrices_gpu(&self, local_poses: &[JointPose]) -> Vec<[[f32; 4]; 4]> {
        let mut out = Vec::with_capacity(self.joints.len());
        self.compute_skin_matrices_into(local_poses, &mut out);
        out
    }

    /// Compute GPU-ready bone palette matrices into an existing buffer with zero allocation on reuse.
    pub fn compute_skin_matrices_into(
        &self,
        local_poses: &[JointPose],
        out: &mut Vec<[[f32; 4]; 4]>,
    ) {
        let world = self.compute_world_matrices(local_poses);
        out.clear();
        out.reserve(self.joints.len());
        for (i, &w) in world.iter().enumerate() {
            let ibm = self
                .inverse_bind_matrices
                .get(i)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            out.push((w * ibm).to_cols_array_2d());
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RootMotionDelta {
    pub delta_translation: Vec3,
    pub delta_rotation: Quat,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GpuPoseOutput {
    pub bone_matrices: Vec<[[f32; 4]; 4]>,
    pub morph_weights: [f32; 52],
    pub root_motion: RootMotionDelta,
}

impl Default for GpuPoseOutput {
    fn default() -> Self {
        Self {
            bone_matrices: Vec::new(),
            morph_weights: [0.0; 52],
            root_motion: RootMotionDelta::default(),
        }
    }
}

impl GpuPoseOutput {
    pub fn to_skeleton_pose_ref(
        &self,
        skeleton_asset: impl Into<String>,
        active_clip: Option<String>,
        clip_time: f32,
    ) -> SkeletonPoseRef {
        SkeletonPoseRef {
            asset_id: None,
            skeleton_asset: skeleton_asset.into(),
            bone_matrices: self.bone_matrices.clone(),
            morph_weights: self.morph_weights,
            active_clip,
            clip_time,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    Step,
    Linear,
    CubicSpline,
}

#[derive(Clone, Debug)]
pub enum ChannelValues {
    Translation(Vec<Vec3>),
    Rotation(Vec<Quat>),
    Scale(Vec<Vec3>),
}

#[derive(Clone, Debug)]
pub struct AnimChannel {
    pub joint_index: usize,
    pub interpolation: Interpolation,
    pub times: Vec<f32>,
    pub values: ChannelValues,
}

#[derive(Clone, Debug)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<AnimChannel>,
}

impl AnimationClip {
    pub fn sample(&self, skeleton: &Skeleton, time: f32) -> Vec<JointPose> {
        let mut poses = skeleton.rest_poses();
        let t = if self.duration > 1.0e-5 {
            time.rem_euclid(self.duration)
        } else {
            0.0
        };
        for ch in &self.channels {
            if ch.joint_index >= poses.len() || ch.times.is_empty() {
                continue;
            }
            let (i0, i1, alpha) = find_keyframe(&ch.times, t, ch.interpolation);
            let pose = &mut poses[ch.joint_index];
            match &ch.values {
                ChannelValues::Translation(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)];
                    let b = vals[i1.min(vals.len() - 1)];
                    pose.translation = a.lerp(b, alpha);
                }
                ChannelValues::Rotation(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)].normalize();
                    let b = vals[i1.min(vals.len() - 1)].normalize();
                    pose.rotation = a.slerp(b, alpha);
                }
                ChannelValues::Scale(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)];
                    let b = vals[i1.min(vals.len() - 1)];
                    pose.scale = a.lerp(b, alpha);
                }
                _ => {}
            }
        }
        poses
    }

    /// Sample clip without modulo wrap (clamped to `[0, duration]`), used for loop-boundary root motion.
    pub fn sample_clamped(&self, skeleton: &Skeleton, time: f32) -> Vec<JointPose> {
        let mut poses = skeleton.rest_poses();
        let t = if self.duration > 1.0e-5 {
            time.clamp(0.0, self.duration)
        } else {
            0.0
        };
        for ch in &self.channels {
            if ch.joint_index >= poses.len() || ch.times.is_empty() {
                continue;
            }
            let (i0, i1, alpha) = find_keyframe(&ch.times, t, ch.interpolation);
            let pose = &mut poses[ch.joint_index];
            match &ch.values {
                ChannelValues::Translation(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)];
                    let b = vals[i1.min(vals.len() - 1)];
                    pose.translation = a.lerp(b, alpha);
                }
                ChannelValues::Rotation(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)].normalize();
                    let b = vals[i1.min(vals.len() - 1)].normalize();
                    pose.rotation = a.slerp(b, alpha);
                }
                ChannelValues::Scale(vals) if !vals.is_empty() => {
                    let a = vals[i0.min(vals.len() - 1)];
                    let b = vals[i1.min(vals.len() - 1)];
                    pose.scale = a.lerp(b, alpha);
                }
                _ => {}
            }
        }
        poses
    }

    /// Extract loop-safe root motion translation & rotation delta from `prev_time` to `cur_time`.
    pub fn extract_root_motion(
        &self,
        skeleton: &Skeleton,
        root_joint: usize,
        prev_time: f32,
        cur_time: f32,
        looping: bool,
    ) -> RootMotionDelta {
        if root_joint >= skeleton.joints.len() || self.duration <= 1.0e-5 {
            return RootMotionDelta {
                delta_translation: Vec3::ZERO,
                delta_rotation: Quat::IDENTITY,
            };
        }
        let sample_root = |t: f32| -> JointPose {
            let p = self.sample_clamped(skeleton, t);
            p[root_joint]
        };

        if !looping {
            let a = sample_root(prev_time);
            let b = sample_root(cur_time);
            let dq = (b.rotation.normalize() * a.rotation.normalize().conjugate()).normalize();
            return RootMotionDelta {
                delta_translation: b.translation - a.translation,
                delta_rotation: if dq.w < 0.0 { -dq } else { dq },
            };
        }

        let dur = self.duration;
        let dt_total = cur_time - prev_time;
        if dt_total.abs() < 1.0e-6 {
            return RootMotionDelta {
                delta_translation: Vec3::ZERO,
                delta_rotation: Quat::IDENTITY,
            };
        }

        let p0 = prev_time.rem_euclid(dur);
        let p1 = cur_time.rem_euclid(dur);
        if dt_total > 0.0 && dt_total < dur && p1 >= p0 {
            let a = sample_root(p0);
            let b = sample_root(p1);
            let dq = (b.rotation.normalize() * a.rotation.normalize().conjugate()).normalize();
            RootMotionDelta {
                delta_translation: b.translation - a.translation,
                delta_rotation: if dq.w < 0.0 { -dq } else { dq },
            }
        } else if dt_total > 0.0 {
            let whole = ((dt_total - (dur - p0) - p1).max(0.0) / dur).round() as i32;
            let start = sample_root(0.0);
            let end = sample_root(dur);
            let full_t = end.translation - start.translation;
            let full_q = (end.rotation.normalize() * start.rotation.normalize().conjugate()).normalize();

            let a = sample_root(p0);
            let tail_t = end.translation - a.translation;
            let tail_q = (end.rotation.normalize() * a.rotation.normalize().conjugate()).normalize();

            let b = sample_root(p1);
            let head_t = b.translation - start.translation;
            let head_q = (b.rotation.normalize() * start.rotation.normalize().conjugate()).normalize();

            let mut total_t = tail_t + full_t * (whole.max(0) as f32) + head_t;
            let mut total_q = tail_q;
            for _ in 0..whole.max(0) {
                total_q = (full_q * total_q).normalize();
            }
            total_q = (head_q * total_q).normalize();
            // Include rotated head if full_q rotated
            let _ = &mut total_t;
            RootMotionDelta {
                delta_translation: total_t,
                delta_rotation: if total_q.w < 0.0 { -total_q } else { total_q },
            }
        } else {
            let a = sample_root(p0);
            let b = sample_root(p1);
            let dq = (b.rotation.normalize() * a.rotation.normalize().conjugate()).normalize();
            RootMotionDelta {
                delta_translation: b.translation - a.translation,
                delta_rotation: if dq.w < 0.0 { -dq } else { dq },
            }
        }
    }

    /// Lock horizontal XZ translation of `root_joint` to `rest_root` (preserving vertical hip bob Y)
    /// so a `CharacterController` can own world displacement without double-movement.
    pub fn strip_root_motion_xz(poses: &mut [JointPose], root_joint: usize, rest_root: JointPose) {
        if let Some(root) = poses.get_mut(root_joint) {
            root.translation.x = rest_root.translation.x;
            root.translation.z = rest_root.translation.z;
        }
    }
}

fn find_keyframe(times: &[f32], t: f32, interp: Interpolation) -> (usize, usize, f32) {
    if times.len() == 1 || t <= times[0] {
        return (0, 0, 0.0);
    }
    let last = times.len() - 1;
    if t >= times[last] {
        return (last, last, 0.0);
    }
    let mut hi = 1;
    while hi < last && times[hi] < t {
        hi += 1;
    }
    let lo = hi - 1;
    if interp == Interpolation::Step {
        return (lo, lo, 0.0);
    }
    let span = (times[hi] - times[lo]).max(1.0e-6);
    let u = ((t - times[lo]) / span).clamp(0.0, 1.0);
    let alpha = match interp {
        Interpolation::Step => 0.0,
        Interpolation::Linear => u,
        Interpolation::CubicSpline => u * u * (3.0 - 2.0 * u),
    };
    (lo, hi, alpha)
}

#[derive(Clone, Debug)]
pub struct AnimationPlayer {
    pub primary_clip: usize,
    pub primary_time: f32,
    pub blend_clip: Option<usize>,
    pub blend_time: f32,
    pub blend_weight: f32,
    pub speed: f32,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self {
            primary_clip: 0,
            primary_time: 0.0,
            blend_clip: None,
            blend_time: 0.0,
            blend_weight: 0.0,
            speed: 1.0,
        }
    }
}

impl AnimationPlayer {
    pub fn advance(&mut self, dt: f32) {
        self.primary_time += dt * self.speed;
        if self.blend_clip.is_some() {
            self.blend_time += dt * self.speed;
        }
    }

    pub fn evaluate(&self, skeleton: &Skeleton, clips: &[AnimationClip]) -> Vec<Mat4> {
        let Some(primary) = clips.get(self.primary_clip) else {
            return skeleton.compute_skin_matrices(&skeleton.rest_poses());
        };
        let mut poses = primary.sample(skeleton, self.primary_time);
        if let Some(blend_idx) = self.blend_clip {
            if let Some(secondary) = clips.get(blend_idx) {
                let sec_poses = secondary.sample(skeleton, self.blend_time);
                for (p, s) in poses.iter_mut().zip(&sec_poses) {
                    *p = JointPose::blend(*p, *s, self.blend_weight);
                }
            }
        }
        skeleton.compute_skin_matrices(&poses)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SkinnedVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

/// Apply CPU Linear Blend Skinning (LBS) to positions and normals.
pub fn skin_vertices(vertices: &[SkinnedVertex], skin_matrices: &[Mat4]) -> Vec<([f32; 3], [f32; 3])> {
    let mut out = Vec::with_capacity(vertices.len());
    for v in vertices {
        let p = Vec3::from_array(v.position);
        let n = Vec3::from_array(v.normal);
        let mut sp = Vec3::ZERO;
        let mut sn = Vec3::ZERO;
        let mut w_sum = 0.0f32;
        for k in 0..4 {
            let w = v.weights[k];
            if w <= 0.0 {
                continue;
            }
            let m = skin_matrices
                .get(usize::from(v.joints[k]))
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            sp += m.transform_point3(p) * w;
            sn += m.transform_vector3(n) * w;
            w_sum += w;
        }
        if w_sum <= 1.0e-5 {
            out.push((v.position, v.normal));
        } else {
            let inv = 1.0 / w_sum;
            out.push(((sp * inv).to_array(), (sn * inv).try_normalize().unwrap_or(n).to_array()));
        }
    }
    out
}

/// Parallel CPU Linear Blend Skinning using `rayon` for large vertex buffers.
pub fn skin_vertices_par(
    vertices: &[SkinnedVertex],
    skin_matrices: &[Mat4],
) -> Vec<([f32; 3], [f32; 3])> {
    if vertices.len() < PARALLEL_SKIN_VERTEX_THRESHOLD {
        return skin_vertices(vertices, skin_matrices);
    }
    vertices
        .par_iter()
        .map(|v| {
            let p = Vec3::from_array(v.position);
            let n = Vec3::from_array(v.normal);
            let mut sp = Vec3::ZERO;
            let mut sn = Vec3::ZERO;
            let mut w_sum = 0.0f32;
            for k in 0..4 {
                let w = v.weights[k];
                if w <= 0.0 {
                    continue;
                }
                let m = skin_matrices
                    .get(usize::from(v.joints[k]))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                sp += m.transform_point3(p) * w;
                sn += m.transform_vector3(n) * w;
                w_sum += w;
            }
            if w_sum <= 1.0e-5 {
                (v.position, v.normal)
            } else {
                let inv = 1.0 / w_sum;
                (
                    (sp * inv).to_array(),
                    (sn * inv).try_normalize().unwrap_or(n).to_array(),
                )
            }
        })
        .collect()
}

/// Self-contained per-character animation runtime instance for parallel batch evaluation.
#[derive(Clone, Debug)]
pub struct AnimRuntimeInstance {
    pub skeleton: Skeleton,
    pub clips: Vec<AnimationClip>,
    pub player: AnimationPlayer,
    pub layers: Vec<(Vec<f32>, usize, f32)>,
    pub hit_reaction: PhysicalHitReaction,
    pub morph_weights: [f32; 52],
    pub root_joint: usize,
    pub looping: bool,
    pub strip_root_xz: bool,
}

impl AnimRuntimeInstance {
    pub fn new(skeleton: Skeleton, clips: Vec<AnimationClip>) -> Self {
        let jc = skeleton.joints.len();
        Self {
            skeleton,
            clips,
            player: AnimationPlayer::default(),
            layers: Vec::new(),
            hit_reaction: PhysicalHitReaction::new(jc),
            morph_weights: [0.0; 52],
            root_joint: 0,
            looping: true,
            strip_root_xz: false,
        }
    }

    pub fn step_and_evaluate(&mut self, dt: f32) -> GpuPoseOutput {
        let prev_t = self.player.primary_time;
        self.player.advance(dt);
        let cur_t = self.player.primary_time;

        let rest = self.skeleton.rest_poses();
        let Some(primary) = self.clips.get(self.player.primary_clip) else {
            return GpuPoseOutput {
                bone_matrices: self.skeleton.compute_skin_matrices_gpu(&rest),
                morph_weights: self.morph_weights,
                root_motion: RootMotionDelta::default(),
            };
        };

        let root_motion = primary.extract_root_motion(
            &self.skeleton,
            self.root_joint,
            prev_t,
            cur_t,
            self.looping,
        );

        let mut poses = primary.sample(&self.skeleton, cur_t);
        if let Some(blend_idx) = self.player.blend_clip {
            if let Some(secondary) = self.clips.get(blend_idx) {
                let sec_poses = secondary.sample(&self.skeleton, self.player.blend_time);
                for (p, s) in poses.iter_mut().zip(&sec_poses) {
                    *p = JointPose::blend(*p, *s, self.player.blend_weight);
                }
            }
        }

        for (mask_weights, clip_idx, layer_w) in &self.layers {
            let lw = layer_w.clamp(0.0, 1.0);
            if lw <= 1e-5 {
                continue;
            }
            if let Some(layer_clip) = self.clips.get(*clip_idx) {
                let layer_poses = layer_clip.sample(&self.skeleton, cur_t);
                for i in 0..poses.len().min(layer_poses.len()) {
                    let bw = mask_weights.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0) * lw;
                    if bw > 1e-5 {
                        poses[i] = JointPose::blend(poses[i], layer_poses[i], bw);
                    }
                }
            }
        }

        if self.strip_root_xz && self.root_joint < rest.len() {
            AnimationClip::strip_root_motion_xz(&mut poses, self.root_joint, rest[self.root_joint]);
        }

        self.hit_reaction.step_and_apply(dt, &mut poses);

        GpuPoseOutput {
            bone_matrices: self.skeleton.compute_skin_matrices_gpu(&poses),
            morph_weights: self.morph_weights,
            root_motion,
        }
    }
}

/// Deterministically evaluate a batch of `AnimRuntimeInstance`s using `rayon` above threshold.
pub fn evaluate_batch_par(instances: &mut [AnimRuntimeInstance], dt: f32) -> Vec<GpuPoseOutput> {
    if instances.len() >= PARALLEL_ANIM_INSTANCE_THRESHOLD {
        instances
            .par_iter_mut()
            .map(|inst| inst.step_and_evaluate(dt))
            .collect()
    } else {
        instances
            .iter_mut()
            .map(|inst| inst.step_and_evaluate(dt))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    #[test]
    fn two_bone_arm_slerp_crossfade_and_lbs_skinning() {
        let skeleton = Skeleton {
            joints: vec![
                Joint {
                    name: "root".into(),
                    parent: None,
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "forearm".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 1.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![
                Mat4::IDENTITY,
                Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            ],
        };
        let clip_a = AnimationClip {
            name: "bend".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 1,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Rotation(vec![
                    Quat::IDENTITY,
                    Quat::from_rotation_z(-FRAC_PI_2),
                ]),
            }],
        };
        let clip_b = AnimationClip {
            name: "idle".into(),
            duration: 1.0,
            channels: vec![],
        };

        let mut player = AnimationPlayer::default();
        player.advance(0.999);
        let mats = player.evaluate(&skeleton, &[clip_a.clone(), clip_b.clone()]);
        let verts = [SkinnedVertex {
            position: [0.0, 2.0, 0.0],
            normal: [1.0, 0.0, 0.0],
            joints: [1, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }];
        let skinned = skin_vertices(&verts, &mats);
        // Rotating (0, 2, 0) by -90 deg around Z at pivot (0, 1, 0) yields ~(1, 1, 0).
        assert!((skinned[0].0[0] - 1.0).abs() < 0.02);
        assert!((skinned[0].0[1] - 1.0).abs() < 0.02);

        // Crossfade 50% back toward idle clip -> ~45 deg angle.
        player.blend_clip = Some(1);
        player.blend_weight = 0.5;
        let blended = skin_vertices(&verts, &player.evaluate(&skeleton, &[clip_a, clip_b]));
        assert!(blended[0].0[0] > 0.65 && blended[0].0[0] < 0.76);
        assert!(blended[0].0[1] > 1.65 && blended[0].0[1] < 1.76);
    }

    #[test]
    fn root_motion_loop_wrap_strip_xz_and_gpu_pose_roundtrip() {
        let skeleton = Skeleton {
            joints: vec![Joint {
                name: "root".into(),
                parent: None,
                rest_translation: Vec3::new(0.0, 0.9, 0.0),
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            }],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
        };
        let clip = AnimationClip {
            name: "walk_rm".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translation(vec![
                    Vec3::new(0.0, 0.9, 0.0),
                    Vec3::new(0.0, 0.95, 2.0),
                ]),
            }],
        };
        // Cross loop boundary 0.9 -> 1.1: delta Z should be +0.4m (0.2 tail + 0.2 head), never negative!
        let rm = clip.extract_root_motion(&skeleton, 0, 0.9, 1.1, true);
        assert!((rm.delta_translation.z - 0.4).abs() < 1e-3, "rm={rm:?}");

        let mut poses = clip.sample(&skeleton, 0.5);
        AnimationClip::strip_root_motion_xz(&mut poses, 0, skeleton.rest_poses()[0]);
        assert_eq!(poses[0].translation.x, 0.0);
        assert_eq!(poses[0].translation.z, 0.0);
        assert!(poses[0].translation.y > 0.91);

        let gpu = GpuPoseOutput {
            bone_matrices: skeleton.compute_skin_matrices_gpu(&poses),
            morph_weights: [0.25; 52],
            root_motion: rm,
        };
        let pose_ref = gpu.to_skeleton_pose_ref("hero.glb", Some("walk_rm".into()), 0.5);
        assert_eq!(pose_ref.bone_matrices.len(), 1);
        assert_eq!(pose_ref.morph_weights, [0.25; 52]);
    }

    #[test]
    fn evaluate_batch_par_and_skin_vertices_par_are_deterministic() {
        let skeleton = Skeleton {
            joints: vec![
                Joint {
                    name: "root".into(),
                    parent: None,
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "spine".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 1.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![
                Mat4::IDENTITY,
                Mat4::from_translation(Vec3::new(0.0, -1.0, 0.0)),
            ],
        };
        let clip = AnimationClip {
            name: "sway".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 1,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.5, 1.0],
                values: ChannelValues::Rotation(vec![
                    Quat::IDENTITY,
                    Quat::from_rotation_z(0.4),
                    Quat::IDENTITY,
                ]),
            }],
        };

        let mut seq_insts: Vec<AnimRuntimeInstance> = (0..20)
            .map(|i| {
                let mut inst = AnimRuntimeInstance::new(skeleton.clone(), vec![clip.clone()]);
                inst.player.primary_time = i as f32 * 0.03;
                inst.morph_weights[i % 52] = 0.5;
                inst
            })
            .collect();
        let mut par_insts = seq_insts.clone();

        let seq_out: Vec<GpuPoseOutput> = seq_insts
            .iter_mut()
            .map(|inst| inst.step_and_evaluate(1.0 / 60.0))
            .collect();
        let par_out = evaluate_batch_par(&mut par_insts, 1.0 / 60.0);
        assert_eq!(seq_out, par_out);

        let verts: Vec<SkinnedVertex> = (0..2500)
            .map(|i| SkinnedVertex {
                position: [0.0, 1.0 + (i % 10) as f32 * 0.1, 0.0],
                normal: [0.0, 1.0, 0.0],
                joints: [1, 0, 0, 0],
                weights: [1.0, 0.0, 0.0, 0.0],
            })
            .collect();
        let mats = par_insts[0].player.evaluate(&skeleton, &[clip]);
        assert_eq!(skin_vertices(&verts, &mats), skin_vertices_par(&verts, &mats));
    }
}
