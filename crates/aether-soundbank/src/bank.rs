//! Versioned sound bank manifest data model (sounds, containers, events, spatialization,
//! attenuation curves, streaming flags, loop points, and voice/virtual-voice rules).

use crate::math::{db_to_linear, linear_to_db, Curve, RangeF32, SILENCE_FLOOR_DB};
use crate::mixer::MixBusGraph;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Schema identifier written to every serialized [`SoundBankManifest`].
pub const SOUNDBANK_SCHEMA: &str = "aether.soundbank.v1";

/// Current numeric schema version supported by this crate.
pub const SOUNDBANK_SCHEMA_VERSION: u32 = 1;

/// Default studio sample rate in Hz (matches `docs/studio/budgets.json`).
pub const DEFAULT_SAMPLE_RATE_HZ: u32 = 48_000;

/// Default maximum simultaneous real voices (matches `aether_core::game_audio::DEFAULT_MAX_AUDIO_VOICES`).
pub const DEFAULT_MAX_REAL_VOICES: usize = 64;

/// Default wall occlusion attenuation in dB (matches `aether_core::game_audio::DEFAULT_WALL_OCCLUSION_DB`).
pub const DEFAULT_WALL_OCCLUSION_DB: f32 = 18.0;

fn default_schema() -> String {
    SOUNDBANK_SCHEMA.to_string()
}

fn default_schema_version() -> u32 {
    SOUNDBANK_SCHEMA_VERSION
}

fn default_bank_version() -> u32 {
    1
}

fn default_true() -> bool {
    true
}

fn default_bus() -> String {
    "sfx".to_string()
}

fn default_sample_rate() -> u32 {
    DEFAULT_SAMPLE_RATE_HZ
}

fn default_channels() -> u8 {
    1
}

fn default_weight() -> f32 {
    1.0
}

fn default_probability() -> f32 {
    1.0
}

fn default_priority() -> u8 {
    50
}

fn default_priority_distance_offset() -> f32 {
    -20.0
}

fn default_below_threshold_db() -> f32 {
    -60.0
}

fn default_min_distance() -> f32 {
    1.5
}

fn default_max_distance() -> f32 {
    65.0
}

fn default_occlusion_max_db() -> f32 {
    DEFAULT_WALL_OCCLUSION_DB
}

fn default_occlusion_lpf_hz() -> f32 {
    900.0
}

fn default_doppler_scale() -> f32 {
    1.0
}

/// Declared dependency from one sound bank onto another (e.g. level bank -> common Foley bank).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankDependency {
    /// Target bank identifier.
    pub bank_id: String,
    /// Minimum required content version of the dependency bank.
    #[serde(default = "default_bank_version")]
    pub min_version: u32,
    /// When `true`, missing the dependency fails validation; when `false`, treated as optional DLC/expansion.
    #[serde(default = "default_true")]
    pub required: bool,
}

/// Asset streaming strategy for RAM vs. disk I/O budgeting (Wwise/FMOD pattern).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum StreamingMode {
    /// Fully resident in RAM (best for low-latency one-shot SFX and UI).
    #[default]
    Memory,
    /// Streamed continuously from disk (best for long music beds and ambience).
    StreamFromDisk,
    /// Keeps an initial prefetch buffer in RAM and streams the remainder from disk
    /// for zero-latency triggering of large dialogue/music assets.
    ZeroLatencyStream {
        /// Initial RAM-resident prefetch duration in milliseconds.
        prefetch_ms: u32,
    },
}

/// Sample-accurate loop region inside a decoded audio asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopPoints {
    /// Whether looping is active for this sound.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Inclusive loop start frame (0-based PCM sample frame).
    pub start_frame: u64,
    /// Exclusive loop end frame (`start_frame < end_frame <= total_frames`).
    pub end_frame: u64,
}

/// Distance attenuation curve model evaluated over `[min_distance, max_distance]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AttenuationCurve {
    /// Physical inverse-distance rolloff with smooth fade to zero at `max_distance`
    /// (matches `aether_core::game_audio::distance_attenuation`).
    #[default]
    InverseDistance,
    /// Linear rolloff from `1.0` at `min_distance` to `0.0` at `max_distance`.
    Linear,
    /// Logarithmic (perceptually dB-linear) rolloff from `0 dB` to `-60 dB` then zero.
    Logarithmic,
    /// Power-law rolloff `(1 - t)^power`.
    Exponential {
        /// Positive shape exponent (e.g. `2.0`).
        power: f32,
    },
    /// Designer-authored custom curve mapping normalized distance `t in [0, 1]` to linear gain `[0, 1]`.
    Custom {
        /// Piecewise curve with `x in [0.0, 1.0]` and `y in [0.0, 1.0]`.
        curve: Curve,
    },
}

impl AttenuationCurve {
    /// Evaluate linear distance attenuation in `[0.0, 1.0]`.
    pub fn eval(&self, distance_m: f32, min_distance: f32, max_distance: f32) -> f32 {
        if !distance_m.is_finite() || !min_distance.is_finite() || !max_distance.is_finite() {
            return 0.0;
        }
        let min_d = min_distance.max(0.01);
        let max_d = max_distance.max(min_d + 0.01);
        if distance_m <= min_d {
            return match self {
                Self::Custom { curve } => curve.eval(0.0).clamp(0.0, 1.0),
                _ => 1.0,
            };
        }
        if distance_m >= max_d {
            return match self {
                Self::Custom { curve } => curve.eval(1.0).clamp(0.0, 1.0),
                _ => 0.0,
            };
        }
        let t = ((distance_m - min_d) / (max_d - min_d)).clamp(0.0, 1.0);
        match self {
            Self::InverseDistance => {
                let rolloff = min_d / distance_m;
                let fade = (1.0 - t * t).max(0.0);
                (rolloff * fade).clamp(0.0, 1.0)
            }
            Self::Linear => (1.0 - t).clamp(0.0, 1.0),
            Self::Logarithmic => {
                // Smooth perceptual decay from 0 dB down to -60 dB with smooth tail to 0.
                let db = -60.0 * t;
                let tail = (1.0 - t).min(0.05) / 0.05;
                (db_to_linear(db) * tail).clamp(0.0, 1.0)
            }
            Self::Exponential { power } => {
                let p = if power.is_finite() && *power > 0.0 {
                    *power
                } else {
                    2.0
                };
                (1.0 - t).powf(p).clamp(0.0, 1.0)
            }
            Self::Custom { curve } => curve.eval(t).clamp(0.0, 1.0),
        }
    }
}

/// 3D spatialization, spread, distance attenuation, and geometry occlusion parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpatialSettings {
    /// When `false`, plays as 2D non-spatialized audio (e.g. UI, music, narrator).
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Inner reference distance in meters where gain remains at unity (`0 dB`).
    #[serde(default = "default_min_distance")]
    pub min_distance: f32,
    /// Outer cutoff distance in meters where attenuation reaches zero.
    #[serde(default = "default_max_distance")]
    pub max_distance: f32,
    /// Angular stereo/multichannel spread in degrees (`0.0` = point source, `360.0` = omnidirectional).
    #[serde(default)]
    pub spread_deg: f32,
    /// Whether raycast geometry occlusion applies attenuation & low-pass muffling.
    #[serde(default = "default_true")]
    pub occlusion_enabled: bool,
    /// Maximum occlusion loss in dB applied when fully blocked by geometry.
    #[serde(default = "default_occlusion_max_db")]
    pub occlusion_max_db: f32,
    /// Low-pass filter cutoff frequency in Hz at full occlusion.
    #[serde(default = "default_occlusion_lpf_hz")]
    pub occlusion_lpf_hz: f32,
    /// Doppler pitch shift multiplier (`0.0` disables Doppler; `1.0` is physically accurate).
    #[serde(default = "default_doppler_scale")]
    pub doppler_scale: f32,
    /// Distance rolloff curve.
    #[serde(default)]
    pub attenuation_curve: AttenuationCurve,
}

impl Default for SpatialSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            min_distance: default_min_distance(),
            max_distance: default_max_distance(),
            spread_deg: 0.0,
            occlusion_enabled: true,
            occlusion_max_db: default_occlusion_max_db(),
            occlusion_lpf_hz: default_occlusion_lpf_hz(),
            doppler_scale: default_doppler_scale(),
            attenuation_curve: AttenuationCurve::InverseDistance,
        }
    }
}

impl SpatialSettings {
    /// Non-spatial 2D preset (UI, music, HUD).
    pub fn non_spatial() -> Self {
        Self {
            enabled: false,
            occlusion_enabled: false,
            doppler_scale: 0.0,
            ..Self::default()
        }
    }

    /// Evaluate linear distance attenuation in `[0.0, 1.0]`. Returns `1.0` when 2D.
    pub fn attenuation_at(&self, distance_m: f32) -> f32 {
        if !self.enabled {
            1.0
        } else {
            self.attenuation_curve
                .eval(distance_m, self.min_distance, self.max_distance)
        }
    }

    /// Evaluate distance attenuation in dB (clamped at [`SILENCE_FLOOR_DB`]).
    pub fn attenuation_db_at(&self, distance_m: f32) -> f32 {
        let lin = self.attenuation_at(distance_m);
        if lin <= 0.0 {
            SILENCE_FLOOR_DB
        } else {
            linear_to_db(lin)
        }
    }

    /// Panning focus factor in `[0.0, 1.0]` derived from `spread_deg` (`0° -> 1.0`, `360° -> 0.0`).
    pub fn spread_pan_focus(&self) -> f32 {
        1.0 - (self.spread_deg.clamp(0.0, 360.0) / 360.0)
    }
}

/// Reusable named spatialization/attenuation preset shared by multiple sounds (Wwise ShareSet).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttenuationProfile {
    /// Unique profile id (e.g. `"att_weapon_rifle"`, `"att_footstep_near"`).
    pub id: String,
    /// Spatialization and attenuation curve parameters.
    pub spatial: SpatialSettings,
}

/// Scope over which per-sound concurrency limits (`max_instances`) are enforced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitScope {
    /// Cap applies across all emitters in the world.
    #[default]
    Global,
    /// Cap applies independently to each game-object emitter id.
    PerEmitter,
}

/// Policy chosen when a voice limit (per-sound, per-bus, or global) is reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StealBehavior {
    /// Displace the oldest active voice.
    KillOldest,
    /// Displace the quietest (lowest attenuated dB) active voice.
    KillQuietest,
    /// Displace the lowest effective-priority active voice (tie-break: quietest, then oldest).
    #[default]
    KillLowestPriority,
    /// Displace the farthest active voice from the listener.
    KillFarthest,
    /// Refuse the incoming voice instead of stealing an existing one.
    RejectNew,
}

/// Behavior when a voice falls below audibility threshold or is displaced by voice limiting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VirtualVoiceBehavior {
    /// Demote to virtual and keep advancing its playhead silently so it resumes in-sync.
    #[default]
    ContinueVirtual,
    /// Demote to virtual while paused; restart from the beginning when promoted back to real.
    RestartOnReal,
    /// Terminate immediately instead of tracking as a virtual voice.
    Kill,
    /// Never virtualize below threshold (still subject to hard voice cap unless `protected`).
    KeepReal,
}

/// Voice prioritization, concurrency limiting, stealing, and virtual-voice policy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRules {
    /// Base playback priority in `0..=100` (higher = more important; 100 = critical).
    #[serde(default = "default_priority")]
    pub priority: u8,
    /// Protected voices cannot be stolen by non-protected voices (e.g. critical VO / player fire).
    #[serde(default)]
    pub protected: bool,
    /// Priority adjustment applied linearly with distance up to `max_distance` (typically negative).
    #[serde(default = "default_priority_distance_offset")]
    pub priority_distance_offset: f32,
    /// Optional per-sound concurrency cap.
    #[serde(default)]
    pub max_instances: Option<u32>,
    /// Whether `max_instances` applies globally or per emitter.
    #[serde(default)]
    pub limit_scope: LimitScope,
    /// Victim selection policy when concurrency or pool caps are hit.
    #[serde(default)]
    pub steal_behavior: StealBehavior,
    /// What happens when this voice is below threshold or displaced from a real voice slot.
    #[serde(default)]
    pub virtual_voice_behavior: VirtualVoiceBehavior,
    /// Audibility threshold in dB below which this voice may virtualize (default `-60.0 dB`).
    #[serde(default = "default_below_threshold_db")]
    pub below_threshold_db: f32,
}

impl Default for VoiceRules {
    fn default() -> Self {
        Self {
            priority: default_priority(),
            protected: false,
            priority_distance_offset: default_priority_distance_offset(),
            max_instances: None,
            limit_scope: LimitScope::Global,
            steal_behavior: StealBehavior::KillLowestPriority,
            virtual_voice_behavior: VirtualVoiceBehavior::ContinueVirtual,
            below_threshold_db: default_below_threshold_db(),
        }
    }
}

/// Leaf sound definition referencing an audio asset on disk/pak.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundAssetDef {
    /// Unique sound identifier within the bank.
    pub id: String,
    /// Project-relative path to the source/cooked audio file (e.g. `"audio/sfx/rifle_01.wav"`).
    pub asset_path: String,
    /// Target mix bus id (e.g. `"sfx"`, `"music"`, `"voice"`, `"ambience"`, `"ui"`).
    #[serde(default = "default_bus")]
    pub bus: String,
    /// Asset sample rate in Hz (default `48_000`).
    #[serde(default = "default_sample_rate")]
    pub sample_rate_hz: u32,
    /// Optional total frame count of the audio asset (enables exact loop-point & duration validation).
    #[serde(default)]
    pub total_frames: Option<u64>,
    /// Channel count (`1` = mono, `2` = stereo, etc.).
    #[serde(default = "default_channels")]
    pub channels: u8,
    /// Base makeup/trim volume in dB.
    #[serde(default)]
    pub volume_db: f32,
    /// Per-trigger volume randomization offset in dB.
    #[serde(default)]
    pub volume_random_db: RangeF32,
    /// Base pitch offset in semitones.
    #[serde(default)]
    pub pitch_semitones: f32,
    /// Per-trigger pitch randomization offset in semitones.
    #[serde(default)]
    pub pitch_random_semitones: RangeF32,
    /// Optional loop region metadata.
    #[serde(default)]
    pub loop_points: Option<LoopPoints>,
    /// Memory residency vs. streaming policy.
    #[serde(default)]
    pub streaming: StreamingMode,
    /// Optional named [`AttenuationProfile`] id.
    #[serde(default)]
    pub attenuation_profile: Option<String>,
    /// Optional inline spatialization override (takes precedence over `attenuation_profile`).
    #[serde(default)]
    pub spatial: Option<SpatialSettings>,
    /// Voice priority, concurrency, and virtual-voice policy.
    #[serde(default)]
    pub voice_rules: VoiceRules,
    /// Optional pre-measured integrated loudness in LUFS for loudness compliance auditing.
    #[serde(default)]
    pub loudness_lufs: Option<f32>,
    /// Optional pre-measured true peak in dBTP for loudness compliance auditing.
    #[serde(default)]
    pub true_peak_dbtp: Option<f32>,
}

impl SoundAssetDef {
    /// Asset playback duration in seconds, if `total_frames` and `sample_rate_hz` are set.
    pub fn duration_s(&self) -> Option<f64> {
        let frames = self.total_frames?;
        if self.sample_rate_hz == 0 {
            None
        } else {
            Some(frames as f64 / f64::from(self.sample_rate_hz))
        }
    }

    /// Whether this sound is configured to loop.
    pub fn is_looping(&self) -> bool {
        self.loop_points.is_some_and(|lp| lp.enabled)
    }
}

/// Typed reference to either a leaf [`SoundAssetDef`] or a nested [`ContainerDef`].
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum NodeRef {
    /// Reference to a leaf sound id.
    Sound(String),
    /// Reference to a container id.
    Container(String),
}

impl NodeRef {
    /// Construct a sound reference.
    pub fn sound(id: impl Into<String>) -> Self {
        Self::Sound(id.into())
    }

    /// Construct a container reference.
    pub fn container(id: impl Into<String>) -> Self {
        Self::Container(id.into())
    }

    /// Underlying target id string.
    pub fn id(&self) -> &str {
        match self {
            Self::Sound(id) | Self::Container(id) => id,
        }
    }
}

/// One weighted variation inside a [`ContainerKind::Random`] container.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightedChild {
    /// Referenced sound or nested container.
    pub target: NodeRef,
    /// Relative selection weight (`> 0.0` to be selectable).
    #[serde(default = "default_weight")]
    pub weight: f32,
    /// Additional gain offset in dB when this variation is selected.
    #[serde(default)]
    pub volume_offset_db: f32,
    /// Additional pitch offset in semitones when this variation is selected.
    #[serde(default)]
    pub pitch_offset_semitones: f32,
}

/// One ordered step inside a [`ContainerKind::Sequence`] container.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SequenceChild {
    /// Referenced sound or nested container.
    pub target: NodeRef,
    /// Optional playback delay offset in seconds.
    #[serde(default)]
    pub delay_s: f64,
    /// Additional gain offset in dB for this step.
    #[serde(default)]
    pub volume_offset_db: f32,
    /// Additional pitch offset in semitones for this step.
    #[serde(default)]
    pub pitch_offset_semitones: f32,
}

/// Stepping rule for a [`ContainerKind::Sequence`] container.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceMode {
    /// Wraps around to step `0` after the final child.
    #[default]
    AdvanceLoop,
    /// Stays on the final child once reached.
    AdvanceClamp,
    /// Reverses direction at both ends (`0, 1, 2, 1, 0, ...`).
    PingPong,
}

/// One parameter-driven layer inside a [`ContainerKind::Blend`] container.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BlendTrack {
    /// Referenced sound or nested container.
    pub target: NodeRef,
    /// Curve mapping the blend RTPC parameter value to linear gain in `[0.0, 1.0]`.
    pub gain_curve: Curve,
    /// Additional static gain offset in dB.
    #[serde(default)]
    pub volume_offset_db: f32,
    /// Additional static pitch offset in semitones.
    #[serde(default)]
    pub pitch_offset_semitones: f32,
}

/// Container semantics matching Wwise/FMOD authoring hierarchies.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ContainerKind {
    /// Weighted random variation picker with optional avoid-repeat history window.
    Random {
        /// Weighted child variations.
        children: Vec<WeightedChild>,
        /// Number of immediately preceding picks to exclude (shuffle-bag anti-repetition).
        #[serde(default)]
        avoid_repeat_count: usize,
    },
    /// Deterministic ordered step playlist.
    Sequence {
        /// Ordered sequence children.
        children: Vec<SequenceChild>,
        /// Wrap/clamp/ping-pong progression mode.
        #[serde(default)]
        mode: SequenceMode,
        /// Optional idle timeout in seconds after which the sequence resets to index 0.
        #[serde(default)]
        reset_after_s: Option<f64>,
    },
    /// Context-driven router selecting one child based on a named game switch (e.g. `"surface"`).
    Switch {
        /// Switch group name queried in the runtime context.
        switch_group: String,
        /// Mapping from switch value (e.g. `"metal"`, `"concrete"`) to child node.
        branches: BTreeMap<String, NodeRef>,
        /// Fallback child when the switch group is unset or has an unmapped value.
        #[serde(default)]
        default_target: Option<NodeRef>,
    },
    /// Simultaneous multi-layer crossfade driven by a continuous RTPC parameter (e.g. RPM / wind).
    Blend {
        /// RTPC parameter name queried in the runtime context.
        parameter: String,
        /// Default parameter value when unset.
        #[serde(default)]
        default_value: f32,
        /// Blended child layers evaluated simultaneously.
        tracks: Vec<BlendTrack>,
    },
}

/// Named audio container grouping sounds and/or child containers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ContainerDef {
    /// Unique container identifier within the bank.
    pub id: String,
    /// Optional bus override applied to resolved children unless overridden deeper.
    #[serde(default)]
    pub bus_override: Option<String>,
    /// Container-level gain offset in dB.
    #[serde(default)]
    pub volume_db: f32,
    /// Container-level per-trigger volume randomization range in dB.
    #[serde(default)]
    pub volume_random_db: RangeF32,
    /// Container-level pitch offset in semitones.
    #[serde(default)]
    pub pitch_semitones: f32,
    /// Container-level per-trigger pitch randomization range in semitones.
    #[serde(default)]
    pub pitch_random_semitones: RangeF32,
    /// Optional voice-rule override inherited by children.
    #[serde(default)]
    pub voice_rules_override: Option<VoiceRules>,
    /// Container behavior and child definitions.
    pub kind: ContainerKind,
}

/// Target selector for an [`EventAction::Stop`] action.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "scope", content = "id", rename_all = "snake_case")]
pub enum StopTarget {
    /// Stop all playing voices in the runtime.
    All,
    /// Stop all voices routed to a specific bus id.
    Bus(String),
    /// Stop all instances of a specific sound id.
    Sound(String),
    /// Stop all voices spawned by a specific event id.
    Event(String),
}

/// Single deterministic action executed when a game audio [`EventDef`] fires.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum EventAction {
    /// Resolve and play a sound or container.
    Play {
        /// Sound or container to resolve.
        target: NodeRef,
        /// Start delay in seconds.
        #[serde(default)]
        delay_s: f64,
        /// Fade-in duration in seconds.
        #[serde(default)]
        fade_in_s: f64,
        /// Optional bus override.
        #[serde(default)]
        bus_override: Option<String>,
        /// Additional volume offset in dB.
        #[serde(default)]
        volume_offset_db: f32,
        /// Additional pitch offset in semitones.
        #[serde(default)]
        pitch_offset_semitones: f32,
    },
    /// Stop matching voices with an optional fade-out.
    Stop {
        /// Scope of voices to stop.
        target: StopTarget,
        /// Fade-out duration in seconds.
        #[serde(default)]
        fade_out_s: f64,
    },
    /// Update a named switch group value.
    SetSwitch {
        /// Switch group name.
        group: String,
        /// New switch value.
        value: String,
    },
    /// Update a named RTPC parameter value.
    SetRtpc {
        /// Parameter name.
        parameter: String,
        /// New value.
        value: f32,
    },
    /// Activate a mix bus snapshot with an optional transition time override.
    SetMixSnapshot {
        /// Target snapshot id.
        snapshot: String,
        /// Optional transition duration override in seconds.
        #[serde(default)]
        transition_s: Option<f64>,
    },
    /// Request a state transition on the adaptive music system.
    SetMusicState {
        /// Target music state id.
        state: String,
    },
    /// Trigger a musical stinger on the adaptive music system.
    TriggerStinger {
        /// Stinger id.
        stinger: String,
    },
}

/// Gameplay-facing audio event (Wwise Event / FMOD Event entry point).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventDef {
    /// Unique event identifier (e.g. `"evt_footstep"`, `"evt_rifle_fire"`).
    pub id: String,
    /// Minimum retrigger interval in seconds (`0.0` disables cooldown).
    #[serde(default)]
    pub cooldown_s: f64,
    /// Trigger probability in `[0.0, 1.0]` (default `1.0`).
    #[serde(default = "default_probability")]
    pub probability: f32,
    /// Ordered list of actions executed when triggered.
    pub actions: Vec<EventAction>,
}

/// Root versioned JSON manifest describing a sound bank.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoundBankManifest {
    /// Wire schema identifier (`"aether.soundbank.v1"`).
    #[serde(default = "default_schema")]
    pub schema: String,
    /// Numeric schema version (`1`).
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Stable bank identifier (e.g. `"bnk_combat_core"`).
    pub id: String,
    /// Content revision number for dependency compatibility checks.
    #[serde(default = "default_bank_version")]
    pub version: u32,
    /// Human-readable bank title.
    #[serde(default)]
    pub name: String,
    /// Declared prerequisite banks that must be loaded before this bank.
    #[serde(default)]
    pub dependencies: Vec<BankDependency>,
    /// Optional voice-pool cap for this bank/project (defaults to [`DEFAULT_MAX_REAL_VOICES`]).
    #[serde(default)]
    pub max_voices: Option<usize>,
    /// Reusable spatialization/attenuation presets.
    #[serde(default)]
    pub attenuation_profiles: Vec<AttenuationProfile>,
    /// Leaf sound assets in this bank.
    #[serde(default)]
    pub sounds: Vec<SoundAssetDef>,
    /// Authoring containers (random, sequence, switch, blend).
    #[serde(default)]
    pub containers: Vec<ContainerDef>,
    /// Gameplay-triggered audio events.
    #[serde(default)]
    pub events: Vec<EventDef>,
    /// Optional embedded mix bus graph definition.
    #[serde(default)]
    pub bus_graph: Option<MixBusGraph>,
}

impl SoundBankManifest {
    /// Create a minimal valid empty manifest.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            schema: SOUNDBANK_SCHEMA.to_string(),
            schema_version: SOUNDBANK_SCHEMA_VERSION,
            id: id.into(),
            version: 1,
            name: name.into(),
            dependencies: Vec::new(),
            max_voices: Some(DEFAULT_MAX_REAL_VOICES),
            attenuation_profiles: Vec::new(),
            sounds: Vec::new(),
            containers: Vec::new(),
            events: Vec::new(),
            bus_graph: None,
        }
    }

    /// Deserialize a manifest from JSON text.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serialize this manifest to pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Look up a leaf sound by id.
    pub fn sound(&self, id: &str) -> Option<&SoundAssetDef> {
        self.sounds.iter().find(|s| s.id == id)
    }

    /// Look up a container by id.
    pub fn container(&self, id: &str) -> Option<&ContainerDef> {
        self.containers.iter().find(|c| c.id == id)
    }

    /// Look up an event by id.
    pub fn event(&self, id: &str) -> Option<&EventDef> {
        self.events.iter().find(|e| e.id == id)
    }

    /// Look up a named attenuation profile by id.
    pub fn attenuation_profile(&self, id: &str) -> Option<&AttenuationProfile> {
        self.attenuation_profiles.iter().find(|p| p.id == id)
    }

    /// Resolve effective [`SpatialSettings`] for a sound (inline > named profile > default).
    pub fn resolve_spatial(&self, sound: &SoundAssetDef) -> SpatialSettings {
        if let Some(inline) = &sound.spatial {
            return inline.clone();
        }
        if let Some(profile_id) = &sound.attenuation_profile {
            if let Some(profile) = self.attenuation_profile(profile_id) {
                return profile.spatial.clone();
            }
        }
        SpatialSettings::default()
    }
}
