//! Versioned lighting, studio rig, HDRI environment, and post-process stack preset format
//! (`aether.lookdev.preset.v1`).

use crate::color::ColorManagementConfig;
use crate::exposure::ExposureConfig;
use crate::tonemap::TonemapConfig;
use crate::units::LightIntensity;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Canonical schema identifier for versioned look-dev presets.
pub const PRESET_SCHEMA: &str = "aether.lookdev.preset.v1";

/// Current numeric schema version.
pub const PRESET_SCHEMA_VERSION: u32 = 1;

/// High-level preset category.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresetCategory {
    /// Outdoor time-of-day physical sun and sky lighting rig.
    TimeOfDay,
    /// Controlled interior studio 3-point or softbox lighting rig.
    StudioRig,
    /// Calibrated HDRI environment map descriptor and lighting metadata.
    HdriEnvironment,
    /// Post-process stack and colour grading / mastering output profile.
    PostProcessStack,
    /// Neutral ground-truth look-dev calibration rig.
    LookDevCalibration,
}

/// Physical outdoor sun, moon, and Bruneton/Hillaire atmosphere rig.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SunSkyRig {
    /// Solar / lunar elevation above the horizon in degrees (`-90..=90`; negative = twilight below horizon).
    pub sun_elevation_deg: f64,
    /// Compass azimuth in degrees (`0` = +Z / North, `90` = +X / East).
    pub sun_azimuth_deg: f64,
    /// Direct solar or lunar illuminance perpendicular to rays (`lux = lm/m²`).
    pub sun_illuminance_lux: f64,
    /// Direct sun or moon correlated colour temperature (`K`).
    pub sun_kelvin: f64,
    /// Angular radius of the solar/lunar disk in degrees (Earth sun ≈ `0.268°`).
    pub sun_angular_radius_deg: f64,
    /// Sky hemisphere diffuse illuminance (`lux = lm/m²`).
    pub sky_illuminance_lux: f64,
    /// Representative sky dome correlated colour temperature (`K`).
    pub sky_kelvin: f64,
    /// Zenith sky luminance proxy (`nits = cd/m²`) for sky-view exposure checks.
    pub sky_zenith_nits: f64,
    /// Rayleigh scattering scale multiplier relative to Earth sea level (`1.0`).
    pub rayleigh_scale: f64,
    /// Mie scattering aerosol multiplier (`1.0` = clean air, `> 2.0` = hazy/humid).
    pub mie_scattering_scale: f64,
    /// Mie forward scattering anisotropy `g` (`-0.95..=0.95`, typical `0.76..=0.85`).
    pub mie_anisotropy_g: f64,
    /// Stratospheric ozone absorption multiplier (`1.0` = Earth standard; gives blue hour glow).
    pub ozone_scale: f64,
    /// Volumetric cloud sky coverage (`0.0..=1.0`).
    pub cloud_coverage: f64,
    /// Volumetric cloud optical density (`0.0..=2.5`).
    pub cloud_density: f64,
    /// Linear ground bounce albedo (`[0, 1]^3`) feeding Bruneton multi-scattering.
    pub ground_albedo: [f64; 3],
    /// Night starfield / airglow intensity multiplier (`0.0..=8.0`).
    pub night_star_intensity: f64,
}

/// Functional lighting role inside a studio or set rig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LightRole {
    /// Primary directional / softbox key light defining form and shadow direction.
    Key,
    /// Secondary fill light lifting shadow contrast ratio.
    Fill,
    /// Edge separation rim or hair backlight.
    Rim,
    /// Background / cyclorama wash light.
    Back,
    /// Simulated floor/wall bounce card.
    Bounce,
    /// Diegetic practical fixture (lamp, monitor, torch).
    Practical,
}

/// Analytical emitter geometry kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudioLightKind {
    /// Infinite parallel rays (`lux`).
    Directional,
    /// Omnidirectional spherical emitter (`lumens` or `candelas`).
    Point,
    /// Conical spotlight (`lumens` or `candelas`).
    Spot,
    /// Rectangular softbox / window emitter (`nits` or `lumens`).
    AreaRect,
    /// Circular softbox / dish emitter (`nits` or `lumens`).
    AreaDisk,
}

/// One physically parameterized light inside a studio or scene lighting rig.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioLight {
    /// Unique identifier within the preset (e.g., `"key_softbox_5600k"`).
    pub name: String,
    /// Lighting design role (`key`, `fill`, `rim`, ...).
    pub role: LightRole,
    /// Emitter geometry kind.
    pub kind: StudioLightKind,
    /// World position in meters (Y-up, subject centered at `[0, 1, 0]`).
    pub position_m: [f64; 3],
    /// World direction vector (direction light travels, normalized during evaluation).
    pub direction: [f64; 3],
    /// Photometric intensity with explicit physical unit.
    pub intensity: LightIntensity,
    /// Correlated colour temperature in Kelvin (`K`).
    pub kelvin: f64,
    /// Optional linear RGB creative tint multiplier (`[1.0, 1.0, 1.0]` = pure Kelvin chromaticity).
    pub color_tint: [f64; 3],
    /// Attenuation / culling influence radius in meters.
    pub radius_m: f64,
    /// Area light `[width_m, height_m]` (ignored for directional/point/spot).
    pub area_size_m: [f64; 2],
    /// Inner full-brightness cone half-angle in degrees (spot only).
    pub inner_cone_deg: f64,
    /// Outer falloff cone half-angle in degrees (spot only).
    pub outer_cone_deg: f64,
    /// Whether this fixture casts shadows.
    pub cast_shadows: bool,
}

/// HDRI panorama projection layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HdriProjection {
    /// 2:1 latitude-longitude equirectangular panorama (Radiance `.hdr` or OpenEXR `.exr`).
    Equirectangular,
    /// 6-face cubemap.
    Cubemap,
}

/// Calibrated HDRI environment descriptor (metadata + photometric anchors, no raw pixels required).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HdriDescriptor {
    /// Stable HDRI identifier (e.g., `"studio_small_08_2k"`).
    pub id: String,
    /// Project-relative path or URL to the linear HDR asset (e.g., `"/scenes/photoreal-studio/studio_small_08_2k.hdr"`).
    pub asset_path: String,
    /// Projection layout.
    pub projection: HdriProjection,
    /// Source panorama pixel dimensions `[width, height]`.
    pub resolution: [u32; 2],
    /// Environment rotation yaw around Y-up in degrees (`[-360, 360]`).
    pub yaw_deg: f64,
    /// Native photographic calibration exposure of the unclipped HDRI capture (`EV100`).
    pub calibrated_ev100: f64,
    /// Maximum unclipped highlight luminance in the HDRI (`nits = cd/m²`, e.g., sun disk or softbox core).
    pub peak_luminance_nits: f64,
    /// Solid-angle-weighted mean sky/environment luminance (`nits = cd/m²`).
    pub mean_luminance_nits: f64,
    /// Integrated upper-hemisphere diffuse irradiance on a horizontal surface (`lux = lm/m²`).
    pub diffuse_irradiance_lux: f64,
    /// Direction toward the brightest dominant light cluster extracted by IBL light splitting.
    pub dominant_light_dir: [f64; 3],
    /// Approximate correlated colour temperature of the dominant light cluster (`K`).
    pub dominant_light_kelvin: f64,
    /// Linear colour space of the stored texels (`"linear_srgb"` or `"aces_cg"`).
    pub color_space: String,
    /// Provenance / capture calibration notes (bracket stops, chrome ball match, license).
    pub provenance_note: String,
}

/// Multi-mip physical HDR bloom configuration (aligns with Jimenez Karis pyramid in `cinema_post.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BloomParams {
    /// Enable bloom pass.
    pub enabled: bool,
    /// Additive bloom intensity (`0.0..=1.0` typical, up to `4.0`).
    pub intensity: f64,
    /// Soft-knee linear HDR extraction threshold (`>= 0.0`, `0.0` = physical energy-conserving scatter).
    pub threshold_linear: f64,
    /// Soft knee transition width (`0.0..=1.0`).
    pub soft_knee: f64,
    /// Pyramid scatter blend factor (`0.0..=1.0`).
    pub scatter: f64,
    /// Horizontal anamorphic lens flare streak intensity (`0.0..=0.5`).
    pub anamorphic_intensity: f64,
    /// Number of progressive downsample/upsample mips (`5` in `cinema_post.rs`).
    pub mip_count: u32,
}

impl Default for BloomParams {
    fn default() -> Self {
        Self {
            enabled: true,
            intensity: 0.20,
            threshold_linear: 1.05,
            soft_knee: 0.50,
            scatter: 0.65,
            anamorphic_intensity: 0.0,
            mip_count: 5,
        }
    }
}

/// Optical `cos^4` lens vignette configuration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VignetteParams {
    /// Enable lens vignette.
    pub enabled: bool,
    /// Falloff strength (`0.0..=1.0`).
    pub intensity: f64,
    /// Edge transition smoothness (`0.05..=1.0`).
    pub smoothness: f64,
    /// Aspect roundness (`0.0` = viewport aspect, `1.0` = circular).
    pub roundness: f64,
}

impl Default for VignetteParams {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.0,
            smoothness: 0.5,
            roundness: 1.0,
        }
    }
}

/// Luminance-adaptive 35mm cinema film grain configuration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FilmGrainParams {
    /// Enable procedural film grain.
    pub enabled: bool,
    /// Grain amplitude (`0.0..=0.05` typical).
    pub intensity: f64,
    /// Midtone weighting bias (`0.0..=1.0`, higher suppresses grain in deep shadows and peak whites).
    pub midtone_bias: f64,
    /// Apparent grain texel size (`0.5..=4.0`).
    pub size_px: f64,
}

impl Default for FilmGrainParams {
    fn default() -> Self {
        Self {
            enabled: false,
            intensity: 0.0,
            midtone_bias: 0.6,
            size_px: 1.0,
        }
    }
}

/// Input domain of a 3D colour-grading LUT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LutDomain {
    /// Log-encoded HDR working domain (ACEScct / Alexa LogC — AAA filmic grading standard).
    LogHdr,
    /// Display-referred sRGB domain (`[0, 1]`).
    DisplaySrgb,
    /// Linear `[0, 1]` domain.
    Linear,
}

/// 3D colour-grading LUT descriptor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LutParams {
    /// Enable 3D LUT application.
    pub enabled: bool,
    /// Optional project-relative `.cube` or packed LUT asset path.
    pub asset_path: Option<String>,
    /// Cube edge dimension (`0` when disabled, otherwise `16`, `17`, `32`, `33`, `64`, or `65`).
    pub size: u32,
    /// Input domain expected by the LUT.
    pub domain: LutDomain,
    /// Blend intensity (`0.0..=1.0`).
    pub intensity: f64,
}

impl Default for LutParams {
    fn default() -> Self {
        Self {
            enabled: false,
            asset_path: None,
            size: 0,
            domain: LutDomain::LogHdr,
            intensity: 0.0,
        }
    }
}

/// White balance, ASC-CDL / lift-gamma-gain, saturation/contrast, and 3D LUT colour grading parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorGradingParams {
    /// White-balance creative temperature shift (`-1.0..=1.0` matches `cinema_post.rs`).
    pub temperature_offset: f64,
    /// White-balance green/magenta tint shift (`-1.0..=1.0`).
    pub tint_offset: f64,
    /// Post-tonemap saturation multiplier (`1.0` = neutral, `0.0` = monochrome).
    pub saturation: f64,
    /// Post-tonemap contrast multiplier (`1.0` = neutral).
    pub contrast: f64,
    /// Shadow lift RGB multiplier (`[1.0, 1.0, 1.0]` = neutral).
    pub shadows_lift: [f64; 3],
    /// Midtone gamma RGB multiplier (`[1.0, 1.0, 1.0]` = neutral).
    pub midtones_gamma: [f64; 3],
    /// Highlight gain RGB multiplier (`[1.0, 1.0, 1.0]` = neutral).
    pub highlights_gain: [f64; 3],
    /// Optional 3D colour-grading LUT.
    pub lut: LutParams,
}

impl Default for ColorGradingParams {
    fn default() -> Self {
        Self {
            temperature_offset: 0.0,
            tint_offset: 0.0,
            saturation: 1.0,
            contrast: 1.0,
            shadows_lift: [1.0, 1.0, 1.0],
            midtones_gamma: [1.0, 1.0, 1.0],
            highlights_gain: [1.0, 1.0, 1.0],
            lut: LutParams::default(),
        }
    }
}

/// Physical thin-lens Bokeh Depth-of-Field parameters (aligns with `cinema_post.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DepthOfFieldParams {
    /// Enable Bokeh DoF.
    pub enabled: bool,
    /// Focal plane distance from camera in meters.
    pub focus_distance_m: f64,
    /// Aperture f-stop (`1.4..=22.0`).
    pub aperture_fstop: f64,
    /// Lens focal length in millimeters (`16..=200`).
    pub focal_length_mm: f64,
    /// Sensor height in millimeters (`24.0` = full-frame 35mm, matches `cinema_post.rs`).
    pub sensor_height_mm: f64,
    /// Maximum Circle-of-Confusion blur radius in pixels.
    pub max_bokeh_radius_px: f64,
}

impl Default for DepthOfFieldParams {
    fn default() -> Self {
        Self {
            enabled: false,
            focus_distance_m: 6.0,
            aperture_fstop: 4.0,
            focal_length_mm: 50.0,
            sensor_height_mm: 24.0,
            max_bokeh_radius_px: 10.0,
        }
    }
}

/// Per-pixel velocity shutter motion blur parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionBlurParams {
    /// Enable motion blur.
    pub enabled: bool,
    /// Cinema rotary shutter angle in degrees (`180.0` = standard 1/48s at 24fps).
    pub shutter_angle_deg: f64,
    /// Velocity blur strength multiplier (`0.0..=1.5`).
    pub strength: f64,
    /// Maximum motion blur radius in pixels (`18.0..=24.0`).
    pub max_radius_px: f64,
}

impl Default for MotionBlurParams {
    fn default() -> Self {
        Self {
            enabled: false,
            shutter_angle_deg: 180.0,
            strength: 0.0,
            max_radius_px: 18.0,
        }
    }
}

/// Ambient occlusion technique selector.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmbientOcclusionMode {
    /// Disabled.
    None,
    /// Screen-Space Ambient Occlusion (lightweight fallback).
    Ssao,
    /// Ground-Truth Ambient Occlusion (Jimenez 2016 horizon-based).
    Gtao,
    /// Hardware Ray-Traced Ambient Occlusion (`crates/aether-render/src/rtao.rs`).
    Rtao,
}

/// Ambient occlusion parameters (SSAO / GTAO / RTAO).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AmbientOcclusionParams {
    /// Active AO method.
    pub mode: AmbientOcclusionMode,
    /// World-space occlusion radius in meters (`0.5..=2.0` typical).
    pub radius_m: f64,
    /// Occlusion strength multiplier (`0.0..=2.0`).
    pub intensity: f64,
    /// Distance falloff exponent (`1.0..=4.0`).
    pub falloff_power: f64,
    /// Enable Jimenez multi-bounce coloured AO approximation so crevices avoid grey mud.
    pub multi_bounce_color: bool,
}

impl Default for AmbientOcclusionParams {
    fn default() -> Self {
        Self {
            mode: AmbientOcclusionMode::Gtao,
            radius_m: 0.85,
            intensity: 1.0,
            falloff_power: 2.0,
            multi_bounce_color: true,
        }
    }
}

/// Atmospheric distance / volumetric fog mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FogMode {
    /// Disabled.
    None,
    /// Analytical exponential height fog (`post.rs`).
    ExponentialHeight,
    /// 3D camera-frustum volumetric froxel fog (`froxel_fog.rs`).
    VolumetricFroxel,
}

/// Atmospheric fog and crepuscular shaft (god-ray) parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FogParams {
    /// Active fog model.
    pub mode: FogMode,
    /// Extinction density coefficient (`1/m`, `0.0` = clear air).
    pub density: f64,
    /// Exponential vertical height falloff (`1/m`).
    pub height_falloff: f64,
    /// Distance from camera where fog begins accumulating (`m`).
    pub start_distance_m: f64,
    /// Maximum fog opacity cap (`0.0..=1.0`).
    pub max_opacity: f64,
    /// Linear Rec.709 in-scattering colour (`[0, 1]^3`).
    pub scattering_color: [f64; 3],
    /// Henyey-Greenstein phase anisotropy `g` (`-0.95..=0.95`).
    pub anisotropy_g: f64,
    /// Crepuscular shaft / god-ray intensity (`0.0..=4.0`).
    pub godray_strength: f64,
}

impl Default for FogParams {
    fn default() -> Self {
        Self {
            mode: FogMode::None,
            density: 0.0,
            height_falloff: 0.08,
            start_distance_m: 3.5,
            max_opacity: 0.92,
            scattering_color: [0.68, 0.76, 0.86],
            anisotropy_g: 0.65,
            godray_strength: 0.0,
        }
    }
}

/// Complete post-process stack configuration.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostProcessStack {
    /// Multi-mip physical HDR bloom.
    pub bloom: BloomParams,
    /// Optical lens vignette.
    pub vignette: VignetteParams,
    /// 35mm cinema film grain.
    pub film_grain: FilmGrainParams,
    /// White-balance, lift/gamma/gain, saturation/contrast, and 3D LUT grading.
    pub color_grading: ColorGradingParams,
    /// Physical thin-lens Bokeh depth of field.
    pub depth_of_field: DepthOfFieldParams,
    /// Per-pixel shutter motion blur.
    pub motion_blur: MotionBlurParams,
    /// SSAO / GTAO / RTAO ambient occlusion.
    pub ambient_occlusion: AmbientOcclusionParams,
    /// Height or volumetric froxel fog.
    pub fog: FogParams,
    /// Linear HDR micro-contrast clarity strength (`0.0..=0.6`, matches `cinema_post.rs`).
    pub clarity_strength: f64,
    /// Subtle optical lens chromatic dispersion (`0.0..=0.006`, matches `cinema_post.rs`).
    pub chromatic_dispersion: f64,
}

impl PostProcessStack {
    /// Zero-bias calibration stack (all creative post effects disabled; identity grading).
    pub fn neutral_calibration() -> Self {
        Self {
            bloom: BloomParams {
                enabled: false,
                intensity: 0.0,
                threshold_linear: 1.0,
                soft_knee: 0.5,
                scatter: 0.5,
                anamorphic_intensity: 0.0,
                mip_count: 5,
            },
            vignette: VignetteParams::default(),
            film_grain: FilmGrainParams::default(),
            color_grading: ColorGradingParams::default(),
            depth_of_field: DepthOfFieldParams::default(),
            motion_blur: MotionBlurParams::default(),
            ambient_occlusion: AmbientOcclusionParams {
                mode: AmbientOcclusionMode::None,
                radius_m: 0.85,
                intensity: 0.0,
                falloff_power: 2.0,
                multi_bounce_color: true,
            },
            fog: FogParams::default(),
            clarity_strength: 0.0,
            chromatic_dispersion: 0.0,
        }
    }
}

impl Default for PostProcessStack {
    fn default() -> Self {
        Self::neutral_calibration()
    }
}

/// Complete versioned lighting & post-process look-dev preset (`aether.lookdev.preset.v1`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LookDevPreset {
    /// Schema identifier (`"aether.lookdev.preset.v1"`).
    pub schema: String,
    /// Schema format version (`1`).
    pub version: u32,
    /// Stable machine identifier (snake_case, matches filename stem).
    pub id: String,
    /// Human-readable preset title.
    pub name: String,
    /// Functional preset category.
    pub category: PresetCategory,
    /// Concise artist-facing summary of lighting intent and use case.
    pub description: String,
    /// Search / workflow tags (e.g., `"exterior"`, `"calibration"`, `"hdr10"`).
    pub tags: Vec<String>,
    /// Optional platform budget tier checked by the validator (e.g., `"pc_min_spec"`, `"switch_handheld"`).
    pub target_platform_tier: Option<String>,
    /// Optional physical outdoor sun/sky atmosphere rig.
    pub sun_sky: Option<SunSkyRig>,
    /// Analytical studio or local light fixtures.
    pub lights: Vec<StudioLight>,
    /// Optional calibrated HDRI environment map descriptor.
    pub hdri: Option<HdriDescriptor>,
    /// Camera exposure model and histogram auto-exposure parameters.
    pub exposure: ExposureConfig,
    /// Display tone-mapping operator and look parameters.
    pub tonemap: TonemapConfig,
    /// Working/output colour spaces and HDR10 luminance mastering configuration.
    pub color_management: ColorManagementConfig,
    /// Post-processing stack (bloom, vignette, grain, grading/LUT, DoF, motion blur, AO, fog).
    pub post_process: PostProcessStack,
}

impl LookDevPreset {
    /// Parse a preset from a JSON string.
    pub fn from_json_str(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }

    /// Serialize this preset to canonical pretty-printed JSON with a trailing newline.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        let mut s = serde_json::to_string_pretty(self)?;
        s.push('\n');
        Ok(s)
    }

    /// Load a preset JSON file from disk.
    pub fn load_file(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let text = fs::read_to_string(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        Self::from_json_str(&text)
            .map_err(|err| format!("failed to parse {}: {err}", path.display()))
    }

    /// Deterministic 64-bit FNV-1a content digest over canonical JSON serialization.
    pub fn deterministic_hash(&self) -> u64 {
        let text = serde_json::to_string(self).unwrap_or_default();
        fnv1a64(text.as_bytes())
    }
}

/// Load all `*.lookdev.json` presets from a directory in deterministic sorted filename order.
pub fn load_presets_dir(dir: impl AsRef<Path>) -> Result<Vec<(PathBuf, LookDevPreset)>, String> {
    let dir = dir.as_ref();
    let entries =
        fs::read_dir(dir).map_err(|err| format!("failed to list {}: {err}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|res| res.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".lookdev.json"))
        })
        .collect();
    paths.sort();

    let mut out = Vec::with_capacity(paths.len());
    for path in paths {
        let preset = LookDevPreset::load_file(&path)?;
        out.push((path, preset));
    }
    Ok(out)
}

/// Deterministic 64-bit FNV-1a hash helper.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}
