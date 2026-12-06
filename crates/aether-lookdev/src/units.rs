//! Physically based photometric units, conversions, and Planckian colour temperature maths.
//!
//! Conventions follow ISO 2720:1974 and Lagarde & de Rousiers,
//! *"Moving Frostbite to Physically Based Rendering 3.0"* (SIGGRAPH 2014):
//! - Directional / sky irradiance uses **lux** (`lm/m²`).
//! - Area / emissive / sky dome radiance uses **nits** (`cd/m²`).
//! - Point / spot emitters use **lumens** (`lm`) or **candelas** (`cd = lm/sr`).
//! - Exposure uses **EV100** calibrated at ISO 100 with reflected-light constant `K = 12.5`
//!   and Frostbite saturation headroom factor `1.2` (`L_max = 1.2 * 2^EV100`).

use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// ISO 2720 reflected-light meter calibration constant (Canon / Nikon / Sekonic / Frostbite / UE / Unity HDRP).
pub const CALIBRATION_K_REFLECTED: f64 = 12.5;

/// ISO 2720 incident-light meter calibration constant (flat-receptor lux meter, Sekonic / Frostbite).
pub const CALIBRATION_C_INCIDENT: f64 = 250.0;

/// Frostbite saturation-based speed headroom constant (`78 / (q * S)` with `q = 0.65`, `S = 100` -> `1.2`).
pub const FROSTBITE_SATURATION_HEADROOM: f64 = 1.2;

/// Minimum physically plausible blackbody colour temperature supported by the validator (K).
pub const KELVIN_MIN_PHYSICAL: f64 = 1_000.0;

/// Maximum physically plausible sky/light colour temperature supported by the validator (K).
pub const KELVIN_MAX_PHYSICAL: f64 = 40_000.0;

/// Reference physical illuminance benchmarks (lux).
pub mod reference_lux {
    /// Direct clear solar noon illuminance at sea level (Frostbite / CIE).
    pub const DIRECT_SUN_NOON: f64 = 105_000.0;
    /// Clear sky dome diffuse illuminance at noon.
    pub const CLEAR_SKY_NOON: f64 = 22_000.0;
    /// Overcast sky diffuse illuminance.
    pub const OVERCAST_DAY: f64 = 18_000.0;
    /// Golden hour direct sun illuminance (10 deg elevation).
    pub const GOLDEN_HOUR_SUN: f64 = 22_000.0;
    /// Civil twilight / dusk sky illuminance.
    pub const CIVIL_TWILIGHT: f64 = 450.0;
    /// Typical brightly lit interior office / studio work plane.
    pub const OFFICE_INTERIOR: f64 = 500.0;
    /// Clear full moon direct illuminance.
    pub const FULL_MOON: f64 = 0.30;
    /// Moonless starlight / airglow illuminance.
    pub const STARLIGHT: f64 = 0.002;
}

/// Exposure value normalized to ISO 100 (`EV100 = log2(N² / t)`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ev100(pub f64);

/// Illuminance in lux (`lm/m²`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lux(pub f64);

/// Luminance in nits (`cd/m²`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Nits(pub f64);

/// Luminous flux in lumens (`lm`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Lumens(pub f64);

/// Luminous intensity in candelas (`cd = lm/sr`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Candela(pub f64);

/// Correlated colour temperature in Kelvin (`K`).
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Kelvin(pub f64);

/// Tagged photometric intensity value carried on studio / local lights.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "unit", content = "value", rename_all = "snake_case")]
pub enum LightIntensity {
    /// Directional illuminance at the lit surface (`lm/m²`).
    Lux(f64),
    /// Total luminous flux emitted by a point or spot fixture (`lm`).
    Lumens(f64),
    /// Luminous intensity per steradian (`cd = lm/sr`).
    Candelas(f64),
    /// Surface luminance of an area emitter (`cd/m²`).
    Nits(f64),
}

impl LightIntensity {
    /// Raw numeric value regardless of unit.
    pub fn raw(self) -> f64 {
        match self {
            Self::Lux(v) | Self::Lumens(v) | Self::Candelas(v) | Self::Nits(v) => v,
        }
    }

    /// Human-readable unit symbol.
    pub fn unit_name(self) -> &'static str {
        match self {
            Self::Lux(_) => "lux",
            Self::Lumens(_) => "lumens",
            Self::Candelas(_) => "candelas",
            Self::Nits(_) => "nits",
        }
    }
}

/// Convert isotropic point-light luminous power (`lm`) to luminous intensity (`cd`).
///
/// `I = Phi / (4 * pi)`.
pub fn lumens_to_candelas_isotropic(lumens: f64) -> f64 {
    lumens / (4.0 * PI)
}

/// Convert uniform-cone spotlight luminous power (`lm`) to luminous intensity (`cd`).
///
/// `I = Phi / (2 * pi * (1 - cos(theta)))` where `outer_half_angle_rad` is the outer cone half-angle.
/// Falls back to isotropic `4*pi` if `outer_half_angle_rad >= pi`.
pub fn lumens_to_candelas_spot(lumens: f64, outer_half_angle_rad: f64) -> f64 {
    let clamped = outer_half_angle_rad.clamp(1.0e-4, PI);
    let solid_angle = 2.0 * PI * (1.0 - clamped.cos());
    lumens / solid_angle.max(1.0e-8)
}

/// Inverse-square point/spot illuminance (`lux`) at distance `distance_m` from a source of `candelas` (`cd`).
///
/// `E = I / d²`. Clamps minimum distance to `1e-3 m` to avoid division by zero.
pub fn candelas_to_lux_at_distance(candelas: f64, distance_m: f64) -> f64 {
    let d = distance_m.max(1.0e-3);
    candelas / (d * d)
}

/// Approximate illuminance (`lux`) on a receiver facing a rectangular area emitter of luminance `nits`
/// and dimensions `width_m x height_m` at distance `distance_m` (small-angle / disk-equivalent solid angle).
///
/// Uses exact on-axis disk solid angle `Omega = 2 * pi * (1 - d / sqrt(d² + A/pi))` so near-field
/// area lights never blow up past `pi * nits`.
pub fn area_nits_to_lux_at_distance(nits: f64, area_m2: f64, distance_m: f64) -> f64 {
    if nits <= 0.0 || area_m2 <= 0.0 {
        return 0.0;
    }
    let d = distance_m.max(1.0e-3);
    let r2 = area_m2 / PI;
    // Projected solid angle of an on-axis disk of radius r at distance d is `pi * r² / (d² + r²)`.
    let projected_solid_angle = PI * r2 / (d * d + r2);
    nits * projected_solid_angle
}

/// Reflected luminance (`nits = cd/m²`) of a Lambertian diffuse surface with reflectance `rho` (`[0, 1]`)
/// receiving illuminance `lux` (`lm/m²`).
///
/// `L = E * rho / pi`.
pub fn lux_on_lambertian_to_nits(lux: f64, diffuse_reflectance: f64) -> f64 {
    lux * diffuse_reflectance / PI
}

/// Compute `EV100` from physical camera settings (aperture f-number `N`, shutter time `t` in seconds,
/// sensor sensitivity `iso`).
///
/// `EV100 = log2((N² / t) * (100 / ISO))`.
pub fn ev100_from_camera(aperture_fstop: f64, shutter_speed_s: f64, iso: f64) -> f64 {
    let ratio = (aperture_fstop * aperture_fstop / shutter_speed_s) * (100.0 / iso);
    ratio.log2()
}

/// Compute `EV100` from average scene luminance `nits` (`cd/m²`) and reflected meter constant `K`
/// (default [`CALIBRATION_K_REFLECTED`] = `12.5`).
///
/// `EV100 = log2(L * 100 / K)`.
pub fn ev100_from_luminance(nits: f64, calibration_k: f64) -> f64 {
    (nits * (100.0 / calibration_k)).log2()
}

/// Inverse of [`ev100_from_luminance`]: middle-grey scene luminance (`nits`) corresponding to `ev100`.
///
/// `L = 2^EV100 * (K / 100)`.
pub fn luminance_from_ev100(ev100: f64, calibration_k: f64) -> f64 {
    ev100.exp2() * (calibration_k / 100.0)
}

/// Compute `EV100` from incident illuminance `lux` using ISO 2720 incident calibration constant `C`
/// (default [`CALIBRATION_C_INCIDENT`] = `250.0`).
///
/// `EV100 = log2(E * 100 / C)`.
pub fn ev100_from_illuminance(lux: f64, calibration_c: f64) -> f64 {
    (lux * (100.0 / calibration_c)).log2()
}

/// Frostbite / Unreal maximum unclipped scene luminance `H = L_max` (`cd/m²`) for a given `EV100`.
///
/// `L_max = 1.2 * 2^EV100`.
pub fn max_luminance_from_ev100(ev100: f64) -> f64 {
    FROSTBITE_SATURATION_HEADROOM * ev100.exp2()
}

/// Linear pre-tonemap exposure scale factor `1 / L_max = 1 / (1.2 * 2^EV100)`.
///
/// Multiplying scene luminance (in nits) by this factor maps a calibrated 18% grey target at `EV100`
/// to approximately `0.104` linear (with `K = 12.5`, `12.5 / (100 * 1.2) = 0.104167`), leaving ~3.26
/// stops of diffuse+specular headroom before `1.0`.
pub fn exposure_multiplier_from_ev100(ev100: f64) -> f64 {
    1.0 / max_luminance_from_ev100(ev100)
}

/// Convert a correlated colour temperature in Kelvin (`1667..=25000` K exact chromaticity;
/// smoothly clamped outside that domain) to normalized **linear Rec.709 / sRGB** chromaticity RGB.
///
/// Follows CIE 15:2004 / Unreal Engine / Frostbite practice:
/// - `1667..=4000 K`: Kang et al. (2002) Planckian blackbody locus (candles, tungsten, sunrise).
/// - `4000..=25000 K`: CIE D-series daylight illuminant locus (blended smoothly over `4000..=4500 K`),
///   so `6504 K` (CIE D65) maps cleanly to neutral white `[1.0, 1.0, 1.0]`.
///
/// Output is normalized by maximum channel so multiplying by a photometric lux/nits scalar preserves peak energy.
pub fn kelvin_to_linear_srgb(kelvin: f64) -> [f64; 3] {
    let t = kelvin.clamp(1667.0, 25_000.0);
    let inv_t = 1.0 / t;
    let inv_t2 = inv_t * inv_t;
    let inv_t3 = inv_t2 * inv_t;

    let planckian_xy = |temp: f64| -> (f64, f64) {
        let it = 1.0 / temp;
        let it2 = it * it;
        let it3 = it2 * it;
        let x = if temp <= 4000.0 {
            -0.2661239e9 * it3 - 0.2343589e6 * it2 + 0.8776956e3 * it + 0.179910
        } else {
            -3.0258469e9 * it3 + 2.1070379e6 * it2 + 0.2226347e3 * it + 0.240390
        };
        let x2 = x * x;
        let x3 = x2 * x;
        let y = if temp <= 2222.0 {
            -1.1063814 * x3 - 1.34811020 * x2 + 2.18555832 * x - 0.20219683
        } else if temp <= 4000.0 {
            -0.9549476 * x3 - 1.37418593 * x2 + 2.09137015 * x - 0.16748867
        } else {
            3.0817580 * x3 - 5.87338670 * x2 + 3.75112997 * x - 0.37001483
        };
        (x, y)
    };

    let daylight_xy = || -> (f64, f64) {
        let x = if t <= 7000.0 {
            -4.6070e9 * inv_t3 + 2.9678e6 * inv_t2 + 0.09911e3 * inv_t + 0.244063
        } else {
            -2.0064e9 * inv_t3 + 1.9018e6 * inv_t2 + 0.24748e3 * inv_t + 0.237040
        };
        let y = -3.000 * x * x + 2.870 * x - 0.275;
        (x, y)
    };

    let (xc, yc) = if t <= 4000.0 {
        planckian_xy(t)
    } else if t < 4500.0 {
        let w = (t - 4000.0) / 500.0;
        let (px, py) = planckian_xy(t);
        let (dx, dy) = daylight_xy();
        (px + (dx - px) * w, py + (dy - py) * w)
    } else {
        daylight_xy()
    };

    // Convert CIE xyY (Y = 1) -> CIE XYZ.
    let big_y = 1.0;
    let big_x = (big_y / yc) * xc;
    let big_z = (big_y / yc) * (1.0 - xc - yc);

    // CIE XYZ (D65) -> Linear sRGB / Rec.709.
    let r = (3.2409699419045213 * big_x - 1.5373831775700935 * big_y - 0.4986107602930033 * big_z)
        .max(0.0);
    let g = (-0.9692436362808798 * big_x + 1.8759675015077206 * big_y + 0.0415550574071756 * big_z)
        .max(0.0);
    let b = (0.0556300796969936 * big_x - 0.2039769588889766 * big_y + 1.0569715142428786 * big_z)
        .max(0.0);

    let peak = r.max(g).max(b).max(1.0e-12);
    [r / peak, g / peak, b / peak]
}
