//! 3D spatialisation: attenuation curves, air absorption, source cones, Doppler and a native
//! binaural renderer.
//!
//! The binaural path is a **spherical-head model**, not a measured HRIR set (no data is shipped
//! or downloaded): Woodworth interaural time difference with fractional delays, the Brown-Duda
//! head-shadow filter for interaural level differences, a rear-pinna low-pass and an elevation
//! notch. All coefficients are derived analytically from the source direction every block.

use super::dsp::{db_lin, one_pole_coeff, BiquadCoeffs, BiquadState, FilterKind};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::f32::consts::{FRAC_PI_2, PI};

pub const SPEED_OF_SOUND: f32 = 343.0;
/// Radius of the modelled head in metres.
pub const HEAD_RADIUS_M: f32 = 0.0875;
pub const CURVE_POINTS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FalloffCurve {
    /// Straight line from full gain at `min_dist` to silence at `max_dist`.
    Linear,
    /// Gain falls with the log of distance (equal dB per doubling), reaching silence at `max_dist`.
    Logarithmic,
    /// `min / d` (6 dB per doubling) with a smooth window to zero at `max_dist`.
    Inverse,
    /// `(min / d)^2` with the same window; very fast roll-off.
    InverseSquare,
    /// Gentle exponential shaped like open-air propagation.
    NaturalSound,
    /// Piecewise-linear curve stored in [`AttenuationProfile::custom`].
    Custom,
}

/// Piecewise-linear gain curve over normalised distance `t = (d - min) / (max - min)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomCurve {
    pub points: [(f32, f32); CURVE_POINTS],
    pub len: u8,
}

impl CustomCurve {
    pub fn from_points(pts: &[(f32, f32)]) -> Self {
        let mut points = [(0.0, 0.0); CURVE_POINTS];
        let n = pts.len().min(CURVE_POINTS);
        points[..n].copy_from_slice(&pts[..n]);
        Self { points, len: n as u8 }
    }

    pub fn eval(&self, t: f32) -> f32 {
        let n = usize::from(self.len);
        if n == 0 {
            return 1.0 - t.clamp(0.0, 1.0);
        }
        let p = &self.points[..n];
        if t <= p[0].0 {
            return p[0].1;
        }
        for w in p.windows(2) {
            if t <= w[1].0 {
                let span = (w[1].0 - w[0].0).max(1e-6);
                return w[0].1 + (w[1].1 - w[0].1) * (t - w[0].0) / span;
            }
        }
        p[n - 1].1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpatialMode {
    /// Equal-power stereo panning.
    Pan,
    /// Spherical-head binaural rendering (headphones).
    Binaural,
}

/// Directional radiation pattern of a source.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Cone {
    /// Full angle (degrees) inside which the source is at full level.
    pub inner_deg: f32,
    /// Full angle (degrees) outside which the source is at `outer_gain_db`.
    pub outer_deg: f32,
    pub outer_gain_db: f32,
    /// Low-pass cutoff applied fully outside the cone (0 = none).
    pub outer_lowpass_hz: f32,
}

/// Everything that shapes a spatial voice's level and tone with distance and direction.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AttenuationProfile {
    pub min_dist: f32,
    pub max_dist: f32,
    pub curve: FalloffCurve,
    pub custom: CustomCurve,
    /// 0 disables air absorption, 1 is standard air (20 C, 50% humidity), >1 is drier/denser.
    pub air_absorption: f32,
    pub cone: Option<Cone>,
    /// Inside this radius the source widens towards the centre so close sounds do not hard-pan.
    pub spread_radius: f32,
    /// 0 disables Doppler, 1 is physical.
    pub doppler: f32,
    pub spatial_mode: SpatialMode,
    pub occlusion: bool,
    /// Level of the send into the environment reverb bus, in dB (<= -90 disables).
    pub reverb_send_db: f32,
}

impl Default for AttenuationProfile {
    fn default() -> Self {
        Self {
            min_dist: 1.5,
            max_dist: 65.0,
            curve: FalloffCurve::Inverse,
            custom: CustomCurve::from_points(&[(0.0, 1.0), (1.0, 0.0)]),
            air_absorption: 1.0,
            cone: None,
            spread_radius: 0.0,
            doppler: 1.0,
            spatial_mode: SpatialMode::Pan,
            occlusion: true,
            reverb_send_db: -12.0,
        }
    }
}

impl AttenuationProfile {
    pub fn new(min_dist: f32, max_dist: f32) -> Self {
        let min_d = min_dist.max(0.1);
        Self { min_dist: min_d, max_dist: max_dist.max(min_d + 0.5), ..Self::default() }
    }

    /// Linear gain (0..=1) at `dist` metres.
    pub fn gain(&self, dist: f32) -> f32 {
        if !dist.is_finite() {
            return 0.0;
        }
        let min_d = self.min_dist.max(0.1);
        let max_d = self.max_dist.max(min_d + 0.5);
        if dist >= max_d {
            return 0.0;
        }
        let d = dist.clamp(min_d, max_d);
        let t = (d - min_d) / (max_d - min_d);
        let window = (1.0 - t * t).max(0.0);
        let g = match self.curve {
            FalloffCurve::Linear => 1.0 - t,
            FalloffCurve::Logarithmic => 1.0 - (d / min_d).ln() / (max_d / min_d).ln().max(1e-6),
            FalloffCurve::Inverse => (min_d / d) * window,
            FalloffCurve::InverseSquare => (min_d / d) * (min_d / d) * window,
            FalloffCurve::NaturalSound => {
                let k = 5.0f32;
                (((-k * t).exp() - (-k).exp()) / (1.0 - (-k).exp())).max(0.0)
            }
            FalloffCurve::Custom => self.custom.eval(t),
        };
        g.clamp(0.0, 1.0)
    }

    /// Cone gain (linear) and low-pass cutoff (Hz, 0 = none) for a listener at `dir_to_listener`
    /// relative to a source facing `forward`.
    pub fn cone_response(&self, forward: Vec3, dir_to_listener: Vec3) -> (f32, f32) {
        let Some(cone) = self.cone else { return (1.0, 0.0) };
        let Some(f) = forward.try_normalize() else { return (1.0, 0.0) };
        let angle = f.dot(dir_to_listener).clamp(-1.0, 1.0).acos().to_degrees();
        let inner = cone.inner_deg * 0.5;
        let outer = (cone.outer_deg * 0.5).max(inner + 0.01);
        if angle <= inner {
            return (1.0, 0.0);
        }
        let t = ((angle - inner) / (outer - inner)).clamp(0.0, 1.0);
        let gain = db_lin(cone.outer_gain_db * t);
        let lp = if cone.outer_lowpass_hz > 0.0 {
            // interpolate cutoff on a log scale from 20 kHz to outer_lowpass_hz
            (20_000.0f32.ln() * (1.0 - t) + cone.outer_lowpass_hz.ln() * t).exp()
        } else {
            0.0
        };
        (gain, lp)
    }
}

/// Legacy-compatible distance attenuation (`Inverse` curve).
#[inline]
pub fn inverse_attenuation(dist: f32, min_dist: f32, max_dist: f32) -> f32 {
    AttenuationProfile { min_dist, max_dist, curve: FalloffCurve::Inverse, ..AttenuationProfile::default() }.gain(dist)
}

/// -3 dB cutoff (Hz) of classical air absorption (loss ~ f^2) over `dist` metres.
/// `strength` 1.0 corresponds to ~0.33 dB/m at 8 kHz.
#[inline]
pub fn air_absorption_cutoff(dist: f32, strength: f32) -> f32 {
    if strength <= 0.0 || dist < 1.0 {
        return 20_000.0;
    }
    const C: f32 = 5.2e-9; // dB / m / Hz^2
    (3.0 / (C * strength * dist)).sqrt().clamp(400.0, 20_000.0)
}

/// Pitch ratio caused by relative motion. Velocities in m/s; `factor` scales the effect.
pub fn doppler_ratio(
    listener_pos: Vec3,
    listener_vel: Vec3,
    source_pos: Vec3,
    source_vel: Vec3,
    factor: f32,
) -> f32 {
    if factor <= 0.0 {
        return 1.0;
    }
    let to_src = source_pos - listener_pos;
    let Some(u) = to_src.try_normalize() else { return 1.0 };
    let lim = SPEED_OF_SOUND * 0.9;
    let vl = (listener_vel.dot(u) * factor).clamp(-lim, lim);
    let vs = (source_vel.dot(u) * factor).clamp(-lim, lim);
    ((SPEED_OF_SOUND + vl) / (SPEED_OF_SOUND + vs)).clamp(0.5, 2.0)
}

/// Equal-power pan gains for a source at `dir` (listener space) with optional spread towards centre.
pub fn pan_gains(dir_right: f32, spread: f32) -> (f32, f32) {
    let pan = dir_right.clamp(-1.0, 1.0) * (1.0 - spread.clamp(0.0, 1.0));
    super::dsp::equal_power_pan(pan)
}

// ---------------------------------------------------------------------------------------------
// Binaural (spherical head) renderer
// ---------------------------------------------------------------------------------------------

const ITD_RING: usize = 128; // power of two, > max ITD in samples at 192 kHz is 2*~0.7ms*192k = 270, we clamp

/// Per-block binaural filter parameters derived from a source direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinauralParams {
    /// Delay in samples for the left / right ear (the far ear is delayed).
    pub delay_l: f32,
    pub delay_r: f32,
    /// Head-shadow first-order filters (b0, b1, a1) per ear.
    pub shadow_l: (f32, f32, f32),
    pub shadow_r: (f32, f32, f32),
    /// Rear low-pass coefficient (1 = bypass).
    pub pinna_lp: f32,
    pub notch: BiquadCoeffs,
}

impl BinauralParams {
    pub const NEUTRAL: Self = Self {
        delay_l: 0.0,
        delay_r: 0.0,
        shadow_l: (1.0, 0.0, 0.0),
        shadow_r: (1.0, 0.0, 0.0),
        pinna_lp: 1.0,
        notch: BiquadCoeffs::IDENTITY,
    };

    /// `dir` is the unit vector from the listener to the source in listener space
    /// (x = right, y = up, z = forward).
    pub fn from_direction(dir: Vec3, sr: f32) -> Self {
        let right = dir.x.clamp(-1.0, 1.0);
        let lateral = right.asin(); // -pi/2 (left) .. pi/2 (right)
        let itd_s = (HEAD_RADIUS_M / SPEED_OF_SOUND) * (lateral.abs() + lateral.abs().sin());
        let itd = (itd_s * sr).min((ITD_RING - 4) as f32);
        let (delay_l, delay_r) = if right > 0.0 { (itd, 0.0) } else { (0.0, itd) };

        // Brown & Duda head-shadow: H(s) = (1 + alpha*s/(2 w0)) / (1 + s/(2 w0))
        let w0 = SPEED_OF_SOUND / HEAD_RADIUS_M;
        let tau = 1.0 / (2.0 * w0);
        let shadow = |cos_ear: f32| -> (f32, f32, f32) {
            let theta = cos_ear.clamp(-1.0, 1.0).acos().to_degrees();
            let alpha = 1.05 + 0.95 * (theta * 180.0 / 150.0).to_radians().cos();
            let k = 2.0 * sr * tau;
            let (n0, n1) = (1.0 + alpha * k, 1.0 - alpha * k);
            let (d0, d1) = (1.0 + k, 1.0 - k);
            (n0 / d0, n1 / d0, d1 / d0)
        };
        let shadow_r = shadow(right);
        let shadow_l = shadow(-right);

        // Rear pinna shadow: darker when the source is behind.
        let behind = (-dir.z).clamp(0.0, 1.0);
        let cutoff = 16_000.0 * (1.0 - behind) + 5_500.0 * behind;
        let pinna_lp = one_pole_coeff(cutoff, sr);
        // Elevation notch moves with the vertical angle.
        let elev = dir.y.clamp(-1.0, 1.0);
        let notch = BiquadCoeffs::design(FilterKind::Peaking, 7_000.0 + 3_500.0 * elev, 2.5, -7.0, sr);
        Self { delay_l, delay_r, shadow_l, shadow_r, pinna_lp, notch }
    }
}

/// Per-voice binaural filter state.
#[derive(Clone, Debug)]
pub struct Binaural {
    ring: [f32; ITD_RING],
    pos: usize,
    shadow_in_l: f32,
    shadow_out_l: f32,
    shadow_in_r: f32,
    shadow_out_r: f32,
    pinna_state: f32,
    notch_state: BiquadState,
    pub prev: BinauralParams,
    primed: bool,
}

impl Default for Binaural {
    fn default() -> Self {
        Self::new()
    }
}

impl Binaural {
    pub fn new() -> Self {
        Self {
            ring: [0.0; ITD_RING],
            pos: 0,
            shadow_in_l: 0.0,
            shadow_out_l: 0.0,
            shadow_in_r: 0.0,
            shadow_out_r: 0.0,
            pinna_state: 0.0,
            notch_state: BiquadState::default(),
            prev: BinauralParams::NEUTRAL,
            primed: false,
        }
    }

    #[inline]
    fn read(&self, delay: f32) -> f32 {
        let d = delay.clamp(0.0, (ITD_RING - 2) as f32);
        let di = d as usize;
        let frac = d - di as f32;
        let a = self.ring[(self.pos + ITD_RING - di) & (ITD_RING - 1)];
        let b = self.ring[(self.pos + ITD_RING - di - 1) & (ITD_RING - 1)];
        a + (b - a) * frac
    }

    /// Render `input` (mono) into `out_l`/`out_r` (accumulating), moving the parameters from the
    /// previous block's values to `cur` over the block. `gain` ramps `g0 -> g1`.
    pub fn process(
        &mut self,
        input: &[f32],
        cur: &BinauralParams,
        g0: f32,
        g1: f32,
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) {
        if !self.primed {
            self.prev = *cur;
            self.primed = true;
        }
        let n = input.len();
        let inv = 1.0 / n.max(1) as f32;
        let p = self.prev;
        for i in 0..n {
            let t = (i + 1) as f32 * inv;
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            // pinna rear low-pass + elevation notch (shared by both ears)
            let lp_c = lerp(p.pinna_lp, cur.pinna_lp);
            self.pinna_state += lp_c * (input[i] - self.pinna_state);
            let x = self.notch_state.process(&cur.notch, self.pinna_state);
            self.ring[self.pos] = x;
            let xl = self.read(lerp(p.delay_l, cur.delay_l));
            let xr = self.read(lerp(p.delay_r, cur.delay_r));
            self.pos = (self.pos + 1) & (ITD_RING - 1);
            let (b0, b1, a1) = (
                lerp(p.shadow_l.0, cur.shadow_l.0),
                lerp(p.shadow_l.1, cur.shadow_l.1),
                lerp(p.shadow_l.2, cur.shadow_l.2),
            );
            let yl = b0 * xl + b1 * self.shadow_in_l - a1 * self.shadow_out_l;
            self.shadow_in_l = xl;
            self.shadow_out_l = super::dsp::flush_denormal(yl);
            let (b0, b1, a1) = (
                lerp(p.shadow_r.0, cur.shadow_r.0),
                lerp(p.shadow_r.1, cur.shadow_r.1),
                lerp(p.shadow_r.2, cur.shadow_r.2),
            );
            let yr = b0 * xr + b1 * self.shadow_in_r - a1 * self.shadow_out_r;
            self.shadow_in_r = xr;
            self.shadow_out_r = super::dsp::flush_denormal(yr);
            let g = g0 + (g1 - g0) * t;
            out_l[i] += yl * g;
            out_r[i] += yr * g;
        }
        self.prev = *cur;
    }
}

/// Convert a world-space direction (listener -> source) into listener space.
#[inline]
pub fn to_listener_space(dir_world: Vec3, right: Vec3, up: Vec3, forward: Vec3) -> Vec3 {
    Vec3::new(dir_world.dot(right), dir_world.dot(up), dir_world.dot(forward))
}

/// Azimuth in radians of a listener-space direction (0 = ahead, +pi/2 = right).
pub fn azimuth(dir: Vec3) -> f32 {
    dir.x.atan2(dir.z)
}

/// Interaural level difference in dB (right minus left) of a unit-power broadband signal, measured
/// from the rendered binaural response at `freq_hz` (analysis helper used by tests and tools).
pub fn head_shadow_gain_db(params: &BinauralParams, ear_right: bool, freq_hz: f32, sr: f32) -> f32 {
    let (b0, b1, a1) = if ear_right { params.shadow_r } else { params.shadow_l };
    let w = 2.0 * PI * freq_hz / sr;
    let (nr, ni) = (b0 + b1 * w.cos(), -b1 * w.sin());
    let (dr, di) = (1.0 + a1 * w.cos(), -a1 * w.sin());
    let mag = ((nr * nr + ni * ni) / (dr * dr + di * di)).sqrt();
    20.0 * mag.max(1e-9).log10()
}

/// Half-angle helper kept public for tools that preview cones.
pub fn cone_half_angles(cone: &Cone) -> (f32, f32) {
    (cone.inner_deg * 0.5, cone.outer_deg * 0.5)
}

#[allow(dead_code)]
const _: f32 = FRAC_PI_2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff_curves_are_monotonic_and_hit_endpoints() {
        for curve in [
            FalloffCurve::Linear,
            FalloffCurve::Logarithmic,
            FalloffCurve::Inverse,
            FalloffCurve::InverseSquare,
            FalloffCurve::NaturalSound,
        ] {
            let p = AttenuationProfile { curve, ..AttenuationProfile::new(2.0, 40.0) };
            assert!((p.gain(1.0) - 1.0).abs() < 1e-5, "{curve:?} inside min");
            assert_eq!(p.gain(40.0), 0.0, "{curve:?} at max");
            let mut prev = 1.0;
            for i in 0..80 {
                let g = p.gain(2.0 + i as f32 * 0.5);
                assert!(g <= prev + 1e-5, "{curve:?} not monotonic at {i}");
                prev = g;
            }
        }
        let inv = AttenuationProfile { curve: FalloffCurve::Inverse, ..AttenuationProfile::new(1.0, 100.0) };
        let sq = AttenuationProfile { curve: FalloffCurve::InverseSquare, ..AttenuationProfile::new(1.0, 100.0) };
        assert!(sq.gain(10.0) < inv.gain(10.0) * 0.2);
        let custom = AttenuationProfile {
            curve: FalloffCurve::Custom,
            custom: CustomCurve::from_points(&[(0.0, 1.0), (0.5, 0.2), (1.0, 0.0)]),
            ..AttenuationProfile::new(0.0, 10.0)
        };
        assert!((custom.gain(5.1) - 0.2).abs() < 0.03);
    }

    #[test]
    fn air_absorption_darkens_with_distance() {
        assert_eq!(air_absorption_cutoff(0.5, 1.0), 20_000.0);
        let near = air_absorption_cutoff(10.0, 1.0);
        let far = air_absorption_cutoff(200.0, 1.0);
        assert!(far < near && near < 20_000.0, "near {near} far {far}");
        assert!(air_absorption_cutoff(100.0, 2.0) < air_absorption_cutoff(100.0, 1.0));
    }

    #[test]
    fn cone_attenuates_behind_the_source() {
        let p = AttenuationProfile {
            cone: Some(Cone { inner_deg: 60.0, outer_deg: 360.0, outer_gain_db: -18.0, outer_lowpass_hz: 2_000.0 }),
            ..AttenuationProfile::default()
        };
        let (front, lp_front) = p.cone_response(Vec3::Z, Vec3::Z);
        let (back, lp_back) = p.cone_response(Vec3::Z, -Vec3::Z);
        assert_eq!((front, lp_front), (1.0, 0.0));
        assert!((back - db_lin(-18.0)).abs() < 1e-3 && (lp_back - 2000.0).abs() < 5.0);
        let (side, _) = p.cone_response(Vec3::Z, Vec3::X);
        assert!(side < 1.0 && side > back);
    }

    #[test]
    fn doppler_raises_pitch_when_approaching_and_matches_physics() {
        let r = doppler_ratio(Vec3::ZERO, Vec3::ZERO, Vec3::new(100.0, 0.0, 0.0), Vec3::new(-34.3, 0.0, 0.0), 1.0);
        assert!((r - 343.0 / (343.0 - 34.3)).abs() < 1e-3, "approach {r}");
        let away = doppler_ratio(Vec3::ZERO, Vec3::ZERO, Vec3::new(100.0, 0.0, 0.0), Vec3::new(34.3, 0.0, 0.0), 1.0);
        assert!(away < 1.0);
        let l_moving = doppler_ratio(Vec3::ZERO, Vec3::new(34.3, 0.0, 0.0), Vec3::new(100.0, 0.0, 0.0), Vec3::ZERO, 1.0);
        assert!(l_moving > 1.0);
        assert_eq!(doppler_ratio(Vec3::ZERO, Vec3::X, Vec3::Y * 50.0, Vec3::Z, 0.0), 1.0);
    }

    #[test]
    fn binaural_itd_and_ild_follow_head_model() {
        let sr = 48_000.0;
        let right = BinauralParams::from_direction(Vec3::X, sr);
        // Source at 90 deg right: left (far) ear delayed by ~0.66 ms (Woodworth: a/c*(pi/2+1))
        let expect = HEAD_RADIUS_M / SPEED_OF_SOUND * (FRAC_PI_2 + 1.0) * sr;
        assert!((right.delay_l - expect).abs() < 0.5, "itd {} vs {}", right.delay_l, expect);
        assert_eq!(right.delay_r, 0.0);
        let front = BinauralParams::from_direction(Vec3::Z, sr);
        assert!(front.delay_l.abs() < 1e-3 && front.delay_r.abs() < 1e-3);
        // Head shadow: near (right) ear boosted, far (left) ear attenuated at high frequencies
        let near = head_shadow_gain_db(&right, true, 6_000.0, sr);
        let far = head_shadow_gain_db(&right, false, 6_000.0, sr);
        assert!(near > 3.0, "near ear {near}");
        assert!(far < -8.0, "far ear {far}");
        assert!((near - far) > 12.0);
        // Low frequencies are nearly unaffected (diffraction)
        assert!(head_shadow_gain_db(&right, false, 100.0, sr).abs() < 1.5);
    }

    #[test]
    fn binaural_render_puts_energy_on_the_correct_ear_with_a_delay() {
        let sr = 48_000.0;
        let params = BinauralParams::from_direction(Vec3::new(0.9, 0.0, 0.43).normalize(), sr);
        let mut b = Binaural::new();
        let n = 512;
        let input: Vec<f32> = (0..n).map(|i| if i == 8 { 1.0 } else { 0.0 }).collect();
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        b.process(&input, &params, 1.0, 1.0, &mut l, &mut r);
        let (el, er): (f32, f32) = (l.iter().map(|v| v * v).sum(), r.iter().map(|v| v * v).sum());
        assert!(er > el * 2.0, "right ear energy {er} left {el}");
        let peak_l = l.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0;
        let peak_r = r.iter().enumerate().fold((0, 0.0f32), |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m }).0;
        assert!(peak_l > peak_r, "far (left) ear arrives later: {peak_l} vs {peak_r}");
    }
}
