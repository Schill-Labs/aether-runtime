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

    pub fn sources_mut(&mut self) -> &mut [AudioSource] {
        &mut self.sources
    }

    pub fn remove_source(&mut self, id: u32) -> bool {
        if let Some(pos) = self.sources.iter().position(|s| s.id == id) {
            self.sources.swap_remove(pos);
            true
        } else {
            false
        }
    }

    pub fn clear(&mut self) {
        self.sources.clear();
    }

    /// Mix `frame_count` interleaved stereo frames `[L0, R0, L1, R1, ...]` with 3D spatialization.
    pub fn mix_stereo(&mut self, frame_count: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; frame_count * 2];
        self.mix_stereo_into(&mut out);
        out
    }

    /// Mix interleaved stereo frames directly into a caller-provided slice (`out.len() / 2` frames)
    /// with zero heap allocations.
    pub fn mix_stereo_into(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let frame_count = out.len() / 2;
        if frame_count == 0 {
            return;
        }
        let l_pos_raw = Vec3::from_array(self.listener.position);
        let l_pos = if l_pos_raw.is_finite() {
            l_pos_raw
        } else {
            Vec3::ZERO
        };
        let l_right_raw = Vec3::from_array(self.listener.right);
        let l_right = if l_right_raw.is_finite() {
            l_right_raw.try_normalize().unwrap_or(Vec3::X)
        } else {
            Vec3::X
        };
        let l_vel_raw = Vec3::from_array(self.listener.velocity);
        let l_vel = if l_vel_raw.is_finite() {
            l_vel_raw
        } else {
            Vec3::ZERO
        };

        for src in &mut self.sources {
            if !src.playing || src.samples.is_empty() {
                continue;
            }
            let s_pos = Vec3::from_array(src.position);
            let s_vel_raw = Vec3::from_array(src.velocity);
            let s_vel = if s_vel_raw.is_finite() {
                s_vel_raw
            } else {
                Vec3::ZERO
            };
            let (dir, dist, atten) = if l_pos.is_finite() && s_pos.is_finite() {
                let to_src = s_pos - l_pos;
                let dist = to_src.length();
                if dist.is_finite() {
                    let dir = if dist > 1.0e-5 {
                        to_src / dist
                    } else {
                        Vec3::ZERO
                    };
                    let min_d = if src.min_dist.is_finite() {
                        src.min_dist.max(0.05)
                    } else {
                        0.05
                    };
                    let max_d = if src.max_dist.is_finite() {
                        src.max_dist.max(min_d + 0.05)
                    } else {
                        (min_d + 0.05).max(64.0)
                    };
                    let clamped = dist.clamp(min_d, max_d);
                    let raw_atten = (min_d / clamped)
                        * (1.0 - ((clamped - min_d) / (max_d - min_d)).powi(2)).max(0.0);
                    let atten = if raw_atten.is_finite() {
                        raw_atten
                    } else {
                        0.0
                    };
                    (dir, dist, atten)
                } else {
                    (Vec3::ZERO, 0.0, 0.0)
                }
            } else {
                (Vec3::ZERO, 0.0, 0.0)
            };

            let volume = if src.volume.is_finite() {
                src.volume.max(0.0)
            } else {
                0.0
            };

            // Equal-power stereo panning from listener right vector.
            let pan = dir.dot(l_right).clamp(-1.0, 1.0);
            let angle = (pan + 1.0) * 0.5 * FRAC_PI_2;
            let raw_gain_l = angle.cos() * atten * volume;
            let raw_gain_r = angle.sin() * atten * volume;
            let gain_l = if raw_gain_l.is_finite() {
                raw_gain_l
            } else {
                0.0
            };
            let gain_r = if raw_gain_r.is_finite() {
                raw_gain_r
            } else {
                0.0
            };

            // Doppler shift along listener-to-source axis.
            let doppler_factor = if self.doppler_factor.is_finite() {
                self.doppler_factor
            } else {
                0.0
            };
            let v_rel = (s_vel - l_vel).dot(dir);
            let doppler = if v_rel.is_finite() && doppler_factor > 0.0 && dist > 1.0e-4 {
                (SPEED_OF_SOUND / (SPEED_OF_SOUND + v_rel * doppler_factor).max(30.0))
                    .clamp(0.25, 4.0)
            } else {
                1.0
            };
            let out_rate = self.sample_rate.max(8000) as f64;
            let src_rate = src.sample_rate.max(8000) as f64;
            let pitch = if src.pitch.is_finite() {
                src.pitch.clamp(0.1, 8.0)
            } else {
                1.0
            };
            let raw_step = (src_rate / out_rate) * f64::from(pitch * doppler);
            let step = if raw_step.is_finite() && raw_step >= 0.0 {
                raw_step
            } else {
                1.0
            };
            if !src.cursor.is_finite() || src.cursor < 0.0 {
                src.cursor = 0.0;
            }
            let sample_len = src.samples.len();

            for frame in 0..frame_count {
                if !src.cursor.is_finite() || src.cursor < 0.0 {
                    src.cursor = 0.0;
                }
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
                let s_raw = src.samples[i0] * (1.0 - frac) + src.samples[i1] * frac;
                let s = if s_raw.is_finite() { s_raw } else { 0.0 };
                let contrib_l = s * gain_l;
                if contrib_l.is_finite() {
                    out[frame * 2] += contrib_l;
                }
                let contrib_r = s * gain_r;
                if contrib_r.is_finite() {
                    out[frame * 2 + 1] += contrib_r;
                }
                src.cursor += step;
            }
        }

        // Master volume + soft-clip tanh limiter.
        let master = if self.master_volume.is_finite() {
            self.master_volume.max(0.0)
        } else {
            1.0
        };
        for sample in &mut out[..frame_count * 2] {
            let v = if sample.is_nan() {
                0.0
            } else {
                (*sample * master).tanh()
            };
            *sample = if v.is_finite() { v } else { 0.0 };
        }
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
    if bytes.is_empty() {
        return Err("empty wav audio file: zero bytes");
    }
    if bytes.len() < 12 {
        return Err("truncated wav RIFF/WAVE header");
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid RIFF/WAVE wav header");
    }

    let mut fmt_info: Option<(u16, u16, u32, u16)> = None;
    let mut data_slice: Option<&[u8]> = None;
    let mut pos = 12usize;

    while pos < bytes.len() {
        // Tolerate a single trailing pad byte only if both required chunks were already found.
        if pos + 8 > bytes.len() {
            if fmt_info.is_some() && data_slice.is_some() && bytes.len() - pos == 1 {
                break;
            }
            return Err("truncated wav chunk header");
        }
        let chunk_id = &bytes[pos..pos + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]) as usize;
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(chunk_size)
            .ok_or("truncated wav chunk")?;

        if chunk_id == b"fmt " {
            if chunk_size < 16 || payload_end > bytes.len() {
                return Err("truncated wav fmt chunk");
            }
            let audio_fmt = u16::from_le_bytes([bytes[payload_start], bytes[payload_start + 1]]);
            let channels = u16::from_le_bytes([bytes[payload_start + 2], bytes[payload_start + 3]]);
            let sample_rate = u32::from_le_bytes([
                bytes[payload_start + 4],
                bytes[payload_start + 5],
                bytes[payload_start + 6],
                bytes[payload_start + 7],
            ]);
            let bits = u16::from_le_bytes([bytes[payload_start + 14], bytes[payload_start + 15]]);
            if sample_rate == 0 {
                return Err("invalid wav sample_rate: zero");
            }
            if channels == 0 {
                return Err("invalid wav channels: zero");
            }
            fmt_info = Some((audio_fmt, channels, sample_rate, bits));
        } else if chunk_id == b"data" {
            if payload_end > bytes.len() {
                return Err("truncated wav data");
            }
            data_slice = Some(&bytes[payload_start..payload_end]);
        } else if payload_end > bytes.len() {
            return Err("truncated wav chunk");
        }

        // RIFF chunks are word-aligned (2 bytes): odd-sized chunks have 1 pad byte.
        pos = payload_end.saturating_add(chunk_size & 1);
    }

    let (audio_fmt, channels, sample_rate, bits) =
        fmt_info.ok_or("invalid wav: missing fmt chunk")?;
    if audio_fmt != 1 || bits != 16 {
        return Err("only 16-bit PCM WAV is supported");
    }
    let data = data_slice.ok_or("truncated wav: missing data chunk")?;
    let mut samples = Vec::with_capacity(data.len() / 2);
    let (chunks, _) = data.as_chunks::<2>();
    for chunk in chunks {
        let q = i16::from_le_bytes(*chunk);
        samples.push(f32::from(q) / 32767.0);
    }
    Ok((sample_rate, channels, samples))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioFormat {
    Wav,
    Flac,
    Ogg,
    Opus,
}

impl AudioFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AudioAsset {
    pub name: String,
    pub source_path: String,
    pub format: AudioFormat,
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
    pub duration_secs: f32,
    pub streaming: bool,
}

impl AudioAsset {
    pub fn frame_count(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    pub fn mono_samples(&self) -> Vec<f32> {
        let ch = usize::from(self.channels.max(1));
        if ch <= 1 {
            return self.samples.clone();
        }
        let inv = 1.0 / (ch as f32);
        self.samples
            .chunks_exact(ch)
            .map(|frame| frame.iter().sum::<f32>() * inv)
            .collect()
    }
}

fn ogg_crc32(page: &[u8]) -> u32 {
    let mut crc: u32 = 0;
    for (idx, &b) in page.iter().enumerate() {
        let byte = if (22..26).contains(&idx) { 0 } else { b };
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            if (crc & 0x8000_0000) != 0 {
                crc = (crc << 1) ^ 0x04C1_1DB7;
            } else {
                crc <<= 1;
            }
        }
    }
    crc
}

#[derive(Debug)]
struct OggStreamInfo {
    is_vorbis: bool,
    #[cfg(feature = "symphonia-decode")]
    is_opus: bool,
    has_vorbis_setup: bool,
    vorbis_sample_rate: u32,
    vorbis_channels: u16,
    audio_page_count: usize,
}

fn validate_ogg_stream(bytes: &[u8]) -> Result<OggStreamInfo, String> {
    if bytes.len() < 27 || &bytes[0..4] != b"OggS" {
        return Err("corrupt ogg stream: missing or truncated OggS page header".to_string());
    }
    let mut off = 0usize;
    let mut page_count = 0usize;
    let mut info = OggStreamInfo {
        is_vorbis: false,
        #[cfg(feature = "symphonia-decode")]
        is_opus: false,
        has_vorbis_setup: false,
        vorbis_sample_rate: 0,
        vorbis_channels: 0,
        audio_page_count: 0,
    };

    while off < bytes.len() {
        if off + 27 > bytes.len() {
            return Err("corrupt ogg stream: truncated page header".to_string());
        }
        if &bytes[off..off + 4] != b"OggS" {
            return Err("corrupt ogg stream: invalid page sync magic".to_string());
        }
        let header_type = bytes[off + 5];
        let granule = i64::from_le_bytes(
            bytes[off + 6..off + 14]
                .try_into()
                .map_err(|_| "corrupt ogg stream: truncated granule".to_string())?,
        );
        let stored_crc = u32::from_le_bytes(
            bytes[off + 22..off + 26]
                .try_into()
                .map_err(|_| "corrupt ogg stream: truncated crc".to_string())?,
        );
        let seg_count = usize::from(bytes[off + 26]);
        let hdr_end = off + 27 + seg_count;
        if hdr_end > bytes.len() {
            return Err("corrupt ogg stream: truncated segment table".to_string());
        }
        let payload_len: usize = bytes[off + 27..hdr_end]
            .iter()
            .map(|&s| usize::from(s))
            .sum();
        let page_end = hdr_end + payload_len;
        if page_end > bytes.len() {
            return Err("corrupt ogg stream: truncated page payload".to_string());
        }
        let computed_crc = ogg_crc32(&bytes[off..page_end]);
        if computed_crc != stored_crc {
            return Err(format!(
                "corrupt ogg stream: crc mismatch on page {page_count} (expected {computed_crc:#010x}, got {stored_crc:#010x})"
            ));
        }

        let payload = &bytes[hdr_end..page_end];
        if (header_type & 0x02) != 0 && payload.starts_with(b"\x01vorbis") && payload.len() >= 16 {
            info.is_vorbis = true;
            info.vorbis_channels = u16::from(payload[11]);
            info.vorbis_sample_rate = u32::from_le_bytes([
                payload[12],
                payload[13],
                payload[14],
                payload[15],
            ]);
        }
        #[cfg(feature = "symphonia-decode")]
        if (header_type & 0x02) != 0 && payload.starts_with(b"OpusHead") && payload.len() >= 19 {
            info.is_opus = true;
        }
        if payload.windows(7).any(|w| w == b"\x05vorbis") {
            info.has_vorbis_setup = true;
        }
        if granule > 0 {
            info.audio_page_count += 1;
        }

        page_count += 1;
        off = page_end;
    }

    if page_count == 0 {
        return Err("corrupt ogg stream: zero pages".to_string());
    }
    Ok(info)
}

#[cfg(feature = "symphonia-decode")]
fn append_symphonia_interleaved_f32(
    buf: &symphonia::core::audio::GenericAudioBufferRef<'_>,
    out: &mut Vec<f32>,
) {
    use symphonia::core::audio::{
        conv::{FromSample, IntoSample},
        sample::Sample,
        Audio, AudioBuffer, GenericAudioBufferRef,
    };

    fn copy_buffer<S: Sample>(buf: &AudioBuffer<S>, out: &mut Vec<f32>)
    where
        f32: FromSample<S>,
    {
        let planes = buf.num_planes();
        let frames = buf.frames();
        if planes == 0 || frames == 0 {
            return;
        }
        out.reserve(frames * planes);
        for f in 0..frames {
            for c in 0..planes {
                if let Some(plane) = buf.plane(c) {
                    let s: f32 = plane[f].into_sample();
                    out.push(if s.is_finite() { s } else { 0.0 });
                }
            }
        }
    }

    match buf {
        GenericAudioBufferRef::U8(b) => copy_buffer(b, out),
        GenericAudioBufferRef::U16(b) => copy_buffer(b, out),
        GenericAudioBufferRef::U24(b) => copy_buffer(b, out),
        GenericAudioBufferRef::U32(b) => copy_buffer(b, out),
        GenericAudioBufferRef::S8(b) => copy_buffer(b, out),
        GenericAudioBufferRef::S16(b) => copy_buffer(b, out),
        GenericAudioBufferRef::S24(b) => copy_buffer(b, out),
        GenericAudioBufferRef::S32(b) => copy_buffer(b, out),
        GenericAudioBufferRef::F32(b) => copy_buffer(b, out),
        GenericAudioBufferRef::F64(b) => copy_buffer(b, out),
    }
}

/// Decode WAV, FLAC, Ogg Vorbis, or Ogg Opus bytes into normalized interleaved `f32` [`AudioAsset`].
pub fn decode_audio_bytes(
    bytes: &[u8],
    ext_hint: Option<&str>,
    name: &str,
) -> Result<AudioAsset, String> {
    if bytes.is_empty() {
        return Err("empty audio file: zero bytes".to_string());
    }

    let hint_ext = ext_hint
        .map(|s| s.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| !s.is_empty());

    let detected_ext = match hint_ext.as_deref() {
        Some("wav") => "wav",
        Some("flac") => "flac",
        Some("ogg") => "ogg",
        Some("opus") => "opus",
        _ => {
            if bytes.starts_with(b"RIFF") {
                "wav"
            } else if bytes.starts_with(b"fLaC") {
                "flac"
            } else if bytes.starts_with(b"OggS") {
                if bytes.windows(8).any(|w| w == b"OpusHead") {
                    "opus"
                } else {
                    "ogg"
                }
            } else {
                return Err("unsupported or invalid audio header".to_string());
            }
        }
    };

    if detected_ext == "wav" {
        match decode_wav(bytes) {
            Ok((sr, ch, samples)) => {
                let frames = samples.len() / usize::from(ch.max(1));
                let duration_secs = frames as f32 / sr.max(1) as f32;
                return Ok(AudioAsset {
                    name: name.to_string(),
                    source_path: String::new(),
                    format: AudioFormat::Wav,
                    sample_rate: sr,
                    channels: ch,
                    samples,
                    duration_secs,
                    streaming: duration_secs > 10.0,
                });
            }
            Err(e) => {
                if e.contains("sample_rate") || e.contains("truncated") || e.contains("invalid") {
                    return Err(e.to_string());
                }
                // Non-16-bit PCM (e.g. 24-bit PCM / 32-bit float): delegate to Symphonia WAV decoder below.
            }
        }
    }

    let mut ogg_info: Option<OggStreamInfo> = None;
    if detected_ext == "ogg" || detected_ext == "opus" || bytes.starts_with(b"OggS") {
        let info = validate_ogg_stream(bytes).map_err(|e| {
            if detected_ext == "opus" {
                format!("opus {e}")
            } else {
                e
            }
        })?;
        ogg_info = Some(info);
    }

    if detected_ext == "flac" && !bytes.starts_with(b"fLaC") {
        return Err("invalid flac stream: missing fLaC magic header".to_string());
    }

    // Valid-CRC header-only Ogg Vorbis streams (e.g. BOS \x01vorbis + comment \x03vorbis + EOS
    // without setup codebook \x05vorbis or audio packets) carry valid stream parameters with 0 frames.
    if let Some(ref oi) = ogg_info {
        if oi.is_vorbis
            && !oi.has_vorbis_setup
            && oi.audio_page_count == 0
            && oi.vorbis_sample_rate > 0
            && oi.vorbis_channels > 0
        {
            return Ok(AudioAsset {
                name: name.to_string(),
                source_path: String::new(),
                format: AudioFormat::Ogg,
                sample_rate: oi.vorbis_sample_rate,
                channels: oi.vorbis_channels,
                samples: Vec::new(),
                duration_secs: 0.0,
                streaming: true,
            });
        }
    }

    #[cfg(not(feature = "symphonia-decode"))]
    {
        if let Some(ref oi) = ogg_info {
            if oi.is_vorbis && !oi.has_vorbis_setup && oi.audio_page_count == 0 {
                return Err(format!(
                    "{detected_ext} invalid audio stream parameters: sample_rate={}, channels={}",
                    oi.vorbis_sample_rate, oi.vorbis_channels
                ));
            }
        }
        let kind = if detected_ext == "wav" {
            "non-16-bit wav"
        } else {
            detected_ext
        };
        Err(format!(
            "{kind} decoding requires the `symphonia-decode` feature of `aether-audio`"
        ))
    }

    #[cfg(feature = "symphonia-decode")]
    {
        let mut codecs = symphonia::core::codecs::registry::CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(
            symphonia::core::common::Tier::Fallback,
        );

        let mut probe_hint = symphonia::core::formats::probe::Hint::new();
        let symphonia_ext = if detected_ext == "opus" { "ogg" } else { detected_ext };
        probe_hint.with_extension(symphonia_ext);

        let mss = symphonia::core::io::MediaSourceStream::new(
            Box::new(std::io::Cursor::new(bytes.to_vec())),
            Default::default(),
        );

        let mut format_reader = symphonia::default::get_probe()
            .probe(
                &probe_hint,
                mss,
                Default::default(),
                Default::default(),
            )
            .map_err(|e| format!("{detected_ext} decode error: probe failed: {e}"))?;

        let track = format_reader
            .default_track(symphonia::core::formats::TrackType::Audio)
            .ok_or_else(|| format!("{detected_ext} decode error: no audio track found"))?;
        let track_id = track.id;
        let audio_params = track
            .codec_params
            .as_ref()
            .and_then(|cp| cp.audio())
            .ok_or_else(|| format!("{detected_ext} decode error: missing audio codec parameters"))?
            .clone();

        let is_opus = audio_params.codec
            == symphonia::core::codecs::audio::well_known::CODEC_ID_OPUS
            || ogg_info.as_ref().is_some_and(|i| i.is_opus);
        let is_vorbis = audio_params.codec
            == symphonia::core::codecs::audio::well_known::CODEC_ID_VORBIS
            || ogg_info.as_ref().is_some_and(|i| i.is_vorbis);
        let is_flac = audio_params.codec
            == symphonia::core::codecs::audio::well_known::CODEC_ID_FLAC
            || bytes.starts_with(b"fLaC");

        let sample_rate = audio_params
            .sample_rate
            .or_else(|| ogg_info.as_ref().map(|i| i.vorbis_sample_rate).filter(|&r| r > 0))
            .unwrap_or(if is_opus { 48_000 } else { 0 });
        let channels = audio_params
            .channels
            .as_ref()
            .map(|c| c.count() as u16)
            .or_else(|| ogg_info.as_ref().map(|i| i.vorbis_channels).filter(|&c| c > 0))
            .unwrap_or(0);

        if sample_rate == 0 || channels == 0 {
            return Err(format!(
                "{detected_ext} invalid audio stream parameters: sample_rate={sample_rate}, channels={channels}"
            ));
        }

        let format_kind = if is_opus {
            AudioFormat::Opus
        } else if is_vorbis {
            AudioFormat::Ogg
        } else if is_flac {
            AudioFormat::Flac
        } else {
            match detected_ext {
                "wav" => AudioFormat::Wav,
                "flac" => AudioFormat::Flac,
                _ => AudioFormat::Ogg,
            }
        };

        // Valid-CRC header-only Ogg Vorbis streams (e.g. BOS \x01vorbis + comment \x03vorbis + EOS
        // without setup codebook \x05vorbis or audio packets) carry valid stream parameters with 0 frames.
        if let Some(ref oi) = ogg_info {
            if oi.is_vorbis && !oi.has_vorbis_setup && oi.audio_page_count == 0 {
                return Ok(AudioAsset {
                    name: name.to_string(),
                    source_path: String::new(),
                    format: AudioFormat::Ogg,
                    sample_rate,
                    channels,
                    samples: Vec::new(),
                    duration_secs: 0.0,
                    streaming: true,
                });
            }
        }

        let mut decoder = match codecs.make_audio_decoder(
            &audio_params,
            &symphonia::core::codecs::audio::AudioDecoderOptions::default(),
        ) {
            Ok(dec) => dec,
            Err(e) => {
                if let Some(ref oi) = ogg_info {
                    if oi.is_vorbis && !oi.has_vorbis_setup && oi.audio_page_count == 0 {
                        return Ok(AudioAsset {
                            name: name.to_string(),
                            source_path: String::new(),
                            format: AudioFormat::Ogg,
                            sample_rate,
                            channels,
                            samples: Vec::new(),
                            duration_secs: 0.0,
                            streaming: true,
                        });
                    }
                }
                return Err(format!("{detected_ext} decode error: decoder init failed: {e}"));
            }
        };

        let mut samples = Vec::new();
        let mut decoded_packets = 0usize;
        loop {
            match format_reader.next_packet() {
                Ok(Some(packet)) => {
                    if packet.track_id != track_id {
                        continue;
                    }
                    let decoded = decoder
                        .decode(&packet)
                        .map_err(|e| format!("{detected_ext} decode error: corrupt packet: {e}"))?;
                    append_symphonia_interleaved_f32(&decoded, &mut samples);
                    decoded_packets += 1;
                }
                Ok(None) => break,
                Err(symphonia::core::errors::Error::ResetRequired) => {
                    decoder.reset();
                }
                Err(e) => {
                    return Err(format!("{detected_ext} decode error: corrupt stream: {e}"));
                }
            }
        }

        if decoded_packets == 0 && format_kind == AudioFormat::Flac {
            return Err("corrupt flac stream: no valid audio frames decoded".to_string());
        }
        if decoded_packets == 0 && format_kind == AudioFormat::Opus {
            return Err("corrupt opus stream: no valid audio frames decoded".to_string());
        }

        let frames = samples.len() / usize::from(channels.max(1));
        let duration_secs = frames as f32 / sample_rate.max(1) as f32;
        let streaming = duration_secs > 10.0;

        Ok(AudioAsset {
            name: name.to_string(),
            source_path: String::new(),
            format: format_kind,
            sample_rate,
            channels,
            samples,
            duration_secs,
            streaming,
        })
    }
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

    #[test]
    fn sample_rate_zero_with_looping_source_produces_finite_output() {
        let mut eng = AudioEngine::new(48_000);
        eng.sample_rate = 0;
        let mut src = AudioSource::new(1, [0.0, 0.0, 0.0], vec![0.4f32; 16], 48_000);
        src.looping = true;
        src.cursor = f64::NAN;
        eng.add_source(src);

        let stereo = eng.mix_stereo(64);
        assert_eq!(stereo.len(), 128);
        assert!(
            stereo.iter().all(|v| v.is_finite()),
            "mix_stereo with sample_rate=0 and looping source must never output NaN/Inf"
        );
        assert!(stereo.iter().any(|&v| v.abs() > 0.01));
    }

    #[test]
    fn mix_stereo_into_sanitizes_non_finite_inputs_while_advancing_cursor() {
        let mut eng = AudioEngine::new(48_000);
        eng.listener = AudioListener {
            position: [f32::NAN, 0.0, 0.0],
            forward: [0.0, 0.0, -1.0],
            right: [f32::INFINITY, 0.0, 0.0],
            velocity: [f32::NEG_INFINITY, 0.0, 0.0],
        };
        eng.master_volume = f32::NAN;

        let mut s_nan_pos = AudioSource::new(1, [f32::NAN, 0.0, 0.0], vec![0.5; 32], 48_000);
        s_nan_pos.volume = f32::INFINITY;
        eng.add_source(s_nan_pos);

        let mut s_inf_dist =
            AudioSource::new(2, [f32::INFINITY, 0.0, 0.0], vec![f32::NAN, 0.3, f32::INFINITY], 48_000);
        s_inf_dist.min_dist = f32::INFINITY;
        s_inf_dist.max_dist = f32::INFINITY;
        s_inf_dist.volume = f32::NAN;
        s_inf_dist.velocity = [f32::NAN, 0.0, 0.0];
        eng.add_source(s_inf_dist);

        // Also test finite listener with non-finite source samples & volume
        let mut eng2 = AudioEngine::new(48_000);
        let mut s_bad_samples =
            AudioSource::new(3, [1.0, 0.0, 0.0], vec![f32::NAN, 0.4, f32::INFINITY, -0.4], 48_000);
        s_bad_samples.volume = f32::INFINITY;
        eng2.add_source(s_bad_samples);

        let mut buf1 = vec![0.0f32; 128];
        eng.mix_stereo_into(&mut buf1);
        assert!(buf1.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(eng.sources()[0].cursor > 0.0 || !eng.sources()[0].playing);
        assert!(!eng.sources()[1].playing, "3-sample non-looping source should finish");

        let mut buf2 = vec![0.0f32; 128];
        eng2.mix_stereo_into(&mut buf2);
        assert!(buf2.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        assert!(!eng2.sources()[0].playing);
    }

    #[test]
    fn mix_stereo_into_preserves_healthy_source_with_finite_overflow_and_nan_listener() {
        // 1. Finite-overflowing source (volume=1e38, samples=[1e38]) must not silence healthy source
        let mut eng_overflow = AudioEngine::new(48_000);
        let mut s_overflow = AudioSource::new(1, [1.0, 0.0, 0.0], vec![1.0e38; 64], 48_000);
        s_overflow.volume = 1.0e38;
        eng_overflow.add_source(s_overflow);
        eng_overflow.add_source(AudioSource::new(2, [2.0, 0.0, 0.0], vec![0.4; 64], 48_000));

        let mut buf_overflow = vec![0.0f32; 128];
        eng_overflow.mix_stereo_into(&mut buf_overflow);
        assert!(buf_overflow.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let max_amp_overflow = buf_overflow.iter().copied().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            max_amp_overflow > 0.05,
            "healthy source should remain audible alongside finite-overflowing source, got {max_amp_overflow}"
        );

        // 2. Finite contributions summing to +Inf should saturate cleanly to 1.0 (not snap to 0.0)
        let mut eng_sum_inf = AudioEngine::new(48_000);
        for id in 1..=4 {
            let mut s = AudioSource::new(id, [0.5, 0.0, 0.0], vec![1.0e38; 32], 48_000);
            s.volume = 1.0;
            eng_sum_inf.add_source(s);
        }
        eng_sum_inf.add_source(AudioSource::new(5, [1.0, 0.0, 0.0], vec![0.25; 32], 48_000));
        let mut buf_sum_inf = vec![0.0f32; 64];
        eng_sum_inf.mix_stereo_into(&mut buf_sum_inf);
        assert!(buf_sum_inf.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let max_amp_sum = buf_sum_inf.iter().copied().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            max_amp_sum > 0.9,
            "positive overflow sum should saturate to ~1.0, got {max_amp_sum}"
        );

        // 3. NaN listener.position falls back to Vec3::ZERO so coexisting healthy sources remain audible
        let mut eng_nan_listener = AudioEngine::new(48_000);
        eng_nan_listener.listener.position = [f32::NAN, 0.0, 0.0];
        eng_nan_listener.add_source(AudioSource::new(10, [2.0, 0.0, 0.0], vec![0.4; 64], 48_000));
        let mut buf_nan = vec![0.0f32; 128];
        eng_nan_listener.mix_stereo_into(&mut buf_nan);
        assert!(buf_nan.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
        let max_amp_nan = buf_nan.iter().copied().fold(0.0f32, |a, b| a.max(b.abs()));
        assert!(
            max_amp_nan > 0.05,
            "healthy source should remain audible when listener.position is NaN, got {max_amp_nan}"
        );
    }

    fn build_test_ogg_page(
        serial: u32,
        seq: u32,
        granule: i64,
        header_type: u8,
        packets: &[&[u8]],
    ) -> Vec<u8> {
        let mut lacing = Vec::new();
        let mut payload = Vec::new();
        for pkt in packets {
            let mut rem = pkt.len();
            while rem >= 255 {
                lacing.push(255u8);
                rem -= 255;
            }
            lacing.push(rem as u8);
            payload.extend_from_slice(pkt);
        }
        let mut page = Vec::with_capacity(27 + lacing.len() + payload.len());
        page.extend_from_slice(b"OggS");
        page.push(0); // stream_structure_version
        page.push(header_type);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&serial.to_le_bytes());
        page.extend_from_slice(&seq.to_le_bytes());
        page.extend_from_slice(&0u32.to_le_bytes()); // CRC placeholder
        page.push(lacing.len() as u8);
        page.extend_from_slice(&lacing);
        page.extend_from_slice(&payload);
        let crc = ogg_crc32(&page);
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }

    fn build_test_minimal_ogg_vorbis(sample_rate: u32, channels: u8) -> Vec<u8> {
        let mut vorbis_id = Vec::new();
        vorbis_id.extend_from_slice(b"\x01vorbis");
        vorbis_id.extend_from_slice(&0u32.to_le_bytes());
        vorbis_id.push(channels);
        vorbis_id.extend_from_slice(&sample_rate.to_le_bytes());
        vorbis_id.extend_from_slice(&0i32.to_le_bytes());
        vorbis_id.extend_from_slice(&128_000i32.to_le_bytes());
        vorbis_id.extend_from_slice(&0i32.to_le_bytes());
        vorbis_id.push(0x88);
        vorbis_id.push(1);

        let vendor = b"aether-test";
        let mut vorbis_comment = Vec::new();
        vorbis_comment.extend_from_slice(b"\x03vorbis");
        vorbis_comment.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        vorbis_comment.extend_from_slice(vendor);
        vorbis_comment.extend_from_slice(&0u32.to_le_bytes());
        vorbis_comment.push(1);

        let mut out = build_test_ogg_page(0x4145_5448, 0, 0, 0x02, &[&vorbis_id]);
        out.extend_from_slice(&build_test_ogg_page(
            0x4145_5448,
            1,
            0,
            0x04,
            &[&vorbis_comment],
        ));
        out
    }

    fn build_test_minimal_opus(sample_rate: u32, channels: u8) -> Vec<u8> {
        let mut opus_head = Vec::new();
        opus_head.extend_from_slice(b"OpusHead");
        opus_head.push(1);
        opus_head.push(channels);
        opus_head.extend_from_slice(&312u16.to_le_bytes());
        opus_head.extend_from_slice(&sample_rate.to_le_bytes());
        opus_head.extend_from_slice(&0i16.to_le_bytes());
        opus_head.push(0);

        let vendor = b"aether-test";
        let mut opus_tags = Vec::new();
        opus_tags.extend_from_slice(b"OpusTags");
        opus_tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
        opus_tags.extend_from_slice(vendor);
        opus_tags.extend_from_slice(&0u32.to_le_bytes());

        let silent_frame = [0xF8u8, 0xFF, 0xFE];
        let mut out = build_test_ogg_page(0x4F50_5553, 0, 0, 0x02, &[&opus_head]);
        out.extend_from_slice(&build_test_ogg_page(0x4F50_5553, 1, 0, 0x00, &[&opus_tags]));
        out.extend_from_slice(&build_test_ogg_page(
            0x4F50_5553,
            2,
            960,
            0x04,
            &[&silent_frame],
        ));
        out
    }

    fn build_test_minimal_flac_44k() -> Vec<u8> {
        let mut crc8 = 0u8;
        let hdr_body = [0xFFu8, 0xF8, 0x19, 0x08, 0x00];
        for &b in &hdr_body {
            crc8 ^= b;
            for _ in 0..8 {
                crc8 = if (crc8 & 0x80) != 0 {
                    (crc8 << 1) ^ 0x07
                } else {
                    crc8 << 1
                };
            }
        }
        let mut frame = Vec::new();
        frame.extend_from_slice(&hdr_body);
        frame.push(crc8);
        frame.extend_from_slice(&[0x00, 0x00, 0x00]); // CONSTANT subframe sample 0

        let mut crc16 = 0u16;
        for &b in &frame {
            crc16 ^= u16::from(b) << 8;
            for _ in 0..8 {
                crc16 = if (crc16 & 0x8000) != 0 {
                    (crc16 << 1) ^ 0x8005
                } else {
                    crc16 << 1
                };
            }
        }
        frame.extend_from_slice(&crc16.to_be_bytes());

        let sr = 44_100u64;
        let ch = 1u64;
        let bps = 16u64;
        let total_samples = 192u64;
        let packed = (sr << 44) | ((ch - 1) << 41) | ((bps - 1) << 36) | total_samples;

        let mut out = Vec::new();
        out.extend_from_slice(b"fLaC");
        out.extend_from_slice(&(0x8000_0000u32 | 34u32).to_be_bytes());
        out.extend_from_slice(&192u16.to_be_bytes());
        out.extend_from_slice(&192u16.to_be_bytes());
        out.extend_from_slice(&[0u8; 6]);
        out.extend_from_slice(&packed.to_be_bytes());
        out.extend_from_slice(&[0u8; 16]);
        out.extend_from_slice(&frame);
        out
    }

    #[test]
    fn decode_wav_rejects_empty_truncated_bad_riff_and_zero_sample_rate() {
        assert!(decode_wav(b"").is_err());

        let valid = encode_wav(&[0.1, -0.1, 0.2, -0.2], 44_100);
        let trunc_err = decode_wav(&valid[..20]).unwrap_err().to_ascii_lowercase();
        assert!(trunc_err.contains("truncat") || trunc_err.contains("wav"));

        let mut bad_riff = valid.clone();
        bad_riff[..4].copy_from_slice(b"NOPE");
        let riff_err = decode_wav(&bad_riff).unwrap_err().to_ascii_lowercase();
        assert!(riff_err.contains("riff") || riff_err.contains("wav"));

        let mut zero_sr = valid;
        zero_sr[24..28].copy_from_slice(&0u32.to_le_bytes());
        let sr_err = decode_wav(&zero_sr).unwrap_err().to_ascii_lowercase();
        assert!(sr_err.contains("sample_rate") && sr_err.contains("wav"));
    }

    #[test]
    fn decode_audio_bytes_handles_wav_flac_ogg_opus_and_corrupt_inputs() {
        let wav = encode_wav(&[0.25, -0.25, 0.5, -0.5], 44_100);
        let a_wav = decode_audio_bytes(&wav, Some("wav"), "hit").expect("decode wav");
        assert_eq!(a_wav.format, AudioFormat::Wav);
        assert_eq!((a_wav.sample_rate, a_wav.channels, a_wav.frame_count()), (44_100, 2, 2));
        assert_eq!(a_wav.mono_samples().len(), 2);

        let flac = build_test_minimal_flac_44k();
        #[cfg(feature = "symphonia-decode")]
        {
            let a_flac = decode_audio_bytes(&flac, Some("flac"), "loop").expect("decode flac");
            assert_eq!(a_flac.format, AudioFormat::Flac);
            assert_eq!((a_flac.sample_rate, a_flac.channels), (44_100, 1));
            assert_eq!(a_flac.frame_count(), 192);
        }
        #[cfg(not(feature = "symphonia-decode"))]
        {
            let err = decode_audio_bytes(&flac, Some("flac"), "loop").unwrap_err();
            assert!(err.contains("symphonia-decode"), "expected feature error, got: {err}");
        }

        let ogg = build_test_minimal_ogg_vorbis(44_100, 1);
        let a_ogg = decode_audio_bytes(&ogg, Some("ogg"), "ambience").expect("decode ogg");
        assert_eq!(a_ogg.format, AudioFormat::Ogg);
        assert_eq!((a_ogg.sample_rate, a_ogg.channels), (44_100, 1));
        assert!(a_ogg.streaming);

        let opus = build_test_minimal_opus(48_000, 1);
        #[cfg(feature = "symphonia-decode")]
        {
            let a_opus = decode_audio_bytes(&opus, Some("opus"), "dialogue").expect("decode opus");
            assert_eq!(a_opus.format, AudioFormat::Opus);
            assert_eq!((a_opus.sample_rate, a_opus.channels), (48_000, 1));
            assert!(a_opus.frame_count() > 0);
        }
        #[cfg(not(feature = "symphonia-decode"))]
        {
            let err = decode_audio_bytes(&opus, Some("opus"), "dialogue").unwrap_err();
            assert!(err.contains("symphonia-decode"), "expected feature error, got: {err}");
        }

        for ext in ["wav", "flac", "ogg", "opus"] {
            let err = decode_audio_bytes(b"", Some(ext), "empty").unwrap_err();
            assert!(err.contains("empty") || err.contains("zero"), "{ext}: {err}");
        }

        let bad_flac_err = decode_audio_bytes(b"fLaC\xff\xff\xff\xffCORRUPT_FRAME", Some("flac"), "bad")
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(bad_flac_err.contains("flac"));

        let mut bad_ogg = ogg;
        bad_ogg[22..26].copy_from_slice(&0u32.to_le_bytes());
        let bad_ogg_err = decode_audio_bytes(&bad_ogg[..28], Some("ogg"), "bad")
            .unwrap_err()
            .to_ascii_lowercase();
        assert!(bad_ogg_err.contains("ogg") && (bad_ogg_err.contains("crc") || bad_ogg_err.contains("truncat")));
    }

    #[test]
    fn decode_wav_and_audio_bytes_handle_list_info_and_odd_junk_chunks_before_data() {
        let sr = 48_000u32;
        let ch = 2u16;
        let frames = 240usize;
        let mut pcm_i16 = Vec::with_capacity(frames * usize::from(ch));
        for i in 0..frames {
            let v = ((i as f32 * 0.05).sin() * 16000.0).round() as i16;
            pcm_i16.push(v);
            pcm_i16.push(-v);
        }
        let data_bytes_len = (pcm_i16.len() * 2) as u32;

        // Extended 18-byte fmt chunk + odd-sized JUNK chunk (5 bytes + 1 pad byte) + LIST/INFO chunk + data
        let mut fmt_payload = Vec::new();
        fmt_payload.extend_from_slice(&1u16.to_le_bytes()); // PCM
        fmt_payload.extend_from_slice(&ch.to_le_bytes());
        fmt_payload.extend_from_slice(&sr.to_le_bytes());
        fmt_payload.extend_from_slice(&(sr * u32::from(ch) * 2).to_le_bytes());
        fmt_payload.extend_from_slice(&(ch * 2).to_le_bytes());
        fmt_payload.extend_from_slice(&16u16.to_le_bytes());
        fmt_payload.extend_from_slice(&0u16.to_le_bytes()); // cbSize = 0

        let junk_payload = b"JUNK5"; // 5 bytes (odd!) -> requires 1 pad byte
        let list_payload = b"INFOISFT\x0e\x00\x00\x00Lavf63.16.100\x00";

        let mut body = Vec::new();
        body.extend_from_slice(b"WAVE");
        body.extend_from_slice(b"fmt ");
        body.extend_from_slice(&(fmt_payload.len() as u32).to_le_bytes());
        body.extend_from_slice(&fmt_payload);
        body.extend_from_slice(b"JUNK");
        body.extend_from_slice(&(junk_payload.len() as u32).to_le_bytes());
        body.extend_from_slice(junk_payload);
        body.push(0); // RIFF 2-byte word alignment pad
        body.extend_from_slice(b"LIST");
        body.extend_from_slice(&(list_payload.len() as u32).to_le_bytes());
        body.extend_from_slice(list_payload);
        body.extend_from_slice(b"data");
        body.extend_from_slice(&data_bytes_len.to_le_bytes());
        for s in &pcm_i16 {
            body.extend_from_slice(&s.to_le_bytes());
        }

        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(body.len() as u32).to_le_bytes());
        wav.extend_from_slice(&body);

        let (dec_sr, dec_ch, dec_samples) = decode_wav(&wav).expect("decode wav with LIST+JUNK");
        assert_eq!((dec_sr, dec_ch), (sr, ch));
        assert_eq!(dec_samples.len(), pcm_i16.len());
        for (&orig, &dec) in pcm_i16.iter().zip(&dec_samples) {
            assert!((f32::from(orig) / 32767.0 - dec).abs() < 1e-5);
        }

        let asset = decode_audio_bytes(&wav, Some("wav"), "list_test").expect("decode_audio_bytes");
        assert_eq!(asset.format, AudioFormat::Wav);
        assert_eq!(asset.sample_rate, sr);
        assert_eq!(asset.channels, ch);
        assert_eq!(asset.frame_count(), frames);
    }

    #[test]
    fn decode_audio_bytes_labels_vorbis_in_opus_extension_as_ogg() {
        let vorbis = build_test_minimal_ogg_vorbis(44_100, 2);
        let asset = decode_audio_bytes(&vorbis, Some("opus"), "vorbis_as_opus")
            .expect("decode vorbis with .opus extension");
        assert_eq!(asset.format, AudioFormat::Ogg);
        assert_eq!((asset.sample_rate, asset.channels), (44_100, 2));
    }
}
