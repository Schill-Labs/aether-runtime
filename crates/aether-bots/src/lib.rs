#![warn(missing_docs)]
//! Automated headless playtest bots for Aether (`aether-bots`).
//!
//! Traverses scenes deterministically under a fixed seed and detects:
//! - Stuck spots (static no-progress, oscillation traps, falling out of world, geometry clipping)
//! - Frame-time hitch spikes and high-percentile CI budget regressions (with deterministic
//!   [`SyntheticClock`] support for unit/CI tests)
//! - Runtime panics captured via `aether-crash` with full bot repro metadata
//! - `NaN` / `±inf` transform corruption
//! - Progression soft-locks and unreachable objectives
//! - Spatial exploration coverage heatmaps
//!
//! All findings carry registered `AE-BOT-NNNN` codes from `aether-diag` and emit stably-ordered
//! JSON and Markdown reports with a replayable minimal repro trace and CI exit code.

pub mod clock;
pub mod crash;
pub mod detectors;
pub mod mock_world;
pub mod policy;
pub mod report;
pub mod repro;
pub mod rng;
pub mod world;

pub use clock::{MonotonicClock, SyntheticClock, TickClock};
pub use crash::{
    catch_step_panic, install_process_crash_hook, CrashBotContext, CrashCaptureConfig,
    CrashCaptureRecord,
};
pub use detectors::{
    CoverageConfig, CoverageReport, CoverageTracker, Finding, FindingKind, FrameSpikeDetector,
    FrameTimeReport, HeatmapCell, SoftLockConfig, SoftLockDetector, SpikeConfig, SpikeWindow,
    StuckConfig, StuckDetector, TransformSanityConfig, TransformSanityDetector,
};
pub use mock_world::{DoorDirection, GridCellKind, MockGridWorld, MockWorldConfig};
pub use policy::{
    BotPolicy, FrontierExplorerConfig, FrontierExplorerPolicy, FuzzerConfig, InputFuzzerPolicy,
    ObjectiveFollowerConfig, ObjectiveFollowerPolicy, RandomWalkConfig, RandomWalkPolicy,
    ReplayPolicy,
};
pub use report::{
    render_ascii_heatmap, CiExitCode, ExitCodePolicy, PlaytestBotReport, ReportSummary,
    REPORT_SCHEMA,
};
pub use repro::{
    compress_inputs, compute_trace_sha256, minimize_spans, rebase_spans, InputSpan, ReproTrace,
};
pub use rng::BotRng;
pub use world::{
    default_astar_path, steer_xz, vec3_dist, vec3_dist_xz, vec3_is_finite, BotInput,
    BotObservation, BotWorld, CellCoord, ObjectiveInfo, RecordedInput, TransformSnapshot, Vec3,
    WorldQuery,
};

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::VecDeque;

/// Maximum ticks allowed in a single bot run to guard against runaway CI jobs.
pub const MAX_BOT_TICKS: u64 = 500_000;

/// Ladder-of-escalation recovery behavior after a stuck/fall finding is recorded.
///
/// Mirrors AAA soak testing practice (e.g. Unreal Gauntlet escalation): log the finding first,
/// then optionally relocate the bot to a safe point so the remaining tick budget keeps exploring
/// and uncovers additional defects in the same pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StuckRecoveryMode {
    /// Never relocate the bot; stay where the trap left it.
    #[default]
    None,
    /// Relocate to the initial spawn position via [`BotWorld::recovery_teleport`].
    RespawnSpawn,
    /// Relocate to the most recent safe non-trapped position visited before the trap.
    RespawnLastSafe,
}

/// Complete configuration for [`BotRunner`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BotRunnerConfig {
    /// Deterministic RNG seed.
    pub seed: u64,
    /// Maximum number of simulation ticks to run (`1..=MAX_BOT_TICKS`).
    pub ticks: u64,
    /// Fixed simulation timestep in seconds (`(0.0, 0.5]`).
    pub dt: f32,
    /// Number of trailing inputs attached to each [`Finding::last_inputs`].
    pub finding_input_window: usize,
    /// Stop the run early if a panic/crash is caught.
    pub stop_on_crash: bool,
    /// Stop the run early if all required objectives are completed (disabled by default for exploration).
    pub stop_on_all_objectives_complete: bool,
    /// Optional stuck-recovery escalation after recording stuck/fall findings.
    pub recovery_mode: StuckRecoveryMode,
    /// Stuck/fall/clipping detector settings.
    pub stuck: StuckConfig,
    /// Frame-time spike and percentile budget settings.
    pub spikes: SpikeConfig,
    /// Transform NaN/inf detector settings.
    pub transform_sanity: TransformSanityConfig,
    /// Soft-lock detector settings.
    pub soft_lock: SoftLockConfig,
    /// Coverage map and target threshold settings.
    pub coverage: CoverageConfig,
    /// `aether-crash` integration settings.
    pub crash: CrashCaptureConfig,
    /// CI exit-code gate policy.
    pub exit_policy: ExitCodePolicy,
}

impl Default for BotRunnerConfig {
    fn default() -> Self {
        Self {
            seed: 0x00AE_74E4,
            ticks: 600,
            dt: 1.0 / 60.0,
            finding_input_window: 16,
            stop_on_crash: true,
            stop_on_all_objectives_complete: false,
            recovery_mode: StuckRecoveryMode::None,
            stuck: StuckConfig::default(),
            spikes: SpikeConfig::default(),
            transform_sanity: TransformSanityConfig::default(),
            soft_lock: SoftLockConfig::default(),
            coverage: CoverageConfig::default(),
            crash: CrashCaptureConfig::default(),
            exit_policy: ExitCodePolicy::default(),
        }
    }
}

impl BotRunnerConfig {
    /// Validate configuration ranges and return a human-readable error string on invalid inputs.
    pub fn validate(&self) -> Result<(), String> {
        if self.ticks == 0 || self.ticks > MAX_BOT_TICKS {
            return Err(format!(
                "ticks must be in 1..={MAX_BOT_TICKS}, got {}",
                self.ticks
            ));
        }
        if !self.dt.is_finite() || self.dt <= 0.0 || self.dt > 0.5 {
            return Err(format!(
                "dt must be finite and in (0.0, 0.5], got {}",
                self.dt
            ));
        }
        if self.stuck.no_progress_ticks < 2 {
            return Err(format!(
                "stuck.no_progress_ticks must be >= 2, got {}",
                self.stuck.no_progress_ticks
            ));
        }
        if !self.stuck.min_progress_dist.is_finite() || self.stuck.min_progress_dist < 0.0 {
            return Err(format!(
                "stuck.min_progress_dist must be finite and >= 0, got {}",
                self.stuck.min_progress_dist
            ));
        }
        if !self.spikes.spike_multiplier.is_finite() || self.spikes.spike_multiplier <= 1.0 {
            return Err(format!(
                "spikes.spike_multiplier must be finite and > 1.0, got {}",
                self.spikes.spike_multiplier
            ));
        }
        if !self.spikes.absolute_spike_ms.is_finite() || self.spikes.absolute_spike_ms <= 0.0 {
            return Err(format!(
                "spikes.absolute_spike_ms must be finite and > 0.0, got {}",
                self.spikes.absolute_spike_ms
            ));
        }
        if let Some(target) = self.coverage.target_coverage_fraction {
            if !target.is_finite() || target <= 0.0 || target > 1.0 {
                return Err(format!(
                    "coverage.target_coverage_fraction must be in (0.0, 1.0], got {target}"
                ));
            }
        }
        Ok(())
    }
}

/// Deterministic headless playtest bot orchestrator.
#[derive(Clone, Debug)]
pub struct BotRunner {
    config: BotRunnerConfig,
}

impl BotRunner {
    /// Create a runner with `config`.
    #[must_use]
    pub fn new(config: BotRunnerConfig) -> Self {
        Self { config }
    }

    /// Borrow the runner's configuration.
    #[must_use]
    pub fn config(&self) -> &BotRunnerConfig {
        &self.config
    }

    /// Run a deterministic playtest session using a caller-provided [`TickClock`].
    ///
    /// Invalid configurations do not panic; instead they return a valid [`PlaytestBotReport`]
    /// containing `AE-BOT-0001` (`FindingKind::InvalidConfig`) and exit code `3`.
    pub fn run<W, P>(
        &self,
        world: &mut W,
        policy: &mut P,
        clock: &mut dyn TickClock,
    ) -> PlaytestBotReport
    where
        W: BotWorld,
        P: BotPolicy,
    {
        let scene = world.scene_name().to_string();
        let policy_name = policy.name().to_string();

        if let Err(err) = self.config.validate() {
            let finding = Finding::new(
                FindingKind::InvalidConfig,
                0,
                [0.0, 0.0, 0.0],
                None,
                err,
                Vec::new(),
                json!({ "ticks": self.config.ticks, "dt": self.config.dt }),
            );
            let ft = FrameTimeReport {
                ticks_measured: 0,
                min_ms: 0.0,
                mean_ms: 0.0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                max_ms: 0.0,
                spike_windows: Vec::new(),
            };
            let cov = CoverageReport {
                cell_size: world.cell_size(),
                visited_cells: 0,
                known_walkable_cells: world.known_walkable_cell_count(),
                coverage_fraction: 0.0,
                hotspots: Vec::new(),
                cells: Vec::new(),
            };
            let repro = ReproTrace::from_inputs(
                &scene,
                &policy_name,
                self.config.seed,
                self.config.dt,
                &[],
                Some(finding.code.clone()),
                Some(0),
            );
            return PlaytestBotReport::build(
                scene,
                policy_name,
                self.config.seed,
                0,
                self.config.dt,
                vec![finding],
                ft,
                cov,
                repro,
                Vec::new(),
                &self.config.exit_policy,
            );
        }

        world.reset(self.config.seed);
        policy.reset(self.config.seed);
        let mut rng = BotRng::new(self.config.seed);

        let mut stuck_det = StuckDetector::new(self.config.stuck.clone());
        let mut spike_det = FrameSpikeDetector::new(self.config.spikes.clone());
        let mut transform_det = TransformSanityDetector::new(self.config.transform_sanity.clone());
        let mut softlock_det = SoftLockDetector::new(self.config.soft_lock.clone());
        let mut coverage = CoverageTracker::new(self.config.coverage.clone(), world);

        let mut findings: Vec<Finding> = Vec::new();
        let mut crash_reports: Vec<CrashCaptureRecord> = Vec::new();
        let mut all_inputs: Vec<RecordedInput> =
            Vec::with_capacity(self.config.ticks.min(4096) as usize);
        let window_cap = self.config.finding_input_window.max(1);
        let mut recent_inputs: VecDeque<RecordedInput> = VecDeque::with_capacity(window_cap);

        let mut obs = world.observe();
        let spawn_pos = obs.position;
        let mut safe_trail: VecDeque<Vec3> = VecDeque::with_capacity(64);
        if vec3_is_finite(spawn_pos) {
            safe_trail.push_back(spawn_pos);
            coverage.record_position(obs.tick, obs.position, world);
        }

        let mut replay_exhausted_reported = false;
        let mut ticks_executed = 0u64;

        for tick in 0..self.config.ticks {
            let input = policy.next_input(&obs, world, &mut rng);
            if policy.is_exhausted() && !replay_exhausted_reported {
                replay_exhausted_reported = true;
                let trail: Vec<RecordedInput> = recent_inputs.iter().cloned().collect();
                findings.push(Finding::new(
                    FindingKind::ReplayExhausted,
                    tick,
                    obs.position,
                    Some(obs.bot_id),
                    format!("replay trace exhausted at tick {tick}"),
                    trail,
                    json!({ "tick": tick }),
                ));
            }

            let rec = RecordedInput {
                tick,
                input: input.clone(),
            };
            all_inputs.push(rec.clone());
            if recent_inputs.len() >= window_cap {
                recent_inputs.pop_front();
            }
            recent_inputs.push_back(rec);
            let trail_slice: Vec<RecordedInput> = recent_inputs.iter().cloned().collect();

            let pre_pos = obs.position;
            let pre_bot_id = obs.bot_id;

            clock.begin_tick(tick);
            let step_result = if self.config.crash.catch_panics {
                let ctx = CrashBotContext {
                    scene: &scene,
                    policy: &policy_name,
                    seed: self.config.seed,
                    tick,
                    position: pre_pos,
                    last_inputs: &trail_slice,
                };
                catch_step_panic(&self.config.crash, &ctx, || {
                    world.step(&input, self.config.dt)
                })
            } else {
                Ok(world.step(&input, self.config.dt))
            };
            let elapsed_ms = clock.end_tick(tick);
            ticks_executed = tick + 1;

            match step_result {
                Ok(next_obs) => {
                    obs = next_obs;
                }
                Err(crash_rec) => {
                    let crash_rec = *crash_rec;
                    findings.push(Finding::new(
                        FindingKind::PanicCaptured,
                        tick,
                        pre_pos,
                        Some(pre_bot_id),
                        format!("panic captured on tick {tick}: {}", crash_rec.message),
                        trail_slice.clone(),
                        json!({
                            "frames_total": crash_rec.frames_total,
                            "frames_symbolicated": crash_rec.frames_symbolicated,
                            "report_path": crash_rec.report_path,
                        }),
                    ));
                    crash_reports.push(crash_rec);
                    if self.config.stop_on_crash {
                        break;
                    }
                    continue;
                }
            }

            // Record timing spike telemetry.
            if let Some(spike_finding) =
                spike_det.record_tick(tick, elapsed_ms, obs.position, obs.bot_id, &trail_slice)
            {
                findings.push(spike_finding);
            }

            // Record coverage (only for finite, non-fallen positions).
            if vec3_is_finite(obs.position)
                && !obs.fell_out_of_world
                && obs.position[1] >= self.config.stuck.fall_kill_y
            {
                coverage.record_position(obs.tick, obs.position, world);
            }

            // Run transform sanity detector.
            let tr_findings = transform_det.observe_tick(&obs, &trail_slice);
            findings.extend(tr_findings);

            // Run stuck / oscillation / fall / clipping detector.
            let stuck_findings = stuck_det.observe_tick(&obs, &input, world, &trail_slice);
            let mut need_recovery = false;
            for f in &stuck_findings {
                policy.on_finding(&f.code, &obs, world);
                if f.kind.is_stuck_or_fall() {
                    need_recovery = true;
                }
            }
            findings.extend(stuck_findings);

            // Track a rolling history of safe cells (at least 1 cell away from current trap).
            if !need_recovery
                && vec3_is_finite(obs.position)
                && !obs.fell_out_of_world
                && !obs.clipped_wall
                && obs.position[1] >= self.config.stuck.fall_kill_y
            {
                let cur_cell = world.world_to_cell(obs.position);
                let push_safe = safe_trail
                    .back()
                    .is_none_or(|&prev| world.world_to_cell(prev) != cur_cell);
                if push_safe {
                    if safe_trail.len() >= 64 {
                        safe_trail.pop_front();
                    }
                    safe_trail.push_back(world.cell_to_world(cur_cell));
                }
            }

            // Optional AAA stuck-recovery escalation so coverage bots continue finding other traps.
            if need_recovery && self.config.recovery_mode != StuckRecoveryMode::None {
                let cur_cell = world.world_to_cell(obs.position);
                let target_pos = match self.config.recovery_mode {
                    StuckRecoveryMode::RespawnSpawn => spawn_pos,
                    StuckRecoveryMode::RespawnLastSafe => safe_trail
                        .iter()
                        .rev()
                        .copied()
                        .find(|&p| world.world_to_cell(p) != cur_cell)
                        .unwrap_or(spawn_pos),
                    StuckRecoveryMode::None => spawn_pos,
                };
                if world.recovery_teleport(target_pos) {
                    obs = world.observe();
                    stuck_det.on_recovery_teleport(obs.position);
                }
            }

            // Run soft-lock detector.
            let sl_findings = softlock_det.observe_tick(&obs, world, &trail_slice);
            findings.extend(sl_findings);

            // Optional early exit when all required objectives are complete.
            if self.config.stop_on_all_objectives_complete
                && !obs.objectives.is_empty()
                && obs
                    .objectives
                    .iter()
                    .filter(|o| o.required)
                    .all(|o| o.completed)
            {
                break;
            }
        }

        let trailing: Vec<RecordedInput> = recent_inputs.iter().cloned().collect();
        let (frame_time_stats, budget_findings) = spike_det.finish(&trailing);
        findings.extend(budget_findings);

        let (coverage_report, cov_finding) = coverage.finish(
            ticks_executed.saturating_sub(1),
            obs.position,
            obs.bot_id,
            &trailing,
        );
        if let Some(f) = cov_finding {
            findings.push(f);
        }

        // Anchor repro trace to the highest-severity (crash > error > warning > info), earliest finding.
        let primary_finding = findings
            .iter()
            .min_by_key(|f| {
                let sev_rank = if f.kind == FindingKind::PanicCaptured {
                    0u8
                } else {
                    match f.severity {
                        aether_diag::Severity::Error => 1,
                        aether_diag::Severity::Warning => 2,
                        aether_diag::Severity::Info => 3,
                        _ => 4,
                    }
                };
                (sev_rank, f.tick, f.code.clone())
            })
            .map(|f| (f.code.clone(), f.tick));

        let full_repro = ReproTrace::from_inputs(
            &scene,
            &policy_name,
            self.config.seed,
            self.config.dt,
            &all_inputs,
            primary_finding.as_ref().map(|(c, _)| c.clone()),
            primary_finding.as_ref().map(|(_, t)| *t),
        );
        let repro = if let Some((code, tick)) = primary_finding {
            full_repro.truncate_through(tick, Some(code))
        } else {
            full_repro
        };

        PlaytestBotReport::build(
            scene,
            policy_name,
            self.config.seed,
            ticks_executed,
            self.config.dt,
            findings,
            frame_time_stats,
            coverage_report,
            repro,
            crash_reports,
            &self.config.exit_policy,
        )
    }

    /// Run delta-debugging minimization (`ddmin`) to shrink a [`ReproTrace`] to the shortest span
    /// sequence that still reproduces `target_code` when replayed against a fresh world from
    /// `world_factory`.
    pub fn minimize_repro<W, F>(
        &self,
        mut world_factory: F,
        trace: &ReproTrace,
        target_code: &str,
    ) -> Option<ReproTrace>
    where
        W: BotWorld,
        F: FnMut() -> W,
    {
        let prefix = if let Some(tick) = trace.target_tick {
            trace.truncate_through(tick, Some(target_code.to_string()))
        } else {
            trace.clone()
        };

        let mut verify = |spans: &[InputSpan]| -> bool {
            let total = spans.last().map_or(0, |s| s.end_tick);
            if total == 0 {
                return false;
            }
            let mut cfg = self.config.clone();
            cfg.seed = trace.seed;
            cfg.dt = trace.dt;
            cfg.ticks = total;
            cfg.recovery_mode = StuckRecoveryMode::None;
            let runner = BotRunner::new(cfg);
            let mut w = world_factory();
            let mut replay = ReplayPolicy::from_spans(spans.to_vec());
            let mut clock = SyntheticClock::default();
            let rep = runner.run(&mut w, &mut replay, &mut clock);
            rep.findings.iter().any(|f| f.code == target_code)
        };

        if !verify(&prefix.spans) {
            return None;
        }

        let shrunk = minimize_spans(&prefix.spans, verify);
        let target_tick = shrunk.last().map(|s| s.end_tick.saturating_sub(1));
        Some(
            ReproTrace::from_spans(
                trace.scene.clone(),
                trace.policy.clone(),
                trace.seed,
                trace.dt,
                shrunk,
            )
            .with_target(Some(target_code.to_string()), target_tick)
            .with_minimized(true),
        )
    }
}
