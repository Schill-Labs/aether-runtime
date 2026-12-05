//! The one engine mixer. It lives on the audio thread and is fed only through wait-free queues:
//! no locks, no allocation, no I/O inside [`AudioMixer::render`].
//!
//! Signal flow per 256-frame block:
//! voices (clip / stream / procedural graph) -> spatialiser (pan or binaural, attenuation, air
//! absorption, cone, Doppler, occlusion) -> bus inputs (+ environment reverb send) -> bus graph in
//! topological order (insert effects, fader, ducking, meters, sends, parent) -> master -> output.

use super::bus::{BusRuntime, CompiledBusGraph, EffectRuntime};
use super::clip::{ClipData, StreamHandle};
use super::dsp::{db_lin, one_pole_coeff, BLOCK};
use super::meta_program::MetaInstance;
use super::modulation::{Binding, ModTarget, MAX_META_INPUTS, MAX_PARAMS, MAX_TAGS};
use super::spatial::{
    air_absorption_cutoff, doppler_ratio, pan_gains, to_listener_space, AttenuationProfile, Binaural,
    BinauralParams, SpatialMode,
};
use super::spsc::{channel, Consumer, FloatWriter, Producer};
use glam::Vec3;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

/// Voices carrying this tag are the music stems managed by the music state machine.
pub const MUSIC_TAG: u16 = 255;
pub const MAX_CONCURRENCY_GROUPS: usize = 64;
pub const MAX_MUSIC_STATES: usize = 16;
const INTERNAL_ID_BASE: u32 = 0x8000_0000;
const STREAM_TMP_FRAMES: usize = 4096;
const FAST_FADE_FRAMES: u32 = 96;

// ---------------------------------------------------------------------------------------------
// Public message types
// ---------------------------------------------------------------------------------------------

/// When a command takes effect on the audio timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quantize {
    Immediate,
    /// Absolute timeline frame.
    AtFrame(u64),
    NextBeat,
    NextBar,
    /// Next `1/n` of a beat boundary.
    Subdivision(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConcurrencyRule {
    /// Reject the new voice.
    PreventNew,
    StopOldest,
    StopQuietest,
    StopFarthest,
    /// Stop the lowest-priority (then quietest) voice.
    StopLowestPriority,
}

/// What a voice plays.
pub enum VoiceSource {
    None,
    Clip(Arc<ClipData>),
    Stream(Box<StreamSource>),
    Graph(Box<MetaInstance>),
}

/// Stream playback state: a decode worker fills the ring, the audio thread resamples from it.
pub struct StreamSource {
    pub handle: StreamHandle,
    tmp: Vec<f32>,
    tmp_frames: usize,
    phase: f64,
    started: bool,
}

impl StreamSource {
    pub fn new(handle: StreamHandle) -> Self {
        let ch = usize::from(handle.channels.max(1));
        Self { tmp: vec![0.0; STREAM_TMP_FRAMES * ch], tmp_frames: 1, phase: 1.0, started: false, handle }
    }

    fn ch(&self) -> usize {
        usize::from(self.handle.channels.max(1))
    }

    fn ready(&self) -> bool {
        self.started
            || self.handle.reader.available() >= (self.handle.sample_rate as usize / 10) * self.ch()
            || self.handle.ended.load(Ordering::Acquire)
    }

    /// Ensure frames up to `floor(phase) + 2` are present. Returns false when starved or finished.
    fn ensure(&mut self) -> bool {
        let ch = self.ch();
        let need = self.phase as usize + 3;
        if self.tmp_frames >= need {
            return true;
        }
        let drop = (self.phase as usize).saturating_sub(1).min(self.tmp_frames);
        if drop > 0 {
            self.tmp.copy_within(drop * ch..self.tmp_frames * ch, 0);
            self.tmp_frames -= drop;
            self.phase -= drop as f64;
        }
        let room = STREAM_TMP_FRAMES - self.tmp_frames;
        let avail = self.handle.reader.available() / ch;
        let take = room.min(avail);
        if take > 0 {
            let start = self.tmp_frames * ch;
            let n = self.handle.reader.read(&mut self.tmp[start..start + take * ch]);
            self.tmp_frames += n / ch;
        }
        self.tmp_frames >= self.phase as usize + 3
    }

    fn at_end(&self) -> bool {
        self.handle.ended.load(Ordering::Acquire) && self.handle.reader.available() == 0
    }

    fn skip(&mut self, frames: usize) {
        let ch = self.ch();
        let mut left = frames * ch;
        let mut scratch = [0.0f32; 512];
        while left > 0 {
            let want = left.min(scratch.len());
            let got = self.handle.reader.read(&mut scratch[..want]);
            if got == 0 {
                break;
            }
            left -= got;
        }
    }
}

/// Parameters for starting a voice. Everything is plain data so the command queue never allocates.
pub struct PlayParams {
    pub id: u32,
    pub source: VoiceSource,
    pub bus: u16,
    pub priority: u8,
    pub group: u16,
    pub tag: u16,
    pub looping: bool,
    pub volume: f32,
    pub pitch: f32,
    pub lowpass_hz: f32,
    pub spatial: bool,
    pub profile: AttenuationProfile,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub forward: [f32; 3],
    pub start: Quantize,
    pub fade_in_frames: u32,
    /// Send level into the environment reverb bus (linear, before the environment scale).
    pub reverb_send: f32,
    pub layer_min: f32,
    pub layer_width: f32,
    pub stop_after_frames: u64,
}

impl PlayParams {
    pub fn new(id: u32, source: VoiceSource, bus: u16) -> Self {
        Self {
            id,
            source,
            bus,
            priority: 5,
            group: 0,
            tag: 0,
            looping: false,
            volume: 1.0,
            pitch: 1.0,
            lowpass_hz: 0.0,
            spatial: false,
            profile: AttenuationProfile::default(),
            position: [0.0; 3],
            velocity: [0.0; 3],
            forward: [0.0, 0.0, 1.0],
            start: Quantize::Immediate,
            fade_in_frames: 0,
            reverb_send: 0.0,
            layer_min: 0.0,
            layer_width: 0.0,
            stop_after_frames: u64::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ListenerState {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub up: [f32; 3],
    pub velocity: [f32; 3],
}

impl Default for ListenerState {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            forward: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            velocity: [0.0; 3],
        }
    }
}

/// One stem of a music state.
#[derive(Clone)]
pub struct StemDef {
    pub clip: Arc<ClipData>,
    pub bus: u16,
    pub gain_db: f32,
    /// Intensity (0..1) at which the layer starts to fade in (0 = always on).
    pub min_intensity: f32,
    pub fade_width: f32,
}

/// Ducking rule resolved to bus indices.
#[derive(Clone, Copy, Debug)]
pub struct DuckRt {
    pub trigger: u16,
    pub target: u16,
    pub duck_gain: f32,
    pub threshold_rms: f32,
    pub attack_s: f32,
    pub release_s: f32,
}

#[allow(clippy::large_enum_variant)] // ring slots are preallocated; boxing would allocate on the control path
pub enum Command {
    Play(PlayParams),
    Stop { id: u32, fade_frames: u32 },
    StopTag { tag: u16, fade_frames: u32 },
    SetVoice { id: u32, volume: f32, pitch: f32, lowpass_hz: f32 },
    SetListener(ListenerState),
    SetBusGraph(Box<CompiledBusGraph>),
    SetBusGainDb { bus: u16, gain_db: f32 },
    SetBusMuted { bus: u16, muted: bool },
    SetBusUserGain { bus: u16, gain: f32 },
    SetEffectParam { bus: u16, effect: u8, param: u8, value: f32 },
    SetParam { id: u16, value: f32 },
    SetBindings(Box<[Binding]>),
    SetDuckRules(Box<[DuckRt]>),
    SetConcurrency { group: u16, max: u16, rule: ConcurrencyRule },
    ClockStart { bpm: f64, beats_per_bar: u32 },
    ClockStop,
    ClockSetTempo { bpm: f64 },
    DefineMusicState { index: u16, stems: Box<[StemDef]> },
    MusicTransition { state: u16, when: Quantize, fade_frames: u32 },
    MusicStop { fade_frames: u32 },
    SetReverbSendScale(f32),
    SetDopplerFactor(f32),
    SetMaxRealVoices(u32),
    MetaInput { id: u32, input: u8, value: f32 },
    MetaTrigger { id: u32, input: u8, when: Quantize },
    MetaRelease { id: u32, when: Quantize },
    /// Record the master output into a lock-free ring (`None` stops recording).
    SetTap(Option<Box<FloatWriter>>),
}

/// Per-voice live state pushed by the game thread (positions, occlusion).
#[derive(Clone, Copy, Debug)]
pub struct VoiceUpdate {
    pub id: u32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub occlusion_db: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    VoiceStarted { id: u32, frame: u64 },
    VoiceFinished { id: u32 },
    VoiceRejected { id: u32 },
    VoiceVirtualized { id: u32, virtualized: bool },
    Beat { index: u64, bar: u32, beat: u32, frame: u64 },
    MusicStarted { state: u16, frame: u64 },
    StreamUnderrun { id: u32 },
}

/// Objects retired on the audio thread; dropped on the game thread so the callback never frees.
pub enum Garbage {
    Source(VoiceSource),
    Graph(Box<CompiledBusGraph>),
    Bindings(Box<[Binding]>),
    Stems(Box<[StemDef]>),
    Duck(Box<[DuckRt]>),
    Tap(Box<FloatWriter>),
}

// ---------------------------------------------------------------------------------------------
// Shared metering / statistics (atomics; readable from any thread)
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct BusMeterAtomic {
    pub peak: AtomicU32,
    pub rms: AtomicU32,
    pub momentary: AtomicU32,
    pub short_term: AtomicU32,
    pub integrated: AtomicU32,
    pub gain_reduction_db: AtomicU32,
    pub duck: AtomicU32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BusMeterSnapshot {
    pub peak: f32,
    pub rms: f32,
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
    pub gain_reduction_db: f32,
    pub duck_gain: f32,
}

pub struct MixerShared {
    pub frames_rendered: AtomicU64,
    pub callbacks: AtomicU64,
    pub active_voices: AtomicU32,
    pub real_voices: AtomicU32,
    pub virtual_voices: AtomicU32,
    pub last_callback_ns: AtomicU64,
    pub max_callback_ns: AtomicU64,
    pub total_callback_ns: AtomicU64,
    pub stream_underruns: AtomicU32,
    pub events_dropped: AtomicU32,
    pub garbage_stalls: AtomicU32,
    pub clock_frame: AtomicU64,
    pub meters: Vec<BusMeterAtomic>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MixerStats {
    pub frames_rendered: u64,
    pub callbacks: u64,
    pub active_voices: u32,
    pub real_voices: u32,
    pub virtual_voices: u32,
    pub last_callback_us: f32,
    pub max_callback_us: f32,
    pub mean_callback_us: f32,
    pub stream_underruns: u32,
    pub events_dropped: u32,
    pub garbage_stalls: u32,
}

impl MixerShared {
    fn new() -> Self {
        Self {
            frames_rendered: AtomicU64::new(0),
            callbacks: AtomicU64::new(0),
            active_voices: AtomicU32::new(0),
            real_voices: AtomicU32::new(0),
            virtual_voices: AtomicU32::new(0),
            last_callback_ns: AtomicU64::new(0),
            max_callback_ns: AtomicU64::new(0),
            total_callback_ns: AtomicU64::new(0),
            stream_underruns: AtomicU32::new(0),
            events_dropped: AtomicU32::new(0),
            garbage_stalls: AtomicU32::new(0),
            clock_frame: AtomicU64::new(0),
            meters: (0..super::bus::MAX_BUSES).map(|_| BusMeterAtomic::default()).collect(),
        }
    }

    pub fn stats(&self) -> MixerStats {
        let cb = self.callbacks.load(Ordering::Relaxed);
        MixerStats {
            frames_rendered: self.frames_rendered.load(Ordering::Relaxed),
            callbacks: cb,
            active_voices: self.active_voices.load(Ordering::Relaxed),
            real_voices: self.real_voices.load(Ordering::Relaxed),
            virtual_voices: self.virtual_voices.load(Ordering::Relaxed),
            last_callback_us: self.last_callback_ns.load(Ordering::Relaxed) as f32 / 1000.0,
            max_callback_us: self.max_callback_ns.load(Ordering::Relaxed) as f32 / 1000.0,
            mean_callback_us: if cb > 0 {
                self.total_callback_ns.load(Ordering::Relaxed) as f32 / cb as f32 / 1000.0
            } else {
                0.0
            },
            stream_underruns: self.stream_underruns.load(Ordering::Relaxed),
            events_dropped: self.events_dropped.load(Ordering::Relaxed),
            garbage_stalls: self.garbage_stalls.load(Ordering::Relaxed),
        }
    }

    pub fn meter(&self, bus: usize) -> BusMeterSnapshot {
        let Some(m) = self.meters.get(bus) else { return BusMeterSnapshot::default() };
        let f = |a: &AtomicU32| f32::from_bits(a.load(Ordering::Relaxed));
        BusMeterSnapshot {
            peak: f(&m.peak),
            rms: f(&m.rms),
            momentary_lufs: f(&m.momentary),
            short_term_lufs: f(&m.short_term),
            integrated_lufs: f(&m.integrated),
            gain_reduction_db: f(&m.gain_reduction_db),
            duck_gain: f(&m.duck),
        }
    }
}

/// Game-thread ends of every queue plus the shared stats.
pub struct MixerHandle {
    pub commands: Producer<Command>,
    pub updates: Producer<VoiceUpdate>,
    pub events: Consumer<Event>,
    pub garbage: Consumer<Garbage>,
    pub shared: Arc<MixerShared>,
}

#[derive(Clone, Debug)]
pub struct MixerConfig {
    pub sample_rate: u32,
    /// Hard number of voice slots (real + virtual).
    pub max_voices: usize,
    /// Voices that may be mixed at once; the rest are virtualised (position tracked, not mixed).
    pub max_real_voices: usize,
    /// Voices with priority number <= this cannot be stolen by lower-priority ones.
    pub protected_priority_max: u8,
    pub command_capacity: usize,
    pub update_capacity: usize,
    pub event_capacity: usize,
    pub garbage_capacity: usize,
    /// Audibility (dB) below which a voice is virtualised.
    pub virtualize_below_db: f32,
    pub doppler_factor: f32,
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            sample_rate: 48_000,
            max_voices: 256,
            max_real_voices: 64,
            protected_priority_max: 2,
            command_capacity: 2048,
            update_capacity: 16_384,
            event_capacity: 8192,
            garbage_capacity: 2048,
            virtualize_below_db: -66.0,
            doppler_factor: 1.0,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Voice
// ---------------------------------------------------------------------------------------------

struct Voice {
    active: bool,
    id: u32,
    source: VoiceSource,
    bus: u16,
    priority: u8,
    group: u16,
    tag: u16,
    looping: bool,
    volume: f32,
    pitch: f32,
    user_lp_hz: f32,
    spatial: bool,
    profile: AttenuationProfile,
    pos: Vec3,
    vel: Vec3,
    fwd: Vec3,
    occ_target: f32,
    occ_cur: f32,
    cursor: f64,
    start_frame: u64,
    fade_in_frames: u32,
    stop_frame: u64,
    fade_out_frames: u32,
    reverb_send: f32,
    layer_min: f32,
    layer_width: f32,
    layer_gain: f32,
    layer_prev: f32,
    virtualized: bool,
    started: bool,
    primed: bool,
    gain_prev: f32,
    pan_prev: (f32, f32),
    lp_l: f32,
    lp_r: f32,
    bin: Binaural,
    audibility: f32,
    dist: f32,
    age: u64,
    doppler_prev: f32,
}

impl Voice {
    fn empty() -> Self {
        Self {
            active: false,
            id: 0,
            source: VoiceSource::None,
            bus: 0,
            priority: 5,
            group: 0,
            tag: 0,
            looping: false,
            volume: 1.0,
            pitch: 1.0,
            user_lp_hz: 0.0,
            spatial: false,
            profile: AttenuationProfile::default(),
            pos: Vec3::ZERO,
            vel: Vec3::ZERO,
            fwd: Vec3::Z,
            occ_target: 0.0,
            occ_cur: 0.0,
            cursor: 0.0,
            start_frame: 0,
            fade_in_frames: 0,
            stop_frame: u64::MAX,
            fade_out_frames: 0,
            reverb_send: 0.0,
            layer_min: 0.0,
            layer_width: 0.0,
            layer_gain: 1.0,
            layer_prev: 1.0,
            virtualized: false,
            started: false,
            primed: false,
            gain_prev: 0.0,
            pan_prev: (0.707, 0.707),
            lp_l: 0.0,
            lp_r: 0.0,
            bin: Binaural::new(),
            audibility: 0.0,
            dist: 0.0,
            age: 0,
            doppler_prev: 1.0,
        }
    }

    #[inline]
    fn env_at(&self, frame: u64) -> f32 {
        let mut e = 1.0f32;
        if self.fade_in_frames > 0 && frame >= self.start_frame {
            let d = (frame - self.start_frame) as f32;
            if d < self.fade_in_frames as f32 {
                e = d / self.fade_in_frames as f32;
            }
        }
        if self.stop_frame != u64::MAX && frame >= self.stop_frame {
            if self.fade_out_frames == 0 {
                return 0.0;
            }
            let d = (frame - self.stop_frame) as f32 / self.fade_out_frames as f32;
            e *= (1.0 - d).max(0.0);
        }
        e
    }

    fn envelope_active(&self, frame0: u64, n: usize) -> bool {
        let end = frame0 + n as u64;
        (self.fade_in_frames > 0 && frame0 < self.start_frame + u64::from(self.fade_in_frames) && end > self.start_frame)
            || (self.stop_frame != u64::MAX && end > self.stop_frame)
    }

    fn fully_faded(&self, frame: u64) -> bool {
        self.stop_frame != u64::MAX && frame >= self.stop_frame + u64::from(self.fade_out_frames)
    }
}

struct Scratch {
    src_l: Vec<f32>,
    src_r: Vec<f32>,
    vl: Vec<f32>,
    vr: Vec<f32>,
    mono: Vec<f32>,
    env: Vec<f32>,
}

impl Scratch {
    fn new() -> Self {
        let z = || vec![0.0f32; BLOCK];
        Self { src_l: z(), src_r: z(), vl: z(), vr: z(), mono: z(), env: z() }
    }
}

#[inline]
fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
    let c0 = y1;
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + c0
}

struct IdMap {
    ids: Vec<u32>,
    slots: Vec<u16>,
    mask: usize,
}

const ID_EMPTY: u32 = 0;
const ID_TOMB: u32 = u32::MAX;

impl IdMap {
    fn new(cap: usize) -> Self {
        let n = (cap * 4).next_power_of_two().max(16);
        Self { ids: vec![ID_EMPTY; n], slots: vec![0; n], mask: n - 1 }
    }
    #[inline]
    fn hash(&self, id: u32) -> usize {
        (id.wrapping_mul(2_654_435_761) >> 7) as usize & self.mask
    }
    fn insert(&mut self, id: u32, slot: u16) {
        let mut i = self.hash(id);
        loop {
            if self.ids[i] == ID_EMPTY || self.ids[i] == ID_TOMB {
                self.ids[i] = id;
                self.slots[i] = slot;
                return;
            }
            i = (i + 1) & self.mask;
        }
    }
    fn get(&self, id: u32) -> Option<u16> {
        let mut i = self.hash(id);
        for _ in 0..=self.mask {
            match self.ids[i] {
                ID_EMPTY => return None,
                x if x == id => return Some(self.slots[i]),
                _ => i = (i + 1) & self.mask,
            }
        }
        None
    }
    fn remove(&mut self, id: u32) {
        let mut i = self.hash(id);
        for _ in 0..=self.mask {
            match self.ids[i] {
                ID_EMPTY => return,
                x if x == id => {
                    self.ids[i] = ID_TOMB;
                    return;
                }
                _ => i = (i + 1) & self.mask,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ConcRule {
    max: u16,
    rule: ConcurrencyRule,
}

#[derive(Clone, Copy)]
struct Clock {
    running: bool,
    origin: u64,
    bpm: f64,
    beats_per_bar: u32,
    next_beat: u64,
    /// Beat number of `origin` (non-zero after a tempo change re-anchors the grid).
    base_beat: u64,
}

struct MusicRt {
    states: Vec<Option<Box<[StemDef]>>>,
    current: Option<u16>,
    pending: Option<(u64, u16, u32)>,
    stop_pending: Option<(u64, u32)>,
    intensity: f32,
}

#[derive(Clone, Copy, Default)]
struct DuckState {
    gain: f32,
}

// ---------------------------------------------------------------------------------------------
// Mixer
// ---------------------------------------------------------------------------------------------

pub struct AudioMixer {
    cfg: MixerConfig,
    sr: f32,
    graph: Box<CompiledBusGraph>,
    voices: Vec<Voice>,
    free: Vec<u16>,
    id_map: IdMap,
    order: Vec<u16>,
    rx_cmd: Consumer<Command>,
    rx_upd: Consumer<VoiceUpdate>,
    tx_evt: Producer<Event>,
    tx_garbage: Producer<Garbage>,
    stalled: Vec<Garbage>,
    shared: Arc<MixerShared>,
    listener: ListenerState,
    params: Vec<f32>,
    bindings: Box<[Binding]>,
    tag_volume: Vec<f32>,
    tag_pitch: Vec<f32>,
    tag_lp: Vec<f32>,
    meta_inputs: Vec<f32>,
    meta_input_set: Vec<bool>,
    duck_rules: Box<[DuckRt]>,
    duck_state: Vec<DuckState>,
    conc: [ConcRule; MAX_CONCURRENCY_GROUPS],
    clock: Clock,
    music: MusicRt,
    reverb_bus: Option<u16>,
    reverb_send_scale: f32,
    doppler_factor: f32,
    max_real: usize,
    frame: u64,
    next_internal_id: u32,
    tap: Option<Box<FloatWriter>>,
    scratch: Scratch,
    callback_started_ns_max: u64,
}

impl AudioMixer {
    pub fn new(cfg: MixerConfig, graph: CompiledBusGraph) -> (Self, MixerHandle) {
        let (ctx, crx) = channel::<Command>(cfg.command_capacity);
        let (utx, urx) = channel::<VoiceUpdate>(cfg.update_capacity);
        let (etx, erx) = channel::<Event>(cfg.event_capacity);
        let (gtx, grx) = channel::<Garbage>(cfg.garbage_capacity);
        let shared = Arc::new(MixerShared::new());
        let cap = cfg.max_voices.clamp(4, 4096);
        let mut voices = Vec::with_capacity(cap);
        voices.resize_with(cap, Voice::empty);
        let free: Vec<u16> = (0..cap as u16).rev().collect();
        let reverb_bus = graph.index_of(super::bus::REVERB_BUS);
        let mixer = Self {
            sr: cfg.sample_rate.max(8_000) as f32,
            max_real: cfg.max_real_voices.max(1),
            doppler_factor: cfg.doppler_factor,
            graph: Box::new(graph),
            voices,
            free,
            id_map: IdMap::new(cap),
            order: Vec::with_capacity(cap),
            rx_cmd: crx,
            rx_upd: urx,
            tx_evt: etx,
            tx_garbage: gtx,
            stalled: Vec::with_capacity(64),
            shared: shared.clone(),
            listener: ListenerState::default(),
            params: vec![0.0; MAX_PARAMS],
            bindings: Vec::new().into_boxed_slice(),
            tag_volume: vec![1.0; MAX_TAGS],
            tag_pitch: vec![1.0; MAX_TAGS],
            tag_lp: vec![0.0; MAX_TAGS],
            meta_inputs: vec![0.0; MAX_TAGS * MAX_META_INPUTS],
            meta_input_set: vec![false; MAX_TAGS * MAX_META_INPUTS],
            duck_rules: Vec::new().into_boxed_slice(),
            duck_state: vec![DuckState { gain: 1.0 }; super::bus::MAX_BUSES],
            conc: [ConcRule { max: 0, rule: ConcurrencyRule::StopOldest }; MAX_CONCURRENCY_GROUPS],
            clock: Clock { running: false, origin: 0, bpm: 120.0, beats_per_bar: 4, next_beat: 0, base_beat: 0 },
            music: MusicRt {
                states: (0..MAX_MUSIC_STATES).map(|_| None).collect(),
                current: None,
                pending: None,
                stop_pending: None,
                intensity: 1.0,
            },
            reverb_bus,
            reverb_send_scale: 1.0,
            tap: None,
            scratch: Scratch::new(),
            callback_started_ns_max: 0,
            frame: 0,
            next_internal_id: INTERNAL_ID_BASE,
            cfg,
        };
        let handle = MixerHandle { commands: ctx, updates: utx, events: erx, garbage: grx, shared };
        (mixer, handle)
    }

    pub fn sample_rate(&self) -> u32 {
        self.sr as u32
    }

    pub fn frame(&self) -> u64 {
        self.frame
    }

    pub fn active_voice_count(&self) -> usize {
        self.voices.iter().filter(|v| v.active).count()
    }

    /// Change the processing rate when the OS device runs at a different rate than requested.
    /// Rebuilds sample-rate-dependent effect state, so it allocates: call it before real playback
    /// starts (the device wrappers do this on the first callback only).
    pub fn retune(&mut self, sample_rate: u32, rebuild: &dyn Fn(f32) -> Option<CompiledBusGraph>) {
        let sr = sample_rate.max(8_000);
        if sr as f32 == self.sr {
            return;
        }
        self.sr = sr as f32;
        if let Some(g) = rebuild(self.sr) {
            *self.graph = g;
        }
    }

    // ---- garbage / events ------------------------------------------------------------------

    fn retire(&mut self, g: Garbage) {
        if let Err(g) = self.tx_garbage.push(g) {
            if self.stalled.len() < self.stalled.capacity() {
                self.stalled.push(g);
            } else {
                // Both queues are full: keep it alive until space frees rather than free here.
                self.shared.garbage_stalls.fetch_add(1, Ordering::Relaxed);
                std::mem::forget(g);
            }
        }
    }

    fn flush_stalled(&mut self) {
        while let Some(g) = self.stalled.pop() {
            if let Err(g) = self.tx_garbage.push(g) {
                self.stalled.push(g);
                break;
            }
        }
    }

    #[inline]
    fn emit(&mut self, e: Event) {
        if self.tx_evt.push(e).is_err() {
            self.shared.events_dropped.fetch_add(1, Ordering::Relaxed);
        }
    }

    // ---- timeline ----------------------------------------------------------------------------

    fn resolve(&self, q: Quantize) -> u64 {
        match q {
            Quantize::Immediate => self.frame,
            Quantize::AtFrame(f) => f.max(self.frame),
            Quantize::NextBeat | Quantize::NextBar | Quantize::Subdivision(_) => {
                if !self.clock.running {
                    return self.frame;
                }
                let beat = self.sr as f64 * 60.0 / self.clock.bpm.max(1.0);
                let elapsed = self.frame.saturating_sub(self.clock.origin) as f64;
                match q {
                    Quantize::Subdivision(n) => {
                        let unit = beat / f64::from(n.max(1));
                        let k = (elapsed / unit - 1e-9).ceil().max(0.0);
                        self.clock.origin + (k * unit).round() as u64
                    }
                    _ => {
                        let mut k = (elapsed / beat - 1e-9).ceil().max(0.0) as u64;
                        if q == Quantize::NextBar {
                            let bpb = u64::from(self.clock.beats_per_bar.max(1));
                            while !(self.clock.base_beat + k).is_multiple_of(bpb) {
                                k += 1;
                            }
                        }
                        self.clock.origin + (k as f64 * beat).round() as u64
                    }
                }
            }
        }
    }

    // ---- command processing ------------------------------------------------------------------

    fn drain_commands(&mut self) {
        self.flush_stalled();
        while let Some(u) = self.rx_upd.pop() {
            if let Some(slot) = self.id_map.get(u.id) {
                let v = &mut self.voices[usize::from(slot)];
                v.pos = Vec3::from_array(u.position);
                v.vel = Vec3::from_array(u.velocity);
                v.occ_target = u.occlusion_db.max(0.0);
            }
        }
        while let Some(cmd) = self.rx_cmd.pop() {
            self.apply(cmd);
        }
    }

    fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Play(p) => self.start_voice(p),
            Command::Stop { id, fade_frames } => {
                if let Some(slot) = self.id_map.get(id) {
                    let frame = self.frame;
                    let v = &mut self.voices[usize::from(slot)];
                    if v.stop_frame == u64::MAX || v.stop_frame > frame {
                        v.stop_frame = frame;
                        v.fade_out_frames = fade_frames;
                    }
                    if let VoiceSource::Graph(g) = &mut v.source {
                        g.release_at(frame);
                    }
                }
            }
            Command::StopTag { tag, fade_frames } => {
                let frame = self.frame;
                for v in self.voices.iter_mut().filter(|v| v.active && v.tag == tag) {
                    if v.stop_frame == u64::MAX || v.stop_frame > frame {
                        v.stop_frame = frame;
                        v.fade_out_frames = fade_frames;
                    }
                }
            }
            Command::SetVoice { id, volume, pitch, lowpass_hz } => {
                if let Some(slot) = self.id_map.get(id) {
                    let v = &mut self.voices[usize::from(slot)];
                    if volume.is_finite() {
                        v.volume = volume.clamp(0.0, 8.0);
                    }
                    if pitch.is_finite() {
                        v.pitch = pitch.clamp(0.05, 8.0);
                    }
                    if lowpass_hz.is_finite() {
                        v.user_lp_hz = lowpass_hz.max(0.0);
                    }
                }
            }
            Command::SetListener(l) => self.listener = l,
            Command::SetBusGraph(g) => {
                self.reverb_bus = g.index_of(super::bus::REVERB_BUS);
                let old = std::mem::replace(&mut self.graph, g);
                self.retire(Garbage::Graph(old));
            }
            Command::SetBusGainDb { bus, gain_db } => {
                if let Some(b) = self.graph.buses.get_mut(usize::from(bus)) {
                    b.gain_db = gain_db.clamp(-96.0, 24.0);
                }
            }
            Command::SetBusMuted { bus, muted } => {
                if let Some(b) = self.graph.buses.get_mut(usize::from(bus)) {
                    b.muted = muted;
                }
            }
            Command::SetBusUserGain { bus, gain } => {
                if let Some(b) = self.graph.buses.get_mut(usize::from(bus)) {
                    b.user_gain = gain.clamp(0.0, 4.0);
                }
            }
            Command::SetEffectParam { bus, effect, param, value } => {
                let sr = self.sr;
                if let Some(fx) = self
                    .graph
                    .buses
                    .get_mut(usize::from(bus))
                    .and_then(|b| b.effects.get_mut(usize::from(effect)))
                {
                    fx.set_param(param, value, sr);
                }
            }
            Command::SetParam { id, value } => {
                if let Some(p) = self.params.get_mut(usize::from(id)) {
                    *p = value;
                }
            }
            Command::SetBindings(b) => {
                // Reset every binding target to neutral, then install the new set.
                self.tag_volume.fill(1.0);
                self.tag_pitch.fill(1.0);
                self.tag_lp.fill(0.0);
                self.meta_input_set.fill(false);
                for bus in self.graph.buses.iter_mut() {
                    bus.mod_gain_db = 0.0;
                }
                let old = std::mem::replace(&mut self.bindings, b);
                self.retire(Garbage::Bindings(old));
            }
            Command::SetDuckRules(r) => {
                let old = std::mem::replace(&mut self.duck_rules, r);
                self.retire(Garbage::Duck(old));
            }
            Command::SetConcurrency { group, max, rule } => {
                if let Some(c) = self.conc.get_mut(usize::from(group)) {
                    *c = ConcRule { max, rule };
                }
            }
            Command::ClockStart { bpm, beats_per_bar } => {
                self.clock = Clock {
                    running: true,
                    origin: self.frame,
                    bpm: bpm.clamp(10.0, 400.0),
                    beats_per_bar: beats_per_bar.max(1),
                    next_beat: self.frame,
                    base_beat: 0,
                };
            }
            Command::ClockStop => self.clock.running = false,
            Command::ClockSetTempo { bpm } => self.set_tempo(bpm),
            Command::DefineMusicState { index, stems } => {
                if let Some(slot) = self.music.states.get_mut(usize::from(index)) {
                    if let Some(old) = slot.replace(stems) {
                        self.retire(Garbage::Stems(old));
                    }
                } else {
                    self.retire(Garbage::Stems(stems));
                }
            }
            Command::MusicTransition { state, when, fade_frames } => {
                let at = self.resolve(when);
                self.music.pending = Some((at, state, fade_frames));
            }
            Command::MusicStop { fade_frames } => {
                self.music.stop_pending = Some((self.frame, fade_frames));
            }
            Command::SetTap(t) => {
                if let Some(old) = std::mem::replace(&mut self.tap, t) {
                    self.retire(Garbage::Tap(old));
                }
            }
            Command::SetReverbSendScale(s) => self.reverb_send_scale = s.clamp(0.0, 4.0),
            Command::SetDopplerFactor(d) => self.doppler_factor = d.clamp(0.0, 4.0),
            Command::SetMaxRealVoices(n) => self.max_real = (n as usize).max(1),
            Command::MetaInput { id, input, value } => {
                if let Some(slot) = self.id_map.get(id) {
                    if let VoiceSource::Graph(g) = &mut self.voices[usize::from(slot)].source {
                        g.set_input(usize::from(input), value);
                    }
                }
            }
            Command::MetaTrigger { id, input, when } => {
                let at = self.resolve(when);
                if let Some(slot) = self.id_map.get(id) {
                    if let VoiceSource::Graph(g) = &mut self.voices[usize::from(slot)].source {
                        g.trigger_at(usize::from(input), at);
                    }
                }
            }
            Command::MetaRelease { id, when } => {
                let at = self.resolve(when);
                if let Some(slot) = self.id_map.get(id) {
                    let v = &mut self.voices[usize::from(slot)];
                    if let VoiceSource::Graph(g) = &mut v.source {
                        g.release_at(at);
                    }
                }
            }
        }
    }

    fn set_tempo(&mut self, bpm: f64) {
        let bpm = bpm.clamp(10.0, 400.0);
        if self.clock.running && (bpm - self.clock.bpm).abs() > 1e-6 {
            // Re-anchor on the most recent beat boundary so beat and bar numbering stay continuous.
            let old_beat = self.sr as f64 * 60.0 / self.clock.bpm;
            let whole = (self.frame.saturating_sub(self.clock.origin) as f64 / old_beat).floor();
            self.clock.origin += (whole * old_beat).round() as u64;
            self.clock.base_beat += whole as u64;
            self.clock.next_beat = self.frame.max(self.clock.origin);
        }
        self.clock.bpm = bpm;
    }

    fn concurrency_victim(&self, p: &PlayParams, new_audibility: f32) -> Result<Option<usize>, ()> {
        let c = self.conc[usize::from(p.group) % MAX_CONCURRENCY_GROUPS];
        if p.group == 0 || c.max == 0 {
            return Ok(None);
        }
        let mut count = 0usize;
        let mut victim: Option<usize> = None;
        let better = |rule: ConcurrencyRule, a: &Voice, b: &Voice| -> bool {
            // true when `a` is a better victim than `b`
            match rule {
                ConcurrencyRule::StopOldest | ConcurrencyRule::PreventNew => a.age > b.age,
                ConcurrencyRule::StopQuietest => a.audibility < b.audibility,
                ConcurrencyRule::StopFarthest => a.dist > b.dist,
                ConcurrencyRule::StopLowestPriority => {
                    (a.priority, -a.audibility) > (b.priority, -b.audibility)
                }
            }
        };
        for (i, v) in self.voices.iter().enumerate() {
            if v.active && v.group == p.group && v.stop_frame == u64::MAX {
                count += 1;
                if victim.is_none_or(|j| better(c.rule, v, &self.voices[j])) {
                    victim = Some(i);
                }
            }
        }
        if count < usize::from(c.max) {
            return Ok(None);
        }
        let Some(vi) = victim else { return Ok(None) };
        let v = &self.voices[vi];
        match c.rule {
            ConcurrencyRule::PreventNew => Err(()),
            ConcurrencyRule::StopOldest => Ok(Some(vi)),
            ConcurrencyRule::StopQuietest if new_audibility < v.audibility => Err(()),
            ConcurrencyRule::StopFarthest => {
                let d = (Vec3::from_array(p.position) - Vec3::from_array(self.listener.position)).length();
                if p.spatial && d > v.dist {
                    Err(())
                } else {
                    Ok(Some(vi))
                }
            }
            ConcurrencyRule::StopLowestPriority if p.priority > v.priority => Err(()),
            _ => Ok(Some(vi)),
        }
    }

    fn start_voice(&mut self, mut p: PlayParams) {
        let lpos = Vec3::from_array(self.listener.position);
        let dist = (Vec3::from_array(p.position) - lpos).length();
        let est = if p.spatial { p.volume * p.profile.gain(dist) } else { p.volume };

        match self.concurrency_victim(&p, est) {
            Err(()) => {
                self.emit(Event::VoiceRejected { id: p.id });
                self.retire(Garbage::Source(std::mem::replace(&mut p.source, VoiceSource::None)));
                return;
            }
            Ok(Some(vi)) => {
                let frame = self.frame;
                let v = &mut self.voices[vi];
                v.stop_frame = frame;
                v.fade_out_frames = FAST_FADE_FRAMES;
            }
            Ok(None) => {}
        }

        let slot = if let Some(s) = self.free.pop() {
            usize::from(s)
        } else {
            // No free slot: steal the least important unprotected voice if the new one outranks it.
            let protected = self.cfg.protected_priority_max;
            let mut victim: Option<usize> = None;
            for (i, v) in self.voices.iter().enumerate() {
                if !v.active || v.priority <= protected && p.priority > protected {
                    continue;
                }
                let worse = |a: &Voice, b: &Voice| (a.priority, -a.audibility) > (b.priority, -b.audibility);
                if victim.is_none_or(|j| worse(v, &self.voices[j])) {
                    victim = Some(i);
                }
            }
            match victim {
                Some(vi) if self.voices[vi].priority > p.priority
                    || (self.voices[vi].priority == p.priority && self.voices[vi].audibility < est) =>
                {
                    let id = self.voices[vi].id;
                    self.release_slot(vi);
                    self.emit(Event::VoiceFinished { id });
                    self.free.pop().map(usize::from).unwrap_or(vi)
                }
                _ => {
                    self.emit(Event::VoiceRejected { id: p.id });
                    self.retire(Garbage::Source(std::mem::replace(&mut p.source, VoiceSource::None)));
                    return;
                }
            }
        };

        let start = self.resolve(p.start);
        let v = &mut self.voices[slot];
        let stale = std::mem::replace(&mut v.source, VoiceSource::None);
        *v = Voice::empty();
        v.source = p.source;
        v.active = true;
        v.id = p.id;
        v.bus = p.bus.min(self.graph.bus_count().saturating_sub(1) as u16);
        v.priority = p.priority.max(1);
        v.group = p.group;
        v.tag = p.tag.min(MAX_TAGS as u16 - 1);
        v.looping = p.looping;
        v.volume = p.volume.clamp(0.0, 8.0);
        v.pitch = p.pitch.clamp(0.05, 8.0);
        v.user_lp_hz = p.lowpass_hz.max(0.0);
        v.spatial = p.spatial;
        v.profile = p.profile;
        v.pos = Vec3::from_array(p.position);
        v.vel = Vec3::from_array(p.velocity);
        v.fwd = Vec3::from_array(p.forward);
        v.start_frame = start;
        v.fade_in_frames = p.fade_in_frames;
        v.reverb_send = p.reverb_send;
        v.layer_min = p.layer_min;
        v.layer_width = p.layer_width;
        v.layer_gain = if p.layer_min > 0.0 { 0.0 } else { 1.0 };
        v.layer_prev = v.layer_gain;
        v.dist = dist;
        v.audibility = est;
        if p.stop_after_frames != u64::MAX {
            v.stop_frame = start + p.stop_after_frames;
            v.fade_out_frames = 0;
        }
        let id = v.id;
        self.id_map.insert(id, slot as u16);
        if !matches!(stale, VoiceSource::None) {
            self.retire(Garbage::Source(stale));
        }
    }

    fn release_slot(&mut self, i: usize) {
        let id = self.voices[i].id;
        self.id_map.remove(id);
        let src = std::mem::replace(&mut self.voices[i].source, VoiceSource::None);
        self.voices[i].active = false;
        self.free.push(i as u16);
        if !matches!(src, VoiceSource::None) {
            self.retire(Garbage::Source(src));
        }
    }

    // ---- block rendering ---------------------------------------------------------------------

    /// Render interleaved stereo into `out` (any length; processed in blocks of up to 256 frames).
    pub fn render(&mut self, out: &mut [f32]) {
        let t0 = Instant::now();
        self.drain_commands();
        let total = out.len() / 2;
        let mut done = 0;
        while done < total {
            let n = (total - done).min(BLOCK);
            self.render_block(&mut out[done * 2..(done + n) * 2], n);
            done += n;
        }
        if out.len() % 2 == 1 {
            let last = out.len() - 1;
            out[last] = 0.0;
        }
        if let Some(t) = self.tap.as_mut() {
            t.write(&out[..total * 2]);
        }
        let ns = t0.elapsed().as_nanos() as u64;
        let s = &self.shared;
        s.callbacks.fetch_add(1, Ordering::Relaxed);
        s.last_callback_ns.store(ns, Ordering::Relaxed);
        s.total_callback_ns.fetch_add(ns, Ordering::Relaxed);
        if ns > self.callback_started_ns_max {
            self.callback_started_ns_max = ns;
            s.max_callback_ns.store(ns, Ordering::Relaxed);
        }
    }

    fn render_block(&mut self, out: &mut [f32], n: usize) {
        let frame0 = self.frame;
        let dt = n as f32 / self.sr;
        for b in self.graph.buses.iter_mut() {
            b.in_l[..n].fill(0.0);
            b.in_r[..n].fill(0.0);
            b.active = false;
        }

        self.update_clock(frame0, n);
        self.evaluate_bindings(dt);
        self.update_music(frame0, n);
        self.render_voices(frame0, n);
        self.update_ducking(n, dt);
        self.process_buses(n);

        // Master -> output (bus 0 is always the master).
        let m = &self.graph.buses[0];
        for i in 0..n {
            let (l, r) = (m.out_l[i], m.out_r[i]);
            out[i * 2] = if l.is_finite() { l.clamp(-1.0, 1.0) } else { 0.0 };
            out[i * 2 + 1] = if r.is_finite() { r.clamp(-1.0, 1.0) } else { 0.0 };
        }
        self.frame += n as u64;
        self.shared.frames_rendered.fetch_add(n as u64, Ordering::Relaxed);
        self.shared.clock_frame.store(self.frame, Ordering::Relaxed);
        self.publish_meters();
    }

    fn update_clock(&mut self, frame0: u64, n: usize) {
        if !self.clock.running {
            return;
        }
        let beat = self.sr as f64 * 60.0 / self.clock.bpm;
        let end = frame0 + n as u64;
        loop {
            let elapsed_beats = (self.clock.next_beat.saturating_sub(self.clock.origin)) as f64 / beat;
            let idx = elapsed_beats.round() as u64;
            let at = self.clock.origin + (idx as f64 * beat).round() as u64;
            if at >= end {
                break;
            }
            if at >= frame0 {
                let bpb = u64::from(self.clock.beats_per_bar);
                let abs = self.clock.base_beat + idx;
                self.emit(Event::Beat { index: abs, bar: (abs / bpb) as u32, beat: (abs % bpb) as u32, frame: at });
            }
            let next_idx = idx + 1;
            self.clock.next_beat = self.clock.origin + (next_idx as f64 * beat).round() as u64;
            if self.clock.next_beat <= at {
                self.clock.next_beat = at + 1;
            }
        }
    }

    fn evaluate_bindings(&mut self, dt: f32) {
        for i in 0..self.bindings.len() {
            let b = &mut self.bindings[i];
            let raw = self.params.get(usize::from(b.param)).copied().unwrap_or(0.0);
            let v = b.evaluate(raw, dt);
            let target = b.target;
            match target {
                ModTarget::BusGainDb { bus } => {
                    if let Some(bu) = self.graph.buses.get_mut(usize::from(bus)) {
                        bu.mod_gain_db = v;
                    }
                }
                ModTarget::EffectParam { bus, effect, param } => {
                    let sr = self.sr;
                    if let Some(fx) = self
                        .graph
                        .buses
                        .get_mut(usize::from(bus))
                        .and_then(|b| b.effects.get_mut(usize::from(effect)))
                    {
                        fx.set_param(param, v, sr);
                    }
                }
                ModTarget::VoiceVolume { tag } => self.tag_volume[usize::from(tag) % MAX_TAGS] = v.max(0.0),
                ModTarget::VoicePitch { tag } => self.tag_pitch[usize::from(tag) % MAX_TAGS] = v.max(0.05),
                ModTarget::VoiceLowpassHz { tag } => self.tag_lp[usize::from(tag) % MAX_TAGS] = v.max(0.0),
                ModTarget::MetaInput { tag, input } => {
                    let k = (usize::from(tag) % MAX_TAGS) * MAX_META_INPUTS + usize::from(input).min(MAX_META_INPUTS - 1);
                    self.meta_inputs[k] = v;
                    self.meta_input_set[k] = true;
                }
                ModTarget::ClockTempo => {
                    if (f64::from(v) - self.clock.bpm).abs() > 1e-3 {
                        self.set_tempo(f64::from(v));
                    }
                }
                ModTarget::MusicIntensity => self.music.intensity = v.clamp(0.0, 1.0),
            }
        }
    }

    fn update_music(&mut self, frame0: u64, n: usize) {
        let end = frame0 + n as u64;
        if let Some((at, fade)) = self.music.stop_pending.take() {
            self.fade_music_out(at.max(frame0), fade);
            self.music.current = None;
        }
        if let Some((at, state, fade)) = self.music.pending {
            if at < end {
                self.music.pending = None;
                self.fade_music_out(at, fade);
                self.music.current = None;
                let nstems = self.music.states.get(usize::from(state)).and_then(|s| s.as_ref()).map_or(0, |s| s.len());
                for k in 0..nstems {
                    let stem = match self.music.states[usize::from(state)].as_ref() {
                        Some(s) => s[k].clone(),
                        None => break,
                    };
                    let id = self.next_internal_id;
                    self.next_internal_id = self.next_internal_id.wrapping_add(1).max(INTERNAL_ID_BASE);
                    let mut p = PlayParams::new(id, VoiceSource::Clip(stem.clip.clone()), stem.bus);
                    p.looping = true;
                    p.priority = 1;
                    p.tag = MUSIC_TAG;
                    p.group = 0;
                    p.volume = db_lin(stem.gain_db);
                    p.start = Quantize::AtFrame(at);
                    p.fade_in_frames = fade;
                    p.layer_min = stem.min_intensity;
                    p.layer_width = stem.fade_width.max(0.01);
                    // Stems reach the mixer through the same path as any voice (concurrency does not apply).
                    self.start_voice(p);
                    drop(stem);
                }
                self.music.current = Some(state);
                self.emit(Event::MusicStarted { state, frame: at });
            }
        }
        // Layer gating from the intensity parameter.
        let intensity = self.music.intensity;
        for v in self.voices.iter_mut().filter(|v| v.active && v.tag == MUSIC_TAG) {
            v.layer_prev = v.layer_gain;
            v.layer_gain = if v.layer_min <= 0.0 {
                1.0
            } else {
                let t = ((intensity - v.layer_min) / v.layer_width.max(0.01)).clamp(0.0, 1.0);
                t * t * (3.0 - 2.0 * t)
            };
        }
    }

    fn fade_music_out(&mut self, at: u64, fade: u32) {
        for v in self.voices.iter_mut().filter(|v| v.active && v.tag == MUSIC_TAG) {
            if v.stop_frame == u64::MAX || v.stop_frame > at {
                v.stop_frame = at;
                v.fade_out_frames = fade;
            }
        }
    }

    fn render_voices(&mut self, frame0: u64, n: usize) {
        let l = &self.listener;
        let lpos = Vec3::from_array(l.position);
        let lvel = Vec3::from_array(l.velocity);
        let right = Vec3::from_array(l.right).try_normalize().unwrap_or(Vec3::X);
        let fwd = Vec3::from_array(l.forward).try_normalize().unwrap_or(Vec3::NEG_Z);
        let up = Vec3::from_array(l.up).try_normalize().unwrap_or(Vec3::Y);
        let sr = self.sr;
        let end = frame0 + n as u64;
        let virt_thresh = db_lin(self.cfg.virtualize_below_db);

        // Pass 1: audibility and end-of-life, collect real-voice candidates.
        self.order.clear();
        for i in 0..self.voices.len() {
            if !self.voices[i].active {
                continue;
            }
            let v = &mut self.voices[i];
            v.age += n as u64;
            if v.fully_faded(frame0) {
                let id = v.id;
                self.release_slot(i);
                self.emit(Event::VoiceFinished { id });
                continue;
            }
            if v.start_frame >= end {
                continue; // pending start: nothing to do this block
            }
            let to_src = v.pos - lpos;
            let dist = to_src.length();
            v.dist = dist;
            let tagv = self.tag_volume[usize::from(v.tag) % MAX_TAGS];
            let base = v.volume * tagv * v.layer_gain;
            v.audibility = if v.spatial {
                let occ = if v.profile.occlusion { db_lin(-v.occ_target) } else { 1.0 };
                base * v.profile.gain(dist) * occ
            } else {
                base
            };
            let streaming_wait = matches!(&v.source, VoiceSource::Stream(s) if !s.ready());
            if streaming_wait {
                continue;
            }
            self.order.push(i as u16);
        }

        // Pass 2: choose which candidates are real.
        let real_cap = self.max_real;
        let voices = &self.voices;
        if self.order.len() > real_cap {
            self.order.select_nth_unstable_by(real_cap, |&a, &b| {
                let (va, vb) = (&voices[usize::from(a)], &voices[usize::from(b)]);
                va.priority.cmp(&vb.priority).then(vb.audibility.total_cmp(&va.audibility))
            });
        }
        let order_len = self.order.len();
        let mut real = 0u32;
        let mut virt = 0u32;
        for k in 0..order_len {
            let i = usize::from(self.order[k]);
            let want_virtual = {
                let v = &self.voices[i];
                k >= real_cap || (v.audibility < virt_thresh && v.tag != MUSIC_TAG)
            };
            let was_virtual = self.voices[i].virtualized;
            if want_virtual != was_virtual {
                self.voices[i].virtualized = want_virtual;
                let id = self.voices[i].id;
                self.emit(Event::VoiceVirtualized { id, virtualized: want_virtual });
            }
            if want_virtual {
                virt += 1;
                self.advance_virtual(i, frame0, n);
            } else {
                real += 1;
                self.render_voice(i, frame0, n, lpos, lvel, right, up, fwd, sr);
            }
        }
        let active = self.voices.iter().filter(|v| v.active).count() as u32;
        self.shared.active_voices.store(active, Ordering::Relaxed);
        self.shared.real_voices.store(real, Ordering::Relaxed);
        self.shared.virtual_voices.store(virt, Ordering::Relaxed);
    }

    fn advance_virtual(&mut self, i: usize, frame0: u64, n: usize) {
        let skip = self.voices[i].start_frame.saturating_sub(frame0).min(n as u64) as usize;
        let live = n - skip;
        let sr = self.sr;
        let tagp = self.tag_pitch[usize::from(self.voices[i].tag) % MAX_TAGS];
        let v = &mut self.voices[i];
        v.started = true;
        match &mut v.source {
            VoiceSource::Clip(c) => {
                let step = f64::from(c.sample_rate) / f64::from(sr) * f64::from(v.pitch * tagp);
                v.cursor += step * live as f64;
                let frames = c.frames() as f64;
                if v.cursor >= frames {
                    if v.looping && frames > 0.0 {
                        v.cursor %= frames;
                    } else {
                        let id = v.id;
                        self.release_slot(i);
                        self.emit(Event::VoiceFinished { id });
                    }
                }
            }
            VoiceSource::Stream(s) => {
                let step = f64::from(s.handle.sample_rate) / f64::from(sr) * f64::from(v.pitch * tagp);
                s.skip((step * live as f64) as usize);
                if s.at_end() {
                    let id = v.id;
                    self.release_slot(i);
                    self.emit(Event::VoiceFinished { id });
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_voice(
        &mut self,
        i: usize,
        frame0: u64,
        n: usize,
        lpos: Vec3,
        lvel: Vec3,
        right: Vec3,
        up: Vec3,
        fwd: Vec3,
        sr: f32,
    ) {
        let tag = usize::from(self.voices[i].tag) % MAX_TAGS;
        let tagv = self.tag_volume[tag];
        let tagp = self.tag_pitch[tag];
        let tag_lp = self.tag_lp[tag];
        let doppler_factor = self.doppler_factor;
        let reverb_scale = self.reverb_send_scale;
        let reverb_bus = self.reverb_bus;
        let meta_in_base = tag * MAX_META_INPUTS;
        let Self { voices, scratch, graph, meta_inputs, meta_input_set, shared, tx_evt, .. } = self;
        let v = &mut voices[i];
        let sc = scratch;

        let skip = v.start_frame.saturating_sub(frame0).min(n as u64) as usize;
        if !v.started {
            v.started = true;
            let _ = tx_evt.push(Event::VoiceStarted { id: v.id, frame: v.start_frame.max(frame0) });
        }

        // ---- spatial parameters ----
        let mut gain = v.volume * tagv * v.layer_gain;
        let mut cutoff = if v.user_lp_hz > 0.0 { v.user_lp_hz } else { 20_000.0 };
        if tag_lp > 0.0 {
            cutoff = cutoff.min(tag_lp);
        }
        let mut pitch = v.pitch * tagp;
        let mut dir_ls = Vec3::Z;
        let mut pan = (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2);
        let mut bin_params = BinauralParams::NEUTRAL;
        let mut binaural = false;
        if v.spatial {
            let to_src = v.pos - lpos;
            let dist = to_src.length();
            let dir_world = if dist > 1e-4 { to_src / dist } else { fwd };
            gain *= v.profile.gain(dist);
            if v.profile.occlusion {
                v.occ_cur += (v.occ_target - v.occ_cur) * 0.35;
                gain *= db_lin(-v.occ_cur);
                if v.occ_cur > 0.05 {
                    cutoff = cutoff.min((20_000.0 * (-v.occ_cur * 0.1).exp()).max(300.0));
                }
            }
            if v.profile.air_absorption > 0.0 {
                cutoff = cutoff.min(air_absorption_cutoff(dist, v.profile.air_absorption));
            }
            let (cone_g, cone_lp) = v.profile.cone_response(v.fwd, -dir_world);
            gain *= cone_g;
            if cone_lp > 0.0 {
                cutoff = cutoff.min(cone_lp);
            }
            if v.profile.doppler > 0.0 && doppler_factor > 0.0 {
                let target = doppler_ratio(lpos, lvel, v.pos, v.vel, v.profile.doppler * doppler_factor);
                // smooth the pitch change across blocks to avoid zipper noise
                v.doppler_prev += (target - v.doppler_prev) * 0.5;
                pitch *= v.doppler_prev;
            }
            dir_ls = to_listener_space(dir_world, right, up, fwd);
            let spread = if v.profile.spread_radius > 0.0 { (1.0 - dist / v.profile.spread_radius).clamp(0.0, 1.0) } else { 0.0 };
            match v.profile.spatial_mode {
                SpatialMode::Pan => pan = pan_gains(dir_ls.x, spread),
                SpatialMode::Binaural => {
                    binaural = true;
                    bin_params = BinauralParams::from_direction(dir_ls, sr);
                }
            }
        }

        // Procedural graph inputs bound through modulation
        if let VoiceSource::Graph(g) = &mut v.source {
            for k in 0..MAX_META_INPUTS {
                if meta_input_set[meta_in_base + k] {
                    g.set_input(k, meta_inputs[meta_in_base + k]);
                }
            }
        }

        // ---- source generation (at output rate, mono or stereo) ----
        let n_live = n - skip;
        sc.src_l[..n].fill(0.0);
        sc.src_r[..n].fill(0.0);
        let mut ended = false;
        let mut stereo = false;
        let mut underrun = false;
        match &mut v.source {
            VoiceSource::Clip(c) => {
                stereo = c.channels == 2;
                let frames = c.frames();
                let step = f64::from(c.sample_rate) / f64::from(sr) * f64::from(pitch);
                let (loop_start, loop_end) = match c.loop_region {
                    Some((a, b)) if v.looping && b > a && b <= frames => (a as f64, b as f64),
                    _ => (0.0, frames as f64),
                };
                if frames == 0 {
                    ended = true;
                }
                for k in skip..n {
                    if ended {
                        break;
                    }
                    if v.cursor >= loop_end {
                        if v.looping {
                            v.cursor = loop_start + (v.cursor - loop_end) % (loop_end - loop_start).max(1.0);
                        } else {
                            ended = true;
                            break;
                        }
                    }
                    let i1 = v.cursor as usize;
                    let t = (v.cursor - i1 as f64) as f32;
                    let idx = |off: isize| -> usize {
                        let j = i1 as isize + off;
                        if j < 0 {
                            0
                        } else if (j as f64) >= loop_end {
                            if v.looping {
                                (loop_start as usize) + (j as usize - loop_end as usize) % ((loop_end - loop_start) as usize).max(1)
                            } else {
                                frames - 1
                            }
                        } else {
                            j as usize
                        }
                    };
                    let (a, b, cc, d) = (idx(-1), i1, idx(1), idx(2));
                    sc.src_l[k] = hermite(c.sample(a, 0), c.sample(b, 0), c.sample(cc, 0), c.sample(d, 0), t);
                    if stereo {
                        sc.src_r[k] = hermite(c.sample(a, 1), c.sample(b, 1), c.sample(cc, 1), c.sample(d, 1), t);
                    }
                    v.cursor += step;
                }
            }
            VoiceSource::Stream(s) => {
                let ch = s.ch();
                stereo = ch == 2;
                let step = f64::from(s.handle.sample_rate) / f64::from(sr) * f64::from(pitch);
                s.started = true;
                for k in skip..n {
                    if !s.ensure() {
                        if s.at_end() {
                            ended = true;
                        } else {
                            underrun = true;
                        }
                        break;
                    }
                    let i1 = s.phase as usize;
                    let t = (s.phase - i1 as f64) as f32;
                    let g = |f: usize, c: usize| s.tmp[f * ch + c];
                    sc.src_l[k] = hermite(g(i1 - 1, 0), g(i1, 0), g(i1 + 1, 0), g(i1 + 2, 0), t);
                    if stereo {
                        sc.src_r[k] = hermite(g(i1 - 1, 1), g(i1, 1), g(i1 + 1, 1), g(i1 + 2, 1), t);
                    }
                    s.phase += step;
                }
            }
            VoiceSource::Graph(g) => {
                stereo = true;
                let (l, r) = (&mut sc.src_l[skip..n], &mut sc.src_r[skip..n]);
                g.render(frame0 + skip as u64, n_live, l, r);
                ended = g.is_finished();
            }
            VoiceSource::None => ended = true,
        }
        if underrun {
            shared.stream_underruns.fetch_add(1, Ordering::Relaxed);
            let _ = tx_evt.push(Event::StreamUnderrun { id: v.id });
        }
        if !stereo {
            let (src_l, src_r) = (&sc.src_l, &mut sc.src_r);
            src_r[..n].copy_from_slice(&src_l[..n]);
        }

        // ---- per-voice low-pass (occlusion / air / cone / user) ----
        if cutoff < 19_500.0 {
            let a = one_pole_coeff(cutoff, sr);
            for k in skip..n {
                v.lp_l += a * (sc.src_l[k] - v.lp_l);
                v.lp_r += a * (sc.src_r[k] - v.lp_r);
                sc.src_l[k] = v.lp_l;
                sc.src_r[k] = v.lp_r;
            }
        } else {
            v.lp_l = sc.src_l[n - 1];
            v.lp_r = sc.src_r[n - 1];
        }

        // ---- envelope ----
        if v.envelope_active(frame0, n) {
            for k in 0..n {
                sc.env[k] = v.env_at(frame0 + k as u64);
            }
            for k in 0..n {
                sc.src_l[k] *= sc.env[k];
                sc.src_r[k] *= sc.env[k];
            }
        }

        // ---- spatialise into vl/vr ----
        sc.vl[..n].fill(0.0);
        sc.vr[..n].fill(0.0);
        if !v.primed {
            v.primed = true;
            v.gain_prev = gain;
            v.pan_prev = pan;
            v.doppler_prev = 1.0;
        }
        let g0 = v.gain_prev;
        let g1 = gain;
        if v.spatial {
            for k in 0..n {
                sc.mono[k] = 0.5 * (sc.src_l[k] + sc.src_r[k]);
            }
            if binaural {
                let (vl, vr) = (&mut sc.vl, &mut sc.vr);
                v.bin.process(&sc.mono[..n], &bin_params, g0, g1, &mut vl[..n], &mut vr[..n]);
            } else {
                let inv = 1.0 / n as f32;
                for k in 0..n {
                    let t = (k + 1) as f32 * inv;
                    let g = g0 + (g1 - g0) * t;
                    let pl = v.pan_prev.0 + (pan.0 - v.pan_prev.0) * t;
                    let pr = v.pan_prev.1 + (pan.1 - v.pan_prev.1) * t;
                    sc.vl[k] = sc.mono[k] * g * pl * std::f32::consts::SQRT_2;
                    sc.vr[k] = sc.mono[k] * g * pr * std::f32::consts::SQRT_2;
                }
            }
        } else {
            let inv = 1.0 / n as f32;
            let k_mono = if stereo { 1.0 } else { std::f32::consts::FRAC_1_SQRT_2 };
            for k in 0..n {
                let g = (g0 + (g1 - g0) * (k + 1) as f32 * inv) * k_mono;
                sc.vl[k] = sc.src_l[k] * g;
                sc.vr[k] = sc.src_r[k] * g;
            }
        }
        v.gain_prev = g1;
        v.pan_prev = pan;
        let _ = dir_ls;

        // ---- accumulate into the bus (and the environment reverb send) ----
        let b = &mut graph.buses[usize::from(v.bus)];
        for k in 0..n {
            b.in_l[k] += sc.vl[k];
            b.in_r[k] += sc.vr[k];
        }
        b.active = true;
        if let (Some(rb), true) = (reverb_bus, v.reverb_send > 0.0) {
            let send = v.reverb_send * reverb_scale;
            if send > 1e-5 && usize::from(rb) != usize::from(v.bus) {
                let rbus = &mut graph.buses[usize::from(rb)];
                for k in 0..n {
                    rbus.in_l[k] += sc.vl[k] * send;
                    rbus.in_r[k] += sc.vr[k] * send;
                }
                rbus.active = true;
            }
        }

        let id = v.id;
        let done = ended || v.fully_faded(frame0 + n as u64);
        if done {
            self.release_slot(i);
            self.emit(Event::VoiceFinished { id });
        }
    }

    fn update_ducking(&mut self, n: usize, dt: f32) {
        let nb = self.graph.bus_count();
        let mut target = [1.0f32; super::bus::MAX_BUSES];
        let mut atk = [0.05f32; super::bus::MAX_BUSES];
        let mut rel = [0.25f32; super::bus::MAX_BUSES];
        for r in self.duck_rules.iter() {
            let (t, k) = (usize::from(r.target), usize::from(r.trigger));
            if t >= nb || k >= nb {
                continue;
            }
            rel[t] = r.release_s.max(0.005);
            let tb = &self.graph.buses[k];
            let e: f32 = tb.in_l[..n].iter().zip(&tb.in_r[..n]).map(|(&l, &r)| 0.5 * (l * l + r * r)).sum();
            let rms = (e / n as f32).sqrt();
            if rms > r.threshold_rms && r.duck_gain < target[t] {
                target[t] = r.duck_gain;
                atk[t] = r.attack_s.max(0.002);
            }
        }
        for b in 0..nb.min(super::bus::MAX_BUSES) {
            let cur = self.duck_state[b].gain;
            let tau = if target[b] < cur { atk[b] } else { rel[b] };
            let a = 1.0 - (-dt / tau).exp();
            self.duck_state[b].gain = cur + (target[b] - cur) * a;
            self.graph.buses[b].duck = self.duck_state[b].gain;
        }
    }

    fn process_buses(&mut self, n: usize) {
        let sr = self.sr;
        let dt = n as f32 / sr;
        let _ = dt;
        for oi in 0..self.graph.order.len() {
            let bi = usize::from(self.graph.order[oi]);
            // Split-borrow: take the bus out so effects can read other buses' outputs (sidechain).
            let (before, rest) = self.graph.buses.split_at_mut(bi);
            let (bus, after) = rest.split_first_mut().expect("bus index in range");
            Self::process_one_bus(bus, bi, before, after, n, sr);
            // Route: sends then parent (children/sends always target later buses in `order`).
            let out_l: &[f32] = &bus.out_l[..n];
            let out_r: &[f32] = &bus.out_r[..n];
            let (pre_l, pre_r) = (&bus.in_l[..n], &bus.in_r[..n]);
            let parent = bus.parent;
            let sends: &[super::bus::SendRuntime] = &bus.sends;
            let route = |tgt: usize, l: &[f32], r: &[f32], level: f32, before: &mut [BusRuntime], after: &mut [BusRuntime]| {
                let t = if tgt < bi {
                    &mut before[tgt]
                } else if tgt > bi {
                    &mut after[tgt - bi - 1]
                } else {
                    return;
                };
                for k in 0..n {
                    t.in_l[k] += l[k] * level;
                    t.in_r[k] += r[k] * level;
                }
                t.active = true;
            };
            for s in sends {
                if s.pre_fader {
                    route(usize::from(s.target), pre_l, pre_r, s.level, before, after);
                } else {
                    route(usize::from(s.target), out_l, out_r, s.level, before, after);
                }
            }
            if let Some(p) = parent {
                route(usize::from(p), out_l, out_r, 1.0, before, after);
            }
        }
    }

    fn process_one_bus(
        bus: &mut BusRuntime,
        bi: usize,
        before: &[BusRuntime],
        after: &[BusRuntime],
        n: usize,
        sr: f32,
    ) {
        // Copy input -> working buffers
        let (in_l, in_r, out_l, out_r) = (&bus.in_l, &bus.in_r, &mut bus.out_l, &mut bus.out_r);
        out_l[..n].copy_from_slice(&in_l[..n]);
        out_r[..n].copy_from_slice(&in_r[..n]);
        let has_effects = !bus.effects.is_empty();
        let mut gr_db = 0.0f32;
        if bus.active || has_effects {
            for fx in bus.effects.iter_mut() {
                match fx {
                    EffectRuntime::Eq { dsp, .. } => dsp.process(&mut out_l[..n], &mut out_r[..n]),
                    EffectRuntime::Comp { params, dsp, sidechain } => {
                        let key = sidechain.and_then(|k| {
                            let k = usize::from(k);
                            let src = if k < bi { before.get(k) } else if k > bi { after.get(k - bi - 1) } else { None };
                            src.map(|b| (&b.out_l[..n], &b.out_r[..n]))
                        });
                        dsp.process(params, sr, &mut out_l[..n], &mut out_r[..n], key);
                        gr_db += dsp.last_gain_reduction_db;
                    }
                    EffectRuntime::Limiter { params, dsp } => {
                        dsp.process(params, sr, &mut out_l[..n], &mut out_r[..n]);
                        gr_db += dsp.last_gain_reduction_db;
                    }
                    EffectRuntime::Delay { params, dsp } => dsp.process(params, sr, &mut out_l[..n], &mut out_r[..n]),
                    EffectRuntime::Reverb { params, dsp } => dsp.process(params, &mut out_l[..n], &mut out_r[..n], false),
                    EffectRuntime::Conv { ir, dsp, wet, dry } => {
                        dsp.process(ir, *wet, *dry, &mut out_l[..n], &mut out_r[..n])
                    }
                    EffectRuntime::Filter { coeffs, l, r, .. } => {
                        for x in out_l[..n].iter_mut() {
                            *x = l.process(coeffs, *x);
                        }
                        for x in out_r[..n].iter_mut() {
                            *x = r.process(coeffs, *x);
                        }
                    }
                }
            }
        }
        // Fader with per-block smoothing, ducking and player volume.
        let target = if bus.muted {
            0.0
        } else {
            db_lin(bus.gain_db + bus.mod_gain_db) * bus.user_gain * bus.duck
        };
        let g0 = bus.gain_cur;
        let inv = 1.0 / n as f32;
        for k in 0..n {
            let g = g0 + (target - g0) * (k + 1) as f32 * inv;
            out_l[k] *= g;
            out_r[k] *= g;
        }
        bus.gain_cur = target;
        if bus.meter_loudness {
            bus.meter.process(&out_l[..n], &out_r[..n]);
        } else {
            let (mut pk, mut e) = (0.0f32, 0.0f32);
            for k in 0..n {
                pk = pk.max(out_l[k].abs()).max(out_r[k].abs());
                e += 0.5 * (out_l[k] * out_l[k] + out_r[k] * out_r[k]);
            }
            bus.meter.snapshot.peak = pk;
            bus.meter.snapshot.rms = (e / n as f32).sqrt();
        }
        // Stash the gain-reduction in the snapshot's integrated slot free field via duck telemetry
        bus.meter_gr = gr_db;
    }

    fn publish_meters(&mut self) {
        for (i, b) in self.graph.buses.iter().enumerate().take(super::bus::MAX_BUSES) {
            let m = &self.shared.meters[i];
            let s = &b.meter.snapshot;
            m.peak.store(s.peak.to_bits(), Ordering::Relaxed);
            m.rms.store(s.rms.to_bits(), Ordering::Relaxed);
            m.momentary.store(s.momentary_lufs.to_bits(), Ordering::Relaxed);
            m.short_term.store(s.short_term_lufs.to_bits(), Ordering::Relaxed);
            m.integrated.store(s.integrated_lufs.to_bits(), Ordering::Relaxed);
            m.gain_reduction_db.store(b.meter_gr.to_bits(), Ordering::Relaxed);
            m.duck.store(b.duck.to_bits(), Ordering::Relaxed);
        }
    }
}
