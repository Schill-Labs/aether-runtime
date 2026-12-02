//! Pure-Rust 3D spatial audio engine with equal-power stereo panning, clamped inverse-distance
//! attenuation, Doppler pitch shift, soft-clip tanh limiter, procedural SFX synthesis, and
//! 16-bit stereo RIFF/WAV encoding & decoding.

use glam::Vec3;
use std::f32::consts::{FRAC_PI_2, TAU};

const SPEED_OF_SOUND: f32 = 343.0;

#[derive(Clone, Copy, Debug)]
pub struct AudioListener {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub right: [f32; 3],
    pub velocity: [f32; 3],
}

impl Default for AudioListener {
    fn default() -> Self {
        Self {
            position: [0.0, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            right: [1.0, 0.0, 0.0],
            velocity: [0.0; 3],
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioSource {
    pub id: u32,
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub volume: f32,
    pub pitch: f32,
    pub min_dist: f32,
    pub max_dist: f32,
    pub looping: bool,
    pub playing: bool,
    pub cursor: f64,
}

impl AudioSource {
    pub fn new(id: u32, position: [f32; 3], samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            id,
            position,
            velocity: [0.0; 3],
            samples,
            sample_rate: sample_rate.max(8000),
            volume: 1.0,
            pitch: 1.0,
            min_dist: 1.0,
            max_dist: 64.0,
            looping: false,
            playing: true,
            cursor: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SfxPreset {
    Impact,
    FireCrackle,
    Chime,
    Whoosh,
    Footstep,
}

/// Deterministic procedural mono SFX synthesizer (zero external dependencies).
pub fn synth_sfx(preset: SfxPreset, sample_rate: u32) -> Vec<f32> {
    let sr = sample_rate.max(8000) as f32;
    let duration_s = match preset {
        SfxPreset::Impact => 0.25,
        SfxPreset::FireCrackle => 0.5,
        SfxPreset::Chime => 0.6,
        SfxPreset::Whoosh => 0.4,
        SfxPreset::Footstep => 0.15,
    };
    let len = (sr * duration_s) as usize;
    let mut out = Vec::with_capacity(len);
    let mut rng = 0x1234_5678u32;
    let mut next_noise = || -> f32 {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        ((rng >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0
    };
    let mut lp = 0.0f32;
    for i in 0..len {
        let t = i as f32 / sr;
        let norm = i as f32 / len.max(1) as f32;
        let sample = match preset {
            SfxPreset::Impact => {
                let env = (-t * 18.0).exp();
                let freq = 140.0 * (-t * 8.0).exp() + 45.0;
                (TAU * freq * t).sin() * env * 0.75 + next_noise() * (-t * 35.0).exp() * 0.35
            }
            SfxPreset::FireCrackle => {
                let n = next_noise();
                lp = lp * 0.85 + n * 0.15;
                let pop = if n.abs() > 0.96 { n * 0.9 } else { 0.0 };
                (lp * 0.35 + pop) * (1.0 - norm * 0.3)
            }
            SfxPreset::Chime => {
                let env = (-t * 4.5).exp();
                ((TAU * 880.0 * t).sin() * 0.5
                    + (TAU * 1318.5 * t).sin() * 0.3
                    + (TAU * 1760.0 * t).sin() * 0.2)
                    * env
            }
            SfxPreset::Whoosh => {
                let env = (norm * std::f32::consts::PI).sin();
                let n = next_noise();
                lp = lp * 0.72 + n * 0.28;
                lp * env * 0.8
            }
            SfxPreset::Footstep => {
                let env = (-t * 28.0).exp();
                let n = next_noise();
                lp = lp * 0.65 + n * 0.35;
                (lp * 0.6 + (TAU * 95.0 * t).sin() * 0.4) * env
            }
        };
        out.push(sample.clamp(-1.0, 1.0));
    }
    out
}

#[derive(Clone, Debug)]
pub struct AudioEngine {
    pub sample_rate: u32,
    pub master_volume: f32,
    pub doppler_factor: f32,
    pub listener: AudioListener,
    sources: Vec<AudioSource>,
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new(48_000)
    }
}

impl AudioEngine {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000),
            master_volume: 1.0,
            doppler_factor: 1.0,
            listener: AudioListener::default(),
            sources: Vec::new(),
        }
    }

    pub fn add_source(&mut self, source: AudioSource) -> u32 {
        let id = source.id;
        self.sources.push(source);
        id
    }

    pub fn sources(&self) -> &[AudioSource] {
        &self.sources
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    /// Mix `frame_count` interleaved stereo frames `[L0, R0, L1, R1, ...]` with 3D spatialization.
    pub fn mix_stereo(&mut self, frame_count: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frame_count * 2];
        let l_pos = Vec3::from_array(self.listener.position);
        let l_right = Vec3::from_array(self.listener.right)
            .try_normalize()
            .unwrap_or(Vec3::X);
        let l_vel = Vec3::from_array(self.listener.velocity);

        for src in &mut self.sources {
            if !src.playing || src.samples.is_empty() {
                continue;
            }
            let s_pos = Vec3::from_array(src.position);
            let s_vel = Vec3::from_array(src.velocity);
            let to_src = s_pos - l_pos;
            let dist = to_src.length();
            let dir = if dist > 1.0e-5 {
                to_src / dist
            } else {
                Vec3::ZERO
            };

            let min_d = src.min_dist.max(0.05);
            let max_d = src.max_dist.max(min_d + 0.05);
            let clamped = dist.clamp(min_d, max_d);
            let atten = (min_d / clamped) * (1.0 - ((clamped - min_d) / (max_d - min_d)).powi(2)).max(0.0);

            // Equal-power stereo panning from listener right vector.
            let pan = dir.dot(l_right).clamp(-1.0, 1.0);
            let angle = (pan + 1.0) * 0.5 * FRAC_PI_2;
            let gain_l = angle.cos() * atten * src.volume;
            let gain_r = angle.sin() * atten * src.volume;

            // Doppler shift along listener-to-source axis.
            let v_rel = (s_vel - l_vel).dot(dir);
            let doppler = if self.doppler_factor > 0.0 && dist > 1.0e-4 {
                (SPEED_OF_SOUND / (SPEED_OF_SOUND + v_rel * self.doppler_factor).max(30.0))
                    .clamp(0.25, 4.0)
            } else {
                1.0
            };
            let step = (src.sample_rate as f64 / self.sample_rate as f64)
                * f64::from(src.pitch.clamp(0.1, 8.0) * doppler);
            let sample_len = src.samples.len();

            for frame in 0..frame_count {
                let idx = src.cursor.floor() as usize;
                if idx >= sample_len {
                    if src.looping {
                        src.cursor %= sample_len as f64;
                    } else {
                        src.playing = false;
                        break;
                    }
                }
                let i0 = (src.cursor.floor() as usize).min(sample_len - 1);
                let i1 = if i0 + 1 < sample_len {
                    i0 + 1
                } else if src.looping {
                    0
                } else {
                    i0
                };
                let frac = (src.cursor - src.cursor.floor()) as f32;
                let s = src.samples[i0] * (1.0 - frac) + src.samples[i1] * frac;
                out[frame * 2] += s * gain_l;
                out[frame * 2 + 1] += s * gain_r;
                src.cursor += step;
            }
        }

        // Master volume + soft-clip tanh limiter.
        let master = self.master_volume.max(0.0);
        for sample in &mut out {
            *sample = (*sample * master).tanh();
        }
        out
    }
}

/// Encode interleaved stereo float samples `[-1, 1]` to a standard 16-bit PCM RIFF/WAV byte buffer.
pub fn encode_wav(interleaved_stereo: &[f32], sample_rate: u32) -> Vec<u8> {
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let data_bytes = (interleaved_stereo.len() * 2) as u32;
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);

    let mut out = Vec::with_capacity((44 + data_bytes) as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in interleaved_stereo {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    out
}

/// Decode a 16-bit PCM RIFF/WAV buffer into `(sample_rate, channels, interleaved_f32)`.
pub fn decode_wav(bytes: &[u8]) -> Result<(u32, u16, Vec<f32>), &'static str> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid RIFF/WAVE header");
    }
    let audio_fmt = u16::from_le_bytes([bytes[20], bytes[21]]);
    let channels = u16::from_le_bytes([bytes[22], bytes[23]]);
    let sample_rate = u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]);
    let bits = u16::from_le_bytes([bytes[34], bytes[35]]);
    if audio_fmt != 1 || bits != 16 || channels == 0 {
        return Err("only 16-bit PCM WAV is supported");
    }
    let data_len = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]) as usize;
    let data = bytes.get(44..44 + data_len).ok_or("truncated WAV data")?;
    let mut samples = Vec::with_capacity(data.len() / 2);
    for chunk in data.chunks_exact(2) {
        let q = i16::from_le_bytes([chunk[0], chunk[1]]);
        samples.push(f32::from(q) / 32767.0);
    }
    Ok((sample_rate, channels, samples))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spatial_panning_and_distance_attenuation() {
        let tone = vec![0.8f32; 512];
        let mut right_eng = AudioEngine::new(48_000);
        right_eng.add_source(AudioSource::new(1, [4.0, 0.0, 0.0], tone.clone(), 48_000));
        let mix_r = right_eng.mix_stereo(128);
        let energy_l: f32 = mix_r.iter().step_by(2).map(|v| v * v).sum();
        let energy_r: f32 = mix_r.iter().skip(1).step_by(2).map(|v| v * v).sum();
        assert!(energy_r > energy_l * 10.0, "right source should pan right");

        let mut far_eng = AudioEngine::new(48_000);
        far_eng.add_source(AudioSource::new(2, [20.0, 0.0, 0.0], tone, 48_000));
        let mix_far = far_eng.mix_stereo(128);
        let energy_far: f32 = mix_far.iter().map(|v| v * v).sum();
        assert!(energy_far < energy_r * 0.25, "far source should attenuate");
    }

    #[test]
    fn doppler_shift_advances_cursor_faster_when_approaching() {
        let tone = synth_sfx(SfxPreset::Chime, 48_000);
        let mut approach = AudioEngine::new(48_000);
        let mut src = AudioSource::new(1, [10.0, 0.0, 0.0], tone.clone(), 48_000);
        src.velocity = [-40.0, 0.0, 0.0]; // approaching listener at origin
        approach.add_source(src);
        approach.mix_stereo(256);

        let mut recede = AudioEngine::new(48_000);
        let mut src2 = AudioSource::new(2, [10.0, 0.0, 0.0], tone, 48_000);
        src2.velocity = [40.0, 0.0, 0.0]; // receding
        recede.add_source(src2);
        recede.mix_stereo(256);

        assert!(approach.sources()[0].cursor > recede.sources()[0].cursor * 1.15);
    }

    #[test]
    fn wav_round_trip_and_procedural_sfx_are_finite() {
        let mut eng = AudioEngine::new(44_100);
        for (i, preset) in [
            SfxPreset::Impact,
            SfxPreset::FireCrackle,
            SfxPreset::Chime,
            SfxPreset::Whoosh,
            SfxPreset::Footstep,
        ]
        .into_iter()
        .enumerate()
        {
            let sfx = synth_sfx(preset, 44_100);
            assert!(!sfx.is_empty());
            eng.add_source(AudioSource::new(i as u32, [i as f32 - 2.0, 0.0, -2.0], sfx, 44_100));
        }
        let stereo = eng.mix_stereo(1024);
        assert!(stereo.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let wav = encode_wav(&stereo, 44_100);
        let (sr, ch, decoded) = decode_wav(&wav).expect("decode wav");
        assert_eq!((sr, ch, decoded.len()), (44_100, 2, stereo.len()));
        for (a, b) in stereo.iter().zip(&decoded) {
            assert!((a - b).abs() < 1.0e-3);
        }
    }
}
