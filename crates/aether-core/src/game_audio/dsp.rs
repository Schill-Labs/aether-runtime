//! Allocation-free-in-process DSP building blocks shared by bus effects, voices, the procedural
//! (MetaSound) program and the loudness meters. Every type allocates in `new` and never again.

use serde::{Deserialize, Serialize};
use std::f32::consts::{PI, TAU};

/// Frames the mixer renders per internal block (the DSP scratch buffers are this long).
pub const BLOCK: usize = 256;

#[inline]
pub fn flush_denormal(x: f32) -> f32 {
    if x.abs() < 1.0e-20 {
        0.0
    } else {
        x
    }
}

#[inline]
pub fn db_lin(db: f32) -> f32 {
    10.0f32.powf(db * 0.05)
}

#[inline]
pub fn lin_db(lin: f32) -> f32 {
    20.0 * lin.max(1.0e-9).log10()
}

// ---------------------------------------------------------------------------------------------
// FFT
// ---------------------------------------------------------------------------------------------

/// Radix-2 complex FFT over interleaved `[re, im, re, im, ...]` buffers.
#[derive(Clone, Debug)]
pub struct Fft {
    n: usize,
    twiddle: Vec<f32>,
    rev: Vec<u32>,
}

impl Fft {
    pub fn new(n: usize) -> Self {
        assert!(n.is_power_of_two() && n >= 2, "FFT size must be a power of two");
        let mut twiddle = Vec::with_capacity(n);
        for k in 0..n / 2 {
            let a = -TAU * k as f32 / n as f32;
            twiddle.push(a.cos());
            twiddle.push(a.sin());
        }
        let bits = n.trailing_zeros();
        let rev = (0..n as u32).map(|i| i.reverse_bits() >> (32 - bits)).collect();
        Self { n, twiddle, rev }
    }

    pub fn len(&self) -> usize {
        self.n
    }

    pub fn is_empty(&self) -> bool {
        self.n == 0
    }

    fn run(&self, data: &mut [f32], inverse: bool) {
        let n = self.n;
        debug_assert_eq!(data.len(), n * 2);
        for i in 0..n {
            let j = self.rev[i] as usize;
            if j > i {
                data.swap(2 * i, 2 * j);
                data.swap(2 * i + 1, 2 * j + 1);
            }
        }
        let sign = if inverse { -1.0 } else { 1.0 };
        let mut len = 2;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            let mut start = 0;
            while start < n {
                for k in 0..half {
                    let wr = self.twiddle[2 * k * step];
                    let wi = sign * self.twiddle[2 * k * step + 1];
                    let a = 2 * (start + k);
                    let b = 2 * (start + k + half);
                    let tr = data[b] * wr - data[b + 1] * wi;
                    let ti = data[b] * wi + data[b + 1] * wr;
                    data[b] = data[a] - tr;
                    data[b + 1] = data[a + 1] - ti;
                    data[a] += tr;
                    data[a + 1] += ti;
                }
                start += len;
            }
            len <<= 1;
        }
        if inverse {
            let s = 1.0 / n as f32;
            for v in data.iter_mut() {
                *v *= s;
            }
        }
    }

    pub fn forward(&self, data: &mut [f32]) {
        self.run(data, false);
    }

    pub fn inverse(&self, data: &mut [f32]) {
        self.run(data, true);
    }
}

// ---------------------------------------------------------------------------------------------
// Biquad filters / parametric EQ
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    Peaking,
    LowShelf,
    HighShelf,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BiquadCoeffs {
    pub b0: f32,
    pub b1: f32,
    pub b2: f32,
    pub a1: f32,
    pub a2: f32,
}

impl BiquadCoeffs {
    pub const IDENTITY: Self = Self { b0: 1.0, b1: 0.0, b2: 0.0, a1: 0.0, a2: 0.0 };

    /// RBJ audio-EQ-cookbook design.
    pub fn design(kind: FilterKind, freq_hz: f32, q: f32, gain_db: f32, sample_rate: f32) -> Self {
        let sr = sample_rate.max(8_000.0);
        let f = freq_hz.clamp(10.0, sr * 0.49);
        let q = q.clamp(0.05, 24.0);
        let w0 = TAU * f / sr;
        let (sw, cw) = w0.sin_cos();
        let alpha = sw / (2.0 * q);
        let a_lin = 10.0f32.powf(gain_db / 40.0);
        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::LowPass => {
                ((1.0 - cw) * 0.5, 1.0 - cw, (1.0 - cw) * 0.5, 1.0 + alpha, -2.0 * cw, 1.0 - alpha)
            }
            FilterKind::HighPass => {
                ((1.0 + cw) * 0.5, -(1.0 + cw), (1.0 + cw) * 0.5, 1.0 + alpha, -2.0 * cw, 1.0 - alpha)
            }
            FilterKind::BandPass => (alpha, 0.0, -alpha, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            FilterKind::Notch => (1.0, -2.0 * cw, 1.0, 1.0 + alpha, -2.0 * cw, 1.0 - alpha),
            FilterKind::Peaking => (
                1.0 + alpha * a_lin,
                -2.0 * cw,
                1.0 - alpha * a_lin,
                1.0 + alpha / a_lin,
                -2.0 * cw,
                1.0 - alpha / a_lin,
            ),
            FilterKind::LowShelf => {
                let sa = 2.0 * a_lin.sqrt() * alpha;
                (
                    a_lin * ((a_lin + 1.0) - (a_lin - 1.0) * cw + sa),
                    2.0 * a_lin * ((a_lin - 1.0) - (a_lin + 1.0) * cw),
                    a_lin * ((a_lin + 1.0) - (a_lin - 1.0) * cw - sa),
                    (a_lin + 1.0) + (a_lin - 1.0) * cw + sa,
                    -2.0 * ((a_lin - 1.0) + (a_lin + 1.0) * cw),
                    (a_lin + 1.0) + (a_lin - 1.0) * cw - sa,
                )
            }
            FilterKind::HighShelf => {
                let sa = 2.0 * a_lin.sqrt() * alpha;
                (
                    a_lin * ((a_lin + 1.0) + (a_lin - 1.0) * cw + sa),
                    -2.0 * a_lin * ((a_lin - 1.0) + (a_lin + 1.0) * cw),
                    a_lin * ((a_lin + 1.0) + (a_lin - 1.0) * cw - sa),
                    (a_lin + 1.0) - (a_lin - 1.0) * cw + sa,
                    2.0 * ((a_lin - 1.0) - (a_lin + 1.0) * cw),
                    (a_lin + 1.0) - (a_lin - 1.0) * cw - sa,
                )
            }
        };
        let inv = 1.0 / a0;
        Self { b0: b0 * inv, b1: b1 * inv, b2: b2 * inv, a1: a1 * inv, a2: a2 * inv }
    }

    /// Magnitude response at `freq_hz`.
    pub fn magnitude(&self, freq_hz: f32, sample_rate: f32) -> f32 {
        let w = TAU * freq_hz / sample_rate;
        let (s1, c1) = w.sin_cos();
        let (s2, c2) = (2.0 * w).sin_cos();
        let nr = self.b0 + self.b1 * c1 + self.b2 * c2;
        let ni = -(self.b1 * s1 + self.b2 * s2);
        let dr = 1.0 + self.a1 * c1 + self.a2 * c2;
        let di = -(self.a1 * s1 + self.a2 * s2);
        ((nr * nr + ni * ni) / (dr * dr + di * di).max(1e-20)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BiquadState {
    z1: f32,
    z2: f32,
}

impl BiquadState {
    #[inline]
    pub fn process(&mut self, c: &BiquadCoeffs, x: f32) -> f32 {
        let y = c.b0 * x + self.z1;
        self.z1 = flush_denormal(c.b1 * x - c.a1 * y + self.z2);
        self.z2 = flush_denormal(c.b2 * x - c.a2 * y);
        y
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

/// One band of the parametric EQ.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub kind: FilterKind,
    pub freq_hz: f32,
    pub q: f32,
    pub gain_db: f32,
    pub enabled: bool,
}

impl EqBand {
    pub const fn off(kind: FilterKind, freq_hz: f32) -> Self {
        Self { kind, freq_hz, q: 0.707, gain_db: 0.0, enabled: false }
    }
}

pub const EQ_BANDS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct EqParams {
    pub bands: [EqBand; EQ_BANDS],
}

impl Default for EqParams {
    fn default() -> Self {
        Self {
            bands: [
                EqBand::off(FilterKind::LowShelf, 120.0),
                EqBand::off(FilterKind::Peaking, 500.0),
                EqBand::off(FilterKind::Peaking, 2_500.0),
                EqBand::off(FilterKind::HighShelf, 8_000.0),
            ],
        }
    }
}

#[derive(Clone, Debug)]
pub struct StereoEq {
    coeffs: [BiquadCoeffs; EQ_BANDS],
    active: [bool; EQ_BANDS],
    state_l: [BiquadState; EQ_BANDS],
    state_r: [BiquadState; EQ_BANDS],
}

impl StereoEq {
    pub fn new(p: &EqParams, sr: f32) -> Self {
        let mut s = Self {
            coeffs: [BiquadCoeffs::IDENTITY; EQ_BANDS],
            active: [false; EQ_BANDS],
            state_l: [BiquadState::default(); EQ_BANDS],
            state_r: [BiquadState::default(); EQ_BANDS],
        };
        s.set(p, sr);
        s
    }

    pub fn set(&mut self, p: &EqParams, sr: f32) {
        for (i, b) in p.bands.iter().enumerate() {
            self.active[i] = b.enabled;
            self.coeffs[i] = BiquadCoeffs::design(b.kind, b.freq_hz, b.q, b.gain_db, sr);
        }
    }

    pub fn process(&mut self, l: &mut [f32], r: &mut [f32]) {
        for b in 0..EQ_BANDS {
            if !self.active[b] {
                continue;
            }
            let c = self.coeffs[b];
            for x in l.iter_mut() {
                *x = self.state_l[b].process(&c, *x);
            }
            for x in r.iter_mut() {
                *x = self.state_r[b].process(&c, *x);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Dynamics
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    /// High-pass applied to the detector key (0 = off) so bass does not pump the mix.
    pub key_highpass_hz: f32,
}

impl Default for CompressorParams {
    fn default() -> Self {
        Self {
            threshold_db: -18.0,
            ratio: 3.0,
            attack_ms: 10.0,
            release_ms: 120.0,
            knee_db: 6.0,
            makeup_db: 0.0,
            key_highpass_hz: 0.0,
        }
    }
}

/// Feed-forward stereo-linked compressor with an optional external sidechain key.
#[derive(Clone, Debug)]
pub struct Compressor {
    env: f32,
    key_hp: BiquadState,
    /// Mean gain reduction (dB, <= 0) over the last processed block.
    pub last_gain_reduction_db: f32,
}

impl Compressor {
    pub fn new() -> Self {
        Self { env: 0.0, key_hp: BiquadState::default(), last_gain_reduction_db: 0.0 }
    }

    /// Static gain-computer curve: gain change in dB for a detector level in dB.
    pub fn gain_curve_db(p: &CompressorParams, level_db: f32) -> f32 {
        let over = level_db - p.threshold_db;
        let ratio = p.ratio.max(1.0);
        let knee = p.knee_db.max(0.0);
        if 2.0 * over < -knee {
            0.0
        } else if 2.0 * over.abs() <= knee {
            let t = over + knee * 0.5;
            (1.0 / ratio - 1.0) * t * t / (2.0 * knee.max(1e-6))
        } else {
            (1.0 / ratio - 1.0) * over
        }
    }

    pub fn process(
        &mut self,
        p: &CompressorParams,
        sr: f32,
        l: &mut [f32],
        r: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        let n = l.len().min(r.len());
        let att = (-1.0 / (p.attack_ms.max(0.01) * 0.001 * sr)).exp();
        let rel = (-1.0 / (p.release_ms.max(0.1) * 0.001 * sr)).exp();
        let hp = if p.key_highpass_hz > 10.0 {
            Some(BiquadCoeffs::design(FilterKind::HighPass, p.key_highpass_hz, 0.707, 0.0, sr))
        } else {
            None
        };
        let makeup = p.makeup_db;
        let mut gr_sum = 0.0f32;
        for i in 0..n {
            let (kl, kr) = match key {
                Some((a, b)) => (a[i], b[i]),
                None => (l[i], r[i]),
            };
            let mut k = 0.5 * (kl + kr);
            if let Some(c) = &hp {
                k = self.key_hp.process(c, k);
            }
            let k = k.abs();
            let coef = if k > self.env { att } else { rel };
            self.env = flush_denormal(k + coef * (self.env - k));
            let lvl = lin_db(self.env);
            let gr = Self::gain_curve_db(p, lvl);
            gr_sum += gr;
            let g = db_lin(gr + makeup);
            l[i] *= g;
            r[i] *= g;
        }
        self.last_gain_reduction_db = if n > 0 { gr_sum / n as f32 } else { 0.0 };
    }
}

impl Default for Compressor {
    fn default() -> Self {
        Self::new()
    }
}

pub const LIMITER_LOOKAHEAD: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LimiterParams {
    pub ceiling_db: f32,
    pub release_ms: f32,
}

impl Default for LimiterParams {
    fn default() -> Self {
        Self { ceiling_db: -0.3, release_ms: 80.0 }
    }
}

/// Look-ahead peak limiter; latency is [`LIMITER_LOOKAHEAD`] frames. Output never exceeds the ceiling.
#[derive(Clone, Debug)]
pub struct Limiter {
    dl: [f32; LIMITER_LOOKAHEAD],
    dr: [f32; LIMITER_LOOKAHEAD],
    peaks: [f32; LIMITER_LOOKAHEAD],
    pos: usize,
    gain: f32,
    pub last_gain_reduction_db: f32,
}

impl Limiter {
    pub fn new() -> Self {
        Self {
            dl: [0.0; LIMITER_LOOKAHEAD],
            dr: [0.0; LIMITER_LOOKAHEAD],
            peaks: [0.0; LIMITER_LOOKAHEAD],
            pos: 0,
            gain: 1.0,
            last_gain_reduction_db: 0.0,
        }
    }

    pub fn process(&mut self, p: &LimiterParams, sr: f32, l: &mut [f32], r: &mut [f32]) {
        let ceil = db_lin(p.ceiling_db);
        let rel = (-1.0 / (p.release_ms.max(1.0) * 0.001 * sr)).exp();
        let atk = 6.0 / LIMITER_LOOKAHEAD as f32;
        let mut min_gain = 1.0f32;
        for i in 0..l.len().min(r.len()) {
            let pk = l[i].abs().max(r[i].abs());
            let out_l = self.dl[self.pos];
            let out_r = self.dr[self.pos];
            self.dl[self.pos] = l[i];
            self.dr[self.pos] = r[i];
            self.peaks[self.pos] = pk;
            self.pos = (self.pos + 1) % LIMITER_LOOKAHEAD;
            let mut win = 0.0f32;
            for &q in &self.peaks {
                win = win.max(q);
            }
            let target = if win > ceil { ceil / win } else { 1.0 };
            if target < self.gain {
                self.gain += (target - self.gain) * atk;
            } else {
                self.gain = (1.0 + rel * (self.gain - 1.0)).min(target);
            }
            min_gain = min_gain.min(self.gain);
            l[i] = (out_l * self.gain).clamp(-ceil, ceil);
            r[i] = (out_r * self.gain).clamp(-ceil, ceil);
        }
        self.last_gain_reduction_db = lin_db(min_gain);
    }
}

impl Default for Limiter {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------------------------
// Delay
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DelayParams {
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
    pub lowpass_hz: f32,
    pub ping_pong: bool,
}

impl Default for DelayParams {
    fn default() -> Self {
        Self { time_ms: 250.0, feedback: 0.35, mix: 0.3, lowpass_hz: 6_000.0, ping_pong: false }
    }
}

pub const MAX_DELAY_S: f32 = 2.0;

#[derive(Clone, Debug)]
pub struct StereoDelay {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    pos: usize,
    lp_l: f32,
    lp_r: f32,
}

impl StereoDelay {
    pub fn new(sr: f32) -> Self {
        let n = (sr * MAX_DELAY_S) as usize + 4;
        Self { buf_l: vec![0.0; n], buf_r: vec![0.0; n], pos: 0, lp_l: 0.0, lp_r: 0.0 }
    }

    pub fn process(&mut self, p: &DelayParams, sr: f32, l: &mut [f32], r: &mut [f32]) {
        let n = self.buf_l.len();
        let d = ((p.time_ms * 0.001 * sr) as usize).clamp(1, n - 2);
        let fb = p.feedback.clamp(0.0, 0.95);
        let mix = p.mix.clamp(0.0, 1.0);
        let a = 1.0 - (-TAU * p.lowpass_hz.clamp(200.0, 20_000.0) / sr).exp();
        for i in 0..l.len().min(r.len()) {
            let rp = (self.pos + n - d) % n;
            let dl = self.buf_l[rp];
            let dr = self.buf_r[rp];
            self.lp_l += a * (dl - self.lp_l);
            self.lp_r += a * (dr - self.lp_r);
            let (fl, fr) = if p.ping_pong { (self.lp_r, self.lp_l) } else { (self.lp_l, self.lp_r) };
            self.buf_l[self.pos] = flush_denormal(l[i] + fl * fb);
            self.buf_r[self.pos] = flush_denormal(r[i] + fr * fb);
            self.pos = (self.pos + 1) % n;
            l[i] = l[i] * (1.0 - mix * 0.5) + dl * mix;
            r[i] = r[i] * (1.0 - mix * 0.5) + dr * mix;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Algorithmic reverb: 8-line feedback delay network with Householder mixing
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    pub rt60_s: f32,
    /// 0 = bright tail, 1 = very dark tail (high-frequency decay faster than low).
    pub damping: f32,
    pub predelay_ms: f32,
    /// Wet level relative to the input (0..1). Used by inserts; sends set wet = 1.
    pub wet: f32,
    pub dry: f32,
}

impl Default for ReverbParams {
    fn default() -> Self {
        Self { rt60_s: 1.6, damping: 0.4, predelay_ms: 12.0, wet: 0.3, dry: 1.0 }
    }
}

const FDN_LINES: usize = 8;
const FDN_BASE_MS: [f32; FDN_LINES] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.3, 73.1];
const AP_BASE_MS: [f32; 4] = [5.1, 7.7, 11.3, 16.9];
const MAX_PREDELAY_S: f32 = 0.25;

#[derive(Clone, Debug)]
pub struct Reverb {
    lines: Vec<Vec<f32>>,
    pos: [usize; FDN_LINES],
    lens: [usize; FDN_LINES],
    damp_state: [f32; FDN_LINES],
    ap_buf: Vec<Vec<f32>>,
    ap_pos: [usize; 4],
    pre: Vec<f32>,
    pre_pos: usize,
    sr: f32,
}

fn next_coprime_like(mut n: usize) -> usize {
    // Mutually-prime-ish lengths avoid comb alignment.
    n = n.max(5);
    if n.is_multiple_of(2) {
        n += 1;
    }
    while n.is_multiple_of(3) || n.is_multiple_of(5) || n.is_multiple_of(7) {
        n += 2;
    }
    n
}

impl Reverb {
    /// `size` scales the room (1.0 ~ a medium room). Fixed for the life of the instance.
    pub fn new(sr: f32, size: f32) -> Self {
        let size = size.clamp(0.25, 4.0);
        let mut lens = [0usize; FDN_LINES];
        let mut lines = Vec::with_capacity(FDN_LINES);
        for i in 0..FDN_LINES {
            lens[i] = next_coprime_like((FDN_BASE_MS[i] * 0.001 * sr * size) as usize);
            lines.push(vec![0.0; lens[i]]);
        }
        let ap_buf = AP_BASE_MS
            .iter()
            .map(|ms| vec![0.0; next_coprime_like((ms * 0.001 * sr * size.sqrt()) as usize)])
            .collect();
        Self {
            lines,
            pos: [0; FDN_LINES],
            lens,
            damp_state: [0.0; FDN_LINES],
            ap_buf,
            ap_pos: [0; 4],
            pre: vec![0.0; (sr * MAX_PREDELAY_S) as usize + 2],
            pre_pos: 0,
            sr,
        }
    }

    /// Process a block. `wet_only` makes the output the wet signal alone (used by sends).
    pub fn process(&mut self, p: &ReverbParams, l: &mut [f32], r: &mut [f32], wet_only: bool) {
        let sr = self.sr;
        let rt60 = p.rt60_s.clamp(0.05, 20.0);
        let damp = p.damping.clamp(0.0, 0.98);
        let mut gains = [0.0f32; FDN_LINES];
        for (g, &len) in gains.iter_mut().zip(self.lens.iter()) {
            *g = 10.0f32.powf(-3.0 * len as f32 / (sr * rt60));
        }
        let pre_len = self.pre.len();
        let pre_d = ((p.predelay_ms * 0.001 * sr) as usize).min(pre_len - 1);
        let wet = p.wet.clamp(0.0, 1.0);
        let dry = if wet_only { 0.0 } else { p.dry };
        let norm = 0.25f32; // Householder reflection 2/N for N = 8
        for i in 0..l.len().min(r.len()) {
            let input = 0.5 * (l[i] + r[i]);
            self.pre[self.pre_pos] = input;
            let delayed = self.pre[(self.pre_pos + pre_len - pre_d) % pre_len];
            self.pre_pos = (self.pre_pos + 1) % pre_len;

            // Input diffusion: 4 series allpasses (g = 0.6)
            let mut x = delayed;
            for k in 0..4 {
                let len = self.ap_buf[k].len();
                let bp = self.ap_pos[k];
                let buffered = self.ap_buf[k][bp];
                let v = x - buffered * 0.6;
                self.ap_buf[k][bp] = flush_denormal(v);
                x = buffered + v * 0.6;
                self.ap_pos[k] = (bp + 1) % len;
            }

            let mut outs = [0.0f32; FDN_LINES];
            let mut sum = 0.0f32;
            for k in 0..FDN_LINES {
                let o = self.lines[k][self.pos[k]];
                self.damp_state[k] = flush_denormal(o * (1.0 - damp) + self.damp_state[k] * damp);
                outs[k] = self.damp_state[k] * gains[k];
                sum += outs[k];
            }
            let refl = sum * norm;
            let mut wl = 0.0f32;
            let mut wr = 0.0f32;
            for (k, &o) in outs.iter().enumerate() {
                let fed = o - refl + x * 0.35;
                self.lines[k][self.pos[k]] = flush_denormal(fed);
                self.pos[k] = (self.pos[k] + 1) % self.lens[k];
                if k % 2 == 0 {
                    wl += o;
                    wr -= o * 0.35;
                } else {
                    wr += o;
                    wl -= o * 0.35;
                }
            }
            let g = 0.35 * wet;
            l[i] = l[i] * dry + wl * g;
            r[i] = r[i] * dry + wr * g;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Partitioned convolution reverb
// ---------------------------------------------------------------------------------------------

/// Convolver partition length; also its input-to-output latency in frames.
pub const CONV_BLOCK: usize = BLOCK;
/// Longest impulse response the convolver accepts, in seconds.
pub const MAX_IR_SECONDS: f32 = 4.0;

/// Impulse response pre-transformed into frequency-domain partitions (built off the audio thread).
#[derive(Clone, Debug)]
pub struct ImpulseResponse {
    pub sample_rate: u32,
    pub partitions: usize,
    /// Per channel, `partitions * 4 * CONV_BLOCK` floats (complex FFT of size `2 * CONV_BLOCK`).
    spectra: [Vec<f32>; 2],
    pub length_frames: usize,
}

impl ImpulseResponse {
    /// Build from `left`/`right` impulse responses (equal length not required).
    pub fn from_channels(left: &[f32], right: &[f32], sample_rate: u32) -> Result<Self, String> {
        let max_len = (MAX_IR_SECONDS * sample_rate as f32) as usize;
        let len = left.len().max(right.len());
        if len == 0 {
            return Err("impulse response is empty".to_string());
        }
        let len = len.min(max_len);
        let parts = len.div_ceil(CONV_BLOCK);
        let fft = Fft::new(CONV_BLOCK * 2);
        let build = |ch: &[f32]| -> Vec<f32> {
            let mut out = vec![0.0f32; parts * CONV_BLOCK * 4];
            for p in 0..parts {
                let buf = &mut out[p * CONV_BLOCK * 4..(p + 1) * CONV_BLOCK * 4];
                for k in 0..CONV_BLOCK {
                    let idx = p * CONV_BLOCK + k;
                    if idx < len && idx < ch.len() {
                        buf[2 * k] = ch[idx];
                    }
                }
                fft.forward(buf);
            }
            out
        };
        Ok(Self { sample_rate, partitions: parts, spectra: [build(left), build(right)], length_frames: len })
    }

    /// Exponentially decaying noise IR (deterministic) for tests and as a built-in room.
    pub fn synthetic_room(sample_rate: u32, rt60_s: f32, seed: u32) -> Self {
        let len = ((rt60_s * 1.2).min(MAX_IR_SECONDS) * sample_rate as f32) as usize;
        let mut state = seed.max(1);
        let mut gen = |decay: f32| -> Vec<f32> {
            (0..len)
                .map(|i| {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    let n = (state as f32 / u32::MAX as f32) * 2.0 - 1.0;
                    n * (-6.9078 * i as f32 / (sample_rate as f32 * decay)).exp()
                })
                .collect()
        };
        let l = gen(rt60_s.max(0.1));
        let r = gen(rt60_s.max(0.1));
        Self::from_channels(&l, &r, sample_rate)
            .unwrap_or_else(|_| Self::from_channels(&[1.0], &[1.0], sample_rate).expect("unit impulse"))
    }
}

#[derive(Clone, Debug)]
struct ConvChannel {
    fdl: Vec<f32>,
    head: usize,
    prev_in: Vec<f32>,
    cur_in: Vec<f32>,
    out_ready: Vec<f32>,
    fill: usize,
    work: Vec<f32>,
    acc: Vec<f32>,
}

impl ConvChannel {
    fn new(partitions: usize) -> Self {
        Self {
            fdl: vec![0.0; partitions * CONV_BLOCK * 4],
            head: 0,
            prev_in: vec![0.0; CONV_BLOCK],
            cur_in: vec![0.0; CONV_BLOCK],
            out_ready: vec![0.0; CONV_BLOCK],
            fill: 0,
            work: vec![0.0; CONV_BLOCK * 4],
            acc: vec![0.0; CONV_BLOCK * 4],
        }
    }
}

/// Uniform-partitioned FFT convolver (stereo, overlap-save). Latency is `CONV_BLOCK` frames.
#[derive(Clone, Debug)]
pub struct Convolver {
    fft: Fft,
    ch: [ConvChannel; 2],
    partitions: usize,
}

impl Convolver {
    pub fn new(ir: &ImpulseResponse) -> Self {
        Self {
            fft: Fft::new(CONV_BLOCK * 2),
            ch: [ConvChannel::new(ir.partitions), ConvChannel::new(ir.partitions)],
            partitions: ir.partitions,
        }
    }

    fn run_partition(fft: &Fft, ch: &mut ConvChannel, ir_spec: &[f32], parts: usize) {
        let b = CONV_BLOCK;
        for k in 0..b {
            ch.work[2 * k] = ch.prev_in[k];
            ch.work[2 * k + 1] = 0.0;
            ch.work[2 * (b + k)] = ch.cur_in[k];
            ch.work[2 * (b + k) + 1] = 0.0;
        }
        fft.forward(&mut ch.work);
        let stride = b * 4;
        ch.fdl[ch.head * stride..(ch.head + 1) * stride].copy_from_slice(&ch.work);
        ch.acc.fill(0.0);
        for p in 0..parts {
            let slot = (ch.head + parts - p) % parts;
            let x = &ch.fdl[slot * stride..(slot + 1) * stride];
            let h = &ir_spec[p * stride..(p + 1) * stride];
            for k in 0..(2 * b) {
                let (xr, xi) = (x[2 * k], x[2 * k + 1]);
                let (hr, hi) = (h[2 * k], h[2 * k + 1]);
                ch.acc[2 * k] += xr * hr - xi * hi;
                ch.acc[2 * k + 1] += xr * hi + xi * hr;
            }
        }
        fft.inverse(&mut ch.acc);
        for k in 0..b {
            ch.out_ready[k] = ch.acc[2 * (b + k)];
        }
        ch.prev_in.copy_from_slice(&ch.cur_in);
        ch.head = (ch.head + 1) % parts;
    }

    /// Mix the convolved signal (`wet`) with the input (`dry`) in place.
    pub fn process(&mut self, ir: &ImpulseResponse, wet: f32, dry: f32, l: &mut [f32], r: &mut [f32]) {
        if ir.partitions != self.partitions {
            return;
        }
        let n = l.len().min(r.len());
        let parts = self.partitions;
        for (c, buf) in [(0usize, &mut *l), (1usize, &mut *r)] {
            let ch = &mut self.ch[c];
            for s in buf.iter_mut().take(n) {
                let dry_s = *s;
                let out = ch.out_ready[ch.fill];
                ch.cur_in[ch.fill] = dry_s;
                ch.fill += 1;
                if ch.fill == CONV_BLOCK {
                    Self::run_partition(&self.fft, ch, &ir.spectra[c], parts);
                    ch.fill = 0;
                }
                *s = dry_s * dry + out * wet;
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Loudness metering (ITU-R BS.1770 K-weighting)
// ---------------------------------------------------------------------------------------------

const HIST_BINS: usize = 800; // 0.1 LU bins from -70 to +10 LUFS

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LoudnessSnapshot {
    pub peak: f32,
    pub rms: f32,
    pub momentary_lufs: f32,
    pub short_term_lufs: f32,
    pub integrated_lufs: f32,
}

#[derive(Clone, Debug)]
pub struct LoudnessMeter {
    pre: BiquadCoeffs,
    rlb: BiquadCoeffs,
    st_pre: [BiquadState; 2],
    st_rlb: [BiquadState; 2],
    sub_len: usize,
    sub_fill: usize,
    sub_energy: f64,
    ring: [f64; 30],
    ring_pos: usize,
    ring_count: usize,
    hist: Vec<u32>,
    peak: f32,
    pub snapshot: LoudnessSnapshot,
}

impl LoudnessMeter {
    pub fn new(sr: f32) -> Self {
        Self {
            pre: BiquadCoeffs::design(FilterKind::HighShelf, 1681.97, 0.7071752, 3.9998, sr),
            rlb: BiquadCoeffs::design(FilterKind::HighPass, 38.1355, 0.5003, 0.0, sr),
            st_pre: [BiquadState::default(); 2],
            st_rlb: [BiquadState::default(); 2],
            sub_len: ((sr * 0.1) as usize).max(1),
            sub_fill: 0,
            sub_energy: 0.0,
            ring: [0.0; 30],
            ring_pos: 0,
            ring_count: 0,
            hist: vec![0; HIST_BINS],
            peak: 0.0,
            snapshot: LoudnessSnapshot {
                peak: 0.0,
                rms: 0.0,
                momentary_lufs: -120.0,
                short_term_lufs: -120.0,
                integrated_lufs: -120.0,
            },
        }
    }

    fn lufs_of(energy: f64) -> f32 {
        if energy <= 1e-12 {
            -120.0
        } else {
            (-0.691 + 10.0 * energy.log10()) as f32
        }
    }

    pub fn process(&mut self, l: &[f32], r: &[f32]) {
        let mut rms_acc = 0.0f64;
        let n = l.len().min(r.len());
        for i in 0..n {
            let (a, b) = (l[i], r[i]);
            self.peak = self.peak.max(a.abs()).max(b.abs());
            rms_acc += f64::from(a * a + b * b) * 0.5;
            let x = [a, b];
            let mut e = 0.0f32;
            for (c, &xc) in x.iter().enumerate() {
                let y = self.st_pre[c].process(&self.pre, xc);
                let y = self.st_rlb[c].process(&self.rlb, y);
                e += y * y;
            }
            self.sub_energy += f64::from(e);
            self.sub_fill += 1;
            if self.sub_fill >= self.sub_len {
                let mean = self.sub_energy / self.sub_len as f64;
                self.ring[self.ring_pos] = mean;
                self.ring_pos = (self.ring_pos + 1) % self.ring.len();
                self.ring_count = (self.ring_count + 1).min(self.ring.len());
                self.sub_fill = 0;
                self.sub_energy = 0.0;
                self.update_windows();
            }
        }
        if n > 0 {
            self.snapshot.rms = (rms_acc / n as f64).sqrt() as f32;
            self.snapshot.peak = self.peak;
        }
        self.peak *= 0.9;
    }

    fn window_mean(&self, count: usize) -> f64 {
        let n = self.ring.len();
        let mut s = 0.0;
        for k in 0..count {
            s += self.ring[(self.ring_pos + n - 1 - k) % n];
        }
        s / count as f64
    }

    fn update_windows(&mut self) {
        let m_count = self.ring_count.min(4);
        let m = Self::lufs_of(self.window_mean(m_count));
        self.snapshot.momentary_lufs = m;
        if self.ring_count >= 4 && m > -70.0 {
            let bin = (((m + 70.0) * 10.0) as usize).min(HIST_BINS - 1);
            self.hist[bin] += 1;
        }
        self.snapshot.short_term_lufs = Self::lufs_of(self.window_mean(self.ring_count.min(30)));
        self.snapshot.integrated_lufs = self.integrated();
    }

    fn integrated(&self) -> f32 {
        let power = |i: usize| 10f64.powf((i as f64 / 10.0 - 70.0 + 0.05 + 0.691) / 10.0);
        let (mut sum, mut cnt) = (0.0f64, 0u64);
        for (i, &c) in self.hist.iter().enumerate() {
            if c > 0 {
                sum += power(i) * f64::from(c);
                cnt += u64::from(c);
            }
        }
        if cnt == 0 {
            return -120.0;
        }
        let rel_gate = 10.0 * (sum / cnt as f64).log10() - 0.691 - 10.0;
        let (mut s2, mut c2) = (0.0f64, 0u64);
        for (i, &c) in self.hist.iter().enumerate() {
            let lufs = i as f64 / 10.0 - 70.0 + 0.05;
            if c > 0 && lufs >= rel_gate {
                s2 += power(i) * f64::from(c);
                c2 += u64::from(c);
            }
        }
        if c2 == 0 {
            -120.0
        } else {
            (10.0 * (s2 / c2 as f64).log10() - 0.691) as f32
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------------------------

/// One-pole low-pass coefficient for a cutoff in Hz.
#[inline]
pub fn one_pole_coeff(cutoff_hz: f32, sr: f32) -> f32 {
    1.0 - (-TAU * cutoff_hz.clamp(10.0, sr * 0.49) / sr).exp()
}

/// Equal-power pan gains for `pan` in `-1..=1`.
#[inline]
pub fn equal_power_pan(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * 0.25 * PI;
    (a.cos(), a.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(freq: f32, amp: f32, frames: usize, sr: f32) -> Vec<f32> {
        (0..frames).map(|i| amp * (TAU * freq * i as f32 / sr).sin()).collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    #[test]
    fn fft_matches_naive_dft_and_round_trips() {
        let n = 64;
        let fft = Fft::new(n);
        let x: Vec<f32> = (0..n * 2).map(|i| ((i * 37 % 17) as f32 - 8.0) * 0.1).collect();
        let mut y = x.clone();
        fft.forward(&mut y);
        for k in [0usize, 1, 5, 31, 63] {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for t in 0..n {
                let ang = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                let (xr, xi) = (f64::from(x[2 * t]), f64::from(x[2 * t + 1]));
                re += xr * ang.cos() - xi * ang.sin();
                im += xr * ang.sin() + xi * ang.cos();
            }
            assert!((re as f32 - y[2 * k]).abs() < 1e-3, "re bin {k}");
            assert!((im as f32 - y[2 * k + 1]).abs() < 1e-3, "im bin {k}");
        }
        fft.inverse(&mut y);
        for (a, b) in x.iter().zip(&y) {
            assert!((a - b).abs() < 1e-4);
        }
    }

    #[test]
    fn peaking_eq_boosts_centre_and_leaves_far_band_alone() {
        let c = BiquadCoeffs::design(FilterKind::Peaking, 1000.0, 1.0, 9.0, 48_000.0);
        let at = lin_db(c.magnitude(1000.0, 48_000.0));
        let far = lin_db(c.magnitude(100.0, 48_000.0));
        assert!((at - 9.0).abs() < 0.2, "centre gain {at}");
        assert!(far.abs() < 0.8, "far gain {far}");
        let lp = BiquadCoeffs::design(FilterKind::LowPass, 2000.0, 0.707, 0.0, 48_000.0);
        assert!(lin_db(lp.magnitude(8000.0, 48_000.0)) < -20.0);
        assert!(lin_db(lp.magnitude(200.0, 48_000.0)).abs() < 0.2);
    }

    #[test]
    fn compressor_reduces_gain_per_ratio_and_sidechain_key_controls_it() {
        let p = CompressorParams {
            threshold_db: -20.0,
            ratio: 4.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            knee_db: 0.0,
            makeup_db: 0.0,
            key_highpass_hz: 0.0,
        };
        // Static curve: 8 dB over threshold at 4:1 -> 6 dB reduction
        assert!((Compressor::gain_curve_db(&p, -12.0) + 6.0).abs() < 1e-4);
        let mut comp = Compressor::new();
        let sig = sine(440.0, db_lin(-12.0), 9600, 48_000.0);
        let mut l = sig.clone();
        let mut r = sig.clone();
        comp.process(&p, 48_000.0, &mut l, &mut r, None);
        let out_db = lin_db(rms(&l[4800..]) * std::f32::consts::SQRT_2);
        assert!((out_db - (-18.0)).abs() < 1.5, "compressed level {out_db}");
        // Sidechain: quiet signal is ducked by a loud key, untouched by a silent key
        let quiet = sine(220.0, 0.1, 9600, 48_000.0);
        let key_loud = sine(60.0, 0.8, 9600, 48_000.0);
        let key_off = vec![0.0f32; 9600];
        let (mut a, mut b) = (quiet.clone(), quiet.clone());
        let mut c1 = Compressor::new();
        c1.process(&p, 48_000.0, &mut a, &mut b, Some((&key_loud, &key_loud)));
        let (mut a2, mut b2) = (quiet.clone(), quiet.clone());
        let mut c2 = Compressor::new();
        c2.process(&p, 48_000.0, &mut a2, &mut b2, Some((&key_off, &key_off)));
        assert!(rms(&a[4800..]) < rms(&a2[4800..]) * 0.6, "keyed duck");
        assert!((rms(&a2[4800..]) - rms(&quiet[4800..])).abs() < 1e-4);
    }

    #[test]
    fn limiter_never_exceeds_ceiling_even_on_a_sudden_loud_burst() {
        let p = LimiterParams { ceiling_db: -6.0, release_ms: 50.0 };
        let ceil = db_lin(-6.0);
        let mut lim = Limiter::new();
        let mut l: Vec<f32> = (0..4800)
            .map(|i| if (1000..1500).contains(&i) { 4.0 * (i as f32 * 0.3).sin() } else { 0.2 * (i as f32 * 0.05).sin() })
            .collect();
        let mut r = l.clone();
        lim.process(&p, 48_000.0, &mut l, &mut r);
        let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= ceil + 1e-6, "peak {peak} > ceiling {ceil}");
        assert!(lim.last_gain_reduction_db < -3.0);
    }

    #[test]
    fn reverb_decay_time_tracks_rt60_parameter() {
        let sr = 48_000.0;
        let measure = |rt60: f32| -> f32 {
            let mut rv = Reverb::new(sr, 1.0);
            let p = ReverbParams { rt60_s: rt60, damping: 0.1, predelay_ms: 0.0, wet: 1.0, dry: 0.0 };
            let n = (sr * (rt60 * 1.6 + 0.3)) as usize;
            let mut l = vec![0.0f32; n];
            let mut r = vec![0.0f32; n];
            l[0] = 1.0;
            r[0] = 1.0;
            for (cl, cr) in l.chunks_mut(BLOCK).zip(r.chunks_mut(BLOCK)) {
                rv.process(&p, cl, cr, true);
            }
            let mut edc = vec![0.0f64; n];
            let mut acc = 0.0f64;
            for i in (0..n).rev() {
                acc += f64::from(l[i] * l[i]);
                edc[i] = acc;
            }
            let db: Vec<f64> = edc.iter().map(|e| 10.0 * (e / edc[0]).max(1e-30).log10()).collect();
            let t5 = db.iter().position(|&d| d < -5.0).unwrap();
            let t25 = db.iter().position(|&d| d < -25.0).unwrap();
            (t25 - t5) as f32 / sr * 3.0
        };
        let short = measure(0.6);
        let long = measure(2.4);
        assert!(long > short * 2.5, "rt60 ordering short={short} long={long}");
        assert!((short - 0.6).abs() < 0.35, "short rt60 {short}");
        assert!((long - 2.4).abs() < 1.0, "long rt60 {long}");
    }

    #[test]
    fn convolver_matches_direct_convolution_with_one_block_latency() {
        let sr = 48_000u32;
        let ir_l: Vec<f32> =
            (0..900).map(|i| ((i * 7919 % 101) as f32 - 50.0) * 0.001 * (-(i as f32) / 300.0).exp()).collect();
        let ir_r: Vec<f32> = ir_l.iter().rev().copied().collect();
        let ir = ImpulseResponse::from_channels(&ir_l, &ir_r, sr).unwrap();
        let mut conv = Convolver::new(&ir);
        let n = 2000;
        let x: Vec<f32> = (0..n).map(|i| ((i * 31 % 23) as f32 - 11.0) * 0.05).collect();
        let mut l = x.clone();
        let mut r = x.clone();
        let mut pos = 0;
        for sz in [100usize, 333, 257, 1, 500, 809] {
            let end = (pos + sz).min(n);
            conv.process(&ir, 1.0, 0.0, &mut l[pos..end], &mut r[pos..end]);
            pos = end;
        }
        for t in [CONV_BLOCK + 3, 700, 1500, 1999] {
            let mut expect = 0.0f32;
            for k in 0..ir_l.len() {
                if t >= CONV_BLOCK + k {
                    expect += x[t - CONV_BLOCK - k] * ir_l[k];
                }
            }
            assert!((l[t] - expect).abs() < 2e-3, "L t={t} got {} want {}", l[t], expect);
        }
    }

    #[test]
    fn loudness_meter_reads_sine_level_in_lufs() {
        let sr = 48_000.0;
        let mut m = LoudnessMeter::new(sr);
        let s = sine(997.0, db_lin(-20.0), 48_000 * 4, sr);
        for c in s.chunks(BLOCK) {
            m.process(c, c);
        }
        // Stereo-identical -20 dBFS sine ~ -20 LUFS (BS.1770 calibration)
        assert!((m.snapshot.momentary_lufs + 20.0).abs() < 0.6, "momentary {}", m.snapshot.momentary_lufs);
        assert!((m.snapshot.integrated_lufs + 20.0).abs() < 0.6, "integrated {}", m.snapshot.integrated_lufs);
        assert!(m.snapshot.peak > 0.05);
    }
}
