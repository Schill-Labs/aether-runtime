//! Audio-driven lip sync (`anim.lip_sync`).
//!
//! QUALITY LEVEL, stated plainly: this is a native, language-independent *acoustic* estimator,
//! not a phoneme recogniser. Each 10 ms frame is classified from short-time energy, zero
//! crossing rate, the high-frequency energy share and the first two formant peaks of a
//! cepstrally smoothed spectrum. That is enough to tell silence, closures, fricatives and the five
//! cardinal vowel shapes (a, e, i, o, u) apart, which drives believable jaw and lip motion for
//! speech; it cannot tell /p/ from /b/ or recover words. Output is a set of ARKit-named morph
//! curves (`morph:jawOpen`, ...) that play through the graph's curve-to-morph path.

use crate::anim_clip::ClipCurve;
use crate::anim_graph::MORPH_PREFIX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viseme {
    Silence,
    Closure,
    Fricative,
    A,
    E,
    I,
    O,
    U,
}

/// Mouth shape per viseme as `(ARKit channel, weight)` at full level.
pub fn viseme_shape(v: Viseme) -> &'static [(&'static str, f32)] {
    match v {
        Viseme::Silence => &[],
        Viseme::Closure => &[("mouthClose", 0.8), ("mouthPressLeft", 0.3), ("mouthPressRight", 0.3)],
        Viseme::Fricative => &[("jawOpen", 0.1), ("mouthStretchLeft", 0.25), ("mouthStretchRight", 0.25), ("mouthRollLower", 0.2)],
        Viseme::A => &[("jawOpen", 0.75), ("mouthLowerDownLeft", 0.3), ("mouthLowerDownRight", 0.3)],
        Viseme::E => &[("jawOpen", 0.35), ("mouthStretchLeft", 0.4), ("mouthStretchRight", 0.4), ("mouthSmileLeft", 0.2), ("mouthSmileRight", 0.2)],
        Viseme::I => &[("jawOpen", 0.15), ("mouthSmileLeft", 0.5), ("mouthSmileRight", 0.5), ("mouthStretchLeft", 0.3), ("mouthStretchRight", 0.3)],
        Viseme::O => &[("jawOpen", 0.35), ("mouthFunnel", 0.7)],
        Viseme::U => &[("jawOpen", 0.12), ("mouthPucker", 0.8), ("mouthFunnel", 0.3)],
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LipSyncSettings {
    pub frame_hz: f32,
    pub attack_s: f32,
    pub release_s: f32,
    /// Frames more than this many dB under the loudest frame count as silence.
    pub dynamic_range_db: f32,
}

impl Default for LipSyncSettings {
    fn default() -> Self {
        Self { frame_hz: 100.0, attack_s: 0.03, release_s: 0.07, dynamic_range_db: 38.0 }
    }
}

#[derive(Clone, Debug)]
pub struct LipSyncTrack {
    pub frame_hz: f32,
    /// Per-frame classification (before smoothing).
    pub classes: Vec<Viseme>,
    /// Smoothed weights per channel, `channels[c][frame]`.
    pub channels: Vec<(&'static str, Vec<f32>)>,
}

impl LipSyncTrack {
    pub fn duration(&self) -> f32 {
        self.classes.len() as f32 / self.frame_hz
    }
    pub fn class_at(&self, t: f32) -> Viseme {
        let i = ((t * self.frame_hz) as usize).min(self.classes.len().saturating_sub(1));
        self.classes.get(i).copied().unwrap_or(Viseme::Silence)
    }
    pub fn weight_at(&self, channel: &str, t: f32) -> f32 {
        let i = ((t * self.frame_hz) as usize).min(self.classes.len().saturating_sub(1));
        self.channels.iter().find(|c| c.0 == channel).and_then(|c| c.1.get(i)).copied().unwrap_or(0.0)
    }
    /// Curves usable as clip curves (`morph:<channel>`), time 0 at the start of the audio.
    pub fn to_curves(&self) -> Vec<ClipCurve> {
        let times: Vec<f32> = (0..self.classes.len()).map(|i| i as f32 / self.frame_hz).collect();
        self.channels.iter().map(|(n, v)| ClipCurve { name: format!("{MORPH_PREFIX}{n}"), times: times.clone(), values: v.clone() }).collect()
    }
}

const ANALYSIS_RATE: f32 = 16000.0;

fn resample_to_analysis(x: &[f32], rate: u32) -> Vec<f32> {
    let r = rate as f32;
    if (r - ANALYSIS_RATE).abs() < 1.0 {
        return x.to_vec();
    }
    let ratio = r / ANALYSIS_RATE;
    let n = (x.len() as f32 / ratio) as usize;
    let half = (ratio * 0.5).max(0.5);
    (0..n)
        .map(|i| {
            // box-filtered linear sampling (cheap anti-alias when decimating)
            let c = i as f32 * ratio;
            let (a, b) = ((c - half).max(0.0) as usize, ((c + half) as usize + 1).min(x.len()));
            if b <= a {
                return 0.0;
            }
            x[a..b].iter().sum::<f32>() / (b - a) as f32
        })
        .collect()
}

const ENV_BINS: usize = 110;
const ENV_STEP_HZ: f32 = 40.0;
const LIFTER: usize = 36;

type DftTables = (Vec<f32>, Vec<f32>);

/// `[bin][sample]` cosine and sine tables of the analysis DFT (built once).
fn dft_tables(win: usize) -> &'static DftTables {
    static T: std::sync::OnceLock<(usize, DftTables)> = std::sync::OnceLock::new();
    let t = T.get_or_init(|| {
        let mut c = Vec::with_capacity(ENV_BINS * win);
        let mut s = Vec::with_capacity(ENV_BINS * win);
        for b in 0..ENV_BINS {
            let f = (b + 1) as f32 * ENV_STEP_HZ;
            for n in 0..win {
                let ang = std::f32::consts::TAU * f * n as f32 / ANALYSIS_RATE;
                c.push(ang.cos());
                s.push(ang.sin());
            }
        }
        (win, (c, s))
    });
    assert_eq!(t.0, win, "analysis window is fixed");
    &t.1
}

/// First two formant peaks (Hz) of the cepstrally smoothed spectrum. Smoothing below the pitch
/// quefrency removes the harmonic comb, so high-pitched voices do not lock onto harmonics.
fn formants(frame: &[f32]) -> Option<(f32, f32)> {
    let win = frame.len();
    let (ct, st) = dft_tables(win);
    let logmag: Vec<f32> = (0..ENV_BINS)
        .map(|b| {
            let (c, s) = (&ct[b * win..(b + 1) * win], &st[b * win..(b + 1) * win]);
            let re: f32 = frame.iter().zip(c).map(|(x, c)| x * c).sum();
            let im: f32 = frame.iter().zip(s).map(|(x, s)| x * s).sum();
            (re * re + im * im + 1.0e-9).ln() * 0.5
        })
        .collect();
    let nb = ENV_BINS as f32;
    let basis = |n: usize, b: usize| (std::f32::consts::PI * n as f32 * (b as f32 + 0.5) / nb).cos();
    let coeffs: Vec<f32> = (0..LIFTER).map(|n| logmag.iter().enumerate().map(|(b, v)| v * basis(n, b)).sum::<f32>() * if n == 0 { 1.0 / nb } else { 2.0 / nb }).collect();
    let env: Vec<f32> = (0..ENV_BINS).map(|b| coeffs.iter().enumerate().map(|(n, c)| c * basis(n, b)).sum()).collect();
    let peaks: Vec<(f32, f32)> = (1..ENV_BINS - 1).filter(|&i| env[i] > env[i - 1] && env[i] >= env[i + 1]).map(|i| ((i + 1) as f32 * ENV_STEP_HZ, env[i])).collect();
    let f1 = peaks.iter().map(|p| p.0).find(|f| (200.0..=1100.0).contains(f))?;
    // F2: the strongest peak above F1 (weak ripple between real formants is ignored)
    let f2 = peaks.iter().filter(|p| p.0 >= f1 + 250.0 && p.0 <= 3200.0).max_by(|a, b| a.1.total_cmp(&b.1)).map_or(f1 * 2.0, |p| p.0);
    Some((f1, f2))
}

fn classify_vowel(f1: f32, f2: f32) -> Viseme {
    const V: [(Viseme, f32, f32); 5] = [(Viseme::A, 800.0, 1300.0), (Viseme::E, 500.0, 1900.0), (Viseme::I, 300.0, 2300.0), (Viseme::O, 500.0, 900.0), (Viseme::U, 340.0, 800.0)];
    V.iter()
        .map(|&(v, a, b)| (v, ((f1 - a) / 140.0).powi(2) + ((f2 - b) / 380.0).powi(2)))
        .min_by(|x, y| x.1.total_cmp(&y.1))
        .map(|x| x.0)
        .unwrap_or(Viseme::A)
}

/// Analyse mono PCM (`-1..1`) into a lip sync track.
pub fn analyze(samples: &[f32], sample_rate: u32, settings: &LipSyncSettings) -> LipSyncTrack {
    let x = resample_to_analysis(samples, sample_rate.max(1));
    let hop = (ANALYSIS_RATE / settings.frame_hz) as usize;
    let win = (ANALYSIS_RATE * 0.025) as usize;
    let frames = if x.len() > win { (x.len() - win) / hop + 1 } else { 0 };
    // pre-emphasis for LPC, plain signal for energy
    let hamming: Vec<f32> = (0..win).map(|i| 0.54 - 0.46 * (std::f32::consts::TAU * i as f32 / (win - 1) as f32).cos()).collect();
    struct F {
        db: f32,
        zcr: f32,
        hf: f32,
        formants: Option<(f32, f32)>,
    }
    let feats: Vec<F> = (0..frames)
        .map(|f| {
            let s = &x[f * hop..f * hop + win];
            let energy = s.iter().map(|v| v * v).sum::<f32>() / win as f32;
            let db = 10.0 * (energy + 1.0e-10).log10();
            let zcr = s.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count() as f32 / win as f32;
            let diff_e = s.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>() / win as f32;
            let hf = (diff_e / (4.0 * energy + 1.0e-10)).clamp(0.0, 1.0);
            let pre: Vec<f32> = (0..win).map(|i| (s[i] - if i > 0 { 0.97 * s[i - 1] } else { 0.0 }) * hamming[i]).collect();
            F { db, zcr, hf, formants: formants(&pre) }
        })
        .collect();
    let peak_db = feats.iter().map(|f| f.db).fold(-200.0f32, f32::max);
    let floor_db = (peak_db - settings.dynamic_range_db).max(-70.0);

    let mut classes: Vec<Viseme> = feats
        .iter()
        .map(|f| {
            if f.db < floor_db {
                Viseme::Silence
            } else if f.zcr > 0.22 && f.hf > 0.55 {
                Viseme::Fricative
            } else if let Some((f1, f2)) = f.formants {
                classify_vowel(f1, f2)
            } else {
                Viseme::Silence
            }
        })
        .collect();
    // median-of-3 on the class sequence removes single-frame flicker
    let raw = classes.clone();
    for i in 1..raw.len().saturating_sub(1) {
        if raw[i - 1] == raw[i + 1] && raw[i] != raw[i - 1] {
            classes[i] = raw[i - 1];
        }
    }
    // a short silence between two sounding stretches is a lip closure (bilabial stop heuristic)
    let max_gap = (0.12 * settings.frame_hz) as usize;
    let mut i = 0;
    while i < classes.len() {
        if classes[i] == Viseme::Silence && i > 0 && classes[i - 1] != Viseme::Silence {
            let mut j = i;
            while j < classes.len() && classes[j] == Viseme::Silence {
                j += 1;
            }
            if j < classes.len() && j - i <= max_gap && j - i >= 2 {
                for c in &mut classes[i..j] {
                    *c = Viseme::Closure;
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }

    // targets per channel with a level taken from the frame loudness, then attack/release smoothing
    let mut names: Vec<&'static str> = Vec::new();
    for v in [Viseme::Closure, Viseme::Fricative, Viseme::A, Viseme::E, Viseme::I, Viseme::O, Viseme::U] {
        for (n, _) in viseme_shape(v) {
            if !names.contains(n) {
                names.push(n);
            }
        }
    }
    let dt = 1.0 / settings.frame_hz;
    let (ka, kr) = (1.0 - (-dt / settings.attack_s.max(1.0e-3)).exp(), 1.0 - (-dt / settings.release_s.max(1.0e-3)).exp());
    let mut channels: Vec<(&'static str, Vec<f32>)> = names.iter().map(|n| (*n, Vec::with_capacity(classes.len()))).collect();
    let mut state = vec![0.0f32; names.len()];
    for (fi, c) in classes.iter().enumerate() {
        let level = ((feats[fi].db - floor_db) / 18.0).clamp(0.0, 1.0);
        for (ci, n) in names.iter().enumerate() {
            let target = viseme_shape(*c).iter().find(|s| s.0 == *n).map_or(0.0, |s| s.1 * if *c == Viseme::Closure { 1.0 } else { level });
            let k = if target > state[ci] { ka } else { kr };
            state[ci] += (target - state[ci]) * k;
            channels[ci].1.push(state[ci]);
        }
    }
    LipSyncTrack { frame_hz: settings.frame_hz, classes, channels }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Source-filter vowel: impulse train through three formant resonators.
    pub(crate) fn vowel(f: [f32; 3], f0: f32, rate: f32, secs: f32) -> Vec<f32> {
        let n = (rate * secs) as usize;
        let period = (rate / f0) as usize;
        let mut x: Vec<f32> = (0..n).map(|i| if i % period == 0 { 1.0 } else { 0.0 }).collect();
        for (fc, bw) in f.iter().zip([80.0f32, 100.0, 160.0]) {
            let r = (-std::f32::consts::PI * bw / rate).exp();
            let th = std::f32::consts::TAU * fc / rate;
            let (a1, a2) = (2.0 * r * th.cos(), -r * r);
            let (mut y1, mut y2) = (0.0f32, 0.0f32);
            for v in &mut x {
                let y = (1.0 - r) * *v + a1 * y1 + a2 * y2;
                y2 = y1;
                y1 = y;
                *v = y;
            }
        }
        let peak = x.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1.0e-9);
        x.iter().map(|v| v / peak * 0.5).collect()
    }

    pub(crate) const VOWELS: [(Viseme, [f32; 3]); 5] = [
        (Viseme::A, [800.0, 1250.0, 2600.0]),
        (Viseme::E, [500.0, 1850.0, 2600.0]),
        (Viseme::I, [290.0, 2250.0, 3000.0]),
        (Viseme::O, [500.0, 900.0, 2500.0]),
        (Viseme::U, [330.0, 800.0, 2400.0]),
    ];

    fn mid_class(rate: u32, f0: f32, f: [f32; 3]) -> Viseme {
        let x = vowel(f, f0, rate as f32, 0.4);
        let t = analyze(&x, rate, &LipSyncSettings::default());
        t.class_at(0.2)
    }

    #[test]
    fn five_vowels_are_told_apart_across_pitches_and_sample_rates() {
        let mut hit = 0;
        let mut total = 0;
        for rate in [16000u32, 22050, 48000] {
            for f0 in [100.0f32, 140.0, 190.0] {
                for (v, f) in VOWELS {
                    total += 1;
                    if mid_class(rate, f0, f) == v {
                        hit += 1;
                    }
                }
            }
        }
        assert!(hit as f32 / total as f32 >= 0.9, "vowel accuracy {hit}/{total}");
    }

    #[test]
    fn silence_stays_closed_and_noise_is_a_fricative() {
        let t = analyze(&vec![0.0; 8000], 16000, &LipSyncSettings::default());
        assert!(t.classes.iter().all(|c| *c == Viseme::Silence));
        assert!(t.channels.iter().all(|c| c.1.iter().all(|w| *w < 1.0e-3)));
        // deterministic white noise, differentiated: strongly high-frequency
        let mut s = 12345u32;
        let noise: Vec<f32> = (0..8000)
            .map(|_| {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 8) as f32 / 8388608.0 - 1.0
            })
            .collect();
        let hp: Vec<f32> = noise.windows(2).map(|w| w[1] - w[0]).collect();
        let t = analyze(&hp, 16000, &LipSyncSettings::default());
        let frics = t.classes.iter().filter(|c| **c == Viseme::Fricative).count();
        assert!(frics as f32 > 0.8 * t.classes.len() as f32, "{frics}/{}", t.classes.len());
    }

    #[test]
    fn short_gap_between_vowels_closes_the_lips_and_curves_drive_morphs() {
        let mut x = vowel(VOWELS[0].1, 120.0, 16000.0, 0.3);
        x.extend(std::iter::repeat_n(0.0, 1600)); // 100 ms
        x.extend(vowel(VOWELS[4].1, 120.0, 16000.0, 0.3));
        let t = analyze(&x, 16000, &LipSyncSettings::default());
        assert_eq!(t.class_at(0.15), Viseme::A);
        assert!(t.classes.contains(&Viseme::Closure));
        assert!(t.weight_at("jawOpen", 0.15) > 0.4, "open vowel opens the jaw");
        assert!(t.weight_at("mouthPucker", 0.55) > 0.3, "u rounds the lips");
        let curves = t.to_curves();
        assert!(curves.iter().any(|c| c.name == "morph:jawOpen"));
        for c in &curves {
            let ch = c.name.strip_prefix("morph:").unwrap();
            assert!(crate::character_ai::FACS_CHANNELS.contains(&ch), "{ch} must be an ARKit channel");
        }
    }

    #[test]
    #[ignore]
    fn lipsync_debug_formants() {
        for rate in [16000u32, 48000] {
            for f0 in [100.0f32, 190.0] {
                for (v, f) in VOWELS {
                    let x = vowel(f, f0, rate as f32, 0.4);
                    let y = resample_to_analysis(&x, rate);
                    let s = &y[3200..3200 + 400];
                    let pre: Vec<f32> = (0..400).map(|i| (s[i] - if i > 0 { 0.97 * s[i - 1] } else { 0.0 }) * (0.54 - 0.46 * (std::f32::consts::TAU * i as f32 / 399.0).cos())).collect();
                    let fm = formants(&pre);
                    println!("{rate} f0 {f0} {v:?} want {:?} got {fm:?} -> {:?}", &f[..2], fm.map(|(a, b)| classify_vowel(a, b)));
                }
            }
        }
    }

    /// `cargo test --release -p aether-core --lib lipsync_report -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn lipsync_report() {
        let (mut hit, mut total) = (0, 0);
        for rate in [16000u32, 22050, 48000] {
            for f0 in [100.0f32, 140.0, 190.0] {
                for (v, f) in VOWELS {
                    total += 1;
                    hit += (mid_class(rate, f0, f) == v) as i32;
                }
            }
        }
        let x = vowel(VOWELS[0].1, 120.0, 16000.0, 10.0);
        let t0 = std::time::Instant::now();
        let _ = analyze(&x, 16000, &LipSyncSettings::default());
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        println!("synthetic vowel accuracy {hit}/{total}; 10 s of audio analysed in {ms:.1} ms ({:.0}x real time)", 10000.0 / ms);
    }
}
