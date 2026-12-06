use aether_motion::{
    BoneChannel, Clip, ClipFrame, FeatureSchema, GamepadInput, Inertialization, JointMotion,
    PoseDatabase, PoseId, PoseQuery, RootSample, SearchOptions, SearchScratch, TrajectoryChannel,
    TrajectoryPredictor, TrajectorySample, TrajectorySettings,
};
use glam::{Quat, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

const STEP: f32 = 0.125;
const REST: RootSample = RootSample {
    position: Vec3::ZERO,
    yaw: 0.0,
};
const FORWARD: TrajectorySample = TrajectorySample {
    position: Vec2::ZERO,
    facing: Vec2::Y,
};
const SETTINGS: TrajectorySettings = TrajectorySettings {
    dead_zone: 0.2,
    max_speed: 4.0,
    velocity_half_life: 0.2,
    facing_half_life: 0.5,
};
const PAD: GamepadInput = GamepadInput {
    movement: Vec2::Y,
    look: Vec2::ZERO,
    camera_yaw: 0.0,
};
const JOINT: JointMotion = JointMotion {
    translation: Vec3::ZERO,
    rotation: Quat::IDENTITY,
    scale: Vec3::ONE,
    linear_velocity: Vec3::ZERO,
    angular_velocity: Vec3::ZERO,
    scale_velocity: Vec3::ZERO,
};

fn trajectory(seconds: f32) -> TrajectoryChannel {
    TrajectoryChannel {
        seconds,
        position_weight: 1.0,
        facing_weight: 1.0,
    }
}

fn bone(joint: usize) -> BoneChannel {
    BoneChannel {
        joint,
        position_weight: 1.0,
        velocity_weight: 1.0,
    }
}

#[test]
fn stick_drives_a_search_cut_and_blends_from_the_visible_pose() {
    let schema = FeatureSchema::new(
        vec![bone(0), bone(1)],
        [0.25, 0.5, 1.0]
            .map(|seconds| TrajectoryChannel {
                position_weight: 8.0,
                ..trajectory(seconds)
            })
            .to_vec(),
    )
    .unwrap();
    let build_joints = |speed: f32| {
        (0..=8)
            .map(|i| {
                let phase = i as f32 / 8.0 * TAU;
                let stride = 0.12 * speed * phase.sin();
                let root = Vec3::Z * (i as f32 * STEP * speed);
                [
                    root + Vec3::new(-0.14, 0.1 * phase.cos().max(0.0), stride),
                    root + Vec3::new(0.14, 0.1 * (-phase.cos()).max(0.0), -stride),
                ]
            })
            .collect::<Vec<_>>()
    };
    let walking = build_joints(1.0);
    let running = build_joints(4.0);
    let walk = make_frames(1.0, &walking);
    let run = make_frames(4.0, &running);
    let clip = Clip {
        id: 1,
        sample_interval: STEP,
        looping: true,
        cost_bias: 0.0,
        frames: &walk,
    };
    let db = PoseDatabase::build(
        schema,
        &[
            clip,
            Clip {
                id: 2,
                frames: &run,
                ..clip
            },
        ],
    )
    .unwrap();
    let predictor = TrajectoryPredictor::new(TrajectorySettings {
        velocity_half_life: 0.05,
        ..SETTINGS
    })
    .unwrap();
    let mut desired = [FORWARD; 3];
    let mut scratch = SearchScratch::default();
    let mut outputs = Vec::new();
    for _ in 0..2 {
        predictor
            .predict(db.schema(), walk[3].root, Vec2::Y, PAD, &mut desired)
            .unwrap();
        let result = db
            .search(
                PoseQuery {
                    previous: walk[2],
                    current: walk[3],
                    delta_seconds: STEP,
                    trajectory: &desired,
                },
                SearchOptions::default(),
                &mut scratch,
            )
            .unwrap();
        assert_eq!(result.pose.clip, 2);
        assert_eq!(
            result.time_seconds,
            f64::from(STEP) * f64::from(result.pose.frame)
        );
        let outgoing = JointMotion {
            translation: walk[3].bone_positions[0] - walk[3].root.position,
            ..JOINT
        };
        let incoming = JointMotion {
            translation: run[result.pose.frame as usize].bone_positions[0]
                - run[result.pose.frame as usize].root.position,
            ..JOINT
        };
        let blend = Inertialization::new(outgoing, incoming, 0.125).unwrap();
        assert_eq!(blend.sample(incoming, 0.0).unwrap(), outgoing);
        let halfway = blend.sample(incoming, 0.125).unwrap();
        assert!(halfway
            .translation
            .abs_diff_eq((outgoing.translation + incoming.translation) * 0.5, 1.0e-6));
        outputs.push((desired, result, halfway));
    }
    assert_eq!(outputs[0], outputs[1]);
}

fn make_frames(speed: f32, joints: &[[Vec3; 2]]) -> Vec<ClipFrame<'_>> {
    joints
        .iter()
        .enumerate()
        .map(|(i, bones)| ClipFrame {
            root: RootSample {
                position: Vec3::Z * (i as f32 * STEP * speed),
                ..REST
            },
            bone_positions: bones,
        })
        .collect()
}

#[test]
fn bone_velocity_breaks_pose_ties_and_continuing_cost_can_keep_or_release_a_pose() {
    let frame = |bones| ClipFrame {
        root: REST,
        bone_positions: bones,
    };
    let still = frame(&[Vec3::ZERO]);
    let negative = frame(&[Vec3::NEG_X]);
    let positive = frame(&[Vec3::X]);
    let a = [negative, still];
    let b = [positive, still];
    let clip = Clip {
        id: 1,
        sample_interval: STEP,
        looping: false,
        cost_bias: 0.0,
        frames: &a,
    };
    let clips = [
        Clip {
            id: 2,
            frames: &b,
            ..clip
        },
        clip,
    ];
    let db =
        PoseDatabase::build(FeatureSchema::new(vec![bone(0)], vec![]).unwrap(), &clips).unwrap();
    let query = PoseQuery {
        previous: positive,
        current: still,
        delta_seconds: STEP,
        trajectory: &[],
    };
    let mut scratch = SearchScratch::default();
    let match_pose =
        |scratch: &mut SearchScratch, options| db.search(query, options, scratch).unwrap().pose;
    let continuing = PoseId { clip: 1, frame: 1 };
    assert_eq!(
        match_pose(&mut scratch, SearchOptions::default()),
        PoseId { clip: 2, frame: 1 }
    );
    let options = SearchOptions {
        continuing_pose: Some(continuing),
        continuing_cost_bias: -20.0,
    };
    assert_eq!(match_pose(&mut scratch, options), continuing);
    assert_eq!(
        match_pose(
            &mut scratch,
            SearchOptions {
                continuing_pose: Some(PoseId { clip: 2, frame: 1 }),
                continuing_cost_bias: 20.0
            }
        ),
        continuing
    );

    let positions_only = FeatureSchema::new(
        vec![BoneChannel {
            velocity_weight: 0.0,
            ..bone(0)
        }],
        vec![],
    )
    .unwrap();
    let db = PoseDatabase::build(positions_only, &clips).unwrap();
    assert_eq!(db.pose_count(), 4);
    assert_eq!(
        db.search(query, SearchOptions::default(), &mut scratch)
            .unwrap()
            .pose,
        continuing
    );
}

#[test]
fn nominal_end_time_is_searchable_without_padding_a_short_clip() {
    let schema = FeatureSchema::new(vec![], vec![trajectory(0.3)]).unwrap();
    let frame = ClipFrame {
        root: REST,
        bone_positions: &[],
    };
    let frames = [frame; 4];
    let clip = Clip {
        id: 0,
        sample_interval: 0.1,
        looping: false,
        cost_bias: 0.0,
        frames: &frames,
    };
    assert_eq!(
        PoseDatabase::build(schema.clone(), &[clip])
            .unwrap()
            .pose_count(),
        1
    );
    assert_eq!(
        PoseDatabase::build(
            schema,
            &[Clip {
                frames: &frames[..3],
                ..clip
            }]
        )
        .unwrap_err()
        .code(),
        "AE-MM-0002"
    );
}

#[test]
fn gamepad_predicts_acceleration_braking_camera_relative_strafe_and_short_turn() {
    let schema = FeatureSchema::new(vec![], vec![trajectory(0.5), trajectory(1.0)]).unwrap();
    let predictor = TrajectoryPredictor::new(SETTINGS).unwrap();
    let mut out = [FORWARD; 2];
    let sideways = GamepadInput {
        movement: Vec2::new(0.0, 10.0),
        look: -Vec2::X,
        camera_yaw: FRAC_PI_2,
    };
    predictor
        .predict(&schema, REST, Vec2::ZERO, sideways, &mut out)
        .unwrap();
    let integral = |t: f32| {
        (1.0 - (-std::f32::consts::LN_2 / SETTINGS.velocity_half_life * t).exp())
            * SETTINGS.velocity_half_life
            / std::f32::consts::LN_2
    };
    assert!(out[0]
        .position
        .abs_diff_eq(Vec2::X * (4.0 * (0.5 - integral(0.5))), 1.0e-6));
    assert!(out[0].facing.abs_diff_eq(Vec2::Y, 1.0e-6));

    let braking = GamepadInput {
        movement: Vec2::splat(0.1),
        ..PAD
    };
    predictor
        .predict(&schema, REST, Vec2::Y * 4.0, braking, &mut out)
        .unwrap();
    assert!(out[1]
        .position
        .abs_diff_eq(Vec2::Y * (4.0 * integral(1.0)), 1.0e-6));
    assert_eq!(out[1].facing, Vec2::Y);

    let nearly_back = RootSample {
        yaw: PI - 0.1,
        ..REST
    };
    let across_seam = GamepadInput {
        movement: Vec2::ZERO,
        look: Vec2::Y,
        camera_yaw: -PI + 0.1,
    };
    predictor
        .predict(&schema, nearly_back, Vec2::ZERO, across_seam, &mut out)
        .unwrap();
    assert!(out[0]
        .facing
        .abs_diff_eq(Vec2::new(0.1_f32.sin(), 0.1_f32.cos()), 1.0e-6));
    assert_eq!(out[0].position, Vec2::ZERO);
}

#[test]
fn inertial_rotation_preserves_velocity_on_moving_targets_and_repeated_cuts() {
    let outgoing = JointMotion {
        translation: Vec3::new(1.0, 2.0, 3.0),
        rotation: Quat::from_rotation_x(PI - 0.05),
        scale: Vec3::splat(2.0),
        linear_velocity: Vec3::new(4.0, 0.0, 1.0),
        angular_velocity: Vec3::new(0.5, -1.1, 2.0),
        scale_velocity: Vec3::splat(0.2),
    };
    let incoming = JointMotion {
        rotation: -Quat::from_rotation_z(0.5),
        linear_velocity: Vec3::splat(0.25),
        angular_velocity: Vec3::new(0.4, 1.3, -0.7),
        scale_velocity: Vec3::splat(0.1),
        ..JOINT
    };
    let blend = Inertialization::new(outgoing, incoming, 0.15).unwrap();
    let at_cut = blend.sample(incoming, 0.0).unwrap();
    assert_joint_near(at_cut, outgoing);
    let target = |t| JointMotion {
        translation: incoming.translation + incoming.linear_velocity * t,
        rotation: Quat::from_scaled_axis(incoming.angular_velocity * t) * incoming.rotation,
        scale: incoming.scale + incoming.scale_velocity * t,
        ..incoming
    };
    let t = 0.06;
    let dt = 0.0001;
    let a = blend.sample(target(t - dt), t - dt).unwrap();
    let b = blend.sample(target(t), t).unwrap();
    let c = blend.sample(target(t + dt), t + dt).unwrap();
    let numerical_angular = (c.rotation * a.rotation.conjugate()).to_scaled_axis() / (2.0 * dt);
    assert!(numerical_angular.abs_diff_eq(b.angular_velocity, 0.002));
    assert!(((c.translation - a.translation) / (2.0 * dt)).abs_diff_eq(b.linear_velocity, 0.003));
    assert_joint_near(
        Inertialization::new(b, JOINT, 0.1)
            .unwrap()
            .sample(JOINT, 0.0)
            .unwrap(),
        b,
    );
    assert_joint_near(blend.sample(target(8.0), 8.0).unwrap(), target(8.0));

    let antipodal = JointMotion {
        rotation: -Quat::IDENTITY,
        ..JOINT
    };
    assert_joint_near(
        Inertialization::new(JOINT, antipodal, 0.2)
            .unwrap()
            .sample(antipodal, 0.1)
            .unwrap(),
        JOINT,
    );
}

fn assert_joint_near(actual: JointMotion, expected: JointMotion) {
    assert!(actual.rotation.dot(expected.rotation).abs() > 0.999_999);
    assert!(actual.translation.abs_diff_eq(expected.translation, 1.0e-6));
    assert!(actual.scale.abs_diff_eq(expected.scale, 1.0e-6));
    assert!(actual
        .linear_velocity
        .abs_diff_eq(expected.linear_velocity, 1.0e-6));
    assert!(actual
        .angular_velocity
        .abs_diff_eq(expected.angular_velocity, 1.0e-6));
    assert!(actual
        .scale_velocity
        .abs_diff_eq(expected.scale_velocity, 1.0e-6));
}

#[test]
fn small_rotation_residual_survives_a_cut() {
    let outgoing = JointMotion {
        rotation: Quat::from_rotation_x(1.0e-9),
        ..JOINT
    };
    let blend = Inertialization::new(outgoing, JOINT, 0.125).unwrap();
    let cut = blend.sample(JOINT, 0.0).unwrap();
    assert!((cut.rotation.x - outgoing.rotation.x).abs() < 1.0e-16);
    let halfway = blend.sample(JOINT, 0.125).unwrap();
    assert!((halfway.rotation.x - 0.5 * outgoing.rotation.x).abs() < 1.0e-16);
}

#[test]
fn validation_rejects_malformed_schema_clips_queries_and_blends() {
    for (bones, future) in [
        (vec![], vec![]),
        (vec![bone(0), bone(0)], vec![]),
        (
            vec![BoneChannel {
                position_weight: f32::NAN,
                ..bone(0)
            }],
            vec![],
        ),
        (vec![], vec![trajectory(0.5), trajectory(0.25)]),
        (vec![], vec![trajectory(0.0)]),
    ] {
        assert_eq!(
            FeatureSchema::new(bones, future).unwrap_err().code(),
            "AE-MM-0001"
        );
    }
    let schema = FeatureSchema::new(vec![bone(0)], vec![trajectory(STEP)]).unwrap();
    let good = ClipFrame {
        root: REST,
        bone_positions: &[Vec3::ZERO],
    };
    let missing = ClipFrame {
        bone_positions: &[],
        ..good
    };
    let frames = [good, good, good];
    let clip = Clip {
        id: 1,
        sample_interval: STEP,
        looping: false,
        cost_bias: 0.0,
        frames: &frames,
    };
    for clips in [
        vec![],
        vec![clip, clip],
        vec![Clip {
            frames: &[good],
            ..clip
        }],
        vec![Clip {
            frames: &[good, good],
            ..clip
        }],
        vec![Clip {
            frames: &[good, missing, good],
            ..clip
        }],
        vec![Clip {
            sample_interval: f32::INFINITY,
            ..clip
        }],
    ] {
        assert_eq!(
            PoseDatabase::build(schema.clone(), &clips)
                .unwrap_err()
                .code(),
            "AE-MM-0002"
        );
    }
    let db = PoseDatabase::build(schema, &[clip]).unwrap();
    let query = PoseQuery {
        previous: good,
        current: good,
        delta_seconds: STEP,
        trajectory: &[FORWARD],
    };
    let mut scratch = SearchScratch::default();
    for bad in [
        PoseQuery {
            previous: missing,
            ..query
        },
        PoseQuery {
            delta_seconds: 0.0,
            ..query
        },
        PoseQuery {
            trajectory: &[],
            ..query
        },
        PoseQuery {
            trajectory: &[TrajectorySample {
                facing: Vec2::ZERO,
                ..FORWARD
            }],
            ..query
        },
    ] {
        assert_eq!(
            db.search(bad, SearchOptions::default(), &mut scratch)
                .unwrap_err()
                .code(),
            "AE-MM-0003"
        );
    }
    assert_eq!(
        db.search(query, SearchOptions::default(), &mut scratch)
            .unwrap()
            .pose,
        PoseId { clip: 1, frame: 1 }
    );

    assert_eq!(
        TrajectoryPredictor::new(TrajectorySettings {
            dead_zone: 1.0,
            ..SETTINGS
        })
        .unwrap_err()
        .code(),
        "AE-MM-0004"
    );
    let predictor = TrajectoryPredictor::new(SETTINGS).unwrap();
    let mut output = [FORWARD];
    assert_eq!(
        predictor
            .predict(
                db.schema(),
                REST,
                Vec2::ZERO,
                GamepadInput {
                    camera_yaw: f32::NAN,
                    ..PAD
                },
                &mut output
            )
            .unwrap_err()
            .code(),
        "AE-MM-0004"
    );
    assert_eq!(
        predictor
            .predict(db.schema(), REST, Vec2::ZERO, PAD, &mut [])
            .unwrap_err()
            .code(),
        "AE-MM-0004"
    );
    assert_eq!(output, [FORWARD]);

    let bad_rotation = JointMotion {
        rotation: Quat::from_array([0.0; 4]),
        ..JOINT
    };
    assert_eq!(
        Inertialization::new(JOINT, bad_rotation, 0.1)
            .unwrap_err()
            .code(),
        "AE-MM-0005"
    );
    assert_eq!(
        Inertialization::new(JOINT, JOINT, 0.0).unwrap_err().code(),
        "AE-MM-0005"
    );
    let blend = Inertialization::new(JOINT, JOINT, 0.1).unwrap();
    assert_eq!(blend.sample(JOINT, -0.01).unwrap_err().code(), "AE-MM-0005");
}
