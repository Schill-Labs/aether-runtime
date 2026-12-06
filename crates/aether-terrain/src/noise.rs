//! Deterministic PRNG, spatial hashing, quintic gradient noise, fBm, and Musgrave ridged multifractals.
//!
//! All noise functions operate on 64-bit world coordinates so multi-tile terrains generated
//! independently align bit-identically across tile boundaries with no f32 precision drift.

use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_1_SQRT_2, SQRT_2};

/// SplitMix64 mixing function (Steele, Lea, Flood 2014).
#[inline]
pub const fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = x;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// Deterministic 2D integer lattice hash.
#[inline]
pub const fn hash_2d(ix: i64, iz: i64, seed: u64) -> u64 {
    let hx = (ix as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let hz = (iz as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    splitmix64(seed ^ hx ^ hz.rotate_left(29))
}

/// Deterministic 3D integer hash (e.g. cell coord + attempt index).
#[inline]
pub const fn hash_3d(a: i64, b: i64, c: u64, seed: u64) -> u64 {
    let ha = (a as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let hb = (b as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let hc = c.wrapping_mul(0x94d0_49bb_1331_11eb);
    splitmix64(seed ^ ha ^ hb.rotate_left(21) ^ hc.rotate_left(43))
}

/// Stable FNV-1a 64-bit hash for deriving deterministic salts from species/layer names.
#[inline]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Deterministic SplitMix64 PRNG with exact IEEE-754 uniform float conversions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rng64 {
    state: u64,
}

impl Rng64 {
    /// Create a new generator from a 64-bit seed.
    #[inline]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    /// Advance state and return the next 64-bit pseudorandom word.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform `f32` in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f32(&mut self) -> f32 {
        ((self.next_u64() >> 40) as f32) * (1.0 / 16_777_216.0)
    }

    /// Uniform `f64` in `[0.0, 1.0)`.
    #[inline]
    pub fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Uniform `f32` in `[min, max]`.
    #[inline]
    pub fn range_f32(&mut self, min: f32, max: f32) -> f32 {
        if (max - min).abs() <= f32::EPSILON {
            min
        } else {
            min + (max - min) * self.next_f32()
        }
    }

    /// Uniform `f64` in `[min, max]`.
    #[inline]
    pub fn range_f64(&mut self, min: f64, max: f64) -> f64 {
        if (max - min).abs() <= f64::EPSILON {
            min
        } else {
            min + (max - min) * self.next_f64()
        }
    }
}

/// 16 precomputed evenly-spaced unit circle gradient vectors (no runtime trig).
const GRADIENTS_16: [(f64, f64); 16] = [
    (1.0, 0.0),
    (0.923_879_532_511_286_7, 0.382_683_432_365_089_8),
    (FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (0.382_683_432_365_089_84, 0.923_879_532_511_286_7),
    (0.0, 1.0),
    (-0.382_683_432_365_089_7, 0.923_879_532_511_286_7),
    (-FRAC_1_SQRT_2, FRAC_1_SQRT_2),
    (-0.923_879_532_511_286_7, 0.382_683_432_365_089_9),
    (-1.0, 0.0),
    (-0.923_879_532_511_286_8, -0.382_683_432_365_089_67),
    (-FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (-0.382_683_432_365_089_95, -0.923_879_532_511_286_7),
    (0.0, -1.0),
    (0.382_683_432_365_089_6, -0.923_879_532_511_286_8),
    (FRAC_1_SQRT_2, -FRAC_1_SQRT_2),
    (0.923_879_532_511_286_6, -0.382_683_432_365_090_06),
];

#[inline]
fn fade_quintic(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// 2D C2-continuous quintic gradient noise in `[-1.0, 1.0]`.
pub fn gradient_noise_2d(x: f64, z: f64, seed: u64) -> f64 {
    let x0 = x.floor() as i64;
    let z0 = z.floor() as i64;
    let fx = x - x0 as f64;
    let fz = z - z0 as f64;
    let u = fade_quintic(fx);
    let v = fade_quintic(fz);

    let grad_dot = |ix: i64, iz: i64, dx: f64, dz: f64| -> f64 {
        let g = GRADIENTS_16[(hash_2d(ix, iz, seed) & 15) as usize];
        g.0 * dx + g.1 * dz
    };

    let n00 = grad_dot(x0, z0, fx, fz);
    let n10 = grad_dot(x0 + 1, z0, fx - 1.0, fz);
    let n01 = grad_dot(x0, z0 + 1, fx, fz - 1.0);
    let n11 = grad_dot(x0 + 1, z0 + 1, fx - 1.0, fz - 1.0);

    let nx0 = n00 + (n10 - n00) * u;
    let nx1 = n01 + (n11 - n01) * u;
    ((nx0 + (nx1 - nx0) * v) * SQRT_2).clamp(-1.0, 1.0)
}

/// Fractional Brownian Motion (fBm) noise parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FbmConfig {
    /// Deterministic noise seed.
    pub seed: u64,
    /// Base frequency in cycles per meter.
    pub frequency: f64,
    /// Number of summed octaves (`1..=16`).
    pub octaves: u32,
    /// Frequency multiplier per octave (typically `2.0`).
    pub lacunarity: f64,
    /// Amplitude multiplier per octave (typically `0.5`).
    pub persistence: f64,
    /// Optional domain warp displacement strength in meters (`0.0` disables warping).
    pub warp_strength_m: f64,
    /// Frequency of the domain warp field in cycles per meter.
    pub warp_frequency: f64,
}

impl Default for FbmConfig {
    fn default() -> Self {
        Self {
            seed: 1337,
            frequency: 0.0025,
            octaves: 6,
            lacunarity: 2.02,
            persistence: 0.5,
            warp_strength_m: 0.0,
            warp_frequency: 0.0015,
        }
    }
}

/// Sample normalized fBm noise in `[0.0, 1.0]` at world `(x, z)`.
pub fn fbm_2d(x: f64, z: f64, cfg: &FbmConfig) -> f64 {
    let octaves = cfg.octaves.clamp(1, 16);
    let (mut sx, mut sz) = (x, z);
    if cfg.warp_strength_m.abs() > 0.0 && cfg.warp_frequency > 0.0 {
        let wx = gradient_noise_2d(
            x * cfg.warp_frequency,
            z * cfg.warp_frequency,
            splitmix64(cfg.seed ^ 0xA11C_E001),
        );
        let wz = gradient_noise_2d(
            x * cfg.warp_frequency + 37.3,
            z * cfg.warp_frequency - 19.7,
            splitmix64(cfg.seed ^ 0xA11C_E002),
        );
        sx += wx * cfg.warp_strength_m;
        sz += wz * cfg.warp_strength_m;
    }

    let mut freq = cfg.frequency.max(1e-9);
    let mut amp = 1.0f64;
    let mut sum = 0.0f64;
    let mut norm = 0.0f64;

    for oct in 0..octaves {
        let oct_seed = splitmix64(cfg.seed ^ u64::from(oct).wrapping_mul(0x517c_c1b7_2722_0a95));
        sum += gradient_noise_2d(sx * freq, sz * freq, oct_seed) * amp;
        norm += amp;
        freq *= cfg.lacunarity;
        amp *= cfg.persistence;
    }

    if norm > 0.0 {
        (0.5 + 0.5 * (sum / norm)).clamp(0.0, 1.0)
    } else {
        0.5
    }
}

/// Musgrave (1993) ridged multifractal noise parameters for sharp alpine ranges.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RidgedConfig {
    /// Deterministic noise seed.
    pub seed: u64,
    /// Base frequency in cycles per meter.
    pub frequency: f64,
    /// Number of octaves (`1..=16`).
    pub octaves: u32,
    /// Frequency multiplier per octave.
    pub lacunarity: f64,
    /// Amplitude multiplier per octave.
    pub persistence: f64,
    /// Ridge inversion offset (typically `1.0`).
    pub ridge_offset: f64,
    /// Octave feedback weight gain (typically `2.0`).
    pub gain: f64,
}

impl Default for RidgedConfig {
    fn default() -> Self {
        Self {
            seed: 4242,
            frequency: 0.003,
            octaves: 5,
            lacunarity: 2.05,
            persistence: 0.5,
            ridge_offset: 1.0,
            gain: 2.0,
        }
    }
}

/// Sample normalized Musgrave ridged multifractal noise in `[0.0, 1.0]` at world `(x, z)`.
pub fn ridged_multifractal_2d(x: f64, z: f64, cfg: &RidgedConfig) -> f64 {
    let octaves = cfg.octaves.clamp(1, 16);
    let mut freq = cfg.frequency.max(1e-9);
    let mut amp = 1.0f64;
    let mut weight = 1.0f64;
    let mut sum = 0.0f64;
    let mut norm = 0.0f64;
    let max_ridge = (cfg.ridge_offset.max(0.1)).powi(2);

    for oct in 0..octaves {
        let oct_seed = splitmix64(cfg.seed ^ u64::from(oct).wrapping_mul(0x94d0_49bb_1331_11eb));
        let n = gradient_noise_2d(x * freq, z * freq, oct_seed);
        let mut signal = (cfg.ridge_offset - n.abs()).max(0.0);
        signal *= signal;
        signal /= max_ridge;
        signal *= weight;
        weight = (signal * cfg.gain).clamp(0.0, 1.0);
        sum += signal * amp;
        norm += amp;
        freq *= cfg.lacunarity;
        amp *= cfg.persistence;
    }

    if norm > 0.0 {
        (sum / norm).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// Combined procedural alpine/valley terrain synthesis parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProceduralTerrainConfig {
    /// Master deterministic seed.
    pub seed: u64,
    /// Continental rolling fBm configuration.
    pub base_fbm: FbmConfig,
    /// Alpine ridge multifractal configuration.
    pub ridges: RidgedConfig,
    /// Blend weight of ridged multifractal (`0.0` = pure fBm, `1.0` = pure ridges).
    pub ridge_weight: f32,
    /// Exponent applied to normalized elevation (`> 1.0` widens valleys and sharpens peaks).
    pub elevation_power: f32,
}

impl Default for ProceduralTerrainConfig {
    fn default() -> Self {
        Self::with_seed(2026)
    }
}

impl ProceduralTerrainConfig {
    /// Build a balanced procedural alpine-and-meadow generator derived from one master seed.
    pub fn with_seed(seed: u64) -> Self {
        Self {
            seed,
            base_fbm: FbmConfig {
                seed: splitmix64(seed ^ 0x1111_2222_3333_4444),
                frequency: 0.0022,
                octaves: 6,
                lacunarity: 2.03,
                persistence: 0.5,
                warp_strength_m: 35.0,
                warp_frequency: 0.0018,
            },
            ridges: RidgedConfig {
                seed: splitmix64(seed ^ 0x5555_6666_7777_8888),
                frequency: 0.0028,
                octaves: 5,
                lacunarity: 2.07,
                persistence: 0.48,
                ridge_offset: 1.0,
                gain: 2.0,
            },
            ridge_weight: 0.52,
            elevation_power: 1.35,
        }
    }

    /// Evaluate normalized terrain height in `[0.0, 1.0]` at world `(x, z)`.
    pub fn sample_normalized(&self, x: f64, z: f64) -> f32 {
        let base = fbm_2d(x, z, &self.base_fbm) as f32;
        let ridge = ridged_multifractal_2d(x, z, &self.ridges) as f32;
        let rw = self.ridge_weight.clamp(0.0, 1.0);
        // Modulate ridge amplitude slightly by continental height so lowlands stay gentle.
        let blended = base * (1.0 - rw) + ridge * rw * (0.35 + 0.65 * base);
        let p = self.elevation_power.max(0.1);
        blended.clamp(0.0, 1.0).powf(p)
    }
}
