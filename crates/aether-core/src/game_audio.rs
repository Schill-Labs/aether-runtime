//! Game audio: the game-thread front of the engine's single mixer.
//!
//! One [`mixer::AudioMixer`] owns every DSP stage (voices, spatialisation, the bus graph, effects,
//! modulation, the musical clock and procedural graphs) and runs lock-free on the audio thread.
//! [`GameAudioRuntime`] is the façade gameplay code talks to: it keeps the clip library, parameter
//! names and bus layout, and feeds the mixer through wait-free queues. The mixer is hosted locally
//! for offline rendering and tests, or detached to the output device with [`GameAudioRuntime::take_mixer`].
//!
//! Content plays by clip name from the [`clip::ClipLibrary`] (imported WAV/FLAC/Ogg/Opus from the
//! shipped pak, or the named built-in presets). An unknown clip is a reported error, never a
//! substitute sound.

pub mod analysis;
pub mod bus;
pub mod clip;
pub mod dsp;
pub mod cue;
pub mod meta_program;
pub mod mixer;
pub mod modulation;
pub mod occlusion;
pub mod soundscape;
pub mod spatial;
pub mod spsc;
pub mod voice;

use crate::acoustics::{AcousticRaycaster, PhysicsAcousticRaycaster};
use crate::audio::{synth_sfx, AudioListener, SfxPreset};
use crate::metasounds::MetaSoundGraph;
use crate::physics::PhysicsWorld;
use crate::physics_parry::ParryPhysicsWorld;
use crate::world_doc::UnifiedScene;
use bus::{BusGraphDesc, CompiledBusGraph, REVERB_BUS};
use clip::{AudioError, ClipAsset, ClipData, ClipLibrary};
use cue::{AudioProject, CueState, SoundCue};
use occlusion::OcclusionConfig;
use glam::Vec3;
use meta_program::{MetaInstance, MetaProgram};
use mixer::{
    AudioMixer, Command, ConcurrencyRule, DuckRt, Event, ListenerState, MixerConfig, MixerHandle, PlayParams,
    Quantize, StemDef, StreamSource, VoiceSource, VoiceUpdate,
};
use modulation::{Binding, BindingDesc, ModTarget, ParamTable, TargetDesc};
use serde::{Deserialize, Serialize};
use spatial::{AttenuationProfile, CustomCurve};
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::sync::Arc;

/// What a sound-occlusion ray hit: a specific body (so per-body wall loss applies) or
/// geometry seen only by the soft grazing check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OcclusionHit {
    Body(u32),
    Soft,
}

/// Any physics world sound occlusion can trace against.
pub trait OcclusionWorld {
    fn occlusion_hit(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<OcclusionHit>;
}

impl OcclusionWorld for PhysicsWorld {
    fn occlusion_hit(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<OcclusionHit> {
        if let Some(hit) =
            self.raycast_filtered(origin.to_array(), dir.to_array(), max_dist, 1e-4, true)
        {
            return Some(OcclusionHit::Body(hit.body_id));
        }
        PhysicsAcousticRaycaster::from_physics(self)
            .cast_ray(origin, dir, max_dist)
            .map(|_| OcclusionHit::Soft)
    }
}

impl OcclusionWorld for ParryPhysicsWorld {
    fn occlusion_hit(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<OcclusionHit> {
        self.raycast(origin.to_array(), dir.to_array(), max_dist)
            .ok()
            .flatten()
            .map(|hit| OcclusionHit::Body(hit.body_id))
    }
}

pub const DEFAULT_MAX_AUDIO_VOICES: usize = 64;
pub const SILENCE_FLOOR_DB: f32 = -96.0;
pub const DEFAULT_WALL_OCCLUSION_DB: f32 = 18.0;

#[inline]
pub fn db_to_linear(db: f32) -> f32 {
    if !db.is_finite() || db <= SILENCE_FLOOR_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

#[inline]
pub fn linear_to_db(lin: f32) -> f32 {
    if !lin.is_finite() || lin <= 1e-5 {
        SILENCE_FLOOR_DB
    } else {
        20.0 * lin.log10()
    }
}


// ============================================================================
// Mix Buses, Data-Driven Mixer Config & Time-Based Ducking
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioBusId {
    Master = 0,
    Voice = 1,
    Player = 2,
    Sfx = 3,
    World = 4,
    Ambience = 5,
    Music = 6,
    Ui = 7,
}

impl AudioBusId {
    pub const COUNT: usize = 8;

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "master" => Some(Self::Master),
            "voice" | "dialogue" => Some(Self::Voice),
            "player" => Some(Self::Player),
            "sfx" => Some(Self::Sfx),
            "world" => Some(Self::World),
            "ambience" | "ambient" => Some(Self::Ambience),
            "music" => Some(Self::Music),
            "ui" | "interface" => Some(Self::Ui),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DuckRule {
    pub trigger_bus: AudioBusId,
    pub target_bus: AudioBusId,
    /// Attenuation in dB (negative, e.g. `-6.0`).
    pub duck_db: f32,
    pub threshold_rms: f32,
    /// Exponential attack time constant in seconds.
    pub attack_s: f32,
    /// Exponential release time constant in seconds.
    pub release_s: f32,
}

fn default_max_real_voices() -> usize {
    DEFAULT_MAX_AUDIO_VOICES
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioMixerConfig {
    pub max_voices: usize,
    pub max_priority_level: u8,
    pub protected_priority_max: u8,
    /// Voices mixed at once; the rest are virtualised (tracked, not rendered).
    #[serde(default = "default_max_real_voices")]
    pub max_real_voices: usize,
    pub default_wall_loss_db: f32,
    pub default_bus_gains_db: [f32; AudioBusId::COUNT],
    pub duck_rules: Vec<DuckRule>,
}

impl Default for AudioMixerConfig {
    fn default() -> Self {
        let mut gains = [0.0f32; AudioBusId::COUNT];
        gains[AudioBusId::Ambience as usize] = -6.0;
        gains[AudioBusId::Music as usize] = -6.0;
        gains[AudioBusId::Ui as usize] = -3.0;
        Self {
            max_voices: DEFAULT_MAX_AUDIO_VOICES,
            max_priority_level: 5,
            protected_priority_max: 2,
            max_real_voices: DEFAULT_MAX_AUDIO_VOICES,
            default_wall_loss_db: DEFAULT_WALL_OCCLUSION_DB,
            default_bus_gains_db: gains,
            duck_rules: vec![
                DuckRule {
                    trigger_bus: AudioBusId::Voice,
                    target_bus: AudioBusId::Music,
                    duck_db: -6.0,
                    threshold_rms: 0.02,
                    attack_s: 0.04,
                    release_s: 0.25,
                },
                DuckRule {
                    trigger_bus: AudioBusId::Voice,
                    target_bus: AudioBusId::Ambience,
                    duck_db: -4.0,
                    threshold_rms: 0.02,
                    attack_s: 0.05,
                    release_s: 0.25,
                },
                DuckRule {
                    trigger_bus: AudioBusId::Sfx,
                    target_bus: AudioBusId::Ambience,
                    duck_db: -2.5,
                    threshold_rms: 0.05,
                    attack_s: 0.04,
                    release_s: 0.20,
                },
            ],
        }
    }
}

#[derive(Clone, Debug)]
pub struct BusState {
    pub gain_db: f32,
    pub muted: bool,
    pub duck_linear: f32,
    pub last_rms: f32,
}

impl Default for BusState {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            muted: false,
            duck_linear: 1.0,
            last_rms: 0.0,
        }
    }
}

// ============================================================================
// Voices, Reverb Zones, Sound Pools & Streaming Music
// ============================================================================

/// Game-thread record of a live voice (the mixer owns the audio; this carries what gameplay,
/// occlusion and AI hearing need).
#[derive(Clone, Debug)]
pub struct SpatialVoice {
    pub id: u32,
    pub name: String,
    pub bus: AudioBusId,
    /// Priority 1 (highest, protected) ..= 9 (lowest).
    pub priority: u8,
    pub spatial: bool,
    pub position: [f32; 3],
    pub min_dist: f32,
    pub max_dist: f32,
    pub volume_linear: f32,
    pub base_db_spl: f32,
    pub pitch: f32,
    pub looping: bool,
    pub playing: bool,
    pub sample_rate: u32,
    /// Current occlusion attenuation in dB (0 = clear, 28 = wall, etc.).
    pub occlusion_db: f32,
    pub target_occlusion_db: f32,
    /// True while the mixer has virtualised the voice (tracked but not mixed).
    pub virtualized: bool,
    pub velocity: [f32; 3],
}

/// Simple play request (kept for existing callers). With `samples` empty the clip is looked up by
/// `name` in the clip library; with samples present they are played directly.
#[derive(Clone, Debug)]
pub struct PlaySoundRequest {
    pub name: String,
    pub bus: AudioBusId,
    pub priority: u8,
    pub spatial: bool,
    pub position: [f32; 3],
    pub min_dist: f32,
    pub max_dist: f32,
    pub volume_db: f32,
    pub base_db_spl: f32,
    pub pitch: f32,
    pub looping: bool,
    pub samples: Vec<f32>,
    pub sample_rate: u32,
}

impl PlaySoundRequest {
    pub fn spatial_preset(
        name: impl Into<String>,
        preset: SfxPreset,
        position: [f32; 3],
        bus: AudioBusId,
        sample_rate: u32,
    ) -> Self {
        Self {
            name: name.into(),
            bus,
            priority: 6,
            spatial: true,
            position,
            min_dist: 1.5,
            max_dist: 65.0,
            volume_db: 0.0,
            base_db_spl: 82.0,
            pitch: 1.0,
            looping: false,
            samples: synth_sfx(preset, sample_rate),
            sample_rate,
        }
    }
}

/// Full-featured play request: named clip, named bus, attenuation profile, quantised start.
#[derive(Clone, Debug)]
pub struct PlayRequest {
    pub clip: String,
    pub bus: String,
    pub priority: u8,
    /// Concurrency group (0 = none); limits are set with [`GameAudioRuntime::set_concurrency`].
    pub group: u16,
    /// Modulation tag: parameter bindings and `stop_tag` address voices by tag.
    pub tag: u16,
    pub looping: bool,
    pub volume_db: f32,
    pub pitch: f32,
    pub lowpass_hz: f32,
    pub spatial: bool,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: [f32; 3],
    pub profile: AttenuationProfile,
    pub start: Quantize,
    pub fade_in_s: f32,
    pub base_db_spl: f32,
    pub max_duration_s: f32,
}

impl Default for PlayRequest {
    fn default() -> Self {
        Self {
            clip: String::new(),
            bus: "sfx".into(),
            priority: 5,
            group: 0,
            tag: 0,
            looping: false,
            volume_db: 0.0,
            pitch: 1.0,
            lowpass_hz: 0.0,
            spatial: false,
            position: [0.0; 3],
            velocity: [0.0; 3],
            forward: [0.0, 0.0, 1.0],
            profile: AttenuationProfile::default(),
            start: Quantize::Immediate,
            fade_in_s: 0.0,
            base_db_spl: 80.0,
            max_duration_s: 0.0,
        }
    }
}

/// One stem of an authored music state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StemSpec {
    pub clip: String,
    pub bus: String,
    pub gain_db: f32,
    /// Intensity (0..1) at which this layer fades in; 0 = always on.
    pub min_intensity: f32,
    pub fade_width: f32,
}

/// Room-sized environment: the reverb bus tail and send level while the listener is inside.
#[derive(Clone, Debug)]
pub struct AcousticReverbZone {
    pub name: String,
    pub center: [f32; 3],
    pub radius: f32,
    pub rt60_s: f32,
    pub wet_mix: f32,
}

impl AcousticReverbZone {
    pub fn new(name: impl Into<String>, center: [f32; 3], radius: f32, rt60_s: f32, wet_mix: f32) -> Self {
        Self {
            name: name.into(),
            center,
            radius: radius.max(0.5),
            rt60_s: rt60_s.clamp(0.1, 6.0),
            wet_mix: wet_mix.clamp(0.0, 1.0),
        }
    }
}

#[derive(Clone, Debug)]
pub struct SoundPool {
    pub name: String,
    pub bus: AudioBusId,
    pub priority: u8,
    pub variants: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub pitch_jitter: f32,
    pub volume_jitter_db: f32,
    pub cooldown_s: f32,
    pub base_db_spl: f32,
    last_variant: Option<usize>,
    last_played_s: f64,
    rng_state: u32,
}

impl SoundPool {
    pub fn new(name: impl Into<String>, bus: AudioBusId, variants: Vec<Vec<f32>>, sample_rate: u32) -> Self {
        Self {
            name: name.into(),
            bus,
            priority: 6,
            variants,
            sample_rate: sample_rate.max(8_000),
            pitch_jitter: 0.06,
            volume_jitter_db: 1.5,
            cooldown_s: 0.05,
            base_db_spl: 78.0,
            last_variant: None,
            last_played_s: -10.0,
            rng_state: 0xA37E_9101,
        }
    }

    fn next_unit(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng_state >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn pick(&mut self, now_s: f64) -> Option<(Vec<f32>, f32, f32)> {
        if self.variants.is_empty() || (now_s - self.last_played_s) < f64::from(self.cooldown_s) {
            return None;
        }
        let n = self.variants.len();
        let mut idx = ((self.next_unit() * n as f32) as usize).min(n - 1);
        if n > 1 && Some(idx) == self.last_variant {
            idx = (idx + 1) % n;
        }
        self.last_variant = Some(idx);
        self.last_played_s = now_s;
        let pitch = (1.0 + (self.next_unit() * 2.0 - 1.0) * self.pitch_jitter).clamp(0.5, 2.0);
        let vol_db = (self.next_unit() * 2.0 - 1.0) * self.volume_jitter_db;
        Some((self.variants[idx].clone(), pitch, vol_db))
    }
}

/// Synthesize a smooth harmonic ambient music stem (mono f32) for zero-asset tests/demos.
pub fn synth_music_stem(fundamental_hz: f32, duration_s: f32, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate.max(8_000) as f32;
    let len = (sr * duration_s.max(0.25)) as usize;
    let mut out = Vec::with_capacity(len);
    for i in 0..len {
        let t = i as f32 / sr;
        let s = (TAU * fundamental_hz * t).sin() * 0.55
            + (TAU * fundamental_hz * 1.5 * t).sin() * 0.25
            + (TAU * fundamental_hz * 2.0 * t).sin() * 0.12;
        out.push(s * 0.45);
    }
    out
}

#[derive(Clone, Debug)]
pub struct MusicTrack {
    pub name: String,
    pub sample_rate: u32,
    pub samples_mono: Vec<f32>,
    pub cursor: f64,
    pub looping: bool,
}

impl MusicTrack {
    pub fn from_mono(name: impl Into<String>, samples_mono: Vec<f32>, sample_rate: u32) -> Self {
        Self { name: name.into(), sample_rate: sample_rate.max(8_000), samples_mono, cursor: 0.0, looping: true }
    }

    /// Decode WAV, Ogg Vorbis, Ogg Opus, or FLAC bytes into a music track.
    pub fn from_encoded_bytes(name: &str, bytes: &[u8], ext_hint: Option<&str>) -> Result<Self, String> {
        let clip = ClipData::from_encoded_bytes(name, bytes, ext_hint).map_err(|e| e.to_string())?;
        Ok(Self::from_mono(name, clip.to_mono(), clip.sample_rate))
    }
}

#[derive(Clone, Debug)]
enum MusicOp {
    Play(MusicTrack),
    Crossfade(MusicTrack, f32),
    Stop,
}

/// Two-deck music player facade. Requests are queued here and turned into looping mixer voices on
/// the music bus (equal start/stop fades) by [`GameAudioRuntime`] before each render.
#[derive(Clone, Debug, Default)]
pub struct StreamingMusicPlayer {
    pub current: Option<MusicTrack>,
    pub next: Option<MusicTrack>,
    pub crossfade_elapsed_s: f32,
    pub crossfade_duration_s: f32,
    pub paused: bool,
    ops: Vec<MusicOp>,
    voice_current: u32,
    voice_next: u32,
}

impl StreamingMusicPlayer {
    pub fn play(&mut self, track: MusicTrack) {
        self.ops.push(MusicOp::Play(track.clone()));
        self.current = Some(track);
        self.next = None;
        self.crossfade_elapsed_s = 0.0;
        self.crossfade_duration_s = 0.0;
        self.paused = false;
    }

    pub fn crossfade_to(&mut self, track: MusicTrack, duration_s: f32) {
        if self.current.is_none() || duration_s <= 0.01 {
            self.play(track);
            return;
        }
        let d = duration_s.max(0.05);
        self.ops.push(MusicOp::Crossfade(track.clone(), d));
        self.next = Some(track);
        self.crossfade_elapsed_s = 0.0;
        self.crossfade_duration_s = d;
        self.paused = false;
    }

    pub fn stop(&mut self) {
        self.ops.push(MusicOp::Stop);
        self.current = None;
        self.next = None;
        self.crossfade_elapsed_s = 0.0;
        self.crossfade_duration_s = 0.0;
    }

    pub fn crossfade_progress(&self) -> f32 {
        if self.next.is_none() || self.crossfade_duration_s <= 0.0 {
            0.0
        } else {
            (self.crossfade_elapsed_s / self.crossfade_duration_s).clamp(0.0, 1.0)
        }
    }
}

// ============================================================================
// AI Loudness Query Results
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudibleSourceReading {
    pub voice_id: u32,
    pub name: String,
    pub position: [f32; 3],
    pub distance_m: f32,
    pub base_db_spl: f32,
    pub distance_loss_db: f32,
    pub occlusion_db: f32,
    pub received_db_spl: f32,
    pub linear_amplitude: f32,
    pub occluded: bool,
    pub direction_to_source: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LoudnessReport {
    pub query_position: [f32; 3],
    pub total_db_spl: f32,
    pub linear_amplitude: f32,
    pub loudest_source_id: Option<u32>,
    pub sources: Vec<AudibleSourceReading>,
}

// ============================================================================
// Main GameAudioRuntime (game-thread façade over the single mixer)
// ============================================================================

/// Live view of one bus for tools and the sound editor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusReport {
    pub name: String,
    pub peak: f32,
    pub rms: f32,
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
    pub gain_reduction_db: f32,
    pub duck_gain: f32,
}

/// Snapshot of the whole audio system for the debug overlay / agent tool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioDebugReport {
    pub sample_rate: u32,
    pub active_voices: u32,
    pub real_voices: u32,
    pub virtual_voices: u32,
    pub mean_callback_us: f32,
    pub max_callback_us: f32,
    pub stream_underruns: u32,
    pub clips_loaded: usize,
    pub buses: Vec<BusReport>,
    pub params: Vec<(String, f32)>,
    pub voices: Vec<(u32, String, bool, bool)>,
    pub errors: Vec<String>,
}

const MAX_RECORDED_ERRORS: usize = 64;
const BEAT_LOG_CAP: usize = 256;

pub struct GameAudioRuntime {
    pub sample_rate: u32,
    pub config: AudioMixerConfig,
    pub listener: AudioListener,
    pub buses: [BusState; AudioBusId::COUNT],
    pub duck_rules: Vec<DuckRule>,
    pub voices: Vec<SpatialVoice>,
    pub reverb_zones: Vec<AcousticReverbZone>,
    pub pools: HashMap<String, SoundPool>,
    pub music: StreamingMusicPlayer,
    pub body_wall_loss_db: HashMap<u32, f32>,
    pub default_wall_loss_db: f32,
    /// Every clip playable by name (pak imports, project files, built-in presets).
    pub clips: ClipLibrary,
    /// Named gameplay parameters bound to DSP through [`GameAudioRuntime::add_binding`].
    pub params: ParamTable,
    /// Ray-fan and diffraction settings used by [`GameAudioRuntime::update_acoustics`].
    pub occlusion_config: OcclusionConfig,
    cues: HashMap<String, SoundCue>,
    cue_state: HashMap<String, CueState>,
    graphs: HashMap<String, MetaSoundGraph>,
    scape: soundscape::ScapeRuntime,
    project: AudioProject,
    bus_desc: BusGraphDesc,
    binding_descs: Vec<BindingDesc>,
    mixer: Option<AudioMixer>,
    handle: MixerHandle,
    next_voice_id: u32,
    sim_time_s: f64,
    synced_scene_entities: Vec<u32>,
    errors: Vec<AudioError>,
    beat_log: Vec<Event>,
    last_listener: Option<ListenerState>,
    active_zone: Option<usize>,
    mixer_rate: u32,
    capture_reader: Option<spsc::FloatReader>,
    capture_buf: Vec<f32>,
}

impl Default for GameAudioRuntime {
    fn default() -> Self {
        Self::new(48_000)
    }
}

/// Snapshot of spatial voice positions & wall-loss configuration for lock-free occlusion raycasting.
#[derive(Clone, Debug)]
pub struct OcclusionQueryBatch {
    pub listener_pos: Vec3,
    pub queries: Vec<(u32, [f32; 3])>,
    pub body_wall_loss_db: HashMap<u32, f32>,
    pub default_wall_loss_db: f32,
}

fn finite3(v: [f32; 3]) -> [f32; 3] {
    [
        if v[0].is_finite() { v[0] } else { 0.0 },
        if v[1].is_finite() { v[1] } else { 0.0 },
        if v[2].is_finite() { v[2] } else { 0.0 },
    ]
}

impl GameAudioRuntime {
    pub fn new(sample_rate: u32) -> Self {
        Self::with_config(sample_rate, AudioMixerConfig::default())
    }

    pub fn with_config(sample_rate: u32, config: AudioMixerConfig) -> Self {
        let sample_rate = sample_rate.max(8_000);
        let mut buses = std::array::from_fn(|_| BusState::default());
        let mut desc = BusGraphDesc::default_game_graph();
        for (i, &gain_db) in config.default_bus_gains_db.iter().enumerate() {
            let g = gain_db.clamp(SILENCE_FLOOR_DB, 12.0);
            buses[i].gain_db = g;
            desc.buses[i].gain_db = g;
        }
        let clips = ClipLibrary::with_builtin_presets(sample_rate);
        let graph = desc
            .compile(sample_rate as f32, &|_| None)
            .expect("the default bus layout is valid");
        let cap = config.max_voices.max(4);
        let mcfg = MixerConfig {
            sample_rate,
            max_voices: cap + 8,
            max_real_voices: config.max_real_voices.max(1).min(cap + 8),
            protected_priority_max: config.protected_priority_max,
            ..MixerConfig::default()
        };
        let (mixer, handle) = AudioMixer::new(mcfg, graph);
        let mut rt = Self {
            sample_rate,
            default_wall_loss_db: config.default_wall_loss_db.clamp(0.0, 72.0),
            duck_rules: config.duck_rules.clone(),
            config,
            listener: AudioListener::default(),
            buses,
            voices: Vec::with_capacity(cap),
            reverb_zones: Vec::new(),
            pools: HashMap::new(),
            music: StreamingMusicPlayer::default(),
            body_wall_loss_db: HashMap::new(),
            clips,
            params: ParamTable::new(),
            occlusion_config: OcclusionConfig::default(),
            cues: HashMap::new(),
            cue_state: HashMap::new(),
            graphs: HashMap::new(),
            scape: soundscape::ScapeRuntime::default(),
            project: AudioProject::default(),
            bus_desc: desc,
            binding_descs: Vec::new(),
            mixer: Some(mixer),
            handle,
            next_voice_id: 1,
            sim_time_s: 0.0,
            synced_scene_entities: Vec::new(),
            errors: Vec::new(),
            beat_log: Vec::new(),
            last_listener: None,
            active_zone: None,
            mixer_rate: sample_rate,
            capture_reader: None,
            capture_buf: Vec::new(),
        };
        rt.apply_duck_rules();
        rt.send(Command::SetReverbSendScale(0.5));
        rt
    }

    // ---- errors -------------------------------------------------------------------------------

    fn record_error(&mut self, e: AudioError) {
        if self.errors.iter().any(|x| x.to_string() == e.to_string()) {
            return;
        }
        if self.errors.len() >= MAX_RECORDED_ERRORS {
            self.errors.remove(0);
        }
        self.errors.push(e);
    }

    /// Errors collected since the last call (unknown clips, decode failures, full queues).
    pub fn take_errors(&mut self) -> Vec<AudioError> {
        std::mem::take(&mut self.errors)
    }

    pub fn errors(&self) -> &[AudioError] {
        &self.errors
    }

    fn send(&mut self, cmd: Command) -> bool {
        match self.handle.commands.push(cmd) {
            Ok(()) => true,
            Err(_) => {
                self.record_error(AudioError::QueueFull("command"));
                false
            }
        }
    }

    // ---- mixer hosting ------------------------------------------------------------------------

    /// Detach the mixer so the output device can run it on the audio thread. After this the
    /// runtime only controls it through the queues; `mix_stereo_into` produces silence.
    pub fn take_mixer(&mut self) -> Option<AudioMixer> {
        self.mixer.take()
    }

    pub fn is_detached(&self) -> bool {
        self.mixer.is_none()
    }

    /// Rate the DSP actually runs at (the device may differ from the requested rate).
    pub fn mixer_sample_rate(&self) -> u32 {
        self.mixer_rate
    }

    /// Rebuild the compiled bus graph for `sample_rate` (used when the device rate differs).
    pub fn compile_bus_graph(&self, sample_rate: u32) -> Option<CompiledBusGraph> {
        let clips = &self.clips;
        self.bus_desc.compile(sample_rate as f32, &|n| ir_from_library(clips, n)).ok()
    }

    /// Closure that recompiles the bus graph for another sample rate (handed to the device).
    pub fn device_rebuilder(&self) -> Box<dyn Fn(f32) -> Option<CompiledBusGraph> + Send> {
        let desc = self.bus_desc.clone();
        let clips = self.clips.clone();
        Box::new(move |sr| desc.compile(sr, &|n| ir_from_library(&clips, n)).ok())
    }

    /// Move the mixer onto an output device (WASAPI / WinMM / cpal, headless as the last resort).
    /// The runtime keeps controlling it through the queues; call [`tick`] every game frame.
    pub fn attach_device(
        &mut self,
        config: crate::audio_device::AudioDeviceConfig,
    ) -> Result<crate::audio_device::AudioOutputDevice, String> {
        let mixer = self.mixer.take().ok_or_else(|| "the audio mixer is already attached to a device".to_string())?;
        let rebuild = self.device_rebuilder();
        let dev = crate::audio_device::AudioOutputDevice::open_game_mixer(config, mixer, rebuild)?;
        self.mixer_rate = dev.sample_rate().max(8_000);
        Ok(dev)
    }

    pub fn bus_graph(&self) -> &BusGraphDesc {
        &self.bus_desc
    }

    // ---- bus control --------------------------------------------------------------------------

    pub fn bus_index(&self, bus: AudioBusId) -> u16 {
        bus as u16
    }

    pub fn bus_by_name(&self, name: &str) -> Result<u16, AudioError> {
        self.bus_desc
            .index_of(&name.trim().to_ascii_lowercase())
            .or_else(|| self.bus_desc.index_of(name))
            .map(|i| i as u16)
            .ok_or_else(|| AudioError::UnknownBus(name.to_string()))
    }

    pub fn set_bus_gain_db(&mut self, bus: AudioBusId, gain_db: f32) {
        if gain_db.is_finite() {
            let g = gain_db.clamp(SILENCE_FLOOR_DB, 12.0);
            self.buses[bus as usize].gain_db = g;
            self.bus_desc.buses[bus as usize].gain_db = g;
            self.send(Command::SetBusGainDb { bus: bus as u16, gain_db: g });
        }
    }

    pub fn set_bus_gain_db_by_name(&mut self, name: &str, gain_db: f32) -> Result<(), AudioError> {
        let i = self.bus_by_name(name)?;
        if usize::from(i) < AudioBusId::COUNT {
            let id = AudioBusId::from_name(name).unwrap_or(AudioBusId::Master);
            self.set_bus_gain_db(id, gain_db);
        } else if gain_db.is_finite() {
            self.bus_desc.buses[usize::from(i)].gain_db = gain_db.clamp(SILENCE_FLOOR_DB, 12.0);
            self.send(Command::SetBusGainDb { bus: i, gain_db: gain_db.clamp(SILENCE_FLOOR_DB, 12.0) });
        }
        Ok(())
    }

    pub fn set_bus_muted(&mut self, bus: AudioBusId, muted: bool) {
        self.buses[bus as usize].muted = muted;
        self.bus_desc.buses[bus as usize].muted = muted;
        self.send(Command::SetBusMuted { bus: bus as u16, muted });
    }

    /// Replace the bus graph (effects, sends, sidechains). The first eight buses must keep their
    /// [`AudioBusId`] names and the environment `reverb` bus must exist.
    pub fn set_bus_graph(&mut self, desc: BusGraphDesc) -> Result<(), AudioError> {
        desc.validate()?;
        let names = ["master", "voice", "player", "sfx", "world", "ambience", "music", "ui"];
        for (i, n) in names.iter().enumerate() {
            if desc.buses.get(i).map(|b| b.name.as_str()) != Some(*n) {
                return Err(AudioError::InvalidGraph(format!("bus {i} must be '{n}'")));
            }
        }
        if desc.index_of(REVERB_BUS).is_none() {
            return Err(AudioError::InvalidGraph("the graph needs a 'reverb' bus".into()));
        }
        let clips = &self.clips;
        let graph = desc.compile(self.mixer_rate as f32, &|n| ir_from_library(clips, n))?;
        for (i, b) in desc.buses.iter().take(AudioBusId::COUNT).enumerate() {
            self.buses[i].gain_db = b.gain_db;
            self.buses[i].muted = b.muted;
        }
        self.bus_desc = desc;
        if self.send(Command::SetBusGraph(Box::new(graph))) {
            self.apply_duck_rules();
            self.apply_bindings();
            Ok(())
        } else {
            Err(AudioError::QueueFull("command"))
        }
    }

    pub fn set_effect_param(&mut self, bus: &str, effect: u8, param: u8, value: f32) -> Result<(), AudioError> {
        let b = self.bus_by_name(bus)?;
        self.send(Command::SetEffectParam { bus: b, effect, param, value });
        Ok(())
    }

    /// Resolve and send the ducking rules (also re-run after [`set_bus_graph`]).
    pub fn apply_duck_rules(&mut self) {
        let rules: Vec<DuckRt> = self
            .duck_rules
            .iter()
            .map(|r| DuckRt {
                trigger: r.trigger_bus as u16,
                target: r.target_bus as u16,
                duck_gain: db_to_linear(r.duck_db),
                threshold_rms: r.threshold_rms,
                attack_s: r.attack_s,
                release_s: r.release_s,
            })
            .collect();
        self.send(Command::SetDuckRules(rules.into_boxed_slice()));
    }

    // ---- parameters and modulation ------------------------------------------------------------

    /// Set a named gameplay parameter (created on first use). Bindings translate it to DSP.
    pub fn set_param(&mut self, name: &str, value: f32) -> Result<(), AudioError> {
        let id = self.params.id(name)?;
        if value.is_finite() {
            self.params.set(id, value);
            self.send(Command::SetParam { id, value });
        }
        Ok(())
    }

    pub fn param(&self, name: &str) -> Option<f32> {
        self.params.get(name)
    }

    fn resolve_binding(&mut self, d: &BindingDesc) -> Result<Binding, AudioError> {
        let param = self.params.id(&d.param)?;
        let target = match &d.target {
            TargetDesc::BusGainDb { bus } => ModTarget::BusGainDb { bus: self.bus_by_name(bus)? },
            TargetDesc::EffectParam { bus, effect, param } => {
                ModTarget::EffectParam { bus: self.bus_by_name(bus)?, effect: *effect, param: *param }
            }
            TargetDesc::VoiceVolume { tag } => ModTarget::VoiceVolume { tag: *tag },
            TargetDesc::VoicePitch { tag } => ModTarget::VoicePitch { tag: *tag },
            TargetDesc::VoiceLowpassHz { tag } => ModTarget::VoiceLowpassHz { tag: *tag },
            TargetDesc::MetaInput { tag, input } => ModTarget::MetaInput { tag: *tag, input: *input },
            TargetDesc::ClockTempo => ModTarget::ClockTempo,
            TargetDesc::MusicIntensity => ModTarget::MusicIntensity,
        };
        let curve = if d.curve.len() >= 2 { CustomCurve::from_points(&d.curve) } else { CustomCurve::from_points(&[(0.0, 0.0), (1.0, 1.0)]) };
        Ok(Binding::new(param, target, curve, d.smoothing_s.max(0.0)))
    }

    /// Bind a named parameter to a bus gain, effect parameter, voice property, tempo or intensity.
    pub fn add_binding(&mut self, desc: BindingDesc) -> Result<(), AudioError> {
        self.resolve_binding(&desc)?;
        self.binding_descs.push(desc);
        self.apply_bindings();
        Ok(())
    }

    pub fn clear_bindings(&mut self) {
        self.binding_descs.clear();
        self.apply_bindings();
    }

    pub fn bindings(&self) -> &[BindingDesc] {
        &self.binding_descs
    }

    fn apply_bindings(&mut self) {
        let descs = self.binding_descs.clone();
        let mut out = Vec::with_capacity(descs.len());
        for d in &descs {
            match self.resolve_binding(d) {
                Ok(b) => out.push(b),
                Err(e) => self.record_error(e),
            }
        }
        self.send(Command::SetBindings(out.into_boxed_slice()));
    }

    // ---- clips --------------------------------------------------------------------------------

    /// Import encoded audio (WAV/FLAC/Ogg Vorbis/Opus bytes) under `name`. Long clips stream.
    pub fn import_clip(&mut self, name: &str, bytes: &[u8], ext_hint: Option<&str>) -> Result<ClipAsset, AudioError> {
        self.clips.import_encoded(name, bytes, ext_hint)
    }

    /// Import every `audio/*` entry of a pak; failures are returned and also recorded.
    pub fn import_pak_audio<'a>(&mut self, entries: impl IntoIterator<Item = (&'a str, &'a [u8])>) -> usize {
        let before = self.clips.len();
        let errs = self.clips.import_pak_audio(entries);
        for (_, e) in errs {
            self.record_error(e);
        }
        self.clips.len().saturating_sub(before)
    }

    pub fn register_clip(&mut self, clip: ClipData) -> Arc<ClipData> {
        self.clips.insert_pcm(clip)
    }

    // ---- voices -------------------------------------------------------------------------------

    fn alloc_id(&mut self) -> u32 {
        let id = self.next_voice_id;
        self.next_voice_id = self.next_voice_id.wrapping_add(1).max(1);
        id
    }

    fn source_for(&mut self, asset: &ClipAsset, looping: bool) -> Result<VoiceSource, AudioError> {
        match asset {
            ClipAsset::Pcm(c) => Ok(VoiceSource::Clip(c.clone())),
            ClipAsset::Streamed(s) => {
                let h = clip::spawn_stream(s, looping, 2.0)?;
                Ok(VoiceSource::Stream(Box::new(StreamSource::new(h))))
            }
        }
    }

    /// Make room in the voice table following the priority rules; returns false if the new voice
    /// cannot be admitted.
    fn admit(&mut self, priority: u8) -> bool {
        self.voices.retain(|v| v.playing);
        let max_voices = self.config.max_voices.max(4);
        if self.voices.len() < max_voices {
            return true;
        }
        let protected_max = self.config.protected_priority_max;
        let steal = self
            .voices
            .iter()
            .enumerate()
            .filter(|(_, v)| v.priority > protected_max)
            .max_by(|(_, a), (_, b)| a.priority.cmp(&b.priority).then_with(|| b.volume_linear.total_cmp(&a.volume_linear)))
            .map(|(i, _)| i)
            .or_else(|| {
                if priority <= protected_max {
                    self.voices.iter().position(|v| v.priority > priority)
                } else {
                    None
                }
            });
        match steal {
            Some(i) => {
                let v = self.voices.swap_remove(i);
                self.send(Command::Stop { id: v.id, fade_frames: 0 });
                true
            }
            None => false,
        }
    }

    /// Play a clip by name with the full parameter set. Returns the voice id.
    pub fn play(&mut self, req: PlayRequest) -> Result<u32, AudioError> {
        let asset = match self.clips.resolve(&req.clip) {
            Ok(a) => a,
            Err(e) => {
                self.record_error(e.clone());
                return Err(e);
            }
        };
        self.play_asset(&asset, req)
    }

    fn play_asset(&mut self, asset: &ClipAsset, req: PlayRequest) -> Result<u32, AudioError> {
        let bus = self.bus_by_name(&req.bus)?;
        let source = self.source_for(asset, req.looping)?;
        let max_prio = self.config.max_priority_level.max(1);
        let priority = req.priority.clamp(1, max_prio.max(req.priority.min(9)));
        if !self.admit(priority) {
            return Err(AudioError::QueueFull("voice table"));
        }
        let id = self.alloc_id();
        let mut p = PlayParams::new(id, source, bus);
        p.priority = priority;
        p.group = req.group;
        p.tag = req.tag;
        p.looping = req.looping;
        p.volume = db_to_linear(req.volume_db).clamp(0.0, 4.0);
        p.pitch = if req.pitch.is_finite() { req.pitch.clamp(0.25, 4.0) } else { 1.0 };
        p.lowpass_hz = if req.lowpass_hz.is_finite() { req.lowpass_hz.max(0.0) } else { 0.0 };
        p.spatial = req.spatial;
        let mut profile = req.profile;
        profile.min_dist = if profile.min_dist.is_finite() { profile.min_dist.max(0.1) } else { 1.0 };
        profile.max_dist = if profile.max_dist.is_finite() { profile.max_dist.max(profile.min_dist + 0.5) } else { 50.0 };
        p.profile = profile;
        p.position = finite3(req.position);
        p.velocity = finite3(req.velocity);
        p.forward = finite3(req.forward);
        p.start = req.start;
        p.fade_in_frames = (req.fade_in_s.max(0.0) * self.mixer_rate as f32) as u32;
        let env_bus = !matches!(AudioBusId::from_name(&req.bus), Some(AudioBusId::Music | AudioBusId::Ui | AudioBusId::Master));
        p.reverb_send = if env_bus && profile.reverb_send_db > -90.0 { db_to_linear(profile.reverb_send_db) } else { 0.0 };
        if req.max_duration_s > 0.0 {
            p.stop_after_frames = (req.max_duration_s * self.mixer_rate as f32) as u64;
        }
        let ok = self.send(Command::Play(p));
        if !ok {
            return Err(AudioError::QueueFull("command"));
        }
        self.voices.push(SpatialVoice {
            id,
            name: req.clip,
            bus: AudioBusId::from_name(&req.bus).unwrap_or(AudioBusId::World),
            priority,
            spatial: req.spatial,
            position: finite3(req.position),
            min_dist: profile.min_dist,
            max_dist: profile.max_dist,
            volume_linear: db_to_linear(req.volume_db).clamp(0.0, 4.0),
            base_db_spl: req.base_db_spl.clamp(0.0, 140.0),
            pitch: req.pitch.clamp(0.25, 4.0),
            looping: req.looping,
            playing: true,
            sample_rate: asset.sample_rate(),
            occlusion_db: 0.0,
            target_occlusion_db: 0.0,
            virtualized: false,
            velocity: finite3(req.velocity),
        });
        Ok(id)
    }

    /// Play with priority-based voice stealing governed by `self.config`. Returns 0 when the clip
    /// is unknown (the error is recorded; no substitute sound is played) or the voice is refused.
    pub fn play_sound_at(&mut self, req: PlaySoundRequest) -> u32 {
        let asset = if req.samples.is_empty() {
            match self.clips.resolve(&req.name) {
                Ok(a) => a,
                Err(e) => {
                    self.record_error(e);
                    return 0;
                }
            }
        } else {
            let mut c = ClipData::from_mono(req.name.clone(), req.samples.clone(), req.sample_rate.max(8_000));
            c.origin = clip::ClipOrigin::Generated;
            ClipAsset::Pcm(Arc::new(c))
        };
        let min_d = if req.min_dist.is_finite() { req.min_dist.max(0.1) } else { 1.0 };
        let max_d = if req.max_dist.is_finite() { req.max_dist.max(min_d + 0.5) } else { min_d + 50.0 };
        let mut profile = AttenuationProfile::new(min_d, max_d);
        profile.occlusion = true;
        let bus_name = BUS_NAMES[req.bus as usize];
        let pr = PlayRequest {
            clip: req.name,
            bus: bus_name.into(),
            priority: req.priority,
            looping: req.looping,
            volume_db: req.volume_db,
            pitch: req.pitch,
            spatial: req.spatial,
            position: req.position,
            profile,
            base_db_spl: req.base_db_spl,
            ..PlayRequest::default()
        };
        match self.play_asset(&asset, pr) {
            Ok(id) => id,
            Err(e) => {
                self.record_error(e);
                0
            }
        }
    }

    /// Play a named clip or preset in the world at `position` (the scene-emitter path).
    pub fn play_clip_at(&mut self, clip: &str, position: [f32; 3], bus: AudioBusId) -> Result<u32, AudioError> {
        self.play(PlayRequest {
            clip: clip.to_string(),
            bus: BUS_NAMES[bus as usize].into(),
            spatial: true,
            position,
            profile: AttenuationProfile::new(1.5, 65.0),
            ..PlayRequest::default()
        })
    }

    /// Sync audio emitter components from a [`UnifiedScene`] and start them. Emitters whose clip is
    /// not loaded are reported through [`take_errors`] and skipped.
    pub fn sync_scene_emitters(&mut self, scene: &UnifiedScene) -> usize {
        let mut started = 0usize;
        for ent in scene.entities.values() {
            let Some(a) = &ent.audio else { continue };
            let eid = u32::try_from(ent.id.0).unwrap_or(1);
            if self.synced_scene_entities.contains(&eid) {
                continue;
            }
            self.synced_scene_entities.push(eid);
            let pos = [ent.world_matrix[3][0], ent.world_matrix[3][1], ent.world_matrix[3][2]];
            let min_d = a.min_dist.max(0.1);
            let req = PlayRequest {
                clip: a.clip_or_preset.clone(),
                bus: "world".into(),
                priority: 6,
                looping: a.looping,
                volume_db: linear_to_db(a.volume.max(1e-4)),
                pitch: a.pitch.clamp(0.25, 4.0),
                spatial: true,
                position: pos,
                profile: AttenuationProfile::new(min_d, a.max_dist.max(min_d + 1.0)),
                base_db_spl: 82.0,
                ..PlayRequest::default()
            };
            match self.play(req) {
                Ok(_) => started += 1,
                Err(e) => {
                    if !self.errors.iter().any(|x| x.to_string() == e.to_string()) {
                        self.record_error(e);
                    }
                }
            }
        }
        started
    }

    pub fn register_pool(&mut self, pool: SoundPool) {
        self.pools.insert(pool.name.clone(), pool);
    }

    pub fn add_reverb_zone(&mut self, zone: AcousticReverbZone) {
        self.reverb_zones.push(zone);
    }

    pub fn set_body_wall_loss_db(&mut self, body_id: u32, wall_loss_db: f32) {
        if wall_loss_db.is_finite() {
            self.body_wall_loss_db.insert(body_id, wall_loss_db.clamp(0.0, 72.0));
        }
    }

    /// Trigger a registered one-shot pool by name at `position`.
    pub fn play_event(&mut self, pool_name: &str, position: [f32; 3]) -> Option<u32> {
        let now = self.sim_time_s;
        let (samples, pitch, vol_db, bus, priority, sr, base_spl) = {
            let pool = self.pools.get_mut(pool_name)?;
            let (samples, pitch, vol_db) = pool.pick(now)?;
            (samples, pitch, vol_db, pool.bus, pool.priority, pool.sample_rate, pool.base_db_spl)
        };
        Some(self.play_sound_at(PlaySoundRequest {
            name: pool_name.to_string(),
            bus,
            priority,
            spatial: true,
            position,
            min_dist: 1.5,
            max_dist: 65.0,
            volume_db: vol_db,
            base_db_spl: base_spl,
            pitch,
            looping: false,
            samples,
            sample_rate: sr,
        }))
    }

    pub fn stop_voice(&mut self, id: u32) -> bool {
        if let Some(i) = self.voices.iter().position(|v| v.id == id) {
            self.voices.swap_remove(i);
            self.send(Command::Stop { id, fade_frames: 96 });
            true
        } else {
            false
        }
    }

    pub fn stop_voice_fade(&mut self, id: u32, fade_s: f32) {
        let frames = (fade_s.max(0.0) * self.mixer_rate as f32) as u32;
        self.send(Command::Stop { id, fade_frames: frames });
    }

    pub fn stop_tag(&mut self, tag: u16, fade_s: f32) {
        let frames = (fade_s.max(0.0) * self.mixer_rate as f32) as u32;
        self.send(Command::StopTag { tag, fade_frames: frames });
    }

    /// Live volume / pitch / low-pass change on one voice.
    pub fn set_voice(&mut self, id: u32, volume_db: f32, pitch: f32, lowpass_hz: f32) {
        self.send(Command::SetVoice { id, volume: db_to_linear(volume_db), pitch, lowpass_hz });
    }

    /// Move a voice (and give it a velocity for Doppler).
    pub fn update_voice(&mut self, id: u32, position: [f32; 3], velocity: [f32; 3]) {
        let position = finite3(position);
        let velocity = finite3(velocity);
        let mut occ = 0.0;
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.position = position;
            v.velocity = velocity;
            occ = v.target_occlusion_db;
        }
        let _ = self.handle.updates.push(VoiceUpdate { id, position, velocity, occlusion_db: occ });
    }

    /// Concurrency limit for a group: at most `max` voices, `rule` decides who loses.
    pub fn set_concurrency(&mut self, group: u16, max: u16, rule: ConcurrencyRule) {
        self.send(Command::SetConcurrency { group, max, rule });
    }

    pub fn set_doppler_factor(&mut self, factor: f32) {
        self.send(Command::SetDopplerFactor(factor.clamp(0.0, 4.0)));
    }

    pub fn set_max_real_voices(&mut self, n: u32) {
        self.send(Command::SetMaxRealVoices(n));
    }

    // ---- procedural sound (MetaSounds) --------------------------------------------------------

    /// Compile `graph` to its flat program and start it as a voice. Returns the voice id; drive it
    /// with [`set_meta_input`], [`meta_trigger`] and [`meta_release`].
    pub fn play_metasound(&mut self, graph: &MetaSoundGraph, req: PlayRequest) -> Result<u32, AudioError> {
        let prog = match MetaProgram::compile(graph, self.mixer_rate, &self.clips) {
            Ok(p) => p,
            Err(e) => {
                self.record_error(e.clone());
                return Err(e);
            }
        };
        let bus = self.bus_by_name(&req.bus)?;
        if !self.admit(req.priority) {
            return Err(AudioError::QueueFull("voice table"));
        }
        let id = self.alloc_id();
        let mut p = PlayParams::new(id, VoiceSource::Graph(Box::new(MetaInstance::new(prog))), bus);
        p.priority = req.priority;
        p.group = req.group;
        p.tag = req.tag;
        p.looping = req.looping;
        p.volume = db_to_linear(req.volume_db);
        p.pitch = req.pitch;
        p.spatial = req.spatial;
        p.profile = req.profile;
        p.position = finite3(req.position);
        p.start = req.start;
        if !self.send(Command::Play(p)) {
            return Err(AudioError::QueueFull("command"));
        }
        self.voices.push(SpatialVoice {
            id,
            name: graph.name.clone(),
            bus: AudioBusId::from_name(&req.bus).unwrap_or(AudioBusId::World),
            priority: req.priority,
            spatial: req.spatial,
            position: finite3(req.position),
            min_dist: req.profile.min_dist,
            max_dist: req.profile.max_dist,
            volume_linear: db_to_linear(req.volume_db),
            base_db_spl: req.base_db_spl,
            pitch: req.pitch,
            looping: req.looping,
            playing: true,
            sample_rate: self.mixer_rate,
            occlusion_db: 0.0,
            target_occlusion_db: 0.0,
            virtualized: false,
            velocity: [0.0; 3],
        });
        Ok(id)
    }

    pub fn set_meta_input(&mut self, voice: u32, input: u8, value: f32) {
        self.send(Command::MetaInput { id: voice, input, value });
    }

    pub fn meta_trigger(&mut self, voice: u32, input: u8, when: Quantize) {
        self.send(Command::MetaTrigger { id: voice, input, when });
    }

    pub fn meta_release(&mut self, voice: u32, when: Quantize) {
        self.send(Command::MetaRelease { id: voice, when });
    }

    // ---- musical clock and interactive music --------------------------------------------------

    pub fn clock_start(&mut self, bpm: f64, beats_per_bar: u32) {
        self.send(Command::ClockStart { bpm, beats_per_bar });
    }

    pub fn clock_stop(&mut self) {
        self.send(Command::ClockStop);
    }

    pub fn clock_set_tempo(&mut self, bpm: f64) {
        self.send(Command::ClockSetTempo { bpm });
    }

    /// Frame position of the musical timeline (audio-thread time).
    pub fn clock_frame(&self) -> u64 {
        self.handle.shared.clock_frame.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Define music state `index` as a set of stems that play in lock-step.
    pub fn define_music_state(&mut self, index: u16, stems: &[StemSpec]) -> Result<(), AudioError> {
        let mut out = Vec::with_capacity(stems.len());
        for s in stems {
            let asset = self.clips.resolve(&s.clip)?;
            let clip = match asset {
                ClipAsset::Pcm(c) => c,
                ClipAsset::Streamed(sc) => {
                    let data = ClipData::from_encoded_bytes(&sc.name, &sc.bytes, Some(&sc.ext))?;
                    Arc::new(data)
                }
            };
            out.push(StemDef {
                clip,
                bus: self.bus_by_name(&s.bus)?,
                gain_db: s.gain_db,
                min_intensity: s.min_intensity,
                fade_width: s.fade_width,
            });
        }
        self.send(Command::DefineMusicState { index, stems: out.into_boxed_slice() });
        Ok(())
    }

    /// Cross-fade to music state `state` at the next `when` boundary on the musical clock.
    pub fn music_transition(&mut self, state: u16, when: Quantize, fade_s: f32) {
        let fade_frames = (fade_s.max(0.0) * self.mixer_rate as f32) as u32;
        self.send(Command::MusicTransition { state, when, fade_frames });
    }

    pub fn music_stop(&mut self, fade_s: f32) {
        let fade_frames = (fade_s.max(0.0) * self.mixer_rate as f32) as u32;
        self.send(Command::MusicStop { fade_frames });
    }

    /// Beat / music events since the last call (for gameplay synchronised to the music).
    pub fn take_music_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.beat_log)
    }

    fn pump_music(&mut self, dt: f32) {
        let sr = self.mixer_rate;
        let ops = std::mem::take(&mut self.music.ops);
        for op in ops {
            match op {
                MusicOp::Play(t) => {
                    self.stop_music_voice(self.music.voice_current, 0.05);
                    self.stop_music_voice(self.music.voice_next, 0.05);
                    self.music.voice_next = 0;
                    self.music.voice_current = self.start_music_voice(&t, 0.0);
                }
                MusicOp::Crossfade(t, d) => {
                    self.stop_music_voice(self.music.voice_next, 0.05);
                    self.stop_music_voice(self.music.voice_current, d);
                    self.music.voice_next = self.start_music_voice(&t, d);
                    // the outgoing deck becomes "previous"; the new one is `next` until done
                    let prev = self.music.voice_current;
                    self.music.voice_current = prev;
                }
                MusicOp::Stop => {
                    self.stop_music_voice(self.music.voice_current, 0.2);
                    self.stop_music_voice(self.music.voice_next, 0.2);
                    self.music.voice_current = 0;
                    self.music.voice_next = 0;
                }
            }
        }
        if !self.music.paused && self.music.next.is_some() {
            self.music.crossfade_elapsed_s += dt;
            if self.music.crossfade_elapsed_s >= self.music.crossfade_duration_s {
                self.music.current = self.music.next.take();
                self.music.voice_current = self.music.voice_next;
                self.music.voice_next = 0;
                self.music.crossfade_elapsed_s = 0.0;
                self.music.crossfade_duration_s = 0.0;
            }
        }
        let _ = sr;
    }

    fn stop_music_voice(&mut self, id: u32, fade_s: f32) {
        if id != 0 {
            self.voices.retain(|v| v.id != id);
            self.stop_voice_fade(id, fade_s);
        }
    }

    fn start_music_voice(&mut self, t: &MusicTrack, fade_in_s: f32) -> u32 {
        let mut c = ClipData::from_mono(t.name.clone(), t.samples_mono.clone(), t.sample_rate);
        c.origin = clip::ClipOrigin::Generated;
        let req = PlayRequest {
            clip: t.name.clone(),
            bus: "music".into(),
            priority: 3,
            looping: t.looping,
            fade_in_s,
            ..PlayRequest::default()
        };
        match self.play_asset(&ClipAsset::Pcm(Arc::new(c)), req) {
            Ok(id) => {
                self.voices.retain(|v| v.id != id);
                id
            }
            Err(e) => {
                self.record_error(e);
                0
            }
        }
    }

    // ---- occlusion & AI loudness --------------------------------------------------------------

    /// Snapshot active spatial voice positions + wall-loss table so physics raycasts can run
    /// outside any audio lock.
    pub fn collect_occlusion_queries(&self) -> OcclusionQueryBatch {
        let listener_pos = Vec3::from_array(self.listener.position);
        let queries = self.voices.iter().filter(|v| v.playing && v.spatial).map(|v| (v.id, v.position)).collect();
        OcclusionQueryBatch {
            listener_pos,
            queries,
            body_wall_loss_db: self.body_wall_loss_db.clone(),
            default_wall_loss_db: self.default_wall_loss_db,
        }
    }

    /// Apply precomputed `(voice_id, occlusion_db)` results with temporal smoothing and forward
    /// them to the mixer.
    pub fn apply_occlusion_results(&mut self, results: &[(u32, f32)], dt: f32) {
        self.sim_time_s += f64::from(dt.clamp(0.0, 0.25));
        let alpha = if dt <= 0.0 { 1.0 } else { (dt * 12.0).clamp(0.15, 1.0) };
        for &(id, occ_db) in results {
            if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                v.target_occlusion_db = occ_db;
                v.occlusion_db += (v.target_occlusion_db - v.occlusion_db) * alpha;
                let _ = self.handle.updates.push(VoiceUpdate {
                    id,
                    position: v.position,
                    velocity: v.velocity,
                    occlusion_db: occ_db,
                });
            }
        }
    }

    /// Trace geometry occlusion (ray fan + diffraction, see [`occlusion`]) for all active spatial
    /// voices against `physics`.
    pub fn update_acoustics<W: OcclusionWorld + ?Sized>(&mut self, physics: &W, dt: f32) {
        let batch = self.collect_occlusion_queries();
        if !batch.listener_pos.is_finite() {
            return;
        }
        let mut cfg = self.occlusion_config;
        cfg.default_wall_loss_db = batch.default_wall_loss_db;
        let results: Vec<(u32, f32)> =
            occlusion::occlusion_batch(physics, batch.listener_pos, &batch.queries, &batch.body_wall_loss_db, &cfg)
                .into_iter()
                .map(|(id, r)| (id, r.final_db))
                .collect();
        self.apply_occlusion_results(&results, dt);
    }

    /// Same as [`update_acoustics`] but traces on the worker thread: results of the previous batch
    /// are applied now and a new batch is queued, so ray casts never block the game tick.
    pub fn update_acoustics_async(&mut self, worker: &mut occlusion::AsyncOcclusion, dt: f32) {
        if let Some(done) = worker.poll() {
            let results: Vec<(u32, f32)> = done.into_iter().map(|(id, r)| (id, r.final_db)).collect();
            self.apply_occlusion_results(&results, dt);
        } else {
            self.sim_time_s += f64::from(dt.clamp(0.0, 0.25));
        }
        let batch = self.collect_occlusion_queries();
        if batch.listener_pos.is_finite() && !batch.queries.is_empty() {
            let mut cfg = self.occlusion_config;
            cfg.default_wall_loss_db = batch.default_wall_loss_db;
            worker.submit(batch.listener_pos, batch.queries, batch.body_wall_loss_db, cfg);
        }
    }

    /// Estimate the room around the listener from geometry and drive the environment reverb with
    /// it (decay time from Sabine's equation, wet level from how enclosed the space is). Explicit
    /// reverb zones take over while the listener is inside one.
    pub fn auto_reverb_from_geometry<W: OcclusionWorld + ?Sized>(&mut self, world: &W, max_range: f32) -> occlusion::RoomEstimate {
        let pos = Vec3::from_array(finite3(self.listener.position));
        let est = occlusion::estimate_room(world, pos, max_range, 0.25);
        if self.active_zone.is_none() {
            if let Some(ri) = self.bus_desc.index_of(REVERB_BUS) {
                self.send(Command::SetEffectParam { bus: ri as u16, effect: 0, param: 0, value: est.rt60_s });
                self.send(Command::SetReverbSendScale(0.15 + est.wet * 2.0));
            }
        }
        est
    }

    /// Measure received loudness (in dB SPL & linear amplitude) at `query_pos` for AI hearing.
    pub fn measure_loudness_at<W: OcclusionWorld + ?Sized>(
        &self,
        query_pos: [f32; 3],
        physics: Option<&W>,
    ) -> LoudnessReport {
        let q_raw = Vec3::from_array(query_pos);
        let q = if q_raw.is_finite() { q_raw } else { Vec3::ZERO };

        let mut readings = Vec::new();
        let mut energy_sum = 0.0f64;
        let mut loudest: Option<(u32, f32)> = None;

        for v in &self.voices {
            if !v.playing {
                continue;
            }
            let s_pos = Vec3::from_array(v.position);
            let delta = s_pos - q;
            let dist = delta.length();
            let dir = if dist > 1e-4 { (delta / dist).to_array() } else { [0.0, 0.0, 0.0] };
            let atten_lin = distance_attenuation(dist, v.min_dist, v.max_dist);
            let dist_loss_db = if atten_lin > 1e-5 { -20.0 * atten_lin.log10() } else { 96.0 };
            let occ_db = if let Some(pw) = physics {
                compute_occlusion_db(s_pos, q, pw, &self.body_wall_loss_db, self.default_wall_loss_db)
            } else {
                v.occlusion_db
            };
            let received_db_spl = (v.base_db_spl - dist_loss_db - occ_db).max(SILENCE_FLOOR_DB);
            let lin_amp = (atten_lin * db_to_linear(-occ_db) * v.volume_linear).clamp(0.0, 4.0);

            if received_db_spl > SILENCE_FLOOR_DB {
                energy_sum += 10.0f64.powf(f64::from(received_db_spl) / 10.0);
                if loudest.is_none_or(|(_, prev)| received_db_spl > prev) {
                    loudest = Some((v.id, received_db_spl));
                }
            }
            readings.push(AudibleSourceReading {
                voice_id: v.id,
                name: v.name.clone(),
                position: v.position,
                distance_m: dist,
                base_db_spl: v.base_db_spl,
                distance_loss_db: dist_loss_db,
                occlusion_db: occ_db,
                received_db_spl,
                linear_amplitude: lin_amp,
                occluded: occ_db > 1.0,
                direction_to_source: dir,
            });
        }

        let total_db_spl = if energy_sum > 1e-9 { (10.0 * energy_sum.log10()) as f32 } else { SILENCE_FLOOR_DB };
        let total_lin = readings.iter().map(|r| r.linear_amplitude * r.linear_amplitude).sum::<f32>().sqrt();

        LoudnessReport {
            query_position: q.to_array(),
            total_db_spl,
            linear_amplitude: total_lin,
            loudest_source_id: loudest.map(|(id, _)| id),
            sources: readings,
        }
    }

    // ---- per-frame pump -----------------------------------------------------------------------

    fn sync_listener(&mut self) {
        let p = finite3(self.listener.position);
        let f = Vec3::from_array(finite3(self.listener.forward)).try_normalize().unwrap_or(Vec3::NEG_Z);
        let r = Vec3::from_array(finite3(self.listener.right)).try_normalize().unwrap_or(Vec3::X);
        let up = r.cross(f).try_normalize().unwrap_or(Vec3::Y);
        let st = ListenerState {
            position: p,
            forward: f.to_array(),
            right: r.to_array(),
            up: up.to_array(),
            velocity: finite3(self.listener.velocity),
        };
        let changed = match &self.last_listener {
            Some(l) => l.position != st.position || l.forward != st.forward || l.right != st.right || l.velocity != st.velocity,
            None => true,
        };
        if changed {
            self.last_listener = Some(st);
            self.send(Command::SetListener(st));
        }
    }

    fn update_environment(&mut self) {
        let lp = Vec3::from_array(finite3(self.listener.position));
        let zone = self
            .reverb_zones
            .iter()
            .position(|z| (Vec3::from_array(z.center) - lp).length() <= z.radius);
        if zone == self.active_zone {
            return;
        }
        self.active_zone = zone;
        let Some(ri) = self.bus_desc.index_of(REVERB_BUS) else { return };
        let (rt60, scale) = match zone {
            Some(i) => (self.reverb_zones[i].rt60_s, 0.5 + self.reverb_zones[i].wet_mix * 1.5),
            None => (0.8, 0.5),
        };
        self.send(Command::SetEffectParam { bus: ri as u16, effect: 0, param: 0, value: rt60 });
        self.send(Command::SetReverbSendScale(scale));
    }

    fn drain_events(&mut self) {
        while let Some(e) = self.handle.events.pop() {
            match e {
                Event::VoiceFinished { id } | Event::VoiceRejected { id } => {
                    self.voices.retain(|v| v.id != id);
                }
                Event::VoiceVirtualized { id, virtualized } => {
                    if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                        v.virtualized = virtualized;
                    }
                }
                Event::StreamUnderrun { .. } => {}
                Event::Beat { .. } | Event::MusicStarted { .. } | Event::VoiceStarted { .. } => {
                    if self.beat_log.len() < BEAT_LOG_CAP && !matches!(e, Event::VoiceStarted { .. }) {
                        self.beat_log.push(e);
                    }
                }
            }
        }
        while self.handle.garbage.pop().is_some() {}
    }

    fn refresh_bus_state(&mut self) {
        if self.handle.shared.callbacks.load(std::sync::atomic::Ordering::Relaxed) == 0 {
            return;
        }
        for i in 0..AudioBusId::COUNT {
            let m = self.handle.shared.meter(i);
            self.buses[i].duck_linear = m.duck_gain;
            self.buses[i].last_rms = m.rms;
        }
    }

    /// Housekeeping for the detached case: push the listener, update environment, drain events.
    /// Call once per game tick.
    pub fn tick(&mut self, dt: f32) {
        self.sim_time_s += f64::from(dt.clamp(0.0, 0.25)) * 0.0;
        self.sync_listener();
        self.update_environment();
        self.pump_music(dt.clamp(0.0, 0.25));
        self.soundscape_tick(dt.clamp(0.0, 0.25));
        self.drain_events();
        self.refresh_bus_state();
        self.pump_capture();
    }

    /// Mix interleaved stereo frames `[L0, R0, L1, R1, ...]` through the mixer (locally hosted).
    /// With the mixer detached to a device this writes silence.
    pub fn mix_stereo_into(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        let dt = frames as f32 / self.mixer_rate as f32;
        self.sync_listener();
        self.update_environment();
        self.pump_music(dt);
        self.soundscape_tick(dt);
        if let Some(m) = self.mixer.as_mut() {
            m.render(out);
        }
        for s in out.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
            *s = s.clamp(-1.0, 1.0);
        }
        self.drain_events();
        self.refresh_bus_state();
        self.pump_capture();
    }

    pub fn mix_stereo(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frames * 2];
        self.mix_stereo_into(&mut out);
        out
    }

    // ---- statistics and debug -----------------------------------------------------------------

    pub fn stats(&self) -> mixer::MixerStats {
        self.handle.shared.stats()
    }

    pub fn bus_report(&self) -> Vec<BusReport> {
        self.bus_desc
            .buses
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let m = self.handle.shared.meter(i);
                BusReport {
                    name: b.name.clone(),
                    peak: m.peak,
                    rms: m.rms,
                    momentary_lufs: m.momentary_lufs,
                    short_term_lufs: m.short_term_lufs,
                    integrated_lufs: m.integrated_lufs,
                    gain_reduction_db: m.gain_reduction_db,
                    duck_gain: m.duck_gain,
                }
            })
            .collect()
    }

    pub fn debug_report(&self) -> AudioDebugReport {
        let s = self.stats();
        AudioDebugReport {
            sample_rate: self.mixer_rate,
            active_voices: s.active_voices,
            real_voices: s.real_voices,
            virtual_voices: s.virtual_voices,
            mean_callback_us: s.mean_callback_us,
            max_callback_us: s.max_callback_us,
            stream_underruns: s.stream_underruns,
            clips_loaded: self.clips.len(),
            buses: self.bus_report(),
            params: self.params.snapshot(),
            voices: self.voices.iter().map(|v| (v.id, v.name.clone(), v.spatial, v.virtualized)).collect(),
            errors: self.errors.iter().map(|e| e.to_string()).collect(),
        }
    }
}

const BUS_NAMES: [&str; AudioBusId::COUNT] = ["master", "voice", "player", "sfx", "world", "ambience", "music", "ui"];

fn ir_from_library(clips: &ClipLibrary, name: &str) -> Option<Arc<dsp::ImpulseResponse>> {
    match clips.get(name)? {
        ClipAsset::Pcm(c) => {
            let l: Vec<f32> = (0..c.frames()).map(|f| c.sample(f, 0)).collect();
            let r: Vec<f32> = if c.channels > 1 { (0..c.frames()).map(|f| c.sample(f, 1)).collect() } else { l.clone() };
            dsp::ImpulseResponse::from_channels(&l, &r, c.sample_rate).ok().map(Arc::new)
        }
        ClipAsset::Streamed(_) => None,
    }
}

/// Compute narrowband tone amplitude at `target_hz` using the Goertzel algorithm.
/// Accepts either mono samples (`stride = 1`) or interleaved stereo samples (`stride = 2`, left channel).
pub fn goertzel_amplitude(samples: &[f32], stride: usize, sample_rate: u32, target_hz: f32) -> f32 {
    let step = stride.max(1);
    let n = samples.len() / step;
    if n == 0 || sample_rate == 0 || !target_hz.is_finite() || target_hz <= 0.0 {
        return 0.0;
    }
    let omega = TAU * target_hz / sample_rate as f32;
    let coeff = 2.0 * omega.cos();
    let mut s_prev = 0.0f64;
    let mut s_prev2 = 0.0f64;
    for i in 0..n {
        let x = f64::from(samples[i * step]);
        let s = x + f64::from(coeff) * s_prev - s_prev2;
        s_prev2 = s_prev;
        s_prev = s;
    }
    let power = s_prev2 * s_prev2 + s_prev * s_prev - f64::from(coeff) * s_prev * s_prev2;
    ((power.max(0.0).sqrt() * 2.0) / n as f64) as f32
}

#[inline]
pub fn distance_attenuation(dist: f32, min_dist: f32, max_dist: f32) -> f32 {
    if !dist.is_finite() {
        return 0.0;
    }
    let min_d = min_dist.max(0.1);
    let max_d = max_dist.max(min_d + 0.5);
    if dist >= max_d {
        return 0.0;
    }
    let clamped = dist.clamp(min_d, max_d);
    let rolloff = min_d / clamped;
    let fade = (1.0 - ((clamped - min_d) / (max_d - min_d)).powi(2)).max(0.0);
    (rolloff * fade).clamp(0.0, 1.0)
}

/// Compute wall occlusion dB for a batch of `(voice_id, world_pos)` queries without holding
/// any audio lock.
pub fn compute_occlusion_batch<W: OcclusionWorld + ?Sized>(
    listener_pos: Vec3,
    queries: &[(u32, [f32; 3])],
    physics: &W,
    body_losses: &HashMap<u32, f32>,
    default_wall_loss_db: f32,
) -> Vec<(u32, f32)> {
    queries
        .iter()
        .map(|&(id, pos)| {
            let occ_db = compute_occlusion_db(
                Vec3::from_array(pos),
                listener_pos,
                physics,
                body_losses,
                default_wall_loss_db,
            );
            (id, occ_db)
        })
        .collect()
}

fn compute_occlusion_db<W: OcclusionWorld + ?Sized>(
    source_pos: Vec3,
    listener_pos: Vec3,
    physics: &W,
    body_losses: &HashMap<u32, f32>,
    default_wall_loss_db: f32,
) -> f32 {
    let delta = listener_pos - source_pos;
    let dist = delta.length();
    if !dist.is_finite() || dist < 0.05 {
        return 0.0;
    }
    let dir = delta / dist;
    let max_d = (dist - 0.02).max(0.01);
    match physics.occlusion_hit(source_pos, dir, max_d) {
        Some(OcclusionHit::Body(id)) => body_losses.get(&id).copied().unwrap_or(default_wall_loss_db),
        Some(OcclusionHit::Soft) => default_wall_loss_db * 0.5,
        None => 0.0,
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use crate::physics::{Collider, RigidBody};

    #[test]
    fn wall_occlusion_makes_sound_measurably_quieter_in_pcm_and_ai_loudness() {
        let mut physics = PhysicsWorld::new([0.0, -9.81, 0.0]);
        // Thick concrete wall at z = 0 spanning x in [-10, 10], y in [0, 6], z in [-0.25, 0.25]
        physics.add_body(RigidBody::static_body(
            42,
            [0.0, 3.0, 0.0],
            Collider::Box {
                half_extents: [10.0, 3.0, 0.25],
            },
        ));

        let tone: Vec<f32> = (0..4800)
            .map(|i| (TAU * 1200.0 * (i as f32 / 48_000.0)).sin() * 0.8)
            .collect();

        let mut audio = GameAudioRuntime::new(48_000);
        audio.set_body_wall_loss_db(42, 24.0);
        audio.play_sound_at(PlaySoundRequest {
            name: "alarm_beacon".into(),
            bus: AudioBusId::World,
            priority: 3,
            spatial: true,
            position: [0.0, 1.5, -5.0],
            min_dist: 1.0,
            max_dist: 50.0,
            volume_db: 0.0,
            base_db_spl: 90.0,
            pitch: 1.0,
            looping: true,
            samples: tone,
            sample_rate: 48_000,
        });

        // Equal distance (10m) from emitter [0, 1.5, -5]:
        // Open listener at [10, 1.5, -5] (unobstructed) vs occluded listener at [0, 1.5, 5] (wall at z=0).
        let open_pos = [10.0, 1.5, -5.0];
        let behind_wall_pos = [0.0, 1.5, 5.0];

        let open_report = audio.measure_loudness_at(open_pos, Some(&physics));
        let wall_report = audio.measure_loudness_at(behind_wall_pos, Some(&physics));
        assert!(
            open_report.total_db_spl - wall_report.total_db_spl >= 22.0,
            "behind wall must be >=22 dB quieter: open={} dB, wall={} dB",
            open_report.total_db_spl,
            wall_report.total_db_spl
        );
        assert!(wall_report.sources[0].occluded);
        assert!(!open_report.sources[0].occluded);

        // Now verify actual mixed stereo PCM RMS is much quieter behind wall than in open!
        // The mixer smooths occlusion changes over a few blocks (no zipper noise), so let each
        // listener position settle before measuring.
        audio.listener.position = open_pos;
        audio.update_acoustics(&physics, 0.0);
        let _ = audio.mix_stereo(4096);
        let pcm_open = audio.mix_stereo(1024);
        let rms_open = (pcm_open.iter().map(|s| s * s).sum::<f32>() / pcm_open.len() as f32).sqrt();

        audio.listener.position = behind_wall_pos;
        audio.update_acoustics(&physics, 0.0);
        let _ = audio.mix_stereo(4096);
        let pcm_wall = audio.mix_stereo(1024);
        let rms_wall = (pcm_wall.iter().map(|s| s * s).sum::<f32>() / pcm_wall.len() as f32).sqrt();

        assert!(
            rms_open > rms_wall * 6.0,
            "PCM RMS behind wall must be much quieter: open={rms_open}, wall={rms_wall}"
        );
    }

    #[test]
    fn reverb_zone_produces_tail_and_voice_ducks_music_bus() {
        let mut audio = GameAudioRuntime::new(48_000);
        audio.add_reverb_zone(AcousticReverbZone::new("concrete_hall", [0.0, 0.0, 0.0], 20.0, 2.4, 0.65));

        // a short decaying burst (a single-sample click carries almost no energy to reverberate)
        let burst: Vec<f32> = (0..4096)
            .map(|i| if i < 960 { (TAU * 800.0 * i as f32 / 48_000.0).sin() * 0.9 * (1.0 - i as f32 / 960.0) } else { 0.0 })
            .collect();
        let req = |samples: Vec<f32>| PlaySoundRequest {
            name: "clap".into(),
            bus: AudioBusId::World,
            priority: 4,
            spatial: false,
            position: [0.0, 0.0, 0.0],
            min_dist: 1.0,
            max_dist: 50.0,
            volume_db: 0.0,
            base_db_spl: 80.0,
            pitch: 1.0,
            looping: false,
            samples,
            sample_rate: 48_000,
        };
        audio.play_sound_at(req(burst.clone()));
        let pcm = audio.mix_stereo(4096);
        let tail_energy: f32 = pcm[2400..].iter().map(|s| s * s).sum();

        // the same burst outside any zone: the zone must add a clearly longer, stronger tail
        let mut open = GameAudioRuntime::new(48_000);
        open.play_sound_at(req(burst));
        let open_pcm = open.mix_stereo(4096);
        let open_tail: f32 = open_pcm[2400..].iter().map(|s| s * s).sum();
        assert!(
            tail_energy > open_tail * 3.0 && tail_energy > 1e-3,
            "reverb zone must produce an audible tail: zone {tail_energy}, no zone {open_tail}"
        );

        // Ducking test: play loud Voice while Music is running -> music duck_linear drops.
        let mut audio2 = GameAudioRuntime::new(48_000);
        audio2.music.play(MusicTrack::from_mono("stem_a", synth_music_stem(220.0, 2.0, 48_000), 48_000));
        let _ = audio2.mix_stereo(512);
        assert!((audio2.buses[AudioBusId::Music as usize].duck_linear - 1.0).abs() < 0.02);

        audio2.play_sound_at(PlaySoundRequest {
            name: "dialogue".into(),
            bus: AudioBusId::Voice,
            priority: 2,
            spatial: false,
            position: [0.0; 3],
            min_dist: 1.0,
            max_dist: 50.0,
            volume_db: 0.0,
            base_db_spl: 75.0,
            pitch: 1.0,
            looping: true,
            samples: vec![0.6; 4800],
            sample_rate: 48_000,
        });
        for _ in 0..15 {
            let _ = audio2.mix_stereo(512);
        }
        assert!(
            audio2.buses[AudioBusId::Music as usize].duck_linear < 0.65,
            "Voice must duck Music bus, got {}",
            audio2.buses[AudioBusId::Music as usize].duck_linear
        );
    }

    #[test]
    fn music_crossfade_transitions_smoothly_without_dropout_or_clipping() {
        let sr = 48_000u32;
        let mut audio = GameAudioRuntime::new(sr);
        audio.set_bus_gain_db(AudioBusId::Music, 0.0);
        audio.music.play(MusicTrack::from_mono("track_a", synth_music_stem(180.0, 4.0, sr), sr));
        audio.music.crossfade_to(MusicTrack::from_mono("track_b", synth_music_stem(520.0, 4.0, sr), sr), 1.0);

        let pcm = audio.mix_stereo(sr as usize); // 1.0 full second of crossfade
        assert!(pcm.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
        let early_rms = (pcm[0..4800].iter().map(|s| s * s).sum::<f32>() / 4800.0).sqrt();
        let mid_rms = (pcm[44_000..48_800].iter().map(|s| s * s).sum::<f32>() / 4800.0).sqrt();
        let late_rms = (pcm[90_000..94_800].iter().map(|s| s * s).sum::<f32>() / 4800.0).sqrt();
        assert!(early_rms > 0.05 && mid_rms > 0.05 && late_rms > 0.05, "no dropout during equal-power crossfade");

        // Verify outgoing 180 Hz falls and incoming 520 Hz rises across early -> mid -> late windows.
        let out_early = goertzel_amplitude(&pcm[0..9600], 2, sr, 180.0);
        let out_mid = goertzel_amplitude(&pcm[43_200..52_800], 2, sr, 180.0);
        let out_late = goertzel_amplitude(&pcm[86_400..96_000], 2, sr, 180.0);
        let in_early = goertzel_amplitude(&pcm[0..9600], 2, sr, 520.0);
        let in_mid = goertzel_amplitude(&pcm[43_200..52_800], 2, sr, 520.0);
        let in_late = goertzel_amplitude(&pcm[86_400..96_000], 2, sr, 520.0);
        assert!(
            out_early > out_mid && out_mid > out_late && out_early > out_late * 4.0,
            "outgoing track must fall during crossfade: early={out_early:.4}, mid={out_mid:.4}, late={out_late:.4}"
        );
        assert!(
            in_late > in_mid && in_mid > in_early && in_late > in_early * 4.0,
            "incoming track must rise during crossfade: early={in_early:.4}, mid={in_mid:.4}, late={in_late:.4}"
        );
        assert_eq!(audio.music.current.as_ref().unwrap().name, "track_b");
    }

    #[test]
    fn voice_stealing_protects_priority_1_and_one_shot_pool_avoids_repeats() {
        let mut audio = GameAudioRuntime::new(48_000);
        // Fill with max_voices low-priority voices + 1 critical priority-1 voice
        let crit_id = audio.play_sound_at(PlaySoundRequest {
            name: "critical_alert".into(),
            bus: AudioBusId::Voice,
            priority: 1,
            spatial: false,
            position: [0.0; 3],
            min_dist: 1.0,
            max_dist: 50.0,
            volume_db: 0.0,
            base_db_spl: 90.0,
            pitch: 1.0,
            looping: true,
            samples: vec![0.2; 480],
            sample_rate: 48_000,
        });
        for i in 0..80 {
            audio.play_sound_at(PlaySoundRequest {
                name: format!("amb_{i}"),
                bus: AudioBusId::Ambience,
                priority: 5,
                spatial: false,
                position: [0.0; 3],
                min_dist: 1.0,
                max_dist: 50.0,
                volume_db: -6.0,
                base_db_spl: 50.0,
                pitch: 1.0,
                looping: true,
                samples: vec![0.1; 480],
                sample_rate: 48_000,
            });
        }
        assert_eq!(audio.voices.len(), DEFAULT_MAX_AUDIO_VOICES);
        assert!(audio.voices.iter().any(|v| v.id == crit_id), "priority-1 voice must never be stolen");

        // Sound pool non-repeat + cooldown
        let mut pool = SoundPool::new(
            "footstep",
            AudioBusId::Player,
            vec![vec![0.1; 100], vec![0.2; 100]],
            48_000,
        );
        let p1 = pool.pick(1.0).expect("first pick");
        assert!(pool.pick(1.01).is_none(), "cooldown must block rapid retrigger");
        let p2 = pool.pick(1.2).expect("second pick after cooldown");
        assert_ne!(p1.0[0], p2.0[0], "pool should avoid immediate repeat when >= 2 variants");
    }

    #[test]
    fn time_based_ducking_is_consistent_across_callback_buffer_sizes() {
        let run = |chunk_frames: usize| -> f32 {
            let mut audio = GameAudioRuntime::new(48_000);
            audio.play_sound_at(PlaySoundRequest {
                name: "voice".into(),
                bus: AudioBusId::Voice,
                priority: 1,
                spatial: false,
                position: [0.0; 3],
                min_dist: 1.0,
                max_dist: 50.0,
                volume_db: 0.0,
                base_db_spl: 80.0,
                pitch: 1.0,
                looping: true,
                samples: vec![0.6; 4800],
                sample_rate: 48_000,
            });
            let total_frames = 4096;
            let mut done = 0;
            while done < total_frames {
                let _ = audio.mix_stereo(chunk_frames);
                done += chunk_frames;
            }
            audio.buses[AudioBusId::Music as usize].duck_linear
        };
        let d256 = run(256);
        let d1024 = run(1024);
        assert!(
            (d256 - d1024).abs() < 0.03,
            "time-based ducking must match across chunk sizes: 256={d256:.4}, 1024={d1024:.4}"
        );
    }
}
