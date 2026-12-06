//! Comprehensive deterministic tests for `aether-rig`:
//! - Naming alias maps across Mixamo, UE4/UE5 Mannequin, Unity, Blender Rigify, VRM, Maya HIK, Aether MetaHuman
//! - Obfuscated skeleton auto-mapping by hierarchy + proportions heuristics with confidence scoring
//! - T-pose / A-pose detection and normalization across arbitrary axes and local bone rolls
//! - Exact retarget round-trip across different proportions, T <-> A poses, and coordinate conventions
//! - Root motion scaling by leg length & hips height scaling (including mixed root/rootless topologies)
//! - Per-chain overrides, distributed 5-bone spine sharing, and joint limit enforcement
//! - Distal-follow and proximal-counter twist bone redistribution
//! - `aether-ik`-compatible foot-lock hints, scalar plant curves, and FootIkRigDescriptor
//! - Custom `ClipSource` / `ClipSink` trait adapters
//! - Every validator diagnostic `AE-RIG-0001`..`AE-RIG-0020` and machine-readable JSON report
//! - Portable JSON `RigProfile` round-trip and bit-exact determinism

use aether_rig::synthetic::{
    build_synthetic_humanoid, generate_arm_twist_clip, generate_walk_clip, SyntheticNaming,
    SyntheticProportions, SyntheticRigConfig,
};
use aether_rig::{
    analyze_rest_pose, auto_map_humanoid, build_foot_ik_descriptor, normalize_to_pose,
    quat_angle_between, signed_twist_angle, validate_skeleton, AutoMapOptions, AxisConvention,
    ChainRetargetConfig, ChainRotationMode, ClipSink, ClipSource, FootSide, HumanoidBone,
    HumanoidChain, HumanoidMapping, HumanoidRetargeter, Joint, JointLimit, MatchSource,
    RestPoseKind, RetargetConfig, RigClip, RigPose, RigProfile, RigSkeleton, RigSourceConvention,
    RootMotionConfig, ScalarCurve, TargetRestPose, Transform, TwistBoneProfile, TwistMode,
    ValidatorConfig, RIG_PROFILE_SCHEMA,
};
use glam::{Quat, Vec3};

fn assert_all_required_match_ground_truth(
    auto: &aether_rig::AutoMapResult,
    gt: &HumanoidMapping,
    label: &str,
) {
    assert!(
        auto.missing_required.is_empty(),
        "{label}: missing required bones: {:?}",
        auto.missing_required
    );
    assert!((auto.required_coverage - 1.0).abs() < 1e-6, "{label}");
    for &req in &HumanoidBone::REQUIRED {
        assert_eq!(
            auto.mapping.get(req),
            gt.get(req),
            "{label}: mismatch on required bone {req:?}"
        );
    }
}

#[test]
fn auto_maps_all_major_dcc_conventions_including_fingers_and_twist_bones() {
    let cases = [
        (
            "Canonical",
            SyntheticNaming::Convention(RigSourceConvention::Canonical),
            RigSourceConvention::Canonical,
            AxisConvention::RightHandedYUpPosZ,
        ),
        (
            "Mixamo",
            SyntheticNaming::Convention(RigSourceConvention::Mixamo),
            RigSourceConvention::Mixamo,
            AxisConvention::RightHandedYUpPosZ,
        ),
        (
            "UnrealUE4",
            SyntheticNaming::Convention(RigSourceConvention::UnrealMannequin),
            RigSourceConvention::UnrealMannequin,
            AxisConvention::LeftHandedZUpPosY,
        ),
        (
            "UnrealUE5",
            SyntheticNaming::UnrealUe5Mannequin,
            RigSourceConvention::UnrealMannequin,
            AxisConvention::LeftHandedZUpPosY,
        ),
        (
            "UnityHumanoid",
            SyntheticNaming::Convention(RigSourceConvention::UnityHumanoid),
            RigSourceConvention::UnityHumanoid,
            AxisConvention::LeftHandedYUpPosZ,
        ),
        (
            "BlenderRigify",
            SyntheticNaming::Convention(RigSourceConvention::BlenderRigify),
            RigSourceConvention::BlenderRigify,
            AxisConvention::RightHandedZUpNegY,
        ),
        (
            "VRM",
            SyntheticNaming::Convention(RigSourceConvention::Vrm),
            RigSourceConvention::Vrm,
            AxisConvention::RightHandedYUpPosZ,
        ),
        (
            "MayaHIK",
            SyntheticNaming::Convention(RigSourceConvention::MayaHik),
            RigSourceConvention::MayaHik,
            AxisConvention::RightHandedYUpPosZ,
        ),
        (
            "AetherMetaHuman",
            SyntheticNaming::Convention(RigSourceConvention::AetherMetaHuman),
            RigSourceConvention::AetherMetaHuman,
            AxisConvention::RightHandedYUpPosZ,
        ),
    ];

    for (label, naming, expected_conv, axis) in cases {
        let rig = build_synthetic_humanoid(&SyntheticRigConfig {
            name: label.into(),
            naming,
            axis,
            include_root: expected_conv != RigSourceConvention::Mixamo,
            include_twist_bones: true,
            include_fingers: true,
            include_face: expected_conv != RigSourceConvention::UnrealMannequin
                && expected_conv != RigSourceConvention::AetherMetaHuman,
            reverse_joint_order: label == "VRM",
            ..Default::default()
        });

        let auto = auto_map_humanoid(&rig.skeleton, &AutoMapOptions::default());
        assert_eq!(
            auto.detected_convention, expected_conv,
            "{label}: wrong detected convention"
        );
        assert!(
            auto.overall_confidence >= 0.90,
            "{label}: expected confidence >= 0.90, got {}",
            auto.overall_confidence
        );
        assert_all_required_match_ground_truth(&auto, &rig.ground_truth, label);

        // Verify optional bones (including all 30 fingers and twist bones where supported) matched accurately.
        for (&bone, &gt_idx) in &rig.ground_truth.bone_to_joint {
            assert_eq!(
                auto.mapping.get(bone),
                Some(gt_idx),
                "{label}: bone {bone:?} ('{}') was not mapped to ground truth",
                rig.skeleton.joints[gt_idx].name
            );
        }

        // Verify UE5 helper `ik_foot_root` was never mapped.
        if naming == SyntheticNaming::UnrealUe5Mannequin {
            let helper = rig.skeleton.find_joint("ik_foot_root").unwrap();
            assert!(
                auto.mapping.bone_for_joint(helper).is_none(),
                "helper bone ik_foot_root must stay unmapped"
            );
            assert_eq!(
                rig.skeleton.joints[auto.mapping.get(HumanoidBone::Spine).unwrap()].name,
                "spine_01"
            );
            assert_eq!(
                rig.skeleton.joints[auto.mapping.get(HumanoidBone::Chest).unwrap()].name,
                "spine_03"
            );
            assert_eq!(
                rig.skeleton.joints[auto.mapping.get(HumanoidBone::UpperChest).unwrap()].name,
                "spine_05"
            );
        }

        // Validate every synthesized rig passes validation with zero errors & zero warnings.
        let profile = RigProfile::from_auto_map(&rig.skeleton, &auto);
        let val = validate_skeleton(
            &rig.skeleton,
            &auto.mapping,
            Some(&profile),
            Some(auto.overall_confidence),
            Some(label),
            &ValidatorConfig::default(),
        );
        assert!(
            val.is_ok() && val.report.diagnostics.is_empty(),
            "{label}: unexpected validation findings: {:?}",
            val.report.diagnostics
        );
    }
}

#[test]
fn auto_maps_completely_obfuscated_skeleton_by_hierarchy_and_proportions() {
    let rig = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "ObfuscatedRig".into(),
        naming: SyntheticNaming::Obfuscated,
        axis: AxisConvention::RightHandedZUpNegY,
        proportions: SyntheticProportions::tall_a_pose_hero(),
        include_root: true,
        include_twist_bones: true,
        include_fingers: true,
        include_face: false,
        reverse_joint_order: true,
    });

    let auto = auto_map_humanoid(&rig.skeleton, &AutoMapOptions::default());
    assert_eq!(auto.detected_convention, RigSourceConvention::Unknown);
    assert_all_required_match_ground_truth(&auto, &rig.ground_truth, "Obfuscated");
    assert!(
        auto.overall_confidence >= 0.65 && auto.overall_confidence <= 0.90,
        "heuristic-only confidence should be calibrated in [0.65, 0.90], got {}",
        auto.overall_confidence
    );

    // Every required bone came from HierarchyAndProportions heuristic.
    for &req in &HumanoidBone::REQUIRED {
        let det = &auto.details[&req];
        assert_eq!(det.source, MatchSource::HierarchyAndProportions);
    }

    // Optional bones (clavicles, toes, twist bones, and all 30 fingers) should also infer accurately.
    for opt in [
        HumanoidBone::Root,
        HumanoidBone::Chest,
        HumanoidBone::UpperChest,
        HumanoidBone::Neck,
        HumanoidBone::LeftShoulder,
        HumanoidBone::RightShoulder,
        HumanoidBone::LeftToes,
        HumanoidBone::RightToes,
        HumanoidBone::LeftLowerArmTwist,
        HumanoidBone::RightLowerArmTwist,
        HumanoidBone::LeftThumbProximal,
        HumanoidBone::LeftIndexDistal,
        HumanoidBone::RightLittleDistal,
    ] {
        assert_eq!(
            auto.mapping.get(opt),
            rig.ground_truth.get(opt),
            "obfuscated optional bone {opt:?} mismatch"
        );
    }
}

#[test]
fn detects_and_normalizes_t_pose_and_a_pose_across_axes() {
    let t_rig = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "TPoseMixamo".into(),
        naming: SyntheticNaming::Convention(RigSourceConvention::Mixamo),
        axis: AxisConvention::RightHandedYUpPosZ,
        proportions: SyntheticProportions::standard_adult(),
        ..Default::default()
    });
    let t_info = analyze_rest_pose(&t_rig.skeleton, &t_rig.ground_truth);
    assert_eq!(t_info.kind, RestPoseKind::TPose);
    assert!(t_info.left_arm_angle_deg.abs() < 1.0);
    assert!(t_info.right_arm_angle_deg.abs() < 1.0);

    let a_rig = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "APoseUE5".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        axis: AxisConvention::LeftHandedZUpPosY,
        proportions: SyntheticProportions {
            arm_down_deg: 45.0,
            knee_bend_deg: 12.0,
            limb_local_roll_deg: 30.0,
            ..SyntheticProportions::tall_a_pose_hero()
        },
        ..Default::default()
    });
    let a_info = analyze_rest_pose(&a_rig.skeleton, &a_rig.ground_truth);
    assert_eq!(a_info.kind, RestPoseKind::APose);
    assert!((a_info.left_arm_angle_deg - 45.0).abs() < 1.0);
    assert!((a_info.right_arm_angle_deg - 45.0).abs() < 1.0);
    assert!((a_info.left_knee_bend_deg - 12.0).abs() < 1.0);

    // Normalize A-pose UE5 Z-up LH rig into canonical T-pose.
    let norm_t = normalize_to_pose(
        &a_rig.skeleton,
        &a_rig.ground_truth,
        TargetRestPose::CanonicalTPose,
    );
    assert_eq!(norm_t.after_analysis.kind, RestPoseKind::TPose);
    assert!(
        norm_t.residual_arm_error_deg < 0.25,
        "residual arm error {} deg",
        norm_t.residual_arm_error_deg
    );
    assert!(norm_t.after_analysis.left_arm_angle_deg.abs() < 0.25);
    assert!(norm_t.after_analysis.right_arm_angle_deg.abs() < 0.25);
    assert!(norm_t.after_analysis.left_knee_bend_deg < 0.25);

    // Normalize T-pose Mixamo rig into canonical 45-deg A-pose.
    let norm_a = normalize_to_pose(
        &t_rig.skeleton,
        &t_rig.ground_truth,
        TargetRestPose::CanonicalAPose { arm_down_deg: 45.0 },
    );
    assert_eq!(norm_a.after_analysis.kind, RestPoseKind::APose);
    assert!((norm_a.after_analysis.left_arm_angle_deg - 45.0).abs() < 0.25);
    assert!((norm_a.after_analysis.right_arm_angle_deg - 45.0).abs() < 0.25);
    assert!(norm_a.residual_arm_error_deg < 0.25);
}

#[test]
fn retarget_round_trip_is_exact_across_proportions_poses_rolls_and_axes() {
    // Source: 1.80m Mixamo T-pose, RH Y-up +Z-fwd
    let src = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "MixamoSource".into(),
        naming: SyntheticNaming::Convention(RigSourceConvention::Mixamo),
        axis: AxisConvention::RightHandedYUpPosZ,
        proportions: SyntheticProportions::standard_adult(),
        include_root: true,
        include_fingers: true,
        ..Default::default()
    });
    let walk = generate_walk_clip(&src, 1.0, 1.6, 30.0);

    let targets = [
        (
            "UE5_Tall_APose_LH_ZUp",
            build_synthetic_humanoid(&SyntheticRigConfig {
                name: "UE5Target".into(),
                naming: SyntheticNaming::UnrealUe5Mannequin,
                axis: AxisConvention::LeftHandedZUpPosY,
                proportions: SyntheticProportions::tall_a_pose_hero(),
                include_root: true,
                include_twist_bones: true,
                include_fingers: true,
                ..Default::default()
            }),
        ),
        (
            "Rigify_Short_APose_RH_ZUp",
            build_synthetic_humanoid(&SyntheticRigConfig {
                name: "RigifyTarget".into(),
                naming: SyntheticNaming::Convention(RigSourceConvention::BlenderRigify),
                axis: AxisConvention::RightHandedZUpNegY,
                proportions: SyntheticProportions::short_stylized(),
                include_root: true,
                include_twist_bones: true,
                include_fingers: true,
                ..Default::default()
            }),
        ),
        (
            "Unity_LH_YUp_ReversedOrder",
            build_synthetic_humanoid(&SyntheticRigConfig {
                name: "UnityTarget".into(),
                naming: SyntheticNaming::Convention(RigSourceConvention::UnityHumanoid),
                axis: AxisConvention::LeftHandedYUpPosZ,
                proportions: SyntheticProportions {
                    height_m: 1.62,
                    arm_down_deg: 20.0,
                    limb_local_roll_deg: 40.0,
                    ..SyntheticProportions::standard_adult()
                },
                include_root: true,
                include_fingers: true,
                reverse_joint_order: true,
                ..Default::default()
            }),
        ),
    ];

    for (label, dst) in targets {
        let fwd = HumanoidRetargeter::new(
            src.skeleton.clone(),
            src.ground_truth.clone(),
            dst.skeleton.clone(),
            dst.ground_truth.clone(),
            RetargetConfig::default(),
        )
        .unwrap();
        let bwd = HumanoidRetargeter::new(
            dst.skeleton.clone(),
            dst.ground_truth.clone(),
            src.skeleton.clone(),
            src.ground_truth.clone(),
            RetargetConfig::default(),
        )
        .unwrap();

        let to_dst = fwd.retarget_clip(&walk);
        let back_to_src = bwd.retarget_clip(&to_dst.clip);

        // Verify bone length preservation on target (target keeps its own arm/leg lengths, not source's).
        let dst_rest_pos = dst
            .skeleton
            .compute_canonical_world_positions(&dst.skeleton.rest_pose());
        let dst_anim_pos = dst
            .skeleton
            .compute_canonical_world_positions(&to_dst.clip.sample_clamped(&dst.skeleton, 0.35));
        let l_u = dst.ground_truth.get(HumanoidBone::LeftUpperArm).unwrap();
        let l_l = dst.ground_truth.get(HumanoidBone::LeftLowerArm).unwrap();
        let rest_len = dst_rest_pos[l_u].distance(dst_rest_pos[l_l]);
        let anim_len = dst_anim_pos[l_u].distance(dst_anim_pos[l_l]);
        assert!(
            (rest_len - anim_len).abs() < 1e-4,
            "{label}: target arm length drifted ({rest_len} vs {anim_len})"
        );

        // Verify rest-pose offset compensation: when source is in its T-pose rest pose,
        // an A-pose target receives a horizontal T-pose arm orientation (NOT stuck 45° down!).
        let rest_retargeted = fwd.retarget_pose(&src.skeleton.rest_pose());
        let dst_t_pos = dst
            .skeleton
            .compute_canonical_world_positions(&rest_retargeted.pose);
        let arm_vec = (dst_t_pos[l_l] - dst_t_pos[l_u]).normalize();
        assert!(
            arm_vec.y.abs() < 0.02,
            "{label}: T-pose source on A-pose target should put target arm horizontal, got {arm_vec:?}"
        );

        // Verify exact round-trip (Source -> Target -> Source) at multiple timestamps.
        for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let p_orig = walk.sample_clamped(&src.skeleton, t);
            let p_rt = back_to_src.clip.sample_clamped(&src.skeleton, t);
            let w_orig = src.skeleton.compute_canonical_world_transforms(&p_orig);
            let w_rt = src.skeleton.compute_canonical_world_transforms(&p_rt);

            for &req in &HumanoidBone::REQUIRED {
                let idx = src.ground_truth.get(req).unwrap();
                let ang_err_deg =
                    quat_angle_between(w_orig[idx].rotation, w_rt[idx].rotation).to_degrees();
                assert!(
                    ang_err_deg < 0.5,
                    "{label} t={t} bone={req:?}: round-trip rotation error {ang_err_deg:.3} deg"
                );
            }

            let root_idx = src.ground_truth.get(HumanoidBone::Root).unwrap();
            let pos_err = w_orig[root_idx]
                .translation
                .distance(w_rt[root_idx].translation);
            assert!(
                pos_err < 2.0e-3,
                "{label} t={t}: round-trip root translation error {pos_err:.5}m"
            );
        }
    }
}

#[test]
fn root_motion_scales_by_leg_length_and_hips_by_hips_height() {
    let src = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "SrcNormal".into(),
        proportions: SyntheticProportions::standard_adult(),
        include_root: false, // Rootless Mixamo style
        ..Default::default()
    });
    let dst = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "DstTall".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        proportions: SyntheticProportions::tall_a_pose_hero(),
        include_root: true, // Rooted UE5 style
        ..Default::default()
    });

    let walk = generate_walk_clip(&src, 1.0, 2.0, 30.0);

    // 1. Extract Mixamo hips XZ onto UE5 Root bone with leg-length scaling + hips-height vertical bob.
    let cfg = RetargetConfig {
        root_motion: RootMotionConfig {
            extract_hips_xz_to_root: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let retargeter = HumanoidRetargeter::new(
        src.skeleton.clone(),
        src.ground_truth.clone(),
        dst.skeleton.clone(),
        dst.ground_truth.clone(),
        cfg,
    )
    .unwrap();

    let expected_leg_ratio = retargeter.leg_length_ratio();
    assert!(
        expected_leg_ratio > 1.25 && expected_leg_ratio < 1.45,
        "tall hero should have >1.25 leg ratio, got {expected_leg_ratio}"
    );

    let out = retargeter.retarget_clip(&walk);
    let end_pose = out.clip.sample_clamped(&dst.skeleton, 1.0);
    let end_canon = dst.skeleton.compute_canonical_world_positions(&end_pose);
    let dst_root = dst.ground_truth.get(HumanoidBone::Root).unwrap();
    let dst_hips = dst.ground_truth.get(HumanoidBone::Hips).unwrap();

    let expected_z = 2.0 * expected_leg_ratio;
    assert!(
        (end_canon[dst_root].z - expected_z).abs() < 0.02,
        "root travel Z={} expected {}",
        end_canon[dst_root].z,
        expected_z
    );
    // Hips should stay centered horizontally over root (XZ delta extracted to root).
    assert!((end_canon[dst_hips].x - end_canon[dst_root].x).abs() < 1e-3);
    assert!((end_canon[dst_hips].z - end_canon[dst_root].z).abs() < 1e-3);

    // Check vertical hip bob scaled by hips_height_ratio at u = 0.125 (where sin(2 * phase) == 1.0, peak bob = -0.03m on source).
    let peak_pose = out.clip.sample_clamped(&dst.skeleton, 0.125);
    let peak_canon = dst.skeleton.compute_canonical_world_positions(&peak_pose);
    let rest_canon = dst
        .skeleton
        .compute_canonical_world_positions(&dst.skeleton.rest_pose());
    let actual_bob_y = peak_canon[dst_hips].y - rest_canon[dst_hips].y;
    let expected_bob_y = -0.03 * retargeter.hips_height_ratio();
    assert!(
        (actual_bob_y - expected_bob_y).abs() < 0.005,
        "hips vertical bob {actual_bob_y:.4} expected {expected_bob_y:.4}"
    );

    // 2. Strip horizontal XZ travel -> root stays at Z=0 while vertical bob remains intact.
    let strip_cfg = RetargetConfig {
        root_motion: RootMotionConfig {
            strip_horizontal_xz: true,
            extract_hips_xz_to_root: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let strip_ret = HumanoidRetargeter::new(
        src.skeleton,
        src.ground_truth,
        dst.skeleton.clone(),
        dst.ground_truth.clone(),
        strip_cfg,
    )
    .unwrap();
    let stripped = strip_ret.retarget_clip(&walk);
    let stripped_end = dst
        .skeleton
        .compute_canonical_world_positions(&stripped.clip.sample_clamped(&dst.skeleton, 1.0));
    assert!(stripped_end[dst_root].z.abs() < 1e-4);
    assert!(stripped_end[dst_hips].z.abs() < 1e-4);
}

#[test]
fn per_chain_overrides_distributed_spine_and_joint_limits() {
    let src = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "Src3Spine".into(),
        naming: SyntheticNaming::Convention(RigSourceConvention::Mixamo),
        ..Default::default()
    });
    let dst = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "Dst5Spine".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        ..Default::default()
    });

    // Source pose: twist spine 40 deg, raise left arm 60 deg, raise right arm 150 deg (extreme).
    let mut pose = src.skeleton.rest_pose();
    let sp = src.ground_truth.get(HumanoidBone::UpperChest).unwrap();
    let la = src.ground_truth.get(HumanoidBone::LeftUpperArm).unwrap();
    let ra = src.ground_truth.get(HumanoidBone::RightUpperArm).unwrap();
    pose.locals[sp].rotation = Quat::from_rotation_y(40.0_f32.to_radians());
    pose.locals[la].rotation = Quat::from_rotation_z(60.0_f32.to_radians());
    pose.locals[ra].rotation = Quat::from_rotation_z(-150.0_f32.to_radians());

    let mut cfg = RetargetConfig {
        auto_normalize_pose: None,
        ..Default::default()
    };
    // Disable LeftArm completely
    cfg.chain_overrides.insert(
        HumanoidChain::LeftArm,
        ChainRetargetConfig {
            enabled: false,
            ..Default::default()
        },
    );
    // Distribute Spine across unmapped UE5 spine_02 / spine_04 vertebrae
    cfg.chain_overrides.insert(
        HumanoidChain::Spine,
        ChainRetargetConfig {
            rotation_mode: ChainRotationMode::DistributedIntermediate,
            ..Default::default()
        },
    );
    // Clamp RightArm tightly to 45 deg max swing via joint limits
    cfg.chain_overrides.insert(
        HumanoidChain::RightArm,
        ChainRetargetConfig {
            enforce_joint_limits: true,
            ..Default::default()
        },
    );
    cfg.target_joint_limits.insert(
        HumanoidBone::RightUpperArm,
        JointLimit::new(45.0, -30.0, 30.0, [-45.0; 3], [45.0; 3]),
    );

    let ret = HumanoidRetargeter::new(
        src.skeleton.clone(),
        src.ground_truth.clone(),
        dst.skeleton.clone(),
        dst.ground_truth.clone(),
        cfg,
    )
    .unwrap();
    let out = ret.retarget_pose(&pose);

    // 1. Disabled LeftArm remains strictly at rest.
    let dst_la = dst.ground_truth.get(HumanoidBone::LeftUpperArm).unwrap();
    assert!(
        quat_angle_between(
            out.pose.locals[dst_la].rotation,
            dst.skeleton.joints[dst_la].rest.rotation
        ) < 1e-5
    );

    // 2. Unmapped spine_04 shares part of the 40-deg yaw AND spine_05 (UpperChest) hits exact 40 deg!
    let s4 = dst.skeleton.find_joint("spine_04").unwrap();
    let s5 = dst.ground_truth.get(HumanoidBone::UpperChest).unwrap();
    let s4_angle = quat_angle_between(
        out.pose.locals[s4].rotation,
        dst.skeleton.joints[s4].rest.rotation,
    )
    .to_degrees();
    assert!(
        s4_angle > 10.0 && s4_angle < 30.0,
        "unmapped spine_04 should share smooth rotation, got {s4_angle:.2} deg"
    );
    let dst_w = dst.skeleton.compute_canonical_world_rotations(&out.pose);
    let src_w = src.skeleton.compute_canonical_world_rotations(&pose);
    assert!(
        quat_angle_between(dst_w[s5], src_w[sp]).to_degrees() < 0.2,
        "UpperChest must still reach exact distal world orientation"
    );

    // 3. RightArm 150-deg swing was clamped down to <= 46 deg by joint limit enforcement.
    let dst_ra = dst.ground_truth.get(HumanoidBone::RightUpperArm).unwrap();
    let ra_delta_deg = quat_angle_between(
        out.pose.locals[dst_ra].rotation,
        dst.skeleton.joints[dst_ra].rest.rotation,
    )
    .to_degrees();
    assert!(
        ra_delta_deg <= 46.0,
        "expected RightUpperArm clamped <= 45 deg, got {ra_delta_deg:.2} deg"
    );
}

#[test]
fn twist_bones_redistribute_forearm_and_upperarm_axial_roll() {
    let src = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "MixamoNoTwist".into(),
        include_twist_bones: false,
        ..Default::default()
    });
    let dst = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "UE5WithTwist".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        include_twist_bones: true,
        ..Default::default()
    });

    let ret = HumanoidRetargeter::new(
        src.skeleton.clone(),
        src.ground_truth.clone(),
        dst.skeleton.clone(),
        dst.ground_truth.clone(),
        RetargetConfig::default(),
    )
    .unwrap();
    assert_eq!(ret.twist_rules().len(), 8);

    // Apply 80 deg forearm pronation (hand twist) and 60 deg upper-arm axial roll on source.
    let clip = generate_arm_twist_clip(&src, 1.0);
    let mut mid_pose = clip.sample_clamped(&src.skeleton, 0.5);
    let src_ua = src.ground_truth.get(HumanoidBone::LeftUpperArm).unwrap();
    let src_la = src.ground_truth.get(HumanoidBone::LeftLowerArm).unwrap();
    let ua_axis = src.skeleton.joints[src_la].rest.translation.normalize();
    mid_pose.locals[src_ua].rotation = (src.skeleton.joints[src_ua].rest.rotation
        * Quat::from_axis_angle(ua_axis, 60.0_f32.to_radians()))
    .normalize();

    let out = ret.retarget_pose(&mid_pose);

    // Check distal-follow lowerarm_twist_01_l gets ~40 deg (0.5 * 80 deg).
    let lat = dst
        .ground_truth
        .get(HumanoidBone::LeftLowerArmTwist)
        .unwrap();
    let hand = dst.ground_truth.get(HumanoidBone::LeftHand).unwrap();
    let forearm_axis = dst.skeleton.joints[hand].rest.translation.normalize();
    let lat_delta =
        out.pose.locals[lat].rotation * dst.skeleton.joints[lat].rest.rotation.conjugate();
    let lat_twist_deg = signed_twist_angle(lat_delta, forearm_axis).to_degrees();
    assert!(
        (lat_twist_deg - 40.0).abs() < 1.5,
        "expected lowerarm_twist_01_l ~40 deg, got {lat_twist_deg:.2} deg"
    );

    // Check proximal-counter upperarm_twist_01_l counter-twists ~-30 deg (-0.5 * 60 deg).
    let uat = dst
        .ground_truth
        .get(HumanoidBone::LeftUpperArmTwist)
        .unwrap();
    let dst_la = dst.ground_truth.get(HumanoidBone::LeftLowerArm).unwrap();
    let uarm_axis = dst.skeleton.joints[dst_la].rest.translation.normalize();
    let uat_delta =
        out.pose.locals[uat].rotation * dst.skeleton.joints[uat].rest.rotation.conjugate();
    let uat_twist_deg = signed_twist_angle(uat_delta, uarm_axis).to_degrees();
    assert!(
        (uat_twist_deg + 30.0).abs() < 1.5,
        "expected upperarm_twist_01_l ~-30 deg counter-twist, got {uat_twist_deg:.2} deg"
    );
}

#[test]
fn foot_lock_hints_and_ik_descriptor_match_aether_ik_contract() {
    let src = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "WalkSrc".into(),
        ..Default::default()
    });
    let dst = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "WalkDst".into(),
        proportions: SyntheticProportions::tall_a_pose_hero(),
        ..Default::default()
    });

    // Build a clip where left foot stands planted during first half and lifts high during second half.
    let mut clip = RigClip::new("step_test", 1.0);
    let l_hip = src.ground_truth.get(HumanoidBone::LeftUpperLeg).unwrap();
    let l_knee = src.ground_truth.get(HumanoidBone::LeftLowerLeg).unwrap();
    let times: Vec<f32> = (0..=20).map(|i| i as f32 * 0.05).collect();
    let mut hip_rots = Vec::new();
    let mut knee_rots = Vec::new();
    for &t in &times {
        if t <= 0.45 {
            // Planted flat on ground, zero motion.
            hip_rots.push(src.skeleton.joints[l_hip].rest.rotation);
            knee_rots.push(src.skeleton.joints[l_knee].rest.rotation);
        } else {
            // Swing phase: lift thigh & bend knee sharply so foot lifts > 0.20 m off ground.
            let lift = (((t - 0.45) / 0.55) * std::f32::consts::PI).sin().max(0.0);
            hip_rots.push(
                Quat::from_rotation_x(-0.95 * lift) * src.skeleton.joints[l_hip].rest.rotation,
            );
            knee_rots.push(
                Quat::from_rotation_x(1.65 * lift) * src.skeleton.joints[l_knee].rest.rotation,
            );
        }
    }
    clip.track_mut(l_hip).rotation_times = times.clone();
    clip.track_mut(l_hip).rotations = hip_rots;
    clip.track_mut(l_knee).rotation_times = times.clone();
    clip.track_mut(l_knee).rotations = knee_rots;
    clip.curves.push(ScalarCurve::new(
        "morph:smile",
        vec![0.0, 1.0],
        vec![0.2, 0.9],
    ));

    let ret = HumanoidRetargeter::new(
        src.skeleton,
        src.ground_truth,
        dst.skeleton.clone(),
        dst.ground_truth.clone(),
        RetargetConfig::default(),
    )
    .unwrap();
    let out = ret.retarget_clip(&clip);

    let fl = out.foot_locks.as_ref().expect("foot locks enabled");
    assert_eq!(fl.times.len(), 21);
    assert_eq!(fl.left.len(), 21);
    assert_eq!(fl.right.len(), 21);

    // Standing frames (t = 0.05..0.40): left foot planted & locked (`plant_weight >= 0.85`).
    assert!(fl.left[3].locked);
    assert!(fl.left[3].plant_weight >= 0.85);
    assert_eq!(fl.left[3].side, FootSide::Left);

    // Peak swing frame (around t = 0.75, index 15): left foot lifted & unlocked (`plant_weight < 0.25`).
    assert!(!fl.left[15].locked);
    assert!(fl.left[15].plant_weight < 0.25);
    assert!(fl.left[15].height_above_ground_m > 0.12);

    // Verify scalar curves were emitted (`foot_lock_l`, `foot_lock_r`) AND source `morph:smile` preserved.
    assert!(out.clip.curve("foot_lock_l").is_some());
    assert!(out.clip.curve("foot_lock_r").is_some());
    let smile = out.clip.curve("morph:smile").unwrap();
    assert!((smile.sample(0.5) - 0.55).abs() < 1e-4);

    // Verify FootIkRigDescriptor builds cleanly for `aether-ik`.
    let desc = build_foot_ik_descriptor(&dst.skeleton, &dst.ground_truth).unwrap();
    assert_eq!(
        desc.pelvis_joint,
        dst.ground_truth.get(HumanoidBone::Hips).unwrap()
    );
    assert_eq!(desc.legs.len(), 2);
    assert!(desc.legs[0].ankle_height_m > 0.04);
    assert!(desc.legs[0].foot_length_m > 0.12);
    assert!(desc.legs[0].toe_joint.is_some());
}

#[test]
fn custom_clip_source_and_sink_traits_retarget_identically_to_rig_clip() {
    /// Minimal stand-in simulating an external engine clip type (`aether_core::AnimationClip` / `AuthoredClip`).
    struct EngineClipAdapter {
        inner: RigClip,
    }
    impl ClipSource for EngineClipAdapter {
        fn clip_name(&self) -> &str {
            &self.inner.name
        }
        fn duration(&self) -> f32 {
            self.inner.duration
        }
        fn sample_pose(&self, skeleton: &RigSkeleton, time: f32, out: &mut RigPose) {
            self.inner.sample_pose(skeleton, time, out);
        }
        fn keyframe_times(&self) -> Option<Vec<f32>> {
            self.inner.keyframe_times()
        }
        fn scalar_curves(&self) -> Vec<ScalarCurve> {
            self.inner.scalar_curves()
        }
    }

    #[derive(Default)]
    struct EngineSinkAdapter {
        name: String,
        duration: f32,
        rot_tracks: usize,
        tr_tracks: usize,
        curves: Vec<ScalarCurve>,
    }
    impl ClipSink for EngineSinkAdapter {
        type Output = Self;
        fn begin_clip(&mut self, name: &str, duration: f32, _target: &RigSkeleton) {
            self.name = name.to_string();
            self.duration = duration;
        }
        fn push_translation_track(&mut self, _j: usize, _t: Vec<f32>, _v: Vec<Vec3>) {
            self.tr_tracks += 1;
        }
        fn push_rotation_track(&mut self, _j: usize, _t: Vec<f32>, _v: Vec<Quat>) {
            self.rot_tracks += 1;
        }
        fn push_scale_track(&mut self, _j: usize, _t: Vec<f32>, _v: Vec<Vec3>) {}
        fn push_scalar_curve(&mut self, curve: ScalarCurve) {
            self.curves.push(curve);
        }
        fn finish(self) -> Self::Output {
            self
        }
    }

    let src = build_synthetic_humanoid(&SyntheticRigConfig::default());
    let dst = build_synthetic_humanoid(&SyntheticRigConfig {
        proportions: SyntheticProportions::short_stylized(),
        ..Default::default()
    });
    let walk = generate_walk_clip(&src, 1.0, 1.4, 20.0);

    let ret = HumanoidRetargeter::new(
        src.skeleton,
        src.ground_truth,
        dst.skeleton,
        dst.ground_truth,
        RetargetConfig::default(),
    )
    .unwrap();

    let direct = ret.retarget_clip(&walk);
    let via_trait = ret.retarget_clip_into(
        &EngineClipAdapter { inner: walk },
        EngineSinkAdapter::default(),
    );

    assert_eq!(via_trait.clip.name, direct.clip.name);
    assert_eq!(via_trait.clip.duration, direct.clip.duration);
    assert!(via_trait.clip.rot_tracks >= 15);
    assert!(via_trait.clip.tr_tracks >= 1);
    assert_eq!(via_trait.clip.curves.len(), direct.clip.curves.len());
    assert_eq!(via_trait.root_motion, direct.root_motion);
}

#[test]
fn validator_emits_all_coded_rig_errors_and_warnings() {
    let vcfg = ValidatorConfig::default();

    // AE-RIG-0001: Empty skeleton
    let empty = RigSkeleton::new("Empty", Vec::new());
    let r = validate_skeleton(&empty, &HumanoidMapping::new(), None, None, None, &vcfg);
    assert!(!r.is_ok() && r.has_code("AE-RIG-0001"));

    // AE-RIG-0002 (duplicate name), AE-RIG-0003 (invalid parent), AE-RIG-0004 (cycle)
    let broken_topo = RigSkeleton::new(
        "BrokenTopo",
        vec![
            Joint::new("dup", Some(1), Transform::IDENTITY),
            Joint::new("dup", Some(0), Transform::IDENTITY),
            Joint::new("bad_parent", Some(99), Transform::IDENTITY),
        ],
    );
    let r = validate_skeleton(
        &broken_topo,
        &HumanoidMapping::new(),
        None,
        None,
        None,
        &vcfg,
    );
    assert!(!r.is_ok());
    assert!(r.has_code("AE-RIG-0002"));
    assert!(r.has_code("AE-RIG-0003"));
    assert!(r.has_code("AE-RIG-0004"));
    assert!(r.has_code("AE-RIG-0005")); // missing required bones

    // AE-RIG-0006 (bad hierarchy) & AE-RIG-0007 (duplicate mapping)
    let mut rig = build_synthetic_humanoid(&SyntheticRigConfig::default());
    let hand_l = rig.ground_truth.get(HumanoidBone::LeftHand).unwrap();
    let hips = rig.ground_truth.get(HumanoidBone::Hips).unwrap();
    rig.skeleton.joints[hand_l].parent = Some(hips); // Detach hand from forearm directly onto hips!
    rig.skeleton.rebuild_topology();
    let mut dup_map = rig.ground_truth.clone();
    dup_map.insert(HumanoidBone::Jaw, hand_l); // Map Jaw onto same joint as LeftHand
    let r = validate_skeleton(&rig.skeleton, &dup_map, None, Some(0.42), None, &vcfg);
    assert!(!r.is_ok());
    assert!(r.has_code("AE-RIG-0006"));
    assert!(r.has_code("AE-RIG-0007"));
    assert!(r.has_code("AE-RIG-0018")); // low mapping confidence 0.42 < 0.75

    // AE-RIG-0008 (NaN), AE-RIG-0009 (zero scale), AE-RIG-0010 (mirrored scale),
    // AE-RIG-0011 (non-uniform scale), AE-RIG-0012 (unnormalized rotation)
    let mut bad_xform = build_synthetic_humanoid(&SyntheticRigConfig::default());
    bad_xform.skeleton.joints[0].rest.translation.x = f32::NAN;
    bad_xform.skeleton.joints[1].rest.scale = Vec3::new(1.0, 0.0, 1.0);
    bad_xform.skeleton.joints[2].rest.scale = Vec3::new(-1.0, 1.0, 1.0);
    bad_xform.skeleton.joints[3].rest.scale = Vec3::new(1.0, 1.5, 1.0);
    bad_xform.skeleton.joints[4].rest.rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 2.5);
    let r = validate_skeleton(
        &bad_xform.skeleton,
        &bad_xform.ground_truth,
        None,
        None,
        None,
        &vcfg,
    );
    assert!(!r.is_ok());
    assert!(r.has_code("AE-RIG-0008"));
    assert!(r.has_code("AE-RIG-0009"));
    assert!(r.has_code("AE-RIG-0010"));
    assert!(r.has_code("AE-RIG-0011"));
    assert!(r.has_code("AE-RIG-0012"));

    // AE-RIG-0013 (insane rest pose) & AE-RIG-0014 (bad bone-length ratios)
    let mut bad_pose = build_synthetic_humanoid(&SyntheticRigConfig {
        proportions: SyntheticProportions {
            height_m: 9.5,       // Giant height > 4.0m -> AE-RIG-0014
            knee_bend_deg: 65.0, // Extreme rest bend > 45 deg -> AE-RIG-0013
            ..SyntheticProportions::standard_adult()
        },
        ..Default::default()
    });
    let head = bad_pose.ground_truth.get(HumanoidBone::Head).unwrap();
    bad_pose.skeleton.joints[head].rest.translation.y = -20.0; // Head below hips -> AE-RIG-0013
    let r = validate_skeleton(
        &bad_pose.skeleton,
        &bad_pose.ground_truth,
        None,
        None,
        None,
        &vcfg,
    );
    assert!(r.has_code("AE-RIG-0013"));
    assert!(r.has_code("AE-RIG-0014"));

    // AE-RIG-0015 (invalid joint limit), AE-RIG-0016 (rest outside limit), AE-RIG-0020 (invalid twist)
    let bent_rig = build_synthetic_humanoid(&SyntheticRigConfig {
        proportions: SyntheticProportions {
            knee_bend_deg: 30.0,
            ..SyntheticProportions::standard_adult()
        },
        ..Default::default()
    });
    let auto = auto_map_humanoid(&bent_rig.skeleton, &AutoMapOptions::default());
    let mut prof = RigProfile::from_auto_map(&bent_rig.skeleton, &auto);
    prof.joint_limits.insert(
        HumanoidBone::Head,
        JointLimit::new(220.0, 50.0, -50.0, [0.0; 3], [0.0; 3]), // invalid!
    );
    prof.joint_limits.insert(
        HumanoidBone::LeftLowerLeg,
        JointLimit::new(10.0, -20.0, 20.0, [-10.0; 3], [10.0; 3]), // rest knee bend 30 > 10!
    );
    prof.twist_bones.push(TwistBoneProfile {
        twist_bone: "nonexistent_twist".into(),
        driver_bone: "also_missing".into(),
        local_twist_axis: Vec3::ZERO,
        weight: 5.0,
        mode: TwistMode::DistalFollow,
    });
    let r = validate_skeleton(
        &bent_rig.skeleton,
        &bent_rig.ground_truth,
        Some(&prof),
        None,
        None,
        &vcfg,
    );
    assert!(!r.is_ok());
    assert!(r.has_code("AE-RIG-0015"));
    assert!(r.has_code("AE-RIG-0016"));
    assert!(r.has_code("AE-RIG-0020"));

    // Verify machine-readable report round-trips cleanly through serde_json (including aether.diag.v1 contract).
    let json = r.to_json_pretty().unwrap();
    let parsed: aether_rig::RigValidationReport = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, r);

    // AE-RIG-0017: Excessive bones (> max_bones)
    let mut huge = build_synthetic_humanoid(&SyntheticRigConfig::default());
    for i in 0..260 {
        huge.skeleton.joints.push(Joint::new(
            format!("Extra_{i}"),
            Some(0),
            Transform::IDENTITY,
        ));
    }
    huge.skeleton.rebuild_topology();
    let r = validate_skeleton(&huge.skeleton, &huge.ground_truth, None, None, None, &vcfg);
    assert!(r.has_code("AE-RIG-0017"));

    // AE-RIG-0019: Unsupported RigProfile JSON schema
    let bad_schema = serde_json::json!({
        "schema": "aether.rig.profile.v999",
        "name": "Bad",
        "source_convention": "canonical",
        "axis": "right_handed_y_up_pos_z",
        "mapping": {},
        "pose": { "detected_kind": "t_pose", "normalize_target": null, "joint_overrides": {} },
        "joint_limits": {},
        "twist_bones": [],
        "chain_overrides": {},
        "root_motion": RootMotionConfig::default(),
        "foot_lock": aether_rig::FootLockConfig::default(),
    })
    .to_string();
    let err = RigProfile::from_json_str(&bad_schema).unwrap_err();
    assert_eq!(err.code, "AE-RIG-0019");
}

#[test]
fn rig_profile_json_round_trip_and_determinism() {
    let rig_a = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "MannyUE5".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        axis: AxisConvention::LeftHandedZUpPosY,
        proportions: SyntheticProportions::tall_a_pose_hero(),
        include_root: true,
        include_twist_bones: true,
        include_fingers: true,
        reverse_joint_order: false,
        ..Default::default()
    });
    let rig_a_reordered = build_synthetic_humanoid(&SyntheticRigConfig {
        name: "MannyUE5".into(),
        naming: SyntheticNaming::UnrealUe5Mannequin,
        axis: AxisConvention::LeftHandedZUpPosY,
        proportions: SyntheticProportions::tall_a_pose_hero(),
        include_root: true,
        include_twist_bones: true,
        include_fingers: true,
        reverse_joint_order: true,
        ..Default::default()
    });

    let auto1 = auto_map_humanoid(&rig_a.skeleton, &AutoMapOptions::default());
    let auto2 = auto_map_humanoid(&rig_a.skeleton, &AutoMapOptions::default());
    assert_eq!(auto1, auto2);

    let prof = RigProfile::from_auto_map(&rig_a.skeleton, &auto1);
    assert_eq!(prof.schema, RIG_PROFILE_SCHEMA);
    let json1 = prof.to_json_pretty().unwrap();
    let json2 = RigProfile::from_auto_map(&rig_a.skeleton, &auto2)
        .to_json_pretty()
        .unwrap();
    assert_eq!(
        json1, json2,
        "JSON profile serialization must be byte-exact deterministic"
    );

    let parsed = RigProfile::from_json_str(&json1).unwrap();
    assert_eq!(parsed, prof);

    // Resolve name-keyed profile against joint-order-reversed skeleton.
    let (resolved_map, unresolved) = parsed.resolve_mapping(&rig_a_reordered.skeleton);
    assert!(unresolved.is_empty());
    assert_eq!(resolved_map, rig_a_reordered.ground_truth);
    assert_eq!(
        parsed.resolve_twist_rules(&rig_a_reordered.skeleton).len(),
        8
    );

    // Verify end-to-end retargeting determinism.
    let src = build_synthetic_humanoid(&SyntheticRigConfig::default());
    let walk = generate_walk_clip(&src, 1.0, 1.5, 30.0);
    let cfg = parsed.to_target_retarget_config(&rig_a_reordered.skeleton);

    let r1 = HumanoidRetargeter::new(
        src.skeleton.clone(),
        src.ground_truth.clone(),
        rig_a_reordered.skeleton.clone(),
        resolved_map.clone(),
        cfg.clone(),
    )
    .unwrap()
    .retarget_clip(&walk);

    let r2 = HumanoidRetargeter::new(
        src.skeleton,
        src.ground_truth,
        rig_a_reordered.skeleton,
        resolved_map,
        cfg,
    )
    .unwrap()
    .retarget_clip(&walk);

    assert_eq!(r1, r2, "retarget output must be bit-exact deterministic");
}

#[test]
fn axis_convention_basis_conjugation_and_swing_twist_math_are_exact() {
    use aether_rig::{rotation_arc_safe, swing_twist_decomposition, SignedAxis};

    let conventions = [
        AxisConvention::RightHandedYUpPosZ,
        AxisConvention::RightHandedYUpNegZ,
        AxisConvention::RightHandedZUpNegY,
        AxisConvention::RightHandedZUpPosY,
        AxisConvention::LeftHandedYUpPosZ,
        AxisConvention::LeftHandedZUpPosY,
        AxisConvention::LeftHandedZUpPosX,
        AxisConvention::Custom {
            up: SignedAxis::PosZ,
            forward: SignedAxis::PosX,
            right_handed: true,
        },
    ];

    let q1 = Quat::from_euler(glam::EulerRot::XYZ, 0.4, -0.7, 0.3).normalize();
    let q2 = Quat::from_euler(glam::EulerRot::XYZ, -0.5, 0.2, 0.9).normalize();
    let v = Vec3::new(0.3, -1.2, 0.7);

    for conv in conventions {
        // Round-trip point & quaternion
        let v_back = conv.point_from_canonical(conv.point_to_canonical(v));
        assert!(
            v_back.distance(v) < 1e-5,
            "{conv:?}: point round-trip failed"
        );
        let q_back = conv.quat_from_canonical(conv.quat_to_canonical(q1));
        assert!(
            quat_angle_between(q_back, q1) < 1e-5,
            "{conv:?}: quat round-trip failed"
        );

        // Homomorphism: canon(q1 * q2) == canon(q1) * canon(q2)
        let lhs = conv.quat_to_canonical((q1 * q2).normalize());
        let rhs = (conv.quat_to_canonical(q1) * conv.quat_to_canonical(q2)).normalize();
        assert!(
            quat_angle_between(lhs, rhs) < 1e-4,
            "{conv:?}: basis conjugation must be SO(3) homomorphism"
        );

        // Action equivariance: canon(q1 * v) == canon(q1) * canon(v)
        let lhs_v = conv.point_to_canonical(q1 * v);
        let rhs_v = conv.quat_to_canonical(q1) * conv.point_to_canonical(v);
        assert!(
            lhs_v.distance(rhs_v) < 1e-4,
            "{conv:?}: vector action equivariance failed"
        );
    }

    // Swing-twist exact reconstruction + signed twist recovery
    let axis = Vec3::new(0.2, 0.9, -0.3).normalize();
    let (swing, twist) = swing_twist_decomposition(q1, axis);
    let recon = (swing * twist).normalize();
    assert!(quat_angle_between(recon, q1) < 1e-5);
    let pure_twist = Quat::from_axis_angle(axis, -0.85);
    let recovered = signed_twist_angle(pure_twist, axis);
    assert!((recovered + 0.85).abs() < 1e-4);

    // Anti-parallel 180-deg rotation arc never produces NaN
    let flip = rotation_arc_safe(Vec3::Y, Vec3::NEG_Y);
    assert!(flip.is_finite());
    assert!((flip * Vec3::Y).distance(Vec3::NEG_Y) < 1e-5);
}

#[test]
fn detects_edge_rest_poses_vrm0_fuzzy_names_and_retarget_errors() {
    use aether_rig::{lookup_bone_alias, RetargetError, SkeletonSource};

    // Edge rest pose classifications: ArmsRaised, ArmsDown, Asymmetric, Unknown
    let raised = build_synthetic_humanoid(&SyntheticRigConfig {
        proportions: SyntheticProportions {
            arm_down_deg: -30.0,
            ..SyntheticProportions::standard_adult()
        },
        ..Default::default()
    });
    assert_eq!(
        analyze_rest_pose(&raised.skeleton, &raised.ground_truth).kind,
        RestPoseKind::ArmsRaised
    );

    let down = build_synthetic_humanoid(&SyntheticRigConfig {
        proportions: SyntheticProportions {
            arm_down_deg: 75.0,
            ..SyntheticProportions::standard_adult()
        },
        ..Default::default()
    });
    assert_eq!(
        analyze_rest_pose(&down.skeleton, &down.ground_truth).kind,
        RestPoseKind::ArmsDown
    );

    let mut asym = build_synthetic_humanoid(&SyntheticRigConfig::default());
    let r_ua = asym.ground_truth.get(HumanoidBone::RightUpperArm).unwrap();
    asym.skeleton.joints[r_ua].rest.rotation = Quat::from_rotation_z(45.0_f32.to_radians());
    assert_eq!(
        analyze_rest_pose(&asym.skeleton, &asym.ground_truth).kind,
        RestPoseKind::Asymmetric
    );

    assert_eq!(
        analyze_rest_pose(&raised.skeleton, &HumanoidMapping::new()).kind,
        RestPoseKind::Unknown
    );

    // VRM 0.x J_Bip naming & custom fuzzy anatomical names
    assert_eq!(
        lookup_bone_alias("J_Bip_L_UpperArm", Some(RigSourceConvention::Vrm))
            .unwrap()
            .bone,
        HumanoidBone::LeftUpperArm
    );
    assert_eq!(
        lookup_bone_alias("J_Bip_R_Index2", Some(RigSourceConvention::Vrm))
            .unwrap()
            .bone,
        HumanoidBone::RightIndexIntermediate
    );
    assert_eq!(
        lookup_bone_alias("Bip01_L_Humerus", None).unwrap().bone,
        HumanoidBone::LeftUpperArm
    );
    assert_eq!(
        lookup_bone_alias("R_Tibia", None).unwrap().bone,
        HumanoidBone::RightLowerLeg
    );

    // RetargetError cases
    let empty = RigSkeleton::new("Empty", Vec::new());
    let valid = build_synthetic_humanoid(&SyntheticRigConfig::default());
    assert_eq!(
        HumanoidRetargeter::new(
            empty.clone(),
            HumanoidMapping::new(),
            valid.skeleton.clone(),
            valid.ground_truth.clone(),
            RetargetConfig::default(),
        )
        .unwrap_err(),
        RetargetError::EmptySkeleton("source")
    );
    assert_eq!(
        HumanoidRetargeter::new(
            valid.skeleton.clone(),
            HumanoidMapping::new(),
            valid.skeleton.clone(),
            valid.ground_truth.clone(),
            RetargetConfig::default(),
        )
        .unwrap_err(),
        RetargetError::MissingSourceHips
    );
    assert_eq!(
        HumanoidRetargeter::new(
            valid.skeleton.clone(),
            valid.ground_truth.clone(),
            valid.skeleton.clone(),
            HumanoidMapping::new(),
            RetargetConfig::default(),
        )
        .unwrap_err(),
        RetargetError::MissingTargetHips
    );

    // SkeletonSource adapter trait round-trip
    struct CustomEngineSkeleton<'a>(&'a RigSkeleton);
    impl SkeletonSource for CustomEngineSkeleton<'_> {
        fn skeleton_name(&self) -> &str {
            &self.0.name
        }
        fn axis_convention(&self) -> AxisConvention {
            self.0.axis
        }
        fn joint_count(&self) -> usize {
            self.0.len()
        }
        fn joint_name(&self, index: usize) -> &str {
            &self.0.joints[index].name
        }
        fn joint_parent(&self, index: usize) -> Option<usize> {
            self.0.joints[index].parent
        }
        fn joint_rest_transform(&self, index: usize) -> Transform {
            self.0.joints[index].rest
        }
    }
    let adapted = CustomEngineSkeleton(&valid.skeleton).to_rig_skeleton();
    assert_eq!(adapted, valid.skeleton);
}
