//! Regional, ticked, deterministic, replicable weather simulation with data-driven fronts,
//! unified fog/gameplay/AI visibility queries, lightning rod targeting + delayed thunder,
//! material weathering accumulation, and exposed-structure damage callbacks.

use glam::Vec3;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Current JSON schema version accepted by [`WeatherFrontFile::validate`].
pub const WEATHER_FRONT_SCHEMA_VERSION: u32 = 1;

/// Fixed authoritative weather simulation step (20 Hz = 0.05 s) for frame-rate-independent ETAS determinism.
pub const FIXED_WEATHER_DT_S: f32 = 0.05;

/// Maximum fixed steps executed in a single [`RegionalWeatherSim::tick`] call (`4096 * 0.05 s = 204.8 s`).
/// Prevents a huge or bogus `dt_s` from stalling a frame; excess remainder beyond this cap is dropped.
pub const MAX_STEPS_PER_TICK: u32 = 4096;

/// Hard upper bound on undrained pending event queues inside [`RegionalWeatherSim`].
pub const MAX_PENDING_WEATHER_EVENTS: usize = 256;

/// Natural log of 10 (`2.3025851`). Visibility `V` is defined as the distance at which fog
/// reaches 90% opacity (`T = 0.10 = exp(-sigma_t * V)`), so `sigma_t = LN_10 / V`.
pub const VISIBILITY_90_OPACITY_LN: f32 = std::f32::consts::LN_10;

/// Speed of sound in air (m/s) used for lightning-to-thunder delay.
pub const SPEED_OF_SOUND_MPS: f32 = 343.0;

/// Precipitation particle family driven by a front definition.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PrecipitationKind {
    #[default]
    None,
    Rain,
    CorrosiveRain,
    Snow,
    SandAsh,
    Mist,
}

impl PrecipitationKind {
    pub fn to_gpu_id(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Rain => 1,
            Self::CorrosiveRain => 2,
            Self::Snow => 3,
            Self::SandAsh => 4,
            Self::Mist => 5,
        }
    }
}

/// Classification of structural / gameplay damage delivered by a weather front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WeatherDamageKind {
    #[default]
    Wind,
    Corrosive,
    Cold,
    Heat,
    Lightning,
    SnowLoad,
}

/// Lifecycle phase of an active regional weather front.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrontPhase {
    Approaching,
    Active,
    Clearing,
}

/// Data-driven weather front definition loaded from JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FrontDefinition {
    pub id: String,
    pub kind: String,
    #[serde(default = "default_severity")]
    pub severity: u8,
    pub disc_radius_m: f32,
    pub drift_velocity_mps: [f32; 2],
    pub wind_speed_mps: f32,
    #[serde(default)]
    pub gust_strength_mps: f32,
    /// Distance in meters at which fog reaches 90% opacity (`T = 0.10`).
    pub visibility_m: f32,
    pub duration_s: f32,
    #[serde(default)]
    pub lightning_rate_hz: f32,
    #[serde(default = "default_lightning_color")]
    pub lightning_color: [f32; 3],
    pub tint: [f32; 3],
    #[serde(default = "default_approach_sky_tint")]
    pub approach_sky_tint: [f32; 3],
    #[serde(default = "default_approach_light_tint")]
    pub approach_light_tint: [f32; 3],
    #[serde(default = "default_cloud_coverage")]
    pub cloud_coverage: f32,
    #[serde(default = "default_cloud_wall_height")]
    pub cloud_wall_height_m: f32,
    #[serde(default)]
    pub precipitation_kind: PrecipitationKind,
    #[serde(default)]
    pub precipitation_intensity: f32,
    #[serde(default)]
    pub temperature_delta_c: f32,
    #[serde(default)]
    pub damage_per_second: f32,
    #[serde(default)]
    pub damage_kind: WeatherDamageKind,
    #[serde(default)]
    pub warning_lead_s: f32,
    #[serde(default = "default_edge_fade_s")]
    pub edge_fade_s: f32,
    #[serde(default)]
    pub cooldown_s: f32,
    #[serde(default)]
    pub is_severe: bool,
    #[serde(default)]
    pub region_weights: BTreeMap<String, f32>,
}

fn default_severity() -> u8 {
    1
}
fn default_lightning_color() -> [f32; 3] {
    [0.85, 0.92, 1.0]
}
fn default_approach_sky_tint() -> [f32; 3] {
    [0.24, 0.30, 0.42]
}
fn default_approach_light_tint() -> [f32; 3] {
    [0.84, 0.78, 0.62]
}
fn default_cloud_coverage() -> f32 {
    0.85
}
fn default_cloud_wall_height() -> f32 {
    200.0
}
fn default_edge_fade_s() -> f32 {
    45.0
}

/// Baseline climate parameters for a rectangular XZ world region.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RegionClimateDef {
    pub id: String,
    pub bounds_min_xz: [f32; 2],
    pub bounds_max_xz: [f32; 2],
    pub base_temp_day_c: f32,
    pub base_temp_night_c: f32,
    pub clear_visibility_m: f32,
    pub clear_sky_tint: [f32; 3],
    pub clear_fog_tint: [f32; 3],
}

impl RegionClimateDef {
    pub fn contains_xz(&self, x: f32, z: f32) -> bool {
        x >= self.bounds_min_xz[0]
            && x <= self.bounds_max_xz[0]
            && z >= self.bounds_min_xz[1]
            && z <= self.bounds_max_xz[1]
    }

    pub fn center_xz(&self) -> [f32; 2] {
        [
            0.5 * (self.bounds_min_xz[0] + self.bounds_max_xz[0]),
            0.5 * (self.bounds_min_xz[1] + self.bounds_max_xz[1]),
        ]
    }
}

/// Top-level JSON file defining regions and regional weather fronts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherFrontFile {
    pub schema_version: u32,
    #[serde(default = "default_roll_interval_s")]
    pub roll_interval_s: f32,
    #[serde(default = "default_severe_cooldown_s")]
    pub severe_cooldown_s: f32,
    pub regions: Vec<RegionClimateDef>,
    pub fronts: Vec<FrontDefinition>,
}

fn default_roll_interval_s() -> f32 {
    240.0
}
fn default_severe_cooldown_s() -> f32 {
    520.0
}

fn validate_rgb(rgb: [f32; 3], label: &str, errs: &mut Vec<String>) {
    for (idx, c) in rgb.iter().enumerate() {
        if !c.is_finite() || *c < 0.0 || *c > 1.0 {
            errs.push(format!("{label}[{idx}] must be finite in [0.0, 1.0], got {c}"));
        }
    }
}

impl WeatherFrontFile {
    /// Parse JSON text and validate against the schema.
    pub fn from_json_str(json: &str) -> Result<Self, String> {
        let parsed: Self =
            serde_json::from_str(json).map_err(|e| format!("weather front JSON parse error: {e}"))?;
        if let Err(errs) = parsed.validate() {
            return Err(format!(
                "weather front schema validation failed: {}",
                errs.join("; ")
            ));
        }
        Ok(parsed)
    }

    /// Load and validate a weather front definition JSON file from disk.
    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("failed to read weather defs '{}': {e}", path.display()))?;
        Self::from_json_str(&raw)
    }

    /// Validate all schema constraints; returns all violations found.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut errs = Vec::new();
        if self.schema_version != WEATHER_FRONT_SCHEMA_VERSION {
            errs.push(format!(
                "unsupported schema_version {} (expected {})",
                self.schema_version, WEATHER_FRONT_SCHEMA_VERSION
            ));
        }
        if !self.roll_interval_s.is_finite() || self.roll_interval_s <= 0.0 {
            errs.push(format!("roll_interval_s must be > 0, got {}", self.roll_interval_s));
        }
        if !self.severe_cooldown_s.is_finite() || self.severe_cooldown_s < 0.0 {
            errs.push(format!(
                "severe_cooldown_s must be >= 0, got {}",
                self.severe_cooldown_s
            ));
        }
        if self.regions.is_empty() {
            errs.push("regions must not be empty".to_string());
        }
        let mut region_ids = BTreeSet::new();
        for r in &self.regions {
            if r.id.trim().is_empty() {
                errs.push("region id must not be empty".to_string());
            } else if !region_ids.insert(r.id.clone()) {
                errs.push(format!("duplicate region id '{}'", r.id));
            }
            if !r.bounds_min_xz[0].is_finite()
                || !r.bounds_min_xz[1].is_finite()
                || !r.bounds_max_xz[0].is_finite()
                || !r.bounds_max_xz[1].is_finite()
                || r.bounds_min_xz[0] >= r.bounds_max_xz[0]
                || r.bounds_min_xz[1] >= r.bounds_max_xz[1]
            {
                errs.push(format!("region '{}' has invalid bounds", r.id));
            }
            if !r.clear_visibility_m.is_finite()
                || r.clear_visibility_m <= 0.0
                || r.clear_visibility_m > 20_000.0
            {
                errs.push(format!(
                    "region '{}' clear_visibility_m must be in (0, 20000], got {}",
                    r.id, r.clear_visibility_m
                ));
            }
            if !r.base_temp_day_c.is_finite() || !r.base_temp_night_c.is_finite() {
                errs.push(format!(
                    "region '{}' base temperatures must be finite",
                    r.id
                ));
            }
            validate_rgb(r.clear_sky_tint, &format!("region.{}.clear_sky_tint", r.id), &mut errs);
            validate_rgb(r.clear_fog_tint, &format!("region.{}.clear_fog_tint", r.id), &mut errs);
        }

        if self.fronts.is_empty() {
            errs.push("fronts must not be empty".to_string());
        }
        let mut front_ids = BTreeSet::new();
        for f in &self.fronts {
            if f.id.trim().is_empty() {
                errs.push("front id must not be empty".to_string());
            } else if !front_ids.insert(f.id.clone()) {
                errs.push(format!("duplicate front id '{}'", f.id));
            }
            if f.kind.trim().is_empty() {
                errs.push(format!("front '{}' kind must not be empty", f.id));
            }
            if !f.disc_radius_m.is_finite() || f.disc_radius_m <= 0.0 {
                errs.push(format!(
                    "front '{}' disc_radius_m must be > 0, got {}",
                    f.id, f.disc_radius_m
                ));
            }
            if !f.drift_velocity_mps[0].is_finite() || !f.drift_velocity_mps[1].is_finite() {
                errs.push(format!("front '{}' drift_velocity_mps must be finite", f.id));
            }
            if !f.wind_speed_mps.is_finite() || f.wind_speed_mps < 0.0 {
                errs.push(format!(
                    "front '{}' wind_speed_mps must be >= 0, got {}",
                    f.id, f.wind_speed_mps
                ));
            }
            if !f.gust_strength_mps.is_finite() || f.gust_strength_mps < 0.0 {
                errs.push(format!(
                    "front '{}' gust_strength_mps must be >= 0, got {}",
                    f.id, f.gust_strength_mps
                ));
            }
            if !f.cloud_wall_height_m.is_finite() || f.cloud_wall_height_m < 0.0 {
                errs.push(format!(
                    "front '{}' cloud_wall_height_m must be >= 0, got {}",
                    f.id, f.cloud_wall_height_m
                ));
            }
            if !f.temperature_delta_c.is_finite() {
                errs.push(format!(
                    "front '{}' temperature_delta_c must be finite, got {}",
                    f.id, f.temperature_delta_c
                ));
            }
            if !f.visibility_m.is_finite() || f.visibility_m <= 0.0 || f.visibility_m > 20_000.0 {
                errs.push(format!(
                    "front '{}' visibility_m must be in (0, 20000], got {}",
                    f.id, f.visibility_m
                ));
            }
            if !f.duration_s.is_finite() || f.duration_s <= 0.0 {
                errs.push(format!(
                    "front '{}' duration_s must be > 0, got {}",
                    f.id, f.duration_s
                ));
            }
            if !f.lightning_rate_hz.is_finite() || f.lightning_rate_hz < 0.0 {
                errs.push(format!(
                    "front '{}' lightning_rate_hz must be >= 0, got {}",
                    f.id, f.lightning_rate_hz
                ));
            }
            if !f.damage_per_second.is_finite() || f.damage_per_second < 0.0 {
                errs.push(format!(
                    "front '{}' damage_per_second must be >= 0, got {}",
                    f.id, f.damage_per_second
                ));
            }
            if !f.warning_lead_s.is_finite() || f.warning_lead_s < 0.0 {
                errs.push(format!(
                    "front '{}' warning_lead_s must be >= 0, got {}",
                    f.id, f.warning_lead_s
                ));
            }
            if !f.edge_fade_s.is_finite() || f.edge_fade_s < 0.0 {
                errs.push(format!(
                    "front '{}' edge_fade_s must be >= 0, got {}",
                    f.id, f.edge_fade_s
                ));
            }
            if !f.cooldown_s.is_finite() || f.cooldown_s < 0.0 {
                errs.push(format!(
                    "front '{}' cooldown_s must be >= 0, got {}",
                    f.id, f.cooldown_s
                ));
            }
            if !f.cloud_coverage.is_finite() || f.cloud_coverage < 0.0 || f.cloud_coverage > 1.0 {
                errs.push(format!(
                    "front '{}' cloud_coverage must be in [0, 1], got {}",
                    f.id, f.cloud_coverage
                ));
            }
            if !f.precipitation_intensity.is_finite()
                || f.precipitation_intensity < 0.0
                || f.precipitation_intensity > 1.0
            {
                errs.push(format!(
                    "front '{}' precipitation_intensity must be in [0, 1], got {}",
                    f.id, f.precipitation_intensity
                ));
            }
            validate_rgb(f.tint, &format!("front.{}.tint", f.id), &mut errs);
            validate_rgb(
                f.lightning_color,
                &format!("front.{}.lightning_color", f.id),
                &mut errs,
            );
            validate_rgb(
                f.approach_sky_tint,
                &format!("front.{}.approach_sky_tint", f.id),
                &mut errs,
            );
            validate_rgb(
                f.approach_light_tint,
                &format!("front.{}.approach_light_tint", f.id),
                &mut errs,
            );
            for (rid, w) in &f.region_weights {
                if !region_ids.contains(rid) {
                    errs.push(format!(
                        "front '{}' references unknown region '{}'",
                        f.id, rid
                    ));
                }
                if !w.is_finite() || *w < 0.0 {
                    errs.push(format!(
                        "front '{}' weight for '{}' must be >= 0, got {}",
                        f.id, rid, w
                    ));
                }
            }
        }

        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs)
        }
    }

    /// Built-in neutral fallback definitions (used if no external JSON path is loaded).
    pub fn neutral_defaults() -> Self {
        Self::from_json_str(include_str!("../../../assets/weather/example_fronts.json"))
            .expect("built-in assets/weather/example_fronts.json must be valid")
    }
}

/// Hot-reloading store for [`WeatherFrontFile`] JSON definitions.
/// Keeps the last known valid definitions if an on-disk edit fails parsing or validation.
#[derive(Clone, Debug)]
pub struct FrontDefStore {
    path: PathBuf,
    defs: WeatherFrontFile,
    last_mtime: Option<SystemTime>,
    last_sha256: [u8; 32],
    reload_count: u64,
}

impl FrontDefStore {
    pub fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        let bytes = std::fs::read(&path)
            .map_err(|e| format!("failed to read weather defs '{}': {e}", path.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| format!("weather defs '{}' not valid UTF-8: {e}", path.display()))?;
        let defs = WeatherFrontFile::from_json_str(text)?;
        let last_mtime = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok());
        let last_sha256: [u8; 32] = Sha256::digest(&bytes).into();
        Ok(Self {
            path,
            defs,
            last_mtime,
            last_sha256,
            reload_count: 0,
        })
    }

    pub fn defs(&self) -> &WeatherFrontFile {
        &self.defs
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn reload_count(&self) -> u64 {
        self.reload_count
    }

    /// Poll the backing JSON file for changes. Returns `Ok(true)` if reloaded, `Ok(false)` if
    /// unchanged, or `Err(msg)` while preserving the previous valid definitions.
    pub fn poll_reload(&mut self) -> Result<bool, String> {
        let bytes = std::fs::read(&self.path)
            .map_err(|e| format!("failed to read weather defs '{}': {e}", self.path.display()))?;
        let sha: [u8; 32] = Sha256::digest(&bytes).into();
        let mtime = std::fs::metadata(&self.path)
            .ok()
            .and_then(|m| m.modified().ok());
        if sha == self.last_sha256 && mtime == self.last_mtime {
            return Ok(false);
        }
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| format!("weather defs '{}' not valid UTF-8: {e}", self.path.display()))?;
        let next = WeatherFrontFile::from_json_str(text)?;
        self.defs = next;
        self.last_sha256 = sha;
        self.last_mtime = mtime;
        self.reload_count += 1;
        Ok(true)
    }
}

/// Live drifting front instance in the simulation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActiveFront {
    pub instance_id: u64,
    pub def_id: String,
    pub region_id: String,
    pub center_xz: [f32; 2],
    pub radius_m: f32,
    pub drift_velocity_mps: [f32; 2],
    pub phase: FrontPhase,
    /// Seconds elapsed since this front entered its current phase.
    pub phase_elapsed_s: f32,
    /// Active duration (seconds) before transitioning to `Clearing`.
    pub active_duration_s: f32,
    /// Warning lead duration (seconds) before transitioning to `Active`.
    pub warning_lead_s: f32,
    /// Edge/clearing fade duration (seconds).
    pub edge_fade_s: f32,
}

impl ActiveFront {
    /// Temporal weight in `[0, 1]` representing how strongly the front's interior weather applies.
    pub fn active_strength(&self) -> f32 {
        match self.phase {
            FrontPhase::Approaching => 0.0,
            FrontPhase::Active => {
                if self.edge_fade_s <= 1.0e-3 {
                    1.0
                } else {
                    (self.phase_elapsed_s / self.edge_fade_s).clamp(0.0, 1.0)
                }
            }
            FrontPhase::Clearing => {
                if self.edge_fade_s <= 1.0e-3 {
                    0.0
                } else {
                    (1.0 - self.phase_elapsed_s / self.edge_fade_s).clamp(0.0, 1.0)
                }
            }
        }
    }

    /// Approach warning factor in `[0, 1]` during `Approaching`, `1.0` while `Active`, fading on `Clearing`.
    pub fn approach_factor(&self) -> f32 {
        match self.phase {
            FrontPhase::Approaching => {
                if self.warning_lead_s <= 1.0e-3 {
                    1.0
                } else {
                    (self.phase_elapsed_s / self.warning_lead_s).clamp(0.0, 1.0)
                }
            }
            FrontPhase::Active => 1.0,
            FrontPhase::Clearing => self.active_strength(),
        }
    }

    /// Smooth radial disc weight in `[0, 1]` at world position `(x, z)` with edge blending.
    pub fn spatial_weight(&self, x: f32, z: f32) -> f32 {
        let dx = x - self.center_xz[0];
        let dz = z - self.center_xz[1];
        let dist = (dx * dx + dz * dz).sqrt();
        if dist >= self.radius_m {
            return 0.0;
        }
        let drift_speed =
            (self.drift_velocity_mps[0].powi(2) + self.drift_velocity_mps[1].powi(2)).sqrt();
        let fade_band = (drift_speed.max(1.0) * self.edge_fade_s.max(1.0))
            .min(self.radius_m * 0.35)
            .max(1.0);
        let inner = (self.radius_m - fade_band).max(0.0);
        if dist <= inner {
            1.0
        } else {
            let t = ((self.radius_m - dist) / fade_band).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        }
    }
}

/// Instantaneous weather queried at a single world position (`weather_at(pos)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalWeather {
    pub wind_vector: Vec3,
    pub wind_speed_mps: f32,
    /// Distance in meters at which fog reaches 90% opacity.
    pub visibility_m: f32,
    /// Volumetric fog extinction coefficient `sigma_t = ln(10) / visibility_m` (m^-1).
    pub fog_extinction: f32,
    pub precipitation_kind: PrecipitationKind,
    pub precipitation_intensity: f32,
    pub wetness: f32,
    pub puddle_level: f32,
    pub snow_coverage: f32,
    pub temperature_c: f32,
    pub damage_rate: f32,
    pub damage_kind: WeatherDamageKind,
    pub lightning_rate_hz: f32,
    pub tint: [f32; 3],
    pub sky_tint: [f32; 3],
    pub light_tint: [f32; 3],
    pub cloud_coverage: f32,
    /// `[0, 1]` storm approach indicator driven by approaching fronts' warning lead time.
    pub approach_factor: f32,
}

/// Result of `visibility_between(a, b)` shared by fog rendering, gameplay, and AI sight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisibilityQuery {
    pub distance_m: f32,
    pub optical_depth: f32,
    pub transmittance: f32,
    pub opacity: f32,
    /// Equivalent uniform visibility along the segment (`ln(10) * distance / optical_depth`).
    pub effective_visibility_m: f32,
    /// True when optical opacity is below 90% (`transmittance > 0.10`).
    pub can_see: bool,
}

/// Conductive strike target (e.g. lightning rod, tower, tall tree) registered with the weather sim.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningTarget {
    pub entity_id: u64,
    pub position: [f32; 3],
    pub height_m: f32,
    /// Horizontal attraction radius (meters) within which this rod captures strikes.
    pub attraction_radius_m: f32,
    pub is_rod: bool,
}

/// Active visual lightning bolt with procedural jagged polyline segments and short-lived light.
#[derive(Clone, Debug, PartialEq)]
pub struct ActiveLightningBolt {
    pub strike_id: u64,
    pub target_entity_id: Option<u64>,
    pub ground_position: [f32; 3],
    pub sky_position: [f32; 3],
    pub color: [f32; 3],
    pub flash_intensity: f32,
    pub light_intensity: f32,
    pub age_s: f32,
    pub duration_s: f32,
    /// Pairs of `(start, end)` world-space segments forming the main bolt and branches.
    pub segments: Vec<([f32; 3], [f32; 3])>,
}

/// Delayed acoustic thunder cue waiting for sound wave propagation (`distance / 343 m/s`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct PendingThunder {
    strike_position: [f32; 3],
    distance_m: f32,
    remaining_delay_s: f32,
    intensity: f32,
}

/// Audio event emitted by weather simulation for the audio stream to play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WeatherAudioEvent {
    Thunder {
        strike_position: [f32; 3],
        distance_m: f32,
        intensity: f32,
    },
    RainOnRoof {
        intensity: f32,
        sheltered: bool,
    },
    Wind {
        speed_mps: f32,
        direction_xz: [f32; 2],
        intensity: f32,
    },
}

/// Per-object material weathering accumulation read by the material shader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MaterialWeathering {
    pub wetness: f32,
    pub corrosion: f32,
    pub frost: f32,
    pub dirt: f32,
}

impl MaterialWeathering {
    pub fn to_array(self) -> [f32; 4] {
        [
            self.wetness.clamp(0.0, 1.0),
            self.corrosion.clamp(0.0, 1.0),
            self.frost.clamp(0.0, 1.0),
            self.dirt.clamp(0.0, 1.0),
        ]
    }
}

/// Tracked world object receiving per-object weathering and optional exposed damage callbacks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackedWeatherEntity {
    pub entity_id: u64,
    pub position: [f32; 3],
    /// `[0, 1]`: `1.0` = porous (stone, wood, fabric), `0.0` = non-porous (painted/bare metal, glass).
    pub porosity: f32,
    /// True when covered by a roof/shelter (blocks precipitation wetting & overhead corrosive damage).
    pub is_sheltered: bool,
    pub weathering: MaterialWeathering,
}

/// Weather damage event delivered to subscribers (`on_weather_damage(entity, amount, kind)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherDamageEvent {
    pub entity_id: u64,
    pub amount: f32,
    pub kind: WeatherDamageKind,
}

/// Compact network-replicable lightning strike summary.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LightningNet {
    pub strike_id: u64,
    pub ground_position: [f32; 3],
    pub color: [f32; 3],
    pub world_time_s: f64,
}

/// Compact serialisable weather snapshot for 1 Hz server-to-client replication.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeatherReplicationSnapshot {
    pub schema_version: u32,
    pub seed: u64,
    pub rng_state: u64,
    pub world_time_s: f64,
    pub step_accum_s: f64,
    pub next_roll_time_s: f64,
    pub next_front_id: u64,
    pub next_strike_id: u64,
    pub day_factor: f32,
    pub revision: u64,
    pub fronts: Vec<ActiveFront>,
    pub region_cooldowns: BTreeMap<String, f64>,
    pub region_wetness: BTreeMap<String, [f32; 3]>,
    pub latest_lightning: Option<LightningNet>,
}

/// Subscription callback type matching `on_weather_damage(entity, amount, kind)`.
pub type WeatherDamageCallback = Box<dyn FnMut(u64, f32, WeatherDamageKind) + Send>;

#[derive(Clone, Copy, Debug, Default)]
struct RegionSurfaceState {
    wetness: f32,
    puddle_level: f32,
    snow_coverage: f32,
}

/// Regional, deterministic, fixed-step weather simulation.
pub struct RegionalWeatherSim {
    seed: u64,
    rng_state: u64,
    world_time_s: f64,
    step_accum_s: f64,
    revision: u64,
    changed: bool,
    last_snapshot_time_s: f64,
    next_front_id: u64,
    next_strike_id: u64,
    last_audio_strike_id: u64,
    next_roll_time_s: f64,
    defs: WeatherFrontFile,
    defs_by_id: BTreeMap<String, usize>,
    active_fronts: Vec<ActiveFront>,
    region_cooldowns: BTreeMap<String, f64>,
    region_surfaces: BTreeMap<String, RegionSurfaceState>,
    lightning_targets: BTreeMap<u64, LightningTarget>,
    active_bolts: Vec<ActiveLightningBolt>,
    pending_thunder: Vec<PendingThunder>,
    latest_lightning: Option<LightningNet>,
    tracked_entities: BTreeMap<u64, TrackedWeatherEntity>,
    audio_events: VecDeque<WeatherAudioEvent>,
    damage_events: VecDeque<WeatherDamageEvent>,
    damage_callbacks: Vec<WeatherDamageCallback>,
    /// Daytime factor `[0, 1]` read from the world clock (`0.0` = midnight, `1.0` = noon).
    pub day_factor: f32,
}

impl RegionalWeatherSim {
    pub fn new(seed: u64, defs: WeatherFrontFile) -> Self {
        let mut defs_by_id = BTreeMap::new();
        for (i, f) in defs.fronts.iter().enumerate() {
            defs_by_id.insert(f.id.clone(), i);
        }
        let mut region_surfaces = BTreeMap::new();
        for r in &defs.regions {
            region_surfaces.insert(r.id.clone(), RegionSurfaceState::default());
        }
        let roll_interval = f64::from(defs.roll_interval_s.max(1.0));
        Self {
            seed,
            rng_state: seed ^ 0x9E37_79B9_7F4A_7C15,
            world_time_s: 0.0,
            step_accum_s: 0.0,
            revision: 1,
            changed: true,
            last_snapshot_time_s: -10.0,
            next_front_id: 1,
            next_strike_id: 1,
            last_audio_strike_id: 0,
            next_roll_time_s: roll_interval,
            defs,
            defs_by_id,
            active_fronts: Vec::new(),
            region_cooldowns: BTreeMap::new(),
            region_surfaces,
            lightning_targets: BTreeMap::new(),
            active_bolts: Vec::new(),
            pending_thunder: Vec::new(),
            latest_lightning: None,
            tracked_entities: BTreeMap::new(),
            audio_events: VecDeque::new(),
            damage_events: VecDeque::new(),
            damage_callbacks: Vec::new(),
            day_factor: 1.0,
        }
    }

    pub fn with_neutral_defaults(seed: u64) -> Self {
        Self::new(seed, WeatherFrontFile::neutral_defaults())
    }

    pub fn reload_defs(&mut self, defs: WeatherFrontFile) -> Result<(), String> {
        if let Err(errs) = defs.validate() {
            return Err(errs.join("; "));
        }
        self.defs_by_id.clear();
        for (i, f) in defs.fronts.iter().enumerate() {
            self.defs_by_id.insert(f.id.clone(), i);
        }
        for r in &defs.regions {
            self.region_surfaces
                .entry(r.id.clone())
                .or_default();
        }
        self.defs = defs;
        self.mark_changed();
        Ok(())
    }

    pub fn defs(&self) -> &WeatherFrontFile {
        &self.defs
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn world_time_s(&self) -> f64 {
        self.world_time_s
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn is_changed(&self) -> bool {
        self.changed
    }

    pub fn mark_changed(&mut self) {
        self.changed = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn active_fronts(&self) -> &[ActiveFront] {
        &self.active_fronts
    }

    pub fn active_bolts(&self) -> &[ActiveLightningBolt] {
        &self.active_bolts
    }

    pub fn front_def(&self, def_id: &str) -> Option<&FrontDefinition> {
        self.defs_by_id
            .get(def_id)
            .and_then(|&idx| self.defs.fronts.get(idx))
    }

    pub fn region_cooldown_remaining_s(&self, region_id: &str) -> f64 {
        self.region_cooldowns
            .get(region_id)
            .map(|&until| (until - self.world_time_s).max(0.0))
            .unwrap_or(0.0)
    }

    pub fn register_lightning_target(&mut self, target: LightningTarget) {
        self.lightning_targets.insert(target.entity_id, target);
    }

    pub fn unregister_lightning_target(&mut self, entity_id: u64) {
        self.lightning_targets.remove(&entity_id);
    }

    pub fn register_tracked_entity(&mut self, entity: TrackedWeatherEntity) {
        self.tracked_entities.insert(entity.entity_id, entity);
    }

    pub fn tracked_entity(&self, entity_id: u64) -> Option<&TrackedWeatherEntity> {
        self.tracked_entities.get(&entity_id)
    }

    pub fn tracked_entities(&self) -> &BTreeMap<u64, TrackedWeatherEntity> {
        &self.tracked_entities
    }

    /// Subscribe a building or gameplay system to receive `on_weather_damage(entity, amount, kind)`.
    pub fn subscribe_weather_damage(&mut self, cb: WeatherDamageCallback) {
        self.damage_callbacks.push(cb);
    }

    pub fn take_audio_events(&mut self) -> Vec<WeatherAudioEvent> {
        self.audio_events.drain(..).collect()
    }

    pub fn take_damage_events(&mut self) -> Vec<WeatherDamageEvent> {
        self.damage_events.drain(..).collect()
    }

    pub fn pending_audio_events_len(&self) -> usize {
        self.audio_events.len()
    }

    pub fn pending_damage_events_len(&self) -> usize {
        self.damage_events.len()
    }

    fn push_audio_event(&mut self, ev: WeatherAudioEvent) {
        if self.audio_events.len() >= MAX_PENDING_WEATHER_EVENTS {
            self.audio_events.pop_front();
        }
        self.audio_events.push_back(ev);
    }

    fn push_damage_event(&mut self, ev: WeatherDamageEvent) {
        if self.damage_events.len() >= MAX_PENDING_WEATHER_EVENTS {
            self.damage_events.pop_front();
        }
        self.damage_events.push_back(ev);
    }

    /// Spawn a specific front by definition id at `center_xz`.
    pub fn spawn_front(
        &mut self,
        def_id: &str,
        center_xz: [f32; 2],
        start_in_warning: bool,
    ) -> Result<u64, String> {
        let def = self
            .front_def(def_id)
            .ok_or_else(|| format!("unknown front definition '{def_id}'"))?
            .clone();
        let region_id = self
            .region_at_xz(center_xz[0], center_xz[1])
            .map(|r| r.id.clone())
            .unwrap_or_else(|| {
                self.defs
                    .regions
                    .first()
                    .map(|r| r.id.clone())
                    .unwrap_or_else(|| "default".to_string())
            });
        let id = self.next_front_id;
        self.next_front_id += 1;
        let phase = if start_in_warning && def.warning_lead_s > 0.0 {
            FrontPhase::Approaching
        } else {
            FrontPhase::Active
        };
        self.active_fronts.push(ActiveFront {
            instance_id: id,
            def_id: def.id,
            region_id,
            center_xz,
            radius_m: def.disc_radius_m,
            drift_velocity_mps: def.drift_velocity_mps,
            phase,
            phase_elapsed_s: if phase == FrontPhase::Active {
                def.edge_fade_s
            } else {
                0.0
            },
            active_duration_s: def.duration_s,
            warning_lead_s: def.warning_lead_s,
            edge_fade_s: def.edge_fade_s,
        });
        self.mark_changed();
        Ok(id)
    }

    /// Remove all active fronts (useful for test setup or clear reset).
    pub fn clear_fronts(&mut self) {
        if !self.active_fronts.is_empty() {
            self.active_fronts.clear();
            self.mark_changed();
        }
    }

    /// Build a compact serialisable replication snapshot of the current weather state.
    pub fn snapshot(&self) -> WeatherReplicationSnapshot {
        let region_wetness = self
            .region_surfaces
            .iter()
            .map(|(k, v)| (k.clone(), [v.wetness, v.puddle_level, v.snow_coverage]))
            .collect();
        WeatherReplicationSnapshot {
            schema_version: WEATHER_FRONT_SCHEMA_VERSION,
            seed: self.seed,
            rng_state: self.rng_state,
            world_time_s: self.world_time_s,
            step_accum_s: self.step_accum_s,
            next_roll_time_s: self.next_roll_time_s,
            next_front_id: self.next_front_id,
            next_strike_id: self.next_strike_id,
            day_factor: self.day_factor,
            revision: self.revision,
            fronts: self.active_fronts.clone(),
            region_cooldowns: self.region_cooldowns.clone(),
            region_wetness,
            latest_lightning: self.latest_lightning,
        }
    }

    /// Return a replication snapshot if `changed` is set or `min_interval_s` (e.g. 1.0 s) has elapsed,
    /// resetting `changed` to `false`.
    pub fn take_snapshot_if_due(&mut self, min_interval_s: f64) -> Option<WeatherReplicationSnapshot> {
        let due = self.changed || (self.world_time_s - self.last_snapshot_time_s) >= min_interval_s;
        if !due {
            return None;
        }
        self.changed = false;
        self.last_snapshot_time_s = self.world_time_s;
        Some(self.snapshot())
    }

    /// Apply a server-replicated snapshot on a client simulation, restoring RNG, roll timers,
    /// and ID counters so subsequent client fixed steps stay bit-identical to the server.
    pub fn apply_snapshot(&mut self, snap: &WeatherReplicationSnapshot) {
        self.seed = snap.seed;
        self.rng_state = snap.rng_state;
        self.world_time_s = snap.world_time_s;
        self.step_accum_s = snap.step_accum_s;
        self.next_roll_time_s = snap.next_roll_time_s;
        self.next_front_id = snap.next_front_id;
        self.next_strike_id = snap.next_strike_id;
        self.day_factor = snap.day_factor;
        self.revision = snap.revision;
        self.active_fronts = snap.fronts.clone();
        self.region_cooldowns = snap.region_cooldowns.clone();
        for (rid, vals) in &snap.region_wetness {
            self.region_surfaces.insert(
                rid.clone(),
                RegionSurfaceState {
                    wetness: vals[0],
                    puddle_level: vals[1],
                    snow_coverage: vals[2],
                },
            );
        }
        self.latest_lightning = snap.latest_lightning;
        self.last_audio_strike_id = snap.latest_lightning.map(|l| l.strike_id).unwrap_or(0);
        self.active_bolts.clear();
        self.pending_thunder.clear();
        self.audio_events.clear();
        self.damage_events.clear();
        self.changed = false;
    }

    /// Deterministic 64-bit FNV-1a state hash over the authoritative replicated weather state.
    pub fn state_hash(&self) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mix = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&mut h, &self.seed.to_le_bytes());
        mix(&mut h, &self.rng_state.to_le_bytes());
        // Quantize world_time_s to microseconds to avoid sub-ULP f64 rounding noise across accumulators.
        let wt_us = (self.world_time_s * 1_000_000.0).round() as u64;
        mix(&mut h, &wt_us.to_le_bytes());
        let nr_us = (self.next_roll_time_s * 1_000_000.0).round() as u64;
        mix(&mut h, &nr_us.to_le_bytes());
        mix(&mut h, &self.next_front_id.to_le_bytes());
        mix(&mut h, &self.next_strike_id.to_le_bytes());
        mix(&mut h, &self.day_factor.to_bits().to_le_bytes());
        mix(&mut h, &(self.active_fronts.len() as u64).to_le_bytes());
        for f in &self.active_fronts {
            mix(&mut h, &f.instance_id.to_le_bytes());
            mix(&mut h, f.def_id.as_bytes());
            mix(&mut h, f.region_id.as_bytes());
            mix(&mut h, &f.center_xz[0].to_bits().to_le_bytes());
            mix(&mut h, &f.center_xz[1].to_bits().to_le_bytes());
            mix(&mut h, &f.radius_m.to_bits().to_le_bytes());
            mix(&mut h, &[f.phase as u8]);
            mix(&mut h, &f.phase_elapsed_s.to_bits().to_le_bytes());
        }
        for (rid, &cd) in &self.region_cooldowns {
            mix(&mut h, rid.as_bytes());
            mix(&mut h, &((cd * 1_000_000.0).round() as u64).to_le_bytes());
        }
        for (rid, s) in &self.region_surfaces {
            mix(&mut h, rid.as_bytes());
            mix(&mut h, &s.wetness.to_bits().to_le_bytes());
            mix(&mut h, &s.puddle_level.to_bits().to_le_bytes());
            mix(&mut h, &s.snow_coverage.to_bits().to_le_bytes());
        }
        if let Some(l) = &self.latest_lightning {
            mix(&mut h, &l.strike_id.to_le_bytes());
            for c in l.ground_position {
                mix(&mut h, &c.to_bits().to_le_bytes());
            }
        }
        h
    }

    /// Advance the authoritative regional weather simulation by `dt_s` seconds using a fixed-step
    /// accumulator (`FIXED_WEATHER_DT_S = 0.05 s`). Large durations (e.g. Studio `+10 s`) are
    /// subdivided into fixed steps rather than clamped to 1 s, capped at [`MAX_STEPS_PER_TICK`]
    /// steps (`204.8 s`) per call so an extreme `dt_s` cannot stall a frame. Completely
    /// listener-independent.
    pub fn tick(&mut self, dt_s: f32) {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        let max_dt = f64::from(MAX_STEPS_PER_TICK) * 0.05;
        self.step_accum_s = (self.step_accum_s + f64::from(dt_s)).min(max_dt);
        let step_f64: f64 = 0.05;
        let mut steps = 0u32;
        while steps < MAX_STEPS_PER_TICK && self.step_accum_s + 1.0e-6 >= step_f64 {
            self.step_accum_s = (self.step_accum_s - step_f64).max(0.0);
            self.step_fixed(FIXED_WEATHER_DT_S);
            steps += 1;
        }
    }

    fn step_fixed(&mut self, dt: f32) {
        self.world_time_s += f64::from(dt);

        // 1. Advance active fronts (drift + phase transitions + severe cooldowns).
        let mut ended_cooldowns: Vec<(String, f64)> = Vec::new();
        let mut any_phase_changed = false;
        self.active_fronts.retain_mut(|front| {
            front.center_xz[0] += front.drift_velocity_mps[0] * dt;
            front.center_xz[1] += front.drift_velocity_mps[1] * dt;
            front.phase_elapsed_s += dt;
            match front.phase {
                FrontPhase::Approaching => {
                    if front.phase_elapsed_s >= front.warning_lead_s {
                        front.phase = FrontPhase::Active;
                        front.phase_elapsed_s = 0.0;
                        any_phase_changed = true;
                    }
                    true
                }
                FrontPhase::Active => {
                    if front.phase_elapsed_s >= front.active_duration_s {
                        front.phase = FrontPhase::Clearing;
                        front.phase_elapsed_s = 0.0;
                        any_phase_changed = true;
                    }
                    true
                }
                FrontPhase::Clearing => {
                    if front.phase_elapsed_s >= front.edge_fade_s.max(1.0e-3) {
                        let def_cooldown = self
                            .defs_by_id
                            .get(&front.def_id)
                            .and_then(|&idx| self.defs.fronts.get(idx))
                            .map(|d| {
                                if d.is_severe {
                                    d.cooldown_s.max(self.defs.severe_cooldown_s)
                                } else {
                                    d.cooldown_s
                                }
                            })
                            .unwrap_or(0.0);
                        if def_cooldown > 0.0 {
                            ended_cooldowns
                                .push((front.region_id.clone(), f64::from(def_cooldown)));
                        }
                        any_phase_changed = true;
                        false
                    } else {
                        true
                    }
                }
            }
        });

        for (rid, cd) in ended_cooldowns {
            let until = self.world_time_s + cd;
            let entry = self.region_cooldowns.entry(rid).or_insert(0.0);
            if until > *entry {
                *entry = until;
            }
        }
        if any_phase_changed {
            self.mark_changed();
        }

        // 2. Deterministic regional front rolls every `roll_interval_s`.
        let roll_interval = f64::from(self.defs.roll_interval_s.max(1.0));
        while self.world_time_s >= self.next_roll_time_s {
            self.next_roll_time_s += roll_interval;
            self.roll_regional_fronts();
        }

        // 3. Per-region surface wetness, puddle, and snow accumulation / drying (listener-independent).
        type RegionSampleBounds = (String, [f32; 2], [f32; 2], [f32; 2]);
        let region_defs: Vec<RegionSampleBounds> = self
            .defs
            .regions
            .iter()
            .map(|r| (r.id.clone(), r.center_xz(), r.bounds_min_xz, r.bounds_max_xz))
            .collect();
        for (rid, center, bmin, bmax) in region_defs {
            let mut lw = self.weather_at(Vec3::new(center[0], 0.0, center[1]));
            // Also sample active front centers clamped into this region's bounds so regional
            // surface wetness responds deterministically to fronts anywhere in the region.
            let sample_pts: Vec<[f32; 2]> = self
                .active_fronts
                .iter()
                .filter(|f| f.active_strength() > 0.02)
                .filter_map(|f| {
                    let cx = f.center_xz[0].clamp(bmin[0], bmax[0]);
                    let cz = f.center_xz[1].clamp(bmin[1], bmax[1]);
                    let dx = f.center_xz[0] - cx;
                    let dz = f.center_xz[1] - cz;
                    if dx * dx + dz * dz <= f.radius_m * f.radius_m {
                        Some([cx, cz])
                    } else {
                        None
                    }
                })
                .collect();
            for pt in sample_pts {
                let flw = self.weather_at(Vec3::new(pt[0], 0.0, pt[1]));
                if flw.precipitation_intensity > lw.precipitation_intensity {
                    lw = flw;
                }
            }
            let surf = self
                .region_surfaces
                .entry(rid)
                .or_default();
            let is_rain = matches!(
                lw.precipitation_kind,
                PrecipitationKind::Rain | PrecipitationKind::CorrosiveRain
            );
            let is_snow = lw.precipitation_kind == PrecipitationKind::Snow;
            if is_rain && lw.precipitation_intensity > 0.02 {
                surf.wetness = (surf.wetness + lw.precipitation_intensity * 0.12 * dt).clamp(0.0, 1.0);
                if surf.wetness > 0.35 {
                    surf.puddle_level =
                        (surf.puddle_level + lw.precipitation_intensity * 0.045 * dt).clamp(0.0, 1.0);
                }
            } else {
                let dry = ((lw.temperature_c + 12.0).max(2.0) / 30.0) * 0.03 * dt;
                surf.puddle_level = (surf.puddle_level - dry * 0.7).clamp(0.0, 1.0);
                surf.wetness = (surf.wetness - dry).clamp(0.0, 1.0);
            }
            if is_snow && lw.precipitation_intensity > 0.02 && lw.temperature_c <= 1.0 {
                surf.snow_coverage =
                    (surf.snow_coverage + lw.precipitation_intensity * 0.05 * dt).clamp(0.0, 1.0);
            } else if lw.temperature_c > 1.0 {
                let melt = (lw.temperature_c - 1.0) * 0.008 * dt;
                if surf.snow_coverage > 0.0 {
                    surf.snow_coverage = (surf.snow_coverage - melt).clamp(0.0, 1.0);
                    surf.wetness = (surf.wetness + melt * 0.4).clamp(0.0, 1.0);
                }
            }
        }

        // 4. Advance active lightning bolts.
        self.active_bolts.retain_mut(|b| {
            b.age_s += dt;
            b.flash_intensity = (b.flash_intensity * (-14.0 * dt).exp()).max(0.0);
            b.light_intensity = (b.light_intensity * (-18.0 * dt).exp()).max(0.0);
            b.age_s < b.duration_s
        });

        // 5. Trigger deterministic lightning strikes in active fronts.
        type StrikeCandidate = (String, [f32; 2], f32, f32, [f32; 3]);
        let strike_candidates: Vec<StrikeCandidate> = self
            .active_fronts
            .iter()
            .filter_map(|f| {
                let strength = f.active_strength();
                if strength < 0.25 {
                    return None;
                }
                let def = self.front_def(&f.def_id)?;
                let rate = def.lightning_rate_hz * strength;
                if rate <= 1.0e-5 {
                    return None;
                }
                Some((
                    f.def_id.clone(),
                    f.center_xz,
                    f.radius_m,
                    rate,
                    def.lightning_color,
                ))
            })
            .collect();

        for (_def_id, center_xz, radius_m, rate_hz, color) in strike_candidates {
            let p_strike = 1.0 - (-rate_hz * dt).exp();
            if self.next_rand01() < p_strike {
                self.trigger_lightning_strike(center_xz, radius_m, color);
            }
        }

        // 6. Update tracked entities' per-object MaterialWeathering + invoke on_weather_damage hook.
        let entity_ids: Vec<u64> = self.tracked_entities.keys().copied().collect();
        for eid in entity_ids {
            let ent = self.tracked_entities[&eid];
            let lw = self.weather_at(Vec3::from_array(ent.position));
            let mut w = ent.weathering;
            let porosity = ent.porosity.clamp(0.0, 1.0);
            let rain_exposed = !ent.is_sheltered
                && matches!(
                    lw.precipitation_kind,
                    PrecipitationKind::Rain | PrecipitationKind::CorrosiveRain
                )
                && lw.precipitation_intensity > 0.02;
            if rain_exposed {
                // Porous materials soak slower/deeper; non-porous film forms faster.
                let soak_rate = 0.15 * (1.25 - 0.45 * porosity);
                w.wetness = (w.wetness + lw.precipitation_intensity * soak_rate * dt).clamp(0.0, 1.0);
            } else {
                // Non-porous dries faster than porous.
                let dry_rate = 0.03 * (1.3 - 0.55 * porosity) * ((lw.temperature_c + 12.0).max(2.0) / 25.0);
                w.wetness = (w.wetness - dry_rate * dt).clamp(0.0, 1.0);
            }
            if !ent.is_sheltered && lw.precipitation_kind == PrecipitationKind::CorrosiveRain {
                w.corrosion =
                    (w.corrosion + lw.precipitation_intensity * 0.08 * dt).clamp(0.0, 1.0);
            }
            if !ent.is_sheltered
                && lw.precipitation_kind == PrecipitationKind::Snow
                && lw.temperature_c <= 0.0
            {
                w.frost = (w.frost + lw.precipitation_intensity * 0.09 * dt).clamp(0.0, 1.0);
            } else if lw.temperature_c > 2.0 {
                w.frost = (w.frost - 0.02 * (lw.temperature_c - 2.0) * dt).clamp(0.0, 1.0);
            }
            if !ent.is_sheltered && lw.precipitation_kind == PrecipitationKind::SandAsh {
                w.dirt = (w.dirt + lw.precipitation_intensity * 0.07 * dt).clamp(0.0, 1.0);
            } else if rain_exposed {
                // Clean rain slowly washes off dirt.
                w.dirt = (w.dirt - lw.precipitation_intensity * 0.04 * dt).clamp(0.0, 1.0);
            }
            if let Some(slot) = self.tracked_entities.get_mut(&eid) {
                slot.weathering = w;
            }

            if !ent.is_sheltered && lw.damage_rate > 0.0 {
                let amount = lw.damage_rate * dt;
                self.push_damage_event(WeatherDamageEvent {
                    entity_id: eid,
                    amount,
                    kind: lw.damage_kind,
                });
                for cb in &mut self.damage_callbacks {
                    cb(eid, amount, lw.damage_kind);
                }
            }
        }
    }

    /// Client-side listener audio sampling: schedules per-listener speed-of-sound delayed thunder
    /// (`distance / 343.0 s`) for any new lightning strikes and emits local rain/wind audio cues.
    /// Does not mutate authoritative simulation state, keeping server/client determinism intact.
    pub fn sample_listener_audio(&mut self, dt_s: f32, listener_pos: Vec3) -> Vec<WeatherAudioEvent> {
        let dt = if dt_s.is_finite() && dt_s > 0.0 {
            dt_s.min(10.0)
        } else {
            0.0
        };
        let mut out = Vec::new();

        // Schedule client-side delayed thunder for any newly struck bolts.
        for b in &self.active_bolts {
            if b.strike_id > self.last_audio_strike_id {
                let dist_m = Vec3::from_array(b.ground_position).distance(listener_pos);
                let delay_s = dist_m / SPEED_OF_SOUND_MPS;
                let intensity = (1.0 / (1.0 + dist_m * 0.0015)).clamp(0.15, 1.0);
                if self.pending_thunder.len() >= MAX_PENDING_WEATHER_EVENTS {
                    self.pending_thunder.remove(0);
                }
                self.pending_thunder.push(PendingThunder {
                    strike_position: b.ground_position,
                    distance_m: dist_m,
                    remaining_delay_s: delay_s,
                    intensity,
                });
                self.last_audio_strike_id = b.strike_id;
            }
        }

        // Advance client-side pending thunder timers.
        self.pending_thunder.retain_mut(|t| {
            t.remaining_delay_s -= dt;
            if t.remaining_delay_s <= 0.0 {
                out.push(WeatherAudioEvent::Thunder {
                    strike_position: t.strike_position,
                    distance_m: t.distance_m,
                    intensity: t.intensity,
                });
                false
            } else {
                true
            }
        });

        let listener_weather = self.weather_at(listener_pos);
        if matches!(
            listener_weather.precipitation_kind,
            PrecipitationKind::Rain | PrecipitationKind::CorrosiveRain
        ) && listener_weather.precipitation_intensity > 0.05
        {
            out.push(WeatherAudioEvent::RainOnRoof {
                intensity: listener_weather.precipitation_intensity,
                sheltered: false,
            });
        }
        if listener_weather.wind_speed_mps > 3.0 {
            let dir = glam::Vec2::new(
                listener_weather.wind_vector.x,
                listener_weather.wind_vector.z,
            )
            .normalize_or_zero();
            out.push(WeatherAudioEvent::Wind {
                speed_mps: listener_weather.wind_speed_mps,
                direction_xz: [dir.x, dir.y],
                intensity: (listener_weather.wind_speed_mps / 35.0).clamp(0.0, 1.0),
            });
        }

        for ev in &out {
            self.push_audio_event(*ev);
        }
        out
    }

    /// Trigger a deterministic lightning strike inside `(center_xz, radius_m)`, attracting to the
    /// tallest registered [`LightningTarget`] (lightning rod) within its attraction radius.
    pub fn trigger_lightning_strike(
        &mut self,
        center_xz: [f32; 2],
        radius_m: f32,
        color: [f32; 3],
    ) -> u64 {
        let angle = self.next_rand01() * TAU;
        let r = self.next_rand01().sqrt() * radius_m.min(550.0);
        let raw_x = center_xz[0] + angle.cos() * r;
        let raw_z = center_xz[1] + angle.sin() * r;

        // Check registered conductive targets / lightning rods (tallest rod inside attraction radius wins).
        let mut chosen_target: Option<LightningTarget> = None;
        for target in self.lightning_targets.values() {
            let dx = target.position[0] - raw_x;
            let dz = target.position[2] - raw_z;
            let d = (dx * dx + dz * dz).sqrt();
            // Also check distance to front center so rods inside the front always attract local strikes.
            let fdx = target.position[0] - center_xz[0];
            let fdz = target.position[2] - center_xz[1];
            let fd = (fdx * fdx + fdz * fdz).sqrt();
            if d <= target.attraction_radius_m || (target.is_rod && fd <= radius_m) {
                let better = match chosen_target {
                    None => true,
                    Some(prev) => {
                        (target.is_rod && !prev.is_rod)
                            || (target.is_rod == prev.is_rod && target.height_m > prev.height_m)
                    }
                };
                if better {
                    chosen_target = Some(*target);
                }
            }
        }

        let ground_pos = if let Some(t) = chosen_target {
            [t.position[0], t.position[1] + t.height_m, t.position[2]]
        } else {
            [raw_x, 0.0, raw_z]
        };
        let sky_pos = [
            ground_pos[0] + (self.next_rand01() - 0.5) * 4.0,
            ground_pos[1] + 24.0,
            ground_pos[2] + (self.next_rand01() - 0.5) * 4.0,
        ];

        let segments = self.build_jagged_bolt_segments(sky_pos, ground_pos);
        let strike_id = self.next_strike_id;
        self.next_strike_id += 1;

        let flash_intensity = 7.5 + self.next_rand01() * 3.0;
        self.active_bolts.push(ActiveLightningBolt {
            strike_id,
            target_entity_id: chosen_target.map(|t| t.entity_id),
            ground_position: ground_pos,
            sky_position: sky_pos,
            color,
            flash_intensity,
            light_intensity: 120.0,
            age_s: 0.0,
            duration_s: 0.45,
            segments,
        });
        self.latest_lightning = Some(LightningNet {
            strike_id,
            ground_position: ground_pos,
            color,
            world_time_s: self.world_time_s,
        });
        self.mark_changed();
        strike_id
    }

    fn build_jagged_bolt_segments(
        &mut self,
        sky: [f32; 3],
        ground: [f32; 3],
    ) -> Vec<([f32; 3], [f32; 3])> {
        let steps = 10usize;
        let a = Vec3::from_array(sky);
        let b = Vec3::from_array(ground);
        let mut pts = Vec::with_capacity(steps + 1);
        pts.push(a);
        for i in 1..steps {
            let t = i as f32 / steps as f32;
            let base = a.lerp(b, t);
            let jitter_scale = 2.6 * (1.0 - (2.0 * t - 1.0).abs());
            let jx = (self.next_rand01() - 0.5) * 2.0 * jitter_scale;
            let jz = (self.next_rand01() - 0.5) * 2.0 * jitter_scale;
            pts.push(base + Vec3::new(jx, 0.0, jz));
        }
        pts.push(b);

        let mut segs = Vec::with_capacity(steps + 6);
        for w in pts.windows(2) {
            segs.push((w[0].to_array(), w[1].to_array()));
        }
        // Two deterministic forks branching downward from mid-trunk.
        for branch_idx in [3usize, 6usize] {
            let root = pts[branch_idx];
            let dir = Vec3::new(
                (self.next_rand01() - 0.5) * 6.0,
                -5.0 - self.next_rand01() * 5.0,
                (self.next_rand01() - 0.5) * 6.0,
            );
            let mid = root + dir * 0.5 + Vec3::new((self.next_rand01() - 0.5) * 6.0, 0.0, 0.0);
            let tip = root + dir;
            segs.push((root.to_array(), mid.to_array()));
            segs.push((mid.to_array(), tip.to_array()));
        }
        segs
    }

    fn roll_regional_fronts(&mut self) {
        let regions: Vec<RegionClimateDef> = self.defs.regions.clone();
        for region in regions {
            let has_active = self.active_fronts.iter().any(|f| f.region_id == region.id);
            if has_active || self.region_cooldown_remaining_s(&region.id) > 0.0 {
                continue;
            }
            let roll = self.next_rand01();
            let mut acc = 0.0f32;
            let mut chosen: Option<String> = None;
            for def in &self.defs.fronts {
                let w = def.region_weights.get(&region.id).copied().unwrap_or(0.0);
                if w > 0.0 {
                    acc += w;
                    if roll < acc {
                        chosen = Some(def.id.clone());
                        break;
                    }
                }
            }
            if let Some(def_id) = chosen {
                let rx = region.bounds_min_xz[0]
                    + self.next_rand01() * (region.bounds_max_xz[0] - region.bounds_min_xz[0]);
                let rz = region.bounds_min_xz[1]
                    + self.next_rand01() * (region.bounds_max_xz[1] - region.bounds_min_xz[1]);
                let _ = self.spawn_front(&def_id, [rx, rz], true);
            }
        }
    }

    fn next_rand01(&mut self) -> f32 {
        self.rng_state = self.rng_state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng_state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        ((z >> 40) as f32) / 16_777_216.0
    }

    fn region_at_xz(&self, x: f32, z: f32) -> Option<&RegionClimateDef> {
        self.defs
            .regions
            .iter()
            .find(|r| r.contains_xz(x, z))
            .or_else(|| self.defs.regions.first())
    }

    /// Clear-air baseline visibility (m) for the region containing `pos`.
    pub fn clear_visibility_at(&self, pos: Vec3) -> f32 {
        self.region_at_xz(pos.x, pos.z)
            .map(|r| r.clear_visibility_m)
            .unwrap_or(300.0)
    }

    /// Query the blended local weather at world position `pos`.
    pub fn weather_at(&self, pos: Vec3) -> LocalWeather {
        let region = self.region_at_xz(pos.x, pos.z);
        let base_vis = region.map(|r| r.clear_visibility_m).unwrap_or(300.0);
        let base_sigma = VISIBILITY_90_OPACITY_LN / base_vis.max(1.0);
        let mut sigma_total = base_sigma;

        let base_temp = region
            .map(|r| {
                let d = self.day_factor.clamp(0.0, 1.0);
                r.base_temp_night_c + (r.base_temp_day_c - r.base_temp_night_c) * d
            })
            .unwrap_or(15.0);
        let base_sky = region
            .map(|r| r.clear_sky_tint)
            .unwrap_or([0.55, 0.62, 0.72]);
        let base_fog = region
            .map(|r| r.clear_fog_tint)
            .unwrap_or([0.62, 0.68, 0.76]);

        let surf = region
            .and_then(|r| self.region_surfaces.get(&r.id))
            .copied()
            .unwrap_or_default();

        let mut wind_vec = Vec3::new(1.5, 0.0, 0.5);
        let mut wind_speed = 1.6f32;
        let mut temp_c = base_temp;
        let mut precip_kind = PrecipitationKind::None;
        let mut precip_intensity = 0.0f32;
        let mut damage_rate = 0.0f32;
        let mut damage_kind = WeatherDamageKind::Wind;
        let mut lightning_rate_hz = 0.0f32;
        let mut tint = base_fog;
        let mut sky_tint = base_sky;
        let mut light_tint = [1.0f32, 1.0, 1.0];
        let mut cloud_coverage = 0.20f32;
        let mut approach_factor = 0.0f32;

        let mut dominant_weight = 0.0f32;

        for front in &self.active_fronts {
            let Some(def) = self.front_def(&front.def_id) else {
                continue;
            };
            let spatial = front.spatial_weight(pos.x, pos.z);
            let app = front.approach_factor();

            // Even outside the active core, approaching fronts shift sky/light color from km away.
            let dist_to_edge = ((pos.x - front.center_xz[0]).hypot(pos.z - front.center_xz[1])
                - front.radius_m)
                .max(0.0);
            let horizon_vis = (1.0 - dist_to_edge / 3000.0).clamp(0.0, 1.0);
            let local_approach = (app * horizon_vis).max(app * spatial);
            if local_approach > approach_factor {
                approach_factor = local_approach;
                sky_tint = lerp_rgb(sky_tint, def.approach_sky_tint, local_approach * 0.75);
                light_tint = lerp_rgb(light_tint, def.approach_light_tint, local_approach * 0.65);
                cloud_coverage = cloud_coverage.max(def.cloud_coverage * local_approach);
            }

            let w = spatial * front.active_strength();
            if w <= 1.0e-4 {
                continue;
            }
            let front_sigma = VISIBILITY_90_OPACITY_LN / def.visibility_m.max(1.0);
            sigma_total += w * (front_sigma - base_sigma).max(0.0);

            let drift = glam::Vec2::from_array(front.drift_velocity_mps).normalize_or_zero();
            let dir = if drift.length_squared() > 1.0e-5 {
                drift
            } else {
                glam::Vec2::X
            };
            let f_wind = Vec3::new(dir.x * def.wind_speed_mps, 0.0, dir.y * def.wind_speed_mps);
            wind_vec = wind_vec.lerp(f_wind, w);
            wind_speed = wind_speed.max(def.wind_speed_mps * w);
            temp_c += def.temperature_delta_c * w;
            lightning_rate_hz += def.lightning_rate_hz * w;
            cloud_coverage = cloud_coverage.max(def.cloud_coverage * w);
            tint = lerp_rgb(tint, def.tint, w);
            sky_tint = lerp_rgb(sky_tint, def.tint, w * 0.85);

            let p_int = def.precipitation_intensity * w;
            if p_int > precip_intensity {
                precip_intensity = p_int;
                precip_kind = def.precipitation_kind;
            }
            let d_rate = def.damage_per_second * w;
            if d_rate > 0.0 {
                damage_rate += d_rate;
                if w >= dominant_weight {
                    dominant_weight = w;
                    damage_kind = def.damage_kind;
                }
            }
        }

        let visibility_m = (VISIBILITY_90_OPACITY_LN / sigma_total.max(1.0e-5)).clamp(1.0, 20_000.0);

        LocalWeather {
            wind_vector: wind_vec,
            wind_speed_mps: wind_speed,
            visibility_m,
            fog_extinction: sigma_total,
            precipitation_kind: precip_kind,
            precipitation_intensity: precip_intensity.clamp(0.0, 1.0),
            wetness: surf.wetness.clamp(0.0, 1.0),
            puddle_level: surf.puddle_level.clamp(0.0, 1.0),
            snow_coverage: surf.snow_coverage.clamp(0.0, 1.0),
            temperature_c: temp_c,
            damage_rate,
            damage_kind,
            lightning_rate_hz,
            tint,
            sky_tint,
            light_tint,
            cloud_coverage: cloud_coverage.clamp(0.0, 1.0),
            approach_factor: approach_factor.clamp(0.0, 1.0),
        }
    }

    /// Evaluate optical visibility along the line segment `a -> b`, integrating regional fog
    /// extinction across any fronts intersected by the ray. Uses the exact same `sigma_t = ln(10)/V`
    /// equation as the froxel volumetric fog pass.
    pub fn visibility_between(&self, a: Vec3, b: Vec3) -> VisibilityQuery {
        let distance_m = a.distance(b);
        if distance_m <= 1.0e-4 {
            return VisibilityQuery {
                distance_m: 0.0,
                optical_depth: 0.0,
                transmittance: 1.0,
                opacity: 0.0,
                effective_visibility_m: self.weather_at(a).visibility_m,
                can_see: true,
            };
        }
        const SAMPLES: usize = 32;
        let ds = distance_m / SAMPLES as f32;
        let mut tau = 0.0f32;
        for i in 0..SAMPLES {
            let t = (i as f32 + 0.5) / SAMPLES as f32;
            let p = a.lerp(b, t);
            tau += self.weather_at(p).fog_extinction * ds;
        }
        let transmittance = (-tau).exp().clamp(0.0, 1.0);
        let opacity = (1.0 - transmittance).clamp(0.0, 1.0);
        let effective_visibility_m = if tau > 1.0e-5 {
            (VISIBILITY_90_OPACITY_LN * distance_m / tau).clamp(1.0, 20_000.0)
        } else {
            20_000.0
        };
        VisibilityQuery {
            distance_m,
            optical_depth: tau,
            transmittance,
            opacity,
            effective_visibility_m,
            can_see: transmittance > 0.10,
        }
    }
}

impl crate::creature_ai::perception::VisibilityProvider for RegionalWeatherSim {
    fn visibility_between(&self, a: Vec3, b: Vec3) -> f32 {
        RegionalWeatherSim::visibility_between(self, a, b).effective_visibility_m
    }

    fn light_level(&self, p: Vec3) -> f32 {
        let lw = self.weather_at(p);
        (self.day_factor * (1.0 - 0.55 * lw.cloud_coverage)).clamp(0.05, 1.0)
    }

    fn storm_intensity(&self, p: Vec3) -> f32 {
        let lw = self.weather_at(p);
        (lw.precipitation_intensity * 0.7 + (lw.wind_speed_mps / 30.0).min(1.0) * 0.3)
            .clamp(0.0, 1.0)
    }
}

impl crate::creature_ai::perception::SoundOcclusion for RegionalWeatherSim {
    fn sound_transmission(&self, _source: Vec3, listener: Vec3) -> f32 {
        use crate::creature_ai::perception::VisibilityProvider;
        (1.0 - 0.45 * self.storm_intensity(listener)).clamp(0.35, 1.0)
    }
}

fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * k,
        a[1] + (b[1] - a[1]) * k,
        a[2] + (b[2] - a[2]) * k,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::creature_ai::perception::{Observations, Perception, Senses, SightTarget};
    use crate::world_doc::EntityId;

    #[test]
    fn weather_sim_is_deterministic_from_seed_and_world_time() {
        let mut a = RegionalWeatherSim::with_neutral_defaults(42);
        let mut b = RegionalWeatherSim::with_neutral_defaults(42);
        let mut c = RegionalWeatherSim::with_neutral_defaults(999);

        a.spawn_front("heavy_storm", [100.0, -200.0], false).unwrap();
        b.spawn_front("heavy_storm", [100.0, -200.0], false).unwrap();
        c.spawn_front("heavy_storm", [100.0, -200.0], false).unwrap();

        for _ in 0..200 {
            a.tick(0.1);
            b.tick(0.1);
            c.tick(0.1);
        }

        assert_eq!(a.state_hash(), b.state_hash(), "identical seed+steps must match bit-for-bit");
        assert_eq!(a.snapshot(), b.snapshot(), "identical seed+steps must match bit-for-bit");
        assert_eq!(a.weather_at(Vec3::new(100.0, 0.0, -200.0)), b.weather_at(Vec3::new(100.0, 0.0, -200.0)));
        // Different seed should diverge in lightning timing/positions once strikes occur.
        for _ in 0..600 {
            a.tick(0.1);
            c.tick(0.1);
        }
        assert_ne!(a.snapshot().latest_lightning, c.snapshot().latest_lightning);
    }

    #[test]
    fn determinism_across_frame_rates_and_snapshot_restore_produces_identical_state_hash() {
        let mut sim_60 = RegionalWeatherSim::with_neutral_defaults(777);
        let mut sim_24 = RegionalWeatherSim::with_neutral_defaults(777);
        let mut sim_10 = RegionalWeatherSim::with_neutral_defaults(777);

        sim_60.spawn_front("heavy_storm", [0.0, -800.0], false).unwrap();
        sim_24.spawn_front("heavy_storm", [0.0, -800.0], false).unwrap();
        sim_10.spawn_front("heavy_storm", [0.0, -800.0], false).unwrap();

        // Advance all three by exactly 30.0 s at 60 Hz, 24 Hz, and 10 Hz.
        for _ in 0..1800 {
            sim_60.tick(1.0 / 60.0);
        }
        for _ in 0..720 {
            sim_24.tick(1.0 / 24.0);
        }
        for _ in 0..300 {
            sim_10.tick(0.1);
        }
        assert_eq!(
            sim_60.state_hash(),
            sim_24.state_hash(),
            "60 Hz and 24 Hz ticks must produce identical state hash"
        );
        assert_eq!(
            sim_60.state_hash(),
            sim_10.state_hash(),
            "60 Hz and 10 Hz ticks must produce identical state hash"
        );

        // Client applies snapshot mid-storm and ticks independently for 120 s (crossing roll timers & lightning).
        let snap = sim_60.snapshot();
        let mut client = RegionalWeatherSim::with_neutral_defaults(1);
        client.apply_snapshot(&snap);
        assert_eq!(client.state_hash(), sim_60.state_hash());

        // Listener audio at different positions must NOT affect authoritative state hash.
        let _ = sim_60.sample_listener_audio(0.1, Vec3::new(0.0, 2.0, -800.0));
        let _ = client.sample_listener_audio(0.1, Vec3::new(1500.0, 2.0, 2000.0));

        for _ in 0..1200 {
            sim_60.tick(0.1);
            client.tick(0.1);
        }
        assert_eq!(
            client.state_hash(),
            sim_60.state_hash(),
            "client continuing from apply_snapshot must match server state hash"
        );
    }

    #[test]
    fn large_dt_subdivides_full_duration_instead_of_clamping_to_1s() {
        let mut sim = RegionalWeatherSim::with_neutral_defaults(31);
        sim.spawn_front("light_rain", [0.0, -400.0], false).unwrap();
        sim.tick(10.0);
        assert!(
            (sim.world_time_s() - 10.0).abs() < 1.0e-3,
            "tick(10.0) must advance 10.0s, got {}",
            sim.world_time_s()
        );

        // Extreme dt is capped at MAX_STEPS_PER_TICK * 0.05s per call so it never stalls.
        let t_before = sim.world_time_s();
        sim.tick(10_000.0);
        let advanced = sim.world_time_s() - t_before;
        let cap_s = f64::from(MAX_STEPS_PER_TICK) * 0.05;
        assert!(
            (advanced - cap_s).abs() < 1.0e-2,
            "extreme dt must cap at {cap_s}s per call, advanced {advanced}s"
        );
    }

    #[test]
    fn replication_snapshot_roundtrips_and_tracks_changed_flag() {
        let mut server = RegionalWeatherSim::with_neutral_defaults(7);
        assert!(server.is_changed());
        let snap0 = server.take_snapshot_if_due(1.0).expect("initial snapshot due");
        assert!(!server.is_changed());
        assert!(server.take_snapshot_if_due(1.0).is_none(), "no snapshot before 1s if unchanged");

        server.spawn_front("light_rain", [0.0, -500.0], false).unwrap();
        assert!(server.is_changed(), "spawning a front must set changed flag");
        let snap1 = server.take_snapshot_if_due(1.0).expect("changed flag forces snapshot");
        let json = serde_json::to_string(&snap1).expect("serialize snapshot");
        let decoded: WeatherReplicationSnapshot =
            serde_json::from_str(&json).expect("deserialize snapshot");
        assert_eq!(snap1, decoded);
        assert_ne!(snap0.revision, decoded.revision);

        let mut client = RegionalWeatherSim::with_neutral_defaults(1);
        client.apply_snapshot(&decoded);
        assert_eq!(client.state_hash(), server.state_hash());
        assert_eq!(
            client.weather_at(Vec3::new(0.0, 0.0, -500.0)),
            server.weather_at(Vec3::new(0.0, 0.0, -500.0))
        );
    }

    #[test]
    fn regional_fronts_blend_at_edges_and_enforce_severe_cooldown() {
        let mut sim = RegionalWeatherSim::with_neutral_defaults(11);
        sim.spawn_front("heavy_storm", [0.0, -1000.0], false).unwrap();
        sim.spawn_front("dust_storm", [0.0, 1800.0], false).unwrap();

        let north = sim.weather_at(Vec3::new(0.0, 0.0, -1000.0));
        let edge = sim.weather_at(Vec3::new(0.0, 0.0, -1000.0 + 1120.0));
        let south = sim.weather_at(Vec3::new(0.0, 0.0, 1800.0));

        assert!((north.visibility_m - 40.0).abs() < 1.0, "north core vis={}", north.visibility_m);
        assert!(edge.visibility_m > north.visibility_m + 5.0 && edge.visibility_m < 330.0,
            "edge must blend smoothly: {}", edge.visibility_m);
        assert!((south.visibility_m - 32.0).abs() < 1.0, "south core vis={}", south.visibility_m);

        // Advance past duration + clearing so severe front enters cooldown.
        sim.tick(200.0);
        sim.tick(180.0);
        assert!(
            sim.region_cooldown_remaining_s("north_basin") > 300.0,
            "severe front must trigger region cooldown"
        );
    }

    #[test]
    fn creature_ai_perception_blocked_inside_dense_front_and_sees_in_clear_air() {
        let mut sim = RegionalWeatherSim::with_neutral_defaults(123);
        sim.spawn_front("heavy_storm", [0.0, -1000.0], false).unwrap();

        // Identical 60 m observer -> target geometry tested once inside the 40 m front
        // and once after clearing the front.
        let origin = Vec3::new(0.0, 1.7, -1000.0);
        let target_pos = Vec3::new(60.0, 1.7, -1000.0);

        let q_in = sim.visibility_between(origin, target_pos);
        assert!(!q_in.can_see, "observer inside 40m front must NOT see at 60m: {:?}", q_in);
        assert!(q_in.opacity > 0.90, "opacity at 60m in 40m front must exceed 90%: {}", q_in.opacity);

        let senses = Senses {
            day_range: 200.0,
            night_range: 90.0,
            storm_range: 100.0,
            fov_degrees: 120.0,
            reaction_seconds: 0.5,
            hearing_multiplier: 1.0,
            decay_per_second: 10.0,
        };
        let target = SightTarget {
            entity: EntityId(1),
            position: target_pos,
            exposure: 1.0,
        };
        let mut creature_storm = Perception::default();
        creature_storm.step(
            0.25,
            senses,
            Observations {
                origin,
                forward: Vec3::X,
                targets: &[target],
                noises: &[],
            },
            &sim,
        );
        assert!(
            !creature_storm.memory(EntityId(1)).seen,
            "creature inside 40m front must NOT see target at 60m"
        );

        // Clear the front and re-run with the exact same 60 m geometry.
        sim.clear_fronts();
        let q_clear = sim.visibility_between(origin, target_pos);
        assert!(q_clear.can_see, "observer in clear air must see at 60m: {:?}", q_clear);
        assert!(q_clear.opacity < 0.90);

        let mut creature_clear = Perception::default();
        creature_clear.step(
            0.25,
            senses,
            Observations {
                origin,
                forward: Vec3::X,
                targets: &[target],
                noises: &[],
            },
            &sim,
        );
        assert!(
            creature_clear.memory(EntityId(1)).seen,
            "creature with front cleared MUST see the exact same target at 60m"
        );
    }

    #[test]
    fn lightning_targets_rod_and_emits_delayed_thunder() {
        let mut sim = RegionalWeatherSim::with_neutral_defaults(55);
        sim.register_lightning_target(LightningTarget {
            entity_id: 77,
            position: [343.0, 0.0, 0.0],
            height_m: 12.0,
            attraction_radius_m: 500.0,
            is_rod: true,
        });
        sim.trigger_lightning_strike([340.0, 0.0], 200.0, [0.9, 0.95, 1.0]);
        assert_eq!(sim.active_bolts().len(), 1);
        assert_eq!(sim.active_bolts()[0].target_entity_id, Some(77));
        assert!(!sim.active_bolts()[0].segments.is_empty());

        // Client-side listener audio schedules speed-of-sound delay (~1.0 s for 343 m).
        let _ = sim.sample_listener_audio(0.0, Vec3::ZERO);
        let mut early = false;
        for _ in 0..8 {
            sim.tick(0.1);
            if sim
                .sample_listener_audio(0.1, Vec3::ZERO)
                .into_iter()
                .any(|e| matches!(e, WeatherAudioEvent::Thunder { .. }))
            {
                early = true;
            }
        }
        assert!(!early, "thunder must not arrive before speed-of-sound delay");

        // Advance past 1.1 s -> thunder must arrive.
        let mut arrived = false;
        for _ in 0..4 {
            sim.tick(0.1);
            if sim
                .sample_listener_audio(0.1, Vec3::ZERO)
                .into_iter()
                .any(|e| matches!(e, WeatherAudioEvent::Thunder { .. }))
            {
                arrived = true;
            }
        }
        assert!(arrived, "thunder must arrive after distance / 343 s");
    }

    #[test]
    fn material_weathering_and_damage_callback_hook_work() {
        use std::sync::{Arc, Mutex};

        let mut sim = RegionalWeatherSim::with_neutral_defaults(99);
        sim.spawn_front("heavy_storm", [0.0, -1000.0], false).unwrap();
        sim.register_tracked_entity(TrackedWeatherEntity {
            entity_id: 1,
            position: [0.0, 0.0, -1000.0],
            porosity: 0.9,
            is_sheltered: false,
            weathering: MaterialWeathering::default(),
        });
        sim.register_tracked_entity(TrackedWeatherEntity {
            entity_id: 2,
            position: [0.0, 0.0, -1000.0],
            porosity: 0.9,
            is_sheltered: true,
            weathering: MaterialWeathering::default(),
        });

        let log: Arc<Mutex<Vec<(u64, f32, WeatherDamageKind)>>> = Arc::new(Mutex::new(Vec::new()));
        let log_clone = log.clone();
        sim.subscribe_weather_damage(Box::new(move |eid, amt, kind| {
            log_clone.lock().unwrap().push((eid, amt, kind));
        }));

        sim.tick(10.0);

        let exposed = sim.tracked_entity(1).unwrap().weathering;
        let sheltered = sim.tracked_entity(2).unwrap().weathering;
        assert!(exposed.wetness > 0.5, "exposed entity must get wet: {}", exposed.wetness);
        assert_eq!(sheltered.wetness, 0.0, "sheltered entity must stay dry");
        assert!(sim.pending_damage_events_len() <= MAX_PENDING_WEATHER_EVENTS);

        let events = log.lock().unwrap();
        assert!(!events.is_empty(), "damage callback must fire");
        assert!(events.iter().all(|(eid, amt, kind)| *eid == 1 && *amt > 0.0 && *kind == WeatherDamageKind::Wind));

        // Clear fronts and verify drying over time.
        sim.clear_fronts();
        sim.tick(50.0);
        let dried = sim.tracked_entity(1).unwrap().weathering;
        assert!(dried.wetness < exposed.wetness * 0.3, "wetness must dry over time");
    }

    #[test]
    fn schema_validation_and_hot_reload_recover_on_bad_edit() {
        let bad = r#"{"schema_version": 2, "regions": [], "fronts": []}"#;
        assert!(WeatherFrontFile::from_json_str(bad).is_err());

        // Negative gust_strength_mps / cloud_wall_height_m and non-finite temperatures must fail validation.
        let mut invalid_fields = WeatherFrontFile::neutral_defaults();
        invalid_fields.regions[0].base_temp_day_c = f32::NAN;
        invalid_fields.fronts[0].gust_strength_mps = -2.0;
        invalid_fields.fronts[0].cloud_wall_height_m = -50.0;
        invalid_fields.fronts[0].temperature_delta_c = f32::INFINITY;
        let errs = invalid_fields.validate().expect_err("invalid numeric fields must be rejected");
        assert!(errs.len() >= 4, "expected at least 4 validation errors, got {:?}", errs);

        let tmp_dir = std::env::temp_dir().join("aether_weather_hotreload_test");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let path = tmp_dir.join("fronts.json");
        let valid_json = include_str!("../../../assets/weather/example_fronts.json");
        std::fs::write(&path, valid_json).unwrap();

        let mut store = FrontDefStore::load(&path).expect("load valid JSON");
        assert!(!store.poll_reload().unwrap(), "unchanged file returns false");

        // Write invalid edit -> poll_reload returns Err and keeps previous valid defs.
        std::fs::write(&path, r#"{"schema_version": 1, "regions": [], "fronts": []}"#).unwrap();
        assert!(store.poll_reload().is_err());
        assert!(!store.defs().fronts.is_empty(), "previous valid defs preserved");

        // Write valid modified edit -> poll_reload returns Ok(true).
        let modified = valid_json.replace("\"roll_interval_s\": 210.0", "\"roll_interval_s\": 195.0");
        std::fs::write(&path, modified).unwrap();
        assert!(store.poll_reload().unwrap(), "valid edit reloads");
        assert!((store.defs().roll_interval_s - 195.0).abs() < 1e-3);
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn custom_json_defs_file_loads_and_validates() {
        let defs = WeatherFrontFile::neutral_defaults();
        defs.validate().expect("neutral example presets valid");
        assert!(defs.regions.len() >= 2);
        assert!(defs.fronts.len() >= 5);
    }
}
