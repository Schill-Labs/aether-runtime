//! Deterministic procedural humanoid skeleton and animation clip generators for testing,
//! verification, and cross-convention retargeting benchmarks (zero external assets).
//!
//! Can synthesize complete anatomically valid humanoids across all major naming conventions
//! (`Canonical`, `Mixamo`, `UnrealMannequin` UE4/UE5, `UnityHumanoid`, `BlenderRigify`, `Vrm`,
//! `MayaHik`, `AetherMetaHuman`, or completely obfuscated `Bone_000..`), arbitrary body
//! proportions, T-pose or A-pose rest silhouettes, custom non-identity local bone rolls,
//! twist bones, 30 finger bones, and arbitrary [`AxisConvention`]s (Y-up/Z-up, LH/RH).

use crate::aliases::RigSourceConvention;
use crate::clip::{JointTrack, RigClip, ScalarCurve};
use crate::humanoid::{HumanoidBone, HumanoidMapping};
use crate::math::{sanitize_quat, AxisConvention, Transform};
use crate::skeleton::{Joint, RigSkeleton};
use glam::{Quat, Vec3};
use std::collections::BTreeMap;
use std::f32::consts::TAU;

/// Naming style used by [`build_synthetic_humanoid`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyntheticNaming {
    Convention(RigSourceConvention),
    /// UE5 Manny/Quinn 5-bone spine (`spine_01..05`) + twist bones + helper `ik_foot_root`.
    UnrealUe5Mannequin,
    /// Completely obfuscated names (`Bone_000`, `Bone_001`, ...) to test hierarchy+proportion inference.
    Obfuscated,
}

/// Anthropometric body proportion parameters (in metres, canonical space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SyntheticProportions {
    pub height_m: f32,
    pub leg_ratio: f32,
    pub arm_ratio: f32,
    pub shoulder_half_width_m: f32,
    pub hip_half_width_m: f32,
    /// Arm angle below horizontal in rest pose (`0.0` = T-pose, `45.0` = UE5 A-pose).
    pub arm_down_deg: f32,
    /// Optional knee bend angle in rest pose (degrees).
    pub knee_bend_deg: f32,
    /// Optional constant local roll applied to limb bones (degrees) to verify roll-invariant retargeting.
    pub limb_local_roll_deg: f32,
}

impl Default for SyntheticProportions {
    fn default() -> Self {
        Self::standard_adult()
    }
}

impl SyntheticProportions {
    /// Average 1.80 m adult in T-pose.
    pub fn standard_adult() -> Self {
        Self {
            height_m: 1.80,
            leg_ratio: 1.0,
            arm_ratio: 1.0,
            shoulder_half_width_m: 0.20,
            hip_half_width_m: 0.11,
            arm_down_deg: 0.0,
            knee_bend_deg: 0.0,
            limb_local_roll_deg: 0.0,
        }
    }

    /// Tall 2.16 m heroic proportion character in 45° A-pose (like UE5 Manny).
    pub fn tall_a_pose_hero() -> Self {
        Self {
            height_m: 2.16,
            leg_ratio: 1.12,
            arm_ratio: 1.08,
            shoulder_half_width_m: 0.26,
            hip_half_width_m: 0.13,
            arm_down_deg: 45.0,
            knee_bend_deg: 0.0,
            limb_local_roll_deg: 25.0,
        }
    }

    /// Short 1.32 m stylized character in 30° A-pose with distinct local bone rolls.
    pub fn short_stylized() -> Self {
        Self {
            height_m: 1.32,
            leg_ratio: 0.88,
            arm_ratio: 0.94,
            shoulder_half_width_m: 0.16,
            hip_half_width_m: 0.09,
            arm_down_deg: 30.0,
            knee_bend_deg: 0.0,
            limb_local_roll_deg: -35.0,
        }
    }
}

/// Configuration for [`build_synthetic_humanoid`].
#[derive(Clone, Debug)]
pub struct SyntheticRigConfig {
    pub name: String,
    pub naming: SyntheticNaming,
    pub axis: AxisConvention,
    pub proportions: SyntheticProportions,
    pub include_root: bool,
    pub include_twist_bones: bool,
    pub include_fingers: bool,
    pub include_face: bool,
    /// When true, emits child joints before some parent joints (testing glTF unordered skins).
    pub reverse_joint_order: bool,
}

impl Default for SyntheticRigConfig {
    fn default() -> Self {
        Self {
            name: "SyntheticHumanoid".to_string(),
            naming: SyntheticNaming::Convention(RigSourceConvention::Canonical),
            axis: AxisConvention::RightHandedYUpPosZ,
            proportions: SyntheticProportions::standard_adult(),
            include_root: true,
            include_twist_bones: false,
            include_fingers: false,
            include_face: false,
            reverse_joint_order: false,
        }
    }
}

/// Generated synthetic rig along with its ground-truth canonical mapping.
#[derive(Clone, Debug)]
pub struct SyntheticRig {
    pub skeleton: RigSkeleton,
    pub ground_truth: HumanoidMapping,
}

/// Generate a deterministic, anatomically valid synthetic humanoid skeleton.
pub fn build_synthetic_humanoid(cfg: &SyntheticRigConfig) -> SyntheticRig {
    let p = cfg.proportions;
    let s = p.height_m / 1.80;
    let leg = p.leg_ratio * s;
    let arm = p.arm_ratio * s;
    let sh = p.shoulder_half_width_m;
    let hip_x = p.hip_half_width_m;

    let arm_rad = p.arm_down_deg.to_radians();
    let arm_dir_l = Vec3::new(arm_rad.cos(), -arm_rad.sin(), 0.0).normalize();
    let arm_dir_r = Vec3::new(-arm_rad.cos(), -arm_rad.sin(), 0.0).normalize();

    let knee_rad = p.knee_bend_deg.to_radians();
    let thigh_dir = Vec3::new(0.0, -(knee_rad * 0.5).cos(), (knee_rad * 0.5).sin()).normalize();
    let shin_dir = Vec3::new(0.0, -(knee_rad * 0.5).cos(), -(knee_rad * 0.5).sin()).normalize();

    // Build canonical world positions and desired canonical world rotations first, then convert
    // into target `cfg.axis` native local transforms! This guarantees exact geometry across
    // EVERY AxisConvention and arbitrary local bone roll.
    struct NodeSpec {
        name: String,
        parent: Option<usize>,
        world_pos_canon: Vec3,
        world_rot_canon: Quat,
    }

    let mut nodes: Vec<NodeSpec> = Vec::new();
    let mut bone_to_node: BTreeMap<HumanoidBone, usize> = BTreeMap::new();

    let roll_rad = p.limb_local_roll_deg.to_radians();

    let mut add = |bone: Option<HumanoidBone>,
                   custom_name: Option<String>,
                   parent: Option<usize>,
                   pos: Vec3,
                   rot: Quat|
     -> usize {
        let idx = nodes.len();
        let name = custom_name.unwrap_or_else(|| {
            bone.map_or_else(
                || format!("Extra_{idx:03}"),
                |b| bone_name_for_style(b, cfg.naming, idx),
            )
        });
        if let Some(b) = bone {
            bone_to_node.insert(b, idx);
        }
        nodes.push(NodeSpec {
            name,
            parent,
            world_pos_canon: pos,
            world_rot_canon: sanitize_quat(rot),
        });
        idx
    };

    // Standing heights in canonical space (ground at Y = 0.0).
    let ankle_h = 0.08 * leg;
    let shin_len = 0.42 * leg;
    let thigh_len = 0.44 * leg;
    let hip_y = ankle_h + (shin_len * shin_dir.y.abs()) + (thigh_len * thigh_dir.y.abs());

    let root_idx = if cfg.include_root {
        Some(add(
            Some(HumanoidBone::Root),
            None,
            None,
            Vec3::ZERO,
            Quat::IDENTITY,
        ))
    } else {
        None
    };

    let hips_idx = add(
        Some(HumanoidBone::Hips),
        None,
        root_idx,
        Vec3::new(0.0, hip_y, 0.0),
        Quat::IDENTITY,
    );

    // Spine chain (UE5 5-bone vs standard 3-bone)
    let upper_chest_idx = if cfg.naming == SyntheticNaming::UnrealUe5Mannequin {
        let s1 = add(
            Some(HumanoidBone::Spine),
            Some("spine_01".into()),
            Some(hips_idx),
            Vec3::new(0.0, hip_y + 0.11 * s, 0.0),
            Quat::IDENTITY,
        );
        let s2 = add(
            None,
            Some("spine_02".into()),
            Some(s1),
            Vec3::new(0.0, hip_y + 0.21 * s, 0.0),
            Quat::IDENTITY,
        );
        let s3 = add(
            Some(HumanoidBone::Chest),
            Some("spine_03".into()),
            Some(s2),
            Vec3::new(0.0, hip_y + 0.31 * s, 0.0),
            Quat::IDENTITY,
        );
        let s4 = add(
            None,
            Some("spine_04".into()),
            Some(s3),
            Vec3::new(0.0, hip_y + 0.41 * s, 0.0),
            Quat::IDENTITY,
        );
        add(
            Some(HumanoidBone::UpperChest),
            Some("spine_05".into()),
            Some(s4),
            Vec3::new(0.0, hip_y + 0.50 * s, 0.0),
            Quat::IDENTITY,
        )
    } else {
        let s1 = add(
            Some(HumanoidBone::Spine),
            None,
            Some(hips_idx),
            Vec3::new(0.0, hip_y + 0.15 * s, 0.0),
            Quat::IDENTITY,
        );
        let s2 = add(
            Some(HumanoidBone::Chest),
            None,
            Some(s1),
            Vec3::new(0.0, hip_y + 0.32 * s, 0.0),
            Quat::IDENTITY,
        );
        add(
            Some(HumanoidBone::UpperChest),
            None,
            Some(s2),
            Vec3::new(0.0, hip_y + 0.48 * s, 0.0),
            Quat::IDENTITY,
        )
    };

    let shoulder_y = hip_y + 0.52 * s;
    let neck_idx = add(
        Some(HumanoidBone::Neck),
        None,
        Some(upper_chest_idx),
        Vec3::new(0.0, hip_y + 0.60 * s, 0.0),
        Quat::IDENTITY,
    );
    let head_idx = add(
        Some(HumanoidBone::Head),
        None,
        Some(neck_idx),
        Vec3::new(0.0, hip_y + 0.72 * s, 0.0),
        Quat::IDENTITY,
    );

    if cfg.include_face {
        add(
            Some(HumanoidBone::Jaw),
            None,
            Some(head_idx),
            Vec3::new(0.0, hip_y + 0.68 * s, 0.07 * s),
            Quat::IDENTITY,
        );
        add(
            Some(HumanoidBone::LeftEye),
            None,
            Some(head_idx),
            Vec3::new(0.032 * s, hip_y + 0.75 * s, 0.08 * s),
            Quat::IDENTITY,
        );
        add(
            Some(HumanoidBone::RightEye),
            None,
            Some(head_idx),
            Vec3::new(-0.032 * s, hip_y + 0.75 * s, 0.08 * s),
            Quat::IDENTITY,
        );
    }

    // Arms (Left = +X, Right = -X in canonical RH Y-up +Z-forward)
    let uarm_len = 0.29 * arm;
    let farm_len = 0.26 * arm;
    for (is_left, sign, dir) in [(true, 1.0f32, arm_dir_l), (false, -1.0f32, arm_dir_r)] {
        let (clav_b, ua_b, uat_b, la_b, lat_b, hand_b) = if is_left {
            (
                HumanoidBone::LeftShoulder,
                HumanoidBone::LeftUpperArm,
                HumanoidBone::LeftUpperArmTwist,
                HumanoidBone::LeftLowerArm,
                HumanoidBone::LeftLowerArmTwist,
                HumanoidBone::LeftHand,
            )
        } else {
            (
                HumanoidBone::RightShoulder,
                HumanoidBone::RightUpperArm,
                HumanoidBone::RightUpperArmTwist,
                HumanoidBone::RightLowerArm,
                HumanoidBone::RightLowerArmTwist,
                HumanoidBone::RightHand,
            )
        };

        let clav_pos = Vec3::new(sign * sh * 0.45, shoulder_y + 0.02 * s, 0.0);
        let ua_pos = Vec3::new(sign * sh, shoulder_y, 0.0);
        let la_pos = ua_pos + dir * uarm_len;
        let hand_pos = la_pos + dir * farm_len;

        // Apply optional local roll around limb axis to test roll-invariant retargeting.
        let arm_rot = Quat::from_axis_angle(dir, roll_rad * sign);

        let clav = add(
            Some(clav_b),
            None,
            Some(upper_chest_idx),
            clav_pos,
            Quat::IDENTITY,
        );
        let ua = add(Some(ua_b), None, Some(clav), ua_pos, arm_rot);
        if cfg.include_twist_bones {
            add(
                Some(uat_b),
                None,
                Some(ua),
                ua_pos + dir * (uarm_len * 0.5),
                arm_rot,
            );
        }
        let la = add(Some(la_b), None, Some(ua), la_pos, arm_rot);
        if cfg.include_twist_bones {
            add(
                Some(lat_b),
                None,
                Some(la),
                la_pos + dir * (farm_len * 0.5),
                arm_rot,
            );
        }
        let hand = add(Some(hand_b), None, Some(la), hand_pos, arm_rot);

        if cfg.include_fingers {
            let finger_sets = if is_left {
                [
                    (
                        0.040 * s,
                        [
                            HumanoidBone::LeftThumbProximal,
                            HumanoidBone::LeftThumbIntermediate,
                            HumanoidBone::LeftThumbDistal,
                        ],
                    ),
                    (
                        0.020 * s,
                        [
                            HumanoidBone::LeftIndexProximal,
                            HumanoidBone::LeftIndexIntermediate,
                            HumanoidBone::LeftIndexDistal,
                        ],
                    ),
                    (
                        0.005 * s,
                        [
                            HumanoidBone::LeftMiddleProximal,
                            HumanoidBone::LeftMiddleIntermediate,
                            HumanoidBone::LeftMiddleDistal,
                        ],
                    ),
                    (
                        -0.012 * s,
                        [
                            HumanoidBone::LeftRingProximal,
                            HumanoidBone::LeftRingIntermediate,
                            HumanoidBone::LeftRingDistal,
                        ],
                    ),
                    (
                        -0.028 * s,
                        [
                            HumanoidBone::LeftLittleProximal,
                            HumanoidBone::LeftLittleIntermediate,
                            HumanoidBone::LeftLittleDistal,
                        ],
                    ),
                ]
            } else {
                [
                    (
                        0.040 * s,
                        [
                            HumanoidBone::RightThumbProximal,
                            HumanoidBone::RightThumbIntermediate,
                            HumanoidBone::RightThumbDistal,
                        ],
                    ),
                    (
                        0.020 * s,
                        [
                            HumanoidBone::RightIndexProximal,
                            HumanoidBone::RightIndexIntermediate,
                            HumanoidBone::RightIndexDistal,
                        ],
                    ),
                    (
                        0.005 * s,
                        [
                            HumanoidBone::RightMiddleProximal,
                            HumanoidBone::RightMiddleIntermediate,
                            HumanoidBone::RightMiddleDistal,
                        ],
                    ),
                    (
                        -0.012 * s,
                        [
                            HumanoidBone::RightRingProximal,
                            HumanoidBone::RightRingIntermediate,
                            HumanoidBone::RightRingDistal,
                        ],
                    ),
                    (
                        -0.028 * s,
                        [
                            HumanoidBone::RightLittleProximal,
                            HumanoidBone::RightLittleIntermediate,
                            HumanoidBone::RightLittleDistal,
                        ],
                    ),
                ]
            };

            for (z_off, bones) in finger_sets {
                let p0 = hand_pos + dir * (0.06 * s) + Vec3::new(0.0, 0.0, z_off);
                let p1 = p0 + dir * (0.032 * s);
                let p2 = p1 + dir * (0.024 * s);
                let f0 = add(Some(bones[0]), None, Some(hand), p0, arm_rot);
                let f1 = add(Some(bones[1]), None, Some(f0), p1, arm_rot);
                add(Some(bones[2]), None, Some(f1), p2, arm_rot);
            }
        }
    }

    // Legs (Left = +X, Right = -X)
    for (is_left, sign) in [(true, 1.0f32), (false, -1.0f32)] {
        let (ul_b, ult_b, ll_b, llt_b, foot_b, toe_b) = if is_left {
            (
                HumanoidBone::LeftUpperLeg,
                HumanoidBone::LeftUpperLegTwist,
                HumanoidBone::LeftLowerLeg,
                HumanoidBone::LeftLowerLegTwist,
                HumanoidBone::LeftFoot,
                HumanoidBone::LeftToes,
            )
        } else {
            (
                HumanoidBone::RightUpperLeg,
                HumanoidBone::RightUpperLegTwist,
                HumanoidBone::RightLowerLeg,
                HumanoidBone::RightLowerLegTwist,
                HumanoidBone::RightFoot,
                HumanoidBone::RightToes,
            )
        };

        let ul_pos = Vec3::new(sign * hip_x, hip_y - 0.02 * leg, 0.0);
        let ll_pos = ul_pos + thigh_dir * thigh_len;
        let foot_pos = ll_pos + shin_dir * shin_len;
        let toe_pos = Vec3::new(foot_pos.x, 0.02 * leg, foot_pos.z + 0.14 * s);

        let leg_rot = Quat::from_axis_angle(Vec3::NEG_Y, roll_rad * sign * 0.5);

        let ul = add(Some(ul_b), None, Some(hips_idx), ul_pos, leg_rot);
        if cfg.include_twist_bones {
            add(
                Some(ult_b),
                None,
                Some(ul),
                ul_pos + thigh_dir * (thigh_len * 0.5),
                leg_rot,
            );
        }
        let ll = add(Some(ll_b), None, Some(ul), ll_pos, leg_rot);
        if cfg.include_twist_bones {
            add(
                Some(llt_b),
                None,
                Some(ll),
                ll_pos + shin_dir * (shin_len * 0.5),
                leg_rot,
            );
        }
        let foot = add(Some(foot_b), None, Some(ll), foot_pos, leg_rot);
        add(Some(toe_b), None, Some(foot), toe_pos, leg_rot);
    }

    // Add a non-deforming UE5 helper bone when UnrealUe5Mannequin is requested (verifies helper filtering).
    if cfg.naming == SyntheticNaming::UnrealUe5Mannequin {
        add(
            None,
            Some("ik_foot_root".into()),
            root_idx,
            Vec3::ZERO,
            Quat::IDENTITY,
        );
    }

    // Convert canonical world transforms to native-space local TRS transforms.
    let n = nodes.len();
    let world_native: Vec<Transform> = nodes
        .iter()
        .map(|nd| Transform {
            translation: cfg.axis.point_from_canonical(nd.world_pos_canon),
            rotation: cfg.axis.quat_from_canonical(nd.world_rot_canon),
            scale: Vec3::ONE,
        })
        .collect();

    let mut raw_joints: Vec<Joint> = Vec::with_capacity(n);
    for (i, nd) in nodes.iter().enumerate() {
        let local = match nd.parent {
            Some(p) => {
                let pw = world_native[p];
                let local_pos = pw.inverse_transform_point(world_native[i].translation);
                let local_rot = sanitize_quat(pw.rotation.conjugate() * world_native[i].rotation);
                Transform::from_trs(local_pos, local_rot, Vec3::ONE)
            }
            None => world_native[i],
        };
        raw_joints.push(Joint::new(nd.name.clone(), nd.parent, local));
    }

    // Optional joint-order permutation (reverse order) to verify glTF unordered-skin safety.
    let (final_joints, ground_truth) = if cfg.reverse_joint_order {
        let remap = |old: usize| n - 1 - old;
        let mut permuted = Vec::with_capacity(n);
        for old in (0..n).rev() {
            let j = &raw_joints[old];
            permuted.push(Joint {
                name: j.name.clone(),
                parent: j.parent.map(remap),
                rest: j.rest,
            });
        }
        let mut gt = HumanoidMapping::new();
        for (b, old_idx) in bone_to_node {
            gt.insert(b, remap(old_idx));
        }
        (permuted, gt)
    } else {
        let mut gt = HumanoidMapping::new();
        for (b, idx) in bone_to_node {
            gt.insert(b, idx);
        }
        (raw_joints, gt)
    };

    SyntheticRig {
        skeleton: RigSkeleton::with_axis(&cfg.name, cfg.axis, final_joints),
        ground_truth,
    }
}

/// Generate a deterministic procedural forward walk cycle with explicit root travel,
/// leg swing/stance phases, arm counter-swing, pelvis vertical bob, and a `"morph:blink"` scalar curve.
pub fn generate_walk_clip(
    rig: &SyntheticRig,
    duration_s: f32,
    stride_distance_m: f32,
    sample_rate_hz: f32,
) -> RigClip {
    let skel = &rig.skeleton;
    let map = &rig.ground_truth;
    let steps = (duration_s * sample_rate_hz).ceil().max(4.0) as usize;
    let mut times = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        times.push((i as f32 / steps as f32) * duration_s);
    }

    let mut clip = RigClip::new("synthetic_walk", duration_s);
    let rest = skel.rest_pose();

    // Helper: push canonical world-axis local delta rotation onto a mapped bone track.
    let add_rot_track =
        |clip: &mut RigClip, bone: HumanoidBone, angle_fn: &dyn Fn(f32) -> (Vec3, f32)| {
            let Some(idx) = map.get(bone) else {
                return;
            };
            let r0 = rest.locals[idx].rotation;
            let mut rots = Vec::with_capacity(times.len());
            for &t in &times {
                let phase = (t / duration_s.max(1e-4)) * TAU;
                let (axis_canon, ang) = angle_fn(phase);
                let q_canon = Quat::from_axis_angle(axis_canon.normalize_or(Vec3::X), ang);
                let q_native = skel.axis.quat_from_canonical(q_canon);
                // Apply in joint's parent frame.
                let parent_w = skel.compute_world_transforms(&rest);
                let pw_rot = skel
                    .parent(idx)
                    .map_or(Quat::IDENTITY, |p| parent_w.rotation(p));
                let local_delta = sanitize_quat(pw_rot.conjugate() * q_native * pw_rot);
                rots.push(sanitize_quat(local_delta * r0));
            }
            let tr = clip.track_mut(idx);
            tr.rotation_times = times.clone();
            tr.rotations = rots;
        };

    // Root/Hips forward locomotion + vertical bob
    if let Some(root_idx) = map.get(HumanoidBone::Root) {
        let r0 = rest.locals[root_idx].translation;
        let mut trs = Vec::with_capacity(times.len());
        for &t in &times {
            let u = t / duration_s.max(1e-4);
            let delta_canon = Vec3::new(0.0, 0.0, stride_distance_m * u);
            trs.push(r0 + skel.axis.point_from_canonical(delta_canon));
        }
        let tr = clip.track_mut(root_idx);
        tr.translation_times = times.clone();
        tr.translations = trs;
    }
    if let Some(hips_idx) = map.get(HumanoidBone::Hips) {
        let h0 = rest.locals[hips_idx].translation;
        let has_root = map.contains(HumanoidBone::Root);
        let mut trs = Vec::with_capacity(times.len());
        for &t in &times {
            let u = t / duration_s.max(1e-4);
            let phase = u * TAU;
            let bob_y = -0.03 * (2.0 * phase).sin().abs();
            let fwd_z = if has_root { 0.0 } else { stride_distance_m * u };
            let delta_canon = Vec3::new(0.0, bob_y, fwd_z);
            trs.push(h0 + skel.axis.point_from_canonical(delta_canon));
        }
        let tr = clip.track_mut(hips_idx);
        tr.translation_times = times.clone();
        tr.translations = trs;
    }

    // Leg swing & knee flexion (alternating L/R stance vs swing!)
    add_rot_track(&mut clip, HumanoidBone::LeftUpperLeg, &|ph| {
        (Vec3::X, -0.42 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::LeftLowerLeg, &|ph| {
        // Knee bends during swing (sin > 0) and stays straight during stance (sin <= 0).
        (Vec3::X, 0.55 * ph.sin().max(0.0))
    });
    add_rot_track(&mut clip, HumanoidBone::RightUpperLeg, &|ph| {
        (Vec3::X, 0.42 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::RightLowerLeg, &|ph| {
        (Vec3::X, 0.55 * (-ph.sin()).max(0.0))
    });

    // Counter-swinging arms + slight torso yaw
    add_rot_track(&mut clip, HumanoidBone::Spine, &|ph| {
        (Vec3::Y, 0.12 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::Chest, &|ph| {
        (Vec3::Y, 0.10 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::LeftUpperArm, &|ph| {
        (Vec3::X, 0.32 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::LeftLowerArm, &|_| (Vec3::Y, -0.35));
    add_rot_track(&mut clip, HumanoidBone::RightUpperArm, &|ph| {
        (Vec3::X, -0.32 * ph.sin())
    });
    add_rot_track(&mut clip, HumanoidBone::RightLowerArm, &|_| (Vec3::Y, 0.35));

    // Example morph curve to test curve pass-through.
    clip.curves.push(ScalarCurve::new(
        "morph:blink",
        vec![0.0, duration_s * 0.5, duration_s],
        vec![0.0, 1.0, 0.0],
    ));

    clip
}

/// Generate a deterministic arm-raise & forearm-twist clip for verifying rest-pose offset
/// compensation and twist-bone redistribution.
pub fn generate_arm_twist_clip(rig: &SyntheticRig, duration_s: f32) -> RigClip {
    let skel = &rig.skeleton;
    let map = &rig.ground_truth;
    let rest = skel.rest_pose();
    let world = skel.compute_world_transforms(&rest);
    let times = vec![0.0, duration_s * 0.5, duration_s];
    let mut clip = RigClip::new("arm_twist", duration_s);

    // Raise left upper arm 45 deg forward (around +Z / +X) and pronate left hand by 90 deg around arm axis.
    if let Some(ua) = map.get(HumanoidBone::LeftUpperArm) {
        let pw = skel
            .parent(ua)
            .map_or(Quat::IDENTITY, |p| world.rotation(p));
        let q_mid_canon = Quat::from_rotation_y(-0.65) * Quat::from_rotation_z(0.5);
        let q_mid_native = skel.axis.quat_from_canonical(q_mid_canon);
        let local_mid =
            sanitize_quat(pw.conjugate() * q_mid_native * pw * rest.locals[ua].rotation);
        let mut tr = JointTrack::new(ua);
        tr.rotation_times = times.clone();
        tr.rotations = vec![
            rest.locals[ua].rotation,
            local_mid,
            rest.locals[ua].rotation,
        ];
        clip.tracks.push(tr);
    }

    if let (Some(la), Some(hand)) = (
        map.get(HumanoidBone::LeftLowerArm),
        map.get(HumanoidBone::LeftHand),
    ) {
        let bone_axis = rest.locals[hand]
            .translation
            .try_normalize()
            .unwrap_or(Vec3::X);
        let q_twist = Quat::from_axis_angle(bone_axis, 80.0_f32.to_radians());
        let mut tr = JointTrack::new(hand);
        tr.rotation_times = times.clone();
        tr.rotations = vec![
            rest.locals[hand].rotation,
            sanitize_quat(q_twist * rest.locals[hand].rotation),
            rest.locals[hand].rotation,
        ];
        clip.tracks.push(tr);

        // Also bend forearm slightly so world orientation changes cleanly.
        let mut tr_la = JointTrack::new(la);
        tr_la.rotation_times = times;
        tr_la.rotations = vec![
            rest.locals[la].rotation,
            sanitize_quat(
                skel.axis.quat_from_canonical(Quat::from_rotation_y(-0.4))
                    * rest.locals[la].rotation,
            ),
            rest.locals[la].rotation,
        ];
        clip.tracks.push(tr_la);
    }

    clip
}

fn bone_name_for_style(bone: HumanoidBone, style: SyntheticNaming, idx: usize) -> String {
    match style {
        SyntheticNaming::Obfuscated => format!("Bone_{idx:03}"),
        SyntheticNaming::Convention(RigSourceConvention::Canonical)
        | SyntheticNaming::Convention(RigSourceConvention::Unknown) => {
            bone.canonical_name().to_string()
        }
        SyntheticNaming::Convention(RigSourceConvention::Mixamo) => {
            format!("mixamorig:{}", mixamo_name(bone))
        }
        SyntheticNaming::Convention(RigSourceConvention::UnrealMannequin)
        | SyntheticNaming::UnrealUe5Mannequin => unreal_name(bone).to_string(),
        SyntheticNaming::Convention(RigSourceConvention::UnityHumanoid) => {
            unity_name(bone).to_string()
        }
        SyntheticNaming::Convention(RigSourceConvention::BlenderRigify) => {
            rigify_name(bone).to_string()
        }
        SyntheticNaming::Convention(RigSourceConvention::Vrm) => vrm_name(bone).to_string(),
        SyntheticNaming::Convention(RigSourceConvention::MayaHik) => {
            maya_hik_name(bone).to_string()
        }
        SyntheticNaming::Convention(RigSourceConvention::AetherMetaHuman) => {
            metahuman_name(bone).to_string()
        }
    }
}

fn mixamo_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "Root",
        HumanoidBone::Hips => "Hips",
        HumanoidBone::Spine => "Spine",
        HumanoidBone::Chest => "Spine1",
        HumanoidBone::UpperChest => "Spine2",
        HumanoidBone::Neck | HumanoidBone::UpperNeck => "Neck",
        HumanoidBone::Head => "Head",
        HumanoidBone::Jaw => "Jaw",
        HumanoidBone::LeftEye => "LeftEye",
        HumanoidBone::RightEye => "RightEye",
        HumanoidBone::LeftShoulder => "LeftShoulder",
        HumanoidBone::LeftUpperArm => "LeftArm",
        HumanoidBone::LeftUpperArmTwist => "LeftArmTwist",
        HumanoidBone::LeftLowerArm => "LeftForeArm",
        HumanoidBone::LeftLowerArmTwist => "LeftForeArmTwist",
        HumanoidBone::LeftHand => "LeftHand",
        HumanoidBone::RightShoulder => "RightShoulder",
        HumanoidBone::RightUpperArm => "RightArm",
        HumanoidBone::RightUpperArmTwist => "RightArmTwist",
        HumanoidBone::RightLowerArm => "RightForeArm",
        HumanoidBone::RightLowerArmTwist => "RightForeArmTwist",
        HumanoidBone::RightHand => "RightHand",
        HumanoidBone::LeftUpperLeg => "LeftUpLeg",
        HumanoidBone::LeftUpperLegTwist => "LeftUpLegTwist",
        HumanoidBone::LeftLowerLeg => "LeftLeg",
        HumanoidBone::LeftLowerLegTwist => "LeftLegTwist",
        HumanoidBone::LeftFoot => "LeftFoot",
        HumanoidBone::LeftToes => "LeftToeBase",
        HumanoidBone::RightUpperLeg => "RightUpLeg",
        HumanoidBone::RightUpperLegTwist => "RightUpLegTwist",
        HumanoidBone::RightLowerLeg => "RightLeg",
        HumanoidBone::RightLowerLegTwist => "RightLegTwist",
        HumanoidBone::RightFoot => "RightFoot",
        HumanoidBone::RightToes => "RightToeBase",
        HumanoidBone::LeftThumbProximal => "LeftHandThumb1",
        HumanoidBone::LeftThumbIntermediate => "LeftHandThumb2",
        HumanoidBone::LeftThumbDistal => "LeftHandThumb3",
        HumanoidBone::LeftIndexProximal => "LeftHandIndex1",
        HumanoidBone::LeftIndexIntermediate => "LeftHandIndex2",
        HumanoidBone::LeftIndexDistal => "LeftHandIndex3",
        HumanoidBone::LeftMiddleProximal => "LeftHandMiddle1",
        HumanoidBone::LeftMiddleIntermediate => "LeftHandMiddle2",
        HumanoidBone::LeftMiddleDistal => "LeftHandMiddle3",
        HumanoidBone::LeftRingProximal => "LeftHandRing1",
        HumanoidBone::LeftRingIntermediate => "LeftHandRing2",
        HumanoidBone::LeftRingDistal => "LeftHandRing3",
        HumanoidBone::LeftLittleProximal => "LeftHandPinky1",
        HumanoidBone::LeftLittleIntermediate => "LeftHandPinky2",
        HumanoidBone::LeftLittleDistal => "LeftHandPinky3",
        HumanoidBone::RightThumbProximal => "RightHandThumb1",
        HumanoidBone::RightThumbIntermediate => "RightHandThumb2",
        HumanoidBone::RightThumbDistal => "RightHandThumb3",
        HumanoidBone::RightIndexProximal => "RightHandIndex1",
        HumanoidBone::RightIndexIntermediate => "RightHandIndex2",
        HumanoidBone::RightIndexDistal => "RightHandIndex3",
        HumanoidBone::RightMiddleProximal => "RightHandMiddle1",
        HumanoidBone::RightMiddleIntermediate => "RightHandMiddle2",
        HumanoidBone::RightMiddleDistal => "RightHandMiddle3",
        HumanoidBone::RightRingProximal => "RightHandRing1",
        HumanoidBone::RightRingIntermediate => "RightHandRing2",
        HumanoidBone::RightRingDistal => "RightHandRing3",
        HumanoidBone::RightLittleProximal => "RightHandPinky1",
        HumanoidBone::RightLittleIntermediate => "RightHandPinky2",
        HumanoidBone::RightLittleDistal => "RightHandPinky3",
    }
}

fn unreal_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "root",
        HumanoidBone::Hips => "pelvis",
        HumanoidBone::Spine => "spine_01",
        HumanoidBone::Chest => "spine_02",
        HumanoidBone::UpperChest => "spine_03",
        HumanoidBone::Neck => "neck_01",
        HumanoidBone::UpperNeck => "neck_02",
        HumanoidBone::Head => "head",
        HumanoidBone::Jaw => "jaw",
        HumanoidBone::LeftEye => "eye_l",
        HumanoidBone::RightEye => "eye_r",
        HumanoidBone::LeftShoulder => "clavicle_l",
        HumanoidBone::LeftUpperArm => "upperarm_l",
        HumanoidBone::LeftUpperArmTwist => "upperarm_twist_01_l",
        HumanoidBone::LeftLowerArm => "lowerarm_l",
        HumanoidBone::LeftLowerArmTwist => "lowerarm_twist_01_l",
        HumanoidBone::LeftHand => "hand_l",
        HumanoidBone::RightShoulder => "clavicle_r",
        HumanoidBone::RightUpperArm => "upperarm_r",
        HumanoidBone::RightUpperArmTwist => "upperarm_twist_01_r",
        HumanoidBone::RightLowerArm => "lowerarm_r",
        HumanoidBone::RightLowerArmTwist => "lowerarm_twist_01_r",
        HumanoidBone::RightHand => "hand_r",
        HumanoidBone::LeftUpperLeg => "thigh_l",
        HumanoidBone::LeftUpperLegTwist => "thigh_twist_01_l",
        HumanoidBone::LeftLowerLeg => "calf_l",
        HumanoidBone::LeftLowerLegTwist => "calf_twist_01_l",
        HumanoidBone::LeftFoot => "foot_l",
        HumanoidBone::LeftToes => "ball_l",
        HumanoidBone::RightUpperLeg => "thigh_r",
        HumanoidBone::RightUpperLegTwist => "thigh_twist_01_r",
        HumanoidBone::RightLowerLeg => "calf_r",
        HumanoidBone::RightLowerLegTwist => "calf_twist_01_r",
        HumanoidBone::RightFoot => "foot_r",
        HumanoidBone::RightToes => "ball_r",
        HumanoidBone::LeftThumbProximal => "thumb_01_l",
        HumanoidBone::LeftThumbIntermediate => "thumb_02_l",
        HumanoidBone::LeftThumbDistal => "thumb_03_l",
        HumanoidBone::LeftIndexProximal => "index_01_l",
        HumanoidBone::LeftIndexIntermediate => "index_02_l",
        HumanoidBone::LeftIndexDistal => "index_03_l",
        HumanoidBone::LeftMiddleProximal => "middle_01_l",
        HumanoidBone::LeftMiddleIntermediate => "middle_02_l",
        HumanoidBone::LeftMiddleDistal => "middle_03_l",
        HumanoidBone::LeftRingProximal => "ring_01_l",
        HumanoidBone::LeftRingIntermediate => "ring_02_l",
        HumanoidBone::LeftRingDistal => "ring_03_l",
        HumanoidBone::LeftLittleProximal => "pinky_01_l",
        HumanoidBone::LeftLittleIntermediate => "pinky_02_l",
        HumanoidBone::LeftLittleDistal => "pinky_03_l",
        HumanoidBone::RightThumbProximal => "thumb_01_r",
        HumanoidBone::RightThumbIntermediate => "thumb_02_r",
        HumanoidBone::RightThumbDistal => "thumb_03_r",
        HumanoidBone::RightIndexProximal => "index_01_r",
        HumanoidBone::RightIndexIntermediate => "index_02_r",
        HumanoidBone::RightIndexDistal => "index_03_r",
        HumanoidBone::RightMiddleProximal => "middle_01_r",
        HumanoidBone::RightMiddleIntermediate => "middle_02_r",
        HumanoidBone::RightMiddleDistal => "middle_03_r",
        HumanoidBone::RightRingProximal => "ring_01_r",
        HumanoidBone::RightRingIntermediate => "ring_02_r",
        HumanoidBone::RightRingDistal => "ring_03_r",
        HumanoidBone::RightLittleProximal => "pinky_01_r",
        HumanoidBone::RightLittleIntermediate => "pinky_02_r",
        HumanoidBone::RightLittleDistal => "pinky_03_r",
    }
}

fn unity_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "Root",
        HumanoidBone::Hips => "Hips",
        HumanoidBone::Spine => "Spine",
        HumanoidBone::Chest => "Chest",
        HumanoidBone::UpperChest => "UpperChest",
        HumanoidBone::Neck | HumanoidBone::UpperNeck => "Neck",
        HumanoidBone::Head => "Head",
        HumanoidBone::Jaw => "Jaw",
        HumanoidBone::LeftEye => "LeftEye",
        HumanoidBone::RightEye => "RightEye",
        HumanoidBone::LeftShoulder => "LeftShoulder",
        HumanoidBone::LeftUpperArm => "LeftUpperArm",
        HumanoidBone::LeftUpperArmTwist => "LeftUpperArmTwist",
        HumanoidBone::LeftLowerArm => "LeftLowerArm",
        HumanoidBone::LeftLowerArmTwist => "LeftLowerArmTwist",
        HumanoidBone::LeftHand => "LeftHand",
        HumanoidBone::RightShoulder => "RightShoulder",
        HumanoidBone::RightUpperArm => "RightUpperArm",
        HumanoidBone::RightUpperArmTwist => "RightUpperArmTwist",
        HumanoidBone::RightLowerArm => "RightLowerArm",
        HumanoidBone::RightLowerArmTwist => "RightLowerArmTwist",
        HumanoidBone::RightHand => "RightHand",
        HumanoidBone::LeftUpperLeg => "LeftUpperLeg",
        HumanoidBone::LeftUpperLegTwist => "LeftUpperLegTwist",
        HumanoidBone::LeftLowerLeg => "LeftLowerLeg",
        HumanoidBone::LeftLowerLegTwist => "LeftLowerLegTwist",
        HumanoidBone::LeftFoot => "LeftFoot",
        HumanoidBone::LeftToes => "LeftToes",
        HumanoidBone::RightUpperLeg => "RightUpperLeg",
        HumanoidBone::RightUpperLegTwist => "RightUpperLegTwist",
        HumanoidBone::RightLowerLeg => "RightLowerLeg",
        HumanoidBone::RightLowerLegTwist => "RightLowerLegTwist",
        HumanoidBone::RightFoot => "RightFoot",
        HumanoidBone::RightToes => "RightToes",
        HumanoidBone::LeftThumbProximal => "LeftThumbProximal",
        HumanoidBone::LeftThumbIntermediate => "LeftThumbIntermediate",
        HumanoidBone::LeftThumbDistal => "LeftThumbDistal",
        HumanoidBone::LeftIndexProximal => "LeftIndexProximal",
        HumanoidBone::LeftIndexIntermediate => "LeftIndexIntermediate",
        HumanoidBone::LeftIndexDistal => "LeftIndexDistal",
        HumanoidBone::LeftMiddleProximal => "LeftMiddleProximal",
        HumanoidBone::LeftMiddleIntermediate => "LeftMiddleIntermediate",
        HumanoidBone::LeftMiddleDistal => "LeftMiddleDistal",
        HumanoidBone::LeftRingProximal => "LeftRingProximal",
        HumanoidBone::LeftRingIntermediate => "LeftRingIntermediate",
        HumanoidBone::LeftRingDistal => "LeftRingDistal",
        HumanoidBone::LeftLittleProximal => "LeftLittleProximal",
        HumanoidBone::LeftLittleIntermediate => "LeftLittleIntermediate",
        HumanoidBone::LeftLittleDistal => "LeftLittleDistal",
        HumanoidBone::RightThumbProximal => "RightThumbProximal",
        HumanoidBone::RightThumbIntermediate => "RightThumbIntermediate",
        HumanoidBone::RightThumbDistal => "RightThumbDistal",
        HumanoidBone::RightIndexProximal => "RightIndexProximal",
        HumanoidBone::RightIndexIntermediate => "RightIndexIntermediate",
        HumanoidBone::RightIndexDistal => "RightIndexDistal",
        HumanoidBone::RightMiddleProximal => "RightMiddleProximal",
        HumanoidBone::RightMiddleIntermediate => "RightMiddleIntermediate",
        HumanoidBone::RightMiddleDistal => "RightMiddleDistal",
        HumanoidBone::RightRingProximal => "RightRingProximal",
        HumanoidBone::RightRingIntermediate => "RightRingIntermediate",
        HumanoidBone::RightRingDistal => "RightRingDistal",
        HumanoidBone::RightLittleProximal => "RightLittleProximal",
        HumanoidBone::RightLittleIntermediate => "RightLittleIntermediate",
        HumanoidBone::RightLittleDistal => "RightLittleDistal",
    }
}

fn rigify_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "root",
        HumanoidBone::Hips => "DEF-spine",
        HumanoidBone::Spine => "DEF-spine.001",
        HumanoidBone::Chest => "DEF-spine.002",
        HumanoidBone::UpperChest => "DEF-spine.003",
        HumanoidBone::Neck => "DEF-spine.004",
        HumanoidBone::UpperNeck => "DEF-spine.005",
        HumanoidBone::Head => "DEF-spine.006",
        HumanoidBone::Jaw => "DEF-jaw",
        HumanoidBone::LeftEye => "DEF-eye.L",
        HumanoidBone::RightEye => "DEF-eye.R",
        HumanoidBone::LeftShoulder => "DEF-shoulder.L",
        HumanoidBone::LeftUpperArm => "DEF-upper_arm.L",
        HumanoidBone::LeftUpperArmTwist => "DEF-upper_arm.L.001",
        HumanoidBone::LeftLowerArm => "DEF-forearm.L",
        HumanoidBone::LeftLowerArmTwist => "DEF-forearm.L.001",
        HumanoidBone::LeftHand => "DEF-hand.L",
        HumanoidBone::RightShoulder => "DEF-shoulder.R",
        HumanoidBone::RightUpperArm => "DEF-upper_arm.R",
        HumanoidBone::RightUpperArmTwist => "DEF-upper_arm.R.001",
        HumanoidBone::RightLowerArm => "DEF-forearm.R",
        HumanoidBone::RightLowerArmTwist => "DEF-forearm.R.001",
        HumanoidBone::RightHand => "DEF-hand.R",
        HumanoidBone::LeftUpperLeg => "DEF-thigh.L",
        HumanoidBone::LeftUpperLegTwist => "DEF-thigh.L.001",
        HumanoidBone::LeftLowerLeg => "DEF-shin.L",
        HumanoidBone::LeftLowerLegTwist => "DEF-shin.L.001",
        HumanoidBone::LeftFoot => "DEF-foot.L",
        HumanoidBone::LeftToes => "DEF-toe.L",
        HumanoidBone::RightUpperLeg => "DEF-thigh.R",
        HumanoidBone::RightUpperLegTwist => "DEF-thigh.R.001",
        HumanoidBone::RightLowerLeg => "DEF-shin.R",
        HumanoidBone::RightLowerLegTwist => "DEF-shin.R.001",
        HumanoidBone::RightFoot => "DEF-foot.R",
        HumanoidBone::RightToes => "DEF-toe.R",
        HumanoidBone::LeftThumbProximal => "DEF-thumb.01.L",
        HumanoidBone::LeftThumbIntermediate => "DEF-thumb.02.L",
        HumanoidBone::LeftThumbDistal => "DEF-thumb.03.L",
        HumanoidBone::LeftIndexProximal => "DEF-f_index.01.L",
        HumanoidBone::LeftIndexIntermediate => "DEF-f_index.02.L",
        HumanoidBone::LeftIndexDistal => "DEF-f_index.03.L",
        HumanoidBone::LeftMiddleProximal => "DEF-f_middle.01.L",
        HumanoidBone::LeftMiddleIntermediate => "DEF-f_middle.02.L",
        HumanoidBone::LeftMiddleDistal => "DEF-f_middle.03.L",
        HumanoidBone::LeftRingProximal => "DEF-f_ring.01.L",
        HumanoidBone::LeftRingIntermediate => "DEF-f_ring.02.L",
        HumanoidBone::LeftRingDistal => "DEF-f_ring.03.L",
        HumanoidBone::LeftLittleProximal => "DEF-f_pinky.01.L",
        HumanoidBone::LeftLittleIntermediate => "DEF-f_pinky.02.L",
        HumanoidBone::LeftLittleDistal => "DEF-f_pinky.03.L",
        HumanoidBone::RightThumbProximal => "DEF-thumb.01.R",
        HumanoidBone::RightThumbIntermediate => "DEF-thumb.02.R",
        HumanoidBone::RightThumbDistal => "DEF-thumb.03.R",
        HumanoidBone::RightIndexProximal => "DEF-f_index.01.R",
        HumanoidBone::RightIndexIntermediate => "DEF-f_index.02.R",
        HumanoidBone::RightIndexDistal => "DEF-f_index.03.R",
        HumanoidBone::RightMiddleProximal => "DEF-f_middle.01.R",
        HumanoidBone::RightMiddleIntermediate => "DEF-f_middle.02.R",
        HumanoidBone::RightMiddleDistal => "DEF-f_middle.03.R",
        HumanoidBone::RightRingProximal => "DEF-f_ring.01.R",
        HumanoidBone::RightRingIntermediate => "DEF-f_ring.02.R",
        HumanoidBone::RightRingDistal => "DEF-f_ring.03.R",
        HumanoidBone::RightLittleProximal => "DEF-f_pinky.01.R",
        HumanoidBone::RightLittleIntermediate => "DEF-f_pinky.02.R",
        HumanoidBone::RightLittleDistal => "DEF-f_pinky.03.R",
    }
}

fn vrm_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "root",
        HumanoidBone::Hips => "hips",
        HumanoidBone::Spine => "spine",
        HumanoidBone::Chest => "chest",
        HumanoidBone::UpperChest => "upperChest",
        HumanoidBone::Neck | HumanoidBone::UpperNeck => "neck",
        HumanoidBone::Head => "head",
        HumanoidBone::Jaw => "jaw",
        HumanoidBone::LeftEye => "leftEye",
        HumanoidBone::RightEye => "rightEye",
        HumanoidBone::LeftShoulder => "leftShoulder",
        HumanoidBone::LeftUpperArm => "leftUpperArm",
        HumanoidBone::LeftUpperArmTwist => "leftUpperArmTwist",
        HumanoidBone::LeftLowerArm => "leftLowerArm",
        HumanoidBone::LeftLowerArmTwist => "leftLowerArmTwist",
        HumanoidBone::LeftHand => "leftHand",
        HumanoidBone::RightShoulder => "rightShoulder",
        HumanoidBone::RightUpperArm => "rightUpperArm",
        HumanoidBone::RightUpperArmTwist => "rightUpperArmTwist",
        HumanoidBone::RightLowerArm => "rightLowerArm",
        HumanoidBone::RightLowerArmTwist => "rightLowerArmTwist",
        HumanoidBone::RightHand => "rightHand",
        HumanoidBone::LeftUpperLeg => "leftUpperLeg",
        HumanoidBone::LeftUpperLegTwist => "leftUpperLegTwist",
        HumanoidBone::LeftLowerLeg => "leftLowerLeg",
        HumanoidBone::LeftLowerLegTwist => "leftLowerLegTwist",
        HumanoidBone::LeftFoot => "leftFoot",
        HumanoidBone::LeftToes => "leftToes",
        HumanoidBone::RightUpperLeg => "rightUpperLeg",
        HumanoidBone::RightUpperLegTwist => "rightUpperLegTwist",
        HumanoidBone::RightLowerLeg => "rightLowerLeg",
        HumanoidBone::RightLowerLegTwist => "rightLowerLegTwist",
        HumanoidBone::RightFoot => "rightFoot",
        HumanoidBone::RightToes => "rightToes",
        HumanoidBone::LeftThumbProximal => "leftThumbMetacarpal",
        HumanoidBone::LeftThumbIntermediate => "leftThumbProximal",
        HumanoidBone::LeftThumbDistal => "leftThumbDistal",
        HumanoidBone::LeftIndexProximal => "leftIndexProximal",
        HumanoidBone::LeftIndexIntermediate => "leftIndexIntermediate",
        HumanoidBone::LeftIndexDistal => "leftIndexDistal",
        HumanoidBone::LeftMiddleProximal => "leftMiddleProximal",
        HumanoidBone::LeftMiddleIntermediate => "leftMiddleIntermediate",
        HumanoidBone::LeftMiddleDistal => "leftMiddleDistal",
        HumanoidBone::LeftRingProximal => "leftRingProximal",
        HumanoidBone::LeftRingIntermediate => "leftRingIntermediate",
        HumanoidBone::LeftRingDistal => "leftRingDistal",
        HumanoidBone::LeftLittleProximal => "leftLittleProximal",
        HumanoidBone::LeftLittleIntermediate => "leftLittleIntermediate",
        HumanoidBone::LeftLittleDistal => "leftLittleDistal",
        HumanoidBone::RightThumbProximal => "rightThumbMetacarpal",
        HumanoidBone::RightThumbIntermediate => "rightThumbProximal",
        HumanoidBone::RightThumbDistal => "rightThumbDistal",
        HumanoidBone::RightIndexProximal => "rightIndexProximal",
        HumanoidBone::RightIndexIntermediate => "rightIndexIntermediate",
        HumanoidBone::RightIndexDistal => "rightIndexDistal",
        HumanoidBone::RightMiddleProximal => "rightMiddleProximal",
        HumanoidBone::RightMiddleIntermediate => "rightMiddleIntermediate",
        HumanoidBone::RightMiddleDistal => "rightMiddleDistal",
        HumanoidBone::RightRingProximal => "rightRingProximal",
        HumanoidBone::RightRingIntermediate => "rightRingIntermediate",
        HumanoidBone::RightRingDistal => "rightRingDistal",
        HumanoidBone::RightLittleProximal => "rightLittleProximal",
        HumanoidBone::RightLittleIntermediate => "rightLittleIntermediate",
        HumanoidBone::RightLittleDistal => "rightLittleDistal",
    }
}

fn maya_hik_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "Reference",
        HumanoidBone::Hips => "Hips",
        HumanoidBone::Spine => "Spine",
        HumanoidBone::Chest => "Spine1",
        HumanoidBone::UpperChest => "Spine2",
        HumanoidBone::Neck => "Neck",
        HumanoidBone::UpperNeck => "Neck1",
        HumanoidBone::Head => "Head",
        HumanoidBone::Jaw => "Jaw",
        HumanoidBone::LeftEye => "LeftEye",
        HumanoidBone::RightEye => "RightEye",
        HumanoidBone::LeftShoulder => "LeftShoulder",
        HumanoidBone::LeftUpperArm => "LeftArm",
        HumanoidBone::LeftUpperArmTwist => "LeftArmRoll",
        HumanoidBone::LeftLowerArm => "LeftForeArm",
        HumanoidBone::LeftLowerArmTwist => "LeftForeArmRoll",
        HumanoidBone::LeftHand => "LeftHand",
        HumanoidBone::RightShoulder => "RightShoulder",
        HumanoidBone::RightUpperArm => "RightArm",
        HumanoidBone::RightUpperArmTwist => "RightArmRoll",
        HumanoidBone::RightLowerArm => "RightForeArm",
        HumanoidBone::RightLowerArmTwist => "RightForeArmRoll",
        HumanoidBone::RightHand => "RightHand",
        HumanoidBone::LeftUpperLeg => "LeftUpLeg",
        HumanoidBone::LeftUpperLegTwist => "LeftUpLegRoll",
        HumanoidBone::LeftLowerLeg => "LeftLeg",
        HumanoidBone::LeftLowerLegTwist => "LeftLegRoll",
        HumanoidBone::LeftFoot => "LeftFoot",
        HumanoidBone::LeftToes => "LeftToeBase",
        HumanoidBone::RightUpperLeg => "RightUpLeg",
        HumanoidBone::RightUpperLegTwist => "RightUpLegRoll",
        HumanoidBone::RightLowerLeg => "RightLeg",
        HumanoidBone::RightLowerLegTwist => "RightLegRoll",
        HumanoidBone::RightFoot => "RightFoot",
        HumanoidBone::RightToes => "RightToeBase",
        other => mixamo_name(other),
    }
}

fn metahuman_name(b: HumanoidBone) -> &'static str {
    match b {
        HumanoidBone::Root => "Root",
        HumanoidBone::Hips => "Pelvis",
        HumanoidBone::Spine => "Spine01",
        HumanoidBone::Chest => "Spine02",
        HumanoidBone::UpperChest => "Spine03",
        HumanoidBone::Neck | HumanoidBone::UpperNeck => "Neck",
        HumanoidBone::Head => "Head",
        HumanoidBone::Jaw => "Jaw",
        HumanoidBone::LeftShoulder => "Clavicle_L",
        HumanoidBone::LeftUpperArm => "UpperArm_L",
        HumanoidBone::LeftLowerArm => "LowerArm_L",
        HumanoidBone::LeftHand => "Hand_L",
        HumanoidBone::RightShoulder => "Clavicle_R",
        HumanoidBone::RightUpperArm => "UpperArm_R",
        HumanoidBone::RightLowerArm => "LowerArm_R",
        HumanoidBone::RightHand => "Hand_R",
        HumanoidBone::LeftUpperLeg => "Thigh_L",
        HumanoidBone::LeftLowerLeg => "Calf_L",
        HumanoidBone::LeftFoot => "Foot_L",
        HumanoidBone::LeftToes => "Toe_L",
        HumanoidBone::RightUpperLeg => "Thigh_R",
        HumanoidBone::RightLowerLeg => "Calf_R",
        HumanoidBone::RightFoot => "Foot_R",
        HumanoidBone::RightToes => "Toe_R",
        other => unity_name(other),
    }
}
