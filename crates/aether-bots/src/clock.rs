//! Deterministic and monotonic tick time sources for frame-time spike detection.
//!
//! Unit tests and CI regression suites should inject [`SyntheticClock`] so spike
//! thresholds, rolling baselines, and percentile budgets are 100% deterministic
//! and free of wall-clock jitter.

use std::collections::BTreeMap;
use std::time::Instant;

/// Measures per-tick execution duration in milliseconds.
pub trait TickClock {
    /// Called immediately before executing simulation tick `tick`.
    fn begin_tick(&mut self, tick: u64);

    /// Called immediately after simulation tick `tick` finishes.
    /// Returns the measured tick duration in milliseconds.
    fn end_tick(&mut self, tick: u64) -> f64;
}

/// Deterministic synthetic clock returning exact programmed tick durations (ms).
///
/// Supports:
/// - A default baseline duration (e.g. `16.666` ms for 60 FPS),
/// - An optional repeating/indexed sequence of per-tick durations,
/// - Explicit per-tick overrides (for injecting synthetic hitches/spikes).
#[derive(Clone, Debug)]
pub struct SyntheticClock {
    default_ms: f64,
    sequence: Vec<f64>,
    overrides: BTreeMap<u64, f64>,
}

impl SyntheticClock {
    /// Create a synthetic clock with a constant baseline tick duration in milliseconds.
    #[must_use]
    pub fn constant(default_ms: f64) -> Self {
        Self {
            default_ms: default_ms.max(0.0),
            sequence: Vec::new(),
            overrides: BTreeMap::new(),
        }
    }

    /// Create a synthetic clock from an explicit sequence of per-tick durations (ms).
    /// Ticks beyond the sequence length fall back to `fallback_ms`.
    #[must_use]
    pub fn from_sequence(sequence: Vec<f64>, fallback_ms: f64) -> Self {
        Self {
            default_ms: fallback_ms.max(0.0),
            sequence,
            overrides: BTreeMap::new(),
        }
    }

    /// Inject a synthetic duration at a single `tick`.
    #[must_use]
    pub fn with_spike(mut self, tick: u64, duration_ms: f64) -> Self {
        self.overrides.insert(tick, duration_ms.max(0.0));
        self
    }

    /// Inject a contiguous spike window `[start_tick, end_tick]` (inclusive).
    #[must_use]
    pub fn with_spike_window(mut self, start_tick: u64, end_tick: u64, duration_ms: f64) -> Self {
        let clamped = duration_ms.max(0.0);
        for t in start_tick..=end_tick {
            self.overrides.insert(t, clamped);
        }
        self
    }

    /// Query the deterministic duration for `tick` in milliseconds.
    #[must_use]
    pub fn duration_at(&self, tick: u64) -> f64 {
        if let Some(&ms) = self.overrides.get(&tick) {
            return ms;
        }
        if let Some(&ms) = self.sequence.get(tick as usize) {
            return ms.max(0.0);
        }
        self.default_ms
    }
}

impl Default for SyntheticClock {
    fn default() -> Self {
        Self::constant(16.666_667)
    }
}

impl TickClock for SyntheticClock {
    fn begin_tick(&mut self, _tick: u64) {}

    fn end_tick(&mut self, tick: u64) -> f64 {
        self.duration_at(tick)
    }
}

/// Real wall-clock timer backed by `std::time::Instant` for live engine soak runs.
#[derive(Clone, Debug, Default)]
pub struct MonotonicClock {
    started: Option<Instant>,
}

impl MonotonicClock {
    /// Create a new monotonic wall-clock timer.
    #[must_use]
    pub fn new() -> Self {
        Self { started: None }
    }
}

impl TickClock for MonotonicClock {
    fn begin_tick(&mut self, _tick: u64) {
        self.started = Some(Instant::now());
    }

    fn end_tick(&mut self, _tick: u64) -> f64 {
        self.started
            .take()
            .map(|t0| t0.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0)
    }
}
