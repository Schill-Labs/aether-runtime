use aether_sequencer::*;
use std::path::PathBuf;

fn shot(duration: Tick) -> Sequence {
    Sequence {
        id: "shot".into(),
        duration,
        playback_range: TimeRange::new(0, duration),
        tracks: vec![Track::Visibility {
            binding: "performer".into(),
            keys: vec![Key {
                tick: 0,
                value: true,
            }],
        }],
    }
}

fn job() -> RenderMovieJob {
    RenderMovieJob {
        sequence: "shot".into(),
        range: None,
        frame_rate: Rate::new(24_000, 1001),
        resolution: [3840, 2160],
        output_dir: PathBuf::from("renders").join("shot"),
        format: RenderFormat::OpenExr,
    }
}

#[test]
fn take_preserves_provenance_metadata_and_evaluates_captured_tracks() {
    let take = Take {
        slate: "opening".into(),
        number: 2,
        source_sequence: Some("layout".into()),
        capture_start: 100,
        sample_rate: Rate::new(30_000, 1001),
        sequence: shot(30),
    };
    let restored: Take = serde_json::from_slice(&serde_json::to_vec(&take).unwrap()).unwrap();
    assert_eq!(take, restored);
    restored.validate().unwrap();
    let library = SequenceLibrary::new([restored.sequence]).unwrap();
    assert!(library.timeline("shot").unwrap().evaluate(18).visibility["performer"]);

    for change in [
        Take {
            number: 0,
            ..take.clone()
        },
        Take {
            slate: " ".into(),
            ..take.clone()
        },
        Take {
            capture_start: Tick::MAX - 1,
            ..take.clone()
        },
        Take {
            sample_rate: Rate::new(0, 1),
            ..take.clone()
        },
        Take {
            source_sequence: Some("".into()),
            ..take.clone()
        },
    ] {
        assert_eq!(
            change.validate().unwrap_err().diagnostic().code,
            "AE-SQ-0005"
        );
    }
    let invalid_asset = Take {
        sequence: shot(0),
        ..take
    };
    assert_eq!(
        invalid_asset.validate().unwrap_err().diagnostic().code,
        "AE-SQ-0001"
    );
}

#[test]
fn render_plan_uses_exact_ntsc_steps_and_schedules_independent_frames() {
    let mut asset = shot(60_000);
    asset.playback_range = TimeRange::new(10_000, 40_031);
    let library = SequenceLibrary::new([asset]).unwrap();
    let job = job();
    let restored: RenderMovieJob =
        serde_json::from_slice(&serde_json::to_vec(&job).unwrap()).unwrap();
    assert_eq!(job, restored);
    let plan = restored.plan(&library).unwrap();
    assert_eq!(plan.job(), &job);
    assert_eq!(plan.range(), TimeRange::new(10_000, 40_031));
    assert_eq!(plan.frame_count(), 4);
    assert_eq!(
        plan.frames().collect::<Vec<_>>(),
        [(0, 10_000), (1, 20_010), (2, 30_020), (3, 40_030)]
    );
    assert_eq!(plan.frames().next_back(), Some((3, 40_030)));
    assert_eq!(plan.frame_tick(2), Some(30_020));
    assert_eq!(plan.frame_tick(4), None);
    assert_eq!(
        plan.frame_path(3),
        Some(job.output_dir.join("frame_000003.exr"))
    );
    assert_eq!(plan.frame_path(4), None);
    assert!(
        plan.timeline()
            .evaluate(plan.frame_tick(3).unwrap())
            .visibility["performer"]
    );

    let short = RenderMovieJob {
        range: Some(TimeRange::new(2, 10_012)),
        format: RenderFormat::Png,
        ..job
    };
    let plan = short.plan(&library).unwrap();
    assert_eq!(plan.frames().collect::<Vec<_>>(), [(0, 2)]);
    assert!(plan.frame_path(0).unwrap().ends_with("frame_000000.png"));
}

#[test]
fn non_integral_render_rate_recomputes_positions_without_accumulating_error() {
    let library = SequenceLibrary::new([shot(1_200_000)]).unwrap();
    let job = RenderMovieJob {
        frame_rate: Rate::new(7, 2),
        ..job()
    };
    let plan = job.plan(&library).unwrap();
    assert_eq!(plan.frame_count(), 18);
    assert_eq!(plan.frame_tick(1), Some(68_571));
    assert_eq!(plan.frame_tick(7), Some(480_000));
    assert_eq!(plan.frame_tick(14), Some(960_000));
    assert_eq!(plan.frame_tick(17), Some(1_165_714));
}

#[test]
fn render_plan_validates_jobs_and_handles_the_last_representable_frame() {
    let library = SequenceLibrary::new([shot(Tick::MAX)]).unwrap();
    let job = job();
    for invalid in [
        RenderMovieJob {
            resolution: [0, 1080],
            ..job.clone()
        },
        RenderMovieJob {
            output_dir: PathBuf::new(),
            ..job.clone()
        },
        RenderMovieJob {
            frame_rate: Rate::new(24, 0),
            ..job.clone()
        },
        RenderMovieJob {
            frame_rate: Rate::new(240_001, 1),
            ..job.clone()
        },
        RenderMovieJob {
            range: Some(TimeRange::new(9, 9)),
            ..job.clone()
        },
        RenderMovieJob {
            range: Some(TimeRange::new(-1, 5)),
            ..job.clone()
        },
    ] {
        assert_eq!(
            invalid.plan(&library).unwrap_err().diagnostic().code,
            "AE-SQ-0006"
        );
    }
    let missing = RenderMovieJob {
        sequence: "missing".into(),
        ..job.clone()
    };
    assert_eq!(
        missing.plan(&library).unwrap_err().diagnostic().code,
        "AE-SQ-0004"
    );

    let fast = RenderMovieJob {
        frame_rate: Rate::new(TICKS_PER_SECOND as u32, 1),
        ..job
    };
    let plan = fast.plan(&library).unwrap();
    assert_eq!(plan.frame_count(), Tick::MAX as u64);
    assert_eq!(
        plan.frames().next_back(),
        Some((Tick::MAX as u64 - 1, Tick::MAX - 1))
    );
    assert_eq!(plan.frame_tick(u64::MAX), None);
}
