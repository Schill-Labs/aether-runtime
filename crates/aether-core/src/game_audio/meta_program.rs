//! Compiled procedural-audio (MetaSound) programs.
//!
//! A [`MetaSoundGraph`] is validated and compiled into a flat, topologically ordered instruction
//! list ([`MetaProgram`]). A [`MetaInstance`] owns every buffer and every piece of DSP state for one
//! playing copy of the program, so `render` runs on the audio thread without allocating or locking.
//! Parameters and triggers set from gameplay arrive through [`MetaInstance::set_input`] /
//! [`MetaInstance::trigger_at`]; triggers are applied at an exact sample.

use super::clip::{AudioError, ClipData, ClipLibrary};
use super::dsp::{BiquadCoeffs, BiquadState, FilterKind, StereoDelay, BLOCK};
use crate::metasounds::{BiquadMode, MetaSoundGraph, MetaSoundNodeKind, OscWaveform};
use std::f32::consts::TAU;
use std::sync::Arc;

pub const MAX_PENDING_TRIGGERS: usize = 8;
const MAX_GRAINS: usize = 24;
const HISTORY_SECONDS: f32 = 0.6;

#[derive(Clone, Debug, PartialEq)]
pub struct InputDecl {
    pub name: String,
    pub default: f32,
    pub is_trigger: bool,
}

#[derive(Clone, Debug)]
enum Op {
    Osc(OscWaveform),
    Lfo,
    Biquad(BiquadMode),
    Adsr,
    Reverb,
    Granular,
    Stems,
    Gain,
    Mix,
    Output,
    Wave { clip: Arc<ClipData>, looping: bool },
    Delay,
    Pan,
    Saturator,
}

#[derive(Clone, Debug)]
struct Instr {
    op: Op,
    node_id: u32,
    /// Numeric parameters; meaning depends on the op (see `param_slot`).
    params: [f32; 4],
    audio_in: Vec<u16>,
    mod_in: Vec<u16>,
    out: u16,
    /// Graph input driving this node's trigger/gate, if bound.
    trigger_input: Option<u16>,
}

/// Where a bound graph input lands: `(instruction index, parameter slot)`.
#[derive(Clone, Copy, Debug)]
struct Bind {
    input: u16,
    instr: u16,
    slot: u8,
}

/// Immutable compiled program shared by every instance.
#[derive(Debug)]
pub struct MetaProgram {
    pub name: String,
    pub sample_rate: u32,
    instrs: Vec<Instr>,
    binds: Vec<Bind>,
    pub inputs: Vec<InputDecl>,
    slots: usize,
    outputs: Vec<u16>,
    /// Seconds a released instance keeps ringing (reverb / delay tails).
    tail_s: f32,
}

fn param_slot(kind: &MetaSoundNodeKind, name: &str) -> Option<usize> {
    use MetaSoundNodeKind as K;
    let names: &[&str] = match kind {
        K::Oscillator { .. } => &["freq_hz", "gain"],
        K::BiquadFilter { .. } => &["cutoff_hz", "q"],
        K::AdsrEnvelope { .. } => &["attack_s", "decay_s", "sustain", "release_s"],
        K::Lfo { .. } => &["rate_hz", "depth"],
        K::SchroederReverb { .. } => &["room_size", "damping", "wet"],
        K::GranularSynth { .. } => &["grain_size_ms", "density_hz", "pitch_ratio", "base_freq_hz"],
        K::AdaptiveStemMixer { .. } => &["combat_intensity", "stealth_intensity"],
        K::Gain { .. } => &["db"],
        K::WavePlayer { .. } => &["gain", "pitch"],
        K::Delay { .. } => &["time_ms", "feedback", "mix"],
        K::Pan { .. } => &["pan"],
        K::Saturator { .. } => &["drive"],
        K::Mix | K::Output => &[],
    };
    names.iter().position(|n| *n == name)
}

fn accepts_trigger(kind: &MetaSoundNodeKind) -> bool {
    use MetaSoundNodeKind as K;
    matches!(kind, K::AdsrEnvelope { .. } | K::WavePlayer { .. } | K::GranularSynth { .. })
}

impl MetaProgram {
    /// Compile `graph`. Wave-player clips are resolved through `clips` (an unknown clip is an error).
    pub fn compile(graph: &MetaSoundGraph, sample_rate: u32, clips: &ClipLibrary) -> Result<Arc<Self>, AudioError> {
        if sample_rate == 0 {
            return Err(AudioError::InvalidGraph("sample_rate must be greater than zero".into()));
        }
        let order = graph.topological_order().map_err(AudioError::InvalidGraph)?;
        let mut slot_of = std::collections::HashMap::new();
        let mut instrs: Vec<Instr> = Vec::with_capacity(order.len());
        let mut outputs = Vec::new();
        let mut tail_s = 0.0f32;
        for (i, id) in order.iter().enumerate() {
            slot_of.insert(*id, i as u16);
        }
        let by_id: std::collections::HashMap<u32, &crate::metasounds::MetaSoundNode> =
            graph.nodes.iter().map(|n| (n.id, n)).collect();
        for id in &order {
            let node = by_id[id];
            use MetaSoundNodeKind as K;
            let (op, params): (Op, [f32; 4]) = match &node.kind {
                K::Oscillator { waveform, freq_hz, gain } => (Op::Osc(*waveform), [*freq_hz, *gain, 0.0, 0.0]),
                K::BiquadFilter { mode, cutoff_hz, q } => (Op::Biquad(*mode), [*cutoff_hz, *q, 0.0, 0.0]),
                K::AdsrEnvelope { attack_s, decay_s, sustain, release_s } => {
                    (Op::Adsr, [*attack_s, *decay_s, *sustain, *release_s])
                }
                K::Lfo { rate_hz, depth } => (Op::Lfo, [*rate_hz, *depth, 0.0, 0.0]),
                K::SchroederReverb { room_size, damping, wet } => {
                    tail_s = tail_s.max(3.0);
                    (Op::Reverb, [*room_size, *damping, *wet, 0.0])
                }
                K::GranularSynth { grain_size_ms, density_hz, pitch_ratio, base_freq_hz } => {
                    (Op::Granular, [*grain_size_ms, *density_hz, *pitch_ratio, *base_freq_hz])
                }
                K::AdaptiveStemMixer { combat_intensity, stealth_intensity } => {
                    (Op::Stems, [*combat_intensity, *stealth_intensity, 0.0, 0.0])
                }
                K::Gain { db } => (Op::Gain, [*db, 0.0, 0.0, 0.0]),
                K::Mix => (Op::Mix, [0.0; 4]),
                K::Output => (Op::Output, [0.0; 4]),
                K::WavePlayer { clip, gain, pitch, looping } => {
                    let asset = clips.resolve(clip)?;
                    let super::clip::ClipAsset::Pcm(data) = asset else {
                        return Err(AudioError::InvalidGraph(format!(
                            "wave player '{}' references streamed clip '{clip}'; only preloaded clips are supported inside graphs",
                            node.name
                        )));
                    };
                    (Op::Wave { clip: data, looping: *looping }, [*gain, *pitch, 0.0, 0.0])
                }
                K::Delay { time_ms, feedback, mix } => {
                    tail_s = tail_s.max(time_ms * 0.001 * 8.0);
                    (Op::Delay, [*time_ms, *feedback, *mix, 0.0])
                }
                K::Pan { pan } => (Op::Pan, [*pan, 0.0, 0.0, 0.0]),
                K::Saturator { drive } => (Op::Saturator, [*drive, 0.0, 0.0, 0.0]),
            };
            let slot = slot_of[id];
            let mut audio_in = Vec::new();
            let mut mod_in = Vec::new();
            for e in &graph.edges {
                if e.to == *id {
                    let src = by_id[&e.from];
                    let s = slot_of[&e.from];
                    if matches!(src.kind, K::Lfo { .. }) {
                        mod_in.push(s);
                    } else {
                        audio_in.push(s);
                    }
                }
            }
            if matches!(op, Op::Output) {
                outputs.push(slot);
            }
            instrs.push(Instr { op, node_id: *id, params, audio_in, mod_in, out: slot, trigger_input: None });
        }
        if outputs.is_empty() {
            return Err(AudioError::InvalidGraph(format!("MetaSoundGraph '{}' has no Output node", graph.name)));
        }
        let mut inputs: Vec<InputDecl> = Vec::new();
        for gi in &graph.inputs {
            if inputs.iter().any(|i| i.name == gi.name) {
                return Err(AudioError::InvalidGraph(format!("duplicate graph input '{}'", gi.name)));
            }
            inputs.push(InputDecl { name: gi.name.clone(), default: gi.default, is_trigger: gi.is_trigger });
        }
        let mut binds = Vec::new();
        for b in &graph.bindings {
            let input = inputs
                .iter()
                .position(|i| i.name == b.input)
                .ok_or_else(|| AudioError::InvalidGraph(format!("binding references unknown input '{}'", b.input)))?;
            let slot = *slot_of
                .get(&b.node)
                .ok_or_else(|| AudioError::InvalidGraph(format!("binding references unknown node {}", b.node)))?;
            let node = by_id[&b.node];
            if b.param == "trigger" || b.param == "gate" {
                if !accepts_trigger(&node.kind) {
                    return Err(AudioError::InvalidGraph(format!("node '{}' has no trigger/gate input", node.name)));
                }
                instrs[usize::from(slot)].trigger_input = Some(input as u16);
            } else {
                let p = param_slot(&node.kind, &b.param).ok_or_else(|| {
                    AudioError::InvalidGraph(format!("node '{}' has no parameter '{}'", node.name, b.param))
                })?;
                binds.push(Bind { input: input as u16, instr: slot, slot: p as u8 });
            }
        }
        Ok(Arc::new(Self {
            name: graph.name.clone(),
            sample_rate,
            instrs,
            binds,
            inputs,
            slots: order.len(),
            outputs,
            tail_s,
        }))
    }

    pub fn input_index(&self, name: &str) -> Option<usize> {
        self.inputs.iter().position(|i| i.name == name)
    }

    pub fn instruction_count(&self) -> usize {
        self.instrs.len()
    }
}

// ---------------------------------------------------------------------------------------------
// Node state
// ---------------------------------------------------------------------------------------------

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
    }
    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    #[inline]
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / (1u32 << 24) as f32)
    }
    #[inline]
    fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

#[derive(Default, Clone, Copy)]
struct Pink {
    b: [f32; 7],
}

impl Pink {
    fn process(&mut self, white: f32) -> f32 {
        let b = &mut self.b;
        b[0] = 0.99886 * b[0] + white * 0.0555179;
        b[1] = 0.99332 * b[1] + white * 0.0750759;
        b[2] = 0.96900 * b[2] + white * 0.153_852;
        b[3] = 0.86650 * b[3] + white * 0.3104856;
        b[4] = 0.55000 * b[4] + white * 0.5329522;
        b[5] = -0.7616 * b[5] - white * 0.0168980;
        let pink = b[0] + b[1] + b[2] + b[3] + b[4] + b[5] + b[6] + white * 0.5362;
        b[6] = white * 0.115926;
        pink * 0.11
    }
}

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}

impl Comb {
    fn new(n: usize) -> Self {
        Self { buf: vec![0.0; n.max(1)], idx: 0, store: 0.0 }
    }
    #[inline]
    fn process(&mut self, x: f32, fb: f32, damp: f32) -> f32 {
        let o = self.buf[self.idx];
        self.store = o * (1.0 - damp) + self.store * damp;
        self.buf[self.idx] = x + self.store * fb;
        self.idx = (self.idx + 1) % self.buf.len();
        o
    }
}

struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}

impl Allpass {
    fn new(n: usize) -> Self {
        Self { buf: vec![0.0; n.max(1)], idx: 0 }
    }
    #[inline]
    fn process(&mut self, x: f32) -> f32 {
        let d = self.buf[self.idx];
        let o = -x + d;
        self.buf[self.idx] = x + d * 0.5;
        self.idx = (self.idx + 1) % self.buf.len();
        o
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EnvStage {
    Idle,
    Attack,
    Decay,
    Sustain,
    Release,
}

#[derive(Clone, Copy, Default)]
struct Grain {
    active: bool,
    age: usize,
    len: usize,
    pan_l: f32,
    pan_r: f32,
    read_pos: f32,
    freq: f32,
    phase: f32,
}

#[allow(clippy::large_enum_variant)] // per-node state sits in one preallocated Vec built off the audio thread
enum NodeState {
    None,
    Osc { phase: f32, rng_l: XorShift64, rng_r: XorShift64, pink_l: Pink, pink_r: Pink },
    Lfo { phase: f32 },
    Biquad { l: BiquadState, r: BiquadState },
    Adsr { stage: EnvStage, level: f32, release_from: f32, armed: bool },
    Reverb { cl: Vec<Comb>, cr: Vec<Comb>, al: Vec<Allpass>, ar: Vec<Allpass> },
    Granular { hist_l: Vec<f32>, hist_r: Vec<f32>, wpos: usize, next_grain: usize, grains: [Grain; MAX_GRAINS], rng: XorShift64 },
    Stems { rng: XorShift64 },
    Wave { cursor: f64, playing: bool },
    Delay { dl: Box<StereoDelay> },
}

fn make_state(i: &Instr, sr: u32) -> NodeState {
    match &i.op {
        Op::Osc(_) => NodeState::Osc {
            phase: 0.0,
            rng_l: XorShift64::new(u64::from(i.node_id).wrapping_mul(0x517C_C1B7_2722_0A95) ^ 1),
            rng_r: XorShift64::new(u64::from(i.node_id).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 2),
            pink_l: Pink::default(),
            pink_r: Pink::default(),
        },
        Op::Lfo => NodeState::Lfo { phase: 0.0 },
        Op::Biquad(_) => NodeState::Biquad { l: BiquadState::default(), r: BiquadState::default() },
        Op::Adsr => NodeState::Adsr { stage: EnvStage::Idle, level: 0.0, release_from: 0.0, armed: true },
        Op::Reverb => {
            let scale = sr as f32 / 44_100.0;
            let sl = |b: usize| ((b as f32) * scale).round().max(1.0) as usize;
            NodeState::Reverb {
                cl: [1116, 1188, 1277, 1356].iter().map(|&d| Comb::new(sl(d))).collect(),
                cr: [1116, 1188, 1277, 1356].iter().map(|&d| Comb::new(sl(d + 23))).collect(),
                al: [556, 441].iter().map(|&d| Allpass::new(sl(d))).collect(),
                ar: [556, 441].iter().map(|&d| Allpass::new(sl(d + 23))).collect(),
            }
        }
        Op::Granular => {
            let n = (sr as f32 * HISTORY_SECONDS) as usize;
            NodeState::Granular {
                hist_l: vec![0.0; n],
                hist_r: vec![0.0; n],
                wpos: 0,
                next_grain: 0,
                grains: [Grain::default(); MAX_GRAINS],
                rng: XorShift64::new(u64::from(i.node_id).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5),
            }
        }
        Op::Stems => NodeState::Stems { rng: XorShift64::new(0xC0B4_757E_1234_5678) },
        Op::Wave { .. } => NodeState::Wave { cursor: 0.0, playing: true },
        Op::Delay => NodeState::Delay { dl: Box::new(StereoDelay::new(sr as f32)) },
        _ => NodeState::None,
    }
}

// ---------------------------------------------------------------------------------------------
// Instance
// ---------------------------------------------------------------------------------------------

/// One playing copy of a [`MetaProgram`]. All buffers are allocated in [`MetaInstance::new`].
pub struct MetaInstance {
    prog: Arc<MetaProgram>,
    bufs: Vec<f32>,
    states: Vec<NodeState>,
    params: Vec<[f32; 4]>,
    prev_params: Vec<[f32; 4]>,
    input_values: Vec<f32>,
    pending: [(u16, u64); MAX_PENDING_TRIGGERS],
    pending_len: usize,
    release_frame: Option<u64>,
    sample_index: u64,
    start_frame: Option<u64>,
    finished: bool,
    release_done_at: Option<u64>,
    acc_l: Vec<f32>,
    acc_r: Vec<f32>,
    mod_buf: Vec<f32>,
    out_l: Vec<f32>,
    out_r: Vec<f32>,
}

impl std::fmt::Debug for MetaInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MetaInstance").field("program", &self.prog.name).field("finished", &self.finished).finish()
    }
}

struct RunCtx {
    sr: f32,
    n: usize,
    /// Samples since instance start at the first sample of this block.
    t0: u64,
    /// Offset in this block at which release was requested.
    release_off: Option<usize>,
    /// First trigger offset per input within this block.
    trig_off: [Option<usize>; 16],
}

impl MetaInstance {
    pub fn new(prog: Arc<MetaProgram>) -> Self {
        let sr = prog.sample_rate;
        let states = prog.instrs.iter().map(|i| make_state(i, sr)).collect();
        let params: Vec<[f32; 4]> = prog.instrs.iter().map(|i| i.params).collect();
        let input_values: Vec<f32> = prog.inputs.iter().map(|i| i.default).collect();
        let mut inst = Self {
            bufs: vec![0.0; prog.slots * 2 * BLOCK],
            states,
            prev_params: params.clone(),
            params,
            input_values,
            pending: [(0, 0); MAX_PENDING_TRIGGERS],
            pending_len: 0,
            release_frame: None,
            sample_index: 0,
            start_frame: None,
            finished: false,
            release_done_at: None,
            acc_l: vec![0.0; BLOCK],
            acc_r: vec![0.0; BLOCK],
            mod_buf: vec![0.0; BLOCK],
            out_l: vec![0.0; BLOCK],
            out_r: vec![0.0; BLOCK],
            prog,
        };
        inst.apply_inputs();
        inst.prev_params.clone_from(&inst.params);
        inst
    }

    pub fn program(&self) -> &Arc<MetaProgram> {
        &self.prog
    }

    /// Set a float graph input (smoothed across the next block).
    pub fn set_input(&mut self, index: usize, value: f32) {
        if let Some(v) = self.input_values.get_mut(index) {
            if value.is_finite() {
                *v = value;
            }
        }
    }

    /// Fire a trigger input at absolute timeline frame `at_frame` (sample-accurate). Returns false
    /// when the pending queue is full.
    pub fn trigger_at(&mut self, index: usize, at_frame: u64) -> bool {
        if index >= self.prog.inputs.len() || self.pending_len >= MAX_PENDING_TRIGGERS {
            return false;
        }
        self.pending[self.pending_len] = (index as u16, at_frame);
        self.pending_len += 1;
        true
    }

    /// Begin the release phase at timeline frame `at_frame`.
    pub fn release_at(&mut self, at_frame: u64) {
        self.release_frame = Some(at_frame);
    }

    pub fn is_finished(&self) -> bool {
        self.finished
    }

    fn apply_inputs(&mut self) {
        for b in &self.prog.binds {
            let v = self.input_values.get(usize::from(b.input)).copied().unwrap_or(0.0);
            self.params[usize::from(b.instr)][usize::from(b.slot)] = v;
        }
    }

    /// Render `n <= BLOCK` frames starting at timeline frame `frame0` into `out_l`/`out_r` (overwritten).
    pub fn render(&mut self, frame0: u64, n: usize, out_l: &mut [f32], out_r: &mut [f32]) {
        let n = n.min(BLOCK).min(out_l.len()).min(out_r.len());
        out_l[..n].fill(0.0);
        out_r[..n].fill(0.0);
        if self.finished {
            return;
        }
        let start = *self.start_frame.get_or_insert(frame0);
        let sr = self.prog.sample_rate as f32;
        self.prev_params.clone_from(&self.params);
        self.apply_inputs();

        let mut ctx = RunCtx {
            sr,
            n,
            t0: self.sample_index,
            release_off: self.release_frame.and_then(|rf| {
                if rf < frame0 + n as u64 {
                    Some(rf.saturating_sub(frame0) as usize)
                } else {
                    None
                }
            }),
            trig_off: [None; 16],
        };
        // Deliver triggers that fall in (or before) this block.
        let mut keep = 0;
        for k in 0..self.pending_len {
            let (idx, at) = self.pending[k];
            if at < frame0 + n as u64 {
                let off = at.saturating_sub(frame0) as usize;
                if let Some(slot) = ctx.trig_off.get_mut(usize::from(idx)) {
                    if slot.is_none_or(|o| off < o) {
                        *slot = Some(off);
                    }
                }
            } else {
                self.pending[keep] = self.pending[k];
                keep += 1;
            }
        }
        self.pending_len = keep;
        let _ = start;

        let prog = self.prog.clone();
        for (ii, instr) in prog.instrs.iter().enumerate() {
            // Gather inputs
            let has_audio = !instr.audio_in.is_empty();
            let has_mod = !instr.mod_in.is_empty();
            self.acc_l[..n].fill(0.0);
            self.acc_r[..n].fill(0.0);
            self.mod_buf[..n].fill(0.0);
            for &s in &instr.audio_in {
                let base = usize::from(s) * 2 * BLOCK;
                for i in 0..n {
                    self.acc_l[i] += self.bufs[base + i];
                    self.acc_r[i] += self.bufs[base + BLOCK + i];
                }
            }
            for &s in &instr.mod_in {
                let base = usize::from(s) * 2 * BLOCK;
                for i in 0..n {
                    self.mod_buf[i] += self.bufs[base + i];
                }
            }
            self.out_l[..n].fill(0.0);
            self.out_r[..n].fill(0.0);
            let trig = instr.trigger_input.and_then(|t| ctx.trig_off.get(usize::from(t)).copied().flatten());
            let gate_input = instr.trigger_input.map(|t| self.input_values[usize::from(t)]);
            let p = self.params[ii];
            let pp = self.prev_params[ii];
            run_op(
                instr,
                &mut self.states[ii],
                &ctx,
                &p,
                &pp,
                trig,
                gate_input,
                has_audio,
                has_mod,
                &mut self.acc_l,
                &mut self.acc_r,
                &self.mod_buf,
                &mut self.out_l,
                &mut self.out_r,
            );
            let base = usize::from(instr.out) * 2 * BLOCK;
            self.bufs[base..base + n].copy_from_slice(&self.out_l[..n]);
            self.bufs[base + BLOCK..base + BLOCK + n].copy_from_slice(&self.out_r[..n]);
        }
        for &o in &prog.outputs {
            let base = usize::from(o) * 2 * BLOCK;
            for i in 0..n {
                out_l[i] += self.bufs[base + i];
                out_r[i] += self.bufs[base + BLOCK + i];
            }
        }
        for v in out_l[..n].iter_mut().chain(out_r[..n].iter_mut()) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
        self.sample_index += n as u64;
        // Finish when released, every envelope has finished and tails have decayed.
        if let Some(rf) = self.release_frame {
            if frame0 + n as u64 > rf {
                let all_idle = self
                    .states
                    .iter()
                    .zip(prog.instrs.iter())
                    .filter(|(_, i)| matches!(i.op, Op::Adsr))
                    .all(|(s, _)| matches!(s, NodeState::Adsr { stage: EnvStage::Idle, .. }));
                let has_env = prog.instrs.iter().any(|i| matches!(i.op, Op::Adsr));
                if all_idle && (has_env || self.release_frame.is_some()) {
                    let done = *self.release_done_at.get_or_insert(frame0 + n as u64);
                    if (frame0 + n as u64).saturating_sub(done) as f32 >= prog.tail_s * sr {
                        self.finished = true;
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_op(
    instr: &Instr,
    state: &mut NodeState,
    ctx: &RunCtx,
    p: &[f32; 4],
    pp: &[f32; 4],
    trig: Option<usize>,
    gate_input: Option<f32>,
    has_audio: bool,
    has_mod: bool,
    in_l: &mut [f32],
    in_r: &mut [f32],
    modb: &[f32],
    out_l: &mut [f32],
    out_r: &mut [f32],
) {
    let n = ctx.n;
    let sr = ctx.sr;
    let inv_n = 1.0 / n.max(1) as f32;
    let ramp = |a: f32, b: f32, i: usize| a + (b - a) * ((i + 1) as f32 * inv_n);
    match (&instr.op, state) {
        (Op::Osc(wf), NodeState::Osc { phase, rng_l, rng_r, pink_l, pink_r }) => {
            let nyq = sr * 0.49;
            for i in 0..n {
                let gain = ramp(pp[1], p[1], i);
                match wf {
                    OscWaveform::WhiteNoise => {
                        out_l[i] = rng_l.next_signed() * gain;
                        out_r[i] = rng_r.next_signed() * gain;
                    }
                    OscWaveform::PinkNoise => {
                        out_l[i] = pink_l.process(rng_l.next_signed()) * gain;
                        out_r[i] = pink_r.process(rng_r.next_signed()) * gain;
                    }
                    _ => {
                        let m = if has_mod { modb[i] } else { 0.0 };
                        let f = (ramp(pp[0], p[0], i) * (1.0 + m)).clamp(0.1, nyq);
                        let s = match wf {
                            OscWaveform::Sine => (TAU * *phase).sin(),
                            OscWaveform::Saw => 2.0 * *phase - 1.0,
                            OscWaveform::Square => {
                                if *phase < 0.5 {
                                    1.0
                                } else {
                                    -1.0
                                }
                            }
                            OscWaveform::Triangle => 4.0 * (*phase - 0.5).abs() - 1.0,
                            _ => 0.0,
                        } * gain;
                        out_l[i] = s;
                        out_r[i] = s;
                        *phase += f / sr;
                        *phase -= phase.floor();
                    }
                }
            }
        }
        (Op::Lfo, NodeState::Lfo { phase }) => {
            for i in 0..n {
                let v = ramp(pp[1], p[1], i) * (TAU * *phase).sin();
                out_l[i] = v;
                out_r[i] = v;
                *phase += ramp(pp[0], p[0], i) / sr;
                *phase -= phase.floor();
            }
        }
        (Op::Biquad(mode), NodeState::Biquad { l, r }) => {
            let kind = match mode {
                BiquadMode::LowPass => FilterKind::LowPass,
                BiquadMode::HighPass => FilterKind::HighPass,
                BiquadMode::BandPass => FilterKind::BandPass,
            };
            let (src_l, src_r): (&[f32], &[f32]) = if has_audio { (in_l, in_r) } else { (modb, modb) };
            const STEP: usize = 16;
            let mut i = 0;
            while i < n {
                let end = (i + STEP).min(n);
                let m = if has_audio && has_mod { modb[i] } else { 0.0 };
                let cutoff = ramp(pp[0], p[0], i) * (1.0 + m).max(0.05);
                let c = BiquadCoeffs::design(kind, cutoff, p[1].clamp(0.1, 20.0), 0.0, sr);
                for k in i..end {
                    out_l[k] = l.process(&c, src_l[k]);
                    out_r[k] = r.process(&c, src_r[k]);
                }
                i = end;
            }
        }
        (Op::Adsr, NodeState::Adsr { stage, level, release_from, armed }) => {
            let atk = (p[0].max(0.0) * sr).round();
            let dec = (p[1].max(0.0) * sr).round();
            let sus = p[2].clamp(0.0, 1.0);
            let rel = (p[3].max(0.0) * sr).round();
            let auto_gate = gate_input.is_none();
            for i in 0..n {
                if auto_gate && *armed && ctx.t0 + i as u64 == 0 {
                    *stage = EnvStage::Attack;
                    *armed = false;
                }
                if trig == Some(i) {
                    *stage = EnvStage::Attack;
                }
                if ctx.release_off == Some(i) && *stage != EnvStage::Idle {
                    *release_from = *level;
                    *stage = EnvStage::Release;
                }
                match *stage {
                    EnvStage::Idle => {}
                    EnvStage::Attack => {
                        if atk <= 0.0 {
                            *level = 1.0;
                            *stage = EnvStage::Decay;
                        } else {
                            *level += 1.0 / atk;
                            if *level >= 1.0 {
                                *level = 1.0;
                                *stage = EnvStage::Decay;
                            }
                        }
                    }
                    EnvStage::Decay => {
                        if dec <= 0.0 {
                            *level = sus;
                            *stage = EnvStage::Sustain;
                        } else {
                            *level -= (1.0 - sus) / dec;
                            if *level <= sus {
                                *level = sus;
                                *stage = EnvStage::Sustain;
                            }
                        }
                    }
                    EnvStage::Sustain => *level = sus,
                    EnvStage::Release => {
                        if rel <= 0.0 {
                            *level = 0.0;
                            *stage = EnvStage::Idle;
                        } else {
                            *level -= *release_from / rel;
                            if *level <= 0.0 {
                                *level = 0.0;
                                *stage = EnvStage::Idle;
                            }
                        }
                    }
                }
                if has_audio {
                    out_l[i] = in_l[i] * *level;
                    out_r[i] = in_r[i] * *level;
                } else {
                    out_l[i] = *level;
                    out_r[i] = *level;
                }
            }
        }
        (Op::Reverb, NodeState::Reverb { cl, cr, al, ar }) => {
            let feedback = (0.70 + 0.26 * p[0].clamp(0.0, 1.0)).min(0.97);
            let damp = p[1].clamp(0.0, 0.99);
            let wet = p[2].clamp(0.0, 1.0);
            let dry = 1.0 - wet;
            let (src_l, src_r): (&[f32], &[f32]) = if has_audio { (in_l, in_r) } else { (modb, modb) };
            for i in 0..n {
                let mono = (src_l[i] + src_r[i]) * 0.5;
                let mut a = 0.0;
                for c in cl.iter_mut() {
                    a += c.process(mono, feedback, damp);
                }
                a *= 0.25;
                for ap in al.iter_mut() {
                    a = ap.process(a);
                }
                let mut b = 0.0;
                for c in cr.iter_mut() {
                    b += c.process(mono, feedback, damp);
                }
                b *= 0.25;
                for ap in ar.iter_mut() {
                    b = ap.process(b);
                }
                out_l[i] = dry * src_l[i] + wet * a;
                out_r[i] = dry * src_r[i] + wet * b;
            }
        }
        (Op::Granular, NodeState::Granular { hist_l, hist_r, wpos, next_grain, grains, rng }) => {
            let hist_len = hist_l.len();
            let grain_len = ((p[0].clamp(5.0, 500.0) * 0.001) * sr).round().max(16.0) as usize;
            let density = p[1].clamp(0.5, 200.0);
            let pitch = p[2].clamp(0.125, 8.0);
            let base_freq = p[3].clamp(20.0, sr * 0.45);
            let hop = (sr / density).round().max(1.0) as usize;
            let norm = 1.0 / ((grain_len as f32 / hop as f32).max(1.0)).sqrt();
            if trig == Some(0) {
                *next_grain = 0;
            }
            for i in 0..n {
                if has_audio {
                    hist_l[*wpos] = in_l[i];
                    hist_r[*wpos] = in_r[i];
                    *wpos = (*wpos + 1) % hist_len;
                }
                if *next_grain == 0 {
                    if let Some(g) = grains.iter_mut().find(|g| !g.active) {
                        let pan = rng.next_f32();
                        let jitter = (rng.next_signed() * grain_len as f32 * 0.25) as isize;
                        *g = Grain {
                            active: true,
                            age: 0,
                            len: grain_len,
                            pan_l: (1.0 - pan).sqrt(),
                            pan_r: pan.sqrt(),
                            read_pos: (*wpos as isize - grain_len as isize - jitter.abs()).rem_euclid(hist_len as isize)
                                as f32,
                            freq: base_freq * pitch * (1.0 + rng.next_signed() * 0.015),
                            phase: rng.next_f32() * TAU,
                        };
                    }
                    *next_grain = ((hop as f32) * (0.85 + 0.30 * rng.next_f32())).round().max(1.0) as usize;
                }
                *next_grain -= 1;
                let (mut sl, mut sr_acc) = (0.0f32, 0.0f32);
                for g in grains.iter_mut().filter(|g| g.active) {
                    let win = 0.5 * (1.0 - (TAU * g.age as f32 / g.len as f32).cos());
                    let (a, b) = if has_audio {
                        let pos = g.read_pos + g.age as f32 * pitch;
                        let i0 = pos.floor() as usize % hist_len;
                        let i1 = (i0 + 1) % hist_len;
                        let fr = pos - pos.floor();
                        (hist_l[i0] * (1.0 - fr) + hist_l[i1] * fr, hist_r[i0] * (1.0 - fr) + hist_r[i1] * fr)
                    } else {
                        let t = g.age as f32 / sr;
                        let s = 0.65 * (TAU * g.freq * t + g.phase).sin()
                            + 0.25 * (TAU * g.freq * 2.0 * t + g.phase).sin()
                            + 0.10 * (TAU * g.freq * 3.0 * t).sin();
                        (s, s)
                    };
                    sl += a * win * g.pan_l * norm;
                    sr_acc += b * win * g.pan_r * norm;
                    g.age += 1;
                    if g.age >= g.len {
                        g.active = false;
                    }
                }
                out_l[i] = sl;
                out_r[i] = sr_acc;
            }
        }
        (Op::Stems, NodeState::Stems { rng }) => {
            let mut c = p[0].clamp(0.0, 1.0);
            let mut s = p[1].clamp(0.0, 1.0);
            let sum = c + s;
            let e = if sum > 1.0 {
                c /= sum;
                s /= sum;
                0.0
            } else {
                1.0 - sum
            };
            let (w_exp, w_stl, w_cmb) = (e.sqrt(), s.sqrt(), c.sqrt());
            const EXP_ARP: [f32; 4] = [261.63, 329.63, 392.00, 493.88];
            const CMB_BASS: [f32; 4] = [65.41, 65.41, 77.78, 98.00];
            for i in 0..n {
                let t = (ctx.t0 + i as u64) as f32 / sr;
                let exp_pad = 0.22 * (TAU * 130.81 * t).sin() + 0.16 * (TAU * 196.00 * t).sin() + 0.12 * (TAU * 246.94 * t).sin();
                let arp_step = ((t * 2.0) as usize) % EXP_ARP.len();
                let arp_env = (-(t * 2.0).fract() * 5.0).exp();
                let exp_arp = 0.22 * (TAU * EXP_ARP[arp_step] * t).sin() * arp_env;
                let (exp_l, exp_r) = (exp_pad + exp_arp * 0.85, exp_pad + exp_arp * 0.55);
                let stl_pulse = 0.5 + 0.5 * (TAU * 0.75 * t).sin();
                let stl_sub = 0.28 * (TAU * 65.41 * t).sin() + 0.14 * (TAU * 69.30 * t).sin();
                let stl_shimmer = 0.08 * (TAU * 1046.5 * t).sin() * stl_pulse;
                let (stl_l, stl_r) = (stl_sub + stl_shimmer * 0.6, stl_sub + stl_shimmer);
                let beat_rate = 140.0 / 60.0;
                let beat_pos = (t * beat_rate).fract();
                let kick_freq = 45.0 + 115.0 * (-beat_pos * 28.0).exp();
                let kick = 0.42 * (TAU * kick_freq * beat_pos / beat_rate).sin() * (-beat_pos * 12.0).exp();
                let hihat = 0.12 * rng.next_signed() * (-(t * beat_rate * 2.0).fract() * 40.0).exp();
                let bass_f = CMB_BASS[((t * beat_rate) as usize) % CMB_BASS.len()];
                let bass = 0.24 * (2.0 * (bass_f * t).fract() - 1.0) * (0.4 + 0.6 * (-beat_pos * 4.0).exp());
                let mut l = w_exp * exp_l + w_stl * stl_l + w_cmb * (kick + bass + hihat * 0.7);
                let mut r = w_exp * exp_r + w_stl * stl_r + w_cmb * (kick + bass + hihat);
                if has_audio {
                    l += in_l[i];
                    r += in_r[i];
                }
                out_l[i] = l;
                out_r[i] = r;
            }
        }
        (Op::Gain, _) => {
            let (g0, g1) = (10.0f32.powf(pp[0] / 20.0), 10.0f32.powf(p[0] / 20.0));
            for i in 0..n {
                let g = g0 + (g1 - g0) * ((i + 1) as f32 * inv_n);
                if has_audio {
                    let m = if has_mod { (1.0 + modb[i]).max(0.0) } else { 1.0 };
                    out_l[i] = in_l[i] * g * m;
                    out_r[i] = in_r[i] * g * m;
                } else if has_mod {
                    out_l[i] = modb[i] * g;
                    out_r[i] = modb[i] * g;
                }
            }
        }
        (Op::Mix, _) => {
            for i in 0..n {
                let m = if has_mod { modb[i] } else { 0.0 };
                out_l[i] = in_l[i] + m;
                out_r[i] = in_r[i] + m;
            }
        }
        (Op::Output, _) => {
            if !has_audio && has_mod {
                out_l[..n].copy_from_slice(&modb[..n]);
                out_r[..n].copy_from_slice(&modb[..n]);
            } else {
                out_l[..n].copy_from_slice(&in_l[..n]);
                out_r[..n].copy_from_slice(&in_r[..n]);
            }
        }
        (Op::Wave { clip, looping }, NodeState::Wave { cursor, playing }) => {
            if trig.is_some() {
                *cursor = 0.0;
                *playing = true;
            }
            let frames = clip.frames();
            if frames == 0 {
                return;
            }
            let step = f64::from(clip.sample_rate) / f64::from(sr) * f64::from(p[1].max(0.01));
            for i in 0..n {
                if !*playing || trig.is_some_and(|t| i < t) {
                    continue;
                }
                let i0 = cursor.floor() as usize;
                let fr = (*cursor - cursor.floor()) as f32;
                let i1 = if i0 + 1 < frames { i0 + 1 } else if *looping { 0 } else { i0 };
                let g = p[0];
                out_l[i] = (clip.sample(i0, 0) * (1.0 - fr) + clip.sample(i1, 0) * fr) * g;
                out_r[i] = (clip.sample(i0, 1) * (1.0 - fr) + clip.sample(i1, 1) * fr) * g;
                *cursor += step;
                if *cursor >= frames as f64 {
                    if *looping {
                        *cursor %= frames as f64;
                    } else {
                        *playing = false;
                    }
                }
            }
        }
        (Op::Delay, NodeState::Delay { dl }) => {
            out_l[..n].copy_from_slice(&in_l[..n]);
            out_r[..n].copy_from_slice(&in_r[..n]);
            let params = super::dsp::DelayParams {
                time_ms: p[0].max(1.0),
                feedback: p[1],
                mix: p[2],
                lowpass_hz: 12_000.0,
                ping_pong: false,
            };
            dl.process(&params, sr, &mut out_l[..n], &mut out_r[..n]);
        }
        (Op::Pan, _) => {
            let (gl, gr) = super::dsp::equal_power_pan(p[0]);
            for i in 0..n {
                let m = 0.5 * (in_l[i] + in_r[i]);
                out_l[i] = m * gl * std::f32::consts::SQRT_2;
                out_r[i] = m * gr * std::f32::consts::SQRT_2;
            }
        }
        (Op::Saturator, _) => {
            let drive = p[0].max(0.01);
            let norm = 1.0 / drive.tanh().max(1e-3);
            for i in 0..n {
                out_l[i] = (in_l[i] * drive).tanh() * norm;
                out_r[i] = (in_r[i] * drive).tanh() * norm;
            }
        }
        _ => {}
    }
}
