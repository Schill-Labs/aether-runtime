# Aether Sequencer

`aether-sequencer` is the headless timeline for sampling cinematic state, querying
events, and describing takes and offline renders. The engine supplies scene and media
bindings. The crate has no renderer, device, clock, or world dependency.

## Author and evaluate

```rust
use aether_sequencer::{
    CameraCut, Playback, Sequence, SequenceLibrary, TimeRange, Track, TICKS_PER_SECOND,
};

fn main() -> Result<(), aether_sequencer::Error> {
    let duration = TICKS_PER_SECOND * 2;
    let asset = Sequence {
        id: "opening".into(),
        duration,
        playback_range: TimeRange::new(0, duration),
        tracks: vec![Track::CameraCut(vec![CameraCut {
            range: TimeRange::new(0, duration),
            binding: "camera.wide".into(),
        }])],
    };
    let library = SequenceLibrary::new([asset])?;
    let timeline = library.timeline("opening")?;
    let mut preview = Playback::new(timeline);
    let frame = preview.scrub(TICKS_PER_SECOND);
    assert_eq!(frame.camera.unwrap().binding, "camera.wide");
    Ok(())
}
```

`Sequence`, `Take`, and `RenderMovieJob` support Serde. Load editable sequence data
into `SequenceLibrary::new` before use. It checks authored timing, track data, unique
IDs, source bounds, graph cycles, and the maximum nesting depth of 32 assets.
Validation errors carry registered `AE-SQ-0001`–`AE-SQ-0006` diagnostics and include
the sequence ID and track index when applicable. [Diagnostic catalog](../diag/codes.json)

## Time and playback

- The timebase is 240,000 integer ticks per second. It represents 48 kHz samples
  and the common 24, 25, 30, 50, 60 and 120 fps rates exactly, as well as
  24000/1001, 30000/1001 and 60000/1001 fps.
- Sections, the asset domain, and the playback range are half-open. A cut starting
  at tick 12 takes effect at tick 12. A cut ending at 12 is inactive at that tick.
  Sections within one lane must be sorted and disjoint. Scalar curves may have a
  key at the end boundary to define the approach to it.
- `Timeline::evaluate(tick)` samples the full authored domain independently of the
  playhead. It returns an empty frame outside that domain. Sample calls perform no
  event dispatch. `Playback` defaults to the authored range and supports an
  explicit override. It advances forward and clamps at the last playable tick.
  `restart` re-arms the first tick. `scrub` changes state without delivering
  events and consumes the landing tick for the next advance.
- `Timeline::events_in([start, end))` returns occurrences ordered by root tick,
  then depth-first track and section order and local key order. Playback delivers
  events in `(previous, current]` after the initial advance, which also includes
  the opening tick. Events can be inspected before a caller decides to dispatch them.
- Timing, section membership, event projection and ordering use integer arithmetic.
  Curve values and quaternion interpolation use floating point. The same authored
  inputs and timestamps produce the same output on a given build. Bitwise
  floating-point agreement across target architectures and toolchains is unverified.

## Tracks and composition

| Track | Sample or event |
| --- | --- |
| Transform | Sparse translation, quaternion rotation and scale for a binding. Translation and scale each use three scalar curves. |
| Property | Scalar or three-component curve, or stepped boolean, signed integer or text for a binding and path. |
| Event | Named occurrence with an optional string argument. Simultaneous keys are allowed and retain author order. |
| Camera cut | Active camera binding and instance path. Adjacent cuts using the same camera have distinct paths. |
| Audio | Asset, source tick, combined speed, instance path and linear gain for each active section. |
| Animation | Binding, clip asset, source tick, combined speed, instance path and blend weight for each active section. |
| Visibility | Stepped boolean for a binding. |
| Fade | Active fade color in linear RGB and sampled opacity clamped to `[0, 1]`. |
| Subsequence | An instance of a library asset, with a source offset and positive rational rate. It evaluates in place in the parent track order. |

Keyed state channels hold endpoint values. Constant segments hold the left key until
the next key. Linear segments interpolate by time. Cubic segments use Hermite
derivatives in value units per second, represented with one-third-span Bézier
handles. Weighted Bézier uses independently authored incoming and outgoing time
weights. Their sum must be at most one for a segment. Sampling inverts the
monotone horizontal curve before evaluating its vertical value. Quaternion
channels support holds and normalized shortest-arc slerp.

When tracks write the same state, the last active authored track wins per
transform channel, per property, per visibility binding, and for camera and
fade. Audio and animation lanes return all active layers in authored order for
the host to mix or blend. Camera cuts and fades can leave gaps. Hosts use the
complete sampled state to reconcile lanes and restore scene defaults as tracks
leave scope. Instance paths are relative to the selected root and use track and
item indices from the validated asset revision.

A subsequence samples its child at
`source_start + floor((parent_tick - section_start) * rate)`. Each nested
edge uses its local parent time, and the child's full authored domain supplies
the source. Child events project into the containing parent tick with
`section_start + floor((child_tick - source_start) / rate)` after trimming to
the section's source window. This catches events between pose samples during
fast playback and reports slow-playback events once. Multiple instances of the
same asset report distinct paths.

## Takes and offline renders

A `Take` stores the slate, one-based take number, optional source sequence ID,
capture-clock origin, nominal sample rate, and a standalone sequence containing
the recorded tracks. Validate metadata and track data with `Take::validate`,
then add its sequence to a library for reference resolution and playback.
Capture devices, timecode synchronization, and take storage are host concerns.

A `RenderMovieJob` supplies a sequence ID, optional range override, rational
frame rate, resolution, destination directory, and PNG or OpenEXR output format.
`plan` validates the settings and exposes lazy frame iteration and direct frame
lookup. Frames start at the selected range's first tick, and frame `n` samples
`start + floor(n * 240000 * denominator / numerator)`. The end boundary is
excluded. Use `frame_path` for deterministic zero-padded names inside a job's
output directory. The worker owns scene evaluation beyond the sequencer frame,
render history, output permissions, encoding, and writing. The plan describes
one timeline sample per output frame.

## Production references

- **Unreal Engine** moved Sequencer to integer ticks for frame-accurate edits and
  cut boundaries, and treats shots as reusable sequence assets with offsets and
  time scales. Aether uses those timing and composition practices, independent
  incoming and outgoing weighted handles, slate and take metadata, and render
  range and output settings. [Time Refactor](https://dev.epicgames.com/documentation/unreal-engine/sequencer-time-refactor-technical-notes?application_version=4.27) · [Shots and Takes](https://dev.epicgames.com/documentation/en-us/unreal-engine/sequences-shots-and-takes-in-unreal-engine) · [Curve Editor](https://dev.epicgames.com/documentation/en-us/unreal-engine/curve-editor?application_version=4.27) · [Take Recorder](https://dev.epicgames.com/documentation/unreal-engine/take-recorder-in-unreal-engine) · [Movie Render Queue](https://dev.epicgames.com/documentation/en-us/unreal-engine/cinematic-rendering-image-quality-settings-in-unreal-engine)
- **Unity** exposes immediate evaluation on a bound playable at the current time,
  and Control clips can slip nested timelines. Aether exposes direct sampling of a
  bound timeline and offsets on subsequence instances. [PlayableDirector](https://docs.unity3d.com/6000.0/Documentation/ScriptReference/Playables.PlayableDirector.html) · [Control clip properties](https://docs.unity3d.com/Packages/com.unity.timeline@1.8/manual/insp-clip-control.html)
- **Frostbite** scaled a shared cinematic toolset across *Dragon Age*, *FIFA*, and
  *Battlefield*. Aether adopts the shared-runtime approach through one evaluator
  for preview, gameplay playback and offline frame planning. [Ludovic Chabant, GDC 2019](https://gdcvault.com/play/1025811/Tools-Tutorial-Day-9-Things)
- **Decima** computes *Horizon Forbidden West*'s intro in-engine per frame and
  exposes scrubbing for inspecting in-game state in its tools. Aether uses the same
  sample API for live cinematics and editor scrubbing. [Guerrilla on the intro](https://www.guerrilla-games.com/read/guerrilla-spotlight-Jayce-Rettob) · [Bryan Keiren, GDC 2025](https://www.guerrilla-games.com/read/Nodes-and-Native)
- **id Tech 4** stores explicit camera cut indices alongside camera samples in
  *Doom 3*. Aether adopts explicit cut boundaries and keeps cut selection separate
  from transform interpolation. [id Software's camera source](https://github.com/id-Software/DOOM-3/blob/master/neo/game/Camera.cpp#L2198-L2224)
- **Godot** distinguishes seeking from advancing through events and provides
  dedicated audio and Bézier tracks. Aether adopts silent seek and explicit event
  traversal, with sampled media sections. [AnimationPlayer](https://docs.godotengine.org/en/4.5/classes/class_animationplayer.html#class-animationplayer-method-seek) · [Animation track types](https://docs.godotengine.org/en/4.5/tutorials/animation/animation_track_types.html)
- **Published methods** inform the interpolators. Shoemake's unit-quaternion
  spherical interpolation supplies rotation sampling. De Casteljau's convex
  interpolation supplies cubic value evaluation. [Shoemake, SIGGRAPH 1985](https://www.cs.cmu.edu/~kiranb/animation/p245-shoemake.pdf) · [Fuda, Ramanantoanina and Hormann, 2024](https://drna.padovauniversitypress.it/2024/3/9)

## Engine integration

The existing consumers of `aether_core::sequencer`, `aether_core::cinematics`
and the Studio movie queue continue to use their existing public interfaces.
The lead integration can consume `Frame` and `EventOccurrence` from the
new crate to bind entities and cameras, drive animation and audio, apply fades,
and reset temporal history when the camera instance path changes. Studio can
bind its scrubber and take import, and the render worker can consume
`RenderPlan` for its frame schedule. Host dispatch, schemas and tool-inventory
updates belong with that integration.
