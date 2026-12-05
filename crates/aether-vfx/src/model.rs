//! Pure-Rust GPU-friendly particle/VFX authoring data model (`aether.vfx.v1`).
//!
//! Designed to mirror AAA staged execution (Unreal Niagara / Unity VFX Graph / Frostbite VFX)
//! while mapping cleanly onto Aether's existing `aether-render` particle pipelines
//! (`particles.rs`, `gpu_particles.rs`, `niagara_vfx.rs`) without pulling GPU dependencies.

use serde::{Deserialize, Serialize};

/// Canonical schema identifier for v1 VFX assets.
pub const VFX_SCHEMA_ID: &str = "aether.vfx.v1";

/// Legacy schema identifier accepted by the automatic upgrade path.
pub const VFX_LEGACY_SCHEMA_V0: &str = "aether.vfx.v0";

/// Current format version written by the serializer.
pub const VFX_FORMAT_VERSION: u32 = 1;

/// Matches `aether_render::gpu_particles::MAX_GPU_PARTICLES`.
pub const MAX_GPU_PARTICLES: u32 = 262_144;

/// Matches `aether_render::particles::MAX_PARTICLES`.
pub const MAX_CPU_BILLBOARDS: usize = 4_096;

/// Matches `aether_render::particles::MAX_PARTICLE_STREAKS`.
pub const MAX_CPU_STREAKS: usize = 8_192;

/// Upper bound on spawn rate per second per emitter to prevent runaway allocations.
pub const MAX_SAFE_SPAWN_RATE: f32 = 250_000.0;

/// Bytes per particle in the canonical GPU-aligned SoA/SSBO state layout:
/// `pos_age` (16B) + `vel_life` (16B) + `color` (16B) + `size_rot_angvel_mass` (16B).
pub const GPU_PARTICLE_STRIDE_BYTES: u64 = 64;

/// Top-level versioned VFX system asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VfxAsset {
    /// Schema identifier, always [`VFX_SCHEMA_ID`] after load/upgrade.
    pub schema: String,
    /// Monotonically increasing integer format version (currently `1`).
    pub version: u32,
    /// Schema lineage and applied migrations for forward/backward tooling compatibility.
    #[serde(default)]
    pub upgrade_path: UpgradePath,
    /// Stable snake_case identifier (e.g. `muzzle_flash`, `explosion_large`).
    pub id: String,
    /// Artist-facing display name.
    pub name: String,
    /// Functional effect category for filtering and global scalability groups.
    pub category: VfxCategory,
    /// Free-form search tags (e.g. `weapon`, `one_shot`, `hdr`).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Content-rating and accessibility toggles (e.g. toggleable gore / blood).
    #[serde(default)]
    pub content_flags: ContentFlags,
    /// Master PRNG seed for deterministic simulation across runs.
    pub seed: u64,
    /// Determinism configuration for CPU/GPU stepping.
    #[serde(default)]
    pub determinism: DeterminismMode,
    /// Nominal system duration in seconds (for one-shots or loop cycle length).
    pub duration_sec: f32,
    /// Whether the system continuously loops after `duration_sec`.
    pub looping: bool,
    /// Pre-roll warmup time in seconds before frame 0 (for ambient/weather/fire loops).
    #[serde(default)]
    pub warmup_sec: f32,
    /// Default simulation coordinate space.
    #[serde(default)]
    pub space: SimulationSpace,
    /// Spatial culling bounds policy (fixed AABB is preferred for GPU compute culling).
    #[serde(default)]
    pub bounds: BoundsRule,
    /// LOD scaling, culling rules, and hard particle caps.
    pub lod: LodBudgetConfig,
    /// Authored/measured resource budget estimate for this effect.
    pub budget_estimate: BudgetEstimate,
    /// Ordered list of emitters executed in this system.
    pub emitters: Vec<EmitterDef>,
}

/// Tracks schema upgrade history so editors and cook pipelines can audit migrations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpgradePath {
    /// Format version the file was originally authored against.
    pub authored_version: u32,
    /// Minimum loader format version required to interpret this asset.
    pub min_reader_version: u32,
    /// Ordered list of migration ids applied when loading this asset.
    #[serde(default)]
    pub migrations_applied: Vec<String>,
    /// Optional source schema identifier prior to upgrade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_format: Option<String>,
}

impl Default for UpgradePath {
    fn default() -> Self {
        Self {
            authored_version: VFX_FORMAT_VERSION,
            min_reader_version: VFX_FORMAT_VERSION,
            migrations_applied: Vec::new(),
            source_format: None,
        }
    }
}

/// High-level taxonomy for VFX scalability groups and preset discovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VfxCategory {
    /// Weapon muzzle flashes, tracers, and ballistic hit sparks.
    Combat,
    /// Explosions, shockwaves, and structural debris.
    Destruction,
    /// Fire, torches, campfires, embers, and smoke plumes.
    FireSmoke,
    /// Rain, snow, wind-driven precipitation, and storms.
    Weather,
    /// Dust motes, fog wisps, and low-cost environmental ambience.
    Ambient,
    /// Spells, heals, shields, portals, and arcane lightning.
    Magic,
    /// Falling leaves, footsteps, and natural environmental interactions.
    Nature,
    /// Water splashes, spray, and liquid impacts.
    Liquid,
    /// Blood spurts and mature combat impacts (must be toggleable).
    Gore,
}

/// Content-safety and accessibility flags.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContentFlags {
    /// True when the effect depicts blood or gore.
    #[serde(default)]
    pub gore: bool,
    /// True when gameplay/user settings may disable or substitute this effect.
    #[serde(default)]
    pub toggleable: bool,
    /// True when the effect contains rapid high-luminance HDR flashes.
    #[serde(default)]
    pub flashing_lights: bool,
    /// Optional non-gore/reduced-flash fallback preset id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_preset: Option<String>,
}

/// Determinism policy for simulation execution.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum DeterminismMode {
    /// Seeded PRNG driven directly from `VfxAsset::seed` with caller-supplied `dt`.
    Seeded,
    /// Seeded PRNG stepped only in fixed increments of `dt_sec` for bit-identical replay.
    FixedTimestep {
        /// Fixed simulation sub-step in seconds (e.g. `1.0 / 60.0`).
        dt_sec: f32,
    },
}

impl Default for DeterminismMode {
    fn default() -> Self {
        Self::FixedTimestep { dt_sec: 1.0 / 60.0 }
    }
}

/// Coordinate frame in which particle positions and velocities evolve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimulationSpace {
    /// Particles follow the emitter transform.
    Local,
    /// Particles detach into world coordinates after spawning.
    #[default]
    World,
}

/// Bounding-box rule used by frustum and occlusion culling.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BoundsRule {
    /// Pre-authored static local AABB (zero CPU readback, required for pure GPU culling).
    Fixed {
        /// Local minimum corner in meters.
        min: [f32; 3],
        /// Local maximum corner in meters.
        max: [f32; 3],
    },
    /// Dynamically expanded from simulated particles plus `padding` meters.
    Dynamic {
        /// Margin added to all six AABB faces in meters.
        padding: f32,
    },
}

impl Default for BoundsRule {
    fn default() -> Self {
        Self::Fixed {
            min: [-2.0, -1.0, -2.0],
            max: [2.0, 4.0, 2.0],
        }
    }
}

/// Hardware performance tier used for budget validation and scalability.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum PlatformTier {
    /// Mid-range mobile / handheld GPU tier (30–60 FPS, tight fill-rate).
    Mobile,
    /// Current-gen console / mid-range desktop GPU tier (60 FPS target).
    #[default]
    Console,
    /// Enthusiast desktop GPU tier (60–120+ FPS, high compute headroom).
    Pc,
}

/// Hard per-system resource ceilings for a given [`PlatformTier`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlatformBudgetLimits {
    /// Maximum simultaneous particles permitted for a single system instance.
    pub max_particles: u32,
    /// Maximum recommended local overdraw layer multiplier.
    pub max_overdraw_layers: f32,
    /// Maximum GPU buffer footprint per system instance in bytes.
    pub max_gpu_memory_bytes: u64,
    /// Maximum draw calls emitted by a single VFX system.
    pub max_draw_calls: u32,
    /// Default global spawn-rate multiplier for this tier.
    pub default_spawn_scale: f32,
}

impl PlatformTier {
    /// Hard per-system resource ceilings aligned with AAA shipping practice.
    pub const fn limits(self) -> PlatformBudgetLimits {
        match self {
            Self::Mobile => PlatformBudgetLimits {
                max_particles: 2_048,
                max_overdraw_layers: 4.0,
                max_gpu_memory_bytes: 512 * 1024,
                max_draw_calls: 4,
                default_spawn_scale: 0.40,
            },
            Self::Console => PlatformBudgetLimits {
                max_particles: 32_768,
                max_overdraw_layers: 12.0,
                max_gpu_memory_bytes: 8 * 1024 * 1024,
                max_draw_calls: 8,
                default_spawn_scale: 0.75,
            },
            Self::Pc => PlatformBudgetLimits {
                max_particles: MAX_GPU_PARTICLES,
                max_overdraw_layers: 20.0,
                max_gpu_memory_bytes: 32 * 1024 * 1024,
                max_draw_calls: 16,
                default_spawn_scale: 1.0,
            },
        }
    }
}

/// System-wide LOD scaling, culling, and hard particle cap rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodBudgetConfig {
    /// Hard simultaneous particle ceiling across all emitters in this asset.
    pub max_particles_total: u32,
    /// Distance, frustum, and offscreen culling rules.
    pub culling: CullingPolicy,
    /// Ordered distance LOD tiers (ascending `max_distance_m`).
    #[serde(default)]
    pub levels: Vec<LodLevel>,
}

/// Culling rules applied before simulation and submission.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CullingPolicy {
    /// Hard cull distance in meters beyond which the system stops simulating and drawing.
    pub max_distance_m: f32,
    /// Whether the system is culled against the camera frustum using `bounds`.
    pub frustum_cull: bool,
    /// Whether hardware/Hi-Z occlusion culling may suspend this system.
    #[serde(default = "default_true")]
    pub occlusion_cull: bool,
    /// Behavior when the system leaves the camera frustum.
    #[serde(default)]
    pub offscreen_behavior: OffscreenBehavior,
}

/// Simulation policy while an emitter is outside the camera frustum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OffscreenBehavior {
    /// Freeze simulation state until back in view.
    #[default]
    Pause,
    /// Kill active particles and reset on re-entry.
    Cull,
    /// Continue ticking at reduced rate (used for gameplay-coupled trails or persistent smoke).
    ContinueLowRate,
}

/// Distance-scaled LOD tier with hysteresis to prevent boundary popping.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LodLevel {
    /// Upper camera distance bound in meters for this LOD tier.
    pub max_distance_m: f32,
    /// Hysteresis band in meters to avoid oscillation across LOD boundaries.
    #[serde(default)]
    pub hysteresis_m: f32,
    /// Multiplier applied to continuous spawn rates and burst counts (`0.0..=1.0`).
    pub spawn_rate_scale: f32,
    /// Multiplier applied to emitter `max_particles` (`0.0..=1.0`).
    pub max_particles_scale: f32,
    /// Suppresses secondary sub-emitter spawns at this LOD.
    #[serde(default)]
    pub disable_sub_emitters: bool,
    /// Disables collision checks at this LOD to save ALU/depth fetches.
    #[serde(default)]
    pub disable_collision: bool,
    /// Substitutes simpler sprite quads in place of mesh particles at distance.
    #[serde(default)]
    pub force_sprite_fallback: bool,
}

/// Documented and verifiable budget estimate embedded in every VFX preset.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BudgetEstimate {
    /// Expected peak simultaneous live particles across all emitters.
    pub peak_particles: u32,
    /// Estimated peak local transparent overdraw layers (e.g. `2.5` = 2.5x).
    pub estimated_overdraw_layers: f32,
    /// Estimated GPU buffer memory in bytes (particle SSBO + ribbons + LUTs).
    pub gpu_memory_bytes: u64,
    /// Number of render draw calls issued by active render modules.
    pub draw_calls: u32,
    /// Lowest platform tier this preset is budgeted to run on unmodified.
    pub target_tier: PlatformTier,
}

/// Execution target hint for an emitter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimTarget {
    /// Offload simulation to GPU compute shaders (preferred for >64 particles).
    GpuCompute,
    /// Simulate on CPU (used for deterministic gameplay hooks or tiny light emitters).
    CpuReference,
    /// Let the runtime pick based on `max_particles` and features.
    #[default]
    Auto,
}

/// Closed `[min, max]` scalar range.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ValueRange {
    /// Lower bound (inclusive).
    pub min: f32,
    /// Upper bound (inclusive).
    pub max: f32,
}

impl ValueRange {
    /// Construct a constant range `[v, v]`.
    pub const fn constant(v: f32) -> Self {
        Self { min: v, max: v }
    }

    /// Construct a `[min, max]` range.
    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    /// Linearly interpolate within `[min, max]` for `u` in `[0, 1]`.
    #[inline]
    pub fn sample(self, u: f32) -> f32 {
        self.min + (self.max - self.min) * u.clamp(0.0, 1.0)
    }
}

/// One emitter inside a [`VfxAsset`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmitterDef {
    /// Unique identifier within the parent [`VfxAsset`].
    pub id: String,
    /// Allows artists to mute an emitter without deleting it.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Optional per-emitter deterministic RNG salt XORed with system seed.
    #[serde(default)]
    pub seed_offset: u32,
    /// Preferred execution target.
    #[serde(default)]
    pub sim_target: SimTarget,
    /// Hard simultaneous live particle cap for this emitter.
    pub max_particles: u32,
    /// Coordinate frame for this emitter.
    #[serde(default)]
    pub space: SimulationSpace,
    /// Local offset from the system origin in meters.
    #[serde(default)]
    pub origin: [f32; 3],
    /// Particle lifetime range in seconds.
    pub lifetime: ValueRange,
    /// Spatial spawn volume / surface shape.
    pub shape: EmitterShape,
    /// Staged execution graph (`spawn`, `init`, `update`, `render`).
    pub stages: EmitterStages,
}

/// Geometric volume or surface from which particles are initialized.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EmitterShape {
    /// Single point at `origin`.
    Point,
    /// Sphere centered at `origin`.
    Sphere {
        /// Sphere radius in meters (`> 0`).
        radius: f32,
        /// When true, particles spawn on the spherical shell instead of inside the volume.
        #[serde(default)]
        surface_only: bool,
    },
    /// Cone opening along `+Y` from `origin`.
    Cone {
        /// Half-angle in degrees (`0 < angle_deg <= 90`).
        angle_deg: f32,
        /// Base aperture radius in meters (`>= 0`).
        radius: f32,
        /// Cone height along `+Y` in meters (`>= 0`).
        #[serde(default)]
        length: f32,
        /// When true, particles spawn on the cone shell.
        #[serde(default)]
        surface_only: bool,
    },
    /// Axis-aligned box centered at `origin`.
    Box {
        /// Positive half-extents `[hx, hy, hz]` in meters.
        half_extents: [f32; 3],
        /// When true, particles spawn on the 6 faces of the box.
        #[serde(default)]
        surface_only: bool,
    },
    /// Triangle mesh surface emitter (e.g. hex shield domes, burning characters).
    MeshSurface {
        /// Project-relative path to a cooked/glTF mesh asset.
        mesh_asset: String,
        /// Weight triangle selection by surface area for uniform density.
        #[serde(default = "default_true")]
        triangle_area_weighted: bool,
        /// Offset along sampled triangle normal in meters.
        #[serde(default)]
        normal_offset: f32,
    },
}

/// Strict 4-stage Niagara / VFX Graph execution pipeline per emitter.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct EmitterStages {
    /// Stage 1: Determines how many particles spawn this frame.
    #[serde(default)]
    pub spawn: Vec<SpawnModule>,
    /// Stage 2: Runs once per newly spawned particle to initialize attributes.
    #[serde(default)]
    pub init: Vec<InitModule>,
    /// Stage 3: Runs every simulation step for every live particle.
    #[serde(default)]
    pub update: Vec<UpdateModule>,
    /// Stage 4: Declares how live particles are rendered (sprites, meshes, ribbons, lights).
    #[serde(default)]
    pub render: Vec<RenderModule>,
}

/// Stage 1 (Spawn) module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SpawnModule {
    /// Constant continuous spawn rate in particles per second.
    Rate {
        /// Particles per second (`>= 0`).
        rate_per_sec: f32,
    },
    /// Time-varying continuous spawn rate sampled over emitter normalized duration `[0, 1]`.
    RateCurve {
        /// Normalized curve multiplier over system duration.
        curve: FloatCurve,
        /// Peak rate scale in particles per second (`>= 0`).
        scale: f32,
    },
    /// Discrete burst of particles fired at `time_sec`, optionally repeated `cycles` times.
    Burst {
        /// First burst timestamp in seconds (`>= 0`).
        time_sec: f32,
        /// Minimum particles emitted per cycle (`>= 1`).
        count: u32,
        /// Optional maximum particles emitted per cycle (`>= count`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        count_max: Option<u32>,
        /// Number of burst cycles (`>= 1`; unbounded `0` is rejected by validation).
        #[serde(default = "default_one")]
        cycles: u32,
        /// Seconds between consecutive cycles (must be `> 0` when `cycles > 1`).
        #[serde(default)]
        interval_sec: f32,
        /// Trigger probability per cycle in `[0, 1]`.
        #[serde(default = "default_one_f32")]
        probability: f32,
    },
    /// Sub-emitter spawn triggered by an event emitted from another emitter.
    OnEvent {
        /// Event channel name (matched against [`UpdateModule::EmitEvent`] or collision `emit_event`).
        event_name: String,
        /// Particles spawned per received event.
        count: u32,
        /// Spawn at the triggering particle's position instead of local origin.
        #[serde(default = "default_true")]
        inherit_position: bool,
        /// Scale factor applied to the triggering particle's velocity (`0.0` = ignore).
        #[serde(default)]
        inherit_velocity_scale: f32,
    },
}

/// Velocity initialization distribution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum VelocityMode {
    /// Independent per-axis uniform `[min, max]` velocity in m/s.
    Range {
        /// Minimum `[vx, vy, vz]` in m/s.
        min: [f32; 3],
        /// Maximum `[vx, vy, vz]` in m/s.
        max: [f32; 3],
    },
    /// Radial velocity outward from emitter origin / shape normal.
    Radial {
        /// Minimum speed in m/s.
        speed_min: f32,
        /// Maximum speed in m/s.
        speed_max: f32,
    },
    /// Directional cone spray around `direction`.
    Cone {
        /// Axis direction (normalized during simulation; must be non-zero).
        direction: [f32; 3],
        /// Half-angle spread in degrees (`0..=180`).
        angle_deg: f32,
        /// Minimum speed in m/s.
        speed_min: f32,
        /// Maximum speed in m/s.
        speed_max: f32,
    },
}

/// Stage 2 (Init) attribute initialization module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InitModule {
    /// Adds a random per-axis offset to the shape-sampled initial position.
    PositionOffset {
        /// Minimum offset `[x, y, z]` in meters.
        min: [f32; 3],
        /// Maximum offset `[x, y, z]` in meters.
        max: [f32; 3],
    },
    /// Sets initial particle velocity.
    InitialVelocity {
        /// Velocity distribution mode.
        #[serde(flatten)]
        mode: VelocityMode,
    },
    /// Sets initial linear HDR RGBA color (values `> 1.0` drive bloom).
    InitialColor {
        /// Minimum / base linear RGBA.
        rgba: [f32; 4],
        /// Optional upper linear RGBA bound for per-particle color variation.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rgba_max: Option<[f32; 4]>,
    },
    /// Sets initial particle size (billboard radius or mesh uniform scale) in meters.
    InitialSize {
        /// Minimum size in meters (`> 0`).
        min: f32,
        /// Maximum size in meters (`>= min`).
        max: f32,
        /// Optional non-uniform scale multiplier `[sx, sy, sz]` for mesh/stretched sprites.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        non_uniform_scale: Option<[f32; 3]>,
    },
    /// Sets initial roll rotation and angular velocity in degrees / degrees-per-second.
    InitialRotation {
        /// Minimum initial angle in degrees.
        angle_min_deg: f32,
        /// Maximum initial angle in degrees.
        angle_max_deg: f32,
        /// Minimum angular velocity in degrees per second.
        #[serde(default)]
        angular_velocity_min_deg: f32,
        /// Maximum angular velocity in degrees per second.
        #[serde(default)]
        angular_velocity_max_deg: f32,
    },
    /// Staggers initial normalized age `[0, 1)` on spawn (useful for instant-populated flames/motes).
    InitialAge {
        /// Minimum normalized age in `[0, 1)`.
        min_normalized: f32,
        /// Maximum normalized age in `[0, 1)`.
        max_normalized: f32,
    },
    /// Sets particle mass in kilograms (modulates force acceleration for physics-driven forces).
    Mass {
        /// Minimum mass (`> 0`).
        min: f32,
        /// Maximum mass (`>= min`).
        max: f32,
    },
}

/// Trigger condition for emitting a sub-emitter event.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventTrigger {
    /// Emit once when a particle is born.
    OnSpawn,
    /// Emit once when a particle reaches end of life.
    OnDeath,
    /// Emit whenever a particle registers a collision hit.
    OnCollision,
    /// Emit once when a particle crosses `normalized_age` in `(0, 1)`.
    OnAge {
        /// Normalized lifetime threshold in `(0, 1)`.
        normalized_age: f32,
    },
}

/// Stage 3 (Update) per-frame simulation module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum UpdateModule {
    /// Constant acceleration vector in m/s² (e.g. `[0.0, -9.81, 0.0]` or positive buoyancy).
    Gravity {
        /// Acceleration `[ax, ay, az]` in m/s².
        acceleration: [f32; 3],
    },
    /// Linear aerodynamic drag damping (`coefficient >= 0`).
    Drag {
        /// Drag damping factor per second (`>= 0`).
        coefficient: f32,
    },
    /// Divergence-free 3D curl noise turbulence (matches `gpu_particles.wgsl::curl_field`).
    CurlNoise {
        /// Acceleration amplitude in m/s².
        strength: f32,
        /// Spatial frequency multiplier (`> 0`).
        frequency: f32,
        /// Temporal scroll speed.
        #[serde(default = "default_half_f32")]
        scroll_speed: f32,
        /// Octave count (`1..=4`).
        #[serde(default = "default_one_u8")]
        octaves: u8,
    },
    /// Rotational vortex swirl + radial inward pull around an axis.
    Vortex {
        /// Center point of the vortex in emitter space.
        #[serde(default)]
        origin: [f32; 3],
        /// Rotation axis (must be non-zero).
        axis: [f32; 3],
        /// Tangential swirl acceleration in m/s².
        tangential_strength: f32,
        /// Radial inward pull acceleration in m/s² (negative pushes outward).
        #[serde(default)]
        pull_strength: f32,
        /// Influence radius in meters (`> 0`).
        radius: f32,
    },
    /// Point attractor pulling (or repelling, if negative) particles toward `target`.
    Attractor {
        /// Target point in simulation space.
        target: [f32; 3],
        /// Force strength in m/s².
        strength: f32,
        /// Maximum influence radius in meters (`> 0`).
        radius: f32,
        /// Distance attenuation exponent (`>= 0`; `0` = constant, `1` = linear, `2` = inverse-square).
        #[serde(default = "default_one_f32")]
        falloff_exponent: f32,
        /// Optional radius inside which particles are consumed/killed (`0` = disabled).
        #[serde(default)]
        kill_radius: f32,
    },
    /// Directional wind with optional sinusoidal gust modulation.
    Wind {
        /// Base wind force/velocity vector `[wx, wy, wz]`.
        velocity: [f32; 3],
        /// Gust amplitude multiplier (`>= 0`).
        #[serde(default)]
        gust_strength: f32,
        /// Gust oscillation frequency in Hz (`>= 0`).
        #[serde(default)]
        gust_frequency: f32,
    },
    /// Evaluates linear HDR RGBA color over normalized particle age `[0, 1]`.
    ColorOverLife {
        /// Color gradient keys over normalized age.
        gradient: ColorGradient,
    },
    /// Multiplies base particle size by a curve over normalized particle age `[0, 1]`.
    SizeOverLife {
        /// Non-negative size multiplier curve.
        curve: FloatCurve,
    },
    /// Multiplies particle alpha by a curve over normalized particle age `[0, 1]`.
    AlphaOverLife {
        /// Alpha multiplier curve in `[0, 1]`.
        curve: FloatCurve,
    },
    /// Scales particle speed by a curve over normalized particle age `[0, 1]`.
    VelocityScaleOverLife {
        /// Non-negative velocity scale curve.
        curve: FloatCurve,
    },
    /// Scales angular velocity by a curve over normalized particle age `[0, 1]`.
    RotationRateOverLife {
        /// Angular velocity multiplier curve.
        curve: FloatCurve,
    },
    /// Analytic infinite-plane collision with bounce, friction, kill, and event emission.
    PlaneCollision {
        /// Point on the collision plane.
        point: [f32; 3],
        /// Plane normal (must be non-zero).
        normal: [f32; 3],
        /// Bounce elasticity in `[0, 1]`.
        restitution: f32,
        /// Tangential velocity damping on impact in `[0, 1]`.
        #[serde(default)]
        friction: f32,
        /// Kill particle immediately on contact.
        #[serde(default)]
        kill_on_hit: bool,
        /// Optional event channel emitted on collision.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emit_event: Option<String>,
    },
    /// Abstract screen-space depth-buffer collision descriptor for GPU passes.
    DepthBufferCollision {
        /// Depth slab thickness in meters (`> 0`) to prevent tunneling behind thin walls.
        thickness_m: f32,
        /// Bounce elasticity in `[0, 1]`.
        restitution: f32,
        /// Tangential friction in `[0, 1]`.
        #[serde(default)]
        friction: f32,
        /// Kill particle immediately on depth intersection.
        #[serde(default)]
        kill_on_hit: bool,
        /// Optional analytic floor Y used by the deterministic CPU reference simulator.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_floor_y: Option<f32>,
        /// Optional event channel emitted on collision.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        emit_event: Option<String>,
    },
    /// Emits a named event consumed by [`SpawnModule::OnEvent`] in downstream emitters.
    EmitEvent {
        /// Condition that triggers the event.
        trigger: EventTrigger,
        /// Target event channel name.
        event_name: String,
        /// Safety cap on events emitted per simulation frame (`>= 1`).
        #[serde(default = "default_max_events")]
        max_events_per_frame: u32,
    },
}

/// Stage 4 (Render) module.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RenderModule {
    /// Camera-facing, velocity-stretched, or axis-locked billboard sprite renderer.
    Sprite {
        /// Optional project-relative texture or flipbook atlas path (`None` = procedural radial glow).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        texture: Option<String>,
        /// Framebuffer blending mode.
        blend_mode: BlendMode,
        /// Billboard orientation mode.
        #[serde(default)]
        alignment: SpriteAlignment,
        /// Velocity stretch multiplier (active for `VelocityAligned`; `>= 0`).
        #[serde(default)]
        stretch_scale: f32,
        /// Depth-aware soft-particle fade parameters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        soft_particles: Option<SoftParticleParams>,
        /// Sub-UV flipbook sheet animation parameters.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flipbook: Option<FlipbookParams>,
        /// Whether the sprite receives scene lighting (`false` = emissive unlit).
        #[serde(default)]
        lit: bool,
        /// Transparent depth-sorting strategy.
        #[serde(default)]
        sort_mode: SortMode,
    },
    /// Instanced 3D mesh particle renderer (debris chunks, leaves, arcane shards).
    Mesh {
        /// Project-relative mesh asset path.
        mesh_asset: String,
        /// Optional material override path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        material_asset: Option<String>,
        /// Optional base color / emissive texture path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        texture: Option<String>,
        /// Blend mode (`Alpha` or `PremultipliedAlpha` for translucent shells; `Additive` for energy).
        blend_mode: BlendMode,
        /// Whether instanced meshes cast shadows.
        #[serde(default)]
        cast_shadows: bool,
        /// Align mesh forward axis with instantaneous velocity.
        #[serde(default)]
        orient_to_velocity: bool,
    },
    /// Continuous strip / trail renderer connecting particle history positions.
    Ribbon {
        /// Optional ribbon texture path.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        texture: Option<String>,
        /// Framebuffer blending mode.
        blend_mode: BlendMode,
        /// Base ribbon width in meters (`> 0`).
        width: f32,
        /// Optional width profile along normalized trail length `[0 = head, 1 = tail]`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_over_trail: Option<FloatCurve>,
        /// Maximum history segments retained per particle (`>= 2`).
        max_segments: u32,
        /// Minimum distance in meters before appending a new trail vertex (`> 0`).
        min_segment_distance: f32,
        /// Texture V tiling factor along trail length (`> 0`).
        #[serde(default = "default_one_f32")]
        uv_tiling: f32,
        /// Smoothness tessellation factor (`1..=8`).
        #[serde(default = "default_one_u8")]
        tessellation: u8,
        /// Optional soft-particle depth fade.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        soft_particles: Option<SoftParticleParams>,
        /// Orient ribbon normal toward camera (`true`) or lock to up axis (`false`).
        #[serde(default = "default_true")]
        face_camera: bool,
    },
    /// Dynamic point-light emitter (maps to `aether_render::niagara_vfx::VfxRendererKind::PointLight`).
    PointLight {
        /// Radiance multiplier on particle RGB.
        color_scale: f32,
        /// Light attenuation radius in meters (`> 0`).
        radius: f32,
        /// Hard cap on simultaneous active lights emitted by this renderer (`>= 1`).
        max_lights: u32,
    },
}

/// Framebuffer blend mode for transparent VFX rendering.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// Additive (`One + One`): fire, sparks, muzzle flashes, lightning, magic glow.
    Additive,
    /// Straight alpha (`SrcAlpha + OneMinusSrcAlpha`): smoke, dust, snow, water mist.
    Alpha,
    /// Premultiplied alpha (`One + OneMinusSrcAlpha`): combined smoke + emissive fire in one draw call.
    PremultipliedAlpha,
}

/// Billboard orientation mode for sprite renderers.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SpriteAlignment {
    /// Always faces the active camera.
    #[default]
    CameraFacing,
    /// Stretched along particle velocity vector (rain streaks, sparks, tracers).
    VelocityAligned,
    /// Locked to a world/local axis (ground shockwave rings, water ripples).
    AxisLocked {
        /// Alignment normal axis (must be non-zero).
        axis: [f32; 3],
    },
}

/// Particle draw sorting strategy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortMode {
    /// Unsorted (ideal for `Additive` blending — zero sort cost on GPU).
    #[default]
    None,
    /// Back-to-front by camera view depth (recommended for `Alpha` / `PremultipliedAlpha`).
    BackToFront,
    /// Youngest particles rendered on top.
    YoungestFirst,
    /// Oldest particles rendered on top.
    OldestFirst,
}

/// Depth-aware soft-particle intersection fade parameters.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SoftParticleParams {
    /// World-space depth distance in meters over which alpha fades near opaque geometry (`> 0`).
    pub fade_distance_m: f32,
    /// Curve contrast exponent (`> 0`, typically `1.0..=2.0`).
    #[serde(default = "default_one_f32")]
    pub contrast: f32,
}

/// Flipbook (Sub-UV) playback behavior.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipbookLoopMode {
    /// Play frames `0..cols*rows` once over particle lifetime.
    #[default]
    LifetimeMapped,
    /// Advance at fixed `fps` and clamp on final frame.
    PlayOnce,
    /// Advance at fixed `fps` and wrap continuously.
    Loop,
}

/// Sub-UV flipbook texture atlas configuration.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlipbookParams {
    /// Number of horizontal columns in the atlas (`>= 1`).
    pub cols: u32,
    /// Number of vertical rows in the atlas (`>= 1`).
    pub rows: u32,
    /// Playback frame rate in frames per second (`> 0` for `PlayOnce`/`Loop`, `>= 0` for `LifetimeMapped`).
    pub fps: f32,
    /// Playback mode.
    #[serde(default)]
    pub loop_mode: FlipbookLoopMode,
    /// Cross-fade consecutive frames to eliminate stepping on slow smoke/fire.
    #[serde(default = "default_true")]
    pub frame_blending: bool,
    /// Start each particle on a deterministic random atlas frame.
    #[serde(default)]
    pub random_start_frame: bool,
}

/// Interpolation mode for [`FloatCurve`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveInterpolation {
    /// Piecewise linear interpolation (matches `aether_render::niagara_vfx::VfxCurve`).
    #[default]
    Linear,
    /// Hold previous key value until next key.
    Step,
    /// Cubic Hermite smoothstep between adjacent keys.
    SmoothStep,
}

/// Single keyframe on a 1D [`FloatCurve`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct CurveKey {
    /// Normalized time in `[0.0, 1.0]`.
    pub t: f32,
    /// Output scalar value at time `t`.
    pub value: f32,
}

/// Keyframed 1D curve over normalized time `t in [0.0, 1.0]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FloatCurve {
    /// Ordered keyframes (monotonically non-decreasing `t` in `[0.0, 1.0]`).
    pub keys: Vec<CurveKey>,
    /// Interpolation mode between adjacent keys.
    #[serde(default)]
    pub interpolation: CurveInterpolation,
}

impl FloatCurve {
    /// Create a linear curve from `(t, value)` pairs.
    pub fn linear(points: &[(f32, f32)]) -> Self {
        Self {
            keys: points
                .iter()
                .map(|&(t, value)| CurveKey { t, value })
                .collect(),
            interpolation: CurveInterpolation::Linear,
        }
    }

    /// Evaluate the curve at normalized time `t` (clamped to `[0.0, 1.0]`).
    pub fn sample(&self, t: f32) -> f32 {
        if self.keys.is_empty() {
            return 1.0;
        }
        let tc = t.clamp(0.0, 1.0);
        if tc <= self.keys[0].t {
            return self.keys[0].value;
        }
        for w in self.keys.windows(2) {
            if tc <= w[1].t {
                if self.interpolation == CurveInterpolation::Step {
                    return if tc < w[1].t { w[0].value } else { w[1].value };
                }
                let span = (w[1].t - w[0].t).max(1.0e-6);
                let mut f = ((tc - w[0].t) / span).clamp(0.0, 1.0);
                if self.interpolation == CurveInterpolation::SmoothStep {
                    f = f * f * (3.0 - 2.0 * f);
                }
                return w[0].value + (w[1].value - w[0].value) * f;
            }
        }
        self.keys.last().map_or(1.0, |k| k.value)
    }

    /// Bake the curve into a GPU-friendly 1D lookup table of `samples` floats.
    pub fn bake_lut(&self, samples: usize) -> Vec<f32> {
        let n = samples.max(2);
        let denom = (n - 1) as f32;
        (0..n).map(|i| self.sample(i as f32 / denom)).collect()
    }
}

/// Single RGBA keyframe on a [`ColorGradient`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ColorKey {
    /// Normalized time in `[0.0, 1.0]`.
    pub t: f32,
    /// Linear HDR RGBA (`rgb >= 0.0`, `a in [0.0, 1.0]`).
    pub rgba: [f32; 4],
}

/// Linear HDR RGBA gradient evaluated over normalized particle age `[0.0, 1.0]`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ColorGradient {
    /// Ordered keyframes (monotonically non-decreasing `t` in `[0.0, 1.0]`).
    pub keys: Vec<ColorKey>,
}

impl ColorGradient {
    /// Create a color gradient from `(t, rgba)` pairs.
    pub fn from_stops(stops: &[(f32, [f32; 4])]) -> Self {
        Self {
            keys: stops
                .iter()
                .map(|&(t, rgba)| ColorKey { t, rgba })
                .collect(),
        }
    }

    /// Sample the gradient at normalized time `t` (clamped to `[0.0, 1.0]`).
    pub fn sample(&self, t: f32) -> [f32; 4] {
        if self.keys.is_empty() {
            return [1.0; 4];
        }
        let tc = t.clamp(0.0, 1.0);
        if tc <= self.keys[0].t {
            return self.keys[0].rgba;
        }
        for w in self.keys.windows(2) {
            if tc <= w[1].t {
                let span = (w[1].t - w[0].t).max(1.0e-6);
                let f = ((tc - w[0].t) / span).clamp(0.0, 1.0);
                return [
                    w[0].rgba[0] + (w[1].rgba[0] - w[0].rgba[0]) * f,
                    w[0].rgba[1] + (w[1].rgba[1] - w[0].rgba[1]) * f,
                    w[0].rgba[2] + (w[1].rgba[2] - w[0].rgba[2]) * f,
                    w[0].rgba[3] + (w[1].rgba[3] - w[0].rgba[3]) * f,
                ];
            }
        }
        self.keys.last().map_or([1.0; 4], |k| k.rgba)
    }

    /// Bake the gradient into a GPU-friendly 1D RGBA LUT of `samples` texels.
    pub fn bake_lut(&self, samples: usize) -> Vec<[f32; 4]> {
        let n = samples.max(2);
        let denom = (n - 1) as f32;
        (0..n).map(|i| self.sample(i as f32 / denom)).collect()
    }
}

/// Compute the deterministic GPU memory footprint estimate in bytes for a [`VfxAsset`].
pub fn estimate_gpu_memory_bytes(asset: &VfxAsset) -> u64 {
    let mut bytes = 0u64;
    for em in &asset.emitters {
        if !em.enabled {
            continue;
        }
        // Core SoA/SSBO particle state + 256B uniform/indirect metadata
        bytes += (em.max_particles as u64) * GPU_PARTICLE_STRIDE_BYTES + 256;
        // Ribbon history buffers (vec4<f32> per segment per particle)
        for rm in &em.stages.render {
            if let RenderModule::Ribbon { max_segments, .. } = rm {
                bytes += (em.max_particles as u64) * (*max_segments as u64) * 16;
            }
        }
        // Baked 64-sample LUTs for update curves/gradients
        for um in &em.stages.update {
            match um {
                UpdateModule::ColorOverLife { .. } => bytes += 64 * 16,
                UpdateModule::SizeOverLife { .. }
                | UpdateModule::AlphaOverLife { .. }
                | UpdateModule::VelocityScaleOverLife { .. }
                | UpdateModule::RotationRateOverLife { .. } => bytes += 64 * 4,
                _ => {}
            }
        }
    }
    bytes
}

/// Count draw calls emitted by enabled render modules in `asset`.
pub fn count_draw_calls(asset: &VfxAsset) -> u32 {
    asset
        .emitters
        .iter()
        .filter(|e| e.enabled)
        .map(|e| {
            e.stages
                .render
                .iter()
                .filter(|r| !matches!(r, RenderModule::PointLight { .. }))
                .count() as u32
        })
        .sum()
}

fn default_true() -> bool {
    true
}

fn default_one() -> u32 {
    1
}

fn default_one_u8() -> u8 {
    1
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_half_f32() -> f32 {
    0.5
}

fn default_max_events() -> u32 {
    64
}
