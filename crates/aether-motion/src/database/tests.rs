use super::*;
use crate::{BoneChannel, RootSample, TrajectoryChannel};
use glam::{Vec2, Vec3};

fn frame(position: Vec3, yaw: f32, bones: &[Vec3]) -> ClipFrame<'_> {
    ClipFrame {
        root: RootSample { position, yaw },
        bone_positions: bones,
    }
}

#[test]
fn curved_loop_preserves_world_transform_across_seams() {
    let start = Vec3::new(2.0, 0.0, 3.0);
    let middle = Vec3::new(2.5, 0.0, 3.0);
    let end = Vec3::new(3.0, 0.0, 3.0);
    let bone_start = [start + Vec3::X];
    let bone_mid = [middle + Vec3::X];
    let bone_end = [end - Vec3::Z];
    let frames = [
        frame(start, 0.0, &bone_start),
        frame(middle, 0.0, &bone_mid),
        frame(end, std::f32::consts::FRAC_PI_2, &bone_end),
    ];
    let schema = FeatureSchema::new(
        vec![BoneChannel {
            joint: 0,
            position_weight: 1.0,
            velocity_weight: 1.0,
        }],
        [0.375, 0.5]
            .map(|seconds| TrajectoryChannel {
                seconds,
                position_weight: 1.0,
                facing_weight: 1.0,
            })
            .to_vec(),
    )
    .unwrap();
    let clip = Clip {
        id: 1,
        sample_interval: 0.125,
        looping: true,
        cost_bias: 0.0,
        frames: &frames,
    };
    let mut poses = Vec::new();
    let mut rows = Vec::new();
    index_clip(&schema, &clip, &mut poses, &mut rows).unwrap();
    assert_eq!(poses.len(), 2);
    // Previous joint is the middle sample transformed by the inverse cycle.
    // Future roots are one and a half cycles, then two cycles ahead of frame zero.
    let expected = [
        1.0, 0.0, 0.0, 8.0, 0.0, -4.0, 1.0, -0.5, 1.0, 0.0, 1.0, -1.0, 0.0, -1.0,
    ];
    for (&actual, expected) in rows.iter().zip(expected) {
        assert!((actual - expected).abs() < 1.0e-6, "{actual} != {expected}");
    }
}

#[test]
fn kd_tree_matches_exhaustive_search_with_weights_and_signed_biases() {
    let schema = FeatureSchema::new(
        vec![BoneChannel {
            joint: 0,
            position_weight: 0.25,
            velocity_weight: 0.0,
        }],
        vec![TrajectoryChannel {
            seconds: 0.25,
            position_weight: 3.0,
            facing_weight: 0.5,
        }],
    )
    .unwrap();
    let positions: Vec<_> = (0..64)
        .map(|frame| {
            [Vec3::new(
                (frame as f32 * 0.3).sin(),
                0.0,
                frame as f32 * 0.2,
            )]
        })
        .collect();
    let frames: Vec<_> = positions
        .iter()
        .map(|bone| frame(bone[0], bone[0].x, bone))
        .collect();
    let clip = Clip {
        id: 2,
        sample_interval: 0.25,
        looping: false,
        cost_bias: -1.0,
        frames: &frames,
    };
    let clips = [
        clip,
        Clip {
            id: 5,
            cost_bias: 0.5,
            sample_interval: 0.125,
            ..clip
        },
    ];
    let db = PoseDatabase::build(schema.clone(), &clips).unwrap();
    let reordered = PoseDatabase::build(schema, &[clips[1], clips[0]]).unwrap();
    let mut seed = 982_511_u32;
    let mut random = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 32_768.0 - 1.0
    };
    let mut scratch = SearchScratch::default();
    for tick in 1..64 {
        let yaw = random();
        let trajectory = [TrajectorySample {
            position: Vec2::new(random(), random()),
            facing: Vec2::new(yaw.sin(), yaw.cos()),
        }];
        let query = PoseQuery {
            previous: frames[tick - 1],
            current: frames[tick],
            delta_seconds: 0.25,
            trajectory: &trajectory,
        };
        let options = SearchOptions {
            continuing_pose: Some(PoseId {
                clip: 5,
                frame: tick as u32,
            }),
            continuing_cost_bias: 30.0 * random(),
        };
        let winner = db.search(query, options, &mut scratch).unwrap();
        let exhaustive = (0..db.pose_count())
            .map(|index| {
                let mut result = db.score(index, &scratch.row);
                if options.continuing_pose == Some(result.pose) {
                    result.cost += f64::from(options.continuing_cost_bias);
                }
                result
            })
            .min_by(|a, b| {
                a.cost
                    .partial_cmp(&b.cost)
                    .unwrap()
                    .then(a.pose.cmp(&b.pose))
            })
            .unwrap();
        assert_eq!(winner, exhaustive);
        assert_eq!(
            winner,
            reordered.search(query, options, &mut scratch).unwrap()
        );
    }
}

#[test]
fn generated_locomotion_chooses_the_requested_speed() {
    let schema = FeatureSchema::new(
        vec![],
        vec![TrajectoryChannel {
            seconds: 0.25,
            position_weight: 1.0,
            facing_weight: 1.0,
        }],
    )
    .unwrap();
    let samples = |speed| {
        (0..5)
            .map(|i| frame(Vec3::Z * (i as f32 * speed * 0.125), 0.0, &[]))
            .collect::<Vec<_>>()
    };
    let walk = samples(1.0);
    let run = samples(4.0);
    let db = PoseDatabase::build(
        schema,
        &[
            Clip {
                id: 7,
                sample_interval: 0.125,
                looping: false,
                cost_bias: 0.0,
                frames: &walk,
            },
            Clip {
                id: 2,
                sample_interval: 0.125,
                looping: true,
                cost_bias: 0.0,
                frames: &run,
            },
        ],
    )
    .unwrap();
    assert_eq!(db.pose_count(), 7);
    let mut scratch = SearchScratch::default();
    for (speed, clip) in [(1.0, 7), (4.0, 2)] {
        let trajectory = [TrajectorySample {
            position: Vec2::Y * (speed * 0.25),
            facing: Vec2::Y,
        }];
        let query = PoseQuery {
            previous: walk[0],
            current: walk[1],
            delta_seconds: 0.125,
            trajectory: &trajectory,
        };
        let best = db
            .search(query, SearchOptions::default(), &mut scratch)
            .unwrap();
        assert_eq!(best.pose, PoseId { clip, frame: 0 });
        assert_eq!(best.feature_cost, 0.0);
    }
}

#[test]
fn diagnostic_catalog_is_current() {
    assert_eq!(
        aether_diag::codes::catalog_pretty(),
        include_str!("../../../../docs/diag/codes.json").replace("\r\n", "\n")
    );
}
