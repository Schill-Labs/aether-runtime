#![warn(missing_docs)]
//! Physically based photometric lighting standards, exposure/tonemap reference maths,
//! colour management, versioned look-dev presets (`aether.lookdev.preset.v1`),
//! look-dev calibration stage generation, and `AE-LKD-*` validation.
//!
//! Pure CPU crate with zero GPU dependency (`aether-diag`, `serde`, `serde_json` only).

pub mod catalog;
pub mod color;
pub mod exposure;
pub mod preset;
pub mod scene;
pub mod tonemap;
pub mod units;
pub mod validate;

pub use catalog::{builtin_preset_by_id, builtin_presets};
pub use color::{
    ColorManagementConfig, ColorSpace, MacbethPatch, TransferFunction, CHROME_ALBEDO_LINEAR,
    CHROME_ROUGHNESS, DIFFUSE_BLACK_LINEAR, DIFFUSE_WHITE_LINEAR, HDR10_PAPER_WHITE_NITS,
    MACBETH_24, MIDDLE_GREY_LINEAR, SDR_REFERENCE_WHITE_NITS,
};
pub use exposure::{
    solve_histogram_ev100, step_adaptation_ev100, AutoExposureHistogramParams, ExposureConfig,
    ExposureMode, HistogramExposureResult, MeteringMode, PhysicalCameraSettings,
};
pub use preset::{
    load_presets_dir, AmbientOcclusionMode, AmbientOcclusionParams, BloomParams,
    ColorGradingParams, DepthOfFieldParams, FilmGrainParams, FogMode, FogParams, HdriDescriptor,
    HdriProjection, LightRole, LookDevPreset, LutDomain, LutParams, MotionBlurParams,
    PostProcessStack, PresetCategory, StudioLight, StudioLightKind, SunSkyRig, VignetteParams,
    PRESET_SCHEMA, PRESET_SCHEMA_VERSION,
};
pub use scene::{
    generate_lookdev_stage_aether, validate_lookdev_stage_aether, TurntableCameraSpec,
    TurntablePose, REQUIRED_STAGE_ENTITIES,
};
pub use tonemap::{
    tonemap_aces_fitted, tonemap_aces_narkowicz, tonemap_agx_display, tonemap_filmic_hable,
    tonemap_khronos_pbr_neutral, tonemap_to_display_srgb, tonemap_to_linear, HableFilmicParams,
    TonemapConfig, TonemapOperator,
};
pub use units::{
    area_nits_to_lux_at_distance, candelas_to_lux_at_distance, ev100_from_camera,
    ev100_from_illuminance, ev100_from_luminance, exposure_multiplier_from_ev100,
    kelvin_to_linear_srgb, lumens_to_candelas_isotropic, lumens_to_candelas_spot,
    luminance_from_ev100, lux_on_lambertian_to_nits, max_luminance_from_ev100, Candela, Ev100,
    Kelvin, LightIntensity, Lumens, Lux, Nits, CALIBRATION_C_INCIDENT, CALIBRATION_K_REFLECTED,
    FROSTBITE_SATURATION_HEADROOM, KELVIN_MAX_PHYSICAL, KELVIN_MIN_PHYSICAL,
};
pub use validate::{
    estimate_scene_exposure, platform_max_dynamic_lights, validate_preset, validate_preset_json,
    ExposureEstimate, RENDERER_MAX_LOCAL_LIGHTS,
};
