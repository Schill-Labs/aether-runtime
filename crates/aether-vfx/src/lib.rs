#![warn(missing_docs)]
//! Versioned particle/VFX authoring format (`aether.vfx.v1`), validation, GPU bridge,
//! and deterministic CPU reference simulator.
//!
//! `aether-vfx` is a lean pure-Rust crate (depending only on `aether-diag`, `serde`, and
//! `serde_json`) so tooling, cook pipelines, preset tests, and editors can author, validate,
//! migrate, and deterministically simulate VFX assets without initializing a GPU.
//!
//! Runtime GPU integration maps directly onto `aether-render`'s particle pipelines via
//! [`bridge`] (`GpuParticleBridgeConfig`, `CpuBillboardBridge`, `CpuStreakBridge`,
//! `GpuParticleStateLayout`, and `LegacyEmitterBridge`).

pub mod bridge;
pub mod io;
pub mod model;
pub mod schema;
pub mod sim;
pub mod validate;

pub use bridge::{
    compile_all_emitters_gpu_configs, compile_emitter_gpu_config, compile_gpu_particle_config,
    compile_legacy_emitter, CpuBillboardBridge, CpuStreakBridge, GpuParticleBridgeConfig,
    GpuParticleStateLayout, LegacyEmitterBridge,
};
pub use io::{
    load_from_file, load_from_str, load_preset_dir, save_to_file, to_json_compact, to_json_pretty,
    LoadOutcome,
};
pub use model::{
    count_draw_calls, estimate_gpu_memory_bytes, BlendMode, BoundsRule, BudgetEstimate,
    ColorGradient, ColorKey, ContentFlags, CullingPolicy, CurveInterpolation, CurveKey,
    DeterminismMode, EmitterDef, EmitterShape, EmitterStages, EventTrigger, FlipbookLoopMode,
    FlipbookParams, FloatCurve, InitModule, LodBudgetConfig, LodLevel, OffscreenBehavior,
    PlatformBudgetLimits, PlatformTier, RenderModule, SimTarget, SimulationSpace,
    SoftParticleParams, SortMode, SpawnModule, SpriteAlignment, UpdateModule, UpgradePath,
    ValueRange, VelocityMode, VfxAsset, VfxCategory, GPU_PARTICLE_STRIDE_BYTES, MAX_CPU_BILLBOARDS,
    MAX_CPU_STREAKS, MAX_GPU_PARTICLES, MAX_SAFE_SPAWN_RATE, VFX_FORMAT_VERSION,
    VFX_LEGACY_SCHEMA_V0, VFX_SCHEMA_ID,
};
pub use schema::{json_schema_v1, json_schema_v1_pretty};
pub use sim::{simulate_asset, FrameStats, SimConfig, SimSummary, ThumbnailImage, VfxSimulator};
pub use validate::{validate_asset, ValidateOptions};
