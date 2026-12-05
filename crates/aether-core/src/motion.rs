//! AAA real-life character motion, Inverse Kinematics (Two-Bone Analytical IK & FABRIK),
//! critically-damped Inertialization blending, Motion Matching pose search, and Verlet
//! secondary motion for strand hair & cloth driven by 3D turbulent wind fields.

use crate::animation::{AnimationClip, JointPose, Skeleton};
use crate::weather::WindField3D;
use glam::{Mat4, Quat, Vec3};

/// Output of analytical two-bone IK solver (hip/knee/ankle or shoulder/elbow/wrist).
#[derive(Clone, Copy, Debug)]
pub struct TwoBoneIkResult {
    pub root_pos: Vec3,
    pub mid_pos: Vec3,
    pub end_pos: Vec3,
    pub upper_rotation: Quat,
    pub lower_rotation: Quat,
    pub reached: bool,
}

/// Exact analytical two-bone IK solver with pole vector and soft-extension damping to avoid knee/elbow pop.
pub fn solve_two_bone_ik(
    root: Vec3,
    upper_len: f32,
    lower_len: f32,
    target: Vec3,
    pole_world: Vec3,
) -> TwoBoneIkResult {
    let l1 = upper_len.max(1.0e-4);
    let l2 = lower_len.max(1.0e-4);
    let to_target = target - root;
    let raw_dist = to_target.length();
    let min_reach = (l1 - l2).abs() + 1.0e-4;
    let max_reach = (l1 + l2) - 1.0e-4;
    // Soft-extension knee/elbow damping near 97%..100% reach prevents snapping pop.
    let soft_start = max_reach * 0.97;
    let dist = if raw_dist > soft_start {
        let excess = raw_dist - soft_start;
        let span = (max_reach - soft_start).max(1.0e-4);
        soft_start + span * (1.0 - (-excess / span).exp())
    } else {
        raw_dist.max(min_reach)
    };
    let dir = if raw_dist > 1.0e-6 {
        to_target / raw_dist
    } else {
        Vec3::NEG_Y
    };

    // Law of cosines for angle at root joint.
    let cos_a = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();

    // Bend plane orthogonalized toward pole vector.
    let to_pole = pole_world - root;
    let pole_proj = to_pole - dir * to_pole.dot(dir);
    let bend_axis = if pole_proj.length_squared() > 1.0e-6 {
        pole_proj.normalize()
    } else {
        let fallback = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        dir.cross(fallback).normalize()
    };

    let mid_pos = root + dir * (l1 * cos_a) + bend_axis * (l1 * sin_a);
    let end_pos = root + dir * dist;

    let upper_dir = (mid_pos - root).normalize_or_zero();
    let lower_dir = (end_pos - mid_pos).normalize_or_zero();
    let upper_rotation = Quat::from_rotation_arc(Vec3::NEG_Y, if upper_dir.length_squared() > 0.5 { upper_dir } else { Vec3::NEG_Y });
    let lower_rotation = Quat::from_rotation_arc(
        if upper_dir.length_squared() > 0.5 { upper_dir } else { Vec3::NEG_Y },
        if lower_dir.length_squared() > 0.5 { lower_dir } else { Vec3::NEG_Y },
    );

    TwoBoneIkResult {
        root_pos: root,
        mid_pos,
        end_pos,
        upper_rotation,
        lower_rotation,
        reached: raw_dist <= max_reach + 1.0e-3 && raw_dist >= min_reach - 1.0e-3,
    }
}

/// Multi-bone FABRIK (Forward And Backward Reaching Inverse Kinematics) solver.
/// Preserves exact segment lengths while converging the tip onto `target` with root pinned.
pub fn solve_fabrik(
    joints: &mut [Vec3],
    target: Vec3,
    max_iterations: u32,
    tolerance: f32,
) -> f32 {
    if joints.len() < 2 {
        return 0.0;
    }
    let root = joints[0];
    let n = joints.len();
    let mut lengths = Vec::with_capacity(n - 1);
    let mut total_len = 0.0f32;
    for i in 0..n - 1 {
        let l = (joints[i + 1] - joints[i]).length().max(1.0e-5);
        lengths.push(l);
        total_len += l;
    }

    let dist_to_target = (target - root).length();
    if dist_to_target >= total_len {
        let dir = (target - root).normalize_or_zero();
        let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::Y };
        for i in 0..n - 1 {
            joints[i + 1] = joints[i] + dir * lengths[i];
        }
        return (joints[n - 1] - target).length();
    }

    let tol = tolerance.max(1.0e-5);
    for _ in 0..max_iterations.max(1) {
        if (joints[n - 1] - target).length() <= tol {
            break;
        }
        // Backward pass: pin tip to target.
        joints[n - 1] = target;
        for i in (0..n - 1).rev() {
            let dir = (joints[i] - joints[i + 1]).normalize_or_zero();
            let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::Y };
            joints[i] = joints[i + 1] + dir * lengths[i];
        }
        // Forward pass: restore root pin.
        joints[0] = root;
        for i in 0..n - 1 {
            let dir = (joints[i + 1] - joints[i]).normalize_or_zero();
            let dir = if dir.length_squared() > 0.5 { dir } else { Vec3::Y };
            joints[i + 1] = joints[i] + dir * lengths[i];
        }
    }
    (joints[n - 1] - target).length()
}

/// Critically-damped spring-damper Inertialization state per joint.
/// Eliminates animation popping on instantaneous clip cuts, pivots, and fast locomotion reversals.
#[derive(Clone, Debug)]
struct JointInertia {
    pos_offset: Vec3,
    pos_vel: Vec3,
    rot_axis_angle: Vec3,
    rot_vel: Vec3,
    scale_offset: Vec3,
    scale_vel: Vec3,
}

impl Default for JointInertia {
    fn default() -> Self {
        Self {
            pos_offset: Vec3::ZERO,
            pos_vel: Vec3::ZERO,
            rot_axis_angle: Vec3::ZERO,
            rot_vel: Vec3::ZERO,
            scale_offset: Vec3::ZERO,
            scale_vel: Vec3::ZERO,
        }
    }
}

/// AAA Inertialization blender (GDC 2018 / Dead-Blending spring-damper formulation).
#[derive(Clone, Debug)]
pub struct Inertializer {
    joints: Vec<JointInertia>,
    /// Half-life in seconds (smaller = snappier transition, e.g. `0.08..0.20`).
    pub half_life: f32,
}

impl Inertializer {
    pub fn new(joint_count: usize, half_life: f32) -> Self {
        Self {
            joints: vec![JointInertia::default(); joint_count],
            half_life: half_life.clamp(0.01, 2.0),
        }
    }

    /// Trigger an instantaneous transition from `prev_pose` (with previous frame `prev_prev_pose`,
    /// `prev_dt`) into `new_target_pose`, capturing continuous C1 offset & velocity.
    pub fn trigger_transition(
        &mut self,
        prev_pose: &[JointPose],
        prev_prev_pose: &[JointPose],
        new_target_pose: &[JointPose],
        prev_dt: f32,
    ) {
        let inv_dt = if prev_dt > 1.0e-5 { 1.0 / prev_dt } else { 0.0 };
        let n = new_target_pose.len();
        if self.joints.len() != n {
            self.joints.resize(n, JointInertia::default());
        }
        for (i, &dst) in new_target_pose.iter().enumerate() {
            let cur = prev_pose.get(i).copied().unwrap_or(dst);
            let old = prev_prev_pose.get(i).copied().unwrap_or(cur);

            self.joints[i].pos_offset = cur.translation - dst.translation;
            self.joints[i].pos_vel = (cur.translation - old.translation) * inv_dt;

            let q_diff = (cur.rotation.normalize() * dst.rotation.normalize().conjugate()).normalize();
            let q_diff = if q_diff.w < 0.0 { -q_diff } else { q_diff };
            let (axis, angle) = q_diff.to_axis_angle();
            self.joints[i].rot_axis_angle = axis * angle;

            let q_vel = (cur.rotation.normalize() * old.rotation.normalize().conjugate()).normalize();
            let q_vel = if q_vel.w < 0.0 { -q_vel } else { q_vel };
            let (va, vang) = q_vel.to_axis_angle();
            self.joints[i].rot_vel = va * (vang * inv_dt);

            self.joints[i].scale_offset = cur.scale - dst.scale;
            self.joints[i].scale_vel = (cur.scale - old.scale) * inv_dt;
        }
    }

    /// Decay inertial offsets by `dt` and apply them onto `target_pose`.
    pub fn apply(&mut self, target_pose: &[JointPose], dt: f32) -> Vec<JointPose> {
        let dt = dt.max(0.0);
        // Critically damped spring decay: omega = 2 * ln(2) / half_life.
        let y = (2.0 * std::f32::consts::LN_2) / self.half_life.max(0.01);
        let ey = (-y * dt).exp();
        let n = target_pose.len();
        if self.joints.len() != n {
            self.joints.resize(n, JointInertia::default());
        }
        let mut out = Vec::with_capacity(n);
        for (st, &dst) in self.joints.iter_mut().zip(target_pose.iter()) {
            let step_vec = |x: &mut Vec3, v: &mut Vec3| {
                let j1 = *v + *x * y;
                *x = (*x + j1 * dt) * ey;
                *v = (*v - j1 * (y * dt)) * ey;
            };
            step_vec(&mut st.pos_offset, &mut st.pos_vel);
            step_vec(&mut st.rot_axis_angle, &mut st.rot_vel);
            step_vec(&mut st.scale_offset, &mut st.scale_vel);

            let ang = st.rot_axis_angle.length();
            let q_off = if ang > 1.0e-5 {
                Quat::from_axis_angle(st.rot_axis_angle / ang, ang)
            } else {
                Quat::IDENTITY
            };
            out.push(JointPose {
                translation: dst.translation + st.pos_offset,
                rotation: (q_off * dst.rotation.normalize()).normalize(),
                scale: dst.scale + st.scale_offset,
            });
        }
        out
    }

    /// Maximum remaining positional offset across all joints (useful to verify convergence).
    pub fn max_position_residual(&self) -> f32 {
        self.joints
            .iter()
            .map(|j| j.pos_offset.length())
            .fold(0.0f32, f32::max)
    }
}

/// Compact pose + trajectory feature vector used by Motion Matching.
#[derive(Clone, Copy, Debug)]
pub struct MotionFeature {
    pub clip_id: usize,
    pub frame_time: f32,
    /// Future root positions (character-local XZ) at +0.2s, +0.4s, +0.6s.
    pub future_pos_xz: [[f32; 2]; 3],
    /// Future facing unit directions (character-local XZ) at +0.2s, +0.4s, +0.6s.
    pub future_dir_xz: [[f32; 2]; 3],
    /// Character-local left & right foot positions.
    pub left_foot_pos: [f32; 3],
    pub right_foot_pos: [f32; 3],
    /// Character-local hip velocity.
    pub hip_velocity: [f32; 3],
}

/// Result of a Motion Matching pose database query.
#[derive(Clone, Copy, Debug)]
pub struct MotionMatch {
    pub clip_id: usize,
    pub frame_time: f32,
    pub cost: f32,
}

/// Fast Motion Matching database indexing locomotion clips for instant responsive pose selection.
#[derive(Clone, Debug, Default)]
pub struct MotionDatabase {
    pub entries: Vec<MotionFeature>,
}

impl MotionDatabase {
    pub fn push(&mut self, feature: MotionFeature) {
        self.entries.push(feature);
    }

    /// Find the lowest-cost matching clip & frame given desired trajectory and current pose state.
    pub fn search(
        &self,
        query: &MotionFeature,
        trajectory_weight: f32,
        pose_weight: f32,
        current_clip: Option<(usize, f32)>,
        continuity_bonus: f32,
    ) -> Option<MotionMatch> {
        let mut best: Option<MotionMatch> = None;
        for e in &self.entries {
            let mut traj_cost = 0.0f32;
            for k in 0..3 {
                let dx = e.future_pos_xz[k][0] - query.future_pos_xz[k][0];
                let dz = e.future_pos_xz[k][1] - query.future_pos_xz[k][1];
                traj_cost += dx * dx + dz * dz;
                let fx = e.future_dir_xz[k][0] - query.future_dir_xz[k][0];
                let fz = e.future_dir_xz[k][1] - query.future_dir_xz[k][1];
                traj_cost += (fx * fx + fz * fz) * 0.65;
            }
            let lf = Vec3::from_array(e.left_foot_pos) - Vec3::from_array(query.left_foot_pos);
            let rf = Vec3::from_array(e.right_foot_pos) - Vec3::from_array(query.right_foot_pos);
            let hv = Vec3::from_array(e.hip_velocity) - Vec3::from_array(query.hip_velocity);
            let pose_cost = lf.length_squared() + rf.length_squared() + hv.length_squared() * 0.5;

            let mut cost = traj_cost * trajectory_weight + pose_cost * pose_weight;
            if let Some((cid, ctime)) = current_clip {
                if cid == e.clip_id && (e.frame_time - ctime).abs() < 0.08 {
                    cost = (cost - continuity_bonus.max(0.0)).max(0.0);
                }
            }
            if best.is_none_or(|b| cost < b.cost) {
                best = Some(MotionMatch {
                    clip_id: e.clip_id,
                    frame_time: e.frame_time,
                    cost,
                });
            }
        }
        best
    }

    /// Find the lowest-cost matching clip & frame among entries where `allowed_clip(clip_id)` is true.
    pub fn search_filtered(
        &self,
        query: &MotionFeature,
        trajectory_weight: f32,
        pose_weight: f32,
        current_clip: Option<(usize, f32)>,
        continuity_bonus: f32,
        mut allowed_clip: impl FnMut(usize) -> bool,
    ) -> Option<MotionMatch> {
        let mut best: Option<MotionMatch> = None;
        for e in &self.entries {
            if !allowed_clip(e.clip_id) {
                continue;
            }
            let mut traj_cost = 0.0f32;
            for k in 0..3 {
                let dx = e.future_pos_xz[k][0] - query.future_pos_xz[k][0];
                let dz = e.future_pos_xz[k][1] - query.future_pos_xz[k][1];
                traj_cost += dx * dx + dz * dz;
                let fx = e.future_dir_xz[k][0] - query.future_dir_xz[k][0];
                let fz = e.future_dir_xz[k][1] - query.future_dir_xz[k][1];
                traj_cost += (fx * fx + fz * fz) * 0.65;
            }
            let lf = Vec3::from_array(e.left_foot_pos) - Vec3::from_array(query.left_foot_pos);
            let rf = Vec3::from_array(e.right_foot_pos) - Vec3::from_array(query.right_foot_pos);
            let hv = Vec3::from_array(e.hip_velocity) - Vec3::from_array(query.hip_velocity);
            let pose_cost = lf.length_squared() + rf.length_squared() + hv.length_squared() * 0.5;

            let mut cost = traj_cost * trajectory_weight + pose_cost * pose_weight;
            if let Some((cid, ctime)) = current_clip {
                if cid == e.clip_id && (e.frame_time - ctime).abs() < 0.08 {
                    cost = (cost - continuity_bonus.max(0.0)).max(0.0);
                }
            }
            if best.is_none_or(|b| cost < b.cost) {
                best = Some(MotionMatch {
                    clip_id: e.clip_id,
                    frame_time: e.frame_time,
                    cost,
                });
            }
        }
        best
    }

    /// Sample `clip` at `sample_dt` intervals and push `MotionFeature` trajectory & foot entries.
    #[allow(clippy::too_many_arguments)]
    pub fn build_from_clip(
        &mut self,
        clip_id: usize,
        clip: &AnimationClip,
        skeleton: &Skeleton,
        root_joint: usize,
        left_foot_joint: usize,
        right_foot_joint: usize,
        sample_dt: f32,
    ) {
        let dt = sample_dt.clamp(0.02, 0.25);
        let dur = clip.duration.max(dt);
        let steps = ((dur / dt).floor() as usize).max(1);
        let root_idx = root_joint.min(skeleton.joints.len().saturating_sub(1));
        let lf_idx = left_foot_joint.min(skeleton.joints.len().saturating_sub(1));
        let rf_idx = right_foot_joint.min(skeleton.joints.len().saturating_sub(1));

        for s in 0..=steps {
            let t = (s as f32 * dt).min(dur);
            let poses = clip.sample_clamped(skeleton, t);
            let wm = skeleton.compute_world_matrices(&poses);
            if wm.is_empty() {
                break;
            }
            let root_pos = wm[root_idx].transform_point3(Vec3::ZERO);
            let (_, root_rot, _) = wm[root_idx].to_scale_rotation_translation();
            let inv_rot = root_rot.normalize().inverse();

            let prev_t = (t - dt).max(0.0);
            let prev_wm = skeleton.compute_world_matrices(&clip.sample_clamped(skeleton, prev_t));
            let prev_root = prev_wm[root_idx].transform_point3(Vec3::ZERO);
            let vel_dt = (t - prev_t).max(1e-4);
            let hip_vel = inv_rot * ((root_pos - prev_root) / vel_dt);

            let lf_local = inv_rot * (wm[lf_idx].transform_point3(Vec3::ZERO) - root_pos);
            let rf_local = inv_rot * (wm[rf_idx].transform_point3(Vec3::ZERO) - root_pos);

            let mut future_pos_xz = [[0.0f32; 2]; 3];
            let mut future_dir_xz = [[0.0f32; 2]; 3];
            for (k, offset) in [0.2f32, 0.4, 0.6].iter().enumerate() {
                let ft = t + offset;
                let fp = clip.sample_clamped(skeleton, ft.min(dur));
                let fwm = skeleton.compute_world_matrices(&fp);
                let f_pos = fwm[root_idx].transform_point3(Vec3::ZERO);
                let (_, f_rot, _) = fwm[root_idx].to_scale_rotation_translation();
                let rel = inv_rot * (f_pos - root_pos);
                let fwd = (inv_rot * (f_rot * Vec3::Z)).normalize_or_zero();
                future_pos_xz[k] = [rel.x, rel.z];
                let flen = (fwd.x * fwd.x + fwd.z * fwd.z).sqrt();
                if flen > 1e-4 {
                    future_dir_xz[k] = [fwd.x / flen, fwd.z / flen];
                } else {
                    future_dir_xz[k] = [0.0, 1.0];
                }
            }

            self.push(MotionFeature {
                clip_id,
                frame_time: t,
                future_pos_xz,
                future_dir_xz,
                left_foot_pos: lf_local.to_array(),
                right_foot_pos: rf_local.to_array(),
                hip_velocity: hip_vel.to_array(),
            });
        }
    }

    /// Sample `clip` at `sample_dt` intervals and push `MotionFeature` entries with synthesized
    /// character-local trajectory & velocity from `nominal_vel_local` and `nominal_yaw_rate`
    /// combined with any clip root delta.
    #[allow(clippy::too_many_arguments)]
    pub fn build_from_clip_with_motion(
        &mut self,
        clip_id: usize,
        clip: &AnimationClip,
        skeleton: &Skeleton,
        root_joint: usize,
        left_foot_joint: usize,
        right_foot_joint: usize,
        sample_dt: f32,
        nominal_vel_local: Vec3,
        nominal_yaw_rate: f32,
    ) {
        let dt = if sample_dt.is_finite() {
            sample_dt.clamp(0.02, 0.25)
        } else {
            0.05
        };
        let nom_vel = Vec3::new(
            if nominal_vel_local.x.is_finite() { nominal_vel_local.x } else { 0.0 },
            if nominal_vel_local.y.is_finite() { nominal_vel_local.y } else { 0.0 },
            if nominal_vel_local.z.is_finite() { nominal_vel_local.z } else { 0.0 },
        );
        let yaw_rate = if nominal_yaw_rate.is_finite() {
            nominal_yaw_rate.clamp(-20.0, 20.0)
        } else {
            0.0
        };
        let dur = clip.duration.max(dt);
        let steps = ((dur / dt).floor() as usize).max(1);
        let root_idx = root_joint.min(skeleton.joints.len().saturating_sub(1));
        let lf_idx = left_foot_joint.min(skeleton.joints.len().saturating_sub(1));
        let rf_idx = right_foot_joint.min(skeleton.joints.len().saturating_sub(1));

        for s in 0..=steps {
            let t = (s as f32 * dt).min(dur);
            let poses = clip.sample_clamped(skeleton, t);
            let wm = skeleton.compute_world_matrices(&poses);
            if wm.is_empty() {
                break;
            }
            let root_pos = wm[root_idx].transform_point3(Vec3::ZERO);
            let (_, root_rot, _) = wm[root_idx].to_scale_rotation_translation();
            let inv_rot = root_rot.normalize().inverse();

            let prev_t = (t - dt).max(0.0);
            let prev_wm = skeleton.compute_world_matrices(&clip.sample_clamped(skeleton, prev_t));
            let prev_root = prev_wm[root_idx].transform_point3(Vec3::ZERO);
            let vel_dt = (t - prev_t).max(1e-4);
            let clip_vel = inv_rot * ((root_pos - prev_root) / vel_dt);
            let hip_vel = clip_vel + nom_vel;

            let lf_local = inv_rot * (wm[lf_idx].transform_point3(Vec3::ZERO) - root_pos);
            let rf_local = inv_rot * (wm[rf_idx].transform_point3(Vec3::ZERO) - root_pos);

            let mut future_pos_xz = [[0.0f32; 2]; 3];
            let mut future_dir_xz = [[0.0f32; 2]; 3];
            for (k, &offset) in [0.2f32, 0.4, 0.6].iter().enumerate() {
                let ft = (t + offset).min(dur);
                let fp = clip.sample_clamped(skeleton, ft);
                let fwm = skeleton.compute_world_matrices(&fp);
                let f_pos = fwm[root_idx].transform_point3(Vec3::ZERO);
                let (_, f_rot, _) = fwm[root_idx].to_scale_rotation_translation();
                let clip_rel = inv_rot * (f_pos - root_pos);

                let (syn_x, syn_z) = if yaw_rate.abs() > 1e-4 {
                    let ang = yaw_rate * offset;
                    let s_w = ang.sin() / yaw_rate;
                    let c_w = (1.0 - ang.cos()) / yaw_rate;
                    (
                        nom_vel.x * s_w + nom_vel.z * c_w,
                        -nom_vel.x * c_w + nom_vel.z * s_w,
                    )
                } else {
                    (nom_vel.x * offset, nom_vel.z * offset)
                };

                future_pos_xz[k] = [clip_rel.x + syn_x, clip_rel.z + syn_z];

                let yaw_q = Quat::from_rotation_y(yaw_rate * offset);
                let fwd = (yaw_q * (inv_rot * (f_rot * Vec3::Z))).normalize_or_zero();
                let flen = (fwd.x * fwd.x + fwd.z * fwd.z).sqrt();
                if flen > 1e-4 {
                    future_dir_xz[k] = [fwd.x / flen, fwd.z / flen];
                } else {
                    future_dir_xz[k] = [0.0, 1.0];
                }
            }

            self.push(MotionFeature {
                clip_id,
                frame_time: t,
                future_pos_xz,
                future_dir_xz,
                left_foot_pos: lf_local.to_array(),
                right_foot_pos: rf_local.to_array(),
                hip_velocity: hip_vel.to_array(),
            });
        }
    }
}

/// Stateful Motion Matching controller connecting [`MotionDatabase`], [`Inertializer`],
/// and [`AnimationClip`]s with switch hysteresis to prevent rapid clip flip-flopping.
#[derive(Clone, Debug)]
pub struct MotionMatcher {
    pub db: MotionDatabase,
    pub current_clip: usize,
    pub current_time: f32,
    pub inertializer: Inertializer,
    pub prev_poses: Vec<JointPose>,
    pub prev_prev_poses: Vec<JointPose>,
    pub last_dt: f32,
    pub trajectory_weight: f32,
    pub pose_weight: f32,
    pub continuity_bonus: f32,
    pub min_switch_advantage: f32,
    pub min_switch_cooldown: f32,
    time_since_switch: f32,
}

impl MotionMatcher {
    pub fn new(joint_count: usize, half_life: f32, db: MotionDatabase) -> Self {
        Self {
            db,
            current_clip: 0,
            current_time: 0.0,
            inertializer: Inertializer::new(joint_count, half_life),
            prev_poses: Vec::new(),
            prev_prev_poses: Vec::new(),
            last_dt: 1.0 / 60.0,
            trajectory_weight: 1.0,
            pose_weight: 0.5,
            continuity_bonus: 0.12,
            min_switch_advantage: 0.08,
            min_switch_cooldown: 0.12,
            time_since_switch: 1.0,
        }
    }

    pub fn step(
        &mut self,
        desired_query: &MotionFeature,
        skeleton: &Skeleton,
        clips: &[AnimationClip],
        dt: f32,
    ) -> Vec<JointPose> {
        let dt_c = dt.max(0.0);
        self.time_since_switch += dt_c;

        let current_dur = clips
            .get(self.current_clip)
            .map(|c| c.duration)
            .unwrap_or(0.0);
        if current_dur > 1.0e-5 {
            self.current_time = self.current_time.rem_euclid(current_dur);
        }
        let cyclic_dist = |a: f32, b: f32| -> f32 {
            let d = (a - b).abs();
            if current_dur > 1.0e-5 {
                d.min((current_dur - d).abs())
            } else {
                d
            }
        };

        if let Some(m) = self.db.search(
            desired_query,
            self.trajectory_weight,
            self.pose_weight,
            Some((self.current_clip, self.current_time)),
            self.continuity_bonus,
        ) {
            let cur_cost = self
                .db
                .entries
                .iter()
                .filter(|e| e.clip_id == self.current_clip)
                .min_by(|a, b| {
                    cyclic_dist(a.frame_time, self.current_time)
                        .total_cmp(&cyclic_dist(b.frame_time, self.current_time))
                })
                .map(|e| {
                    let mut tc = 0.0f32;
                    for k in 0..3 {
                        let dx = e.future_pos_xz[k][0] - desired_query.future_pos_xz[k][0];
                        let dz = e.future_pos_xz[k][1] - desired_query.future_pos_xz[k][1];
                        tc += dx * dx + dz * dz;
                    }
                    let lf = Vec3::from_array(e.left_foot_pos)
                        - Vec3::from_array(desired_query.left_foot_pos);
                    let rf = Vec3::from_array(e.right_foot_pos)
                        - Vec3::from_array(desired_query.right_foot_pos);
                    tc * self.trajectory_weight + (lf.length_squared() + rf.length_squared()) * self.pose_weight
                })
                .unwrap_or(f32::INFINITY);

            let should_switch = (m.clip_id != self.current_clip
                || cyclic_dist(m.frame_time, self.current_time) > 0.35)
                && self.time_since_switch >= self.min_switch_cooldown
                && (cur_cost - m.cost > self.min_switch_advantage || !cur_cost.is_finite());

            if should_switch && m.clip_id < clips.len() {
                self.current_clip = m.clip_id;
                self.current_time = m.frame_time;
                self.time_since_switch = 0.0;
                if !self.prev_poses.is_empty() {
                    let target = clips[self.current_clip].sample(skeleton, self.current_time);
                    let prev_prev = if self.prev_prev_poses.is_empty() {
                        &self.prev_poses
                    } else {
                        &self.prev_prev_poses
                    };
                    self.inertializer.trigger_transition(
                        &self.prev_poses,
                        prev_prev,
                        &target,
                        self.last_dt.max(1.0 / 60.0),
                    );
                }
            }
        }

        self.current_time += dt_c;
        if let Some(clip) = clips.get(self.current_clip) {
            if clip.duration > 1.0e-5 {
                self.current_time = self.current_time.rem_euclid(clip.duration);
            }
        }
        let raw = clips
            .get(self.current_clip)
            .map(|c| c.sample(skeleton, self.current_time))
            .unwrap_or_else(|| skeleton.rest_poses());
        let final_poses = self.inertializer.apply(&raw, dt_c);
        self.prev_prev_poses = std::mem::replace(&mut self.prev_poses, final_poses.clone());
        if dt_c > 1.0e-5 {
            self.last_dt = dt_c;
        }
        final_poses
    }
}

// ============================================================================
// Pelvis-Adjusting Biped Terrain Foot-IK, Two-Hand Weapon IK, Hit Reactions
// ============================================================================

#[derive(Clone, Copy, Debug)]
pub struct FootIkRigConfig {
    pub hips_bone: usize,
    /// `[hip, knee, foot]` indices for the left leg.
    pub left_leg: [usize; 3],
    /// `[hip, knee, foot]` indices for the right leg.
    pub right_leg: [usize; 3],
    pub foot_height_offset: f32,
    pub max_pelvis_drop: f32,
}

fn align_bone_chain_dir(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    parent_idx: usize,
    child_idx: usize,
    desired_child_world: Vec3,
) {
    let p_w = world_mats[parent_idx].transform_point3(Vec3::ZERO);
    let c_w = world_mats[child_idx].transform_point3(Vec3::ZERO);
    let old_dir = (c_w - p_w).normalize_or_zero();
    let new_dir = (desired_child_world - p_w).normalize_or_zero();
    if old_dir.length_squared() < 0.5 || new_dir.length_squared() < 0.5 {
        return;
    }
    let dq_world = Quat::from_rotation_arc(old_dir, new_dir);
    let gp_rot = match skeleton.joints[parent_idx].parent {
        Some(gp) if gp < world_mats.len() => world_mats[gp].to_scale_rotation_translation().1.normalize(),
        _ => Quat::IDENTITY,
    };
    let dq_local = (gp_rot.conjugate() * dq_world * gp_rot).normalize();
    poses[parent_idx].rotation = (dq_local * poses[parent_idx].rotation.normalize()).normalize();
    *world_mats = skeleton.compute_world_matrices(poses);
}

/// Solve terrain Foot-IK for both legs with automatic pelvis drop for stairs/slopes
/// and ankle normal alignment.
pub fn solve_biped_foot_ik(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    cfg: &FootIkRigConfig,
    mut ground_query: impl FnMut(Vec3) -> Option<(f32, Vec3)>,
) -> (TwoBoneIkResult, TwoBoneIkResult) {
    let n = skeleton.joints.len();
    let fallback = TwoBoneIkResult {
        root_pos: Vec3::ZERO,
        mid_pos: Vec3::ZERO,
        end_pos: Vec3::ZERO,
        upper_rotation: Quat::IDENTITY,
        lower_rotation: Quat::IDENTITY,
        reached: false,
    };
    if world_mats.len() < n
        || cfg.hips_bone >= n
        || cfg.left_leg.iter().any(|&b| b >= n)
        || cfg.right_leg.iter().any(|&b| b >= n)
    {
        return (fallback, fallback);
    }

    let lf_pos = world_mats[cfg.left_leg[2]].transform_point3(Vec3::ZERO);
    let rf_pos = world_mats[cfg.right_leg[2]].transform_point3(Vec3::ZERO);
    let l_hit = ground_query(lf_pos);
    let r_hit = ground_query(rf_pos);

    let l_delta = l_hit.map_or(0.0, |(gy, _)| gy + cfg.foot_height_offset - lf_pos.y);
    let r_delta = r_hit.map_or(0.0, |(gy, _)| gy + cfg.foot_height_offset - rf_pos.y);
    let pelvis_drop = l_delta.min(r_delta).clamp(-cfg.max_pelvis_drop.max(0.0), 0.0);
    if pelvis_drop.abs() > 1e-5 {
        poses[cfg.hips_bone].translation.y += pelvis_drop;
        *world_mats = skeleton.compute_world_matrices(poses);
    }

    let solve_leg = |poses: &mut [JointPose],
                     world_mats: &mut Vec<Mat4>,
                     leg: [usize; 3],
                     hit: Option<(f32, Vec3)>|
     -> TwoBoneIkResult {
        let hip_p = world_mats[leg[0]].transform_point3(Vec3::ZERO);
        let knee_p = world_mats[leg[1]].transform_point3(Vec3::ZERO);
        let foot_p = world_mats[leg[2]].transform_point3(Vec3::ZERO);
        let l1 = (knee_p - hip_p).length().max(1e-4);
        let l2 = (foot_p - knee_p).length().max(1e-4);
        let target_y = hit.map_or(foot_p.y, |(gy, _)| gy + cfg.foot_height_offset);
        let target = Vec3::new(foot_p.x, target_y, foot_p.z);
        let pole = knee_p + Vec3::new(0.0, 0.0, 0.8);
        let res = solve_two_bone_ik(hip_p, l1, l2, target, pole);
        align_bone_chain_dir(skeleton, poses, world_mats, leg[0], leg[1], res.mid_pos);
        align_bone_chain_dir(skeleton, poses, world_mats, leg[1], leg[2], res.end_pos);
        if let Some((_, gn)) = hit {
            let gn_n = gn.normalize_or_zero();
            if gn_n.length_squared() > 0.5 {
                let align_q = Quat::from_rotation_arc(Vec3::Y, gn_n);
                let kp_rot = world_mats[leg[1]].to_scale_rotation_translation().1.normalize();
                let local_align = (kp_rot.conjugate() * align_q * kp_rot).normalize();
                poses[leg[2]].rotation = (local_align * poses[leg[2]].rotation.normalize()).normalize();
            }
        }
        res
    };

    let l_res = solve_leg(poses, world_mats, cfg.left_leg, l_hit);
    let r_res = solve_leg(poses, world_mats, cfg.right_leg, r_hit);
    *world_mats = skeleton.compute_world_matrices(poses);
    (l_res, r_res)
}

#[derive(Clone, Copy, Debug)]
pub struct HandWeaponIkTarget {
    pub right_shoulder: usize,
    pub right_elbow: usize,
    pub right_hand: usize,
    pub left_shoulder: usize,
    pub left_elbow: usize,
    pub left_hand: usize,
    pub weapon_grip_world: Vec3,
    pub offhand_foregrip_world: Vec3,
    pub right_pole: Vec3,
    pub left_pole: Vec3,
    pub weight: f32,
}

/// Solve two-handed weapon grip IK (dominant hand onto grip + support hand onto foregrip).
pub fn solve_hand_weapon_ik(
    skeleton: &Skeleton,
    poses: &mut [JointPose],
    world_mats: &mut Vec<Mat4>,
    target: &HandWeaponIkTarget,
) -> (TwoBoneIkResult, TwoBoneIkResult) {
    let n = skeleton.joints.len();
    let w = target.weight.clamp(0.0, 1.0);
    let solve_arm = |poses: &mut [JointPose],
                     world_mats: &mut Vec<Mat4>,
                     s: usize,
                     e: usize,
                     h: usize,
                     dst: Vec3,
                     pole: Vec3|
     -> TwoBoneIkResult {
        if s >= n || e >= n || h >= n || world_mats.len() < n {
            return TwoBoneIkResult {
                root_pos: Vec3::ZERO,
                mid_pos: Vec3::ZERO,
                end_pos: Vec3::ZERO,
                upper_rotation: Quat::IDENTITY,
                lower_rotation: Quat::IDENTITY,
                reached: false,
            };
        }
        let sp = world_mats[s].transform_point3(Vec3::ZERO);
        let ep = world_mats[e].transform_point3(Vec3::ZERO);
        let hp = world_mats[h].transform_point3(Vec3::ZERO);
        let l1 = (ep - sp).length().max(1e-4);
        let l2 = (hp - ep).length().max(1e-4);
        let res = solve_two_bone_ik(sp, l1, l2, dst, pole);
        if w > 1e-5 {
            align_bone_chain_dir(skeleton, poses, world_mats, s, e, ep.lerp(res.mid_pos, w));
            let hp_after = world_mats[h].transform_point3(Vec3::ZERO);
            align_bone_chain_dir(
                skeleton,
                poses,
                world_mats,
                e,
                h,
                hp_after.lerp(res.end_pos, w),
            );
        }
        res
    };
    let r_res = solve_arm(
        poses,
        world_mats,
        target.right_shoulder,
        target.right_elbow,
        target.right_hand,
        target.weapon_grip_world,
        target.right_pole,
    );
    let l_res = solve_arm(
        poses,
        world_mats,
        target.left_shoulder,
        target.left_elbow,
        target.left_hand,
        target.offhand_foregrip_world,
        target.left_pole,
    );
    (r_res, l_res)
}

/// Spring-damper physical hit-reaction overlay applied additively onto animated bone rotations.
#[derive(Clone, Debug)]
pub struct PhysicalHitReaction {
    joint_offsets: Vec<Vec3>,
    joint_vels: Vec<Vec3>,
    pub stiffness: f32,
    pub damping: f32,
    pub max_angle_rad: f32,
}

impl PhysicalHitReaction {
    pub fn new(joint_count: usize) -> Self {
        Self {
            joint_offsets: vec![Vec3::ZERO; joint_count],
            joint_vels: vec![Vec3::ZERO; joint_count],
            stiffness: 180.0,
            damping: 18.0,
            max_angle_rad: 0.75,
        }
    }

    pub fn apply_impulse(
        &mut self,
        skeleton: &Skeleton,
        hit_bone: usize,
        impulse_world: Vec3,
        world_mats: &[Mat4],
        propagation_depth: usize,
    ) {
        let n = skeleton.joints.len();
        if self.joint_offsets.len() != n {
            self.joint_offsets.resize(n, Vec3::ZERO);
            self.joint_vels.resize(n, Vec3::ZERO);
        }
        let mut cur = Some(hit_bone);
        let mut atten = 1.0f32;
        for _ in 0..=propagation_depth {
            let Some(idx) = cur else {
                break;
            };
            if idx >= n {
                break;
            }
            let bone_up = world_mats
                .get(idx)
                .map(|m| m.transform_vector3(Vec3::Y).normalize_or_zero())
                .unwrap_or(Vec3::Y);
            let axis = bone_up.cross(impulse_world);
            let axis = if axis.length_squared() > 1e-6 {
                axis
            } else {
                Vec3::X * impulse_world.length()
            };
            let parent_rot = skeleton.joints[idx]
                .parent
                .and_then(|p| world_mats.get(p))
                .map(|m| m.to_scale_rotation_translation().1.normalize())
                .unwrap_or(Quat::IDENTITY);
            let local_vel = parent_rot.conjugate() * (axis * atten);
            self.joint_vels[idx] += local_vel;
            atten *= 0.55;
            cur = skeleton.joints[idx].parent;
        }
    }

    pub fn step_and_apply(&mut self, dt: f32, poses: &mut [JointPose]) {
        if dt <= 0.0 {
            return;
        }
        let n = poses.len();
        if self.joint_offsets.len() != n {
            self.joint_offsets.resize(n, Vec3::ZERO);
            self.joint_vels.resize(n, Vec3::ZERO);
        }
        let sub_dt = dt.min(0.033);
        for (i, pose) in poses.iter_mut().enumerate().take(n) {
            let acc = -self.stiffness * self.joint_offsets[i] - self.damping * self.joint_vels[i];
            self.joint_vels[i] += acc * sub_dt;
            self.joint_offsets[i] += self.joint_vels[i] * sub_dt;
            let ang = self.joint_offsets[i].length();
            if ang > self.max_angle_rad {
                self.joint_offsets[i] = self.joint_offsets[i] / ang * self.max_angle_rad;
            }
            let cur_ang = self.joint_offsets[i].length();
            if cur_ang > 1e-5 {
                let q = Quat::from_scaled_axis(self.joint_offsets[i]);
                pose.rotation = (q * pose.rotation.normalize()).normalize();
            }
        }
    }

    pub fn max_displacement_rad(&self) -> f32 {
        self.joint_offsets
            .iter()
            .map(|v| v.length())
            .fold(0.0f32, f32::max)
    }
}

/// Verlet strand chain for photoreal strand hair, ponytails, ropes, and foliage stems.
#[derive(Clone, Debug)]
pub struct VerletChain {
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub rest_lengths: Vec<f32>,
    pub damping: f32,
    pub wind_drag: f32,
}

impl VerletChain {
    pub fn new(root: Vec3, segments: usize, seg_len: f32, dir: Vec3) -> Self {
        let count = segments.max(1) + 1;
        let d = if dir.length_squared() > 1e-6 { dir.normalize() } else { Vec3::NEG_Y };
        let l = seg_len.max(1e-3);
        let mut positions = Vec::with_capacity(count);
        for i in 0..count {
            positions.push(root + d * (i as f32 * l));
        }
        Self {
            prev_positions: positions.clone(),
            positions,
            rest_lengths: vec![l; count - 1],
            damping: 0.96,
            wind_drag: 0.45,
        }
    }

    /// Advance strand physics under gravity, turbulent 3D wind, root attachment, and sphere colliders.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        root_pos: Vec3,
        dt: f32,
        gravity: Vec3,
        wind: &WindField3D,
        time_s: f32,
        sphere_colliders: &[(Vec3, f32)],
        constraint_iters: u32,
    ) {
        if self.positions.len() < 2 || dt <= 0.0 {
            return;
        }
        let dt_clamped = dt.min(0.05);
        let dt2 = dt_clamped * dt_clamped;
        self.positions[0] = root_pos;
        self.prev_positions[0] = root_pos;

        for i in 1..self.positions.len() {
            let p = self.positions[i];
            let vel = (p - self.prev_positions[i]) * self.damping;
            let w = wind.sample(p, time_s);
            let acc = gravity + w * self.wind_drag;
            self.prev_positions[i] = p;
            self.positions[i] = p + vel + acc * dt2;
        }

        for _ in 0..constraint_iters.max(1) {
            self.positions[0] = root_pos;
            for i in 0..self.rest_lengths.len() {
                let a = self.positions[i];
                let b = self.positions[i + 1];
                let diff = b - a;
                let dist = diff.length().max(1.0e-6);
                let err = (dist - self.rest_lengths[i]) / dist;
                if i == 0 {
                    self.positions[1] = b - diff * err;
                } else {
                    let corr = diff * (0.5 * err);
                    self.positions[i] += corr;
                    self.positions[i + 1] -= corr;
                }
            }
            for i in 1..self.positions.len() {
                for &(center, radius) in sphere_colliders {
                    let d = self.positions[i] - center;
                    let dist = d.length();
                    if dist < radius {
                        let n = if dist > 1e-6 { d / dist } else { Vec3::Y };
                        self.positions[i] = center + n * radius;
                    }
                }
            }
        }
    }
}

/// 2D Verlet cloth grid for capes, flags, curtains, and foliage sheets driven by 3D wind.
#[derive(Clone, Debug)]
pub struct ClothGrid {
    pub cols: usize,
    pub rows: usize,
    pub spacing: f32,
    pub positions: Vec<Vec3>,
    pub prev_positions: Vec<Vec3>,
    pub pinned: Vec<bool>,
}

impl ClothGrid {
    pub fn new(origin: Vec3, cols: usize, rows: usize, spacing: f32) -> Self {
        let c = cols.max(2);
        let r = rows.max(2);
        let s = spacing.max(0.01);
        let mut positions = Vec::with_capacity(c * r);
        let mut pinned = vec![false; c * r];
        for row in 0..r {
            for col in 0..c {
                positions.push(origin + Vec3::new(col as f32 * s, -(row as f32 * s), 0.0));
                if row == 0 {
                    pinned[row * c + col] = true;
                }
            }
        }
        Self {
            cols: c,
            rows: r,
            spacing: s,
            prev_positions: positions.clone(),
            positions,
            pinned,
        }
    }

    pub fn step(
        &mut self,
        dt: f32,
        gravity: Vec3,
        wind: &WindField3D,
        time_s: f32,
        iters: u32,
    ) {
        if dt <= 0.0 {
            return;
        }
        let dt_c = dt.min(0.033);
        let dt2 = dt_c * dt_c;
        for i in 0..self.positions.len() {
            if self.pinned[i] {
                continue;
            }
            let p = self.positions[i];
            let vel = (p - self.prev_positions[i]) * 0.97;
            let w = wind.sample(p, time_s);
            self.prev_positions[i] = p;
            self.positions[i] = p + vel + (gravity + w * 0.65) * dt2;
        }
        let diag = self.spacing * std::f32::consts::SQRT_2;
        let relax = |pos: &mut [Vec3], pin: &[bool], a: usize, b: usize, rest: f32| {
            let diff = pos[b] - pos[a];
            let d = diff.length().max(1e-6);
            let err = (d - rest) / d;
            match (pin[a], pin[b]) {
                (true, true) => {}
                (true, false) => pos[b] -= diff * err,
                (false, true) => pos[a] += diff * err,
                (false, false) => {
                    let half = diff * (0.5 * err);
                    pos[a] += half;
                    pos[b] -= half;
                }
            }
        };
        for _ in 0..iters.max(1) {
            for r in 0..self.rows {
                for c in 0..self.cols {
                    let i = r * self.cols + c;
                    if c + 1 < self.cols {
                        relax(&mut self.positions, &self.pinned, i, i + 1, self.spacing);
                    }
                    if r + 1 < self.rows {
                        relax(&mut self.positions, &self.pinned, i, i + self.cols, self.spacing);
                    }
                    if c + 1 < self.cols && r + 1 < self.rows {
                        relax(&mut self.positions, &self.pinned, i, i + self.cols + 1, diag);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_bone_ik_reaches_target_and_respects_pole_plane() {
        let root = Vec3::new(0.0, 2.0, 0.0);
        let target = Vec3::new(0.0, 0.4, 0.3);
        let pole = Vec3::new(0.0, 1.2, 2.0);
        let res = solve_two_bone_ik(root, 1.0, 1.0, target, pole);
        assert!(res.reached);
        assert!((res.end_pos - target).length() < 1e-3);
        assert!(((res.mid_pos - root).length() - 1.0).abs() < 1e-3);
        assert!(((res.end_pos - res.mid_pos).length() - 1.0).abs() < 1e-3);
        assert!(res.mid_pos.z > target.z, "knee should bend forward toward pole");
    }

    #[test]
    fn fabrik_converges_and_preserves_bone_lengths() {
        let mut chain = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
        ];
        let target = Vec3::new(1.4, 1.6, 0.8);
        let err = solve_fabrik(&mut chain, target, 16, 1e-4);
        assert!(err < 1e-3, "FABRIK should converge cleanly: err={err}");
        assert_eq!(chain[0], Vec3::ZERO);
        for i in 0..chain.len() - 1 {
            let l = (chain[i + 1] - chain[i]).length();
            assert!((l - 1.0).abs() < 1e-3, "segment {i} length drifted: {l}");
        }
    }

    #[test]
    fn inertializer_smoothly_blends_fast_pose_cut_without_pop() {
        let mut inert = Inertializer::new(1, 0.12);
        let prev = [JointPose {
            translation: Vec3::new(0.0, 1.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }];
        let target = [JointPose {
            translation: Vec3::new(2.0, 1.0, 0.0),
            rotation: Quat::from_rotation_y(1.2),
            scale: Vec3::ONE,
        }];
        inert.trigger_transition(&prev, &prev, &target, 1.0 / 60.0);
        let p0 = inert.apply(&target, 0.0);
        // At t=0 after cut, pose must start right at the previous pose (zero pop!).
        assert!((p0[0].translation - prev[0].translation).length() < 1e-4);
        for _ in 0..60 {
            inert.apply(&target, 1.0 / 60.0);
        }
        assert!(inert.max_position_residual() < 0.02, "should converge cleanly within 1s");
    }

    #[test]
    fn motion_matching_picks_correct_locomotion_clip() {
        let mut db = MotionDatabase::default();
        // Clip 0: Idle
        db.push(MotionFeature {
            clip_id: 0,
            frame_time: 0.0,
            future_pos_xz: [[0.0, 0.0]; 3],
            future_dir_xz: [[0.0, 1.0]; 3],
            left_foot_pos: [-0.15, 0.0, 0.0],
            right_foot_pos: [0.15, 0.0, 0.0],
            hip_velocity: [0.0, 0.0, 0.0],
        });
        // Clip 1: Sprint Forward
        db.push(MotionFeature {
            clip_id: 1,
            frame_time: 0.25,
            future_pos_xz: [[0.0, 1.2], [0.0, 2.4], [0.0, 3.6]],
            future_dir_xz: [[0.0, 1.0]; 3],
            left_foot_pos: [-0.15, 0.15, 0.45],
            right_foot_pos: [0.15, 0.0, -0.40],
            hip_velocity: [0.0, 0.0, 6.0],
        });
        // Clip 2: Sharp Right Turn
        db.push(MotionFeature {
            clip_id: 2,
            frame_time: 0.10,
            future_pos_xz: [[0.4, 0.8], [1.2, 1.2], [2.2, 1.2]],
            future_dir_xz: [[0.5, 0.866], [0.866, 0.5], [1.0, 0.0]],
            left_foot_pos: [-0.1, 0.0, 0.2],
            right_foot_pos: [0.25, 0.05, 0.1],
            hip_velocity: [2.5, 0.0, 2.5],
        });

        let turn_query = MotionFeature {
            clip_id: 0,
            frame_time: 0.0,
            future_pos_xz: [[0.45, 0.75], [1.15, 1.15], [2.1, 1.2]],
            future_dir_xz: [[0.5, 0.866], [0.85, 0.52], [1.0, 0.0]],
            left_foot_pos: [-0.1, 0.0, 0.15],
            right_foot_pos: [0.2, 0.05, 0.1],
            hip_velocity: [2.2, 0.0, 2.3],
        };
        let m = db.search(&turn_query, 1.0, 0.5, None, 0.0).unwrap();
        assert_eq!(m.clip_id, 2, "must select sharp right turn clip");
    }

    #[test]
    fn verlet_hair_strand_and_cloth_respond_to_wind_and_sphere_collider() {
        let wind = WindField3D {
            direction_xz: [1.0, 0.0],
            speed: 14.0,
            gust_strength: 6.0,
            turbulence_freq: 0.2,
        };
        let mut strand = VerletChain::new(Vec3::new(0.0, 2.0, 0.0), 8, 0.12, Vec3::NEG_Y);
        let head = (Vec3::new(0.0, 1.65, 0.0), 0.25);
        for step in 0..40 {
            strand.step(
                Vec3::new(0.0, 2.0, 0.0),
                1.0 / 60.0,
                Vec3::new(0.0, -9.81, 0.0),
                &wind,
                step as f32 / 60.0,
                &[head],
                4,
            );
        }
        assert!(strand.positions.last().unwrap().x > 0.1, "wind should blow hair toward +X");
        for &p in &strand.positions[1..] {
            assert!((p - head.0).length() >= head.1 - 1e-3, "strand must not penetrate head sphere");
            assert!(p.is_finite());
        }

        let mut cloth = ClothGrid::new(Vec3::new(0.0, 3.0, 0.0), 6, 6, 0.25);
        for step in 0..30 {
            cloth.step(1.0 / 60.0, Vec3::new(0.0, -9.81, 0.0), &wind, step as f32 / 60.0, 4);
        }
        let tip = cloth.positions[cloth.rows * cloth.cols - 1];
        assert!(tip.x > 1.3, "cloth should billow downwind: {tip:?}");
        assert!(tip.is_finite());
    }

    #[test]
    fn motion_matcher_builds_from_clips_and_transitions_with_inertializer() {
        use crate::animation::{AnimChannel, ChannelValues, Interpolation, Joint};
        let skel = Skeleton {
            joints: vec![
                Joint {
                    name: "Hips".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 0.9, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LeftFoot".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(-0.12, -0.85, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RightFoot".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.12, -0.85, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 3],
        };
        let idle = AnimationClip {
            name: "Idle".into(),
            duration: 1.0,
            channels: vec![],
            morph_tracks: Vec::new(),
        };
        let run = AnimationClip {
            name: "Run".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 1.0],
                values: ChannelValues::Translation(vec![
                    Vec3::new(0.0, 0.9, 0.0),
                    Vec3::new(0.0, 0.9, 4.0),
                ]),
            }],
            morph_tracks: Vec::new(),
        };
        let mut db = MotionDatabase::default();
        db.build_from_clip(0, &idle, &skel, 0, 1, 2, 0.1);
        db.build_from_clip(1, &run, &skel, 0, 1, 2, 0.1);
        let mut mm = MotionMatcher::new(3, 0.12, db);
        let run_query = MotionFeature {
            clip_id: 0,
            frame_time: 0.0,
            future_pos_xz: [[0.0, 0.8], [0.0, 1.6], [0.0, 2.4]],
            future_dir_xz: [[0.0, 1.0]; 3],
            left_foot_pos: [-0.12, -0.85, 0.0],
            right_foot_pos: [0.12, -0.85, 0.0],
            hip_velocity: [0.0, 0.0, 4.0],
        };
        let poses = mm.step(&run_query, &skel, &[idle, run], 1.0 / 60.0);
        assert_eq!(poses.len(), 3);
        assert_eq!(mm.current_clip, 1);
    }

    #[test]
    fn motion_matcher_looping_clip_wraps_current_time_without_false_retrigger() {
        use crate::animation::{AnimChannel, ChannelValues, Interpolation, Joint};
        let skel = Skeleton {
            joints: vec![
                Joint {
                    name: "Hips".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 0.9, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LeftFoot".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(-0.12, -0.85, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RightFoot".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.12, -0.85, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 3],
        };
        let walk = AnimationClip {
            name: "WalkLoop".into(),
            duration: 0.8,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times: vec![0.0, 0.4, 0.8],
                values: ChannelValues::Translation(vec![
                    Vec3::new(0.0, 0.9, 0.0),
                    Vec3::new(0.0, 0.92, 0.8),
                    Vec3::new(0.0, 0.9, 1.6),
                ]),
            }],
            morph_tracks: Vec::new(),
        };
        let mut db = MotionDatabase::default();
        db.build_from_clip(0, &walk, &skel, 0, 1, 2, 0.05);
        let entry_count = db.entries.len();
        assert!(entry_count > 4);
        let mut mm = MotionMatcher::new(3, 0.12, db);
        let clips = [walk];
        let dt = 1.0 / 60.0;

        let mut prev_switch_timer = mm.time_since_switch;
        for f in 0..90 {
            // Query matches the advancing phase of the 0.8s loop
            let phase = (f as f32 * dt).rem_euclid(0.8);
            let query = *mm
                .db
                .entries
                .iter()
                .min_by(|a, b| {
                    (a.frame_time - phase)
                        .abs()
                        .total_cmp(&(b.frame_time - phase).abs())
                })
                .unwrap();

            let poses = mm.step(&query, &skel, &clips, dt);
            assert_eq!(poses.len(), 3);
            assert_eq!(mm.current_clip, 0);
            assert!(
                mm.current_time >= 0.0 && mm.current_time < 0.8,
                "frame {f}: current_time={} must stay wrapped in [0, 0.8)",
                mm.current_time
            );
            assert!(
                mm.time_since_switch > prev_switch_timer,
                "frame {f}: spurious self-clip re-transition reset time_since_switch"
            );
            prev_switch_timer = mm.time_since_switch;
        }
    }

    #[test]
    fn biped_foot_ik_hand_weapon_ik_and_hit_reaction() {
        use crate::animation::Joint;
        let skel = Skeleton {
            joints: vec![
                Joint {
                    name: "Hips".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 1.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LHip".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(-0.12, -0.05, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LKnee".into(),
                    parent: Some(1),
                    rest_translation: Vec3::new(0.0, -0.45, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LFoot".into(),
                    parent: Some(2),
                    rest_translation: Vec3::new(0.0, -0.45, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RHip".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.12, -0.05, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RKnee".into(),
                    parent: Some(4),
                    rest_translation: Vec3::new(0.0, -0.45, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RFoot".into(),
                    parent: Some(5),
                    rest_translation: Vec3::new(0.0, -0.45, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RShoulder".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.2, 0.4, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RElbow".into(),
                    parent: Some(7),
                    rest_translation: Vec3::new(0.0, -0.3, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "RHand".into(),
                    parent: Some(8),
                    rest_translation: Vec3::new(0.0, -0.28, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LShoulder".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(-0.2, 0.4, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LElbow".into(),
                    parent: Some(10),
                    rest_translation: Vec3::new(0.0, -0.3, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "LHand".into(),
                    parent: Some(11),
                    rest_translation: Vec3::new(0.0, -0.28, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![Mat4::IDENTITY; 13],
        };
        let mut poses = skel.rest_poses();
        let mut wm = skel.compute_world_matrices(&poses);
        let cfg = FootIkRigConfig {
            hips_bone: 0,
            left_leg: [1, 2, 3],
            right_leg: [4, 5, 6],
            foot_height_offset: 0.05,
            max_pelvis_drop: 0.35,
        };
        // Left stair step at y = 0.25, right lower step at y = -0.15
        solve_biped_foot_ik(&skel, &mut poses, &mut wm, &cfg, |p| {
            if p.x < 0.0 {
                Some((0.25, Vec3::Y))
            } else {
                Some((-0.15, Vec3::new(0.1, 1.0, 0.0).normalize()))
            }
        });
        assert!(poses[0].translation.y < 1.0, "pelvis should drop for lower step");
        let lf_y = wm[3].transform_point3(Vec3::ZERO).y;
        let rf_y = wm[6].transform_point3(Vec3::ZERO).y;
        assert!((lf_y - 0.30).abs() < 0.06, "lf_y={lf_y}");
        assert!((rf_y - (-0.10)).abs() < 0.06, "rf_y={rf_y}");

        let target = HandWeaponIkTarget {
            right_shoulder: 7,
            right_elbow: 8,
            right_hand: 9,
            left_shoulder: 10,
            left_elbow: 11,
            left_hand: 12,
            weapon_grip_world: Vec3::new(0.1, 1.15, 0.35),
            offhand_foregrip_world: Vec3::new(0.05, 1.16, 0.45),
            right_pole: Vec3::new(0.4, 1.0, -0.2),
            left_pole: Vec3::new(-0.4, 1.0, -0.2),
            weight: 1.0,
        };
        let (r_arm, l_arm) = solve_hand_weapon_ik(&skel, &mut poses, &mut wm, &target);
        assert!(r_arm.reached && l_arm.reached);
        assert!((wm[9].transform_point3(Vec3::ZERO) - target.weapon_grip_world).length() < 0.05);

        let mut hit = PhysicalHitReaction::new(skel.joints.len());
        hit.apply_impulse(&skel, 7, Vec3::new(0.0, 0.0, -12.0), &wm, 1);
        hit.step_and_apply(0.02, &mut poses);
        assert!(hit.max_displacement_rad() > 0.01);
        for _ in 0..90 {
            hit.step_and_apply(1.0 / 60.0, &mut poses);
        }
        assert!(hit.max_displacement_rad() < 0.02);
    }
}
