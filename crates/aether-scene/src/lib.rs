//! Pure-Rust asset metadata, hair groom, water, weather, and span profiler types
//! shared by `aether-render` and `aether-core`.
//!
//! This crate intentionally has no audio, physics, navigation, scripting, or native
//! system library dependencies so `aether-render` can be embedded cleanly across platforms.

pub mod asset_meta;
pub mod hair_groom;
pub mod profiler;
pub mod water;
pub mod weather;

pub use asset_meta::{
    AiProvenance, AssetId, AssetMeta, AssetRegistry, ASSET_META_EXT, ASSET_META_SCHEMA_VERSION,
};
pub use hair_groom::{HairGroomConfig, HairGroomPreset, HairGroomSim, HairStrand};
pub use water::{
    BuoyancyBody, BuoyancyPontoon, OceanConfig, OceanWaveBand, RiverControlPoint, RiverSpline,
    SeaStatePreset, WaterSample, WaterWorld,
};
pub use weather::{
    kelvin_to_rgb, LightningEvent, SolarState, TimeOfDay, WeatherPreset, WeatherProfile,
    WeatherSystem, WindField3D,
};
