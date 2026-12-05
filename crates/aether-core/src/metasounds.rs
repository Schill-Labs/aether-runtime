//! Visual DSP Audio Node Graph (`MetaSounds`-style procedural audio synthesis).
//!
//! Provides a serializable directed acyclic graph (DAG) of stereo DSP audio nodes
//! evaluated in deterministic topological order (Kahn's algorithm with cycle rejection)
//! at sample-accurate floating-point precision.
//!
//! Real-time use: [`MetaSoundGraph::compile`] turns the graph into a flat
//! [`MetaProgram`](crate::game_audio::meta_program::MetaProgram) that a
//! [`MetaInstance`](crate::game_audio::meta_program::MetaInstance) runs in 256-frame blocks on the
//! audio thread (no allocation, no locks). [`MetaSoundGraph::render_stereo`] drives the very same
//! program offline, so what the editor renders is what the player plays.

use crate::game_audio::clip::{AudioError, ClipLibrary};
use crate::game_audio::dsp::BLOCK;
use crate::game_audio::meta_program::{MetaInstance, MetaProgram};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};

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
    /// Plays a preloaded clip from the project library (resolved when the graph is compiled).
    WavePlayer {
        clip: String,
        gain: f32,
        pitch: f32,
        looping: bool,
    },
    /// Stereo feedback delay (up to two seconds).
    Delay {
        time_ms: f32,
        feedback: f32,
        mix: f32,
    },
    /// Equal-power pan of the mono sum (`-1` left .. `1` right).
    Pan {
        pan: f32,
    },
    /// `tanh` soft clipper with output normalisation.
    Saturator {
        drive: f32,
    },
}

/// A named value gameplay can set on a running graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GraphInput {
    pub name: String,
    pub default: f32,
    /// Trigger inputs fire an event at an exact sample instead of carrying a level.
    #[serde(default)]
    pub is_trigger: bool,
}

/// Connects a graph input to one parameter of one node (`param` is the field name, e.g.
/// `"cutoff_hz"`) or, for envelopes / wave players / granular nodes, to `"trigger"` / `"gate"`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InputBinding {
    pub input: String,
    pub node: u32,
    pub param: String,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MetaSoundGraph {
    pub name: String,
    pub nodes: Vec<MetaSoundNode>,
    pub edges: Vec<MetaSoundEdge>,
    /// Parameters and triggers settable from gameplay while the graph plays.
    #[serde(default)]
    pub inputs: Vec<GraphInput>,
    #[serde(default)]
    pub bindings: Vec<InputBinding>,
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

    /// Compile into a flat program for real-time playback. `clips` resolves wave-player clips.
    pub fn compile(&self, sample_rate: u32, clips: &ClipLibrary) -> Result<std::sync::Arc<MetaProgram>, AudioError> {
        MetaProgram::compile(self, sample_rate, clips)
    }

    /// Renders the DSP graph to a stereo floating-point PCM buffer by running the compiled
    /// real-time program in blocks. Envelopes are released `release_s` before the end.
    pub fn render_stereo(
        &self,
        sample_rate: u32,
        duration_s: f32,
    ) -> Result<MetaSoundBuffer, String> {
        self.render_stereo_with(sample_rate, duration_s, &ClipLibrary::new())
    }

    /// Like [`Self::render_stereo`] with a clip library for wave-player nodes.
    pub fn render_stereo_with(
        &self,
        sample_rate: u32,
        duration_s: f32,
        clips: &ClipLibrary,
    ) -> Result<MetaSoundBuffer, String> {
        if sample_rate == 0 {
            return Err("sample_rate must be greater than zero".to_string());
        }
        if !duration_s.is_finite() || duration_s <= 0.0 {
            return Err("duration_s must be finite and greater than zero".to_string());
        }
        let prog = MetaProgram::compile(self, sample_rate, clips).map_err(|e| e.to_string())?;
        let num_samples = ((sample_rate as f64) * (duration_s as f64)).round().max(1.0) as usize;
        let release_samples = self
            .nodes
            .iter()
            .filter_map(|n| match n.kind {
                MetaSoundNodeKind::AdsrEnvelope { release_s, .. } => Some((release_s.max(0.0) * sample_rate as f32).round() as usize),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        let mut inst = MetaInstance::new(prog);
        inst.release_at(num_samples.saturating_sub(release_samples) as u64);
        let mut left = vec![0.0_f32; num_samples];
        let mut right = vec![0.0_f32; num_samples];
        let mut pos = 0usize;
        while pos < num_samples {
            let n = (num_samples - pos).min(BLOCK);
            inst.render(pos as u64, n, &mut left[pos..pos + n], &mut right[pos..pos + n]);
            pos += n;
        }
        let (peak_db, rms_db) = compute_loudness(&left, &right);
        Ok(MetaSoundBuffer {
            sample_rate,
            left,
            right,
            peak_db,
            rms_db,
        })
    }

    /// Preset: punchy sci-fi laser blast with pitch-modulated saw/sine blend, resonant filter, and fast ADSR.
    pub fn preset_sci_fi_laser() -> Self {
        Self {
            inputs: Vec::new(),
            bindings: Vec::new(),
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
            inputs: Vec::new(),
            bindings: Vec::new(),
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
            inputs: Vec::new(),
            bindings: Vec::new(),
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
            inputs: Vec::new(),
            bindings: Vec::new(),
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
            ..Default::default()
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
            ..Default::default()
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
            ..Default::default()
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
