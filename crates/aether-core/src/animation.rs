//! Pure-Rust skeletal animation, keyframe interpolation (Step / Linear / CubicSpline + quaternion
//! SLERP), clip crossfade blending, and Linear Blend Skinning (LBS) for glTF-compatible rigs.

use glam::{Mat4, Quat, Vec3};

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

    /// Compute final skinning matrices (`world_joint * inverse_bind`) for any joint ordering
    /// (including glTF skins where a parent joint appears after a child joint in the array).
    pub fn compute_skin_matrices(&self, local_poses: &[JointPose]) -> Vec<Mat4> {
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
        (0..n)
            .map(|i| {
                let ibm = self
                    .inverse_bind_matrices
                    .get(i)
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                world[i].unwrap_or(Mat4::IDENTITY) * ibm
            })
            .collect()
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
}
