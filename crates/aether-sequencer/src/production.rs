use crate::time::ceil_div;
use crate::{Error, Rate, Sequence, SequenceLibrary, Tick, TimeRange, Timeline};
use aether_diag::codes::{SQ_RENDER, SQ_SEQUENCE, SQ_TAKE};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A recorded performance with its own sequence asset and capture-clock metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Take {
    pub slate: String,
    /// One-based revision within the slate.
    pub number: u32,
    /// Optional provenance for a take captured against another sequence.
    pub source_sequence: Option<String>,
    /// Capture-clock tick corresponding to tick zero in the recorded sequence.
    pub capture_start: Tick,
    pub sample_rate: Rate,
    pub sequence: Sequence,
}

impl Take {
    /// Validate metadata and track data. The library resolves any subsequence references.
    pub fn validate(&self) -> Result<(), Error> {
        if self.slate.trim().is_empty()
            || self.number == 0
            || self
                .source_sequence
                .as_ref()
                .is_some_and(|id| id.trim().is_empty())
            || !self.sample_rate.is_frame_rate()
            || self.capture_start < 0
            || self
                .capture_start
                .checked_add(self.sequence.duration)
                .is_none()
        {
            return Err(Error::new(
                &SQ_TAKE,
                "Invalid slate, take number, provenance, capture clock or rate",
            )
            .in_sequence(&self.sequence.id));
        }
        if self.sequence.id.trim().is_empty() {
            return Err(Error::new(
                &SQ_SEQUENCE,
                "The recorded sequence needs an id",
            ));
        }
        self.sequence.validate_tracks()
    }
}

/// Image-sequence output format for a movie render worker.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum RenderFormat {
    Png,
    OpenExr,
}

/// Serializable description of an offline frame render.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RenderMovieJob {
    pub sequence: String,
    /// Optional override for the source sequence's default playback range.
    pub range: Option<TimeRange>,
    pub frame_rate: Rate,
    /// Width and height in pixels.
    pub resolution: [u32; 2],
    pub output_dir: PathBuf,
    pub format: RenderFormat,
}

/// A validated render job bound to its source asset, with a lazy frame schedule.
#[derive(Clone, Copy, Debug)]
pub struct RenderPlan<'a> {
    job: &'a RenderMovieJob,
    timeline: Timeline<'a>,
    range: TimeRange,
    frame_count: u64,
}

impl RenderMovieJob {
    pub fn plan<'a>(&'a self, library: &'a SequenceLibrary) -> Result<RenderPlan<'a>, Error> {
        let invalid = |message| Error::new(&SQ_RENDER, message).in_sequence(&self.sequence);
        if !self.frame_rate.is_frame_rate() {
            return Err(invalid(
                "Output frame rate must be positive and at most one frame per tick",
            ));
        }
        if self.resolution.contains(&0)
            || self.output_dir.as_os_str().is_empty()
            || self
                .output_dir
                .to_str()
                .is_some_and(|path| path.trim().is_empty())
        {
            return Err(invalid("Output resolution and directory must be nonempty"));
        }
        let timeline = library.timeline(&self.sequence)?;
        let range = self.range.unwrap_or(timeline.sequence().playback_range);
        if !range.fits(timeline.sequence().duration) {
            return Err(invalid(
                "Render range must be nonempty and inside the sequence",
            ));
        }
        let frames = ceil_div(
            i128::from(range.len()) * i128::from(self.frame_rate.numerator),
            self.frame_rate.frame_ticks_numerator(),
        );
        Ok(RenderPlan {
            job: self,
            timeline,
            range,
            frame_count: frames as u64,
        })
    }
}

impl<'a> RenderPlan<'a> {
    pub fn job(self) -> &'a RenderMovieJob {
        self.job
    }

    pub fn timeline(self) -> Timeline<'a> {
        self.timeline
    }

    pub fn range(self) -> TimeRange {
        self.range
    }

    pub fn frame_count(self) -> u64 {
        self.frame_count
    }

    /// Sequence tick for a zero-based frame index. Fractional ticks round down.
    pub fn frame_tick(self, index: u64) -> Option<Tick> {
        (index < self.frame_count).then(|| self.tick_at(index))
    }

    /// Iterate (frame index, sequence tick) pairs without allocating a schedule.
    pub fn frames(self) -> impl DoubleEndedIterator<Item = (u64, Tick)> + use<'a> {
        (0..self.frame_count).map(move |index| (index, self.tick_at(index)))
    }

    /// Deterministic file path for a scheduled frame. Performs no I/O.
    pub fn frame_path(self, index: u64) -> Option<PathBuf> {
        if index >= self.frame_count {
            return None;
        }
        let extension = match self.job.format {
            RenderFormat::Png => "png",
            RenderFormat::OpenExr => "exr",
        };
        // Keep alphabetical order for jobs with more than six digits of frame numbers.
        let digits = ((self.frame_count - 1).checked_ilog10().unwrap_or(0) + 1).max(6) as usize;
        Some(
            self.job
                .output_dir
                .join(format!("frame_{index:0digits$}.{extension}")),
        )
    }

    fn tick_at(self, index: u64) -> Tick {
        let offset = i128::from(index) * self.job.frame_rate.frame_ticks_numerator()
            / i128::from(self.job.frame_rate.numerator);
        self.range.start + offset as Tick
    }
}
