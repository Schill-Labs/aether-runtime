//! QA detectors for automated playtest bots.
//!
//! Covers:
//! - [`StuckDetector`]: no-progress over N ticks (`AE-BOT-0101`), bounded oscillation
//!   (`AE-BOT-0102`), falling out of world (`AE-BOT-0103`), and geometry clipping/tunneling
//!   (`AE-BOT-0104`).
//! - [`FrameSpikeDetector`]: deterministic percentiles (`p50`/`p95`/`p99`), rolling median
//!   baseline spike windows (`AE-BOT-0201`), and CI percentile budgets (`AE-BOT-0202`).
//! - [`TransformSanityDetector`]: NaN / +/-inf detection in bot and entity transforms
//!   (`AE-BOT-0302`).
//! - [`SoftLockDetector`]: unreachable objective (`AE-BOT-0403`) and full soft-lock
//!   (`AE-BOT-0401`) detection via [`WorldQuery::find_path`].
//! - [`CoverageTracker`]: spatial cell visit heatmap and target coverage check (`AE-BOT-0402`).

use crate::world::{
    vec3_dist_xz, vec3_is_finite, BotInput, BotObservation, CellCoord, RecordedInput, Vec3,
    WorldQuery,
};
use aether_diag::{codes, CodeInfo, Diagnostic, Severity};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Category of playtest finding mapped 1-to-1 to registered `AE-BOT-*` diagnostic codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// Invalid runner configuration (`AE-BOT-0001`).
    InvalidConfig,
    /// Replay input trace exhausted before tick budget ended (`AE-BOT-0002`).
    ReplayExhausted,
    /// Insufficient movement progress while attempting to move (`AE-BOT-0101`).
    StuckNoProgress,
    /// Repeated direction reversals within a small pocket (`AE-BOT-0102`).
    StuckOscillation,
    /// Bot fell below world kill plane or into void (`AE-BOT-0103`).
    FallOutOfWorld,
    /// Bot penetrated solid geometry or tunneled through a wall (`AE-BOT-0104`).
    Clipping,
    /// Single-tick or contiguous hitch window exceeded spike thresholds (`AE-BOT-0201`).
    FrameSpike,
    /// High-percentile frame time (`p95`/`p99`) exceeded CI budget (`AE-BOT-0202`).
    FrameBudgetExceeded,
    /// Runtime panic caught during bot stepping (`AE-BOT-0301`).
    PanicCaptured,
    /// NaN or infinite float detected in transform/velocity (`AE-BOT-0302`).
    NonFiniteTransform,
    /// No remaining required objectives are reachable (`AE-BOT-0401`).
    SoftLock,
    /// Spatial exploration coverage fell below target threshold (`AE-BOT-0402`).
    LowCoverage,
    /// An individual objective is unreachable from the bot's position (`AE-BOT-0403`).
    UnreachableObjective,
}

impl FindingKind {
    /// Registered `aether-diag` catalog row for this finding kind.
    #[must_use]
    pub const fn code_info(self) -> &'static CodeInfo {
        match self {
            Self::InvalidConfig => &codes::BOT_INVALID_CONFIG,
            Self::ReplayExhausted => &codes::BOT_REPLAY_EXHAUSTED,
            Self::StuckNoProgress => &codes::BOT_STUCK_NO_PROGRESS,
            Self::StuckOscillation => &codes::BOT_STUCK_OSCILLATION,
            Self::FallOutOfWorld => &codes::BOT_FALL_OUT_OF_WORLD,
            Self::Clipping => &codes::BOT_CLIPPING,
            Self::FrameSpike => &codes::BOT_FRAME_SPIKE,
            Self::FrameBudgetExceeded => &codes::BOT_FRAME_BUDGET_EXCEEDED,
            Self::PanicCaptured => &codes::BOT_PANIC_CAPTURED,
            Self::NonFiniteTransform => &codes::BOT_NON_FINITE_TRANSFORM,
            Self::SoftLock => &codes::BOT_SOFT_LOCK,
            Self::LowCoverage => &codes::BOT_LOW_COVERAGE,
            Self::UnreachableObjective => &codes::BOT_UNREACHABLE_OBJECTIVE,
        }
    }

    /// True if this finding indicates a traversal trap warranting optional stuck recovery.
    #[must_use]
    pub const fn is_stuck_or_fall(self) -> bool {
        matches!(
            self,
            Self::StuckNoProgress | Self::StuckOscillation | Self::FallOutOfWorld
        )
    }
}

/// One structured QA finding emitted during a playtest bot run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Registered `AE-BOT-NNNN` code.
    pub code: String,
    /// Severity copied from the registered `aether-diag` table.
    pub severity: Severity,
    /// Strongly typed finding category.
    pub kind: FindingKind,
    /// Simulation tick index where the finding was detected.
    pub tick: u64,
    /// Bot world position `[x, y, z]` at detection (non-finite components sanitized only in display).
    pub position: Vec3,
    /// Optional entity id associated with this finding (e.g. corrupted transform entity or bot).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<u64>,
    /// Concise single-line human-readable description.
    pub message: String,
    /// Trailing window of inputs immediately leading up to `tick`.
    pub last_inputs: Vec<RecordedInput>,
    /// Detector-specific structured metrics.
    pub details: Value,
}

impl Finding {
    /// Construct a finding from a registered [`FindingKind`].
    #[must_use]
    pub fn new(
        kind: FindingKind,
        tick: u64,
        position: Vec3,
        entity_id: Option<u64>,
        message: impl Into<String>,
        last_inputs: Vec<RecordedInput>,
        details: Value,
    ) -> Self {
        let info = kind.code_info();
        Self {
            code: info.code.to_string(),
            severity: info.severity,
            kind,
            tick,
            position,
            entity_id,
            message: message.into(),
            last_inputs,
            details,
        }
    }

    /// Convert this finding into an `aether-diag` [`Diagnostic`] anchored to `scene`.
    #[must_use]
    pub fn to_diagnostic(&self, scene: &str) -> Diagnostic {
        let info = self.kind.code_info();
        let px = sanitize_json_f32(self.position[0]);
        let py = sanitize_json_f32(self.position[1]);
        let pz = sanitize_json_f32(self.position[2]);
        let span = format!("tick={} pos=({px:.2},{py:.2},{pz:.2})", self.tick);
        let mut diag = Diagnostic::new(info, &self.message)
            .with_asset(scene)
            .with_span(span)
            .with_fix_args(json!({
                "tick": self.tick,
                "position": [px, py, pz],
                "details": self.details,
            }));
        if let Some(eid) = self.entity_id {
            diag = diag.with_entity(eid);
        }
        diag
    }

    /// Canonical sort key guaranteeing deterministic report ordering across runs.
    #[must_use]
    pub fn sort_key(&self) -> (u64, u8, &str, u64, [u32; 3], &str) {
        let sev_rank = match self.severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Info => 2,
            _ => 3,
        };
        let norm_bits = |v: f32| {
            if v == 0.0 {
                0.0f32.to_bits()
            } else if v.is_nan() {
                u32::MAX
            } else {
                v.to_bits()
            }
        };
        (
            self.tick,
            sev_rank,
            self.code.as_str(),
            self.entity_id.unwrap_or(0),
            [
                norm_bits(self.position[0]),
                norm_bits(self.position[1]),
                norm_bits(self.position[2]),
            ],
            self.message.as_str(),
        )
    }
}

fn sanitize_json_f32(v: f32) -> f64 {
    if v.is_finite() {
        f64::from(v)
    } else {
        0.0
    }
}

// ============================================================================
// 1. Stuck, Oscillation, Fall-Out-of-World, and Clipping Detector
// ============================================================================

/// Threshold configuration for [`StuckDetector`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StuckConfig {
    /// Sliding window length in ticks for no-progress detection.
    pub no_progress_ticks: usize,
    /// Minimum XZ displacement / bounding diagonal expected over `no_progress_ticks`.
    pub min_progress_dist: f32,
    /// Minimum movement input magnitude to count a tick as attempting to move.
    pub min_move_intent: f32,
    /// Minimum fraction of ticks in the window with active movement intent (`0.0..=1.0`).
    pub min_active_intent_ratio: f32,
    /// Sliding window length in ticks for oscillation detection.
    pub oscillation_window_ticks: usize,
    /// Minimum cumulative XZ path length over the oscillation window.
    pub min_oscillation_path: f32,
    /// Maximum XZ bounding-box diagonal over the oscillation window to qualify as trapped.
    pub max_oscillation_span: f32,
    /// Minimum step-direction reversals (`dot < -0.25`) inside the oscillation window.
    pub min_oscillation_reversals: usize,
    /// Y-coordinate below which the bot is flagged as fallen out of the world.
    pub fall_kill_y: f32,
    /// Maximum tolerated collider penetration depth in meters before flagging clipping.
    pub max_penetration_depth: f32,
    /// Also run `world.raycast_blocked(prev_pos, cur_pos)` to catch wall tunneling.
    pub check_tunnel_raycast: bool,
    /// Cooldown in ticks before re-reporting the same `(FindingKind, CellCoord)`.
    pub cooldown_ticks: u64,
}

impl Default for StuckConfig {
    fn default() -> Self {
        Self {
            no_progress_ticks: 20,
            min_progress_dist: 0.25,
            min_move_intent: 0.1,
            min_active_intent_ratio: 0.6,
            oscillation_window_ticks: 20,
            min_oscillation_path: 0.55,
            max_oscillation_span: 0.95,
            min_oscillation_reversals: 4,
            fall_kill_y: -5.0,
            max_penetration_depth: 0.05,
            check_tunnel_raycast: true,
            cooldown_ticks: 25,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct MotionSample {
    pos: Vec3,
    intent_mag: f32,
}

/// Detects static stuck pockets, oscillatory traps, world-void falls, and solid-geometry clipping.
#[derive(Clone, Debug)]
pub struct StuckDetector {
    config: StuckConfig,
    history: VecDeque<MotionSample>,
    prev_pos: Option<Vec3>,
    last_reported: BTreeMap<(FindingKind, CellCoord), u64>,
}

impl StuckDetector {
    /// Construct a stuck/traversal detector from `config`.
    #[must_use]
    pub fn new(config: StuckConfig) -> Self {
        Self {
            config,
            history: VecDeque::new(),
            prev_pos: None,
            last_reported: BTreeMap::new(),
        }
    }

    /// Reset transient motion history after a recovery teleport so teleportation is not flagged
    /// as tunneling or clipping.
    pub fn on_recovery_teleport(&mut self, new_pos: Vec3) {
        self.history.clear();
        self.prev_pos = if vec3_is_finite(new_pos) {
            Some(new_pos)
        } else {
            None
        };
    }

    fn can_emit(&mut self, kind: FindingKind, cell: CellCoord, tick: u64) -> bool {
        if let Some(&prev) = self.last_reported.get(&(kind, cell)) {
            if tick.saturating_sub(prev) < self.config.cooldown_ticks {
                return false;
            }
        }
        self.last_reported.insert((kind, cell), tick);
        true
    }

    /// Evaluate the latest tick observation and input, returning zero or more findings.
    pub fn observe_tick(
        &mut self,
        obs: &BotObservation,
        input: &BotInput,
        world: &dyn WorldQuery,
        last_inputs: &[RecordedInput],
    ) -> Vec<Finding> {
        let mut findings = Vec::new();
        if !vec3_is_finite(obs.position) {
            self.prev_pos = None;
            return findings;
        }

        let cell = world.world_to_cell(obs.position);

        // 1. Fall out of world.
        if obs.fell_out_of_world || obs.position[1] < self.config.fall_kill_y {
            if self.can_emit(FindingKind::FallOutOfWorld, cell, obs.tick) {
                findings.push(Finding::new(
                    FindingKind::FallOutOfWorld,
                    obs.tick,
                    obs.position,
                    Some(obs.bot_id),
                    format!(
                        "bot fell out of world at ({:.2}, {:.2}, {:.2}) below kill plane y={:.2}",
                        obs.position[0], obs.position[1], obs.position[2], self.config.fall_kill_y
                    ),
                    last_inputs.to_vec(),
                    json!({
                        "cell": [cell.x, cell.z],
                        "y": obs.position[1],
                        "fall_kill_y": self.config.fall_kill_y,
                        "explicit_flag": obs.fell_out_of_world,
                    }),
                ));
            }
            self.history.clear();
            self.prev_pos = Some(obs.position);
            return findings;
        }

        // 2. Clipping / geometry penetration / wall tunneling.
        let tunneled = self.config.check_tunnel_raycast
            && self.prev_pos.is_some_and(|prev| {
                vec3_dist_xz(prev, obs.position) > 0.05 && world.raycast_blocked(prev, obs.position)
            });
        let penetrated = obs.clipped_wall
            || (obs.penetration_depth.is_finite()
                && obs.penetration_depth > self.config.max_penetration_depth);
        if (penetrated || tunneled) && self.can_emit(FindingKind::Clipping, cell, obs.tick) {
            findings.push(Finding::new(
                FindingKind::Clipping,
                obs.tick,
                obs.position,
                Some(obs.bot_id),
                format!(
                    "bot clipped solid geometry at cell ({},{}) penetration={:.3}m tunneled={}",
                    cell.x, cell.z, obs.penetration_depth, tunneled
                ),
                last_inputs.to_vec(),
                json!({
                    "cell": [cell.x, cell.z],
                    "penetration_depth": obs.penetration_depth,
                    "clipped_wall": obs.clipped_wall,
                    "tunneled": tunneled,
                }),
            ));
        }

        // Record motion sample.
        let max_win = self
            .config
            .no_progress_ticks
            .max(self.config.oscillation_window_ticks)
            .max(2);
        if self.history.len() >= max_win {
            self.history.pop_front();
        }
        self.history.push_back(MotionSample {
            pos: obs.position,
            intent_mag: input.move_magnitude(),
        });
        self.prev_pos = Some(obs.position);

        // 3. Oscillation detection (checked before static no-progress so vibrating traps classify accurately).
        let osc_n = self.config.oscillation_window_ticks.max(4);
        let mut emitted_oscillation = false;
        if self.history.len() >= osc_n {
            let start_idx = self.history.len() - osc_n;
            let (mut path_len, mut reversals) = (0.0f32, 0usize);
            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
            let mut prev_dir: Option<[f32; 2]> = None;

            for i in start_idx..self.history.len() {
                let p = self.history[i].pos;
                min_x = min_x.min(p[0]);
                max_x = max_x.max(p[0]);
                min_z = min_z.min(p[2]);
                max_z = max_z.max(p[2]);
                if i > start_idx {
                    let prev = self.history[i - 1].pos;
                    let dx = p[0] - prev[0];
                    let dz = p[2] - prev[2];
                    let step = (dx * dx + dz * dz).sqrt();
                    path_len += step;
                    if step > 1e-3 {
                        let cur_dir = [dx / step, dz / step];
                        if let Some(pd) = prev_dir {
                            if pd[0] * cur_dir[0] + pd[1] * cur_dir[1] < -0.25 {
                                reversals += 1;
                            }
                        }
                        prev_dir = Some(cur_dir);
                    }
                }
            }
            let span_diag = ((max_x - min_x).powi(2) + (max_z - min_z).powi(2)).sqrt();
            if path_len >= self.config.min_oscillation_path
                && span_diag <= self.config.max_oscillation_span
                && reversals >= self.config.min_oscillation_reversals
            {
                emitted_oscillation = true;
                if self.can_emit(FindingKind::StuckOscillation, cell, obs.tick) {
                    findings.push(Finding::new(
                        FindingKind::StuckOscillation,
                        obs.tick,
                        obs.position,
                        Some(obs.bot_id),
                        format!(
                            "bot oscillated at cell ({},{}) with {reversals} reversals over {osc_n} ticks (path={path_len:.2}m, span={span_diag:.2}m)",
                            cell.x, cell.z
                        ),
                        last_inputs.to_vec(),
                        json!({
                            "cell": [cell.x, cell.z],
                            "window_ticks": osc_n,
                            "path_length_m": path_len,
                            "bounding_span_m": span_diag,
                            "reversals": reversals,
                        }),
                    ));
                }
            }
        }

        // 4. Static no-progress stuck detection.
        let np_n = self.config.no_progress_ticks.max(2);
        if !emitted_oscillation && self.history.len() >= np_n {
            let start_idx = self.history.len() - np_n;
            let first = self.history[start_idx].pos;
            let last = self.history[self.history.len() - 1].pos;
            let net_disp = vec3_dist_xz(first, last);

            let (mut min_x, mut max_x) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut min_z, mut max_z) = (f32::INFINITY, f32::NEG_INFINITY);
            let mut active_intent_ticks = 0usize;
            for i in start_idx..self.history.len() {
                let s = self.history[i];
                min_x = min_x.min(s.pos[0]);
                max_x = max_x.max(s.pos[0]);
                min_z = min_z.min(s.pos[2]);
                max_z = max_z.max(s.pos[2]);
                if s.intent_mag >= self.config.min_move_intent {
                    active_intent_ticks += 1;
                }
            }
            let intent_ratio = (active_intent_ticks as f32) / (np_n as f32);
            let span_diag = ((max_x - min_x).powi(2) + (max_z - min_z).powi(2)).sqrt();

            if intent_ratio >= self.config.min_active_intent_ratio
                && net_disp < self.config.min_progress_dist
                && span_diag < self.config.min_progress_dist
                && self.can_emit(FindingKind::StuckNoProgress, cell, obs.tick)
            {
                findings.push(Finding::new(
                    FindingKind::StuckNoProgress,
                    obs.tick,
                    obs.position,
                    Some(obs.bot_id),
                    format!(
                        "bot stuck with no progress at cell ({},{}) over {np_n} ticks (disp={net_disp:.3}m, span={span_diag:.3}m)",
                        cell.x, cell.z
                    ),
                    last_inputs.to_vec(),
                    json!({
                        "cell": [cell.x, cell.z],
                        "window_ticks": np_n,
                        "net_displacement_m": net_disp,
                        "bounding_span_m": span_diag,
                        "active_intent_ratio": intent_ratio,
                    }),
                ));
            }
        }

        findings
    }
}

// ============================================================================
// 2. Frame-Time Spike & Percentile Budget Detector
// ============================================================================

/// Configuration for [`FrameSpikeDetector`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpikeConfig {
    /// Initial ticks excluded from relative-multiplier spike checks (still subject to `absolute_spike_ms`).
    pub warmup_ticks: u64,
    /// Rolling window size for baseline median calculation.
    pub rolling_window: usize,
    /// Multiplier over rolling baseline median that flags a spike (e.g. `2.5`).
    pub spike_multiplier: f64,
    /// Minimum excess over baseline (ms) required to suppress sub-millisecond noise false positives.
    pub min_spike_delta_ms: f64,
    /// Hard ceiling (ms) above which any tick is always flagged as a hitch spike.
    pub absolute_spike_ms: f64,
    /// Optional CI gate ceiling on run-wide `p95` frame time (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_p95_ms: Option<f64>,
    /// Optional CI gate ceiling on run-wide `p99` frame time (ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_p99_ms: Option<f64>,
}

impl Default for SpikeConfig {
    fn default() -> Self {
        Self {
            warmup_ticks: 8,
            rolling_window: 32,
            spike_multiplier: 2.5,
            min_spike_delta_ms: 4.0,
            absolute_spike_ms: 50.0,
            max_p95_ms: None,
            max_p99_ms: None,
        }
    }
}

/// Contiguous window of hitch/spike ticks coalesced into one performance incident.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpikeWindow {
    /// First tick in the spike window (inclusive).
    pub start_tick: u64,
    /// Last tick in the spike window (inclusive).
    pub end_tick: u64,
    /// Tick with the maximum frame time inside the window.
    pub peak_tick: u64,
    /// Peak frame duration in milliseconds.
    pub peak_ms: f64,
    /// Rolling baseline median at the peak tick (ms).
    pub baseline_ms: f64,
    /// Number of consecutive spike ticks in the window.
    pub tick_count: u64,
}

/// Summary of measured frame-time percentiles and detected spike windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrameTimeReport {
    /// Total ticks measured.
    pub ticks_measured: u64,
    /// Minimum tick duration (ms).
    pub min_ms: f64,
    /// Arithmetic mean tick duration (ms).
    pub mean_ms: f64,
    /// 50th percentile (median) tick duration (ms).
    pub p50_ms: f64,
    /// 95th percentile tick duration (ms).
    pub p95_ms: f64,
    /// 99th percentile tick duration (ms).
    pub p99_ms: f64,
    /// Maximum tick duration (ms).
    pub max_ms: f64,
    /// Detected hitch/spike windows in chronological order.
    pub spike_windows: Vec<SpikeWindow>,
}

#[derive(Clone, Debug)]
struct ActiveSpikeWindow {
    window: SpikeWindow,
    peak_position: Vec3,
    peak_bot_id: u64,
    peak_inputs: Vec<RecordedInput>,
}

/// Deterministic per-tick frame-time analyzer with rolling-median spike windows and percentile budgets.
#[derive(Clone, Debug)]
pub struct FrameSpikeDetector {
    config: SpikeConfig,
    samples_ms: Vec<f64>,
    rolling: VecDeque<f64>,
    active_window: Option<ActiveSpikeWindow>,
    closed_windows: Vec<SpikeWindow>,
    last_position: Vec3,
    last_bot_id: u64,
    last_tick: u64,
}

impl FrameSpikeDetector {
    /// Construct a frame-time spike detector from `config`.
    #[must_use]
    pub fn new(config: SpikeConfig) -> Self {
        Self {
            config,
            samples_ms: Vec::new(),
            rolling: VecDeque::new(),
            active_window: None,
            closed_windows: Vec::new(),
            last_position: [0.0, 0.0, 0.0],
            last_bot_id: 0,
            last_tick: 0,
        }
    }

    fn rolling_median(&self) -> f64 {
        if self.rolling.is_empty() {
            return 0.0;
        }
        let mut buf: Vec<f64> = self.rolling.iter().copied().collect();
        buf.sort_by(f64::total_cmp);
        percentile_sorted(&buf, 0.5)
    }

    fn flush_active_window(&mut self) -> Option<Finding> {
        let active = self.active_window.take()?;
        let win = active.window.clone();
        self.closed_windows.push(win.clone());
        Some(Finding::new(
            FindingKind::FrameSpike,
            win.peak_tick,
            active.peak_position,
            Some(active.peak_bot_id),
            format!(
                "frame spike window ticks {}..={} peak {:.2}ms at tick {} (baseline {:.2}ms, {} tick(s))",
                win.start_tick, win.end_tick, win.peak_ms, win.peak_tick, win.baseline_ms, win.tick_count
            ),
            active.peak_inputs,
            json!({
                "start_tick": win.start_tick,
                "end_tick": win.end_tick,
                "peak_tick": win.peak_tick,
                "peak_ms": round3(win.peak_ms),
                "baseline_ms": round3(win.baseline_ms),
                "tick_count": win.tick_count,
            }),
        ))
    }

    /// Record one tick's measured duration (ms). Returns a [`Finding`] whenever a spike window closes.
    pub fn record_tick(
        &mut self,
        tick: u64,
        duration_ms: f64,
        position: Vec3,
        bot_id: u64,
        last_inputs: &[RecordedInput],
    ) -> Option<Finding> {
        let ms = if duration_ms.is_finite() && duration_ms >= 0.0 {
            duration_ms
        } else {
            0.0
        };
        self.samples_ms.push(ms);
        self.last_position = position;
        self.last_bot_id = bot_id;
        self.last_tick = tick;

        let baseline = self.rolling_median();
        let abs_trigger = ms > self.config.absolute_spike_ms;
        let rel_trigger = tick >= self.config.warmup_ticks
            && !self.rolling.is_empty()
            && ms >= baseline * self.config.spike_multiplier
            && (ms - baseline) >= self.config.min_spike_delta_ms;
        let is_spike = abs_trigger || rel_trigger;

        // Only fold non-spike ticks (or warmup ticks) into the rolling baseline so sustained
        // spike bursts do not poison the baseline and mask themselves.
        let win_cap = self.config.rolling_window.max(1);
        if !is_spike || tick < self.config.warmup_ticks {
            if self.rolling.len() >= win_cap {
                self.rolling.pop_front();
            }
            self.rolling.push_back(ms);
        }

        if is_spike {
            match self.active_window.as_mut() {
                Some(active) if tick == active.window.end_tick + 1 => {
                    active.window.end_tick = tick;
                    active.window.tick_count += 1;
                    if ms > active.window.peak_ms {
                        active.window.peak_ms = ms;
                        active.window.peak_tick = tick;
                        active.window.baseline_ms = baseline;
                        active.peak_position = position;
                        active.peak_bot_id = bot_id;
                        active.peak_inputs = last_inputs.to_vec();
                    }
                    None
                }
                Some(_) => {
                    let prev_finding = self.flush_active_window();
                    self.active_window = Some(ActiveSpikeWindow {
                        window: SpikeWindow {
                            start_tick: tick,
                            end_tick: tick,
                            peak_tick: tick,
                            peak_ms: ms,
                            baseline_ms: baseline,
                            tick_count: 1,
                        },
                        peak_position: position,
                        peak_bot_id: bot_id,
                        peak_inputs: last_inputs.to_vec(),
                    });
                    prev_finding
                }
                None => {
                    self.active_window = Some(ActiveSpikeWindow {
                        window: SpikeWindow {
                            start_tick: tick,
                            end_tick: tick,
                            peak_tick: tick,
                            peak_ms: ms,
                            baseline_ms: baseline,
                            tick_count: 1,
                        },
                        peak_position: position,
                        peak_bot_id: bot_id,
                        peak_inputs: last_inputs.to_vec(),
                    });
                    None
                }
            }
        } else {
            self.flush_active_window()
        }
    }

    /// Close any open spike window, compute final percentiles, and evaluate CI p95/p99 budgets.
    pub fn finish(&mut self, trailing_inputs: &[RecordedInput]) -> (FrameTimeReport, Vec<Finding>) {
        let mut findings = Vec::new();
        if let Some(f) = self.flush_active_window() {
            findings.push(f);
        }

        let report = if self.samples_ms.is_empty() {
            FrameTimeReport {
                ticks_measured: 0,
                min_ms: 0.0,
                mean_ms: 0.0,
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
                max_ms: 0.0,
                spike_windows: self.closed_windows.clone(),
            }
        } else {
            let mut sorted = self.samples_ms.clone();
            sorted.sort_by(f64::total_cmp);
            let sum: f64 = sorted.iter().sum();
            FrameTimeReport {
                ticks_measured: sorted.len() as u64,
                min_ms: round3(sorted[0]),
                mean_ms: round3(sum / (sorted.len() as f64)),
                p50_ms: round3(percentile_sorted(&sorted, 0.50)),
                p95_ms: round3(percentile_sorted(&sorted, 0.95)),
                p99_ms: round3(percentile_sorted(&sorted, 0.99)),
                max_ms: round3(*sorted.last().unwrap_or(&0.0)),
                spike_windows: self.closed_windows.clone(),
            }
        };

        if let Some(budget) = self.config.max_p95_ms {
            if report.p95_ms > budget {
                findings.push(Finding::new(
                    FindingKind::FrameBudgetExceeded,
                    self.last_tick,
                    self.last_position,
                    Some(self.last_bot_id),
                    format!(
                        "p95 frame time {:.3}ms exceeded budget {:.3}ms",
                        report.p95_ms, budget
                    ),
                    trailing_inputs.to_vec(),
                    json!({
                        "metric": "p95_ms",
                        "actual_ms": report.p95_ms,
                        "budget_ms": budget,
                    }),
                ));
            }
        }

        if let Some(budget) = self.config.max_p99_ms {
            if report.p99_ms > budget {
                findings.push(Finding::new(
                    FindingKind::FrameBudgetExceeded,
                    self.last_tick,
                    self.last_position,
                    Some(self.last_bot_id),
                    format!(
                        "p99 frame time {:.3}ms exceeded budget {:.3}ms",
                        report.p99_ms, budget
                    ),
                    trailing_inputs.to_vec(),
                    json!({
                        "metric": "p99_ms",
                        "actual_ms": report.p99_ms,
                        "budget_ms": budget,
                    }),
                ));
            }
        }

        (report, findings)
    }
}

/// Deterministic Type-7 linear-interpolated percentile over a non-empty sorted slice.
#[must_use]
pub fn percentile_sorted(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let q = q.clamp(0.0, 1.0);
    let pos = q * ((sorted.len() - 1) as f64);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    if lo == hi {
        sorted[lo]
    } else {
        let frac = pos - (lo as f64);
        sorted[lo] + (sorted[hi] - sorted[lo]) * frac
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

// ============================================================================
// 3. NaN / Inf Transform Sanity Detector
// ============================================================================

/// Configuration for [`TransformSanityDetector`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TransformSanityConfig {
    /// Optional coordinate magnitude ceiling; values exceeding this are flagged alongside NaN/inf.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_abs_coord: Option<f32>,
}

/// Detects `NaN`, `+inf`, and `-inf` in bot and scene entity transforms and velocities.
#[derive(Clone, Debug)]
pub struct TransformSanityDetector {
    config: TransformSanityConfig,
    reported: BTreeSet<(u64, String)>,
}

impl TransformSanityDetector {
    /// Construct a transform sanity detector.
    #[must_use]
    pub fn new(config: TransformSanityConfig) -> Self {
        Self {
            config,
            reported: BTreeSet::new(),
        }
    }

    fn is_bad(&self, v: f32) -> Option<&'static str> {
        if v.is_nan() {
            Some("NaN")
        } else if v.is_infinite() {
            if v.is_sign_positive() {
                Some("+inf")
            } else {
                Some("-inf")
            }
        } else if self.config.max_abs_coord.is_some_and(|cap| v.abs() > cap) {
            Some("overflow")
        } else {
            None
        }
    }

    fn check_slice(
        &mut self,
        entity: (u64, &str),
        field: &str,
        values: &[f32],
        obs: &BotObservation,
        last_inputs: &[RecordedInput],
        out: &mut Vec<Finding>,
    ) {
        let (entity_id, entity_name) = entity;
        for (idx, &v) in values.iter().enumerate() {
            if let Some(reason) = self.is_bad(v) {
                let key = format!("{field}[{idx}]");
                if self.reported.insert((entity_id, key.clone())) {
                    out.push(Finding::new(
                        FindingKind::NonFiniteTransform,
                        obs.tick,
                        obs.position,
                        Some(entity_id),
                        format!(
                            "entity '{entity_name}' (id={entity_id}) has non-finite {key}={reason}"
                        ),
                        last_inputs.to_vec(),
                        json!({
                            "entity_id": entity_id,
                            "entity_name": entity_name,
                            "field": key,
                            "classification": reason,
                        }),
                    ));
                }
            }
        }
    }

    /// Inspect bot kinematics and all [`crate::world::TransformSnapshot`] records for this tick.
    pub fn observe_tick(
        &mut self,
        obs: &BotObservation,
        last_inputs: &[RecordedInput],
    ) -> Vec<Finding> {
        let mut out = Vec::new();
        let bot = (obs.bot_id, "bot");
        self.check_slice(bot, "position", &obs.position, obs, last_inputs, &mut out);
        self.check_slice(bot, "velocity", &obs.velocity, obs, last_inputs, &mut out);
        self.check_slice(bot, "yaw_rad", &[obs.yaw_rad], obs, last_inputs, &mut out);

        for tr in &obs.transforms {
            let ent = (tr.entity_id, tr.name.as_str());
            self.check_slice(ent, "position", &tr.position, obs, last_inputs, &mut out);
            self.check_slice(
                ent,
                "rotation_quat",
                &tr.rotation_quat,
                obs,
                last_inputs,
                &mut out,
            );
            self.check_slice(ent, "scale", &tr.scale, obs, last_inputs, &mut out);
            self.check_slice(ent, "velocity", &tr.velocity, obs, last_inputs, &mut out);
        }
        out
    }
}

// ============================================================================
// 4. Soft-Lock & Unreachable Objective Detector
// ============================================================================

/// Configuration for [`SoftLockDetector`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoftLockConfig {
    /// Evaluate objective reachability every `check_every_ticks` ticks.
    pub check_every_ticks: u64,
    /// Consecutive unreachable checks required to confirm a full soft-lock (`AE-BOT-0401`).
    pub confirm_checks: u32,
    /// Also emit `AE-BOT-0403` warnings for individual unreachable objectives even if others remain reachable.
    pub report_individual_unreachable: bool,
}

impl Default for SoftLockConfig {
    fn default() -> Self {
        Self {
            check_every_ticks: 1,
            confirm_checks: 3,
            report_individual_unreachable: true,
        }
    }
}

/// Detects unreachable objectives and full progression soft-locks via [`WorldQuery::find_path`].
#[derive(Clone, Debug)]
pub struct SoftLockDetector {
    config: SoftLockConfig,
    consecutive_all_unreachable: u32,
    first_unreachable_tick: Option<u64>,
    soft_lock_reported: bool,
    reported_objectives: BTreeSet<String>,
}

impl SoftLockDetector {
    /// Construct a soft-lock detector.
    #[must_use]
    pub fn new(config: SoftLockConfig) -> Self {
        Self {
            config,
            consecutive_all_unreachable: 0,
            first_unreachable_tick: None,
            soft_lock_reported: false,
            reported_objectives: BTreeSet::new(),
        }
    }

    /// Evaluate objective reachability on the current tick.
    pub fn observe_tick(
        &mut self,
        obs: &BotObservation,
        world: &dyn WorldQuery,
        last_inputs: &[RecordedInput],
    ) -> Vec<Finding> {
        let mut out = Vec::new();
        let stride = self.config.check_every_ticks.max(1);
        if !obs.tick.is_multiple_of(stride) || !vec3_is_finite(obs.position) {
            return out;
        }

        let required_incomplete: Vec<_> = obs
            .objectives
            .iter()
            .filter(|o| !o.completed && o.required)
            .collect();
        if required_incomplete.is_empty() {
            self.consecutive_all_unreachable = 0;
            self.first_unreachable_tick = None;
            return out;
        }

        let mut unreachable_ids: Vec<String> = Vec::new();
        let mut any_reachable = false;

        for obj in &required_incomplete {
            let within = vec3_dist_xz(obs.position, obj.position) <= obj.radius.max(0.1);
            let reachable = within || world.find_path(obs.position, obj.position).is_some();
            if reachable {
                any_reachable = true;
            } else {
                unreachable_ids.push(obj.id.clone());
                if self.config.report_individual_unreachable
                    && self.reported_objectives.insert(obj.id.clone())
                {
                    out.push(Finding::new(
                        FindingKind::UnreachableObjective,
                        obs.tick,
                        obs.position,
                        Some(obs.bot_id),
                        format!(
                            "objective '{}' at ({:.2}, {:.2}, {:.2}) is unreachable from ({:.2}, {:.2}, {:.2})",
                            obj.id,
                            obj.position[0],
                            obj.position[1],
                            obj.position[2],
                            obs.position[0],
                            obs.position[1],
                            obs.position[2],
                        ),
                        last_inputs.to_vec(),
                        json!({
                            "objective_id": obj.id,
                            "objective_position": obj.position,
                        }),
                    ));
                }
            }
        }

        if !any_reachable {
            if self.consecutive_all_unreachable == 0 {
                self.first_unreachable_tick = Some(obs.tick);
            }
            self.consecutive_all_unreachable += 1;
            if self.consecutive_all_unreachable >= self.config.confirm_checks.max(1)
                && !self.soft_lock_reported
            {
                self.soft_lock_reported = true;
                unreachable_ids.sort();
                let trigger_tick = self.first_unreachable_tick.unwrap_or(obs.tick);
                out.push(Finding::new(
                    FindingKind::SoftLock,
                    obs.tick,
                    obs.position,
                    Some(obs.bot_id),
                    format!(
                        "soft-lock detected: {} required objective(s) unreachable ({}) since tick {}",
                        unreachable_ids.len(),
                        unreachable_ids.join(", "),
                        trigger_tick
                    ),
                    last_inputs.to_vec(),
                    json!({
                        "unreachable_objectives": unreachable_ids,
                        "first_unreachable_tick": trigger_tick,
                        "confirmed_checks": self.consecutive_all_unreachable,
                    }),
                ));
            }
        } else {
            self.consecutive_all_unreachable = 0;
            self.first_unreachable_tick = None;
        }

        out
    }
}

// ============================================================================
// 5. Coverage Map & Spatial Heatmap
// ============================================================================

/// Configuration for [`CoverageTracker`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoverageConfig {
    /// Optional target coverage fraction in `(0.0, 1.0]`. Falling short emits `AE-BOT-0402`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_coverage_fraction: Option<f64>,
    /// Number of top-visited hotspot cells surfaced in [`CoverageReport::hotspots`].
    pub top_hotspots: usize,
}

impl Default for CoverageConfig {
    fn default() -> Self {
        Self {
            target_coverage_fraction: None,
            top_hotspots: 8,
        }
    }
}

/// One cell entry in the spatial coverage heatmap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeatmapCell {
    /// Grid column along `+X`.
    pub x: i32,
    /// Grid row along `+Z`.
    pub z: i32,
    /// Number of ticks the bot occupied this cell.
    pub visits: u64,
    /// First tick index this cell was visited.
    pub first_visit_tick: u64,
}

/// Spatial coverage report summarizing visited cells, coverage ratio, and visit heatmap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoverageReport {
    /// Quantization cell size in meters.
    pub cell_size: f32,
    /// Number of unique cells visited by the bot.
    pub visited_cells: usize,
    /// Known total walkable cell count reported by the world, if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_walkable_cells: Option<usize>,
    /// Visited fraction in `[0.0, 1.0]` when `known_walkable_cells` is known, else `1.0` if any cell visited.
    pub coverage_fraction: f64,
    /// Highest-traffic cells ordered by `(visits desc, x asc, z asc)`.
    pub hotspots: Vec<HeatmapCell>,
    /// All visited cells ordered stably by `(x asc, z asc)`.
    pub cells: Vec<HeatmapCell>,
}

/// Tracks visited grid cells and visit frequencies to produce coverage metrics and heatmaps.
#[derive(Clone, Debug)]
pub struct CoverageTracker {
    config: CoverageConfig,
    cell_size: f32,
    known_walkable_cells: Option<usize>,
    visits: BTreeMap<CellCoord, (u64, u64)>, // cell -> (count, first_tick)
}

impl CoverageTracker {
    /// Construct a coverage tracker bound to `world`'s cell size and walkable cell ground truth.
    #[must_use]
    pub fn new(config: CoverageConfig, world: &dyn WorldQuery) -> Self {
        Self {
            config,
            cell_size: world.cell_size(),
            known_walkable_cells: world.known_walkable_cell_count(),
            visits: BTreeMap::new(),
        }
    }

    /// Record the bot's current position into the heatmap.
    pub fn record_position(&mut self, tick: u64, pos: Vec3, world: &dyn WorldQuery) {
        if !vec3_is_finite(pos) {
            return;
        }
        let cell = world.world_to_cell(pos);
        self.visits
            .entry(cell)
            .and_modify(|(count, _)| *count += 1)
            .or_insert((1, tick));
    }

    /// Number of unique cells visited so far.
    #[must_use]
    pub fn visited_count(&self) -> usize {
        self.visits.len()
    }

    /// Finalize the coverage report and emit `AE-BOT-0402` if below `target_coverage_fraction`.
    pub fn finish(
        &self,
        last_tick: u64,
        last_pos: Vec3,
        bot_id: u64,
        trailing_inputs: &[RecordedInput],
    ) -> (CoverageReport, Option<Finding>) {
        let cells: Vec<HeatmapCell> = self
            .visits
            .iter()
            .map(|(&cell, &(visits, first_visit_tick))| HeatmapCell {
                x: cell.x,
                z: cell.z,
                visits,
                first_visit_tick,
            })
            .collect();

        let visited_cells = cells.len();
        let coverage_fraction = match self.known_walkable_cells {
            Some(0) => 0.0,
            Some(total) => ((visited_cells as f64) / (total as f64)).clamp(0.0, 1.0),
            None => {
                if visited_cells > 0 {
                    1.0
                } else {
                    0.0
                }
            }
        };

        let mut hotspots = cells.clone();
        hotspots.sort_by(|a, b| {
            b.visits
                .cmp(&a.visits)
                .then_with(|| a.x.cmp(&b.x))
                .then_with(|| a.z.cmp(&b.z))
        });
        hotspots.truncate(self.config.top_hotspots);

        let report = CoverageReport {
            cell_size: self.cell_size,
            visited_cells,
            known_walkable_cells: self.known_walkable_cells,
            coverage_fraction: (coverage_fraction * 10_000.0).round() / 10_000.0,
            hotspots,
            cells,
        };

        let finding = self.config.target_coverage_fraction.and_then(|target| {
            if coverage_fraction < target {
                Some(Finding::new(
                    FindingKind::LowCoverage,
                    last_tick,
                    last_pos,
                    Some(bot_id),
                    format!(
                        "explored {:.1}% ({visited_cells}/{}) walkable cells, below target {:.1}%",
                        coverage_fraction * 100.0,
                        self.known_walkable_cells
                            .map_or_else(|| "?".to_string(), |n| n.to_string()),
                        target * 100.0
                    ),
                    trailing_inputs.to_vec(),
                    json!({
                        "visited_cells": visited_cells,
                        "known_walkable_cells": self.known_walkable_cells,
                        "coverage_fraction": report.coverage_fraction,
                        "target_coverage_fraction": target,
                    }),
                ))
            } else {
                None
            }
        });

        (report, finding)
    }
}
