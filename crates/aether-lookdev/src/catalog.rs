//! Built-in catalog of 18 physically calibrated AAA look-dev presets
//! (6 time-of-day sun/sky, 4 studio 3-point rigs, 4 HDRI descriptors, 4 post-process stacks).
//!
//! Each preset has a matching canonical JSON file under `presets/lookdev/<id>.lookdev.json`.

use crate::color::ColorManagementConfig;
use crate::exposure::{ExposureConfig, ExposureMode, PhysicalCameraSettings};
use crate::preset::{
    AmbientOcclusionMode, AmbientOcclusionParams, BloomParams, ColorGradingParams,
    DepthOfFieldParams, FilmGrainParams, FogMode, FogParams, HdriDescriptor, HdriProjection,
    LightRole, LookDevPreset, LutDomain, LutParams, MotionBlurParams, PostProcessStack,
    PresetCategory, StudioLight, StudioLightKind, SunSkyRig, VignetteParams, PRESET_SCHEMA,
    PRESET_SCHEMA_VERSION,
};
use crate::tonemap::TonemapConfig;
use crate::units::LightIntensity;

/// Return all 18 curated AAA look-dev presets in deterministic order.
pub fn builtin_presets() -> Vec<LookDevPreset> {
    vec![
        // 6 Time-of-Day Sun/Sky
        tod_dawn(),
        tod_noon(),
        tod_golden_hour(),
        tod_overcast(),
        tod_dusk(),
        tod_night(),
        // 4 Interior Studio 3-Point Rigs
        studio_neutral_lookdev(),
        studio_hero_character(),
        studio_product_highkey(),
        studio_noir_lowkey(),
        // 4 HDRI-Set Descriptors
        hdri_studio_small_08(),
        hdri_clear_meadow_noon(),
        hdri_overcast_courtyard(),
        hdri_neon_alley_night(),
        // 4 Post-Process Stacks
        post_neutral_calibration(),
        post_cinematic_agx(),
        post_aces_hdr10(),
        post_filmic_atmospheric(),
    ]
}

/// Look up a built-in preset by its machine `id`.
pub fn builtin_preset_by_id(id: &str) -> Option<LookDevPreset> {
    builtin_presets().into_iter().find(|p| p.id == id)
}

fn base_preset(
    id: &str,
    name: &str,
    category: PresetCategory,
    description: &str,
    tags: &[&str],
) -> LookDevPreset {
    LookDevPreset {
        schema: PRESET_SCHEMA.to_string(),
        version: PRESET_SCHEMA_VERSION,
        id: id.to_string(),
        name: name.to_string(),
        category,
        description: description.to_string(),
        tags: tags.iter().map(|s| (*s).to_string()).collect(),
        target_platform_tier: Some("pc_min_spec".to_string()),
        sun_sky: None,
        lights: Vec::new(),
        hdri: None,
        exposure: ExposureConfig::default(),
        tonemap: TonemapConfig::default(),
        color_management: ColorManagementConfig::sdr_srgb(),
        post_process: PostProcessStack::neutral_calibration(),
    }
}

fn tod_dawn() -> LookDevPreset {
    let mut p = base_preset(
        "tod_dawn",
        "Time of Day — Civil Dawn",
        PresetCategory::TimeOfDay,
        "Low 4.5 deg sunrise with 2800 K warm grazing sun, cool 8000 K zenith scatter, and light valley mist.",
        &["time_of_day", "exterior", "dawn", "warm_cool"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: 4.5,
        sun_azimuth_deg: 75.0,
        sun_illuminance_lux: 2_500.0,
        sun_kelvin: 2_800.0,
        sun_angular_radius_deg: 0.268,
        sky_illuminance_lux: 1_800.0,
        sky_kelvin: 8_000.0,
        sky_zenith_nits: 320.0,
        rayleigh_scale: 1.05,
        mie_scattering_scale: 1.6,
        mie_anisotropy_g: 0.82,
        ozone_scale: 1.15,
        cloud_coverage: 0.30,
        cloud_density: 0.70,
        ground_albedo: [0.22, 0.24, 0.20],
        night_star_intensity: 0.15,
    });
    p.exposure = ExposureConfig::auto_histogram(10.2, 7.0, 13.5, 0.0);
    p.tonemap = TonemapConfig::agx(1.08);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.24,
        threshold_linear: 1.0,
        soft_knee: 0.55,
        scatter: 0.68,
        anamorphic_intensity: 0.06,
        mip_count: 5,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.85,
        intensity: 0.95,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p.post_process.fog = FogParams {
        mode: FogMode::ExponentialHeight,
        density: 0.008,
        height_falloff: 0.12,
        start_distance_m: 6.0,
        max_opacity: 0.85,
        scattering_color: [0.76, 0.68, 0.64],
        anisotropy_g: 0.76,
        godray_strength: 0.55,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.14,
        smoothness: 0.6,
        roundness: 1.0,
    };
    p
}

fn tod_noon() -> LookDevPreset {
    let mut p = base_preset(
        "tod_noon",
        "Time of Day — Clear Solar Noon",
        PresetCategory::TimeOfDay,
        "High 68 deg clear sky solar noon (105,000 lux direct sun + 22,000 lux sky) calibrated to Sunny 16 physical camera.",
        &["time_of_day", "exterior", "noon", "sunny16"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: 68.0,
        sun_azimuth_deg: 175.0,
        sun_illuminance_lux: 105_000.0,
        sun_kelvin: 5_700.0,
        sun_angular_radius_deg: 0.268,
        sky_illuminance_lux: 22_000.0,
        sky_kelvin: 10_000.0,
        sky_zenith_nits: 4_500.0,
        rayleigh_scale: 1.0,
        mie_scattering_scale: 0.85,
        mie_anisotropy_g: 0.78,
        ozone_scale: 1.0,
        cloud_coverage: 0.18,
        cloud_density: 0.65,
        ground_albedo: [0.28, 0.27, 0.24],
        night_star_intensity: 0.0,
    });
    p.exposure = ExposureConfig {
        mode: ExposureMode::ManualPhysicalCamera,
        manual_ev100: 15.0,
        camera: PhysicalCameraSettings::sunny_16(),
        compensation_ev: 0.0,
        histogram: Default::default(),
        pre_exposure_enabled: true,
    };
    p.tonemap = TonemapConfig::agx(1.10);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.18,
        threshold_linear: 1.15,
        soft_knee: 0.50,
        scatter: 0.60,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.80,
        intensity: 1.0,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p.post_process.clarity_strength = 0.14;
    p
}

fn tod_golden_hour() -> LookDevPreset {
    let mut p = base_preset(
        "tod_golden_hour",
        "Time of Day — Golden Hour",
        PresetCategory::TimeOfDay,
        "10 deg late-afternoon sun (22,000 lux at 3500 K) with volumetric forward-scattered shafts and warm-cool shadow contrast.",
        &["time_of_day", "exterior", "golden_hour", "cinematic"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: 10.0,
        sun_azimuth_deg: 258.0,
        sun_illuminance_lux: 22_000.0,
        sun_kelvin: 3_500.0,
        sun_angular_radius_deg: 0.268,
        sky_illuminance_lux: 6_500.0,
        sky_kelvin: 7_800.0,
        sky_zenith_nits: 1_100.0,
        rayleigh_scale: 1.05,
        mie_scattering_scale: 1.85,
        mie_anisotropy_g: 0.84,
        ozone_scale: 1.1,
        cloud_coverage: 0.35,
        cloud_density: 0.80,
        ground_albedo: [0.30, 0.25, 0.19],
        night_star_intensity: 0.0,
    });
    p.exposure = ExposureConfig::auto_histogram(12.8, 9.5, 15.5, 0.15);
    p.tonemap = TonemapConfig::agx(1.12);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.28,
        threshold_linear: 1.0,
        soft_knee: 0.55,
        scatter: 0.72,
        anamorphic_intensity: 0.12,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.18,
        smoothness: 0.55,
        roundness: 1.0,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.90,
        intensity: 1.0,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p.post_process.fog = FogParams {
        mode: FogMode::VolumetricFroxel,
        density: 0.004,
        height_falloff: 0.08,
        start_distance_m: 8.0,
        max_opacity: 0.82,
        scattering_color: [0.92, 0.74, 0.52],
        anisotropy_g: 0.80,
        godray_strength: 0.85,
    };
    p
}

fn tod_overcast() -> LookDevPreset {
    let mut p = base_preset(
        "tod_overcast",
        "Time of Day — Heavy Overcast",
        PresetCategory::TimeOfDay,
        "Soft shadowless overcast sky dome (18,000 lux at 6800 K) paired with Khronos PBR Neutral for outdoor albedo verification.",
        &["time_of_day", "exterior", "overcast", "albedo_check"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: 42.0,
        sun_azimuth_deg: 160.0,
        sun_illuminance_lux: 4_000.0,
        sun_kelvin: 6_200.0,
        sun_angular_radius_deg: 2.5,
        sky_illuminance_lux: 18_000.0,
        sky_kelvin: 6_800.0,
        sky_zenith_nits: 2_800.0,
        rayleigh_scale: 0.85,
        mie_scattering_scale: 2.4,
        mie_anisotropy_g: 0.62,
        ozone_scale: 1.0,
        cloud_coverage: 0.92,
        cloud_density: 1.45,
        ground_albedo: [0.24, 0.25, 0.25],
        night_star_intensity: 0.0,
    });
    p.exposure = ExposureConfig::auto_histogram(13.2, 10.0, 15.0, 0.0);
    p.tonemap = TonemapConfig::khronos_neutral();
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.10,
        threshold_linear: 1.25,
        soft_knee: 0.50,
        scatter: 0.55,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 1.0,
        intensity: 1.10,
        falloff_power: 1.8,
        multi_bounce_color: true,
    };
    p.post_process.fog = FogParams {
        mode: FogMode::ExponentialHeight,
        density: 0.005,
        height_falloff: 0.06,
        start_distance_m: 12.0,
        max_opacity: 0.88,
        scattering_color: [0.68, 0.72, 0.75],
        anisotropy_g: 0.45,
        godray_strength: 0.0,
    };
    p
}

fn tod_dusk() -> LookDevPreset {
    let mut p = base_preset(
        "tod_dusk",
        "Time of Day — Blue Hour Dusk",
        PresetCategory::TimeOfDay,
        "Post-sunset civil twilight (-1.5 deg sun) dominated by Chappuis ozone blue-hour sky dome (~420 lux at 9200 K).",
        &["time_of_day", "exterior", "dusk", "blue_hour"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: -1.5,
        sun_azimuth_deg: 282.0,
        sun_illuminance_lux: 140.0,
        sun_kelvin: 3_200.0,
        sun_angular_radius_deg: 0.268,
        sky_illuminance_lux: 420.0,
        sky_kelvin: 9_200.0,
        sky_zenith_nits: 85.0,
        rayleigh_scale: 1.10,
        mie_scattering_scale: 1.30,
        mie_anisotropy_g: 0.78,
        ozone_scale: 1.35,
        cloud_coverage: 0.25,
        cloud_density: 0.60,
        ground_albedo: [0.16, 0.18, 0.22],
        night_star_intensity: 0.85,
    });
    p.exposure = ExposureConfig::auto_histogram(7.75, 4.0, 10.5, -0.15);
    p.tonemap = TonemapConfig::agx(1.10);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.26,
        threshold_linear: 0.95,
        soft_knee: 0.55,
        scatter: 0.70,
        anamorphic_intensity: 0.08,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.22,
        smoothness: 0.55,
        roundness: 1.0,
    };
    p.post_process.film_grain = FilmGrainParams {
        enabled: true,
        intensity: 0.008,
        midtone_bias: 0.65,
        size_px: 1.0,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.85,
        intensity: 1.0,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p.post_process.fog = FogParams {
        mode: FogMode::ExponentialHeight,
        density: 0.009,
        height_falloff: 0.10,
        start_distance_m: 5.0,
        max_opacity: 0.86,
        scattering_color: [0.24, 0.34, 0.52],
        anisotropy_g: 0.68,
        godray_strength: 0.15,
    };
    p
}

fn tod_night() -> LookDevPreset {
    let mut p = base_preset(
        "tod_night",
        "Time of Day — Full Moon Night",
        PresetCategory::TimeOfDay,
        "Clear moonlit night (0.30 lux 4200 K moon + 0.08 lux airglow, EV100 ~ -2.6) with dark-adapted auto-exposure.",
        &["time_of_day", "exterior", "night", "moonlight"],
    );
    p.sun_sky = Some(SunSkyRig {
        sun_elevation_deg: 38.0,
        sun_azimuth_deg: 215.0,
        sun_illuminance_lux: 0.30,
        sun_kelvin: 4_200.0,
        sun_angular_radius_deg: 0.259,
        sky_illuminance_lux: 0.08,
        sky_kelvin: 9_500.0,
        sky_zenith_nits: 0.018,
        rayleigh_scale: 1.0,
        mie_scattering_scale: 0.90,
        mie_anisotropy_g: 0.72,
        ozone_scale: 1.0,
        cloud_coverage: 0.15,
        cloud_density: 0.55,
        ground_albedo: [0.12, 0.14, 0.18],
        night_star_intensity: 2.4,
    });
    p.exposure = ExposureConfig::auto_histogram(-2.5, -5.0, 1.0, -0.35);
    p.tonemap = TonemapConfig::agx(1.05);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.30,
        threshold_linear: 0.85,
        soft_knee: 0.60,
        scatter: 0.72,
        anamorphic_intensity: 0.10,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.26,
        smoothness: 0.55,
        roundness: 1.0,
    };
    p.post_process.film_grain = FilmGrainParams {
        enabled: true,
        intensity: 0.016,
        midtone_bias: 0.55,
        size_px: 1.2,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.90,
        intensity: 1.05,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p.post_process.fog = FogParams {
        mode: FogMode::VolumetricFroxel,
        density: 0.006,
        height_falloff: 0.10,
        start_distance_m: 6.0,
        max_opacity: 0.88,
        scattering_color: [0.08, 0.12, 0.20],
        anisotropy_g: 0.60,
        godray_strength: 0.20,
    };
    p
}

fn studio_neutral_lookdev() -> LookDevPreset {
    let mut p = base_preset(
        "studio_neutral_lookdev",
        "Studio Rig — Neutral 5600 K 3-Point Calibration",
        PresetCategory::LookDevCalibration,
        "Unbiased 5600 K 3-point softbox rig (4:1 key/fill ratio) with Khronos PBR Neutral and zero creative grading for asset sign-off.",
        &["studio", "three_point", "calibration", "neutral"],
    );
    p.lights = vec![
        StudioLight {
            name: "key_softbox_5600k".to_string(),
            role: LightRole::Key,
            kind: StudioLightKind::AreaRect,
            position_m: [2.4, 2.8, 2.6],
            direction: [-0.57, -0.43, -0.70],
            intensity: LightIntensity::Nits(4_800.0),
            kelvin: 5_600.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 16.0,
            area_size_m: [1.2, 1.2],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: true,
        },
        StudioLight {
            name: "fill_softbox_6000k".to_string(),
            role: LightRole::Fill,
            kind: StudioLightKind::AreaRect,
            position_m: [-2.8, 1.8, 2.2],
            direction: [0.76, -0.22, -0.61],
            intensity: LightIntensity::Nits(1_150.0),
            kelvin: 6_000.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 16.0,
            area_size_m: [1.8, 1.4],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
        StudioLight {
            name: "rim_spot_5800k".to_string(),
            role: LightRole::Rim,
            kind: StudioLightKind::Spot,
            position_m: [-1.2, 2.6, -2.8],
            direction: [0.35, -0.46, 0.81],
            intensity: LightIntensity::Lumens(4_200.0),
            kelvin: 5_800.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 16.0,
            area_size_m: [0.5, 0.5],
            inner_cone_deg: 24.0,
            outer_cone_deg: 42.0,
            cast_shadows: true,
        },
    ];
    p.exposure = ExposureConfig::manual(8.0);
    p.tonemap = TonemapConfig::khronos_neutral();
    p.post_process = PostProcessStack::neutral_calibration();
    p
}

fn studio_hero_character() -> LookDevPreset {
    let mut p = base_preset(
        "studio_hero_character",
        "Studio Rig — Hero Character 3-Point Portrait",
        PresetCategory::StudioRig,
        "Sculpted 3-point character presentation rig (warm 5200 K key, cool 7000 K fill, crisp 6000 K rim) with AgX Punchy and 85 mm f/2.8 DoF.",
        &["studio", "three_point", "character", "portrait"],
    );
    p.lights = vec![
        StudioLight {
            name: "key_octabox_5200k".to_string(),
            role: LightRole::Key,
            kind: StudioLightKind::AreaDisk,
            position_m: [2.2, 2.4, 2.5],
            direction: [-0.61, -0.39, -0.69],
            intensity: LightIntensity::Nits(6_500.0),
            kelvin: 5_200.0,
            color_tint: [1.0, 0.99, 0.97],
            radius_m: 14.0,
            area_size_m: [1.4, 1.4],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: true,
        },
        StudioLight {
            name: "fill_cool_7000k".to_string(),
            role: LightRole::Fill,
            kind: StudioLightKind::AreaRect,
            position_m: [-2.6, 1.7, 2.0],
            direction: [0.77, -0.21, -0.60],
            intensity: LightIntensity::Nits(1_500.0),
            kelvin: 7_000.0,
            color_tint: [0.96, 0.99, 1.0],
            radius_m: 14.0,
            area_size_m: [1.6, 1.8],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
        StudioLight {
            name: "rim_hair_6000k".to_string(),
            role: LightRole::Rim,
            kind: StudioLightKind::Spot,
            position_m: [-1.4, 2.7, -2.4],
            direction: [0.43, -0.52, 0.74],
            intensity: LightIntensity::Lumens(6_800.0),
            kelvin: 6_000.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 14.0,
            area_size_m: [0.4, 0.4],
            inner_cone_deg: 20.0,
            outer_cone_deg: 36.0,
            cast_shadows: true,
        },
    ];
    p.exposure = ExposureConfig {
        mode: ExposureMode::ManualPhysicalCamera,
        manual_ev100: 8.5,
        camera: PhysicalCameraSettings {
            aperture_fstop: 2.8,
            shutter_speed_s: 1.0 / 60.0,
            iso: 100.0,
        },
        compensation_ev: 0.25,
        histogram: Default::default(),
        pre_exposure_enabled: true,
    };
    p.tonemap = TonemapConfig::agx(1.12);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.18,
        threshold_linear: 1.10,
        soft_knee: 0.50,
        scatter: 0.62,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.18,
        smoothness: 0.58,
        roundness: 1.0,
    };
    p.post_process.depth_of_field = DepthOfFieldParams {
        enabled: true,
        focus_distance_m: 3.6,
        aperture_fstop: 2.8,
        focal_length_mm: 85.0,
        sensor_height_mm: 24.0,
        max_bokeh_radius_px: 10.0,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.65,
        intensity: 0.95,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn studio_product_highkey() -> LookDevPreset {
    let mut p = base_preset(
        "studio_product_highkey",
        "Studio Rig — High-Key Hard-Surface Softbox",
        PresetCategory::StudioRig,
        "Bright wrap-around overhead silk + dual side strip softboxes for clean metallic/roughness specularity inspection.",
        &["studio", "high_key", "hard_surface", "weapons"],
    );
    p.lights = vec![
        StudioLight {
            name: "overhead_silk_5800k".to_string(),
            role: LightRole::Key,
            kind: StudioLightKind::AreaRect,
            position_m: [0.0, 3.4, 0.4],
            direction: [0.0, -0.99, -0.14],
            intensity: LightIntensity::Nits(6_800.0),
            kelvin: 5_800.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 18.0,
            area_size_m: [2.4, 2.4],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: true,
        },
        StudioLight {
            name: "strip_left_5800k".to_string(),
            role: LightRole::Fill,
            kind: StudioLightKind::AreaRect,
            position_m: [-2.4, 1.6, 1.4],
            direction: [0.85, -0.21, -0.49],
            intensity: LightIntensity::Nits(4_500.0),
            kelvin: 5_800.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 16.0,
            area_size_m: [0.6, 2.0],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
        StudioLight {
            name: "strip_right_5800k".to_string(),
            role: LightRole::Fill,
            kind: StudioLightKind::AreaRect,
            position_m: [2.4, 1.6, 1.4],
            direction: [-0.85, -0.21, -0.49],
            intensity: LightIntensity::Nits(4_500.0),
            kelvin: 5_800.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 16.0,
            area_size_m: [0.6, 2.0],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
        StudioLight {
            name: "cyclorama_wash_6000k".to_string(),
            role: LightRole::Back,
            kind: StudioLightKind::AreaRect,
            position_m: [0.0, 2.0, -3.2],
            direction: [0.0, -0.30, 0.95],
            intensity: LightIntensity::Nits(3_200.0),
            kelvin: 6_000.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 18.0,
            area_size_m: [3.0, 2.0],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
    ];
    p.exposure = ExposureConfig {
        mode: ExposureMode::ManualEv100,
        manual_ev100: 10.6,
        camera: PhysicalCameraSettings::default(),
        compensation_ev: 0.30,
        histogram: Default::default(),
        pre_exposure_enabled: true,
    };
    p.tonemap = TonemapConfig::khronos_neutral();
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.12,
        threshold_linear: 1.2,
        soft_knee: 0.45,
        scatter: 0.55,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.clarity_strength = 0.12;
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.60,
        intensity: 0.85,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn studio_noir_lowkey() -> LookDevPreset {
    let mut p = base_preset(
        "studio_noir_lowkey",
        "Studio Rig — Low-Key Chiaroscuro Noir",
        PresetCategory::StudioRig,
        "High-contrast 8:1 tungsten 3200 K hard key spot, restrained 6800 K fill, strong backlight rim, and Hable filmic tone curve.",
        &["studio", "three_point", "low_key", "noir"],
    );
    p.lights = vec![
        StudioLight {
            name: "key_fresnel_3200k".to_string(),
            role: LightRole::Key,
            kind: StudioLightKind::Spot,
            position_m: [2.8, 2.9, 1.6],
            direction: [-0.75, -0.51, -0.43],
            intensity: LightIntensity::Lumens(8_500.0),
            kelvin: 3_200.0,
            color_tint: [1.0, 0.95, 0.88],
            radius_m: 15.0,
            area_size_m: [0.3, 0.3],
            inner_cone_deg: 16.0,
            outer_cone_deg: 28.0,
            cast_shadows: true,
        },
        StudioLight {
            name: "fill_bounce_6800k".to_string(),
            role: LightRole::Fill,
            kind: StudioLightKind::AreaRect,
            position_m: [-3.0, 1.5, 2.4],
            direction: [0.77, -0.13, -0.62],
            intensity: LightIntensity::Nits(420.0),
            kelvin: 6_800.0,
            color_tint: [0.90, 0.96, 1.0],
            radius_m: 15.0,
            area_size_m: [1.4, 1.4],
            inner_cone_deg: 0.0,
            outer_cone_deg: 0.0,
            cast_shadows: false,
        },
        StudioLight {
            name: "rim_backlight_5500k".to_string(),
            role: LightRole::Rim,
            kind: StudioLightKind::Spot,
            position_m: [-1.6, 2.8, -2.6],
            direction: [0.45, -0.50, 0.74],
            intensity: LightIntensity::Lumens(9_200.0),
            kelvin: 5_500.0,
            color_tint: [1.0, 1.0, 1.0],
            radius_m: 15.0,
            area_size_m: [0.35, 0.35],
            inner_cone_deg: 18.0,
            outer_cone_deg: 34.0,
            cast_shadows: true,
        },
    ];
    p.exposure = ExposureConfig {
        mode: ExposureMode::ManualEv100,
        manual_ev100: 8.6,
        camera: PhysicalCameraSettings::default(),
        compensation_ev: -0.45,
        histogram: Default::default(),
        pre_exposure_enabled: true,
    };
    p.tonemap = TonemapConfig::filmic_hable();
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.24,
        threshold_linear: 1.0,
        soft_knee: 0.55,
        scatter: 0.68,
        anamorphic_intensity: 0.08,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.34,
        smoothness: 0.48,
        roundness: 1.0,
    };
    p.post_process.film_grain = FilmGrainParams {
        enabled: true,
        intensity: 0.018,
        midtone_bias: 0.55,
        size_px: 1.15,
    };
    p.post_process.color_grading = ColorGradingParams {
        temperature_offset: -0.04,
        tint_offset: 0.0,
        saturation: 0.86,
        contrast: 1.14,
        shadows_lift: [0.95, 0.97, 1.03],
        midtones_gamma: [1.0, 1.0, 1.0],
        highlights_gain: [1.03, 1.0, 0.96],
        lut: LutParams::default(),
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.90,
        intensity: 1.15,
        falloff_power: 2.2,
        multi_bounce_color: true,
    };
    p
}

fn hdri_studio_small_08() -> LookDevPreset {
    let mut p = base_preset(
        "hdri_studio_small_08",
        "HDRI — Bundled Studio Small 08 (2K)",
        PresetCategory::HdriEnvironment,
        "Calibrated HDRI descriptor for Aether's bundled /scenes/photoreal-studio/studio_small_08_2k.hdr at +60 deg yaw.",
        &["hdri", "studio", "ibl", "bundled"],
    );
    p.hdri = Some(HdriDescriptor {
        id: "studio_small_08_2k".to_string(),
        asset_path: "/scenes/photoreal-studio/studio_small_08_2k.hdr".to_string(),
        projection: HdriProjection::Equirectangular,
        resolution: [2048, 1024],
        yaw_deg: 60.0,
        calibrated_ev100: 8.6,
        peak_luminance_nits: 18_500.0,
        mean_luminance_nits: 260.0,
        diffuse_irradiance_lux: 820.0,
        dominant_light_dir: [0.52, 0.68, 0.52],
        dominant_light_kelvin: 5_400.0,
        color_space: "linear_srgb".to_string(),
        provenance_note: "Poly Haven studio_small_08_2k CC0; bundled with Aether photoreal_studio fixture at +60 deg yaw.".to_string(),
    });
    p.exposure = ExposureConfig::auto_histogram(8.6, 5.0, 12.0, 0.0);
    p.tonemap = TonemapConfig::agx(1.06);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.16,
        threshold_linear: 1.15,
        soft_knee: 0.50,
        scatter: 0.60,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.80,
        intensity: 0.95,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn hdri_clear_meadow_noon() -> LookDevPreset {
    let mut p = base_preset(
        "hdri_clear_meadow_noon",
        "HDRI — Clear Open Meadow Noon (4K)",
        PresetCategory::HdriEnvironment,
        "Unclipped 18-stop clear exterior meadow HDRI descriptor with full solar disk luminance for outdoor reflection tests.",
        &["hdri", "exterior", "noon", "ibl"],
    );
    p.hdri = Some(HdriDescriptor {
        id: "clear_meadow_noon_4k".to_string(),
        asset_path: "assets/hdri/clear_meadow_noon_4k.exr".to_string(),
        projection: HdriProjection::Equirectangular,
        resolution: [4096, 2048],
        yaw_deg: 0.0,
        calibrated_ev100: 14.9,
        peak_luminance_nits: 1_450_000.0,
        mean_luminance_nits: 5_800.0,
        diffuse_irradiance_lux: 68_000.0,
        dominant_light_dir: [0.24, 0.90, 0.36],
        dominant_light_kelvin: 5_700.0,
        color_space: "linear_srgb".to_string(),
        provenance_note: "18-stop bracketed unclipped solar capture; calibrated against 18% Kodak grey card at 68,000 lux.".to_string(),
    });
    p.exposure = ExposureConfig::auto_histogram(14.9, 11.0, 17.5, 0.0);
    p.tonemap = TonemapConfig::aces_fitted();
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.20,
        threshold_linear: 1.20,
        soft_knee: 0.50,
        scatter: 0.65,
        anamorphic_intensity: 0.0,
        mip_count: 5,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.85,
        intensity: 1.0,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn hdri_overcast_courtyard() -> LookDevPreset {
    let mut p = base_preset(
        "hdri_overcast_courtyard",
        "HDRI — Overcast Stone Courtyard (4K)",
        PresetCategory::HdriEnvironment,
        "Diffused 6600 K European stone courtyard HDRI with neutral bounce for unbiased PBR material & skin look-dev.",
        &["hdri", "overcast", "calibration", "ibl"],
    );
    p.hdri = Some(HdriDescriptor {
        id: "overcast_courtyard_4k".to_string(),
        asset_path: "assets/hdri/overcast_courtyard_4k.exr".to_string(),
        projection: HdriProjection::Equirectangular,
        resolution: [4096, 2048],
        yaw_deg: 30.0,
        calibrated_ev100: 12.2,
        peak_luminance_nits: 14_000.0,
        mean_luminance_nits: 3_200.0,
        diffuse_irradiance_lux: 10_500.0,
        dominant_light_dir: [0.08, 0.98, 0.18],
        dominant_light_kelvin: 6_600.0,
        color_space: "linear_srgb".to_string(),
        provenance_note: "White-balanced against ColorChecker Neutral 5; ideal neutral IBL reference for albedo QA.".to_string(),
    });
    p.exposure = ExposureConfig::manual(12.2);
    p.tonemap = TonemapConfig::khronos_neutral();
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.85,
        intensity: 0.90,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn hdri_neon_alley_night() -> LookDevPreset {
    let mut p = base_preset(
        "hdri_neon_alley_night",
        "HDRI — Neon Rain Alley Night (4K)",
        PresetCategory::HdriEnvironment,
        "High-contrast nocturnal urban HDRI mixing 3100 K sodium lamps and vivid cyan/magenta signage for specular & bloom stress testing.",
        &["hdri", "night", "urban", "bloom_stress"],
    );
    p.hdri = Some(HdriDescriptor {
        id: "neon_alley_night_4k".to_string(),
        asset_path: "assets/hdri/neon_alley_night_4k.exr".to_string(),
        projection: HdriProjection::Equirectangular,
        resolution: [4096, 2048],
        yaw_deg: -45.0,
        calibrated_ev100: 3.1,
        peak_luminance_nits: 2_400.0,
        mean_luminance_nits: 4.5,
        diffuse_irradiance_lux: 18.0,
        dominant_light_dir: [-0.62, 0.45, 0.64],
        dominant_light_kelvin: 3_100.0,
        color_space: "linear_srgb".to_string(),
        provenance_note: "12-stop bracketed night urban capture; tests hue stability under high-saturation emissives.".to_string(),
    });
    p.exposure = ExposureConfig::auto_histogram(3.1, -1.0, 7.0, 0.0);
    p.tonemap = TonemapConfig::agx(1.12);
    p.post_process.bloom = BloomParams {
        enabled: true,
        intensity: 0.34,
        threshold_linear: 0.90,
        soft_knee: 0.55,
        scatter: 0.74,
        anamorphic_intensity: 0.22,
        mip_count: 5,
    };
    p.post_process.vignette = VignetteParams {
        enabled: true,
        intensity: 0.24,
        smoothness: 0.52,
        roundness: 1.0,
    };
    p.post_process.film_grain = FilmGrainParams {
        enabled: true,
        intensity: 0.012,
        midtone_bias: 0.60,
        size_px: 1.1,
    };
    p.post_process.ambient_occlusion = AmbientOcclusionParams {
        mode: AmbientOcclusionMode::Gtao,
        radius_m: 0.85,
        intensity: 1.10,
        falloff_power: 2.0,
        multi_bounce_color: true,
    };
    p
}

fn post_neutral_calibration() -> LookDevPreset {
    let mut p = base_preset(
        "post_neutral_calibration",
        "Post Stack — Neutral Calibration (Zero Bias)",
        PresetCategory::PostProcessStack,
        "Identity post-process overlay with Khronos PBR Neutral and all creative effects disabled for ground-truth look-dev comparisons.",
        &["post_process", "calibration", "neutral", "sdr"],
    );
    p.exposure = ExposureConfig::manual(9.0);
    p.tonemap = TonemapConfig::khronos_neutral();
    p.color_management = ColorManagementConfig::sdr_srgb();
    p.post_process = PostProcessStack::neutral_calibration();
    p
}

fn post_cinematic_agx() -> LookDevPreset {
    let mut p = base_preset(
        "post_cinematic_agx",
        "Post Stack — AAA Cinematic AgX",
        PresetCategory::PostProcessStack,
        "Full optical cinema stack aligned with aether-render cinema_post: AgX Punchy, 5-mip Karis bloom, anamorphic glare, 50 mm f/2.8 DoF, 180 deg motion blur, 33^3 Log LUT, and RTAO.",
        &["post_process", "cinematic", "agx", "rtao"],
    );
    p.exposure = ExposureConfig::auto_histogram(10.0, -4.0, 16.0, 0.0);
    p.tonemap = TonemapConfig::agx(1.12);
    p.color_management = ColorManagementConfig::sdr_srgb();
    p.post_process = PostProcessStack {
        bloom: BloomParams {
            enabled: true,
            intensity: 0.26,
            threshold_linear: 1.05,
            soft_knee: 0.50,
            scatter: 0.68,
            anamorphic_intensity: 0.14,
            mip_count: 5,
        },
        vignette: VignetteParams {
            enabled: true,
            intensity: 0.20,
            smoothness: 0.55,
            roundness: 1.0,
        },
        film_grain: FilmGrainParams {
            enabled: true,
            intensity: 0.008,
            midtone_bias: 0.60,
            size_px: 1.0,
        },
        color_grading: ColorGradingParams {
            temperature_offset: 0.02,
            tint_offset: 0.0,
            saturation: 1.02,
            contrast: 1.04,
            shadows_lift: [0.99, 1.0, 1.01],
            midtones_gamma: [1.0, 1.0, 1.0],
            highlights_gain: [1.01, 1.0, 0.99],
            lut: LutParams {
                enabled: true,
                asset_path: Some("assets/luts/aether_cinema_agx_33.cube".to_string()),
                size: 33,
                domain: LutDomain::LogHdr,
                intensity: 0.85,
            },
        },
        depth_of_field: DepthOfFieldParams {
            enabled: true,
            focus_distance_m: 6.0,
            aperture_fstop: 2.8,
            focal_length_mm: 50.0,
            sensor_height_mm: 24.0,
            max_bokeh_radius_px: 10.0,
        },
        motion_blur: MotionBlurParams {
            enabled: true,
            shutter_angle_deg: 180.0,
            strength: 0.65,
            max_radius_px: 18.0,
        },
        ambient_occlusion: AmbientOcclusionParams {
            mode: AmbientOcclusionMode::Rtao,
            radius_m: 0.85,
            intensity: 1.15,
            falloff_power: 2.0,
            multi_bounce_color: true,
        },
        fog: FogParams::default(),
        clarity_strength: 0.20,
        chromatic_dispersion: 0.0014,
    };
    p
}

fn post_aces_hdr10() -> LookDevPreset {
    let mut p = base_preset(
        "post_aces_hdr10",
        "Post Stack — ACES Fitted HDR10 Mastering (1000 nits)",
        PresetCategory::PostProcessStack,
        "Wide-gamut Rec.2020 + SMPTE ST 2084 PQ mastering stack anchored at ITU-R BT.2408 203 nits paper white and 1000 nits peak.",
        &["post_process", "hdr10", "aces", "rec2020"],
    );
    p.exposure = ExposureConfig::auto_histogram(12.0, -4.0, 16.0, 0.0);
    p.tonemap = TonemapConfig::aces_fitted();
    p.color_management = ColorManagementConfig::hdr10_1000_nits();
    p.post_process = PostProcessStack {
        bloom: BloomParams {
            enabled: true,
            intensity: 0.18,
            threshold_linear: 1.25,
            soft_knee: 0.48,
            scatter: 0.62,
            anamorphic_intensity: 0.06,
            mip_count: 5,
        },
        vignette: VignetteParams {
            enabled: true,
            intensity: 0.12,
            smoothness: 0.60,
            roundness: 1.0,
        },
        film_grain: FilmGrainParams {
            enabled: true,
            intensity: 0.005,
            midtone_bias: 0.70,
            size_px: 1.0,
        },
        color_grading: ColorGradingParams {
            temperature_offset: 0.0,
            tint_offset: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            shadows_lift: [1.0, 1.0, 1.0],
            midtones_gamma: [1.0, 1.0, 1.0],
            highlights_gain: [1.0, 1.0, 1.0],
            lut: LutParams {
                enabled: true,
                asset_path: Some("assets/luts/aether_hdr10_master_33.cube".to_string()),
                size: 33,
                domain: LutDomain::LogHdr,
                intensity: 0.70,
            },
        },
        depth_of_field: DepthOfFieldParams::default(),
        motion_blur: MotionBlurParams {
            enabled: true,
            shutter_angle_deg: 180.0,
            strength: 0.50,
            max_radius_px: 18.0,
        },
        ambient_occlusion: AmbientOcclusionParams {
            mode: AmbientOcclusionMode::Gtao,
            radius_m: 0.85,
            intensity: 1.0,
            falloff_power: 2.0,
            multi_bounce_color: true,
        },
        fog: FogParams::default(),
        clarity_strength: 0.10,
        chromatic_dispersion: 0.0,
    };
    p
}

fn post_filmic_atmospheric() -> LookDevPreset {
    let mut p = base_preset(
        "post_filmic_atmospheric",
        "Post Stack — Filmic Hable Atmospheric (Display P3)",
        PresetCategory::PostProcessStack,
        "Uncharted 2 / Hable filmic stack targeting Display P3 SDR with volumetric froxel fog, crepuscular god-rays, and split warm-cool grading.",
        &["post_process", "filmic", "display_p3", "atmospheric"],
    );
    p.exposure = ExposureConfig::auto_histogram(11.0, -3.0, 16.0, 0.0);
    p.tonemap = TonemapConfig::filmic_hable();
    p.color_management = ColorManagementConfig::display_p3_sdr();
    p.post_process = PostProcessStack {
        bloom: BloomParams {
            enabled: true,
            intensity: 0.22,
            threshold_linear: 1.05,
            soft_knee: 0.52,
            scatter: 0.66,
            anamorphic_intensity: 0.04,
            mip_count: 5,
        },
        vignette: VignetteParams {
            enabled: true,
            intensity: 0.16,
            smoothness: 0.55,
            roundness: 1.0,
        },
        film_grain: FilmGrainParams {
            enabled: true,
            intensity: 0.010,
            midtone_bias: 0.62,
            size_px: 1.0,
        },
        color_grading: ColorGradingParams {
            temperature_offset: 0.04,
            tint_offset: -0.02,
            saturation: 1.05,
            contrast: 1.06,
            shadows_lift: [0.95, 0.98, 1.04],
            midtones_gamma: [1.0, 1.0, 1.0],
            highlights_gain: [1.04, 1.01, 0.96],
            lut: LutParams::default(),
        },
        depth_of_field: DepthOfFieldParams::default(),
        motion_blur: MotionBlurParams {
            enabled: true,
            shutter_angle_deg: 180.0,
            strength: 0.55,
            max_radius_px: 18.0,
        },
        ambient_occlusion: AmbientOcclusionParams {
            mode: AmbientOcclusionMode::Gtao,
            radius_m: 0.95,
            intensity: 1.05,
            falloff_power: 2.0,
            multi_bounce_color: true,
        },
        fog: FogParams {
            mode: FogMode::VolumetricFroxel,
            density: 0.007,
            height_falloff: 0.08,
            start_distance_m: 6.0,
            max_opacity: 0.88,
            scattering_color: [0.64, 0.72, 0.82],
            anisotropy_g: 0.74,
            godray_strength: 0.65,
        },
        clarity_strength: 0.12,
        chromatic_dispersion: 0.0008,
    };
    p
}
