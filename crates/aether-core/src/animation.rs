//! Pure-Rust skeletal animation, keyframe interpolation (Step / Linear / CubicSpline + quaternion
//! SLERP), clip crossfade blending, and Linear Blend Skinning (LBS) for glTF-compatible rigs.

use crate::morph::{FacsMorphMapping, MorphTargetSet, MorphWeightTrack, MORPH_WEIGHT_EPSILON};
use crate::motion::PhysicalHitReaction;
use crate::world_doc::SkeletonPoseRef;
use glam::{Mat4, Quat, Vec3};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, Default)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub channels: Vec<AnimChannel>,
    pub morph_tracks: Vec<MorphWeightTrack>,
}

impl AnimationClip {
    pub fn new(name: impl Into<String>, duration: f32, channels: Vec<AnimChannel>) -> Self {
        Self {
            name: name.into(),
            duration,
            channels,
            morph_tracks: Vec::new(),
        }
    }

    pub fn with_morph_tracks(mut self, morph_tracks: Vec<MorphWeightTrack>) -> Self {
        self.morph_tracks = morph_tracks;
        self
    }

    #[inline]
    fn wrap_time(&self, time: f32) -> f32 {
        if self.duration > 1.0e-5 {
            time.rem_euclid(self.duration)
        } else {
            0.0
        }
    }

    #[inline]
    fn clamp_time(&self, time: f32) -> f32 {
        if self.duration > 1.0e-5 {
            time.clamp(0.0, self.duration)
        } else {
            0.0
        }
    }

    /// Sample the primary morph weight track at looping `time` (empty if clip has no morph tracks).
    pub fn sample_morph_weights(&self, time: f32) -> Vec<f32> {
        let Some(track) = self.morph_tracks.first() else {
            return Vec::new();
        };
        track.sample_at(self.wrap_time(time))
    }

    /// Sample the primary morph weight track clamped to `[0, duration]`.
    pub fn sample_morph_weights_clamped(&self, time: f32) -> Vec<f32> {
        let Some(track) = self.morph_tracks.first() else {
            return Vec::new();
        };
        track.sample_at(self.clamp_time(time))
    }

    /// Sample a morph weight track targeting a specific glTF node index at looping `time`.
    pub fn sample_morph_weights_by_node(&self, node_index: usize, time: f32) -> Option<Vec<f32>> {
        let t = self.wrap_time(time);
        self.morph_tracks
            .iter()
            .find(|tr| tr.target_node_index == Some(node_index))
            .map(|tr| tr.sample_at(t))
    }

    /// Sample all morph weight tracks in this clip onto `target_set` at looping `time`,
    /// starting from `target_set.default_weights()`.
    pub fn sample_morph_weights_for_set(
        &self,
        target_set: &MorphTargetSet,
        time: f32,
    ) -> Vec<f32> {
        let t = self.wrap_time(time);
        let mut weights = target_set.default_weights();
        for track in &self.morph_tracks {
            track.sample_into_target_set(t, target_set, &mut weights);
        }
        weights
    }

    /// Sample all morph weight tracks in this clip onto `target_set` clamped to `[0, duration]`.
    pub fn sample_morph_weights_for_set_clamped(
        &self,
        target_set: &MorphTargetSet,
        time: f32,
    ) -> Vec<f32> {
        let t = self.clamp_time(time);
        let mut weights = target_set.default_weights();
        for track in &self.morph_tracks {
            track.sample_into_target_set(t, target_set, &mut weights);
        }
        weights
    }

    /// Sample both skeletal bone poses and primary morph weights at looping `time`.
    pub fn sample_with_morphs(&self, skeleton: &Skeleton, time: f32) -> (Vec<JointPose>, Vec<f32>) {
        (self.sample(skeleton, time), self.sample_morph_weights(time))
    }

    /// Sample both skeletal bone poses and morph weights resolved for `target_set` at looping `time`.
    pub fn sample_with_morph_set(
        &self,
        skeleton: &Skeleton,
        target_set: &MorphTargetSet,
        time: f32,
    ) -> (Vec<JointPose>, Vec<f32>) {
        (
            self.sample(skeleton, time),
            self.sample_morph_weights_for_set(target_set, time),
        )
    }

    /// Project any FACS-named morph tracks in this clip at looping `time` into `[f32; 52]`.
    pub fn sample_facs_weights(&self, time: f32) -> Option<[f32; 52]> {
        if self.morph_tracks.is_empty() {
            return None;
        }
        let t = self.wrap_time(time);
        let mut out = [0.0f32; 52];
        let mut any_mapped = false;
        for track in &self.morph_tracks {
            if track.target_names.is_empty() {
                continue;
            }
            let mapping = FacsMorphMapping::from_target_names(&track.target_names);
            if mapping.mapped_count() == 0 {
                continue;
            }
            let sampled = track.sample_at(t);
            for &(ch, ti) in &mapping.mapped_pairs {
                if let Some(&w) = sampled.get(ti) {
                    out[ch] = if w.is_finite() { w } else { 0.0 };
                    any_mapped = true;
                }
            }
        }
        any_mapped.then_some(out)
    }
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

    /// Evaluate crossfaded morph target weights from `primary_clip` and optional `blend_clip`.
    pub fn evaluate_morph_weights(
        &self,
        clips: &[AnimationClip],
        target_set: Option<&MorphTargetSet>,
    ) -> Vec<f32> {
        let Some(primary) = clips.get(self.primary_clip) else {
            return target_set.map_or_else(Vec::new, MorphTargetSet::default_weights);
        };
        let mut weights = match target_set {
            Some(set) => primary.sample_morph_weights_for_set(set, self.primary_time),
            None => primary.sample_morph_weights(self.primary_time),
        };
        if let Some(blend_idx) = self.blend_clip {
            if let Some(secondary) = clips.get(blend_idx) {
                let sec_weights = match target_set {
                    Some(set) => secondary.sample_morph_weights_for_set(set, self.blend_time),
                    None => secondary.sample_morph_weights(self.blend_time),
                };
                let w = self.blend_weight.clamp(0.0, 1.0);
                let len = weights.len().max(sec_weights.len());
                weights.resize(len, 0.0);
                for (i, slot) in weights.iter_mut().enumerate() {
                    let b = sec_weights.get(i).copied().unwrap_or(0.0);
                    *slot = *slot + (b - *slot) * w;
                }
            }
        }
        weights
    }

    /// Evaluate both skeletal skin matrices and crossfaded morph weights in one call.
    pub fn evaluate_with_morphs(
        &self,
        skeleton: &Skeleton,
        clips: &[AnimationClip],
        target_set: Option<&MorphTargetSet>,
    ) -> (Vec<Mat4>, Vec<f32>) {
        (
            self.evaluate(skeleton, clips),
            self.evaluate_morph_weights(clips, target_set),
        )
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

/// Apply morph targets FIRST in mesh bind space, then CPU Linear Blend Skinning (LBS) SECOND.
///
/// Fast-paths straight to [`skin_vertices`] with zero extra allocation when no morph weights are active.
pub fn morph_and_skin_vertices(
    vertices: &[SkinnedVertex],
    morph_targets: &MorphTargetSet,
    morph_weights: &[f32],
    skin_matrices: &[Mat4],
) -> Vec<([f32; 3], [f32; 3])> {
    let any_active = !morph_targets.is_empty()
        && morph_weights
            .iter()
            .take(morph_targets.len())
            .any(|&w| w.is_finite() && w.abs() > MORPH_WEIGHT_EPSILON);
    if !any_active {
        return skin_vertices(vertices, skin_matrices);
    }

    let base_pos: Vec<[f32; 3]> = vertices.iter().map(|v| v.position).collect();
    let base_nrm: Vec<[f32; 3]> = vertices.iter().map(|v| v.normal).collect();
    let morphed = morph_targets.evaluate_cpu(&base_pos, &base_nrm, None, morph_weights);

    let morphed_verts: Vec<SkinnedVertex> = vertices
        .iter()
        .enumerate()
        .map(|(i, v)| SkinnedVertex {
            position: morphed.positions[i],
            normal: morphed.normals[i],
            joints: v.joints,
            weights: v.weights,
        })
        .collect();
    skin_vertices(&morphed_verts, skin_matrices)
}

/// Parallel version of [`morph_and_skin_vertices`] (morph first, then parallel LBS skinning).
pub fn morph_and_skin_vertices_par(
    vertices: &[SkinnedVertex],
    morph_targets: &MorphTargetSet,
    morph_weights: &[f32],
    skin_matrices: &[Mat4],
) -> Vec<([f32; 3], [f32; 3])> {
    if vertices.len() < PARALLEL_SKIN_VERTEX_THRESHOLD {
        return morph_and_skin_vertices(vertices, morph_targets, morph_weights, skin_matrices);
    }
    let any_active = !morph_targets.is_empty()
        && morph_weights
            .iter()
            .take(morph_targets.len())
            .any(|&w| w.is_finite() && w.abs() > MORPH_WEIGHT_EPSILON);
    if !any_active {
        return skin_vertices_par(vertices, skin_matrices);
    }

    let base_pos: Vec<[f32; 3]> = vertices.iter().map(|v| v.position).collect();
    let base_nrm: Vec<[f32; 3]> = vertices.iter().map(|v| v.normal).collect();
    let morphed = morph_targets.evaluate_cpu(&base_pos, &base_nrm, None, morph_weights);

    let morphed_verts: Vec<SkinnedVertex> = vertices
        .iter()
        .enumerate()
        .map(|(i, v)| SkinnedVertex {
            position: morphed.positions[i],
            normal: morphed.normals[i],
            joints: v.joints,
            weights: v.weights,
        })
        .collect();
    skin_vertices_par(&morphed_verts, skin_matrices)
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

        let mut morph_weights = self.morph_weights;
        if let Some(primary_facs) = primary.sample_facs_weights(cur_t) {
            morph_weights = primary_facs;
            if let Some(blend_idx) = self.player.blend_clip {
                if let Some(sec_facs) = self
                    .clips
                    .get(blend_idx)
                    .and_then(|c| c.sample_facs_weights(self.player.blend_time))
                {
                    let bw = self.player.blend_weight.clamp(0.0, 1.0);
                    for (dst, &src) in morph_weights.iter_mut().zip(sec_facs.iter()) {
                        *dst = *dst + (src - *dst) * bw;
                    }
                }
            }
            self.morph_weights = morph_weights;
        }

        GpuPoseOutput {
            bone_matrices: self.skeleton.compute_skin_matrices_gpu(&poses),
            morph_weights,
            root_motion,
        }
    }

    /// Step the runtime instance and also evaluate arbitrary named morph weights for `target_set`.
    pub fn step_and_evaluate_with_morphs(
        &mut self,
        dt: f32,
        target_set: &MorphTargetSet,
    ) -> (GpuPoseOutput, Vec<f32>) {
        let gpu_pose = self.step_and_evaluate(dt);
        let target_weights = self
            .player
            .evaluate_morph_weights(&self.clips, Some(target_set));
        (gpu_pose, target_weights)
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
            morph_tracks: Vec::new(),
        };
        let clip_b = AnimationClip {
            name: "idle".into(),
            duration: 1.0,
            channels: vec![],
            morph_tracks: Vec::new(),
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
            morph_tracks: Vec::new(),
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
            morph_tracks: Vec::new(),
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

    #[test]
    fn morph_then_skin_order_applies_morph_in_bind_space_before_bone_rotation() {
        use crate::morph::{NamedMorphTarget, SparseMorphDelta};

        // Single bone rotating +90 deg around Z at origin.
        let skin_matrices = [Mat4::from_rotation_z(FRAC_PI_2)];
        let vertices = [SkinnedVertex {
            position: [1.0, 0.0, 0.0],
            normal: [1.0, 0.0, 0.0],
            joints: [0, 0, 0, 0],
            weights: [1.0, 0.0, 0.0, 0.0],
        }];

        // Morph pushes vertex +0.5 along bind-space +X and tilts normal toward +Y.
        let mut morphs = MorphTargetSet::new(1);
        morphs.push(NamedMorphTarget::sparse(
            "ExtendX",
            0.0,
            vec![SparseMorphDelta::new(
                0,
                [0.5, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0; 3],
            )],
        ));

        // Zero weight fast path matches skin_vertices bit-for-bit.
        assert_eq!(
            morph_and_skin_vertices(&vertices, &morphs, &[0.0], &skin_matrices),
            skin_vertices(&vertices, &skin_matrices),
        );

        // Morph FIRST: (1,0,0) + (0.5,0,0) = (1.5,0,0), then rotZ(+90 deg) => (0, 1.5, 0).
        // (Wrong skin-then-morph order would yield (0.5, 1.0, 0).)
        let out = morph_and_skin_vertices(&vertices, &morphs, &[1.0], &skin_matrices);
        assert!(out[0].0[0].abs() < 1e-5, "x={}", out[0].0[0]);
        assert!((out[0].0[1] - 1.5).abs() < 1e-5, "y={}", out[0].0[1]);
        assert!(out[0].0[2].abs() < 1e-5, "z={}", out[0].0[2]);

        // Normal: bind (1,0,0) + (0,1,0) -> normalize (s2, s2, 0) -> rotZ(+90 deg) => (-s2, s2, 0).
        let s2 = std::f32::consts::FRAC_1_SQRT_2;
        assert!((out[0].1[0] + s2).abs() < 1e-5, "nx={}", out[0].1[0]);
        assert!((out[0].1[1] - s2).abs() < 1e-5, "ny={}", out[0].1[1]);

        // Parallel threshold parity check.
        let many_verts = vec![vertices[0]; PARALLEL_SKIN_VERTEX_THRESHOLD + 64];
        let mut many_morphs = MorphTargetSet::new(many_verts.len());
        many_morphs.push(NamedMorphTarget::dense(
            "ExtendAll",
            0.0,
            vec![[0.5, 0.0, 0.0]; many_verts.len()],
            vec![[0.0, 1.0, 0.0]; many_verts.len()],
            Vec::new(),
        ));
        assert_eq!(
            morph_and_skin_vertices(&many_verts, &many_morphs, &[1.0], &skin_matrices),
            morph_and_skin_vertices_par(&many_verts, &many_morphs, &[1.0], &skin_matrices),
        );
    }

    #[test]
    fn animation_clip_and_player_drive_morph_weights_alongside_bones() {
        use crate::character_ai::MorphTargetRig;
        use crate::morph::{NamedMorphTarget, SparseMorphDelta};

        let skeleton = Skeleton {
            joints: vec![Joint {
                name: "head".into(),
                parent: None,
                rest_translation: Vec3::ZERO,
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            }],
            inverse_bind_matrices: vec![Mat4::IDENTITY],
        };

        let mut target_set = MorphTargetSet::new(1);
        target_set.push(NamedMorphTarget::sparse(
            "jawOpen",
            0.0,
            vec![SparseMorphDelta::new(0, [0.0, -0.1, 0.0], [0.0; 3], [0.0; 3])],
        ));
        target_set.push(NamedMorphTarget::sparse(
            "CustomSpikes",
            0.1,
            vec![SparseMorphDelta::new(0, [0.0, 0.3, 0.0], [0.0; 3], [0.0; 3])],
        ));

        let talk_clip = AnimationClip::new(
            "talk",
            1.0,
            vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Rotation(vec![
                    Quat::IDENTITY,
                    Quat::from_rotation_y(FRAC_PI_2),
                ]),
            }],
        )
        .with_morph_tracks(vec![MorphWeightTrack::new_linear(
            "HeadMesh",
            2,
            vec![0.0, 1.0],
            vec![0.0, 0.2, 1.0, 0.8],
        )
        .with_target_names(vec!["jawOpen".into(), "CustomSpikes".into()])]);

        let calm_clip = AnimationClip::new("calm", 1.0, Vec::new()).with_morph_tracks(vec![
            MorphWeightTrack::new_linear("HeadMesh", 2, vec![0.0, 1.0], vec![0.0, 0.0, 0.0, 0.0])
                .with_target_names(vec!["jawOpen".into(), "CustomSpikes".into()]),
        ]);

        // Sample bone + morphs together at t = 0.5.
        let (poses, weights) = talk_clip.sample_with_morph_set(&skeleton, &target_set, 0.5);
        assert!(poses[0].rotation.angle_between(Quat::from_rotation_y(FRAC_PI_2 * 0.5)) < 1e-4);
        assert!((weights[0] - 0.5).abs() < 1e-5);
        assert!((weights[1] - 0.5).abs() < 1e-5);

        // Player crossfades both skeleton and morph tracks cleanly.
        let mut player = AnimationPlayer {
            primary_clip: 0,
            primary_time: 0.5,
            blend_clip: Some(1),
            blend_time: 0.5,
            blend_weight: 0.5,
            speed: 1.0,
        };
        let (mats, blended_w) =
            player.evaluate_with_morphs(&skeleton, &[talk_clip.clone(), calm_clip.clone()], Some(&target_set));
        assert_eq!(mats.len(), 1);
        assert!((blended_w[0] - 0.25).abs() < 1e-5);
        assert!((blended_w[1] - 0.25).abs() < 1e-5);

        // AnimRuntimeInstance drives both GpuPoseOutput.morph_weights (FACS projection) and full target weights.
        let mut inst = AnimRuntimeInstance::new(skeleton, vec![talk_clip, calm_clip]);
        let (gpu, full_w) = inst.step_and_evaluate_with_morphs(0.5, &target_set);
        let jaw_idx = MorphTargetRig::channel_index("jawOpen").unwrap();
        assert!((gpu.morph_weights[jaw_idx] - 0.5).abs() < 1e-5);
        assert!((full_w[0] - 0.5).abs() < 1e-5);
        assert!((full_w[1] - 0.5).abs() < 1e-5);
        player.advance(0.1);
    }
}
