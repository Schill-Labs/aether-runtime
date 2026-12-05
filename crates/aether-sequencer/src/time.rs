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
}
