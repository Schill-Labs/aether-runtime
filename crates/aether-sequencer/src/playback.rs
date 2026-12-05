use crate::{Error, EventOccurrence, Frame, Tick, TimeRange, Timeline};
use aether_diag::codes::SQ_TIME;

/// A forward, clamped playhead. Scrubbing samples state without crossing events.
#[derive(Clone, Debug)]
pub struct Playback<'a> {
    timeline: Timeline<'a>,
    range: TimeRange,
    tick: Tick,
    include_start: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlaybackStep<'a> {
    pub frame: Frame<'a>,
    pub events: Vec<EventOccurrence<'a>>,
}

impl<'a> Playback<'a> {
    pub fn new(timeline: Timeline<'a>) -> Self {
        let range = timeline.sequence().playback_range;
        Self {
            timeline,
            range,
            tick: range.start,
            include_start: true,
        }
    }

    pub fn with_range(timeline: Timeline<'a>, range: TimeRange) -> Result<Self, Error> {
        if !range.fits(timeline.sequence().duration) {
            return Err(Error::new(&SQ_TIME, "Playhead range must fit the sequence")
                .in_sequence(&timeline.sequence().id));
        }
        Ok(Self {
            range,
            tick: range.start,
            ..Self::new(timeline)
        })
    }

    pub fn range(&self) -> TimeRange {
        self.range
    }

    pub fn tick(&self) -> Tick {
        self.tick
    }

    pub fn is_finished(&self) -> bool {
        self.tick == self.range.end - 1 && !self.include_start
    }

    /// Rewind and re-arm the opening tick's events for the next advance.
    pub fn restart(&mut self) {
        self.tick = self.range.start;
        self.include_start = true;
    }

    /// Jump to a sample within the playback range, silently consuming the landing tick.
    pub fn scrub(&mut self, tick: Tick) -> Frame<'a> {
        self.tick = tick.clamp(self.range.start, self.range.end - 1);
        self.include_start = false;
        self.timeline.evaluate(self.tick)
    }

    /// Advance by caller-supplied ticks and deliver each crossed event once per pass.
    pub fn advance(&mut self, ticks: u64) -> PlaybackStep<'a> {
        let first = self.tick + Tick::from(!self.include_start);
        self.include_start = false;
        self.tick = self
            .tick
            .saturating_add_unsigned(ticks)
            .min(self.range.end - 1);
        PlaybackStep {
            frame: self.timeline.evaluate(self.tick),
            events: self
                .timeline
                .events_in(TimeRange::new(first, self.tick + 1)),
        }
    }
}
