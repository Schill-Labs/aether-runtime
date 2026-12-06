//! Comprehensive deterministic QA test suite for `aether-bots`.
//!
//! All tests use fixed seeds and [`SyntheticClock`] (zero wall-clock, zero network, zero GPU).

use aether_bots::{
    BotInput, BotRunner, BotRunnerConfig, BotWorld, CellCoord, CiExitCode, CoverageConfig,
    CrashCaptureConfig, ExitCodePolicy, FindingKind, FrameSpikeDetector, FrontierExplorerConfig,
    FrontierExplorerPolicy, FuzzerConfig, InputFuzzerPolicy, InputSpan, MockGridWorld,
    MockWorldConfig, ObjectiveFollowerPolicy, PlaytestBotReport, RandomWalkPolicy, ReplayPolicy,
    ReproTrace, SoftLockConfig, SpikeConfig, StuckConfig, StuckRecoveryMode, SyntheticClock,
    REPORT_SCHEMA,
};
use aether_diag::{Report as DiagReport, Severity};
use std::collections::BTreeSet;

fn base_config(seed: u64, ticks: u64) -> BotRunnerConfig {
    BotRunnerConfig {
        seed,
        ticks,
        dt: 1.0 / 60.0,
        stuck: StuckConfig {
            no_progress_ticks: 12,
            oscillation_window_ticks: 14,
            cooldown_ticks: 20,
            ..StuckConfig::default()
        },
        ..BotRunnerConfig::default()
    }
}

#[test]
fn frontier_bot_finds_all_planted_stuck_spots_and_defects_in_mock_world() {
    // Map with TWO planted static stuck pockets (K), ONE oscillation trap (~),
    // ONE unguarded hole (H), and ONE clipping seam (C), with open corridor linking both halves.
    let ascii = "\
#########
#S..#..K#
#...#...#
#.~...C.#
#K..#...#
#H..#..O#
#########";
    let mut world =
        MockGridWorld::from_ascii("multi_trap_gauntlet", ascii, MockWorldConfig::default());

    let expected_stuck: BTreeSet<CellCoord> = world.planted_stuck_pockets().into_iter().collect();
    let expected_osc: BTreeSet<CellCoord> = world.planted_oscillation_traps().into_iter().collect();
    let expected_holes: BTreeSet<CellCoord> = world.planted_holes().into_iter().collect();
    let expected_clips: BTreeSet<CellCoord> = world.planted_clipping_seams().into_iter().collect();
    assert_eq!(
        expected_stuck.len(),
        2,
        "two planted stuck pockets expected"
    );
    assert_eq!(expected_osc.len(), 1);
    assert_eq!(expected_holes.len(), 1);
    assert_eq!(expected_clips.len(), 1);

    let mut cfg = base_config(0xBEEF_0001, 1_800);
    cfg.recovery_mode = StuckRecoveryMode::RespawnLastSafe;
    let runner = BotRunner::new(cfg);

    let mut policy = FrontierExplorerPolicy::new(FrontierExplorerConfig {
        waypoint_timeout_ticks: 30,
        max_target_failures: 1,
        ..FrontierExplorerConfig::default()
    });
    let mut clock = SyntheticClock::constant(16.0);
    let report = runner.run(&mut world, &mut policy, &mut clock);

    let found_cell = |f: &aether_bots::Finding| -> CellCoord {
        let arr = f.details["cell"].as_array().expect("finding details.cell");
        CellCoord::new(
            arr[0].as_i64().unwrap() as i32,
            arr[1].as_i64().unwrap() as i32,
        )
    };

    let found_stuck: BTreeSet<CellCoord> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::StuckNoProgress)
        .map(found_cell)
        .collect();
    let found_osc: BTreeSet<CellCoord> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::StuckOscillation)
        .map(found_cell)
        .collect();
    let found_holes: BTreeSet<CellCoord> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::FallOutOfWorld)
        .map(found_cell)
        .collect();
    let found_clips: BTreeSet<CellCoord> = report
        .findings
        .iter()
        .filter(|f| f.kind == FindingKind::Clipping)
        .map(found_cell)
        .collect();

    assert!(
        expected_stuck.is_subset(&found_stuck),
        "missed planted stuck pockets: expected {expected_stuck:?}, got {found_stuck:?}"
    );
    assert!(
        expected_osc.is_subset(&found_osc),
        "missed planted oscillation traps: expected {expected_osc:?}, got {found_osc:?}"
    );
    assert!(
        expected_holes.is_subset(&found_holes),
        "missed planted holes: expected {expected_holes:?}, got {found_holes:?}"
    );
    assert!(
        expected_clips.is_subset(&found_clips),
        "missed planted clipping seams: expected {expected_clips:?}, got {found_clips:?}"
    );
    assert_eq!(report.exit_code, CiExitCode::FindingsFailed.as_i32());
    assert!(!report.passed);
    assert!(!report.diagnostics.ok);
}

#[test]
fn frontier_coverage_reaches_expected_fraction_with_fixed_seed() {
    let mut world = MockGridWorld::preset_open_arena();
    let mut cfg = base_config(42, 1_500);
    cfg.coverage = CoverageConfig {
        target_coverage_fraction: Some(0.95),
        top_hotspots: 5,
    };
    cfg.exit_policy = ExitCodePolicy::strict();

    let runner = BotRunner::new(cfg);
    let mut policy = FrontierExplorerPolicy::default();
    let mut clock = SyntheticClock::constant(16.0);
    let report = runner.run(&mut world, &mut policy, &mut clock);

    assert!(
        report.coverage.coverage_fraction >= 0.95,
        "expected >= 95% coverage, got {:.2}% ({}/{:?})",
        report.coverage.coverage_fraction * 100.0,
        report.coverage.visited_cells,
        report.coverage.known_walkable_cells
    );
    assert!(
        !report
            .findings
            .iter()
            .any(|f| f.kind == FindingKind::LowCoverage),
        "unexpected AE-BOT-0402 on high-coverage run: {:?}",
        report.findings
    );
    assert_eq!(report.exit_code, CiExitCode::Pass.as_i32());
    assert!(report.passed);
    assert!(report.coverage.hotspots.len() <= 5);
    for pair in report.coverage.hotspots.windows(2) {
        assert!(pair[0].visits >= pair[1].visits);
    }

    // Negative check: deliberately short run must fail coverage threshold with AE-BOT-0402.
    let mut short_cfg = base_config(42, 10);
    short_cfg.coverage.target_coverage_fraction = Some(0.90);
    short_cfg.exit_policy.fail_on_low_coverage = true;
    let short_rep = BotRunner::new(short_cfg).run(&mut world, &mut policy, &mut clock);
    assert!(
        short_rep
            .findings
            .iter()
            .any(|f| f.code == "AE-BOT-0402" && f.kind == FindingKind::LowCoverage),
        "short run should emit AE-BOT-0402"
    );
    assert_eq!(short_rep.exit_code, CiExitCode::FindingsFailed.as_i32());
}

#[test]
fn random_walk_and_input_fuzzer_explore_and_stay_clean_on_open_arena() {
    let mut world = MockGridWorld::preset_open_arena();
    let cfg = base_config(777, 400);
    let runner = BotRunner::new(cfg);
    let mut clock = SyntheticClock::constant(16.0);

    let mut rw = RandomWalkPolicy::default();
    let rw_rep = runner.run(&mut world, &mut rw, &mut clock);
    assert!(
        rw_rep.coverage.visited_cells >= 6,
        "random walk should explore multiple cells, visited {}",
        rw_rep.coverage.visited_cells
    );

    let mut fuzzer = InputFuzzerPolicy::new(FuzzerConfig::default());
    let fz_rep = runner.run(&mut world, &mut fuzzer, &mut clock);
    assert!(
        fz_rep.coverage.visited_cells >= 4,
        "input fuzzer should traverse multiple cells, visited {}",
        fz_rep.coverage.visited_cells
    );
    let expanded = fz_rep.repro.expand();
    assert!(
        expanded.iter().any(|r| r.input.jump),
        "fuzzer should exercise jump"
    );
    assert!(
        expanded.iter().any(|r| r.input.sprint),
        "fuzzer should exercise sprint"
    );
    assert!(
        expanded
            .iter()
            .any(|r| r.input.buttons != 0 || r.input.custom_action.is_some()),
        "fuzzer should exercise button chords / custom actions"
    );
}

#[test]
fn objective_follower_completes_all_objectives_cleanly() {
    let ascii = "\
#########
#S..#..O#
#...#...#
#.......#
#O..#..O#
#########";
    let mut world =
        MockGridWorld::from_ascii("objectives_arena", ascii, MockWorldConfig::default());
    let mut cfg = base_config(101, 1_000);
    cfg.stop_on_all_objectives_complete = true;
    let runner = BotRunner::new(cfg);

    let mut policy = ObjectiveFollowerPolicy::default();
    let mut clock = SyntheticClock::constant(16.0);
    let report = runner.run(&mut world, &mut policy, &mut clock);

    assert_eq!(report.exit_code, CiExitCode::Pass.as_i32());
    assert!(report.passed);
    assert!(
        report.ticks_executed < 1_000,
        "expected early stop after completing all objectives, ran {} ticks",
        report.ticks_executed
    );
    assert!(
        world.observe().objectives.iter().all(|o| o.completed),
        "all objectives should be completed"
    );
}

#[test]
fn one_way_door_triggers_soft_lock_detection_without_false_positives() {
    // 1. Soft-lock positive case: bot walks east through '>' one-way door away from objective 'O'.
    let mut world = MockGridWorld::preset_one_way_softlock();
    let mut cfg = base_config(9, 120);
    cfg.soft_lock = SoftLockConfig {
        check_every_ticks: 1,
        confirm_checks: 3,
        report_individual_unreachable: true,
    };
    let runner = BotRunner::new(cfg);
    // Walk east for 40 ticks (crossing through `>` into the locked room), then idle.
    let mut replay = ReplayPolicy::from_spans(vec![
        InputSpan {
            start_tick: 0,
            end_tick: 40,
            input: BotInput::move_xz(1.0, 0.0),
        },
        InputSpan {
            start_tick: 40,
            end_tick: 120,
            input: BotInput::default(),
        },
    ]);
    let mut clock = SyntheticClock::constant(16.0);
    let rep = runner.run(&mut world, &mut replay, &mut clock);

    assert!(
        rep.findings
            .iter()
            .any(|f| f.code == "AE-BOT-0401" && f.kind == FindingKind::SoftLock),
        "expected AE-BOT-0401 soft-lock after crossing one-way door, got {:?}",
        rep.findings
    );
    assert!(
        rep.findings
            .iter()
            .any(|f| f.code == "AE-BOT-0403" && f.kind == FindingKind::UnreachableObjective),
        "expected AE-BOT-0403 unreachable objective warning"
    );
    assert_eq!(rep.summary.soft_locks, 1);
    assert_eq!(rep.exit_code, CiExitCode::FindingsFailed.as_i32());

    // 2. Negative control: walking west toward the objective completes it without any soft-lock.
    let mut clean_world = MockGridWorld::preset_one_way_softlock();
    let mut follower = ObjectiveFollowerPolicy::default();
    let clean_rep = runner.run(&mut clean_world, &mut follower, &mut clock);
    assert!(
        !clean_rep.findings.iter().any(|f| matches!(
            f.kind,
            FindingKind::SoftLock | FindingKind::UnreachableObjective
        )),
        "reachable objective should not trigger soft-lock: {:?}",
        clean_rep.findings
    );
    assert_eq!(clean_rep.exit_code, CiExitCode::Pass.as_i32());
}

#[test]
fn spike_detector_true_positives_and_false_positive_suppression() {
    let cfg = SpikeConfig {
        warmup_ticks: 8,
        rolling_window: 16,
        spike_multiplier: 2.5,
        min_spike_delta_ms: 4.0,
        absolute_spike_ms: 50.0,
        max_p95_ms: Some(20.0),
        max_p99_ms: Some(45.0),
    };

    // Part A: False-positive suppression on smooth jitter, sub-ms noise, and warmup tick.
    let mut clean_det = FrameSpikeDetector::new(cfg.clone());
    let mut clean_findings = Vec::new();
    for t in 0..80u64 {
        let ms = if t == 2 {
            // During warmup (< 8) and below absolute ceiling (50ms) -> must not trigger.
            32.0
        } else if t % 2 == 0 {
            16.0
        } else {
            17.2
        };
        if let Some(f) = clean_det.record_tick(t, ms, [0.0, 0.0, 0.0], 1, &[]) {
            clean_findings.push(f);
        }
    }
    let (clean_ft, clean_budget) = clean_det.finish(&[]);
    clean_findings.extend(clean_budget);
    assert!(
        clean_findings.is_empty(),
        "clean jitter + warmup must produce zero spike findings, got {clean_findings:?}"
    );
    assert!(clean_ft.spike_windows.is_empty());

    // Part B: Sub-millisecond noise (0.10 ms baseline -> 0.35 ms tick is 3.5x but delta 0.25ms < 4ms).
    let mut micro_det = FrameSpikeDetector::new(cfg.clone());
    let mut micro_findings = Vec::new();
    for t in 0..40u64 {
        let ms = if t == 25 { 0.35 } else { 0.10 };
        if let Some(f) = micro_det.record_tick(t, ms, [0.0, 0.0, 0.0], 1, &[]) {
            micro_findings.push(f);
        }
    }
    let (micro_ft, micro_budget) = micro_det.finish(&[]);
    micro_findings.extend(micro_budget);
    assert!(
        micro_findings.is_empty() && micro_ft.spike_windows.is_empty(),
        "sub-millisecond jitter below min_spike_delta_ms must not false-positive"
    );

    // Part C: True positives via BotRunner + SyntheticClock (1 single-tick relative spike + 1 multi-tick burst).
    let mut world = MockGridWorld::preset_open_arena();
    let mut run_cfg = base_config(55, 100);
    run_cfg.spikes = SpikeConfig {
        warmup_ticks: 8,
        rolling_window: 16,
        spike_multiplier: 2.5,
        min_spike_delta_ms: 4.0,
        absolute_spike_ms: 50.0,
        max_p95_ms: Some(18.0),
        max_p99_ms: Some(40.0),
    };
    run_cfg.exit_policy.fail_on_frame_spikes = true;

    let mut clock = SyntheticClock::constant(16.0)
        .with_spike(20, 44.0) // relative spike: 44 >= 16*2.5 and delta=28 >= 4
        .with_spike(50, 56.0) // contiguous 3-tick hitch window: 50..=52
        .with_spike(51, 82.0)
        .with_spike(52, 60.0);

    let mut policy = FrontierExplorerPolicy::default();
    let report = BotRunner::new(run_cfg).run(&mut world, &mut policy, &mut clock);

    assert_eq!(report.frame_time_stats.spike_windows.len(), 2);
    let w0 = &report.frame_time_stats.spike_windows[0];
    assert_eq!(
        (w0.start_tick, w0.end_tick, w0.peak_tick, w0.tick_count),
        (20, 20, 20, 1)
    );
    assert_eq!(w0.peak_ms, 44.0);

    let w1 = &report.frame_time_stats.spike_windows[1];
    assert_eq!(
        (w1.start_tick, w1.end_tick, w1.peak_tick, w1.tick_count),
        (50, 52, 51, 3)
    );
    assert_eq!(w1.peak_ms, 82.0);
    assert_eq!(report.frame_time_stats.max_ms, 82.0);

    let spike_findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code == "AE-BOT-0201")
        .collect();
    assert_eq!(spike_findings.len(), 2);
    assert!(
        report
            .findings
            .iter()
            .any(|f| f.code == "AE-BOT-0202" && f.kind == FindingKind::FrameBudgetExceeded),
        "p99=60+ should breach max_p99_ms=40 budget"
    );
    assert_eq!(report.exit_code, CiExitCode::FindingsFailed.as_i32());
}

#[test]
fn crash_capture_hook_integrates_with_aether_crash_and_writes_artifacts() {
    let ascii = "\
#####
#S.!#
#####";
    let mut world = MockGridWorld::from_ascii("crash_arena", ascii, MockWorldConfig::default());
    let temp_dir = std::env::temp_dir().join(format!(
        "aether_bots_crash_test_{}_{}",
        std::process::id(),
        0xC0DEu32
    ));
    let _ = std::fs::remove_dir_all(&temp_dir);

    let mut cfg = base_config(314, 120);
    cfg.crash = CrashCaptureConfig {
        catch_panics: true,
        report_dir: Some(temp_dir.clone()),
        ..CrashCaptureConfig::default()
    };
    let runner = BotRunner::new(cfg);
    let mut replay = ReplayPolicy::from_spans(vec![InputSpan {
        start_tick: 0,
        end_tick: 120,
        input: BotInput::move_xz(1.0, 0.0),
    }]);
    let mut clock = SyntheticClock::constant(16.0);
    let report = runner.run(&mut world, &mut replay, &mut clock);

    assert_eq!(report.exit_code, CiExitCode::Crash.as_i32());
    assert!(!report.passed);
    assert_eq!(report.summary.crashes, 1);
    assert_eq!(report.crash_reports.len(), 1);

    let cr = &report.crash_reports[0];
    assert!(
        cr.message.contains("planted crash trigger"),
        "msg={}",
        cr.message
    );
    assert!(
        cr.frames_total >= 3,
        "expected real captured backtrace frames"
    );
    let json_path = cr
        .report_path
        .as_deref()
        .expect("aether-crash JSON path should be written");
    let json_pb = std::path::PathBuf::from(json_path);
    assert!(json_pb.is_file(), "crash JSON should exist at {json_path}");
    assert!(
        json_pb.with_extension("txt").is_file(),
        "crash .txt should exist"
    );

    let disk_doc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&json_pb).unwrap()).unwrap();
    assert_eq!(disk_doc["schema"], 1);
    assert_eq!(disk_doc["kind"], "bot_panic");
    assert_eq!(disk_doc["extra"]["seed"], 314);
    assert_eq!(disk_doc["extra"]["scene"], "crash_arena");
    assert!(disk_doc["extra"]["last_inputs"].is_array());

    assert!(report.findings.iter().any(|f| f.code == "AE-BOT-0301"));
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[test]
fn nan_and_inf_transform_detector_catches_corruption() {
    let ascii = "\
#####
#S.N#
#####";
    let mut world = MockGridWorld::from_ascii("nan_arena", ascii, MockWorldConfig::default());
    let runner = BotRunner::new(base_config(88, 90));
    let mut replay = ReplayPolicy::from_spans(vec![InputSpan {
        start_tick: 0,
        end_tick: 90,
        input: BotInput::move_xz(1.0, 0.0),
    }]);
    let mut clock = SyntheticClock::constant(16.0);
    let report = runner.run(&mut world, &mut replay, &mut clock);

    let nan_findings: Vec<_> = report
        .findings
        .iter()
        .filter(|f| f.code == "AE-BOT-0302" && f.kind == FindingKind::NonFiniteTransform)
        .collect();
    assert_eq!(
        nan_findings.len(),
        2,
        "expected NaN position + inf velocity findings: {nan_findings:?}"
    );
    assert!(nan_findings
        .iter()
        .any(|f| f.details["field"] == "position[1]" && f.details["classification"] == "NaN"));
    assert!(nan_findings
        .iter()
        .any(|f| f.details["field"] == "velocity[0]" && f.details["classification"] == "+inf"));
    assert_eq!(report.exit_code, CiExitCode::FindingsFailed.as_i32());

    // Diagnostics round-trip validates schema compliance against aether-diag.
    let diag_json = report.diagnostics.to_json_string().unwrap();
    let roundtrip: DiagReport = serde_json::from_str(&diag_json).unwrap();
    assert_eq!(roundtrip, report.diagnostics);
}

#[test]
fn replay_policy_and_delta_debugging_minimal_repro() {
    let ascii = "\
######
#S..K#
######";
    let make_world =
        || MockGridWorld::from_ascii("repro_corridor", ascii, MockWorldConfig::default());
    let mut world = make_world();

    // Build a padded trace: idle 15 ticks, wiggle left/right, then walk east into stuck pocket K.
    let padded_spans = vec![
        InputSpan {
            start_tick: 0,
            end_tick: 15,
            input: BotInput::default(),
        },
        InputSpan {
            start_tick: 15,
            end_tick: 25,
            input: BotInput::move_xz(0.0, 1.0), // blocked north/south wall, unnecessary
        },
        InputSpan {
            start_tick: 25,
            end_tick: 110,
            input: BotInput::move_xz(1.0, 0.0), // walks into K and gets stuck
        },
    ];
    let padded_trace =
        ReproTrace::from_spans("repro_corridor", "manual", 7, 1.0 / 60.0, padded_spans)
            .with_target(Some("AE-BOT-0101".to_string()), None);

    let cfg = base_config(7, 110);
    let runner = BotRunner::new(cfg);
    let mut replay = ReplayPolicy::from_trace(&padded_trace);
    let mut clock = SyntheticClock::constant(16.0);
    let initial = runner.run(&mut world, &mut replay, &mut clock);

    let stuck = initial
        .findings
        .iter()
        .find(|f| f.code == "AE-BOT-0101")
        .expect("padded trace should reproduce AE-BOT-0101");

    // Replaying report.repro reproduces the exact same finding at the exact same tick!
    let mut replay_check = ReplayPolicy::from_trace(&initial.repro);
    let mut replay_world = make_world();
    let check_runner = BotRunner::new(base_config(7, initial.repro.total_ticks));
    let replayed = check_runner.run(&mut replay_world, &mut replay_check, &mut clock);
    let replayed_stuck = replayed
        .findings
        .iter()
        .find(|f| f.code == "AE-BOT-0101")
        .expect("repro trace must reproduce AE-BOT-0101");
    assert_eq!(replayed_stuck.tick, stuck.tick);
    assert_eq!(replayed_stuck.position, stuck.position);

    // Delta-debugging minimization removes the redundant leading spans.
    let minimal = runner
        .minimize_repro(make_world, &padded_trace, "AE-BOT-0101")
        .expect("minimizer should find a valid reduced trace");
    assert!(minimal.minimized);
    assert!(
        minimal.total_ticks < padded_trace.total_ticks,
        "expected minimized ticks ({}) < original ({})",
        minimal.total_ticks,
        padded_trace.total_ticks
    );
    assert_eq!(minimal.spans.len(), 1, "only the east-walk span is needed");

    // Exhausted replay emits Info AE-BOT-0002 without failing CI.
    let short_replay_spans = vec![InputSpan {
        start_tick: 0,
        end_tick: 5,
        input: BotInput::move_xz(1.0, 0.0),
    }];
    let mut open = MockGridWorld::preset_open_arena();
    let mut short_replay = ReplayPolicy::from_spans(short_replay_spans);
    let exh_rep = BotRunner::new(base_config(1, 20)).run(&mut open, &mut short_replay, &mut clock);
    assert!(exh_rep
        .findings
        .iter()
        .any(|f| f.code == "AE-BOT-0002" && f.severity == Severity::Info));
    assert_eq!(exh_rep.exit_code, CiExitCode::Pass.as_i32());
}

#[test]
fn determinism_identical_reports_for_same_seed_across_all_policies() {
    let cfg = base_config(0xDEAD_BEEF, 250);
    let runner = BotRunner::new(cfg);

    // 1. Frontier explorer
    let (json_a, md_a) = {
        let mut w = MockGridWorld::preset_open_arena();
        let mut p = FrontierExplorerPolicy::default();
        let mut c = SyntheticClock::constant(16.0);
        let r = runner.run(&mut w, &mut p, &mut c);
        (r.to_json_pretty().unwrap(), r.to_markdown())
    };
    let (json_b, md_b) = {
        let mut w = MockGridWorld::preset_open_arena();
        let mut p = FrontierExplorerPolicy::default();
        let mut c = SyntheticClock::constant(16.0);
        let r = runner.run(&mut w, &mut p, &mut c);
        (r.to_json_pretty().unwrap(), r.to_markdown())
    };
    assert_eq!(
        json_a, json_b,
        "frontier JSON report must be byte-identical"
    );
    assert_eq!(
        md_a, md_b,
        "frontier Markdown report must be byte-identical"
    );

    // 2. Input fuzzer: same seed identical, different seed diverges.
    let run_fuzzer = |seed: u64| {
        let mut w = MockGridWorld::preset_open_arena();
        let mut p = InputFuzzerPolicy::default();
        let mut c = SyntheticClock::constant(16.0);
        BotRunner::new(base_config(seed, 180)).run(&mut w, &mut p, &mut c)
    };
    let f1 = run_fuzzer(12345);
    let f2 = run_fuzzer(12345);
    let f3 = run_fuzzer(99999);
    assert_eq!(f1.to_json_pretty().unwrap(), f2.to_json_pretty().unwrap());
    assert_eq!(f1.repro.trace_sha256, f2.repro.trace_sha256);
    assert_ne!(
        f1.repro.trace_sha256, f3.repro.trace_sha256,
        "different seeds should yield distinct fuzz traces"
    );
}

#[test]
fn report_format_snapshot_and_stable_ordering() {
    let ascii = "\
######
#S.CK#
######";
    let mut world =
        MockGridWorld::from_ascii("snapshot_corridor", ascii, MockWorldConfig::default());
    let mut cfg = base_config(1337, 90);
    cfg.spikes = SpikeConfig {
        warmup_ticks: 8,
        rolling_window: 16,
        spike_multiplier: 2.5,
        min_spike_delta_ms: 4.0,
        absolute_spike_ms: 50.0,
        max_p95_ms: None,
        max_p99_ms: None,
    };

    let mut replay = ReplayPolicy::from_spans(vec![InputSpan {
        start_tick: 0,
        end_tick: 90,
        input: BotInput::move_xz(1.0, 0.0),
    }]);
    let mut clock = SyntheticClock::constant(16.0).with_spike(25, 64.0);
    let report = BotRunner::new(cfg).run(&mut world, &mut replay, &mut clock);

    // JSON round-trip & schema assertions.
    let json_text = report.to_json_pretty().unwrap();
    let parsed: PlaytestBotReport = serde_json::from_str(&json_text).unwrap();
    assert_eq!(parsed, report);
    assert_eq!(parsed.schema, REPORT_SCHEMA);
    assert_eq!(parsed.scene, "snapshot_corridor");
    assert_eq!(parsed.policy, "replay");
    assert_eq!(parsed.seed, 1337);
    assert_eq!(parsed.exit_code, 1);

    // Findings are strictly sorted by canonical sort_key (tick asc, severity, code).
    for pair in parsed.findings.windows(2) {
        assert!(
            pair[0].sort_key() <= pair[1].sort_key(),
            "findings out of canonical order: {:?} > {:?}",
            pair[0],
            pair[1]
        );
    }
    let codes: Vec<&str> = parsed.findings.iter().map(|f| f.code.as_str()).collect();
    assert!(
        codes.contains(&"AE-BOT-0104"),
        "expected clipping AE-BOT-0104 in {codes:?}"
    );
    assert!(
        codes.contains(&"AE-BOT-0201"),
        "expected spike AE-BOT-0201 in {codes:?}"
    );
    assert!(
        codes.contains(&"AE-BOT-0101"),
        "expected stuck AE-BOT-0101 in {codes:?}"
    );

    // Validate aether-diag wire report compatibility.
    let diag_str = parsed.diagnostics.to_json_string().unwrap();
    let diag_back: DiagReport = serde_json::from_str(&diag_str).unwrap();
    assert_eq!(diag_back.schema, aether_diag::SCHEMA);
    assert!(!diag_back.ok);
    assert_eq!(diag_back.diagnostics.len(), parsed.findings.len());

    // Markdown format snapshot checks (sections, metadata, tables, heatmap, repro trace).
    let md = parsed.to_markdown();
    let expected_fragments = [
        "# Aether Playtest Bot Report: `snapshot_corridor`\n",
        "- **Verdict:** `FAIL` (exit code `1`)\n",
        "- **Schema:** `aether.bots.report.v1`\n",
        "- **Policy:** `replay`\n",
        "- **Seed:** `1337`\n",
        "## Summary\n",
        "## Frame-Time Telemetry\n",
        "### Spike Windows\n",
        "| 25 | 25 | 25 | 64.000 | 16.000 | 1 |\n",
        "## Findings\n",
        "| `AE-BOT-0104` | `error` |",
        "| `AE-BOT-0201` | `warning` |",
        "| `AE-BOT-0101` | `error` |",
        "## Coverage Heatmap\n",
        "```text\n",
        "## Repro Trace\n",
        "- **Target Finding:** `AE-BOT-0104`",
    ];
    for frag in expected_fragments {
        assert!(
            md.contains(frag),
            "Markdown snapshot missing fragment `{frag}`.\nFull Markdown:\n{md}"
        );
    }
}

#[test]
fn invalid_config_and_exit_code_policy_validation() {
    let mut world = MockGridWorld::preset_open_arena();
    let mut policy = FrontierExplorerPolicy::default();
    let mut clock = SyntheticClock::constant(16.0);

    // Zero ticks -> AE-BOT-0001 + exit code 3.
    let zero_ticks = BotRunnerConfig {
        ticks: 0,
        ..BotRunnerConfig::default()
    };
    let r0 = BotRunner::new(zero_ticks).run(&mut world, &mut policy, &mut clock);
    assert_eq!(r0.exit_code, CiExitCode::InvalidConfig.as_i32());
    assert!(!r0.passed);
    assert_eq!(r0.findings.len(), 1);
    assert_eq!(r0.findings[0].code, "AE-BOT-0001");

    // NaN dt -> AE-BOT-0001 + exit code 3.
    let bad_dt = BotRunnerConfig {
        dt: f32::NAN,
        ..BotRunnerConfig::default()
    };
    let r1 = BotRunner::new(bad_dt).run(&mut world, &mut policy, &mut clock);
    assert_eq!(r1.exit_code, CiExitCode::InvalidConfig.as_i32());
    assert_eq!(r1.findings[0].code, "AE-BOT-0001");

    // Out-of-range coverage target -> AE-BOT-0001.
    let mut bad_cov = BotRunnerConfig::default();
    bad_cov.coverage.target_coverage_fraction = Some(1.5);
    assert!(bad_cov.validate().is_err());

    // Warning-only finding passes under default ExitCodePolicy, fails under strict policy.
    let mut warn_cfg = base_config(10, 40);
    warn_cfg.exit_policy = ExitCodePolicy::default();
    let mut spike_clock = SyntheticClock::constant(16.0).with_spike(20, 60.0);
    let warn_pass = BotRunner::new(warn_cfg.clone()).run(&mut world, &mut policy, &mut spike_clock);
    assert!(warn_pass.findings.iter().any(|f| f.code == "AE-BOT-0201"));
    assert_eq!(warn_pass.exit_code, CiExitCode::Pass.as_i32());

    warn_cfg.exit_policy = ExitCodePolicy::strict();
    let warn_fail = BotRunner::new(warn_cfg).run(&mut world, &mut policy, &mut spike_clock);
    assert_eq!(warn_fail.exit_code, CiExitCode::FindingsFailed.as_i32());
}
