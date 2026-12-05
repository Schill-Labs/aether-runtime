//! Mixamo Character & Optical Mocap Retargeting, Classification, and Smart Brain Ingestion.
//!
//! Supports full 52/65-bone Mixamo rigs (`mixamorig:*` / `mixamorig_*` / stripped naming),
//! including all 22 core humanoid body bones and all 30 finger phalanx bones
//! (`LeftHandThumb1..3` .. `RightHandPinky1..3`) so procedural 5-finger grasping wraps
//! real Mixamo finger joints around guns, tools, crates, walls, and ledges.

use crate::anim_editor::AnimNotify;
use crate::animation::{AnimChannel, AnimationClip, ChannelValues, Interpolation, Joint, Skeleton};
use crate::smart_anim::SmartContextState;
use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ============================================================================
// 1. Mixamo Detection & Canonical Role Mapping (22 Body + 30 Finger Bones)
// ============================================================================

/// Strip common Mixamo/Blender/rig prefixes and normalize to lowercase ASCII alphanumeric.
pub fn normalize_mixamo_bone_name(raw: &str) -> String {
    let mut s = raw.trim().to_ascii_lowercase();
    for prefix in [
        "mixamorig:",
        "mixamorig_",
        "mixamorig",
        "armature|",
        "armature_",
        "valvebiped.bip01_",
        "bip01_",
        "def-",
        "jnt_",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
            break;
        }
    }
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Map a normalized bone token to a canonical humanoid body or finger role.
/// Returns `(role_key, is_finger)`.
pub fn canonical_mixamo_role(norm: &str) -> Option<(&'static str, bool)> {
    // 22 core body roles
    let body = match norm {
        "hips" | "pelvis" | "hip" | "root" | "cog" => Some("hips"),
        "spine" | "spine01" | "spine1" | "abdomen" => Some("spine"),
        "spine2" | "spine02" | "chest" | "upperchest" | "spine3" | "spine03" | "torso" => {
            Some("chest")
        }
        "neck" | "neck1" | "neck01" => Some("neck"),
        "head" | "headtop" | "cranium" => Some("head"),

        "leftshoulder" | "claviclel" | "lclavicle" | "shoulderl" => Some("left_shoulder"),
        "leftarm" | "leftupperarm" | "upperarml" | "lupperarm" | "arml" => Some("left_upper_arm"),
        "leftforearm" | "leftlowerarm" | "lowerarml" | "llowerarm" | "forearml" => {
            Some("left_forearm")
        }
        "lefthand" | "handl" | "lhand" | "wristl" => Some("left_hand"),

        "rightshoulder" | "clavicler" | "rclavicle" | "shoulderr" => Some("right_shoulder"),
        "rightarm" | "rightupperarm" | "upperarmr" | "rupperarm" | "armr" => {
            Some("right_upper_arm")
        }
        "rightforearm" | "rightlowerarm" | "lowerarmr" | "rlowerarm" | "forearmr" => {
            Some("right_forearm")
        }
        "righthand" | "handr" | "rhand" | "wristr" => Some("right_hand"),

        "leftupleg" | "leftupperleg" | "leftthigh" | "thighl" | "lthigh" => Some("left_thigh"),
        "leftleg" | "leftlowerleg" | "leftshin" | "calfl" | "lcalf" | "shinl" => Some("left_shin"),
        "leftfoot" | "footl" | "lfoot" | "anklel" => Some("left_foot"),
        "lefttoebase" | "lefttoe" | "balll" | "toel" => Some("left_toe"),

        "rightupleg" | "rightupperleg" | "rightthigh" | "thighr" | "rthigh" => Some("right_thigh"),
        "rightleg" | "rightlowerleg" | "rightshin" | "calfr" | "rcalf" | "shinr" => {
            Some("right_shin")
        }
        "rightfoot" | "footr" | "rfoot" | "ankler" => Some("right_foot"),
        "righttoebase" | "righttoe" | "ballr" | "toer" => Some("right_toe"),
        _ => None,
    };
    if let Some(r) = body {
        return Some((r, false));
    }

    // 30 Mixamo / UE5 / Unity finger phalanx bones (3 phalanges x 5 fingers x 2 hands)
    let finger = match norm {
        "lefthandthumb1" | "thumb01l" | "leftthumbproximal" => Some("l_thumb_1"),
        "lefthandthumb2" | "thumb02l" | "leftthumbintermediate" => Some("l_thumb_2"),
        "lefthandthumb3" | "thumb03l" | "leftthumbdistal" => Some("l_thumb_3"),
        "lefthandindex1" | "index01l" | "leftindexproximal" => Some("l_index_1"),
        "lefthandindex2" | "index02l" | "leftindexintermediate" => Some("l_index_2"),
        "lefthandindex3" | "index03l" | "leftindexdistal" => Some("l_index_3"),
        "lefthandmiddle1" | "middle01l" | "leftmiddleproximal" => Some("l_middle_1"),
        "lefthandmiddle2" | "middle02l" | "leftmiddleintermediate" => Some("l_middle_2"),
        "lefthandmiddle3" | "middle03l" | "leftmiddledistal" => Some("l_middle_3"),
        "lefthandring1" | "ring01l" | "leftringproximal" => Some("l_ring_1"),
        "lefthandring2" | "ring02l" | "leftringintermediate" => Some("l_ring_2"),
        "lefthandring3" | "ring03l" | "leftringdistal" => Some("l_ring_3"),
        "lefthandpinky1" | "pinky01l" | "leftlittleproximal" => Some("l_pinky_1"),
        "lefthandpinky2" | "pinky02l" | "leftlittleintermediate" => Some("l_pinky_2"),
        "lefthandpinky3" | "pinky03l" | "leftlittledistal" => Some("l_pinky_3"),

        "righthandthumb1" | "thumb01r" | "rightthumbproximal" => Some("r_thumb_1"),
        "righthandthumb2" | "thumb02r" | "rightthumbintermediate" => Some("r_thumb_2"),
        "righthandthumb3" | "thumb03r" | "rightthumbdistal" => Some("r_thumb_3"),
        "righthandindex1" | "index01r" | "rightindexproximal" => Some("r_index_1"),
        "righthandindex2" | "index02r" | "rightindexintermediate" => Some("r_index_2"),
        "righthandindex3" | "index03r" | "rightindexdistal" => Some("r_index_3"),
        "righthandmiddle1" | "middle01r" | "rightmiddleproximal" => Some("r_middle_1"),
        "righthandmiddle2" | "middle02r" | "rightmiddleintermediate" => Some("r_middle_2"),
        "righthandmiddle3" | "middle03r" | "rightmiddledistal" => Some("r_middle_3"),
        "righthandring1" | "ring01r" | "rightringproximal" => Some("r_ring_1"),
        "righthandring2" | "ring02r" | "rightringintermediate" => Some("r_ring_2"),
        "righthandring3" | "ring03r" | "rightringdistal" => Some("r_ring_3"),
        "righthandpinky1" | "pinky01r" | "rightlittleproximal" => Some("r_pinky_1"),
        "righthandpinky2" | "pinky02r" | "rightlittleintermediate" => Some("r_pinky_2"),
        "righthandpinky3" | "pinky03r" | "rightlittledistal" => Some("r_pinky_3"),
        _ => None,
    };
    finger.map(|f| (f, true))
}

/// Detect whether `skeleton` uses Mixamo bone naming (`mixamorig` prefix or characteristic
/// `LeftUpLeg` + `LeftToeBase` / `LeftHandThumb1` naming).
pub fn is_mixamo_skeleton(skeleton: &Skeleton) -> bool {
    let mut has_prefix = false;
    let mut has_upleg = false;
    let mut has_toebase = false;
    let mut has_thumb1 = false;
    for j in &skeleton.joints {
        let low = j.name.trim().to_ascii_lowercase();
        if low.contains("mixamorig") {
            has_prefix = true;
        }
        let norm = normalize_mixamo_bone_name(&j.name);
        if norm == "leftupleg" || norm == "rightupleg" {
            has_upleg = true;
        }
        if norm == "lefttoebase" || norm == "righttoebase" {
            has_toebase = true;
        }
        if norm == "lefthandthumb1" || norm == "righthandthumb1" {
            has_thumb1 = true;
        }
    }
    has_prefix || (has_upleg && (has_toebase || has_thumb1))
}

/// Count how many finger phalanx bones (`thumb..pinky` 1..3, L/R) exist on `skeleton`.
pub fn count_finger_bones(skeleton: &Skeleton) -> usize {
    skeleton
        .joints
        .iter()
        .filter(|j| {
            let norm = normalize_mixamo_bone_name(&j.name);
            canonical_mixamo_role(&norm).is_some_and(|(_, is_finger)| is_finger)
        })
        .count()
}

/// Detailed bone mapping from a Mixamo (or generic humanoid) source skeleton onto a target skeleton.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixamoBoneMapping {
    pub source_to_target: HashMap<usize, usize>,
    pub mapped_body_bones: usize,
    pub mapped_finger_bones: usize,
    pub unmapped_bones: Vec<String>,
    pub height_ratio: f32,
}

fn skeleton_hips_height(skeleton: &Skeleton) -> f32 {
    if skeleton.joints.is_empty() {
        return 0.96;
    }
    let wm = skeleton.compute_world_matrices(&skeleton.rest_poses());
    let mut min_y = f32::INFINITY;
    let mut hips_y = None;
    for (i, j) in skeleton.joints.iter().enumerate() {
        let y = wm[i].w_axis.y;
        if y.is_finite() {
            min_y = min_y.min(y);
            let norm = normalize_mixamo_bone_name(&j.name);
            if hips_y.is_none() && matches!(norm.as_str(), "hips" | "pelvis" | "hip") {
                hips_y = Some(y);
            }
        }
    }
    let base = if min_y.is_finite() { min_y } else { 0.0 };
    let hy = hips_y.unwrap_or(wm[0].w_axis.y);
    let h = (hy - base).abs();
    if h.is_finite() && h > 0.05 {
        h
    } else {
        0.96
    }
}

/// Build a canonical bone mapping between `src` (e.g. Mixamo 65-bone rig) and `dst`
/// (Aether 22-bone, MetaHuman 24-bone, UE5, Unity, or another Mixamo rig).
pub fn map_mixamo_skeleton(src: &Skeleton, dst: &Skeleton) -> MixamoBoneMapping {
    let mut dst_by_role: HashMap<&'static str, usize> = HashMap::new();
    let mut dst_by_norm: HashMap<String, usize> = HashMap::new();
    for (idx, j) in dst.joints.iter().enumerate() {
        let norm = normalize_mixamo_bone_name(&j.name);
        dst_by_norm.entry(norm.clone()).or_insert(idx);
        if let Some((role, _)) = canonical_mixamo_role(&norm) {
            dst_by_role.entry(role).or_insert(idx);
        }
    }

    let mut source_to_target = HashMap::new();
    let mut mapped_body_bones = 0usize;
    let mut mapped_finger_bones = 0usize;
    let mut unmapped_bones = Vec::new();
    let mut used_dst: HashMap<usize, bool> = HashMap::new();

    for (src_idx, j) in src.joints.iter().enumerate() {
        let norm = normalize_mixamo_bone_name(&j.name);
        let role_opt = canonical_mixamo_role(&norm);
        let dst_idx_opt = role_opt
            .and_then(|(role, _)| dst_by_role.get(role).copied())
            .or_else(|| dst_by_norm.get(&norm).copied());

        if let Some(dst_idx) = dst_idx_opt {
            if let std::collections::hash_map::Entry::Vacant(e) = used_dst.entry(dst_idx) {
                e.insert(true);
                source_to_target.insert(src_idx, dst_idx);
                if role_opt.is_some_and(|(_, is_finger)| is_finger) {
                    mapped_finger_bones += 1;
                } else {
                    mapped_body_bones += 1;
                }
                continue;
            }
        }
        unmapped_bones.push(j.name.clone());
    }

    let src_h = skeleton_hips_height(src);
    let dst_h = skeleton_hips_height(dst);
    let height_ratio = if src_h > 1e-4 && dst_h > 1e-4 {
        (dst_h / src_h).clamp(0.005, 200.0)
    } else {
        1.0
    };

    MixamoBoneMapping {
        source_to_target,
        mapped_body_bones,
        mapped_finger_bones,
        unmapped_bones,
        height_ratio,
    }
}

// ============================================================================
// 2. Bind-Pose-Aligned Quaternion Retargeting & Root Motion Analysis
// ============================================================================

fn world_bind_rotations(skeleton: &Skeleton) -> Vec<Quat> {
    let wm = skeleton.compute_world_matrices(&skeleton.rest_poses());
    wm.into_iter()
        .map(|m| {
            let (_, r, _) = m.to_scale_rotation_translation();
            if r.is_finite() && r.length_squared() > 1e-8 {
                r.normalize()
            } else {
                Quat::IDENTITY
            }
        })
        .collect()
}

fn sanitize_quat(q: Quat) -> Quat {
    if q.is_finite() && q.length_squared() > 1e-8 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn sanitize_vec3(v: Vec3) -> Vec3 {
    Vec3::new(
        if v.x.is_finite() { v.x } else { 0.0 },
        if v.y.is_finite() { v.y } else { 0.0 },
        if v.z.is_finite() { v.z } else { 0.0 },
    )
}

/// Retarget a Mixamo animation clip from `src_skel` onto `dst_skel` using exact bind-pose
/// basis alignment (`q_dst_local = q_dst_rest * basis_delta`).
///
/// Returns `(retargeted_clip, measured_vel_local_mps, measured_yaw_rate_rad_s)`.
/// When `strip_root_xz` is true, horizontal XZ root drift is stripped in-place while preserving
/// vertical hip bounce and returning the measured velocity for `MotionDatabase` indexing.
pub fn retarget_mixamo_clip(
    src_skel: &Skeleton,
    dst_skel: &Skeleton,
    clip: &AnimationClip,
    strip_root_xz: bool,
) -> (AnimationClip, Vec3, f32) {
    let mapping = map_mixamo_skeleton(src_skel, dst_skel);
    let src_bind_w = world_bind_rotations(src_skel);
    let dst_bind_w = world_bind_rotations(dst_skel);

    let dur = if clip.duration.is_finite() && clip.duration > 1e-4 {
        clip.duration
    } else {
        1.0
    };

    // Identify source hips joint for velocity measurement
    let src_hips_idx = src_skel
        .joints
        .iter()
        .position(|j| {
            let norm = normalize_mixamo_bone_name(&j.name);
            matches!(norm.as_str(), "hips" | "pelvis" | "hip")
        })
        .unwrap_or(0);

    // Measure true horizontal velocity & yaw rate from source clip before stripping XZ
    let (measured_vel, measured_yaw_rate) = if !src_skel.joints.is_empty() && dur > 1e-3 {
        let p0 = clip.sample_clamped(src_skel, 0.0);
        let p1 = clip.sample_clamped(src_skel, dur);
        let wm0 = src_skel.compute_world_matrices(&p0);
        let wm1 = src_skel.compute_world_matrices(&p1);
        if src_hips_idx < wm0.len() && src_hips_idx < wm1.len() {
            let pos0 = sanitize_vec3(wm0[src_hips_idx].w_axis.truncate());
            let pos1 = sanitize_vec3(wm1[src_hips_idx].w_axis.truncate());
            let delta = (pos1 - pos0) * mapping.height_ratio;
            let vel = Vec3::new(delta.x / dur, 0.0, delta.z / dur);

            let (_, r0, _) = wm0[src_hips_idx].to_scale_rotation_translation();
            let (_, r1, _) = wm1[src_hips_idx].to_scale_rotation_translation();
            let f0 = (sanitize_quat(r0) * Vec3::Z).normalize_or_zero();
            let f1 = (sanitize_quat(r1) * Vec3::Z).normalize_or_zero();
            let y0 = f0.x.atan2(f0.z);
            let y1 = f1.x.atan2(f1.z);
            let mut dy = y1 - y0;
            while dy > std::f32::consts::PI {
                dy -= std::f32::consts::TAU;
            }
            while dy < -std::f32::consts::PI {
                dy += std::f32::consts::TAU;
            }
            (sanitize_vec3(vel), if dy.is_finite() { dy / dur } else { 0.0 })
        } else {
            (Vec3::ZERO, 0.0)
        }
    } else {
        (Vec3::ZERO, 0.0)
    };

    let mut out_channels = Vec::with_capacity(clip.channels.len());
    for ch in &clip.channels {
        let Some(&dst_idx) = mapping.source_to_target.get(&ch.joint_index) else {
            continue;
        };
        if ch.joint_index >= src_skel.joints.len() || dst_idx >= dst_skel.joints.len() {
            continue;
        }
        let src_joint = &src_skel.joints[ch.joint_index];
        let dst_joint = &dst_skel.joints[dst_idx];

        match &ch.values {
            ChannelValues::Rotation(src_rots) => {
                let src_rest_l = sanitize_quat(src_joint.rest_rotation);
                let dst_rest_l = sanitize_quat(dst_joint.rest_rotation);
                let src_parent_w = src_joint
                    .parent
                    .and_then(|p| src_bind_w.get(p).copied())
                    .unwrap_or(Quat::IDENTITY);
                let dst_parent_w = dst_joint
                    .parent
                    .and_then(|p| dst_bind_w.get(p).copied())
                    .unwrap_or(Quat::IDENTITY);

                // Basis transfer: world_delta = src_parent_w * (q_src * src_rest_l^-1) * src_parent_w^-1
                // dst_local = (dst_parent_w^-1 * world_delta * dst_parent_w) * dst_rest_l
                let p_align = (dst_parent_w.conjugate() * src_parent_w).normalize();
                let p_align_inv = p_align.conjugate();
                let src_rest_inv = src_rest_l.conjugate();

                let dst_rots: Vec<Quat> = src_rots
                    .iter()
                    .map(|&q_src| {
                        let q_s = sanitize_quat(q_src);
                        let local_delta = (q_s * src_rest_inv).normalize();
                        let dst_delta = (p_align * local_delta * p_align_inv).normalize();
                        sanitize_quat(dst_delta * dst_rest_l)
                    })
                    .collect();

                out_channels.push(AnimChannel {
                    joint_index: dst_idx,
                    interpolation: ch.interpolation,
                    times: ch.times.clone(),
                    values: ChannelValues::Rotation(dst_rots),
                });
            }
            ChannelValues::Translation(src_trans) => {
                // Only transfer root/hips translation to avoid distorting limb bone lengths on target rig.
                let is_hips = ch.joint_index == src_hips_idx || dst_joint.parent.is_none();
                if !is_hips || src_trans.is_empty() {
                    continue;
                }
                let src_t0 = sanitize_vec3(src_trans[0]);
                let src_rest_t = sanitize_vec3(src_joint.rest_translation);
                let dst_rest_t = sanitize_vec3(dst_joint.rest_translation);
                let dst_trans: Vec<Vec3> = src_trans
                    .iter()
                    .map(|&t| {
                        let ts = sanitize_vec3(t);
                        let rel = (ts - src_rest_t) * mapping.height_ratio;
                        if strip_root_xz {
                            let rel0 = (src_t0 - src_rest_t) * mapping.height_ratio;
                            Vec3::new(
                                dst_rest_t.x + (rel.x - rel0.x) * 0.15,
                                dst_rest_t.y + rel.y,
                                dst_rest_t.z,
                            )
                        } else {
                            dst_rest_t + rel
                        }
                    })
                    .collect();

                out_channels.push(AnimChannel {
                    joint_index: dst_idx,
                    interpolation: ch.interpolation,
                    times: ch.times.clone(),
                    values: ChannelValues::Translation(dst_trans),
                });
            }
            ChannelValues::Scale(_) => {
                // Skip non-uniform source rig scales so target proportions stay intact.
            }
        }
    }

    (
        AnimationClip {
            name: clip.name.clone(),
            duration: dur,
            channels: out_channels,
            morph_tracks: clip.morph_tracks.clone(),
        },
        measured_vel,
        measured_yaw_rate,
    )
}

// ============================================================================
// 3. Automatic Mixamo Clip Classifier & Footstep Notify Detector
// ============================================================================

/// Classification metadata inferred from a Mixamo clip's filename/name & root velocity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClassifiedMixamoClip {
    pub clip_name: String,
    pub allowed_states: Vec<SmartContextState>,
    pub nominal_vel_local: [f32; 3],
    pub nominal_yaw_rate: f32,
    pub looping: bool,
}

/// Automatically classify a Mixamo animation clip name (e.g. `"Rifle Run"`, `"Walking"`,
/// `"Strafe Left"`, `"Rifle Aiming Idle"`, `"Climbing"`, `"Hit Reaction"`) and measured velocity
/// into Smart Motion Brain state buckets.
pub fn classify_mixamo_clip(
    clip_name: &str,
    measured_vel: Vec3,
    measured_yaw_rate: f32,
    _duration: f32,
) -> ClassifiedMixamoClip {
    let low = clip_name.trim().to_ascii_lowercase();
    let measured_vel = sanitize_vec3(measured_vel);
    let measured_yaw_rate = if measured_yaw_rate.is_finite() {
        measured_yaw_rate
    } else {
        0.0
    };
    let meas_speed = Vec3::new(measured_vel.x, 0.0, measured_vel.z).length();

    let (states, default_vel, default_yaw, looping) = if low.contains("strafe") && low.contains("left")
    {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(-2.0, 0.0, 0.0),
            0.0,
            true,
        )
    } else if low.contains("strafe") && low.contains("right") {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(2.0, 0.0, 0.0),
            0.0,
            true,
        )
    } else if low.contains("turn") && low.contains("left") {
        (
            vec![SmartContextState::TurnInPlace],
            Vec3::ZERO,
            2.2,
            false,
        )
    } else if low.contains("turn") && low.contains("right") {
        (
            vec![SmartContextState::TurnInPlace],
            Vec3::ZERO,
            -2.2,
            false,
        )
    } else if low.contains("sprint") || low.contains("fast run") {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, 7.2),
            0.0,
            true,
        )
    } else if low.contains("run") && (low.contains("back") || low.contains("bwd")) {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, -4.2),
            0.0,
            true,
        )
    } else if low.contains("run") {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, 5.2),
            0.0,
            true,
        )
    } else if low.contains("jog") {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, 3.6),
            0.0,
            true,
        )
    } else if low.contains("crouch") && (low.contains("walk") || low.contains("move")) {
        (
            vec![SmartContextState::Crouching, SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, 1.35),
            0.0,
            true,
        )
    } else if low.contains("crouch") {
        (
            vec![SmartContextState::Crouching],
            Vec3::ZERO,
            0.0,
            true,
        )
    } else if low.contains("walk") && (low.contains("back") || low.contains("bwd")) {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, -1.4),
            0.0,
            true,
        )
    } else if low.contains("walk") {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(0.0, 0.0, 1.7),
            0.0,
            true,
        )
    } else if low.contains("fire")
        || low.contains("firing")
        || low.contains("shoot")
        || low.contains("recoil")
        || low.contains("reload")
    {
        (
            vec![SmartContextState::CombatAction],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("aim") {
        (
            vec![SmartContextState::CombatAction, SmartContextState::Idle],
            Vec3::ZERO,
            0.0,
            true,
        )
    } else if low.contains("mantle") || low.contains("climb") {
        (
            vec![SmartContextState::Mantling],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("vault") {
        (
            vec![SmartContextState::Vaulting],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("land") {
        (
            vec![SmartContextState::Landing],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("cover") || low.contains("peek") {
        (
            vec![SmartContextState::CoverBrace, SmartContextState::CoverPeek],
            Vec3::ZERO,
            0.0,
            true,
        )
    } else if low.contains("jump") || low.contains("fall") {
        let is_air_loop = low.contains("air") || low.contains("loop") || low.contains("fall");
        (
            vec![SmartContextState::Airborne],
            Vec3::ZERO,
            0.0,
            is_air_loop,
        )
    } else if low.contains("hit") || low.contains("stagger") || low.contains("react") {
        (
            vec![SmartContextState::Staggering],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("get up")
        || low.contains("getting up")
        || low.contains("getup")
        || low.contains("stand up")
    {
        (
            vec![SmartContextState::GettingUp],
            Vec3::ZERO,
            0.0,
            false,
        )
    } else if low.contains("idle") || low.contains("stand") || low.contains("breath") {
        (
            vec![SmartContextState::Idle, SmartContextState::Locomotion],
            Vec3::ZERO,
            0.0,
            true,
        )
    } else if meas_speed > 0.4 {
        (
            vec![SmartContextState::Locomotion],
            Vec3::new(measured_vel.x, 0.0, measured_vel.z),
            measured_yaw_rate,
            true,
        )
    } else {
        (
            vec![SmartContextState::Idle, SmartContextState::Locomotion],
            Vec3::ZERO,
            0.0,
            true,
        )
    };

    let final_vel = if meas_speed > 0.35 && states.contains(&SmartContextState::Locomotion) {
        Vec3::new(measured_vel.x, 0.0, measured_vel.z)
    } else {
        default_vel
    };
    let final_yaw = if measured_yaw_rate.abs() > 0.35 {
        measured_yaw_rate
    } else {
        default_yaw
    };

    ClassifiedMixamoClip {
        clip_name: clip_name.to_string(),
        allowed_states: states,
        nominal_vel_local: sanitize_vec3(final_vel).to_array(),
        nominal_yaw_rate: if final_yaw.is_finite() { final_yaw } else { 0.0 },
        looping,
    }
}

/// Detect footstep `AnimNotify` timings from local-minimum Y valleys of the left & right feet.
pub fn detect_footstep_notifies(
    skeleton: &Skeleton,
    clip: &AnimationClip,
    left_foot: usize,
    right_foot: usize,
    start_id: u32,
) -> Vec<AnimNotify> {
    let dur = clip.duration.max(0.05);
    let samples = 24usize;
    let mut ly = Vec::with_capacity(samples);
    let mut ry = Vec::with_capacity(samples);
    for i in 0..samples {
        let t = (i as f32 / samples as f32) * dur;
        let poses = clip.sample_clamped(skeleton, t);
        let wm = skeleton.compute_world_matrices(&poses);
        ly.push(wm.get(left_foot).map_or(0.0, |m| m.w_axis.y));
        ry.push(wm.get(right_foot).map_or(0.0, |m| m.w_axis.y));
    }

    let mut notifies = Vec::new();
    let mut nid = start_id;
    for (vals, tag) in [(&ly, "mixamo_left"), (&ry, "mixamo_right")] {
        let min_v = vals.iter().copied().fold(f32::INFINITY, f32::min);
        let max_v = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        if max_v - min_v < 0.015 {
            continue;
        }
        let thresh = min_v + (max_v - min_v) * 0.25;
        for i in 0..samples {
            let prev = vals[(i + samples - 1) % samples];
            let cur = vals[i];
            let next = vals[(i + 1) % samples];
            if cur <= prev && cur <= next && cur <= thresh {
                let t = (i as f32 / samples as f32) * dur;
                notifies.push(AnimNotify {
                    id: nid,
                    time: t,
                    event: "footstep".to_string(),
                    payload: tag.to_string(),
                });
                nid += 1;
            }
        }
    }
    notifies
}

/// Summary returned whenever Mixamo clips or characters are ingested into `SmartAnimController`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixamoIngestReport {
    pub source_rig: String,
    pub mapped_body_bones: usize,
    pub mapped_finger_bones: usize,
    pub ingested_clips: Vec<String>,
    pub replaced_procedural: usize,
    pub total_catalog_clips: usize,
}

// ============================================================================
// 4. Synthetic Baked Coliseum Rig Loader (`assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json`)
// ============================================================================

fn default_baked_fps() -> f32 {
    30.0
}

/// Single joint entry inside a synthetic baked JSON rig.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyntheticBakedJoint {
    pub name: String,
    pub parent: Option<usize>,
    pub rest_translation: [f32; 3],
    pub rest_rotation: [f32; 4],
    pub rest_scale: [f32; 3],
    pub inverse_bind_matrix: [[f32; 4]; 4],
}

/// Skeleton table inside a synthetic baked JSON rig.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyntheticBakedSkeleton {
    pub joints: Vec<SyntheticBakedJoint>,
}

/// Skinned triangle mesh inside a synthetic baked JSON rig.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyntheticBakedMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<[f32; 4]>,
}

/// Keyframed animation clip inside a synthetic baked JSON rig.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyntheticBakedClip {
    pub name: String,
    pub duration: f32,
    #[serde(default = "default_baked_fps")]
    pub fps: f32,
    #[serde(default)]
    pub looping: bool,
    #[serde(default)]
    pub nominal_vel_local: [f32; 3],
    #[serde(default)]
    pub nominal_yaw_rate: f32,
    #[serde(default)]
    pub times: Vec<f32>,
    #[serde(default)]
    pub joint_translations: Vec<(usize, Vec<[f32; 3]>)>,
    #[serde(default)]
    pub joint_rotations: Vec<(usize, Vec<[f32; 4]>)>,
}

/// Complete synthetic baked rig (skeleton + skinned mesh + clips).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SyntheticBakedRig {
    #[serde(default)]
    pub name: String,
    pub skeleton: SyntheticBakedSkeleton,
    pub mesh: SyntheticBakedMesh,
    #[serde(default)]
    pub clips: Vec<SyntheticBakedClip>,
}

/// Locate `assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json` at runtime via
/// `AETHER_ASSET_ROOT`, executable ancestor directories, or relative working-directory paths.
pub fn find_synthetic_coliseum_rig_json() -> Option<PathBuf> {
    const REL_SUBPATH: &str = "synthetic_coliseum_rig/synthetic_coliseum_rig.json";

    if let Some(asset_root) = std::env::var_os("AETHER_ASSET_ROOT") {
        let candidate = PathBuf::from(asset_root).join(REL_SUBPATH);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        for ancestor in exe_dir.ancestors().take(5) {
            let candidate = ancestor.join("assets").join(REL_SUBPATH);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let cwd_candidates = [
        PathBuf::from("assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json"),
        PathBuf::from("../assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json"),
        PathBuf::from("../../assets/synthetic_coliseum_rig/synthetic_coliseum_rig.json"),
    ];
    cwd_candidates.into_iter().find(|p| p.is_file())
}

/// Load and deserialize a synthetic baked rig JSON file from disk.
pub fn load_synthetic_baked_rig(path: &Path) -> Result<SyntheticBakedRig, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read synthetic baked rig '{}': {e}", path.display()))?;
    serde_json::from_str::<SyntheticBakedRig>(&raw)
        .map_err(|e| format!("failed to parse synthetic baked rig '{}': {e}", path.display()))
}

impl SyntheticBakedRig {
    /// Convert the baked skeleton into a sanitized runtime [`Skeleton`].
    pub fn to_skeleton(&self) -> Skeleton {
        let n = self.skeleton.joints.len();
        let mut joints = Vec::with_capacity(n);
        let mut raw_ibms = Vec::with_capacity(n);

        for (idx, j) in self.skeleton.joints.iter().enumerate() {
            let parent = j.parent.filter(|&p| p < n && p != idx);
            let rest_translation = sanitize_vec3(Vec3::from_array(j.rest_translation));
            let rest_rotation = sanitize_quat(Quat::from_xyzw(
                j.rest_rotation[0],
                j.rest_rotation[1],
                j.rest_rotation[2],
                j.rest_rotation[3],
            ));
            let rest_scale = Vec3::new(
                if j.rest_scale[0].is_finite() {
                    j.rest_scale[0].clamp(0.01, 100.0)
                } else {
                    1.0
                },
                if j.rest_scale[1].is_finite() {
                    j.rest_scale[1].clamp(0.01, 100.0)
                } else {
                    1.0
                },
                if j.rest_scale[2].is_finite() {
                    j.rest_scale[2].clamp(0.01, 100.0)
                } else {
                    1.0
                },
            );
            joints.push(Joint {
                name: j.name.clone(),
                parent,
                rest_translation,
                rest_rotation,
                rest_scale,
            });
            raw_ibms.push(Mat4::from_cols_array_2d(&j.inverse_bind_matrix));
        }

        let temp = Skeleton {
            joints,
            inverse_bind_matrices: vec![Mat4::IDENTITY; n],
        };
        let rest_world = temp.compute_world_matrices(&temp.rest_poses());
        let inverse_bind_matrices: Vec<Mat4> = raw_ibms
            .into_iter()
            .enumerate()
            .map(|(i, m)| {
                if m.is_finite() && m.determinant().abs() > 1.0e-12 {
                    m
                } else {
                    let wm = rest_world.get(i).copied().unwrap_or(Mat4::IDENTITY);
                    if wm.is_finite() && wm.determinant().abs() > 1.0e-12 {
                        wm.inverse()
                    } else {
                        Mat4::IDENTITY
                    }
                }
            })
            .collect();

        Skeleton {
            joints: temp.joints,
            inverse_bind_matrices,
        }
    }

    /// Convert all baked animation clips into sanitized runtime `(name, clip, nominal_vel_local, nominal_yaw_rate, looping)` tuples.
    pub fn to_clips(&self) -> Vec<(String, AnimationClip, Vec3, f32, bool)> {
        let joint_count = self.skeleton.joints.len();
        let mut out = Vec::with_capacity(self.clips.len());

        for c in &self.clips {
            let duration = if c.duration.is_finite() && c.duration > 1.0e-4 {
                c.duration
            } else {
                1.0
            };

            let mut base_times = Vec::with_capacity(c.times.len());
            let mut last_t = 0.0f32;
            for &t in &c.times {
                let st = if t.is_finite() { t.max(last_t) } else { last_t };
                base_times.push(st);
                last_t = st;
            }

            let make_times = |count: usize| -> Vec<f32> {
                if base_times.len() >= count && count > 0 {
                    base_times[..count].to_vec()
                } else if count <= 1 {
                    vec![0.0; count]
                } else {
                    (0..count)
                        .map(|i| (i as f32 / (count - 1) as f32) * duration)
                        .collect()
                }
            };

            let mut channels = Vec::with_capacity(
                c.joint_translations.len() + c.joint_rotations.len(),
            );

            for (joint_index, vals) in &c.joint_translations {
                if *joint_index >= joint_count || vals.is_empty() {
                    continue;
                }
                let times = make_times(vals.len());
                let t_vals: Vec<Vec3> = vals
                    .iter()
                    .take(times.len())
                    .map(|v| sanitize_vec3(Vec3::from_array(*v)))
                    .collect();
                channels.push(AnimChannel {
                    joint_index: *joint_index,
                    interpolation: Interpolation::Linear,
                    times,
                    values: ChannelValues::Translation(t_vals),
                });
            }

            for (joint_index, vals) in &c.joint_rotations {
                if *joint_index >= joint_count || vals.is_empty() {
                    continue;
                }
                let times = make_times(vals.len());
                let r_vals: Vec<Quat> = vals
                    .iter()
                    .take(times.len())
                    .map(|q| sanitize_quat(Quat::from_xyzw(q[0], q[1], q[2], q[3])))
                    .collect();
                channels.push(AnimChannel {
                    joint_index: *joint_index,
                    interpolation: Interpolation::Linear,
                    times,
                    values: ChannelValues::Rotation(r_vals),
                });
            }

            let nom_vel = sanitize_vec3(Vec3::from_array(c.nominal_vel_local));
            let nom_yaw = if c.nominal_yaw_rate.is_finite() {
                c.nominal_yaw_rate
            } else {
                0.0
            };

            out.push((
                c.name.clone(),
                AnimationClip {
                    name: c.name.clone(),
                    duration,
                    channels,
                    morph_tracks: Vec::new(),
                },
                nom_vel,
                nom_yaw,
                c.looping,
            ));
        }

        out
    }
}

// ============================================================================
// 5. Unit Tests
// ============================================================================

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::anim_editor::AnimEditorState;
    use crate::animation::{Interpolation, Joint, Skeleton};
    use crate::grasp_affordance::{
        apply_hand_grasp_to_skeleton, solve_hand_grasp, GraspStyle, GraspSurface, HandSide,
    };
    use glam::Mat4;

    /// Build a realistic 52-bone Mixamo skeleton (`mixamorig:*`, 22 body + 30 fingers).
    pub(crate) fn build_test_mixamo_52_skeleton() -> Skeleton {
        let mut specs: Vec<(&str, Option<usize>, [f32; 3])> = vec![
            ("mixamorig:Hips", None, [0.0, 0.98, 0.0]),               // 0
            ("mixamorig:Spine", Some(0), [0.0, 0.12, 0.0]),           // 1
            ("mixamorig:Spine1", Some(1), [0.0, 0.13, 0.0]),          // 2
            ("mixamorig:Spine2", Some(2), [0.0, 0.14, 0.0]),          // 3
            ("mixamorig:Neck", Some(3), [0.0, 0.15, 0.0]),            // 4
            ("mixamorig:Head", Some(4), [0.0, 0.12, 0.0]),            // 5
            ("mixamorig:LeftShoulder", Some(3), [-0.08, 0.11, 0.0]),  // 6
            ("mixamorig:LeftArm", Some(6), [-0.12, -0.02, 0.0]),      // 7
            ("mixamorig:LeftForeArm", Some(7), [-0.02, -0.28, 0.02]), // 8
            ("mixamorig:LeftHand", Some(8), [0.0, -0.26, 0.03]),      // 9
            ("mixamorig:RightShoulder", Some(3), [0.08, 0.11, 0.0]),  // 10
            ("mixamorig:RightArm", Some(10), [0.12, -0.02, 0.0]),     // 11
            ("mixamorig:RightForeArm", Some(11), [0.02, -0.28, 0.02]),// 12
            ("mixamorig:RightHand", Some(12), [0.0, -0.26, 0.03]),    // 13
            ("mixamorig:LeftUpLeg", Some(0), [-0.11, -0.04, 0.0]),    // 14
            ("mixamorig:LeftLeg", Some(14), [0.0, -0.45, 0.0]),       // 15
            ("mixamorig:LeftFoot", Some(15), [0.0, -0.45, 0.0]),      // 16
            ("mixamorig:LeftToeBase", Some(16), [0.0, -0.04, 0.14]),  // 17
            ("mixamorig:RightUpLeg", Some(0), [0.11, -0.04, 0.0]),    // 18
            ("mixamorig:RightLeg", Some(18), [0.0, -0.45, 0.0]),      // 19
            ("mixamorig:RightFoot", Some(19), [0.0, -0.45, 0.0]),     // 20
            ("mixamorig:RightToeBase", Some(20), [0.0, -0.04, 0.14]), // 21
        ];

        // Add all 30 Mixamo finger bones (15 Left + 15 Right)
        let fingers = ["Thumb", "Index", "Middle", "Ring", "Pinky"];
        let mut names_owned: Vec<String> = specs.iter().map(|s| s.0.to_string()).collect();
        let mut parents: Vec<Option<usize>> = specs.iter().map(|s| s.1).collect();
        let mut trans: Vec<[f32; 3]> = specs.iter().map(|s| s.2).collect();

        for (side_name, hand_idx, x_sign) in [("Left", 9usize, -1.0_f32), ("Right", 13usize, 1.0_f32)] {
            for (fi, fname) in fingers.iter().enumerate() {
                let mut parent = hand_idx;
                for ph in 1..=3 {
                    let jname = format!("mixamorig:{side_name}Hand{fname}{ph}");
                    let idx = names_owned.len();
                    names_owned.push(jname);
                    parents.push(Some(parent));
                    let offset = if ph == 1 {
                        [x_sign * (0.015 + fi as f32 * 0.008), -0.04, 0.02]
                    } else {
                        [0.0, -0.025, 0.005]
                    };
                    trans.push(offset);
                    parent = idx;
                }
            }
        }
        let _ = &mut specs;

        let joints: Vec<Joint> = names_owned
            .into_iter()
            .zip(parents)
            .zip(trans)
            .map(|((name, parent), t)| Joint {
                name,
                parent,
                rest_translation: Vec3::from_array(t),
                rest_rotation: Quat::IDENTITY,
                rest_scale: Vec3::ONE,
            })
            .collect();
        let n = joints.len();
        let temp = Skeleton {
            joints,
            inverse_bind_matrices: vec![Mat4::IDENTITY; n],
        };
        let rest_w = temp.compute_world_matrices(&temp.rest_poses());
        let ibms = rest_w.into_iter().map(|m| m.inverse()).collect();
        Skeleton {
            joints: temp.joints,
            inverse_bind_matrices: ibms,
        }
    }

    #[test]
    fn mixamo_52_bone_detection_and_full_mapping_with_30_fingers() {
        let mixamo = build_test_mixamo_52_skeleton();
        assert!(is_mixamo_skeleton(&mixamo));
        assert_eq!(count_finger_bones(&mixamo), 30);

        let self_map = map_mixamo_skeleton(&mixamo, &mixamo);
        assert!(self_map.mapped_body_bones >= 20);
        assert_eq!(self_map.mapped_finger_bones, 30);

        let mut editor = AnimEditorState::new();
        let _ = editor.load_preset("biped_shooter");
        let to_aether = map_mixamo_skeleton(&mixamo, &editor.skeleton);
        assert!(
            to_aether.mapped_body_bones >= 20,
            "expected >=20 mapped body bones onto Aether 22-bone rig, got {}",
            to_aether.mapped_body_bones
        );
    }

    #[test]
    fn mixamo_retarget_preserves_motion_strips_xz_and_stays_finite() {
        let mixamo = build_test_mixamo_52_skeleton();
        let mut editor = AnimEditorState::new();
        let _ = editor.load_preset("biped_shooter");

        let src_clip = AnimationClip {
            name: "Rifle Run".to_string(),
            duration: 0.8,
            channels: vec![
                AnimChannel {
                    joint_index: 0, // Hips moving +4.0m in +Z over 0.8s (= 5.0 m/s)
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 0.4, 0.8],
                    values: ChannelValues::Translation(vec![
                        Vec3::new(0.0, 0.98, 0.0),
                        Vec3::new(0.0, 1.03, 2.0),
                        Vec3::new(0.0, 0.98, 4.0),
                    ]),
                },
                AnimChannel {
                    joint_index: 14, // LeftUpLeg
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 0.4, 0.8],
                    values: ChannelValues::Rotation(vec![
                        Quat::from_rotation_x(-0.4),
                        Quat::from_rotation_x(0.4),
                        Quat::from_rotation_x(-0.4),
                    ]),
                },
            ],
            morph_tracks: Vec::new(),
        };

        let (retargeted, vel, _yaw) =
            retarget_mixamo_clip(&mixamo, &editor.skeleton, &src_clip, true);
        assert!(vel.z > 4.0, "expected measured forward velocity ~5 m/s, got {:?}", vel);
        assert!(!retargeted.channels.is_empty());

        let poses = retargeted.sample_clamped(&editor.skeleton, 0.8);
        assert!(poses[0].translation.z.abs() < 0.05, "root Z drift should be stripped");
        for p in &poses {
            assert!(p.translation.is_finite());
            assert!(p.rotation.is_finite());
        }
    }

    #[test]
    fn mixamo_classifier_maps_standard_mocap_filenames() {
        let cases = [
            ("Rifle Aiming Idle", SmartContextState::CombatAction),
            ("Walking", SmartContextState::Locomotion),
            ("Rifle Run", SmartContextState::Locomotion),
            ("Sprinting Forward", SmartContextState::Locomotion),
            ("Left Strafe", SmartContextState::Locomotion),
            ("Crouch Walk", SmartContextState::Crouching),
            ("Right Turn", SmartContextState::TurnInPlace),
            ("Firing Rifle", SmartContextState::CombatAction),
            ("Climbing Up Wall", SmartContextState::Mantling),
            ("Jumping", SmartContextState::Airborne),
            ("Hit Reaction", SmartContextState::Staggering),
            ("Getting Up", SmartContextState::GettingUp),
        ];
        for (name, expected) in cases {
            let cls = classify_mixamo_clip(name, Vec3::ZERO, 0.0, 1.0);
            assert!(
                cls.allowed_states.contains(&expected),
                "clip '{name}' expected state {:?}, got {:?}",
                expected,
                cls.allowed_states
            );
        }
    }

    #[test]
    fn procedural_5_finger_grasp_drives_all_30_mixamo_finger_bones() {
        let mixamo = build_test_mixamo_52_skeleton();
        let mut poses = mixamo.rest_poses();
        let cyl = GraspSurface::Cylinder {
            center: Vec3::new(0.0, -0.028, 0.030),
            axis: Vec3::X,
            radius: 0.018,
            half_len: 0.08,
        };
        let lg = solve_hand_grasp(
            HandSide::Left,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::RifleForendCClamp,
            &cyl,
            1.0,
            0.0,
        );
        let rg = solve_hand_grasp(
            HandSide::Right,
            Vec3::ZERO,
            Quat::IDENTITY,
            GraspStyle::PistolTrigger,
            &cyl,
            1.0,
            1.0,
        );
        apply_hand_grasp_to_skeleton(&mixamo, &mut poses, &lg);
        apply_hand_grasp_to_skeleton(&mixamo, &mut poses, &rg);

        let mut rotated_fingers = 0usize;
        for (i, j) in mixamo.joints.iter().enumerate() {
            let norm = normalize_mixamo_bone_name(&j.name);
            if canonical_mixamo_role(&norm).is_some_and(|(_, is_f)| is_f) {
                let ang = poses[i].rotation.angle_between(Quat::IDENTITY);
                if ang > 0.02 {
                    rotated_fingers += 1;
                }
            }
        }
        assert!(
            rotated_fingers >= 24,
            "expected >=24/30 Mixamo finger bones actively wrapped, got {rotated_fingers}"
        );
    }

    #[test]
    fn coliseum_clip_classifier_maps_exact_coliseum_clip_names() {
        let sl = classify_mixamo_clip("Strafe_Left", Vec3::ZERO, 0.0, 0.8);
        assert_eq!(sl.allowed_states, vec![SmartContextState::Locomotion]);
        assert!(sl.nominal_vel_local[0] < -1.0);
        assert!(sl.looping);

        let sr = classify_mixamo_clip("Strafe_Right", Vec3::ZERO, 0.0, 0.8);
        assert_eq!(sr.allowed_states, vec![SmartContextState::Locomotion]);
        assert!(sr.nominal_vel_local[0] > 1.0);
        assert!(sr.looping);

        let tl = classify_mixamo_clip("Turn_Left_90", Vec3::ZERO, 0.0, 0.7);
        assert_eq!(tl.allowed_states, vec![SmartContextState::TurnInPlace]);
        assert!(tl.nominal_yaw_rate > 1.0);
        assert!(!tl.looping);

        let tr = classify_mixamo_clip("Turn_Right_90", Vec3::ZERO, 0.0, 0.7);
        assert_eq!(tr.allowed_states, vec![SmartContextState::TurnInPlace]);
        assert!(tr.nominal_yaw_rate < -1.0);
        assert!(!tr.looping);

        let ja = classify_mixamo_clip("Jump_Air", Vec3::ZERO, 0.0, 0.6);
        assert_eq!(ja.allowed_states, vec![SmartContextState::Airborne]);
        assert!(ja.looping);

        let lr = classify_mixamo_clip("Land_Recover", Vec3::ZERO, 0.0, 0.5);
        assert_eq!(lr.allowed_states, vec![SmartContextState::Landing]);
        assert!(!lr.looping);

        let aim = classify_mixamo_clip("Rifle_Aim_Idle", Vec3::ZERO, 0.0, 1.8);
        assert!(aim.allowed_states.contains(&SmartContextState::CombatAction));
        assert!(aim.looping);

        let hit = classify_mixamo_clip("Hit_Reaction", Vec3::ZERO, 0.0, 0.6);
        assert_eq!(hit.allowed_states, vec![SmartContextState::Staggering]);
        assert!(!hit.looping);
    }

    #[test]
    fn synthetic_baked_rig_deserializes_and_sanitizes_skeleton_and_clips() {
        let rig = SyntheticBakedRig {
            name: "synthetic_coliseum_rig".to_string(),
            skeleton: SyntheticBakedSkeleton {
                joints: vec![
                    SyntheticBakedJoint {
                        name: "mixamorig:Hips".to_string(),
                        parent: None,
                        rest_translation: [0.0, 0.96, 0.0],
                        rest_rotation: [0.0, 0.0, 0.0, 1.0],
                        rest_scale: [1.0, 1.0, 1.0],
                        inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -0.96, 0.0))
                            .to_cols_array_2d(),
                    },
                    SyntheticBakedJoint {
                        name: "mixamorig:Spine".to_string(),
                        parent: Some(0),
                        rest_translation: [0.0, 0.12, 0.0],
                        rest_rotation: [0.0, 0.0, 0.0, 0.0], // degenerate quat -> sanitized to identity
                        rest_scale: [f32::NAN, 1.0, 1.0],
                        inverse_bind_matrix: [[0.0; 4]; 4], // singular -> recomputed from rest pose
                    },
                ],
            },
            mesh: SyntheticBakedMesh {
                positions: vec![[0.0, 0.0, 0.0], [0.2, 0.0, 0.0], [0.0, 0.2, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
                indices: vec![0, 1, 2],
                joints: vec![[0, 0, 0, 0]; 3],
                weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
            },
            clips: vec![SyntheticBakedClip {
                name: "Idle".to_string(),
                duration: 1.0,
                fps: 30.0,
                looping: true,
                nominal_vel_local: [0.0, 0.0, 0.0],
                nominal_yaw_rate: 0.0,
                times: vec![0.0, 0.5, 1.0],
                joint_translations: vec![(0, vec![[0.0, 0.96, 0.0], [0.0, 0.98, 0.0], [0.0, 0.96, 0.0]])],
                joint_rotations: vec![(1, vec![[0.0, 0.0, 0.0, 1.0], [0.0, 0.1, 0.0, 0.995], [0.0, 0.0, 0.0, 1.0]])],
            }],
        };

        let skel = rig.to_skeleton();
        assert_eq!(skel.joints.len(), 2);
        assert!(skel.joints[1].rest_rotation.is_finite());
        assert!(skel.joints[1].rest_scale.is_finite());
        assert!(skel.inverse_bind_matrices[1].is_finite());

        let clips = rig.to_clips();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0].0, "Idle");
        assert!(clips[0].4);
        let poses = clips[0].1.sample_clamped(&skel, 0.5);
        for p in &poses {
            assert!(p.translation.is_finite());
            assert!(p.rotation.is_finite());
        }
    }
}
