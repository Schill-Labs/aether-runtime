//! Minimal reproduction trace encoding, hashing, and delta-debugging minimization.
//!
//! Every bot run records its deterministic seed and input stream, compressing identical
//! consecutive ticks into [`InputSpan`] runs (run-length encoding) so reports remain compact
//! while replaying bit-identically via [`crate::policy::ReplayPolicy`].

use crate::world::{BotInput, RecordedInput};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Run-length-encoded contiguous span of identical bot inputs over `[start_tick, end_tick)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InputSpan {
    /// First tick (inclusive) this input is applied.
    pub start_tick: u64,
    /// Last tick (exclusive) this input is applied.
    pub end_tick: u64,
    /// Input applied on every tick in `[start_tick, end_tick)`.
    pub input: BotInput,
}

impl InputSpan {
    /// Number of ticks covered by this span.
    #[must_use]
    pub fn tick_count(&self) -> u64 {
        self.end_tick.saturating_sub(self.start_tick)
    }
}

/// Self-contained deterministic reproduction trace for a playtest run or specific finding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReproTrace {
    /// Format version for forward-compatible replay tooling.
    pub format_version: u32,
    /// Scene/map identifier.
    pub scene: String,
    /// Original policy name that produced the trace.
    pub policy: String,
    /// Deterministic RNG seed used to initialize the world and bot.
    pub seed: u64,
    /// Fixed simulation timestep in seconds.
    pub dt: f32,
    /// Total ticks covered by this trace.
    pub total_ticks: u64,
    /// Optional target diagnostic code this trace reproduces (e.g. `"AE-BOT-0101"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_code: Option<String>,
    /// Optional tick index where the target finding triggered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_tick: Option<u64>,
    /// Whether delta-debugging minimization reduced this trace.
    pub minimized: bool,
    /// Run-length-encoded input sequence.
    pub spans: Vec<InputSpan>,
    /// Canonical SHA-256 hex digest over `(seed, dt, spans)` for tamper/determinism checks.
    pub trace_sha256: String,
}

impl ReproTrace {
    /// Build a canonical run-length-encoded trace from recorded per-tick inputs.
    #[must_use]
    pub fn from_inputs(
        scene: impl Into<String>,
        policy: impl Into<String>,
        seed: u64,
        dt: f32,
        inputs: &[RecordedInput],
        target_code: Option<String>,
        target_tick: Option<u64>,
    ) -> Self {
        let spans = compress_inputs(inputs);
        let total_ticks = spans.last().map_or(0, |s| s.end_tick);
        let trace_sha256 = compute_trace_sha256(seed, dt, &spans);
        Self {
            format_version: 1,
            scene: scene.into(),
            policy: policy.into(),
            seed,
            dt,
            total_ticks,
            target_code,
            target_tick,
            minimized: false,
            spans,
            trace_sha256,
        }
    }

    /// Build a trace directly from RLE spans and recompute its digest.
    #[must_use]
    pub fn from_spans(
        scene: impl Into<String>,
        policy: impl Into<String>,
        seed: u64,
        dt: f32,
        spans: Vec<InputSpan>,
    ) -> Self {
        let total_ticks = spans.last().map_or(0, |s| s.end_tick);
        let trace_sha256 = compute_trace_sha256(seed, dt, &spans);
        Self {
            format_version: 1,
            scene: scene.into(),
            policy: policy.into(),
            seed,
            dt,
            total_ticks,
            target_code: None,
            target_tick: None,
            minimized: false,
            spans,
            trace_sha256,
        }
    }

    /// Annotate this trace with the target diagnostic code and tick it reproduces.
    #[must_use]
    pub fn with_target(mut self, code: Option<String>, tick: Option<u64>) -> Self {
        self.target_code = code;
        self.target_tick = tick;
        self
    }

    /// Mark whether this trace was reduced via truncation or delta-debugging minimization.
    #[must_use]
    pub fn with_minimized(mut self, minimized: bool) -> Self {
        self.minimized = minimized;
        self
    }

    /// Expand the RLE spans back into tick-by-tick [`RecordedInput`] entries.
    #[must_use]
    pub fn expand(&self) -> Vec<RecordedInput> {
        let mut out = Vec::with_capacity(self.total_ticks as usize);
        for span in &self.spans {
            for tick in span.start_tick..span.end_tick {
                out.push(RecordedInput {
                    tick,
                    input: span.input.clone(),
                });
            }
        }
        out
    }

    /// Extract a minimal prefix slice up to `inclusive_tick` (clamping spans cleanly).
    #[must_use]
    pub fn truncate_through(&self, inclusive_tick: u64, target_code: Option<String>) -> Self {
        let end_limit = inclusive_tick.saturating_add(1);
        let mut spans = Vec::new();
        for span in &self.spans {
            if span.start_tick >= end_limit {
                break;
            }
            let clipped_end = span.end_tick.min(end_limit);
            if clipped_end > span.start_tick {
                spans.push(InputSpan {
                    start_tick: span.start_tick,
                    end_tick: clipped_end,
                    input: span.input.clone(),
                });
            }
        }
        Self::from_spans(
            self.scene.clone(),
            self.policy.clone(),
            self.seed,
            self.dt,
            spans,
        )
        .with_target(
            target_code.or_else(|| self.target_code.clone()),
            Some(inclusive_tick),
        )
        .with_minimized(true)
    }
}

/// Compress a tick-sorted slice of [`RecordedInput`] into contiguous RLE [`InputSpan`]s.
#[must_use]
pub fn compress_inputs(inputs: &[RecordedInput]) -> Vec<InputSpan> {
    let mut spans: Vec<InputSpan> = Vec::new();
    for rec in inputs {
        if let Some(last) = spans.last_mut() {
            if last.end_tick == rec.tick && last.input.canonical_eq(&rec.input) {
                last.end_tick = rec.tick + 1;
                continue;
            }
        }
        spans.push(InputSpan {
            start_tick: rec.tick,
            end_tick: rec.tick + 1,
            input: rec.input.clone(),
        });
    }
    spans
}

/// Minimize an input trace using deterministic `ddmin` (delta debugging) over [`InputSpan`] chunks.
///
/// The predicate `reproduces` receives a candidate slice of tick-rebased [`InputSpan`]s and returns
/// `true` iff replaying that candidate still reproduces the target defect.
#[must_use]
pub fn minimize_spans<F>(spans: &[InputSpan], mut reproduces: F) -> Vec<InputSpan>
where
    F: FnMut(&[InputSpan]) -> bool,
{
    if spans.len() <= 1 {
        return spans.to_vec();
    }

    let mut current = rebase_spans(spans);
    let mut granularity = 2usize;

    while current.len() >= 2 {
        let chunk_size = current.len().div_ceil(granularity);
        let mut reduced = false;

        let mut i = 0usize;
        while i < current.len() {
            let end = (i + chunk_size).min(current.len());
            let mut candidate = Vec::with_capacity(current.len() - (end - i));
            candidate.extend_from_slice(&current[..i]);
            candidate.extend_from_slice(&current[end..]);
            if !candidate.is_empty() {
                let rebased = rebase_spans(&candidate);
                if reproduces(&rebased) {
                    current = rebased;
                    granularity = (granularity - 1).max(2);
                    reduced = true;
                    break;
                }
            }
            i = end;
        }

        if !reduced {
            if granularity >= current.len() {
                break;
            }
            granularity = (granularity * 2).min(current.len());
        }
    }

    current
}

/// Re-index span `[start_tick, end_tick)` contiguously starting at tick `0` and merge adjacent
/// identical inputs.
#[must_use]
pub fn rebase_spans(spans: &[InputSpan]) -> Vec<InputSpan> {
    let mut out: Vec<InputSpan> = Vec::new();
    let mut cursor = 0u64;
    for span in spans {
        let len = span.tick_count();
        if len == 0 {
            continue;
        }
        if let Some(last) = out.last_mut() {
            if last.input.canonical_eq(&span.input) {
                last.end_tick += len;
                cursor += len;
                continue;
            }
        }
        out.push(InputSpan {
            start_tick: cursor,
            end_tick: cursor + len,
            input: span.input.clone(),
        });
        cursor += len;
    }
    out
}

/// Compute a canonical lowercase hex SHA-256 digest of `(seed, dt, spans)`.
#[must_use]
pub fn compute_trace_sha256(seed: u64, dt: f32, spans: &[InputSpan]) -> String {
    fn norm_f32(v: f32) -> u32 {
        if v == 0.0 {
            0.0f32.to_bits()
        } else {
            v.to_bits()
        }
    }

    let mut hasher = Sha256::new();
    hasher.update(b"aether.bots.repro.v1|");
    hasher.update(seed.to_le_bytes());
    hasher.update(norm_f32(dt).to_le_bytes());
    hasher.update((spans.len() as u64).to_le_bytes());
    for s in spans {
        hasher.update(s.start_tick.to_le_bytes());
        hasher.update(s.end_tick.to_le_bytes());
        hasher.update(norm_f32(s.input.move_dir[0]).to_le_bytes());
        hasher.update(norm_f32(s.input.move_dir[1]).to_le_bytes());
        hasher.update(norm_f32(s.input.yaw_rad).to_le_bytes());
        let flags = u8::from(s.input.jump)
            | (u8::from(s.input.interact) << 1)
            | (u8::from(s.input.crouch) << 2)
            | (u8::from(s.input.sprint) << 3);
        hasher.update([flags]);
        hasher.update(s.input.buttons.to_le_bytes());
        if let Some(action) = &s.input.custom_action {
            hasher.update((action.len() as u32).to_le_bytes());
            hasher.update(action.as_bytes());
        } else {
            hasher.update(0u32.to_le_bytes());
        }
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}
