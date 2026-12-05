//! Visual DSP Audio Node Graph (`MetaSounds`-style procedural audio synthesis).
//!
//! Provides a serializable directed acyclic graph (DAG) of stereo DSP audio nodes
//! evaluated in deterministic topological order (Kahn's algorithm with cycle rejection)
//! at sample-accurate floating-point precision.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::f32::consts::TAU;

/// Oscillator waveform shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OscWaveform {
    Sine,
    Saw,
    Square,
    Triangle,
    WhiteNoise,
    PinkNoise,
}

/// Robert Bristow-Johnson (RBJ) biquad filter response mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BiquadMode {
    LowPass,
    HighPass,
    BandPass,
}

/// DSP processing node kind within a [`MetaSoundGraph`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MetaSoundNodeKind {
    Oscillator {
        waveform: OscWaveform,
        freq_hz: f32,
        gain: f32,
    },
    BiquadFilter {
        mode: BiquadMode,
        cutoff_hz: f32,
        q: f32,
    },
    AdsrEnvelope {
        attack_s: f32,
        decay_s: f32,
        sustain: f32,
        release_s: f32,
    },
    Lfo {
        rate_hz: f32,
        depth: f32,
    },
    SchroederReverb {
        room_size: f32,
        damping: f32,
        wet: f32,
    },
    GranularSynth {
        grain_size_ms: f32,
        density_hz: f32,
        pitch_ratio: f32,
        base_freq_hz: f32,
    },
    /// Smooth equal-power crossfading between Exploration / Stealth / Combat musical stems.
    AdaptiveStemMixer {
        combat_intensity: f32,
        stealth_intensity: f32,
    },
    Gain {
        db: f32,
    },
    Mix,
    Output,
}

/// A single DSP node in a [`MetaSoundGraph`] with visual editor coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaSoundNode {
    pub id: u32,
    pub name: String,
    pub kind: MetaSoundNodeKind,
    pub ui_pos: [f32; 2],
}

/// Directed audio/control connection from one node to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetaSoundEdge {
    pub from: u32,
    pub to: u32,
}

/// Rendered stereo PCM buffer with peak and RMS loudness measurements in dBFS.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaSoundBuffer {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
    pub peak_db: f32,
    pub rms_db: f32,
}

/// Serializable visual DSP audio node graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MetaSoundGraph {
    pub name: String,
    pub nodes: Vec<MetaSoundNode>,
    pub edges: Vec<MetaSoundEdge>,
}

impl MetaSoundGraph {
    /// Computes a deterministic topological execution order using Kahn's algorithm.
    ///
    /// Returns an error if duplicate node IDs exist, if an edge references an unknown
    /// node, or if the graph contains a cycle.
    pub fn topological_order(&self) -> Result<Vec<u32>, String> {
        let mut in_degree: BTreeMap<u32, usize> = BTreeMap::new();
        let mut adjacency: HashMap<u32, Vec<u32>> = HashMap::with_capacity(self.nodes.len());

        for node in &self.nodes {
            if in_degree.insert(node.id, 0).is_some() {
                return Err(format!("Duplicate MetaSoundNode id: {}", node.id));
            }
            adjacency.insert(node.id, Vec::new());
        }

        for edge in &self.edges {
            if !in_degree.contains_key(&edge.from) {
                return Err(format!(
                    "MetaSoundEdge references missing source node id: {}",
                    edge.from
                ));
            }
            if !in_degree.contains_key(&edge.to) {
                return Err(format!(
                    "MetaSoundEdge references missing destination node id: {}",
                    edge.to
                ));
            }
            if edge.from == edge.to {
                return Err(format!(
                    "Cycle detected in MetaSoundGraph '{}': self-loop on node {}",
                    self.name, edge.from
                ));
            }
            if let Some(targets) = adjacency.get_mut(&edge.from) {
                targets.push(edge.to);
            }
            if let Some(deg) = in_degree.get_mut(&edge.to) {
                *deg += 1;
            }
        }

        let mut queue: VecDeque<u32> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| if deg == 0 { Some(id) } else { None })
            .collect();

        let mut order = Vec::with_capacity(self.nodes.len());

        while let Some(u) = queue.pop_front() {
            order.push(u);
            if let Some(neighbors) = adjacency.get(&u) {
                let mut ready = Vec::new();
                for &v in neighbors {
                    if let Some(deg) = in_degree.get_mut(&v) {
                        *deg -= 1;
                        if *deg == 0 {
                            ready.push(v);
                        }
                    }
                }
                ready.sort_unstable();
                for v in ready {
                    queue.push_back(v);
                }
            }
        }

        if order.len() != self.nodes.len() {
            return Err(format!(
                "Cycle detected in MetaSoundGraph '{}': resolved {} of {} nodes",
                self.name,
                order.len(),
                self.nodes.len()
            ));
        }

        Ok(order)
    }

    /// Renders the DSP graph to a stereo floating-point PCM buffer.
    pub fn render_stereo(
        &self,
        sample_rate: u32,
        duration_s: f32,
    ) -> Result<MetaSoundBuffer, String> {
        if sample_rate == 0 {
            return Err("sample_rate must be greater than zero".to_string());
        }
        if !duration_s.is_finite() || duration_s <= 0.0 {
            return Err("duration_s must be finite and greater than zero".to_string());
        }

        let order = self.topological_order()?;
        let num_samples = ((sample_rate as f64) * (duration_s as f64)).round().max(1.0) as usize;

        let node_map: HashMap<u32, &MetaSoundNode> =
            self.nodes.iter().map(|n| (n.id, n)).collect();
        let mut incoming: HashMap<u32, Vec<u32>> = HashMap::with_capacity(self.nodes.len());
        for node in &self.nodes {
            incoming.insert(node.id, Vec::new());
        }
        for edge in &self.edges {
            if let Some(list) = incoming.get_mut(&edge.to) {
                list.push(edge.from);
            }
        }

        let mut buffers: HashMap<u32, (Vec<f32>, Vec<f32>)> =
            HashMap::with_capacity(self.nodes.len());

        let mut output_ids = Vec::new();

        for node_id in order {
            let node = node_map[&node_id];
            let sources = &incoming[&node_id];

            let mut audio_l = vec![0.0_f32; num_samples];
            let mut audio_r = vec![0.0_f32; num_samples];
            let mut mod_buf = vec![0.0_f32; num_samples];
            let mut has_audio_in = false;
            let mut has_mod_in = false;

            for &src_id in sources {
                let src_node = node_map[&src_id];
                let (src_l, src_r) = &buffers[&src_id];
                if matches!(src_node.kind, MetaSoundNodeKind::Lfo { .. }) {
                    has_mod_in = true;
                    for (dst, &s) in mod_buf.iter_mut().zip(src_l.iter()) {
                        *dst += s;
                    }
                } else {
                    has_audio_in = true;
                    for (dst, &s) in audio_l.iter_mut().zip(src_l.iter()) {
                        *dst += s;
                    }
                    for (dst, &s) in audio_r.iter_mut().zip(src_r.iter()) {
                        *dst += s;
                    }
                }
            }

            let (out_l, out_r) = match &node.kind {
                MetaSoundNodeKind::Oscillator {
                    waveform,
                    freq_hz,
                    gain,
                } => render_oscillator(
                    node.id,
                    *waveform,
                    *freq_hz,
                    *gain,
                    sample_rate,
                    num_samples,
                    if has_mod_in { Some(&mod_buf) } else { None },
                ),
                MetaSoundNodeKind::Lfo { rate_hz, depth } => {
                    render_lfo(*rate_hz, *depth, sample_rate, num_samples)
                }
                MetaSoundNodeKind::BiquadFilter { mode, cutoff_hz, q } => {
                    let (in_l, in_r) = if has_audio_in {
                        (&audio_l, &audio_r)
                    } else {
                        (&mod_buf, &mod_buf)
                    };
                    render_biquad(
                        *mode,
                        *cutoff_hz,
                        *q,
                        sample_rate,
                        in_l,
                        in_r,
                        if has_audio_in && has_mod_in {
                            Some(&mod_buf)
                        } else {
                            None
                        },
                    )
                }
                MetaSoundNodeKind::AdsrEnvelope {
                    attack_s,
                    decay_s,
                    sustain,
                    release_s,
                } => render_adsr(
                    *attack_s,
                    *decay_s,
                    *sustain,
                    *release_s,
                    sample_rate,
                    num_samples,
                    if has_audio_in {
                        Some((&audio_l, &audio_r))
                    } else if has_mod_in {
                        Some((&mod_buf, &mod_buf))
                    } else {
                        None
                    },
                ),
                MetaSoundNodeKind::SchroederReverb {
                    room_size,
                    damping,
                    wet,
                } => {
                    let (in_l, in_r) = if has_audio_in {
                        (&audio_l, &audio_r)
                    } else {
                        (&mod_buf, &mod_buf)
                    };
                    render_schroeder_reverb(*room_size, *damping, *wet, sample_rate, in_l, in_r)
                }
                MetaSoundNodeKind::GranularSynth {
                    grain_size_ms,
                    density_hz,
                    pitch_ratio,
                    base_freq_hz,
                } => render_granular(
                    node.id,
                    *grain_size_ms,
                    *density_hz,
                    *pitch_ratio,
                    *base_freq_hz,
                    sample_rate,
                    num_samples,
                    if has_audio_in {
                        Some((&audio_l, &audio_r))
                    } else {
                        None
                    },
                ),
                MetaSoundNodeKind::AdaptiveStemMixer {
                    combat_intensity,
                    stealth_intensity,
                } => render_adaptive_stems(
                    *combat_intensity,
                    *stealth_intensity,
                    sample_rate,
                    num_samples,
                    if has_audio_in {
                        Some((&audio_l, &audio_r))
                    } else {
                        None
                    },
                ),
                MetaSoundNodeKind::Gain { db } => {
                    let linear = 10.0_f32.powf(*db / 20.0);
                    let mut out_l = vec![0.0_f32; num_samples];
                    let mut out_r = vec![0.0_f32; num_samples];
                    if has_audio_in {
                        for i in 0..num_samples {
                            let m = if has_mod_in {
                                (1.0 + mod_buf[i]).max(0.0)
                            } else {
                                1.0
                            };
                            out_l[i] = audio_l[i] * linear * m;
                            out_r[i] = audio_r[i] * linear * m;
                        }
                    } else if has_mod_in {
                        for i in 0..num_samples {
                            let v = mod_buf[i] * linear;
                            out_l[i] = v;
                            out_r[i] = v;
                        }
                    }
                    (out_l, out_r)
                }
                MetaSoundNodeKind::Mix => {
                    if has_mod_in {
                        for i in 0..num_samples {
                            audio_l[i] += mod_buf[i];
                            audio_r[i] += mod_buf[i];
                        }
                    }
                    (audio_l, audio_r)
                }
                MetaSoundNodeKind::Output => {
                    output_ids.push(node_id);
                    if !has_audio_in && has_mod_in {
                        let r = mod_buf.clone();
                        (mod_buf, r)
                    } else {
                        (audio_l, audio_r)
                    }
                }
            };

            buffers.insert(node_id, (out_l, out_r));
        }

        if output_ids.is_empty() {
            return Err(format!(
                "MetaSoundGraph '{}' has no Output node",
                self.name
            ));
        }

        let mut final_l = vec![0.0_f32; num_samples];
        let mut final_r = vec![0.0_f32; num_samples];
        for id in output_ids {
            let (l, r) = &buffers[&id];
            for (dst, &s) in final_l.iter_mut().zip(l.iter()) {
                *dst += s;
            }
            for (dst, &s) in final_r.iter_mut().zip(r.iter()) {
                *dst += s;
            }
        }

        let (peak_db, rms_db) = compute_loudness(&final_l, &final_r);

        Ok(MetaSoundBuffer {
            sample_rate,
            left: final_l,
            right: final_r,
            peak_db,
            rms_db,
        })
    }

    /// Preset: punchy sci-fi laser blast with pitch-modulated saw/sine blend, resonant filter, and fast ADSR.
    pub fn preset_sci_fi_laser() -> Self {
        Self {
            name: "Sci-Fi Laser".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Pitch Mod LFO".to_string(),
                    kind: MetaSoundNodeKind::Lfo {
                        rate_hz: 14.0,
                        depth: 0.45,
                    },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Laser Saw".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Saw,
                        freq_hz: 880.0,
                        gain: 0.55,
                    },
                    ui_pos: [180.0, -40.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Sub Core Sine".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Sine,
                        freq_hz: 440.0,
                        gain: 0.35,
                    },
                    ui_pos: [180.0, 60.0],
                },
                MetaSoundNode {
                    id: 4,
                    name: "Osc Mix".to_string(),
                    kind: MetaSoundNodeKind::Mix,
                    ui_pos: [360.0, 10.0],
                },
                MetaSoundNode {
                    id: 5,
                    name: "Resonant BandPass".to_string(),
                    kind: MetaSoundNodeKind::BiquadFilter {
                        mode: BiquadMode::BandPass,
                        cutoff_hz: 1400.0,
                        q: 2.2,
                    },
                    ui_pos: [520.0, 10.0],
                },
                MetaSoundNode {
                    id: 6,
                    name: "Laser Envelope".to_string(),
                    kind: MetaSoundNodeKind::AdsrEnvelope {
                        attack_s: 0.004,
                        decay_s: 0.16,
                        sustain: 0.18,
                        release_s: 0.12,
                    },
                    ui_pos: [690.0, 10.0],
                },
                MetaSoundNode {
                    id: 7,
                    name: "Master Gain".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: -1.5 },
                    ui_pos: [850.0, 10.0],
                },
                MetaSoundNode {
                    id: 8,
                    name: "Stereo Output".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [1010.0, 10.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 1, to: 3 },
                MetaSoundEdge { from: 2, to: 4 },
                MetaSoundEdge { from: 3, to: 4 },
                MetaSoundEdge { from: 4, to: 5 },
                MetaSoundEdge { from: 1, to: 5 },
                MetaSoundEdge { from: 5, to: 6 },
                MetaSoundEdge { from: 6, to: 7 },
                MetaSoundEdge { from: 7, to: 8 },
            ],
        }
    }

    /// Preset: lush ambient cavern pad with detuned oscillators, LFO-swept low-pass filter, and Schroeder reverb.
    pub fn preset_ambient_cavern_pad() -> Self {
        Self {
            name: "Ambient Cavern Pad".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Slow Filter LFO".to_string(),
                    kind: MetaSoundNodeKind::Lfo {
                        rate_hz: 0.25,
                        depth: 0.35,
                    },
                    ui_pos: [0.0, -80.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Pad Root Triangle".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Triangle,
                        freq_hz: 110.0,
                        gain: 0.4,
                    },
                    ui_pos: [0.0, 20.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Pad Fifth Sine".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Sine,
                        freq_hz: 164.81,
                        gain: 0.35,
                    },
                    ui_pos: [0.0, 120.0],
                },
                MetaSoundNode {
                    id: 4,
                    name: "Pad Mix".to_string(),
                    kind: MetaSoundNodeKind::Mix,
                    ui_pos: [210.0, 60.0],
                },
                MetaSoundNode {
                    id: 5,
                    name: "Warm LowPass".to_string(),
                    kind: MetaSoundNodeKind::BiquadFilter {
                        mode: BiquadMode::LowPass,
                        cutoff_hz: 720.0,
                        q: 1.1,
                    },
                    ui_pos: [390.0, 60.0],
                },
                MetaSoundNode {
                    id: 6,
                    name: "Pad Swell ADSR".to_string(),
                    kind: MetaSoundNodeKind::AdsrEnvelope {
                        attack_s: 0.25,
                        decay_s: 0.30,
                        sustain: 0.72,
                        release_s: 0.35,
                    },
                    ui_pos: [570.0, 60.0],
                },
                MetaSoundNode {
                    id: 7,
                    name: "Cavern Reverb".to_string(),
                    kind: MetaSoundNodeKind::SchroederReverb {
                        room_size: 0.86,
                        damping: 0.32,
                        wet: 0.62,
                    },
                    ui_pos: [750.0, 60.0],
                },
                MetaSoundNode {
                    id: 8,
                    name: "Master Gain".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: -2.0 },
                    ui_pos: [930.0, 60.0],
                },
                MetaSoundNode {
                    id: 9,
                    name: "Stereo Output".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [1090.0, 60.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 2, to: 4 },
                MetaSoundEdge { from: 3, to: 4 },
                MetaSoundEdge { from: 4, to: 5 },
                MetaSoundEdge { from: 1, to: 5 },
                MetaSoundEdge { from: 5, to: 6 },
                MetaSoundEdge { from: 6, to: 7 },
                MetaSoundEdge { from: 7, to: 8 },
                MetaSoundEdge { from: 8, to: 9 },
            ],
        }
    }

    /// Preset: adaptive combat music using equal-power Exploration/Stealth/Combat stem crossfading.
    pub fn preset_adaptive_combat_music() -> Self {
        Self {
            name: "Adaptive Combat Music".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Adaptive Stems".to_string(),
                    kind: MetaSoundNodeKind::AdaptiveStemMixer {
                        combat_intensity: 0.75,
                        stealth_intensity: 0.15,
                    },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Tone Sculpt LowPass".to_string(),
                    kind: MetaSoundNodeKind::BiquadFilter {
                        mode: BiquadMode::LowPass,
                        cutoff_hz: 9500.0,
                        q: 0.707,
                    },
                    ui_pos: [220.0, 0.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Room Glue Reverb".to_string(),
                    kind: MetaSoundNodeKind::SchroederReverb {
                        room_size: 0.42,
                        damping: 0.48,
                        wet: 0.20,
                    },
                    ui_pos: [440.0, 0.0],
                },
                MetaSoundNode {
                    id: 4,
                    name: "Master Gain".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: -1.0 },
                    ui_pos: [660.0, 0.0],
                },
                MetaSoundNode {
                    id: 5,
                    name: "Stereo Output".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [840.0, 0.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 2, to: 3 },
                MetaSoundEdge { from: 3, to: 4 },
                MetaSoundEdge { from: 4, to: 5 },
            ],
        }
    }

    /// Preset: atmospheric granular wind built from pink noise, windowed granular clouds, and sweeping bandpass.
    pub fn preset_granular_wind() -> Self {
        Self {
            name: "Granular Wind".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Pink Noise Bed".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::PinkNoise,
                        freq_hz: 0.0,
                        gain: 0.65,
                    },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Wind Granulator".to_string(),
                    kind: MetaSoundNodeKind::GranularSynth {
                        grain_size_ms: 85.0,
                        density_hz: 24.0,
                        pitch_ratio: 1.0,
                        base_freq_hz: 220.0,
                    },
                    ui_pos: [210.0, 0.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Gust Sweep LFO".to_string(),
                    kind: MetaSoundNodeKind::Lfo {
                        rate_hz: 0.35,
                        depth: 0.40,
                    },
                    ui_pos: [210.0, 120.0],
                },
                MetaSoundNode {
                    id: 4,
                    name: "Howl BandPass".to_string(),
                    kind: MetaSoundNodeKind::BiquadFilter {
                        mode: BiquadMode::BandPass,
                        cutoff_hz: 520.0,
                        q: 1.8,
                    },
                    ui_pos: [430.0, 40.0],
                },
                MetaSoundNode {
                    id: 5,
                    name: "Open Space Reverb".to_string(),
                    kind: MetaSoundNodeKind::SchroederReverb {
                        room_size: 0.72,
                        damping: 0.45,
                        wet: 0.38,
                    },
                    ui_pos: [640.0, 40.0],
                },
                MetaSoundNode {
                    id: 6,
                    name: "Master Gain".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: 0.0 },
                    ui_pos: [850.0, 40.0],
                },
                MetaSoundNode {
                    id: 7,
                    name: "Stereo Output".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [1030.0, 40.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 2, to: 4 },
                MetaSoundEdge { from: 3, to: 4 },
                MetaSoundEdge { from: 4, to: 5 },
                MetaSoundEdge { from: 5, to: 6 },
                MetaSoundEdge { from: 6, to: 7 },
            ],
        }
    }
}

/// Deterministic xorshift64 PRNG for noise generators and granular jitter.
struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self {
            state: if seed == 0 {
                0x9E37_79B9_7F4A_7C15
            } else {
                seed
            },
        }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    /// Returns a value uniformly distributed in `[0.0, 1.0)`.
    fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / ((1u32 << 24) as f32))
    }

    /// Returns a value uniformly distributed in `[-1.0, 1.0)`.
    fn next_signed(&mut self) -> f32 {
        self.next_f32() * 2.0 - 1.0
    }
}

/// Paul Kellet's 7-stage pink noise filter state.
#[derive(Default)]
struct PinkNoiseState {
    b0: f32,
    b1: f32,
    b2: f32,
    b3: f32,
    b4: f32,
    b5: f32,
    b6: f32,
}

impl PinkNoiseState {
    fn process(&mut self, white: f32) -> f32 {
        self.b0 = 0.99886 * self.b0 + white * 0.0555179;
        self.b1 = 0.99332 * self.b1 + white * 0.0750759;
        self.b2 = 0.96900 * self.b2 + white * 0.153_852;
        self.b3 = 0.86650 * self.b3 + white * 0.3104856;
        self.b4 = 0.55000 * self.b4 + white * 0.5329522;
        self.b5 = -0.7616 * self.b5 - white * 0.0168980;
        let pink = self.b0
            + self.b1
            + self.b2
            + self.b3
            + self.b4
            + self.b5
            + self.b6
            + white * 0.5362;
        self.b6 = white * 0.115926;
        pink * 0.11
    }
}

fn render_oscillator(
    node_id: u32,
    waveform: OscWaveform,
    freq_hz: f32,
    gain: f32,
    sample_rate: u32,
    num_samples: usize,
    mod_in: Option<&[f32]>,
) -> (Vec<f32>, Vec<f32>) {
    let mut left = vec![0.0_f32; num_samples];
    let mut right = vec![0.0_f32; num_samples];
    let sr = sample_rate as f32;
    let nyquist = sr * 0.49;

    match waveform {
        OscWaveform::WhiteNoise => {
            let mut rng_l = XorShift64::new((node_id as u64).wrapping_mul(0x517C_C1B7_2722_0A95) ^ 1);
            let mut rng_r = XorShift64::new((node_id as u64).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 2);
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                *l = rng_l.next_signed() * gain;
                *r = rng_r.next_signed() * gain;
            }
        }
        OscWaveform::PinkNoise => {
            let mut rng_l = XorShift64::new((node_id as u64).wrapping_mul(0x517C_C1B7_2722_0A95) ^ 3);
            let mut rng_r = XorShift64::new((node_id as u64).wrapping_mul(0x2545_F491_4F6C_DD1D) ^ 4);
            let mut pink_l = PinkNoiseState::default();
            let mut pink_r = PinkNoiseState::default();
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                *l = pink_l.process(rng_l.next_signed()) * gain;
                *r = pink_r.process(rng_r.next_signed()) * gain;
            }
        }
        _ => {
            let mut phase = 0.0_f32;
            for i in 0..num_samples {
                let m = mod_in.map_or(0.0, |buf| buf[i]);
                let inst_freq = (freq_hz * (1.0 + m)).clamp(0.1, nyquist);
                let sample = match waveform {
                    OscWaveform::Sine => (TAU * phase).sin(),
                    OscWaveform::Saw => 2.0 * phase - 1.0,
                    OscWaveform::Square => {
                        if phase < 0.5 {
                            1.0
                        } else {
                            -1.0
                        }
                    }
                    OscWaveform::Triangle => 4.0 * (phase - 0.5).abs() - 1.0,
                    OscWaveform::WhiteNoise | OscWaveform::PinkNoise => 0.0,
                } * gain;
                left[i] = sample;
                right[i] = sample;
                phase = (phase + inst_freq / sr).fract();
                if phase < 0.0 {
                    phase += 1.0;
                }
            }
        }
    }

    (left, right)
}

fn render_lfo(
    rate_hz: f32,
    depth: f32,
    sample_rate: u32,
    num_samples: usize,
) -> (Vec<f32>, Vec<f32>) {
    let mut left = vec![0.0_f32; num_samples];
    let mut right = vec![0.0_f32; num_samples];
    let sr = sample_rate as f32;
    for i in 0..num_samples {
        let t = (i as f32) / sr;
        let v = depth * (TAU * rate_hz * t).sin();
        left[i] = v;
        right[i] = v;
    }
    (left, right)
}

#[derive(Clone, Copy)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn compute(mode: BiquadMode, cutoff_hz: f32, q: f32, sr: f32) -> Self {
        let fc = cutoff_hz.clamp(10.0, sr * 0.49);
        let q_safe = q.clamp(0.1, 20.0);
        let w0 = TAU * fc / sr;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q_safe);

        let (b0, b1, b2, a0, a1, a2) = match mode {
            BiquadMode::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            BiquadMode::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            BiquadMode::BandPass => (
                alpha,
                0.0,
                -alpha,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

#[derive(Default)]
struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: BiquadCoeffs) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = c.b1 * x - c.a1 * y + self.z2;
        self.z2 = c.b2 * x - c.a2 * y;
        y
    }
}

fn render_biquad(
    mode: BiquadMode,
    cutoff_hz: f32,
    q: f32,
    sample_rate: u32,
    in_l: &[f32],
    in_r: &[f32],
    mod_in: Option<&[f32]>,
) -> (Vec<f32>, Vec<f32>) {
    let n = in_l.len();
    let mut out_l = vec![0.0_f32; n];
    let mut out_r = vec![0.0_f32; n];
    let sr = sample_rate as f32;
    let mut state_l = BiquadState::default();
    let mut state_r = BiquadState::default();

    if let Some(m_buf) = mod_in {
        for i in 0..n {
            let inst_cutoff = cutoff_hz * (1.0 + m_buf[i]).max(0.05);
            let coeffs = BiquadCoeffs::compute(mode, inst_cutoff, q, sr);
            out_l[i] = state_l.process(in_l[i], coeffs);
            out_r[i] = state_r.process(in_r[i], coeffs);
        }
    } else {
        let coeffs = BiquadCoeffs::compute(mode, cutoff_hz, q, sr);
        for i in 0..n {
            out_l[i] = state_l.process(in_l[i], coeffs);
            out_r[i] = state_r.process(in_r[i], coeffs);
        }
    }

    (out_l, out_r)
}

fn render_adsr(
    attack_s: f32,
    decay_s: f32,
    sustain: f32,
    release_s: f32,
    sample_rate: u32,
    num_samples: usize,
    audio_in: Option<(&[f32], &[f32])>,
) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate as f32;
    let atk_samples = (attack_s.max(0.0) * sr).round() as usize;
    let dec_samples = (decay_s.max(0.0) * sr).round() as usize;
    let rel_samples = (release_s.max(0.0) * sr).round() as usize;
    let sus = sustain.clamp(0.0, 1.0);
    let gate_off = num_samples.saturating_sub(rel_samples);

    let mut out_l = vec![0.0_f32; num_samples];
    let mut out_r = vec![0.0_f32; num_samples];

    let mut env = 0.0_f32;
    let mut release_start_level = sus;

    for i in 0..num_samples {
        if i >= gate_off {
            if i == gate_off {
                release_start_level = env;
            }
            if rel_samples == 0 {
                env = 0.0;
            } else {
                let rel_progress = ((i - gate_off) as f32) / (rel_samples as f32);
                env = (release_start_level * (1.0 - rel_progress)).max(0.0);
            }
        } else if atk_samples > 0 && i < atk_samples {
            env = (i as f32) / (atk_samples as f32);
        } else if dec_samples > 0 && i < atk_samples + dec_samples {
            let dec_progress = ((i - atk_samples) as f32) / (dec_samples as f32);
            env = 1.0 - (1.0 - sus) * dec_progress;
        } else {
            env = sus;
        }

        if let Some((in_l, in_r)) = audio_in {
            out_l[i] = in_l[i] * env;
            out_r[i] = in_r[i] * env;
        } else {
            out_l[i] = env;
            out_r[i] = env;
        }
    }

    (out_l, out_r)
}

struct CombFilter {
    buffer: Vec<f32>,
    idx: usize,
    filter_store: f32,
}

impl CombFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buffer: vec![0.0; delay_samples.max(1)],
            idx: 0,
            filter_store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32, feedback: f32, damping: f32) -> f32 {
        let output = self.buffer[self.idx];
        self.filter_store = output * (1.0 - damping) + self.filter_store * damping;
        self.buffer[self.idx] = input + self.filter_store * feedback;
        self.idx += 1;
        if self.idx >= self.buffer.len() {
            self.idx = 0;
        }
        output
    }
}

struct AllpassFilter {
    buffer: Vec<f32>,
    idx: usize,
}

impl AllpassFilter {
    fn new(delay_samples: usize) -> Self {
        Self {
            buffer: vec![0.0; delay_samples.max(1)],
            idx: 0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        const FEEDBACK: f32 = 0.5;
        let delayed = self.buffer[self.idx];
        let output = -input + delayed;
        self.buffer[self.idx] = input + delayed * FEEDBACK;
        self.idx += 1;
        if self.idx >= self.buffer.len() {
            self.idx = 0;
        }
        output
    }
}

fn render_schroeder_reverb(
    room_size: f32,
    damping: f32,
    wet: f32,
    sample_rate: u32,
    in_l: &[f32],
    in_r: &[f32],
) -> (Vec<f32>, Vec<f32>) {
    const COMB_TUNINGS_44K: [usize; 4] = [1116, 1188, 1277, 1356];
    const ALLPASS_TUNINGS_44K: [usize; 2] = [556, 441];
    const STEREO_SPREAD: usize = 23;

    let scale = (sample_rate as f32) / 44100.0;
    let scale_len = |base: usize| -> usize { ((base as f32) * scale).round().max(1.0) as usize };

    let mut combs_l: Vec<CombFilter> = COMB_TUNINGS_44K
        .iter()
        .map(|&d| CombFilter::new(scale_len(d)))
        .collect();
    let mut combs_r: Vec<CombFilter> = COMB_TUNINGS_44K
        .iter()
        .map(|&d| CombFilter::new(scale_len(d + STEREO_SPREAD)))
        .collect();

    let mut allpass_l: Vec<AllpassFilter> = ALLPASS_TUNINGS_44K
        .iter()
        .map(|&d| AllpassFilter::new(scale_len(d)))
        .collect();
    let mut allpass_r: Vec<AllpassFilter> = ALLPASS_TUNINGS_44K
        .iter()
        .map(|&d| AllpassFilter::new(scale_len(d + STEREO_SPREAD)))
        .collect();

    let feedback = (0.70 + 0.26 * room_size.clamp(0.0, 1.0)).min(0.97);
    let damp = damping.clamp(0.0, 0.99);
    let wet_mix = wet.clamp(0.0, 1.0);
    let dry_mix = 1.0 - wet_mix;

    let n = in_l.len();
    let mut out_l = vec![0.0_f32; n];
    let mut out_r = vec![0.0_f32; n];

    for i in 0..n {
        let mono_in = (in_l[i] + in_r[i]) * 0.5;

        let mut acc_l = 0.0_f32;
        for c in &mut combs_l {
            acc_l += c.process(mono_in, feedback, damp);
        }
        acc_l *= 0.25;
        for ap in &mut allpass_l {
            acc_l = ap.process(acc_l);
        }

        let mut acc_r = 0.0_f32;
        for c in &mut combs_r {
            acc_r += c.process(mono_in, feedback, damp);
        }
        acc_r *= 0.25;
        for ap in &mut allpass_r {
            acc_r = ap.process(acc_r);
        }

        out_l[i] = dry_mix * in_l[i] + wet_mix * acc_l;
        out_r[i] = dry_mix * in_r[i] + wet_mix * acc_r;
    }

    (out_l, out_r)
}

#[allow(clippy::too_many_arguments)]
fn render_granular(
    node_id: u32,
    grain_size_ms: f32,
    density_hz: f32,
    pitch_ratio: f32,
    base_freq_hz: f32,
    sample_rate: u32,
    num_samples: usize,
    audio_in: Option<(&[f32], &[f32])>,
) -> (Vec<f32>, Vec<f32>) {
    let sr = sample_rate as f32;
    let grain_len = ((grain_size_ms.clamp(5.0, 500.0) * 0.001) * sr)
        .round()
        .max(16.0) as usize;
    let density = density_hz.clamp(0.5, 200.0);
    let pitch = pitch_ratio.clamp(0.125, 8.0);
    let base_freq = base_freq_hz.clamp(20.0, sr * 0.45);
    let hop = ((sr / density).round().max(1.0)) as usize;

    let overlap = ((grain_len as f32) / (hop as f32)).max(1.0);
    let norm = 1.0 / overlap.sqrt();

    let mut out_l = vec![0.0_f32; num_samples];
    let mut out_r = vec![0.0_f32; num_samples];
    let mut rng = XorShift64::new((node_id as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5);

    let mut start = 0usize;
    while start < num_samples {
        let pan = rng.next_f32(); // 0 = left, 1 = right
        let pan_l = (1.0 - pan).sqrt();
        let pan_r = pan.sqrt();
        let micro_detune = 1.0 + rng.next_signed() * 0.015;
        let grain_freq = base_freq * pitch * micro_detune;
        let phase_offset = rng.next_f32() * TAU;

        let read_origin = if num_samples > grain_len {
            let jitter = (rng.next_signed() * (grain_len as f32) * 0.25) as isize;
            (start as isize + jitter).clamp(0, (num_samples - 1) as isize) as usize
        } else {
            0
        };

        let end = (start + grain_len).min(num_samples);
        let inv_grain_len = 1.0 / (grain_len as f32);

        for (offset, dst_idx) in (start..end).enumerate() {
            let win = 0.5 * (1.0 - (TAU * (offset as f32) * inv_grain_len).cos());
            let (sl, sr_s) = if let Some((in_l, in_r)) = audio_in {
                let pos = (read_origin as f32) + (offset as f32) * pitch;
                let idx0 = (pos.floor() as usize).min(num_samples - 1);
                let idx1 = (idx0 + 1).min(num_samples - 1);
                let frac = pos - pos.floor();
                let il = in_l[idx0] * (1.0 - frac) + in_l[idx1] * frac;
                let ir = in_r[idx0] * (1.0 - frac) + in_r[idx1] * frac;
                (il, ir)
            } else {
                let t = (offset as f32) / sr;
                let s = 0.65 * (TAU * grain_freq * t + phase_offset).sin()
                    + 0.25 * (TAU * grain_freq * 2.0 * t + phase_offset).sin()
                    + 0.10 * (TAU * grain_freq * 3.0 * t).sin();
                (s, s)
            };

            out_l[dst_idx] += sl * win * pan_l * norm;
            out_r[dst_idx] += sr_s * win * pan_r * norm;
        }

        let jitter_hop = ((hop as f32) * (0.85 + 0.30 * rng.next_f32())).round().max(1.0) as usize;
        start = start.saturating_add(jitter_hop);
    }

    (out_l, out_r)
}

fn render_adaptive_stems(
    combat_intensity: f32,
    stealth_intensity: f32,
    sample_rate: u32,
    num_samples: usize,
    audio_in: Option<(&[f32], &[f32])>,
) -> (Vec<f32>, Vec<f32>) {
    let mut c = combat_intensity.clamp(0.0, 1.0);
    let mut s = stealth_intensity.clamp(0.0, 1.0);
    let sum = c + s;
    let e = if sum > 1.0 {
        c /= sum;
        s /= sum;
        0.0
    } else {
        1.0 - sum
    };

    // Equal-power crossfade weights (w_exp^2 + w_stl^2 + w_cmb^2 == 1.0)
    let w_exp = e.sqrt();
    let w_stl = s.sqrt();
    let w_cmb = c.sqrt();

    let sr = sample_rate as f32;
    let mut out_l = vec![0.0_f32; num_samples];
    let mut out_r = vec![0.0_f32; num_samples];

    // Exploration pentatonic arpeggio notes (Hz)
    const EXP_ARP: [f32; 4] = [261.63, 329.63, 392.00, 493.88];
    // Combat bass ostinato notes (Hz)
    const CMB_BASS: [f32; 4] = [65.41, 65.41, 77.78, 98.00];

    let mut hihat_rng = XorShift64::new(0xC0B4_757E_1234_5678);

    for i in 0..num_samples {
        let t = (i as f32) / sr;

        // 1. Exploration stem: warm pad chord + gentle arpeggio
        let exp_pad = 0.22 * (TAU * 130.81 * t).sin()
            + 0.16 * (TAU * 196.00 * t).sin()
            + 0.12 * (TAU * 246.94 * t).sin();
        let arp_step = ((t * 2.0) as usize) % EXP_ARP.len();
        let arp_phase = (t * 2.0).fract();
        let arp_env = (-arp_phase * 5.0).exp();
        let exp_arp = 0.22 * (TAU * EXP_ARP[arp_step] * t).sin() * arp_env;
        let exp_l = exp_pad + exp_arp * 0.85;
        let exp_r = exp_pad + exp_arp * 0.55;

        // 2. Stealth stem: tense low drone + minor-second pulse + subtle high shimmer
        let stl_pulse = 0.5 + 0.5 * (TAU * 0.75 * t).sin();
        let stl_sub = 0.28 * (TAU * 65.41 * t).sin() + 0.14 * (TAU * 69.30 * t).sin();
        let stl_shimmer = 0.08 * (TAU * 1046.5 * t).sin() * stl_pulse;
        let stl_l = stl_sub + stl_shimmer * 0.6;
        let stl_r = stl_sub + stl_shimmer;

        // 3. Combat stem: 140 BPM driving kick, hi-hat, and saw/square bass ostinato
        let beat_rate = 140.0 / 60.0;
        let beat_pos = (t * beat_rate).fract();
        let kick_freq = 45.0 + 115.0 * (-beat_pos * 28.0).exp();
        let kick = 0.42 * (TAU * kick_freq * beat_pos / beat_rate).sin() * (-beat_pos * 12.0).exp();

        let eighth_pos = (t * beat_rate * 2.0).fract();
        let hihat = 0.12 * hihat_rng.next_signed() * (-eighth_pos * 40.0).exp();

        let bass_step = ((t * beat_rate) as usize) % CMB_BASS.len();
        let bass_f = CMB_BASS[bass_step];
        let saw = 2.0 * (bass_f * t).fract() - 1.0;
        let bass = 0.24 * saw * (0.4 + 0.6 * (-beat_pos * 4.0).exp());

        let cmb_l = kick + bass + hihat * 0.7;
        let cmb_r = kick + bass + hihat * 1.0;

        let mut l = w_exp * exp_l + w_stl * stl_l + w_cmb * cmb_l;
        let mut r = w_exp * exp_r + w_stl * stl_r + w_cmb * cmb_r;

        if let Some((in_l, in_r)) = audio_in {
            l += in_l[i];
            r += in_r[i];
        }

        out_l[i] = l;
        out_r[i] = r;
    }

    (out_l, out_r)
}

fn compute_loudness(left: &[f32], right: &[f32]) -> (f32, f32) {
    let mut peak = 0.0_f32;
    let mut sum_sq = 0.0_f64;

    for (&l, &r) in left.iter().zip(right.iter()) {
        peak = peak.max(l.abs()).max(r.abs());
        sum_sq += (l as f64) * (l as f64) + (r as f64) * (r as f64);
    }

    let count = (left.len() + right.len()).max(1) as f64;
    let rms = (sum_sq / count).sqrt() as f32;

    let peak_db = if peak > 1e-12 {
        20.0 * peak.log10()
    } else {
        -120.0
    };
    let rms_db = if rms > 1e-12 {
        20.0 * rms.log10()
    } else {
        -120.0
    };

    (peak_db, rms_db)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_non_silent_finite_stereo(buf: &MetaSoundBuffer, expected_samples: usize) {
        assert_eq!(buf.left.len(), expected_samples);
        assert_eq!(buf.right.len(), expected_samples);
        assert!(buf.peak_db.is_finite(), "peak_db must be finite");
        assert!(buf.rms_db.is_finite(), "rms_db must be finite");
        assert!(
            buf.peak_db > -60.0,
            "buffer should be non-silent, got peak_db={}",
            buf.peak_db
        );
        assert!(
            buf.rms_db > -80.0,
            "buffer should have audible RMS, got rms_db={}",
            buf.rms_db
        );
        for (&l, &r) in buf.left.iter().zip(buf.right.iter()) {
            assert!(l.is_finite(), "left sample must be finite");
            assert!(r.is_finite(), "right sample must be finite");
        }
    }

    #[test]
    fn all_four_presets_render_non_silent_finite_stereo_pcm() {
        let sample_rate = 44_100;
        let duration_s = 0.5;
        let expected = 22_050;

        let presets = [
            MetaSoundGraph::preset_sci_fi_laser(),
            MetaSoundGraph::preset_ambient_cavern_pad(),
            MetaSoundGraph::preset_adaptive_combat_music(),
            MetaSoundGraph::preset_granular_wind(),
        ];

        for preset in &presets {
            let buf = preset
                .render_stereo(sample_rate, duration_s)
                .unwrap_or_else(|e| panic!("Preset '{}' failed to render: {}", preset.name, e));
            assert_non_silent_finite_stereo(&buf, expected);

            // Verify serde JSON roundtrip on graph
            let json = serde_json::to_string(preset).expect("serialize preset");
            let decoded: MetaSoundGraph =
                serde_json::from_str(&json).expect("deserialize preset");
            assert_eq!(*preset, decoded);
        }
    }

    #[test]
    fn lowpass_biquad_attenuates_high_frequencies() {
        let make_graph = |freq_hz: f32| MetaSoundGraph {
            name: "LowPass Test".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Sine".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Sine,
                        freq_hz,
                        gain: 1.0,
                    },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "LPF".to_string(),
                    kind: MetaSoundNodeKind::BiquadFilter {
                        mode: BiquadMode::LowPass,
                        cutoff_hz: 500.0,
                        q: 0.707,
                    },
                    ui_pos: [100.0, 0.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Out".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [200.0, 0.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 2, to: 3 },
            ],
        };

        let low_buf = make_graph(120.0).render_stereo(44_100, 0.25).unwrap();
        let high_buf = make_graph(8000.0).render_stereo(44_100, 0.25).unwrap();

        assert!(
            low_buf.rms_db > high_buf.rms_db + 20.0,
            "LowPass should strongly attenuate 8 kHz vs 120 Hz: low={} dB, high={} dB",
            low_buf.rms_db,
            high_buf.rms_db
        );
    }

    #[test]
    fn schroeder_reverb_produces_non_zero_tail() {
        // Short burst via ADSR (first ~0.12s active, silent after 0.15s) fed into SchroederReverb
        let graph = MetaSoundGraph {
            name: "Reverb Tail Test".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Burst Osc".to_string(),
                    kind: MetaSoundNodeKind::Oscillator {
                        waveform: OscWaveform::Saw,
                        freq_hz: 330.0,
                        gain: 0.9,
                    },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Short Gate".to_string(),
                    kind: MetaSoundNodeKind::AdsrEnvelope {
                        attack_s: 0.002,
                        decay_s: 0.08,
                        sustain: 0.0,
                        release_s: 0.01,
                    },
                    ui_pos: [150.0, 0.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Reverb".to_string(),
                    kind: MetaSoundNodeKind::SchroederReverb {
                        room_size: 0.9,
                        damping: 0.25,
                        wet: 0.8,
                    },
                    ui_pos: [300.0, 0.0],
                },
                MetaSoundNode {
                    id: 4,
                    name: "Out".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [450.0, 0.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 2, to: 3 },
                MetaSoundEdge { from: 3, to: 4 },
            ],
        };

        let sample_rate = 44_100;
        let buf = graph.render_stereo(sample_rate, 0.8).unwrap();

        // Check energy in the tail region [0.35s .. 0.75s] well after the dry burst ended
        let tail_start = (0.35 * sample_rate as f32) as usize;
        let tail_end = (0.75 * sample_rate as f32) as usize;
        let tail_energy: f32 = buf.left[tail_start..tail_end]
            .iter()
            .zip(buf.right[tail_start..tail_end].iter())
            .map(|(l, r)| l * l + r * r)
            .sum();

        assert!(
            tail_energy > 1e-4,
            "Schroeder reverb must produce a non-zero decaying tail, got energy={}",
            tail_energy
        );
    }

    #[test]
    fn cycle_detection_rejects_cyclic_graphs() {
        let cyclic = MetaSoundGraph {
            name: "Cyclic Graph".to_string(),
            nodes: vec![
                MetaSoundNode {
                    id: 1,
                    name: "Gain A".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: 0.0 },
                    ui_pos: [0.0, 0.0],
                },
                MetaSoundNode {
                    id: 2,
                    name: "Gain B".to_string(),
                    kind: MetaSoundNodeKind::Gain { db: 0.0 },
                    ui_pos: [100.0, 0.0],
                },
                MetaSoundNode {
                    id: 3,
                    name: "Out".to_string(),
                    kind: MetaSoundNodeKind::Output,
                    ui_pos: [200.0, 0.0],
                },
            ],
            edges: vec![
                MetaSoundEdge { from: 1, to: 2 },
                MetaSoundEdge { from: 2, to: 1 },
                MetaSoundEdge { from: 2, to: 3 },
            ],
        };

        let err = cyclic
            .render_stereo(44_100, 0.1)
            .expect_err("cyclic graph must be rejected");
        assert!(
            err.to_lowercase().contains("cycle"),
            "error message should mention cycle, got: {}",
            err
        );
    }
}
