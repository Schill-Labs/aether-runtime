//! Spatial acoustics: HRTF binaural ITD/ILD spatializer, Schroeder 4-comb + 2-allpass reverb
//! zones, occlusion world, multi-bus AudioMixer with voice-over ducking, and 4:1 IMA-ADPCM codec.

use glam::Vec3;

// ============================================================================
// 1. HrtfSpatializer (ITD Fractional Delay + ILD Head-Shadow One-Pole Low-Pass)
// ============================================================================

#[derive(Clone, Debug)]
pub struct HrtfSpatializer {
    pub sample_rate: f32,
    /// Inter-aural time delay max (~0.7 ms for human head width).
    pub max_itd_sec: f32,
}

impl Default for HrtfSpatializer {
    fn default() -> Self {
        Self::new(48_000.0)
    }
}

impl HrtfSpatializer {
    pub fn new(sample_rate: f32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000.0),
            max_itd_sec: 0.0007,
        }
    }

    /// Spatialize mono PCM to interleaved stereo `[L, R, L, R, ...]` given azimuth in `[-1, 1]`
    /// (`-1` = hard left, `0` = center, `+1` = hard right) and distance attenuation.
    pub fn spatialize_mono_to_stereo(
        &self,
        mono: &[f32],
        pan_azimuth: f32,
        distance: f32,
    ) -> Vec<f32> {
        let pan = pan_azimuth.clamp(-1.0, 1.0);
        let dist_atten = 1.0 / (1.0 + 0.12 * distance.max(0.0) * distance.max(0.0));

        // ITD fractional sample delay
        let max_delay_samples = self.max_itd_sec * self.sample_rate;
        let delay_l = if pan > 0.0 { pan * max_delay_samples } else { 0.0 };
        let delay_r = if pan < 0.0 { (-pan) * max_delay_samples } else { 0.0 };

        // ILD gain + head-shadow low-pass alpha (far ear is attenuated & muffled)
        let gain_l = (1.0 - 0.55 * pan.max(0.0)) * dist_atten;
        let gain_r = (1.0 - 0.55 * (-pan).max(0.0)) * dist_atten;
        let lp_l = (1.0 - 0.65 * pan.max(0.0)).clamp(0.15, 1.0);
        let lp_r = (1.0 - 0.65 * (-pan).max(0.0)).clamp(0.15, 1.0);

        let mut out = Vec::with_capacity(mono.len() * 2);
        let mut prev_l = 0.0f32;
        let mut prev_r = 0.0f32;

        let sample_delayed = |i: usize, delay: f32| -> f32 {
            let pos = i as f32 - delay;
            if pos < 0.0 {
                return 0.0;
            }
            let idx = pos.floor() as usize;
            let frac = pos - idx as f32;
            let s0 = mono.get(idx).copied().unwrap_or(0.0);
            let s1 = mono.get(idx + 1).copied().unwrap_or(s0);
            s0 + (s1 - s0) * frac
        };

        for i in 0..mono.len() {
            let raw_l = sample_delayed(i, delay_l) * gain_l;
            let raw_r = sample_delayed(i, delay_r) * gain_r;
            prev_l += lp_l * (raw_l - prev_l);
            prev_r += lp_r * (raw_r - prev_r);
            out.push(prev_l);
            out.push(prev_r);
        }
        out
    }
}

// ============================================================================
// 2. ReverbZone (Schroeder 4-Comb + 2-Allpass) & AcousticWorld
// ============================================================================

#[derive(Clone, Debug)]
struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl CombFilter {
    fn new(delay_samples: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            feedback,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let out = self.buf[self.idx];
        self.buf[self.idx] = input + out * self.feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        out
    }
}

#[derive(Clone, Debug)]
struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
    gain: f32,
}

impl AllpassFilter {
    fn new(delay_samples: usize, gain: f32) -> Self {
        Self {
            buf: vec![0.0; delay_samples.max(1)],
            idx: 0,
            gain,
        }
    }

    fn process(&mut self, input: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let v = input + delayed * self.gain;
        self.buf[self.idx] = v;
        self.idx = (self.idx + 1) % self.buf.len();
        delayed - v * self.gain
    }
}

#[derive(Clone, Debug)]
pub struct ReverbZone {
    pub center: Vec3,
    pub radius: f32,
    pub wet_mix: f32,
    combs: [CombFilter; 4],
    allpasses: [AllpassFilter; 2],
}

impl ReverbZone {
    pub fn new(center: Vec3, radius: f32, decay: f32, wet_mix: f32) -> Self {
        let fb = decay.clamp(0.2, 0.92);
        Self {
            center,
            radius: radius.max(0.5),
            wet_mix: wet_mix.clamp(0.0, 1.0),
            combs: [
                CombFilter::new(1116, fb),
                CombFilter::new(1188, fb * 0.98),
                CombFilter::new(1277, fb * 0.96),
                CombFilter::new(1356, fb * 0.94),
            ],
            allpasses: [AllpassFilter::new(225, 0.5), AllpassFilter::new(556, 0.5)],
        }
    }

    pub fn process_mono(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity(input.len());
        for &x in input {
            let mut sum = 0.0f32;
            for comb in &mut self.combs {
                sum += comb.process(x);
            }
            let mut wet = sum * 0.25;
            for ap in &mut self.allpasses {
                wet = ap.process(wet);
            }
            out.push(x * (1.0 - self.wet_mix) + wet * self.wet_mix);
        }
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct AcousticWorld {
    pub zones: Vec<ReverbZone>,
}

impl AcousticWorld {
    pub fn add_zone(&mut self, zone: ReverbZone) {
        self.zones.push(zone);
    }

    /// Process audio with occlusion factor (`0.0` = clear, `1.0` = fully occluded) and active reverb zone.
    pub fn process_source(
        &mut self,
        source_pos: Vec3,
        occlusion: f32,
        mono: &[f32],
    ) -> Vec<f32> {
        let occ_gain = 1.0 - occlusion.clamp(0.0, 0.92);
        let mut dry: Vec<f32> = mono.iter().map(|&s| s * occ_gain).collect();
        for zone in &mut self.zones {
            if (source_pos - zone.center).length() <= zone.radius {
                dry = zone.process_mono(&dry);
                break;
            }
        }
        dry
    }
}

// ============================================================================
// 3. AudioMixer (Master / Sfx / Voice / Music / Ui + Voice-Over Ducking)
// ============================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixerBus {
    Master = 0,
    Sfx = 1,
    Voice = 2,
    Music = 3,
    Ui = 4,
}

#[derive(Clone, Debug)]
pub struct AudioMixer {
    pub bus_gains: [f32; 5],
    pub duck_threshold: f32,
    pub duck_attenuation: f32,
    pub current_duck: f32,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioMixer {
    pub fn new() -> Self {
        Self {
            bus_gains: [1.0; 5],
            duck_threshold: 0.05,
            duck_attenuation: 0.35,
            current_duck: 1.0,
        }
    }

    pub fn set_bus_gain(&mut self, bus: MixerBus, gain: f32) {
        self.bus_gains[bus as usize] = gain.clamp(0.0, 2.0);
    }

    /// Mix per-bus mono stems into a single master buffer, automatically ducking Music & SFX
    /// when Voice RMS energy exceeds `duck_threshold`.
    pub fn mix_frame(
        &mut self,
        sfx: &[f32],
        voice: &[f32],
        music: &[f32],
        ui: &[f32],
    ) -> Vec<f32> {
        let len = sfx.len().max(voice.len()).max(music.len()).max(ui.len());
        let voice_rms = if voice.is_empty() {
            0.0
        } else {
            (voice.iter().map(|&v| v * v).sum::<f32>() / voice.len() as f32).sqrt()
        };
        let target_duck = if voice_rms > self.duck_threshold {
            self.duck_attenuation
        } else {
            1.0
        };
        self.current_duck += (target_duck - self.current_duck) * 0.5;

        let g_master = self.bus_gains[MixerBus::Master as usize];
        let g_sfx = self.bus_gains[MixerBus::Sfx as usize] * self.current_duck;
        let g_voice = self.bus_gains[MixerBus::Voice as usize];
        let g_music = self.bus_gains[MixerBus::Music as usize] * self.current_duck;
        let g_ui = self.bus_gains[MixerBus::Ui as usize];

        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let s = sfx.get(i).copied().unwrap_or(0.0) * g_sfx
                + voice.get(i).copied().unwrap_or(0.0) * g_voice
                + music.get(i).copied().unwrap_or(0.0) * g_music
                + ui.get(i).copied().unwrap_or(0.0) * g_ui;
            out.push((s * g_master).clamp(-1.0, 1.0));
        }
        out
    }
}

// ============================================================================
// 4. IMA-ADPCM 4:1 Streaming Audio Codec
// ============================================================================

const IMA_INDEX_TABLE: [i32; 16] = [-1, -1, -1, -1, 2, 4, 6, 8, -1, -1, -1, -1, 2, 4, 6, 8];
const IMA_STEP_TABLE: [i32; 89] = [
    7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66,
    73, 80, 88, 97, 107, 118, 130, 143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408,
    449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
    2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630,
    9493, 10442, 11487, 12635, 13899, 15289, 16818, 18500, 20350, 22385, 24623, 27086, 29794,
    32767,
];

/// Encode 16-bit PCM into 4-bit IMA-ADPCM (4:1 compression ratio).
pub fn encode_ima_adpcm(pcm: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(pcm.len().div_ceil(2));
    let mut predictor: i32 = 0;
    let mut step_idx: i32 = 0;
    let mut low_nibble: Option<u8> = None;

    for &sample in pcm {
        let mut diff = sample as i32 - predictor;
        let mut nibble: u8 = 0;
        if diff < 0 {
            nibble = 8;
            diff = -diff;
        }
        let step = IMA_STEP_TABLE[step_idx as usize];
        let mut vpdiff = step >> 3;
        if diff >= step {
            nibble |= 4;
            diff -= step;
            vpdiff += step;
        }
        let step2 = step >> 1;
        if diff >= step2 {
            nibble |= 2;
            diff -= step2;
            vpdiff += step2;
        }
        let step4 = step >> 2;
        if diff >= step4 {
            nibble |= 1;
            vpdiff += step4;
        }

        if (nibble & 8) != 0 {
            predictor -= vpdiff;
        } else {
            predictor += vpdiff;
        }
        predictor = predictor.clamp(-32768, 32767);
        step_idx = (step_idx + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);

        if let Some(lo) = low_nibble.take() {
            out.push(lo | (nibble << 4));
        } else {
            low_nibble = Some(nibble);
        }
    }
    if let Some(lo) = low_nibble {
        out.push(lo);
    }
    out
}

/// Decode 4-bit IMA-ADPCM back to 16-bit PCM.
pub fn decode_ima_adpcm(data: &[u8], sample_count: usize) -> Vec<i16> {
    let mut out = Vec::with_capacity(sample_count);
    let mut predictor: i32 = 0;
    let mut step_idx: i32 = 0;

    for i in 0..sample_count {
        let byte = data.get(i / 2).copied().unwrap_or(0);
        let nibble = if i % 2 == 0 { byte & 0x0F } else { (byte >> 4) & 0x0F };
        let step = IMA_STEP_TABLE[step_idx as usize];
        let mut vpdiff = step >> 3;
        if (nibble & 4) != 0 {
            vpdiff += step;
        }
        if (nibble & 2) != 0 {
            vpdiff += step >> 1;
        }
        if (nibble & 1) != 0 {
            vpdiff += step >> 2;
        }
        if (nibble & 8) != 0 {
            predictor -= vpdiff;
        } else {
            predictor += vpdiff;
        }
        predictor = predictor.clamp(-32768, 32767);
        step_idx = (step_idx + IMA_INDEX_TABLE[nibble as usize]).clamp(0, 88);
        out.push(predictor as i16);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hrtf_spatializer_applies_itd_and_ild() {
        let hrtf = HrtfSpatializer::new(48_000.0);
        let mut impulse = vec![0.0f32; 128];
        impulse[10] = 1.0;
        let stereo = hrtf.spatialize_mono_to_stereo(&impulse, 1.0, 0.5);
        assert_eq!(stereo.len(), 256);
        let energy_l: f32 = stereo.iter().step_by(2).map(|x| x * x).sum();
        let energy_r: f32 = stereo.iter().skip(1).step_by(2).map(|x| x * x).sum();
        assert!(energy_r > energy_l * 2.0, "hard-right source should be louder in right ear");
    }

    #[test]
    fn reverb_zone_and_acoustic_world_tail_and_occlusion() {
        let mut world = AcousticWorld::default();
        world.add_zone(ReverbZone::new(Vec3::ZERO, 10.0, 0.75, 0.6));
        let mut sig = vec![0.0f32; 4096];
        sig[0] = 1.0;
        let wet = world.process_source(Vec3::new(1.0, 0.0, 0.0), 0.0, &sig);
        let tail_energy: f32 = wet[1000..].iter().map(|x| x * x).sum();
        assert!(tail_energy > 0.01, "reverb tail should carry energy");

        let mut world2 = AcousticWorld::default();
        let occluded = world2.process_source(Vec3::ZERO, 0.8, &[1.0; 16]);
        assert!(occluded[0] < 0.25);
    }

    #[test]
    fn audio_mixer_ducks_music_during_voice_over() {
        let mut mixer = AudioMixer::new();
        let music = vec![0.6f32; 64];
        let silent = vec![0.0f32; 64];
        let loud_voice = vec![0.4f32; 64];

        let no_vo = mixer.mix_frame(&silent, &silent, &music, &silent);
        assert!((no_vo[0] - 0.6).abs() < 1e-3);

        for _ in 0..8 {
            let _ = mixer.mix_frame(&silent, &loud_voice, &music, &silent);
        }
        assert!(mixer.current_duck < 0.45, "music should be ducked while voice is active");
    }

    #[test]
    fn ima_adpcm_round_trip_4_to_1_compression() {
        let mut pcm = Vec::with_capacity(512);
        for i in 0..512 {
            let t = i as f32 * 0.08;
            pcm.push((t.sin() * 14_000.0) as i16);
        }
        let encoded = encode_ima_adpcm(&pcm);
        assert_eq!(encoded.len(), 256); // 512 * 2 bytes -> 256 bytes = 4:1
        let decoded = decode_ima_adpcm(&encoded, pcm.len());
        assert_eq!(decoded.len(), pcm.len());
        let avg_err: f32 = pcm
            .iter()
            .zip(decoded.iter())
            .map(|(&a, &b)| (a as f32 - b as f32).abs())
            .sum::<f32>()
            / pcm.len() as f32;
        assert!(avg_err < 450.0, "ADPCM reconstruction error too high: {avg_err}");
    }
}
