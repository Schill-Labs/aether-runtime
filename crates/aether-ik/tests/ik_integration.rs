use aether_ik::{
    diag_codes, export_world_bones, read_aos_pose, solve_chain_ik, solve_two_bone_ik,
    validate_stage_order, write_aos_pose, write_driven_world_rotations_to_pose,
    AnimGraphPoseSource, AnimIkJigglePipeline, ChainSolverKind, ChainTarget, ClosureRaycaster,
    FlatGround, FootIkConfig, FootIkInput, FootIkSolver, FootInput, FootLimbConfig, FootLockConfig,
    GroundRay, GroundRaycaster, IkChain, IkJoint, IkPass, IkPassTargets, IkSkeleton, JiggleEnv,
    JointConstraint, LookAtBone, LookAtConfig, LookAtLimits, LookAtSolver, LookAtTarget,
    PipelineStage, PoleTarget, Pose, SaccadeConfig, SecondaryMotionStage, SkeletonBuilder,
    SlopedGround, SoaPoseView, StaircaseGround, StepGround, Transform, TwistBoneBinding,
    TwistSource, TwoBoneLimb, TwoBoneTarget, WorldBone, WorldPose,
};
use glam::{Quat, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};

/// Build a canonical humanoid skeleton with pelvis, spine/chest/neck/head, eyes,
/// arms (with forearm twist), legs, and a 4-segment tail.
struct HumanoidRig {
    skeleton: IkSkeleton,
    pelvis: usize,
    spine: usize,
    chest: usize,
    neck: usize,
    head: usize,
    left_eye: usize,
    right_eye: usize,
    ponytail: usize,
    left_hip: usize,
    left_knee: usize,
    left_ankle: usize,
    right_hip: usize,
    right_knee: usize,
    right_ankle: usize,
    left_shoulder: usize,
    left_elbow: usize,
    left_forearm_twist: usize,
    left_hand: usize,
    tail: Vec<usize>,
}

fn build_humanoid_rig() -> HumanoidRig {
    let mut b = SkeletonBuilder::new();
    // Pelvis sits at y = 0.90 m; hip at y = 0.85, slight natural standing knee bend (knee at +0.16 Z)
    // so thigh ≈ 0.431 m, shin ≈ 0.412 m (total reach ≈ 0.843 m vs standing hip-to-ankle 0.77 m = 91%).
    let pelvis = b.add_joint(
        "Pelvis",
        None,
        Transform::from_translation(Vec3::new(0.0, 0.90, 0.0)),
    );
    let spine = b.add_joint(
        "Spine",
        Some(pelvis),
        Transform::from_translation(Vec3::new(0.0, 0.14, 0.0)),
    );
    let chest = b.add_joint(
        "Chest",
        Some(spine),
        Transform::from_translation(Vec3::new(0.0, 0.22, 0.0)),
    );
    let neck = b.add_joint(
        "Neck",
        Some(chest),
        Transform::from_translation(Vec3::new(0.0, 0.20, 0.0)),
    );
    let head = b.add_joint(
        "Head",
        Some(neck),
        Transform::from_translation(Vec3::new(0.0, 0.12, 0.0)),
    );
    let left_eye = b.add_joint(
        "LeftEye",
        Some(head),
        Transform::from_translation(Vec3::new(0.032, 0.06, 0.08)),
    );
    let right_eye = b.add_joint(
        "RightEye",
        Some(head),
        Transform::from_translation(Vec3::new(-0.032, 0.06, 0.08)),
    );
    let ponytail = b.add_joint(
        "Ponytail",
        Some(head),
        Transform::from_translation(Vec3::new(0.0, 0.04, -0.14)),
    );

    // Left leg: hip at (+0.11, -0.05, 0) -> y = 0.85, knee (0, -0.40, +0.16) -> y = 0.45, ankle (0, -0.37, -0.16) -> y = 0.08
    let left_hip = b.add_joint(
        "LeftHip",
        Some(pelvis),
        Transform::from_translation(Vec3::new(0.11, -0.05, 0.0)),
    );
    let left_knee = b.add_joint(
        "LeftKnee",
        Some(left_hip),
        Transform::from_translation(Vec3::new(0.0, -0.40, 0.16)),
    );
    let left_ankle = b.add_joint(
        "LeftAnkle",
        Some(left_knee),
        Transform::from_translation(Vec3::new(0.0, -0.37, -0.16)),
    );

    // Right leg: mirror on -X
    let right_hip = b.add_joint(
        "RightHip",
        Some(pelvis),
        Transform::from_translation(Vec3::new(-0.11, -0.05, 0.0)),
    );
    let right_knee = b.add_joint(
        "RightKnee",
        Some(right_hip),
        Transform::from_translation(Vec3::new(0.0, -0.40, 0.16)),
    );
    let right_ankle = b.add_joint(
        "RightAnkle",
        Some(right_knee),
        Transform::from_translation(Vec3::new(0.0, -0.37, -0.16)),
    );

    // Left arm pointing along +X (tests non-Y rest bone axis!)
    let left_shoulder = b.add_joint(
        "LeftShoulder",
        Some(chest),
        Transform::from_translation(Vec3::new(0.18, 0.15, 0.0)),
    );
    let left_elbow = b.add_joint(
        "LeftElbow",
        Some(left_shoulder),
        Transform::from_translation(Vec3::new(0.30, 0.0, 0.0)),
    );
    let left_forearm_twist = b.add_joint(
        "LeftForearmTwist",
        Some(left_elbow),
        Transform::from_translation(Vec3::new(0.14, 0.0, 0.0)),
    );
    let left_hand = b.add_joint(
        "LeftHand",
        Some(left_forearm_twist),
        Transform::from_translation(Vec3::new(0.14, 0.0, 0.0)),
    );

    // 5-joint tail extending along -Z from pelvis
    let t0 = b.add_joint(
        "Tail0",
        Some(pelvis),
        Transform::from_translation(Vec3::new(0.0, -0.02, -0.15)),
    );
    let t1 = b.add_joint(
        "Tail1",
        Some(t0),
        Transform::from_translation(Vec3::new(0.0, 0.0, -0.22)),
    );
    let t2 = b.add_joint(
        "Tail2",
        Some(t1),
        Transform::from_translation(Vec3::new(0.0, 0.0, -0.22)),
    );
    let t3 = b.add_joint(
        "Tail3",
        Some(t2),
        Transform::from_translation(Vec3::new(0.0, 0.0, -0.22)),
    );
    let t4 = b.add_joint(
        "Tail4",
        Some(t3),
        Transform::from_translation(Vec3::new(0.0, 0.0, -0.22)),
    );

    let skeleton = b.build().expect("valid humanoid skeleton");
    HumanoidRig {
        skeleton,
        pelvis,
        spine,
        chest,
        neck,
        head,
        left_eye,
        right_eye,
        ponytail,
        left_hip,
        left_knee,
        left_ankle,
        right_hip,
        right_knee,
        right_ankle,
        left_shoulder,
        left_elbow,
        left_forearm_twist,
        left_hand,
        tail: vec![t0, t1, t2, t3, t4],
    }
}

fn build_chain_skeleton(segments: usize, seg_len: f32, axis: Vec3) -> (IkSkeleton, Vec<usize>) {
    let mut b = SkeletonBuilder::new();
    let mut ids = Vec::with_capacity(segments + 1);
    let root = b.add_joint("Root", None, Transform::IDENTITY);
    ids.push(root);
    let mut parent = root;
    for i in 1..=segments {
        let j = b.add_joint(
            format!("Bone{i}"),
            Some(parent),
            Transform::from_translation(axis * seg_len),
        );
        ids.push(j);
        parent = j;
    }
    (b.build().expect("valid chain skeleton"), ids)
}

// ============================================================================
// 1. Skeleton Topology, Validation & Adapters
// ============================================================================

#[test]
fn skeleton_handles_out_of_order_gltf_joints_and_rejects_cycles() {
    // Child index 0 has parent index 2, index 1 has parent 2, root is index 2.
    let joints = vec![
        IkJoint::new(
            "Tip",
            Some(1),
            Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        ),
        IkJoint::new(
            "Mid",
            Some(2),
            Transform::from_translation(Vec3::new(0.0, 1.0, 0.0)),
        ),
        IkJoint::new(
            "Root",
            None,
            Transform::from_translation(Vec3::new(1.0, 2.0, 3.0)),
        ),
    ];
    let skel = IkSkeleton::new(joints).expect("out-of-order skeleton should succeed");
    assert_eq!(skel.topo_order(), &[2, 1, 0]);

    let pose = skel.rest_pose();
    let mut wp = WorldPose::new(skel.len());
    wp.compute_from_pose(&skel, &pose);
    assert!((wp.position(2) - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-6);
    assert!((wp.position(1) - Vec3::new(1.0, 3.0, 3.0)).length() < 1e-6);
    assert!((wp.position(0) - Vec3::new(1.0, 4.0, 3.0)).length() < 1e-6);

    // Cycle detection (0 -> 1 -> 0)
    let cycle_joints = vec![
        IkJoint::new("A", Some(1), Transform::IDENTITY),
        IkJoint::new("B", Some(0), Transform::IDENTITY),
    ];
    let err = IkSkeleton::new(cycle_joints).unwrap_err();
    assert_eq!(err.code, diag_codes::SKELETON_CYCLE);

    // Out-of-range parent
    let bad_parent = vec![IkJoint::new("A", Some(5), Transform::IDENTITY)];
    let err = IkSkeleton::new(bad_parent).unwrap_err();
    assert_eq!(err.code, diag_codes::JOINT_OUT_OF_RANGE);
}

#[test]
fn aos_soa_and_jiggle_adapters_roundtrip_cleanly() {
    let rig = build_humanoid_rig();
    let n = rig.skeleton.len();

    // AoS adapter roundtrip
    #[derive(Clone, Copy)]
    struct MockJointPose {
        t: Vec3,
        r: Quat,
        s: Vec3,
    }
    let mut aos: Vec<MockJointPose> = rig
        .skeleton
        .rest_pose()
        .locals
        .iter()
        .map(|tf| MockJointPose {
            t: tf.translation,
            r: tf.rotation,
            s: tf.scale,
        })
        .collect();
    aos[rig.head].r = Quat::from_rotation_y(0.4);

    let mut pose = Pose::default();
    read_aos_pose(&aos, &mut pose, |m| Transform::from_trs(m.t, m.r, m.s));
    assert!(
        pose.locals[rig.head]
            .rotation
            .angle_between(Quat::from_rotation_y(0.4))
            < 1e-6
    );

    pose.locals[rig.neck].rotation = Quat::from_rotation_x(-0.2);
    write_aos_pose(&pose, &mut aos, |slot, tf| {
        slot.t = tf.translation;
        slot.r = tf.rotation;
        slot.s = tf.scale;
    });
    assert!(aos[rig.neck].r.angle_between(Quat::from_rotation_x(-0.2)) < 1e-6);

    // SoA adapter roundtrip
    let mut t_buf: Vec<Vec3> = pose.locals.iter().map(|l| l.translation).collect();
    let mut r_buf: Vec<Quat> = pose.locals.iter().map(|l| l.rotation).collect();
    let mut s_buf: Vec<Vec3> = pose.locals.iter().map(|l| l.scale).collect();
    let mut soa = SoaPoseView {
        translations: &mut t_buf,
        rotations: &mut r_buf,
        scales: &mut s_buf,
    };
    let mut pose2 = Pose::default();
    soa.read_into_pose(&mut pose2);
    assert_eq!(pose, pose2);
    pose2.locals[rig.spine].rotation = Quat::from_rotation_z(0.15);
    soa.write_from_pose(&pose2);
    assert!(soa.rotations[rig.spine].angle_between(Quat::from_rotation_z(0.15)) < 1e-6);

    // WorldBone export & jiggle local writeback
    let mut wp = WorldPose::new(n);
    wp.compute_from_pose(&rig.skeleton, &pose);
    let mut world_bones = Vec::new();
    export_world_bones(&wp, &mut world_bones);
    assert_eq!(world_bones.len(), n);

    let mut driven = vec![false; n];
    let mut driven_rots = vec![Quat::IDENTITY; n];
    driven[rig.ponytail] = true;
    let desired_ponytail_world = Quat::from_rotation_x(0.35);
    driven_rots[rig.ponytail] = desired_ponytail_world;

    let head_rot_before = pose.locals[rig.head].rotation;
    assert!(write_driven_world_rotations_to_pose(
        &rig.skeleton,
        &world_bones,
        &driven,
        &driven_rots,
        Quat::IDENTITY,
        &mut pose,
    ));
    // Non-driven head untouched
    assert_eq!(pose.locals[rig.head].rotation, head_rot_before);
    // Driven ponytail matches desired world rotation after FK
    wp.compute_from_pose(&rig.skeleton, &pose);
    assert!(
        wp.rotation(rig.ponytail)
            .angle_between(desired_ponytail_world)
            < 1e-5
    );
}

// ============================================================================
// 2. Two-Bone Analytic IK Tests
// ============================================================================

#[test]
fn two_bone_reaches_reachable_targets_and_preserves_bone_lengths() {
    let rig = build_humanoid_rig();
    let limb = TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle);
    let rest_pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());
    wp.compute_from_pose(&rig.skeleton, &rest_pose);
    let l1_rest = wp
        .position(rig.left_hip)
        .distance(wp.position(rig.left_knee));
    let l2_rest = wp
        .position(rig.left_knee)
        .distance(wp.position(rig.left_ankle));

    // Test across diverse 3D reachable targets AND rotated/translated character roots
    let roots = [
        Transform::IDENTITY,
        Transform::from_rotation_translation(Quat::from_rotation_y(1.1), Vec3::new(3.5, 0.4, -2.0)),
    ];
    let local_offsets = [
        Vec3::new(0.0, -0.60, 0.25),
        Vec3::new(0.15, -0.50, 0.35),
        Vec3::new(-0.12, -0.72, -0.10),
        Vec3::new(0.05, -0.35, 0.45),
        Vec3::new(0.0, -0.78, 0.05),
    ];

    for root_tf in roots {
        for off in local_offsets {
            let mut pose = rest_pose.clone();
            wp.compute_from_pose_with_root(&rig.skeleton, &pose, root_tf);
            let hip_w = wp.position(rig.left_hip);
            let target_w = hip_w + root_tf.transform_direction(off);
            let pole_w = hip_w + root_tf.transform_direction(Vec3::new(0.0, -0.2, 0.8));

            let target = TwoBoneTarget::new(target_w, PoleTarget::Position(pole_w));
            let rep = solve_two_bone_ik(&rig.skeleton, &mut pose, &mut wp, &limb, &target, root_tf)
                .expect("two-bone solve succeeds");

            assert!(
                rep.reached,
                "target {off:?} should be reached, err={}",
                rep.target_error
            );
            assert!(
                rep.target_error < 1.0e-4,
                "end-effector error {} exceeded 1e-4",
                rep.target_error
            );
            assert!(
                (rep.upper_len - l1_rest).abs() < 1.0e-5,
                "upper length drifted: {} vs {}",
                rep.upper_len,
                l1_rest
            );
            assert!(
                (rep.lower_len - l2_rest).abs() < 1.0e-5,
                "lower length drifted: {} vs {}",
                rep.lower_len,
                l2_rest
            );
            assert!((rep.stretch_ratio - 1.0).abs() < 1.0e-6);
        }
    }
}

#[test]
fn two_bone_arbitrary_arm_axis_pole_vector_and_twist() {
    let rig = build_humanoid_rig();
    // Arm points along +X and has an intermediate LeftForearmTwist bone between elbow and hand!
    let mut limb = TwoBoneLimb::new(rig.left_shoulder, rig.left_elbow, rig.left_hand)
        .with_hinge_axis_local(Vec3::Y);
    limb.twist_bones.push(TwistBoneBinding {
        twist_joint: rig.left_forearm_twist,
        axis_local: Vec3::X,
        share: 0.5,
        source: TwistSource::Lower,
    });

    let rest_pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());
    wp.compute_from_pose(&rig.skeleton, &rest_pose);
    let shoulder = wp.position(rig.left_shoulder);
    let l1 = shoulder.distance(wp.position(rig.left_elbow));
    let l2 = wp
        .position(rig.left_elbow)
        .distance(wp.position(rig.left_hand));
    let target_pos = shoulder + Vec3::new(0.32, 0.0, 0.25);

    // Pole pointing up (+Y) vs pole pointing down (-Y) must flip the elbow to opposite sides!
    let mut pose_up = rest_pose.clone();
    let rep_up = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose_up,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_pos, PoleTarget::Direction(Vec3::Y)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(rep_up.target_error < 1e-4);
    assert!(
        rep_up.mid_pos.y > shoulder.y + 0.05,
        "elbow should bend toward +Y pole"
    );

    let mut pose_down = rest_pose.clone();
    let rep_down = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose_down,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_pos, PoleTarget::Direction(Vec3::NEG_Y)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(rep_down.target_error < 1e-4);
    assert!(
        rep_down.mid_pos.y < shoulder.y - 0.05,
        "elbow should bend toward -Y pole"
    );

    // Explicit twist_rad = PI/2 rotates pole +Y around root-to-target by 90 degrees
    let mut pose_twist = rest_pose.clone();
    let rep_twist = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose_twist,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_pos, PoleTarget::Direction(Vec3::Y)).with_twist(FRAC_PI_2),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(rep_twist.target_error < 1e-4);
    let dir = (target_pos - shoulder).normalize();
    let bend_up = (rep_up.mid_pos - shoulder) - dir * (rep_up.mid_pos - shoulder).dot(dir);
    let bend_tw = (rep_twist.mid_pos - shoulder) - dir * (rep_twist.mid_pos - shoulder).dot(dir);
    let angle = bend_up
        .normalize()
        .dot(bend_tw.normalize())
        .clamp(-1.0, 1.0)
        .acos();
    assert!(
        (angle - FRAC_PI_2).abs() < 1e-3,
        "twist should rotate bend plane by PI/2, got {angle}"
    );
    assert!((rep_twist.upper_len - l1).abs() < 1e-5);
    assert!((rep_twist.lower_len - l2).abs() < 1e-5);

    // Twist bone redistribution: twist hand by 60 deg around X; forearm twist takes half while hand world rot stays exact!
    let mut pose_roll = rest_pose.clone();
    let desired_hand_rot = Quat::from_axis_angle(Vec3::X, 60.0_f32.to_radians());
    let rep_roll = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose_roll,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_pos, PoleTarget::Direction(Vec3::Y))
            .with_rotation(desired_hand_rot, 1.0),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(rep_roll.target_error < 1e-4);
    let twist_angle = pose_roll.locals[rig.left_forearm_twist]
        .rotation
        .angle_between(Quat::IDENTITY);
    assert!(
        twist_angle > 0.1,
        "forearm twist bone should absorb partial wrist roll"
    );
    assert!(
        wp.rotation(rig.left_hand).angle_between(desired_hand_rot) < 1e-3,
        "hand world rotation must remain exact after twist redistribution"
    );
}

#[test]
fn two_bone_unreachable_soft_ik_stretch_and_collinear_pole() {
    let rig = build_humanoid_rig();
    let rest_pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());
    wp.compute_from_pose(&rig.skeleton, &rest_pose);
    let hip = wp.position(rig.left_hip);
    let l1 = hip.distance(wp.position(rig.left_knee));
    let l2 = wp
        .position(rig.left_knee)
        .distance(wp.position(rig.left_ankle));
    let max_reach = l1 + l2;

    // 1. Rigid unreachable far target -> stays strictly at max_reach along target direction, lengths preserved
    let limb_rigid = TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle);
    let far_target = hip + Vec3::new(0.0, -2.5, 0.0);
    let mut pose = rest_pose.clone();
    let rep = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose,
        &mut wp,
        &limb_rigid,
        &TwoBoneTarget::new(far_target, PoleTarget::Direction(Vec3::NEG_Y)), // collinear pole too!
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(!rep.reached);
    assert!((rep.upper_len - l1).abs() < 1e-5);
    assert!((rep.lower_len - l2).abs() < 1e-5);
    assert!((rep.tip_pos.distance(hip) - max_reach).abs() < 2e-4);
    assert!(rep.tip_pos.is_finite());

    // 2. Too-close target (inside |l1 - l2| = 0.02 m) -> stays on min reach sphere, lengths preserved
    let near_target = hip + Vec3::new(0.0, -0.005, 0.0);
    let mut pose_near = rest_pose.clone();
    let rep_near = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose_near,
        &mut wp,
        &limb_rigid,
        &TwoBoneTarget::new(near_target, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!((rep_near.upper_len - l1).abs() < 1e-5);
    assert!((rep_near.lower_len - l2).abs() < 1e-5);
    assert!(rep_near.tip_pos.distance(hip) >= (l1 - l2).abs() - 1e-4);

    // 3. Soft-IK (0.90) without stretch: strictly less than max_reach, smooth & monotone as target recedes
    let limb_soft =
        TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle).with_soft_ik(0.90);
    let mut prev_dist = 0.0f32;
    for pct in [0.92f32, 0.98, 1.05, 1.25, 1.60] {
        let mut p = rest_pose.clone();
        let tgt = hip + Vec3::new(0.0, -max_reach * pct, 0.0);
        let r = solve_two_bone_ik(
            &rig.skeleton,
            &mut p,
            &mut wp,
            &limb_soft,
            &TwoBoneTarget::new(tgt, PoleTarget::Direction(Vec3::Z)),
            Transform::IDENTITY,
        )
        .unwrap();
        assert!(r.soft_ik_active);
        let achieved = r.tip_pos.distance(hip);
        assert!(
            achieved > prev_dist,
            "soft-IK distance must increase monotonically"
        );
        assert!(
            achieved < max_reach,
            "soft-IK must approach but not snap past max_reach"
        );
        assert!((r.upper_len - l1).abs() < 1e-5);
        assert!((r.lower_len - l2).abs() < 1e-5);
        prev_dist = achieved;
    }

    // 4. Stretch limits (max 1.20): reaches target at 112%, caps cleanly at 120% for 180% target
    let limb_stretch =
        TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle).with_max_stretch(1.20);
    let mut p_mid = rest_pose.clone();
    let tgt_112 = hip + Vec3::new(0.0, -max_reach * 1.12, 0.0);
    let r_112 = solve_two_bone_ik(
        &rig.skeleton,
        &mut p_mid,
        &mut wp,
        &limb_stretch,
        &TwoBoneTarget::new(tgt_112, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(
        r_112.reached,
        "112% target should be reached with 120% max stretch"
    );
    assert!((r_112.stretch_ratio - 1.12).abs() < 2e-3);

    let mut p_cap = rest_pose.clone();
    let tgt_180 = hip + Vec3::new(0.0, -max_reach * 1.80, 0.0);
    let r_180 = solve_two_bone_ik(
        &rig.skeleton,
        &mut p_cap,
        &mut wp,
        &limb_stretch,
        &TwoBoneTarget::new(tgt_180, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(!r_180.reached);
    assert!(
        (r_180.stretch_ratio - 1.20).abs() < 1e-4,
        "stretch must cap strictly at 1.20, got {}",
        r_180.stretch_ratio
    );

    // 5. Interior mid-angle limits (prevent full hyperextension beyond 150 deg)
    let limb_limited = TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle)
        .with_mid_angle_limits(30.0_f32.to_radians(), 150.0_f32.to_radians());
    let mut p_lim = rest_pose.clone();
    let r_lim = solve_two_bone_ik(
        &rig.skeleton,
        &mut p_lim,
        &mut wp,
        &limb_limited,
        &TwoBoneTarget::new(
            hip + Vec3::new(0.0, -max_reach, 0.0),
            PoleTarget::Direction(Vec3::Z),
        ),
        Transform::IDENTITY,
    )
    .unwrap();
    let v_up = (r_lim.root_pos - r_lim.mid_pos).normalize();
    let v_dn = (r_lim.tip_pos - r_lim.mid_pos).normalize();
    let interior_deg = v_up.dot(v_dn).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(
        interior_deg <= 150.5,
        "mid interior angle must respect 150 deg limit, got {interior_deg}"
    );
}

// ============================================================================
// 3. FABRIK and CCD Chain Tests
// ============================================================================

#[test]
fn fabrik_and_ccd_reach_targets_and_preserve_lengths_including_collinear_pullback() {
    let (skel, ids) = build_chain_skeleton(4, 0.25, Vec3::Y);
    let targets = [
        Vec3::new(0.55, 0.55, 0.20),
        Vec3::new(-0.40, 0.70, -0.30),
        // Straight-chain collinear pullback singularity!
        Vec3::new(0.0, 0.45, 0.0),
    ];

    for solver in [
        ChainSolverKind::Fabrik,
        ChainSolverKind::Ccd,
        ChainSolverKind::HybridFabrikCcd,
    ] {
        let chain = IkChain::new(ids.clone(), solver)
            .with_max_iterations(48)
            .with_tolerance(1.0e-3);

        for &tgt in &targets {
            let mut pose = skel.rest_pose();
            let mut wp = WorldPose::new(skel.len());
            let rep = solve_chain_ik(
                &skel,
                &mut pose,
                &mut wp,
                &chain,
                &ChainTarget::new(tgt).with_pole_hint(Vec3::Z),
                Transform::IDENTITY,
            )
            .expect("chain solve succeeds");

            assert!(
                rep.target_error < 2.0e-3,
                "solver {solver:?} failed to reach {tgt:?}: err={}",
                rep.target_error
            );
            // Verify every single bone length is strictly preserved
            for pair in ids.windows(2) {
                let len = wp.position(pair[0]).distance(wp.position(pair[1]));
                assert!(
                    (len - 0.25).abs() < 1.0e-5,
                    "solver {solver:?} altered bone length: {len}"
                );
            }
        }
    }
}

#[test]
fn fabrik_and_ccd_strictly_respect_hinge_and_cone_limits() {
    let (skel, ids) = build_chain_skeleton(4, 0.25, Vec3::Y);

    // 1. Hinge constraints about X in [-30 deg, +45 deg] with an off-plane target
    let hinge = JointConstraint::hinge_deg(Vec3::X, -30.0, 45.0);
    let off_plane_target = Vec3::new(0.75, 0.40, 0.50);

    for solver in [ChainSolverKind::Fabrik, ChainSolverKind::Ccd] {
        let chain = IkChain::new(ids.clone(), solver)
            .with_constraints(vec![hinge; ids.len()])
            .with_max_iterations(32);
        let mut pose = skel.rest_pose();
        let mut wp = WorldPose::new(skel.len());
        let rep = solve_chain_ik(
            &skel,
            &mut pose,
            &mut wp,
            &chain,
            &ChainTarget::new(off_plane_target),
            Transform::IDENTITY,
        )
        .unwrap();

        assert!(
            rep.constraints_clamped > 0,
            "{solver:?} should clamp off-plane target"
        );
        // Every bone stays strictly in the YZ plane (X == 0) and within [-30, +45] deg!
        for &j in &ids {
            assert!(
                wp.position(j).x.abs() < 1.0e-4,
                "{solver:?} hinge leaked out of YZ plane: x={}",
                wp.position(j).x
            );
            let rest_r = skel.joints()[j].rest.rotation;
            assert!(
                hinge.is_satisfied(rest_r, pose.locals[j].rotation, 1.0e-3),
                "{solver:?} violated hinge limit on joint {j}"
            );
        }
    }

    // 2. Cone & EllipticalCone limits with an extreme backward unreachable target
    let cone = JointConstraint::cone_deg(Vec3::Y, 25.0, -10.0, 10.0);
    let ellip = JointConstraint::elliptical_cone_deg(Vec3::Y, Vec3::Z, 30.0, 15.0, -5.0, 5.0);
    let constraints = vec![cone, ellip, cone, ellip, JointConstraint::None];
    let extreme_target = Vec3::new(0.9, -0.9, -0.8);

    for solver in [
        ChainSolverKind::Fabrik,
        ChainSolverKind::Ccd,
        ChainSolverKind::HybridFabrikCcd,
    ] {
        let chain = IkChain::new(ids.clone(), solver)
            .with_constraints(constraints.clone())
            .with_max_iterations(32);
        let mut pose = skel.rest_pose();
        let mut wp = WorldPose::new(skel.len());
        let _rep = solve_chain_ik(
            &skel,
            &mut pose,
            &mut wp,
            &chain,
            &ChainTarget::new(extreme_target),
            Transform::IDENTITY,
        )
        .unwrap();

        for (i, &j) in ids.iter().enumerate() {
            let rest_r = skel.joints()[j].rest.rotation;
            assert!(
                constraints[i].is_satisfied(rest_r, pose.locals[j].rotation, 1.0e-3),
                "{solver:?} violated cone/elliptical constraint at joint {j}"
            );
        }
    }
}

#[test]
fn chain_validation_rejects_bad_topology_and_constraints() {
    let (skel, ids) = build_chain_skeleton(3, 0.3, Vec3::Y);
    let mut pose = skel.rest_pose();
    let mut wp = WorldPose::new(skel.len());

    // Too short
    let short = IkChain::new(vec![ids[0]], ChainSolverKind::Fabrik);
    let err = solve_chain_ik(
        &skel,
        &mut pose,
        &mut wp,
        &short,
        &ChainTarget::new(Vec3::Y),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::CHAIN_TOO_SHORT);

    // Reversed ancestry (child before parent)
    let reversed = IkChain::new(vec![ids[2], ids[1]], ChainSolverKind::Ccd);
    let err = solve_chain_ik(
        &skel,
        &mut pose,
        &mut wp,
        &reversed,
        &ChainTarget::new(Vec3::Y),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::CHAIN_INVALID_TOPOLOGY);

    // Invalid constraint bounds (min > max)
    let bad_c = IkChain::new(ids.clone(), ChainSolverKind::Fabrik)
        .with_constraints(vec![JointConstraint::hinge_deg(Vec3::X, 40.0, 10.0)]);
    let err = solve_chain_ik(
        &skel,
        &mut pose,
        &mut wp,
        &bad_c,
        &ChainTarget::new(Vec3::Y),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::INVALID_CONSTRAINT);
}

// ============================================================================
// 4. Look-At / Aim Tests
// ============================================================================

#[test]
fn look_at_multi_bone_distribution_limits_and_overflow_cascade() {
    let rig = build_humanoid_rig();

    // Instant (half_life = 0) solver to test exact distribution and limit clamping
    let cfg = LookAtConfig::new(
        vec![
            LookAtBone::new(
                rig.spine,
                0.20,
                LookAtLimits::from_degrees(10.0, 15.0, 15.0),
                0.0,
            ),
            LookAtBone::new(
                rig.chest,
                0.25,
                LookAtLimits::from_degrees(25.0, 20.0, 20.0),
                0.0,
            ),
            LookAtBone::new(
                rig.neck,
                0.25,
                LookAtLimits::from_degrees(30.0, 25.0, 25.0),
                0.0,
            ),
            LookAtBone::new(
                rig.head,
                0.30,
                LookAtLimits::from_degrees(40.0, 35.0, 35.0),
                0.0,
            ),
        ],
        vec![
            LookAtBone::new(
                rig.left_eye,
                1.0,
                LookAtLimits::from_degrees(35.0, 25.0, 25.0),
                0.0,
            ),
            LookAtBone::new(
                rig.right_eye,
                1.0,
                LookAtLimits::from_degrees(35.0, 25.0, 25.0),
                0.0,
            ),
        ],
    );

    let mut solver = LookAtSolver::new(&rig.skeleton, cfg).unwrap();
    let mut pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());

    // Target 65 degrees to the left (+X, +Z) and slightly up:
    // Spine wants 20% of 65 = 13 deg -> clamps at 10 deg, overflow cascades to chest/neck/head!
    let target_pos = Vec3::new(
        6.5_f32 * 65.0_f32.to_radians().sin(),
        2.2,
        6.5_f32 * 65.0_f32.to_radians().cos(),
    );
    let rep = solver
        .solve(
            &rig.skeleton,
            &mut pose,
            &mut wp,
            LookAtTarget::new(target_pos, 1.0),
            Transform::IDENTITY,
            1.0 / 60.0,
        )
        .unwrap();

    // Spine hit its 10 deg clamp
    assert!(rep.chain_reports[0].clamped, "spine should clamp at 10 deg");
    assert!(rep.chain_reports[0].yaw_rad.abs() <= 10.0_f32.to_radians() + 1e-4);
    // Remaining bones absorbed the overflow so eyes look dead-on at target!
    assert!(
        rep.final_aim_error_rad.to_degrees() < 0.5,
        "cascade should converge gaze onto target, got {} deg",
        rep.final_aim_error_rad.to_degrees()
    );

    // Extreme target directly behind character: every single bone must strictly obey its yaw/pitch limits!
    let behind_target = Vec3::new(0.2, 5.0, -5.0);
    let mut pose_behind = rig.skeleton.rest_pose();
    let rep_behind = solver
        .solve(
            &rig.skeleton,
            &mut pose_behind,
            &mut wp,
            LookAtTarget::new(behind_target, 1.0),
            Transform::IDENTITY,
            1.0 / 60.0,
        )
        .unwrap();
    for (bone, brep) in solver
        .config()
        .chain
        .iter()
        .zip(rep_behind.chain_reports.iter())
    {
        assert!(
            brep.yaw_rad.abs() <= bone.limits.max_yaw_rad + 1e-3,
            "chain bone {} exceeded max yaw",
            bone.joint
        );
        assert!(
            brep.pitch_rad <= bone.limits.max_pitch_up_rad + 1e-3
                && brep.pitch_rad >= -bone.limits.max_pitch_down_rad - 1e-3,
            "chain bone {} exceeded pitch limits",
            bone.joint
        );
    }
    for (eye, erep) in solver
        .config()
        .eyes
        .iter()
        .zip(rep_behind.eye_reports.iter())
    {
        assert!(erep.yaw_rad.abs() <= eye.limits.max_yaw_rad + 1e-3);
        assert!(
            erep.pitch_rad <= eye.limits.max_pitch_up_rad + 1e-3
                && erep.pitch_rad >= -eye.limits.max_pitch_down_rad - 1e-3
        );
    }
}

#[test]
fn look_at_critically_damped_spring_converges_monotonically_without_overshoot() {
    let rig = build_humanoid_rig();
    let cfg = LookAtConfig::humanoid_preset(
        Some(rig.spine),
        Some(rig.chest),
        Some(rig.neck),
        rig.head,
        Some(rig.left_eye),
        Some(rig.right_eye),
    );
    let mut solver = LookAtSolver::new(&rig.skeleton, cfg).unwrap();
    let mut wp = WorldPose::new(rig.skeleton.len());
    let target_pos = Vec3::new(3.0, 1.7, 4.0);
    let dt = 1.0 / 60.0;

    let mut head_yaws = Vec::with_capacity(90);
    let mut spine_yaws = Vec::with_capacity(90);
    let mut final_err_deg = 999.0f32;

    for _ in 0..90 {
        let mut pose = rig.skeleton.rest_pose();
        let rep = solver
            .solve(
                &rig.skeleton,
                &mut pose,
                &mut wp,
                LookAtTarget::new(target_pos, 1.0),
                Transform::IDENTITY,
                dt,
            )
            .unwrap();
        let spine_fwd = wp.rotation(rig.spine) * Vec3::Z;
        let head_fwd = wp.rotation(rig.head) * Vec3::Z;
        spine_yaws.push(spine_fwd.x.atan2(spine_fwd.z));
        head_yaws.push(head_fwd.x.atan2(head_fwd.z));
        final_err_deg = rep.final_aim_error_rad.to_degrees();
    }

    // Converges accurately within 1.5s
    assert!(
        final_err_deg < 0.5,
        "look-at should converge cleanly, err={final_err_deg} deg"
    );
    // Early lead-follow: head reacts faster than heavy spine at frame 4
    assert!(
        head_yaws[4] > spine_yaws[4] * 1.5,
        "head should lead heavy spine"
    );
    // Critically damped: no overshoot past steady state on head!
    let steady_head = *head_yaws.last().unwrap();
    let peak_head = head_yaws.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!(
        peak_head <= steady_head + 0.01,
        "critically damped spring should not overshoot: peak={peak_head}, steady={steady_head}"
    );

    // Smooth disengage back to base pose when weight = 0
    let mut pose_off = rig.skeleton.rest_pose();
    for _ in 0..90 {
        pose_off = rig.skeleton.rest_pose();
        solver
            .solve(
                &rig.skeleton,
                &mut pose_off,
                &mut wp,
                LookAtTarget::new(target_pos, 0.0),
                Transform::IDENTITY,
                dt,
            )
            .unwrap();
    }
    assert!(
        pose_off.locals[rig.head]
            .rotation
            .angle_between(Quat::IDENTITY)
            < 0.01,
        "look-at should settle cleanly back to base animation when weight=0"
    );
}

#[test]
fn look_at_optional_saccades_are_bounded_and_deterministic() {
    let rig = build_humanoid_rig();
    let mut cfg = LookAtConfig::humanoid_preset(
        Some(rig.spine),
        Some(rig.chest),
        Some(rig.neck),
        rig.head,
        Some(rig.left_eye),
        Some(rig.right_eye),
    );
    cfg.saccades = SaccadeConfig::enabled_with_seed(1337);
    cfg.saccades.min_interval_s = 0.15;
    cfg.saccades.max_interval_s = 0.35;

    let mut s1 = LookAtSolver::new(&rig.skeleton, cfg.clone()).unwrap();
    let mut s2 = LookAtSolver::new(&rig.skeleton, cfg).unwrap();
    let mut wp1 = WorldPose::new(rig.skeleton.len());
    let mut wp2 = WorldPose::new(rig.skeleton.len());

    let target = LookAtTarget::new(Vec3::new(0.0, 1.65, 4.0), 1.0);
    let mut saw_nonzero_saccade = false;
    for _ in 0..60 {
        let mut p1 = rig.skeleton.rest_pose();
        let mut p2 = rig.skeleton.rest_pose();
        let r1 = s1
            .solve(
                &rig.skeleton,
                &mut p1,
                &mut wp1,
                target,
                Transform::IDENTITY,
                1.0 / 60.0,
            )
            .unwrap();
        let r2 = s2
            .solve(
                &rig.skeleton,
                &mut p2,
                &mut wp2,
                target,
                Transform::IDENTITY,
                1.0 / 60.0,
            )
            .unwrap();
        assert_eq!(r1.saccade_yaw_rad.to_bits(), r2.saccade_yaw_rad.to_bits());
        assert_eq!(
            r1.saccade_pitch_rad.to_bits(),
            r2.saccade_pitch_rad.to_bits()
        );
        assert_eq!(p1, p2);
        if r1.saccade_yaw_rad.abs() > 1e-3 {
            saw_nonzero_saccade = true;
        }
        assert!(r1.saccade_yaw_rad.abs() <= 5.0_f32.to_radians());
        assert!(r1.saccade_pitch_rad.abs() <= 4.0_f32.to_radians());
    }
    assert!(
        saw_nonzero_saccade,
        "enabled saccades must produce eye jumps over 1s"
    );
}

// ============================================================================
// 5. Foot IK Tests (Flat, Slope, Step, Locking, Stride Release)
// ============================================================================

fn build_biped_foot_solver(rig: &HumanoidRig, instant_springs: bool) -> FootIkSolver {
    let mut cfg = FootIkConfig::new(
        rig.pelvis,
        vec![
            FootLimbConfig::humanoid_leg(
                "LeftFoot",
                rig.left_hip,
                rig.left_knee,
                rig.left_ankle,
                0.08,
            ),
            FootLimbConfig::humanoid_leg(
                "RightFoot",
                rig.right_hip,
                rig.right_knee,
                rig.right_ankle,
                0.08,
            ),
        ],
    );
    if instant_springs {
        cfg.pelvis_half_life_s = 0.0;
        cfg.foot_height_half_life_s = 0.0;
        cfg.slope_half_life_s = 0.0;
    }
    FootIkSolver::new(&rig.skeleton, cfg).unwrap()
}

#[test]
fn foot_ik_flat_slope_and_step_terrain() {
    let rig = build_humanoid_rig();
    let mut wp = WorldPose::new(rig.skeleton.len());

    // 1. Flat ground at y = 0.0
    {
        let mut solver = build_biped_foot_solver(&rig, true);
        let mut pose = rig.skeleton.rest_pose();
        let rep = solver
            .solve(
                &rig.skeleton,
                &mut pose,
                &mut wp,
                &FlatGround { height: 0.0 },
                Transform::IDENTITY,
                &FootIkInput::default(),
                0.0,
            )
            .unwrap();
        assert!(rep.pelvis_offset_y.abs() < 1e-4);
        for limb_rep in &rep.limbs {
            assert!(limb_rep.grounded_hit);
            assert!((limb_rep.solved_ankle_world.y - 0.08).abs() < 2e-3);
            assert!(limb_rep.slope_angle_rad.abs() < 1e-4);
        }
    }

    // 2. Side-sloped ground (20 deg roll along X): left foot (+X) higher, right foot (-X) lower
    {
        let slope_deg = 20.0_f32;
        let slope = SlopedGround::from_roll_x(Vec3::ZERO, slope_deg.to_radians());
        let mut solver = build_biped_foot_solver(&rig, true);
        let mut pose = rig.skeleton.rest_pose();
        let rep = solver
            .solve(
                &rig.skeleton,
                &mut pose,
                &mut wp,
                &slope,
                Transform::IDENTITY,
                &FootIkInput::default(),
                0.0,
            )
            .unwrap();

        // Pelvis must drop to let the lower right foot reach the slope!
        assert!(
            rep.pelvis_offset_y < -0.02,
            "pelvis should drop on side slope, got {}",
            rep.pelvis_offset_y
        );
        // Left ankle (+0.11 X) is higher than right ankle (-0.11 X)
        assert!(rep.limbs[0].solved_ankle_world.y > rep.limbs[1].solved_ankle_world.y + 0.05);
        // Both feet sit accurately on the sloped surface (+ ankle_height) and rotate to match normal!
        for (i, limb_rep) in rep.limbs.iter().enumerate() {
            let expected_y = limb_rep.hit_point.y + 0.08;
            assert!(
                (limb_rep.solved_ankle_world.y - expected_y).abs() < 3e-3,
                "foot {i} missed slope height: got {}, expected {expected_y}",
                limb_rep.solved_ankle_world.y
            );
            let ankle_joint = if i == 0 {
                rig.left_ankle
            } else {
                rig.right_ankle
            };
            let ankle_up = (wp.rotation(ankle_joint) * Vec3::Y).normalize();
            let normal_err_deg = ankle_up
                .dot(slope.normal)
                .clamp(-1.0, 1.0)
                .acos()
                .to_degrees();
            assert!(
                normal_err_deg < 1.0,
                "foot {i} ankle did not align with 20 deg slope normal (err={normal_err_deg} deg)"
            );
        }
    }

    // 3. Steep 70 deg slope normal is clamped strictly to max_slope_angle_rad (45 deg)
    {
        let steep = SlopedGround::from_pitch_z(Vec3::ZERO, 70.0_f32.to_radians());
        let mut solver = build_biped_foot_solver(&rig, true);
        let mut pose = rig.skeleton.rest_pose();
        let rep = solver
            .solve(
                &rig.skeleton,
                &mut pose,
                &mut wp,
                &steep,
                Transform::IDENTITY,
                &FootIkInput::default(),
                0.0,
            )
            .unwrap();
        for limb_rep in &rep.limbs {
            assert!(
                limb_rep.slope_angle_rad <= 45.0_f32.to_radians() + 1e-4,
                "slope normal angle must clamp at 45 deg"
            );
        }
    }

    // 4. Step terrain: character straddling a 0.22 m step (left foot forward on upper step, right on lower)
    {
        let step = StepGround {
            low_y: 0.0,
            high_y: 0.22,
            step_z: 0.05,
        };
        let mut solver = build_biped_foot_solver(&rig, true);
        let mut pose = rig.skeleton.rest_pose();
        // Stride pose: left leg slightly forward (+Z = +0.18 -> on upper step), right back (-Z = -0.15 -> on lower)
        pose.locals[rig.left_hip].rotation = Quat::from_rotation_x(-0.22);
        pose.locals[rig.right_hip].rotation = Quat::from_rotation_x(0.18);

        // Character capsule standing on upper step (root y = 0.22): pelvis must drop by ~0.22!
        let root_on_upper = Transform::from_translation(Vec3::new(0.0, 0.22, 0.0));
        let rep = solver
            .solve(
                &rig.skeleton,
                &mut pose,
                &mut wp,
                &step,
                root_on_upper,
                &FootIkInput::default(),
                0.0,
            )
            .unwrap();

        assert!(
            (rep.pelvis_offset_y - (-0.22)).abs() < 0.02,
            "pelvis should drop ~0.22m so lower foot reaches lower tread, got {}",
            rep.pelvis_offset_y
        );
        // Left foot on upper step (~0.22 + 0.08 = 0.30), right foot on lower step (~0.00 + 0.08 = 0.08)
        assert!((rep.limbs[0].solved_ankle_world.y - 0.30).abs() < 0.015);
        assert!((rep.limbs[1].solved_ankle_world.y - 0.08).abs() < 0.015);
    }

    // 5. Staircase + ClosureRaycaster custom trait verification
    {
        let stairs = StaircaseGround {
            base_y: 0.0,
            start_z: 0.0,
            step_height: 0.16,
            step_depth: 0.30,
            step_count: 5,
        };
        let custom = ClosureRaycaster(|ray: GroundRay| {
            // Forward through staircase and tag surface 99
            stairs.raycast_ground(ray).map(|mut h| {
                h.surface_tag = 99;
                h
            })
        });
        let hit = aether_ik::GroundRaycaster::raycast_ground(
            &custom,
            GroundRay {
                origin: Vec3::new(0.0, 2.0, 0.45),
                direction: Vec3::NEG_Y,
                max_distance: 4.0,
            },
        )
        .unwrap();
        assert_eq!(hit.surface_tag, 99);
        assert!((hit.point.y - 0.16).abs() < 1e-5);
    }
}

#[test]
fn foot_ik_planting_locking_stride_overstretch_and_airborne_release() {
    let rig = build_humanoid_rig();
    let mut cfg = FootIkConfig::new(
        rig.pelvis,
        vec![
            FootLimbConfig::humanoid_leg(
                "LeftFoot",
                rig.left_hip,
                rig.left_knee,
                rig.left_ankle,
                0.08,
            ),
            FootLimbConfig::humanoid_leg(
                "RightFoot",
                rig.right_hip,
                rig.right_knee,
                rig.right_ankle,
                0.08,
            ),
        ],
    );
    cfg.pelvis_half_life_s = 0.0;
    cfg.foot_height_half_life_s = 0.0;
    cfg.foot_lock = FootLockConfig {
        enabled: true,
        max_stride_reach_ratio: 0.98,
        max_stride_horizontal_m: 0.45,
        blend_in_rate: 0.0, // instant plant lock
        blend_out_rate: 10.0,
        ..FootLockConfig::default()
    };
    let mut solver = FootIkSolver::new(&rig.skeleton, cfg).unwrap();
    let mut wp = WorldPose::new(rig.skeleton.len());
    let flat = FlatGround { height: 0.0 };
    let dt = 1.0 / 60.0;

    // Frame 0: plant left foot via plant_curve = 1.0 at z = 0.0
    let mut pose = rig.skeleton.rest_pose();
    let foot_inputs = [
        FootInput {
            plant_curve: Some(1.0),
            ik_weight: 1.0,
        },
        FootInput {
            plant_curve: Some(0.0),
            ik_weight: 1.0,
        },
    ];
    let r0 = solver
        .solve(
            &rig.skeleton,
            &mut pose,
            &mut wp,
            &flat,
            Transform::IDENTITY,
            &FootIkInput {
                grounded: true,
                weight: 1.0,
                feet: &foot_inputs,
            },
            dt,
        )
        .unwrap();
    assert!(r0.limbs[0].locked);
    assert_eq!(r0.locked_count, 1);
    let pinned_xz = Vec3::new(
        r0.limbs[0].solved_ankle_world.x,
        0.0,
        r0.limbs[0].solved_ankle_world.z,
    );

    // Move character root forward by 0.25m while plant_curve stays 1.0: left foot MUST NOT SLIDE!
    let mut pose_step = rig.skeleton.rest_pose();
    let r1 = solver
        .solve(
            &rig.skeleton,
            &mut pose_step,
            &mut wp,
            &flat,
            Transform::from_translation(Vec3::new(0.0, 0.0, 0.25)),
            &FootIkInput {
                grounded: true,
                weight: 1.0,
                feet: &foot_inputs,
            },
            dt,
        )
        .unwrap();
    assert!(r1.limbs[0].locked);
    let now_xz = Vec3::new(
        r1.limbs[0].solved_ankle_world.x,
        0.0,
        r1.limbs[0].solved_ankle_world.z,
    );
    let slide_m = now_xz.distance(pinned_xz);
    assert!(
        slide_m < 0.005,
        "locked foot must stay pinned in world XZ without sliding, slid {slide_m}m"
    );

    // Move character root far forward (0.65m > max_stride_horizontal_m 0.45m): overstretch must release lock!
    let mut pose_far = rig.skeleton.rest_pose();
    let r2 = solver
        .solve(
            &rig.skeleton,
            &mut pose_far,
            &mut wp,
            &flat,
            Transform::from_translation(Vec3::new(0.0, 0.0, 0.65)),
            &FootIkInput {
                grounded: true,
                weight: 1.0,
                feet: &foot_inputs,
            },
            dt,
        )
        .unwrap();
    assert!(
        r2.limbs[0].overstretch_released,
        "overstretch must release foot lock"
    );
    assert!(!r2.limbs[0].locked);
    assert!(
        r2.limbs[0].lock_blend < 1.0,
        "lock_blend must begin smooth decay on release"
    );

    // Going airborne immediately releases all locks
    let mut pose_air = rig.skeleton.rest_pose();
    let r_air = solver
        .solve(
            &rig.skeleton,
            &mut pose_air,
            &mut wp,
            &flat,
            Transform::from_translation(Vec3::new(0.0, 0.5, 0.65)),
            &FootIkInput {
                grounded: false,
                weight: 1.0,
                feet: &foot_inputs,
            },
            dt,
        )
        .unwrap();
    assert_eq!(r_air.locked_count, 0);
    assert!(!r_air.limbs[0].locked);
}

// ============================================================================
// 6. Pipeline Integration, IK-Before-Jiggle Ordering, Blending & Determinism
// ============================================================================

struct StaticAnimGraph {
    base_pose: Pose,
}

impl AnimGraphPoseSource for StaticAnimGraph {
    fn evaluate_pose(&mut self, _skeleton: &IkSkeleton, _dt: f32, out_pose: &mut Pose) {
        out_pose.copy_from(&self.base_pose);
    }
}

struct RecordingJiggleStage {
    ponytail_joint: usize,
    observed_head_rot: Option<Quat>,
    observed_pelvis_y: Option<f32>,
    head_joint: usize,
    pelvis_joint: usize,
}

impl SecondaryMotionStage for RecordingJiggleStage {
    fn step_secondary_motion(
        &mut self,
        _skeleton: &IkSkeleton,
        post_ik_world: &[WorldBone],
        _root_transform: Transform,
        _dt: f32,
        _env: JiggleEnv,
        pose: &mut Pose,
    ) {
        self.observed_head_rot = Some(post_ik_world[self.head_joint].rotation);
        self.observed_pelvis_y = Some(post_ik_world[self.pelvis_joint].translation.y);
        // Apply secondary motion swing to ponytail only
        pose.locals[self.ponytail_joint].rotation = Quat::from_rotation_x(0.25);
    }
}

#[test]
fn pipeline_enforces_ik_before_jiggle_and_weighted_blending() {
    // Stage order validation rejects Jiggle before IK with AE-IKL-0012
    let bad_order = [
        PipelineStage::AnimGraphEval,
        PipelineStage::SecondaryMotionJiggle,
        PipelineStage::IkFoot,
    ];
    let err = validate_stage_order(&bad_order).unwrap_err();
    assert_eq!(err.code, diag_codes::PIPELINE_ORDER_VIOLATION);

    let rig = build_humanoid_rig();
    let mut pass = IkPass::new();
    pass.set_foot_ik(build_biped_foot_solver(&rig, true));
    let arm_id = pass.add_two_bone_limb(
        "LeftArm",
        TwoBoneLimb::new(rig.left_shoulder, rig.left_elbow, rig.left_hand),
        1.0,
    );
    let tail_id = pass.add_chain(
        "Tail",
        IkChain::new(rig.tail.clone(), ChainSolverKind::Fabrik),
        1.0,
    );
    let mut la_cfg = LookAtConfig::humanoid_preset(
        Some(rig.spine),
        Some(rig.chest),
        Some(rig.neck),
        rig.head,
        Some(rig.left_eye),
        Some(rig.right_eye),
    );
    for b in &mut la_cfg.chain {
        b.half_life_s = 0.0;
    }
    for e in &mut la_cfg.eyes {
        e.half_life_s = 0.0;
    }
    let look_id = pass.add_look_at(
        "Gaze",
        LookAtSolver::new(&rig.skeleton, la_cfg).unwrap(),
        1.0,
    );

    let mut pipeline = AnimIkJigglePipeline::new(&rig.skeleton, pass);
    let mut anim = StaticAnimGraph {
        base_pose: rig.skeleton.rest_pose(),
    };
    let mut jiggle = RecordingJiggleStage {
        ponytail_joint: rig.ponytail,
        observed_head_rot: None,
        observed_pelvis_y: None,
        head_joint: rig.head,
        pelvis_joint: rig.pelvis,
    };

    let slope = SlopedGround::from_roll_x(Vec3::ZERO, 18.0_f32.to_radians());
    let targets = IkPassTargets::new(Transform::IDENTITY, 1.0 / 60.0)
        .with_raycaster(&slope, FootIkInput::default())
        .with_two_bone(
            arm_id,
            TwoBoneTarget::new(
                Vec3::new(0.45, 1.35, 0.30),
                PoleTarget::Direction(Vec3::NEG_Y),
            ),
        )
        .with_chain(tail_id, ChainTarget::new(Vec3::new(0.35, 1.15, -0.75)))
        .with_look_at(look_id, LookAtTarget::new(Vec3::new(2.5, 1.8, 3.0), 1.0));

    let tick = pipeline
        .tick(
            &rig.skeleton,
            &mut anim,
            &targets,
            Some(&mut jiggle),
            JiggleEnv::default(),
        )
        .unwrap();

    assert!(tick.jiggle_ran_after_ik);
    assert_eq!(
        tick.stages_executed,
        vec![
            PipelineStage::AnimGraphEval,
            PipelineStage::IkFoot,
            PipelineStage::IkTwoBone,
            PipelineStage::IkChains,
            PipelineStage::IkLookAt,
            PipelineStage::SecondaryMotionJiggle,
            PipelineStage::Skinning,
        ]
    );
    // Jiggle saw the post-IK dropped pelvis and post-LookAt rotated head!
    let obs_head = jiggle.observed_head_rot.expect("jiggle received head rot");
    assert!(
        obs_head.angle_between(Quat::IDENTITY) > 0.15,
        "jiggle must receive post-IK rotated head, got angle {}",
        obs_head.angle_between(Quat::IDENTITY)
    );
    let obs_pelvis_y = jiggle.observed_pelvis_y.expect("jiggle received pelvis y");
    assert!(
        obs_pelvis_y < 0.90 - 0.02,
        "jiggle must receive post-FootIK dropped pelvis, got y={obs_pelvis_y}"
    );
    // And final pose preserves jiggle's secondary motion on ponytail!
    assert!(
        pipeline.pose().locals[rig.ponytail]
            .rotation
            .angle_between(Quat::from_rotation_x(0.25))
            < 1e-6
    );

    // Weighted IK blending: weight = 0.0 leaves base pose bit-exact untouched!
    pipeline.ik_pass.snap_master_weight(0.0);
    let tick_off = pipeline
        .tick(
            &rig.skeleton,
            &mut anim,
            &targets,
            None,
            JiggleEnv::default(),
        )
        .unwrap();
    assert_eq!(tick_off.ik_report.effective_master_weight, 0.0);
    assert_eq!(pipeline.pose(), &anim.base_pose);

    // Smooth master weight ramp from 0.0 -> 1.0 with critically damped spring
    pipeline.ik_pass.set_master_blend_half_life(0.08);
    pipeline.ik_pass.set_enabled(true);
    let mut prev_w = 0.0f32;
    for _ in 0..30 {
        let t = pipeline
            .tick(
                &rig.skeleton,
                &mut anim,
                &targets,
                None,
                JiggleEnv::default(),
            )
            .unwrap();
        let w = t.ik_report.effective_master_weight;
        assert!(
            w >= prev_w - 1e-5,
            "master IK fade must increase monotonically"
        );
        prev_w = w;
    }
    assert!(
        prev_w > 0.95,
        "master IK fade should approach 1.0, got {prev_w}"
    );
}

#[test]
fn full_pipeline_is_bit_exact_deterministic_and_configs_roundtrip_json() {
    let rig = build_humanoid_rig();

    let run_sim = || -> (Pose, WorldPose) {
        let mut foot_cfg = FootIkConfig::new(
            rig.pelvis,
            vec![
                FootLimbConfig::humanoid_leg(
                    "L",
                    rig.left_hip,
                    rig.left_knee,
                    rig.left_ankle,
                    0.08,
                ),
                FootLimbConfig::humanoid_leg(
                    "R",
                    rig.right_hip,
                    rig.right_knee,
                    rig.right_ankle,
                    0.08,
                ),
            ],
        );
        foot_cfg.legs[0].multi_ray_probe = true;
        foot_cfg.legs[1].multi_ray_probe = true;

        let mut la_cfg = LookAtConfig::humanoid_preset(
            Some(rig.spine),
            Some(rig.chest),
            Some(rig.neck),
            rig.head,
            Some(rig.left_eye),
            Some(rig.right_eye),
        );
        la_cfg.saccades = SaccadeConfig::enabled_with_seed(42_4242);

        let mut pass = IkPass::new();
        pass.set_foot_ik(FootIkSolver::new(&rig.skeleton, foot_cfg).unwrap());
        let arm = pass.add_two_bone_limb(
            "Arm",
            TwoBoneLimb::new(rig.left_shoulder, rig.left_elbow, rig.left_hand).with_soft_ik(0.95),
            1.0,
        );
        let tail = pass.add_chain(
            "Tail",
            IkChain::new(rig.tail.clone(), ChainSolverKind::HybridFabrikCcd).with_constraints(
                vec![JointConstraint::cone_deg(Vec3::NEG_Z, 30.0, -10.0, 10.0); rig.tail.len()],
            ),
            1.0,
        );
        let look = pass.add_look_at(
            "Gaze",
            LookAtSolver::new(&rig.skeleton, la_cfg).unwrap(),
            1.0,
        );

        let mut pipe = AnimIkJigglePipeline::new(&rig.skeleton, pass);
        let mut anim = StaticAnimGraph {
            base_pose: rig.skeleton.rest_pose(),
        };
        let stairs = StaircaseGround {
            base_y: 0.0,
            start_z: 0.10,
            step_height: 0.15,
            step_depth: 0.35,
            step_count: 6,
        };

        for frame in 0..45 {
            let t = (frame as f32) / 60.0;
            let root_tf =
                Transform::from_translation(Vec3::new(0.0, (t * 0.18).min(0.30), t * 0.8));
            let targets = IkPassTargets::new(root_tf, 1.0 / 60.0)
                .with_raycaster(&stairs, FootIkInput::default())
                .with_two_bone(
                    arm,
                    TwoBoneTarget::new(
                        root_tf.translation + Vec3::new(0.45, 1.35 + (t * 2.0).sin() * 0.1, 0.30),
                        PoleTarget::Direction(Vec3::NEG_Y),
                    ),
                )
                .with_chain(
                    tail,
                    ChainTarget::new(
                        root_tf.translation + Vec3::new((t * 3.0).sin() * 0.3, 1.05, -0.80),
                    ),
                )
                .with_look_at(
                    look,
                    LookAtTarget::new(Vec3::new(2.0 * t.sin(), 1.8, 5.0), 1.0),
                );
            pipe.tick(
                &rig.skeleton,
                &mut anim,
                &targets,
                None,
                JiggleEnv::default(),
            )
            .unwrap();
        }
        (pipe.pose().clone(), pipe.final_world_pose().clone())
    };

    let (pose_a, world_a) = run_sim();
    let (pose_b, world_b) = run_sim();
    assert_eq!(
        pose_a, pose_b,
        "IK simulation must be bit-exact deterministic"
    );
    assert_eq!(
        world_a, world_b,
        "World transforms must be bit-exact deterministic"
    );

    // JSON serde roundtrip check for core data structures
    let skel_json = serde_json::to_string(&rig.skeleton).unwrap();
    let skel_back: IkSkeleton = serde_json::from_str(&skel_json).unwrap();
    assert_eq!(rig.skeleton, skel_back);

    let chain = IkChain::new(rig.tail.clone(), ChainSolverKind::Fabrik)
        .with_constraints(vec![JointConstraint::hinge_deg(Vec3::X, -45.0, 45.0)]);
    let chain_back: IkChain =
        serde_json::from_str(&serde_json::to_string(&chain).unwrap()).unwrap();
    assert_eq!(chain, chain_back);
    let _ = PI;
}

// ============================================================================
// 7. Additional Edge Cases, Validation Failures, Quadruped & Math Invariants
// ============================================================================

#[test]
fn math_swing_twist_and_critically_damped_spring_invariants() {
    use aether_ik::{swing_twist_decomposition, QuatSpring, ScalarSpring};

    let axis = Vec3::new(0.3, 0.8, -0.5).normalize();
    let test_quats = [
        Quat::IDENTITY,
        Quat::from_axis_angle(axis, 0.9),
        Quat::from_euler(glam::EulerRot::YXZ, 0.7, -0.5, 0.4),
        Quat::from_euler(glam::EulerRot::XYZ, -1.2, 0.8, -0.6),
    ];

    for q in test_quats {
        let (swing, twist) = swing_twist_decomposition(q, axis);
        let recomposed = (swing * twist).normalize();
        assert!(
            recomposed.angle_between(q) < 1.0e-4,
            "swing * twist must reconstruct original quaternion"
        );
        // Twist must leave `axis` invariant
        assert!((twist * axis - axis).length() < 1.0e-5);
        // Swing rotation axis (if angle > 0) must be orthogonal to `axis`
        let (s_axis, s_ang) = swing.to_axis_angle();
        if s_ang > 1.0e-4 {
            assert!(
                s_axis.dot(axis).abs() < 1.0e-4,
                "swing axis must be orthogonal to twist axis"
            );
        }
    }

    // Critically damped scalar spring hits ~50% of step at t == half_life_s with zero overshoot
    let mut sp = ScalarSpring::new(0.0);
    let hl = 0.10;
    let at_hl = sp.step(1.0, hl, hl);
    assert!(
        (at_hl - 0.5).abs() < 1.0e-3,
        "scalar spring should reach 0.5 at t=half_life, got {at_hl}"
    );
    let mut prev = at_hl;
    for _ in 0..100 {
        let v = sp.step(1.0, 0.01, hl);
        assert!(v >= prev - 1.0e-6 && v <= 1.0 + 1.0e-6);
        prev = v;
    }
    assert!((prev - 1.0).abs() < 1.0e-4);

    // Critically damped quaternion spring converges smoothly with zero overshoot
    let mut qsp = QuatSpring::identity();
    let target_q = Quat::from_rotation_y(1.2);
    let mut prev_err = target_q.angle_between(Quat::IDENTITY);
    for _ in 0..80 {
        let cur = qsp.step(target_q, 1.0 / 60.0, 0.08);
        let err = cur.angle_between(target_q);
        assert!(
            err <= prev_err + 1.0e-5,
            "quat spring should decrease error monotonically"
        );
        prev_err = err;
    }
    assert!(prev_err < 1.0e-3);
}

#[test]
fn solvers_reject_nan_degenerate_bones_and_invalid_rigs() {
    let rig = build_humanoid_rig();
    let mut pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());

    // NaN two-bone target
    let limb = TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle);
    let err = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(
            Vec3::new(f32::NAN, 0.0, 0.0),
            PoleTarget::Direction(Vec3::Z),
        ),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::NON_FINITE_INPUT);

    // Degenerate zero-length bone in two-bone limb
    let mut b = SkeletonBuilder::new();
    let r = b.add_joint("R", None, Transform::IDENTITY);
    let m = b.add_joint("M", Some(r), Transform::IDENTITY); // zero offset!
    let t = b.add_joint("T", Some(m), Transform::from_translation(Vec3::NEG_Y));
    let deg_skel = b.build().unwrap();
    let mut deg_pose = deg_skel.rest_pose();
    let mut deg_wp = WorldPose::new(3);
    let err = solve_two_bone_ik(
        &deg_skel,
        &mut deg_pose,
        &mut deg_wp,
        &TwoBoneLimb::new(r, m, t),
        &TwoBoneTarget::new(Vec3::NEG_Y, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::DEGENERATE_BONE_LENGTH);

    // Empty look-at rig rejected with AE-IKL-0010
    let err = LookAtSolver::new(&rig.skeleton, LookAtConfig::new(vec![], vec![])).unwrap_err();
    assert_eq!(err.code, diag_codes::INVALID_LOOK_AT_RIG);

    // Collinear aim & up axis rejected with AE-IKL-0010
    let bad_bone =
        LookAtBone::new(rig.head, 1.0, LookAtLimits::default(), 0.05).with_axes(Vec3::Y, Vec3::Y);
    let err =
        LookAtSolver::new(&rig.skeleton, LookAtConfig::new(vec![bad_bone], vec![])).unwrap_err();
    assert_eq!(err.code, diag_codes::INVALID_LOOK_AT_RIG);

    // Foot IK with no legs rejected with AE-IKL-0011
    let err = FootIkSolver::new(&rig.skeleton, FootIkConfig::new(rig.pelvis, vec![])).unwrap_err();
    assert_eq!(err.code, diag_codes::INVALID_FOOT_RIG);

    // Pose length mismatch rejected with AE-IKL-0003
    let mut short_pose = Pose::new(1);
    let err = solve_two_bone_ik(
        &rig.skeleton,
        &mut short_pose,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(Vec3::ZERO, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap_err();
    assert_eq!(err.code, diag_codes::POSE_LENGTH_MISMATCH);
}

#[test]
fn two_bone_soft_ik_combined_with_stretch_and_weight_blending() {
    let rig = build_humanoid_rig();
    let limb = TwoBoneLimb::new(rig.left_hip, rig.left_knee, rig.left_ankle)
        .with_soft_ik(0.92)
        .with_max_stretch(1.15);
    let rest_pose = rig.skeleton.rest_pose();
    let mut wp = WorldPose::new(rig.skeleton.len());
    wp.compute_from_pose(&rig.skeleton, &rest_pose);
    let hip = wp.position(rig.left_hip);
    let max_reach = hip.distance(wp.position(rig.left_knee))
        + wp.position(rig.left_knee)
            .distance(wp.position(rig.left_ankle));

    // Target at 110% reach with soft_ik=0.92 + stretch=1.15 engages both soft-IK and stretch smoothly
    let tgt = hip + Vec3::new(0.0, -max_reach * 1.10, 0.0);
    let mut pose = rest_pose.clone();
    let rep = solve_two_bone_ik(
        &rig.skeleton,
        &mut pose,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(tgt, PoleTarget::Direction(Vec3::Z)),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(rep.soft_ik_active);
    assert!(rep.stretch_ratio > 1.05 && rep.stretch_ratio <= 1.15 + 1e-5);

    // Weight = 0.0 leaves pose bit-exact untouched; weight = 0.5 produces intermediate tip
    let mut p0 = rest_pose.clone();
    let target_reach = hip + Vec3::new(0.0, -0.55, 0.30);
    solve_two_bone_ik(
        &rig.skeleton,
        &mut p0,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_reach, PoleTarget::Direction(Vec3::Z)).with_weight(0.0),
        Transform::IDENTITY,
    )
    .unwrap();
    assert_eq!(p0, rest_pose);

    let mut p_half = rest_pose.clone();
    let r_half = solve_two_bone_ik(
        &rig.skeleton,
        &mut p_half,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_reach, PoleTarget::Direction(Vec3::Z)).with_weight(0.5),
        Transform::IDENTITY,
    )
    .unwrap();
    let mut p_full = rest_pose.clone();
    let r_full = solve_two_bone_ik(
        &rig.skeleton,
        &mut p_full,
        &mut wp,
        &limb,
        &TwoBoneTarget::new(target_reach, PoleTarget::Direction(Vec3::Z)).with_weight(1.0),
        Transform::IDENTITY,
    )
    .unwrap();
    assert!(r_full.target_error < 1e-4);
    assert!(r_half.target_error > r_full.target_error && r_half.target_error < 0.25);
}

#[test]
fn chain_unreachable_target_and_mobility_stiffness_behavior() {
    let (skel, ids) = build_chain_skeleton(4, 0.25, Vec3::Y);
    let far = Vec3::new(3.0, 2.0, 1.0);

    for solver in [ChainSolverKind::Fabrik, ChainSolverKind::Ccd] {
        let chain = IkChain::new(ids.clone(), solver).with_max_iterations(32);
        let mut pose = skel.rest_pose();
        let mut wp = WorldPose::new(skel.len());
        let rep = solve_chain_ik(
            &skel,
            &mut pose,
            &mut wp,
            &chain,
            &ChainTarget::new(far),
            Transform::IDENTITY,
        )
        .unwrap();
        assert!(!rep.reached);
        assert!(rep.tip_position.is_finite());
        // Total tip distance equals chain length (1.0m) along direction to far target
        let expected_tip = far.normalize() * 1.0;
        assert!(
            rep.tip_position.distance(expected_tip) < 0.02,
            "{solver:?} unreachable tip {:?} should point toward {:?}",
            rep.tip_position,
            expected_tip
        );
        for pair in ids.windows(2) {
            let len = wp.position(pair[0]).distance(wp.position(pair[1]));
            assert!((len - 0.25).abs() < 1e-5);
        }
    }

    // Mobility gradient: base joint stiff (0.15), tip flexible (1.0)
    let stiff_chain = IkChain::new(ids.clone(), ChainSolverKind::Ccd)
        .with_mobility(vec![0.15, 0.4, 0.8, 1.0, 1.0])
        .with_max_iterations(12);
    let mut pose = skel.rest_pose();
    let mut wp = WorldPose::new(skel.len());
    solve_chain_ik(
        &skel,
        &mut pose,
        &mut wp,
        &stiff_chain,
        &ChainTarget::new(Vec3::new(0.6, 0.6, 0.0)),
        Transform::IDENTITY,
    )
    .unwrap();
    let root_rot = pose.locals[ids[0]].rotation.angle_between(Quat::IDENTITY);
    let mid_rot = pose.locals[ids[2]].rotation.angle_between(Quat::IDENTITY);
    assert!(
        mid_rot > root_rot,
        "stiffer root ({root_rot}) should rotate less than flexible mid joint ({mid_rot})"
    );
}

#[test]
fn look_at_custom_bone_axes_and_back_angle_disengage() {
    // Rig where head aims along +X with up +Y (e.g. non-standard DCC export)
    let mut b = SkeletonBuilder::new();
    let root = b.add_joint("Root", None, Transform::IDENTITY);
    let head = b.add_joint(
        "Head",
        Some(root),
        Transform::from_translation(Vec3::new(0.0, 1.6, 0.0)),
    );
    let skel = b.build().unwrap();

    let mut cfg = LookAtConfig::new(
        vec![
            LookAtBone::new(head, 1.0, LookAtLimits::from_degrees(60.0, 40.0, 40.0), 0.0)
                .with_axes(Vec3::X, Vec3::Y),
        ],
        vec![],
    );
    cfg.max_engage_angle_rad = 110.0_f32.to_radians();

    let mut solver = LookAtSolver::new(&skel, cfg).unwrap();
    let mut wp = WorldPose::new(skel.len());

    // Target 30 deg off +X toward -Z -> should aim dead-on
    let mut pose = skel.rest_pose();
    let tgt = Vec3::new(4.0, 2.0, -2.0);
    let rep = solver
        .solve(
            &skel,
            &mut pose,
            &mut wp,
            LookAtTarget::new(tgt, 1.0),
            Transform::IDENTITY,
            1.0 / 60.0,
        )
        .unwrap();
    assert!(rep.final_aim_error_rad.to_degrees() < 0.5);

    // Target behind (-X, > 110 deg) -> auto-disengages back to rest orientation!
    let mut pose_back = skel.rest_pose();
    solver
        .solve(
            &skel,
            &mut pose_back,
            &mut wp,
            LookAtTarget::new(Vec3::new(-5.0, 1.6, 0.1), 1.0),
            Transform::IDENTITY,
            1.0 / 60.0,
        )
        .unwrap();
    assert!(
        pose_back.locals[head]
            .rotation
            .angle_between(Quat::IDENTITY)
            < 1e-5
    );
}

#[test]
fn foot_ik_cliff_edge_safety_heuristic_lock_and_quadruped_ramp() {
    // 1. Cliff-edge safety: left foot on y=0.0, right foot over a -10m cliff must NOT drag pelvis down!
    let rig = build_humanoid_rig();
    let mut solver = build_biped_foot_solver(&rig, true);
    let mut wp = WorldPose::new(rig.skeleton.len());
    let cliff = ClosureRaycaster(|ray: GroundRay| {
        if ray.origin.x >= 0.0 {
            FlatGround { height: 0.0 }.raycast_ground(ray)
        } else {
            FlatGround { height: -10.0 }.raycast_ground(ray)
        }
    });
    let mut pose = rig.skeleton.rest_pose();
    let rep = solver
        .solve(
            &rig.skeleton,
            &mut pose,
            &mut wp,
            &cliff,
            Transform::IDENTITY,
            &FootIkInput::default(),
            0.0,
        )
        .unwrap();
    assert!(
        rep.pelvis_offset_y.abs() < 1e-4,
        "cliff drop must not collapse pelvis, got {}",
        rep.pelvis_offset_y
    );

    // 2. Heuristic foot lock (no plant curve): stationary foot on ground locks automatically,
    // and lifting foot above unlock_height releases the lock!
    let mut h_solver = build_biped_foot_solver(&rig, true);
    let flat = FlatGround { height: 0.0 };
    let dt = 1.0 / 60.0;
    let mut p_stand = rig.skeleton.rest_pose();
    let r_stand = h_solver
        .solve(
            &rig.skeleton,
            &mut p_stand,
            &mut wp,
            &flat,
            Transform::IDENTITY,
            &FootIkInput::default(),
            dt,
        )
        .unwrap();
    assert_eq!(
        r_stand.locked_count, 2,
        "stationary grounded feet should lock heuristically"
    );

    // Raise left leg into swing phase (hip flexion + knee bend lifting ankle well off ground)
    let mut p_swing = rig.skeleton.rest_pose();
    p_swing.locals[rig.left_hip].rotation = Quat::from_rotation_x(-0.85);
    p_swing.locals[rig.left_knee].rotation = Quat::from_rotation_x(0.85);
    let r_swing = h_solver
        .solve(
            &rig.skeleton,
            &mut p_swing,
            &mut wp,
            &flat,
            Transform::IDENTITY,
            &FootIkInput::default(),
            dt,
        )
        .unwrap();
    assert!(
        !r_swing.limbs[0].locked,
        "raised swing foot must unlock heuristically"
    );
    assert!(r_swing.limbs[1].locked, "stance foot stays locked");
    assert!(
        r_swing.limbs[0].solved_ankle_world.y > 0.20,
        "swing foot arc height should be preserved above floor"
    );

    // 3. Quadruped 4-leg rig on a 15 deg pitched ramp
    let mut qb = SkeletonBuilder::new();
    let body = qb.add_joint(
        "Body",
        None,
        Transform::from_translation(Vec3::new(0.0, 0.75, 0.0)),
    );
    let mut legs = Vec::new();
    for (name, x, z) in [
        ("FL", 0.20, 0.40),
        ("FR", -0.20, 0.40),
        ("BL", 0.20, -0.40),
        ("BR", -0.20, -0.40),
    ] {
        let h = qb.add_joint(
            format!("{name}_Hip"),
            Some(body),
            Transform::from_translation(Vec3::new(x, -0.05, z)),
        );
        let k = qb.add_joint(
            format!("{name}_Knee"),
            Some(h),
            Transform::from_translation(Vec3::new(0.0, -0.34, 0.12)),
        );
        let a = qb.add_joint(
            format!("{name}_Ankle"),
            Some(k),
            Transform::from_translation(Vec3::new(0.0, -0.30, -0.12)),
        );
        legs.push(FootLimbConfig::humanoid_leg(name, h, k, a, 0.06));
    }
    let q_skel = qb.build().unwrap();
    let mut q_cfg = FootIkConfig::new(body, legs);
    q_cfg.pelvis_half_life_s = 0.0;
    q_cfg.foot_height_half_life_s = 0.0;
    q_cfg.slope_half_life_s = 0.0;
    let mut q_solver = FootIkSolver::new(&q_skel, q_cfg).unwrap();
    let mut q_pose = q_skel.rest_pose();
    let mut q_wp = WorldPose::new(q_skel.len());
    let ramp = SlopedGround::from_pitch_z(Vec3::ZERO, 15.0_f32.to_radians());

    let q_rep = q_solver
        .solve(
            &q_skel,
            &mut q_pose,
            &mut q_wp,
            &ramp,
            Transform::IDENTITY,
            &FootIkInput::default(),
            0.0,
        )
        .unwrap();
    assert_eq!(q_rep.limbs.len(), 4);
    // Front legs (+Z) are uphill of back legs (-Z)
    assert!(q_rep.limbs[0].solved_ankle_world.y > q_rep.limbs[2].solved_ankle_world.y + 0.15);
    for (i, lr) in q_rep.limbs.iter().enumerate() {
        assert!(lr.grounded_hit);
        assert!(
            (lr.solved_ankle_world.y - (lr.hit_point.y + 0.06)).abs() < 0.01,
            "quadruped leg {i} missed ramp surface"
        );
    }
}
