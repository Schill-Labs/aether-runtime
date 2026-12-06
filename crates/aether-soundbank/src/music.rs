//! Adaptive music state machine, horizontal re-sequencing, vertical stem layering,
//! quantized transitions and stingers, RTPC curves, and deterministic timeline scheduling.

use crate::math::{db_to_linear, Curve, FadeShape, SeededRng};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Schema identifier written to serialized [`AdaptiveMusicSystem`] documents.
pub const ADAPTIVE_MUSIC_SCHEMA: &str = "aether.music.v1";

/// Current numeric schema version for adaptive music documents.
pub const ADAPTIVE_MUSIC_SCHEMA_VERSION: u32 = 1;

const TIME_EPS: f64 = 1e-9;

fn default_music_schema() -> String {
    ADAPTIVE_MUSIC_SCHEMA.to_string()
}

fn default_music_schema_version() -> u32 {
    ADAPTIVE_MUSIC_SCHEMA_VERSION
}

fn default_beats_per_bar() -> u8 {
    4
}

fn default_beat_unit() -> u8 {
    4
}

fn default_true() -> bool {
    true
}

/// Musical time signature (e.g. `4/4`, `3/4`, `6/8`, `7/8`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimeSignature {
    /// Numerator: beats per bar (must be `>= 1`).
    #[serde(default = "default_beats_per_bar")]
    pub beats_per_bar: u8,
    /// Denominator: note value representing one beat (`1, 2, 4, 8, 16`).
    #[serde(default = "default_beat_unit")]
    pub beat_unit: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self {
            beats_per_bar: 4,
            beat_unit: 4,
        }
    }
}

/// Real-Time Parameter Control (RTPC) declaration with bounds and optional slew limiting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RtpcParameter {
    /// Unique parameter identifier (e.g. `"combat_intensity"`, `"tension"`, `"stealth_proximity"`).
    pub id: String,
    /// Minimum allowed value.
    pub min: f32,
    /// Maximum allowed value.
    pub max: f32,
    /// Initial default value.
    pub default: f32,
    /// Optional maximum change rate in parameter units per second (`None` = instantaneous).
    #[serde(default)]
    pub slew_rate_per_s: Option<f32>,
}

/// Units returned by a [`StemRtpcCurve`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveUnits {
    /// Curve `y` values are linear gain multipliers in `[0.0, ..]`.
    #[default]
    LinearGain,
    /// Curve `y` values are gain offsets in dB (converted via `db_to_linear`).
    Decibels,
}

/// Parameter-driven gain modulation curve attached to a [`MusicStem`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StemRtpcCurve {
    /// RTPC parameter id driving this curve.
    pub parameter: String,
    /// Response curve mapping RTPC value to linear gain or dB.
    pub curve: Curve,
    /// Units of the curve's output `y` values.
    #[serde(default)]
    pub units: CurveUnits,
}

impl StemRtpcCurve {
    /// Evaluate linear gain multiplier for `param_value`.
    pub fn eval_linear(&self, param_value: f32) -> f32 {
        let y = self.curve.eval(param_value);
        match self.units {
            CurveUnits::LinearGain => y.max(0.0),
            CurveUnits::Decibels => db_to_linear(y),
        }
    }
}

/// One synchronized vertical stem layer inside a [`MusicSegment`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicStem {
    /// Unique stem id within the segment (e.g. `"base_pad"`, `"percussion"`, `"brass_lead"`).
    pub id: String,
    /// Referenced sound id (or asset path when used standalone).
    pub sound_id: String,
    /// Static trim gain in dB (`0.0` = unity).
    #[serde(default)]
    pub base_gain_db: f32,
    /// RTPC curves multiplicatively shaping this stem's vertical layer gain.
    #[serde(default)]
    pub rtpc_curves: Vec<StemRtpcCurve>,
}

impl MusicStem {
    /// Compute this stem's linear gain given current RTPC values.
    pub fn eval_gain(
        &self,
        rtpcs: &BTreeMap<String, f32>,
        defaults: &BTreeMap<String, f32>,
    ) -> f32 {
        let mut gain = db_to_linear(self.base_gain_db);
        for mapping in &self.rtpc_curves {
            let val = rtpcs
                .get(&mapping.parameter)
                .copied()
                .or_else(|| defaults.get(&mapping.parameter).copied())
                .unwrap_or(0.0);
            gain *= mapping.eval_linear(val);
        }
        gain.max(0.0)
    }
}

/// Horizontal musical segment carrying tempo, bar/beat grid, cue points, and vertical stems.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicSegment {
    /// Unique segment identifier (e.g. `"seg_explore_a"`, `"seg_combat_loop"`).
    pub id: String,
    /// Tempo in beats per minute (`> 0.0`).
    pub tempo_bpm: f64,
    /// Musical time signature.
    #[serde(default)]
    pub time_signature: TimeSignature,
    /// Musical length in bars between entry and exit cues (`>= 1`).
    pub bars: u32,
    /// Entry cue beat position (0.0 for bar 1 beat 1; > 0 allows pre-entry pickup).
    #[serde(default)]
    pub entry_beat: f64,
    /// Optional explicit exit cue beat (`None` defaults to `entry_beat + bars * beats_per_bar`).
    #[serde(default)]
    pub exit_beat: Option<f64>,
    /// Named custom musical cue points in beats (e.g. `"fill_point": 12.0`).
    #[serde(default)]
    pub custom_cues: BTreeMap<String, f64>,
    /// Synchronized vertical stem layers inside this segment.
    #[serde(default)]
    pub stems: Vec<MusicStem>,
}

impl MusicSegment {
    /// Duration of one musical beat in seconds.
    pub fn beat_duration_s(&self) -> f64 {
        if self.tempo_bpm > 0.0 {
            60.0 / self.tempo_bpm
        } else {
            0.5
        }
    }

    /// Duration of one full bar in seconds.
    pub fn bar_duration_s(&self) -> f64 {
        self.beat_duration_s() * f64::from(self.time_signature.beats_per_bar.max(1))
    }

    /// Effective exit cue beat position.
    pub fn resolved_exit_beat(&self) -> f64 {
        self.exit_beat.unwrap_or_else(|| {
            self.entry_beat
                + f64::from(self.bars.max(1)) * f64::from(self.time_signature.beats_per_bar.max(1))
        })
    }

    /// Playable beat length from `entry_beat` to `resolved_exit_beat`.
    pub fn playable_beats(&self) -> f64 {
        (self.resolved_exit_beat() - self.entry_beat).max(0.0)
    }

    /// Playable duration in seconds from `entry_beat` to `resolved_exit_beat`.
    pub fn playable_duration_s(&self) -> f64 {
        self.playable_beats() * self.beat_duration_s()
    }

    /// Compute 1-based `(bar, beat_in_bar)` at `elapsed_beats` since segment entry.
    pub fn bar_and_beat(&self, elapsed_beats: f64) -> (u32, f64) {
        let bpb = f64::from(self.time_signature.beats_per_bar.max(1));
        let loop_beats = self.playable_beats().max(bpb);
        let wrapped = elapsed_beats.rem_euclid(loop_beats);
        let bar = (wrapped / bpb).floor() as u32 + 1;
        let beat_in_bar = (wrapped % bpb) + 1.0;
        (bar, beat_in_bar)
    }
}

/// How a [`MusicState`] advances across its ordered `segments` list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaylistMode {
    /// Repeat the list in order (`0, 1, ..., n-1, 0, ...`).
    #[default]
    Loop,
    /// Play in order and hold/repeat the final segment.
    Sequence,
    /// Pick next segment deterministically via weighted seeded RNG (avoiding immediate repeat when `n > 1`).
    RandomWeighted,
}

/// High-level adaptive music state (e.g. `"explore"`, `"stealth"`, `"combat"`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicState {
    /// Unique state id.
    pub id: String,
    /// Ordered segment ids belonging to this state's playlist.
    pub segments: Vec<String>,
    /// Playlist progression mode.
    #[serde(default)]
    pub playlist_mode: PlaylistMode,
    /// Optional weights aligned with `segments` for [`PlaylistMode::RandomWeighted`].
    #[serde(default)]
    pub weights: Vec<f32>,
}

/// Musical grid alignment for state transitions and stingers (Wwise/FMOD/Quartz pattern).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Quantization {
    /// Execute immediately at the request timestamp.
    Immediate,
    /// Align to the next sub-beat or multi-beat grid increment (`subdivision_beats`, e.g. `0.5` = 8th note).
    NextGrid {
        /// Grid step in beats (`> 0.0`).
        subdivision_beats: f64,
    },
    /// Align to the next musical beat boundary.
    NextBeat,
    /// Align to the next musical bar boundary.
    #[default]
    NextBar,
    /// Wait for the active segment's exit cue.
    ExitCue,
    /// Align to a named custom cue point inside the active segment (falls back to `NextBar` if absent).
    CustomCue {
        /// Cue key in [`MusicSegment::custom_cues`].
        name: String,
    },
}

/// Fade duration and envelope shape applied on transition exit or entry.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FadeSpec {
    /// Fade duration in seconds (`0.0` = hard cut).
    pub duration_s: f64,
    /// Amplitude curve shape.
    #[serde(default)]
    pub shape: FadeShape,
}

impl Default for FadeSpec {
    fn default() -> Self {
        Self {
            duration_s: 0.5,
            shape: FadeShape::EqualPower,
        }
    }
}

/// Where the destination segment starts playing when entered via a [`TransitionRule`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryMode {
    /// Start at the destination segment's entry cue (`beat 0`).
    #[default]
    EntryCue,
    /// Preserve beat position within the bar (e.g. exiting on beat 3 enters on beat 3).
    SameBeatInBar,
    /// Preserve elapsed time offset modulo destination segment length.
    SameTimeOffset,
}

/// Horizontal transition rule governing state-to-state switches.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TransitionRule {
    /// Stable rule identifier (e.g. `"explore_to_combat"`).
    pub id: String,
    /// Source state id (`None` matches any source state).
    #[serde(default)]
    pub from_state: Option<String>,
    /// Target state id (`None` matches any target state).
    #[serde(default)]
    pub to_state: Option<String>,
    /// Quantization boundary on the outgoing segment.
    #[serde(default)]
    pub sync_at: Quantization,
    /// Outgoing segment fade-out specification.
    #[serde(default)]
    pub fade_out: FadeSpec,
    /// Incoming destination segment fade-in specification.
    #[serde(default)]
    pub fade_in: FadeSpec,
    /// Optional bridge/transition segment played between sync point and destination entry.
    #[serde(default)]
    pub transition_segment: Option<String>,
    /// Where playback starts inside the destination segment.
    #[serde(default)]
    pub destination_entry: EntryMode,
}

/// One-shot musical accent quantized onto the active music clock without interrupting playback.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicStinger {
    /// Unique stinger id (e.g. `"stinger_enemy_spotted"`).
    pub id: String,
    /// Referenced sound id or asset path.
    pub sound_id: String,
    /// Quantization alignment on the active segment clock.
    #[serde(default)]
    pub sync_at: Quantization,
    /// Playback gain in dB.
    #[serde(default)]
    pub gain_db: f32,
    /// Audible duration of the stinger in seconds.
    pub duration_s: f64,
    /// Optional temporary ducking applied to active music stems while the stinger plays (`<= 0.0`).
    #[serde(default)]
    pub duck_music_db: Option<f32>,
    /// Whether multiple instances of this stinger may overlap.
    #[serde(default = "default_true")]
    pub allow_overlap: bool,
}

/// Complete versioned adaptive music authoring definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdaptiveMusicSystem {
    /// Wire schema identifier (`"aether.music.v1"`).
    #[serde(default = "default_music_schema")]
    pub schema: String,
    /// Numeric schema version (`1`).
    #[serde(default = "default_music_schema_version")]
    pub schema_version: u32,
    /// System identifier (e.g. `"music_taranis_world"`).
    pub id: String,
    /// Human-readable name.
    #[serde(default)]
    pub name: String,
    /// Declared RTPC parameters driving vertical stem curves.
    #[serde(default)]
    pub rtpcs: Vec<RtpcParameter>,
    /// Musical segments with tempo, bars/beats, cues, and vertical stems.
    #[serde(default)]
    pub segments: Vec<MusicSegment>,
    /// High-level gameplay music states.
    #[serde(default)]
    pub states: Vec<MusicState>,
    /// Ordered transition rules (most specific rule wins).
    #[serde(default)]
    pub transitions: Vec<TransitionRule>,
    /// Musical stingers.
    #[serde(default)]
    pub stingers: Vec<MusicStinger>,
    /// Optional default initial state when none is specified in a script.
    #[serde(default)]
    pub default_state: Option<String>,
}

impl AdaptiveMusicSystem {
    /// Deserialize from JSON text.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serialize to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Look up a segment by id.
    pub fn segment(&self, id: &str) -> Option<&MusicSegment> {
        self.segments.iter().find(|s| s.id == id)
    }

    /// Look up a state by id.
    pub fn state(&self, id: &str) -> Option<&MusicState> {
        self.states.iter().find(|s| s.id == id)
    }

    /// Look up a stinger by id.
    pub fn stinger(&self, id: &str) -> Option<&MusicStinger> {
        self.stingers.iter().find(|s| s.id == id)
    }

    /// Look up an RTPC parameter declaration by id.
    pub fn rtpc(&self, id: &str) -> Option<&RtpcParameter> {
        self.rtpcs.iter().find(|p| p.id == id)
    }

    /// Select the most specific [`TransitionRule`] for `from_state -> to_state`.
    pub fn resolve_transition_rule(&self, from_state: &str, to_state: &str) -> TransitionRule {
        let mut best: Option<(u8, &TransitionRule)> = None;
        for rule in &self.transitions {
            let from_match = match &rule.from_state {
                Some(f) if f == from_state => Some(2u8),
                None => Some(0u8),
                Some(_) => None,
            };
            let to_match = match &rule.to_state {
                Some(t) if t == to_state => Some(1u8),
                None => Some(0u8),
                Some(_) => None,
            };
            if let (Some(fs), Some(ts)) = (from_match, to_match) {
                let specificity = fs + ts;
                if best.is_none_or(|(best_spec, _)| specificity > best_spec) {
                    best = Some((specificity, rule));
                }
            }
        }
        if let Some((_, rule)) = best {
            rule.clone()
        } else {
            TransitionRule {
                id: "__default__".to_string(),
                from_state: None,
                to_state: None,
                sync_at: Quantization::NextBar,
                fade_out: FadeSpec::default(),
                fade_in: FadeSpec::default(),
                transition_segment: None,
                destination_entry: EntryMode::EntryCue,
            }
        }
    }
}

/// One timestamped command in an input [`ParameterScript`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum ScriptCommand {
    /// Request a horizontal transition to `state` at `time_s`.
    SetState {
        /// Command timestamp in seconds.
        time_s: f64,
        /// Destination music state id.
        state: String,
    },
    /// Update an RTPC target value at `time_s`.
    SetRtpc {
        /// Command timestamp in seconds.
        time_s: f64,
        /// RTPC parameter id.
        parameter: String,
        /// Target value (clamped to parameter `[min, max]` if declared).
        value: f32,
    },
    /// Trigger a musical stinger at `time_s`.
    TriggerStinger {
        /// Command timestamp in seconds.
        time_s: f64,
        /// Stinger id.
        stinger: String,
    },
    /// Stop music playback with an optional fade-out at `time_s`.
    Stop {
        /// Command timestamp in seconds.
        time_s: f64,
        /// Fade-out duration in seconds.
        #[serde(default)]
        fade_out_s: f64,
    },
}

impl ScriptCommand {
    /// Timestamp of this command in seconds.
    pub fn time_s(&self) -> f64 {
        match self {
            Self::SetState { time_s, .. }
            | Self::SetRtpc { time_s, .. }
            | Self::TriggerStinger { time_s, .. }
            | Self::Stop { time_s, .. } => *time_s,
        }
    }
}

/// Deterministic input script driving [`AdaptiveMusicScheduler::schedule_script`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParameterScript {
    /// Initial music state started at `t = 0.0` (falls back to `system.default_state`).
    #[serde(default)]
    pub initial_state: Option<String>,
    /// Initial RTPC overrides applied at `t = 0.0`.
    #[serde(default)]
    pub initial_rtpcs: BTreeMap<String, f32>,
    /// Timestamped gameplay commands (sorted stably by `time_s` before scheduling).
    #[serde(default)]
    pub commands: Vec<ScriptCommand>,
    /// Total schedule horizon in seconds (`>= 0.0`).
    pub duration_s: f64,
    /// Regular timeline sampling interval in seconds (exact event boundaries are always included).
    pub sample_step_s: f64,
}

/// Record of one executed state transition produced by the scheduler.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledTransition {
    /// Time the state switch was requested.
    pub request_time_s: f64,
    /// Exact quantized wall time when the outgoing segment exited (and bridge or destination started).
    pub sync_time_s: f64,
    /// Wall time when the destination state's main segment entered (equals `sync_time_s` when no bridge).
    pub destination_start_s: f64,
    /// Source state id (if playing).
    pub from_state: Option<String>,
    /// Destination state id.
    pub to_state: String,
    /// Outgoing segment id.
    pub from_segment: Option<String>,
    /// Optional bridge/transition segment id.
    pub transition_segment: Option<String>,
    /// Entered destination segment id.
    pub to_segment: String,
    /// 1-based bar number on the outgoing segment at `sync_time_s`.
    pub bar: u32,
    /// 1-based beat in bar on the outgoing segment at `sync_time_s`.
    pub beat: f64,
    /// Matched transition rule id.
    pub rule_id: String,
}

/// Record of one scheduled stinger execution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledStinger {
    /// Time the stinger was requested.
    pub request_time_s: f64,
    /// Exact quantized time the stinger fired.
    pub fire_time_s: f64,
    /// End time (`fire_time_s + duration_s`).
    pub end_time_s: f64,
    /// Stinger id.
    pub stinger_id: String,
    /// Referenced sound asset id.
    pub sound_id: String,
    /// Gain in dB.
    pub gain_db: f32,
    /// 1-based bar on active segment when fired.
    pub bar: u32,
    /// 1-based beat in bar on active segment when fired.
    pub beat: f64,
}

/// Fading outgoing segment snapshot during a crossfade overlap.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OutgoingSegmentSnapshot {
    /// Outgoing segment id.
    pub segment_id: String,
    /// Fade-out multiplier in `[0.0, 1.0]`.
    pub fade_gain: f32,
    /// Outgoing stem gains already multiplied by `fade_gain`.
    pub layer_gains: BTreeMap<String, f32>,
}

/// One deterministic sample point on the scheduled music timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimelinePoint {
    /// Wall clock timestamp in seconds.
    pub time_s: f64,
    /// Active music state id.
    pub state: Option<String>,
    /// Active music segment id (either state segment or transition bridge segment).
    pub segment_id: Option<String>,
    /// `true` while playing a transition bridge segment.
    pub in_transition_segment: bool,
    /// 1-based musical bar of the active segment (`0` when stopped).
    pub bar: u32,
    /// 1-based beat within the bar (`0.0` when stopped).
    pub beat: f64,
    /// Effective linear gain per stem id of the active segment (base * RTPC * fade-in * stinger duck).
    pub layer_gains: BTreeMap<String, f32>,
    /// Active fading-out segment during crossfades, if any.
    pub outgoing_segment: Option<OutgoingSegmentSnapshot>,
    /// Ids of stingers actively playing at `time_s`.
    pub active_stingers: Vec<String>,
    /// Current RTPC values at `time_s` (after any slew limiting).
    pub rtpc_values: BTreeMap<String, f32>,
}

/// Full deterministic output returned by [`AdaptiveMusicScheduler::schedule_script`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MusicSchedule {
    /// Sampled timeline points (includes both regular grid samples and exact transition/stinger times).
    pub timeline: Vec<TimelinePoint>,
    /// Ordered list of executed quantized state transitions.
    pub transitions: Vec<ScheduledTransition>,
    /// Ordered list of executed quantized stingers.
    pub stingers: Vec<ScheduledStinger>,
}

#[derive(Clone, Debug)]
struct ActiveSegmentPlayback {
    segment_id: String,
    start_time_s: f64,
    entry_offset_beats: f64,
    fade_in: FadeSpec,
    in_transition_segment: bool,
    playlist_index: usize,
}

#[derive(Clone, Debug)]
struct OutgoingPlayback {
    segment_id: String,
    fade_start_s: f64,
    fade: FadeSpec,
}

#[derive(Clone, Debug)]
struct PendingTransition {
    request_time_s: f64,
    sync_time_s: f64,
    to_state: String,
    rule: TransitionRule,
}

#[derive(Clone, Debug)]
struct PendingBridgeDestination {
    destination_start_s: f64,
    to_state: String,
    to_segment: String,
    playlist_index: usize,
    fade_in: FadeSpec,
}

#[derive(Clone, Debug)]
struct PendingStinger {
    request_time_s: f64,
    fire_time_s: f64,
    stinger_id: String,
}

#[derive(Clone, Debug)]
struct RunningStinger {
    stinger_id: String,
    end_time_s: f64,
    duck_music_db: Option<f32>,
}

/// Deterministic adaptive music runtime and offline script scheduler.
#[derive(Clone, Debug)]
pub struct AdaptiveMusicScheduler {
    system: AdaptiveMusicSystem,
    rng: SeededRng,
    time_s: f64,
    current_state: Option<String>,
    active: Option<ActiveSegmentPlayback>,
    outgoing: Option<OutgoingPlayback>,
    pending_transition: Option<PendingTransition>,
    pending_bridge_dest: Option<PendingBridgeDestination>,
    pending_stingers: Vec<PendingStinger>,
    running_stingers: Vec<RunningStinger>,
    rtpc_defaults: BTreeMap<String, f32>,
    rtpc_current: BTreeMap<String, f32>,
    rtpc_target: BTreeMap<String, f32>,
    recorded_transitions: Vec<ScheduledTransition>,
    recorded_stingers: Vec<ScheduledStinger>,
}

impl AdaptiveMusicScheduler {
    /// Construct a deterministic scheduler for `system` with a fixed RNG seed.
    pub fn new(system: AdaptiveMusicSystem, seed: u64) -> Self {
        let mut rtpc_defaults = BTreeMap::new();
        for p in &system.rtpcs {
            let def = p.default.clamp(p.min, p.max);
            rtpc_defaults.insert(p.id.clone(), def);
        }
        Self {
            rtpc_current: rtpc_defaults.clone(),
            rtpc_target: rtpc_defaults.clone(),
            rtpc_defaults,
            system,
            rng: SeededRng::new(seed),
            time_s: 0.0,
            current_state: None,
            active: None,
            outgoing: None,
            pending_transition: None,
            pending_bridge_dest: None,
            pending_stingers: Vec::new(),
            running_stingers: Vec::new(),
            recorded_transitions: Vec::new(),
            recorded_stingers: Vec::new(),
        }
    }

    /// Borrow the underlying [`AdaptiveMusicSystem`].
    pub fn system(&self) -> &AdaptiveMusicSystem {
        &self.system
    }

    /// Current deterministic clock in seconds.
    pub const fn time_s(&self) -> f64 {
        self.time_s
    }

    /// Set an RTPC immediately (used for initial conditions at `t = 0.0`).
    pub fn set_rtpc_immediate(&mut self, parameter: &str, value: f32) {
        let clamped = self.clamp_rtpc(parameter, value);
        self.rtpc_current.insert(parameter.to_string(), clamped);
        self.rtpc_target.insert(parameter.to_string(), clamped);
    }

    /// Update an RTPC target value (respects `slew_rate_per_s` if configured on the parameter).
    pub fn set_rtpc(&mut self, parameter: &str, value: f32) {
        let clamped = self.clamp_rtpc(parameter, value);
        let slew = self
            .system
            .rtpc(parameter)
            .and_then(|p| p.slew_rate_per_s)
            .filter(|&r| r.is_finite() && r > 0.0);
        self.rtpc_target.insert(parameter.to_string(), clamped);
        if slew.is_none() {
            self.rtpc_current.insert(parameter.to_string(), clamped);
        } else {
            self.rtpc_current
                .entry(parameter.to_string())
                .or_insert(clamped);
        }
    }

    /// Start or request a transition to `state_id` at the current clock `self.time_s`.
    pub fn request_state(&mut self, state_id: &str) -> bool {
        if self.system.state(state_id).is_none() {
            return false;
        }
        // If nothing is playing yet, enter immediately at t = self.time_s.
        let Some(active) = &self.active else {
            if let Some((seg_id, idx)) = self.pick_state_segment(state_id, None) {
                self.current_state = Some(state_id.to_string());
                self.active = Some(ActiveSegmentPlayback {
                    segment_id: seg_id,
                    start_time_s: self.time_s,
                    entry_offset_beats: 0.0,
                    fade_in: FadeSpec {
                        duration_s: 0.0,
                        shape: FadeShape::Linear,
                    },
                    in_transition_segment: false,
                    playlist_index: idx,
                });
                return true;
            }
            return false;
        };

        // Ignore redundant request to the already-active state when no transition is queued.
        if self.current_state.as_deref() == Some(state_id)
            && self.pending_transition.is_none()
            && self.pending_bridge_dest.is_none()
        {
            return true;
        }

        let from_state = self.current_state.as_deref().unwrap_or("");
        let rule = self.system.resolve_transition_rule(from_state, state_id);
        let sync_time_s = self.compute_quantized_time(active, self.time_s, &rule.sync_at);

        let pending = PendingTransition {
            request_time_s: self.time_s,
            sync_time_s,
            to_state: state_id.to_string(),
            rule,
        };
        if (sync_time_s - self.time_s).abs() <= TIME_EPS {
            self.execute_transition(pending);
        } else {
            self.pending_transition = Some(pending);
        }
        true
    }

    /// Request a musical stinger at `self.time_s`, quantized onto the active segment's grid.
    pub fn trigger_stinger(&mut self, stinger_id: &str) -> bool {
        let Some(stinger) = self.system.stinger(stinger_id).cloned() else {
            return false;
        };
        if !stinger.allow_overlap
            && (self
                .running_stingers
                .iter()
                .any(|s| s.stinger_id == stinger_id)
                || self
                    .pending_stingers
                    .iter()
                    .any(|s| s.stinger_id == stinger_id))
        {
            return false;
        }

        let fire_time_s = match &self.active {
            Some(active) => self.compute_quantized_time(active, self.time_s, &stinger.sync_at),
            None => self.time_s,
        };

        let pending = PendingStinger {
            request_time_s: self.time_s,
            fire_time_s,
            stinger_id: stinger.id,
        };
        if (fire_time_s - self.time_s).abs() <= TIME_EPS {
            self.execute_stinger(pending);
        } else {
            self.pending_stingers.push(pending);
        }
        true
    }

    /// Stop music playback with an optional fade-out.
    pub fn stop(&mut self, fade_out_s: f64) {
        if let Some(active) = self.active.take() {
            if fade_out_s > TIME_EPS {
                self.outgoing = Some(OutgoingPlayback {
                    segment_id: active.segment_id,
                    fade_start_s: self.time_s,
                    fade: FadeSpec {
                        duration_s: fade_out_s,
                        shape: FadeShape::EqualPower,
                    },
                });
            }
        }
        self.current_state = None;
        self.pending_transition = None;
        self.pending_bridge_dest = None;
    }

    /// Advance the scheduler monotonically to `target_time_s`, processing all internal
    /// quantized transitions, bridges, stingers, and playlist rollovers in exact chronological order.
    pub fn advance_to(&mut self, target_time_s: f64) {
        if !target_time_s.is_finite() || target_time_s < self.time_s {
            return;
        }
        let mut guard = 0usize;
        while self.time_s + TIME_EPS < target_time_s && guard < 100_000 {
            guard += 1;
            let next_internal = self.next_internal_event_time();
            let step_to = next_internal.map_or(target_time_s, |t| t.min(target_time_s));
            let dt = (step_to - self.time_s).max(0.0);
            self.advance_rtpcs(dt);
            self.time_s = step_to;
            self.process_due_events();
        }
        if (target_time_s - self.time_s).abs() <= TIME_EPS {
            self.time_s = target_time_s;
            self.process_due_events();
        }
    }

    /// Sample the current [`TimelinePoint`] at `self.time_s`.
    pub fn snapshot(&self) -> TimelinePoint {
        let stinger_duck_db = self
            .running_stingers
            .iter()
            .filter_map(|s| s.duck_music_db)
            .fold(0.0f32, f32::min);
        let stinger_duck_lin = db_to_linear(stinger_duck_db);

        let (segment_id, in_transition_segment, bar, beat, layer_gains) = match &self.active {
            Some(active) => {
                let Some(seg) = self.system.segment(&active.segment_id) else {
                    return self.empty_snapshot();
                };
                let elapsed_beats = active.entry_offset_beats
                    + (self.time_s - active.start_time_s).max(0.0) / seg.beat_duration_s();
                let (bar, beat) = seg.bar_and_beat(elapsed_beats);
                let fade_in_gain = if active.fade_in.duration_s > TIME_EPS {
                    let t = ((self.time_s - active.start_time_s) / active.fade_in.duration_s)
                        .clamp(0.0, 1.0) as f32;
                    active.fade_in.shape.eval_in(t)
                } else {
                    1.0
                };
                let mult = fade_in_gain * stinger_duck_lin;
                let mut gains = BTreeMap::new();
                for stem in &seg.stems {
                    let g = stem.eval_gain(&self.rtpc_current, &self.rtpc_defaults) * mult;
                    gains.insert(stem.id.clone(), g);
                }
                (
                    Some(active.segment_id.clone()),
                    active.in_transition_segment,
                    bar,
                    beat,
                    gains,
                )
            }
            None => (None, false, 0, 0.0, BTreeMap::new()),
        };

        let outgoing_segment = self.outgoing.as_ref().and_then(|out| {
            if out.fade.duration_s <= TIME_EPS {
                return None;
            }
            let elapsed = (self.time_s - out.fade_start_s).max(0.0);
            if elapsed >= out.fade.duration_s - TIME_EPS {
                return None;
            }
            let t = (elapsed / out.fade.duration_s).clamp(0.0, 1.0) as f32;
            let fade_gain = out.fade.shape.eval_out(t);
            let seg = self.system.segment(&out.segment_id)?;
            let mut layer_gains = BTreeMap::new();
            for stem in &seg.stems {
                let g = stem.eval_gain(&self.rtpc_current, &self.rtpc_defaults)
                    * fade_gain
                    * stinger_duck_lin;
                layer_gains.insert(stem.id.clone(), g);
            }
            Some(OutgoingSegmentSnapshot {
                segment_id: out.segment_id.clone(),
                fade_gain,
                layer_gains,
            })
        });

        let active_stingers = self
            .running_stingers
            .iter()
            .map(|s| s.stinger_id.clone())
            .collect();

        TimelinePoint {
            time_s: self.time_s,
            state: self.current_state.clone(),
            segment_id,
            in_transition_segment,
            bar,
            beat,
            layer_gains,
            outgoing_segment,
            active_stingers,
            rtpc_values: self.rtpc_current.clone(),
        }
    }

    /// Run a complete deterministic [`ParameterScript`] from `t = 0.0` through `script.duration_s`
    /// and produce the full [`MusicSchedule`] (timeline + exact transition & stinger records).
    pub fn schedule_script(
        system: AdaptiveMusicSystem,
        script: &ParameterScript,
        seed: u64,
    ) -> MusicSchedule {
        let mut sched = Self::new(system, seed);

        for (param, &val) in &script.initial_rtpcs {
            sched.set_rtpc_immediate(param, val);
        }

        let initial_state = script
            .initial_state
            .clone()
            .or_else(|| sched.system.default_state.clone());
        if let Some(state_id) = initial_state {
            sched.request_state(&state_id);
        }

        // Stable sort of commands by timestamp.
        let mut commands = script.commands.clone();
        commands.sort_by(|a, b| a.time_s().total_cmp(&b.time_s()));

        let duration_s = script.duration_s.max(0.0);
        let step_s = if script.sample_step_s.is_finite() && script.sample_step_s > 1e-4 {
            script.sample_step_s
        } else {
            0.25
        };

        let mut cmd_idx = 0usize;
        let mut sample_idx = 0u64;
        let mut timeline = Vec::new();

        // Execute any t == 0.0 commands before taking initial t = 0.0 snapshot.
        while cmd_idx < commands.len() && commands[cmd_idx].time_s() <= TIME_EPS {
            sched.apply_command(&commands[cmd_idx]);
            cmd_idx += 1;
        }
        timeline.push(sched.snapshot());
        sample_idx += 1;

        let mut guard = 0usize;
        while sched.time_s + TIME_EPS < duration_s && guard < 200_000 {
            guard += 1;
            let next_sample_t = (sample_idx as f64 * step_s).min(duration_s);
            let next_cmd_t = commands
                .get(cmd_idx)
                .map(ScriptCommand::time_s)
                .filter(|&t| t <= duration_s + TIME_EPS);
            let next_internal_t = sched
                .next_internal_event_time()
                .filter(|&t| t <= duration_s + TIME_EPS);

            let mut target_t = next_sample_t;
            if let Some(ct) = next_cmd_t {
                if ct < target_t {
                    target_t = ct;
                }
            }
            if let Some(it) = next_internal_t {
                if it < target_t {
                    target_t = it;
                }
            }
            target_t = target_t.clamp(sched.time_s, duration_s);

            let dt = (target_t - sched.time_s).max(0.0);
            sched.advance_rtpcs(dt);
            sched.time_s = target_t;
            sched.process_due_events();

            while cmd_idx < commands.len() && commands[cmd_idx].time_s() <= sched.time_s + TIME_EPS
            {
                sched.apply_command(&commands[cmd_idx]);
                cmd_idx += 1;
            }
            // Re-run due events in case an Immediate command triggered at this exact timestamp.
            sched.process_due_events();

            if (sched.time_s - next_sample_t).abs() <= TIME_EPS {
                sample_idx += 1;
            }

            let snap = sched.snapshot();
            if let Some(last) = timeline.last_mut() {
                if (last.time_s - snap.time_s).abs() <= TIME_EPS {
                    *last = snap;
                } else {
                    timeline.push(snap);
                }
            } else {
                timeline.push(snap);
            }
        }

        MusicSchedule {
            timeline,
            transitions: sched.recorded_transitions,
            stingers: sched.recorded_stingers,
        }
    }

    fn apply_command(&mut self, cmd: &ScriptCommand) {
        match cmd {
            ScriptCommand::SetState { state, .. } => {
                self.request_state(state);
            }
            ScriptCommand::SetRtpc {
                parameter, value, ..
            } => {
                self.set_rtpc(parameter, *value);
            }
            ScriptCommand::TriggerStinger { stinger, .. } => {
                self.trigger_stinger(stinger);
            }
            ScriptCommand::Stop { fade_out_s, .. } => {
                self.stop(*fade_out_s);
            }
        }
    }

    fn clamp_rtpc(&self, parameter: &str, value: f32) -> f32 {
        let v = if value.is_finite() { value } else { 0.0 };
        if let Some(decl) = self.system.rtpc(parameter) {
            v.clamp(decl.min, decl.max)
        } else {
            v
        }
    }

    fn advance_rtpcs(&mut self, dt_s: f64) {
        if dt_s <= 0.0 {
            return;
        }
        for (param, &target) in &self.rtpc_target {
            let cur = self.rtpc_current.entry(param.clone()).or_insert(target);
            if (*cur - target).abs() <= 1e-6 {
                *cur = target;
                continue;
            }
            if let Some(rate) = self
                .system
                .rtpc(param)
                .and_then(|p| p.slew_rate_per_s)
                .filter(|&r| r.is_finite() && r > 0.0)
            {
                let max_delta = rate * dt_s as f32;
                let diff = target - *cur;
                if diff.abs() <= max_delta {
                    *cur = target;
                } else {
                    *cur += diff.signum() * max_delta;
                }
            } else {
                *cur = target;
            }
        }
    }

    fn next_internal_event_time(&self) -> Option<f64> {
        let mut earliest: Option<f64> = None;
        let mut consider = |t: f64| {
            if t > self.time_s + TIME_EPS && earliest.is_none_or(|e| t < e) {
                earliest = Some(t);
            }
        };

        if let Some(tr) = &self.pending_transition {
            consider(tr.sync_time_s);
        }
        if let Some(bd) = &self.pending_bridge_dest {
            consider(bd.destination_start_s);
        }
        for ps in &self.pending_stingers {
            consider(ps.fire_time_s);
        }
        for rs in &self.running_stingers {
            consider(rs.end_time_s);
        }
        if let Some(out) = &self.outgoing {
            if out.fade.duration_s > TIME_EPS {
                consider(out.fade_start_s + out.fade.duration_s);
            }
        }
        // Next playlist rollover if the active state has multiple segments.
        if let (Some(active), Some(state_id)) = (&self.active, &self.current_state) {
            if !active.in_transition_segment {
                if let (Some(state), Some(seg)) = (
                    self.system.state(state_id),
                    self.system.segment(&active.segment_id),
                ) {
                    if state.segments.len() > 1 {
                        let loop_dur = seg.playable_duration_s();
                        if loop_dur > TIME_EPS {
                            let elapsed = (self.time_s - active.start_time_s).max(0.0);
                            let next_cycle = ((elapsed / loop_dur).floor() + 1.0) * loop_dur;
                            consider(active.start_time_s + next_cycle);
                        }
                    }
                }
            }
        }

        earliest
    }

    fn process_due_events(&mut self) {
        // Retire completed outgoing fades.
        if let Some(out) = &self.outgoing {
            if self.time_s >= out.fade_start_s + out.fade.duration_s - TIME_EPS {
                self.outgoing = None;
            }
        }

        // Retire completed stingers.
        self.running_stingers
            .retain(|s| self.time_s < s.end_time_s - TIME_EPS);

        // Execute bridge -> destination completion if due.
        if let Some(bd) = self.pending_bridge_dest.clone() {
            if self.time_s >= bd.destination_start_s - TIME_EPS {
                self.pending_bridge_dest = None;
                self.current_state = Some(bd.to_state);
                self.active = Some(ActiveSegmentPlayback {
                    segment_id: bd.to_segment,
                    start_time_s: self.time_s,
                    entry_offset_beats: 0.0,
                    fade_in: bd.fade_in,
                    in_transition_segment: false,
                    playlist_index: bd.playlist_index,
                });
            }
        }

        // Execute quantized transition if due.
        if let Some(tr) = self.pending_transition.clone() {
            if self.time_s >= tr.sync_time_s - TIME_EPS {
                self.pending_transition = None;
                self.execute_transition(tr);
            }
        }

        // Advance multi-segment state playlist if the active segment reached its exit boundary.
        self.advance_playlist_if_due();

        // Execute due quantized stingers.
        let mut due = Vec::new();
        let mut remaining = Vec::new();
        for ps in self.pending_stingers.drain(..) {
            if self.time_s >= ps.fire_time_s - TIME_EPS {
                due.push(ps);
            } else {
                remaining.push(ps);
            }
        }
        self.pending_stingers = remaining;
        for ps in due {
            self.execute_stinger(ps);
        }
    }

    fn advance_playlist_if_due(&mut self) {
        let Some(active) = self.active.clone() else {
            return;
        };
        if active.in_transition_segment {
            return;
        }
        let Some(state_id) = self.current_state.clone() else {
            return;
        };
        let Some(state) = self.system.state(&state_id) else {
            return;
        };
        if state.segments.len() <= 1 {
            return;
        }
        let Some(seg) = self.system.segment(&active.segment_id) else {
            return;
        };
        let seg_dur = seg.playable_duration_s();
        if seg_dur <= TIME_EPS {
            return;
        }
        let elapsed = self.time_s - active.start_time_s;
        if elapsed + TIME_EPS >= seg_dur {
            if let Some((next_seg, next_idx)) =
                self.pick_state_segment(&state_id, Some(active.playlist_index))
            {
                self.active = Some(ActiveSegmentPlayback {
                    segment_id: next_seg,
                    start_time_s: self.time_s,
                    entry_offset_beats: 0.0,
                    fade_in: FadeSpec {
                        duration_s: 0.0,
                        shape: FadeShape::Linear,
                    },
                    in_transition_segment: false,
                    playlist_index: next_idx,
                });
            }
        }
    }

    fn execute_transition(&mut self, pending: PendingTransition) {
        let Some((dest_seg_id, dest_idx)) = self.pick_state_segment(&pending.to_state, None) else {
            return;
        };

        let (from_seg_id, bar, beat, outgoing_elapsed_beats, outgoing_elapsed_s) =
            match &self.active {
                Some(active) => {
                    if let Some(seg) = self.system.segment(&active.segment_id) {
                        let elapsed_s = (self.time_s - active.start_time_s).max(0.0);
                        let elapsed_beats =
                            active.entry_offset_beats + elapsed_s / seg.beat_duration_s();
                        let (b, bt) = seg.bar_and_beat(elapsed_beats);
                        (
                            Some(active.segment_id.clone()),
                            b,
                            bt,
                            elapsed_beats,
                            elapsed_s,
                        )
                    } else {
                        (Some(active.segment_id.clone()), 1, 1.0, 0.0, 0.0)
                    }
                }
                None => (None, 1, 1.0, 0.0, 0.0),
            };

        if let Some(out_id) = &from_seg_id {
            if pending.rule.fade_out.duration_s > TIME_EPS {
                self.outgoing = Some(OutgoingPlayback {
                    segment_id: out_id.clone(),
                    fade_start_s: self.time_s,
                    fade: pending.rule.fade_out,
                });
            } else {
                self.outgoing = None;
            }
        }

        let from_state = self.current_state.clone();
        let bridge_seg = pending.rule.transition_segment.as_ref().and_then(|id| {
            self.system
                .segment(id)
                .map(|s| (id.clone(), s.playable_duration_s()))
        });

        if let Some((bridge_id, bridge_dur)) = bridge_seg {
            let dest_start_s = self.time_s + bridge_dur;
            self.recorded_transitions.push(ScheduledTransition {
                request_time_s: pending.request_time_s,
                sync_time_s: self.time_s,
                destination_start_s: dest_start_s,
                from_state,
                to_state: pending.to_state.clone(),
                from_segment: from_seg_id,
                transition_segment: Some(bridge_id.clone()),
                to_segment: dest_seg_id.clone(),
                bar,
                beat,
                rule_id: pending.rule.id.clone(),
            });

            self.active = Some(ActiveSegmentPlayback {
                segment_id: bridge_id,
                start_time_s: self.time_s,
                entry_offset_beats: 0.0,
                fade_in: FadeSpec {
                    duration_s: 0.0,
                    shape: FadeShape::Linear,
                },
                in_transition_segment: true,
                playlist_index: 0,
            });
            self.pending_bridge_dest = Some(PendingBridgeDestination {
                destination_start_s: dest_start_s,
                to_state: pending.to_state,
                to_segment: dest_seg_id,
                playlist_index: dest_idx,
                fade_in: pending.rule.fade_in,
            });
        } else {
            let entry_offset_beats = match pending.rule.destination_entry {
                EntryMode::EntryCue => 0.0,
                EntryMode::SameBeatInBar => {
                    if let Some(dest_seg) = self.system.segment(&dest_seg_id) {
                        let dest_bpb = f64::from(dest_seg.time_signature.beats_per_bar.max(1));
                        (beat - 1.0).rem_euclid(dest_bpb)
                    } else {
                        0.0
                    }
                }
                EntryMode::SameTimeOffset => {
                    if let Some(dest_seg) = self.system.segment(&dest_seg_id) {
                        let dest_beats = outgoing_elapsed_s / dest_seg.beat_duration_s();
                        let len = dest_seg.playable_beats().max(1.0);
                        dest_beats.rem_euclid(len)
                    } else {
                        outgoing_elapsed_beats
                    }
                }
            };

            self.recorded_transitions.push(ScheduledTransition {
                request_time_s: pending.request_time_s,
                sync_time_s: self.time_s,
                destination_start_s: self.time_s,
                from_state,
                to_state: pending.to_state.clone(),
                from_segment: from_seg_id,
                transition_segment: None,
                to_segment: dest_seg_id.clone(),
                bar,
                beat,
                rule_id: pending.rule.id,
            });

            self.current_state = Some(pending.to_state);
            self.active = Some(ActiveSegmentPlayback {
                segment_id: dest_seg_id,
                start_time_s: self.time_s,
                entry_offset_beats,
                fade_in: pending.rule.fade_in,
                in_transition_segment: false,
                playlist_index: dest_idx,
            });
        }
    }

    fn execute_stinger(&mut self, pending: PendingStinger) {
        let Some(stinger) = self.system.stinger(&pending.stinger_id).cloned() else {
            return;
        };
        let (bar, beat) = match &self.active {
            Some(active) => self
                .system
                .segment(&active.segment_id)
                .map(|seg| {
                    let elapsed_beats = active.entry_offset_beats
                        + (self.time_s - active.start_time_s).max(0.0) / seg.beat_duration_s();
                    seg.bar_and_beat(elapsed_beats)
                })
                .unwrap_or((1, 1.0)),
            None => (0, 0.0),
        };
        let end_time_s = self.time_s + stinger.duration_s.max(0.0);
        self.recorded_stingers.push(ScheduledStinger {
            request_time_s: pending.request_time_s,
            fire_time_s: self.time_s,
            end_time_s,
            stinger_id: stinger.id.clone(),
            sound_id: stinger.sound_id,
            gain_db: stinger.gain_db,
            bar,
            beat,
        });
        if stinger.duration_s > TIME_EPS {
            self.running_stingers.push(RunningStinger {
                stinger_id: stinger.id,
                end_time_s,
                duck_music_db: stinger.duck_music_db,
            });
        }
    }

    fn pick_state_segment(
        &mut self,
        state_id: &str,
        previous_index: Option<usize>,
    ) -> Option<(String, usize)> {
        let state = self.system.state(state_id)?.clone();
        let n = state.segments.len();
        if n == 0 {
            return None;
        }
        let idx = match previous_index {
            None => match state.playlist_mode {
                PlaylistMode::Loop | PlaylistMode::Sequence => 0,
                PlaylistMode::RandomWeighted => self.pick_weighted_segment(&state, None),
            },
            Some(prev) => match state.playlist_mode {
                PlaylistMode::Loop => (prev + 1) % n,
                PlaylistMode::Sequence => (prev + 1).min(n - 1),
                PlaylistMode::RandomWeighted => self.pick_weighted_segment(&state, Some(prev)),
            },
        };
        Some((state.segments[idx].clone(), idx))
    }

    fn pick_weighted_segment(&mut self, state: &MusicState, avoid: Option<usize>) -> usize {
        let n = state.segments.len();
        if n <= 1 {
            return 0;
        }
        let weights: Vec<f32> = (0..n)
            .map(|i| {
                if avoid == Some(i) {
                    0.0
                } else {
                    state.weights.get(i).copied().unwrap_or(1.0).max(0.0)
                }
            })
            .collect();
        self.rng.weighted_index(&weights).unwrap_or(0)
    }

    fn compute_quantized_time(
        &self,
        active: &ActiveSegmentPlayback,
        request_time_s: f64,
        quant: &Quantization,
    ) -> f64 {
        let Some(seg) = self.system.segment(&active.segment_id) else {
            return request_time_s;
        };
        let beat_dur = seg.beat_duration_s();
        let elapsed_s = (request_time_s - active.start_time_s).max(0.0);
        let elapsed_beats = active.entry_offset_beats + elapsed_s / beat_dur;
        let bpb = f64::from(seg.time_signature.beats_per_bar.max(1));
        let loop_beats = seg.playable_beats().max(bpb);

        let target_beats = match quant {
            Quantization::Immediate => elapsed_beats,
            Quantization::NextGrid { subdivision_beats } => {
                let g = if subdivision_beats.is_finite() && *subdivision_beats > 1e-6 {
                    *subdivision_beats
                } else {
                    1.0
                };
                ((elapsed_beats / g) - 1e-9).ceil().max(0.0) * g
            }
            Quantization::NextBeat => (elapsed_beats - 1e-9).ceil().max(0.0),
            Quantization::NextBar => ((elapsed_beats / bpb) - 1e-9).ceil().max(0.0) * bpb,
            Quantization::ExitCue => {
                let cycles = ((elapsed_beats / loop_beats) - 1e-9).ceil().max(1.0);
                cycles * loop_beats
            }
            Quantization::CustomCue { name } => {
                if let Some(&cue_beat) = seg.custom_cues.get(name) {
                    let cue_rel = (cue_beat - seg.entry_beat).rem_euclid(loop_beats);
                    let cur_cycle = (elapsed_beats / loop_beats).floor().max(0.0);
                    let cand_this = cur_cycle * loop_beats + cue_rel;
                    if cand_this >= elapsed_beats - 1e-9 {
                        cand_this
                    } else {
                        (cur_cycle + 1.0) * loop_beats + cue_rel
                    }
                } else {
                    // Fallback to next bar if custom cue does not exist on this segment.
                    ((elapsed_beats / bpb) - 1e-9).ceil().max(0.0) * bpb
                }
            }
        };

        let delta_beats = (target_beats - elapsed_beats).max(0.0);
        request_time_s + delta_beats * beat_dur
    }

    fn empty_snapshot(&self) -> TimelinePoint {
        TimelinePoint {
            time_s: self.time_s,
            state: self.current_state.clone(),
            segment_id: None,
            in_transition_segment: false,
            bar: 0,
            beat: 0.0,
            layer_gains: BTreeMap::new(),
            outgoing_segment: None,
            active_stingers: Vec::new(),
            rtpc_values: self.rtpc_current.clone(),
        }
    }
}
