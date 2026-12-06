//! Tonemap operator definitions and exact CPU reference implementations.
//!
//! Supported operators:
//! - [`TonemapOperator::AcesFitted`] — Stephen Hill's ACES 1.x RRT + ODT polynomial fit (`ACESInputMat` -> `RRTAndODTFit` -> `ACESOutputMat`).
//! - [`TonemapOperator::AcesNarkowicz`] — Krzysztof Narkowicz fast ACES filmic approximation (matches `aether-render/src/post.rs`).
//! - [`TonemapOperator::Agx`] — Troy Sobotka AgX display transform with configurable punch (matches `aether-render/src/cinema_post.rs`).
//! - [`TonemapOperator::KhronosPbrNeutral`] — Official Khronos Group PBR Neutral tone mapper (zero hue shift for look-dev / asset verification).
//! - [`TonemapOperator::FilmicHable`] — John Hable / Uncharted 2 rational S-curve filmic operator.

use crate::color::{
    linear_to_srgb, linear_to_srgb_rgb, luminance_rec709, mul_mat3_vec3, srgb_to_linear,
};
use serde::{Deserialize, Serialize};

/// Supported display tone-mapping operators.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TonemapOperator {
    /// Stephen Hill ACES 1.x RRT + ODT fitted transform (Rec.709 -> AP1 -> curve -> Rec.709 linear).
    AcesFitted,
    /// Krzysztof Narkowicz fast ACES filmic curve (used in `aether-render/src/post.rs` sky/aerial pass).
    AcesNarkowicz,
    /// Troy Sobotka AgX display transform (Blender 4+ / Godot 4.3+ / Aether `cinema_post.rs`).
    Agx,
    /// Khronos Group PBR Neutral tone mapper (hue-preserving look-dev / glTF standard).
    KhronosPbrNeutral,
    /// John Hable (Uncharted 2) filmic rational S-curve.
    FilmicHable,
}

/// Parameters for the Hable / Uncharted 2 filmic rational S-curve.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HableFilmicParams {
    /// Shoulder strength (`0.15` Uncharted 2 default).
    pub shoulder_strength_a: f64,
    /// Linear strength (`0.50`).
    pub linear_strength_b: f64,
    /// Linear angle (`0.10`).
    pub linear_angle_c: f64,
    /// Toe strength (`0.20`).
    pub toe_strength_d: f64,
    /// Toe numerator (`0.02`).
    pub toe_numerator_e: f64,
    /// Toe denominator (`0.30`).
    pub toe_denominator_f: f64,
    /// Linear white point `W` (`11.2`).
    pub linear_white_w: f64,
    /// Pre-curve exposure bias (`2.0`).
    pub exposure_bias: f64,
}

impl Default for HableFilmicParams {
    fn default() -> Self {
        Self {
            shoulder_strength_a: 0.15,
            linear_strength_b: 0.50,
            linear_angle_c: 0.10,
            toe_strength_d: 0.20,
            toe_numerator_e: 0.02,
            toe_denominator_f: 0.30,
            linear_white_w: 11.2,
            exposure_bias: 2.0,
        }
    }
}

/// Complete tonemapper configuration carried in a look-dev preset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TonemapConfig {
    /// Active tone-mapping operator.
    pub operator: TonemapOperator,
    /// AgX contrast/saturation look exponent (`1.0` = AgX Base, `1.12` = AgX Punchy as in `cinema_post.rs`).
    pub agx_punch: f64,
    /// Hable / Uncharted 2 curve parameters (used when `operator == FilmicHable`).
    pub hable: HableFilmicParams,
}

impl TonemapConfig {
    /// Neutral calibration tonemapper (`KhronosPbrNeutral`).
    pub fn khronos_neutral() -> Self {
        Self {
            operator: TonemapOperator::KhronosPbrNeutral,
            agx_punch: 1.0,
            hable: HableFilmicParams::default(),
        }
    }

    /// AgX Base (`punch = 1.0`) or Punchy (`punch = 1.12`).
    pub fn agx(punch: f64) -> Self {
        Self {
            operator: TonemapOperator::Agx,
            agx_punch: punch,
            hable: HableFilmicParams::default(),
        }
    }

    /// Stephen Hill ACES Fitted.
    pub fn aces_fitted() -> Self {
        Self {
            operator: TonemapOperator::AcesFitted,
            agx_punch: 1.0,
            hable: HableFilmicParams::default(),
        }
    }

    /// Hable / Uncharted 2 filmic with canonical defaults.
    pub fn filmic_hable() -> Self {
        Self {
            operator: TonemapOperator::FilmicHable,
            agx_punch: 1.0,
            hable: HableFilmicParams::default(),
        }
    }
}

impl Default for TonemapConfig {
    fn default() -> Self {
        Self::agx(1.12)
    }
}

// ============================================================================
// 1. Stephen Hill ACES 1.x Fitted (RRT + ODT)
// ============================================================================

/// sRGB / Rec.709 -> XYZ -> D65_to_D60 -> AP1 -> RRT_SAT (Stephen Hill).
pub const ACES_INPUT_MAT: [[f64; 3]; 3] = [
    [0.59719, 0.35458, 0.04823],
    [0.07600, 0.90834, 0.01566],
    [0.02840, 0.13383, 0.83777],
];

/// ODT_SAT -> AP1 -> D60_to_D65 -> XYZ -> sRGB / Rec.709 (Stephen Hill).
pub const ACES_OUTPUT_MAT: [[f64; 3]; 3] = [
    [1.60475, -0.53108, -0.07367],
    [-0.10208, 1.10813, -0.00605],
    [-0.00327, -0.07276, 1.07602],
];

fn rrt_and_odt_fit_channel(v: f64) -> f64 {
    let a = v * (v + 0.0245786) - 0.000090537;
    let b = v * (0.983729 * v + 0.4329510) + 0.238081;
    a / b
}

/// Stephen Hill ACES 1.x fitted tonemapper: linear Rec.709 HDR -> linear Rec.709 `[0, 1]`.
pub fn tonemap_aces_fitted(hdr_linear: [f64; 3]) -> [f64; 3] {
    let clamped = [
        hdr_linear[0].max(0.0),
        hdr_linear[1].max(0.0),
        hdr_linear[2].max(0.0),
    ];
    let ap1 = mul_mat3_vec3(ACES_INPUT_MAT, clamped);
    let curved = [
        rrt_and_odt_fit_channel(ap1[0]),
        rrt_and_odt_fit_channel(ap1[1]),
        rrt_and_odt_fit_channel(ap1[2]),
    ];
    let out = mul_mat3_vec3(ACES_OUTPUT_MAT, curved);
    [
        out[0].clamp(0.0, 1.0),
        out[1].clamp(0.0, 1.0),
        out[2].clamp(0.0, 1.0),
    ]
}

// ============================================================================
// 2. Krzysztof Narkowicz Fast ACES Filmic (matches aether-render/src/post.rs)
// ============================================================================

/// Krzysztof Narkowicz fast ACES filmic approximation: linear Rec.709 HDR -> linear `[0, 1]`.
///
/// Exact CPU mirror of `crates/aether-render/src/post.rs::aces_tonemap`.
pub fn tonemap_aces_narkowicz(hdr_linear: [f64; 3]) -> [f64; 3] {
    let map = |x: f64| {
        let c = x.max(0.0);
        ((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14)).clamp(0.0, 1.0)
    };
    [map(hdr_linear[0]), map(hdr_linear[1]), map(hdr_linear[2])]
}

// ============================================================================
// 3. Troy Sobotka AgX (matches aether-render/src/cinema_post.rs)
// ============================================================================

// WGSL mat3x3 is column-major; transposed here to standard row-major form so M * v is identical.
const AGX_INSET_MAT: [[f64; 3]; 3] = [
    [0.842479062253094, 0.0784335999999992, 0.0792237451477643],
    [0.0423282422610123, 0.878468636469772, 0.0791661274605434],
    [0.0423756549057051, 0.0784336, 0.879142973793104],
];

const AGX_OUTSET_MAT: [[f64; 3]; 3] = [
    [1.19687900512017, -0.0980208811401368, -0.0990297440797205],
    [-0.0528968517574562, 1.15190312990417, -0.0989611768448433],
    [-0.0529716355144438, -0.0980434501171241, 1.15107367264116],
];

const AGX_MIN_EV: f64 = -12.47393;
const AGX_MAX_EV: f64 = 4.026069;

fn agx_default_contrast_approx(x: f64) -> f64 {
    let x2 = x * x;
    let x4 = x2 * x2;
    15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
        - 0.00232
}

/// Troy Sobotka AgX display transform: linear Rec.709 HDR -> **display-encoded sRGB-like `[0, 1]`**.
///
/// Exact CPU mirror of `crates/aether-render/src/cinema_post.rs::agx_tonemap`.
/// `punch` is clamped to `[0.90, 1.12]` (`1.0` = neutral AgX Base, `1.12` = AgX Punchy).
pub fn tonemap_agx_display(hdr_linear: [f64; 3], punch: f64) -> [f64; 3] {
    let v_in = [
        hdr_linear[0].max(1.0e-6),
        hdr_linear[1].max(1.0e-6),
        hdr_linear[2].max(1.0e-6),
    ];
    let inset = mul_mat3_vec3(AGX_INSET_MAT, v_in);
    let curved = [0, 1, 2].map(|i| {
        let log_v = inset[i].max(1.0e-6).log2().clamp(AGX_MIN_EV, AGX_MAX_EV);
        let norm = (log_v - AGX_MIN_EV) / (AGX_MAX_EV - AGX_MIN_EV);
        agx_default_contrast_approx(norm)
    });
    let outset = mul_mat3_vec3(AGX_OUTSET_MAT, curved);
    let p_pow = punch.clamp(0.90, 1.12);
    let powered = [
        outset[0].clamp(0.0, 1.0).powf(p_pow),
        outset[1].clamp(0.0, 1.0).powf(p_pow),
        outset[2].clamp(0.0, 1.0).powf(p_pow),
    ];
    let lum = luminance_rec709(powered);
    let sat = 1.0 + (p_pow - 1.0) * 1.10;
    [
        (lum + (powered[0] - lum) * sat).clamp(0.0, 1.0),
        (lum + (powered[1] - lum) * sat).clamp(0.0, 1.0),
        (lum + (powered[2] - lum) * sat).clamp(0.0, 1.0),
    ]
}

// ============================================================================
// 4. Khronos Group PBR Neutral Tone Mapper
// ============================================================================

/// Official Khronos Group PBR Neutral tone mapper: linear Rec.709 HDR -> linear Rec.709 `[0, 1]`.
///
/// Preserves exact hue and linear 1:1 colour below `0.76` (with soft Fresnel toe subtraction `0.04`)
/// and smoothly compresses highlights above `0.76` with gentle desaturation (`0.15`).
pub fn tonemap_khronos_pbr_neutral(hdr_linear: [f64; 3]) -> [f64; 3] {
    const START_COMPRESSION: f64 = 0.8 - 0.04; // 0.76
    const DESATURATION: f64 = 0.15;

    let mut c = [
        hdr_linear[0].max(0.0),
        hdr_linear[1].max(0.0),
        hdr_linear[2].max(0.0),
    ];
    let x = c[0].min(c[1]).min(c[2]);
    let offset = if x < 0.08 { x - 6.25 * x * x } else { 0.04 };
    c[0] -= offset;
    c[1] -= offset;
    c[2] -= offset;

    let peak = c[0].max(c[1]).max(c[2]);
    if peak < START_COMPRESSION {
        return [
            c[0].clamp(0.0, 1.0),
            c[1].clamp(0.0, 1.0),
            c[2].clamp(0.0, 1.0),
        ];
    }

    let d = 1.0 - START_COMPRESSION;
    let new_peak = 1.0 - (d * d) / (peak + d - START_COMPRESSION);
    let scale = new_peak / peak;
    c[0] *= scale;
    c[1] *= scale;
    c[2] *= scale;

    let g = 1.0 - 1.0 / (DESATURATION * (peak - new_peak) + 1.0);
    [
        (c[0] + (new_peak - c[0]) * g).clamp(0.0, 1.0),
        (c[1] + (new_peak - c[1]) * g).clamp(0.0, 1.0),
        (c[2] + (new_peak - c[2]) * g).clamp(0.0, 1.0),
    ]
}

// ============================================================================
// 5. John Hable / Uncharted 2 Filmic
// ============================================================================

fn hable_partial(x: f64, p: &HableFilmicParams) -> f64 {
    let a = p.shoulder_strength_a;
    let b = p.linear_strength_b;
    let c = p.linear_angle_c;
    let d = p.toe_strength_d;
    let e = p.toe_numerator_e;
    let f = p.toe_denominator_f;
    ((x * (a * x + c * b) + d * e) / (x * (a * x + b) + d * f)) - e / f
}

/// John Hable (Uncharted 2) filmic tone mapper: linear Rec.709 HDR -> linear Rec.709 `[0, 1]`.
pub fn tonemap_filmic_hable(hdr_linear: [f64; 3], params: &HableFilmicParams) -> [f64; 3] {
    let white_scale = 1.0 / hable_partial(params.linear_white_w, params).max(1.0e-12);
    let map = |v: f64| {
        let x = v.max(0.0) * params.exposure_bias;
        (hable_partial(x, params) * white_scale).clamp(0.0, 1.0)
    };
    [map(hdr_linear[0]), map(hdr_linear[1]), map(hdr_linear[2])]
}

// ============================================================================
// Unified Dispatch (Linear Output & Display-Encoded sRGB Output)
// ============================================================================

/// Evaluate the configured tonemapper and return **display-encoded sRGB `[0, 1]`** values.
///
/// For `Agx`, the contrast polynomial inherently outputs display-referred sRGB-encoded values.
/// For `AcesFitted`, `AcesNarkowicz`, `KhronosPbrNeutral`, and `FilmicHable`, linear `[0, 1]`
/// output is encoded via the IEC 61966-2-1 sRGB OETF (`linear_to_srgb`).
pub fn tonemap_to_display_srgb(hdr_linear: [f64; 3], cfg: &TonemapConfig) -> [f64; 3] {
    match cfg.operator {
        TonemapOperator::AcesFitted => linear_to_srgb_rgb(tonemap_aces_fitted(hdr_linear)),
        TonemapOperator::AcesNarkowicz => linear_to_srgb_rgb(tonemap_aces_narkowicz(hdr_linear)),
        TonemapOperator::Agx => tonemap_agx_display(hdr_linear, cfg.agx_punch),
        TonemapOperator::KhronosPbrNeutral => {
            linear_to_srgb_rgb(tonemap_khronos_pbr_neutral(hdr_linear))
        }
        TonemapOperator::FilmicHable => {
            linear_to_srgb_rgb(tonemap_filmic_hable(hdr_linear, &cfg.hable))
        }
    }
}

/// Evaluate the configured tonemapper and return **linear display-referred `[0, 1]`** values.
///
/// For `Agx`, converts the display-encoded AgX output back to linear via `srgb_to_linear`
/// (matching `cinema_post.rs` linear-surface conversion when rendering to `sRGB` swapchains).
pub fn tonemap_to_linear(hdr_linear: [f64; 3], cfg: &TonemapConfig) -> [f64; 3] {
    match cfg.operator {
        TonemapOperator::AcesFitted => tonemap_aces_fitted(hdr_linear),
        TonemapOperator::AcesNarkowicz => tonemap_aces_narkowicz(hdr_linear),
        TonemapOperator::Agx => {
            let disp = tonemap_agx_display(hdr_linear, cfg.agx_punch);
            [
                srgb_to_linear(disp[0]),
                srgb_to_linear(disp[1]),
                srgb_to_linear(disp[2]),
            ]
        }
        TonemapOperator::KhronosPbrNeutral => tonemap_khronos_pbr_neutral(hdr_linear),
        TonemapOperator::FilmicHable => tonemap_filmic_hable(hdr_linear, &cfg.hable),
    }
}

/// Convenience `f32` wrapper for [`tonemap_to_display_srgb`] (e.g. shader parity tests).
pub fn tonemap_to_display_srgb_f32(hdr_linear: [f32; 3], cfg: &TonemapConfig) -> [f32; 3] {
    let out = tonemap_to_display_srgb(
        [
            f64::from(hdr_linear[0]),
            f64::from(hdr_linear[1]),
            f64::from(hdr_linear[2]),
        ],
        cfg,
    );
    [out[0] as f32, out[1] as f32, out[2] as f32]
}

/// Convenience helper: map a scalar linear luminance through the tonemapper and return sRGB luma.
pub fn tonemap_neutral_scalar_to_srgb(linear_scalar: f64, cfg: &TonemapConfig) -> f64 {
    let rgb = tonemap_to_display_srgb([linear_scalar, linear_scalar, linear_scalar], cfg);
    luminance_rec709(rgb)
}

/// Convenience helper: map an exposure-scaled linear scalar through `linear_to_srgb` directly (no tonemap).
pub fn linear_scalar_to_srgb(v: f64) -> f64 {
    linear_to_srgb(v)
}
