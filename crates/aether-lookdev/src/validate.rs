//! Validation of look-dev presets and CPU photometric exposure/clipping estimation.
//!
//! Emits structured [`aether_diag::Report`] findings using registered `AE-LKD-*` codes.

use crate::color::{
    luminance_rec709, ColorSpace, TransferFunction, DIFFUSE_BLACK_LINEAR, DIFFUSE_WHITE_LINEAR,
    MACBETH_24, MIDDLE_GREY_LINEAR,
};
use crate::exposure::ExposureMode;
use crate::preset::{
    AmbientOcclusionMode, FogMode, HdriProjection, LookDevPreset, StudioLight, StudioLightKind,
    PRESET_SCHEMA, PRESET_SCHEMA_VERSION,
};
use crate::tonemap::tonemap_to_display_srgb;
use crate::units::{
    area_nits_to_lux_at_distance, candelas_to_lux_at_distance, ev100_from_luminance,
    exposure_multiplier_from_ev100, lumens_to_candelas_isotropic, lumens_to_candelas_spot,
    lux_on_lambertian_to_nits, LightIntensity, CALIBRATION_K_REFLECTED, KELVIN_MAX_PHYSICAL,
    KELVIN_MIN_PHYSICAL,
};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Maximum local dynamic lights supported by `aether-render`'s `PointLightBlockGpu` (`MAX_POINT_LIGHTS`).
pub const RENDERER_MAX_LOCAL_LIGHTS: usize = 128;

/// Platform tier dynamic light limits aligned with `docs/studio/budgets.json`.
pub fn platform_max_dynamic_lights(tier: &str) -> Option<usize> {
    match tier {
        "pc_dx12_ultra" | "pc_vulkan_ultra" | "playstation5_pro" => Some(4096),
        "mac_apple_silicon" | "xbox_series_x" | "playstation5" | "pcvr_openxr_ultra"
        | "playstation_vr2" | "apple_vision_pro" => Some(2048),
        "xbox_series_s" | "switch2_docked" => Some(1024),
        "pc_min_spec" | "switch2_handheld" | "meta_quest_3" => Some(512),
        "switch_docked" => Some(128),
        "switch_handheld" => Some(64),
        _ => None,
    }
}

/// CPU photometric probe output on standard look-dev calibration targets (`18% grey`, `90% white`, `3.1% black`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExposureEstimate {
    /// True if the preset defines at least one active light source (sun/sky, studio lights, or HDRI).
    pub has_lighting: bool,
    /// Estimated total incident illuminance (`lux`) on a subject-facing calibration card at `[0, 1, 0]`.
    pub total_illuminance_lux: f64,
    /// Estimated Lambertian luminance (`nits`) of an 18% middle-grey card.
    pub grey18_nits: f64,
    /// Estimated Lambertian luminance (`nits`) of a 90% diffuse white card.
    pub white90_nits: f64,
    /// Estimated Lambertian luminance (`nits`) of a 3.1% matte black card (Macbeth Black 2).
    pub black03_nits: f64,
    /// Natural scene EV100 implied by the 18% grey luminance (`K = 12.5`).
    pub implied_scene_ev100: f64,
    /// Active camera effective EV100 (after auto-exposure clamping and compensation).
    pub effective_camera_ev100: f64,
    /// `effective_camera_ev100 - implied_scene_ev100` (positive = darker than metered; negative = brighter).
    pub ev_mismatch_stops: f64,
    /// Linear pre-tonemap exposure multiplier applied to scene nits.
    pub exposure_multiplier: f64,
    /// Exposure-scaled pre-tonemap linear signal of the 90% white card.
    pub exposed_white90_linear: f64,
    /// Exposure-scaled pre-tonemap linear signal of the 18% grey card.
    pub exposed_grey18_linear: f64,
    /// Tonemapped display sRGB luma of the 90% white calibration card (`[0, 1]`).
    pub tonemapped_white90_srgb: f64,
    /// Tonemapped display sRGB luma of the 18% middle-grey calibration card (`[0, 1]`).
    pub tonemapped_grey18_srgb: f64,
    /// Tonemapped display sRGB luma of the 3.1% matte black calibration card (`[0, 1]`).
    pub tonemapped_black03_srgb: f64,
    /// Count of Macbeth 24 patches whose tonemapped sRGB max channel hits `>= 0.995` (clipped).
    pub macbeth_clipped_patches: u32,
    /// Count of Macbeth 24 patches whose tonemapped sRGB luma falls below `0.020` (crushed).
    pub macbeth_crushed_patches: u32,
}

/// Evaluate a deterministic CPU photometric probe for `preset` at canonical look-dev subject origin `[0, 1, 0]`.
pub fn estimate_scene_exposure(preset: &LookDevPreset) -> ExposureEstimate {
    const SUBJECT_POS: [f64; 3] = [0.0, 1.0, 0.0];
    let mut total_lux = 0.0_f64;
    let mut has_lighting = false;

    if let Some(sun) = &preset.sun_sky {
        has_lighting = true;
        let elev_rad = sun.sun_elevation_deg.to_radians();
        // Subject vertical + upward calibration normal receives projected sun plus hemisphere sky.
        let sin_e = elev_rad.sin().max(0.0);
        // Grazing sun near horizon still illuminates a facing vertical card (`cos(elev)`), blended 50/50
        // with horizontal plane (`sin(elev)`) to model a 3D sphere / angled calibration chart.
        let direct_proj = if sun.sun_elevation_deg > -2.0 {
            let horiz = sin_e;
            let vert = elev_rad.cos().max(0.0);
            (0.65 * horiz + 0.35 * vert).max(0.0)
        } else {
            0.0
        };
        let sun_lux = sun.sun_illuminance_lux.max(0.0) * direct_proj;
        let sky_lux = sun.sky_illuminance_lux.max(0.0);
        total_lux += sun_lux + sky_lux;
    }

    for light in &preset.lights {
        has_lighting = true;
        total_lux += estimate_studio_light_lux(light, SUBJECT_POS);
    }

    if let Some(hdri) = &preset.hdri {
        has_lighting = true;
        let hdri_lux = if hdri.diffuse_irradiance_lux > 0.0 {
            hdri.diffuse_irradiance_lux
        } else {
            hdri.mean_luminance_nits.max(0.0) * PI
        };
        total_lux += hdri_lux;
    }

    let grey18_nits = lux_on_lambertian_to_nits(total_lux, MIDDLE_GREY_LINEAR);
    let white90_nits = lux_on_lambertian_to_nits(total_lux, DIFFUSE_WHITE_LINEAR);
    let black03_nits = lux_on_lambertian_to_nits(total_lux, DIFFUSE_BLACK_LINEAR);

    let cal_k = if preset.exposure.histogram.calibration_k.is_finite()
        && preset.exposure.histogram.calibration_k > 0.0
    {
        preset.exposure.histogram.calibration_k
    } else {
        CALIBRATION_K_REFLECTED
    };

    let implied_scene_ev100 = if grey18_nits > 1.0e-7 {
        ev100_from_luminance(grey18_nits, cal_k)
    } else {
        preset.exposure.manual_ev100
    };

    let effective_camera_ev100 = preset.exposure.effective_ev100(if has_lighting {
        Some(implied_scene_ev100)
    } else {
        None
    });

    let ev_mismatch_stops = if has_lighting {
        effective_camera_ev100 - implied_scene_ev100
    } else {
        0.0
    };

    let exposure_multiplier = exposure_multiplier_from_ev100(effective_camera_ev100);
    let exposed_white90_linear = white90_nits * exposure_multiplier;
    let exposed_grey18_linear = grey18_nits * exposure_multiplier;
    let exposed_black03_linear = black03_nits * exposure_multiplier;

    let white_srgb = tonemap_to_display_srgb([exposed_white90_linear; 3], &preset.tonemap);
    let grey_srgb = tonemap_to_display_srgb([exposed_grey18_linear; 3], &preset.tonemap);
    let black_srgb = tonemap_to_display_srgb([exposed_black03_linear; 3], &preset.tonemap);

    let mut macbeth_clipped = 0u32;
    let mut macbeth_crushed = 0u32;
    if has_lighting {
        for patch in MACBETH_24 {
            let lin = patch.linear_rgb();
            let rad = [
                lux_on_lambertian_to_nits(total_lux, lin[0]) * exposure_multiplier,
                lux_on_lambertian_to_nits(total_lux, lin[1]) * exposure_multiplier,
                lux_on_lambertian_to_nits(total_lux, lin[2]) * exposure_multiplier,
            ];
            let disp = tonemap_to_display_srgb(rad, &preset.tonemap);
            let peak = disp[0].max(disp[1]).max(disp[2]);
            let luma = luminance_rec709(disp);
            if peak >= 0.995 {
                macbeth_clipped += 1;
            }
            if luma < 0.020 {
                macbeth_crushed += 1;
            }
        }
    }

    ExposureEstimate {
        has_lighting,
        total_illuminance_lux: total_lux,
        grey18_nits,
        white90_nits,
        black03_nits,
        implied_scene_ev100,
        effective_camera_ev100,
        ev_mismatch_stops,
        exposure_multiplier,
        exposed_white90_linear,
        exposed_grey18_linear,
        tonemapped_white90_srgb: luminance_rec709(white_srgb),
        tonemapped_grey18_srgb: luminance_rec709(grey_srgb),
        tonemapped_black03_srgb: luminance_rec709(black_srgb),
        macbeth_clipped_patches: macbeth_clipped,
        macbeth_crushed_patches: macbeth_crushed,
    }
}

fn estimate_studio_light_lux(light: &StudioLight, target_pos: [f64; 3]) -> f64 {
    let dx = target_pos[0] - light.position_m[0];
    let dy = target_pos[1] - light.position_m[1];
    let dz = target_pos[2] - light.position_m[2];
    let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
    let val = light.intensity.raw().max(0.0);

    // Role coupling weights model a 3D front-facing look-dev target (key & fill hit front face directly,
    // rim/back contribute grazing contour illumination rather than full front-normal irradiance).
    let role_factor = match light.role {
        crate::preset::LightRole::Key => 0.85,
        crate::preset::LightRole::Fill => 0.65,
        crate::preset::LightRole::Bounce => 0.50,
        crate::preset::LightRole::Practical => 0.60,
        crate::preset::LightRole::Rim => 0.20,
        crate::preset::LightRole::Back => 0.15,
    };

    let raw_lux = match (light.kind, light.intensity) {
        (StudioLightKind::Directional, LightIntensity::Lux(lux)) => lux,
        (StudioLightKind::Directional, LightIntensity::Candelas(cd)) => cd,
        (StudioLightKind::Directional, LightIntensity::Nits(nits)) => nits * PI,
        (StudioLightKind::Directional, LightIntensity::Lumens(lm)) => lm,
        (StudioLightKind::Point, LightIntensity::Lumens(lm)) => {
            candelas_to_lux_at_distance(lumens_to_candelas_isotropic(lm), dist)
        }
        (StudioLightKind::Point, LightIntensity::Candelas(cd)) => {
            candelas_to_lux_at_distance(cd, dist)
        }
        (StudioLightKind::Spot, LightIntensity::Lumens(lm)) => {
            let cd = lumens_to_candelas_spot(lm, light.outer_cone_deg.to_radians());
            candelas_to_lux_at_distance(cd, dist)
        }
        (StudioLightKind::Spot, LightIntensity::Candelas(cd)) => {
            candelas_to_lux_at_distance(cd, dist)
        }
        (StudioLightKind::AreaRect | StudioLightKind::AreaDisk, LightIntensity::Nits(nits)) => {
            let w = light.area_size_m[0].max(0.01);
            let h = light.area_size_m[1].max(0.01);
            let area = match light.kind {
                StudioLightKind::AreaRect => w * h,
                StudioLightKind::AreaDisk => PI * 0.25 * w * h,
                _ => w * h,
            };
            area_nits_to_lux_at_distance(nits, area, dist)
        }
        (StudioLightKind::AreaRect | StudioLightKind::AreaDisk, LightIntensity::Lumens(lm)) => {
            // Lambertian area emitter emits into a hemisphere (`pi` projected steradians): `I_0 = Phi / pi`.
            candelas_to_lux_at_distance(lm / PI, dist)
        }
        (_, LightIntensity::Lux(lux)) => lux,
        (_, LightIntensity::Candelas(cd)) => candelas_to_lux_at_distance(cd, dist),
        (_, LightIntensity::Nits(nits)) => area_nits_to_lux_at_distance(nits, 1.0, dist),
    };

    if val <= 0.0 || !raw_lux.is_finite() {
        0.0
    } else {
        raw_lux * role_factor
    }
}

/// Validate raw look-dev preset JSON text, returning both the parsed preset (when valid JSON)
/// and an [`aether_diag::Report`] containing all `AE-LKD-*` diagnostics.
pub fn validate_preset_json(
    json: &str,
    asset_hint: &str,
) -> (Option<LookDevPreset>, Option<ExposureEstimate>, Report) {
    match LookDevPreset::from_json_str(json) {
        Ok(preset) => {
            let (estimate, report) = validate_preset(&preset, asset_hint);
            (Some(preset), Some(estimate), report)
        }
        Err(err) => {
            let diag = Diagnostic::new(&codes::LKD_PARSE, format!("invalid preset JSON: {err}"))
                .with_asset(asset_hint);
            (None, None, Report::single(diag))
        }
    }
}

/// Validate a [`LookDevPreset`] with `aether-diag` coded findings and a CPU photometric probe.
pub fn validate_preset(preset: &LookDevPreset, asset_hint: &str) -> (ExposureEstimate, Report) {
    let mut diags: Vec<Diagnostic> = Vec::new();
    let asset = if asset_hint.is_empty() {
        preset.id.as_str()
    } else {
        asset_hint
    };

    // 1. Schema / version checks
    if preset.schema != PRESET_SCHEMA || preset.version != PRESET_SCHEMA_VERSION {
        diags.push(
            Diagnostic::new(
                &codes::LKD_UNSUPPORTED_VERSION,
                format!(
                    "expected schema '{}' v{}, found '{}' v{}",
                    PRESET_SCHEMA, PRESET_SCHEMA_VERSION, preset.schema, preset.version
                ),
            )
            .with_asset(asset)
            .with_span("schema"),
        );
    }

    // 2. Validate Sun / Sky Rig
    if let Some(sun) = &preset.sun_sky {
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sun_elevation_deg",
            sun.sun_elevation_deg,
            -90.0,
            90.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sun_azimuth_deg",
            sun.sun_azimuth_deg,
            -360.0,
            360.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sun_illuminance_lux",
            sun.sun_illuminance_lux,
            0.0,
            250_000.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sun_kelvin",
            sun.sun_kelvin,
            KELVIN_MIN_PHYSICAL,
            KELVIN_MAX_PHYSICAL,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sun_angular_radius_deg",
            sun.sun_angular_radius_deg,
            0.01,
            15.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sky_illuminance_lux",
            sun.sky_illuminance_lux,
            0.0,
            100_000.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sky_kelvin",
            sun.sky_kelvin,
            KELVIN_MIN_PHYSICAL,
            KELVIN_MAX_PHYSICAL,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.sky_zenith_nits",
            sun.sky_zenith_nits,
            0.0,
            100_000.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.rayleigh_scale",
            sun.rayleigh_scale,
            0.0,
            10.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.mie_scattering_scale",
            sun.mie_scattering_scale,
            0.0,
            20.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.mie_anisotropy_g",
            sun.mie_anisotropy_g,
            -0.95,
            0.99,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.ozone_scale",
            sun.ozone_scale,
            0.0,
            10.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.cloud_coverage",
            sun.cloud_coverage,
            0.0,
            1.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.cloud_density",
            sun.cloud_density,
            0.0,
            2.5,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_rgb_range(
            &mut diags,
            asset,
            "sun_sky.ground_albedo",
            sun.ground_albedo,
            0.0,
            1.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "sun_sky.night_star_intensity",
            sun.night_star_intensity,
            0.0,
            8.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
    }

    // 3. Validate Studio / Local Lights + Budget
    for (idx, light) in preset.lights.iter().enumerate() {
        let prefix = format!("lights[{idx}]");
        for (axis, v) in light.position_m.iter().enumerate() {
            if !v.is_finite() {
                diags.push(
                    Diagnostic::new(&codes::LKD_NON_FINITE, "light position is non-finite")
                        .with_asset(asset)
                        .with_span(format!("{prefix}.position_m[{axis}]")),
                );
            }
        }
        let dir_len_sq: f64 = light.direction.iter().map(|v| v * v).sum();
        if !dir_len_sq.is_finite() || dir_len_sq < 1.0e-8 {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_UNIT_OUT_OF_RANGE,
                    "light direction vector is zero or non-finite",
                )
                .with_asset(asset)
                .with_span(format!("{prefix}.direction")),
            );
        }

        let max_val = match light.intensity {
            LightIntensity::Lux(_) => 250_000.0,
            LightIntensity::Lumens(_) => 10_000_000.0,
            LightIntensity::Candelas(_) => 2_000_000.0,
            LightIntensity::Nits(_) => 2_000_000.0,
        };
        check_finite_range(
            &mut diags,
            asset,
            &format!("{prefix}.intensity({})", light.intensity.unit_name()),
            light.intensity.raw(),
            0.0,
            max_val,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            &format!("{prefix}.kelvin"),
            light.kelvin,
            KELVIN_MIN_PHYSICAL,
            KELVIN_MAX_PHYSICAL,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_rgb_range(
            &mut diags,
            asset,
            &format!("{prefix}.color_tint"),
            light.color_tint,
            0.0,
            4.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            &format!("{prefix}.radius_m"),
            light.radius_m,
            0.05,
            10_000.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        if matches!(
            light.kind,
            StudioLightKind::AreaRect | StudioLightKind::AreaDisk
        ) {
            check_finite_range(
                &mut diags,
                asset,
                &format!("{prefix}.area_size_m[0]"),
                light.area_size_m[0],
                0.01,
                100.0,
                &codes::LKD_UNIT_OUT_OF_RANGE,
            );
            check_finite_range(
                &mut diags,
                asset,
                &format!("{prefix}.area_size_m[1]"),
                light.area_size_m[1],
                0.01,
                100.0,
                &codes::LKD_UNIT_OUT_OF_RANGE,
            );
        }
        if light.kind == StudioLightKind::Spot {
            check_finite_range(
                &mut diags,
                asset,
                &format!("{prefix}.inner_cone_deg"),
                light.inner_cone_deg,
                0.5,
                88.0,
                &codes::LKD_UNIT_OUT_OF_RANGE,
            );
            check_finite_range(
                &mut diags,
                asset,
                &format!("{prefix}.outer_cone_deg"),
                light.outer_cone_deg,
                1.0,
                89.0,
                &codes::LKD_UNIT_OUT_OF_RANGE,
            );
            if light.inner_cone_deg.is_finite()
                && light.outer_cone_deg.is_finite()
                && light.inner_cone_deg > light.outer_cone_deg
            {
                diags.push(
                    Diagnostic::new(
                        &codes::LKD_UNIT_OUT_OF_RANGE,
                        format!(
                            "spot inner_cone_deg ({}) exceeds outer_cone_deg ({})",
                            light.inner_cone_deg, light.outer_cone_deg
                        ),
                    )
                    .with_asset(asset)
                    .with_span(format!("{prefix}.inner_cone_deg")),
                );
            }
        }
    }

    let local_light_count = preset
        .lights
        .iter()
        .filter(|l| l.kind != StudioLightKind::Directional)
        .count();
    if local_light_count > RENDERER_MAX_LOCAL_LIGHTS {
        diags.push(
            Diagnostic::new(
                &codes::LKD_LIGHT_BUDGET,
                format!(
                    "preset has {local_light_count} local lights, exceeding renderer MAX_POINT_LIGHTS ({RENDERER_MAX_LOCAL_LIGHTS})"
                ),
            )
            .with_asset(asset)
            .with_span("lights"),
        );
    }
    if let Some(tier) = preset.target_platform_tier.as_deref() {
        if let Some(cap) = platform_max_dynamic_lights(tier) {
            if preset.lights.len() > cap {
                diags.push(
                    Diagnostic::new(
                        &codes::LKD_LIGHT_BUDGET,
                        format!(
                            "preset has {} lights, exceeding platform tier '{tier}' max_dynamic_lights ({cap})",
                            preset.lights.len()
                        ),
                    )
                    .with_asset(asset)
                    .with_span("lights"),
                );
            }
        }
    }

    // 4. Validate HDRI Descriptor
    if let Some(hdri) = &preset.hdri {
        if hdri.id.trim().is_empty() || hdri.asset_path.trim().is_empty() {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_HDRI_DESCRIPTOR,
                    "HDRI descriptor requires non-empty id and asset_path",
                )
                .with_asset(asset)
                .with_span("hdri.asset_path"),
            );
        }
        let [w, h] = hdri.resolution;
        if w < 2 || h < 1 {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_HDRI_DESCRIPTOR,
                    format!("HDRI resolution [{w}, {h}] is below minimum [2, 1]"),
                )
                .with_asset(asset)
                .with_span("hdri.resolution"),
            );
        } else if hdri.projection == HdriProjection::Equirectangular && w != h * 2 {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_HDRI_DESCRIPTOR,
                    format!(
                        "equirectangular HDRI resolution [{w}, {h}] must have 2:1 aspect ratio"
                    ),
                )
                .with_asset(asset)
                .with_span("hdri.resolution"),
            );
        }
        check_finite_range(
            &mut diags,
            asset,
            "hdri.yaw_deg",
            hdri.yaw_deg,
            -360.0,
            360.0,
            &codes::LKD_HDRI_DESCRIPTOR,
        );
        check_finite_range(
            &mut diags,
            asset,
            "hdri.calibrated_ev100",
            hdri.calibrated_ev100,
            -10.0,
            24.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        if !hdri.mean_luminance_nits.is_finite()
            || !hdri.peak_luminance_nits.is_finite()
            || hdri.mean_luminance_nits <= 0.0
            || hdri.peak_luminance_nits < hdri.mean_luminance_nits
        {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_HDRI_DESCRIPTOR,
                    format!(
                        "HDRI luminance calibration invalid (mean={}, peak={}); expected 0 < mean <= peak",
                        hdri.mean_luminance_nits, hdri.peak_luminance_nits
                    ),
                )
                .with_asset(asset)
                .with_span("hdri.peak_luminance_nits"),
            );
        }
        check_finite_range(
            &mut diags,
            asset,
            "hdri.diffuse_irradiance_lux",
            hdri.diffuse_irradiance_lux,
            0.0,
            250_000.0,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
        check_finite_range(
            &mut diags,
            asset,
            "hdri.dominant_light_kelvin",
            hdri.dominant_light_kelvin,
            KELVIN_MIN_PHYSICAL,
            KELVIN_MAX_PHYSICAL,
            &codes::LKD_UNIT_OUT_OF_RANGE,
        );
    }

    // 5. Validate Exposure & Camera Units
    let exp = &preset.exposure;
    check_finite_range(
        &mut diags,
        asset,
        "exposure.manual_ev100",
        exp.manual_ev100,
        -10.0,
        24.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.compensation_ev",
        exp.compensation_ev,
        -8.0,
        8.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.camera.aperture_fstop",
        exp.camera.aperture_fstop,
        0.7,
        64.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.camera.shutter_speed_s",
        exp.camera.shutter_speed_s,
        1.0e-5,
        60.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.camera.iso",
        exp.camera.iso,
        25.0,
        409_600.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    let h = &exp.histogram;
    check_finite_range(
        &mut diags,
        asset,
        "exposure.histogram.min_ev100",
        h.min_ev100,
        -12.0,
        24.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.histogram.max_ev100",
        h.max_ev100,
        -12.0,
        24.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "exposure.histogram.calibration_k",
        h.calibration_k,
        8.0,
        20.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    if h.min_ev100.is_finite() && h.max_ev100.is_finite() && h.min_ev100 >= h.max_ev100 {
        diags.push(
            Diagnostic::new(
                &codes::LKD_EXPOSURE_RANGE_INVERTED,
                format!(
                    "auto-exposure min_ev100 ({}) must be strictly less than max_ev100 ({})",
                    h.min_ev100, h.max_ev100
                ),
            )
            .with_asset(asset)
            .with_span("exposure.histogram.min_ev100"),
        );
    }
    if !h.low_percentile.is_finite()
        || !h.high_percentile.is_finite()
        || h.low_percentile < 0.0
        || h.high_percentile > 1.0
        || h.low_percentile >= h.high_percentile
    {
        diags.push(
            Diagnostic::new(
                &codes::LKD_EXPOSURE_RANGE_INVERTED,
                format!(
                    "auto-exposure percentiles [{}, {}] must satisfy 0.0 <= low < high <= 1.0",
                    h.low_percentile, h.high_percentile
                ),
            )
            .with_asset(asset)
            .with_span("exposure.histogram.low_percentile"),
        );
    }
    if !(16..=256).contains(&h.histogram_bins) {
        diags.push(
            Diagnostic::new(
                &codes::LKD_EXPOSURE_RANGE_INVERTED,
                format!(
                    "histogram_bins ({}) must be within 16..=256",
                    h.histogram_bins
                ),
            )
            .with_asset(asset)
            .with_span("exposure.histogram.histogram_bins"),
        );
    }
    if !h.min_log2_luminance.is_finite()
        || !h.max_log2_luminance.is_finite()
        || h.min_log2_luminance >= h.max_log2_luminance
    {
        diags.push(
            Diagnostic::new(
                &codes::LKD_EXPOSURE_RANGE_INVERTED,
                "histogram min_log2_luminance must be less than max_log2_luminance",
            )
            .with_asset(asset)
            .with_span("exposure.histogram.min_log2_luminance"),
        );
    }
    if !h.adapt_speed_up_stops_per_s.is_finite()
        || h.adapt_speed_up_stops_per_s <= 0.0
        || !h.adapt_speed_down_stops_per_s.is_finite()
        || h.adapt_speed_down_stops_per_s <= 0.0
    {
        diags.push(
            Diagnostic::new(
                &codes::LKD_EXPOSURE_RANGE_INVERTED,
                "auto-exposure adaptation speeds must be finite and positive",
            )
            .with_asset(asset)
            .with_span("exposure.histogram.adapt_speed_up_stops_per_s"),
        );
    }

    // 6. Validate Tonemap Config
    check_finite_range(
        &mut diags,
        asset,
        "tonemap.agx_punch",
        preset.tonemap.agx_punch,
        0.80,
        1.25,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "tonemap.hable.linear_white_w",
        preset.tonemap.hable.linear_white_w,
        1.0,
        100.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        &mut diags,
        asset,
        "tonemap.hable.exposure_bias",
        preset.tonemap.hable.exposure_bias,
        0.1,
        16.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );

    // 7. Validate Colour Management
    let cm = &preset.color_management;
    if !cm.working_space.is_linear() {
        diags.push(
            Diagnostic::new(
                &codes::LKD_COLOR_SPACE_MISMATCH,
                "working_space must be a linear scene-referred colour space",
            )
            .with_asset(asset)
            .with_span("color_management.working_space"),
        );
    }
    check_finite_range(
        &mut diags,
        asset,
        "color_management.paper_white_nits",
        cm.paper_white_nits,
        40.0,
        1_000.0,
        &codes::LKD_COLOR_SPACE_MISMATCH,
    );
    check_finite_range(
        &mut diags,
        asset,
        "color_management.peak_luminance_nits",
        cm.peak_luminance_nits,
        40.0,
        10_000.0,
        &codes::LKD_COLOR_SPACE_MISMATCH,
    );
    check_finite_range(
        &mut diags,
        asset,
        "color_management.min_luminance_nits",
        cm.min_luminance_nits,
        0.0,
        10.0,
        &codes::LKD_COLOR_SPACE_MISMATCH,
    );
    if cm.peak_luminance_nits.is_finite()
        && cm.paper_white_nits.is_finite()
        && cm.peak_luminance_nits < cm.paper_white_nits
    {
        diags.push(
            Diagnostic::new(
                &codes::LKD_COLOR_SPACE_MISMATCH,
                format!(
                    "peak_luminance_nits ({}) cannot be lower than paper_white_nits ({})",
                    cm.peak_luminance_nits, cm.paper_white_nits
                ),
            )
            .with_asset(asset)
            .with_span("color_management.peak_luminance_nits"),
        );
    }
    match cm.output_space {
        ColorSpace::Rec2020PqHdr10 => {
            if cm.transfer_function != TransferFunction::PqSt2084 {
                diags.push(
                    Diagnostic::new(
                        &codes::LKD_COLOR_SPACE_MISMATCH,
                        "rec2020_pq_hdr10 output space requires transfer_function = pq_st2084",
                    )
                    .with_asset(asset)
                    .with_span("color_management.transfer_function"),
                );
            }
            if cm.peak_luminance_nits < 400.0 {
                diags.push(
                    Diagnostic::new(
                        &codes::LKD_COLOR_SPACE_MISMATCH,
                        format!(
                            "HDR10 peak_luminance_nits ({}) is below DisplayHDR 400 minimum",
                            cm.peak_luminance_nits
                        ),
                    )
                    .with_asset(asset)
                    .with_span("color_management.peak_luminance_nits"),
                );
            }
        }
        ColorSpace::Srgb | ColorSpace::DisplayP3Srgb => {
            if matches!(
                cm.transfer_function,
                TransferFunction::PqSt2084 | TransferFunction::Hlg
            ) {
                diags.push(
                    Diagnostic::new(
                        &codes::LKD_COLOR_SPACE_MISMATCH,
                        "SDR output space cannot use HDR PQ/HLG transfer function",
                    )
                    .with_asset(asset)
                    .with_span("color_management.transfer_function"),
                );
            }
        }
        _ => {}
    }

    // 8. Validate Post-Process Stack
    validate_post_process(&mut diags, asset, preset);

    // 9. CPU Photometric Exposure & Clipping/Crushing Checks
    let estimate = estimate_scene_exposure(preset);
    if estimate.has_lighting {
        // If exposure differs from implied scene EV100 by more than 3.0 stops, the rig and exposure are out of sync.
        if estimate.ev_mismatch_stops.abs() > 3.0 {
            let mode_note = match preset.exposure.mode {
                ExposureMode::AutoHistogram => "auto-exposure clamp range",
                ExposureMode::ManualEv100 => "manual EV100",
                ExposureMode::ManualPhysicalCamera => "physical camera EV100",
            };
            diags.push(
                Diagnostic::new(
                    &codes::LKD_EXPOSURE_INCONSISTENT,
                    format!(
                        "{mode_note} ({:.2} EV100) diverges by {:+.2} stops from scene lighting ({:.2} EV100 at {:.1} lux)",
                        estimate.effective_camera_ev100,
                        estimate.ev_mismatch_stops,
                        estimate.implied_scene_ev100,
                        estimate.total_illuminance_lux
                    ),
                )
                .with_asset(asset)
                .with_span("exposure")
                .with_fix_args(serde_json::json!({
                    "effective_ev100": (estimate.effective_camera_ev100 * 100.0).round() / 100.0,
                    "implied_scene_ev100": (estimate.implied_scene_ev100 * 100.0).round() / 100.0,
                    "suggested_ev100": (estimate.implied_scene_ev100 * 100.0).round() / 100.0,
                })),
            );
        }

        // Clipped whites warning: diffuse 90% white card jammed into clipping ceiling.
        if estimate.tonemapped_white90_srgb >= 0.992 || estimate.exposed_white90_linear > 4.0 {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_CLIPPED_WHITES,
                    format!(
                        "90% diffuse white card clips at sRGB {:.3} (pre-tonemap linear {:.2}); {} Macbeth patches clipped",
                        estimate.tonemapped_white90_srgb,
                        estimate.exposed_white90_linear,
                        estimate.macbeth_clipped_patches
                    ),
                )
                .with_asset(asset)
                .with_span("exposure")
                .with_fix_args(serde_json::json!({
                    "tonemapped_white90_srgb": (estimate.tonemapped_white90_srgb * 1000.0).round() / 1000.0,
                    "exposed_white90_linear": (estimate.exposed_white90_linear * 1000.0).round() / 1000.0,
                    "macbeth_clipped_patches": estimate.macbeth_clipped_patches,
                })),
            );
        }

        // Crushed blacks warning: 18% middle grey crushed too dark or matte black lost into zero.
        let is_low_key = preset.tags.iter().any(|t| t == "low_key" || t == "night");
        let grey_floor = if is_low_key { 0.14 } else { 0.22 };
        let black_floor = if is_low_key { 0.008 } else { 0.018 };
        if estimate.tonemapped_grey18_srgb < grey_floor
            || estimate.tonemapped_black03_srgb < black_floor
        {
            diags.push(
                Diagnostic::new(
                    &codes::LKD_CRUSHED_BLACKS,
                    format!(
                        "shadows crush on reference targets: 18% grey sRGB {:.3} (floor {:.2}), 3.1% black sRGB {:.3} (floor {:.3})",
                        estimate.tonemapped_grey18_srgb,
                        grey_floor,
                        estimate.tonemapped_black03_srgb,
                        black_floor
                    ),
                )
                .with_asset(asset)
                .with_span("exposure")
                .with_fix_args(serde_json::json!({
                    "tonemapped_grey18_srgb": (estimate.tonemapped_grey18_srgb * 1000.0).round() / 1000.0,
                    "tonemapped_black03_srgb": (estimate.tonemapped_black03_srgb * 1000.0).round() / 1000.0,
                    "macbeth_crushed_patches": estimate.macbeth_crushed_patches,
                })),
            );
        }
    }

    (estimate, Report::from_diagnostics(diags))
}

fn validate_post_process(diags: &mut Vec<Diagnostic>, asset: &str, preset: &LookDevPreset) {
    let pp = &preset.post_process;
    check_finite_range(
        diags,
        asset,
        "post_process.bloom.intensity",
        pp.bloom.intensity,
        0.0,
        4.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.bloom.threshold_linear",
        pp.bloom.threshold_linear,
        0.0,
        100.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.bloom.soft_knee",
        pp.bloom.soft_knee,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.bloom.scatter",
        pp.bloom.scatter,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.bloom.anamorphic_intensity",
        pp.bloom.anamorphic_intensity,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    if !(1..=8).contains(&pp.bloom.mip_count) {
        diags.push(
            Diagnostic::new(
                &codes::LKD_POST_OUT_OF_RANGE,
                format!(
                    "bloom.mip_count ({}) must be within 1..=8",
                    pp.bloom.mip_count
                ),
            )
            .with_asset(asset)
            .with_span("post_process.bloom.mip_count"),
        );
    }

    check_finite_range(
        diags,
        asset,
        "post_process.vignette.intensity",
        pp.vignette.intensity,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.vignette.smoothness",
        pp.vignette.smoothness,
        0.01,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.vignette.roundness",
        pp.vignette.roundness,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );

    check_finite_range(
        diags,
        asset,
        "post_process.film_grain.intensity",
        pp.film_grain.intensity,
        0.0,
        0.25,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.film_grain.midtone_bias",
        pp.film_grain.midtone_bias,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.film_grain.size_px",
        pp.film_grain.size_px,
        0.25,
        8.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );

    let cg = &pp.color_grading;
    check_finite_range(
        diags,
        asset,
        "post_process.color_grading.temperature_offset",
        cg.temperature_offset,
        -1.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.color_grading.tint_offset",
        cg.tint_offset,
        -1.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.color_grading.saturation",
        cg.saturation,
        0.0,
        3.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.color_grading.contrast",
        cg.contrast,
        0.2,
        2.5,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_rgb_range(
        diags,
        asset,
        "post_process.color_grading.shadows_lift",
        cg.shadows_lift,
        0.0,
        4.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_rgb_range(
        diags,
        asset,
        "post_process.color_grading.midtones_gamma",
        cg.midtones_gamma,
        0.2,
        4.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_rgb_range(
        diags,
        asset,
        "post_process.color_grading.highlights_gain",
        cg.highlights_gain,
        0.0,
        4.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.color_grading.lut.intensity",
        cg.lut.intensity,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    let valid_lut_size = matches!(cg.lut.size, 0 | 16 | 17 | 32 | 33 | 64 | 65);
    if !valid_lut_size || (cg.lut.enabled && cg.lut.size == 0) {
        diags.push(
            Diagnostic::new(
                &codes::LKD_POST_OUT_OF_RANGE,
                format!(
                    "LUT size ({}) must be 16/17/32/33/64/65 when enabled (or 0 when disabled)",
                    cg.lut.size
                ),
            )
            .with_asset(asset)
            .with_span("post_process.color_grading.lut.size"),
        );
    }

    let dof = &pp.depth_of_field;
    check_finite_range(
        diags,
        asset,
        "post_process.depth_of_field.focus_distance_m",
        dof.focus_distance_m,
        0.1,
        10_000.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.depth_of_field.aperture_fstop",
        dof.aperture_fstop,
        0.7,
        64.0,
        &codes::LKD_UNIT_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.depth_of_field.focal_length_mm",
        dof.focal_length_mm,
        8.0,
        600.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.depth_of_field.sensor_height_mm",
        dof.sensor_height_mm,
        4.0,
        70.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.depth_of_field.max_bokeh_radius_px",
        dof.max_bokeh_radius_px,
        0.0,
        64.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );

    let mb = &pp.motion_blur;
    check_finite_range(
        diags,
        asset,
        "post_process.motion_blur.shutter_angle_deg",
        mb.shutter_angle_deg,
        0.0,
        360.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.motion_blur.strength",
        mb.strength,
        0.0,
        2.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.motion_blur.max_radius_px",
        mb.max_radius_px,
        0.0,
        64.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );

    let ao = &pp.ambient_occlusion;
    if ao.mode != AmbientOcclusionMode::None {
        check_finite_range(
            diags,
            asset,
            "post_process.ambient_occlusion.radius_m",
            ao.radius_m,
            0.01,
            20.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.ambient_occlusion.intensity",
            ao.intensity,
            0.0,
            4.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.ambient_occlusion.falloff_power",
            ao.falloff_power,
            0.25,
            8.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
    }

    let fog = &pp.fog;
    if fog.mode != FogMode::None || fog.density != 0.0 {
        check_finite_range(
            diags,
            asset,
            "post_process.fog.density",
            fog.density,
            0.0,
            10.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.fog.height_falloff",
            fog.height_falloff,
            0.0,
            10.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.fog.start_distance_m",
            fog.start_distance_m,
            0.0,
            5_000.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.fog.max_opacity",
            fog.max_opacity,
            0.0,
            1.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_rgb_range(
            diags,
            asset,
            "post_process.fog.scattering_color",
            fog.scattering_color,
            0.0,
            2.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.fog.anisotropy_g",
            fog.anisotropy_g,
            -0.99,
            0.99,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
        check_finite_range(
            diags,
            asset,
            "post_process.fog.godray_strength",
            fog.godray_strength,
            0.0,
            4.0,
            &codes::LKD_POST_OUT_OF_RANGE,
        );
    }

    check_finite_range(
        diags,
        asset,
        "post_process.clarity_strength",
        pp.clarity_strength,
        0.0,
        1.0,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
    check_finite_range(
        diags,
        asset,
        "post_process.chromatic_dispersion",
        pp.chromatic_dispersion,
        0.0,
        0.02,
        &codes::LKD_POST_OUT_OF_RANGE,
    );
}

fn check_finite_range(
    diags: &mut Vec<Diagnostic>,
    asset: &str,
    span: &str,
    value: f64,
    min: f64,
    max: f64,
    range_code: &'static aether_diag::CodeInfo,
) {
    if !value.is_finite() {
        diags.push(
            Diagnostic::new(
                &codes::LKD_NON_FINITE,
                format!("{span} is non-finite ({value})"),
            )
            .with_asset(asset)
            .with_span(span),
        );
        return;
    }
    if value < min || value > max {
        diags.push(
            Diagnostic::new(
                range_code,
                format!("{span} ({value}) is outside valid range [{min}, {max}]"),
            )
            .with_asset(asset)
            .with_span(span)
            .with_fix_args(serde_json::json!({
                "min": min,
                "max": max,
                "clamped": value.clamp(min, max),
            })),
        );
    }
}

fn check_rgb_range(
    diags: &mut Vec<Diagnostic>,
    asset: &str,
    span: &str,
    rgb: [f64; 3],
    min: f64,
    max: f64,
    range_code: &'static aether_diag::CodeInfo,
) {
    for (i, &c) in rgb.iter().enumerate() {
        check_finite_range(
            diags,
            asset,
            &format!("{span}[{i}]"),
            c,
            min,
            max,
            range_code,
        );
    }
}
