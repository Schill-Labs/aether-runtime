//! Comprehensive deterministic test suite for `aether-lookdev`.
//!
//! Covers:
//! 1. Hand-verified CPU tonemap reference values (ACES Fitted, ACES Narkowicz, AgX, Khronos PBR Neutral, Hable Filmic).
//! 2. Photometric unit conversions, Kelvin Planckian locus, and Frostbite/ISO 2720 exposure & histogram maths.
//! 3. Colour management transfer functions (sRGB, Rec.709, SMPTE ST 2084 PQ, HLG), gamut matrices, and Macbeth 24 chart.
//! 4. On-disk versioned JSON presets (`presets/lookdev/*.lookdev.json`, >= 16) + validation clean pass.
//! 5. Look-dev calibration stage (`scenes/lookdev_stage.aether`), turntable pose maths, and stage validation.
//! 6. Negative validation tests triggering every `AE-LKD-*` diagnostic code (out-of-range units, exposure mismatch,
//!    clipped whites, crushed blacks, colour space mismatch, HDRI errors, light budgets, missing stage refs).
//! 7. Byte-for-byte determinism across repeated runs and JSON round-trips.

use aether_lookdev::color::{
    acescg_to_linear_srgb, encode_hdr10_pq, hlg_to_linear, linear_display_p3_to_srgb,
    linear_rec2020_to_srgb, linear_srgb_to_acescg, linear_srgb_to_display_p3,
    linear_srgb_to_rec2020, linear_srgb_to_xyz_matrix, linear_to_hlg, linear_to_rec709,
    linear_to_srgb, luminance_rec2020, luminance_rec709, macbeth_patch, nits_to_pq_st2084,
    pq_st2084_to_nits, rec709_to_linear, srgb_to_linear, ColorManagementConfig, ColorSpace,
    TransferFunction, HDR10_PAPER_WHITE_NITS, MACBETH_24, MIDDLE_GREY_LINEAR,
};
use aether_lookdev::exposure::{
    solve_histogram_ev100, step_adaptation_ev100, AutoExposureHistogramParams, ExposureConfig,
    ExposureMode, PhysicalCameraSettings,
};
use aether_lookdev::preset::{
    load_presets_dir, AmbientOcclusionMode, HdriProjection, LightRole, LookDevPreset, LutDomain,
    PresetCategory, StudioLight, StudioLightKind, PRESET_SCHEMA,
};
use aether_lookdev::scene::{
    generate_lookdev_stage_aether, validate_lookdev_stage_aether, TurntableCameraSpec,
};
use aether_lookdev::tonemap::{
    tonemap_aces_fitted, tonemap_aces_narkowicz, tonemap_agx_display, tonemap_filmic_hable,
    tonemap_khronos_pbr_neutral, tonemap_to_display_srgb, tonemap_to_linear, HableFilmicParams,
    TonemapConfig, TonemapOperator,
};
use aether_lookdev::units::{
    area_nits_to_lux_at_distance, candelas_to_lux_at_distance, ev100_from_camera,
    ev100_from_illuminance, ev100_from_luminance, exposure_multiplier_from_ev100,
    kelvin_to_linear_srgb, lumens_to_candelas_isotropic, lumens_to_candelas_spot,
    luminance_from_ev100, lux_on_lambertian_to_nits, max_luminance_from_ev100, LightIntensity,
    CALIBRATION_C_INCIDENT, CALIBRATION_K_REFLECTED,
};
use aether_lookdev::validate::{
    estimate_scene_exposure, platform_max_dynamic_lights, validate_preset, validate_preset_json,
};
use aether_lookdev::{builtin_preset_by_id, builtin_presets};
use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::fs;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn assert_close(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        (actual - expected).abs() <= tol,
        "{label}: actual={actual:.9}, expected={expected:.9}, diff={:.9} > tol={tol}",
        (actual - expected).abs()
    );
}

fn assert_rgb_close(actual: [f64; 3], expected: [f64; 3], tol: f64, label: &str) {
    for i in 0..3 {
        assert_close(actual[i], expected[i], tol, &format!("{label}[{i}]"));
    }
}

// ============================================================================
// 1. Hand-Verified Tonemap Reference Values
// ============================================================================

#[test]
fn tonemap_khronos_pbr_neutral_hand_verified() {
    // Black stays black.
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([0.0, 0.0, 0.0]),
        [0.0, 0.0, 0.0],
        1e-9,
        "khronos(0)",
    );
    // Below 0.08 toe: x = 0.04 => offset = 0.04 - 6.25 * 0.0016 = 0.03 => 0.01.
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([0.04, 0.04, 0.04]),
        [0.01, 0.01, 0.01],
        1e-9,
        "khronos(0.04)",
    );
    // 18% middle grey: offset = 0.04 => 0.14 exact.
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([0.18, 0.18, 0.18]),
        [0.14, 0.14, 0.14],
        1e-9,
        "khronos(0.18)",
    );
    // Compression threshold boundary: input 0.80 => c = 0.76 == startCompression => 0.76 exact.
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([0.80, 0.80, 0.80]),
        [0.76, 0.76, 0.76],
        1e-9,
        "khronos(0.80)",
    );
    // Unit white: peak = 0.96 => 1 - 0.0576 / 0.44 = 0.869090909...
    let expected_1 = 1.0 - (0.24 * 0.24) / (0.96 - 0.52);
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([1.0, 1.0, 1.0]),
        [expected_1; 3],
        1e-9,
        "khronos(1.0)",
    );
    // High HDR neutral: peak = 9.96 => 1 - 0.0576 / 9.44 = 0.993898305...
    let expected_10 = 1.0 - (0.24 * 0.24) / (9.96 - 0.52);
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([10.0, 10.0, 10.0]),
        [expected_10; 3],
        1e-9,
        "khronos(10.0)",
    );
    // Hue preservation below compression: pure red [0.5, 0, 0] stays [0.5, 0, 0].
    assert_rgb_close(
        tonemap_khronos_pbr_neutral([0.5, 0.0, 0.0]),
        [0.5, 0.0, 0.0],
        1e-9,
        "khronos(pure_red_0.5)",
    );
    // Bright pure red [5.0, 0, 0] compresses peak and desaturates smoothly toward white.
    let out_red = tonemap_khronos_pbr_neutral([5.0, 0.0, 0.0]);
    assert_close(out_red[0], 0.987_142_857, 1e-6, "khronos(red5).r");
    assert_close(out_red[1], 0.370_921_3, 1e-5, "khronos(red5).g");
    assert_close(out_red[2], out_red[1], 1e-9, "khronos(red5).b==g");
}

#[test]
fn tonemap_aces_fitted_and_narkowicz_hand_verified() {
    // ACES Fitted (Stephen Hill RRT + ODT fit)
    assert_rgb_close(
        tonemap_aces_fitted([0.0, 0.0, 0.0]),
        [0.0, 0.0, 0.0],
        1e-9,
        "aces_fitted(0)",
    );
    // Hand-computed neutral 0.18 => 0.10559125 linear.
    assert_rgb_close(
        tonemap_aces_fitted([0.18, 0.18, 0.18]),
        [0.105_591_25; 3],
        1e-5,
        "aces_fitted(0.18)",
    );
    // Hand-computed neutral 1.0 => 0.6191154 linear.
    assert_rgb_close(
        tonemap_aces_fitted([1.0, 1.0, 1.0]),
        [0.619_115_4; 3],
        1e-5,
        "aces_fitted(1.0)",
    );
    // Hand-computed neutral 10.0 => 0.9738218 linear.
    assert_rgb_close(
        tonemap_aces_fitted([10.0, 10.0, 10.0]),
        [0.973_821_8; 3],
        1e-5,
        "aces_fitted(10.0)",
    );

    // ACES Narkowicz (mirrors aether-render/src/post.rs)
    assert_rgb_close(
        tonemap_aces_narkowicz([0.0, 0.0, 0.0]),
        [0.0, 0.0, 0.0],
        1e-9,
        "aces_narkowicz(0)",
    );
    assert_rgb_close(
        tonemap_aces_narkowicz([0.18, 0.18, 0.18]),
        [0.266_898_9; 3],
        1e-5,
        "aces_narkowicz(0.18)",
    );
    assert_rgb_close(
        tonemap_aces_narkowicz([1.0, 1.0, 1.0]),
        [2.54 / 3.16; 3],
        1e-7,
        "aces_narkowicz(1.0)",
    );
}

#[test]
fn tonemap_agx_and_filmic_hable_hand_verified() {
    // Troy Sobotka AgX Base (punch = 1.0): 0.18 linear maps right to perceptual mid-grey (~0.497 sRGB).
    assert_rgb_close(
        tonemap_agx_display([0.0, 0.0, 0.0], 1.0),
        [0.0, 0.0, 0.0],
        1e-6,
        "agx(0)",
    );
    let agx_mid = tonemap_agx_display([0.18, 0.18, 0.18], 1.0);
    assert_rgb_close(agx_mid, [0.496_73; 3], 5e-4, "agx(0.18, base)");

    let agx_one = tonemap_agx_display([1.0, 1.0, 1.0], 1.0);
    assert_rgb_close(agx_one, [0.786_745; 3], 5e-4, "agx(1.0, base)");

    // AgX Punchy (1.12) deepens contrast below 1.0 relative to AgX Base (1.0).
    let agx_punchy_mid = tonemap_agx_display([0.18, 0.18, 0.18], 1.12);
    assert!(
        agx_punchy_mid[0] < agx_mid[0],
        "AgX punchy should deepen mid-grey slightly relative to Base"
    );

    // AgX highlight desaturation on extreme pure red: green & blue channels lift smoothly.
    let agx_bright_red = tonemap_agx_display([20.0, 0.0, 0.0], 1.0);
    assert!(agx_bright_red[0] > 0.90);
    assert!(
        agx_bright_red[1] > 0.25 && agx_bright_red[2] > 0.25,
        "AgX inset matrix must desaturate extreme primaries toward white, got {:?}",
        agx_bright_red
    );

    // John Hable / Uncharted 2 Filmic
    let hp = HableFilmicParams::default();
    assert_rgb_close(
        tonemap_filmic_hable([0.0, 0.0, 0.0], &hp),
        [0.0, 0.0, 0.0],
        1e-9,
        "hable(0)",
    );
    assert_rgb_close(
        tonemap_filmic_hable([0.18, 0.18, 0.18], &hp),
        [0.128_338_45; 3],
        1e-5,
        "hable(0.18)",
    );
    assert_rgb_close(
        tonemap_filmic_hable([1.0, 1.0, 1.0], &hp),
        [0.492_918_54; 3],
        1e-5,
        "hable(1.0)",
    );
    // Input W / exposure_bias = 11.2 / 2.0 = 5.6 maps identically to 1.0.
    assert_rgb_close(
        tonemap_filmic_hable([5.6, 5.6, 5.6], &hp),
        [1.0, 1.0, 1.0],
        1e-9,
        "hable(W/bias)",
    );
}

#[test]
fn all_tonemappers_are_monotonic_and_bounded_on_neutrals() {
    let configs = [
        TonemapConfig::aces_fitted(),
        TonemapConfig {
            operator: TonemapOperator::AcesNarkowicz,
            ..TonemapConfig::default()
        },
        TonemapConfig::agx(1.0),
        TonemapConfig::agx(1.12),
        TonemapConfig::khronos_neutral(),
        TonemapConfig::filmic_hable(),
    ];
    let samples = [0.0, 0.01, 0.05, 0.18, 0.5, 1.0, 2.0, 5.0, 16.0, 100.0];
    for cfg in configs {
        let mut prev_srgb = -1.0;
        let mut prev_lin = -1.0;
        for &v in &samples {
            let srgb = tonemap_to_display_srgb([v, v, v], &cfg);
            let lin = tonemap_to_linear([v, v, v], &cfg);
            for ch in 0..3 {
                assert!((0.0..=1.0).contains(&srgb[ch]));
                assert!((0.0..=1.0).contains(&lin[ch]));
            }
            let l_srgb = luminance_rec709(srgb);
            let l_lin = luminance_rec709(lin);
            assert!(
                l_srgb + 1e-6 >= prev_srgb,
                "{:?} non-monotonic sRGB at {v}: {l_srgb} < {prev_srgb}",
                cfg.operator
            );
            assert!(
                l_lin + 1e-6 >= prev_lin,
                "{:?} non-monotonic linear at {v}: {l_lin} < {prev_lin}",
                cfg.operator
            );
            prev_srgb = l_srgb;
            prev_lin = l_lin;
        }
    }
}

// ============================================================================
// 2. Photometric Units, Kelvin Locus, and Exposure Maths
// ============================================================================

#[test]
fn photometric_units_and_exposure_maths_are_exact() {
    // Sunny 16 rule: f/16, 1/125s, ISO 100 => EV100 = log2(32000) = 14.965784.
    let sunny16 = PhysicalCameraSettings::sunny_16().ev100();
    assert_close(sunny16, (32_000.0_f64).log2(), 1e-9, "sunny16_ev100");

    // ISO doubling shifts EV100 by -1 stop (needs half the light).
    let iso200 = ev100_from_camera(16.0, 1.0 / 125.0, 200.0);
    assert_close(sunny16 - iso200, 1.0, 1e-9, "iso_doubling_1stop");

    // Shutter halving (faster) shifts EV100 by +1 stop.
    let fast_shutter = ev100_from_camera(16.0, 1.0 / 250.0, 100.0);
    assert_close(fast_shutter - sunny16, 1.0, 1e-9, "shutter_halving_1stop");

    // Luminance <-> EV100 round-trip across 20 stops.
    for ev in [-6.0, 0.0, 8.5, 12.0, 15.0] {
        let nits = luminance_from_ev100(ev, CALIBRATION_K_REFLECTED);
        let back = ev100_from_luminance(nits, CALIBRATION_K_REFLECTED);
        assert_close(back, ev, 1e-9, &format!("ev100_roundtrip({ev})"));

        // Scale invariance: exposed middle grey is always K / (100 * 1.2) = 0.10416667!
        let exposed = nits * exposure_multiplier_from_ev100(ev);
        assert_close(
            exposed,
            CALIBRATION_K_REFLECTED / (100.0 * 1.2),
            1e-9,
            &format!("scale_invariance({ev})"),
        );
    }

    // Frostbite L_max at EV100 = 0 is 1.2 nits.
    assert_close(max_luminance_from_ev100(0.0), 1.2, 1e-9, "l_max(0)");

    // Incident light meter at 100,000 lux (C = 250) => EV100 = log2(40000) = 15.2877.
    assert_close(
        ev100_from_illuminance(100_000.0, CALIBRATION_C_INCIDENT),
        (40_000.0_f64).log2(),
        1e-9,
        "incident_100k_lux",
    );

    // Luminous flux -> candela -> lux -> Lambertian nits conservation.
    let cd_iso = lumens_to_candelas_isotropic(4.0 * PI * 100.0);
    assert_close(cd_iso, 100.0, 1e-9, "isotropic_cd");
    assert_close(
        candelas_to_lux_at_distance(100.0, 2.0),
        25.0,
        1e-9,
        "inv_sq_lux",
    );
    // Spot light with 60 deg half-angle: solid angle = 2*pi*(1 - 0.5) = pi sr => cd = lm / pi.
    let cd_spot = lumens_to_candelas_spot(1000.0 * PI, 60.0_f64.to_radians());
    assert_close(cd_spot, 1000.0, 1e-9, "spot_60deg_cd");
    // Near-field area light bounded by pi * nits as distance -> 0.
    let near_lux = area_nits_to_lux_at_distance(1000.0, 4.0, 0.001);
    assert!(near_lux <= 1000.0 * PI + 1e-3 && near_lux > 3000.0);
    // Lambertian 18% grey luminance.
    assert_close(
        lux_on_lambertian_to_nits(PI * 100.0, MIDDLE_GREY_LINEAR),
        18.0,
        1e-9,
        "lambertian_grey18",
    );

    // Planckian Kelvin chromaticity: 6500 K near D65 white, 2800 K warm (R > B), 10000 K cool (B > R).
    let d65 = kelvin_to_linear_srgb(6_500.0);
    assert!(
        d65[0] > 0.95 && d65[1] > 0.95 && d65[2] > 0.95,
        "6500 K should be near-white, got {:?}",
        d65
    );
    let warm = kelvin_to_linear_srgb(2_800.0);
    assert!(
        warm[0] > warm[1] && warm[1] > warm[2],
        "2800 K must be warm: {:?}",
        warm
    );
    let cool = kelvin_to_linear_srgb(10_000.0);
    assert!(
        cool[2] > cool[1] && cool[1] > cool[0],
        "10000 K must be cool: {:?}",
        cool
    );
}

#[test]
fn auto_exposure_histogram_solver_and_adaptation() {
    let params = AutoExposureHistogramParams::default();

    // Uniform 18% grey scene illuminated at EV100 = 10.0 => luminance = 128 nits.
    let target_nits = luminance_from_ev100(10.0, params.calibration_k);
    let mut pixels = vec![target_nits; 800];
    // Add 5% extreme fireflies and 5% pitch black borders — percentile trimming (15%..90%) must ignore them!
    pixels.extend(std::iter::repeat_n(1_000_000.0, 50));
    pixels.extend(std::iter::repeat_n(0.0, 50));

    let res = solve_histogram_ev100(&pixels, 0.0, &params);
    assert_eq!(res.active_samples, 850);
    assert_close(res.raw_ev100, 10.0, 0.45, "trimmed_histogram_ev100");
    assert_close(res.target_ev100, res.raw_ev100, 1e-9, "unclamped_target");

    // Positive +1 EV compensation lowers target EV100 by 1 stop (brighter output).
    let res_plus1 = solve_histogram_ev100(&pixels, 1.0, &params);
    assert_close(
        res.target_ev100 - res_plus1.target_ev100,
        1.0,
        1e-9,
        "ec_plus1_stop",
    );
    assert_close(
        res_plus1.exposure_multiplier / res.exposure_multiplier,
        2.0,
        1e-9,
        "ec_plus1_doubles_gain",
    );

    // Temporal adaptation: bright->dark (speed_down = 1.5) adapts slower than dark->bright (speed_up = 3.0).
    let step_up = step_adaptation_ev100(4.0, 12.0, 0.25, 3.0, 1.5);
    let step_down = step_adaptation_ev100(12.0, 4.0, 0.25, 3.0, 1.5);
    assert!(
        (step_up - 4.0) > (12.0 - step_down),
        "brightening adaptation must be faster than dark adaptation"
    );
}

// ============================================================================
// 3. Colour Management, Transfer Functions & Macbeth 24 Reference
// ============================================================================

#[test]
fn colour_management_transfer_functions_and_gamut_roundtrips() {
    // sRGB IEC 61966-2-1 round-trip + known 18% grey anchor (~0.461356).
    assert_close(linear_to_srgb(0.18), 0.461_356_129, 1e-6, "srgb(0.18)");
    for v in [0.0, 0.001, 0.0031308, 0.05, 0.18, 0.5, 1.0] {
        assert_close(srgb_to_linear(linear_to_srgb(v)), v, 1e-9, "srgb_rt");
        assert_close(rec709_to_linear(linear_to_rec709(v)), v, 1e-6, "rec709_rt");
        assert_close(hlg_to_linear(linear_to_hlg(v)), v, 1e-8, "hlg_rt");
    }

    // SMPTE ST 2084 PQ exact ITU-R BT.2408 benchmarks:
    // 0 nits -> c1^m2 = 7.309559e-7, 100 nits -> 0.50808, 203 nits (paper white) -> 0.58069, 1000 nits -> 0.75183, 10000 nits -> 1.0.
    assert_close(
        nits_to_pq_st2084(0.0),
        (3424.0_f64 / 4096.0).powf(2523.0 / 32.0),
        1e-12,
        "pq(0)",
    );
    assert_close(nits_to_pq_st2084(100.0), 0.508_078_42, 1e-5, "pq(100)");
    assert_close(
        nits_to_pq_st2084(HDR10_PAPER_WHITE_NITS),
        0.580_688_88,
        1e-5,
        "pq(203_paper_white)",
    );
    assert_close(nits_to_pq_st2084(1_000.0), 0.751_827_1, 1e-5, "pq(1000)");
    assert_close(nits_to_pq_st2084(10_000.0), 1.0, 1e-12, "pq(10000)");

    for nits in [0.0, 0.005, 1.0, 100.0, 203.0, 1_000.0, 4_000.0, 10_000.0] {
        assert_close(
            pq_st2084_to_nits(nits_to_pq_st2084(nits)),
            nits,
            1e-4,
            &format!("pq_rt({nits})"),
        );
    }

    // HDR10 paper-white helper maps [1, 1, 1] linear Rec.2020 to ~0.5807 PQ.
    let pq_white = encode_hdr10_pq([1.0, 1.0, 1.0], HDR10_PAPER_WHITE_NITS);
    assert_rgb_close(pq_white, [0.580_688_88; 3], 1e-5, "hdr10_paper_white");

    // Chromaticity matrices: Linear sRGB -> XYZ row 1 matches Rec.709 luminance weights [0.2126, 0.7152, 0.0722].
    let m_srgb_xyz = linear_srgb_to_xyz_matrix();
    assert_close(m_srgb_xyz[1][0], 0.212_639, 1e-5, "xyz_y_r");
    assert_close(m_srgb_xyz[1][1], 0.715_169, 1e-5, "xyz_y_g");
    assert_close(m_srgb_xyz[1][2], 0.072_192, 1e-5, "xyz_y_b");

    // Gamut round-trips preserve primaries and D65 white to machine precision.
    let test_colors = [
        [1.0, 1.0, 1.0],
        [0.18, 0.18, 0.18],
        [0.80, 0.25, 0.12],
        [0.10, 0.65, 0.40],
    ];
    for c in test_colors {
        assert_rgb_close(
            linear_display_p3_to_srgb(linear_srgb_to_display_p3(c)),
            c,
            1e-9,
            "p3_rt",
        );
        let rec2020 = linear_srgb_to_rec2020(c);
        assert_rgb_close(linear_rec2020_to_srgb(rec2020), c, 1e-9, "rec2020_rt");
        // Luminance is invariant across D65 RGB spaces!
        assert_close(
            luminance_rec2020(rec2020),
            luminance_rec709(c),
            5e-4,
            "d65_luma_invariance",
        );
        assert_rgb_close(
            acescg_to_linear_srgb(linear_srgb_to_acescg(c)),
            c,
            1e-9,
            "acescg_rt",
        );
    }

    // Macbeth 24 ColorChecker integrity: 24 unique indices, Neutral row 3 monotonically decreasing.
    assert_eq!(MACBETH_24.len(), 24);
    assert_eq!(macbeth_patch(1).unwrap().name, "Dark skin");
    assert_eq!(macbeth_patch(24).unwrap().name, "Black 2 (1.5 D)");
    assert!(macbeth_patch(0).is_none() && macbeth_patch(25).is_none());

    let mut prev_luma = 1.0;
    for idx in 19..=24 {
        let p = macbeth_patch(idx).unwrap();
        let l = p.linear_luminance();
        assert!(
            l < prev_luma,
            "Macbeth neutral row must descend monotonically"
        );
        prev_luma = l;
    }
    // Patch 22 (Neutral 5) linear reflectance is close to 18-20% middle grey.
    let n5 = macbeth_patch(22).unwrap().linear_luminance();
    assert!((0.18..=0.21).contains(&n5), "Neutral 5 luma={n5}");
}

// ============================================================================
// 4. Built-in & On-Disk Preset Library (>= 16 Versioned JSON Presets)
// ============================================================================

#[test]
fn presets_catalog_and_disk_files_are_valid_and_deterministic() {
    let presets = builtin_presets();
    assert!(
        presets.len() >= 16,
        "expected at least 16 presets, found {}",
        presets.len()
    );

    // Ensure every major category is populated.
    let tod_count = presets
        .iter()
        .filter(|p| p.category == PresetCategory::TimeOfDay)
        .count();
    let studio_count = presets
        .iter()
        .filter(|p| {
            matches!(
                p.category,
                PresetCategory::StudioRig | PresetCategory::LookDevCalibration
            )
        })
        .count();
    let hdri_count = presets
        .iter()
        .filter(|p| p.category == PresetCategory::HdriEnvironment)
        .count();
    let post_count = presets
        .iter()
        .filter(|p| p.category == PresetCategory::PostProcessStack)
        .count();
    assert_eq!(tod_count, 6, "6 time-of-day presets");
    assert!(studio_count >= 4, "at least 4 studio rig presets");
    assert!(hdri_count >= 4, "at least 4 HDRI descriptor presets");
    assert!(post_count >= 4, "at least 4 post-process stack presets");

    let dir = repo_root().join("presets/lookdev");
    let write_assets = std::env::var_os("AETHER_LOOKDEV_WRITE_ASSETS").is_some();
    if write_assets {
        fs::create_dir_all(&dir).unwrap();
        for p in &presets {
            let path = dir.join(format!("{}.lookdev.json", p.id));
            fs::write(&path, p.to_json_pretty().unwrap()).unwrap();
        }
    }

    let mut seen_ids = BTreeSet::new();
    for p in &presets {
        assert!(
            seen_ids.insert(p.id.clone()),
            "duplicate preset id {}",
            p.id
        );
        let (est, report) = validate_preset(p, &format!("presets/lookdev/{}.lookdev.json", p.id));
        assert!(
            report.ok && report.diagnostics.is_empty(),
            "preset '{}' failed validation (est={est:?}):\n{report}",
            p.id
        );
        // JSON round-trip & deterministic hash stability.
        let json = p.to_json_pretty().unwrap();
        let parsed = LookDevPreset::from_json_str(&json).unwrap();
        assert_eq!(&parsed, p);
        assert_eq!(parsed.deterministic_hash(), p.deterministic_hash());
    }

    // Verify all on-disk files load cleanly and match built-in catalog.
    let on_disk = load_presets_dir(&dir).expect("presets/lookdev directory must exist and load");
    assert_eq!(
        on_disk.len(),
        presets.len(),
        "on-disk presets/lookdev count must match builtin_presets()"
    );
    for (path, disk_preset) in &on_disk {
        let builtin = builtin_preset_by_id(&disk_preset.id)
            .unwrap_or_else(|| panic!("unknown on-disk preset {}", disk_preset.id));
        assert_eq!(
            disk_preset,
            &builtin,
            "on-disk {} drifted from catalog; regenerate with AETHER_LOOKDEV_WRITE_ASSETS=1",
            path.display()
        );
        let (_, report) = validate_preset(disk_preset, &path.display().to_string());
        assert!(report.ok, "on-disk {} invalid:\n{report}", path.display());
    }
}

// ============================================================================
// 5. Look-Dev Calibration Stage Scene & Turntable Camera
// ============================================================================

#[test]
fn lookdev_stage_scene_and_turntable_camera_are_valid_and_deterministic() {
    let cam = TurntableCameraSpec::default();
    let generated = generate_lookdev_stage_aether(&cam);
    let generated_again = generate_lookdev_stage_aether(&cam);
    assert_eq!(
        generated, generated_again,
        "scene generation must be deterministic"
    );

    let scene_path = repo_root().join("scenes/lookdev_stage.aether");
    if std::env::var_os("AETHER_LOOKDEV_WRITE_ASSETS").is_some() {
        fs::create_dir_all(scene_path.parent().unwrap()).unwrap();
        fs::write(&scene_path, &generated).unwrap();
    }

    let on_disk = fs::read_to_string(&scene_path)
        .expect("scenes/lookdev_stage.aether must exist")
        .replace("\r\n", "\n");
    assert_eq!(
        on_disk, generated,
        "scenes/lookdev_stage.aether drifted; regenerate with AETHER_LOOKDEV_WRITE_ASSETS=1"
    );

    let report = validate_lookdev_stage_aether(&on_disk, "scenes/lookdev_stage.aether");
    assert!(
        report.ok && report.diagnostics.is_empty(),
        "look-dev stage validation failed:\n{report}"
    );

    // Turntable orbit maths: constant radius, exact 360 deg periodicity, unit look-at quaternion.
    let p0 = cam.evaluate_pose(0.0);
    let p_half = cam.evaluate_pose(10.0); // 10s * 18 deg/s = +180 deg
    let p_full = cam.evaluate_pose(20.0); // 20s * 18 deg/s = +360 deg

    let dist_xz = |eye: [f64; 3]| {
        ((eye[0] - cam.target_m[0]).powi(2) + (eye[2] - cam.target_m[2]).powi(2)).sqrt()
    };
    assert_close(dist_xz(p0.eye_m), cam.radius_m, 1e-9, "turntable_radius_t0");
    assert_close(
        dist_xz(p_half.eye_m),
        cam.radius_m,
        1e-9,
        "turntable_radius_half",
    );
    assert_rgb_close(p0.eye_m, p_full.eye_m, 1e-9, "turntable_full_orbit_return");
    // Half orbit puts camera diametrically opposite in X/Z.
    assert_close(p0.eye_m[0], -p_half.eye_m[0], 1e-9, "turntable_opposite_x");
    assert_close(p0.eye_m[2], -p_half.eye_m[2], 1e-9, "turntable_opposite_z");

    let q_norm: f64 = p0.rotation_xyzw.iter().map(|v| v * v).sum::<f64>().sqrt();
    assert_close(q_norm, 1.0, 1e-9, "turntable_quat_unit");
}

// ============================================================================
// 6. Validation Failures & AE-LKD Diagnostic Codes
// ============================================================================

#[test]
fn validation_emits_coded_errors_for_all_failure_classes() {
    // AE-LKD-0001: malformed JSON
    let (parsed, est, rep_parse) = validate_preset_json("{ not json", "broken.lookdev.json");
    assert!(parsed.is_none() && est.is_none() && !rep_parse.ok);
    assert_eq!(rep_parse.diagnostics[0].code, "AE-LKD-0001");

    // AE-LKD-0002: unsupported schema version
    let mut bad_ver = builtin_preset_by_id("tod_noon").unwrap();
    bad_ver.version = 99;
    let (_, rep_ver) = validate_preset(&bad_ver, "bad_ver.lookdev.json");
    assert!(!rep_ver.ok);
    assert!(rep_ver.diagnostics.iter().any(|d| d.code == "AE-LKD-0002"));

    // AE-LKD-0101: NaN / non-finite parameter
    let mut nan_preset = builtin_preset_by_id("tod_noon").unwrap();
    nan_preset.sun_sky.as_mut().unwrap().sun_illuminance_lux = f64::NAN;
    let (_, rep_nan) = validate_preset(&nan_preset, "nan.lookdev.json");
    assert!(!rep_nan.ok);
    assert!(rep_nan.diagnostics.iter().any(|d| d.code == "AE-LKD-0101"));

    // AE-LKD-0102: out-of-range photometric unit (negative lux + out-of-range Kelvin)
    let mut bad_unit = builtin_preset_by_id("tod_noon").unwrap();
    bad_unit.sun_sky.as_mut().unwrap().sun_kelvin = 500.0; // below 1000 K physical bound
    bad_unit.sun_sky.as_mut().unwrap().sun_illuminance_lux = -100.0;
    let (_, rep_unit) = validate_preset(&bad_unit, "bad_unit.lookdev.json");
    assert!(!rep_unit.ok);
    assert!(
        rep_unit
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0102")
            .count()
            >= 2
    );

    // AE-LKD-0103: out-of-range post-process parameter (invalid LUT size + negative bloom)
    let mut bad_post = builtin_preset_by_id("post_cinematic_agx").unwrap();
    bad_post.post_process.bloom.intensity = -0.5;
    bad_post.post_process.color_grading.lut.size = 19; // not 16/17/32/33/64/65
    let (_, rep_post) = validate_preset(&bad_post, "bad_post.lookdev.json");
    assert!(!rep_post.ok);
    assert!(
        rep_post
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0103")
            .count()
            >= 2
    );

    // AE-LKD-0104: colour management mismatch (SDR output using PQ + paper white > peak)
    let mut bad_cm = builtin_preset_by_id("post_aces_hdr10").unwrap();
    bad_cm.color_management = ColorManagementConfig {
        working_space: ColorSpace::Srgb, // not linear
        output_space: ColorSpace::Srgb,
        transfer_function: TransferFunction::PqSt2084, // invalid for SDR sRGB
        paper_white_nits: 400.0,
        peak_luminance_nits: 200.0, // peak < paper white
        min_luminance_nits: 0.05,
    };
    let (_, rep_cm) = validate_preset(&bad_cm, "bad_cm.lookdev.json");
    assert!(!rep_cm.ok);
    assert!(
        rep_cm
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0104")
            .count()
            >= 3
    );

    // AE-LKD-0201 + AE-LKD-0202: severe over-exposure (noon sun 105k lux shot at EV100 = 4.0)
    // Must emit exposure inconsistent ERROR + clipped whites WARNING.
    let mut overexposed = builtin_preset_by_id("tod_noon").unwrap();
    overexposed.exposure = ExposureConfig::manual(4.0);
    let (est_over, rep_over) = validate_preset(&overexposed, "overexposed.lookdev.json");
    assert!(!rep_over.ok);
    assert!(est_over.tonemapped_white90_srgb >= 0.992);
    assert!(est_over.macbeth_clipped_patches > 0);
    assert!(rep_over.diagnostics.iter().any(|d| d.code == "AE-LKD-0201"));
    assert!(rep_over.diagnostics.iter().any(|d| d.code == "AE-LKD-0202"));

    // AE-LKD-0201 + AE-LKD-0203: severe under-exposure (night 0.3 lux shot at EV100 = 12.0)
    // Must emit exposure inconsistent ERROR + crushed blacks WARNING.
    let mut underexposed = builtin_preset_by_id("tod_night").unwrap();
    underexposed.exposure = ExposureConfig::manual(12.0);
    let (est_under, rep_under) = validate_preset(&underexposed, "underexposed.lookdev.json");
    assert!(!rep_under.ok);
    assert!(est_under.tonemapped_grey18_srgb < 0.05);
    assert!(est_under.macbeth_crushed_patches >= 20);
    assert!(rep_under
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0201"));
    assert!(rep_under
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0203"));

    // AE-LKD-0204: inverted auto-exposure bounds & percentiles
    let mut bad_ae = builtin_preset_by_id("tod_dawn").unwrap();
    bad_ae.exposure.histogram.min_ev100 = 14.0;
    bad_ae.exposure.histogram.max_ev100 = 6.0;
    bad_ae.exposure.histogram.low_percentile = 0.8;
    bad_ae.exposure.histogram.high_percentile = 0.2;
    let (_, rep_ae) = validate_preset(&bad_ae, "bad_ae.lookdev.json");
    assert!(!rep_ae.ok);
    assert!(
        rep_ae
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0204")
            .count()
            >= 2
    );

    // AE-LKD-0301: light budget exceeded on switch_handheld (64 cap)
    let mut too_many = builtin_preset_by_id("studio_neutral_lookdev").unwrap();
    too_many.target_platform_tier = Some("switch_handheld".to_string());
    assert_eq!(platform_max_dynamic_lights("switch_handheld"), Some(64));
    let template = too_many.lights[0].clone();
    while too_many.lights.len() < 70 {
        too_many.lights.push(StudioLight {
            name: format!("extra_{}", too_many.lights.len()),
            role: LightRole::Practical,
            kind: StudioLightKind::Point,
            intensity: LightIntensity::Lumens(10.0),
            ..template.clone()
        });
    }
    let (_, rep_budget) = validate_preset(&too_many, "budget.lookdev.json");
    assert!(rep_budget
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0301"));

    // AE-LKD-0302: invalid HDRI descriptor (non-2:1 equirectangular + peak < mean)
    let mut bad_hdri = builtin_preset_by_id("hdri_studio_small_08").unwrap();
    let h = bad_hdri.hdri.as_mut().unwrap();
    h.projection = HdriProjection::Equirectangular;
    h.resolution = [1024, 1024]; // not 2:1
    h.peak_luminance_nits = 10.0;
    h.mean_luminance_nits = 500.0;
    let (_, rep_hdri) = validate_preset(&bad_hdri, "bad_hdri.lookdev.json");
    assert!(!rep_hdri.ok);
    assert!(
        rep_hdri
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0302")
            .count()
            >= 2
    );

    // AE-LKD-0401: look-dev stage missing required entities
    let broken_stage =
        "aether_scene v1 \"Broken\" next_entity_id=1 next_material_id=1 active_camera=none\n";
    let rep_stage = validate_lookdev_stage_aether(broken_stage, "broken.aether");
    assert!(!rep_stage.ok);
    assert!(rep_stage
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0401"));

    // Verify all emitted reports survive `aether_diag::Report` JSON round-trip (proving every code & fix is registered!).
    for rep in [
        rep_parse, rep_ver, rep_nan, rep_unit, rep_post, rep_cm, rep_over, rep_under, rep_ae,
        rep_budget, rep_hdri, rep_stage,
    ] {
        let json = rep.to_json_string().unwrap();
        let back: aether_diag::Report = serde_json::from_str(&json).unwrap();
        assert_eq!(back, rep);
    }

    // Smoke-check ExposureEstimate determinism on a studio preset.
    let neutral = builtin_preset_by_id("studio_neutral_lookdev").unwrap();
    assert_eq!(
        estimate_scene_exposure(&neutral),
        estimate_scene_exposure(&neutral)
    );
    assert_eq!(neutral.schema, PRESET_SCHEMA);
    assert_eq!(
        neutral.post_process.ambient_occlusion.mode,
        AmbientOcclusionMode::None
    );
    assert_eq!(
        neutral.post_process.color_grading.lut.domain,
        LutDomain::LogHdr
    );
    assert_eq!(neutral.exposure.mode, ExposureMode::ManualEv100);
}

// ============================================================================
// 7. Additional Edge Cases, .aether Grammar Integrity & Determinism
// ============================================================================

#[test]
fn tonemap_negative_and_extreme_hdr_safety_and_f32_parity() {
    use aether_lookdev::tonemap::tonemap_to_display_srgb_f32;

    let configs = [
        TonemapConfig::aces_fitted(),
        TonemapConfig {
            operator: TonemapOperator::AcesNarkowicz,
            ..TonemapConfig::default()
        },
        TonemapConfig::agx(1.0),
        TonemapConfig::agx(1.12),
        TonemapConfig::khronos_neutral(),
        TonemapConfig::filmic_hable(),
    ];
    let extreme_inputs = [
        [-10.0, -0.5, 0.0],
        [-1.0, 0.18, 10_000.0],
        [50_000.0, 50_000.0, 50_000.0],
        [0.0, 100.0, 0.0],
    ];
    for cfg in configs {
        for inp in extreme_inputs {
            let out = tonemap_to_display_srgb(inp, &cfg);
            let out_lin = tonemap_to_linear(inp, &cfg);
            let out_f32 =
                tonemap_to_display_srgb_f32([inp[0] as f32, inp[1] as f32, inp[2] as f32], &cfg);
            for ch in 0..3 {
                assert!(out[ch].is_finite() && (0.0..=1.0).contains(&out[ch]));
                assert!(out_lin[ch].is_finite() && (0.0..=1.0).contains(&out_lin[ch]));
                assert!(out_f32[ch].is_finite() && (0.0..=1.0).contains(&out_f32[ch]));
                assert_close(
                    f64::from(out_f32[ch]),
                    out[ch],
                    1e-5,
                    &format!("f32_parity({:?})[{ch}]", cfg.operator),
                );
            }
        }
    }
}

#[test]
fn validation_additional_edge_cases() {
    // Auto-exposure clamp ceiling too low for noon sun (105k lux -> ~15.5 EV, clamped at 8.0) => AE-LKD-0201 + AE-LKD-0202.
    let mut clamped_noon = builtin_preset_by_id("tod_noon").unwrap();
    clamped_noon.exposure = ExposureConfig::auto_histogram(6.0, -2.0, 8.0, 0.0);
    let (_, rep) = validate_preset(&clamped_noon, "clamped_noon.lookdev.json");
    assert!(!rep.ok);
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-LKD-0201"));
    assert!(rep.diagnostics.iter().any(|d| d.code == "AE-LKD-0202"));

    // Spot light inner cone > outer cone + zero direction => AE-LKD-0102.
    let mut bad_spot = builtin_preset_by_id("studio_noir_lowkey").unwrap();
    bad_spot.lights[0].inner_cone_deg = 55.0;
    bad_spot.lights[0].outer_cone_deg = 30.0;
    bad_spot.lights[0].direction = [0.0, 0.0, 0.0];
    let (_, rep_spot) = validate_preset(&bad_spot, "bad_spot.lookdev.json");
    assert!(!rep_spot.ok);
    assert!(
        rep_spot
            .diagnostics
            .iter()
            .filter(|d| d.code == "AE-LKD-0102")
            .count()
            >= 2
    );

    // Local lights exceeding renderer MAX_POINT_LIGHTS (128) => AE-LKD-0301 even on pc_dx12_ultra.
    let mut renderer_cap = builtin_preset_by_id("studio_neutral_lookdev").unwrap();
    renderer_cap.target_platform_tier = Some("pc_dx12_ultra".to_string());
    let tpl = renderer_cap.lights[0].clone();
    while renderer_cap.lights.len() <= aether_lookdev::RENDERER_MAX_LOCAL_LIGHTS {
        renderer_cap.lights.push(StudioLight {
            name: format!("fill_{}", renderer_cap.lights.len()),
            role: LightRole::Practical,
            kind: StudioLightKind::Point,
            intensity: LightIntensity::Lumens(1.0),
            ..tpl.clone()
        });
    }
    let (_, rep_cap) = validate_preset(&renderer_cap, "renderer_cap.lookdev.json");
    assert!(rep_cap.diagnostics.iter().any(|d| d.code == "AE-LKD-0301"));

    // HDRI-only overexposure (clear meadow 68k lux shot at manual EV100 = 5.0) => AE-LKD-0201 + AE-LKD-0202.
    let mut hdri_over = builtin_preset_by_id("hdri_clear_meadow_noon").unwrap();
    hdri_over.exposure = ExposureConfig::manual(5.0);
    let (_, rep_hdri_over) = validate_preset(&hdri_over, "hdri_over.lookdev.json");
    assert!(!rep_hdri_over.ok);
    assert!(rep_hdri_over
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0201"));
    assert!(rep_hdri_over
        .diagnostics
        .iter()
        .any(|d| d.code == "AE-LKD-0202"));
}

#[test]
fn aether_scene_grammar_and_referential_integrity() {
    let scene_path = repo_root().join("scenes/lookdev_stage.aether");
    let text = fs::read_to_string(&scene_path)
        .unwrap()
        .replace("\r\n", "\n");
    let mut lines = text.lines();
    let header = lines.next().expect("header line");
    assert!(header.starts_with("aether_scene v1 \"LookDevCalibrationStage\" "));

    let mut material_ids = BTreeSet::new();
    let mut entity_ids = BTreeSet::new();
    let mut parent_refs = Vec::new();
    let mut material_refs = Vec::new();
    let mut active_camera: Option<u64> = None;

    for token in header.split_whitespace() {
        if let Some(v) = token.strip_prefix("active_camera=") {
            active_camera = Some(v.parse::<u64>().unwrap());
        }
    }

    let mut block_stack: Vec<&str> = Vec::new();
    for (idx, raw) in text.lines().enumerate().skip(1) {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line == "}" {
            assert!(
                block_stack.pop().is_some(),
                "extra closing brace on line {}",
                idx + 1
            );
            continue;
        }
        if block_stack.is_empty() {
            if line == "weather {" {
                block_stack.push("weather");
            } else if let Some(rest) = line.strip_prefix("material ") {
                assert!(rest.ends_with('{'));
                let id: u64 = rest.split_whitespace().next().unwrap().parse().unwrap();
                assert!(material_ids.insert(id), "duplicate material id {id}");
                block_stack.push("material");
            } else if let Some(rest) = line.strip_prefix("entity ") {
                assert!(rest.ends_with('{'));
                let id: u64 = rest.split_whitespace().next().unwrap().parse().unwrap();
                assert!(entity_ids.insert(id), "duplicate entity id {id}");
                block_stack.push("entity");
            } else {
                panic!("unexpected top-level line {}: {line}", idx + 1);
            }
            continue;
        }

        let top = *block_stack.last().unwrap();
        if top == "entity" {
            match line {
                "mesh {" => {
                    block_stack.push("mesh");
                    continue;
                }
                "light {" => {
                    block_stack.push("light");
                    continue;
                }
                "camera {" => {
                    block_stack.push("camera");
                    continue;
                }
                "script {" => {
                    block_stack.push("script");
                    continue;
                }
                _ => {}
            }
        }

        let (k, v) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("missing '=' on line {}: {line}", idx + 1));
        let k = k.trim();
        let v = v.trim();
        match top {
            "weather" => {
                assert!(
                    matches!(
                        k,
                        "preset"
                            | "time_of_day_hour"
                            | "latitude_deg"
                            | "day_of_year"
                            | "cloud_coverage"
                            | "cloud_density"
                            | "fog_density"
                            | "fog_height_falloff"
                            | "fog_color"
                            | "rain_intensity"
                            | "snow_intensity"
                            | "wind_direction_xz"
                            | "wind_speed"
                            | "gust_strength"
                            | "surface_wetness"
                            | "puddle_level"
                            | "snow_coverage"
                            | "temperature_c"
                            | "humidity"
                    ),
                    "unknown weather key '{k}'"
                );
            }
            "material" => {
                assert!(
                    matches!(
                        k,
                        "preset"
                            | "shader_model"
                            | "base_color"
                            | "metallic"
                            | "roughness"
                            | "emissive"
                            | "ior"
                            | "sss_color"
                            | "sss_strength"
                            | "sss_wrap"
                            | "clearcoat"
                            | "clearcoat_roughness"
                            | "hair_strength"
                            | "hair_primary_shift"
                            | "hair_secondary_shift"
                            | "hair_scatter"
                            | "sheen_strength"
                            | "water_strength"
                            | "water_wave_scale"
                            | "water_wave_speed"
                            | "water_absorption"
                            | "detail_bump"
                            | "alpha_cutoff"
                            | "double_sided"
                            | "alpha_blend"
                    ),
                    "unknown material key '{k}'"
                );
            }
            "entity" => {
                assert!(
                    matches!(
                        k,
                        "parent" | "visible" | "t" | "r" | "s" | "tags" | "material"
                    ),
                    "unknown entity key '{k}'"
                );
                if k == "parent" && v != "none" {
                    parent_refs.push(v.parse::<u64>().unwrap());
                } else if k == "material" {
                    material_refs.push(v.parse::<u64>().unwrap());
                } else if k == "r" {
                    let nums: Vec<f64> = v
                        .trim_matches(['[', ']'])
                        .split(',')
                        .map(|s| s.trim().parse::<f64>().unwrap())
                        .collect();
                    assert_eq!(nums.len(), 4);
                    let norm = nums.iter().map(|x| x * x).sum::<f64>().sqrt();
                    assert_close(norm, 1.0, 1e-4, &format!("unit_quat_line_{}", idx + 1));
                }
            }
            "mesh" => {
                assert!(
                    matches!(
                        k,
                        "asset_path"
                            | "submesh_index"
                            | "lod_bias"
                            | "cast_shadows"
                            | "receive_shadows"
                            | "bounds_min"
                            | "bounds_max"
                    ),
                    "unknown mesh key '{k}'"
                );
            }
            "light" => {
                assert!(
                    matches!(
                        k,
                        "kind"
                            | "color"
                            | "intensity"
                            | "radius"
                            | "inner_cone_deg"
                            | "outer_cone_deg"
                            | "cast_shadows"
                            | "temperature_kelvin"
                            | "area_extent"
                    ),
                    "unknown light key '{k}'"
                );
            }
            "camera" => {
                assert!(
                    matches!(
                        k,
                        "fov_deg"
                            | "znear"
                            | "zfar"
                            | "aperture"
                            | "focus_distance"
                            | "exposure"
                            | "is_primary"
                    ),
                    "unknown camera key '{k}'"
                );
            }
            "script" => {
                assert!(
                    k == "script_id" || k == "enabled" || k.starts_with("var "),
                    "unknown script key '{k}'"
                );
            }
            other => panic!("unexpected block '{other}'"),
        }
    }
    assert!(block_stack.is_empty(), "unclosed blocks: {block_stack:?}");
    assert!(entity_ids.contains(&active_camera.expect("active_camera")));
    for pid in parent_refs {
        assert!(entity_ids.contains(&pid), "dangling parent entity {pid}");
    }
    for mid in material_refs {
        assert!(material_ids.contains(&mid), "dangling material {mid}");
    }
    assert_eq!(
        material_ids.len(),
        44,
        "10 core + 10 ramp + 24 Macbeth materials"
    );
    assert_eq!(entity_ids.len(), 58, "58 calibration stage entities");
}

#[test]
fn determinism_across_repeated_evaluations() {
    let presets = builtin_presets();
    let hashes_a: Vec<u64> = presets
        .iter()
        .map(LookDevPreset::deterministic_hash)
        .collect();
    let hashes_b: Vec<u64> = builtin_presets()
        .iter()
        .map(LookDevPreset::deterministic_hash)
        .collect();
    assert_eq!(hashes_a, hashes_b);

    let samples: Vec<f64> = (0..256).map(|i| 0.05 * (1.08_f64).powi(i % 64)).collect();
    let params = AutoExposureHistogramParams::default();
    let hist_a = solve_histogram_ev100(&samples, 0.25, &params);
    let hist_b = solve_histogram_ev100(&samples, 0.25, &params);
    assert_eq!(hist_a, hist_b);

    let cam = TurntableCameraSpec::default();
    let poses_a: Vec<_> = (0..36)
        .map(|i| cam.evaluate_pose(f64::from(i) * 0.5))
        .collect();
    let poses_b: Vec<_> = (0..36)
        .map(|i| cam.evaluate_pose(f64::from(i) * 0.5))
        .collect();
    assert_eq!(poses_a, poses_b);
}
