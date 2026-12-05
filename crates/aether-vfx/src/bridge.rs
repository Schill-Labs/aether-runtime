//! Zero-dependency GPU-layout bridge structs matching `aether-render`'s particle pipelines.
//!
//! `aether-vfx` stays pure Rust (no `wgpu`/`ash`/`naga`) while keeping field-for-field binary
//! and semantic correspondence with:
//! - `crates/aether-render/src/gpu_particles.rs` (`GpuParticleConfig`, `ParticleStateGpu`)
//! - `crates/aether-render/src/particles.rs` (`ParticleGpu`, `ParticleStreakGpu`, `ParticleEmitter`)
//! - `crates/aether-render/src/niagara_vfx.rs` (`VfxSystem::to_gpu_particle_config`)

use crate::model::{
    EmitterDef, EmitterShape, InitModule, SpawnModule, UpdateModule, VelocityMode, VfxAsset,
    MAX_GPU_PARTICLES,
};

/// 1:1 field mirror of `aether_render::gpu_particles::GpuParticleConfig`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuParticleBridgeConfig {
    /// Active GPU particle capacity clamped to `1..=MAX_GPU_PARTICLES`.
    pub count: u32,
    /// Primary emitter world/local origin.
    pub emitter_origin: [f32; 3],
    /// Vertical gravity scalar (`y` acceleration in m/s²).
    pub gravity: f32,
    /// Constant wind vector `[wx, wy, wz]`.
    pub wind: [f32; 3],
    /// Analytic 3D curl-noise strength.
    pub curl_strength: f32,
    /// Analytic floor collision plane Y coordinate.
    pub floor_y: f32,
    /// Linear HDR start RGBA color.
    pub color_start: [f32; 4],
    /// Linear HDR end RGBA color.
    pub color_end: [f32; 4],
    /// Base billboard radius in world units.
    pub size: f32,
}

impl Default for GpuParticleBridgeConfig {
    fn default() -> Self {
        Self {
            count: 4_096,
            emitter_origin: [0.0, 0.5, 0.0],
            gravity: -4.8,
            wind: [0.0, 0.0, 0.0],
            curl_strength: 1.0,
            floor_y: 0.0,
            color_start: [4.0, 1.8, 0.4, 0.9],
            color_end: [0.8, 0.15, 0.04, 0.0],
            size: 0.045,
        }
    }
}

/// 1:1 `#[repr(C)]` layout match for `aether_render::particles::ParticleGpu` (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuBillboardBridge {
    /// `xyz` = world position, `w` = billboard radius in world units.
    pub pos_size: [f32; 4],
    /// `rgb` = linear HDR emissive/albedo color, `a` = opacity `[0, 1]`.
    pub color_alpha: [f32; 4],
}

/// 1:1 `#[repr(C)]` layout match for `aether_render::particles::ParticleStreakGpu` (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuStreakBridge {
    /// `xyz` = world-space head position, `w` = ribbon half-width in world units.
    pub start_width: [f32; 4],
    /// `xyz` = world-space tail position, `w` = core sharpness exponent.
    pub end_sharpness: [f32; 4],
    /// `rgb` = linear HDR color, `a` = opacity `[0, 1]`.
    pub color_alpha: [f32; 4],
}

/// 1:1 `#[repr(C)]` layout match for `gpu_particles.wgsl::ParticleState` (32 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuParticleStateLayout {
    /// `xyz` = world position, `w` = age in seconds.
    pub pos_age: [f32; 4],
    /// `xyz` = velocity, `w` = lifetime in seconds.
    pub vel_life: [f32; 4],
}

/// 1:1 field mirror of `aether_render::particles::ParticleEmitter`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LegacyEmitterBridge {
    /// Emitter origin `[x, y, z]`.
    pub origin: [f32; 3],
    /// Spatial spread radius in meters.
    pub spread: f32,
    /// Minimum initial velocity.
    pub velocity_min: [f32; 3],
    /// Maximum initial velocity.
    pub velocity_max: [f32; 3],
    /// 3D gravity vector.
    pub gravity: [f32; 3],
    /// Drag coefficient.
    pub drag: f32,
    /// Curl turbulence strength.
    pub turbulence: f32,
    /// Initial billboard radius.
    pub size_start: f32,
    /// End-of-life billboard radius.
    pub size_end: f32,
    /// Start linear HDR RGB.
    pub color_start: [f32; 3],
    /// End linear HDR RGB.
    pub color_end: [f32; 3],
    /// Minimum lifetime in seconds.
    pub lifetime_min: f32,
    /// Maximum lifetime in seconds.
    pub lifetime_max: f32,
    /// Continuous spawn rate (particles/sec).
    pub rate: f32,
}

/// Compile a single [`EmitterDef`] into a [`GpuParticleBridgeConfig`] compatible with
/// `aether_render::gpu_particles::GpuParticleEngine`.
pub fn compile_emitter_gpu_config(em: &EmitterDef) -> GpuParticleBridgeConfig {
    let mut cfg = GpuParticleBridgeConfig {
        count: em.max_particles.clamp(1, MAX_GPU_PARTICLES),
        emitter_origin: em.origin,
        gravity: 0.0,
        wind: [0.0; 3],
        curl_strength: 0.0,
        floor_y: 0.0,
        color_start: [1.0, 1.0, 1.0, 1.0],
        color_end: [1.0, 1.0, 1.0, 0.0],
        size: 0.05,
    };

    for m in &em.stages.init {
        match m {
            InitModule::InitialColor { rgba, .. } => {
                cfg.color_start = *rgba;
                cfg.color_end = [rgba[0], rgba[1], rgba[2], 0.0];
            }
            InitModule::InitialSize { min, max, .. } => {
                cfg.size = (0.5 * (min + max)).clamp(0.002, 2.0);
            }
            _ => {}
        }
    }

    for m in &em.stages.update {
        match m {
            UpdateModule::Gravity { acceleration } => cfg.gravity = acceleration[1],
            UpdateModule::Wind { velocity, .. } => cfg.wind = *velocity,
            UpdateModule::CurlNoise { strength, .. } => cfg.curl_strength = *strength,
            UpdateModule::PlaneCollision { point, .. } => cfg.floor_y = point[1],
            UpdateModule::DepthBufferCollision {
                fallback_floor_y: Some(y),
                ..
            } => cfg.floor_y = *y,
            UpdateModule::SizeOverLife { curve } => {
                let s0 = curve.sample(0.0);
                if s0 > 0.0 {
                    cfg.size = (cfg.size * s0).clamp(0.002, 2.0);
                }
            }
            UpdateModule::ColorOverLife { gradient } => {
                cfg.color_start = gradient.sample(0.0);
                cfg.color_end = gradient.sample(1.0);
            }
            _ => {}
        }
    }

    cfg
}

/// Compile the primary enabled emitter of a [`VfxAsset`] into a [`GpuParticleBridgeConfig`].
///
/// Mirrors `aether_render::niagara_vfx::VfxSystem::to_gpu_particle_config`.
pub fn compile_gpu_particle_config(asset: &VfxAsset) -> GpuParticleBridgeConfig {
    let Some(em) = asset.emitters.iter().find(|e| e.enabled) else {
        return GpuParticleBridgeConfig::default();
    };
    compile_emitter_gpu_config(em)
}

/// Compile every enabled emitter in `asset` into its GPU bridge config.
pub fn compile_all_emitters_gpu_configs(
    asset: &VfxAsset,
) -> Vec<(String, GpuParticleBridgeConfig)> {
    asset
        .emitters
        .iter()
        .filter(|e| e.enabled)
        .map(|e| (e.id.clone(), compile_emitter_gpu_config(e)))
        .collect()
}

/// Map an [`EmitterDef`] onto the legacy CPU billboard `aether_render::particles::ParticleEmitter`.
pub fn compile_legacy_emitter(em: &EmitterDef) -> LegacyEmitterBridge {
    let spread = match &em.shape {
        EmitterShape::Point => 0.02,
        EmitterShape::Sphere { radius, .. } => *radius,
        EmitterShape::Cone { radius, .. } => *radius,
        EmitterShape::Box { half_extents, .. } => {
            half_extents[0].max(half_extents[1]).max(half_extents[2])
        }
        EmitterShape::MeshSurface { .. } => 0.5,
    };

    let mut vel_min = [-0.2, 0.5, -0.2];
    let mut vel_max = [0.2, 1.5, 0.2];
    let mut base_size = 0.05;
    let mut base_color = [1.0, 1.0, 1.0];

    for m in &em.stages.init {
        match m {
            InitModule::InitialVelocity { mode } => match mode {
                VelocityMode::Range { min, max } => {
                    vel_min = *min;
                    vel_max = *max;
                }
                VelocityMode::Radial {
                    speed_min,
                    speed_max,
                } => {
                    let s = speed_max.abs().max(speed_min.abs());
                    vel_min = [-s, -s, -s];
                    vel_max = [s, s, s];
                }
                VelocityMode::Cone {
                    direction,
                    speed_min,
                    speed_max,
                    ..
                } => {
                    vel_min = [
                        direction[0] * speed_min,
                        direction[1] * speed_min,
                        direction[2] * speed_min,
                    ];
                    vel_max = [
                        direction[0] * speed_max,
                        direction[1] * speed_max,
                        direction[2] * speed_max,
                    ];
                }
            },
            InitModule::InitialSize { min, max, .. } => base_size = 0.5 * (min + max),
            InitModule::InitialColor { rgba, .. } => base_color = [rgba[0], rgba[1], rgba[2]],
            _ => {}
        }
    }

    let mut gravity = [0.0; 3];
    let mut drag = 0.0;
    let mut turbulence = 0.0;
    let mut size_start = base_size;
    let mut size_end = base_size * 0.25;
    let mut color_start = base_color;
    let mut color_end = [
        base_color[0] * 0.2,
        base_color[1] * 0.2,
        base_color[2] * 0.2,
    ];

    for m in &em.stages.update {
        match m {
            UpdateModule::Gravity { acceleration } => gravity = *acceleration,
            UpdateModule::Drag { coefficient } => drag = *coefficient,
            UpdateModule::CurlNoise { strength, .. } => turbulence = *strength,
            UpdateModule::SizeOverLife { curve } => {
                size_start = base_size * curve.sample(0.0);
                size_end = base_size * curve.sample(1.0);
            }
            UpdateModule::ColorOverLife { gradient } => {
                let c0 = gradient.sample(0.0);
                let c1 = gradient.sample(1.0);
                color_start = [c0[0], c0[1], c0[2]];
                color_end = [c1[0], c1[1], c1[2]];
            }
            _ => {}
        }
    }

    let rate = em
        .stages
        .spawn
        .iter()
        .map(|s| match s {
            SpawnModule::Rate { rate_per_sec } => *rate_per_sec,
            SpawnModule::RateCurve { scale, .. } => *scale,
            SpawnModule::Burst { count, .. } => *count as f32,
            SpawnModule::OnEvent { .. } => 0.0,
        })
        .sum();

    LegacyEmitterBridge {
        origin: em.origin,
        spread,
        velocity_min: vel_min,
        velocity_max: vel_max,
        gravity,
        drag,
        turbulence,
        size_start,
        size_end,
        color_start,
        color_end,
        lifetime_min: em.lifetime.min,
        lifetime_max: em.lifetime.max,
        rate,
    }
}
