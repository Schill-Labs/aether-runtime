//! Audio clips: decoded PCM for short sounds, streamed decode for long ones, and the library that
//! resolves names from the cooked pak (or the project folder) to playable data.
//!
//! Formats: WAV (16/24/32-bit PCM and float), FLAC, Ogg Vorbis and Ogg Opus, through the symphonia
//! decoders already in the workspace lock file. MP3 is not enabled in the workspace symphonia
//! build, so MP3 files are rejected with a clear error rather than silently dropped.

use super::spsc::{float_ring, FloatReader, FloatWriter};
use crate::audio::{append_symphonia_interleaved_f32, decode_audio_bytes, synth_sfx, SfxPreset};
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Errors reported by the audio runtime instead of substituting a fake sound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    UnknownClip(String),
    UnknownCue(String),
    UnknownBus(String),
    Decode(String),
    InvalidGraph(String),
    QueueFull(&'static str),
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownClip(n) => write!(f, "audio clip '{n}' is not loaded (not in the pak, project folder or built-in set)"),
            Self::UnknownCue(n) => write!(f, "sound cue '{n}' is not defined"),
            Self::UnknownBus(n) => write!(f, "audio bus '{n}' is not in the bus graph"),
            Self::Decode(m) => write!(f, "audio decode failed: {m}"),
            Self::InvalidGraph(m) => write!(f, "invalid audio graph: {m}"),
            Self::QueueFull(q) => write!(f, "audio {q} queue is full"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Where a clip came from, so reports can say whether a sound is real content or a built-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipOrigin {
    /// Decoded from a file or a cooked pak entry.
    Imported,
    /// Deterministic procedural sound shipped with the engine (named presets).
    BuiltinSynth,
    /// Generated at runtime by game code.
    Generated,
}

/// Fully decoded clip, 1 or 2 channels, interleaved `f32`.
#[derive(Clone, Debug)]
pub struct ClipData {
    pub name: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub data: Vec<f32>,
    pub origin: ClipOrigin,
    /// Optional loop region in frames `[start, end)`.
    pub loop_region: Option<(usize, usize)>,
}

impl ClipData {
    pub fn from_mono(name: impl Into<String>, samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            name: name.into(),
            sample_rate: sample_rate.max(1),
            channels: 1,
            data: samples,
            origin: ClipOrigin::Generated,
            loop_region: None,
        }
    }

    /// Build from interleaved samples with any channel count; more than two channels are folded
    /// to stereo (centre and surrounds mixed in at -3 dB).
    pub fn from_interleaved(name: impl Into<String>, channels: u16, sample_rate: u32, data: Vec<f32>) -> Self {
        let ch = usize::from(channels.max(1));
        let (channels_out, data) = match ch {
            1 | 2 => (ch as u8, data),
            _ => {
                let frames = data.len() / ch;
                let mut out = Vec::with_capacity(frames * 2);
                for f in data.chunks_exact(ch) {
                    let centre = f.get(2).copied().unwrap_or(0.0) * 0.707;
                    let side_l = f.get(4).copied().unwrap_or(0.0) * 0.707;
                    let side_r = f.get(5).copied().unwrap_or(0.0) * 0.707;
                    out.push(f[0] + centre + side_l);
                    out.push(f[1] + centre + side_r);
                }
                (2u8, out)
            }
        };
        let data = data.into_iter().map(|s| if s.is_finite() { s } else { 0.0 }).collect();
        Self {
            name: name.into(),
            sample_rate: sample_rate.max(1),
            channels: channels_out,
            data,
            origin: ClipOrigin::Imported,
            loop_region: None,
        }
    }

    /// Decode WAV / FLAC / Ogg Vorbis / Ogg Opus bytes fully into memory.
    pub fn from_encoded_bytes(name: &str, bytes: &[u8], ext_hint: Option<&str>) -> Result<Self, AudioError> {
        reject_unsupported_container(bytes, ext_hint)?;
        let a = decode_audio_bytes(bytes, ext_hint, name).map_err(AudioError::Decode)?;
        Ok(Self::from_interleaved(name, a.channels, a.sample_rate, a.samples))
    }

    pub fn frames(&self) -> usize {
        self.data.len() / usize::from(self.channels.max(1))
    }

    pub fn duration_s(&self) -> f32 {
        self.frames() as f32 / self.sample_rate.max(1) as f32
    }

    /// Sample at `frame` for channel `ch` (mono clips repeat on both channels).
    #[inline]
    pub fn sample(&self, frame: usize, ch: usize) -> f32 {
        if self.channels == 1 {
            self.data.get(frame).copied().unwrap_or(0.0)
        } else {
            self.data.get(frame * 2 + ch.min(1)).copied().unwrap_or(0.0)
        }
    }

    /// Mono downmix of the whole clip.
    pub fn to_mono(&self) -> Vec<f32> {
        if self.channels == 1 {
            self.data.clone()
        } else {
            self.data.chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect()
        }
    }
}

fn reject_unsupported_container(bytes: &[u8], ext_hint: Option<&str>) -> Result<(), AudioError> {
    let ext = ext_hint.map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase());
    let looks_mp3 = bytes.starts_with(b"ID3")
        || (bytes.len() > 2 && bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0 && !bytes.starts_with(b"RIFF"));
    if matches!(ext.as_deref(), Some("mp3")) || looks_mp3 {
        return Err(AudioError::Decode(
            "MP3 is not supported: the workspace symphonia build only enables wav/flac/ogg-vorbis/opus (convert to OGG or WAV)".into(),
        ));
    }
    Ok(())
}

/// Long clip kept compressed in memory and decoded on a worker thread while it plays.
#[derive(Clone, Debug)]
pub struct StreamedClip {
    pub name: String,
    pub bytes: Arc<[u8]>,
    pub ext: String,
    pub sample_rate: u32,
    pub channels: u8,
    pub total_frames: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum ClipAsset {
    Pcm(Arc<ClipData>),
    Streamed(Arc<StreamedClip>),
}

impl ClipAsset {
    pub fn name(&self) -> &str {
        match self {
            Self::Pcm(c) => &c.name,
            Self::Streamed(s) => &s.name,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        match self {
            Self::Pcm(c) => c.sample_rate,
            Self::Streamed(s) => s.sample_rate,
        }
    }

    pub fn is_streamed(&self) -> bool {
        matches!(self, Self::Streamed(_))
    }
}

/// Decide between preload and streaming at import time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamPolicy {
    /// Clips longer than this many seconds are streamed.
    pub stream_over_seconds: f32,
}

impl Default for StreamPolicy {
    fn default() -> Self {
        Self { stream_over_seconds: 20.0 }
    }
}

/// Normalise `"audio/Footstep_Wet.WAV"` -> `"footstep_wet"` so scene references resolve against
/// pak entry names regardless of prefix, extension or case.
pub fn normalize_clip_name(name: &str) -> String {
    let lower = name.trim().replace('\\', "/").to_ascii_lowercase();
    let trimmed = lower.strip_prefix("audio/").unwrap_or(&lower);
    let trimmed = trimmed.strip_prefix("builtin/").unwrap_or(trimmed);
    match trimmed.rsplit_once('.') {
        Some((stem, ext)) if matches!(ext, "wav" | "ogg" | "flac" | "opus" | "mp3") => stem.to_string(),
        _ => trimmed.to_string(),
    }
}

/// Name -> clip lookup shared by the cue system, scene emitters and the editor.
#[derive(Clone, Debug, Default)]
pub struct ClipLibrary {
    map: HashMap<String, ClipAsset>,
    pub policy: StreamPolicy,
}

impl ClipLibrary {
    pub fn new() -> Self {
        Self::default()
    }

    /// Library pre-loaded with the engine's deterministic built-in procedural sounds
    /// (`impact`, `fire`, `fire_crackle`, `whoosh`, `footstep`, `chime`).
    pub fn with_builtin_presets(sample_rate: u32) -> Self {
        let mut lib = Self::new();
        for (name, preset) in [
            ("impact", SfxPreset::Impact),
            ("fire", SfxPreset::FireCrackle),
            ("fire_crackle", SfxPreset::FireCrackle),
            ("whoosh", SfxPreset::Whoosh),
            ("footstep", SfxPreset::Footstep),
            ("chime", SfxPreset::Chime),
        ] {
            let mut clip = ClipData::from_mono(name, synth_sfx(preset, sample_rate), sample_rate);
            clip.origin = ClipOrigin::BuiltinSynth;
            lib.map.insert(name.to_string(), ClipAsset::Pcm(Arc::new(clip)));
        }
        lib
    }

    pub fn insert_pcm(&mut self, clip: ClipData) -> Arc<ClipData> {
        let key = normalize_clip_name(&clip.name);
        let arc = Arc::new(clip);
        self.map.insert(key, ClipAsset::Pcm(arc.clone()));
        arc
    }

    pub fn insert_asset(&mut self, name: &str, asset: ClipAsset) {
        self.map.insert(normalize_clip_name(name), asset);
    }

    /// Import encoded bytes (a pak `audio/*` entry or a file) with the preload/stream policy.
    pub fn import_encoded(&mut self, name: &str, bytes: &[u8], ext_hint: Option<&str>) -> Result<ClipAsset, AudioError> {
        reject_unsupported_container(bytes, ext_hint)?;
        let ext = ext_hint
            .map(|e| e.trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| sniff_ext(bytes).to_string());
        let asset = match probe_stream_info(bytes, &ext) {
            Some(info)
                if info.total_frames.is_some_and(|f| {
                    f as f32 / info.sample_rate.max(1) as f32 > self.policy.stream_over_seconds
                }) =>
            {
                ClipAsset::Streamed(Arc::new(StreamedClip {
                    name: name.to_string(),
                    bytes: Arc::from(bytes.to_vec().into_boxed_slice()),
                    ext,
                    sample_rate: info.sample_rate,
                    channels: info.channels.clamp(1, 2) as u8,
                    total_frames: info.total_frames,
                }))
            }
            _ => ClipAsset::Pcm(Arc::new(ClipData::from_encoded_bytes(name, bytes, Some(&ext))?)),
        };
        self.insert_asset(name, asset.clone());
        Ok(asset)
    }

    /// Load every `(entry_name, bytes)` pair, returning per-entry errors (never panics, never fakes).
    pub fn import_pak_audio<'a>(
        &mut self,
        entries: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) -> Vec<(String, AudioError)> {
        let mut errors = Vec::new();
        for (name, bytes) in entries {
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_string());
            if let Err(e) = self.import_encoded(name, bytes, ext.as_deref()) {
                errors.push((name.to_string(), e));
            }
        }
        errors
    }

    pub fn get(&self, name: &str) -> Option<&ClipAsset> {
        self.map.get(&normalize_clip_name(name))
    }

    pub fn resolve(&self, name: &str) -> Result<ClipAsset, AudioError> {
        self.get(name).cloned().ok_or_else(|| AudioError::UnknownClip(name.to_string()))
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<String> = self.map.keys().cloned().collect();
        v.sort();
        v
    }
}

fn sniff_ext(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"RIFF") {
        "wav"
    } else if bytes.starts_with(b"fLaC") {
        "flac"
    } else if bytes.starts_with(b"OggS") {
        "ogg"
    } else {
        "wav"
    }
}

// ---------------------------------------------------------------------------------------------
// Streaming decoder
// ---------------------------------------------------------------------------------------------

struct OpenStream {
    reader: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track_id: u32,
    sample_rate: u32,
    channels: u16,
    total_frames: Option<u64>,
}

fn open_stream(bytes: Arc<[u8]>, ext: &str) -> Result<OpenStream, String> {
    let mut codecs = symphonia::core::codecs::registry::CodecRegistry::new();
    symphonia::default::register_enabled_codecs(&mut codecs);
    codecs.register_audio_decoder_at_tier::<symphonia_opus::OpusDecoder>(symphonia::core::common::Tier::Fallback);
    let mut hint = symphonia::core::formats::probe::Hint::new();
    hint.with_extension(if ext == "opus" { "ogg" } else { ext });
    let mss = symphonia::core::io::MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let reader = symphonia::default::get_probe()
        .probe(&hint, mss, Default::default(), Default::default())
        .map_err(|e| format!("probe failed: {e}"))?;
    let track = reader
        .default_track(symphonia::core::formats::TrackType::Audio)
        .ok_or_else(|| "no audio track".to_string())?;
    let track_id = track.id;
    let total_frames = track.num_frames;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|cp| cp.audio())
        .ok_or_else(|| "missing audio codec parameters".to_string())?
        .clone();
    let sample_rate = params.sample_rate.unwrap_or(48_000);
    let channels = params.channels.as_ref().map(|c| c.count() as u16).unwrap_or(2);
    let decoder = codecs
        .make_audio_decoder(&params, &symphonia::core::codecs::audio::AudioDecoderOptions::default())
        .map_err(|e| format!("decoder init failed: {e}"))?;
    Ok(OpenStream { reader, decoder, track_id, sample_rate, channels, total_frames })
}

struct StreamProbe {
    sample_rate: u32,
    channels: u16,
    total_frames: Option<u64>,
}

fn probe_stream_info(bytes: &[u8], ext: &str) -> Option<StreamProbe> {
    if ext == "wav" {
        // WAV header sizes are exact and cheap to read without a full probe.
        if let Some(info) = wav_header_info(bytes) {
            return Some(info);
        }
    }
    let arc: Arc<[u8]> = Arc::from(bytes.to_vec().into_boxed_slice());
    open_stream(arc, ext)
        .ok()
        .map(|o| StreamProbe { sample_rate: o.sample_rate, channels: o.channels, total_frames: o.total_frames })
}

fn wav_header_info(bytes: &[u8]) -> Option<StreamProbe> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut off = 12;
    let (mut sr, mut ch, mut bits) = (0u32, 0u16, 0u16);
    while off + 8 <= bytes.len() {
        let id = &bytes[off..off + 4];
        let size = u32::from_le_bytes([bytes[off + 4], bytes[off + 5], bytes[off + 6], bytes[off + 7]]) as usize;
        let body = off + 8;
        if id == b"fmt " && body + 16 <= bytes.len() {
            ch = u16::from_le_bytes([bytes[body + 2], bytes[body + 3]]);
            sr = u32::from_le_bytes([bytes[body + 4], bytes[body + 5], bytes[body + 6], bytes[body + 7]]);
            bits = u16::from_le_bytes([bytes[body + 14], bytes[body + 15]]);
        } else if id == b"data" {
            if sr == 0 || ch == 0 || bits == 0 {
                return None;
            }
            let frames = size.min(bytes.len().saturating_sub(body)) / (usize::from(ch) * usize::from(bits / 8).max(1));
            return Some(StreamProbe { sample_rate: sr, channels: ch, total_frames: Some(frames as u64) });
        }
        off = body + size + (size & 1);
    }
    None
}

/// Handle to a running decode worker; owned by the voice's stream source on the audio thread.
pub struct StreamHandle {
    pub reader: FloatReader,
    pub sample_rate: u32,
    pub channels: u8,
    /// Set by the worker when a non-looping stream has delivered its last sample.
    pub ended: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl fmt::Debug for StreamHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamHandle")
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .finish()
    }
}

impl StreamHandle {
    /// A stream fed by the caller instead of a decode worker (live voice chat, capture loopback).
    /// Write interleaved samples into the returned writer; set `ended` when the source is done.
    pub fn live(sample_rate: u32, channels: u8, buffer_seconds: f32) -> (super::spsc::FloatWriter, Self) {
        let ch = usize::from(channels.clamp(1, 2));
        let ring = (sample_rate as f32 * buffer_seconds.max(0.1)) as usize * ch;
        let (writer, reader) = float_ring(ring);
        let handle = Self {
            reader,
            sample_rate,
            channels: ch as u8,
            ended: Arc::new(AtomicBool::new(false)),
            stop: Arc::new(AtomicBool::new(false)),
        };
        (writer, handle)
    }
}

impl Drop for StreamHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Start decoding `clip` on a worker thread into a ring of about `buffer_seconds` of audio.
pub fn spawn_stream(clip: &Arc<StreamedClip>, looping: bool, buffer_seconds: f32) -> Result<StreamHandle, AudioError> {
    let first = open_stream(clip.bytes.clone(), &clip.ext).map_err(AudioError::Decode)?;
    let channels = first.channels.clamp(1, 2) as u8;
    let sample_rate = first.sample_rate;
    let ring_samples = (sample_rate as f32 * buffer_seconds.max(0.25)) as usize * usize::from(channels);
    let (writer, reader) = float_ring(ring_samples);
    let ended = Arc::new(AtomicBool::new(false));
    let stop = Arc::new(AtomicBool::new(false));
    let (ended_w, stop_w) = (ended.clone(), stop.clone());
    let bytes = clip.bytes.clone();
    let ext = clip.ext.clone();
    std::thread::Builder::new()
        .name("aether-audio-stream".into())
        .spawn(move || stream_worker(first, bytes, ext, looping, writer, ended_w, stop_w))
        .map_err(|e| AudioError::Decode(format!("could not start stream worker: {e}")))?;
    Ok(StreamHandle { reader, sample_rate, channels, ended, stop })
}

fn stream_worker(
    mut open: OpenStream,
    bytes: Arc<[u8]>,
    ext: String,
    looping: bool,
    mut writer: FloatWriter,
    ended: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
) {
    let out_ch = open.channels.clamp(1, 2) as usize;
    let mut raw: Vec<f32> = Vec::new();
    let mut pending: Vec<f32> = Vec::new();
    let mut pending_pos = 0usize;
    let mut delivered_any = false;
    loop {
        if stop.load(Ordering::Acquire) || !writer.reader_alive() {
            return;
        }
        if pending_pos < pending.len() {
            let n = writer.write(&pending[pending_pos..]);
            pending_pos += n;
            if pending_pos < pending.len() {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            continue;
        }
        pending.clear();
        pending_pos = 0;
        match open.reader.next_packet() {
            Ok(Some(packet)) => {
                if packet.track_id != open.track_id {
                    continue;
                }
                if let Ok(decoded) = open.decoder.decode(&packet) {
                    raw.clear();
                    append_symphonia_interleaved_f32(&decoded, &mut raw);
                    let src_ch = usize::from(open.channels).max(1);
                    for f in raw.chunks_exact(src_ch) {
                        if out_ch == 1 {
                            pending.push(f.iter().sum::<f32>() / src_ch as f32);
                        } else {
                            pending.push(f[0]);
                            pending.push(f.get(1).copied().unwrap_or(f[0]));
                        }
                    }
                    delivered_any |= !pending.is_empty();
                }
            }
            Ok(None) | Err(_) => {
                if looping && delivered_any {
                    match open_stream(bytes.clone(), &ext) {
                        Ok(o) => {
                            open = o;
                            delivered_any = false;
                            continue;
                        }
                        Err(_) => break,
                    }
                }
                break;
            }
        }
    }
    // Drain remaining samples then flag the end.
    while pending_pos < pending.len() {
        if stop.load(Ordering::Acquire) || !writer.reader_alive() {
            return;
        }
        pending_pos += writer.write(&pending[pending_pos..]);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    ended.store(true, Ordering::Release);
}

#[cfg(test)]
pub(crate) mod test_support {
    /// Minimal 16-bit PCM WAV writer for tests.
    pub fn wav_bytes(channels: u16, sample_rate: u32, samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + data_len).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&channels.to_le_bytes());
        v.extend_from_slice(&sample_rate.to_le_bytes());
        v.extend_from_slice(&(sample_rate * u32::from(channels) * 2).to_le_bytes());
        v.extend_from_slice(&(channels * 2).to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&data_len.to_le_bytes());
        for s in samples {
            v.extend_from_slice(&s.to_le_bytes());
        }
        v
    }

    pub fn sine_i16(freq: f32, sr: u32, secs: f32, amp: f32) -> Vec<i16> {
        (0..(sr as f32 * secs) as usize)
            .map(|i| ((std::f32::consts::TAU * freq * i as f32 / sr as f32).sin() * amp * 32767.0) as i16)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn names_normalise_across_prefix_extension_and_case() {
        assert_eq!(normalize_clip_name("audio/Footstep_Wet.WAV"), "footstep_wet");
        assert_eq!(normalize_clip_name("footstep_wet.wav"), "footstep_wet");
        assert_eq!(normalize_clip_name("sfx/a.b.c"), "sfx/a.b.c");
    }

    #[test]
    fn unknown_clip_is_a_clear_error_not_a_chime() {
        let lib = ClipLibrary::with_builtin_presets(48_000);
        let err = lib.resolve("not_in_pak").unwrap_err();
        assert_eq!(err, AudioError::UnknownClip("not_in_pak".into()));
        assert!(err.to_string().contains("not_in_pak"));
        assert!(lib.get("chime").is_some());
    }

    #[test]
    fn imported_wav_decodes_with_correct_format_and_pak_names_resolve() {
        let wav = wav_bytes(2, 22_050, &sine_i16(440.0, 22_050, 0.5, 0.5).iter().flat_map(|s| [*s, *s]).collect::<Vec<_>>());
        let mut lib = ClipLibrary::new();
        let errs = lib.import_pak_audio([("audio/hit.wav", wav.as_slice())]);
        assert!(errs.is_empty(), "{errs:?}");
        let ClipAsset::Pcm(clip) = lib.resolve("hit").unwrap() else { panic!("short clip must be preloaded") };
        assert_eq!((clip.sample_rate, clip.channels), (22_050, 2));
        assert_eq!(clip.frames(), 11_025);
        assert_eq!(clip.origin, ClipOrigin::Imported);
        assert!(clip.data.iter().any(|s| s.abs() > 0.4));
    }

    #[test]
    fn mp3_and_garbage_are_rejected_with_explicit_errors() {
        let mut lib = ClipLibrary::new();
        let e = lib.import_encoded("song.mp3", b"ID3\x03\x00\x00\x00", Some("mp3")).unwrap_err();
        assert!(e.to_string().contains("MP3"), "{e}");
        assert!(lib.import_encoded("junk.wav", b"not audio at all", Some("wav")).is_err());
    }

    #[test]
    fn long_clips_stream_and_deliver_the_same_samples_as_a_full_decode() {
        let sr = 16_000;
        let samples = sine_i16(300.0, sr, 3.0, 0.6);
        let wav = wav_bytes(1, sr, &samples);
        let mut lib = ClipLibrary::new();
        lib.policy.stream_over_seconds = 1.0;
        let asset = lib.import_encoded("long.wav", &wav, Some("wav")).unwrap();
        let ClipAsset::Streamed(s) = asset else { panic!("expected streamed") };
        assert_eq!(s.total_frames, Some(48_000));
        let mut h = spawn_stream(&s, false, 4.0).unwrap();
        let mut got = Vec::new();
        let mut buf = vec![0.0f32; 4096];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !(h.ended.load(Ordering::Acquire) && h.reader.available() == 0) {
            let n = h.reader.read(&mut buf);
            got.extend_from_slice(&buf[..n]);
            assert!(std::time::Instant::now() < deadline, "stream stalled");
            if n == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert_eq!(got.len(), 48_000);
        let full = ClipData::from_encoded_bytes("long", &wav, Some("wav")).unwrap();
        for i in (0..48_000).step_by(997) {
            assert!((got[i] - full.data[i]).abs() < 1e-4, "sample {i}: stream {} full {}", got[i], full.data[i]);
        }
    }

    #[test]
    fn looping_stream_keeps_producing_past_the_end_of_the_file() {
        let sr = 8_000;
        let wav = wav_bytes(1, sr, &sine_i16(200.0, sr, 0.5, 0.5));
        let mut lib = ClipLibrary::new();
        lib.policy.stream_over_seconds = 0.1;
        let ClipAsset::Streamed(s) = lib.import_encoded("loop.wav", &wav, Some("wav")).unwrap() else { panic!() };
        let mut h = spawn_stream(&s, true, 2.0).unwrap();
        let mut total = 0usize;
        let mut buf = vec![0.0f32; 2048];
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while total < 12_000 {
            let n = h.reader.read(&mut buf);
            total += n;
            assert!(std::time::Instant::now() < deadline, "loop stalled at {total}");
            if n == 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        assert!(!h.ended.load(Ordering::Acquire));
    }
}
