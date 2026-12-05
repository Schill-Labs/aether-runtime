//! Retargeting between skeletons of different proportions (`anim.ik_rig_retargeter`).
//!
//! Bones are matched through the canonical humanoid roles in [`crate::mixamo`] (so Mixamo, UE
//! style, Unity humanoid and glTF-authored names all meet in the middle). Rotations are
//! transferred in world space relative to each rig's bind pose, the root translation is scaled
//! by the leg-length ratio, and an IK pass puts the feet where the scaled source feet are, so a
//! foot that touches the ground in the source touches the ground on the target even though the
//! legs are a different length.

use crate::anim_clip::{skeleton_order, Pose};
use crate::animation::{AnimChannel, AnimationClip, ChannelValues, Interpolation, JointPose, Skeleton};
use crate::control_rig::{solve_two_bone_chain, RigTopology};
use crate::mixamo::{canonical_mixamo_role, normalize_mixamo_bone_name};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub struct RetargetSettings {
    /// Re-solve the legs so the feet follow the scaled source feet (ground contact preserved).
    pub preserve_contacts: bool,
    /// Override the automatic leg-length ratio used for root translation and foot targets.
    pub scale_override: Option<f32>,
}

impl Default for RetargetSettings {
    fn default() -> Self {
        Self { preserve_contacts: true, scale_override: None }
    }
}

fn role_of(name: &str) -> Option<String> {
    let norm = normalize_mixamo_bone_name(name);
    canonical_mixamo_role(&norm).map(|(r, _)| r.to_string()).or(if norm.is_empty() { None } else { Some(format!("name:{norm}")) })
}

fn rot_of(m: &Mat4) -> Quat {
    let (_, r, _) = m.to_scale_rotation_translation();
    if r.is_finite() {
        r.normalize()
    } else {
        Quat::IDENTITY
    }
}

#[derive(Clone, Debug)]
struct LegMap {
    src_foot: usize,
    dst: [usize; 3],
}

#[derive(Clone, Debug)]
pub struct Retargeter {
    src: Skeleton,
    dst: Skeleton,
    dst_to_src: Vec<Option<usize>>,
    src_bind_rot: Vec<Quat>,
    dst_bind_rot: Vec<Quat>,
    src_rest_pos: Vec<Vec3>,
    dst_rest_pos: Vec<Vec3>,
    dst_rest: Vec<JointPose>,
    dst_order: Vec<usize>,
    dst_parent_rest_world: Vec<Mat4>,
    topo: RigTopology,
    hips: (usize, usize),
    legs: Vec<LegMap>,
    scale: f32,
    pub settings: RetargetSettings,
}

impl Retargeter {
    pub fn new(src: &Skeleton, dst: &Skeleton, settings: RetargetSettings) -> Result<Self, String> {
        let mut src_by_role: HashMap<String, usize> = HashMap::new();
        for (i, j) in src.joints.iter().enumerate() {
            if let Some(r) = role_of(&j.name) {
                src_by_role.entry(r).or_insert(i);
            }
        }
        let mut dst_to_src = vec![None; dst.joints.len()];
        let mut used = vec![false; src.joints.len()];
        for (k, j) in dst.joints.iter().enumerate() {
            if let Some(&s) = role_of(&j.name).and_then(|r| src_by_role.get(&r)) {
                if !used[s] {
                    used[s] = true;
                    dst_to_src[k] = Some(s);
                }
            }
        }
        let find = |skel: &Skeleton, role: &str| skel.joints.iter().position(|j| canonical_mixamo_role(&normalize_mixamo_bone_name(&j.name)).is_some_and(|(r, _)| r == role));
        let (Some(sh), Some(dh)) = (find(src, "hips"), find(dst, "hips")) else {
            return Err("retargeting needs a hips bone on both skeletons".into());
        };
        if dst_to_src[dh] != Some(sh) {
            return Err("hips bones could not be paired".into());
        }
        let src_rest = src.rest_poses();
        let dst_rest = dst.rest_poses();
        let sw = src.compute_world_matrices(&src_rest);
        let dw = dst.compute_world_matrices(&dst_rest);
        let src_rest_pos: Vec<Vec3> = sw.iter().map(|m| m.w_axis.truncate()).collect();
        let dst_rest_pos: Vec<Vec3> = dw.iter().map(|m| m.w_axis.truncate()).collect();
        let mut legs = Vec::new();
        for side in ["left", "right"] {
            let roles = [format!("{side}_thigh"), format!("{side}_shin"), format!("{side}_foot")];
            let ids: Vec<Option<usize>> = roles.iter().map(|r| find(dst, r)).collect();
            if let [Some(a), Some(b), Some(c)] = ids[..] {
                if let Some(sf) = dst_to_src[c] {
                    legs.push(LegMap { src_foot: sf, dst: [a, b, c] });
                }
            }
        }
        // leg-length ratio from hips-to-foot height; fall back to 1
        let scale = settings.scale_override.unwrap_or_else(|| {
            if let Some(l) = legs.first() {
                let sd = (src_rest_pos[sh].y - src_rest_pos[l.src_foot].y).abs();
                let dd = (dst_rest_pos[dh].y - dst_rest_pos[l.dst[2]].y).abs();
                if sd > 1.0e-4 && dd > 1.0e-4 {
                    return dd / sd;
                }
            }
            1.0
        });
        let (_, order) = skeleton_order(dst);
        let parent_rest_world = dst.joints.iter().map(|j| j.parent.map_or(Mat4::IDENTITY, |p| dw[p])).collect();
        Ok(Self {
            src: src.clone(),
            dst: dst.clone(),
            dst_to_src,
            src_bind_rot: sw.iter().map(rot_of).collect(),
            dst_bind_rot: dw.iter().map(rot_of).collect(),
            src_rest_pos,
            dst_rest_pos,
            dst_rest,
            dst_order: order,
            dst_parent_rest_world: parent_rest_world,
            topo: RigTopology::new(dst),
            hips: (sh, dh),
            legs,
            scale,
            settings,
        })
    }

    pub fn mapped_joints(&self) -> usize {
        self.dst_to_src.iter().flatten().count()
    }
    pub fn leg_scale(&self) -> f32 {
        self.scale
    }
    pub fn source_joint_for(&self, dst_joint: usize) -> Option<usize> {
        self.dst_to_src.get(dst_joint).copied().flatten()
    }
    pub fn target_skeleton(&self) -> &Skeleton {
        &self.dst
    }

    /// Retarget one local-space source pose onto the target skeleton.
    pub fn retarget_pose(&self, src_pose: &[JointPose]) -> Vec<JointPose> {
        let sw = self.src.compute_world_matrices(src_pose);
        let mut out = self.dst_rest.clone();
        let mut world_rot = vec![Quat::IDENTITY; out.len()];
        for &k in &self.dst_order {
            let parent_w = self.dst.joints[k].parent.map_or(Quat::IDENTITY, |p| world_rot[p]);
            let local = match self.dst_to_src[k] {
                Some(s) => {
                    let delta = rot_of(&sw[s]) * self.src_bind_rot[s].inverse();
                    (parent_w.inverse() * (delta * self.dst_bind_rot[k])).normalize()
                }
                None => self.dst_rest[k].rotation,
            };
            out[k].rotation = local;
            world_rot[k] = (parent_w * local).normalize();
        }
        // root translation: world displacement from rest, scaled by the leg ratio
        let (sh, dh) = self.hips;
        let disp = sw[sh].w_axis.truncate() - self.src_rest_pos[sh];
        let want = self.dst_rest_pos[dh] + disp * self.scale;
        out[dh].translation = self.dst_parent_rest_world[dh].inverse().transform_point3(want);

        if self.settings.preserve_contacts && !self.legs.is_empty() {
            let mut pose = Pose::new(out.len(), 0);
            pose.set_rest(&out);
            for leg in &self.legs {
                let pf = sw[leg.src_foot].w_axis.truncate();
                let target = self.dst_rest_pos[leg.dst[2]] + (pf - self.src_rest_pos[leg.src_foot]) * self.scale;
                if self.topo.world_pos(&pose, leg.dst[2]).distance(target) < 1.0e-3 {
                    continue;
                }
                let root = self.topo.world_pos(&pose, leg.dst[0]);
                solve_two_bone_chain(&self.topo, &mut pose, leg.dst, target, Some(root + Vec3::Z), 1.0, &[None, None, None]);
            }
            for (k, o) in out.iter_mut().enumerate() {
                *o = pose.joint(k);
            }
        }
        out
    }

    /// Retarget a whole clip, resampling it at `fps` (rotation channels for every mapped joint
    /// plus root translation).
    pub fn retarget_clip(&self, clip: &AnimationClip, fps: f32) -> AnimationClip {
        let fps = fps.max(1.0);
        let n = ((clip.duration * fps).ceil() as usize + 1).max(2);
        let end = (clip.duration - 1.0e-5).max(0.0);
        let times: Vec<f32> = (0..n).map(|i| (i as f32 / fps).min(clip.duration)).collect();
        let mut rot: Vec<Vec<Quat>> = vec![Vec::with_capacity(n); self.dst.joints.len()];
        let mut hips_t = Vec::with_capacity(n);
        for i in 0..n {
            let t = (i as f32 / fps).min(end);
            let out = self.retarget_pose(&clip.sample(&self.src, t));
            for (k, p) in out.iter().enumerate() {
                let mut q = p.rotation;
                if let Some(prev) = rot[k].last() {
                    if prev.dot(q) < 0.0 {
                        q = -q;
                    }
                }
                rot[k].push(q);
            }
            hips_t.push(out[self.hips.1].translation);
        }
        let mut channels = Vec::new();
        for (k, r) in rot.into_iter().enumerate() {
            if self.dst_to_src[k].is_some() || self.legs.iter().any(|l| l.dst.contains(&k)) {
                channels.push(AnimChannel { joint_index: k, interpolation: Interpolation::Linear, times: times.clone(), values: ChannelValues::Rotation(r) });
            }
        }
        channels.push(AnimChannel { joint_index: self.hips.1, interpolation: Interpolation::Linear, times, values: ChannelValues::Translation(hips_t) });
        AnimationClip { name: clip.name.clone(), duration: clip.duration, channels }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim_gltf::{load_gltf_character, ProceduralGlb};

    fn skeleton_with(leg: f32, arm: f32, prefix: &str) -> Skeleton {
        skeleton_shin(leg, 1.0, arm, prefix)
    }

    /// `shin` stretches only the lower legs, so the thigh/shin ratio differs from the source.
    fn skeleton_shin(leg: f32, shin: f32, arm: f32, prefix: &str) -> Skeleton {
        let mut g = ProceduralGlb::humanoid(1.0);
        for i in [5usize, 6, 7, 8, 9, 10] {
            g.joint_rest_t[i][1] *= leg;
        }
        g.joint_rest_t[7][1] *= shin;
        g.joint_rest_t[10][1] *= shin;
        g.joint_rest_t[0][1] = 0.05 - g.joint_rest_t[5][1] - g.joint_rest_t[6][1] - g.joint_rest_t[7][1];
        for i in [11usize, 12, 13, 14, 15, 16] {
            g.joint_rest_t[i][0] *= arm;
        }
        for n in &mut g.joint_names {
            *n = format!("{prefix}{n}");
        }
        load_gltf_character(&g.to_glb(), &|_| None).unwrap().skeleton
    }

    fn foot_y(skel: &Skeleton, pose: &[JointPose], idx: usize) -> f32 {
        skel.compute_world_matrices(pose)[idx].w_axis.y
    }

    /// A crouch with both feet planted at their rest positions (solved with leg IK on the source).
    fn crouch(src: &Skeleton) -> Vec<JointPose> {
        let topo = RigTopology::new(src);
        let mut pose = Pose::new(src.joints.len(), 0);
        pose.set_rest(&src.rest_poses());
        let feet = [topo.world_pos(&pose, 7), topo.world_pos(&pose, 10)];
        pose.t[0].y -= 0.3;
        solve_two_bone_chain(&topo, &mut pose, [5, 6, 7], feet[0], Some(feet[0] + Vec3::new(0.0, 0.5, 1.0)), 1.0, &[None, None, None]);
        solve_two_bone_chain(&topo, &mut pose, [8, 9, 10], feet[1], Some(feet[1] + Vec3::new(0.0, 0.5, 1.0)), 1.0, &[None, None, None]);
        (0..src.joints.len()).map(|i| pose.joint(i)).collect()
    }

    #[test]
    fn maps_through_canonical_roles_across_naming_schemes() {
        let src = skeleton_with(1.0, 1.0, "mixamorig:");
        let dst = skeleton_with(1.4, 0.8, "");
        let r = Retargeter::new(&src, &dst, RetargetSettings::default()).unwrap();
        assert_eq!(r.mapped_joints(), 17);
        assert!((r.leg_scale() - 1.4).abs() < 0.02, "leg ratio {}", r.leg_scale());
    }

    #[test]
    fn rest_pose_retargets_to_rest_pose() {
        let src = skeleton_with(1.0, 1.0, "");
        let dst = skeleton_with(1.4, 0.8, "");
        let r = Retargeter::new(&src, &dst, RetargetSettings::default()).unwrap();
        let out = r.retarget_pose(&src.rest_poses());
        let rest = dst.rest_poses();
        let wa = dst.compute_world_matrices(&out);
        let wb = dst.compute_world_matrices(&rest);
        for j in 0..wa.len() {
            assert!(wa[j].w_axis.truncate().distance(wb[j].w_axis.truncate()) < 1.0e-3, "joint {j}");
        }
    }

    #[test]
    fn world_rotations_transfer_for_a_raised_arm() {
        let src = skeleton_with(1.0, 1.0, "");
        let dst = skeleton_with(1.4, 0.8, "");
        let r = Retargeter::new(&src, &dst, RetargetSettings::default()).unwrap();
        let mut pose = src.rest_poses();
        pose[11].rotation = Quat::from_rotation_z(0.9);
        let out = r.retarget_pose(&pose);
        let sw = src.compute_world_matrices(&pose);
        let dw = dst.compute_world_matrices(&out);
        // the forearm direction in the world frame matches the source arm direction
        let sdir = (sw[12].w_axis - sw[11].w_axis).truncate().normalize();
        let ddir = (dw[12].w_axis - dw[11].w_axis).truncate().normalize();
        assert!(sdir.dot(ddir) > 0.999, "{sdir:?} {ddir:?}");
        // and the target keeps its own (shorter) arm length
        assert!(((dw[12].w_axis - dw[11].w_axis).truncate().length() - 0.28 * 0.8).abs() < 1.0e-3);
    }

    #[test]
    fn planted_feet_stay_planted_on_longer_legs_and_drift_without_contact_preservation() {
        let src = skeleton_with(1.0, 1.0, "");
        let dst = skeleton_shin(1.0, 1.9, 1.0, "");
        let pose = crouch(&src);
        let src_ground = foot_y(&src, &src.rest_poses(), 7);
        assert!((foot_y(&src, &pose, 7) - src_ground).abs() < 2.0e-3, "source feet are planted");
        let dst_ground = foot_y(&dst, &dst.rest_poses(), 7);

        let with = Retargeter::new(&src, &dst, RetargetSettings::default()).unwrap();
        let out = with.retarget_pose(&pose);
        let mut e_with = 0.0f32;
        for foot in [7usize, 10] {
            let e = (foot_y(&dst, &out, foot) - dst_ground).abs();
            assert!(e < 3.0e-3, "foot {foot} off the ground by {e}");
            e_with = e_with.max(e);
        }
        let without = Retargeter::new(&src, &dst, RetargetSettings { preserve_contacts: false, ..Default::default() }).unwrap();
        let out2 = without.retarget_pose(&pose);
        let e2 = (foot_y(&dst, &out2, 7) - dst_ground).abs();
        assert!(e2 > 5.0e-3 && e2 > 3.0 * e_with, "control: plain rotation transfer must lose the contact ({e2} vs {e_with})");
    }

    #[test]
    fn clips_retarget_and_scale_root_translation() {
        let src = skeleton_with(1.0, 1.0, "");
        let dst = skeleton_with(1.5, 1.0, "");
        let r = Retargeter::new(&src, &dst, RetargetSettings::default()).unwrap();
        let times = vec![0.0, 1.0];
        let clip = AnimationClip {
            name: "move".into(),
            duration: 1.0,
            channels: vec![AnimChannel {
                joint_index: 0,
                interpolation: Interpolation::Linear,
                times,
                values: ChannelValues::Translation(vec![Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.0, 1.0, 2.0)]),
            }],
        };
        let out = r.retarget_clip(&clip, 30.0);
        let end = out.sample(&dst, 0.999);
        assert!((end[0].translation.z - 2.0 * r.leg_scale() * 0.999).abs() < 0.05, "root travel scaled by the leg ratio: {}", end[0].translation.z);
    }

    #[test]
    fn missing_hips_is_an_error() {
        let src = skeleton_with(1.0, 1.0, "");
        let mut dst = skeleton_with(1.0, 1.0, "");
        for j in &mut dst.joints {
            if j.name == "Hips" {
                j.name = "Zzz".into();
            }
        }
        assert!(Retargeter::new(&src, &dst, RetargetSettings::default()).is_err());
    }
}
