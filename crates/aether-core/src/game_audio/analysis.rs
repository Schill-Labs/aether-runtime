//! Audio analysis and capture: FFT spectrum bands, centroid/flatness, onset and tempo detection,
//! BS.1770 loudness for a buffer, a master-output recorder that works with the mixer on the audio
//! thread (a lock-free tap ring), and the middleware-style event/parameter interface that cue and
//! parameter calls go through.

use super::clip::AudioError;
use super::dsp::{Fft, LoudnessMeter, LoudnessSnapshot};
use super::mixer::{Command, Quantize};
use super::GameAudioRuntime;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;

/// One analysed frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpectrumFrame {
    /// Band energy in dB (fractional-octave bands, lowest first).
    pub bands_db: Vec<f32>,
    pub centroid_hz: f32,
    /// 0 (pure tone) .. 1 (white noise).
    pub flatness: f32,
    pub rms_db: f32,
    /// Positive spectral flux versus the previous frame (onset strength).
    pub flux: f32,
}

/// Streaming spectrum analyser: feed mono samples, read frames.
pub struct SpectrumAnalyzer {
    fft: Fft,
    window: Vec<f32>,
    sample_rate: f32,
    edges: Vec<f32>,
    buf: Vec<f32>,
    prev_mag: Vec<f32>,
    scratch: Vec<f32>,
}

impl SpectrumAnalyzer {
    /// `fft_size` power of two (1024..8192 typical); `bands_per_octave` 1, 3 or 6.
    pub fn new(fft_size: usize, sample_rate: f32, bands_per_octave: u32) -> Self {
        let n = fft_size.next_power_of_two().max(256);
        let window = (0..n).map(|i| 0.5 - 0.5 * (TAU * i as f32 / n as f32).cos()).collect();
        let bpo = bands_per_octave.max(1) as f32;
        let mut edges = Vec::new();
        let mut f = 31.5f32;
        while f < sample_rate * 0.5 {
            edges.push(f);
            f *= 2.0f32.powf(1.0 / bpo);
        }
        edges.push(sample_rate * 0.5);
        Self {
            fft: Fft::new(n),
            window,
            sample_rate,
            edges,
            buf: Vec::with_capacity(n),
            prev_mag: vec![0.0; n / 2],
            scratch: vec![0.0; n * 2],
        }
    }

    pub fn fft_size(&self) -> usize {
        self.fft.len()
    }

    pub fn band_edges(&self) -> &[f32] {
        &self.edges
    }

    /// Analyse exactly one window of samples (`fft_size` of them).
    pub fn analyze_window(&mut self, x: &[f32]) -> SpectrumFrame {
        let n = self.fft.len();
        for i in 0..n {
            self.scratch[2 * i] = x.get(i).copied().unwrap_or(0.0) * self.window[i];
            self.scratch[2 * i + 1] = 0.0;
        }
        self.fft.forward(&mut self.scratch);
        let half = n / 2;
        let norm = 2.0 / n as f32;
        let mag: Vec<f32> =
            (0..half).map(|k| (self.scratch[2 * k].powi(2) + self.scratch[2 * k + 1].powi(2)).sqrt() * norm).collect();
        let hz = |k: usize| k as f32 * self.sample_rate / n as f32;
        let mut bands_db = vec![-120.0f32; self.edges.len().saturating_sub(1)];
        let mut energy = vec![0.0f32; bands_db.len()];
        for (k, &m) in mag.iter().enumerate().skip(1) {
            let f = hz(k);
            if let Some(b) = self.edges.windows(2).position(|w| f >= w[0] && f < w[1]) {
                energy[b] += m * m;
            }
        }
        for (b, e) in energy.iter().enumerate() {
            if *e > 0.0 {
                bands_db[b] = 10.0 * e.log10();
            }
        }
        let total: f32 = mag.iter().map(|m| m * m).sum();
        let centroid = if total > 1e-12 { mag.iter().enumerate().map(|(k, m)| hz(k) * m * m).sum::<f32>() / total } else { 0.0 };
        let geo = (mag.iter().skip(1).map(|m| (m * m).max(1e-20).ln()).sum::<f32>() / (half - 1) as f32).exp();
        let arith = mag.iter().skip(1).map(|m| m * m).sum::<f32>() / (half - 1) as f32;
        let flatness = if arith > 1e-20 { (geo / arith).clamp(0.0, 1.0) } else { 0.0 };
        let flux: f32 = mag.iter().zip(&self.prev_mag).map(|(m, p)| (m - p).max(0.0)).sum();
        self.prev_mag = mag;
        let rms = (x.iter().take(n).map(|s| s * s).sum::<f32>() / n as f32).sqrt();
        SpectrumFrame { bands_db, centroid_hz: centroid, flatness, rms_db: 20.0 * rms.max(1e-9).log10(), flux }
    }

    /// Push samples; returns a frame for every full hop (half a window).
    pub fn push(&mut self, samples: &[f32]) -> Vec<SpectrumFrame> {
        let n = self.fft.len();
        let mut out = Vec::new();
        for &s in samples {
            self.buf.push(s);
            if self.buf.len() == n {
                let w = std::mem::take(&mut self.buf);
                out.push(self.analyze_window(&w));
                self.buf = w[n / 2..].to_vec();
                self.buf.reserve(n / 2);
            }
        }
        out
    }
}

/// Offline analysis of a whole mono buffer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnalysisReport {
    pub duration_s: f32,
    pub loudness: LoudnessSnapshot,
    pub mean_centroid_hz: f32,
    /// Onset times in seconds.
    pub onsets_s: Vec<f32>,
    /// Estimated tempo from the onset envelope's autocorrelation (0 if none could be found).
    pub tempo_bpm: f32,
    pub mean_bands_db: Vec<f32>,
}

pub fn analyze_buffer(mono: &[f32], sample_rate: u32) -> AnalysisReport {
    let sr = sample_rate as f32;
    let mut an = SpectrumAnalyzer::new(1024, sr, 3);
    let hop = an.fft_size() / 2;
    let frames = an.push(mono);
    let mut meter = LoudnessMeter::new(sr);
    for c in mono.chunks(4096) {
        meter.process(c, c);
    }
    let flux: Vec<f32> = frames.iter().map(|f| f.flux).collect();
    let mean = flux.iter().sum::<f32>() / flux.len().max(1) as f32;
    let var = flux.iter().map(|f| (f - mean).powi(2)).sum::<f32>() / flux.len().max(1) as f32;
    let thr = mean + 1.2 * var.sqrt();
    let frame_s = hop as f32 / sr;
    let mut onsets = Vec::new();
    for i in 1..flux.len().saturating_sub(1) {
        if flux[i] > thr && flux[i] >= flux[i - 1] && flux[i] > flux[i + 1] {
            let t = i as f32 * frame_s;
            if onsets.last().is_none_or(|&l| t - l > 0.08) {
                onsets.push(t);
            }
        }
    }
    // tempo: autocorrelation of the flux envelope over lags corresponding to 60..200 BPM
    let mut tempo = 0.0;
    if flux.len() > 8 {
        let centred: Vec<f32> = flux.iter().map(|f| f - mean).collect();
        let (lo, hi) = ((60.0 / 200.0 / frame_s) as usize, (60.0 / 60.0 / frame_s) as usize);
        let mut best = (0usize, 0.0f32);
        for lag in lo.max(1)..hi.min(centred.len() / 2) {
            let ac: f32 = centred.iter().zip(&centred[lag..]).map(|(a, b)| a * b).sum::<f32>() / (centred.len() - lag) as f32;
            if ac > best.1 {
                best = (lag, ac);
            }
        }
        if best.0 > 0 {
            tempo = 60.0 / (best.0 as f32 * frame_s);
        }
    }
    let nb = frames.first().map_or(0, |f| f.bands_db.len());
    let mean_bands = (0..nb)
        .map(|b| {
            let e: f32 = frames.iter().map(|f| 10.0f32.powf(f.bands_db[b] / 10.0)).sum::<f32>() / frames.len().max(1) as f32;
            if e > 0.0 {
                10.0 * e.log10()
            } else {
                -120.0
            }
        })
        .collect();
    AnalysisReport {
        duration_s: mono.len() as f32 / sr,
        loudness: meter.snapshot,
        mean_centroid_hz: frames.iter().map(|f| f.centroid_hz).sum::<f32>() / frames.len().max(1) as f32,
        onsets_s: onsets,
        tempo_bpm: tempo,
        mean_bands_db: mean_bands,
    }
}

// ---------------------------------------------------------------------------------------------
// Output capture
// ---------------------------------------------------------------------------------------------

/// Little-endian 16-bit PCM WAV bytes for interleaved samples.
pub fn encode_wav_i16(samples: &[f32], channels: u16, sample_rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + samples.len() * 2);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&sample_rate.to_le_bytes());
    b.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    b
}

impl GameAudioRuntime {
    /// Record the master output (what the speakers get). Works with the mixer local or on the
    /// device: the audio thread only writes into a lock-free ring.
    pub fn start_capture(&mut self, max_seconds: f32) {
        let samples = (self.mixer_rate as f32 * 2.0 * max_seconds.clamp(0.1, 600.0)) as usize;
        let (writer, reader) = super::spsc::float_ring(samples);
        self.capture_reader = Some(reader);
        self.capture_buf.clear();
        self.send(Command::SetTap(Some(Box::new(writer))));
    }

    /// Move captured samples from the ring into the recording buffer (call every tick).
    pub fn pump_capture(&mut self) {
        if let Some(r) = self.capture_reader.as_mut() {
            let mut tmp = [0.0f32; 4096];
            loop {
                let n = r.read(&mut tmp);
                if n == 0 {
                    break;
                }
                self.capture_buf.extend_from_slice(&tmp[..n]);
            }
        }
    }

    /// Stop recording; returns the interleaved stereo samples and the sample rate.
    pub fn stop_capture(&mut self) -> (Vec<f32>, u32) {
        self.send(Command::SetTap(None));
        self.pump_capture();
        self.capture_reader = None;
        (std::mem::take(&mut self.capture_buf), self.mixer_rate)
    }

    /// Stop recording and return a WAV file.
    pub fn stop_capture_wav(&mut self) -> Vec<u8> {
        let (s, sr) = self.stop_capture();
        encode_wav_i16(&s, 2, sr)
    }
}

// ---------------------------------------------------------------------------------------------
// Middleware-style interface
// ---------------------------------------------------------------------------------------------

/// The calls a game makes against an audio middleware: post named events, set real-time
/// parameters, switch states, place the listener. [`GameAudioRuntime`] implements it natively
/// (events are sound cues, parameters drive bindings, state groups are music states); a port that
/// wraps an external middleware SDK would implement the same trait.
pub trait AudioMiddleware {
    fn backend_name(&self) -> &str;
    /// Start a named event (a cue) at an optional world position. Returns the started voice ids.
    fn post_event(&mut self, event: &str, position: Option<[f32; 3]>) -> Result<Vec<u32>, AudioError>;
    fn stop_event(&mut self, voice: u32, fade_s: f32);
    /// Real-time parameter control.
    fn set_rtpc(&mut self, name: &str, value: f32) -> Result<(), AudioError>;
    /// Switch a state group, e.g. `("music", "combat")`, quantised to the next bar.
    fn set_state(&mut self, group: &str, state: &str) -> Result<(), AudioError>;
    fn set_listener(&mut self, position: [f32; 3], forward: [f32; 3], up: [f32; 3]);
    fn tick(&mut self, dt: f32);
}

impl AudioMiddleware for GameAudioRuntime {
    fn backend_name(&self) -> &str {
        "aether-native"
    }

    fn post_event(&mut self, event: &str, position: Option<[f32; 3]>) -> Result<Vec<u32>, AudioError> {
        self.play_cue(event, position)
    }

    fn stop_event(&mut self, voice: u32, fade_s: f32) {
        self.voices.retain(|v| v.id != voice);
        self.stop_voice_fade(voice, fade_s);
    }

    fn set_rtpc(&mut self, name: &str, value: f32) -> Result<(), AudioError> {
        self.set_param(name, value)
    }

    fn set_state(&mut self, group: &str, state: &str) -> Result<(), AudioError> {
        if group != "music" {
            return Err(AudioError::InvalidGraph(format!("unknown state group '{group}' (only 'music' exists)")));
        }
        let idx = self
            .project
            .music_states
            .iter()
            .find(|m| m.name == state)
            .map(|m| m.index)
            .ok_or_else(|| AudioError::InvalidGraph(format!("music state '{state}' is not defined")))?;
        self.music_transition(idx, Quantize::NextBar, 1.0);
        Ok(())
    }

    fn set_listener(&mut self, position: [f32; 3], forward: [f32; 3], up: [f32; 3]) {
        let f = glam::Vec3::from_array(forward).normalize_or_zero();
        let u = glam::Vec3::from_array(up).normalize_or_zero();
        self.listener.position = position;
        self.listener.forward = f.to_array();
        self.listener.right = f.cross(u).normalize_or_zero().to_array();
    }

    fn tick(&mut self, dt: f32) {
        GameAudioRuntime::tick(self, dt);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(f: f32, sr: f32, n: usize, a: f32) -> Vec<f32> {
        (0..n).map(|i| (TAU * f * i as f32 / sr).sin() * a).collect()
    }

    #[test]
    fn spectrum_peaks_in_the_band_of_the_tone_and_centroid_matches() {
        let sr = 48_000.0;
        let mut an = SpectrumAnalyzer::new(4096, sr, 3);
        let frame = an.analyze_window(&sine(1000.0, sr, 4096, 0.5));
        let loudest = frame.bands_db.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        let (lo, hi) = (an.band_edges()[loudest], an.band_edges()[loudest + 1]);
        assert!(lo <= 1000.0 && 1000.0 < hi, "1 kHz landed in band {lo}..{hi}");
        assert!((frame.centroid_hz - 1000.0).abs() < 60.0, "centroid {}", frame.centroid_hz);
        assert!(frame.flatness < 0.05, "a pure tone is not flat: {}", frame.flatness);
        let mut s = 0x1234_5678u32;
        let noise: Vec<f32> = (0..4096)
            .map(|_| {
                s ^= s << 13;
                s ^= s >> 17;
                s ^= s << 5;
                (s >> 8) as f32 / (1u32 << 23) as f32 - 1.0
            })
            .collect();
        assert!(an.analyze_window(&noise).flatness > 0.3);
    }

    #[test]
    fn onsets_and_tempo_are_found_in_a_click_track() {
        let sr = 48_000u32;
        let bpm = 120.0;
        let mut x = vec![0.0f32; sr as usize * 8];
        let step = (60.0 / bpm * sr as f32) as usize;
        let mut pos = 4800;
        while pos + 600 < x.len() {
            for i in 0..600 {
                x[pos + i] = (TAU * 1500.0 * i as f32 / sr as f32).sin() * (1.0 - i as f32 / 600.0);
            }
            pos += step;
        }
        let r = analyze_buffer(&x, sr);
        assert!(r.onsets_s.len() >= 12, "found {} onsets in 16 clicks", r.onsets_s.len());
        assert!((r.tempo_bpm - bpm).abs() < 8.0, "tempo {}", r.tempo_bpm);
        assert!((r.duration_s - 8.0).abs() < 1e-3);
    }

    #[test]
    fn wav_encoding_round_trips_through_the_clip_importer() {
        let samples = sine(440.0, 44_100.0, 4410, 0.4);
        let wav = encode_wav_i16(&samples, 1, 44_100);
        let clip = super::super::clip::ClipData::from_encoded_bytes("rec", &wav, Some("wav")).unwrap();
        assert_eq!((clip.sample_rate, clip.channels, clip.frames()), (44_100, 1, 4410));
        assert!((clip.data[100] - samples[100]).abs() < 1e-3);
    }

    #[test]
    fn master_capture_records_what_the_mixer_renders() {
        let mut rt = GameAudioRuntime::new(48_000);
        rt.register_clip(super::super::clip::ClipData::from_mono("tone", sine(440.0, 48_000.0, 48_000, 0.5), 48_000));
        rt.start_capture(2.0);
        rt.play(super::super::PlayRequest { clip: "tone".into(), bus: "sfx".into(), ..Default::default() }).unwrap();
        let direct = rt.mix_stereo(4800);
        let (rec, sr) = rt.stop_capture();
        assert_eq!(sr, 48_000);
        assert_eq!(rec.len(), direct.len(), "captured every rendered sample");
        let max_diff = rec.iter().zip(&direct).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_diff < 1e-6, "capture is bit-identical to the output ({max_diff})");
    }

    #[test]
    fn middleware_interface_posts_cues_sets_rtpcs_and_rejects_unknown_names() {
        use crate::game_audio::cue::{CueNode, SoundCue};
        let mut rt = GameAudioRuntime::new(48_000);
        rt.register_clip(super::super::clip::ClipData::from_mono("blip", sine(880.0, 48_000.0, 4800, 0.4), 48_000));
        let mw: &mut dyn AudioMiddleware = &mut rt;
        assert_eq!(mw.backend_name(), "aether-native");
        assert!(mw.post_event("missing", None).is_err());
        mw.set_rtpc("speed", 3.0).unwrap();
        assert!(mw.set_state("weather", "rain").is_err());
        let ids = {
            rt.define_cue(SoundCue::new("blip_cue", CueNode::Clip { clip: "blip".into() }));
            let mw: &mut dyn AudioMiddleware = &mut rt;
            mw.post_event("blip_cue", Some([1.0, 0.0, -2.0])).unwrap()
        };
        assert_eq!(ids.len(), 1);
        assert_eq!(rt.param("speed"), Some(3.0));
    }
}
