use crate::model::{rotation, step_index, vector};
use crate::{
    Error, Event, MediaClip, PropertyChannel, Sequence, Subsequence, Tick, TimeRange, Track,
};
use aether_diag::codes::{SQ_SEQUENCE, SQ_TIME};
use std::collections::BTreeMap;

/// Maximum number of sequence assets on one active branch, including the root.
pub const MAX_SEQUENCE_DEPTH: usize = 32;

/// Immutable validated asset library. A source asset can be instanced more than once.
#[derive(Clone, Debug)]
pub struct SequenceLibrary {
    sequences: BTreeMap<String, Sequence>,
}

impl SequenceLibrary {
    pub fn new(sequences: impl IntoIterator<Item = Sequence>) -> Result<Self, Error> {
        let mut library = Self {
            sequences: BTreeMap::new(),
        };
        for sequence in sequences {
            if sequence.id.trim().is_empty() || library.sequences.contains_key(&sequence.id) {
                return Err(
                    Error::new(&SQ_SEQUENCE, "Sequence id is blank or duplicated")
                        .in_sequence(&sequence.id),
                );
            }
            sequence.validate_tracks()?;
            library.sequences.insert(sequence.id.clone(), sequence);
        }
        for sequence in library.sequences.values() {
            for (track, sections) in subsequences(sequence) {
                for section in sections {
                    let source = library
                        .get(&section.sequence)
                        .map_err(|error| error.in_sequence(&sequence.id).at_track(track))?;
                    if i128::from(section.source_start)
                        + section.rate.scale_ceil(section.range.len())
                        > i128::from(source.duration)
                    {
                        return Err(Error::new(
                            &SQ_TIME,
                            format!("Section exceeds source sequence {}", source.id),
                        )
                        .in_sequence(&sequence.id)
                        .at_track(track));
                    }
                }
            }
        }

        let mut heights = BTreeMap::new();
        for sequence in library.sequences.values() {
            library.check_depth(sequence, 1, &mut heights)?;
        }
        Ok(library)
    }

    pub fn timeline(&self, id: &str) -> Result<Timeline<'_>, Error> {
        Ok(Timeline {
            library: self,
            root: self.get(id)?,
        })
    }

    fn get(&self, id: &str) -> Result<&Sequence, Error> {
        self.sequences.get(id).ok_or_else(|| {
            Error::new(&SQ_SEQUENCE, format!("Sequence {id} does not resolve")).in_sequence(id)
        })
    }

    fn check_depth<'a>(
        &'a self,
        sequence: &'a Sequence,
        depth: usize,
        heights: &mut BTreeMap<&'a str, Option<usize>>,
    ) -> Result<usize, Error> {
        let depth_error = || {
            Error::new(
                &SQ_SEQUENCE,
                format!("Subsequence nesting exceeds {MAX_SEQUENCE_DEPTH} assets"),
            )
            .in_sequence(&sequence.id)
        };
        if depth > MAX_SEQUENCE_DEPTH {
            return Err(depth_error());
        }
        if let Some(height) = heights.get(sequence.id.as_str()) {
            let height = height.ok_or_else(|| {
                Error::new(&SQ_SEQUENCE, "Subsequences form a cycle").in_sequence(&sequence.id)
            })?;
            return if depth - 1 + height > MAX_SEQUENCE_DEPTH {
                Err(depth_error())
            } else {
                Ok(height)
            };
        }
        heights.insert(&sequence.id, None);
        let mut height = 1;
        for (_, sections) in subsequences(sequence) {
            for section in sections {
                let child = &self.sequences[&section.sequence];
                height = height.max(1 + self.check_depth(child, depth + 1, heights)?);
            }
        }
        heights.insert(&sequence.id, Some(height));
        Ok(height)
    }
}

fn subsequences(sequence: &Sequence) -> impl Iterator<Item = (usize, &[Subsequence])> {
    sequence
        .tracks
        .iter()
        .enumerate()
        .filter_map(|(index, track)| match track {
            Track::Subsequence(sections) => Some((index, sections.as_slice())),
            _ => None,
        })
}

/// A selected root in a validated library.
#[derive(Clone, Copy, Debug)]
pub struct Timeline<'a> {
    library: &'a SequenceLibrary,
    root: &'a Sequence,
}

/// A step along an authored track path. `item` is a section or event-key index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrackItem {
    pub track: usize,
    pub item: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TransformSample {
    pub translation: Option<[f64; 3]>,
    pub rotation: Option<[f64; 4]>,
    pub scale: Option<[f64; 3]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PropertyValue<'a> {
    Scalar(f64),
    Vec3([f64; 3]),
    Bool(bool),
    Integer(i64),
    Text(&'a str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CameraSample<'a> {
    pub binding: &'a str,
    /// Root-relative instance path. Adjacent cuts on one camera remain distinct.
    pub path: Vec<TrackItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MediaSample<'a> {
    pub asset: &'a str,
    pub source_tick: Tick,
    /// Combined source ticks per root tick for playback between sequencer samples.
    pub rate: f64,
    pub path: Vec<TrackItem>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioSample<'a> {
    pub media: MediaSample<'a>,
    pub gain: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AnimationSample<'a> {
    pub binding: &'a str,
    pub media: MediaSample<'a>,
    pub weight: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeSample {
    pub color: [f64; 3],
    pub opacity: f64,
}

/// Full sequencer output at one instant. An absent channel leaves that channel unauthored.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame<'a> {
    pub tick: Tick,
    pub transforms: BTreeMap<&'a str, TransformSample>,
    pub properties: BTreeMap<(&'a str, &'a str), PropertyValue<'a>>,
    pub camera: Option<CameraSample<'a>>,
    pub audio: Vec<AudioSample<'a>>,
    pub animation: Vec<AnimationSample<'a>>,
    pub visibility: BTreeMap<&'a str, bool>,
    pub fade: Option<FadeSample>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EventOccurrence<'a> {
    pub tick: Tick,
    pub event: &'a Event,
    pub path: Vec<TrackItem>,
}

impl<'a> Timeline<'a> {
    pub fn sequence(self) -> &'a Sequence {
        self.root
    }

    /// Absolute evaluation, independent of playback, seek history and event delivery.
    pub fn evaluate(self, tick: Tick) -> Frame<'a> {
        let mut frame = Frame {
            tick,
            ..Frame::default()
        };
        if TimeRange::new(0, self.root.duration).contains(tick) {
            self.sample(self.root, tick, 1.0, &mut Vec::new(), &mut frame);
        }
        frame
    }

    /// Query one-shot events in a half-open root interval, clipped to the asset duration.
    pub fn events_in(self, range: TimeRange) -> Vec<EventOccurrence<'a>> {
        let mut events = Vec::new();
        self.collect_events(
            self.root,
            range.intersection(TimeRange::new(0, self.root.duration)),
            &mut Vec::new(),
            &mut events,
        );
        events.sort_by_key(|event| event.tick);
        events
    }

    fn sample(
        self,
        sequence: &'a Sequence,
        tick: Tick,
        rate: f64,
        path: &mut Vec<TrackItem>,
        frame: &mut Frame<'a>,
    ) {
        for (index, track) in sequence.tracks.iter().enumerate() {
            match track {
                Track::Transform(track) => {
                    let sample = frame.transforms.entry(&track.binding).or_default();
                    if let Some(curves) = &track.translation {
                        sample.translation = Some(vector(curves, tick));
                    }
                    if let Some(keys) = &track.rotation {
                        sample.rotation = Some(rotation(keys, tick));
                    }
                    if let Some(curves) = &track.scale {
                        sample.scale = Some(vector(curves, tick));
                    }
                }
                Track::Property(track) => {
                    frame
                        .properties
                        .insert((&track.binding, &track.path), track.channel.sample(tick));
                }
                Track::Event(_) => {}
                Track::CameraCut(sections) => {
                    if let Some((item, section)) = active(sections, tick, |cut| cut.range) {
                        frame.camera = Some(CameraSample {
                            binding: &section.binding,
                            path: item_path(path, index, item),
                        });
                    }
                }
                Track::Audio(sections) => {
                    if let Some((item, section)) =
                        active(sections, tick, |section| section.clip.range)
                    {
                        frame.audio.push(AudioSample {
                            media: section
                                .clip
                                .sample(tick, rate, item_path(path, index, item)),
                            gain: section.gain,
                        });
                    }
                }
                Track::Animation { binding, sections } => {
                    if let Some((item, section)) =
                        active(sections, tick, |section| section.clip.range)
                    {
                        frame.animation.push(AnimationSample {
                            binding,
                            media: section
                                .clip
                                .sample(tick, rate, item_path(path, index, item)),
                            weight: section.weight,
                        });
                    }
                }
                Track::Visibility { binding, keys } => {
                    frame
                        .visibility
                        .insert(binding, keys[step_index(keys, tick)].value);
                }
                Track::Fade(sections) => {
                    if let Some((_, section)) = active(sections, tick, |section| section.range) {
                        frame.fade = Some(FadeSample {
                            color: section.color,
                            opacity: section.opacity.sample(tick).clamp(0.0, 1.0),
                        });
                    }
                }
                Track::Subsequence(sections) => {
                    if let Some((item, section)) = active(sections, tick, |section| section.range) {
                        path.push(TrackItem { track: index, item });
                        let source = &self.library.sequences[&section.sequence];
                        self.sample(
                            source,
                            source_tick(tick, section.range, section.source_start, section.rate),
                            rate * section.rate.as_f64(),
                            path,
                            frame,
                        );
                        path.pop();
                    }
                }
            }
        }
    }

    fn collect_events(
        self,
        sequence: &'a Sequence,
        range: TimeRange,
        path: &mut Vec<TrackItem>,
        events: &mut Vec<EventOccurrence<'a>>,
    ) {
        if range.start >= range.end {
            return;
        }
        for (track, data) in sequence.tracks.iter().enumerate() {
            match data {
                Track::Event(keys) => {
                    let start = keys.partition_point(|key| key.tick < range.start);
                    let end = keys.partition_point(|key| key.tick < range.end);
                    for (offset, key) in keys[start..end].iter().enumerate() {
                        events.push(EventOccurrence {
                            tick: key.tick,
                            event: &key.value,
                            path: item_path(path, track, start + offset),
                        });
                    }
                }
                Track::Subsequence(sections) => {
                    let start =
                        sections.partition_point(|section| section.range.end <= range.start);
                    let end = sections.partition_point(|section| section.range.start < range.end);
                    for (offset, section) in sections[start..end].iter().enumerate() {
                        let overlap = range.intersection(section.range);
                        // Ceil gives the preimage of this parent interval under floor projection.
                        let child_bound = |tick| {
                            section.source_start
                                + section.rate.scale_ceil(tick - section.range.start) as Tick
                        };
                        let before = events.len();
                        path.push(TrackItem {
                            track,
                            item: start + offset,
                        });
                        self.collect_events(
                            &self.library.sequences[&section.sequence],
                            TimeRange::new(child_bound(overlap.start), child_bound(overlap.end)),
                            path,
                            events,
                        );
                        path.pop();
                        for event in &mut events[before..] {
                            let elapsed = section
                                .rate
                                .inverse()
                                .scale_floor(event.tick - section.source_start);
                            event.tick = section.range.start + elapsed as Tick;
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

fn active<T>(
    sections: &[T],
    tick: Tick,
    range_of: impl Fn(&T) -> TimeRange,
) -> Option<(usize, &T)> {
    let index = sections
        .partition_point(|section| range_of(section).start <= tick)
        .checked_sub(1)?;
    let section = &sections[index];
    range_of(section).contains(tick).then_some((index, section))
}

fn item_path(parent: &[TrackItem], track: usize, item: usize) -> Vec<TrackItem> {
    let mut path = Vec::with_capacity(parent.len() + 1);
    path.extend_from_slice(parent);
    path.push(TrackItem { track, item });
    path
}

fn source_tick(tick: Tick, range: TimeRange, start: Tick, rate: crate::Rate) -> Tick {
    start + rate.scale_floor(tick - range.start) as Tick
}

impl MediaClip {
    fn sample(&self, tick: Tick, rate: f64, path: Vec<TrackItem>) -> MediaSample<'_> {
        MediaSample {
            asset: &self.asset,
            source_tick: source_tick(tick, self.range, self.source_start, self.rate),
            rate: rate * self.rate.as_f64(),
            path,
        }
    }
}

impl PropertyChannel {
    fn sample(&self, tick: Tick) -> PropertyValue<'_> {
        match self {
            Self::Scalar(curve) => PropertyValue::Scalar(curve.sample(tick)),
            Self::Vec3(curves) => PropertyValue::Vec3(vector(curves, tick)),
            Self::Bool(keys) => PropertyValue::Bool(keys[step_index(keys, tick)].value),
            Self::Integer(keys) => PropertyValue::Integer(keys[step_index(keys, tick)].value),
            Self::Text(keys) => PropertyValue::Text(&keys[step_index(keys, tick)].value),
        }
    }
}
