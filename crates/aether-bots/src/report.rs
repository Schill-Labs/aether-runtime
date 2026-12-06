//! Deterministic JSON + Markdown reporting and CI exit-code policy for `aether-bots`.

use crate::crash::CrashCaptureRecord;
use crate::detectors::{CoverageReport, Finding, FindingKind, FrameTimeReport};
use crate::repro::ReproTrace;
use aether_diag::{Report as DiagReport, Severity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::ExitCode;

/// Wire schema version for [`PlaytestBotReport`].
pub const REPORT_SCHEMA: &str = "aether.bots.report.v1";

/// Deterministic process exit code suitable for CI automation gates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(i32)]
pub enum CiExitCode {
    /// All CI gates passed.
    Pass = 0,
    /// One or more blocking QA findings (stuck, soft-lock, NaN, budget, etc.) failed the gate.
    FindingsFailed = 1,
    /// A runtime panic or crash (`AE-BOT-0301`) occurred during execution.
    Crash = 2,
    /// Runner configuration was invalid (`AE-BOT-0001`).
    InvalidConfig = 3,
}

impl CiExitCode {
    /// Numeric POSIX/Windows exit status code.
    #[must_use]
    pub const fn as_i32(self) -> i32 {
        self as i32
    }

    /// Convert to [`std::process::ExitCode`].
    #[must_use]
    pub fn to_exit_code(self) -> ExitCode {
        ExitCode::from(self as u8)
    }
}

/// Configurable CI pass/fail policy mapping findings to [`CiExitCode`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitCodePolicy {
    /// Fail CI when any `Severity::Warning` finding is emitted.
    pub fail_on_warnings: bool,
    /// Fail CI specifically when frame-time hitch spikes (`AE-BOT-0201`) are detected.
    pub fail_on_frame_spikes: bool,
    /// Fail CI specifically when spatial coverage falls below target (`AE-BOT-0402`).
    pub fail_on_low_coverage: bool,
    /// Maximum tolerated `Severity::Error` findings (excluding crashes and invalid config).
    pub max_allowed_errors: usize,
}

impl ExitCodePolicy {
    /// Strict CI policy: fails on any error, warning, frame spike, or low coverage.
    #[must_use]
    pub const fn strict() -> Self {
        Self {
            fail_on_warnings: true,
            fail_on_frame_spikes: true,
            fail_on_low_coverage: true,
            max_allowed_errors: 0,
        }
    }

    /// Evaluate `findings` and return the deterministic CI exit code.
    #[must_use]
    pub fn evaluate(&self, findings: &[Finding]) -> CiExitCode {
        if findings
            .iter()
            .any(|f| f.kind == FindingKind::InvalidConfig)
        {
            return CiExitCode::InvalidConfig;
        }
        if findings
            .iter()
            .any(|f| f.kind == FindingKind::PanicCaptured)
        {
            return CiExitCode::Crash;
        }

        let errors = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count();
        if errors > self.max_allowed_errors {
            return CiExitCode::FindingsFailed;
        }

        if self.fail_on_warnings && findings.iter().any(|f| f.severity == Severity::Warning) {
            return CiExitCode::FindingsFailed;
        }
        if self.fail_on_frame_spikes && findings.iter().any(|f| f.kind == FindingKind::FrameSpike) {
            return CiExitCode::FindingsFailed;
        }
        if self.fail_on_low_coverage && findings.iter().any(|f| f.kind == FindingKind::LowCoverage)
        {
            return CiExitCode::FindingsFailed;
        }

        CiExitCode::Pass
    }
}

/// Aggregated counts for quick CI dashboard ingestion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReportSummary {
    /// Total number of findings across all severities.
    pub total_findings: usize,
    /// Count of `Severity::Error` findings.
    pub errors: usize,
    /// Count of `Severity::Warning` findings.
    pub warnings: usize,
    /// Count of `Severity::Info` findings.
    pub infos: usize,
    /// Count of captured panics/crashes (`AE-BOT-0301`).
    pub crashes: usize,
    /// Count of stuck, oscillation, fall, and clipping findings (`AE-BOT-0101..0104`).
    pub stuck_and_traversal: usize,
    /// Count of soft-lock findings (`AE-BOT-0401`).
    pub soft_locks: usize,
    /// Count of non-finite transform findings (`AE-BOT-0302`).
    pub non_finite_transforms: usize,
    /// Count of detected frame-time spike windows (`AE-BOT-0201`).
    pub spike_windows: usize,
    /// Unique cells visited during the run.
    pub visited_cells: usize,
    /// Total walkable cells reported by the world, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_walkable_cells: Option<usize>,
    /// Explored coverage fraction in `[0.0, 1.0]`.
    pub coverage_fraction: f64,
    /// Count of findings grouped by `AE-BOT-*` code in sorted key order.
    pub counts_by_code: BTreeMap<String, usize>,
}

/// Complete, deterministically ordered report produced by [`crate::BotRunner`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaytestBotReport {
    /// Always [`REPORT_SCHEMA`].
    pub schema: String,
    /// Scene/map name.
    pub scene: String,
    /// Policy driver name.
    pub policy: String,
    /// Deterministic RNG seed for reproduction.
    pub seed: u64,
    /// Number of simulation ticks executed.
    pub ticks_executed: u64,
    /// Fixed simulation timestep in seconds.
    pub dt: f32,
    /// Numeric CI exit code (`0` pass, `1` findings, `2` crash, `3` invalid config).
    pub exit_code: i32,
    /// True iff `exit_code == 0`.
    pub passed: bool,
    /// High-level summary counts.
    pub summary: ReportSummary,
    /// Per-tick timing percentiles and coalesced spike windows.
    pub frame_time_stats: FrameTimeReport,
    /// Spatial coverage statistics and heatmap cells.
    pub coverage: CoverageReport,
    /// Stably sorted QA findings.
    pub findings: Vec<Finding>,
    /// Full `aether.diag.v1` diagnostic report mirroring `findings`.
    pub diagnostics: DiagReport,
    /// Reproducible RLE input trace with seed and SHA-256 digest.
    pub repro: ReproTrace,
    /// Captured `aether-crash` records, if any panics occurred.
    pub crash_reports: Vec<CrashCaptureRecord>,
}

impl PlaytestBotReport {
    /// Build a stably sorted report from run outputs and evaluate `exit_policy`.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        scene: impl Into<String>,
        policy: impl Into<String>,
        seed: u64,
        ticks_executed: u64,
        dt: f32,
        mut findings: Vec<Finding>,
        frame_time_stats: FrameTimeReport,
        coverage: CoverageReport,
        repro: ReproTrace,
        crash_reports: Vec<CrashCaptureRecord>,
        exit_policy: &ExitCodePolicy,
    ) -> Self {
        let scene = scene.into();
        let policy = policy.into();

        // Enforce deterministic canonical ordering on findings.
        findings.sort_by(|a, b| a.sort_key().cmp(&b.sort_key()));

        let diagnostics = DiagReport::from_diagnostics(
            findings.iter().map(|f| f.to_diagnostic(&scene)).collect(),
        );

        let ci_code = exit_policy.evaluate(&findings);
        let exit_code = ci_code.as_i32();
        let passed = ci_code == CiExitCode::Pass;

        let mut counts_by_code = BTreeMap::new();
        for f in &findings {
            *counts_by_code.entry(f.code.clone()).or_insert(0) += 1;
        }

        let summary = ReportSummary {
            total_findings: findings.len(),
            errors: findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .count(),
            warnings: findings
                .iter()
                .filter(|f| f.severity == Severity::Warning)
                .count(),
            infos: findings
                .iter()
                .filter(|f| f.severity == Severity::Info)
                .count(),
            crashes: findings
                .iter()
                .filter(|f| f.kind == FindingKind::PanicCaptured)
                .count(),
            stuck_and_traversal: findings
                .iter()
                .filter(|f| {
                    matches!(
                        f.kind,
                        FindingKind::StuckNoProgress
                            | FindingKind::StuckOscillation
                            | FindingKind::FallOutOfWorld
                            | FindingKind::Clipping
                    )
                })
                .count(),
            soft_locks: findings
                .iter()
                .filter(|f| f.kind == FindingKind::SoftLock)
                .count(),
            non_finite_transforms: findings
                .iter()
                .filter(|f| f.kind == FindingKind::NonFiniteTransform)
                .count(),
            spike_windows: frame_time_stats.spike_windows.len(),
            visited_cells: coverage.visited_cells,
            known_walkable_cells: coverage.known_walkable_cells,
            coverage_fraction: coverage.coverage_fraction,
            counts_by_code,
        };

        Self {
            schema: REPORT_SCHEMA.to_string(),
            scene,
            policy,
            seed,
            ticks_executed,
            dt,
            exit_code,
            passed,
            summary,
            frame_time_stats,
            coverage,
            findings,
            diagnostics,
            repro,
            crash_reports,
        }
    }

    /// Serialize to deterministic pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Serialize to compact single-line JSON.
    pub fn to_json_compact(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Render a deterministic, CI-friendly Markdown report including ASCII coverage heatmap and
    /// repro trace summary.
    #[must_use]
    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let verdict = if self.passed { "PASS" } else { "FAIL" };

        let _ = writeln!(out, "# Aether Playtest Bot Report: `{}`", self.scene);
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- **Verdict:** `{verdict}` (exit code `{}`)",
            self.exit_code
        );
        let _ = writeln!(out, "- **Schema:** `{}`", self.schema);
        let _ = writeln!(out, "- **Policy:** `{}`", self.policy);
        let _ = writeln!(out, "- **Seed:** `{}`", self.seed);
        let _ = writeln!(
            out,
            "- **Ticks:** `{}` (`dt = {:.6}s`)",
            self.ticks_executed, self.dt
        );
        let _ = writeln!(
            out,
            "- **Repro Trace SHA-256:** `{}`",
            self.repro.trace_sha256
        );
        let _ = writeln!(out);

        // Summary table
        let _ = writeln!(out, "## Summary");
        let _ = writeln!(out);
        let _ = writeln!(out, "| Metric | Value |");
        let _ = writeln!(out, "| --- | ---: |");
        let _ = writeln!(out, "| Total findings | {} |", self.summary.total_findings);
        let _ = writeln!(out, "| Errors | {} |", self.summary.errors);
        let _ = writeln!(out, "| Warnings | {} |", self.summary.warnings);
        let _ = writeln!(out, "| Infos | {} |", self.summary.infos);
        let _ = writeln!(out, "| Crashes | {} |", self.summary.crashes);
        let _ = writeln!(
            out,
            "| Stuck / Traversal | {} |",
            self.summary.stuck_and_traversal
        );
        let _ = writeln!(out, "| Soft-locks | {} |", self.summary.soft_locks);
        let _ = writeln!(
            out,
            "| Non-finite transforms | {} |",
            self.summary.non_finite_transforms
        );
        let _ = writeln!(out, "| Spike windows | {} |", self.summary.spike_windows);
        let walkable_str = self
            .summary
            .known_walkable_cells
            .map_or_else(|| "?".to_string(), |n| n.to_string());
        let _ = writeln!(
            out,
            "| Coverage | {:.2}% ({}/{}) |",
            self.summary.coverage_fraction * 100.0,
            self.summary.visited_cells,
            walkable_str
        );
        let _ = writeln!(out);

        // Frame timing section
        let ft = &self.frame_time_stats;
        let _ = writeln!(out, "## Frame-Time Telemetry");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| Ticks | Min (ms) | Mean (ms) | p50 (ms) | p95 (ms) | p99 (ms) | Max (ms) |"
        );
        let _ = writeln!(out, "| ---: | ---: | ---: | ---: | ---: | ---: | ---: |");
        let _ = writeln!(
            out,
            "| {} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} | {:.3} |",
            ft.ticks_measured, ft.min_ms, ft.mean_ms, ft.p50_ms, ft.p95_ms, ft.p99_ms, ft.max_ms
        );
        let _ = writeln!(out);

        if !ft.spike_windows.is_empty() {
            let _ = writeln!(out, "### Spike Windows");
            let _ = writeln!(out);
            let _ = writeln!(
                out,
                "| Start Tick | End Tick | Peak Tick | Peak (ms) | Baseline (ms) | Ticks |"
            );
            let _ = writeln!(out, "| ---: | ---: | ---: | ---: | ---: | ---: |");
            for w in &ft.spike_windows {
                let _ = writeln!(
                    out,
                    "| {} | {} | {} | {:.3} | {:.3} | {} |",
                    w.start_tick, w.end_tick, w.peak_tick, w.peak_ms, w.baseline_ms, w.tick_count
                );
            }
            let _ = writeln!(out);
        }

        // Findings table
        let _ = writeln!(out, "## Findings");
        let _ = writeln!(out);
        if self.findings.is_empty() {
            let _ = writeln!(out, "No findings recorded.");
        } else {
            let _ = writeln!(
                out,
                "| Tick | Code | Severity | Position | Last Input | Message |"
            );
            let _ = writeln!(out, "| ---: | --- | --- | --- | --- | --- |");
            for f in &self.findings {
                let pos_str = format!(
                    "({:.2}, {:.2}, {:.2})",
                    sanitize_display_f32(f.position[0]),
                    sanitize_display_f32(f.position[1]),
                    sanitize_display_f32(f.position[2])
                );
                let last_inp = f.last_inputs.last().map_or_else(
                    || "-".to_string(),
                    |r| {
                        format!(
                            "t{}: move=({:.2},{:.2}) j={} i={}",
                            r.tick,
                            r.input.move_dir[0],
                            r.input.move_dir[1],
                            u8::from(r.input.jump),
                            u8::from(r.input.interact)
                        )
                    },
                );
                let escaped_msg = f.message.replace('|', "\\|");
                let _ = writeln!(
                    out,
                    "| {} | `{}` | `{}` | `{pos_str}` | `{last_inp}` | {escaped_msg} |",
                    f.tick, f.code, f.severity
                );
            }
        }
        let _ = writeln!(out);

        // Coverage heatmap
        let _ = writeln!(out, "## Coverage Heatmap");
        let _ = writeln!(out);
        if self.coverage.cells.is_empty() {
            let _ = writeln!(out, "No cells visited.");
        } else {
            let _ = writeln!(out, "```text");
            let _ = write!(out, "{}", render_ascii_heatmap(&self.coverage));
            let _ = writeln!(out, "```");
            let _ = writeln!(out);
            let _ = writeln!(out, "Top hotspot cells:");
            let _ = writeln!(out);
            let _ = writeln!(out, "| Cell (x, z) | Visits | First Visit Tick |");
            let _ = writeln!(out, "| --- | ---: | ---: |");
            for h in &self.coverage.hotspots {
                let _ = writeln!(
                    out,
                    "| ({}, {}) | {} | {} |",
                    h.x, h.z, h.visits, h.first_visit_tick
                );
            }
        }
        let _ = writeln!(out);

        // Minimal repro trace
        let _ = writeln!(out, "## Repro Trace");
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "- **Seed:** `{}` | **Spans:** `{}` | **Total Ticks:** `{}` | **Minimized:** `{}`",
            self.repro.seed,
            self.repro.spans.len(),
            self.repro.total_ticks,
            self.repro.minimized
        );
        if let (Some(code), Some(tick)) = (&self.repro.target_code, self.repro.target_tick) {
            let _ = writeln!(out, "- **Target Finding:** `{code}` at tick `{tick}`");
        }
        let _ = writeln!(out);
        if !self.repro.spans.is_empty() {
            let preview = self.repro.spans.len().min(12);
            let _ = writeln!(
                out,
                "| Span Ticks | Move (dx, dz) | Jump | Interact | Sprint | Buttons |"
            );
            let _ = writeln!(out, "| --- | --- | --- | --- | --- | --- |");
            for s in &self.repro.spans[..preview] {
                let _ = writeln!(
                    out,
                    "| `{}..{}` | `({:.2}, {:.2})` | {} | {} | {} | `{:#06x}` |",
                    s.start_tick,
                    s.end_tick,
                    s.input.move_dir[0],
                    s.input.move_dir[1],
                    s.input.jump,
                    s.input.interact,
                    s.input.sprint,
                    s.input.buttons
                );
            }
            if self.repro.spans.len() > preview {
                let _ = writeln!(
                    out,
                    "\n_({} additional input span(s) omitted; see JSON report for full trace.)_",
                    self.repro.spans.len() - preview
                );
            }
        }

        if !self.crash_reports.is_empty() {
            let _ = writeln!(out);
            let _ = writeln!(out, "## Crash Captures (`aether-crash`)");
            let _ = writeln!(out);
            for cr in &self.crash_reports {
                let _ = writeln!(
                    out,
                    "- **Tick {}:** `{}` (frames: {}/{} symbolicated{})",
                    cr.tick,
                    cr.message,
                    cr.frames_symbolicated,
                    cr.frames_total,
                    cr.report_path
                        .as_deref()
                        .map_or_else(String::new, |p| format!(", file: `{p}`"))
                );
            }
        }

        out
    }
}

fn sanitize_display_f32(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Render a deterministic ASCII density heatmap (` .:-=+*#%@`) over visited coverage cells.
#[must_use]
pub fn render_ascii_heatmap(cov: &CoverageReport) -> String {
    if cov.cells.is_empty() {
        return String::new();
    }
    let min_x = cov.cells.iter().map(|c| c.x).min().unwrap_or(0);
    let max_x = cov.cells.iter().map(|c| c.x).max().unwrap_or(0);
    let min_z = cov.cells.iter().map(|c| c.z).min().unwrap_or(0);
    let max_z = cov.cells.iter().map(|c| c.z).max().unwrap_or(0);
    let max_visits = cov.cells.iter().map(|c| c.visits).max().unwrap_or(1).max(1);

    // Cap rendered box to 48x48 to prevent unbounded Markdown output on huge worlds.
    let width = ((max_x - min_x + 1) as usize).min(48);
    let height = ((max_z - min_z + 1) as usize).min(48);

    let lookup: BTreeMap<(i32, i32), u64> =
        cov.cells.iter().map(|c| ((c.x, c.z), c.visits)).collect();
    const RAMP: &[u8] = b".:-=+*#%@";

    let mut out = String::new();
    for dz in 0..height {
        let z = min_z + dz as i32;
        for dx in 0..width {
            let x = min_x + dx as i32;
            let ch = match lookup.get(&(x, z)) {
                None => ' ',
                Some(&v) => {
                    let frac = (v as f64) / (max_visits as f64);
                    let idx =
                        ((frac * ((RAMP.len() - 1) as f64)).round() as usize).min(RAMP.len() - 1);
                    RAMP[idx] as char
                }
            };
            out.push(ch);
        }
        out.push('\n');
    }
    out
}
