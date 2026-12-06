use serde::{Deserialize, Serialize};

/// Absolute sequence time or source-media time, in sequencer ticks.
pub type Tick = i64;

/// Supports exact frames at 24, 25, 30, 48, 50, 60, 120, 240 and
/// 24000/1001, 30000/1001, 60000/1001 fps, and exact 48 kHz audio samples.
pub const TICKS_PER_SECOND: Tick = 240_000;

/// Half-open range `[start, end)`. Authored ranges are checked on load.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TimeRange {
    pub start: Tick,
    pub end: Tick,
}

impl TimeRange {
    pub const fn new(start: Tick, end: Tick) -> Self {
        Self { start, end }
    }

    pub fn contains(self, tick: Tick) -> bool {
        self.start <= tick && tick < self.end
    }

    pub(crate) fn fits(self, end: Tick) -> bool {
        0 <= self.start && self.start < self.end && self.end <= end
    }

    pub(crate) fn len(self) -> Tick {
        self.end - self.start
    }

    pub(crate) fn intersection(self, other: Self) -> Self {
        Self::new(self.start.max(other.start), self.end.min(other.end))
    }
}

/// Positive rational playback multiplier or output frames per second.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Rate {
    pub numerator: u32,
    pub denominator: u32,
}

impl Rate {
    pub const ONE: Self = Self::new(1, 1);

    pub const fn new(numerator: u32, denominator: u32) -> Self {
        Self {
            numerator,
            denominator,
        }
    }

    pub(crate) fn is_positive(self) -> bool {
        self.numerator != 0 && self.denominator != 0
    }

    pub(crate) fn is_frame_rate(self) -> bool {
        self.is_positive() && i128::from(self.numerator) <= self.frame_ticks_numerator()
    }

    pub(crate) fn frame_ticks_numerator(self) -> i128 {
        i128::from(TICKS_PER_SECOND) * i128::from(self.denominator)
    }

    pub(crate) fn as_f64(self) -> f64 {
        f64::from(self.numerator) / f64::from(self.denominator)
    }

    pub(crate) fn scale_floor(self, offset: Tick) -> i128 {
        (i128::from(offset) * i128::from(self.numerator)) / i128::from(self.denominator)
    }

    pub(crate) fn scale_ceil(self, offset: Tick) -> i128 {
        ceil_div(
            i128::from(offset) * i128::from(self.numerator),
            i128::from(self.denominator),
        )
    }

    pub(crate) fn inverse(self) -> Self {
        Self::new(self.denominator, self.numerator)
    }
}

pub(crate) fn ceil_div(nonnegative: i128, positive: i128) -> i128 {
    (nonnegative + positive - 1) / positive
}
