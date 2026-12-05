//! Voice chat audio path: microphone capture, voice-activity gating, a 4:1 IMA-ADPCM speech codec
//! (or raw 16-bit PCM), a packet format for the ETAS transport, a jitter buffer with loss
//! concealment, and positional playback of remote speakers through the single mixer.
//!
//! Scope: this module produces and consumes opaque packet bytes; carrying them over ETAS is the
//! network layer's job. There is no Opus *encoder* in the dependency lock (only the Opus
//! decoder), so ADPCM is the compressed codec; Steam/EOS voice is on hold.

use super::clip::{AudioError, StreamHandle};
use super::mixer::{Command, PlayParams, VoiceSource};
use super::spatial::AttenuationProfile;
use super::spsc::FloatWriter;
use super::GameAudioRuntime;
use crate::acoustics::{IMA_INDEX_TABLE, IMA_STEP_TABLE};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceCodec {
    /// Raw little-endian 16-bit mono.
    Pcm16 = 0,
    /// IMA ADPCM, 4 bits per sample (4:1 against 16-bit PCM).
    ImaAdpcm = 1,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ImaState {
    predictor: i32,
    index: i32,
}

impl ImaState {
    fn encode_sample(&mut self, sample: i16) -> u8 {
        let mut diff = i32::from(sample) - self.predictor;
        let mut nibble: u8 = 0;
        if diff < 0 {
            nibble = 8;
            diff = -diff;
        }
        let step = IMA_STEP_TABLE[self.index as usize];
        let mut vpdiff = step >> 3;
        if diff >= step {
            nibble |= 4;
            diff -= step;
            vpdiff += step;
        }
        if diff >= step >> 1 {
            nibble |= 2;
            diff -= step >> 1;
            vpdiff += step >> 1;
        }
        if diff >= step >> 2 {
            nibble |= 1;
            vpdiff += step >> 2;
        }
        self.apply(nibble, vpdiff);
        nibble
    }

    fn decode_sample(&mut self, nibble: u8) -> i16 {
        let step = IMA_STEP_TABLE[self.index as usize];
        let mut vpdiff = step >> 3;
        if nibble & 4 != 0 {
            vpdiff += step;
        }
        if nibble & 2 != 0 {
            vpdiff += step >> 1;
        }
        if nibble & 1 != 0 {
            vpdiff += step >> 2;
        }
        self.apply(nibble, vpdiff);
        self.predictor as i16
    }

    fn apply(&mut self, nibble: u8, vpdiff: i32) {
        if nibble & 8 != 0 {
            self.predictor -= vpdiff;
        } else {
            self.predictor += vpdiff;
        }
        self.predictor = self.predictor.clamp(-32768, 32767);
        self.index = (self.index + IMA_INDEX_TABLE[usize::from(nibble)]).clamp(0, 88);
    }
}

/// One network packet of speech. The header carries the codec state at the start of the packet,
/// so a lost packet never desynchronises the decoder.
#[derive(Clone, Debug, PartialEq)]
pub struct VoicePacket {
    pub speaker: u16,
    pub seq: u32,
    pub codec: VoiceCodec,
    pub sample_rate: u32,
    pub frames: u16,
    predictor: i16,
    index: u8,
    pub payload: Vec<u8>,
}

const HEADER_LEN: usize = 2 + 4 + 1 + 4 + 2 + 2 + 1;

impl VoicePacket {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(HEADER_LEN + self.payload.len());
        b.extend_from_slice(&self.speaker.to_le_bytes());
        b.extend_from_slice(&self.seq.to_le_bytes());
        b.push(self.codec as u8);
        b.extend_from_slice(&self.sample_rate.to_le_bytes());
        b.extend_from_slice(&self.frames.to_le_bytes());
        b.extend_from_slice(&self.predictor.to_le_bytes());
        b.push(self.index);
        b.extend_from_slice(&self.payload);
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Self, AudioError> {
        if b.len() < HEADER_LEN {
            return Err(AudioError::Decode("voice packet shorter than its header".into()));
        }
        let codec = match b[6] {
            0 => VoiceCodec::Pcm16,
            1 => VoiceCodec::ImaAdpcm,
            c => return Err(AudioError::Decode(format!("unknown voice codec {c}"))),
        };
        let frames = u16::from_le_bytes([b[11], b[12]]);
        let payload = b[HEADER_LEN..].to_vec();
        let need = match codec {
            VoiceCodec::Pcm16 => usize::from(frames) * 2,
            VoiceCodec::ImaAdpcm => usize::from(frames).div_ceil(2),
        };
        if payload.len() < need {
            return Err(AudioError::Decode("voice packet payload is truncated".into()));
        }
        let index = b[15];
        if usize::from(index) >= IMA_STEP_TABLE.len() {
            return Err(AudioError::Decode("voice packet step index out of range".into()));
        }
        Ok(Self {
            speaker: u16::from_le_bytes([b[0], b[1]]),
            seq: u32::from_le_bytes([b[2], b[3], b[4], b[5]]),
            codec,
            sample_rate: u32::from_le_bytes([b[7], b[8], b[9], b[10]]),
            frames,
            predictor: i16::from_le_bytes([b[13], b[14]]),
            index,
            payload,
        })
    }

    /// Decoded samples (mono, -1..1) of this packet alone.
    pub fn decode(&self) -> Vec<f32> {
        let n = usize::from(self.frames);
        match self.codec {
            VoiceCodec::Pcm16 => self
                .payload
                .as_chunks::<2>()
                .0
                .iter()
                .take(n)
                .map(|c| f32::from(i16::from_le_bytes(*c)) / 32768.0)
                .collect(),
            VoiceCodec::ImaAdpcm => {
                let mut st = ImaState { predictor: i32::from(self.predictor), index: i32::from(self.index) };
                (0..n)
                    .map(|i| {
                        let byte = self.payload[i / 2];
                        let nib = if i % 2 == 0 { byte & 0x0F } else { byte >> 4 };
                        f32::from(st.decode_sample(nib)) / 32768.0
                    })
                    .collect()
            }
        }
    }
}

/// Energy-based voice-activity detector with a hangover so word endings are not clipped.
#[derive(Clone, Copy, Debug)]
pub struct VoiceGate {
    pub threshold_db: f32,
    pub hangover_frames: u32,
    left: u32,
}

impl VoiceGate {
    pub fn new(threshold_db: f32, hangover_frames: u32) -> Self {
        Self { threshold_db, hangover_frames, left: 0 }
    }

    /// True while speech (or its hangover) is present in this frame.
    pub fn open(&mut self, frame: &[f32]) -> bool {
        let rms = (frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32).sqrt();
        let db = 20.0 * rms.max(1e-9).log10();
        if db >= self.threshold_db {
            self.left = self.hangover_frames;
            true
        } else if self.left > 0 {
            self.left -= 1;
            true
        } else {
            false
        }
    }
}

pub struct VoiceEncoder {
    pub speaker: u16,
    pub codec: VoiceCodec,
    pub sample_rate: u32,
    pub gate: Option<VoiceGate>,
    seq: u32,
    state: ImaState,
}

impl VoiceEncoder {
    pub fn new(speaker: u16, codec: VoiceCodec, sample_rate: u32) -> Self {
        Self { speaker, codec, sample_rate, gate: Some(VoiceGate::new(-48.0, 8)), seq: 0, state: ImaState::default() }
    }

    /// Encode one frame of mono samples (typically 10-40 ms). Returns `None` while the gate is
    /// closed (silence is not transmitted; the sequence number still advances so the receiver can
    /// tell silence from loss).
    pub fn encode(&mut self, mono: &[f32]) -> Option<VoicePacket> {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        if let Some(g) = self.gate.as_mut() {
            if !g.open(mono) {
                return None;
            }
        }
        let pcm: Vec<i16> = mono.iter().map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
        let (predictor, index) = (self.state.predictor as i16, self.state.index as u8);
        let payload = match self.codec {
            VoiceCodec::Pcm16 => pcm.iter().flat_map(|s| s.to_le_bytes()).collect(),
            VoiceCodec::ImaAdpcm => {
                let mut out = Vec::with_capacity(pcm.len().div_ceil(2));
                let mut lo: Option<u8> = None;
                for &s in &pcm {
                    let nib = self.state.encode_sample(s);
                    match lo.take() {
                        Some(l) => out.push(l | (nib << 4)),
                        None => lo = Some(nib),
                    }
                }
                if let Some(l) = lo {
                    out.push(l);
                }
                out
            }
        };
        Some(VoicePacket {
            speaker: self.speaker,
            seq,
            codec: self.codec,
            sample_rate: self.sample_rate,
            frames: pcm.len().min(usize::from(u16::MAX)) as u16,
            predictor,
            index,
            payload,
        })
    }
}

/// Reorders packets by sequence number and conceals losses by fading the previous frame out.
pub struct JitterBuffer {
    /// Packets to hold before playout starts (absorbs network jitter).
    pub target_depth: usize,
    queue: BTreeMap<u32, VoicePacket>,
    next_seq: Option<u32>,
    last_frame: Vec<f32>,
    started: bool,
    pub lost: u32,
    pub late: u32,
}

impl JitterBuffer {
    pub fn new(target_depth: usize) -> Self {
        Self { target_depth: target_depth.max(1), queue: BTreeMap::new(), next_seq: None, last_frame: Vec::new(), started: false, lost: 0, late: 0 }
    }

    pub fn push(&mut self, p: VoicePacket) {
        if let Some(n) = self.next_seq {
            if (p.seq.wrapping_sub(n) as i32) < 0 {
                self.late += 1;
                return;
            }
        }
        self.queue.insert(p.seq, p);
    }

    /// Next frame of audio to play, or `None` while still filling. A gap yields a concealment frame
    /// (the previous frame fading to zero).
    pub fn pop(&mut self) -> Option<Vec<f32>> {
        if !self.started {
            if self.queue.len() < self.target_depth {
                return None;
            }
            self.started = true;
            self.next_seq = self.queue.keys().next().copied();
        }
        let n = self.next_seq?;
        if let Some(p) = self.queue.remove(&n) {
            self.next_seq = Some(n.wrapping_add(1));
            let f = p.decode();
            self.last_frame.clone_from(&f);
            return Some(f);
        }
        // missing: if later packets are waiting, conceal this one; otherwise wait
        if self.queue.keys().any(|&k| (k.wrapping_sub(n) as i32) > 0) {
            self.lost += 1;
            self.next_seq = Some(n.wrapping_add(1));
            let len = self.last_frame.len().max(1);
            let out: Vec<f32> =
                self.last_frame.iter().enumerate().map(|(i, s)| s * (1.0 - (i + 1) as f32 / len as f32)).collect();
            self.last_frame = vec![0.0; len];
            return Some(if out.is_empty() { vec![0.0; 1] } else { out });
        }
        None
    }
}

struct Speaker {
    writer: FloatWriter,
    jitter: JitterBuffer,
    voice_id: u32,
    sample_rate: u32,
}

/// Remote speakers heard through the mixer as positional voices on the `voice` bus.
#[derive(Default)]
pub struct VoiceChat {
    speakers: HashMap<u16, Speaker>,
}

impl VoiceChat {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn speaker_count(&self) -> usize {
        self.speakers.len()
    }

    /// Feed one received packet; opens the speaker's voice on first use at `position`.
    pub fn receive(&mut self, rt: &mut GameAudioRuntime, bytes: &[u8], position: [f32; 3]) -> Result<(), AudioError> {
        let p = VoicePacket::from_bytes(bytes)?;
        if let std::collections::hash_map::Entry::Vacant(slot) = self.speakers.entry(p.speaker) {
            let (writer, handle) = StreamHandle::live(p.sample_rate, 1, 1.0);
            let id = rt.start_stream_voice(handle, position)?;
            slot.insert(Speaker { writer, jitter: JitterBuffer::new(2), voice_id: id, sample_rate: p.sample_rate });
        }
        if let Some(s) = self.speakers.get_mut(&p.speaker) {
            s.jitter.push(p);
        }
        Ok(())
    }

    /// Move buffered, in-order audio into each speaker's stream and update positions. Call every
    /// game tick (before or after `GameAudioRuntime::tick`).
    pub fn pump(&mut self, rt: &mut GameAudioRuntime, positions: &HashMap<u16, [f32; 3]>) {
        for (id, s) in &mut self.speakers {
            while s.writer.free() >= 1024 {
                match s.jitter.pop() {
                    Some(frame) => {
                        s.writer.write(&frame);
                    }
                    None => break,
                }
            }
            if let Some(pos) = positions.get(id) {
                rt.update_voice(s.voice_id, *pos, [0.0; 3]);
            }
        }
    }

    pub fn speaker_sample_rate(&self, speaker: u16) -> Option<u32> {
        self.speakers.get(&speaker).map(|s| s.sample_rate)
    }

    pub fn close_speaker(&mut self, rt: &mut GameAudioRuntime, speaker: u16) {
        if let Some(s) = self.speakers.remove(&speaker) {
            rt.stop_voice(s.voice_id);
        }
    }
}

impl GameAudioRuntime {
    /// Start a positional, looping-until-ended voice on the `voice` bus fed by a live stream.
    pub fn start_stream_voice(&mut self, handle: StreamHandle, position: [f32; 3]) -> Result<u32, AudioError> {
        let bus = self.bus_by_name("voice")?;
        let id = self.alloc_id();
        let mut p = PlayParams::new(id, VoiceSource::Stream(Box::new(super::mixer::StreamSource::new(handle))), bus);
        p.priority = 2;
        p.spatial = true;
        p.position = super::finite3(position);
        p.profile = AttenuationProfile::new(2.0, 40.0);
        p.looping = true;
        if !self.send(Command::Play(p)) {
            return Err(AudioError::QueueFull("command"));
        }
        Ok(id)
    }
}

// ---------------------------------------------------------------------------------------------
// Microphone capture
// ---------------------------------------------------------------------------------------------

/// Default-device microphone capture into a mono sample ring (cpal). The OS capture callback only
/// writes into the lock-free ring; `read` drains it on the game thread.
pub struct VoiceCapture {
    _stream: cpal::Stream,
    reader: super::spsc::FloatReader,
    pub sample_rate: u32,
}

impl VoiceCapture {
    pub fn open_default() -> Result<Self, String> {
        use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
        let host = cpal::default_host();
        let device = host.default_input_device().ok_or_else(|| "no default audio input device".to_string())?;
        let cfg = device.default_input_config().map_err(|e| e.to_string())?;
        let channels = usize::from(cfg.channels()).max(1);
        let sample_rate = cfg.sample_rate();
        let (mut writer, reader) = super::spsc::float_ring(sample_rate as usize);
        let err_fn = |e| eprintln!("[aether-audio] capture stream error: {e}");
        let stream = match cfg.sample_format() {
            cpal::SampleFormat::F32 => device.build_input_stream(
                cfg.config(),
                move |data: &[f32], _| {
                    let mut mono = [0.0f32; 512];
                    for chunk in data.chunks(512 * channels) {
                        let frames = chunk.len() / channels;
                        for f in 0..frames {
                            mono[f] = chunk[f * channels..(f + 1) * channels].iter().sum::<f32>() / channels as f32;
                        }
                        writer.write(&mono[..frames]);
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_input_stream(
                cfg.config(),
                move |data: &[i16], _| {
                    let mut mono = [0.0f32; 512];
                    for chunk in data.chunks(512 * channels) {
                        let frames = chunk.len() / channels;
                        for f in 0..frames {
                            mono[f] = chunk[f * channels..(f + 1) * channels].iter().map(|&s| f32::from(s) / 32768.0).sum::<f32>()
                                / channels as f32;
                        }
                        writer.write(&mono[..frames]);
                    }
                },
                err_fn,
                None,
            ),
            other => return Err(format!("unsupported capture sample format {other:?}")),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, reader, sample_rate })
    }

    /// Drain up to `out.len()` captured mono samples.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        self.reader.read(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn tone(n: usize, f: f32, sr: f32, amp: f32) -> Vec<f32> {
        (0..n).map(|i| (TAU * f * i as f32 / sr).sin() * amp).collect()
    }

    fn snr_db(a: &[f32], b: &[f32]) -> f32 {
        let sig: f32 = a.iter().map(|x| x * x).sum();
        let err: f32 = a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum();
        10.0 * (sig / err.max(1e-12)).log10()
    }

    #[test]
    fn adpcm_packets_are_four_to_one_and_decode_with_speech_grade_snr() {
        let mut enc = VoiceEncoder::new(1, VoiceCodec::ImaAdpcm, 16_000);
        enc.gate = None;
        let sig = tone(16_000, 440.0, 16_000.0, 0.5);
        let mut out = Vec::new();
        let mut bytes = 0usize;
        for frame in sig.chunks(320) {
            let p = enc.encode(frame).unwrap();
            let wire = p.to_bytes();
            bytes += p.payload.len();
            out.extend(VoicePacket::from_bytes(&wire).unwrap().decode());
        }
        assert_eq!(bytes, 16_000 / 2, "4 bits per sample");
        let snr = snr_db(&sig[1000..], &out[1000..]);
        assert!(snr > 20.0, "ADPCM SNR {snr:.1} dB");
    }

    #[test]
    fn gate_drops_silence_but_keeps_hangover_and_sequence_numbers_advance() {
        let mut enc = VoiceEncoder::new(2, VoiceCodec::Pcm16, 16_000);
        let silence = vec![0.0f32; 320];
        let speech = tone(320, 300.0, 16_000.0, 0.3);
        assert!(enc.encode(&silence).is_none());
        let p = enc.encode(&speech).unwrap();
        assert_eq!(p.seq, 1, "the dropped silent frame still consumed a sequence number");
        let mut sent_after = 0;
        for _ in 0..20 {
            if enc.encode(&silence).is_some() {
                sent_after += 1;
            }
        }
        assert_eq!(sent_after, 8, "hangover frames only");
    }

    #[test]
    fn corrupt_packets_are_errors_not_panics() {
        assert!(VoicePacket::from_bytes(&[1, 2, 3]).is_err());
        let mut enc = VoiceEncoder::new(1, VoiceCodec::ImaAdpcm, 16_000);
        enc.gate = None;
        let mut b = enc.encode(&tone(100, 200.0, 16_000.0, 0.4)).unwrap().to_bytes();
        b.truncate(b.len() - 10);
        assert!(VoicePacket::from_bytes(&b).is_err());
        let mut b2 = enc.encode(&tone(100, 200.0, 16_000.0, 0.4)).unwrap().to_bytes();
        b2[6] = 9;
        assert!(VoicePacket::from_bytes(&b2).is_err());
    }

    #[test]
    fn jitter_buffer_reorders_conceals_loss_and_discards_late_packets() {
        let mut enc = VoiceEncoder::new(1, VoiceCodec::Pcm16, 16_000);
        enc.gate = None;
        let sig = tone(320 * 6, 250.0, 16_000.0, 0.4);
        let pk: Vec<VoicePacket> = sig.chunks(320).map(|c| enc.encode(c).unwrap()).collect();
        let mut jb = JitterBuffer::new(3);
        // arrive out of order, packet 3 never arrives
        for i in [1usize, 0, 2, 4, 5] {
            jb.push(pk[i].clone());
        }
        let mut frames = Vec::new();
        while let Some(f) = jb.pop() {
            frames.push(f);
        }
        assert_eq!(frames.len(), 6, "5 real frames plus one concealed");
        assert_eq!(jb.lost, 1);
        let concealed = &frames[3];
        assert!(concealed.iter().all(|s| s.abs() <= 0.4 + 1e-3));
        assert!(concealed.last().unwrap().abs() < concealed[0].abs() + 1e-6 || concealed[0] == 0.0, "concealment fades out");
        jb.push(pk[3].clone());
        assert_eq!(jb.late, 1, "a packet that arrives after its slot was concealed is dropped");
    }

    #[test]
    fn remote_speaker_is_heard_from_their_side_through_the_mixer() {
        let mut rt = GameAudioRuntime::new(48_000);
        let mut chat = VoiceChat::new();
        let mut enc = VoiceEncoder::new(7, VoiceCodec::ImaAdpcm, 48_000);
        enc.gate = None;
        let sig = tone(48_000 / 2, 500.0, 48_000.0, 0.5);
        let mut positions = HashMap::new();
        positions.insert(7u16, [6.0, 0.0, 0.0]); // to the listener's right
        let mut right_e = 0.0f32;
        let mut left_e = 0.0f32;
        for frame in sig.chunks(960) {
            let p = enc.encode(frame).unwrap();
            chat.receive(&mut rt, &p.to_bytes(), [6.0, 0.0, 0.0]).unwrap();
            chat.pump(&mut rt, &positions);
            let pcm = rt.mix_stereo(960);
            for f in pcm.as_chunks::<2>().0 {
                left_e += f[0] * f[0];
                right_e += f[1] * f[1];
            }
        }
        assert!(right_e > 0.01, "speech reached the output ({right_e})");
        assert!(right_e > left_e * 2.0, "speaker on the right is louder in the right ear: L={left_e} R={right_e}");
        assert_eq!(chat.speaker_count(), 1);
    }
}
