//! Colour management standards, transfer functions, chromaticity conversions, and
//! calibration reference targets (18% middle grey, chrome/diffuse spheres, Macbeth 24-patch chart).
//!
//! Covers:
//! - Colour spaces: sRGB / Rec.709, Display P3, Rec.2020, ACEScg (AP1), CIE XYZ.
//! - Transfer functions: Linear, sRGB (IEC 61966-2-1), Rec.709 (ITU-R BT.709),
//!   SMPTE ST 2084 PQ (HDR10), and HLG (ITU-R BT.2100).
//! - HDR10 mastering standards: ITU-R BT.2408 `203 nits` reference diffuse white ("paper white").
//! - Look-dev calibration references: Kodak 18% grey (`0.18` linear), chrome (`0.97`, metallic `1.0`,
//!   roughness `0.04`), diffuse white/black, and the 24-patch Macbeth / X-Rite ColorChecker Classic.

use serde::{Deserialize, Serialize};

/// ITU-R BT.2408 standardized HDR reference diffuse white ("paper white") in nits (`cd/m²`).
pub const HDR10_PAPER_WHITE_NITS: f64 = 203.0;

/// Legacy SDR reference diffuse white luminance in nits (`cd/m²`, ITU-R BT.709 / sRGB).
pub const SDR_REFERENCE_WHITE_NITS: f64 = 100.0;

/// SMPTE ST 2084 PQ absolute peak luminance in nits (`cd/m²`).
pub const PQ_MAX_LUMINANCE_NITS: f64 = 10_000.0;

/// Standard Kodak 18% middle-grey linear Lambertian diffuse reflectance.
pub const MIDDLE_GREY_LINEAR: f64 = 0.18;

/// Standard look-dev chrome sphere linear reflectance (`[0.97, 0.97, 0.97]`).
pub const CHROME_ALBEDO_LINEAR: [f64; 3] = [0.97, 0.97, 0.97];

/// Standard look-dev chrome sphere roughness (near-mirror with realistic subtle micro-roughness).
pub const CHROME_ROUGHNESS: f64 = 0.04;

/// Standard diffuse white calibration card linear reflectance (`90%`).
pub const DIFFUSE_WHITE_LINEAR: f64 = 0.90;

/// Standard diffuse matte black calibration card linear reflectance (`3.1%`, ~sRGB 50/255).
pub const DIFFUSE_BLACK_LINEAR: f64 = 0.031;

/// CIE 1931 xy chromaticity of the D65 standard illuminant (`6504 K`).
pub const WHITE_D65_XY: [f64; 2] = [0.3127, 0.3290];

/// CIE 1931 xy chromaticity of the ACES D60 white point (`~6000 K`).
pub const WHITE_D60_XY: [f64; 2] = [0.32168, 0.33767];

// SMPTE ST 2084 exact rational constants.
const PQ_M1: f64 = 2610.0 / 16384.0;
const PQ_M2: f64 = 2523.0 / 32.0;
const PQ_C1: f64 = 3424.0 / 4096.0;
const PQ_C2: f64 = 2413.0 / 128.0;
const PQ_C3: f64 = 2392.0 / 128.0;

// ITU-R BT.2100 HLG constants.
const HLG_A: f64 = 0.17883277;
const HLG_B: f64 = 0.28466892; // 1 - 4*a
const HLG_C: f64 = 0.55991073; // 0.5 - a * ln(4*a)

/// Named colour spaces supported in the look-dev colour management pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    /// Linear scene-referred RGB with Rec.709 / sRGB primaries and D65 white point.
    LinearSrgb,
    /// Display-referred sRGB (Rec.709 primaries + IEC 61966-2-1 transfer).
    Srgb,
    /// Linear RGB with ITU-R BT.709 primaries (identical primaries to LinearSrgb).
    LinearRec709,
    /// Linear RGB with Display P3 primaries (DCI-P3 primaries, D65 white point).
    LinearDisplayP3,
    /// Display-referred Display P3 (P3 primaries + sRGB transfer).
    DisplayP3Srgb,
    /// Linear RGB with ITU-R BT.2020 primaries (D65 white point).
    LinearRec2020,
    /// HDR10 output container (Rec.2020 primaries + SMPTE ST 2084 PQ transfer).
    Rec2020PqHdr10,
    /// ACEScg linear working space (AP1 primaries, D60 white point).
    AcesCg,
    /// CIE 1931 XYZ tristimulus space.
    CieXyz,
}

impl ColorSpace {
    /// True if this colour space encodes an HDR display signal.
    pub fn is_hdr_display(self) -> bool {
        matches!(self, Self::Rec2020PqHdr10)
    }

    /// True if this colour space is a linear working / scene-referred space.
    pub fn is_linear(self) -> bool {
        matches!(
            self,
            Self::LinearSrgb
                | Self::LinearRec709
                | Self::LinearDisplayP3
                | Self::LinearRec2020
                | Self::AcesCg
                | Self::CieXyz
        )
    }
}

/// Electro-optical / opto-electronic transfer function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferFunction {
    /// Linear light (`y = x`).
    Linear,
    /// IEC 61966-2-1 piecewise sRGB OETF/EOTF.
    Srgb,
    /// ITU-R BT.709 camera OETF / inverse EOTF.
    Rec709,
    /// SMPTE ST 2084 Perceptual Quantizer (HDR10, `0..10000 nits`).
    PqSt2084,
    /// ITU-R BT.2100 Hybrid Log-Gamma (broadcast HDR).
    Hlg,
}

/// Colour management and display mastering configuration attached to a look-dev preset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorManagementConfig {
    /// Linear scene rendering working space (typically `linear_srgb` or `aces_cg`).
    pub working_space: ColorSpace,
    /// Display output colour space (`srgb`, `display_p3_srgb`, `rec2020_pq_hdr10`).
    pub output_space: ColorSpace,
    /// Display output transfer function.
    pub transfer_function: TransferFunction,
    /// Reference diffuse white ("paper white") in nits (`100.0` SDR, `203.0` ITU-R BT.2408 HDR10).
    pub paper_white_nits: f64,
    /// Mastering display peak white luminance in nits (`100.0` SDR, `1000.0` HDR10).
    pub peak_luminance_nits: f64,
    /// Mastering display black floor in nits (`0.05` SDR LCD, `0.0005` HDR OLED).
    pub min_luminance_nits: f64,
}

impl ColorManagementConfig {
    /// Standard SDR sRGB / Rec.709 display mastering profile (`100 nits` peak/paper white).
    pub fn sdr_srgb() -> Self {
        Self {
            working_space: ColorSpace::LinearSrgb,
            output_space: ColorSpace::Srgb,
            transfer_function: TransferFunction::Srgb,
            paper_white_nits: SDR_REFERENCE_WHITE_NITS,
            peak_luminance_nits: SDR_REFERENCE_WHITE_NITS,
            min_luminance_nits: 0.05,
        }
    }

    /// Standard HDR10 mastering profile (Rec.2020 + ST 2084 PQ, ITU-R BT.2408 `203 nits` paper white, `1000 nits` peak).
    pub fn hdr10_1000_nits() -> Self {
        Self {
            working_space: ColorSpace::LinearSrgb,
            output_space: ColorSpace::Rec2020PqHdr10,
            transfer_function: TransferFunction::PqSt2084,
            paper_white_nits: HDR10_PAPER_WHITE_NITS,
            peak_luminance_nits: 1000.0,
            min_luminance_nits: 0.0005,
        }
    }

    /// Wide-gamut Display P3 SDR mastering profile (Apple / studio reference monitors).
    pub fn display_p3_sdr() -> Self {
        Self {
            working_space: ColorSpace::LinearSrgb,
            output_space: ColorSpace::DisplayP3Srgb,
            transfer_function: TransferFunction::Srgb,
            paper_white_nits: 100.0,
            peak_luminance_nits: 100.0,
            min_luminance_nits: 0.02,
        }
    }
}

impl Default for ColorManagementConfig {
    fn default() -> Self {
        Self::sdr_srgb()
    }
}

/// IEC 61966-2-1 linear `[0, 1]` -> sRGB display-encoded `[0, 1]`.
pub fn linear_to_srgb(linear: f64) -> f64 {
    let x = linear.clamp(0.0, 1.0);
    if x <= 0.0031308 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// IEC 61966-2-1 sRGB display-encoded `[0, 1]` -> linear `[0, 1]`.
pub fn srgb_to_linear(srgb: f64) -> f64 {
    let x = srgb.clamp(0.0, 1.0);
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

/// Vectorized [`linear_to_srgb`].
pub fn linear_to_srgb_rgb(rgb: [f64; 3]) -> [f64; 3] {
    [
        linear_to_srgb(rgb[0]),
        linear_to_srgb(rgb[1]),
        linear_to_srgb(rgb[2]),
    ]
}

/// Vectorized [`srgb_to_linear`].
pub fn srgb_to_linear_rgb(rgb: [f64; 3]) -> [f64; 3] {
    [
        srgb_to_linear(rgb[0]),
        srgb_to_linear(rgb[1]),
        srgb_to_linear(rgb[2]),
    ]
}

/// Convert 8-bit sRGB triplet `[0..=255; 3]` to linear Rec.709 reflectance `[0.0..=1.0; 3]`.
pub fn srgb_u8_to_linear_rgb(rgb: [u8; 3]) -> [f64; 3] {
    srgb_to_linear_rgb([
        f64::from(rgb[0]) / 255.0,
        f64::from(rgb[1]) / 255.0,
        f64::from(rgb[2]) / 255.0,
    ])
}

/// ITU-R BT.709 OETF: linear `[0, 1]` -> Rec.709 signal `[0, 1]`.
pub fn linear_to_rec709(linear: f64) -> f64 {
    let x = linear.clamp(0.0, 1.0);
    if x < 0.018 {
        4.5 * x
    } else {
        1.099 * x.powf(0.45) - 0.099
    }
}

/// Inverse ITU-R BT.709 OETF: Rec.709 signal `[0, 1]` -> linear `[0, 1]`.
pub fn rec709_to_linear(signal: f64) -> f64 {
    let x = signal.clamp(0.0, 1.0);
    if x < 0.081 {
        x / 4.5
    } else {
        ((x + 0.099) / 1.099).powf(1.0 / 0.45)
    }
}

/// SMPTE ST 2084 PQ inverse-EOTF (OETF): absolute luminance in `nits` (`0..=10000`) -> PQ signal `[0, 1]`.
pub fn nits_to_pq_st2084(nits: f64) -> f64 {
    let y = (nits / PQ_MAX_LUMINANCE_NITS).clamp(0.0, 1.0);
    let ym1 = y.powf(PQ_M1);
    ((PQ_C1 + PQ_C2 * ym1) / (1.0 + PQ_C3 * ym1)).powf(PQ_M2)
}

/// SMPTE ST 2084 PQ EOTF: PQ signal `[0, 1]` -> absolute luminance in `nits` (`0..=10000`).
pub fn pq_st2084_to_nits(signal: f64) -> f64 {
    let e = signal.clamp(0.0, 1.0);
    let ep = e.powf(1.0 / PQ_M2);
    let num = (ep - PQ_C1).max(0.0);
    let den = (PQ_C2 - PQ_C3 * ep).max(1.0e-12);
    (num / den).powf(1.0 / PQ_M1) * PQ_MAX_LUMINANCE_NITS
}

/// ITU-R BT.2100 HLG OETF: normalized scene linear `[0, 1]` -> HLG signal `[0, 1]`.
pub fn linear_to_hlg(linear: f64) -> f64 {
    let e = linear.clamp(0.0, 1.0);
    if e <= 1.0 / 12.0 {
        (3.0 * e).sqrt()
    } else {
        HLG_A * (12.0 * e - HLG_B).ln() + HLG_C
    }
}

/// Inverse ITU-R BT.2100 HLG OETF: HLG signal `[0, 1]` -> normalized scene linear `[0, 1]`.
pub fn hlg_to_linear(signal: f64) -> f64 {
    let e = signal.clamp(0.0, 1.0);
    if e <= 0.5 {
        (e * e) / 3.0
    } else {
        (((e - HLG_C) / HLG_A).exp() + HLG_B) / 12.0
    }
}

/// Encode normalized linear RGB (`1.0 == paper_white_nits` for PQ) using `cfg.transfer_function`.
pub fn encode_hdr10_pq(linear_rec2020: [f64; 3], paper_white_nits: f64) -> [f64; 3] {
    [
        nits_to_pq_st2084(linear_rec2020[0].max(0.0) * paper_white_nits),
        nits_to_pq_st2084(linear_rec2020[1].max(0.0) * paper_white_nits),
        nits_to_pq_st2084(linear_rec2020[2].max(0.0) * paper_white_nits),
    ]
}

/// Rec.709 / sRGB linear relative luminance `Y = 0.2126 R + 0.7152 G + 0.0722 B`.
pub fn luminance_rec709(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// Rec.2020 linear relative luminance `Y = 0.2627 R + 0.6780 G + 0.0593 B`.
pub fn luminance_rec2020(rgb: [f64; 3]) -> f64 {
    0.2627 * rgb[0] + 0.6780 * rgb[1] + 0.0593 * rgb[2]
}

/// 3×3 row-major matrix multiply `M * v`.
pub fn mul_mat3_vec3(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

/// 3×3 row-major matrix product `A * B`.
pub fn mul_mat3(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

/// Invert a non-singular 3×3 row-major matrix.
pub fn invert_mat3(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c00 = m[1][1] * m[2][2] - m[1][2] * m[2][1];
    let c01 = -(m[1][0] * m[2][2] - m[1][2] * m[2][0]);
    let c02 = m[1][0] * m[2][1] - m[1][1] * m[2][0];
    let c10 = -(m[0][1] * m[2][2] - m[0][2] * m[2][1]);
    let c11 = m[0][0] * m[2][2] - m[0][2] * m[2][0];
    let c12 = -(m[0][0] * m[2][1] - m[0][1] * m[2][0]);
    let c20 = m[0][1] * m[1][2] - m[0][2] * m[1][1];
    let c21 = -(m[0][0] * m[1][2] - m[0][2] * m[1][0]);
    let c22 = m[0][0] * m[1][1] - m[0][1] * m[1][0];

    let det = m[0][0] * c00 + m[0][1] * c01 + m[0][2] * c02;
    let inv_det = 1.0 / det;
    [
        [c00 * inv_det, c10 * inv_det, c20 * inv_det],
        [c01 * inv_det, c11 * inv_det, c21 * inv_det],
        [c02 * inv_det, c12 * inv_det, c22 * inv_det],
    ]
}

/// Derive the exact CIE `RGB -> XYZ` 3×3 matrix from primary CIE `(x, y)` coordinates and white point `(x_w, y_w)`.
pub fn rgb_to_xyz_matrix(
    r_xy: [f64; 2],
    g_xy: [f64; 2],
    b_xy: [f64; 2],
    white_xy: [f64; 2],
) -> [[f64; 3]; 3] {
    let prim = [
        [r_xy[0] / r_xy[1], g_xy[0] / g_xy[1], b_xy[0] / b_xy[1]],
        [1.0, 1.0, 1.0],
        [
            (1.0 - r_xy[0] - r_xy[1]) / r_xy[1],
            (1.0 - g_xy[0] - g_xy[1]) / g_xy[1],
            (1.0 - b_xy[0] - b_xy[1]) / b_xy[1],
        ],
    ];
    let white_xyz = [
        white_xy[0] / white_xy[1],
        1.0,
        (1.0 - white_xy[0] - white_xy[1]) / white_xy[1],
    ];
    let s = mul_mat3_vec3(invert_mat3(prim), white_xyz);
    [
        [prim[0][0] * s[0], prim[0][1] * s[1], prim[0][2] * s[2]],
        [prim[1][0] * s[0], prim[1][1] * s[1], prim[1][2] * s[2]],
        [prim[2][0] * s[0], prim[2][1] * s[1], prim[2][2] * s[2]],
    ]
}

/// Bradford chromatic adaptation matrix from source white `(x, y)` to destination white `(x, y)` in CIE XYZ.
pub fn bradford_adapt_matrix(src_white_xy: [f64; 2], dst_white_xy: [f64; 2]) -> [[f64; 3]; 3] {
    const M_BRADFORD: [[f64; 3]; 3] = [
        [0.8951000, 0.2664000, -0.1614000],
        [-0.7502000, 1.7135000, 0.0367000],
        [0.0389000, -0.0685000, 1.0296000],
    ];
    let src_xyz = [
        src_white_xy[0] / src_white_xy[1],
        1.0,
        (1.0 - src_white_xy[0] - src_white_xy[1]) / src_white_xy[1],
    ];
    let dst_xyz = [
        dst_white_xy[0] / dst_white_xy[1],
        1.0,
        (1.0 - dst_white_xy[0] - dst_white_xy[1]) / dst_white_xy[1],
    ];
    let src_cone = mul_mat3_vec3(M_BRADFORD, src_xyz);
    let dst_cone = mul_mat3_vec3(M_BRADFORD, dst_xyz);
    let scale = [
        [dst_cone[0] / src_cone[0], 0.0, 0.0],
        [0.0, dst_cone[1] / src_cone[1], 0.0],
        [0.0, 0.0, dst_cone[2] / src_cone[2]],
    ];
    mul_mat3(invert_mat3(M_BRADFORD), mul_mat3(scale, M_BRADFORD))
}

/// Exact `Linear sRGB / Rec.709 -> CIE XYZ` matrix (D65).
pub fn linear_srgb_to_xyz_matrix() -> [[f64; 3]; 3] {
    rgb_to_xyz_matrix([0.64, 0.33], [0.30, 0.60], [0.15, 0.06], WHITE_D65_XY)
}

/// Exact `Linear Display P3 -> CIE XYZ` matrix (D65).
pub fn linear_display_p3_to_xyz_matrix() -> [[f64; 3]; 3] {
    rgb_to_xyz_matrix([0.680, 0.320], [0.265, 0.690], [0.150, 0.060], WHITE_D65_XY)
}

/// Exact `Linear Rec.2020 -> CIE XYZ` matrix (D65).
pub fn linear_rec2020_to_xyz_matrix() -> [[f64; 3]; 3] {
    rgb_to_xyz_matrix([0.708, 0.292], [0.170, 0.797], [0.131, 0.046], WHITE_D65_XY)
}

/// Exact `ACEScg (AP1) -> CIE XYZ` matrix (D60).
pub fn acescg_to_xyz_matrix() -> [[f64; 3]; 3] {
    rgb_to_xyz_matrix([0.713, 0.293], [0.165, 0.830], [0.128, 0.044], WHITE_D60_XY)
}

/// Convert linear sRGB / Rec.709 RGB to linear Display P3 RGB (shared D65 white point).
pub fn linear_srgb_to_display_p3(rgb: [f64; 3]) -> [f64; 3] {
    let m = mul_mat3(
        invert_mat3(linear_display_p3_to_xyz_matrix()),
        linear_srgb_to_xyz_matrix(),
    );
    mul_mat3_vec3(m, rgb)
}

/// Convert linear Display P3 RGB to linear sRGB / Rec.709 RGB.
pub fn linear_display_p3_to_srgb(rgb: [f64; 3]) -> [f64; 3] {
    let m = mul_mat3(
        invert_mat3(linear_srgb_to_xyz_matrix()),
        linear_display_p3_to_xyz_matrix(),
    );
    mul_mat3_vec3(m, rgb)
}

/// Convert linear sRGB / Rec.709 RGB to linear Rec.2020 RGB (shared D65 white point).
pub fn linear_srgb_to_rec2020(rgb: [f64; 3]) -> [f64; 3] {
    let m = mul_mat3(
        invert_mat3(linear_rec2020_to_xyz_matrix()),
        linear_srgb_to_xyz_matrix(),
    );
    mul_mat3_vec3(m, rgb)
}

/// Convert linear Rec.2020 RGB to linear sRGB / Rec.709 RGB.
pub fn linear_rec2020_to_srgb(rgb: [f64; 3]) -> [f64; 3] {
    let m = mul_mat3(
        invert_mat3(linear_srgb_to_xyz_matrix()),
        linear_rec2020_to_xyz_matrix(),
    );
    mul_mat3_vec3(m, rgb)
}

/// Convert linear sRGB / Rec.709 (D65) to ACEScg / AP1 (D60) using Bradford chromatic adaptation.
pub fn linear_srgb_to_acescg(rgb: [f64; 3]) -> [f64; 3] {
    let cat = bradford_adapt_matrix(WHITE_D65_XY, WHITE_D60_XY);
    let m = mul_mat3(
        invert_mat3(acescg_to_xyz_matrix()),
        mul_mat3(cat, linear_srgb_to_xyz_matrix()),
    );
    mul_mat3_vec3(m, rgb)
}

/// Convert ACEScg / AP1 (D60) to linear sRGB / Rec.709 (D65) using Bradford chromatic adaptation.
pub fn acescg_to_linear_srgb(rgb: [f64; 3]) -> [f64; 3] {
    let cat = bradford_adapt_matrix(WHITE_D60_XY, WHITE_D65_XY);
    let m = mul_mat3(
        invert_mat3(linear_srgb_to_xyz_matrix()),
        mul_mat3(cat, acescg_to_xyz_matrix()),
    );
    mul_mat3_vec3(m, rgb)
}

/// One patch of the standard 24-patch Macbeth / X-Rite ColorChecker Classic chart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacbethPatch {
    /// 1-based patch number (`1..=24`).
    pub index: u8,
    /// Zero-based grid row (`0..4`, top to bottom).
    pub row: u8,
    /// Zero-based grid column (`0..6`, left to right).
    pub col: u8,
    /// Canonical GretagMacbeth / X-Rite patch name.
    pub name: &'static str,
    /// Standard 8-bit sRGB coordinates (D65 / BabelColor Pascale reference).
    pub srgb_u8: [u8; 3],
}

impl MacbethPatch {
    /// Linear Rec.709 diffuse reflectance derived from the patch's exact sRGB coordinates.
    pub fn linear_rgb(self) -> [f64; 3] {
        srgb_u8_to_linear_rgb(self.srgb_u8)
    }

    /// Linear Rec.709 relative luminance (`Y`) of this patch.
    pub fn linear_luminance(self) -> f64 {
        luminance_rec709(self.linear_rgb())
    }
}

/// Complete 24-patch Macbeth / X-Rite ColorChecker Classic standard table (4 rows × 6 columns).
///
/// sRGB values follow the widely adopted GretagMacbeth / BabelColor (Danny Pascale) D65 reference.
pub const MACBETH_24: [MacbethPatch; 24] = [
    // Row 0: Natural colours
    MacbethPatch {
        index: 1,
        row: 0,
        col: 0,
        name: "Dark skin",
        srgb_u8: [115, 82, 68],
    },
    MacbethPatch {
        index: 2,
        row: 0,
        col: 1,
        name: "Light skin",
        srgb_u8: [194, 150, 130],
    },
    MacbethPatch {
        index: 3,
        row: 0,
        col: 2,
        name: "Blue sky",
        srgb_u8: [98, 122, 157],
    },
    MacbethPatch {
        index: 4,
        row: 0,
        col: 3,
        name: "Foliage",
        srgb_u8: [87, 108, 67],
    },
    MacbethPatch {
        index: 5,
        row: 0,
        col: 4,
        name: "Blue flower",
        srgb_u8: [133, 128, 177],
    },
    MacbethPatch {
        index: 6,
        row: 0,
        col: 5,
        name: "Bluish green",
        srgb_u8: [103, 189, 170],
    },
    // Row 1: Chromatic secondaries
    MacbethPatch {
        index: 7,
        row: 1,
        col: 0,
        name: "Orange",
        srgb_u8: [214, 126, 44],
    },
    MacbethPatch {
        index: 8,
        row: 1,
        col: 1,
        name: "Purplish blue",
        srgb_u8: [80, 91, 166],
    },
    MacbethPatch {
        index: 9,
        row: 1,
        col: 2,
        name: "Moderate red",
        srgb_u8: [193, 90, 99],
    },
    MacbethPatch {
        index: 10,
        row: 1,
        col: 3,
        name: "Purple",
        srgb_u8: [94, 60, 108],
    },
    MacbethPatch {
        index: 11,
        row: 1,
        col: 4,
        name: "Yellow green",
        srgb_u8: [157, 188, 64],
    },
    MacbethPatch {
        index: 12,
        row: 1,
        col: 5,
        name: "Orange yellow",
        srgb_u8: [224, 163, 46],
    },
    // Row 2: Additive & subtractive primaries
    MacbethPatch {
        index: 13,
        row: 2,
        col: 0,
        name: "Blue",
        srgb_u8: [56, 61, 150],
    },
    MacbethPatch {
        index: 14,
        row: 2,
        col: 1,
        name: "Green",
        srgb_u8: [70, 148, 73],
    },
    MacbethPatch {
        index: 15,
        row: 2,
        col: 2,
        name: "Red",
        srgb_u8: [175, 54, 60],
    },
    MacbethPatch {
        index: 16,
        row: 2,
        col: 3,
        name: "Yellow",
        srgb_u8: [231, 199, 31],
    },
    MacbethPatch {
        index: 17,
        row: 2,
        col: 4,
        name: "Magenta",
        srgb_u8: [187, 86, 149],
    },
    MacbethPatch {
        index: 18,
        row: 2,
        col: 5,
        name: "Cyan",
        srgb_u8: [8, 133, 161],
    },
    // Row 3: 6-step neutral greyscale ramp
    MacbethPatch {
        index: 19,
        row: 3,
        col: 0,
        name: "White 9.5 (.05 D)",
        srgb_u8: [243, 243, 242],
    },
    MacbethPatch {
        index: 20,
        row: 3,
        col: 1,
        name: "Neutral 8 (.23 D)",
        srgb_u8: [200, 200, 200],
    },
    MacbethPatch {
        index: 21,
        row: 3,
        col: 2,
        name: "Neutral 6.5 (.44 D)",
        srgb_u8: [160, 160, 160],
    },
    MacbethPatch {
        index: 22,
        row: 3,
        col: 3,
        name: "Neutral 5 (.70 D)",
        srgb_u8: [122, 122, 121],
    },
    MacbethPatch {
        index: 23,
        row: 3,
        col: 4,
        name: "Neutral 3.5 (1.05 D)",
        srgb_u8: [85, 85, 85],
    },
    MacbethPatch {
        index: 24,
        row: 3,
        col: 5,
        name: "Black 2 (1.5 D)",
        srgb_u8: [52, 52, 52],
    },
];

/// Look up a Macbeth ColorChecker patch by 1-based index (`1..=24`).
pub fn macbeth_patch(index: u8) -> Option<MacbethPatch> {
    if (1..=24).contains(&index) {
        Some(MACBETH_24[(index - 1) as usize])
    } else {
        None
    }
}
