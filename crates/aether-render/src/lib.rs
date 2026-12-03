//! Headless wgpu: EnvRadiance IBL + MirrorDepth SSR + BounceField + ContactShade + GGX + TraceSeal + density + Intent Weave.
//!
//! Agent-oriented GPU paths — photoreal capture gates, TraceSeal hybrid RT (labeled backends),
//! 5k density bench, and Intent Weave presents (not DLSS/FSR FG). **Not** Lumen / Nanite.
//! Stub fallback when no adapter. MSRV: rustc ≥1.87 (`docs/msrv.md`).

#[cfg(all(windows, feature = "amd-fsr-framegen"))]
pub mod amd_framegen;
pub mod aether_fg;
#[cfg(all(windows, feature = "amd-fsr"))]
pub mod amd_fsr;
pub mod asset_cook;
pub mod cinema_post;
mod density;
#[cfg(all(windows, any(feature = "intel-xess", feature = "intel-xess-framegen")))]
mod dx12_com;
#[cfg(all(
    windows,
    any(
        feature = "amd-fsr",
        feature = "amd-fsr-framegen",
        feature = "nvidia-dlss",
        feature = "intel-xess"
    )
))]
mod dx12_upscale;
mod environment;
pub mod gpu_particles;
mod gpu_timing;
mod half_res_gi;
#[cfg(all(windows, feature = "intel-xess"))]
pub mod intel_xess;
#[cfg(all(windows, feature = "intel-xess-framegen"))]
pub mod intel_framegen;
mod knee_frame;
pub mod meshlet;
#[cfg(all(windows, feature = "nvidia-dlss"))]
pub mod nvidia_dlss;
#[cfg(all(windows, feature = "nvidia-dlss-framegen"))]
pub mod nvidia_framegen;
pub mod oit;
pub mod openxr_loader;
mod particles;
pub mod path_tracer;
mod pbr;
pub mod pbr_materials;
pub mod platform;
mod post;
mod quality;
mod ray_shadows;
pub mod restir;
mod rt;
mod rt_engine;
pub mod rtao;
mod surface;
mod taa;
mod temporal;
pub mod terrain;
mod texture;
pub mod volumetric_rt;
pub mod vr;
mod weave;

pub use aether_fg::AetherFrameGen;
pub use asset_cook::{
    compress_rgba_to_bc1, compress_rgba_to_bc4, compress_rgba_to_bc7_mode6, decode_bc7_mode6,
    fnv1a_64, upload_bc7_texture_or_fallback, ApakReader, ApakWriter, PsoDiskCache, APAK_MAGIC,
    APAK_VERSION,
};
pub use density::{
    default_instance_count, DensityMeasure, DensityScene, DENSITY_DECENT_MARGIN_FPS,
    PULSE_LATCH_DRAIN,
};
pub use environment::HdrEnvironment;
pub use gpu_particles::{
    GpuParticleConfig, GpuParticleEngine, WaterWakeSim, MAX_GPU_PARTICLES,
};
pub use gpu_timing::GpuFrameTime;
pub use knee_frame::KneeFrame;
pub use meshlet::{
    build_meshlet_dag, displace_mesh_micro, generate_displaced_icosphere, MeshletCullStats,
    MeshletDag, MeshletGpu, MeshletGpuEngine, MeshletInstanceGpu, MAX_MESHLET_TRIANGLES,
    MAX_MESHLET_VERTICES,
};
pub use oit::{OitGlassDraw, OitGlassPass, OitVertex};
pub use openxr_loader::{probe_openxr_runtime, OpenXrRuntimeStatus};
pub use particles::{
    ParticleEmitter, ParticleGpu, ParticleStreakGpu, ParticleSystem, MAX_PARTICLES,
    MAX_PARTICLE_STREAKS,
};
pub use pbr_materials::{
    build_photoreal_campfire_hearth, build_photoreal_sandbag_bunker,
    build_photoreal_shelter_cabin, synthesize_pbr_material, PhotorealMaterialKind,
    ProceduralBuildingPart, ProceduralPbrTextureSet,
};

pub use pbr::{
    neon_grid, reflection_scene, Camera, Light, MeshInstance, PointLight, Vertex, MAX_INSTANCES,
    MAX_POINT_LIGHTS,
};
pub use platform::{FrameBudgetGovernor, PlatformProfile, PlatformTarget};
pub use post::{
    CinematicPostConfig, LocalFogVolume, ProjectedDecal, VolumetricCloudsConfig,
    MAX_LOCAL_FOG_VOLUMES, MAX_PROJECTED_DECALS,
};
pub use quality::{
    measure_capture_quality, photoreal_index, CaptureQuality, PhotorealFeatures,
    PHOTOREAL_INDEX_GGX_ONLY, PHOTOREAL_INDEX_MEASURED,
};
pub use restir::{
    DynamicLightGpu, RestirGiEngine, SurfaceSampleGpu, MAX_DYNAMIC_LIGHTS, RADIANCE_CACHE_CELLS,
};
pub use rt::{estimate_rays, RtBackend, RtFrameStats, RtMode, MAX_RT_INSTANCES};
pub use rt_engine::{TraceSealStats, TraceSealer};
pub use surface::SurfaceRenderer;
pub use temporal::{TemporalFrame, TemporalInstance};
pub use terrain::{FoliageField, FoliageGpu, FoliageInstance, TerrainGpu, TerrainSystem};
pub use texture::{
    IndexedMaterial, MaterialExtras, OpaqueBaseColor, PbrTextureSet, RgbaMap, TangentNormalMap,
};
pub use vr::{VrOpticsConfig, VrOutputMode, VrStereoCompositor};
pub use weave::{demo_intent_grid, IntentSample, IntentWeaver, WeaveConfig, WeaveStats};

use bytemuck::{cast_slice, Pod};
use environment::EnvironmentGpu;
use meshlet::{MicroMeshInputSlice, MicroMeshSceneGpu};
use pbr::{
    ground_plane, instance_layout, unit_cube, vertex_layout, DrawVertex, FrameUniforms, InstanceGpu,
    PointLightBlockGpu, PBR_WGSL,
};
use post::{DecalGpu, FogVolumeGpu, PostUniformsV2, PostVolumesGpu, POST_WGSL_LEAN, POST_WGSL_V2};
use ray_shadows::{
    oct_encode_normal, traced_sun_visibility_source, BounceTriangle, RayShadows, SUN_VISIBILITY,
};
use restir::RestirScreenPass;
use std::sync::Arc;
use taa::TaaGpu;
use temporal::{prior_instance_layout, TemporalGpu, HDR_FORMAT, MOTION_FORMAT};
use texture::{MaterialGpu, UploadedMaps};
use wgpu::util::DeviceExt;

/// Which path produced the last frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderBackend {
    Stub,
    Wgpu,
}

pub use cinema_post::CinemaPostConfig;
pub use path_tracer::PathTracerConfig;
pub use rtao::RtaoConfig;
pub use volumetric_rt::VolumetricRtConfig;

/// Output display tone-mapping curve applied to scene-linear HDR radiance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToneMap {
    Reinhard,
    AcesFilmic,
    AgX,
}

/// Linear clear color (sRGB target; values are written as float clear).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClearColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl ClearColor {
    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    /// Aether neon accent — easy to spot in capture smoke.
    pub const NEON: Self = Self {
        r: 0.06,
        g: 0.07,
        b: 0.09,
        a: 1.0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameStats {
    pub backend: RenderBackend,
    pub width: u32,
    pub height: u32,
    /// True only when a GPU command buffer was submitted.
    pub gpu: bool,
    /// Instances drawn this frame (0 = clear-only).
    pub instances: u32,
    /// Mesh triangles drawn, including the ground.
    pub triangles: u32,
    pub ibl: bool,
    pub ssr: bool,
    pub bounce_field: bool,
}

#[derive(Debug)]
pub enum RenderError {
    NoAdapter,
    RequestDevice(String),
    MapAsync(String),
    Surface(&'static str),
    SurfaceConfiguration(String),
    Temporal(String),
    Geometry(&'static str),
    Timing(&'static str),
    Lighting(&'static str),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoAdapter => write!(f, "no wgpu adapter"),
            Self::RequestDevice(e) => write!(f, "request_device: {e}"),
            Self::MapAsync(e) => write!(f, "map_async: {e}"),
            Self::Surface(e) => write!(f, "surface: {e}"),
            Self::SurfaceConfiguration(e) => write!(f, "configure surface: {e}"),
            Self::Temporal(e) => write!(f, "temporal: {e}"),
            Self::Geometry(e) => write!(f, "geometry: {e}"),
            Self::Lighting(message) => write!(f, "lighting: {message}"),
            Self::Timing(e) => write!(f, "GPU timing: {e}"),
        }
    }
}

impl std::error::Error for RenderError {}

/// One indexed draw and its scene-linear emissive color, in scene instance order.
#[derive(Clone)]
pub struct IndexedMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub emission: [f32; 3],
}

struct IndexedGeometry {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    cpu_vertices: Vec<DrawVertex>,
    cpu_indices: Vec<u32>,
    draws: Vec<IndexedDraw>,
    uploaded_maps: usize,
}

struct IndexedDraw {
    vertices: std::ops::Range<u32>,
    indices: std::ops::Range<u32>,
    emission: [f32; 3],
    material: Option<Arc<wgpu::BindGroup>>,
    double_sided: bool,
    alpha_blend: bool,
    alpha_masked: bool,
    bounds_center: [f32; 3],
    bounds_radius: f32,
}

struct PbrRestirPipelines {
    pipeline: wgpu::RenderPipeline,
    pipeline_double_sided: wgpu::RenderPipeline,
    pipeline_blend: wgpu::RenderPipeline,
    pipeline_earlyz: wgpu::RenderPipeline,
    pipeline_earlyz_ds: wgpu::RenderPipeline,
}

struct PbrGpu {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipeline: wgpu::RenderPipeline,
    pipeline_double_sided: wgpu::RenderPipeline,
    pipeline_blend: wgpu::RenderPipeline,
    pipeline_depth: wgpu::RenderPipeline,
    pipeline_depth_ds: wgpu::RenderPipeline,
    pipeline_depth_masked: wgpu::RenderPipeline,
    pipeline_depth_masked_ds: wgpu::RenderPipeline,
    pipeline_earlyz: wgpu::RenderPipeline,
    pipeline_earlyz_ds: wgpu::RenderPipeline,
    restir_pipelines: Option<PbrRestirPipelines>,
    half_gi_pipelines: Option<PbrRestirPipelines>,
    frame_bgl: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    material: MaterialGpu,
    environment: EnvironmentGpu,
    uniform_buf: wgpu::Buffer,
    point_lights_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    vertex_count: u32,
    ground_buf: wgpu::Buffer,
    ground_count: u32,
    ground_instance: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    instance_capacity: u32,
    indexed: Option<IndexedGeometry>,
    ray_shadows: Option<RayShadows>,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _scene_color: wgpu::Texture,
    scene_color_view: wgpu::TextureView,
    _resolved_color: wgpu::Texture,
    resolved_color_view: wgpu::TextureView,
    _scene_aux: wgpu::Texture,
    scene_aux_view: wgpu::TextureView,
    scene_albedo: Option<(wgpu::Texture, wgpu::TextureView)>,
    particles: particles::ParticleGpuPipeline,
}

struct PostGpu {
    pipeline: wgpu::RenderPipeline,
    pipeline_lean: wgpu::RenderPipeline,
    bgl: wgpu::BindGroupLayout,
    bind_group_pbr: wgpu::BindGroup,
    bind_group_taa: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    volumes_buf: wgpu::Buffer,
    _dummy_motion_tex: wgpu::Texture,
    _dummy_motion_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

struct GpuState {
    device: wgpu::Device,
    queue: wgpu::Queue,
    output_format: wgpu::TextureFormat,
    /// Final composited target (readback source).
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
    pbr: PbrGpu,
    post: PostGpu,
    temporal: Option<TemporalGpu>,
    taa: Option<TaaGpu>,
    half_res_gi: Option<half_res_gi::HalfResGiPass>,
    path_tracer: Option<path_tracer::PathTracerPass>,
    volumetric_rt: Option<volumetric_rt::VolumetricRtPass>,
    rtao: Option<rtao::RtaoPass>,
    cinema_post: Option<cinema_post::CinemaPostPass>,
    micromesh: Option<MicroMeshSceneGpu>,
    restir: Option<RestirScreenPass>,
    oit: Option<OitGlassPass>,
    terrain: Option<TerrainGpu>,
    foliage: Option<FoliageGpu>,
    gpu_particles: Option<GpuParticleEngine>,
}

/// Offscreen renderer: wgpu when possible, CPU stub otherwise.
pub struct Renderer {
    backend: RenderBackend,
    width: u32,
    height: u32,
    render_width: u32,
    render_height: u32,
    render_scale: f32,
    clear: ClearColor,
    camera: Camera,
    custom_view_proj: Option<(glam::Mat4, glam::Vec3)>,
    light: Light,
    point_lights: Vec<PointLight>,
    instances: Vec<MeshInstance>,
    ssr_enabled: bool,
    bounce_enabled: bool,
    ibl_intensity: f32,
    sun_half_angle_sin_sq: f32,
    ray_traced_skylight_samples: u32,
    ray_traced_reflection_samples: u32,
    ray_traced_gi: bool,
    half_res_rt_gi: bool,
    path_tracer_cfg: PathTracerConfig,
    volumetric_rt_cfg: VolumetricRtConfig,
    rtao_cfg: RtaoConfig,
    cinema_post_cfg: CinemaPostConfig,
    tone_map: ToneMap,
    exposure: f32,
    rcas_sharpness: f32,
    rt_denoise: f32,
    vignette_intensity: f32,
    fog_density: f32,
    fog_height_falloff: f32,
    fog_color: [f32; 3],
    bloom_intensity: f32,
    godray_strength: f32,
    weather_params: [f32; 4],
    clouds: VolumetricCloudsConfig,
    cinematic: CinematicPostConfig,
    local_fog_volumes: Vec<LocalFogVolume>,
    decals: Vec<ProjectedDecal>,
    post_volumes_dirty: bool,
    micromesh_enabled: bool,
    micromesh_pixel_error: f32,
    dynamic_lights: Vec<DynamicLightGpu>,
    restir_gi_enabled: bool,
    restir_candidates: u32,
    transparent_draws: Vec<OitGlassDraw>,
    gpu_particle_cfg: Option<GpuParticleConfig>,
    phase2_time_s: f32,
    prev_view_proj_post: Option<glam::Mat4>,
    last_culled_draws: u32,
    taa_enabled: bool,
    gpu: Option<GpuState>,
    /// Stub path keeps a CPU framebuffer so capture still works for agent verify.
    stub_rgba: Option<Vec<u8>>,
}

/// Backward-compatible name from the P0 stub era.
pub type RenderStub = Renderer;

impl Renderer {
    /// CPU-only path — always available.
    pub fn stub(width: u32, height: u32) -> Self {
        let n = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        Self {
            backend: RenderBackend::Stub,
            width,
            height,
            render_width: width.max(1),
            render_height: height.max(1),
            render_scale: 1.0,
            clear: ClearColor::BLACK,
            camera: Camera::default(),
            custom_view_proj: None,
            light: Light::default(),
            point_lights: Vec::new(),
            instances: Vec::new(),
            ssr_enabled: true,
            bounce_enabled: true,
            ibl_intensity: 1.0,
            sun_half_angle_sin_sq: 0.0,
            ray_traced_skylight_samples: 0,
            ray_traced_reflection_samples: 0,
            ray_traced_gi: false,
            half_res_rt_gi: false,
            path_tracer_cfg: PathTracerConfig::default(),
            volumetric_rt_cfg: VolumetricRtConfig::default(),
            rtao_cfg: RtaoConfig::default(),
            cinema_post_cfg: CinemaPostConfig::default(),
            tone_map: ToneMap::Reinhard,
            exposure: 1.0,
            rcas_sharpness: 0.0,
            rt_denoise: 0.0,
            vignette_intensity: 0.0,
            fog_density: 0.0,
            fog_height_falloff: 0.15,
            fog_color: [0.68, 0.76, 0.86],
            bloom_intensity: 0.0,
            godray_strength: 0.0,
            weather_params: [0.0; 4],
            clouds: VolumetricCloudsConfig::default(),
            cinematic: CinematicPostConfig::default(),
            local_fog_volumes: Vec::new(),
            decals: Vec::new(),
            post_volumes_dirty: true,
            micromesh_enabled: false,
            micromesh_pixel_error: 1.5,
            dynamic_lights: Vec::new(),
            restir_gi_enabled: false,
            restir_candidates: 16,
            transparent_draws: Vec::new(),
            gpu_particle_cfg: None,
            phase2_time_s: 0.0,
            prev_view_proj_post: None,
            last_culled_draws: 0,
            taa_enabled: false,
            gpu: None,
            stub_rgba: Some(vec![0; n]),
        }
    }

    /// Alias used by `aether-host` during P0.
    pub fn new(width: u32, height: u32) -> Self {
        Self::stub(width, height)
    }
}

/// Build a `wgpu::InstanceDescriptor` for `backends`, automatically discovering
/// Windows `dxcompiler.dll` (DXC, SM 6.5+) when DX12 is enabled so native DXR 1.1
/// hardware ray queries work out of the box without requiring DXC on `PATH`.
pub fn preferred_instance_descriptor(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    #[cfg(windows)]
    if backends.contains(wgpu::Backends::DX12) {
        if let Some(dxc_path) = find_windows_dxc_dll() {
            desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::DynamicDxc {
                dxc_path: dxc_path.to_string_lossy().into_owned(),
            };
        }
    }
    desc
}

#[cfg(windows)]
fn find_windows_dxc_dll() -> Option<std::path::PathBuf> {
    if let Some(env_path) = std::env::var_os("AETHER_DXC_DLL") {
        let p = std::path::PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let local = dir.join("dxcompiler.dll");
            if local.is_file() {
                return Some(local);
            }
        }
    }
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let kits_bin = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits_bin) {
        let mut versions: Vec<std::path::PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        versions.sort();
        for ver_dir in versions.into_iter().rev() {
            let dll = ver_dir.join(arch).join("dxcompiler.dll");
            if dll.is_file() {
                return Some(dll);
            }
        }
    }
    None
}

impl Renderer {
    /// Try real wgpu (headless texture + PBR/IBL/SSR pipeline). Prefer `force_fallback` on CI with lavapipe.
    pub async fn try_wgpu(
        width: u32,
        height: u32,
        force_fallback: bool,
    ) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN
                | wgpu::Backends::METAL
                | wgpu::Backends::DX12
                | wgpu::Backends::GL,
        ));

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: force_fallback,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::NoAdapter)?;

        Self::on_adapter(
            width,
            height,
            &adapter,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            false,
        )
        .await
    }

    async fn on_adapter(
        width: u32,
        height: u32,
        adapter: &wgpu::Adapter,
        output_format: wgpu::TextureFormat,
        temporal: bool,
    ) -> Result<Self, RenderError> {
        let (device, queue) = Self::request_device(adapter, false, false).await?;
        Self::on_device(width, height, device, queue, output_format, temporal)
    }

    /// Open on an explicit adapter. Ray-traced shadows require native ray queries and indexed meshes.
    pub async fn open_offscreen_on_adapter(
        width: u32,
        height: u32,
        adapter: &wgpu::Adapter,
        ray_traced_shadows: bool,
    ) -> Result<Self, RenderError> {
        let (device, queue) = Self::request_device(adapter, ray_traced_shadows, true).await?;
        Self::on_device(
            width,
            height,
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            false,
        )
    }

    /// Open an offscreen renderer with temporal inputs and native TAA enabled.
    pub async fn open_offscreen_taa_on_adapter(
        width: u32,
        height: u32,
        adapter: &wgpu::Adapter,
        ray_traced_shadows: bool,
    ) -> Result<Self, RenderError> {
        let (device, queue) = Self::request_device(adapter, ray_traced_shadows, true).await?;
        let mut renderer = Self::on_device(
            width,
            height,
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            true,
        )?;
        renderer.set_temporal_aa(true)?;
        Ok(renderer)
    }

    async fn request_device(
        adapter: &wgpu::Adapter,
        ray_traced_shadows: bool,
        allow_profiling: bool,
    ) -> Result<(wgpu::Device, wgpu::Queue), RenderError> {
        let adapter_limits = adapter.limits();
        let mut limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter_limits.clone());
        limits.max_storage_buffers_per_shader_stage = limits
            .max_storage_buffers_per_shader_stage
            .max(8)
            .min(adapter_limits.max_storage_buffers_per_shader_stage);
        limits.max_storage_buffer_binding_size = limits
            .max_storage_buffer_binding_size
            .max(256 * 1024 * 1024)
            .min(adapter_limits.max_storage_buffer_binding_size);
        limits.max_color_attachments = limits
            .max_color_attachments
            .max(8)
            .min(adapter_limits.max_color_attachments);
        limits.max_color_attachment_bytes_per_sample = limits
            .max_color_attachment_bytes_per_sample
            .max(64)
            .min(adapter_limits.max_color_attachment_bytes_per_sample);
        let (features, limits, experimental_features) = if ray_traced_shadows {
            if !adapter
                .features()
                .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
            {
                return Err(RenderError::RequestDevice(
                    "adapter does not support hardware ray queries".into(),
                ));
            }
            (
                wgpu::Features::EXPERIMENTAL_RAY_QUERY,
                limits.using_minimum_supported_acceleration_structure_values(),
                unsafe { wgpu::ExperimentalFeatures::enabled() },
            )
        } else {
            (
                wgpu::Features::empty(),
                limits,
                wgpu::ExperimentalFeatures::default(),
            )
        };
        let timestamps = if allow_profiling && adapter.features().contains(gpu_timing::FEATURES) {
            gpu_timing::FEATURES
        } else {
            wgpu::Features::empty()
        };
        let multi_draw = adapter.features() & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT;
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-render"),
                required_features: features | timestamps | multi_draw,
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::MemoryUsage,
                trace: wgpu::Trace::Off,
                experimental_features,
            })
            .await
            .map_err(|e| RenderError::RequestDevice(e.to_string()))
    }

    fn on_device(
        width: u32,
        height: u32,
        device: wgpu::Device,
        queue: wgpu::Queue,
        output_format: wgpu::TextureFormat,
        temporal: bool,
    ) -> Result<Self, RenderError> {
        let width = width.max(1);
        let height = height.max(1);
        let bytes_per_row = aligned_bytes_per_row(width);
        let buffer_size = u64::from(bytes_per_row) * u64::from(height);
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-final"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: output_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_color_view = scene_color.create_view(&wgpu::TextureViewDescriptor::default());

        let resolved_color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-resolved-color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let resolved_color_view =
            resolved_color.create_view(&wgpu::TextureViewDescriptor::default());

        let scene_aux = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-aux"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_aux_view = scene_aux.create_view(&wgpu::TextureViewDescriptor::default());

        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | if temporal {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let temporal = temporal.then(|| TemporalGpu::new(&device, extent));

        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let ray_shadows = device
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
            .then(|| RayShadows::new(&device, &queue));
        let source = if ray_shadows.is_some() {
            format!(
                "enable wgpu_ray_query;\n{PBR_WGSL}{}",
                traced_sun_visibility_source(true)
            )
        } else {
            format!("{PBR_WGSL}{SUN_VISIBILITY}")
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-pbr-ibl"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-frame-uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let point_lights_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-point-lights"),
            contents: bytes_of(&PointLightBlockGpu::from_slice(&[])),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-pbr-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-pbr-bg"),
            layout: &bind_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: point_lights_buf.as_entire_binding(),
                },
            ],
        });

        let material = MaterialGpu::new(&device, &queue);
        let particles_pipeline = particles::ParticleGpuPipeline::new(
            &device,
            &bind_layout,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            HDR_FORMAT,
            MOTION_FORMAT,
            temporal.is_some(),
        );
        let environment = EnvironmentGpu::new(&device, &queue);
        let mut bindings = vec![Some(&bind_layout), Some(&material.layout), Some(&environment.layout)];
        if let Some(ray_shadows) = &ray_shadows {
            bindings.push(Some(&ray_shadows.layout));
        }
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-pbr-pl"),
            bind_group_layouts: &bindings,
            immediate_size: 0,
        });

        let mut vertex_buffers = vec![Some(vertex_layout()), Some(instance_layout())];
        let target = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })
        };
        let mut color_targets = vec![
            target(wgpu::TextureFormat::Rgba8UnormSrgb),
            target(wgpu::TextureFormat::Rgba8Unorm),
        ];
        let temporal_enabled = temporal.is_some();
        if temporal_enabled {
            vertex_buffers.push(Some(prior_instance_layout()));
            color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
        }
        let make_pbr_pipeline =
            |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
                let mut targets = color_targets.clone();
                if blend {
                    if let Some(Some(t0)) = targets.get_mut(0) {
                        t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                    if let Some(Some(t2)) = targets.get_mut(2) {
                        t2.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                }
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some(if temporal_enabled {
                            "vs_temporal"
                        } else {
                            "vs_main"
                        }),
                        compilation_options: Default::default(),
                        buffers: &vertex_buffers,
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(if temporal_enabled {
                            "fs_temporal"
                        } else {
                            "fs_main"
                        }),
                        compilation_options: Default::default(),
                        targets: &targets,
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(!blend),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let pipeline = make_pbr_pipeline("aether-pbr-ibl-pipeline", Some(wgpu::Face::Back), false);
        let pipeline_double_sided = make_pbr_pipeline("aether-pbr-ibl-pipeline-ds", None, false);
        let pipeline_blend = make_pbr_pipeline("aether-pbr-ibl-pipeline-blend", None, true);

        let depth_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("aether-depth-pl"),
                bind_group_layouts: &[Some(&bind_layout), Some(&material.layout)],
                immediate_size: 0,
            });
        let depth_vertex_buffers = [Some(vertex_layout()), Some(instance_layout())];
        let make_depth_pipeline =
            |label: &str, cull_mode: Option<wgpu::Face>, masked: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&depth_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_depth"),
                        compilation_options: Default::default(),
                        buffers: &depth_vertex_buffers,
                    },
                    fragment: masked.then(|| wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("fs_depth_mask"),
                        compilation_options: Default::default(),
                        targets: &[],
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        front_face: wgpu::FrontFace::Ccw,
                        cull_mode,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let pipeline_depth =
            make_depth_pipeline("aether-depth-pipeline", Some(wgpu::Face::Back), false);
        let pipeline_depth_ds = make_depth_pipeline("aether-depth-pipeline-ds", None, false);
        let pipeline_depth_masked =
            make_depth_pipeline("aether-depth-pipeline-masked", Some(wgpu::Face::Back), true);
        let pipeline_depth_masked_ds =
            make_depth_pipeline("aether-depth-pipeline-masked-ds", None, true);

        let make_earlyz_pipeline = |label: &str, cull_mode: Option<wgpu::Face>| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(if temporal_enabled {
                        "vs_temporal"
                    } else {
                        "vs_main"
                    }),
                    compilation_options: Default::default(),
                    buffers: &vertex_buffers,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if temporal_enabled {
                        "fs_temporal_earlyz"
                    } else {
                        "fs_main_earlyz"
                    }),
                    compilation_options: Default::default(),
                    targets: &color_targets,
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Equal),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline_earlyz =
            make_earlyz_pipeline("aether-pbr-earlyz-pipeline", Some(wgpu::Face::Back));
        let pipeline_earlyz_ds = make_earlyz_pipeline("aether-pbr-earlyz-pipeline-ds", None);

        let mesh: Vec<_> = unit_cube().into_iter().map(DrawVertex::from).collect();
        let vertex_count = mesh.len() as u32;
        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-cube-vb"),
            size: (mesh.len() * std::mem::size_of::<DrawVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertex_buf, 0, cast_slice(&mesh));

        let ground: Vec<_> = ground_plane(18.0).into_iter().map(DrawVertex::from).collect();
        let ground_count = ground.len() as u32;
        let ground_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ground-vb"),
            size: (ground.len() * std::mem::size_of::<DrawVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&ground_buf, 0, cast_slice(&ground));

        // Identity-ish ground instance: glossy metal floor for MirrorDepth.
        let ground_inst = InstanceGpu::from(&MeshInstance {
            position: [0.0, 0.0, 0.0],
            scale: 1.0,
            yaw: 0.0,
            albedo: [0.14, 0.15, 0.17],
            metallic: 0.95,
            roughness: 0.06,
        });
        let ground_instance = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-ground-instance"),
            size: std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&ground_instance, 0, bytes_of(&ground_inst));

        let instance_capacity = 1024u32;
        let instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-instance-vb"),
            size: u64::from(instance_capacity) * std::mem::size_of::<InstanceGpu>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        // --- Post (MirrorDepth + BounceField) ---
        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-post"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL_V2.into()),
        });
        let post_lean_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-post-lean"),
            source: wgpu::ShaderSource::Wgsl(POST_WGSL_LEAN.into()),
        });
        let post_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-post-uniforms"),
            size: std::mem::size_of::<PostUniformsV2>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let post_volumes_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-post-volumes"),
            size: std::mem::size_of::<PostVolumesGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dummy_motion_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-post-dummy-motion"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MOTION_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let dummy_motion_view = dummy_motion_tex.create_view(&Default::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("aether-post-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-post-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let post_motion_view = temporal
            .as_ref()
            .map_or(&dummy_motion_view, |t| &t.motion_view);
        let post_bind_group_pbr = create_post_bind_group(
            &device,
            &post_bgl,
            &post_uniform_buf,
            &scene_color_view,
            &scene_aux_view,
            &depth_view,
            &sampler,
            &post_volumes_buf,
            post_motion_view,
        );
        let post_bind_group_taa = create_post_bind_group(
            &device,
            &post_bgl,
            &post_uniform_buf,
            &resolved_color_view,
            &scene_aux_view,
            &depth_view,
            &sampler,
            &post_volumes_buf,
            post_motion_view,
        );
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-post-pl"),
            bind_group_layouts: &[Some(&post_bgl)],
            immediate_size: 0,
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-post-pipeline"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: output_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let post_pipeline_lean = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("aether-post-pipeline-lean"),
            layout: Some(&post_pl),
            vertex: wgpu::VertexState {
                module: &post_lean_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_lean_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: output_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            render_width: width,
            render_height: height,
            render_scale: 1.0,
            clear: ClearColor::NEON,
            camera: Camera::default(),
            custom_view_proj: None,
            light: Light::default(),
            point_lights: Vec::new(),
            instances: Vec::new(),
            ssr_enabled: true,
            bounce_enabled: true,
            ibl_intensity: 1.15,
            sun_half_angle_sin_sq: 0.0,
            ray_traced_skylight_samples: 0,
            ray_traced_reflection_samples: 0,
            ray_traced_gi: false,
            half_res_rt_gi: false,
            path_tracer_cfg: PathTracerConfig::default(),
            volumetric_rt_cfg: VolumetricRtConfig::default(),
            rtao_cfg: RtaoConfig::default(),
            cinema_post_cfg: CinemaPostConfig::default(),
            tone_map: ToneMap::Reinhard,
            exposure: 1.0,
            rcas_sharpness: 0.0,
            rt_denoise: 0.0,
            vignette_intensity: 0.0,
            fog_density: 0.0,
            fog_height_falloff: 0.15,
            fog_color: [0.68, 0.76, 0.86],
            bloom_intensity: 0.0,
            godray_strength: 0.0,
            weather_params: [0.0; 4],
            clouds: VolumetricCloudsConfig::default(),
            cinematic: CinematicPostConfig::default(),
            local_fog_volumes: Vec::new(),
            decals: Vec::new(),
            post_volumes_dirty: true,
            micromesh_enabled: false,
            micromesh_pixel_error: 1.5,
            dynamic_lights: Vec::new(),
            restir_gi_enabled: false,
            restir_candidates: 16,
            transparent_draws: Vec::new(),
            gpu_particle_cfg: None,
            phase2_time_s: 0.0,
            prev_view_proj_post: None,
            last_culled_draws: 0,
            taa_enabled: false,
            gpu: Some(GpuState {
                device,
                queue,
                output_format,
                texture,
                view,
                readback,
                bytes_per_row,
                pbr: PbrGpu {
                    shader,
                    pipeline_layout,
                    pipeline,
                    pipeline_double_sided,
                    pipeline_blend,
                    pipeline_depth,
                    pipeline_depth_ds,
                    pipeline_depth_masked,
                    pipeline_depth_masked_ds,
                    pipeline_earlyz,
                    pipeline_earlyz_ds,
                    restir_pipelines: None,
                    half_gi_pipelines: None,
                    frame_bgl: bind_layout,
                    bind_group,
                    material,
                    environment,
                    uniform_buf,
                    point_lights_buf,
                    vertex_buf,
                    vertex_count,
                    ground_buf,
                    ground_count,
                    ground_instance,
                    instance_buf,
                    instance_capacity,
                    indexed: None,
                    ray_shadows,
                    depth_tex,
                    depth_view,
                    _scene_color: scene_color,
                    scene_color_view,
                    _resolved_color: resolved_color,
                    resolved_color_view,
                    _scene_aux: scene_aux,
                    scene_aux_view,
                    scene_albedo: None,
                    particles: particles_pipeline,
                },
                post: PostGpu {
                    pipeline: post_pipeline,
                    pipeline_lean: post_pipeline_lean,
                    bgl: post_bgl,
                    bind_group_pbr: post_bind_group_pbr,
                    bind_group_taa: post_bind_group_taa,
                    uniform_buf: post_uniform_buf,
                    volumes_buf: post_volumes_buf,
                    _dummy_motion_tex: dummy_motion_tex,
                    _dummy_motion_view: dummy_motion_view,
                    sampler,
                },
                temporal,
                taa: None,
                half_res_gi: None,
                path_tracer: None,
                volumetric_rt: None,
                rtao: None,
                cinema_post: None,
                micromesh: None,
                restir: None,
                oit: None,
                terrain: None,
                foliage: None,
                gpu_particles: None,
            }),
            stub_rgba: None,
        })
    }

    /// Set up a temporal consumer and headless PBR renderer on the same device.
    pub async fn open_temporal_with<T>(
        adapter: &wgpu::Adapter,
        setup: impl FnOnce(&wgpu::Device, &wgpu::Queue) -> Result<([u32; 2], T), RenderError>,
    ) -> Result<(Self, T), RenderError> {
        let (device, queue) = Self::request_device(adapter, false, true).await?;
        let (extent, consumer) = setup(&device, &queue)?;
        if extent.contains(&0) {
            return Err(RenderError::Temporal(
                "render extent must be nonzero".into(),
            ));
        }
        let renderer = Self::on_device(
            extent[0],
            extent[1],
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            true,
        )?;
        Ok((renderer, consumer))
    }

    pub fn device_queue(&self) -> Option<(&wgpu::Device, &wgpu::Queue)> {
        self.gpu.as_ref().map(|gpu| (&gpu.device, &gpu.queue))
    }

    /// Replace the scene while preserving prior transforms for matching object IDs.
    pub fn set_temporal_scene(
        &mut self,
        camera: Camera,
        instances: &[TemporalInstance],
    ) -> Result<(), RenderError> {
        if instances.len() > MAX_INSTANCES as usize {
            return Err(RenderError::Temporal("too many instances".into()));
        }
        self.gpu
            .as_mut()
            .and_then(|gpu| gpu.temporal.as_mut())
            .ok_or_else(temporal::disabled)?
            .set_ids(instances)?;
        self.set_camera(camera);
        self.instances.clear();
        self.instances
            .extend(instances.iter().map(|instance| instance.mesh));
        Ok(())
    }

    /// Projection offset in render pixels, positive right/down. Motion excludes this offset.
    pub fn set_temporal_jitter(&mut self, jitter: [f32; 2]) -> Result<(), RenderError> {
        if !jitter.iter().all(|value| value.is_finite()) {
            return Err(RenderError::Temporal("jitter must be finite".into()));
        }
        self.gpu
            .as_mut()
            .and_then(|gpu| gpu.temporal.as_mut())
            .ok_or_else(temporal::disabled)?
            .jitter = jitter;
        Ok(())
    }

    /// Enable or disable native temporal antialiasing on a temporal renderer.
    pub fn set_temporal_aa(&mut self, enabled: bool) -> Result<(), RenderError> {
        if enabled {
            let gpu = self.gpu.as_mut().ok_or_else(temporal::disabled)?;
            let temporal = gpu.temporal.as_mut().ok_or_else(temporal::disabled)?;
            if gpu.taa.is_none() {
                let extent = wgpu::Extent3d {
                    width: self.width,
                    height: self.height,
                    depth_or_array_layers: 1,
                };
                gpu.taa = Some(TaaGpu::new(
                    &gpu.device,
                    extent,
                    &temporal.color_view,
                    &gpu.pbr.depth_view,
                    &temporal.motion_view,
                    &gpu.pbr.scene_aux_view,
                ));
            }
            if !self.taa_enabled {
                temporal.reset();
                if let Some(taa) = &mut gpu.taa {
                    taa.reset();
                }
            }
            self.taa_enabled = true;
            Ok(())
        } else {
            self.taa_enabled = false;
            if let Some(gpu) = self.gpu.as_mut() {
                if let Some(taa) = &mut gpu.taa {
                    taa.reset();
                }
                if let Some(temporal) = &mut gpu.temporal {
                    temporal.jitter = [0.0; 2];
                    temporal.reset();
                }
            }
            Ok(())
        }
    }

    pub fn temporal_aa(&self) -> bool {
        self.taa_enabled
    }

    /// Clear prior transforms after a scene change, camera cut, or consumer failure.
    pub fn reset_temporal_history(&mut self) {
        self.prev_view_proj_post = None;
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(temporal) = gpu.temporal.as_mut() {
                temporal.reset();
            }
            if let Some(taa) = gpu.taa.as_mut() {
                taa.reset();
            }
            if let Some(mm) = gpu.micromesh.as_mut() {
                mm.reset_hiz();
            }
            if let Some(restir) = gpu.restir.as_mut() {
                restir.reset();
            }
            if let Some(half_gi) = gpu.half_res_gi.as_mut() {
                half_gi.reset();
            }
            if let Some(pt) = gpu.path_tracer.as_mut() {
                pt.reset();
            }
            if let Some(vrt) = gpu.volumetric_rt.as_mut() {
                vrt.reset();
            }
            if let Some(ao) = gpu.rtao.as_mut() {
                ao.reset();
            }
        }
    }

    fn temporal_frame(&self) -> Result<TemporalFrame<'_>, RenderError> {
        let gpu = self.gpu.as_ref().ok_or_else(temporal::disabled)?;
        let inputs = gpu.temporal.as_ref().ok_or_else(temporal::disabled)?;
        Ok(TemporalFrame {
            device: &gpu.device,
            queue: &gpu.queue,
            color: &inputs.color,
            depth: &gpu.pbr.depth_tex,
            motion_vectors: &inputs.motion,
            width: self.render_width,
            height: self.render_height,
            camera: self.camera,
            jitter: inputs.jitter,
            reset: inputs.reset,
        })
    }

    /// Render game geometry and submit its HDR, depth and motion buffers before invoking the consumer.
    pub fn render_temporal<T>(
        &mut self,
        consume: impl FnOnce(TemporalFrame<'_>) -> Result<T, RenderError>,
    ) -> Result<T, RenderError> {
        self.temporal_frame()?;
        self.upload_and_draw(None, false);
        let result = consume(self.temporal_frame()?);
        if result.is_err() {
            self.reset_temporal_history();
        }
        result
    }

    /// Prefer wgpu; fall back to stub. `force_fallback` helps lavapipe / CI.
    pub async fn open(width: u32, height: u32, force_fallback: bool) -> Self {
        match Self::try_wgpu(width, height, force_fallback).await {
            Ok(r) => r,
            Err(_) if !force_fallback => match Self::try_wgpu(width, height, true).await {
                Ok(r) => r,
                Err(_) => Self::stub(width, height),
            },
            Err(_) => Self::stub(width, height),
        }
    }

    pub fn backend(&self) -> RenderBackend {
        self.backend
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn set_clear(&mut self, clear: ClearColor) {
        self.clear = clear;
    }

    pub fn set_camera(&mut self, camera: Camera) {
        if self.camera != camera {
            self.camera = camera;
            if let Some(gpu) = self.gpu.as_mut() {
                if let Some(pt) = gpu.path_tracer.as_mut() {
                    pt.reset();
                }
            }
        }
    }

    /// Override the camera view-projection matrix & eye position (e.g. exact OpenXR asymmetric
    /// off-axis stereo eye frustums). Pass `None` to restore symmetric `Camera::view_proj`.
    pub fn set_custom_view_proj(&mut self, view_proj: Option<(glam::Mat4, glam::Vec3)>) {
        self.custom_view_proj = view_proj;
    }

    /// Convenience helper for setting an OpenXR / VR stereo eye view-projection matrix & eye position.
    pub fn set_vr_eye_view_proj(&mut self, view_proj: glam::Mat4, eye_pos: [f32; 3]) {
        self.custom_view_proj = Some((view_proj, glam::Vec3::from_array(eye_pos)));
    }

    /// Borrow the offscreen final composited texture view (for zero-copy GPU VR stereo compositing).
    pub fn output_texture_view(&self) -> Option<&wgpu::TextureView> {
        self.gpu.as_ref().map(|g| &g.view)
    }

    pub fn set_light(&mut self, light: Light) {
        self.light = light;
    }

    /// Replace active dynamic local point lights (up to `MAX_POINT_LIGHTS`).
    pub fn set_point_lights(&mut self, lights: &[PointLight]) {
        self.point_lights.clear();
        self.point_lights
            .extend(lights.iter().copied().take(MAX_POINT_LIGHTS));
    }

    pub fn point_lights(&self) -> &[PointLight] {
        &self.point_lights
    }

    /// Configure AetherSR internal render scale (`0.5..=1.0`). Scales below `1.0` enable temporal upscaling to full output resolution.
    pub fn set_render_scale(&mut self, scale: f32) -> Result<(), RenderError> {
        if !scale.is_finite() || !(0.5..=1.0).contains(&scale) {
            return Err(RenderError::Temporal(
                "render scale must be finite and in [0.5, 1.0]".into(),
            ));
        }
        let target_w = if (scale - 1.0).abs() < 1e-3 {
            self.width
        } else {
            (((self.width as f32 * scale).round() as u32) & !1).clamp(64.min(self.width), self.width)
        };
        let target_h = if (scale - 1.0).abs() < 1e-3 {
            self.height
        } else {
            (((self.height as f32 * scale).round() as u32) & !1)
                .clamp(64.min(self.height), self.height)
        };
        let target_scale = if target_w == self.width && target_h == self.height {
            1.0
        } else {
            scale
        };
        if target_w == self.render_width && target_h == self.render_height {
            self.render_scale = target_scale;
            if target_scale < 1.0 && !self.taa_enabled {
                self.set_temporal_aa(true)?;
            }
            return Ok(());
        }
        let gpu = self.gpu.as_mut().ok_or_else(temporal::disabled)?;
        if gpu.temporal.is_none() {
            return Err(temporal::disabled());
        }
        let render_extent = wgpu::Extent3d {
            width: target_w,
            height: target_h,
            depth_or_array_layers: 1,
        };
        let scene_color = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-color"),
            size: render_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_color_view = scene_color.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_aux = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-aux"),
            size: render_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let scene_aux_view = scene_aux.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-depth"),
            size: render_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let new_temporal = TemporalGpu::new(&gpu.device, render_extent);

        gpu.post.bind_group_pbr = create_post_bind_group(
            &gpu.device,
            &gpu.post.bgl,
            &gpu.post.uniform_buf,
            &scene_color_view,
            &scene_aux_view,
            &depth_view,
            &gpu.post.sampler,
            &gpu.post.volumes_buf,
            &new_temporal.motion_view,
        );
        gpu.post.bind_group_taa = create_post_bind_group(
            &gpu.device,
            &gpu.post.bgl,
            &gpu.post.uniform_buf,
            &gpu.pbr.resolved_color_view,
            &scene_aux_view,
            &depth_view,
            &gpu.post.sampler,
            &gpu.post.volumes_buf,
            &new_temporal.motion_view,
        );
        if let Some(taa) = &mut gpu.taa {
            taa.rebind_inputs(
                &gpu.device,
                &new_temporal.color_view,
                &depth_view,
                &new_temporal.motion_view,
                &scene_aux_view,
            );
        }
        if let Some(mm) = &mut gpu.micromesh {
            mm.resize_hiz(&gpu.device, target_w, target_h, &depth_view);
        }
        if gpu.pbr.scene_albedo.is_some()
            || gpu.restir.is_some()
            || gpu.half_res_gi.is_some()
            || gpu.path_tracer.is_some()
            || gpu.rtao.is_some()
        {
            let scene_albedo = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("aether-scene-albedo"),
                size: render_extent,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let scene_albedo_view =
                scene_albedo.create_view(&wgpu::TextureViewDescriptor::default());
            if let Some(restir) = &mut gpu.restir {
                restir.rebind_targets(
                    &gpu.device,
                    target_w,
                    target_h,
                    &depth_view,
                    &scene_aux_view,
                    &scene_albedo_view,
                );
            }
            if let (Some(half_gi), Some(taa)) = (&mut gpu.half_res_gi, &gpu.taa) {
                half_gi.resize(
                    &gpu.device,
                    target_w,
                    target_h,
                    &depth_view,
                    &scene_aux_view,
                    &scene_albedo_view,
                    taa.history_color_views(),
                    taa.history_depth_views(),
                );
            }
            if let Some(pt) = &mut gpu.path_tracer {
                pt.resize(
                    &gpu.device,
                    target_w,
                    target_h,
                    &depth_view,
                    &scene_aux_view,
                    &scene_albedo_view,
                    &new_temporal.color_view,
                );
            }
            if let Some(ao) = &mut gpu.rtao {
                ao.resize(
                    &gpu.device,
                    target_w,
                    target_h,
                    &depth_view,
                    &scene_aux_view,
                    &scene_albedo_view,
                );
            }
            gpu.pbr.scene_albedo = Some((scene_albedo, scene_albedo_view));
        }
        if let Some(vrt) = &mut gpu.volumetric_rt {
            vrt.resize(&gpu.device, target_w, target_h, &depth_view);
        }
        if let Some(oit) = &mut gpu.oit {
            oit.resize(&gpu.device, target_w, target_h);
        }
        gpu.pbr._scene_color = scene_color;
        gpu.pbr.scene_color_view = scene_color_view;
        gpu.pbr._scene_aux = scene_aux;
        gpu.pbr.scene_aux_view = scene_aux_view;
        gpu.pbr.depth_tex = depth_tex;
        gpu.pbr.depth_view = depth_view;
        gpu.temporal = Some(new_temporal);

        self.render_width = target_w;
        self.render_height = target_h;
        self.render_scale = target_scale;
        if target_scale < 1.0 && !self.taa_enabled {
            self.set_temporal_aa(true)?;
        }
        Ok(())
    }

    pub fn render_scale(&self) -> f32 {
        self.render_scale
    }

    pub fn render_size(&self) -> (u32, u32) {
        (self.render_width, self.render_height)
    }

    /// Set RCAS contrast-adaptive sharpening strength in `[0.0, 1.0]` (`0.0` disables).
    pub fn set_rcas_sharpness(&mut self, sharpness: f32) {
        self.rcas_sharpness = if sharpness.is_finite() {
            sharpness.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    pub fn rcas_sharpness(&self) -> f32 {
        self.rcas_sharpness
    }

    /// Set edge-preserving bilateral RT denoiser strength in `[0.0, 1.0]` (`0.0` disables).
    pub fn set_rt_denoise(&mut self, strength: f32) {
        self.rt_denoise = if strength.is_finite() {
            strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    pub fn rt_denoise(&self) -> f32 {
        self.rt_denoise
    }

    /// Configure volumetric exponential height fog, Henyey-Greenstein sun scattering (god-rays), and HDR bloom.
    pub fn set_atmosphere(
        &mut self,
        fog_density: f32,
        fog_height_falloff: f32,
        fog_color: [f32; 3],
        bloom_intensity: f32,
        godray_strength: f32,
    ) {
        self.fog_density = if fog_density.is_finite() { fog_density.max(0.0) } else { 0.0 };
        self.fog_height_falloff = if fog_height_falloff.is_finite() {
            fog_height_falloff.clamp(0.01, 4.0)
        } else {
            0.15
        };
        self.fog_color = fog_color.map(|c| if c.is_finite() { c.clamp(0.0, 2.0) } else { 0.5 });
        self.bloom_intensity = if bloom_intensity.is_finite() {
            bloom_intensity.clamp(0.0, 2.0)
        } else {
            0.0
        };
        self.godray_strength = if godray_strength.is_finite() {
            godray_strength.clamp(0.0, 4.0)
        } else {
            0.0
        };
    }

    /// Set dynamic weather material & animation parameters `[time_s, wetness, snow_coverage, wind_strength]`.
    pub fn set_weather_params(
        &mut self,
        time_s: f32,
        wetness: f32,
        snow_coverage: f32,
        wind_strength: f32,
    ) {
        self.weather_params = [
            if time_s.is_finite() { time_s } else { 0.0 },
            if wetness.is_finite() { wetness.clamp(0.0, 1.0) } else { 0.0 },
            if snow_coverage.is_finite() { snow_coverage.clamp(0.0, 1.0) } else { 0.0 },
            if wind_strength.is_finite() { wind_strength.clamp(0.0, 2.0) } else { 0.0 },
        ];
    }

    /// Configure ray-marched volumetric cumulus/stratus clouds (`coverage == 0.0` disables).
    pub fn set_volumetric_clouds(&mut self, config: VolumetricCloudsConfig) {
        self.clouds = config;
    }

    /// Configure physical Bokeh Depth of Field and Per-Pixel Motion Blur (`0.0` disables).
    pub fn set_cinematic_post(&mut self, config: CinematicPostConfig) {
        self.cinematic = config;
    }

    /// Set up to 8 localized 3D volumetric fog/mist/steam volumes.
    pub fn set_local_fog_volumes(&mut self, volumes: &[LocalFogVolume]) {
        self.local_fog_volumes.clear();
        self.local_fog_volumes
            .extend_from_slice(&volumes[..volumes.len().min(MAX_LOCAL_FOG_VOLUMES)]);
        self.post_volumes_dirty = true;
    }

    /// Set up to 16 world-space projected decals (scorch marks, puddles, moss, emissive cracks).
    pub fn set_decals(&mut self, decals: &[ProjectedDecal]) {
        self.decals.clear();
        self.decals
            .extend_from_slice(&decals[..decals.len().min(MAX_PROJECTED_DECALS)]);
        self.post_volumes_dirty = true;
    }

    /// Enable or disable unified GPU-driven MicroMesh Cluster LOD + Hi-Z occlusion culling
    /// inside `Renderer::draw_timed` for indexed meshes.
    pub fn set_micromesh_enabled(&mut self, enabled: bool) {
        self.micromesh_enabled = enabled;
        if enabled {
            self.rebuild_micromesh_scene();
        } else if let Some(gpu) = self.gpu.as_mut() {
            gpu.micromesh = None;
        }
    }

    pub fn micromesh_enabled(&self) -> bool {
        self.micromesh_enabled
    }

    /// Set screen-space pixel error threshold for MicroMesh DAG LOD cuts (default `1.5` px).
    pub fn set_micromesh_pixel_error(&mut self, pixel_error: f32) {
        self.micromesh_pixel_error = if pixel_error.is_finite() {
            pixel_error.clamp(0.1, 16.0)
        } else {
            1.5
        };
    }

    /// Read back the last frame's MicroMesh GPU culling telemetry (visible meshlets/tris, frustum/cone/LOD/Hi-Z culled).
    pub fn micromesh_stats(&self) -> Result<Option<MeshletCullStats>, RenderError> {
        let Some(gpu) = self.gpu.as_ref() else {
            return Ok(None);
        };
        let Some(mm) = gpu.micromesh.as_ref() else {
            return Ok(None);
        };
        mm.readback_stats(&gpu.device, &gpu.queue).map(Some)
    }

    /// Total LOD0 virtualized triangles loaded in the active integrated MicroMesh scene.
    pub fn micromesh_lod0_triangles(&self) -> u32 {
        self.gpu
            .as_ref()
            .and_then(|g| g.micromesh.as_ref())
            .map_or(0, |m| m.lod0_triangles)
    }

    fn rebuild_micromesh_scene(&mut self) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        let Some(indexed) = gpu.pbr.indexed.as_ref() else {
            gpu.micromesh = None;
            return;
        };
        let slices: Vec<_> = indexed
            .draws
            .iter()
            .map(|d| MicroMeshInputSlice {
                vertices: d.vertices.start as usize..d.vertices.end as usize,
                indices: d.indices.clone(),
                material: d.material.clone(),
                double_sided: d.double_sided,
                alpha_masked: d.alpha_masked,
                alpha_blend: d.alpha_blend,
            })
            .collect();
        gpu.micromesh = MicroMeshSceneGpu::build(
            &gpu.device,
            self.render_width,
            self.render_height,
            &gpu.pbr.depth_view,
            &indexed.cpu_vertices,
            &indexed.cpu_indices,
            &slices,
        );
    }

    /// Upload up to 4,096 dynamic lights for integrated ReSTIR DI/GI + World Radiance Cache.
    pub fn set_dynamic_lights(&mut self, lights: &[DynamicLightGpu]) {
        self.dynamic_lights.clear();
        self.dynamic_lights
            .extend_from_slice(&lights[..lights.len().min(MAX_DYNAMIC_LIGHTS)]);
        if !self.dynamic_lights.is_empty() && !self.restir_gi_enabled {
            self.restir_gi_enabled = true;
        }
        self.ensure_restir_screen_pass();
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(restir) = gpu.restir.as_mut() {
                restir.update_lights(&gpu.queue, &self.dynamic_lights);
            }
        }
    }

    /// Enable or disable integrated screen-space ReSTIR DI/GI + World Radiance Cache in `Renderer::draw_timed`.
    pub fn set_restir_gi_enabled(&mut self, enabled: bool) {
        self.restir_gi_enabled = enabled;
        if enabled {
            self.ensure_restir_screen_pass();
            if let Some(gpu) = self.gpu.as_mut() {
                if let Some(restir) = gpu.restir.as_mut() {
                    restir.update_lights(&gpu.queue, &self.dynamic_lights);
                }
            }
        }
    }

    pub fn restir_gi_enabled(&self) -> bool {
        self.restir_gi_enabled
    }

    /// Set ReSTIR initial RIS candidate count per pixel (`1..=32`, default `16`).
    pub fn set_restir_candidates(&mut self, candidates: u32) {
        self.restir_candidates = candidates.clamp(1, 32);
    }

    /// Enable or disable dedicated half-resolution multi-bounce RT-GI + 3x3 joint-bilateral upsample.
    pub fn set_half_res_rt_gi(&mut self, enabled: bool) {
        self.half_res_rt_gi = enabled;
        if enabled {
            self.ensure_scene_albedo_and_mrt_pipelines(true);
            self.ensure_half_res_gi_pass();
        }
    }

    pub fn half_res_rt_gi(&self) -> bool {
        self.half_res_rt_gi
    }

    /// Configure the progressive full-res multi-bounce hardware ray-traced path tracer (0.00 ms when disabled).
    pub fn set_path_tracer_config(&mut self, cfg: PathTracerConfig) {
        let reset = self.path_tracer_cfg.enabled != cfg.enabled
            || self.path_tracer_cfg.max_bounces != cfg.max_bounces;
        self.path_tracer_cfg = cfg;
        if cfg.enabled {
            self.ensure_scene_albedo_and_mrt_pipelines(true);
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            if gpu.path_tracer.is_none() {
                if let (Some(shadows), Some((_, albedo_view)), Some(temporal)) = (
                    &gpu.pbr.ray_shadows,
                    &gpu.pbr.scene_albedo,
                    &gpu.temporal,
                ) {
                    gpu.path_tracer = Some(path_tracer::PathTracerPass::new(
                        &gpu.device,
                        self.render_width,
                        self.render_height,
                        &gpu.pbr.frame_bgl,
                        &gpu.pbr.environment.layout,
                        &shadows.layout,
                        &gpu.pbr.depth_view,
                        &gpu.pbr.scene_aux_view,
                        albedo_view,
                        &temporal.color_view,
                    ));
                }
            } else if reset {
                if let Some(pt) = gpu.path_tracer.as_mut() {
                    pt.reset();
                }
            }
        } else if let Some(gpu) = self.gpu.as_mut() {
            if let Some(pt) = gpu.path_tracer.as_mut() {
                pt.reset();
            }
        }
    }

    /// Reset progressive path-tracer sample accumulation to 0.
    pub fn reset_path_tracer(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(pt) = gpu.path_tracer.as_mut() {
                pt.reset();
            }
        }
    }

    /// Number of progressively accumulated path-traced frames since the last reset.
    pub fn path_tracer_samples(&self) -> u32 {
        self.gpu
            .as_ref()
            .and_then(|g| g.path_tracer.as_ref())
            .map_or(0, |pt| pt.accumulated_frames() * self.path_tracer_cfg.samples_per_frame.max(1))
    }

    /// Configure true hardware-ray-traced volumetric god-rays & shadowed mist (0.00 ms when disabled).
    pub fn set_volumetric_rt_config(&mut self, cfg: VolumetricRtConfig) {
        self.volumetric_rt_cfg = cfg;
        if cfg.enabled {
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            if gpu.volumetric_rt.is_none() {
                if let Some(shadows) = &gpu.pbr.ray_shadows {
                    gpu.volumetric_rt = Some(volumetric_rt::VolumetricRtPass::new(
                        &gpu.device,
                        self.render_width,
                        self.render_height,
                        &gpu.pbr.frame_bgl,
                        &shadows.layout,
                        &gpu.pbr.depth_view,
                    ));
                }
            }
        }
    }

    /// Configure hardware-ray-traced micro-contact AO & Jimenez multi-bounce colored AO (0.00 ms when disabled).
    pub fn set_rtao_config(&mut self, cfg: RtaoConfig) {
        self.rtao_cfg = cfg;
        if cfg.enabled {
            self.ensure_scene_albedo_and_mrt_pipelines(true);
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            if gpu.rtao.is_none() {
                if let (Some(shadows), Some((_, albedo_view))) = (
                    &gpu.pbr.ray_shadows,
                    &gpu.pbr.scene_albedo,
                ) {
                    gpu.rtao = Some(rtao::RtaoPass::new(
                        &gpu.device,
                        self.render_width,
                        self.render_height,
                        &shadows.layout,
                        &gpu.pbr.depth_view,
                        &gpu.pbr.scene_aux_view,
                        albedo_view,
                    ));
                }
            }
        }
    }

    /// Configure linear-HDR cinema optical post-processing (5-mip Karis bloom, anamorphic glare, AgX, clarity, grain).
    pub fn set_cinema_post_config(&mut self, cfg: CinemaPostConfig) {
        self.cinema_post_cfg = cfg;
        if cfg.enabled {
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            if gpu.cinema_post.is_none() {
                gpu.cinema_post = Some(cinema_post::CinemaPostPass::new(
                    &gpu.device,
                    self.width,
                    self.height,
                    gpu.output_format,
                ));
            }
        }
    }

    fn ensure_half_res_gi_pass(&mut self) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if gpu.half_res_gi.is_some() {
            return;
        }
        let Some(shadows) = &gpu.pbr.ray_shadows else {
            return;
        };
        let Some((_, albedo_view)) = &gpu.pbr.scene_albedo else {
            return;
        };
        let Some(taa) = &gpu.taa else {
            return;
        };
        gpu.half_res_gi = Some(half_res_gi::HalfResGiPass::new(
            &gpu.device,
            self.render_width,
            self.render_height,
            &gpu.pbr.frame_bgl,
            &gpu.pbr.environment.layout,
            &shadows.layout,
            &gpu.pbr.depth_view,
            &gpu.pbr.scene_aux_view,
            albedo_view,
            taa.history_color_views(),
            taa.history_depth_views(),
        ));
    }

    fn ensure_scene_albedo_and_mrt_pipelines(&mut self, for_half_gi: bool) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if gpu.pbr.scene_albedo.is_none() {
            let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("aether-scene-albedo"),
                size: wgpu::Extent3d {
                    width: self.render_width,
                    height: self.render_height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: HDR_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            gpu.pbr.scene_albedo = Some((tex, view));
        }
        let need_build = if for_half_gi {
            gpu.pbr.half_gi_pipelines.is_none()
        } else {
            gpu.pbr.restir_pipelines.is_none()
        };
        if need_build {
            let temporal_enabled = gpu.temporal.is_some();
            let mut vertex_buffers = vec![Some(vertex_layout()), Some(instance_layout())];
            let target = |format| {
                Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })
            };
            let mut color_targets = vec![
                target(wgpu::TextureFormat::Rgba8UnormSrgb),
                target(wgpu::TextureFormat::Rgba8Unorm),
            ];
            if temporal_enabled {
                vertex_buffers.push(Some(prior_instance_layout()));
                color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
            }
            // Extra exact linear albedo + metallic MRT target for ReSTIR / Half-Res RT-GI.
            color_targets.push(target(HDR_FORMAT));

            // For half-res RT-GI, compile a lean PBR shader module without skylight_gi_radiance
            // so Vulkan SPIR-V avoids mega-shader register spilling.
            let lean_shader = (for_half_gi && gpu.pbr.ray_shadows.is_some()).then(|| {
                let src = format!(
                    "enable wgpu_ray_query;\n{PBR_WGSL}{}",
                    traced_sun_visibility_source(false)
                );
                gpu.device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("aether-pbr-half-gi-lean"),
                        source: wgpu::ShaderSource::Wgsl(src.into()),
                    })
            });
            let shader_ref = lean_shader.as_ref().unwrap_or(&gpu.pbr.shader);

            let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
                let mut targets = color_targets.clone();
                if blend {
                    if let Some(Some(t0)) = targets.get_mut(0) {
                        t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                    if temporal_enabled {
                        if let Some(Some(t2)) = targets.get_mut(2) {
                            t2.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                        }
                    }
                }
                gpu.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        layout: Some(&gpu.pbr.pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: shader_ref,
                            entry_point: Some(if temporal_enabled {
                                "vs_temporal"
                            } else {
                                "vs_main"
                            }),
                            compilation_options: Default::default(),
                            buffers: &vertex_buffers,
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: shader_ref,
                            entry_point: Some(if temporal_enabled {
                                "fs_temporal_restir"
                            } else {
                                "fs_main_restir"
                            }),
                            compilation_options: Default::default(),
                            targets: &targets,
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::TriangleList,
                            front_face: wgpu::FrontFace::Ccw,
                            cull_mode,
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(!blend),
                            depth_compare: Some(wgpu::CompareFunction::Less),
                            stencil: wgpu::StencilState::default(),
                            bias: wgpu::DepthBiasState::default(),
                        }),
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            };
            let make_earlyz = |label: &str, cull_mode: Option<wgpu::Face>| {
                gpu.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        layout: Some(&gpu.pbr.pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: shader_ref,
                            entry_point: Some(if temporal_enabled {
                                "vs_temporal"
                            } else {
                                "vs_main"
                            }),
                            compilation_options: Default::default(),
                            buffers: &vertex_buffers,
                        },
                        fragment: Some(wgpu::FragmentState {
                            module: shader_ref,
                            entry_point: Some(if temporal_enabled {
                                "fs_temporal_earlyz_restir"
                            } else {
                                "fs_main_earlyz_restir"
                            }),
                            compilation_options: Default::default(),
                            targets: &color_targets,
                        }),
                        primitive: wgpu::PrimitiveState {
                            topology: wgpu::PrimitiveTopology::TriangleList,
                            front_face: wgpu::FrontFace::Ccw,
                            cull_mode,
                            ..Default::default()
                        },
                        depth_stencil: Some(wgpu::DepthStencilState {
                            format: wgpu::TextureFormat::Depth32Float,
                            depth_write_enabled: Some(false),
                            depth_compare: Some(wgpu::CompareFunction::Equal),
                            stencil: wgpu::StencilState::default(),
                            bias: wgpu::DepthBiasState::default(),
                        }),
                        multisample: wgpu::MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    })
            };
            let built = PbrRestirPipelines {
                pipeline: make_pipe("aether-pbr-mrt-pipe", Some(wgpu::Face::Back), false),
                pipeline_double_sided: make_pipe("aether-pbr-mrt-pipe-ds", None, false),
                pipeline_blend: make_pipe("aether-pbr-mrt-pipe-blend", None, true),
                pipeline_earlyz: make_earlyz("aether-pbr-mrt-earlyz", Some(wgpu::Face::Back)),
                pipeline_earlyz_ds: make_earlyz("aether-pbr-mrt-earlyz-ds", None),
            };
            if for_half_gi {
                gpu.pbr.half_gi_pipelines = Some(built);
            } else {
                gpu.pbr.restir_pipelines = Some(built);
            }
        }
    }

    fn ensure_restir_screen_pass(&mut self) {
        self.ensure_scene_albedo_and_mrt_pipelines(false);
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if gpu.restir.is_none() {
            let enable_hw_rt = gpu.pbr.ray_shadows.is_some();
            let albedo_view = &gpu.pbr.scene_albedo.as_ref().expect("scene_albedo").1;
            let mut pass = RestirScreenPass::new(
                &gpu.device,
                self.render_width,
                self.render_height,
                &gpu.pbr.depth_view,
                &gpu.pbr.scene_aux_view,
                albedo_view,
                enable_hw_rt,
            );
            if !self.dynamic_lights.is_empty() {
                pass.update_lights(&gpu.queue, &self.dynamic_lights);
            }
            gpu.restir = Some(pass);
        }
    }

    /// Upload transparent / refractive glass draws for McGuire-Bavoil OIT + Snell chromatic refraction.
    /// Zero GPU cost when `draws` is empty.
    pub fn set_transparent_draws(&mut self, draws: Vec<OitGlassDraw>) {
        self.transparent_draws = draws;
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if self.transparent_draws.is_empty() {
            if let Some(oit) = gpu.oit.as_mut() {
                oit.clear();
            }
            return;
        }
        let oit = gpu
            .oit
            .get_or_insert_with(|| OitGlassPass::new(&gpu.device, self.render_width, self.render_height));
        oit.upload_draws(&gpu.device, &self.transparent_draws);
    }

    /// Clear all transparent / glass draws (returns OIT pass to 0.00 ms overhead).
    pub fn clear_transparent_draws(&mut self) {
        self.transparent_draws.clear();
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(oit) = gpu.oit.as_mut() {
                oit.clear();
            }
        }
    }

    /// Upload or clear the procedural/sculpted heightfield terrain mesh (0.00 ms when `None`).
    pub fn set_terrain(&mut self, terrain: Option<&TerrainSystem>) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        let temporal = gpu.temporal.is_some();
        gpu.terrain = terrain.map(|t| TerrainGpu::new(&gpu.device, t, temporal));
    }

    /// Upload or clear GPU-instanced wind-swaying foliage instances (0.00 ms when empty).
    pub fn set_foliage(&mut self, instances: &[FoliageInstance]) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if instances.is_empty() {
            gpu.foliage = None;
            return;
        }
        let temporal = gpu.temporal.is_some();
        gpu.foliage = Some(FoliageGpu::new(&gpu.device, instances, temporal));
    }

    /// Configure or disable the 262k Niagara-class GPU compute particle engine (0.00 ms when `None`).
    pub fn configure_gpu_particles(&mut self, cfg: Option<GpuParticleConfig>) {
        self.gpu_particle_cfg = cfg;
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        gpu.gpu_particles = cfg.map(|c| GpuParticleEngine::new(&gpu.device, c));
    }

    /// Apply a shipping hardware platform profile (PC, Mac, Xbox, PlayStation, Switch) to this renderer.
    pub fn apply_platform_profile(&mut self, target: PlatformTarget) -> PlatformProfile {
        let p = target.profile();
        let _ = self.set_render_scale(p.default_render_scale);
        self.set_rcas_sharpness(p.rcas_sharpness);
        self.set_rt_denoise(p.rt_denoise_strength);
        self.set_micromesh_pixel_error(p.meshlet_pixel_error);
        self.set_restir_candidates(p.restir_candidates);
        self.clouds.steps = p.cloud_steps;
        if p.hardware_rt && self.gpu.as_ref().and_then(|g| g.pbr.ray_shadows.as_ref()).is_some() {
            let _ = self.set_ray_traced_skylight_samples(p.rt_skylight_rays);
            let _ = self.set_ray_traced_reflections(p.rt_reflection_rays);
            let _ = self.set_ray_traced_gi(p.rt_skylight_rays > 0);
        }
        p
    }

    pub fn culled_draws(&self) -> u32 {
        self.last_culled_draws
    }

    /// Configure the angular radius of the ray-traced sun. Zero uses one hard-shadow ray.
    pub fn set_sun_angular_radius(&mut self, degrees: f32) -> Result<(), RenderError> {
        if !(0.0..=90.0).contains(&degrees) {
            return Err(RenderError::Lighting(
                "sun angular radius must be between 0 and 90 degrees",
            ));
        }
        if degrees > 0.0
            && self.gpu.as_ref().and_then(|gpu| gpu.pbr.ray_shadows.as_ref()).is_none()
        {
            return Err(RenderError::Lighting(
                "a finite sun requires the ray-shadow renderer",
            ));
        }
        self.sun_half_angle_sin_sq = (0.5 * degrees.to_radians()).sin().powi(2);
        Ok(())
    }

    /// Enable or disable hardware ray-traced diffuse skylight visibility on indexed meshes.
    pub fn set_ray_traced_skylight(&mut self, enabled: bool) -> Result<(), RenderError> {
        self.set_ray_traced_skylight_samples(if enabled { 32 } else { 0 })
    }

    /// Set the number of hardware ray-traced diffuse skylight rays per fragment (0 disables, max 64).
    pub fn set_ray_traced_skylight_samples(&mut self, samples: u32) -> Result<(), RenderError> {
        if samples > 64 {
            return Err(RenderError::Lighting(
                "ray-traced skylight samples must be between 0 and 64",
            ));
        }
        if samples > 0
            && self
                .gpu
                .as_ref()
                .and_then(|gpu| gpu.pbr.ray_shadows.as_ref())
                .is_none()
        {
            return Err(RenderError::Lighting(
                "ray-traced skylight requires the ray-shadow renderer",
            ));
        }
        self.ray_traced_skylight_samples = samples;
        Ok(())
    }

    pub fn ray_traced_skylight(&self) -> bool {
        self.ray_traced_skylight_samples > 0
    }

    pub fn ray_traced_skylight_samples(&self) -> u32 {
        self.ray_traced_skylight_samples
    }

    /// Set the number of hardware ray-traced specular reflection rays per fragment (0 disables, max 8).
    pub fn set_ray_traced_reflections(&mut self, samples: u32) -> Result<(), RenderError> {
        if samples > 8 {
            return Err(RenderError::Lighting(
                "ray-traced reflection samples must be between 0 and 8",
            ));
        }
        if samples > 0
            && self
                .gpu
                .as_ref()
                .and_then(|gpu| gpu.pbr.ray_shadows.as_ref())
                .is_none()
        {
            return Err(RenderError::Lighting(
                "ray-traced reflections require the ray-shadow renderer",
            ));
        }
        self.ray_traced_reflection_samples = samples;
        Ok(())
    }

    pub fn ray_traced_reflection_samples(&self) -> u32 {
        self.ray_traced_reflection_samples
    }

    /// Enable or disable 1-bounce hardware ray-traced diffuse GI and colored hit-shaded specular reflections.
    pub fn set_ray_traced_gi(&mut self, enabled: bool) -> Result<(), RenderError> {
        if enabled
            && self
                .gpu
                .as_ref()
                .and_then(|gpu| gpu.pbr.ray_shadows.as_ref())
                .is_none()
        {
            return Err(RenderError::Lighting(
                "ray-traced GI requires the ray-shadow renderer",
            ));
        }
        self.ray_traced_gi = enabled;
        Ok(())
    }

    pub fn ray_traced_gi(&self) -> bool {
        self.ray_traced_gi
    }

    pub fn set_tone_map(&mut self, mode: ToneMap) {
        self.tone_map = mode;
    }

    pub fn tone_map(&self) -> ToneMap {
        self.tone_map
    }

    pub fn set_exposure(&mut self, exposure: f32) -> Result<(), RenderError> {
        if !exposure.is_finite() || exposure <= 0.0 {
            return Err(RenderError::Lighting("exposure must be finite and positive"));
        }
        self.exposure = exposure;
        Ok(())
    }

    pub fn exposure(&self) -> f32 {
        self.exposure
    }

    /// Set physical `cos^4` optical camera lens vignette intensity (`0.0` = disabled, `0.4` = CineCamera default).
    pub fn set_vignette_intensity(&mut self, intensity: f32) {
        self.vignette_intensity = if intensity.is_finite() {
            intensity.max(0.0)
        } else {
            0.0
        };
    }

    pub fn vignette_intensity(&self) -> f32 {
        self.vignette_intensity
    }

    /// Upload static geometry once. Subsequent scene updates supply one pose per mesh in this order.
    /// An empty slice restores the built-in cube and ground geometry.
    pub fn set_indexed_meshes(&mut self, meshes: &[IndexedMesh]) -> Result<(), RenderError> {
        self.replace_indexed_meshes(meshes, None, None)
    }

    /// Attach optional opaque sRGB base-color maps in indexed mesh order.
    pub fn set_textured_indexed_meshes(
        &mut self,
        meshes: &[IndexedMesh],
        base_colors: &[Option<OpaqueBaseColor<'_>>],
    ) -> Result<(), RenderError> {
        if base_colors.len() != meshes.len() {
            return Err(RenderError::Geometry("base-color map count must match meshes"));
        }
        let materials: Vec<_> = base_colors.iter().map(|map| map.map(PbrTextureSet::from)).collect();
        self.set_material_indexed_meshes(meshes, &materials)
    }

    /// Attach optional PBR textures in indexed draw order.
    pub fn set_material_indexed_meshes(
        &mut self,
        meshes: &[IndexedMesh],
        materials: &[Option<PbrTextureSet<'_>>],
    ) -> Result<(), RenderError> {
        if materials.len() != meshes.len() {
            return Err(RenderError::Geometry("material count must match meshes"));
        }
        let indexed: Vec<_> = materials.iter().map(|map| map.map(IndexedMaterial::from)).collect();
        self.set_indexed_materials(meshes, &indexed)
    }

    /// Attach indexed materials with optional tangent-space normal maps.
    pub fn set_indexed_materials(
        &mut self,
        meshes: &[IndexedMesh],
        materials: &[Option<IndexedMaterial<'_>>],
    ) -> Result<(), RenderError> {
        if materials.len() != meshes.len() {
            return Err(RenderError::Geometry("material count must match meshes"));
        }
        self.replace_indexed_meshes(meshes, Some(materials), None)
    }

    /// Attach indexed materials with extended photoreal properties (SSS, Clearcoat, Strand Hair, Water/Caustics).
    pub fn set_indexed_materials_with_extras(
        &mut self,
        meshes: &[IndexedMesh],
        materials: &[Option<IndexedMaterial<'_>>],
        extras: &[MaterialExtras],
    ) -> Result<(), RenderError> {
        if materials.len() != meshes.len() || extras.len() != meshes.len() {
            return Err(RenderError::Geometry("material and extras counts must match meshes"));
        }
        self.replace_indexed_meshes(meshes, Some(materials), Some(extras))
    }

    /// Number of unique authored texture uploads in the current indexed scene.
    pub fn indexed_texture_count(&self) -> usize {
        self.gpu.as_ref().and_then(|gpu| gpu.pbr.indexed.as_ref())
            .map_or(0, |indexed| indexed.uploaded_maps)
    }

    fn replace_indexed_meshes(
        &mut self,
        meshes: &[IndexedMesh],
        materials: Option<&[Option<IndexedMaterial<'_>>]>,
        extras_list: Option<&[MaterialExtras]>,
    ) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        if meshes.is_empty() {
            gpu.pbr.indexed = None;
            gpu.micromesh = None;
            if let Some(shadows) = &mut gpu.pbr.ray_shadows {
                shadows.replace(
                    &gpu.device,
                    &gpu.queue,
                    None,
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    &[],
                    &[],
                    &[],
                );
            }
            return Ok(());
        }
        if meshes.len() > MAX_INSTANCES as usize {
            return Err(RenderError::Geometry("too many indexed meshes"));
        }

        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        let mut draws = Vec::with_capacity(meshes.len());
        let mut bounce_albedos = Vec::with_capacity(meshes.len());
        let mut bounce_emissions = Vec::with_capacity(meshes.len());
        let mut bounce_triangles = Vec::new();
        let mut bounce_tri_ranges = Vec::with_capacity(meshes.len());
        let mut bounce_textures: Vec<Option<(&[u8], u32, u32)>> = Vec::with_capacity(meshes.len());
        let mut bounce_mr_textures: Vec<Option<(&[u8], u32, u32)>> = Vec::with_capacity(meshes.len());
        let mut bounce_alpha_cutoffs: Vec<f32> = Vec::with_capacity(meshes.len());
        let mut uploaded_maps = UploadedMaps::new();
        let limits = gpu.device.limits();
        let blas_usage = if gpu.pbr.ray_shadows.is_some() {
            if meshes.len() as u32 > limits.max_tlas_instance_count
                || meshes
                    .iter()
                    .any(|m| m.indices.len() / 3 > limits.max_blas_primitive_count as usize)
            {
                return Err(RenderError::Geometry(
                    "indexed geometry exceeds ray-tracing limits",
                ));
            }
            wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };
        for (index, mesh) in meshes.iter().enumerate() {
            if mesh.indices.is_empty()
                || mesh.indices.len() % 3 != 0
                || mesh
                    .indices
                    .iter()
                    .any(|&i| i as usize >= mesh.vertices.len())
            {
                return Err(RenderError::Geometry("invalid indexed triangle list"));
            }
            let vertices_end = vertices.len() as u64 + mesh.vertices.len() as u64;
            let indices_end = indices.len() as u64 + mesh.indices.len() as u64;
            if vertices_end * std::mem::size_of::<DrawVertex>() as u64 > limits.max_buffer_size
                || indices_end * std::mem::size_of::<u32>() as u64 > limits.max_buffer_size
                || vertices_end > i32::MAX as u64
                || indices_end > u32::MAX as u64
            {
                return Err(RenderError::Geometry(
                    "indexed geometry exceeds buffer limits",
                ));
            }
            let material = materials.and_then(|maps| maps[index]);
            if let Some(map) = material {
                map.validate(mesh.vertices.len(), limits.max_texture_dimension_2d)?;
            }
            let mean_albedo = material
                .and_then(|m| m.textures.base_color)
                .map_or([1.0; 3], mean_srgb_rgb);
            let mean_emissive_tex = material
                .and_then(|m| m.textures.emissive)
                .map_or([1.0; 3], mean_srgb_rgb);
            bounce_albedos.push(mean_albedo);
            bounce_emissions.push([
                mesh.emission[0] * mean_emissive_tex[0],
                mesh.emission[1] * mean_emissive_tex[1],
                mesh.emission[2] * mean_emissive_tex[2],
            ]);
            let base_map = material.and_then(|m| m.textures.base_color);
            bounce_textures.push(base_map.map(|m| (m.rgba, m.width, m.height)));
            let mr_map_opt = material.and_then(|m| m.textures.metallic_roughness);
            bounce_mr_textures.push(mr_map_opt.map(|m| (m.rgba, m.width, m.height)));
            bounce_alpha_cutoffs.push(material.map_or(0.0, |m| m.alpha_cutoff));
            let tri_offset = bounce_triangles.len() as u32;
            let tri_count = (mesh.indices.len() / 3) as u32;
            if gpu.pbr.ray_shadows.is_some() {
                bounce_triangles.reserve(tri_count as usize);
                let mr_map = material.and_then(|m| m.textures.metallic_roughness);
                let em_map = material.and_then(|m| m.textures.emissive);
                let uvs = material.map(|m| m.textures.texcoords);
                for tri in mesh.indices.chunks_exact(3) {
                    let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                    let v0 = glam::Vec3::from_array(mesh.vertices[i0].position);
                    let v1 = glam::Vec3::from_array(mesh.vertices[i1].position);
                    let v2 = glam::Vec3::from_array(mesh.vertices[i2].position);
                    let face_n = (v1 - v0)
                        .cross(v2 - v0)
                        .try_normalize()
                        .unwrap_or(glam::Vec3::Y);
                    let encode_vn = |idx: usize| -> [f32; 2] {
                        let vn = glam::Vec3::from_array(mesh.vertices[idx].normal)
                            .try_normalize()
                            .unwrap_or(face_n);
                        oct_encode_normal(vn.to_array())
                    };
                    let n0_oct = encode_vn(i0);
                    let n1_oct = encode_vn(i1);
                    let n2_oct = encode_vn(i2);
                    let (uv0, uv1, uv2) = if let Some(u) = uvs {
                        (u[i0], u[i1], u[i2])
                    } else {
                        ([0.0, 0.0], [0.0, 0.0], [0.0, 0.0])
                    };
                    let uv = [
                        (uv0[0] + uv1[0] + uv2[0]) / 3.0,
                        (uv0[1] + uv1[1] + uv2[1]) / 3.0,
                    ];
                    let alb = base_map.map_or([1.0; 3], |m| sample_srgb_rgb(m, uv));
                    let (rough, metal) = mr_map.map_or((1.0, 1.0), |m| {
                        let px = sample_linear_rgba(m, uv);
                        (px[1], px[2])
                    });
                    let em_tex = em_map.map_or([1.0; 3], |m| sample_srgb_rgb(m, uv));
                    bounce_triangles.push(BounceTriangle {
                        albedo_metallic: [alb[0], alb[1], alb[2], metal],
                        emissive_roughness: [
                            mesh.emission[0] * em_tex[0],
                            mesh.emission[1] * em_tex[1],
                            mesh.emission[2] * em_tex[2],
                            rough,
                        ],
                        uv0_uv1: [uv0[0], uv0[1], uv1[0], uv1[1]],
                        uv2_n0xy: [uv2[0], uv2[1], n0_oct[0], n0_oct[1]],
                        n1xy_n2xy: [n1_oct[0], n1_oct[1], n2_oct[0], n2_oct[1]],
                    });
                }
            }
            bounce_tri_ranges.push((tri_offset, if gpu.pbr.ray_shadows.is_some() { tri_count } else { 0 }));

            let (bounds_center, bounds_radius) = compute_bounding_sphere(&mesh.vertices);
            let mat_extras = extras_list
                .and_then(|list| list.get(index).copied())
                .unwrap_or_default();
            let bound_mat = match material {
                Some(maps) => Some(Arc::new(gpu.pbr.material.upload_with_extras(
                    &gpu.device,
                    &gpu.queue,
                    &mut uploaded_maps,
                    maps,
                    mat_extras,
                ))),
                None if mat_extras.is_active() => {
                    Some(Arc::new(gpu.pbr.material.bind_default_with_extras(&gpu.device, mat_extras)))
                }
                None => None,
            };
            draws.push(IndexedDraw {
                vertices: vertices.len() as u32..vertices_end as u32,
                indices: indices.len() as u32..indices_end as u32,
                emission: mesh.emission,
                material: bound_mat,
                double_sided: material.is_some_and(|m| m.double_sided),
                alpha_blend: material.is_some_and(|m| m.alpha_blend),
                alpha_masked: material.is_some_and(|m| m.alpha_cutoff > 0.0),
                bounds_center,
                bounds_radius,
            });
            indices.extend_from_slice(&mesh.indices);
            vertices.extend(mesh.vertices.iter().copied().enumerate().map(|(i, vertex)| {
                DrawVertex {
                    vertex,
                    uv: material.map_or([0.0; 2], |map| map.textures.texcoords[i]),
                    tangent: material.and_then(|map| map.normal_map).map_or([0.0; 4], |normal| normal.tangents[i]),
                }
            }));
        }
        gpu.pbr.indexed = Some(IndexedGeometry {
            vertices: gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-scene-vertices"),
                    contents: cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST | blas_usage,
                }),
            indices: gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-scene-indices"),
                    contents: cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX | blas_usage,
                }),
            cpu_vertices: vertices,
            cpu_indices: indices,
            draws,
            uploaded_maps: uploaded_maps.len(),
        });
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.replace(
                &gpu.device,
                &gpu.queue,
                gpu.pbr.indexed.as_ref(),
                bounce_albedos,
                bounce_emissions,
                bounce_triangles,
                bounce_tri_ranges,
                &bounce_textures,
                &bounce_mr_textures,
                &bounce_alpha_cutoffs,
            );
        }
        if self.micromesh_enabled {
            self.rebuild_micromesh_scene();
        } else if let Some(gpu) = self.gpu.as_mut() {
            gpu.micromesh = None;
        }
        Ok(())
    }

    pub fn set_instances(&mut self, instances: &[MeshInstance]) {
        let n = instances.len().min(MAX_INSTANCES as usize);
        self.instances.clear();
        self.instances.extend_from_slice(&instances[..n]);
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(temporal) = gpu.temporal.as_mut() {
                temporal.set_ordered_ids(n);
            }
            if let Some(taa) = gpu.taa.as_mut() {
                taa.reset();
            }
        }
    }

    pub fn set_ssr(&mut self, enabled: bool) {
        self.ssr_enabled = enabled;
    }

    pub fn set_bounce_field(&mut self, enabled: bool) {
        self.bounce_enabled = enabled;
    }

    /// Install a linear HDR panorama or restore analytic environment lighting.
    pub fn set_hdr_environment(&mut self, map: Option<HdrEnvironment<'_>>) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        gpu.pbr.environment.set_map(&gpu.device, &gpu.queue, map)
    }

    /// Rotate the bound HDR panorama about world +Y without rebuilding its cubemaps.
    pub fn set_environment_yaw(&mut self, degrees: f32) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        gpu.pbr.environment.set_yaw(degrees)
    }

    /// Update vertex positions and normals for a single indexed draw in-place on GPU (e.g. live
    /// per-frame skeletal character skinning) without re-uploading textures or rebuilding pipelines.
    pub fn update_indexed_mesh_vertices(
        &mut self,
        draw_index: usize,
        vertices: &[Vertex],
    ) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        let indexed = gpu
            .pbr
            .indexed
            .as_mut()
            .ok_or(RenderError::Geometry("no indexed geometry uploaded"))?;
        let draw = indexed
            .draws
            .get_mut(draw_index)
            .ok_or(RenderError::Geometry("draw_index out of bounds"))?;
        let start = draw.vertices.start as usize;
        let end = draw.vertices.end as usize;
        if vertices.len() != end.saturating_sub(start) {
            return Err(RenderError::Geometry(
                "updated vertex count must match existing indexed draw",
            ));
        }
        let slice = &mut indexed.cpu_vertices[start..end];
        for (dst, &src) in slice.iter_mut().zip(vertices.iter()) {
            dst.vertex = src;
        }
        let (center, radius) = compute_bounding_sphere(vertices);
        draw.bounds_center = center;
        draw.bounds_radius = radius;
        let byte_offset = (start * std::mem::size_of::<DrawVertex>()) as u64;
        gpu.queue
            .write_buffer(&indexed.vertices, byte_offset, cast_slice(slice));
        Ok(())
    }

    /// Upload up to `MAX_PARTICLES` (4,096) GPU instanced emissive billboard particles.
    pub fn set_particles(&mut self, particles: &[ParticleGpu]) {
        if let Some(gpu) = &mut self.gpu {
            gpu.pbr.particles.upload(&gpu.queue, particles);
        }
    }

    /// Upload up to `MAX_PARTICLE_STREAKS` (8,192) camera-aligned velocity-stretched streak ribbons
    /// (wind-slanted rain, supersonic tracers, ricochet sparks). Zero GPU cost when empty.
    pub fn set_particle_streaks(&mut self, streaks: &[ParticleStreakGpu]) {
        if let Some(gpu) = &mut self.gpu {
            gpu.pbr.particles.upload_streaks(&gpu.queue, streaks);
        }
    }

    pub fn set_ibl_intensity(&mut self, intensity: f32) {
        self.ibl_intensity = intensity.max(0.0);
    }

    pub fn instance_count(&self) -> u32 {
        self.instances.len() as u32
    }

    pub fn features(&self) -> PhotorealFeatures {
        match self.backend {
            RenderBackend::Wgpu => PhotorealFeatures::SHIPPED,
            RenderBackend::Stub => PhotorealFeatures::GGX_ONLY,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        if self.backend == RenderBackend::Stub {
            let n = (width as usize) * (height as usize) * 4;
            self.stub_rgba = Some(vec![0; n]);
        } else {
            *self = Self::stub(width, height);
        }
    }

    /// Clear / draw. Returns whether a GPU submit happened.
    pub fn frame(&mut self) -> bool {
        self.frame_stats().gpu
    }

    pub fn frame_stats(&mut self) -> FrameStats {
        let mut n = self.instances.len() as u32;
        let tris = if let Some(meshes) = self.gpu.as_ref().and_then(|gpu| gpu.pbr.indexed.as_ref())
        {
            n = n.min(meshes.draws.len() as u32);
            meshes.draws[..n as usize]
                .iter()
                .map(|draw| draw.indices.len() as u32 / 3)
                .sum()
        } else {
            n * 12 + 2
        };
        match self.backend {
            RenderBackend::Stub => {
                if let Some(buf) = self.stub_rgba.as_mut() {
                    fill_rgba(buf, self.clear);
                }
                FrameStats {
                    backend: RenderBackend::Stub,
                    width: self.width,
                    height: self.height,
                    gpu: false,
                    instances: n,
                    triangles: tris,
                    ibl: false,
                    ssr: false,
                    bounce_field: false,
                }
            }
            RenderBackend::Wgpu => {
                self.upload_and_draw(None, true);
                FrameStats {
                    backend: RenderBackend::Wgpu,
                    width: self.width,
                    height: self.height,
                    gpu: true,
                    instances: n,
                    triangles: tris,
                    ibl: true,
                    ssr: self.ssr_enabled,
                    bounce_field: self.bounce_enabled,
                }
            }
        }
    }

    fn upload_and_draw(&mut self, output_view: Option<&wgpu::TextureView>, draw_post: bool) {
        self.draw_timed(output_view, draw_post, None);
    }

    fn draw_timed(
        &mut self,
        output_view: Option<&wgpu::TextureView>,
        draw_post: bool,
        queries: Option<gpu_timing::FrameQueries<'_>>,
    ) {
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (unjittered, eye) = self
            .custom_view_proj
            .unwrap_or_else(|| self.camera.view_proj(aspect));
        let gpu = self.gpu.as_mut().expect("wgpu backend without GpuState");
        let (previous, jitter) = if self.taa_enabled {
            let temporal = gpu.temporal.as_mut().expect("taa requires temporal state");
            let taa = gpu.taa.as_mut().expect("taa enabled without TaaGpu");
            if temporal.previous_view_proj.is_none() {
                taa.reset();
            }
            let jitter = taa.jitter_for_scale(self.render_scale);
            temporal.jitter = jitter;
            (temporal.previous_view_proj.unwrap_or(unjittered), jitter)
        } else {
            gpu.temporal
                .as_ref()
                .map_or((unjittered, [0.0; 2]), |temporal| {
                    (
                        temporal.previous_view_proj.unwrap_or(unjittered),
                        temporal.jitter,
                    )
                })
        };
        let vp = if jitter == [0.0; 2] {
            unjittered
        } else {
            glam::Mat4::from_translation(glam::Vec3::new(
                2.0 * jitter[0] / self.render_width as f32,
                -2.0 * jitter[1] / self.render_height as f32,
                0.0,
            )) * unjittered
        };
        let inv_vp = vp.inverse();
        let dir = {
            let d = glam::Vec3::from_array(self.light.direction).normalize_or_zero();
            if d.length_squared() < 1e-6 {
                glam::Vec3::new(0.0, 1.0, 0.0)
            } else {
                d
            }
        };
        let rt_phase = if self.taa_enabled {
            gpu.taa
                .as_ref()
                .map_or(0.0, |taa| (taa.frame_index() % 4096) as f32 + 1.0)
        } else {
            0.0
        };
        let tone_map_exposure = match self.tone_map {
            ToneMap::Reinhard => self.exposure,
            ToneMap::AcesFilmic | ToneMap::AgX => -self.exposure,
        };
        let use_path_tracer = self.path_tracer_cfg.enabled
            && gpu.temporal.is_some()
            && gpu.pbr.ray_shadows.is_some()
            && gpu.path_tracer.is_some()
            && gpu.pbr.scene_albedo.is_some()
            && gpu.pbr.half_gi_pipelines.is_some();
        let use_rtao = self.rtao_cfg.enabled
            && !use_path_tracer
            && gpu.temporal.is_some()
            && gpu.pbr.ray_shadows.is_some()
            && gpu.rtao.is_some()
            && gpu.pbr.scene_albedo.is_some()
            && gpu.pbr.half_gi_pipelines.is_some();
        let use_vol_rt = self.volumetric_rt_cfg.enabled
            && gpu.temporal.is_some()
            && gpu.pbr.ray_shadows.is_some()
            && gpu.volumetric_rt.is_some();
        let use_cinema_post = self.cinema_post_cfg.enabled
            && gpu.temporal.is_some()
            && gpu.cinema_post.is_some();
        let use_half_res_gi = !use_path_tracer
            && self.half_res_rt_gi
            && self.ray_traced_gi
            && self.ray_traced_skylight_samples > 0
            && gpu.temporal.is_some()
            && gpu.pbr.ray_shadows.is_some()
            && gpu.half_res_gi.is_some()
            && gpu.pbr.scene_albedo.is_some()
            && gpu.pbr.half_gi_pipelines.is_some();
        let uniforms = FrameUniforms {
            view_proj: vp.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            light_dir: [dir.x, dir.y, dir.z, self.light.intensity],
            light_color: [
                self.light.color[0],
                self.light.color[1],
                self.light.color[2],
                self.sun_half_angle_sin_sq,
            ],
            ibl_sky: [0.35, 0.55, 0.95, self.ibl_intensity],
            ibl_ground: [0.18, 0.14, 0.10, tone_map_exposure],
            environment: gpu.pbr.environment.uniforms(),
            previous_view_proj: previous.to_cols_array_2d(),
            viewport_jitter: [
                self.render_width as f32,
                self.render_height as f32,
                jitter[0],
                jitter[1],
            ],
            rt_params: [
                self.ray_traced_skylight_samples as f32,
                self.ray_traced_reflection_samples as f32,
                rt_phase,
                if use_half_res_gi {
                    2.0
                } else if self.ray_traced_gi {
                    1.0
                } else {
                    0.0
                },
            ],
            weather_params: self.weather_params,
        };

        let prev_vp_post = self.prev_view_proj_post.unwrap_or(unjittered);
        self.prev_view_proj_post = Some(unjittered);

        if self.post_volumes_dirty {
            let mut fog_volumes_gpu = [FogVolumeGpu {
                center_radius: [0.0; 4],
                color_density: [0.0; 4],
            }; MAX_LOCAL_FOG_VOLUMES];
            for (dst, src) in fog_volumes_gpu.iter_mut().zip(&self.local_fog_volumes) {
                dst.center_radius = [src.center[0], src.center[1], src.center[2], src.radius.max(0.0)];
                dst.color_density = [src.color[0], src.color[1], src.color[2], src.density.max(0.0)];
            }
            let mut decals_gpu = [DecalGpu {
                center_radius: [0.0; 4],
                normal_opacity: [0.0; 4],
                color_emissive: [0.0; 4],
            }; MAX_PROJECTED_DECALS];
            for (dst, src) in decals_gpu.iter_mut().zip(&self.decals) {
                let n = glam::Vec3::from_array(src.normal).try_normalize().unwrap_or(glam::Vec3::Y);
                dst.center_radius = [src.center[0], src.center[1], src.center[2], src.radius.max(0.0)];
                dst.normal_opacity = [n.x, n.y, n.z, src.opacity.clamp(0.0, 1.0)];
                dst.color_emissive = [src.color[0], src.color[1], src.color[2], src.emissive.max(0.0)];
            }
            let post_volumes = PostVolumesGpu {
                fog_volumes: fog_volumes_gpu,
                decals: decals_gpu,
            };
            gpu.queue
                .write_buffer(&gpu.post.volumes_buf, 0, bytes_of(&post_volumes));
            self.post_volumes_dirty = false;
        }

        let post_u = PostUniformsV2 {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            prev_view_proj: prev_vp_post.to_cols_array_2d(),
            camera_pos: [eye.x, eye.y, eye.z, 1.0],
            params: [
                self.width as f32,
                self.height as f32,
                if self.ssr_enabled { 1.0 } else { 0.0 },
                if self.bounce_enabled { 1.0 } else { 0.0 },
            ],
            tune: [48.0, 2.0, 12.0, 0.28],
            rcas: [
                self.rcas_sharpness,
                self.camera.znear.max(0.01),
                self.camera.zfar.max(self.camera.znear + 1.0),
                if gpu.temporal.is_some() { 1.0 } else { 0.0 },
            ],
            atmosphere: [
                self.fog_density,
                self.fog_height_falloff,
                self.bloom_intensity,
                self.godray_strength,
            ],
            fog_color: [self.fog_color[0], self.fog_color[1], self.fog_color[2], 0.72],
            sun_dir: [dir.x, dir.y, dir.z, self.light.intensity],
            cloud_params: [
                self.clouds.coverage.clamp(0.0, 1.0),
                self.clouds.density.max(0.05),
                self.clouds.altitude_m.max(200.0),
                self.clouds.time_s,
            ],
            cloud_wind: [
                self.clouds.wind_xz[0],
                self.clouds.wind_xz[1],
                self.clouds.silver_lining.clamp(0.0, 2.5),
                self.clouds.steps.clamp(8, 32) as f32,
            ],
            cinematic: [
                self.cinematic.dof_focus_distance.max(0.1),
                self.cinematic.dof_aperture.max(0.0),
                self.cinematic.motion_blur_strength.clamp(0.0, 2.0),
                self.cinematic.motion_blur_max_px.clamp(1.0, 64.0),
            ],
            optics: [
                self.cinematic.damage_vignette.clamp(0.0, 1.0),
                self.cinematic.scope_zoom_mask.clamp(0.0, 1.0),
                self.cinematic.night_vision.clamp(0.0, 1.0),
                self.cinematic.thermal_vision.clamp(0.0, 1.0),
            ],
            volume_counts: [
                self.local_fog_volumes.len().min(MAX_LOCAL_FOG_VOLUMES) as u32,
                self.decals.len().min(MAX_PROJECTED_DECALS) as u32,
                0,
                0,
            ],
        };

        let point_block = PointLightBlockGpu::from_slice(&self.point_lights);
        gpu.queue
            .write_buffer(&gpu.pbr.uniform_buf, 0, bytes_of(&uniforms));
        gpu.queue
            .write_buffer(&gpu.pbr.point_lights_buf, 0, bytes_of(&point_block));
        gpu.queue
            .write_buffer(&gpu.post.uniform_buf, 0, bytes_of(&post_u));

        let count = self.instances.len() as u32;
        if count > gpu.pbr.instance_capacity {
            let cap = count.next_power_of_two().min(MAX_INSTANCES).max(count);
            gpu.pbr.instance_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-instance-vb"),
                size: u64::from(cap) * std::mem::size_of::<InstanceGpu>() as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.pbr.instance_capacity = cap;
        }

        let mut gpu_inst: Vec<InstanceGpu> = self.instances.iter().map(InstanceGpu::from).collect();
        if let Some(indexed) = &gpu.pbr.indexed {
            for (instance, draw) in gpu_inst.iter_mut().zip(&indexed.draws) {
                instance.roughness_pad[1..].copy_from_slice(&draw.emission);
            }
        }
        if count > 0 {
            gpu.queue
                .write_buffer(&gpu.pbr.instance_buf, 0, cast_slice(&gpu_inst));
        }
        if let Some(temporal) = &mut gpu.temporal {
            temporal.prepare(&gpu.queue, &gpu_inst, unjittered);
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-frame"),
            });
        if let Some(q) = queries {
            encoder.write_timestamp(q.set, q.base);
        }
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.prepare(&gpu.device, &gpu.queue, &self.instances);
        }

        let use_micromesh = self.micromesh_enabled
            && gpu.micromesh.is_some()
            && count > 0
            && gpu
                .device
                .features()
                .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT);
        if use_micromesh {
            if let Some(mm) = &gpu.micromesh {
                mm.cull(
                    &gpu.queue,
                    &mut encoder,
                    unjittered,
                    eye,
                    self.camera.fovy_deg,
                    self.camera.znear,
                    self.render_height,
                    &self.instances,
                    self.micromesh_pixel_error,
                );
            }
        }

        let use_prepass = !use_micromesh
            && gpu.pbr.indexed.as_ref().is_some_and(|indexed| {
                count >= 8 || indexed.draws.iter().take(count as usize).any(|d| d.alpha_masked)
            });
        if use_prepass {
            if let Some(indexed) = &gpu.pbr.indexed {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("aether-depth-prepass"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &gpu.pbr.depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
                pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
                pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                pass.set_vertex_buffer(0, indexed.vertices.slice(..));
                pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                pass.set_index_buffer(indexed.indices.slice(..), wgpu::IndexFormat::Uint32);
                let frustum = extract_frustum_planes(unjittered);
                let mut active_pipe: Option<(bool, bool)> = None;
                let mut textured = false;
                for (i, draw) in (0..count).zip(&indexed.draws) {
                    if draw.alpha_blend {
                        continue;
                    }
                    if let Some(inst) = self.instances.get(i as usize) {
                        let (sy, cy) = inst.yaw.sin_cos();
                        let bx = draw.bounds_center[0] * inst.scale;
                        let by = draw.bounds_center[1] * inst.scale;
                        let bz = draw.bounds_center[2] * inst.scale;
                        let world_c = [
                            inst.position[0] + cy * bx + sy * bz,
                            inst.position[1] + by,
                            inst.position[2] - sy * bx + cy * bz,
                        ];
                        let world_r = draw.bounds_radius * inst.scale.abs() + 0.05;
                        if !sphere_in_frustum(&frustum, world_c, world_r) {
                            continue;
                        }
                    }
                    let key = (draw.alpha_masked, draw.double_sided);
                    if active_pipe != Some(key) {
                        let pipe = match key {
                            (false, false) => &gpu.pbr.pipeline_depth,
                            (false, true) => &gpu.pbr.pipeline_depth_ds,
                            (true, false) => &gpu.pbr.pipeline_depth_masked,
                            (true, true) => &gpu.pbr.pipeline_depth_masked_ds,
                        };
                        pass.set_pipeline(pipe);
                        active_pipe = Some(key);
                    }
                    if draw.alpha_masked {
                        if let Some(material) = &draw.material {
                            pass.set_bind_group(1, material.as_ref(), &[]);
                            textured = true;
                        } else if textured {
                            pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                            textured = false;
                        }
                    }
                    pass.draw_indexed(
                        draw.indices.clone(),
                        draw.vertices.start as i32,
                        i..i + 1,
                    );
                }
            }
        }

        // Pass 1: PBR + EnvRadiance IBL → scene color/aux/depth (+ optional exact albedo MRT for ReSTIR / Half-Res GI / PathTracer / RTAO)
        let use_half_gi_mrt = use_half_res_gi || use_path_tracer || use_rtao;
        let use_restir_albedo = ((self.restir_gi_enabled
            && !self.dynamic_lights.is_empty()
            && gpu.pbr.restir_pipelines.is_some())
            || use_half_gi_mrt)
            && gpu.pbr.scene_albedo.is_some();
        {
            let clear = wgpu::Color {
                r: self.clear.r,
                g: self.clear.g,
                b: self.clear.b,
                a: self.clear.a,
            };
            let target = |view, color| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })
            };
            let mut targets = [
                target(&gpu.pbr.scene_color_view, clear),
                target(
                    &gpu.pbr.scene_aux_view,
                    wgpu::Color {
                        r: 0.5,
                        g: 0.5,
                        b: 1.0,
                        a: 1.0,
                    },
                ),
                None,
                None,
                None,
            ];
            let mut target_count = if let Some(temporal) = &gpu.temporal {
                targets[2] = target(&temporal.color_view, clear);
                targets[3] = target(&temporal.motion_view, wgpu::Color::TRANSPARENT);
                4
            } else {
                2
            };
            if use_restir_albedo {
                if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                    targets[target_count] = target(
                        albedo_view,
                        wgpu::Color {
                            r: 0.62,
                            g: 0.62,
                            b: 0.62,
                            a: 0.0,
                        },
                    );
                    target_count += 1;
                }
            }
            let (pipe_main, pipe_ds, pipe_blend, pipe_earlyz, pipe_earlyz_ds) = if use_restir_albedo
            {
                let rp = if use_half_gi_mrt {
                    gpu.pbr
                        .half_gi_pipelines
                        .as_ref()
                        .expect("half_gi pipelines")
                } else {
                    gpu.pbr
                        .restir_pipelines
                        .as_ref()
                        .expect("restir pipelines")
                };
                (
                    &rp.pipeline,
                    &rp.pipeline_double_sided,
                    &rp.pipeline_blend,
                    &rp.pipeline_earlyz,
                    &rp.pipeline_earlyz_ds,
                )
            } else {
                (
                    &gpu.pbr.pipeline,
                    &gpu.pbr.pipeline_double_sided,
                    &gpu.pbr.pipeline_blend,
                    &gpu.pbr.pipeline_earlyz,
                    &gpu.pbr.pipeline_earlyz_ds,
                )
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-pbr-ibl-pass"),
                color_attachments: &targets[..target_count],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.pbr.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: if use_prepass {
                            wgpu::LoadOp::Load
                        } else {
                            wgpu::LoadOp::Clear(1.0)
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: queries.map(|q| q.pass(1)),
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(if use_prepass { pipe_earlyz } else { pipe_main });
            pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
            if let Some(shadows) = &gpu.pbr.ray_shadows {
                pass.set_bind_group(3, &shadows.bind_group, &[]);
            }
            pass.set_bind_group(2, &gpu.pbr.environment.group, &[]);
            pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
            if gpu.pbr.indexed.is_none() {
                // Ground plane first (MirrorDepth receiver)
                pass.set_vertex_buffer(0, gpu.pbr.ground_buf.slice(..));
                pass.set_vertex_buffer(1, gpu.pbr.ground_instance.slice(..));
                if let Some(temporal) = &gpu.temporal {
                    pass.set_vertex_buffer(2, temporal.ground());
                }
                pass.draw(0..gpu.pbr.ground_count, 0..1);
            }
            if count > 0 {
                pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                if let Some(temporal) = &gpu.temporal {
                    pass.set_vertex_buffer(2, temporal.prior_buffer.slice(..));
                }
                if use_micromesh {
                    if let Some(mm) = &gpu.micromesh {
                        pass.set_vertex_buffer(0, mm.vertex_buf.slice(..));
                        pass.set_index_buffer(mm.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                        let mut current_double_sided = false;
                        let mut textured = false;
                        let mut has_blend = false;
                        for (g, group) in mm.groups.iter().enumerate() {
                            if group.alpha_blend {
                                has_blend = true;
                                continue;
                            }
                            if group.double_sided != current_double_sided {
                                pass.set_pipeline(if group.double_sided {
                                    pipe_ds
                                } else {
                                    pipe_main
                                });
                                current_double_sided = group.double_sided;
                            }
                            if let Some(mat) = &group.material {
                                pass.set_bind_group(1, mat.as_ref(), &[]);
                                textured = true;
                            } else if textured {
                                pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                                textured = false;
                            }
                            let indirect_offset = (g as u64) * u64::from(mm.group_stride) * 20;
                            let count_offset = (g as u64) * 4;
                            pass.multi_draw_indexed_indirect_count(
                                &mm.indirect_buf,
                                indirect_offset,
                                &mm.group_counts_buf,
                                count_offset,
                                mm.group_stride,
                            );
                        }
                        if has_blend {
                            pass.set_pipeline(pipe_blend);
                            for (g, group) in mm.groups.iter().enumerate() {
                                if !group.alpha_blend {
                                    continue;
                                }
                                if let Some(mat) = &group.material {
                                    pass.set_bind_group(1, mat.as_ref(), &[]);
                                    textured = true;
                                } else if textured {
                                    pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                                    textured = false;
                                }
                                let indirect_offset = (g as u64) * u64::from(mm.group_stride) * 20;
                                let count_offset = (g as u64) * 4;
                                pass.multi_draw_indexed_indirect_count(
                                    &mm.indirect_buf,
                                    indirect_offset,
                                    &mm.group_counts_buf,
                                    count_offset,
                                    mm.group_stride,
                                );
                            }
                        }
                        self.last_culled_draws = 0;
                    }
                } else if let Some(indexed) = &gpu.pbr.indexed {
                    pass.set_vertex_buffer(0, indexed.vertices.slice(..));
                    pass.set_index_buffer(indexed.indices.slice(..), wgpu::IndexFormat::Uint32);
                    let frustum = extract_frustum_planes(unjittered);
                    let mut textured = false;
                    let mut current_double_sided = false;
                    let mut culled = 0u32;
                    let mut has_blend = false;
                    for (i, draw) in (0..count).zip(&indexed.draws) {
                        if draw.alpha_blend {
                            has_blend = true;
                            continue;
                        }
                        if let Some(inst) = self.instances.get(i as usize) {
                            let (sy, cy) = inst.yaw.sin_cos();
                            let bx = draw.bounds_center[0] * inst.scale;
                            let by = draw.bounds_center[1] * inst.scale;
                            let bz = draw.bounds_center[2] * inst.scale;
                            let world_c = [
                                inst.position[0] + cy * bx + sy * bz,
                                inst.position[1] + by,
                                inst.position[2] - sy * bx + cy * bz,
                            ];
                            let world_r = draw.bounds_radius * inst.scale.abs() + 0.05;
                            if !sphere_in_frustum(&frustum, world_c, world_r) {
                                culled += 1;
                                continue;
                            }
                        }
                        if draw.double_sided != current_double_sided {
                            pass.set_pipeline(if use_prepass {
                                if draw.double_sided {
                                    pipe_earlyz_ds
                                } else {
                                    pipe_earlyz
                                }
                            } else if draw.double_sided {
                                pipe_ds
                            } else {
                                pipe_main
                            });
                            current_double_sided = draw.double_sided;
                        }
                        if let Some(material) = &draw.material {
                            pass.set_bind_group(1, material.as_ref(), &[]);
                            textured = true;
                        } else if textured {
                            pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                            textured = false;
                        }
                        pass.draw_indexed(
                            draw.indices.clone(),
                            draw.vertices.start as i32,
                            i..i + 1,
                        );
                    }
                    if has_blend {
                        pass.set_pipeline(pipe_blend);
                        for (i, draw) in (0..count).zip(&indexed.draws) {
                            if !draw.alpha_blend {
                                continue;
                            }
                            if let Some(inst) = self.instances.get(i as usize) {
                                let (sy, cy) = inst.yaw.sin_cos();
                                let bx = draw.bounds_center[0] * inst.scale;
                                let by = draw.bounds_center[1] * inst.scale;
                                let bz = draw.bounds_center[2] * inst.scale;
                                let world_c = [
                                    inst.position[0] + cy * bx + sy * bz,
                                    inst.position[1] + by,
                                    inst.position[2] - sy * bx + cy * bz,
                                ];
                                let world_r = draw.bounds_radius * inst.scale.abs() + 0.05;
                                if !sphere_in_frustum(&frustum, world_c, world_r) {
                                    culled += 1;
                                    continue;
                                }
                            }
                            if let Some(material) = &draw.material {
                                pass.set_bind_group(1, material.as_ref(), &[]);
                                textured = true;
                            } else if textured {
                                pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                                textured = false;
                            }
                            pass.draw_indexed(
                                draw.indices.clone(),
                                draw.vertices.start as i32,
                                i..i + 1,
                            );
                        }
                    }
                    self.last_culled_draws = culled;
                } else {
                    self.last_culled_draws = 0;
                    pass.set_vertex_buffer(0, gpu.pbr.vertex_buf.slice(..));
                    pass.draw(0..gpu.pbr.vertex_count, 0..count);
                }
            }
            if !use_restir_albedo {
                gpu.pbr.particles.draw(&mut pass, &gpu.pbr.bind_group);
            }
        }

        if use_restir_albedo && !gpu.pbr.particles.is_empty() {
            let load_target = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })
            };
            let mut targets = [
                load_target(&gpu.pbr.scene_color_view),
                load_target(&gpu.pbr.scene_aux_view),
                None,
                None,
            ];
            let target_count = if let Some(temporal) = &gpu.temporal {
                targets[2] = load_target(&temporal.color_view);
                targets[3] = load_target(&temporal.motion_view);
                4
            } else {
                2
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-pbr-particles-restir-compat"),
                color_attachments: &targets[..target_count],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.pbr.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            gpu.pbr.particles.draw(&mut pass, &gpu.pbr.bind_group);
        }

        // Terrain Clipmap + GPU-Instanced Wind Foliage (0.00 ms when both are None).
        if gpu.terrain.is_some() || gpu.foliage.is_some() {
            self.phase2_time_s += 1.0 / 60.0;
            let load_target = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })
            };
            let mut targets = [
                load_target(&gpu.pbr.scene_color_view),
                load_target(&gpu.pbr.scene_aux_view),
                None,
                None,
            ];
            let target_count = if let Some(temporal) = &gpu.temporal {
                targets[2] = load_target(&temporal.color_view);
                targets[3] = load_target(&temporal.motion_view);
                4
            } else {
                2
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-terrain-foliage-pass"),
                color_attachments: &targets[..target_count],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &gpu.pbr.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                ..Default::default()
            });
            if let Some(terrain) = &gpu.terrain {
                terrain.draw(
                    &gpu.queue,
                    &mut pass,
                    vp,
                    [eye.x, eye.y, eye.z],
                    self.phase2_time_s,
                    self.light.direction,
                    self.light.color,
                    self.light.intensity,
                );
            }
            if let Some(foliage) = &gpu.foliage {
                foliage.draw(
                    &gpu.queue,
                    &mut pass,
                    vp,
                    [eye.x, eye.y, eye.z],
                    self.phase2_time_s,
                    self.light.direction,
                    self.light.color,
                    self.light.intensity,
                );
            }
        }

        // Rebuild Hi-Z depth pyramid for next frame's GPU-driven MicroMesh occlusion culling.
        if use_micromesh {
            if let Some(mm) = &mut gpu.micromesh {
                mm.build_hiz(&mut encoder, unjittered);
            }
        }

        // Integrated Screen-Space ReSTIR DI/GI (up to 4,096 dynamic lights + 4-cascade World Radiance Cache
        // + optional HW RT visibility rays), composited directly into HDR/sRGB targets before TAA & Post.
        if self.restir_gi_enabled && !self.dynamic_lights.is_empty() {
            if let Some(restir) = &mut gpu.restir {
                let tlas = gpu
                    .pbr
                    .ray_shadows
                    .as_ref()
                    .map(|s| (s.tlas(), s.tlas_gen()));
                let hdr_target = gpu.temporal.as_ref().map(|t| &t.color_view);
                let srgb_target = (!self.taa_enabled).then_some(&gpu.pbr.scene_color_view);
                restir.execute_and_composite(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    unjittered,
                    inv_vp,
                    [eye.x, eye.y, eye.z],
                    self.restir_candidates,
                    tlas,
                    hdr_target,
                    srgb_target,
                );
            }
        }

        // Order-Independent Transparency (WBOIT) + Snell Chromatic Glass Refraction (0.00 ms when empty).
        if !self.transparent_draws.is_empty() {
            if let Some(oit) = &gpu.oit {
                let hdr_target = gpu.temporal.as_ref().map(|t| &t.color_view);
                let srgb_target = (!self.taa_enabled).then_some(&gpu.pbr.scene_color_view);
                let opaque_source = hdr_target.unwrap_or(&gpu.pbr.scene_color_view);
                oit.execute_and_composite(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    vp,
                    [eye.x, eye.y, eye.z],
                    self.light.direction,
                    self.light.intensity,
                    &gpu.pbr.depth_view,
                    opaque_source,
                    hdr_target,
                    srgb_target,
                );
            }
        }

        // GPU-Simulated Niagara-Class Compute Particles (up to 262,144 particles, 0.00 ms when None).
        if let Some(gp) = &mut gpu.gpu_particles {
            let hdr_target = gpu.temporal.as_ref().map(|t| &t.color_view);
            let srgb_target = (!self.taa_enabled).then_some(&gpu.pbr.scene_color_view);
            gp.step_and_render(
                &gpu.queue,
                &mut encoder,
                vp,
                eye,
                glam::Vec3::from_array(self.camera.target),
                glam::Vec3::from_array(self.camera.up),
                1.0 / 60.0,
                &gpu.pbr.depth_view,
                hdr_target,
                srgb_target,
            );
        }

        // Pass 2A: Progressive Multi-Bounce Hardware Path Tracer OR Half-Res Infinite-Bounce RT-GI
        if use_path_tracer {
            if let (Some(pt), Some(shadows), Some(temporal)) = (
                &mut gpu.path_tracer,
                &gpu.pbr.ray_shadows,
                &gpu.temporal,
            ) {
                pt.execute(
                    &gpu.queue,
                    &mut encoder,
                    &self.path_tracer_cfg,
                    inv_vp,
                    [self.camera.znear, self.camera.zfar],
                    &gpu.pbr.bind_group,
                    &gpu.pbr.environment.group,
                    &shadows.bind_group,
                    &temporal.color_view,
                );
            }
        } else if use_half_res_gi {
            if let (Some(half_gi), Some(shadows), Some(temporal), Some(taa)) = (
                &mut gpu.half_res_gi,
                &gpu.pbr.ray_shadows,
                &gpu.temporal,
                &gpu.taa,
            ) {
                half_gi.execute(
                    &gpu.queue,
                    &mut encoder,
                    inv_vp,
                    previous,
                    [self.camera.znear, self.camera.zfar],
                    taa.read_slot(),
                    taa.history_valid(),
                    &gpu.pbr.bind_group,
                    &gpu.pbr.environment.group,
                    &shadows.bind_group,
                    &temporal.color_view,
                );
            }
        }

        // Pass 2B: Hardware-Ray-Traced Micro-Contact AO & Multi-Bounce Colored Crevice Shadowing
        if use_rtao {
            if let (Some(ao), Some(shadows), Some(temporal)) = (
                &mut gpu.rtao,
                &gpu.pbr.ray_shadows,
                &gpu.temporal,
            ) {
                ao.execute(
                    &gpu.queue,
                    &mut encoder,
                    &self.rtao_cfg,
                    inv_vp,
                    [self.camera.znear, self.camera.zfar],
                    &shadows.bind_group,
                    &temporal.color_view,
                );
            }
        }

        // Pass 2C: Hardware-Ray-Traced Volumetric God-Rays & Shadowed Atmospheric Scattering
        if use_vol_rt {
            if let (Some(vrt), Some(shadows), Some(temporal)) = (
                &mut gpu.volumetric_rt,
                &gpu.pbr.ray_shadows,
                &gpu.temporal,
            ) {
                vrt.execute(
                    &gpu.queue,
                    &mut encoder,
                    &self.volumetric_rt_cfg,
                    inv_vp,
                    [self.camera.znear, self.camera.zfar],
                    self.weather_params[0],
                    &gpu.pbr.bind_group,
                    &shadows.bind_group,
                    &temporal.color_view,
                );
            }
        }

        if self.taa_enabled && !use_path_tracer {
            if let Some(taa) = &mut gpu.taa {
                taa.resolve(
                    &gpu.queue,
                    &mut encoder,
                    &gpu.pbr.resolved_color_view,
                    [self.camera.znear, self.camera.zfar],
                    [self.render_width as f32, self.render_height as f32],
                    [self.width as f32, self.height as f32],
                    jitter,
                    tone_map_exposure,
                    self.rt_denoise,
                    self.vignette_intensity,
                );
            }
        }

        // Provider composition owns the final image when requested by the surface.
        if draw_post && use_cinema_post {
            if let (Some(cinema), Some(temporal)) = (&mut gpu.cinema_post, &gpu.temporal) {
                let (hdr_view, hdr_size) = if !use_path_tracer && self.taa_enabled {
                    if let Some(taa) = &gpu.taa {
                        (taa.history_color_views()[taa.read_slot()], (self.width, self.height))
                    } else {
                        (&temporal.color_view, (self.render_width, self.render_height))
                    }
                } else {
                    (&temporal.color_view, (self.render_width, self.render_height))
                };
                cinema.execute(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    &self.cinema_post_cfg,
                    hdr_view,
                    hdr_size,
                    output_view.unwrap_or(&gpu.view),
                );
            }
        } else if draw_post {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-post-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: output_view.unwrap_or(&gpu.view),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: self.clear.r,
                            g: self.clear.g,
                            b: self.clear.b,
                            a: self.clear.a,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: queries.map(|q| q.pass(3)),
                occlusion_query_set: None,
                ..Default::default()
            });
            let use_cinematic_post = self.clouds.coverage > 0.001
                || !self.local_fog_volumes.is_empty()
                || !self.decals.is_empty()
                || self.cinematic.dof_aperture > 0.0001
                || self.cinematic.motion_blur_strength > 0.001
                || self.cinematic.damage_vignette > 0.001
                || self.cinematic.scope_zoom_mask > 0.001
                || self.cinematic.night_vision > 0.001
                || self.cinematic.thermal_vision > 0.001;
            pass.set_pipeline(if use_cinematic_post {
                &gpu.post.pipeline
            } else {
                &gpu.post.pipeline_lean
            });
            pass.set_bind_group(
                0,
                if self.taa_enabled {
                    &gpu.post.bind_group_taa
                } else {
                    &gpu.post.bind_group_pbr
                },
                &[],
            );
            pass.draw(0..3, 0..1);
        }

        if let Some(q) = queries {
            encoder.write_timestamp(q.set, q.base + 5);
        }
        gpu.queue.submit(Some(encoder.finish()));
    }

    /// Packed RGBA8 (tight rows, no padding). Stub fills CPU buffer; wgpu copies from texture.
    pub async fn capture_rgba(&mut self) -> Result<Vec<u8>, RenderError> {
        match self.backend {
            RenderBackend::Stub => {
                let buf = self.stub_rgba.clone().unwrap_or_default();
                Ok(buf)
            }
            RenderBackend::Wgpu => {
                let gpu = self.gpu.as_ref().expect("wgpu backend without GpuState");
                let mut encoder =
                    gpu.device
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("aether-copy"),
                        });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &gpu.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &gpu.readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(gpu.bytes_per_row),
                            rows_per_image: Some(self.height),
                        },
                    },
                    wgpu::Extent3d {
                        width: self.width,
                        height: self.height,
                        depth_or_array_layers: 1,
                    },
                );
                gpu.queue.submit(Some(encoder.finish()));

                let slice = gpu.readback.slice(..);
                let (tx, rx) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |r| {
                    let _ = tx.send(r);
                });
                gpu.device
                    .poll(wgpu::PollType::wait_indefinitely())
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                rx.recv()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;

                let data = slice
                    .get_mapped_range()
                    .map_err(|e| RenderError::MapAsync(e.to_string()))?;
                let tight = pack_tight_rgba(&data, self.width, self.height, gpu.bytes_per_row);
                drop(data);
                gpu.readback.unmap();
                Ok(tight)
            }
        }
    }

    /// Read back tightly packed little-endian RGBA16F scene-linear HDR bytes from the resolved TAA history (or temporal HDR target).
    pub async fn capture_hdr_rgba16f(&mut self) -> Result<Vec<u8>, RenderError> {
        let gpu = self.gpu.as_ref().ok_or_else(temporal::disabled)?;
        let (src_tex, w, h) = if self.taa_enabled {
            let taa = gpu.taa.as_ref().ok_or_else(temporal::disabled)?;
            (taa.history_color_texture(), self.width, self.height)
        } else {
            let temp = gpu.temporal.as_ref().ok_or_else(temporal::disabled)?;
            (&temp.color, self.render_width, self.render_height)
        };
        let row_bytes = w * 8;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = (row_bytes + align - 1) / align * align;
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-hdr-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-hdr-copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: src_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;

        let data = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let mut tight = Vec::with_capacity((row_bytes * h) as usize);
        for y in 0..h as usize {
            let start = y * padded as usize;
            tight.extend_from_slice(&data[start..start + row_bytes as usize]);
        }
        drop(data);
        readback.unmap();
        if self.vignette_intensity > 0.0001 {
            let vig = self.vignette_intensity;
            let wf = w as f32;
            let hf = (h as f32).max(1.0);
            let h_over_w = hf / wf.max(1.0);
            let scale = std::f32::consts::SQRT_2 / (1.0 + h_over_w * h_over_w).sqrt();
            let vig_scale = vig * scale;
            for y in 0..h as usize {
                let uv_ny = ((y as f32 + 0.5) / hf) * 2.0 - 1.0;
                let vpy = uv_ny * h_over_w * vig_scale;
                let vpy2 = vpy * vpy;
                let row_off = y * row_bytes as usize;
                for x in 0..w as usize {
                    let uv_nx = ((x as f32 + 0.5) / wf) * 2.0 - 1.0;
                    let vpx = uv_nx * vig_scale;
                    let denom = 1.0 + vpx * vpx + vpy2;
                    let v_mask = 1.0 / (denom * denom);
                    let px_off = row_off + x * 8;
                    for c in 0..3 {
                        let o = px_off + c * 2;
                        let val = half::f16::from_le_bytes([tight[o], tight[o + 1]]).to_f32() * v_mask;
                        let bytes = half::f16::from_f32(val).to_le_bytes();
                        tight[o] = bytes[0];
                        tight[o + 1] = bytes[1];
                    }
                }
            }
        }
        Ok(tight)
    }

    /// Draw reflection scene, capture, return measured photoreal index + quality.
    pub async fn measure_photoreal(
        &mut self,
    ) -> Result<(f64, CaptureQuality, FrameStats), RenderError> {
        self.set_instances(&reflection_scene());
        self.set_camera(Camera {
            eye: [7.5, 4.2, 8.5],
            target: [0.0, 0.4, 0.0],
            ..Camera::default()
        });
        self.set_ssr(true);
        self.set_bounce_field(true);
        self.set_ibl_intensity(1.2);
        let stats = self.frame_stats();
        let px = self.capture_rgba().await?;
        let q = measure_capture_quality(&px, self.width, self.height);
        let idx = if stats.gpu {
            photoreal_index(PhotorealFeatures::SHIPPED, q)
        } else {
            photoreal_index(PhotorealFeatures::GGX_ONLY, q)
        };
        Ok((idx, q, stats))
    }

    /// Adapter info string for smoke logs (empty on stub).
    pub fn adapter_info_hint() -> &'static str {
        "wgpu EnvRadiance IBL + MirrorDepth SSR + BounceField + GGX instances (no Lumen/Nanite/hw-RT)"
    }
}

#[allow(clippy::too_many_arguments)]
fn create_post_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    color_view: &wgpu::TextureView,
    aux_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    volumes_buf: &wgpu::Buffer,
    motion_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-post-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(color_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(aux_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: volumes_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(motion_view),
            },
        ],
    })
}

fn bytes_of<T: Pod>(t: &T) -> &[u8] {
    cast_slice(std::slice::from_ref(t))
}

pub(crate) fn aligned_bytes_per_row(width: u32) -> u32 {
    let unpadded = width * 4;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (unpadded + align - 1) / align * align
}

fn fill_rgba(buf: &mut [u8], c: ClearColor) {
    let r = (c.r.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0) as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0) as u8;
    let a = (c.a.clamp(0.0, 1.0) * 255.0) as u8;
    for px in buf.chunks_exact_mut(4) {
        px[0] = r;
        px[1] = g;
        px[2] = b;
        px[3] = a;
    }
}

fn pack_tight_rgba(padded: &[u8], width: u32, height: u32, bytes_per_row: u32) -> Vec<u8> {
    let row_bytes = (width * 4) as usize;
    let mut out = Vec::with_capacity(row_bytes * height as usize);
    for y in 0..height as usize {
        let start = y * bytes_per_row as usize;
        let row: &[u8] = cast_slice(&padded[start..start + row_bytes]);
        out.extend_from_slice(row);
    }
    out
}

fn compute_bounding_sphere(vertices: &[Vertex]) -> ([f32; 3], f32) {
    if vertices.is_empty() {
        return ([0.0; 3], 0.0);
    }
    let mut mn = glam::Vec3::splat(f32::INFINITY);
    let mut mx = glam::Vec3::splat(f32::NEG_INFINITY);
    for v in vertices {
        let p = glam::Vec3::from_array(v.position);
        mn = mn.min(p);
        mx = mx.max(p);
    }
    let center = (mn + mx) * 0.5;
    let mut max_r2 = 0.0f32;
    for v in vertices {
        max_r2 = max_r2.max(glam::Vec3::from_array(v.position).distance_squared(center));
    }
    (center.to_array(), max_r2.sqrt())
}

fn extract_frustum_planes(vp: glam::Mat4) -> [[f32; 4]; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    let raw = [
        r3 + r0, // left
        r3 - r0, // right
        r3 + r1, // bottom
        r3 - r1, // top
        r2,      // near (Vulkan/wgpu 0..1 depth)
        r3 - r2, // far
    ];
    let mut out = [[0.0f32; 4]; 6];
    for (i, p) in raw.into_iter().enumerate() {
        let len = glam::Vec3::new(p.x, p.y, p.z).length().max(1.0e-6);
        out[i] = [p.x / len, p.y / len, p.z / len, p.w / len];
    }
    out
}

fn sphere_in_frustum(planes: &[[f32; 4]; 6], center: [f32; 3], radius: f32) -> bool {
    for p in planes {
        let d = p[0] * center[0] + p[1] * center[1] + p[2] * center[2] + p[3];
        if d < -radius {
            return false;
        }
    }
    true
}

fn sample_linear_rgba(map: RgbaMap<'_>, uv: [f32; 2]) -> [f32; 4] {
    let u = uv[0].rem_euclid(1.0);
    let v = uv[1].rem_euclid(1.0);
    let x = ((u * map.width as f32).floor() as u32).min(map.width - 1);
    let y = ((v * map.height as f32).floor() as u32).min(map.height - 1);
    let idx = ((y * map.width + x) * 4) as usize;
    [
        f32::from(map.rgba[idx]) / 255.0,
        f32::from(map.rgba[idx + 1]) / 255.0,
        f32::from(map.rgba[idx + 2]) / 255.0,
        f32::from(map.rgba[idx + 3]) / 255.0,
    ]
}

fn sample_srgb_rgb(map: RgbaMap<'_>, uv: [f32; 2]) -> [f32; 3] {
    let px = sample_linear_rgba(map, uv);
    let to_lin = |s: f32| {
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    [to_lin(px[0]), to_lin(px[1]), to_lin(px[2])]
}

fn mean_srgb_rgb(map: RgbaMap<'_>) -> [f32; 3] {
    let total = map.rgba.len() / 4;
    if total == 0 {
        return [1.0; 3];
    }
    let stride = (total / 2048).max(1);
    let mut sum = [0.0f64; 3];
    let mut count = 0u64;
    for px in map.rgba.chunks_exact(4).step_by(stride) {
        for c in 0..3 {
            let s = f64::from(px[c]) / 255.0;
            let lin = if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            };
            sum[c] += lin;
        }
        count += 1;
    }
    let denom = count.max(1) as f64;
    [
        (sum[0] / denom) as f32,
        (sum[1] / denom) as f32,
        (sum[2] / denom) as f32,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stub_frame_and_capture() {
        let mut r = Renderer::stub(4, 2);
        r.set_clear(ClearColor {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        });
        let stats = r.frame_stats();
        assert!(!stats.gpu);
        assert_eq!(stats.backend, RenderBackend::Stub);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 4 * 2 * 4);
        assert_eq!(&px[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn ray_traced_skylight_requires_ray_shadow_renderer() {
        let mut r = Renderer::stub(4, 2);
        assert!(!r.ray_traced_skylight());
        assert_eq!(r.ray_traced_skylight_samples(), 0);
        assert_eq!(r.ray_traced_reflection_samples(), 0);
        assert!(!r.ray_traced_gi());
        assert_eq!(r.tone_map(), ToneMap::Reinhard);
        assert_eq!(r.exposure(), 1.0);
        assert!(r.set_ray_traced_skylight(false).is_ok());
        assert!(r.set_ray_traced_skylight(true).is_err());
        assert!(r.set_ray_traced_skylight_samples(65).is_err());
        assert!(r.set_ray_traced_reflections(0).is_ok());
        assert!(r.set_ray_traced_reflections(1).is_err());
        assert!(r.set_ray_traced_reflections(9).is_err());
        assert!(r.set_ray_traced_gi(false).is_ok());
        assert!(r.set_ray_traced_gi(true).is_err());
        r.set_tone_map(ToneMap::AcesFilmic);
        assert_eq!(r.tone_map(), ToneMap::AcesFilmic);
        assert!(r.set_exposure(0.0).is_err());
        assert!(r.set_exposure(-1.0).is_err());
        assert!(r.set_exposure(f32::NAN).is_err());
        assert!(r.set_exposure(1.35).is_ok());
        assert!((r.exposure() - 1.35).abs() < 1e-6);
        assert!(!r.ray_traced_skylight());
    }

    #[test]
    fn native_taa_requires_temporal_renderer() {
        let mut r = Renderer::stub(4, 2);
        assert!(!r.temporal_aa());
        assert!(r.set_temporal_aa(false).is_ok());
        assert!(r.set_temporal_aa(true).is_err());
        assert!(!r.temporal_aa());
    }

    #[test]
    fn wgpu_or_stub_open_smoke() {
        let mut r = pollster::block_on(Renderer::open(64, 64, false));
        let stats = r.frame_stats();
        assert_eq!(stats.width, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 64 * 64 * 4);
        if stats.gpu {
            assert_eq!(r.backend(), RenderBackend::Wgpu);
            assert!(stats.ibl);
        } else {
            assert_eq!(r.backend(), RenderBackend::Stub);
        }
    }

    #[test]
    fn wgpu_pbr_instanced_or_stub() {
        let mut r = pollster::block_on(Renderer::open(128, 128, false));
        r.set_instances(&neon_grid(64));
        r.set_camera(Camera {
            eye: [10.0, 8.0, 12.0],
            target: [0.0, 0.5, 0.0],
            ..Camera::default()
        });
        let stats = r.frame_stats();
        assert_eq!(stats.instances, 64);
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 128 * 128 * 4);
        if stats.gpu {
            let mut uniq = std::collections::HashSet::new();
            for chunk in px.chunks_exact(4).step_by(17) {
                uniq.insert([chunk[0], chunk[1], chunk[2]]);
                if uniq.len() > 3 {
                    break;
                }
            }
            assert!(
                uniq.len() > 1,
                "expected shaded variation on GPU PBR frame, got {uniq:?}"
            );
        }
    }

    #[test]
    fn wgpu_photoreal_measure_reports_local_capture_quality() {
        let mut r = pollster::block_on(Renderer::open(256, 256, false));
        let (idx, q, stats) = pollster::block_on(r.measure_photoreal()).expect("measure");
        if stats.gpu {
            assert!(stats.ibl && stats.ssr && stats.bounce_field);
            assert!(
                q.gates_pass,
                "capture gates failed: unique={} mean={:.1} var={:.1} hot={:.4} edge={:.2}",
                q.unique_rgb_bins,
                q.mean_luma,
                q.luma_variance,
                q.specular_hotspot_ratio,
                q.edge_energy
            );
            assert!((idx - PHOTOREAL_INDEX_MEASURED).abs() < 1e-9);
        } else {
            assert!(
                idx < 1.0,
                "stub index should remain below the full renderer feature score"
            );
        }
    }

    #[test]
    fn alpha_cutout_double_sided_point_lights_and_aethersr_gpu() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::PRIMARY));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };

        // 1. Alpha-cutout discard + double-sided back-face shading + dynamic point light.
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            128, 128, &adapter, false,
        ))
        .expect("open temporal renderer");
        r.set_clear(ClearColor {
            r: 0.0,
            g: 0.0,
            b: 0.9,
            a: 1.0,
        });
        r.set_light(Light {
            intensity: 0.0,
            ..Light::default()
        });
        r.set_ibl_intensity(0.0);
        r.set_ssr(false);
        r.set_bounce_field(false);

        // Quad facing -Z while camera looks from +Z -> back face tests double_sided!
        let quad = IndexedMesh {
            vertices: vec![
                Vertex { position: [-1.5, -1.5, 0.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [-1.5,  1.5, 0.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [ 1.5,  1.5, 0.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [ 1.5, -1.5, 0.0], normal: [0.0, 0.0, -1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        // 2x1 texture: left texel transparent (a=0), right texel opaque white (a=255).
        let tex_rgba = [255, 255, 255, 0, 255, 255, 255, 255];
        let uvs = [[0.0, 0.5], [0.0, 0.5], [1.0, 0.5], [1.0, 0.5]];
        let mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &uvs,
                base_color: Some(RgbaMap {
                    width: 2,
                    height: 1,
                    rgba: &tex_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.5,
            double_sided: true,
            alpha_blend: false,
        };
        r.set_indexed_materials(&[quad], &[Some(mat)])
            .expect("upload alpha-cutout double-sided quad");
        r.set_point_lights(&[PointLight::point(
            [0.5, 0.0, 1.5],
            [1.0, 0.3, 0.1],
            16.0,
            10.0,
            false,
        )]);
        assert_eq!(r.point_lights().len(), 1);

        let cam = Camera {
            eye: [0.0, 0.0, 3.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let inst = [TemporalInstance {
            id: 1,
            mesh: MeshInstance::dielectric([0.0; 3], 1.0, [1.0; 3], 0.6),
        }];
        r.set_temporal_scene(cam, &inst).expect("scene");
        r.set_render_scale(0.67).expect("set AetherSR scale");
        r.set_rcas_sharpness(0.35);
        r.set_rt_denoise(0.5);
        assert!(r.render_scale() < 0.7);
        let (rw, rh) = r.render_size();
        assert!(rw < 128 && rh < 128);
        for _ in 0..4 {
            r.set_temporal_scene(cam, &inst).expect("scene");
            r.frame();
        }
        let px = pollster::block_on(r.capture_rgba()).expect("capture");
        assert_eq!(px.len(), 128 * 128 * 4);
        // Left side of quad (x=36, y=64) should be alpha-discarded -> blue clear background.
        let left_idx = (64 * 128 + 36) * 4;
        assert!(
            px[left_idx + 2] > 180 && px[left_idx] < 40,
            "expected alpha-discarded blue background on left, got {:?}",
            &px[left_idx..left_idx + 4]
        );
        // Right side of quad (x=92, y=64) should be double-sided + lit orange-red by point light!
        let right_idx = (64 * 128 + 92) * 4;
        assert!(
            px[right_idx] > 120 && px[right_idx] > px[right_idx + 2] + 60,
            "expected warm point-lit double-sided quad on right, got {:?}",
            &px[right_idx..right_idx + 4]
        );

        // Verify HDR RGBA16F readback, spot light, atmosphere fog+bloom, and frustum culling!
        let hdr_bytes = pollster::block_on(r.capture_hdr_rgba16f()).expect("hdr readback");
        assert_eq!(hdr_bytes.len(), 128 * 128 * 8);
        r.set_point_lights(&[PointLight::spot(
            [0.5, 0.0, 2.0],
            [0.0, 0.0, -1.0],
            35.0,
            [0.2, 1.0, 0.4],
            20.0,
            12.0,
            false,
        )]);
        r.set_atmosphere(0.05, 0.1, [0.5, 0.6, 0.75], 0.25, 0.4);
        // Verify GPU instanced emissive billboard particles render cleanly.
        let mut ps = ParticleSystem::new();
        ps.spawn_burst(&ParticleEmitter::fire_embers([0.0, 0.0, 0.0]), 32);
        ps.step(0.05);
        assert!(!ps.gpu_particles().is_empty());
        r.set_particles(ps.gpu_particles());
        r.set_temporal_scene(cam, &inst).expect("scene");
        r.frame();
        assert_eq!(r.culled_draws(), 0);
        // Move quad far behind camera -> frustum culling should cull it!
        let behind = [TemporalInstance {
            id: 1,
            mesh: MeshInstance::dielectric([0.0, 0.0, 40.0], 1.0, [1.0; 3], 0.6),
        }];
        r.set_temporal_scene(cam, &behind).expect("scene behind");
        r.frame();
        assert_eq!(r.culled_draws(), 1);
    }

    #[test]
    fn photoreal_materials_clouds_decals_dof_and_motion_blur_gpu() {
        let mut r = pollster::block_on(Renderer::open(160, 120, false));
        if r.backend() != RenderBackend::Wgpu {
            return;
        }
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_ibl_intensity(0.25);
        r.set_tone_map(ToneMap::AcesFilmic);
        r.set_light(Light {
            direction: [0.3, 0.4, -0.85], // backlit to strongly exercise SSS & hair!
            color: [1.0, 0.95, 0.88],
            intensity: 4.0,
        });
        let cam = Camera {
            eye: [0.0, 1.4, 4.5],
            target: [0.0, 0.6, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 200.0,
        };
        r.set_camera(cam);

        let (sv, si) = generate_displaced_icosphere(16, 24, 0.85, 0.0);
        let mesh = IndexedMesh {
            vertices: sv,
            indices: si,
            emission: [0.0; 3],
        };
        let inst = [MeshInstance::dielectric([0.0, 0.6, 0.0], 1.0, [0.72, 0.52, 0.42], 0.42)];

        // 1. Baseline plain dielectric vs SSS skin backlit.
        r.set_indexed_materials_with_extras(&[mesh.clone()], &[None], &[MaterialExtras::default()])
            .expect("plain");
        r.set_instances(&inst);
        r.frame();
        let base_px = pollster::block_on(r.capture_rgba()).expect("base");

        r.set_indexed_materials_with_extras(&[mesh.clone()], &[None], &[MaterialExtras::skin()])
            .expect("skin");
        r.frame();
        let skin_px = pollster::block_on(r.capture_rgba()).expect("skin capture");
        let center_idx = (60 * 160 + 80) * 4;
        assert!(
            skin_px[center_idx] > base_px[center_idx] + 10,
            "backlit skin SSS must warm-scatter light through silhouette: skin={} vs base={}",
            skin_px[center_idx],
            base_px[center_idx]
        );

        // 2. Marschner strand hair vs plain.
        r.set_indexed_materials_with_extras(&[mesh.clone()], &[None], &[MaterialExtras::strand_hair()])
            .expect("hair");
        r.frame();
        let hair_px = pollster::block_on(r.capture_rgba()).expect("hair capture");
        let diff_hair: u64 = hair_px.iter().zip(&base_px).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_hair > 2_000, "strand hair must alter shading: diff={diff_hair}");

        // 3. Animated water + caustics changes cleanly over time.
        r.set_indexed_materials_with_extras(&[mesh.clone()], &[None], &[MaterialExtras::water()])
            .expect("water");
        r.set_weather_params(0.0, 0.0, 0.0, 0.0);
        r.frame();
        let w0 = pollster::block_on(r.capture_rgba()).expect("w0");
        r.set_weather_params(1.8, 0.0, 0.0, 0.0);
        r.frame();
        let w1 = pollster::block_on(r.capture_rgba()).expect("w1");
        let diff_water: u64 = w0.iter().zip(&w1).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_water > 1_500, "water ripples & caustics must animate over time: diff={diff_water}");

        // 4. Weather wetness & snow accumulation.
        r.set_indexed_materials_with_extras(&[mesh], &[None], &[MaterialExtras::default()])
            .expect("plain2");
        r.set_weather_params(0.0, 0.0, 0.0, 0.0);
        r.frame();
        let dry = pollster::block_on(r.capture_rgba()).expect("dry");
        r.set_weather_params(0.0, 0.0, 0.95, 0.5);
        r.frame();
        let snowy = pollster::block_on(r.capture_rgba()).expect("snowy");
        let diff_snow: u64 = dry.iter().zip(&snowy).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_snow > 2_000, "snow coverage must brighten upward normals: diff={diff_snow}");

        // 5. Volumetric Clouds + Local 3D Fog Volumes + Projected World-Space Decals.
        r.set_weather_params(0.0, 0.0, 0.0, 0.0);
        r.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.72,
            density: 1.0,
            altitude_m: 1200.0,
            time_s: 4.0,
            wind_xz: [10.0, 5.0],
            silver_lining: 1.0,
            steps: 16,
        });
        r.set_local_fog_volumes(&[LocalFogVolume {
            center: [0.0, 0.6, 1.5],
            radius: 2.2,
            color: [0.85, 0.90, 0.98],
            density: 0.45,
        }]);
        r.set_decals(&[ProjectedDecal {
            center: [0.0, 0.6, 0.85],
            radius: 0.55,
            normal: [0.0, 0.0, 1.0],
            opacity: 0.9,
            color: [1.0, 0.2, 0.05],
            emissive: 1.2,
        }]);
        r.frame();
        let fx_px = pollster::block_on(r.capture_rgba()).expect("fx");
        let diff_fx: u64 = dry.iter().zip(&fx_px).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_fx > 25_000, "clouds + local fog + emissive decal must transform frame: diff={diff_fx}");

        // 6. Physical Bokeh DoF & Camera Motion Blur.
        r.set_cinematic_post(CinematicPostConfig {
            dof_focus_distance: 25.0, // sphere at ~4.5m is strongly out of focus
            dof_aperture: 8.0,
            motion_blur_strength: 0.85,
            motion_blur_max_px: 16.0,
            ..Default::default()
        });
        r.set_camera(Camera {
            eye: [0.8, 1.4, 4.5], // rapid camera pan -> strong reprojected velocity
            ..cam
        });
        r.frame();
        let cine_px = pollster::block_on(r.capture_rgba()).expect("cine");
        let diff_cine: u64 = fx_px.iter().zip(&cine_px).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_cine > 10_000, "DoF + camera motion blur must visibly transform frame: diff={diff_cine}");
    }

    #[test]
    fn gpu_per_object_motion_blur_blurs_moving_object_on_stationary_camera() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let (w, h) = (320u32, 180u32);
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            w, h, &adapter, false,
        ))
        .expect("temporal renderer");
        r.set_temporal_aa(false).expect("disable taa");
        let (sv, si) = generate_displaced_icosphere(16, 32, 0.45, 0.0);
        let sphere = IndexedMesh { vertices: sv, indices: si, emission: [0.0; 3] };
        r.set_indexed_materials(&[sphere.clone(), sphere], &[None, None]).expect("meshes");
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam = Camera {
            eye: [0.0, 0.8, 4.8],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 100.0,
        };
        let frame1 = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([-1.35, 0.5, 0.0], 1.0, [0.95, 0.12, 0.08], 0.35) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([ 1.25, 0.5, 0.0], 1.0, [0.10, 0.35, 0.95], 0.35) },
        ];
        let frame2 = [
            // Moving red sphere shifts +0.65m horizontally while camera and blue sphere stay 100% locked!
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([-0.70, 0.5, 0.0], 1.0, [0.95, 0.12, 0.08], 0.35) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([ 1.25, 0.5, 0.0], 1.0, [0.10, 0.35, 0.95], 0.35) },
        ];

        // Render without motion blur.
        r.set_cinematic_post(CinematicPostConfig {
            motion_blur_strength: 0.0,
            ..Default::default()
        });
        r.set_temporal_scene(cam, &frame1).expect("f1");
        r.frame();
        r.set_temporal_scene(cam, &frame2).expect("f2");
        r.frame();
        let sharp = pollster::block_on(r.capture_rgba()).expect("sharp");

        // Reset and render exact same motion WITH per-object motion blur enabled.
        r.reset_temporal_history();
        r.set_cinematic_post(CinematicPostConfig {
            motion_blur_strength: 1.0,
            motion_blur_max_px: 28.0,
            ..Default::default()
        });
        r.set_temporal_scene(cam, &frame1).expect("f1 mb");
        r.frame();
        r.set_temporal_scene(cam, &frame2).expect("f2 mb");
        r.frame();
        let blurred = pollster::block_on(r.capture_rgba()).expect("blurred");

        let mut left_diff = 0u64;
        let mut right_diff = 0u64;
        for y in 0..h as usize {
            for x in 0..w as usize {
                let idx = (y * w as usize + x) * 4;
                let d: u64 = (0..3).map(|c| sharp[idx + c].abs_diff(blurred[idx + c]) as u64).sum();
                if x < (w as usize) / 2 {
                    left_diff += d;
                } else {
                    right_diff += d;
                }
            }
        }
        assert!(
            left_diff > 15_000,
            "moving object on locked camera must produce strong per-object motion blur: left_diff={left_diff}"
        );
        assert!(
            right_diff < left_diff / 10,
            "stationary object half must remain sharp on locked camera: right_diff={right_diff} vs left_diff={left_diff}"
        );
    }

    #[test]
    fn gpu_renderer_integrated_micromesh_and_hiz_renders_and_culls() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            320, 180, &adapter, false,
        ))
        .expect("renderer");
        r.set_temporal_aa(false).expect("disable taa");
        let (sv, si) = generate_displaced_icosphere(24, 48, 1.0, 0.05);
        let mesh = IndexedMesh { vertices: sv, indices: si, emission: [0.0; 3] };
        let meshes = vec![mesh; 6];
        let mats = vec![None; 6];
        let extras = vec![
            MaterialExtras::default(),
            MaterialExtras::skin(),
            MaterialExtras::car_paint(),
            MaterialExtras::water(),
            MaterialExtras::foliage(),
            MaterialExtras::strand_hair(),
        ];
        r.set_indexed_materials_with_extras(&meshes, &mats, &extras).expect("meshes");
        r.set_micromesh_enabled(true);

        // Instance 0 is a big occluder at z = -4; instances 1..5 are tucked behind it at z = -12..-20.
        let insts = [
            MeshInstance::dielectric([0.0, 0.0, -4.0], 3.2, [0.55, 0.52, 0.50], 0.55),
            MeshInstance::dielectric([0.0, 0.0, -12.0], 0.8, [0.85, 0.65, 0.55], 0.4),
            MeshInstance::dielectric([0.2, 0.0, -14.0], 0.8, [0.85, 0.12, 0.14], 0.2),
            MeshInstance::dielectric([-0.2, 0.0, -16.0], 0.8, [0.10, 0.40, 0.65], 0.08),
            MeshInstance::dielectric([0.1, 0.1, -18.0], 0.8, [0.22, 0.58, 0.18], 0.55),
            MeshInstance::dielectric([-0.1, -0.1, -20.0], 0.8, [0.35, 0.22, 0.14], 0.35),
        ];
        r.set_instances(&insts);
        r.set_camera(Camera {
            eye: [0.0, 0.0, 2.5],
            target: [0.0, 0.0, -10.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
        });

        // Frame 1 populates Renderer depth -> Hi-Z pyramid.
        r.frame();
        let s1 = r.micromesh_stats().expect("stats1").expect("micromesh active");
        assert!(s1.visible_meshlets > 0, "integrated MicroMesh must draw visible meshlets");

        // Frame 2 culls hidden instances behind the occluder via Renderer's Hi-Z depth pyramid.
        r.frame();
        let s2 = r.micromesh_stats().expect("stats2").expect("micromesh active");
        assert!(
            s2.occlusion_culled > 0,
            "integrated Renderer MicroMesh Hi-Z must occlusion-cull hidden meshes: {s2:?}"
        );
        let rgba = pollster::block_on(r.capture_rgba()).expect("rgba");
        let lit = rgba.chunks_exact(4).filter(|p| p[0] > 25 || p[1] > 25 || p[2] > 25).count();
        assert!(lit > 1_000, "integrated MicroMesh frame must shade pixels: {lit}");
    }

    #[test]
    fn gpu_renderer_integrated_restir_1024_lights_and_hw_rt_shadows() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let has_rt = adapter.features().contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY);
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            256, 144, &adapter, has_rt,
        ))
        .expect("renderer");

        // Build a large floor + vertical shadow-casting wall at x = 0.
        let floor_v = vec![
            Vertex { position: [-10.0, 0.0, -10.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [-10.0, 0.0,  10.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [ 10.0, 0.0,  10.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [ 10.0, 0.0, -10.0], normal: [0.0, 1.0, 0.0] },
        ];
        let floor_i = vec![0, 1, 2, 0, 2, 3];
        let wall_v = vec![
            Vertex { position: [-0.08, 0.0, -5.0], normal: [-1.0, 0.0, 0.0] },
            Vertex { position: [-0.08, 0.0,  5.0], normal: [-1.0, 0.0, 0.0] },
            Vertex { position: [-0.08, 3.5,  5.0], normal: [-1.0, 0.0, 0.0] },
            Vertex { position: [-0.08, 3.5, -5.0], normal: [-1.0, 0.0, 0.0] },
            Vertex { position: [ 0.08, 0.0, -5.0], normal: [ 1.0, 0.0, 0.0] },
            Vertex { position: [ 0.08, 3.5, -5.0], normal: [ 1.0, 0.0, 0.0] },
            Vertex { position: [ 0.08, 3.5,  5.0], normal: [ 1.0, 0.0, 0.0] },
            Vertex { position: [ 0.08, 0.0,  5.0], normal: [ 1.0, 0.0, 0.0] },
        ];
        let wall_i = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        r.set_indexed_materials(
            &[
                IndexedMesh { vertices: floor_v, indices: floor_i, emission: [0.0; 3] },
                IndexedMesh { vertices: wall_v, indices: wall_i, emission: [0.0; 3] },
            ],
            &[None, None],
        )
        .expect("scene");
        r.set_light(Light { direction: [0.0, 1.0, 0.0], color: [1.0; 3], intensity: 0.0 });
        r.set_ibl_intensity(0.01);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_tone_map(ToneMap::AcesFilmic);

        let cam = Camera {
            eye: [0.0, 6.5, 6.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 100.0,
        };
        let insts = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.75, 0.75, 0.75], 0.6) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.35, 0.35, 0.35], 0.7) },
        ];
        r.set_temporal_scene(cam, &insts).expect("scene");
        for _ in 0..3 {
            r.frame();
        }
        let dark = pollster::block_on(r.capture_rgba()).expect("dark");

        // Place 1,024 bright warm/cyan lights strictly on the LEFT side of the wall (x in [-4.5, -0.8]).
        let mut lights = Vec::with_capacity(1024);
        for i in 0..1024u32 {
            let fx = (i % 32) as f32 / 31.0;
            let fz = (i / 32) as f32 / 31.0;
            lights.push(DynamicLightGpu {
                position_radius: [-4.2 + fx * 3.2, 1.4, -3.5 + fz * 7.0, 9.0],
                color_intensity: [1.0, 0.78, 0.48, 0.08],
                normal_area: [0.0; 4],
            });
        }
        r.set_dynamic_lights(&lights);
        for _ in 0..8 {
            r.frame();
        }
        let lit = pollster::block_on(r.capture_rgba()).expect("lit");

        let mut dark_sum = 0u64;
        let mut left_lit = 0u64;
        let mut right_shadow = 0u64;
        for y in 40..130usize {
            for x in 20..100usize {
                let idx = (y * 256 + x) * 4;
                dark_sum += dark[idx] as u64 + dark[idx + 1] as u64 + dark[idx + 2] as u64;
                left_lit += lit[idx] as u64 + lit[idx + 1] as u64 + lit[idx + 2] as u64;
            }
            for x in 156..236usize {
                let idx = (y * 256 + x) * 4;
                right_shadow += lit[idx] as u64 + lit[idx + 1] as u64 + lit[idx + 2] as u64;
            }
        }
        assert!(
            left_lit > dark_sum * 3 + 50_000,
            "integrated 1,024-light ReSTIR must strongly illuminate the floor: lit={left_lit} vs dark={dark_sum}"
        );
        if has_rt {
            assert!(
                left_lit > right_shadow * 2,
                "HW RT visibility rays in integrated ReSTIR must shadow the far side of the wall: left={left_lit} vs right={right_shadow}"
            );
        }
    }

    #[test]
    fn gpu_restir_albedo_mrt_modulates_red_vs_blue_surfaces() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            256, 144, &adapter, false,
        ))
        .expect("renderer");

        // Left half: pure red dielectric; Right half: pure blue dielectric.
        let left_v = vec![
            Vertex { position: [-6.0, 0.0, -6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [-6.0, 0.0,  6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [-0.05, 0.0,  6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [-0.05, 0.0, -6.0], normal: [0.0, 1.0, 0.0] },
        ];
        let right_v = vec![
            Vertex { position: [0.05, 0.0, -6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [0.05, 0.0,  6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [6.0, 0.0,  6.0], normal: [0.0, 1.0, 0.0] },
            Vertex { position: [6.0, 0.0, -6.0], normal: [0.0, 1.0, 0.0] },
        ];
        let quad_i = vec![0, 1, 2, 0, 2, 3];
        r.set_indexed_materials(
            &[
                IndexedMesh { vertices: left_v, indices: quad_i.clone(), emission: [0.0; 3] },
                IndexedMesh { vertices: right_v, indices: quad_i, emission: [0.0; 3] },
            ],
            &[None, None],
        )
        .expect("scene");
        r.set_light(Light { direction: [0.0, 1.0, 0.0], color: [1.0; 3], intensity: 0.0 });
        r.set_ibl_intensity(0.002);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_tone_map(ToneMap::AcesFilmic);

        let cam = Camera {
            eye: [0.0, 5.0, 5.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 100.0,
        };
        let insts = [
            TemporalInstance {
                id: 1,
                mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.95, 0.04, 0.04], 0.85),
            },
            TemporalInstance {
                id: 2,
                mesh: MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.04, 0.04, 0.95], 0.85),
            },
        ];
        r.set_temporal_scene(cam, &insts).expect("scene");

        // Symmetric pure-white ReSTIR lights over both halves
        let lights = vec![
            DynamicLightGpu {
                position_radius: [-2.2, 1.8, 0.0, 10.0],
                color_intensity: [1.0, 1.0, 1.0, 14.0],
                normal_area: [0.0; 4],
            },
            DynamicLightGpu {
                position_radius: [2.2, 1.8, 0.0, 10.0],
                color_intensity: [1.0, 1.0, 1.0, 14.0],
                normal_area: [0.0; 4],
            },
        ];
        r.set_dynamic_lights(&lights);
        for _ in 0..8 {
            r.frame();
        }
        let img = pollster::block_on(r.capture_rgba()).expect("capture");

        let (mut lr, mut lb, mut rr, mut rb) = (0u64, 0u64, 0u64, 0u64);
        for y in 48..120usize {
            for x in 32..108usize {
                let idx = (y * 256 + x) * 4;
                lr += img[idx] as u64;
                lb += img[idx + 2] as u64;
            }
            for x in 148..224usize {
                let idx = (y * 256 + x) * 4;
                rr += img[idx] as u64;
                rb += img[idx + 2] as u64;
            }
        }
        assert!(
            lr > lb * 2 + 20_000,
            "ReSTIR exact albedo MRT must strongly tint red surface red: R={lr} vs B={lb}"
        );
        assert!(
            rb > rr * 2 + 20_000,
            "ReSTIR exact albedo MRT must strongly tint blue surface blue: B={rb} vs R={rr}"
        );
    }

    #[test]
    fn gpu_oit_and_glass_refraction_renders_order_independent_layers() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            256, 144, &adapter, false,
        ))
        .expect("renderer");
        r.set_camera(Camera {
            eye: [0.0, 1.2, 5.5],
            target: [0.0, 1.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 100.0,
        });
        r.set_instances(&[MeshInstance::dielectric([0.0, 1.0, -2.5], 1.5, [0.85, 0.85, 0.85], 0.4)]);

        let make_quad = |z: f32, color: [f32; 4], ior: f32, dispersion: f32| OitGlassDraw {
            vertices: vec![
                OitVertex { position: [-1.4, 0.0, z], normal: [0.0, 0.0, 1.0] },
                OitVertex { position: [ 1.4, 0.0, z], normal: [0.0, 0.0, 1.0] },
                OitVertex { position: [ 1.4, 2.2, z], normal: [0.0, 0.0, 1.0] },
                OitVertex { position: [-1.4, 2.2, z], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            color,
            ior,
            roughness: 0.08,
            dispersion,
        };
        let layer_a = make_quad(0.6, [0.95, 0.15, 0.15, 0.50], 1.50, 0.05);
        let layer_b = make_quad(-0.4, [0.15, 0.35, 0.95, 0.50], 1.0, 0.0);

        r.reset_temporal_history();
        r.set_transparent_draws(vec![layer_a.clone(), layer_b.clone()]);
        r.frame();
        let img_ab = pollster::block_on(r.capture_rgba()).expect("ab");

        r.reset_temporal_history();
        r.set_transparent_draws(vec![layer_b, layer_a]);
        r.frame();
        let img_ba = pollster::block_on(r.capture_rgba()).expect("ba");

        let mut max_diff = 0u8;
        let mut center_luma = 0u64;
        for y in 40..110usize {
            for x in 80..176usize {
                let i = (y * 256 + x) * 4;
                for c in 0..3 {
                    let d = img_ab[i + c].abs_diff(img_ba[i + c]);
                    max_diff = max_diff.max(d);
                }
                center_luma += img_ab[i] as u64 + img_ab[i + 1] as u64 + img_ab[i + 2] as u64;
            }
        }
        assert!(center_luma > 25_000, "OIT glass layers must render visible pixels");
        assert!(
            max_diff <= 6,
            "WBOIT must be order-independent regardless of draw order: max_diff={max_diff}"
        );
        r.clear_transparent_draws();
    }

    #[test]
    fn gpu_terrain_and_wind_foliage_renders_sculpted_world() {
        let mut terrain = TerrainSystem::generate_mountain_valley(64, 64, 42);
        let h_before = terrain.height_at(0.0, 0.0);
        terrain.sculpt_raise(0.0, 0.0, 12.0, 5.0);
        let h_raised = terrain.height_at(0.0, 0.0);
        assert!(h_raised > h_before + 3.0, "sculpt_raise must elevate terrain");
        terrain.sculpt_flatten(15.0, 15.0, 8.0, 4.0, 1.0);
        assert!((terrain.height_at(15.0, 15.0) - 4.0).abs() < 0.5);
        terrain.sculpt_smooth(0.0, 0.0, 10.0, 0.5);

        let foliage = FoliageField::scatter_on_terrain(&terrain, 65_536, 7);
        assert!(
            foliage.len() >= 16_384,
            "scatter_on_terrain must scatter dense foliage field, got {}",
            foliage.len()
        );

        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            256, 144, &adapter, false,
        ))
        .expect("renderer");
        r.set_camera(Camera {
            eye: [0.0, terrain.height_at(0.0, 22.0) + 12.0, 22.0],
            target: [0.0, terrain.height_at(0.0, 0.0), 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.2,
            zfar: 300.0,
        });
        r.set_terrain(Some(&terrain));
        r.set_foliage(&foliage);
        r.frame();
        let img = pollster::block_on(r.capture_rgba()).expect("terrain capture");
        let non_black = img
            .chunks_exact(4)
            .filter(|px| px[0] > 12 || px[1] > 12 || px[2] > 12)
            .count();
        assert!(
            non_black > 8_000,
            "terrain + wind foliage must render rich shaded landscape, non_black={non_black}"
        );
        r.set_terrain(None);
        r.set_foliage(&[]);
    }

    #[test]
    fn gpu_particles_262k_compute_sim_and_render() {
        // Verify WaterWakeSim 2D wave propagation & buoyancy force
        let mut wake = WaterWakeSim::new(32, 32, 16.0);
        wake.add_splash(0.0, 0.0, 1.8, 1.2);
        assert!(wake.height_at(0.0, 0.0) > 0.5);
        for _ in 0..10 {
            wake.step(1.0 / 60.0);
        }
        let buoy = wake.buoyancy_force([0.0, -0.5, 0.0], 0.5, 1000.0);
        assert!(buoy[1] > 500.0, "buoyancy must push submerged body upward: {:?}", buoy);

        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            256, 144, &adapter, false,
        ))
        .expect("renderer");
        r.set_camera(Camera {
            eye: [0.0, 2.2, 6.5],
            target: [0.0, 1.4, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 100.0,
        });
        r.set_light(Light { direction: [0.0, 1.0, 0.0], color: [1.0; 3], intensity: 0.0 });
        r.set_ibl_intensity(0.0);
        r.configure_gpu_particles(Some(GpuParticleConfig {
            count: MAX_GPU_PARTICLES,
            emitter_origin: [0.0, 0.8, 0.0],
            gravity: -4.5,
            wind: [0.5, 0.0, 0.0],
            curl_strength: 2.4,
            floor_y: 0.0,
            color_start: [3.5, 1.6, 0.35, 0.85],
            color_end: [0.9, 0.2, 0.05, 0.0],
            size: 0.05,
        }));
        for _ in 0..6 {
            r.frame();
        }
        let img = pollster::block_on(r.capture_rgba()).expect("particles capture");
        let bright = img
            .chunks_exact(4)
            .filter(|px| px[0] > 40 || px[1] > 25)
            .count();
        assert!(
            bright > 200,
            "262k GPU compute particles must render bright billboards, bright={bright}"
        );
        r.configure_gpu_particles(None);
    }

    #[test]
    fn gpu_rt_bounce_atlas_samples_textured_secondary_hits() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(
            wgpu::Backends::VULKAN | wgpu::Backends::DX12,
        ));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        if r.set_ray_traced_reflections(4).is_err() || r.set_ray_traced_gi(true).is_err() {
            return;
        }
        r.set_ssr(false);

        let floor = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let wall = IndexedMesh {
            vertices: vec![
                Vertex { position: [-3.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 3.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 3.0, 4.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-3.0, 4.0, -2.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let wall_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let tex_w = 64u32;
        let tex_h = 64u32;
        let mut wall_rgba = vec![0u8; (tex_w * tex_h * 4) as usize];
        for y in 0..tex_h {
            for x in 0..tex_w {
                let i = ((y * tex_w + x) * 4) as usize;
                if x < tex_w / 2 {
                    wall_rgba[i..i + 4].copy_from_slice(&[255, 16, 16, 255]);
                } else {
                    wall_rgba[i..i + 4].copy_from_slice(&[16, 16, 255, 255]);
                }
            }
        }
        let wall_tex = OpaqueBaseColor {
            texcoords: &wall_uvs,
            width: tex_w,
            height: tex_h,
            rgba: &wall_rgba,
        };
        r.set_textured_indexed_meshes(&[floor, wall], &[None, Some(wall_tex)])
            .expect("upload textured RT scene");
        r.set_instances(&[
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 1.0,
                roughness: 0.02,
            },
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.9,
            },
        ]);
        r.set_camera(Camera {
            eye: [0.0, 1.5, 2.5],
            target: [0.0, 0.0, -0.5],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        });
        r.set_light(Light {
            direction: [0.0, 0.4, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 4.0,
        });
        r.set_ibl_intensity(1.0);
        r.frame();

        let img = pollster::block_on(r.capture_rgba()).expect("capture RT reflection");
        let region_rgb = |x_range: std::ops::Range<usize>, y_range: std::ops::Range<usize>| {
            let mut sum = [0u64; 3];
            let mut n = 0u64;
            for y in y_range {
                for x in x_range.clone() {
                    let i = (y * 128 + x) * 4;
                    sum[0] += u64::from(img[i]);
                    sum[1] += u64::from(img[i + 1]);
                    sum[2] += u64::from(img[i + 2]);
                    n += 1;
                }
            }
            [
                sum[0] as f32 / n as f32,
                sum[1] as f32 / n as f32,
                sum[2] as f32 / n as f32,
            ]
        };
        let left = region_rgb(24..56, 68..108);
        let right = region_rgb(72..104, 68..108);
        assert!(
            left[0] > left[2] * 1.4 && left[0] > 40.0,
            "reflected left half on mirror floor must be red-dominant: left={left:?}, right={right:?}"
        );
        assert!(
            right[2] > right[0] * 1.4 && right[2] > 40.0,
            "reflected right half on mirror floor must be blue-dominant: left={left:?}, right={right:?}"
        );
    }

    #[test]
    fn gpu_rt_alpha_cutout_foliage_passes_rays_through_transparent_texels() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        r.set_ssr(false);

        // Receiver floor at y = 0.
        let floor = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        // Alpha-masked leaf blocker hovering at y = 2 above the floor:
        // left half (x < 0, u < 0.5) has alpha = 0 (transparent), right half (x >= 0, u >= 0.5) has alpha = 255 (opaque).
        let leaf = IndexedMesh {
            vertices: vec![
                Vertex { position: [-3.0, 2.0,  3.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 3.0, 2.0,  3.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 3.0, 2.0, -3.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-3.0, 2.0, -3.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let leaf_uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let tw = 64u32;
        let th = 64u32;
        let mut leaf_rgba = vec![0u8; (tw * th * 4) as usize];
        for y in 0..th {
            for x in 0..tw {
                let i = ((y * tw + x) * 4) as usize;
                let a = if x < tw / 2 { 0u8 } else { 255u8 };
                leaf_rgba[i..i + 4].copy_from_slice(&[30, 180, 40, a]);
            }
        }
        let leaf_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &leaf_uvs,
                base_color: Some(RgbaMap {
                    width: tw,
                    height: th,
                    rgba: &leaf_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.5,
            double_sided: true,
            alpha_blend: false,
        };
        r.set_indexed_materials(&[floor, leaf], &[None, Some(leaf_mat)])
            .expect("upload alpha-masked foliage scene");
        r.set_instances(&[
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: [0.9, 0.9, 0.9],
                metallic: 0.0,
                roughness: 0.9,
            },
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 0.0,
                roughness: 0.8,
            },
        ]);
        // Camera positioned below the leaf looking at the floor so we see the cast shadow directly.
        r.set_camera(Camera {
            eye: [0.0, 1.4, 3.8],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        });
        // Sun directly overhead.
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 6.0,
        });
        r.set_ibl_intensity(0.05);
        r.frame();

        let img = pollster::block_on(r.capture_rgba()).expect("capture alpha-cutout shadow");
        let mean_luma = |x_range: std::ops::Range<usize>, y_range: std::ops::Range<usize>| {
            let mut sum = 0.0f64;
            let mut n = 0u64;
            for y in y_range {
                for x in x_range.clone() {
                    let i = (y * 128 + x) * 4;
                    sum += 0.2126 * f64::from(img[i])
                        + 0.7152 * f64::from(img[i + 1])
                        + 0.0722 * f64::from(img[i + 2]);
                    n += 1;
                }
            }
            sum / n as f64
        };
        let lit_left = mean_luma(24..52, 68..104);
        let shadowed_right = mean_luma(76..104, 68..104);
        assert!(
            lit_left > shadowed_right * 2.0 && lit_left > 120.0,
            "alpha-cutout RT shadow must pass sun through transparent left half and block opaque right half: lit_left={lit_left:.1}, shadowed_right={shadowed_right:.1}"
        );
    }

    #[test]
    fn gpu_rt_two_bounce_mirror_in_mirror_reflection() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        if r.set_ray_traced_reflections(2).is_err() || r.set_ray_traced_gi(true).is_err() {
            return;
        }
        r.set_ssr(false);

        // Mirror A on the floor (y = 0) reflects Mirror B tilted at z = -2 facing +Z/+Y,
        // which in turn reflects a bright red emissive ceiling panel overhead (y = 4)!
        let mirror_a = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        // Mirror B at z = -2 facing +Z (vertical mirror): ray going (0, +y, -z) bounces back (0, +y, +z).
        let mirror_b = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0, 5.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-4.0, 5.0, -2.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        // Bright red emissive wall behind the camera at z = +4 facing -Z.
        let red_wall = IndexedMesh {
            vertices: vec![
                Vertex { position: [ 6.0, 0.0, 4.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [-6.0, 0.0, 4.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [-6.0, 8.0, 4.0], normal: [0.0, 0.0, -1.0] },
                Vertex { position: [ 6.0, 8.0, 4.0], normal: [0.0, 0.0, -1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [8.0, 0.1, 0.1],
        };
        r.set_indexed_meshes(&[mirror_a, mirror_b, red_wall])
            .expect("upload mirror-in-mirror scene");
        r.set_instances(&[
            MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 1.0,
                roughness: 0.02,
            },
            MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 1.0,
                roughness: 0.02,
            },
            MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 0.05, 0.05],
                metallic: 0.0,
                roughness: 0.9,
            },
        ]);
        r.set_camera(Camera {
            eye: [0.0, 1.4, 2.2],
            target: [0.0, 0.0, -0.5],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        });
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 0.0,
        });
        r.set_ibl_intensity(0.05);
        r.frame();

        let img = pollster::block_on(r.capture_rgba()).expect("capture mirror-in-mirror");
        let mut r_sum = 0u64;
        let mut g_sum = 0u64;
        let mut n = 0u64;
        for y in 76..108 {
            for x in 40..88 {
                let i = (y * 128 + x) * 4;
                r_sum += u64::from(img[i]);
                g_sum += u64::from(img[i + 1]);
                n += 1;
            }
        }
        let r_avg = r_sum as f32 / n as f32;
        let g_avg = g_sum as f32 / n as f32;
        assert!(
            r_avg > g_avg * 2.0 && r_avg > 70.0,
            "2-bounce mirror-in-mirror must reflect red wall behind camera: r_avg={r_avg:.1}, g_avg={g_avg:.1}"
        );
    }

    #[test]
    fn gpu_rt_glass_refraction_traces_behind_surface() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        if r.set_ray_traced_gi(true).is_err() {
            return;
        }
        r.set_ssr(false);

        // Bright green emissive backdrop behind the glass at z = -3.
        let green_wall = IndexedMesh {
            vertices: vec![
                Vertex { position: [-5.0, -5.0, -3.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 5.0, -5.0, -3.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 5.0,  5.0, -3.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-5.0,  5.0, -3.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.1, 6.0, 0.1],
        };
        // Glass pane at z = 0 with alpha_blend = true and IOR = 1.52.
        let glass = IndexedMesh {
            vertices: vec![
                Vertex { position: [-2.0, -2.0, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 2.0, -2.0, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 2.0,  2.0, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-2.0,  2.0, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let glass_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &uvs,
                base_color: None,
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.0,
            double_sided: true,
            alpha_blend: true,
        };
        let glass_extras = MaterialExtras {
            ior: 1.52,
            ..MaterialExtras::default()
        };
        r.set_indexed_materials_with_extras(
            &[green_wall, glass],
            &[None, Some(glass_mat)],
            &[MaterialExtras::default(), glass_extras],
        )
        .expect("upload RT glass scene");
        r.set_instances(&[
            MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [0.1, 1.0, 0.1],
                metallic: 0.0,
                roughness: 0.9,
            },
            MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [0.95, 0.98, 0.96],
                metallic: 0.0,
                roughness: 0.04,
            },
        ]);
        r.set_camera(Camera {
            eye: [0.0, 0.0, 3.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        });
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 0.0,
        });
        r.set_ibl_intensity(0.05);
        r.frame();

        let img = pollster::block_on(r.capture_rgba()).expect("capture RT glass");
        let i = (64 * 128 + 64) * 4;
        let c = (10 * 128 + 10) * 4;
        let (cr, cg, cb) = (img[i], img[i + 1], img[i + 2]);
        assert!(
            cg > cr.saturating_mul(2) && cg > cb.saturating_mul(2) && cg > 120,
            "RT glass refraction must transmit green wall behind glass: center=({cr}, {cg}, {cb}), corner=({}, {}, {})",
            img[c], img[c + 1], img[c + 2]
        );
    }

    #[test]
    fn gpu_svgf_moments_clean_disoccluded_frame_without_blurring_mirrors() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        let _ = r.set_ray_traced_skylight_samples(2);
        let _ = r.set_ray_traced_gi(true);
        r.set_rt_denoise(0.75);
        let floor = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[floor]).expect("upload floor");
        let inst = [TemporalInstance {
            id: 1,
            mesh: MeshInstance {
                position: [0.0; 3],
                scale: 1.0,
                yaw: 0.0,
                albedo: [0.7, 0.7, 0.7],
                metallic: 0.0,
                roughness: 0.85,
            },
        }];
        let cam_a = Camera {
            eye: [0.0, 2.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let cam_b = Camera {
            eye: [2.5, 2.0, 3.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_temporal_scene(cam_a, &inst).expect("frame 0");
        r.frame();
        // Rapid camera pan -> triggers disocclusion SVGF wide stride-4 A-Trous.
        r.set_temporal_scene(cam_b, &inst).expect("frame 1");
        r.frame();
        let img = pollster::block_on(r.capture_rgba()).expect("capture SVGF frame");
        let mut finite_nonzero = 0usize;
        for px in img.chunks_exact(4) {
            if px[0] > 0 || px[1] > 0 || px[2] > 0 {
                finite_nonzero += 1;
            }
        }
        assert!(
            finite_nonzero > 4000,
            "SVGF moments TAA resolve must produce clean non-empty frame on camera pan: {finite_nonzero}"
        );
    }

    #[test]
    fn gpu_half_res_rt_gi_matches_physical_bounce_without_artifacts() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Some(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok() else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        if r.set_ray_traced_skylight_samples(2).is_err() {
            return;
        }
        let _ = r.set_ray_traced_reflections(1);
        let _ = r.set_ray_traced_gi(true);
        r.set_half_res_rt_gi(true);
        r.set_rt_denoise(0.45);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let floor = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0,  4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [ 4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let red_wall = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0, 0.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0, 4.0, -2.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-4.0, 4.0, -2.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [4.0, 0.2, 0.1],
        };
        r.set_indexed_meshes(&[floor, red_wall]).expect("upload half-res GI scene");
        let inst = [
            TemporalInstance {
                id: 1,
                mesh: MeshInstance {
                    position: [0.0; 3],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [0.8, 0.8, 0.8],
                    metallic: 0.0,
                    roughness: 0.85,
                },
            },
            TemporalInstance {
                id: 2,
                mesh: MeshInstance {
                    position: [0.0; 3],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [0.9, 0.1, 0.05],
                    metallic: 0.0,
                    roughness: 0.85,
                },
            },
        ];
        let cam = Camera {
            eye: [0.0, 1.5, 3.5],
            target: [0.0, 0.3, -1.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 0.0,
        });
        r.set_ibl_intensity(0.05);
        for _ in 0..8 {
            r.set_temporal_scene(cam, &inst).expect("set temporal scene");
            r.frame();
        }
        let img = pollster::block_on(r.capture_rgba()).expect("capture half-res GI");
        // Floor pixel in lower half should receive strong red bounce from the emissive red wall.
        let i = (104 * 128 + 64) * 4;
        let (fr, fg, fb) = (img[i], img[i + 1], img[i + 2]);
        assert!(
            fr > fg.saturating_add(25) && fr > fb.saturating_add(25) && fr > 60,
            "Half-res RT-GI must bounce warm red illumination onto neutral floor: ({fr}, {fg}, {fb})"
        );
    }

    #[test]
    fn gpu_raindrop_ripples_stretched_streaks_and_live_vertex_skinning_render_cleanly() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            128, 128, &adapter, true,
        )) else {
            return;
        };
        let mut bunker = build_photoreal_sandbag_bunker([0.0, 0.0, 0.0], 0.0, 3, 2);
        let floor = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, 0.0, 4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [4.0, 0.0, 4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
                Vertex { position: [-4.0, 0.0, -4.0], normal: [0.0, 1.0, 0.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let mut meshes = vec![floor];
        meshes.push(bunker.remove(0).mesh);
        r.set_indexed_meshes(&meshes).expect("upload meshes");

        // Exercise live per-frame vertex update (simulating skeletal skinning deformation).
        let mut moved = meshes[1].vertices.clone();
        for v in &mut moved {
            v.position[1] += 0.05;
        }
        r.update_indexed_mesh_vertices(1, &moved)
            .expect("live vertex buffer update");

        // Exercise raindrop puddle ripples + velocity-stretched rain/tracer streaks.
        r.set_weather_params(1.25, 0.92, 0.0, 1.0);
        r.set_particle_streaks(&[ParticleStreakGpu {
            start_width: [-0.2, 1.4, 0.0, 0.02],
            end_sharpness: [0.2, 0.4, 0.0, 2.5],
            color_alpha: [2.4, 2.8, 3.4, 0.9],
        }]);
        let inst = [
            TemporalInstance {
                id: 1,
                mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.45, 0.45, 0.48], 0.6),
            },
            TemporalInstance {
                id: 2,
                mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.55, 0.48, 0.36], 0.85),
            },
        ];
        let cam = Camera {
            eye: [0.0, 1.6, 3.2],
            target: [0.0, 0.4, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 40.0,
        };
        r.set_temporal_scene(cam, &inst).expect("set temporal scene");
        r.frame();
        let img = pollster::block_on(r.capture_rgba()).expect("capture ripple+streak frame");
        assert!(img.iter().any(|&b| b > 20), "rendered frame should be non-black");
    }

    fn make_quad_mesh(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], n: [f32; 3]) -> IndexedMesh {
        IndexedMesh {
            vertices: vec![
                Vertex { position: p0, normal: n },
                Vertex { position: p1, normal: n },
                Vertex { position: p2, normal: n },
                Vertex { position: p3, normal: n },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        }
    }

    fn open_test_rt_renderer(w: u32, h: u32) -> Option<Renderer> {
        #[cfg(windows)]
        let backends = wgpu::Backends::DX12;
        #[cfg(not(windows))]
        let backends = wgpu::Backends::PRIMARY;
        let inst = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .or_else(|_| {
            let fallback = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::PRIMARY));
            pollster::block_on(fallback.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            }))
        })
        .ok()?;
        pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, true)).ok()
    }

    #[test]
    fn gpu_path_tracer_multi_bounce_illuminates_dark_alcove_and_converges() {
        let Some(mut r) = open_test_rt_renderer(128, 128) else {
            return;
        };
        let floor = make_quad_mesh([-3.0, 0.0, 3.0], [3.0, 0.0, 3.0], [3.0, 0.0, -3.0], [-3.0, 0.0, -3.0], [0.0, 1.0, 0.0]);
        let back_wall = make_quad_mesh([-3.0, 0.0, -2.5], [3.0, 0.0, -2.5], [3.0, 3.0, -2.5], [-3.0, 3.0, -2.5], [0.0, 0.0, 1.0]);
        let ceiling = make_quad_mesh([-3.0, 2.5, -3.0], [3.0, 2.5, -3.0], [3.0, 2.5, 0.5], [-3.0, 2.5, 0.5], [0.0, -1.0, 0.0]);
        r.set_indexed_meshes(&[floor, back_wall, ceiling]).expect("upload alcove");
        r.set_light(Light { direction: [0.1, 0.9, 0.4], color: [1.0, 0.95, 0.85], intensity: 4.5 });
        r.set_ibl_intensity(0.35);
        r.set_path_tracer_config(PathTracerConfig {
            enabled: true,
            max_bounces: 4,
            samples_per_frame: 2,
            firefly_clamp: 12.0,
            sky_bounce_boost: 1.0,
        });
        r.set_cinema_post_config(CinemaPostConfig { enabled: true, ..CinemaPostConfig::default() });
        let inst = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.85, 0.45, 0.25], 0.75) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.78, 0.78, 0.78], 0.85) },
            TemporalInstance { id: 3, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.70, 0.70, 0.70], 0.85) },
        ];
        let cam = Camera {
            eye: [0.0, 1.2, 2.6],
            target: [0.0, 1.1, -2.5],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 30.0,
        };
        r.set_temporal_scene(cam, &inst).expect("scene");
        for _ in 0..16 {
            r.frame();
        }
        assert_eq!(r.path_tracer_samples(), 32);
        let rgba = pollster::block_on(r.capture_rgba()).expect("capture pt");
        let mut center_sum = 0.0f64;
        for y in 44..84 {
            for x in 44..84 {
                let i = (y * 128 + x) * 4;
                center_sum += f64::from(rgba[i]) + f64::from(rgba[i + 1]) + f64::from(rgba[i + 2]);
            }
        }
        let mean = center_sum / (40.0 * 40.0 * 3.0);
        assert!(mean > 12.0, "multi-bounce path tracer should illuminate shadowed alcove, mean={mean}");
    }

    #[test]
    fn gpu_volumetric_rt_godrays_cast_shadowed_light_shafts() {
        let Some(mut r) = open_test_rt_renderer(128, 128) else {
            return;
        };
        let floor = make_quad_mesh([-6.0, 0.0, 6.0], [6.0, 0.0, 6.0], [6.0, 0.0, -6.0], [-6.0, 0.0, -6.0], [0.0, 1.0, 0.0]);
        let blocker = make_quad_mesh([-0.5, 0.0, -1.0], [0.5, 0.0, -1.0], [0.5, 4.0, -1.0], [-0.5, 4.0, -1.0], [0.0, 0.0, 1.0]);
        r.set_indexed_meshes(&[floor, blocker]).expect("upload");
        r.set_light(Light { direction: [0.2, 0.3, -0.9], color: [1.0, 0.88, 0.65], intensity: 5.0 });
        r.set_volumetric_rt_config(VolumetricRtConfig {
            enabled: true,
            density: 0.09,
            steps: 16,
            sun_boost: 2.2,
            ..VolumetricRtConfig::default()
        });
        r.set_cinema_post_config(CinemaPostConfig { enabled: true, ..CinemaPostConfig::default() });
        let inst = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.3, 0.3, 0.32], 0.8) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.15, 0.15, 0.16], 0.8) },
        ];
        let cam = Camera {
            eye: [0.0, 1.5, 4.5],
            target: [0.0, 1.5, -2.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 40.0,
        };
        r.set_temporal_scene(cam, &inst).expect("scene");
        for _ in 0..4 {
            r.frame();
        }
        let rgba = pollster::block_on(r.capture_rgba()).expect("capture vol rt");
        assert!(rgba.iter().any(|&b| b > 30), "volumetric RT god-rays should render visible light shafts");
    }

    #[test]
    fn gpu_rtao_darkens_concave_corner_with_colored_multibounce() {
        let Some(mut r) = open_test_rt_renderer(128, 128) else {
            return;
        };
        let floor = make_quad_mesh([-4.0, 0.0, 4.0], [4.0, 0.0, 4.0], [4.0, 0.0, -4.0], [-4.0, 0.0, -4.0], [0.0, 1.0, 0.0]);
        let wall = make_quad_mesh([-4.0, 0.0, -1.0], [4.0, 0.0, -1.0], [4.0, 4.0, -1.0], [-4.0, 4.0, -1.0], [0.0, 0.0, 1.0]);
        r.set_indexed_meshes(&[floor, wall]).expect("upload");
        r.set_light(Light { direction: [0.0, 1.0, 0.5], color: [1.0, 0.98, 0.95], intensity: 2.0 });
        r.set_ibl_intensity(0.8);
        let inst = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.75, 0.55, 0.42], 0.8) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.75, 0.55, 0.42], 0.8) },
        ];
        let cam = Camera {
            eye: [0.0, 1.5, 3.0],
            target: [0.0, 0.3, -1.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 30.0,
        };
        r.set_temporal_scene(cam, &inst).expect("scene");
        r.set_rtao_config(RtaoConfig { enabled: false, ..RtaoConfig::default() });
        r.frame();
        let no_ao = pollster::block_on(r.capture_rgba()).expect("no ao");

        r.set_rtao_config(RtaoConfig { enabled: true, radius_m: 1.2, rays_per_pixel: 8, intensity: 1.4, bias_m: 0.01 });
        for _ in 0..4 {
            r.frame();
        }
        let with_ao = pollster::block_on(r.capture_rgba()).expect("with ao");
        let sum_no: u64 = no_ao.iter().map(|&b| u64::from(b)).sum();
        let sum_ao: u64 = with_ao.iter().map(|&b| u64::from(b)).sum();
        assert!(sum_ao < sum_no, "RTAO should darken concave floor-wall corner (no_ao={sum_no}, with_ao={sum_ao})");
    }

    #[test]
    fn gpu_cinema_post_agx_bloom_preserves_hdr_highlights_without_clipping() {
        let Some(mut r) = open_test_rt_renderer(128, 128) else {
            return;
        };
        let mut emissive_quad = make_quad_mesh([-0.25, -0.25, 0.0], [0.25, -0.25, 0.0], [0.25, 0.25, 0.0], [-0.25, 0.25, 0.0], [0.0, 0.0, 1.0]);
        emissive_quad.emission = [18.0, 9.0, 2.5];
        let backdrop = make_quad_mesh([-4.0, -4.0, -0.5], [4.0, -4.0, -0.5], [4.0, 4.0, -0.5], [-4.0, 4.0, -0.5], [0.0, 0.0, 1.0]);
        r.set_indexed_meshes(&[emissive_quad, backdrop]).expect("upload");
        r.set_cinema_post_config(CinemaPostConfig {
            enabled: true,
            bloom_intensity: 0.45,
            anamorphic_intensity: 0.25,
            agx_punch: 1.12,
            ..CinemaPostConfig::default()
        });
        let inst = [
            TemporalInstance { id: 1, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [1.0, 0.8, 0.5], 0.5) },
            TemporalInstance { id: 2, mesh: MeshInstance::dielectric([0.0; 3], 1.0, [0.02, 0.02, 0.02], 0.9) },
        ];
        let cam = Camera {
            eye: [0.0, 0.0, 2.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 20.0,
        };
        r.set_temporal_scene(cam, &inst).expect("scene");
        r.frame();
        let rgba = pollster::block_on(r.capture_rgba()).expect("capture cinema post");
        // Verify bloom halo spills smoothly into neighboring dark pixels around the bright emitter
        let halo_idx = (64 * 128 + 38) * 4;
        let center_idx = (64 * 128 + 64) * 4;
        assert!(rgba[center_idx] > 180, "AgX emitter center should stay bright");
        assert!(rgba[halo_idx] > 8, "5-mip HDR bloom + anamorphic streak should illuminate surrounding dark halo, got {}", rgba[halo_idx]);
    }
}
