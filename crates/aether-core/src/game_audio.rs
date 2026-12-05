//! Real-time game audio runtime with:
//! - Configurable mix buses with per-bus dB gain, mute, RMS metering, and time-based envelope ducking
//! - Configurable voice pool with priority stealing (data-driven voice cap & protected priority levels)
//! - Spatial 3D audio with inverse-distance attenuation, stereo panning, geometry occlusion
//!   (via [`PhysicsWorld`] + configurable per-body wall dB loss + low-pass muffling), and
//!   Schroeder reverb zones
//! - Dual-deck streaming music player (WAV/OGG/FLAC + procedural stems) with equal-power crossfades
//! - One-shot sound pools with non-repeating variant selection, jitter, and cooldown
//! - Game-facing event API + AI loudness perception (`measure_loudness_at`) returning received
//!   dB SPL and occlusion at any 3D world point.

use crate::acoustics::{AcousticRaycaster, PhysicsAcousticRaycaster, ReverbZone};
use crate::audio::{decode_audio_bytes, synth_sfx, AudioListener, SfxPreset};
use crate::physics::PhysicsWorld;
use crate::physics_parry::ParryPhysicsWorld;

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
use crate::world_doc::UnifiedScene;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, TAU};

pub const DEFAULT_MAX_AUDIO_VOICES: usize = 64;
pub const SILENCE_FLOOR_DB: f32 = -96.0;
pub const DEFAULT_WALL_OCCLUSION_DB: f32 = 18.0;
const INITIAL_SCRATCH_FRAMES: usize = 2048;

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

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioMixerConfig {
    pub max_voices: usize,
    pub max_priority_level: u8,
    pub protected_priority_max: u8,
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
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub cursor: f64,
    /// Current occlusion attenuation in dB (0 = clear, 28 = wall, etc.).
    pub occlusion_db: f32,
    pub target_occlusion_db: f32,
    lp_state: f32,
}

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

#[derive(Clone, Debug)]
pub struct AcousticReverbZone {
    pub name: String,
    pub center: [f32; 3],
    pub radius: f32,
    pub rt60_s: f32,
    pub wet_mix: f32,
    processor_l: ReverbZone,
    processor_r: ReverbZone,
}

impl AcousticReverbZone {
    pub fn new(name: impl Into<String>, center: [f32; 3], radius: f32, rt60_s: f32, wet_mix: f32) -> Self {
        let decay = (0.25 + 0.65 * (rt60_s / 3.5).clamp(0.0, 1.0)).clamp(0.2, 0.92);
        let c = Vec3::from_array(center);
        Self {
            name: name.into(),
            center,
            radius: radius.max(0.5),
            rt60_s: rt60_s.clamp(0.1, 6.0),
            wet_mix: wet_mix.clamp(0.0, 1.0),
            processor_l: ReverbZone::new(c, radius, decay, wet_mix),
            processor_r: ReverbZone::new(c, radius, decay * 0.99, wet_mix),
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
        Self {
            name: name.into(),
            sample_rate: sample_rate.max(8_000),
            samples_mono,
            cursor: 0.0,
            looping: true,
        }
    }

    /// Decode WAV, Ogg Vorbis, Ogg Opus, or FLAC bytes into a streamable music track.
    pub fn from_encoded_bytes(name: &str, bytes: &[u8], ext_hint: Option<&str>) -> Result<Self, String> {
        let asset = decode_audio_bytes(bytes, ext_hint, name)?;
        Ok(Self::from_mono(name, asset.mono_samples(), asset.sample_rate))
    }

    fn next_sample(&mut self, out_rate: u32) -> f32 {
        if self.samples_mono.is_empty() {
            return 0.0;
        }
        let len = self.samples_mono.len();
        let i0 = (self.cursor.floor() as usize) % len;
        let i1 = (i0 + 1) % len;
        let frac = (self.cursor - self.cursor.floor()) as f32;
        let s = self.samples_mono[i0] + (self.samples_mono[i1] - self.samples_mono[i0]) * frac;
        self.cursor += f64::from(self.sample_rate) / f64::from(out_rate.max(8_000));
        if self.cursor >= len as f64 {
            if self.looping {
                self.cursor %= len as f64;
            } else {
                self.cursor = len as f64;
            }
        }
        s
    }
}

#[derive(Clone, Debug, Default)]
pub struct StreamingMusicPlayer {
    pub current: Option<MusicTrack>,
    pub next: Option<MusicTrack>,
    pub crossfade_elapsed_s: f32,
    pub crossfade_duration_s: f32,
    pub paused: bool,
}

impl StreamingMusicPlayer {
    pub fn play(&mut self, track: MusicTrack) {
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
        self.next = Some(track);
        self.crossfade_elapsed_s = 0.0;
        self.crossfade_duration_s = duration_s.max(0.05);
        self.paused = false;
    }

    pub fn stop(&mut self) {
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

    fn mix_frame(&mut self, out_rate: u32) -> f32 {
        if self.paused {
            return 0.0;
        }
        let dt = 1.0 / out_rate.max(8_000) as f32;
        match (&mut self.current, &mut self.next) {
            (Some(a), Some(b)) => {
                self.crossfade_elapsed_s += dt;
                let t = (self.crossfade_elapsed_s / self.crossfade_duration_s.max(0.01)).clamp(0.0, 1.0);
                // Equal-power crossfade curve: cos(t * pi/2) & sin(t * pi/2)
                let gain_a = (t * FRAC_PI_2).cos();
                let gain_b = (t * FRAC_PI_2).sin();
                let s = a.next_sample(out_rate) * gain_a + b.next_sample(out_rate) * gain_b;
                if t >= 1.0 {
                    self.current = self.next.take();
                    self.crossfade_elapsed_s = 0.0;
                    self.crossfade_duration_s = 0.0;
                }
                s
            }
            (Some(a), None) => a.next_sample(out_rate),
            (None, Some(_)) => {
                self.current = self.next.take();
                self.current
                    .as_mut()
                    .map(|a| a.next_sample(out_rate))
                    .unwrap_or(0.0)
            }
            (None, None) => 0.0,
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
// Main Real-Time GameAudioRuntime
// ============================================================================

#[derive(Clone, Debug)]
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
    next_voice_id: u32,
    sim_time_s: f64,
    synced_scene_entities: Vec<u32>,
    scratch_bus_l: Vec<Vec<f32>>,
    scratch_bus_r: Vec<Vec<f32>>,
    scratch_mix_l: Vec<f32>,
    scratch_mix_r: Vec<f32>,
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

impl GameAudioRuntime {
    pub fn new(sample_rate: u32) -> Self {
        Self::with_config(sample_rate, AudioMixerConfig::default())
    }

    pub fn with_config(sample_rate: u32, config: AudioMixerConfig) -> Self {
        let mut buses = std::array::from_fn(|_| BusState::default());
        for (i, &gain_db) in config.default_bus_gains_db.iter().enumerate() {
            buses[i].gain_db = gain_db.clamp(SILENCE_FLOOR_DB, 12.0);
        }
        let duck_rules = config.duck_rules.clone();
        let max_voices = config.max_voices.max(4);
        let default_wall_loss_db = config.default_wall_loss_db.clamp(0.0, 72.0);

        Self {
            sample_rate: sample_rate.max(8_000),
            config,
            listener: AudioListener::default(),
            buses,
            duck_rules,
            voices: Vec::with_capacity(max_voices),
            reverb_zones: Vec::new(),
            pools: HashMap::new(),
            music: StreamingMusicPlayer::default(),
            body_wall_loss_db: HashMap::new(),
            default_wall_loss_db,
            next_voice_id: 1,
            sim_time_s: 0.0,
            synced_scene_entities: Vec::new(),
            scratch_bus_l: vec![vec![0.0f32; INITIAL_SCRATCH_FRAMES]; AudioBusId::COUNT],
            scratch_bus_r: vec![vec![0.0f32; INITIAL_SCRATCH_FRAMES]; AudioBusId::COUNT],
            scratch_mix_l: vec![0.0f32; INITIAL_SCRATCH_FRAMES],
            scratch_mix_r: vec![0.0f32; INITIAL_SCRATCH_FRAMES],
        }
    }

    pub fn set_bus_gain_db(&mut self, bus: AudioBusId, gain_db: f32) {
        if gain_db.is_finite() {
            self.buses[bus as usize].gain_db = gain_db.clamp(SILENCE_FLOOR_DB, 12.0);
        }
    }

    pub fn set_bus_muted(&mut self, bus: AudioBusId, muted: bool) {
        self.buses[bus as usize].muted = muted;
    }

    pub fn set_body_wall_loss_db(&mut self, body_id: u32, wall_loss_db: f32) {
        if wall_loss_db.is_finite() {
            self.body_wall_loss_db
                .insert(body_id, wall_loss_db.clamp(0.0, 72.0));
        }
    }

    pub fn add_reverb_zone(&mut self, zone: AcousticReverbZone) {
        self.reverb_zones.push(zone);
    }

    pub fn register_pool(&mut self, pool: SoundPool) {
        self.pools.insert(pool.name.clone(), pool);
    }

    /// Sync audio emitter components from a [`UnifiedScene`] and start them (`playing = true`),
    /// fixing the player's silent-source bug where emitters stayed paused forever.
    pub fn sync_scene_emitters(&mut self, scene: &UnifiedScene) -> usize {
        let mut started = 0usize;
        for ent in scene.entities.values() {
            let Some(a) = &ent.audio else { continue };
            let eid = u32::try_from(ent.id.0).unwrap_or(1);
            if self.synced_scene_entities.contains(&eid) {
                continue;
            }
            let preset = match a.clip_or_preset.to_ascii_lowercase().as_str() {
                "impact" => SfxPreset::Impact,
                "fire" | "fire_crackle" => SfxPreset::FireCrackle,
                "whoosh" => SfxPreset::Whoosh,
                "footstep" => SfxPreset::Footstep,
                _ => SfxPreset::Chime,
            };
            let pos = [
                ent.world_matrix[3][0],
                ent.world_matrix[3][1],
                ent.world_matrix[3][2],
            ];
            let mut req = PlaySoundRequest::spatial_preset(
                format!("scene_{}_{}", ent.name, a.clip_or_preset),
                preset,
                pos,
                AudioBusId::World,
                self.sample_rate,
            );
            req.volume_db = linear_to_db(a.volume.max(1e-4));
            req.pitch = a.pitch.clamp(0.25, 4.0);
            req.min_dist = a.min_dist.max(0.1);
            req.max_dist = a.max_dist.max(req.min_dist + 1.0);
            req.looping = a.looping;
            self.play_sound_at(req);
            self.synced_scene_entities.push(eid);
            started += 1;
        }
        started
    }

    /// Play a sound with priority-based voice stealing governed by `self.config`.
    pub fn play_sound_at(&mut self, req: PlaySoundRequest) -> u32 {
        // Evict finished non-looping voices first.
        self.voices.retain(|v| v.playing);

        let max_voices = self.config.max_voices.max(4);
        let protected_max = self.config.protected_priority_max;
        let max_prio = self.config.max_priority_level.max(1);

        if self.voices.len() >= max_voices {
            // Find lowest-priority (largest priority number > protected_max) quietest voice to steal.
            let steal_idx = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| v.priority > protected_max)
                .max_by(|(_, a), (_, b)| {
                    a.priority
                        .cmp(&b.priority)
                        .then_with(|| b.volume_linear.total_cmp(&a.volume_linear))
                })
                .map(|(i, _)| i);
            if let Some(idx) = steal_idx {
                self.voices.swap_remove(idx);
            } else if req.priority <= protected_max {
                // Critical voice can replace a lower-priority protected voice if pool is full.
                if let Some(idx) = self.voices.iter().position(|v| v.priority > req.priority) {
                    self.voices.swap_remove(idx);
                } else {
                    return 0;
                }
            } else {
                return 0;
            }
        }

        let id = self.next_voice_id;
        self.next_voice_id = self.next_voice_id.wrapping_add(1).max(1);
        let pos = [
            if req.position[0].is_finite() { req.position[0] } else { 0.0 },
            if req.position[1].is_finite() { req.position[1] } else { 0.0 },
            if req.position[2].is_finite() { req.position[2] } else { 0.0 },
        ];
        self.voices.push(SpatialVoice {
            id,
            name: req.name,
            bus: req.bus,
            priority: req.priority.clamp(1, max_prio),
            spatial: req.spatial,
            position: pos,
            min_dist: req.min_dist.max(0.1),
            max_dist: req.max_dist.max(req.min_dist + 0.5),
            volume_linear: db_to_linear(req.volume_db).clamp(0.0, 4.0),
            base_db_spl: req.base_db_spl.clamp(0.0, 140.0),
            pitch: req.pitch.clamp(0.25, 4.0),
            looping: req.looping,
            playing: true,
            samples: req.samples,
            sample_rate: req.sample_rate.max(8_000),
            cursor: 0.0,
            occlusion_db: 0.0,
            target_occlusion_db: 0.0,
            lp_state: 0.0,
        });
        id
    }

    /// Trigger a registered one-shot pool by name at `position`.
    pub fn play_event(&mut self, pool_name: &str, position: [f32; 3]) -> Option<u32> {
        let now = self.sim_time_s;
        let (samples, pitch, vol_db, bus, priority, sr, base_spl) = {
            let pool = self.pools.get_mut(pool_name)?;
            let (samples, pitch, vol_db) = pool.pick(now)?;
            (
                samples,
                pitch,
                vol_db,
                pool.bus,
                pool.priority,
                pool.sample_rate,
                pool.base_db_spl,
            )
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
        if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
            v.playing = false;
            true
        } else {
            false
        }
    }

    /// Snapshot active spatial voice positions + wall-loss table so physics raycasts can run
    /// outside any audio thread mutex.
    pub fn collect_occlusion_queries(&self) -> OcclusionQueryBatch {
        let listener_pos = Vec3::from_array(self.listener.position);
        let queries = self
            .voices
            .iter()
            .filter(|v| v.playing && v.spatial)
            .map(|v| (v.id, v.position))
            .collect();
        OcclusionQueryBatch {
            listener_pos,
            queries,
            body_wall_loss_db: self.body_wall_loss_db.clone(),
            default_wall_loss_db: self.default_wall_loss_db,
        }
    }

    /// Apply precomputed `(voice_id, occlusion_db)` results with temporal smoothing.
    pub fn apply_occlusion_results(&mut self, results: &[(u32, f32)], dt: f32) {
        self.sim_time_s += f64::from(dt.clamp(0.0, 0.25));
        let alpha = if dt <= 0.0 { 1.0 } else { (dt * 12.0).clamp(0.15, 1.0) };
        for &(id, occ_db) in results {
            if let Some(v) = self.voices.iter_mut().find(|v| v.id == id) {
                v.target_occlusion_db = occ_db;
                v.occlusion_db += (v.target_occlusion_db - v.occlusion_db) * alpha;
            }
        }
    }

    /// Trace geometry occlusion for all active spatial voices against `physics`.
    pub fn update_acoustics<W: OcclusionWorld + ?Sized>(&mut self, physics: &W, dt: f32) {
        let batch = self.collect_occlusion_queries();
        if !batch.listener_pos.is_finite() {
            return;
        }
        let results = compute_occlusion_batch(
            batch.listener_pos,
            &batch.queries,
            physics,
            &batch.body_wall_loss_db,
            batch.default_wall_loss_db,
        );
        self.apply_occlusion_results(&results, dt);
    }

    /// Measure received loudness (in dB SPL & linear amplitude) at `query_pos` for AI hearing.
    /// Applies both inverse-distance attenuation and geometry wall occlusion against `physics`.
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
            if !v.playing || v.samples.is_empty() {
                continue;
            }
            let s_pos = Vec3::from_array(v.position);
            let delta = s_pos - q;
            let dist = delta.length();
            let dir = if dist > 1e-4 { (delta / dist).to_array() } else { [0.0, 0.0, 0.0] };
            let atten_lin = distance_attenuation(dist, v.min_dist, v.max_dist);
            let dist_loss_db = if atten_lin > 1e-5 {
                -20.0 * atten_lin.log10()
            } else {
                96.0
            };
            let occ_db = if let Some(pw) = physics {
                compute_occlusion_db(
                    s_pos,
                    q,
                    pw,
                    &self.body_wall_loss_db,
                    self.default_wall_loss_db,
                )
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

        let total_db_spl = if energy_sum > 1e-9 {
            (10.0 * energy_sum.log10()) as f32
        } else {
            SILENCE_FLOOR_DB
        };
        let total_lin = readings
            .iter()
            .map(|r| r.linear_amplitude * r.linear_amplitude)
            .sum::<f32>()
            .sqrt();

        LoudnessReport {
            query_position: q.to_array(),
            total_db_spl,
            linear_amplitude: total_lin,
            loudest_source_id: loudest.map(|(id, _)| id),
            sources: readings,
        }
    }

    /// Mix interleaved stereo frames `[L0, R0, L1, R1, ...]` through buses, ducking, occlusion,
    /// reverb zones, streaming music, and master soft limiter.
    pub fn mix_stereo_into(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }

        let l_pos = {
            let p = Vec3::from_array(self.listener.position);
            if p.is_finite() { p } else { Vec3::ZERO }
        };
        let l_right = {
            let r = Vec3::from_array(self.listener.right);
            if r.is_finite() { r.try_normalize().unwrap_or(Vec3::X) } else { Vec3::X }
        };

        // Ensure preallocated per-bus and mix scratch buffers are large enough (zero allocs in steady state)
        if self.scratch_mix_l.len() < frames {
            for bi in 0..AudioBusId::COUNT {
                self.scratch_bus_l[bi].resize(frames, 0.0);
                self.scratch_bus_r[bi].resize(frames, 0.0);
            }
            self.scratch_mix_l.resize(frames, 0.0);
            self.scratch_mix_r.resize(frames, 0.0);
        }
        for bi in 0..AudioBusId::COUNT {
            self.scratch_bus_l[bi][..frames].fill(0.0);
            self.scratch_bus_r[bi][..frames].fill(0.0);
        }
        self.scratch_mix_l[..frames].fill(0.0);
        self.scratch_mix_r[..frames].fill(0.0);
        let out_rate = self.sample_rate.max(8_000);
        let block_dt_s = frames as f32 / out_rate as f32;

        // 1. Mix active voices into their buses
        for v in &mut self.voices {
            if !v.playing || v.samples.is_empty() {
                continue;
            }
            let (gain_l, gain_r) = if v.spatial {
                let s_pos = Vec3::from_array(v.position);
                let to_src = s_pos - l_pos;
                let dist = to_src.length();
                let dir = if dist > 1e-4 { to_src / dist } else { Vec3::ZERO };
                let atten = distance_attenuation(dist, v.min_dist, v.max_dist);
                let occ_lin = db_to_linear(-v.occlusion_db);
                let pan = dir.dot(l_right).clamp(-1.0, 1.0);
                let angle = (pan + 1.0) * 0.5 * FRAC_PI_2;
                let g = atten * occ_lin * v.volume_linear;
                (angle.cos() * g, angle.sin() * g)
            } else {
                let g = v.volume_linear * std::f32::consts::FRAC_1_SQRT_2;
                (g, g)
            };

            // Occlusion low-pass coefficient (1.0 = clear, ~0.12 = heavily muffled behind wall)
            let lp_alpha = (1.0 - (v.occlusion_db / 55.0).clamp(0.0, 0.88)).clamp(0.12, 1.0);
            let step = (f64::from(v.sample_rate) / f64::from(out_rate)) * f64::from(v.pitch);
            let slen = v.samples.len();
            let bi = v.bus as usize;
            let bl = &mut self.scratch_bus_l[bi][..frames];
            let br = &mut self.scratch_bus_r[bi][..frames];

            for i in 0..frames {
                let idx0 = v.cursor.floor() as usize;
                if idx0 >= slen {
                    if v.looping {
                        v.cursor %= slen as f64;
                    } else {
                        v.playing = false;
                        break;
                    }
                }
                let i0 = (v.cursor.floor() as usize) % slen;
                let i1 = (i0 + 1) % slen;
                let frac = (v.cursor - v.cursor.floor()) as f32;
                let raw = v.samples[i0] + (v.samples[i1] - v.samples[i0]) * frac;
                v.lp_state += lp_alpha * (raw - v.lp_state);
                bl[i] += v.lp_state * gain_l;
                br[i] += v.lp_state * gain_r;
                v.cursor += step;
                if v.cursor >= slen as f64 {
                    if v.looping {
                        v.cursor %= slen as f64;
                    } else {
                        v.playing = false;
                        break;
                    }
                }
            }
        }

        // 2. Mix streaming music player into Music bus
        let music_idx = AudioBusId::Music as usize;
        for i in 0..frames {
            let m = self.music.mix_frame(out_rate);
            self.scratch_bus_l[music_idx][i] += m;
            self.scratch_bus_r[music_idx][i] += m;
        }

        // 3. Compute per-bus RMS and update time-based exponential envelope ducking
        for bi in 1..AudioBusId::COUNT {
            let energy: f32 = self.scratch_bus_l[bi][..frames]
                .iter()
                .zip(self.scratch_bus_r[bi][..frames].iter())
                .map(|(&l, &r)| 0.5 * (l * l + r * r))
                .sum();
            self.buses[bi].last_rms = (energy / frames as f32).sqrt();
        }
        let mut target_duck = [1.0f32; AudioBusId::COUNT];
        let mut attack_tau = [0.05f32; AudioBusId::COUNT];
        let mut release_tau = [0.25f32; AudioBusId::COUNT];
        for rule in &self.duck_rules {
            let ti = rule.target_bus as usize;
            release_tau[ti] = rule.release_s.max(0.005);
            let trig_rms = self.buses[rule.trigger_bus as usize].last_rms;
            if trig_rms > rule.threshold_rms {
                let d = db_to_linear(rule.duck_db).clamp(0.05, 1.0);
                if d < target_duck[ti] {
                    target_duck[ti] = d;
                    attack_tau[ti] = rule.attack_s.max(0.002);
                }
            }
        }
        for bi in 1..AudioBusId::COUNT {
            let cur = self.buses[bi].duck_linear;
            let tgt = target_duck[bi];
            let tau = if tgt < cur { attack_tau[bi] } else { release_tau[bi] };
            let alpha = 1.0 - (-block_dt_s / tau).exp();
            self.buses[bi].duck_linear = cur + (tgt - cur) * alpha;
        }

        // 4. Sum sub-buses into stereo mix
        for bi in 1..AudioBusId::COUNT {
            let b = &self.buses[bi];
            if b.muted {
                continue;
            }
            let gain = db_to_linear(b.gain_db) * b.duck_linear;
            let bl = &self.scratch_bus_l[bi][..frames];
            let br = &self.scratch_bus_r[bi][..frames];
            for i in 0..frames {
                self.scratch_mix_l[i] += bl[i] * gain;
                self.scratch_mix_r[i] += br[i] * gain;
            }
        }

        // 5. Apply active reverb zone if listener is inside one
        for zone in &mut self.reverb_zones {
            let d = (l_pos - Vec3::from_array(zone.center)).length();
            if d <= zone.radius {
                let wet_l = zone.processor_l.process_mono(&self.scratch_mix_l[..frames]);
                let wet_r = zone.processor_r.process_mono(&self.scratch_mix_r[..frames]);
                self.scratch_mix_l[..frames].copy_from_slice(&wet_l);
                self.scratch_mix_r[..frames].copy_from_slice(&wet_r);
                break;
            }
        }

        // 6. Apply master bus gain and soft tanh limiter
        let master = &self.buses[AudioBusId::Master as usize];
        let master_gain = if master.muted { 0.0 } else { db_to_linear(master.gain_db) };
        for i in 0..frames {
            out[i * 2] = (self.scratch_mix_l[i] * master_gain).tanh();
            out[i * 2 + 1] = (self.scratch_mix_r[i] * master_gain).tanh();
        }
    }

    pub fn mix_stereo(&mut self, frames: usize) -> Vec<f32> {
        let mut buf = vec![0.0f32; frames * 2];
        self.mix_stereo_into(&mut buf);
        buf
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
        audio.listener.position = open_pos;
        audio.update_acoustics(&physics, 0.0);
        let pcm_open = audio.mix_stereo(1024);
        let rms_open = (pcm_open.iter().map(|s| s * s).sum::<f32>() / pcm_open.len() as f32).sqrt();

        audio.listener.position = behind_wall_pos;
        audio.update_acoustics(&physics, 0.0);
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

        let mut impulse = vec![0.0f32; 4096];
        impulse[0] = 0.9;
        audio.play_sound_at(PlaySoundRequest {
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
            samples: impulse,
            sample_rate: 48_000,
        });
        let pcm = audio.mix_stereo(4096);
        let tail_energy: f32 = pcm[2400..].iter().map(|s| s * s).sum();
        assert!(tail_energy > 0.01, "reverb zone must produce audible tail energy");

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
