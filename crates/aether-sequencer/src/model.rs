use crate::curve::fraction;
use crate::{Curve, Error, Rate, Tick, TimeRange};
use aether_diag::codes::{SQ_CURVE, SQ_TIME, SQ_TRACK};
use glam::DQuat;
use serde::{Deserialize, Serialize};

/// Editable sequence asset. Build a [`crate::SequenceLibrary`] to validate and evaluate it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Sequence {
    pub id: String,
    pub duration: Tick,
    pub playback_range: TimeRange,
    pub tracks: Vec<Track>,
}

/// Tracks evaluate in authoring order. A track can own a lane of timed sections or keyframes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Track {
    Transform(TransformTrack),
    Property(PropertyTrack),
    Event(Vec<Key<Event>>),
    CameraCut(Vec<CameraCut>),
    Audio(Vec<AudioSection>),
    Animation {
        binding: String,
        sections: Vec<AnimationSection>,
    },
    Visibility {
        binding: String,
        keys: Vec<Key<bool>>,
    },
    Fade(Vec<FadeSection>),
    Subsequence(Vec<Subsequence>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key<T> {
    pub tick: Tick,
    pub value: T,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransformTrack {
    pub binding: String,
    pub translation: Option<[Curve; 3]>,
    pub rotation: Option<Vec<Key<RotationKey>>>,
    pub scale: Option<[Curve; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RotationKey {
    /// Quaternion in XYZW order. Evaluated on the unit sphere.
    pub xyzw: [f64; 4],
    /// Hold this rotation until the next key. Otherwise use shortest-arc slerp.
    #[serde(default)]
    pub hold: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropertyTrack {
    pub binding: String,
    pub path: String,
    pub channel: PropertyChannel,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum PropertyChannel {
    Scalar(Curve),
    Vec3([Curve; 3]),
    Bool(Vec<Key<bool>>),
    Integer(Vec<Key<i64>>),
    Text(Vec<Key<String>>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub name: String,
    /// Named, opaque argument understood by the event receiver.
    pub argument: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraCut {
    pub range: TimeRange,
    pub binding: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaClip {
    pub range: TimeRange,
    pub asset: String,
    pub source_start: Tick,
    pub rate: Rate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioSection {
    pub clip: MediaClip,
    /// Linear amplitude multiplier.
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnimationSection {
    pub clip: MediaClip,
    /// Blend weight in [0, 1].
    pub weight: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FadeSection {
    pub range: TimeRange,
    /// Linear RGB in [0, 1].
    pub color: [f64; 3],
    /// Opacity keyed in sequence time.
    pub opacity: Curve,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Subsequence {
    pub range: TimeRange,
    pub sequence: String,
    pub source_start: Tick,
    /// Forward source ticks per parent tick.
    pub rate: Rate,
}

impl Sequence {
    pub(crate) fn validate_tracks(&self) -> Result<(), Error> {
        if !self.playback_range.fits(self.duration) {
            return Err(Error::new(
                &SQ_TIME,
                "Playback range must be nonempty and inside the sequence duration",
            )
            .in_sequence(&self.id));
        }
        for (index, track) in self.tracks.iter().enumerate() {
            track
                .validate(self.duration)
                .map_err(|error| error.in_sequence(&self.id).at_track(index))?;
        }
        Ok(())
    }
}

impl Track {
    fn validate(&self, duration: Tick) -> Result<(), Error> {
        match self {
            Self::Transform(track) => {
                name(&track.binding)?;
                if track.translation.is_none() && track.rotation.is_none() && track.scale.is_none()
                {
                    return Err(Error::new(&SQ_TRACK, "A transform track needs a channel"));
                }
                for channel in [&track.translation, &track.scale].into_iter().flatten() {
                    validate_vector(channel, duration)?;
                }
                if let Some(keys) = &track.rotation {
                    validate_step(keys, duration)?;
                    for key in keys {
                        if normalize(key.value.xyzw).is_none() {
                            return Err(Error::new(
                                &SQ_CURVE,
                                "Rotation must be finite and nonzero",
                            ));
                        }
                    }
                }
                Ok(())
            }
            Self::Property(track) => {
                name(&track.binding)?;
                name(&track.path)?;
                match &track.channel {
                    PropertyChannel::Scalar(curve) => {
                        validate_curve(curve, TimeRange::new(0, duration))
                    }
                    PropertyChannel::Vec3(curves) => validate_vector(curves, duration),
                    PropertyChannel::Bool(keys) => validate_step(keys, duration),
                    PropertyChannel::Integer(keys) => validate_step(keys, duration),
                    PropertyChannel::Text(keys) => validate_step(keys, duration),
                }
            }
            Self::Event(keys) => {
                validate_times(
                    keys.iter().map(|key| key.tick),
                    TimeRange::new(0, duration),
                    true,
                )?;
                for key in keys {
                    name(&key.value.name)?;
                }
                Ok(())
            }
            Self::CameraCut(sections) => {
                validate_sections(sections, duration, |section| section.range)?;
                for cut in sections {
                    name(&cut.binding)?;
                }
                Ok(())
            }
            Self::Audio(sections) => {
                validate_sections(sections, duration, |section| section.clip.range)?;
                for section in sections {
                    section.clip.validate()?;
                    if !section.gain.is_finite() || section.gain < 0.0 {
                        return Err(Error::new(
                            &SQ_TRACK,
                            "Audio gain must be finite and nonnegative",
                        ));
                    }
                }
                Ok(())
            }
            Self::Animation { binding, sections } => {
                name(binding)?;
                validate_sections(sections, duration, |section| section.clip.range)?;
                for section in sections {
                    section.clip.validate()?;
                    if !(0.0..=1.0).contains(&section.weight) {
                        return Err(Error::new(&SQ_TRACK, "Animation weight must be in [0, 1]"));
                    }
                }
                Ok(())
            }
            Self::Visibility { binding, keys } => {
                name(binding)?;
                validate_step(keys, duration)
            }
            Self::Fade(sections) => {
                validate_sections(sections, duration, |section| section.range)?;
                for section in sections {
                    validate_curve(&section.opacity, section.range)?;
                    if !section
                        .color
                        .iter()
                        .chain(section.opacity.keys().iter().map(|key| &key.value))
                        .all(|value| (0.0..=1.0).contains(value))
                    {
                        return Err(Error::new(
                            &SQ_TRACK,
                            "Fade color and opacity keys must be in [0, 1]",
                        ));
                    }
                }
                Ok(())
            }
            Self::Subsequence(sections) => {
                validate_sections(sections, duration, |section| section.range)?;
                for section in sections {
                    name(&section.sequence)?;
                    validate_source(section.source_start, section.rate, section.range)?;
                }
                Ok(())
            }
        }
    }
}

impl MediaClip {
    fn validate(&self) -> Result<(), Error> {
        name(&self.asset)?;
        validate_source(self.source_start, self.rate, self.range)
    }
}

fn validate_source(start: Tick, rate: Rate, range: TimeRange) -> Result<(), Error> {
    if start < 0 || !rate.is_positive() {
        return Err(Error::new(
            &SQ_TIME,
            "Section source offset and rate must be nonnegative and positive, respectively",
        ));
    }
    if i128::from(start) + rate.scale_ceil(range.len()) > i128::from(Tick::MAX) {
        return Err(Error::new(
            &SQ_TIME,
            "Section source range exceeds the tick domain",
        ));
    }
    Ok(())
}

fn name(value: &str) -> Result<(), Error> {
    if value.trim().is_empty() {
        return Err(Error::new(
            &SQ_TRACK,
            "A binding, asset id, event name or property path is blank",
        ));
    }
    Ok(())
}

fn validate_sections<T>(
    sections: &[T],
    duration: Tick,
    range_of: impl Fn(&T) -> TimeRange,
) -> Result<(), Error> {
    let mut previous_end = 0;
    for (index, section) in sections.iter().enumerate() {
        let range = range_of(section);
        if !range.fits(duration) || range.start < previous_end {
            return Err(Error::new(
                &SQ_TIME,
                format!(
                    "Section {index} is outside the sequence, empty, out of order, or overlapping"
                ),
            ));
        }
        previous_end = range.end;
    }
    Ok(())
}

fn validate_vector(curves: &[Curve; 3], duration: Tick) -> Result<(), Error> {
    for curve in curves {
        validate_curve(curve, TimeRange::new(0, duration))?;
    }
    Ok(())
}

fn validate_curve(curve: &Curve, range: TimeRange) -> Result<(), Error> {
    let keys = curve.keys();
    if keys[0].tick < range.start || keys[keys.len() - 1].tick > range.end {
        return Err(Error::new(
            &SQ_CURVE,
            "Curve keys must lie within the channel's time bounds",
        ));
    }
    Ok(())
}

fn validate_step<T>(keys: &[Key<T>], duration: Tick) -> Result<(), Error> {
    if keys.is_empty() {
        return Err(Error::new(
            &SQ_CURVE,
            "A keyed channel needs at least one key",
        ));
    }
    validate_times(
        keys.iter().map(|key| key.tick),
        TimeRange::new(0, duration),
        false,
    )
}

fn validate_times(
    ticks: impl Iterator<Item = Tick>,
    range: TimeRange,
    simultaneous: bool,
) -> Result<(), Error> {
    let mut previous = None;
    for (index, tick) in ticks.enumerate() {
        if !range.contains(tick)
            || previous.is_some_and(|before| tick < before || (tick == before && !simultaneous))
        {
            return Err(Error::new(
                &SQ_CURVE,
                format!("Key {index} is outside the range or out of order"),
            ));
        }
        previous = Some(tick);
    }
    Ok(())
}

pub(crate) fn step_index<T>(keys: &[Key<T>], tick: Tick) -> usize {
    keys.partition_point(|key| key.tick <= tick)
        .saturating_sub(1)
}

pub(crate) fn vector(curves: &[Curve; 3], tick: Tick) -> [f64; 3] {
    std::array::from_fn(|axis| curves[axis].sample(tick))
}

fn normalize(xyzw: [f64; 4]) -> Option<DQuat> {
    let largest = xyzw.iter().copied().map(f64::abs).fold(0.0, f64::max);
    if largest == 0.0 || !xyzw.iter().all(|axis| axis.is_finite()) {
        return None;
    }
    Some(DQuat::from_array(xyzw.map(|axis| axis / largest)).normalize())
}

pub(crate) fn rotation(keys: &[Key<RotationKey>], tick: Tick) -> [f64; 4] {
    let index = step_index(keys, tick);
    let left = &keys[index];
    let a = normalize(left.value.xyzw).expect("validated quaternion");
    if let Some(right) = keys
        .get(index + 1)
        .filter(|_| tick > left.tick && !left.value.hold)
    {
        let b = normalize(right.value.xyzw).expect("validated quaternion");
        return a
            .slerp(b, fraction(left.tick, right.tick, tick))
            .normalize()
            .to_array();
    }
    a.to_array()
}
