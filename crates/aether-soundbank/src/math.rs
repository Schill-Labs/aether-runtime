//! Deterministic math utilities, decibel conversions, curves, fade shapes, and seeded RNG.

use serde::{Deserialize, Serialize};
use std::f32::consts::FRAC_PI_2;

/// Silence floor in dB (aligned with `aether_core::game_audio::SILENCE_FLOOR_DB`).
pub const SILENCE_FLOOR_DB: f32 = -96.0;

/// Convert gain in decibels to linear amplitude.
/// Values at or below [`SILENCE_FLOOR_DB`] (or non-finite) return `0.0`.
#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() || db <= SILENCE_FLOOR_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

/// Convert linear amplitude to decibels, clamping at [`SILENCE_FLOOR_DB`].
#[inline]
pub fn linear_to_db(linear: f32) -> f32 {
    if !linear.is_finite() || linear <= 1.584_893_2e-5 {
        SILENCE_FLOOR_DB
    } else {
        (20.0 * linear.log10()).max(SILENCE_FLOOR_DB)
    }
}

/// Convert a musical pitch offset in semitones to a playback rate ratio (`2^(st / 12)`).
#[inline]
pub fn semitones_to_ratio(semitones: f32) -> f32 {
    if !semitones.is_finite() {
        1.0
    } else {
        2.0f32.powf(semitones / 12.0)
    }
}

/// Convert a playback rate ratio to musical semitones (`12 * log2(ratio)`).
#[inline]
pub fn ratio_to_semitones(ratio: f32) -> f32 {
    if !ratio.is_finite() || ratio <= 0.0 {
        0.0
    } else {
        12.0 * ratio.log2()
    }
}

/// Closed `[min, max]` floating-point randomization range.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RangeF32 {
    /// Minimum offset (inclusive).
    pub min: f32,
    /// Maximum offset (inclusive).
    pub max: f32,
}

impl RangeF32 {
    /// Zero-width range `[0.0, 0.0]`.
    pub const fn zero() -> Self {
        Self { min: 0.0, max: 0.0 }
    }

    /// Symmetric range `[-half, +half]`.
    pub fn symmetric(half: f32) -> Self {
        let h = half.abs();
        Self { min: -h, max: h }
    }

    /// Explicit `[min, max]` range.
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// True if both bounds are finite and `min <= max`.
    pub fn is_valid(&self) -> bool {
        self.min.is_finite() && self.max.is_finite() && self.min <= self.max
    }

    /// Sample deterministically in `[min, max]`.
    pub fn sample(&self, rng: &mut SeededRng) -> f32 {
        if !self.is_valid() || (self.max - self.min).abs() <= f32::EPSILON {
            self.min
        } else {
            self.min + rng.next_f32() * (self.max - self.min)
        }
    }
}

/// Deterministic, cross-platform SplitMix64 PRNG for container resolution and randomization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    /// Create a new generator from a 64-bit seed.
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Inspect current internal state for snapshotting or replay.
    pub const fn state(&self) -> u64 {
        self.state
    }

    /// Advance the generator and return the next 64-bit value.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform `f32` in `[0.0, 1.0)`.
    pub fn next_f32(&mut self) -> f32 {
        // Use top 24 bits to match IEEE-754 f32 mantissa precision cleanly.
        ((self.next_u64() >> 40) as f32) / ((1u32 << 24) as f32)
    }

    /// Uniform `f64` in `[0.0, 1.0)`.
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1u64 << 53) as f64)
    }

    /// Pick an index proportional to non-negative `weights`. Returns `None` if total weight <= 0.
    pub fn weighted_index(&mut self, weights: &[f32]) -> Option<usize> {
        let total: f64 = weights
            .iter()
            .filter(|w| w.is_finite() && **w > 0.0)
            .map(|&w| f64::from(w))
            .sum();
        if total <= 0.0 {
            return None;
        }
        let target = self.next_f64() * total;
        let mut acc = 0.0f64;
        let mut last_positive = None;
        for (idx, &w) in weights.iter().enumerate() {
            if !w.is_finite() || w <= 0.0 {
                continue;
            }
            last_positive = Some(idx);
            acc += f64::from(w);
            if target < acc {
                return Some(idx);
            }
        }
        last_positive
    }
}

/// Fade curve shape used for music transitions, stinger ducking, and mix snapshots.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeShape {
    /// Constant-slope amplitude ramp.
    Linear,
    /// Constant-power sinusoidal crossfade (`sin`/`cos`, preserves perceived loudness).
    #[default]
    EqualPower,
    /// Fast initial rise / slow settle (`ln`-like concave curve).
    Logarithmic,
    /// Slow initial rise / fast finish (convex curve).
    Exponential,
    /// Smooth cubic Hermite S-curve (`3t^2 - 2t^3`).
    SCurve,
}

impl FadeShape {
    /// Evaluate a fade-in multiplier in `[0.0, 1.0]` for normalized progress `t` in `[0.0, 1.0]`.
    pub fn eval_in(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => t,
            Self::EqualPower => (t * FRAC_PI_2).sin(),
            Self::Logarithmic => {
                // Concave curve: ln(1 + 9t) / ln(10)
                (1.0 + 9.0 * t).log10()
            }
            Self::Exponential => t * t * t,
            Self::SCurve => t * t * (3.0 - 2.0 * t),
        }
    }

    /// Evaluate a fade-out multiplier in `[0.0, 1.0]` for normalized progress `t` in `[0.0, 1.0]`.
    ///
    /// For [`FadeShape::EqualPower`], `eval_in(t)^2 + eval_out(t)^2 == 1.0` for all `t`.
    pub fn eval_out(self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Linear => 1.0 - t,
            Self::EqualPower => (t * FRAC_PI_2).cos(),
            Self::Logarithmic => 1.0 - (1.0 + 9.0 * t).log10(),
            Self::Exponential => {
                let u = 1.0 - t;
                u * u * u
            }
            Self::SCurve => {
                let u = 1.0 - t;
                u * u * (3.0 - 2.0 * u)
            }
        }
    }

    /// Interpolate between `from` and `to` using [`Self::eval_in`].
    pub fn interpolate(self, from: f32, to: f32, t: f32) -> f32 {
        let w = self.eval_in(t);
        from + (to - from) * w
    }
}

/// One control point on a 1D response curve (RTPC mapping, attenuation, or stem layering).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurvePoint {
    /// Input domain coordinate (e.g. RTPC value or normalized distance).
    pub x: f32,
    /// Output range coordinate (e.g. linear gain or dB).
    pub y: f32,
}

impl CurvePoint {
    /// Construct a curve point.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Segment interpolation mode between adjacent [`CurvePoint`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterpolation {
    /// Piecewise linear interpolation.
    #[default]
    Linear,
    /// Cubic Hermite smoothstep between adjacent points.
    SmoothStep,
}

/// Piecewise 1D curve evaluated deterministically with endpoint clamping.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    /// Monotonically non-decreasing control points.
    pub points: Vec<CurvePoint>,
    /// Interpolation mode between control points.
    #[serde(default)]
    pub interpolation: CurveInterpolation,
}

impl Curve {
    /// Construct a piecewise-linear curve from `(x, y)` pairs.
    pub fn linear(points: impl IntoIterator<Item = (f32, f32)>) -> Self {
        Self {
            points: points
                .into_iter()
                .map(|(x, y)| CurvePoint { x, y })
                .collect(),
            interpolation: CurveInterpolation::Linear,
        }
    }

    /// Construct a smoothstep curve from `(x, y)` pairs.
    pub fn smooth(points: impl IntoIterator<Item = (f32, f32)>) -> Self {
        Self {
            points: points
                .into_iter()
                .map(|(x, y)| CurvePoint { x, y })
                .collect(),
            interpolation: CurveInterpolation::SmoothStep,
        }
    }

    /// True when non-empty, all coordinates are finite, and `x` is monotonically non-decreasing.
    pub fn is_valid(&self) -> bool {
        if self.points.is_empty() {
            return false;
        }
        let mut prev_x = f32::NEG_INFINITY;
        for pt in &self.points {
            if !pt.x.is_finite() || !pt.y.is_finite() || pt.x < prev_x {
                return false;
            }
            prev_x = pt.x;
        }
        true
    }

    /// Evaluate the curve at `x`, clamping outside `[first.x, last.x]`.
    pub fn eval(&self, x: f32) -> f32 {
        if self.points.is_empty() {
            return 0.0;
        }
        if !x.is_finite() || x <= self.points[0].x {
            return self.points[0].y;
        }
        let last = self.points[self.points.len() - 1];
        if x >= last.x {
            return last.y;
        }
        for pair in self.points.windows(2) {
            let a = pair[0];
            let b = pair[1];
            if x <= b.x {
                let span = b.x - a.x;
                if span <= f32::EPSILON {
                    return b.y;
                }
                let raw_t = ((x - a.x) / span).clamp(0.0, 1.0);
                let t = match self.interpolation {
                    CurveInterpolation::Linear => raw_t,
                    CurveInterpolation::SmoothStep => raw_t * raw_t * (3.0 - 2.0 * raw_t),
                };
                return a.y + (b.y - a.y) * t;
            }
        }
        last.y
    }
}
