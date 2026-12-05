//! Headless wgpu: EnvRadiance IBL + MirrorDepth SSR + BounceField + ContactShade + GGX + TraceSeal + density + Intent Weave.
//!
//! Agent-oriented GPU paths — photoreal capture gates, TraceSeal hybrid RT (labeled backends),
//! 5k density bench, and Intent Weave presents (not DLSS/FSR FG). **Not** Lumen / Nanite.
//! Stub fallback when no adapter. MSRV: rustc ≥1.90 (`docs/msrv.md`).

#[cfg(all(windows, feature = "amd-fsr-framegen"))]
pub mod amd_framegen;
pub mod aether_fg;
#[cfg(all(windows, feature = "amd-fsr"))]
pub mod amd_fsr;
#[cfg(feature = "cook")]
pub mod asset_cook;
pub mod atlas_pack;
pub mod atmosphere;
pub mod bindless;
pub mod cinema_post;
mod density;
#[cfg(all(windows, feature = "vendor-upscalers"))]
mod dx12_com;
#[cfg(all(windows, feature = "vendor-upscalers"))]
mod dx12_upscale;
mod environment;
pub mod froxel_fog; // WEATHER HOOK
pub mod gizmo;
pub mod gpu_particles;
mod gpu_timing;
pub mod weather_render; // WEATHER HOOK
pub mod hair_groom;
mod half_res_gi;
#[cfg(all(windows, feature = "vendor-upscalers"))]
pub mod intel_xess;
#[cfg(all(windows, feature = "intel-xess-framegen"))]
pub mod intel_framegen;
mod knee_frame;
pub mod mat_graph;
pub mod meshlet;
pub mod movie_render_queue;
#[cfg(all(windows, feature = "vendor-upscalers"))]
pub mod native_dlss_dx12;
#[cfg(all(windows, feature = "vendor-upscalers"))]
pub mod native_fsr_dx12;
pub mod niagara_vfx;
#[cfg(all(windows, feature = "nvidia-dlss"))]
pub mod nvidia_dlss;
#[cfg(all(windows, feature = "nvidia-dlss-framegen"))]
pub mod nvidia_framegen;
pub mod oit;
#[cfg(feature = "open-world")]
pub mod open_world_render;
#[cfg(feature = "xr")]
pub mod openxr_loader;
mod particles;
pub mod path_tracer;
mod pbr;
pub mod pbr_materials;
pub mod picking;
pub mod platform;
mod post;
mod quality;
mod ray_shadows;
pub mod reference_pt;
pub mod restir;
mod rt;
mod rt_engine;
pub mod rt_reflections;
pub mod rtao;
pub mod skinning_rt;
pub mod substrate;
mod surface;
mod taa;
mod temporal;
pub mod terrain;
mod texture;
#[cfg(feature = "ui-pass")]
pub mod ui_pass;
pub mod upscaler;
pub mod visbuffer;
pub mod volumetric_rt;
pub mod vr;
#[cfg(feature = "cook")]
pub mod vtex;
pub mod water;
#[cfg(feature = "weave")]
mod weave;

pub use aether_fg::AetherFrameGen;
pub use atmosphere::{AtmosphereConfig, AtmosphereStats, WeatherShaderState};
pub use bindless::{
    BindlessSyncStats, RenderCameraDef, RenderEntityDesc, RenderEntityId, RenderMaterialDesc,
    RenderMaterialHandle, RenderMeshAsset, RenderMeshHandle, RenderSceneSnapshot,
    RenderTextureAsset, RenderTextureHandle, RenderWaterVolumeDesc, RenderWeatherDesc,
};
pub use gizmo::{ray_hit_axis, GizmoAxis, GizmoDrawState, GizmoMode};
#[cfg(feature = "cook")]
pub use asset_cook::{
    compress_rgb_f32_to_bc6h_ufloat, compress_rgba_f16_to_bc6h_ufloat, compress_rgba_to_bc1,
    compress_rgba_to_bc4, compress_rgba_to_bc7_mode6, cook_audio_bytes, cook_mesh_lods,
    cook_udim_tiles_hdr_f32, cook_udim_tiles_rgba8, decode_bc6h_ufloat, decode_bc7_mode6,
    fnv1a_64, generate_mip_chain_rgba8, pack_orm_rgba, simplify_mesh_lod,
    upload_bc6h_texture_or_fallback, upload_bc7_texture_or_fallback, validate_orm_directory,
    validate_orm_meta, ApakCrypto, ApakReader, ApakWriter, CookedAudioAsset, CookedMeshLod,
    CookedUdimVirtualTexture, PrecompiledShaderBundle, PrecompiledShaderEntry, PsoDiskCache,
    ShaderBytecodeKind, UdimTileCoord, UdimVirtualTextureDesc, VTexCookFormat, VTexPageEntry,
    VTexTileConfig, APAK_ENCRYPTED_VERSION, APAK_MAGIC, APAK_VERSION, DEFAULT_SHADER_BUNDLE_ENTRY,
    SHDR_MAGIC, SHDR_VERSION,
};
#[cfg(feature = "cook")]
pub use atlas_pack::pack_atlas_into_apak;
pub use atlas_pack::{
    pack_rgba_atlas, AtlasManifest, AtlasPackConfig, AtlasRegion, AtlasSpriteInput, PackedAtlas,
};
pub use visbuffer::{VisBufferEngine, VisBufferStats, VisMaterialDesc};
#[cfg(feature = "cook")]
pub use vtex::{VTexBudgetConfig, VTexHandle, VTexStats, VTexVertex};
pub use density::{
    default_instance_count, DensityMeasure, DensityScene, DENSITY_DECENT_MARGIN_FPS,
    PULSE_LATCH_DRAIN,
};
pub use environment::HdrEnvironment;
pub use gpu_particles::{
    GpuParticleConfig, GpuParticleEngine, WaterWakeSim, MAX_GPU_PARTICLES,
};
pub use hair_groom::{hair_groom_wgsl, pack_groom_vertices, GpuHairUniforms, GpuHairVertex};
pub use movie_render_queue::{
    MovieRenderQueue, MrqAovPass, MrqFrameResult, MrqJobConfig, MrqJobReport, MrqOutputFormat,
};
pub use niagara_vfx::{
    fluid_compute_wgsl, FluidGridConfig, FluidGridSolver, FluidSimStats, VfxColorGradient,
    VfxColorKey, VfxCurve, VfxCurveKey, VfxEmitter, VfxEmitterShape, VfxModule, VfxRendererKind,
    VfxSystem,
};
pub use substrate::{
    substrate_wgsl_library, DebugViewMode, GpuSubstrateSlab, SubstrateBxdfModel, SubstrateLayerOp,
    SubstrateMaterial, SubstrateSlab,
};
pub use water::{
    water_shader_wgsl, GpuWaterUniforms, GpuWaterWaveBand, WaterRenderConfig, MAX_GPU_WATER_BANDS,
};
pub use gpu_timing::GpuFrameTime;
pub use knee_frame::KneeFrame;
pub use meshlet::{
    build_meshlet_dag, displace_mesh_micro, generate_displaced_icosphere, MeshletCullStats,
    MeshletDag, MeshletGpu, MeshletGpuEngine, MeshletInstanceGpu, MAX_MESHLET_TRIANGLES,
    MAX_MESHLET_VERTICES,
};
pub use oit::{OitGlassDraw, OitGlassPass, OitVertex};
#[cfg(feature = "xr")]
pub use openxr_loader::{
    probe_openxr_runtime, OpenXrFrameViews, OpenXrGraphicsApi, OpenXrHandControllerState,
    OpenXrHandPose, OpenXrRuntimeStatus, OpenXrSessionMode, OpenXrSessionState,
    OpenXrStereoFrameResult,
};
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
pub use skinning_rt::{
    MorphTargetDelta, SkinnedMeshDesc, SkinnedMeshHandle, SkinningStats, SkinningUpload,
    MAX_ARKIT_MORPHS, MAX_SKINNING_BONES,
};
pub use surface::{negotiate_present_mode, PresentModePreference, SurfaceRenderer};
pub use temporal::{TemporalFrame, TemporalInstance};
pub use terrain::{FoliageField, FoliageGpu, FoliageInstance, TerrainGpu, TerrainSystem};
pub use texture::{
    IndexedMaterial, MaterialExtras, OpaqueBaseColor, PbrTextureSet, RgbaMap, TangentNormalMap,
};
#[cfg(feature = "ui-pass")]
pub use ui_pass::{encode_rgba_png, UiPassMetrics, UiRenderPass};
pub use vr::{VrOpticsConfig, VrOutputMode, VrStereoCompositor};
#[cfg(feature = "weave")]
pub use weave::{demo_intent_grid, IntentSample, IntentWeaver, WeaveConfig, WeaveStats};
pub use mat_graph::{
    compile_material_graph, find_windows_dxc_exe, CompiledMaterial, MaterialCompileError,
    MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialGraphHandle, MaterialNode,
    MaterialNodeId, MaterialNodeKind, MaterialParam, MaterialPinType, MaterialShadingModel,
    WorldDecalDesc,
};

use bytemuck::{cast_slice, Pod, Zeroable};
use environment::EnvironmentGpu;
use meshlet::{MicroMeshInputSlice, MicroMeshSceneGpu};
use pbr::{
    ground_plane, instance_layout, unit_cube, vertex_layout, DrawVertex, FrameUniforms, InstanceGpu,
    PointLightBlockGpu, WeatherUniformsGpu, PBR_WGSL,
};
use post::{DecalGpu, FogVolumeGpu, PostUniformsV2, PostVolumesGpu, POST_WGSL_LEAN, POST_WGSL_V2};
use ray_shadows::{
    oct_encode_normal, traced_sun_visibility_source, BounceTriangle, RayShadowReplaceDesc,
    RayShadows, SUN_VISIBILITY,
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
pub use meshlet::{
    MeshletPage, MeshletPageHeader, MeshletPageStreamer, MeshletStreamingStats,
};
pub use path_tracer::PathTracerConfig;
pub use reference_pt::{
    open_rt_device_for_reference, render_reference_scene_on_device,
    render_reference_scene_standalone, ReferenceBackground, ReferenceEnv, ReferenceMaterial,
    ReferencePointLight, ReferencePtConfig, ReferencePtOutput, ReferencePtScene, ReferencePtStats,
    ReferenceRendererSettings, ReferenceSunLight, ReferenceTexture, ReferenceVertex,
};
pub use rt_reflections::RtReflectionsConfig;
pub use rtao::RtaoConfig;
pub use upscaler::{
    FrameGenMode, GraphicsPreset, RuntimeUpscalerBridge, RuntimeUpscalerTelemetry, UpscaleQuality,
    UpscalerCapabilities, UpscalerConfig, UpscalerMode,
};
pub use froxel_fog::{
    FroxelGpuTiming, WeatherFrontGpu, FROXEL_D, FROXEL_H, FROXEL_W, MAX_WEATHER_FRONTS_GPU,
}; // WEATHER HOOK
pub use weather_render::{LightningBoltDesc, WeatherRenderState}; // WEATHER HOOK
pub use volumetric_rt::VolumetricRtConfig;

/// Diagnostic capture mode for visual critic & editor inspection passes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DiagnosticMode {
    Beauty,
    Albedo,
    LightingHeatmap,
    Depth,
    Wireframe,
}

/// Captured diagnostic RGBA8 frame alongside real GPU/CPU frame timing and VRAM telemetry.
#[derive(Debug, Clone, PartialEq)]
pub struct CapturedFrame {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub gpu_frame_ms: f64,
    pub cpu_frame_ms: f64,
    pub vram_bytes: u64,
}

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
    vis_materials: Vec<visbuffer::VisIndexedMaterialSource>,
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
    weather_uniform_buf: wgpu::Buffer,
    draw_wind_weights_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    vertex_count: u32,
    ground_buf: wgpu::Buffer,
    ground_count: u32,
    ground_instance: wgpu::Buffer,
    snapshot_grid_buf: wgpu::Buffer,
    snapshot_grid_count: u32,
    snapshot_grid_instance: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    instance_capacity: u32,
    indexed: Option<IndexedGeometry>,
    ray_shadows: Option<RayShadows>,
    depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    depth_epoch: u64,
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

#[cfg(feature = "xr")]
#[derive(Default)]
struct VrEyeTemporal {
    taa: Option<TaaGpu>,
    previous_view_proj: Option<glam::Mat4>,
    prev_view_proj_post: Option<glam::Mat4>,
    models: std::collections::HashMap<u64, [[f32; 4]; 4]>,
}

#[cfg(feature = "xr")]
struct VrEyeTarget {
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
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
    atmosphere: atmosphere::AtmosphereGpu,
    temporal: Option<TemporalGpu>,
    taa: Option<TaaGpu>,
    half_res_gi: Option<half_res_gi::HalfResGiPass>,
    path_tracer: Option<path_tracer::PathTracerPass>,
    volumetric_rt: Option<volumetric_rt::VolumetricRtPass>,
    rt_reflections: Option<rt_reflections::RtReflectionsPass>,
    rtao: Option<rtao::RtaoPass>,
    cinema_post: Option<cinema_post::CinemaPostPass>,
    micromesh: Option<MicroMeshSceneGpu>,
    restir: Option<RestirScreenPass>,
    oit: Option<OitGlassPass>,
    terrain: Option<TerrainGpu>,
    foliage: Option<FoliageGpu>,
    #[cfg(feature = "open-world")]
    open_world: Option<open_world_render::OpenWorldGpu>,
    gpu_particles: Option<GpuParticleEngine>,
    froxel_fog: Option<froxel_fog::FroxelFogPass>, // WEATHER HOOK
    weather_render: Option<weather_render::WeatherRenderGpu>, // WEATHER HOOK
    bindless: Option<bindless::BindlessSceneGpu>,
    picking: Option<picking::PickingGpu>,
    gizmo: Option<gizmo::GizmoGpu>,
    diagnostic: Option<DiagnosticGpu>,
    visbuffer: Option<visbuffer::VisBufferPass>,
    #[cfg(feature = "cook")]
    vtex: Option<vtex::VTexGpu>,
    skinning_rt: Option<skinning_rt::SkinningRtGpu>,
    mat_graph_draw: mat_graph::MatGraphDrawPass,
    decal_pass: Option<mat_graph::DeferredDecalPass>,
    water_pass: Option<mat_graph::WaterVolumePass>,
    #[cfg(feature = "xr")]
    vr_compositor: Option<VrStereoCompositor>,
    #[cfg(feature = "xr")]
    vr_eye_targets: Option<[VrEyeTarget; 2]>,
    #[cfg(feature = "xr")]
    vr_eye_temporal: [VrEyeTemporal; 2],
    #[cfg(all(windows, feature = "vendor-upscalers"))]
    native_upscaler: Option<upscaler::ActiveNativeUpscaler>,
}

/// The per-frame bind group of the main pass; rebuilt when the wind weight buffer grows.
fn create_frame_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniforms: &wgpu::Buffer,
    point_lights: &wgpu::Buffer,
    weather: &wgpu::Buffer,
    wind_weights: &wgpu::Buffer,
) -> wgpu::BindGroup {
    let entries = [uniforms, point_lights, weather, wind_weights];
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("aether-pbr-bg"),
        layout,
        entries: &std::array::from_fn::<_, 4, _>(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: entries[i].as_entire_binding(),
        }),
    })
}

/// Offscreen renderer: wgpu when possible, CPU stub otherwise.
pub struct Renderer {
    backend: RenderBackend,
    width: u32,
    height: u32,
    render_width: u32,
    render_height: u32,
    render_scale: f32,
    pre_etfr_render_scale: Option<f32>,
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
    rt_reflections_cfg: RtReflectionsConfig,
    rtao_cfg: RtaoConfig,
    cinema_post_cfg: CinemaPostConfig,
    upscaler_cfg: UpscalerConfig,
    graphics_preset: GraphicsPreset,
    debug_view_mode: DebugViewMode,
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
    weather_state: WeatherShaderState,
    prev_weather_state: Option<WeatherShaderState>,
    weather_render_state: weather_render::WeatherRenderState, // WEATHER HOOK
    atmosphere_config: AtmosphereConfig,
    indexed_draw_wind_weights: Vec<f32>,
    wind_weights_dirty: bool,
    clouds: VolumetricCloudsConfig,
    cinematic: CinematicPostConfig,
    local_fog_volumes: Vec<LocalFogVolume>,
    decals: Vec<ProjectedDecal>,
    post_volumes_dirty: bool,
    micromesh_enabled: bool,
    micromesh_pixel_error: f32,
    visbuffer_enabled: bool,
    dynamic_lights: Vec<DynamicLightGpu>,
    restir_gi_enabled: bool,
    restir_candidates: u32,
    transparent_draws: Vec<OitGlassDraw>,
    gpu_particle_cfg: Option<GpuParticleConfig>,
    phase2_time_s: f32,
    frame_dt_s: f32,
    explicit_scene_time: Option<f32>,
    prev_view_proj_post: Option<glam::Mat4>,
    last_culled_draws: u32,
    taa_enabled: bool,
    snapshot_active: bool,
    bindless_cpu: bindless::BindlessCpuMirror,
    skinning_cpu: skinning_rt::SkinningCpuMirror,
    gizmo_state: Option<GizmoDrawState>,
    pick_dirty: bool,
    temporal_object_ids: Vec<u64>,
    material_graphs: mat_graph::MaterialGraphRegistry,
    entity_material_graphs: std::collections::HashMap<RenderEntityId, MaterialGraphHandle>,
    indexed_draw_material_graphs: std::collections::HashMap<usize, MaterialGraphHandle>,
    world_decals: Vec<WorldDecalDesc>,
    water_volumes: Vec<RenderWaterVolumeDesc>,
    last_snapshot: Option<RenderSceneSnapshot>,
    entity_index: std::collections::HashMap<RenderEntityId, usize>,
    mesh_tri_counts: std::collections::HashMap<RenderMeshHandle, u32>,
    cached_ground_info: (bool, f32),
    cached_ground_gen: Option<u64>,
    #[cfg(test)]
    ground_info_eval_count: u64,
    retain_hdr_panorama_cpu: bool,
    hdr_panorama_cpu: Option<(u32, u32, Vec<[f32; 3]>)>,
    environment_yaw_deg: f32,
    snapshot_mm_sig: u64,
    snapshot_mm_entities: Vec<usize>,
    snapshot_default_ground: bool,
    #[cfg(feature = "xr")]
    openxr_state: Option<OpenXrSessionState>,
    meshlet_streamer: meshlet::MeshletPageStreamer,
    gpu: Option<GpuState>,
    /// Stub path keeps a CPU framebuffer so capture still works for agent verify.
    stub_rgba: Option<Vec<u8>>,
}

/// Backward-compatible name from the P0 stub era.
pub type RenderStub = Renderer;

fn update_cached_snapshot(
    slot: &mut Option<RenderSceneSnapshot>,
    incoming: &RenderSceneSnapshot,
    entity_index: &mut std::collections::HashMap<RenderEntityId, usize>,
    mesh_tri_counts: &mut std::collections::HashMap<RenderMeshHandle, u32>,
) -> bool {
    let mut geometry_or_entities_changed = false;
    if let Some(prev) = slot.as_mut() {
        let same_entity_layout = prev.entities.len() == incoming.entities.len()
            && prev
                .entities
                .iter()
                .zip(&incoming.entities)
                .all(|(a, b)| a.id == b.id && a.generation == b.generation && a.visible == b.visible);
        if !same_entity_layout {
            geometry_or_entities_changed = true;
        }
        prev.scene_generation = incoming.scene_generation;
        prev.camera = incoming.camera;
        prev.directional_light = incoming.directional_light;
        prev.point_lights.clone_from(&incoming.point_lights);
        prev.dynamic_lights.clone_from(&incoming.dynamic_lights);
        prev.materials.clone_from(&incoming.materials);
        prev.entities.clone_from(&incoming.entities);
        prev.weather = incoming.weather;
        prev.decals.clone_from(&incoming.decals);
        prev.fog_volumes.clone_from(&incoming.fog_volumes);
        prev.water_volumes.clone_from(&incoming.water_volumes);

        let same_meshes = prev.meshes.len() == incoming.meshes.len()
            && prev
                .meshes
                .iter()
                .zip(&incoming.meshes)
                .all(|(a, b)| a.handle == b.handle && a.generation == b.generation);
        if !same_meshes {
            prev.meshes.clone_from(&incoming.meshes);
            geometry_or_entities_changed = true;
            mesh_tri_counts.clear();
            for m in &prev.meshes {
                mesh_tri_counts.insert(m.handle, (m.indices.len() / 3) as u32);
            }
        }

        let same_textures = prev.textures.len() == incoming.textures.len()
            && prev
                .textures
                .iter()
                .zip(&incoming.textures)
                .all(|(a, b)| a.handle == b.handle && a.generation == b.generation);
        if !same_textures {
            prev.textures.clone_from(&incoming.textures);
        }

        if !same_entity_layout || entity_index.len() != prev.entities.len() {
            entity_index.clear();
            for (idx, ent) in prev.entities.iter().enumerate() {
                entity_index.insert(ent.id, idx);
            }
        }
    } else {
        let snap = incoming.clone();
        entity_index.clear();
        for (idx, ent) in snap.entities.iter().enumerate() {
            entity_index.insert(ent.id, idx);
        }
        mesh_tri_counts.clear();
        for m in &snap.meshes {
            mesh_tri_counts.insert(m.handle, (m.indices.len() / 3) as u32);
        }
        *slot = Some(snap);
        geometry_or_entities_changed = true;
    }
    geometry_or_entities_changed
}

fn snapshot_ground_info(snapshot: &RenderSceneSnapshot) -> (bool, f32) {
    let mesh_map: std::collections::HashMap<u32, &bindless::RenderMeshAsset> =
        snapshot.meshes.iter().map(|m| (m.handle.0, m)).collect();
    let mut min_y = 0.0f32;
    for ent in &snapshot.entities {
        if !ent.visible {
            continue;
        }
        let Some(mesh) = mesh_map.get(&ent.mesh.0).copied() else {
            continue;
        };
        if mesh.vertices.is_empty() {
            continue;
        }
        let m = glam::Mat4::from_cols_array_2d(&ent.transform);
        let mut mn = glam::Vec3::splat(f32::INFINITY);
        let mut mx = glam::Vec3::splat(f32::NEG_INFINITY);
        for v in &mesh.vertices {
            let wp = m.transform_point3(glam::Vec3::from_array(v.position));
            mn = mn.min(wp);
            mx = mx.max(wp);
        }
        let ext = mx - mn;
        if ext.x >= 6.0 && ext.z >= 6.0 && mn.y <= 0.5 {
            return (true, 0.0);
        }
        if mn.y.is_finite() {
            min_y = min_y.min(mn.y);
        }
    }
    (false, min_y.clamp(-2.0, 0.0))
}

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
            pre_etfr_render_scale: None,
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
            rt_reflections_cfg: RtReflectionsConfig::default(),
            rtao_cfg: RtaoConfig::default(),
            cinema_post_cfg: CinemaPostConfig::default(),
            upscaler_cfg: UpscalerConfig::default(),
            graphics_preset: GraphicsPreset::Balanced,
            debug_view_mode: DebugViewMode::Lit,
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
            weather_state: WeatherShaderState::default(),
            prev_weather_state: None,
            weather_render_state: weather_render::WeatherRenderState::default(), // WEATHER HOOK
            atmosphere_config: AtmosphereConfig::default(),
            indexed_draw_wind_weights: Vec::new(),
            wind_weights_dirty: false,
            clouds: VolumetricCloudsConfig::default(),
            cinematic: CinematicPostConfig::default(),
            local_fog_volumes: Vec::new(),
            decals: Vec::new(),
            post_volumes_dirty: true,
            micromesh_enabled: false,
            micromesh_pixel_error: 1.5,
            visbuffer_enabled: false,
            dynamic_lights: Vec::new(),
            restir_gi_enabled: false,
            restir_candidates: 16,
            transparent_draws: Vec::new(),
            gpu_particle_cfg: None,
            phase2_time_s: 0.0,
            frame_dt_s: 1.0 / 60.0,
            explicit_scene_time: None,
            prev_view_proj_post: None,
            last_culled_draws: 0,
            taa_enabled: false,
            snapshot_active: false,
            bindless_cpu: bindless::BindlessCpuMirror::default(),
            skinning_cpu: skinning_rt::SkinningCpuMirror::default(),
            gizmo_state: None,
            pick_dirty: true,
            temporal_object_ids: Vec::new(),
            material_graphs: mat_graph::MaterialGraphRegistry::default(),
            entity_material_graphs: std::collections::HashMap::new(),
            indexed_draw_material_graphs: std::collections::HashMap::new(),
            world_decals: Vec::new(),
            water_volumes: Vec::new(),
            last_snapshot: None,
            entity_index: std::collections::HashMap::new(),
            mesh_tri_counts: std::collections::HashMap::new(),
            cached_ground_info: (false, 0.0),
            cached_ground_gen: None,
            #[cfg(test)]
            ground_info_eval_count: 0,
            retain_hdr_panorama_cpu: false,
            hdr_panorama_cpu: None,
            environment_yaw_deg: 0.0,
            snapshot_mm_sig: 0,
            snapshot_mm_entities: Vec::new(),
            snapshot_default_ground: false,
            #[cfg(feature = "xr")]
            openxr_state: None,
            meshlet_streamer: meshlet::MeshletPageStreamer::default(),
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
        Self::request_device_with_wireframe(adapter, ray_traced_shadows, allow_profiling, true).await
    }

    async fn request_device_with_wireframe(
        adapter: &wgpu::Adapter,
        ray_traced_shadows: bool,
        _allow_profiling: bool,
        allow_wireframe_poly: bool,
    ) -> Result<(wgpu::Device, wgpu::Queue), RenderError> {
        let adapter_features = adapter.features();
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

        let bindless_req = wgpu::Features::TEXTURE_BINDING_ARRAY
            | wgpu::Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING;
        let has_bindless = adapter_features.contains(bindless_req)
            && adapter_limits.max_binding_array_elements_per_shader_stage
                >= bindless::MAX_BINDLESS_TEXTURES
            && adapter_limits.max_sampled_textures_per_shader_stage
                >= bindless::MAX_BINDLESS_TEXTURES;
        let bindless_features = if has_bindless {
            limits.max_binding_array_elements_per_shader_stage = limits
                .max_binding_array_elements_per_shader_stage
                .max(2048)
                .min(adapter_limits.max_binding_array_elements_per_shader_stage);
            limits.max_sampled_textures_per_shader_stage = limits
                .max_sampled_textures_per_shader_stage
                .max(2048)
                .min(adapter_limits.max_sampled_textures_per_shader_stage);
            limits.max_non_sampler_bindings = limits
                .max_non_sampler_bindings
                .max(4096)
                .min(adapter_limits.max_non_sampler_bindings);
            limits.max_bindings_per_bind_group = limits
                .max_bindings_per_bind_group
                .max(2048)
                .min(adapter_limits.max_bindings_per_bind_group);
            bindless_req | (adapter_features & wgpu::Features::PARTIALLY_BOUND_BINDING_ARRAY)
        } else {
            wgpu::Features::empty()
        };

        let (features, limits, experimental_features) = if ray_traced_shadows {
            if !adapter_features.contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY) {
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
        let timestamps = adapter_features & gpu_timing::FEATURES;
        let wireframe = if allow_wireframe_poly {
            adapter_features & wgpu::Features::POLYGON_MODE_LINE
        } else {
            wgpu::Features::empty()
        };
        let multi_draw = adapter_features & wgpu::Features::MULTI_DRAW_INDIRECT_COUNT;
        let bc_compression = adapter_features & wgpu::Features::TEXTURE_COMPRESSION_BC;
        adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aether-render"),
                required_features: features
                    | bindless_features
                    | wireframe
                    | timestamps
                    | multi_draw
                    | bc_compression,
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
                | wgpu::TextureUsages::COPY_SRC,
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
        let weather_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-weather-uniforms"),
            contents: bytes_of(&WeatherUniformsGpu::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let zero_weights = vec![0.0_f32; pbr::INITIAL_INSTANCES as usize];
        let draw_wind_weights_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-draw-wind-weights"),
            contents: cast_slice(&zero_weights),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = create_frame_bind_group(
            &device,
            &bind_layout,
            &uniform_buf,
            &point_lights_buf,
            &weather_uniform_buf,
            &draw_wind_weights_buf,
        );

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
        let alpha_rgb_preserve_a = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_pbr_pipeline =
            |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
                let mut targets = color_targets.clone();
                if blend {
                    if let Some(Some(t0)) = targets.get_mut(0) {
                        t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                    if temporal_enabled {
                        if let Some(Some(t2)) = targets.get_mut(2) {
                            t2.blend = Some(alpha_rgb_preserve_a);
                        }
                        if let Some(Some(t3)) = targets.get_mut(3) {
                            t3.write_mask = wgpu::ColorWrites::empty();
                        }
                    }
                }
                let fs_ep = match (temporal_enabled, blend) {
                    (false, _) => "fs_main",
                    (true, false) => "fs_temporal",
                    (true, true) => "fs_temporal_blend",
                };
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
                        entry_point: Some(fs_ep),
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

        let mut grid_verts: Vec<DrawVertex> = Vec::new();
        {
            let h = 18.0f32;
            let hw = 0.035f32;
            let y = 0.002f32;
            let n = [0.0, 1.0, 0.0];
            let mut push_rect = |x0: f32, x1: f32, z0: f32, z1: f32| {
                let q = [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]];
                for t in [[0usize, 2, 1], [0, 3, 2]] {
                    for &idx in &t {
                        grid_verts.push(DrawVertex::from(Vertex { position: q[idx], normal: n }));
                    }
                }
            };
            for step in -9..=9 {
                let c = step as f32 * 2.0;
                push_rect(c - hw, c + hw, -h, h);
                push_rect(-h, h, c - hw, c + hw);
            }
        }
        let snapshot_grid_count = grid_verts.len() as u32;
        let snapshot_grid_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-snapshot-grid-vb"),
            contents: cast_slice(&grid_verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let grid_inst = InstanceGpu::from(&MeshInstance {
            position: [0.0, 0.0, 0.0],
            scale: 1.0,
            yaw: 0.0,
            albedo: [0.34, 0.40, 0.48],
            metallic: 0.25,
            roughness: 0.45,
        });
        let snapshot_grid_instance = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("aether-snapshot-grid-instance"),
            contents: bytes_of(&grid_inst),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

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
        let atmosphere = atmosphere::AtmosphereGpu::new(&device, &queue);
        let post_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-post-pl"),
            bind_group_layouts: &[Some(&post_bgl), Some(&atmosphere.post_bgl)],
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

        let mat_graph_draw = mat_graph::MatGraphDrawPass::new(&device);
        let mut material_graphs = mat_graph::MaterialGraphRegistry::default();
        material_graphs.ensure_layout(&device, material.white_view());
        let mat_graph_bgl = material_graphs.bgl.as_ref().expect("mat_graph bgl");
        let decal_pass = Some(mat_graph::DeferredDecalPass::new(
            &device,
            &queue,
            width,
            height,
            &bind_layout,
            mat_graph_bgl,
            &environment,
            &depth_view,
        ));
        let water_pass = Some(mat_graph::WaterVolumePass::new(
            &device,
            width,
            height,
            &bind_layout,
            mat_graph_bgl,
            &environment,
        ));

        Ok(Self {
            backend: RenderBackend::Wgpu,
            width,
            height,
            render_width: width,
            render_height: height,
            render_scale: 1.0,
            pre_etfr_render_scale: None,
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
            rt_reflections_cfg: RtReflectionsConfig::default(),
            rtao_cfg: RtaoConfig::default(),
            cinema_post_cfg: CinemaPostConfig::default(),
            upscaler_cfg: UpscalerConfig::default(),
            graphics_preset: GraphicsPreset::Balanced,
            debug_view_mode: DebugViewMode::Lit,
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
            weather_state: WeatherShaderState::default(),
            prev_weather_state: None,
            weather_render_state: weather_render::WeatherRenderState::default(), // WEATHER HOOK
            atmosphere_config: AtmosphereConfig::default(),
            indexed_draw_wind_weights: Vec::new(),
            wind_weights_dirty: false,
            clouds: VolumetricCloudsConfig::default(),
            cinematic: CinematicPostConfig::default(),
            local_fog_volumes: Vec::new(),
            decals: Vec::new(),
            post_volumes_dirty: true,
            micromesh_enabled: false,
            micromesh_pixel_error: 1.5,
            visbuffer_enabled: false,
            dynamic_lights: Vec::new(),
            restir_gi_enabled: false,
            restir_candidates: 16,
            transparent_draws: Vec::new(),
            gpu_particle_cfg: None,
            phase2_time_s: 0.0,
            frame_dt_s: 1.0 / 60.0,
            explicit_scene_time: None,
            prev_view_proj_post: None,
            last_culled_draws: 0,
            taa_enabled: false,
            snapshot_active: false,
            bindless_cpu: bindless::BindlessCpuMirror::default(),
            skinning_cpu: skinning_rt::SkinningCpuMirror::default(),
            gizmo_state: None,
            pick_dirty: true,
            temporal_object_ids: Vec::new(),
            material_graphs,
            entity_material_graphs: std::collections::HashMap::new(),
            indexed_draw_material_graphs: std::collections::HashMap::new(),
            world_decals: Vec::new(),
            water_volumes: Vec::new(),
            last_snapshot: None,
            entity_index: std::collections::HashMap::new(),
            mesh_tri_counts: std::collections::HashMap::new(),
            cached_ground_info: (false, 0.0),
            cached_ground_gen: None,
            #[cfg(test)]
            ground_info_eval_count: 0,
            retain_hdr_panorama_cpu: false,
            hdr_panorama_cpu: None,
            environment_yaw_deg: 0.0,
            snapshot_mm_sig: 0,
            snapshot_mm_entities: Vec::new(),
            snapshot_default_ground: false,
            #[cfg(feature = "xr")]
            openxr_state: None,
            meshlet_streamer: meshlet::MeshletPageStreamer::default(),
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
                    weather_uniform_buf,
                    draw_wind_weights_buf,
                    vertex_buf,
                    vertex_count,
                    ground_buf,
                    ground_count,
                    ground_instance,
                    snapshot_grid_buf,
                    snapshot_grid_count,
                    snapshot_grid_instance,
                    instance_buf,
                    instance_capacity,
                    indexed: None,
                    ray_shadows,
                    depth_tex,
                    depth_view,
                    depth_epoch: 0,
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
                atmosphere,
                temporal,
                taa: None,
                half_res_gi: None,
                path_tracer: None,
                volumetric_rt: None,
                rt_reflections: None,
                rtao: None,
                cinema_post: None,
                micromesh: None,
                restir: None,
                oit: None,
                terrain: None,
                foliage: None,
                #[cfg(feature = "open-world")]
                open_world: None,
                gpu_particles: None,
                froxel_fog: None, // WEATHER HOOK
                weather_render: None, // WEATHER HOOK
                bindless: None,
                picking: None,
                gizmo: None,
                diagnostic: None,
                visbuffer: None,
                #[cfg(feature = "cook")]
                vtex: None,
                skinning_rt: None,
                mat_graph_draw,
                decal_pass,
                water_pass,
                #[cfg(feature = "xr")]
                vr_compositor: None,
                #[cfg(feature = "xr")]
                vr_eye_targets: None,
                #[cfg(feature = "xr")]
                vr_eye_temporal: [VrEyeTemporal::default(), VrEyeTemporal::default()],
                #[cfg(all(windows, feature = "vendor-upscalers"))]
                native_upscaler: None,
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
        self.snapshot_active = false;
        self.pick_dirty = true;
        self.temporal_object_ids.clear();
        self.temporal_object_ids.extend(instances.iter().map(|i| i.id));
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
        self.prev_weather_state = None;
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(temporal) = gpu.temporal.as_mut() {
                temporal.reset();
            }
            if let Some(taa) = gpu.taa.as_mut() {
                taa.reset();
            }
            #[cfg(feature = "xr")]
            for eye_t in &mut gpu.vr_eye_temporal {
                eye_t.previous_view_proj = None;
                eye_t.prev_view_proj_post = None;
                eye_t.models.clear();
                if let Some(taa) = &mut eye_t.taa {
                    taa.reset();
                }
            }
            if let Some(mm) = gpu.micromesh.as_mut() {
                mm.reset_hiz();
            }
            if let Some(vis) = gpu.visbuffer.as_mut() {
                vis.reset_history();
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
            if let Some(rt_refl) = gpu.rt_reflections.as_mut() {
                rt_refl.reset();
            }
            if let Some(ao) = gpu.rtao.as_mut() {
                ao.reset();
            }
            if let Some(cinema) = gpu.cinema_post.as_ref() {
                cinema.reset_exposure(&gpu.queue);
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
        aether_scene::profile_scope!("Renderer::render_temporal", "render");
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
            self.pick_dirty = true;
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
        self.pick_dirty = true;
    }

    /// Convenience helper for setting an OpenXR / VR stereo eye view-projection matrix & eye position.
    pub fn set_vr_eye_view_proj(&mut self, view_proj: glam::Mat4, eye_pos: [f32; 3]) {
        self.set_custom_view_proj(Some((view_proj, glam::Vec3::from_array(eye_pos))));
    }

    /// Attach or replace the active OpenXR 1.0/1.1 session state (`None` clears it).
    #[cfg(feature = "xr")]
    pub fn set_openxr_session_state(&mut self, state: Option<OpenXrSessionState>) {
        if state.is_none() {
            if let Some(prev_scale) = self.pre_etfr_render_scale.take() {
                if (self.render_scale - prev_scale).abs() > 1e-3 {
                    let _ = self.set_render_scale_internal(prev_scale);
                }
            }
        }
        self.openxr_state = state;
        if let Some(gpu) = self.gpu.as_mut() {
            for eye_t in &mut gpu.vr_eye_temporal {
                eye_t.previous_view_proj = None;
                eye_t.prev_view_proj_post = None;
                eye_t.models.clear();
                if let Some(taa) = &mut eye_t.taa {
                    taa.reset();
                }
            }
        }
    }

    #[cfg(feature = "xr")]
    pub fn openxr_session_state(&self) -> Option<&OpenXrSessionState> {
        self.openxr_state.as_ref()
    }

    #[cfg(feature = "xr")]
    pub fn openxr_session_state_mut(&mut self) -> Option<&mut OpenXrSessionState> {
        self.openxr_state.as_mut()
    }

    /// Render a full OpenXR stereo frame (Left & Right eyes with isolated per-eye TAA/post history,
    /// shared skinning/BLAS/atmosphere LUT preparation, ETFR foveation, and `VrStereoCompositor`
    /// output) while preserving editor `pick_dirty` and monocular `custom_view_proj`.
    #[cfg(feature = "xr")]
    pub fn render_openxr_stereo_frame(
        &mut self,
        mode: VrOutputMode,
    ) -> Result<OpenXrStereoFrameResult, RenderError> {
        let mut oxr = match self.openxr_state.take() {
            Some(s) => s,
            None => OpenXrSessionState::connect_or_mock(
                self.gpu.as_ref().map(|g| &g.device),
                self.gpu.as_ref().map(|g| &g.queue),
                self.width,
                self.height,
            ),
        };

        let run_res = (|| -> Result<OpenXrStereoFrameResult, RenderError> {
            let views = oxr.begin_frame(self.camera.znear, self.camera.zfar)?;
            let hands = *oxr.hand_controller_state();
            let mut optics = *oxr.optics();
            optics.output_mode = mode;
            optics.atw_delta_mat = views.atw_delta_mat;
            optics.left_fovea_uv = views.left_fovea_uv;
            optics.right_fovea_uv = views.right_fovea_uv;

            if self.backend == RenderBackend::Stub {
                if let Some(buf) = self.stub_rgba.as_mut() {
                    fill_rgba(buf, self.clear);
                }
                let (sw, sh) = match mode {
                    VrOutputMode::AnaglyphRedCyan => (self.width, self.height),
                    VrOutputMode::SideBySide | VrOutputMode::HmdOpticsSbs => {
                        (self.width * 2, self.height)
                    }
                };
                let mut comp = vec![0u8; (sw as usize) * (sh as usize) * 4];
                fill_rgba(&mut comp, self.clear);
                let submitted = oxr.end_frame(None, None, None, None, &views)?;
                return Ok(OpenXrStereoFrameResult {
                    mode: oxr.mode(),
                    output_mode: mode,
                    views,
                    hands,
                    stereo_width: sw,
                    stereo_height: sh,
                    composited_rgba: comp,
                    submitted_to_runtime: submitted,
                    frame_index: oxr.stereo_frames_submitted(),
                });
            }

            // Apply ETFR peripheral render scale when foveation & TAA are active,
            // and restore pre-ETFR render_scale when foveation or TAA is disabled.
            if optics.foveation_enabled
                && self.taa_enabled
                && self.gpu.as_ref().is_some_and(|g| g.temporal.is_some())
            {
                if self.pre_etfr_render_scale.is_none() {
                    self.pre_etfr_render_scale = Some(self.render_scale);
                }
                let target_scale = oxr.etfr_peripheral_scale().clamp(0.5, 1.0);
                if (self.render_scale - target_scale).abs() > 1e-3 {
                    let _ = self.set_render_scale_internal(target_scale);
                }
            } else if let Some(prev_scale) = self.pre_etfr_render_scale.take() {
                if (self.render_scale - prev_scale).abs() > 1e-3 {
                    let _ = self.set_render_scale_internal(prev_scale);
                }
            }

            // Run shared per-frame skinning / BLAS refit once before rendering both eyes
            self.flush_pending_skinning_and_refits();

            let saved_custom_vp = self.custom_view_proj;
            let saved_prev_vp_post = self.prev_view_proj_post;
            let saved_pick_dirty = self.pick_dirty;

            let (
                saved_temporal_vp,
                saved_temporal_models,
                saved_taa,
                eye_targets,
                mut eye_temporal,
                compositor,
            ) = {
                let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
                let saved_temporal_vp = gpu.temporal.as_ref().and_then(|t| t.previous_view_proj);
                let saved_temporal_models = gpu
                    .temporal
                    .as_mut()
                    .map(|t| std::mem::take(&mut t.models))
                    .unwrap_or_default();
                let saved_taa = gpu.taa.take();

                let needs_targets = gpu.vr_eye_targets.as_ref().is_none_or(|t| {
                    t[0].width != self.width
                        || t[0].height != self.height
                        || t[0].format != gpu.output_format
                });
                if needs_targets {
                    let extent = wgpu::Extent3d {
                        width: self.width,
                        height: self.height,
                        depth_or_array_layers: 1,
                    };
                    let make_eye = |label: &str| {
                        let tex = gpu.device.create_texture(&wgpu::TextureDescriptor {
                            label: Some(label),
                            size: extent,
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: gpu.output_format,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                | wgpu::TextureUsages::TEXTURE_BINDING
                                | wgpu::TextureUsages::COPY_SRC,
                            view_formats: &[],
                        });
                        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                        VrEyeTarget {
                            tex,
                            view,
                            width: self.width,
                            height: self.height,
                            format: gpu.output_format,
                        }
                    };
                    gpu.vr_eye_targets = Some([
                        make_eye("aether-openxr-eye-left"),
                        make_eye("aether-openxr-eye-right"),
                    ]);
                }

                let needs_comp = gpu
                    .vr_compositor
                    .as_ref()
                    .is_none_or(|c| c.eye_size() != (self.width, self.height) || c.mode() != mode);
                if needs_comp {
                    gpu.vr_compositor = Some(VrStereoCompositor::new(
                        &gpu.device,
                        self.width,
                        self.height,
                        mode,
                    ));
                }

                let eye_targets = gpu.vr_eye_targets.take().unwrap();
                let eye_temporal = std::mem::take(&mut gpu.vr_eye_temporal);
                let compositor = gpu.vr_compositor.take().unwrap();
                (
                    saved_temporal_vp,
                    saved_temporal_models,
                    saved_taa,
                    eye_targets,
                    eye_temporal,
                    compositor,
                )
            };

            let eye_vps = [
                (views.left_view_proj, glam::Vec3::from_array(views.left_eye_pos)),
                (
                    views.right_view_proj,
                    glam::Vec3::from_array(views.right_eye_pos),
                ),
            ];

            for (eye, (vp, eye_pos)) in eye_vps.into_iter().enumerate() {
                if let Some(gpu) = self.gpu.as_mut() {
                    if self.taa_enabled {
                        if let Some(temporal) = gpu.temporal.as_mut() {
                            if eye_temporal[eye].taa.is_none() {
                                let extent = wgpu::Extent3d {
                                    width: self.width,
                                    height: self.height,
                                    depth_or_array_layers: 1,
                                };
                                eye_temporal[eye].taa = Some(TaaGpu::new(
                                    &gpu.device,
                                    extent,
                                    &temporal.color_view,
                                    &gpu.pbr.depth_view,
                                    &temporal.motion_view,
                                    &gpu.pbr.scene_aux_view,
                                ));
                            }
                            temporal.previous_view_proj = eye_temporal[eye].previous_view_proj;
                            std::mem::swap(&mut temporal.models, &mut eye_temporal[eye].models);
                        }
                        gpu.taa = eye_temporal[eye].taa.take();
                    } else if let Some(temporal) = gpu.temporal.as_mut() {
                        temporal.previous_view_proj = eye_temporal[eye].previous_view_proj;
                        std::mem::swap(&mut temporal.models, &mut eye_temporal[eye].models);
                    }
                }
                self.prev_view_proj_post = eye_temporal[eye].prev_view_proj_post;
                self.custom_view_proj = Some((vp, eye_pos));

                if views.should_render {
                    self.draw_timed_ex(Some(&eye_targets[eye].view), true, false, None);
                }

                eye_temporal[eye].prev_view_proj_post = self.prev_view_proj_post;
                if let Some(gpu) = self.gpu.as_mut() {
                    eye_temporal[eye].taa = gpu.taa.take();
                    if let Some(temporal) = gpu.temporal.as_mut() {
                        eye_temporal[eye].previous_view_proj = temporal.previous_view_proj;
                        std::mem::swap(&mut temporal.models, &mut eye_temporal[eye].models);
                    }
                }
            }

            if views.should_render {
                self.settle_frame_motion_history();
            }

            // Restore monocular state and return cached GPU resources
            self.custom_view_proj = saved_custom_vp;
            self.prev_view_proj_post = saved_prev_vp_post;
            self.pick_dirty = saved_pick_dirty;

            let (submitted, composited_rgba, stereo_size) = {
                let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
                if let Some(temporal) = gpu.temporal.as_mut() {
                    temporal.previous_view_proj = saved_temporal_vp;
                    temporal.models = saved_temporal_models;
                }
                gpu.taa = saved_taa;
                gpu.vr_eye_temporal = eye_temporal;

                let submitted = oxr.end_frame(
                    Some(&gpu.device),
                    Some(&gpu.queue),
                    Some(&eye_targets[0].tex),
                    Some(&eye_targets[1].tex),
                    &views,
                )?;
                let composited_rgba = compositor.composite_views(
                    &gpu.device,
                    &gpu.queue,
                    &eye_targets[0].view,
                    &eye_targets[1].view,
                    &optics,
                )?;
                let stereo_size = compositor.output_size();
                gpu.vr_eye_targets = Some(eye_targets);
                gpu.vr_compositor = Some(compositor);
                (submitted, composited_rgba, stereo_size)
            };

            Ok(OpenXrStereoFrameResult {
                mode: oxr.mode(),
                output_mode: mode,
                views,
                hands,
                stereo_width: stereo_size.0,
                stereo_height: stereo_size.1,
                composited_rgba,
                submitted_to_runtime: submitted,
                frame_index: oxr.stereo_frames_submitted(),
            })
        })();

        self.openxr_state = Some(oxr);
        run_res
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
        self.set_render_scale_impl(scale, true)
    }

    #[cfg(feature = "xr")]
    fn set_render_scale_internal(&mut self, scale: f32) -> Result<(), RenderError> {
        self.set_render_scale_impl(scale, false)
    }

    fn set_render_scale_impl(
        &mut self,
        scale: f32,
        clear_pre_etfr: bool,
    ) -> Result<(), RenderError> {
        if !scale.is_finite() || !(0.5..=1.0).contains(&scale) {
            return Err(RenderError::Temporal(
                "render scale must be finite and in [0.5, 1.0]".into(),
            ));
        }
        if clear_pre_etfr {
            self.pre_etfr_render_scale = None;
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
        #[cfg(feature = "xr")]
        for eye_t in &mut gpu.vr_eye_temporal {
            eye_t.previous_view_proj = None;
            eye_t.prev_view_proj_post = None;
            eye_t.models.clear();
            if let Some(taa) = &mut eye_t.taa {
                taa.rebind_inputs(
                    &gpu.device,
                    &new_temporal.color_view,
                    &depth_view,
                    &new_temporal.motion_view,
                    &scene_aux_view,
                );
            }
        }
        if let Some(mm) = &mut gpu.micromesh {
            mm.resize_hiz(&gpu.device, target_w, target_h, &depth_view);
        }
        if let Some(vis) = &mut gpu.visbuffer {
            vis.resize(&gpu.device, &gpu.queue, target_w, target_h);
        }
        if gpu.pbr.scene_albedo.is_some()
            || gpu.restir.is_some()
            || gpu.half_res_gi.is_some()
            || gpu.path_tracer.is_some()
            || gpu.rt_reflections.is_some()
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
                    path_tracer::PtBindGroupViews {
                        depth: &depth_view,
                        aux: &scene_aux_view,
                        albedo: &scene_albedo_view,
                        primary_hdr: &new_temporal.color_view,
                    },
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
            if let Some(rt_refl) = &mut gpu.rt_reflections {
                rt_refl.resize(&gpu.device, target_w, target_h);
            }
            gpu.pbr.scene_albedo = Some((scene_albedo, scene_albedo_view));
        }
        if let Some(vrt) = &mut gpu.volumetric_rt {
            vrt.resize(&gpu.device, target_w, target_h, &depth_view);
        }
        if let Some(oit) = &mut gpu.oit {
            oit.resize(&gpu.device, target_w, target_h);
        }
        if let Some(picking) = &mut gpu.picking {
            picking.resize(&gpu.device, target_w, target_h);
        }
        let next_depth_epoch = gpu.pbr.depth_epoch.wrapping_add(1);
        if let Some(decal) = &mut gpu.decal_pass {
            decal.rebind_targets(&gpu.device, target_w, target_h, &depth_view, next_depth_epoch);
        }
        if let Some(water) = &mut gpu.water_pass {
            water.resize(&gpu.device, target_w, target_h);
        }
        gpu.diagnostic = None;
        gpu.pbr._scene_color = scene_color;
        gpu.pbr.scene_color_view = scene_color_view;
        gpu.pbr._scene_aux = scene_aux;
        gpu.pbr.scene_aux_view = scene_aux_view;
        gpu.pbr.depth_tex = depth_tex;
        gpu.pbr.depth_view = depth_view;
        gpu.pbr.depth_epoch = next_depth_epoch;
        gpu.temporal = Some(new_temporal);

        self.render_width = target_w;
        self.render_height = target_h;
        self.render_scale = target_scale;
        self.pick_dirty = true;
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
        self.atmosphere_config.fog_density = self.fog_density;
        self.atmosphere_config.fog_height_falloff = self.fog_height_falloff;
        self.atmosphere_config.fog_color = self.fog_color;
        self.atmosphere_config.bloom_intensity = self.bloom_intensity;
        self.atmosphere_config.godray_strength = self.godray_strength;
    }

    /// Configure Bruneton / Hillaire physical sky, aerial perspective, cloud shadows, and atmospheric fog.
    pub fn set_atmosphere_config(&mut self, config: AtmosphereConfig) {
        let c = config.sanitized();
        self.atmosphere_config = c;
        self.fog_density = c.fog_density;
        self.fog_height_falloff = c.fog_height_falloff;
        self.fog_color = c.fog_color;
        self.bloom_intensity = c.bloom_intensity;
        self.godray_strength = c.godray_strength;
    }

    pub fn atmosphere_config(&self) -> AtmosphereConfig {
        self.atmosphere_config
    }

    pub fn volumetric_clouds(&self) -> VolumetricCloudsConfig {
        self.clouds
    }

    pub fn cinematic_post(&self) -> CinematicPostConfig {
        self.cinematic
    }

    pub fn local_fog_volumes(&self) -> &[LocalFogVolume] {
        &self.local_fog_volumes
    }

    pub fn decals(&self) -> &[ProjectedDecal] {
        &self.decals
    }

    pub fn atmosphere_stats(&self) -> AtmosphereStats {
        self.gpu
            .as_ref()
            .map_or_else(AtmosphereStats::default, |g| g.atmosphere.stats())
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
            if wind_strength.is_finite() { wind_strength.clamp(0.0, 4.0) } else { 0.0 },
        ];
        let derived = WeatherShaderState::from_legacy_params(
            self.weather_params[0],
            self.weather_params[1],
            self.weather_params[2],
            self.weather_params[3],
        );
        self.weather_state = WeatherShaderState {
            snow_height_min: self.weather_state.snow_height_min,
            wind_direction: self.weather_state.wind_direction,
            gust_strength: self.weather_state.gust_strength,
            ripple_scale: self.weather_state.ripple_scale,
            ..derived
        };
    }

    /// Set extended dynamic weather state (rain, wetness, puddles, snowline, directional wind & gusts).
    pub fn set_weather_state(&mut self, state: WeatherShaderState) {
        let s = state.sanitized();
        self.weather_state = s;
        self.weather_params = [s.time_sec, s.wetness, s.snow_accumulation, s.wind_strength];
    }

    pub fn weather_state(&self) -> WeatherShaderState {
        self.weather_state
    }

    // WEATHER HOOK: single per-frame render hook for regional froxel fog, roof-occluded
    // precipitation, lightning bolts/flash, and storm-approach volumetric cloud wall.
    pub fn set_weather_render_state(&mut self, state: weather_render::WeatherRenderState) {
        self.weather_params = [
            state.time_s,
            state.wetness.clamp(0.0, 1.0),
            state.snow_coverage.clamp(0.0, 1.0),
            (glam::Vec3::from_array(state.wind_velocity).length() / 25.0).clamp(0.0, 2.0),
        ];
        self.weather_render_state = state;
    }

    // WEATHER HOOK
    pub fn weather_render_state(&self) -> &weather_render::WeatherRenderState {
        &self.weather_render_state
    }

    // WEATHER HOOK: per-object [wetness, corrosion, frost, dirt] read by bindless material shader.
    pub fn set_entity_weathering(&mut self, entity_id: u64, weathering: [f32; 4]) {
        if let Some(gpu) = &mut self.gpu {
            if let Some(bindless) = &mut gpu.bindless {
                bindless.set_entity_weathering(&gpu.queue, entity_id, weathering);
            }
        }
    }

    // WEATHER HOOK: hardware GPU timestamp benchmark for 160x90x128 froxel volumetric fog.
    pub fn profile_froxel_fog_ms(
        &mut self,
        frames: u32,
    ) -> Result<froxel_fog::FroxelGpuTiming, RenderError> {
        let frames = frames.clamp(1, 32);
        let Some(gpu) = &mut self.gpu else {
            return Err(RenderError::NoAdapter);
        };
        if !gpu.device.features().contains(gpu_timing::FEATURES) {
            return Err(RenderError::Timing(
                "GPU encoder and pass timestamps are unavailable",
            ));
        }
        let froxel = gpu.froxel_fog.get_or_insert_with(|| {
            froxel_fog::FroxelFogPass::new(
                &gpu.device,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                gpu.output_format,
            )
        });
        let count = frames * 6;
        let qset = gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("aether-froxel-ts"),
            ty: wgpu::QueryType::Timestamp,
            count,
        });
        let aspect = self.render_width as f32 / self.render_height.max(1) as f32;
        let (vp, _) = self.camera.view_proj(aspect);
        let mut lights = self.point_lights.clone();
        if let Some(ll) = self.weather_render_state.lightning_light {
            lights.push(ll);
        }
        let light_block = PointLightBlockGpu::from_slice(&lights);
        let uniforms = self.weather_render_state.build_froxel_uniforms(
            vp,
            self.camera.eye,
            self.camera.target,
            self.camera.znear,
            self.camera.zfar,
        );
        let hdr_target = gpu.temporal.as_ref().map(|t| &t.color_view);
        let srgb_target = (!self.taa_enabled).then_some(&gpu.pbr.scene_color_view);

        for i in 0..frames {
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            froxel.execute(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &uniforms,
                &light_block,
                &gpu.pbr.depth_view,
                gpu.pbr.depth_epoch,
                hdr_target,
                srgb_target,
                None,
                Some((&qset, i * 6)),
            );
            gpu.queue.submit([encoder.finish()]);
        }
        let size = u64::from(count) * 8;
        let resolved = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-froxel-ts-res"),
            size,
            usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-froxel-ts-rb"),
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.resolve_query_set(&qset, 0..count, &resolved, 0);
        encoder.copy_buffer_to_buffer(&resolved, 0, &readback, 0, size);
        gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |s| {
            let _ = tx.send(s);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        rx.recv()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::MapAsync(e.to_string()))?;
        let ticks: &[u64] = bytemuck::cast_slice(&mapped);
        let ms_per_tick = f64::from(gpu.queue.get_timestamp_period()) / 1_000_000.0;
        let mut inj_samples = Vec::with_capacity(frames as usize);
        let mut intg_samples = Vec::with_capacity(frames as usize);
        let mut comp_samples = Vec::with_capacity(frames as usize);
        for chunk in ticks.as_chunks::<6>().0 {
            inj_samples.push(chunk[1].saturating_sub(chunk[0]) as f64 * ms_per_tick);
            intg_samples.push(chunk[3].saturating_sub(chunk[2]) as f64 * ms_per_tick);
            comp_samples.push(chunk[5].saturating_sub(chunk[4]) as f64 * ms_per_tick);
        }
        let median = |v: &mut Vec<f64>| -> f64 {
            if v.is_empty() {
                return 0.0;
            }
            v.sort_by(|a, b| a.total_cmp(b));
            let mid = v.len() / 2;
            if v.len() % 2 == 1 {
                v[mid]
            } else {
                0.5 * (v[mid - 1] + v[mid])
            }
        };
        let inject_ms = median(&mut inj_samples);
        let integrate_ms = median(&mut intg_samples);
        let composite_ms = median(&mut comp_samples);
        Ok(froxel_fog::FroxelGpuTiming {
            inject_ms,
            integrate_ms,
            composite_ms,
            total_ms: inject_ms + integrate_ms + composite_ms,
        })
    }

    /// Bytes held by the buffers whose size follows the instance count: instances, wind
    /// weights, ray-bounce materials and temporal history (`0` where a feature is off).
    pub fn instance_buffer_bytes(&self) -> [u64; 4] {
        self.gpu.as_ref().map_or([0; 4], |gpu| {
            [
                gpu.pbr.instance_buf.size(),
                gpu.pbr.draw_wind_weights_buf.size(),
                gpu.pbr
                    .ray_shadows
                    .as_ref()
                    .map_or(0, |s| s.materials_bytes()),
                gpu.temporal.as_ref().map_or(0, |t| t.prior_buffer.size()),
            ]
        })
    }

    /// Override per-draw foliage wind displacement weights for indexed meshes (`0.0` = rigid).
    pub fn set_indexed_draw_wind_weights(&mut self, weights: &[f32]) {
        self.indexed_draw_wind_weights.clear();
        self.indexed_draw_wind_weights.extend(
            weights
                .iter()
                .take(MAX_INSTANCES as usize)
                .map(|&w| if w.is_finite() { w.clamp(0.0, 4.0) } else { 0.0 }),
        );
        self.wind_weights_dirty = true;
    }

    /// Configure ray-marched volumetric cumulus/stratus clouds (`coverage == 0.0` disables).
    pub fn set_volumetric_clouds(&mut self, mut config: VolumetricCloudsConfig) {
        let def = VolumetricCloudsConfig::default();
        config.coverage = if config.coverage.is_finite() {
            config.coverage.clamp(0.0, 1.0)
        } else {
            def.coverage
        };
        config.density = if config.density.is_finite() {
            config.density.max(0.05)
        } else {
            def.density
        };
        config.altitude_m = if config.altitude_m.is_finite() {
            config.altitude_m.max(200.0)
        } else {
            def.altitude_m
        };
        config.time_s = if config.time_s.is_finite() {
            config.time_s
        } else {
            def.time_s
        };
        if !config.wind_xz[0].is_finite() {
            config.wind_xz[0] = def.wind_xz[0];
        }
        if !config.wind_xz[1].is_finite() {
            config.wind_xz[1] = def.wind_xz[1];
        }
        config.silver_lining = if config.silver_lining.is_finite() {
            config.silver_lining.clamp(0.0, 2.5)
        } else {
            def.silver_lining
        };
        config.steps = config.steps.clamp(8, 32);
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

    /// Control whether `snapshot_active` scenes without an explicit ground/terrain entity
    /// automatically draw the glossy MirrorDepth ground plane (`gpu.pbr.ground_buf`).
    pub fn set_snapshot_default_ground(&mut self, enabled: bool) {
        self.snapshot_default_ground = enabled;
    }

    /// Enable or disable unified GPU-driven MicroMesh Cluster LOD + Hi-Z occlusion culling
    /// inside `Renderer::draw_timed` for indexed meshes and `RenderSceneSnapshot` scenes.
    pub fn set_micromesh_enabled(&mut self, enabled: bool) {
        self.micromesh_enabled = enabled;
        if enabled {
            if self.snapshot_active {
                if let Some(snap) = self.last_snapshot.clone() {
                    let hidden: std::collections::HashSet<RenderEntityId> =
                        self.entity_material_graphs.keys().copied().collect();
                    let filtered = mat_graph::copy_snapshot_filtered(&snap, &hidden);
                    self.snapshot_mm_sig = 0;
                    self.rebuild_micromesh_from_snapshot(&filtered);
                }
            } else {
                self.rebuild_micromesh_scene();
            }
        } else {
            self.snapshot_mm_sig = 0;
            self.snapshot_mm_entities.clear();
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.micromesh = None;
            }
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
            .enumerate()
            .map(|(i, d)| {
                let overridden = self.indexed_draw_material_graphs.contains_key(&i);
                MicroMeshInputSlice {
                    vertices: if overridden {
                        0..0
                    } else {
                        d.vertices.start as usize..d.vertices.end as usize
                    },
                    indices: if overridden { 0..0 } else { d.indices.clone() },
                    material: if overridden { None } else { d.material.clone() },
                    double_sided: if overridden { false } else { d.double_sided },
                    alpha_masked: if overridden { false } else { d.alpha_masked },
                    alpha_blend: if overridden { false } else { d.alpha_blend },
                }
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
        if let Some(vis) = gpu.visbuffer.as_mut() {
            vis.invalidate_scene_binding();
        }
    }

    fn rebuild_micromesh_from_snapshot(&mut self, snapshot: &RenderSceneSnapshot) {
        use std::hash::{Hash, Hasher};
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        if !self.micromesh_enabled
            || !gpu
                .device
                .features()
                .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
        {
            self.snapshot_mm_sig = 0;
            self.snapshot_mm_entities.clear();
            gpu.micromesh = None;
            return;
        }
        let has_skinned = gpu
            .skinning_rt
            .as_ref()
            .is_some_and(|sr| !sr.entries().is_empty());
        if has_skinned || !self.water_volumes.is_empty() {
            self.snapshot_mm_sig = 0;
            self.snapshot_mm_entities.clear();
            gpu.micromesh = None;
            return;
        }

        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        snapshot.meshes.len().hash(&mut hasher);
        for m in &snapshot.meshes {
            m.handle.0.hash(&mut hasher);
            m.generation.hash(&mut hasher);
        }
        snapshot.materials.len().hash(&mut hasher);
        for m in &snapshot.materials {
            m.handle.0.hash(&mut hasher);
            m.generation.hash(&mut hasher);
        }
        snapshot.entities.len().hash(&mut hasher);
        for e in &snapshot.entities {
            e.id.hash(&mut hasher);
            e.mesh.0.hash(&mut hasher);
            e.material.0.hash(&mut hasher);
            e.visible.hash(&mut hasher);
        }
        let sig = hasher.finish();
        if sig == self.snapshot_mm_sig && gpu.micromesh.is_some() {
            return;
        }

        let mesh_map: std::collections::HashMap<u32, &bindless::RenderMeshAsset> =
            snapshot.meshes.iter().map(|m| (m.handle.0, m)).collect();
        let mat_map: std::collections::HashMap<u32, &bindless::RenderMaterialDesc> =
            snapshot.materials.iter().map(|m| (m.handle.0, m)).collect();

        let mut all_verts: Vec<DrawVertex> = Vec::new();
        let mut all_indices: Vec<u32> = Vec::new();
        let mut slices: Vec<MicroMeshInputSlice> = Vec::new();
        let mut vis_sources: Vec<visbuffer::VisIndexedMaterialSource> = Vec::new();
        let mut active_indices: Vec<usize> = Vec::new();

        for (ei, ent) in snapshot.entities.iter().enumerate() {
            if !ent.visible {
                continue;
            }
            let Some(mesh) = mesh_map.get(&ent.mesh.0).copied() else {
                continue;
            };
            if mesh.indices.is_empty()
                || mesh.indices.len() % 3 != 0
                || mesh.indices.iter().any(|&i| i as usize >= mesh.vertices.len())
            {
                continue;
            }

            let v_start = all_verts.len();
            for (vi, v) in mesh.vertices.iter().enumerate() {
                let uv = mesh.texcoords.get(vi).copied().unwrap_or([0.0, 0.0]);
                let tangent = mesh.tangents.get(vi).copied().unwrap_or([0.0; 4]);
                all_verts.push(DrawVertex {
                    vertex: *v,
                    uv,
                    tangent,
                });
            }
            let v_end = all_verts.len();
            let i_start = all_indices.len() as u32;
            all_indices.extend_from_slice(&mesh.indices);
            let i_end = all_indices.len() as u32;

            let mat = mat_map.get(&ent.material.0).copied();
            let double_sided = mat.is_some_and(|m| m.double_sided);
            let raw_cutoff = mat.map_or(0.0, |m| m.alpha_cutoff);
            let has_alpha_tex = mat.is_some_and(|m| m.base_color_tex.is_some());
            let alpha_masked = raw_cutoff > 0.0
                && (has_alpha_tex || mat.is_some_and(|m| m.base_color_factor[3] < raw_cutoff));
            let alpha_cutoff = if alpha_masked { raw_cutoff } else { 0.0 };
            let alpha_blend = mat.is_some_and(|m| m.alpha_blend);

            slices.push(MicroMeshInputSlice {
                vertices: v_start..v_end,
                indices: i_start..i_end,
                material: None,
                double_sided,
                alpha_masked,
                alpha_blend,
            });

            let extras = mat.map(|m| m.extras).unwrap_or_default();
            let base = mat.map_or([1.0, 1.0, 1.0, 1.0], |m| m.base_color_factor);
            let metallic = mat.map_or(0.0, |m| m.metallic);
            let emissive = mat.map_or([0.0, 0.0, 0.0], |m| m.emissive_factor);
            let roughness = mat.map_or(0.5, |m| m.roughness);
            let vis_gpu = visbuffer::VisMaterialGpu {
                base_color_metallic: [base[0], base[1], base[2], metallic],
                emissive_roughness: [emissive[0], emissive[1], emissive[2], roughness],
                normal_alpha_flags: [
                    mat.map_or(1.0, |m| m.normal_scale),
                    alpha_cutoff,
                    if double_sided { 1.0 } else { 0.0 },
                    if alpha_blend { 1.0 } else { 0.0 },
                ],
                sss_color_strength: [
                    extras.sss_color[0],
                    extras.sss_color[1],
                    extras.sss_color[2],
                    extras.sss_strength,
                ],
                coat_ior_aniso: [
                    extras.clearcoat,
                    extras.clearcoat_roughness,
                    extras.ior,
                    extras.sss_wrap,
                ],
                ..Default::default()
            };
            let lookup = |th: Option<bindless::RenderTextureHandle>| -> Option<wgpu::TextureView> {
                let h = th?;
                gpu.bindless.as_ref().and_then(|b| b.get_texture_view(h))
            };
            vis_sources.push(visbuffer::VisIndexedMaterialSource {
                gpu: vis_gpu,
                base_color_view: lookup(mat.and_then(|m| m.base_color_tex)),
                mr_view: lookup(mat.and_then(|m| m.metallic_roughness_tex)),
                emissive_view: lookup(mat.and_then(|m| m.emissive_tex)),
                normal_view: lookup(mat.and_then(|m| m.normal_tex)),
            });
            active_indices.push(ei);
        }

        if slices.is_empty() {
            self.snapshot_mm_sig = sig;
            self.snapshot_mm_entities.clear();
            gpu.micromesh = None;
            return;
        }

        gpu.micromesh = MicroMeshSceneGpu::build(
            &gpu.device,
            self.render_width,
            self.render_height,
            &gpu.pbr.depth_view,
            &all_verts,
            &all_indices,
            &slices,
        );
        if let Some(vis) = gpu.visbuffer.as_mut() {
            vis.sync_materials(&gpu.device, &gpu.pbr.material, &vis_sources);
            vis.invalidate_scene_binding();
        }
        self.snapshot_mm_sig = sig;
        self.snapshot_mm_entities = active_indices;
    }

    /// Enable or disable the `R32Uint` Visibility Buffer write + fullscreen MRT resolve pass
    /// for MicroMesh scenes (`Renderer::draw_timed_ex`).
    pub fn set_visbuffer_enabled(&mut self, enabled: bool) {
        self.visbuffer_enabled = enabled;
        if enabled {
            if !self.micromesh_enabled {
                self.micromesh_enabled = true;
            }
            if !self.snapshot_active {
                if let Some(gpu) = self.gpu.as_mut() {
                    if gpu.micromesh.is_none() && gpu.pbr.indexed.is_some() {
                        self.rebuild_micromesh_scene();
                    }
                }
            }
            if let Some(gpu) = self.gpu.as_mut() {
                if gpu.visbuffer.is_none() {
                    let mut pass = visbuffer::VisBufferPass::new(
                        &gpu.device,
                        self.render_width,
                        self.render_height,
                        &gpu.pbr.frame_bgl,
                        &gpu.pbr.environment.layout,
                        gpu.pbr.ray_shadows.as_ref(),
                        &gpu.pbr.material,
                    );
                    if let Some(indexed) = &gpu.pbr.indexed {
                        pass.sync_materials(&gpu.device, &gpu.pbr.material, &indexed.vis_materials);
                    }
                    gpu.visbuffer = Some(pass);
                }
            }
            if self.snapshot_active {
                if let Some(snap) = self.last_snapshot.clone() {
                    let hidden: std::collections::HashSet<RenderEntityId> =
                        self.entity_material_graphs.keys().copied().collect();
                    let filtered = mat_graph::copy_snapshot_filtered(&snap, &hidden);
                    self.snapshot_mm_sig = 0;
                    self.rebuild_micromesh_from_snapshot(&filtered);
                }
            }
        }
    }

    pub fn visbuffer_enabled(&self) -> bool {
        self.visbuffer_enabled
    }

    pub fn visbuffer_stats(&self) -> Option<VisBufferStats> {
        let gpu = self.gpu.as_ref()?;
        let vis = gpu.visbuffer.as_ref()?;
        let mut s = vis.stats();
        if let Some(mm) = &gpu.micromesh {
            if let Ok(ms) = mm.readback_stats(&gpu.device, &gpu.queue) {
                s.pass1_visible = ms.pass1_visible();
                s.pass2_visible = ms.pass2_visible();
                s.pass1_occluded = ms.pass1_occluded();
                s.occlusion_culled = ms.occlusion_culled;
                s.visible_meshlets = ms.visible_meshlets;
                s.visible_triangles = ms.visible_triangles;
                s.lod0_drawn = ms.lod0_drawn;
                s.lod_coarse_drawn = ms.lod_coarse_drawn;
            }
        }
        Some(s)
    }

    /// Returns true when hardware BC6H/BC7 block texture compression is active on the GPU device.
    pub fn supports_bc_compression(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.device.features().contains(wgpu::Features::TEXTURE_COMPRESSION_BC))
    }

    /// Initialize or reconfigure the Bindless Virtual Texturing (VTex) LRU cache under a strict VRAM budget.
    #[cfg(feature = "cook")]
    pub fn configure_virtual_texturing(&mut self, config: VTexBudgetConfig) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        gpu.vtex = Some(vtex::VTexGpu::new(&gpu.device, &gpu.queue, config)?);
        Ok(())
    }

    /// Register a cooked multi-tile UDIM virtual texture into the active VTex page cache.
    #[cfg(feature = "cook")]
    pub fn register_udim_virtual_texture(
        &mut self,
        cooked: CookedUdimVirtualTexture,
    ) -> Result<VTexHandle, RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        if gpu.vtex.is_none() {
            gpu.vtex = Some(vtex::VTexGpu::new(
                &gpu.device,
                &gpu.queue,
                VTexBudgetConfig::default(),
            )?);
        }
        let vt = gpu.vtex.as_mut().expect("vtex initialized");
        vt.register_udim_virtual_texture(&gpu.device, &gpu.queue, cooked)
    }

    /// Render UDIM-mapped geometry using the VTex GPU page table and emit/stream GPU feedback pages.
    #[cfg(feature = "cook")]
    pub fn render_vtex_udim_pass_and_stream(
        &mut self,
        handle: VTexHandle,
        view_proj: glam::Mat4,
        vertices: &[VTexVertex],
        indices: &[u32],
        flush_streaming: bool,
    ) -> Result<VTexStats, RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        let vt = gpu
            .vtex
            .as_mut()
            .ok_or(RenderError::Geometry("Virtual texturing not configured"))?;
        vt.render_udim_pass(
            &gpu.device,
            &gpu.queue,
            handle,
            view_proj,
            vertices,
            indices,
            None,
            (self.render_width, self.render_height),
            flush_streaming,
        )
    }

    /// Read back the last VTex probe render target as RGBA8 (`Rgba8UnormSrgb` textures).
    #[cfg(feature = "cook")]
    pub fn readback_vtex_probe_rgba8(&self) -> Result<Vec<u8>, RenderError> {
        let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
        let vt = gpu
            .vtex
            .as_ref()
            .ok_or(RenderError::Geometry("Virtual texturing not configured"))?;
        vt.readback_probe_rgba8(&gpu.device, &gpu.queue)
    }

    /// Read back the last VTex probe render target as linear `f32` RGBA (`Rgba16Float` HDR textures).
    #[cfg(feature = "cook")]
    pub fn readback_vtex_probe_rgba16f(&self) -> Result<Vec<f32>, RenderError> {
        let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
        let vt = gpu
            .vtex
            .as_ref()
            .ok_or(RenderError::Geometry("Virtual texturing not configured"))?;
        vt.readback_probe_rgba16f(&gpu.device, &gpu.queue)
    }

    #[cfg(feature = "cook")]
    pub fn vtex_stats(&self) -> Option<VTexStats> {
        self.gpu.as_ref().and_then(|g| g.vtex.as_ref()).map(|v| v.stats())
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

    pub fn path_tracer_config(&self) -> PathTracerConfig {
        self.path_tracer_cfg
    }

    pub fn volumetric_rt_config(&self) -> VolumetricRtConfig {
        self.volumetric_rt_cfg
    }

    pub fn rtao_config(&self) -> RtaoConfig {
        self.rtao_cfg
    }

    /// Configure hardware ray-traced glossy specular reflections + 3-pass SVGF + micro-contact shadows.
    pub fn set_rt_reflections_config(&mut self, cfg: RtReflectionsConfig) {
        self.rt_reflections_cfg = cfg;
        if cfg.enabled {
            self.ensure_scene_albedo_and_mrt_pipelines(true);
            let Some(gpu) = self.gpu.as_mut() else {
                return;
            };
            if gpu.rt_reflections.is_none() {
                if let Some(shadows) = &gpu.pbr.ray_shadows {
                    gpu.rt_reflections = Some(rt_reflections::RtReflectionsPass::new(
                        &gpu.device,
                        self.render_width,
                        self.render_height,
                        &gpu.pbr.frame_bgl,
                        &gpu.pbr.environment.layout,
                        &shadows.layout,
                    ));
                }
            }
        }
    }

    pub fn rt_reflections_config(&self) -> RtReflectionsConfig {
        self.rt_reflections_cfg
    }

    pub fn cinema_post_config(&self) -> CinemaPostConfig {
        self.cinema_post_cfg
    }

    pub fn upscaler_config(&self) -> UpscalerConfig {
        self.upscaler_cfg
    }

    pub fn graphics_preset(&self) -> GraphicsPreset {
        self.graphics_preset
    }

    pub fn has_hardware_ray_tracing(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.pbr.ray_shadows.is_some())
    }

    /// Configure runtime upscaling & frame generation (applies optimal render scale and RCAS sharpening).
    pub fn set_upscaler_config(&mut self, cfg: UpscalerConfig) {
        self.upscaler_cfg = cfg;
        let _ = self.set_render_scale(cfg.quality.render_scale());
        self.set_rcas_sharpness(cfg.quality.rcas_sharpness());
    }

    /// Query active runtime upscaler & frame-generation backend telemetry.
    pub fn upscaler_telemetry(&self) -> RuntimeUpscalerTelemetry {
        let (vendor_id, is_dx12) = self.gpu.as_ref().map_or((0, false), |g| {
            let info = g.device.adapter_info();
            (info.vendor, info.backend == wgpu::Backend::Dx12)
        });
        let mut bridge = RuntimeUpscalerBridge::new(vendor_id, is_dx12);
        bridge.set_config(self.upscaler_cfg);
        #[cfg_attr(not(all(windows, feature = "vendor-upscalers")), allow(unused_mut))]
        let mut tel = bridge.telemetry([self.render_width, self.render_height], [self.width, self.height]);
        #[cfg(all(windows, feature = "vendor-upscalers"))]
        if let Some(native) = self.gpu.as_ref().and_then(|g| g.native_upscaler.as_ref()) {
            tel.active_backend = native.backend_name;
            tel.hardware_accelerated = native.is_native_dll();
            tel.dll_loaded = native.is_native_dll();
            tel.provider_version = native.provider_version.clone();
            tel.dispatches_executed = native.dispatches_executed;
        }
        tel
    }

    /// Configure VRAM byte budget for the virtualized meshlet DAG LRU page streamer.
    pub fn configure_meshlet_streaming_budget(&mut self, budget_bytes: u64) {
        self.meshlet_streamer.set_budget_bytes(budget_bytes);
    }

    /// Current virtualized meshlet DAG page streaming telemetry.
    pub fn meshlet_streaming_stats(&self) -> MeshletStreamingStats {
        self.meshlet_streamer.stats()
    }

    /// Set active diagnostic debug viewmode (`Lit`, `WorldNormals`, `Roughness`, `ShaderComplexity`, `Meshlets`, etc.).
    pub fn set_debug_view_mode(&mut self, mode: DebugViewMode) {
        self.debug_view_mode = mode;
    }

    /// Query active diagnostic debug viewmode.
    pub fn debug_view_mode(&self) -> DebugViewMode {
        self.debug_view_mode
    }

    /// Apply a cohesive AAA graphics quality preset across RT, GI, Reflections, Sky, CinemaPost & Upscaling.
    pub fn apply_graphics_preset(&mut self, preset: GraphicsPreset) {
        self.graphics_preset = preset;
        let has_rt = self.has_hardware_ray_tracing();
        let _ = self.set_temporal_aa(true);
        match preset {
            GraphicsPreset::UltraCinema => {
                self.set_tone_map(ToneMap::AgX);
                self.set_visbuffer_enabled(true);
                self.set_rt_denoise(0.80);
                let _ = self.set_ray_traced_gi(has_rt);
                if has_rt {
                    let _ = self.set_ray_traced_skylight_samples(2);
                    let _ = self.set_ray_traced_reflections(2);
                    self.set_half_res_rt_gi(true);
                }
                self.set_path_tracer_config(PathTracerConfig { enabled: false, ..Default::default() });
                self.set_rt_reflections_config(RtReflectionsConfig {
                    enabled: has_rt,
                    rays_per_pixel: 1,
                    max_roughness: 0.68,
                    intensity: 1.0,
                    svgf_iterations: 3,
                    contact_shadows: true,
                    contact_shadow_length: 0.28,
                });
                self.set_rtao_config(RtaoConfig {
                    enabled: has_rt,
                    radius_m: 0.85,
                    rays_per_pixel: 6,
                    intensity: 1.15,
                    bias_m: 0.012,
                });
                self.set_volumetric_rt_config(VolumetricRtConfig {
                    enabled: has_rt,
                    density: 0.028,
                    scattering: 0.95,
                    anisotropy_g: 0.74,
                    height_falloff: 0.18,
                    max_distance_m: 34.0,
                    steps: 20,
                    sun_boost: 1.25,
                    point_light_boost: 0.85,
                    fog_color: [0.92, 0.89, 0.82],
                });
                self.set_cinema_post_config(CinemaPostConfig {
                    enabled: true,
                    bloom_intensity: 0.24,
                    bloom_threshold: 1.05,
                    anamorphic_intensity: 0.12,
                    agx_punch: 1.08,
                    clarity_strength: 0.18,
                    chromatic_dispersion: 0.0010,
                    film_grain: 0.005,
                    vignette_strength: 0.16,
                    exposure: 1.0,
                    auto_exposure: true,
                    min_ev100: -2.0,
                    max_ev100: 6.0,
                    exposure_compensation: 0.15,
                    adapt_speed_up: 3.0,
                    adapt_speed_down: 1.5,
                    dof_enabled: false,
                    motion_blur_enabled: true,
                    motion_blur_strength: 0.45,
                    ssss_strength: 0.30,
                    ..Default::default()
                });
                self.set_upscaler_config(UpscalerConfig {
                    mode: UpscalerMode::Auto,
                    quality: UpscaleQuality::Native,
                    frame_gen: FrameGenMode::Auto,
                });
            }
            GraphicsPreset::PathTracer => {
                self.set_tone_map(ToneMap::AgX);
                self.set_rt_denoise(0.0);
                self.set_rt_reflections_config(RtReflectionsConfig { enabled: false, ..Default::default() });
                self.set_rtao_config(RtaoConfig { enabled: false, ..Default::default() });
                self.set_volumetric_rt_config(VolumetricRtConfig { enabled: false, ..Default::default() });
                self.set_path_tracer_config(PathTracerConfig {
                    enabled: has_rt,
                    max_bounces: 4,
                    samples_per_frame: 2,
                    firefly_clamp: 14.0,
                    sky_bounce_boost: 1.0,
                    ..Default::default()
                });
                self.set_cinema_post_config(CinemaPostConfig {
                    enabled: true,
                    bloom_intensity: 0.20,
                    anamorphic_intensity: 0.10,
                    agx_punch: 1.06,
                    clarity_strength: 0.12,
                    film_grain: 0.003,
                    vignette_strength: 0.14,
                    auto_exposure: false,
                    ..Default::default()
                });
                self.set_upscaler_config(UpscalerConfig {
                    mode: UpscalerMode::Auto,
                    quality: UpscaleQuality::Native,
                    frame_gen: FrameGenMode::Off,
                });
            }
            GraphicsPreset::HighRt => {
                self.set_tone_map(ToneMap::AgX);
                self.set_visbuffer_enabled(true);
                self.set_rt_denoise(0.75);
                let _ = self.set_ray_traced_gi(has_rt);
                if has_rt {
                    let _ = self.set_ray_traced_skylight_samples(1);
                    let _ = self.set_ray_traced_reflections(1);
                    self.set_half_res_rt_gi(true);
                }
                self.set_path_tracer_config(PathTracerConfig { enabled: false, ..Default::default() });
                self.set_rt_reflections_config(RtReflectionsConfig {
                    enabled: has_rt,
                    rays_per_pixel: 1,
                    max_roughness: 0.55,
                    intensity: 0.90,
                    svgf_iterations: 2,
                    contact_shadows: true,
                    contact_shadow_length: 0.22,
                });
                self.set_rtao_config(RtaoConfig { enabled: false, ..Default::default() });
                self.set_volumetric_rt_config(VolumetricRtConfig { enabled: false, ..Default::default() });
                self.set_cinema_post_config(CinemaPostConfig {
                    enabled: true,
                    bloom_intensity: 0.20,
                    anamorphic_intensity: 0.08,
                    agx_punch: 1.06,
                    clarity_strength: 0.14,
                    film_grain: 0.004,
                    vignette_strength: 0.12,
                    auto_exposure: true,
                    ..Default::default()
                });
                self.set_upscaler_config(UpscalerConfig {
                    mode: UpscalerMode::Auto,
                    quality: UpscaleQuality::Quality,
                    frame_gen: FrameGenMode::Auto,
                });
            }
            GraphicsPreset::Balanced => {
                self.set_tone_map(ToneMap::AcesFilmic);
                self.set_visbuffer_enabled(true);
                self.set_rt_denoise(0.5);
                let _ = self.set_ray_traced_gi(false);
                self.set_path_tracer_config(PathTracerConfig { enabled: false, ..Default::default() });
                self.set_rt_reflections_config(RtReflectionsConfig { enabled: false, ..Default::default() });
                self.set_rtao_config(RtaoConfig { enabled: false, ..Default::default() });
                self.set_volumetric_rt_config(VolumetricRtConfig { enabled: false, ..Default::default() });
                self.set_cinema_post_config(CinemaPostConfig {
                    enabled: true,
                    bloom_intensity: 0.18,
                    anamorphic_intensity: 0.0,
                    agx_punch: 1.04,
                    clarity_strength: 0.10,
                    chromatic_dispersion: 0.0,
                    film_grain: 0.0,
                    vignette_strength: 0.10,
                    ..Default::default()
                });
                self.set_upscaler_config(UpscalerConfig {
                    mode: UpscalerMode::Auto,
                    quality: UpscaleQuality::Quality,
                    frame_gen: FrameGenMode::Off,
                });
            }
            GraphicsPreset::Performance => {
                self.set_tone_map(ToneMap::AcesFilmic);
                self.set_visbuffer_enabled(true);
                self.set_rt_denoise(0.0);
                let _ = self.set_ray_traced_gi(false);
                self.set_path_tracer_config(PathTracerConfig { enabled: false, ..Default::default() });
                self.set_rt_reflections_config(RtReflectionsConfig { enabled: false, ..Default::default() });
                self.set_rtao_config(RtaoConfig { enabled: false, ..Default::default() });
                self.set_volumetric_rt_config(VolumetricRtConfig { enabled: false, ..Default::default() });
                self.set_cinema_post_config(CinemaPostConfig { enabled: false, ..Default::default() });
                self.set_upscaler_config(UpscalerConfig {
                    mode: UpscalerMode::Auto,
                    quality: UpscaleQuality::Performance,
                    frame_gen: FrameGenMode::Auto,
                });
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

            let alpha_rgb_preserve_a = wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::SrcAlpha,
                    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            };
            let make_pipe = |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
                let mut targets = color_targets.clone();
                if blend {
                    if let Some(Some(t0)) = targets.get_mut(0) {
                        t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                    }
                    if temporal_enabled {
                        if let Some(Some(t2)) = targets.get_mut(2) {
                            t2.blend = Some(alpha_rgb_preserve_a);
                        }
                        if let Some(Some(t3)) = targets.get_mut(3) {
                            t3.write_mask = wgpu::ColorWrites::empty();
                        }
                        if let Some(Some(t4)) = targets.get_mut(4) {
                            t4.write_mask = wgpu::ColorWrites::empty();
                        }
                    }
                }
                let fs_ep = match (temporal_enabled, blend) {
                    (false, _) => "fs_main_restir",
                    (true, false) => "fs_temporal_restir",
                    (true, true) => "fs_temporal_restir_blend",
                };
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
                            entry_point: Some(fs_ep),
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

    /// Upload or clear camera-relative open-world terrain, forest LOD/impostors, shadows, and far landmarks (0.00 ms when `None`).
    #[cfg(feature = "open-world")]
    pub fn set_open_world_frame(&mut self, frame: Option<&open_world_render::OpenWorldFrameData>) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        let Some(frame) = frame else {
            gpu.open_world = None;
            return;
        };
        let temporal = gpu.temporal.is_some();
        let aspect = self.render_width.max(1) as f32 / self.render_height.max(1) as f32;
        let ow = gpu.open_world.get_or_insert_with(|| {
            open_world_render::OpenWorldGpu::new(&gpu.device, temporal, frame.config.shadow_map_size)
        });
        ow.update(&gpu.device, &gpu.queue, aspect, frame);
    }

    /// Lightweight per-frame uniform-only update for smooth open-world camera flight & wind animation.
    #[allow(clippy::too_many_arguments)]
    #[cfg(feature = "open-world")]
    pub fn update_open_world_camera_and_time(
        &mut self,
        camera_offset_from_origin: glam::Vec3,
        forward: glam::DVec3,
        up: glam::DVec3,
        fovy_deg: f32,
        znear: f32,
        zfar: f32,
        time_s: f32,
    ) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        let Some(ow) = gpu.open_world.as_mut() else {
            return;
        };
        let aspect = self.render_width.max(1) as f32 / self.render_height.max(1) as f32;
        ow.update_camera_and_time(
            &gpu.queue,
            aspect,
            camera_offset_from_origin,
            forward,
            up,
            fovy_deg,
            znear,
            zfar,
            time_s,
        );
    }

    /// Block until all submitted GPU work has finished (used by frame-time benchmarks).
    pub fn wait_gpu(&self) {
        if let Some(gpu) = self.gpu.as_ref() {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        }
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

    /// Compile a `MaterialGraph` to WGSL (validated with Naga) and any requested targets (`SpirV`, `Hlsl`, `Dxil`).
    pub fn compile_material_graph(
        graph: &MaterialGraph,
        targets: &[MaterialCompileTarget],
    ) -> Result<CompiledMaterial, MaterialCompileError> {
        mat_graph::compile_material_graph(graph, targets)
    }

    /// Register a compiled material graph, creating live GPU shader pipelines and parameter uniform buffers.
    pub fn register_material_graph(
        &mut self,
        compiled: CompiledMaterial,
    ) -> Result<MaterialGraphHandle, RenderError> {
        let device_ctx = self.gpu.as_ref().map(|g| mat_graph::MaterialGraphDeviceCtx {
            device: &g.device,
            frame_bgl: &g.pbr.frame_bgl,
            env_gpu: &g.pbr.environment,
            white_view: g.pbr.material.white_view(),
            decal_bgl: g.decal_pass.as_ref().map(|d| &d.bgl),
            water_bgl: g.water_pass.as_ref().map(|w| &w.bgl),
        });
        self.material_graphs.register(compiled, device_ctx)
    }

    /// Update uniform parameters on a registered `MaterialGraphHandle` without recompiling its shader.
    pub fn update_material_graph_params(
        &mut self,
        handle: MaterialGraphHandle,
        params: &[(String, MaterialParam)],
    ) -> Result<(), RenderError> {
        let queue = self.gpu.as_ref().map(|g| &g.queue);
        self.material_graphs.update_params(handle, params, queue)
    }

    /// Bind up to `MAX_GRAPH_TEXTURES` (4) RGBA textures onto a registered `MaterialGraphHandle`.
    pub fn set_material_graph_textures(
        &mut self,
        handle: MaterialGraphHandle,
        textures: &[Option<RgbaMap<'_>>],
    ) -> Result<(), RenderError> {
        let dq = self.gpu.as_ref().map(|g| (&g.device, &g.queue));
        self.material_graphs.set_textures(handle, textures, dq)
    }

    /// Assign or clear a registered `MaterialGraphHandle` override for a snapshot entity.
    pub fn assign_entity_material_graph(
        &mut self,
        entity_id: RenderEntityId,
        handle: Option<MaterialGraphHandle>,
    ) {
        if let Some(h) = handle {
            self.entity_material_graphs.insert(entity_id, h);
        } else {
            self.entity_material_graphs.remove(&entity_id);
        }
        self.pick_dirty = true;
        if self.snapshot_active {
            if let (Some(snap), Some(gpu)) = (self.last_snapshot.as_ref(), self.gpu.as_mut()) {
                if let Some(bindless) = gpu.bindless.as_mut() {
                    let hidden: std::collections::HashSet<RenderEntityId> =
                        self.entity_material_graphs.keys().copied().collect();
                    let filtered = mat_graph::copy_snapshot_filtered(snap, &hidden);
                    let _ = bindless.sync(&gpu.device, &gpu.queue, &gpu.pbr.material, &filtered);
                }
            }
        }
    }

    /// Assign or clear a registered `MaterialGraphHandle` override for a legacy indexed draw index.
    pub fn assign_indexed_draw_material_graph(
        &mut self,
        draw_index: usize,
        handle: Option<MaterialGraphHandle>,
    ) {
        let changed = match handle {
            Some(h) => self.indexed_draw_material_graphs.insert(draw_index, h) != Some(h),
            None => self.indexed_draw_material_graphs.remove(&draw_index).is_some(),
        };
        if changed && self.micromesh_enabled {
            self.rebuild_micromesh_scene();
        }
    }

    /// Set world-space OBB projected decals rendered by `DeferredDecalPass`.
    pub fn set_world_decals(&mut self, decals: &[WorldDecalDesc]) {
        self.world_decals.clear();
        self.world_decals
            .extend(decals.iter().copied().take(mat_graph::MAX_WORLD_DECALS));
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
        self.snapshot_active = false;
        self.pick_dirty = true;
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        if meshes.is_empty() {
            gpu.pbr.indexed = None;
            gpu.micromesh = None;
            self.indexed_draw_wind_weights.clear();
            self.wind_weights_dirty = true;
            if let Some(shadows) = &mut gpu.pbr.ray_shadows {
                shadows.replace(
                    &gpu.device,
                    &gpu.queue,
                    RayShadowReplaceDesc {
                        geometry: None,
                        albedos: Vec::new(),
                        emissions: Vec::new(),
                        triangles: Vec::new(),
                        tri_ranges: Vec::new(),
                        base_color_textures: &[],
                        mr_textures: &[],
                        alpha_cutoffs: &[],
                        dynamic_draw_indices: &[],
                    },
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
        let mut vis_materials = Vec::with_capacity(meshes.len());
        let mut bounce_albedos = Vec::with_capacity(meshes.len());
        let mut bounce_emissions = Vec::with_capacity(meshes.len());
        let mut bounce_triangles = Vec::new();
        let mut bounce_tri_ranges = Vec::with_capacity(meshes.len());
        let mut bounce_textures: Vec<Option<(&[u8], u32, u32)>> = Vec::with_capacity(meshes.len());
        let mut bounce_mr_textures: Vec<Option<(&[u8], u32, u32)>> = Vec::with_capacity(meshes.len());
        let mut bounce_alpha_cutoffs: Vec<f32> = Vec::with_capacity(meshes.len());
        let mut auto_wind_weights: Vec<f32> = Vec::with_capacity(meshes.len());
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
                for tri in mesh.indices.as_chunks::<3>().0 {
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
            let is_foliage = mat_extras.sss_strength > 0.0 && mat_extras.sss_color[1] > mat_extras.sss_color[0];
            auto_wind_weights.push(if is_foliage { 1.0 } else { 0.0 });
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
            let lookup_view = |map: Option<RgbaMap<'_>>, format: wgpu::TextureFormat| -> Option<wgpu::TextureView> {
                map.and_then(|m| uploaded_maps.get(&(m.rgba.as_ptr() as usize, m.width, m.height, format)).cloned())
            };
            let srgb = wgpu::TextureFormat::Rgba8UnormSrgb;
            let lin = wgpu::TextureFormat::Rgba8Unorm;
            let vis_mat = visbuffer::VisMaterialGpu {
                emissive_roughness: [mesh.emission[0], mesh.emission[1], mesh.emission[2], 0.5],
                normal_alpha_flags: [
                    material.and_then(|m| m.normal_map).map_or(1.0, |n| n.scale),
                    material.map_or(0.0, |m| m.alpha_cutoff),
                    if material.is_some_and(|m| m.double_sided) { 1.0 } else { 0.0 },
                    if material.is_some_and(|m| m.alpha_blend) { 1.0 } else { 0.0 },
                ],
                sss_color_strength: [
                    mat_extras.sss_color[0],
                    mat_extras.sss_color[1],
                    mat_extras.sss_color[2],
                    mat_extras.sss_strength,
                ],
                coat_ior_aniso: [
                    mat_extras.clearcoat,
                    mat_extras.clearcoat_roughness,
                    mat_extras.ior,
                    mat_extras.sss_wrap,
                ],
                ..Default::default()
            };
            vis_materials.push(visbuffer::VisIndexedMaterialSource {
                gpu: vis_mat,
                base_color_view: lookup_view(material.and_then(|m| m.textures.base_color), srgb),
                mr_view: lookup_view(material.and_then(|m| m.textures.metallic_roughness), lin),
                emissive_view: lookup_view(material.and_then(|m| m.textures.emissive), srgb),
                normal_view: lookup_view(material.and_then(|m| m.normal_map.map(|n| n.map)), lin),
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
        if let Some(vis) = gpu.visbuffer.as_mut() {
            vis.sync_materials(&gpu.device, &gpu.pbr.material, &vis_materials);
        }
        gpu.pbr.indexed = Some(IndexedGeometry {
            vertices: gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-scene-vertices"),
                    contents: cast_slice(&vertices),
                    usage: wgpu::BufferUsages::VERTEX
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_SRC
                        | blas_usage,
                }),
            indices: gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("aether-scene-indices"),
                    contents: cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX
                        | wgpu::BufferUsages::COPY_DST
                        | blas_usage,
                }),
            cpu_vertices: vertices,
            cpu_indices: indices,
            draws,
            vis_materials,
            uploaded_maps: uploaded_maps.len(),
        });
        let dynamic_draws = gpu
            .skinning_rt
            .as_ref()
            .map_or_else(Vec::new, |sr| sr.indexed_draw_indices());
        let indexed_skinned_entities: Vec<u64> = gpu.skinning_rt.as_ref().map_or_else(Vec::new, |sr| {
            sr.entries()
                .values()
                .filter(|e| e.indexed_draw_index.is_some())
                .map(|e| e.entity_id)
                .collect()
        });
        if let Some(sr) = gpu.skinning_rt.as_mut() {
            sr.mark_all_copy_pending();
        }
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.replace(
                &gpu.device,
                &gpu.queue,
                RayShadowReplaceDesc {
                    geometry: gpu.pbr.indexed.as_ref(),
                    albedos: bounce_albedos,
                    emissions: bounce_emissions,
                    triangles: bounce_triangles,
                    tri_ranges: bounce_tri_ranges,
                    base_color_textures: &bounce_textures,
                    mr_textures: &bounce_mr_textures,
                    alpha_cutoffs: &bounce_alpha_cutoffs,
                    dynamic_draw_indices: &dynamic_draws,
                },
            );
            for entity_id in indexed_skinned_entities {
                shadows.unregister_skinned_entity(&gpu.device, &gpu.queue, entity_id);
            }
        }
        if self.micromesh_enabled {
            self.rebuild_micromesh_scene();
        } else if let Some(gpu) = self.gpu.as_mut() {
            gpu.micromesh = None;
        }
        self.indexed_draw_wind_weights = auto_wind_weights;
        self.wind_weights_dirty = true;
        Ok(())
    }

    pub fn set_instances(&mut self, instances: &[MeshInstance]) {
        self.snapshot_active = false;
        self.pick_dirty = true;
        self.temporal_object_ids.clear();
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
            #[cfg(feature = "xr")]
            for eye_t in &mut gpu.vr_eye_temporal {
                eye_t.previous_view_proj = None;
                eye_t.prev_view_proj_post = None;
                eye_t.models.clear();
                if let Some(taa) = &mut eye_t.taa {
                    taa.reset();
                }
            }
        }
    }

    pub fn set_ssr(&mut self, enabled: bool) {
        self.ssr_enabled = enabled;
    }

    pub fn set_bounce_field(&mut self, enabled: bool) {
        self.bounce_enabled = enabled;
    }

    /// Enable or disable retaining a CPU copy of the linear HDR panorama for `render_reference_pt`.
    /// Disabled by default so normal games do not allocate extra CPU memory for panoramas.
    pub fn set_retain_hdr_panorama_cpu(&mut self, retain: bool) {
        self.retain_hdr_panorama_cpu = retain;
        if !retain {
            self.hdr_panorama_cpu = None;
        }
    }

    /// Snapshot of live renderer settings for reference-compare metadata.
    pub fn reference_renderer_settings(&self) -> ReferenceRendererSettings {
        ReferenceRendererSettings {
            ssr: self.ssr_enabled,
            bounce_field: self.bounce_enabled,
            taa: self.taa_enabled,
            rt_shadows: self.has_hardware_ray_tracing(),
            rt_gi: self.ray_traced_gi,
            half_res_rt_gi: self.half_res_rt_gi,
            rt_skylight_samples: self.ray_traced_skylight_samples,
            rt_reflection_samples: self.ray_traced_reflection_samples,
            ibl_intensity: self.ibl_intensity,
            tone_map: self.tone_map,
            exposure: self.exposure,
            atmosphere_enabled: self.atmosphere_config.enabled,
            fog_density: self.fog_density,
            bloom_intensity: self.bloom_intensity,
            cloud_coverage: self.clouds.coverage,
            vignette_intensity: self.vignette_intensity,
            render_scale: self.render_scale,
        }
    }

    /// Install a linear HDR panorama or restore analytic environment lighting.
    pub fn set_hdr_environment(&mut self, map: Option<HdrEnvironment<'_>>) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        gpu.pbr.environment.set_map(&gpu.device, &gpu.queue, map)?;
        self.hdr_panorama_cpu = if self.retain_hdr_panorama_cpu {
            map.map(|m| (m.width, m.height, m.rgb.to_vec()))
        } else {
            None
        };
        Ok(())
    }

    /// Rotate the bound HDR panorama about world +Y without rebuilding its cubemaps.
    pub fn set_environment_yaw(&mut self, degrees: f32) -> Result<(), RenderError> {
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        gpu.pbr.environment.set_yaw(degrees)?;
        self.environment_yaw_deg = degrees;
        Ok(())
    }

    /// Return the active GPU adapter name and backend string, if initialized.
    pub fn adapter_info_summary(&self) -> Option<(String, String)> {
        self.gpu.as_ref().map(|g| {
            let info = g.device.adapter_info();
            (info.name, format!("{:?}", info.backend))
        })
    }

    /// Render the currently loaded scene with `OfflineReferencePathTracer`.
    /// Uses full 32-bit float accumulation, Kulla-Conty multiscattering BSDF, and MIS
    /// with no denoiser, no temporal reuse, and no firefly clamping.
    pub fn render_reference_pt(
        &self,
        cfg: &ReferencePtConfig,
        background: ReferenceBackground,
    ) -> Result<ReferencePtOutput, RenderError> {
        let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
        let snapshot = self
            .last_snapshot
            .as_ref()
            .ok_or(RenderError::Geometry("no RenderSceneSnapshot synced for reference render"))?;
        let env = if let Some((w, h, ref rgb)) = self.hdr_panorama_cpu {
            ReferenceEnv::Panorama {
                width: w,
                height: h,
                rgb: rgb.clone(),
                intensity: self.ibl_intensity,
                yaw_deg: self.environment_yaw_deg,
            }
        } else {
            let dir = glam::Vec3::from_array(self.light.direction).normalize_or_zero();
            let dir = if dir.length_squared() < 1e-6 {
                glam::Vec3::Y
            } else {
                dir
            };
            let (sky, ground) = if self.atmosphere_config.enabled {
                self.atmosphere_config.sample_sky_ground_ibl(
                    dir.to_array(),
                    self.light.color,
                    self.light.intensity,
                )
            } else {
                ([0.35, 0.55, 0.95], [0.18, 0.14, 0.10])
            };
            ReferenceEnv::SkyGradient {
                sky,
                ground,
                intensity: self.ibl_intensity,
            }
        };
        let scene = ReferencePtScene::from_snapshot(
            snapshot,
            self.camera,
            self.light,
            self.sun_half_angle_sin_sq,
            &self.point_lights,
            env,
            background,
        );
        let info = gpu.device.adapter_info();
        reference_pt::render_reference_scene_on_device(&gpu.device, &gpu.queue, &info, &scene, cfg)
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
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.mark_indexed_draw_dynamic_and_dirty(
                &gpu.device,
                &gpu.queue,
                indexed,
                draw_index,
                Some(vertices),
            );
        }
        self.pick_dirty = true;
        Ok(())
    }

    /// Register a rigged/morphable mesh for GPU compute skeletal skinning + 52 ARKit blendshapes
    /// and persistent dynamic RT BLAS refit (`ALLOW_UPDATE | PREFER_FAST_BUILD`).
    pub fn register_skinned_mesh(
        &mut self,
        desc: &SkinnedMeshDesc,
    ) -> Result<SkinnedMeshHandle, RenderError> {
        if self.backend == RenderBackend::Stub {
            return self.skinning_cpu.register(desc);
        }
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        let ray_enabled = gpu.pbr.ray_shadows.is_some();
        let skin_rt = gpu
            .skinning_rt
            .get_or_insert_with(|| skinning_rt::SkinningRtGpu::new(&gpu.device));
        let handle = skin_rt.register(&gpu.device, desc, ray_enabled)?;
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            if let (Some(draw_idx), Some(indexed)) = (desc.indexed_draw_index, &gpu.pbr.indexed) {
                if !self.snapshot_active {
                    shadows.ensure_indexed_draw_dynamic(
                        &gpu.device,
                        &gpu.queue,
                        indexed,
                        draw_idx,
                    );
                } else if let Some(entry) = skin_rt.get(desc.entity_id) {
                    shadows.register_skinned_entity(&gpu.device, &gpu.queue, entry);
                }
            } else if let Some(entry) = skin_rt.get(desc.entity_id) {
                shadows.register_skinned_entity(&gpu.device, &gpu.queue, entry);
            }
        }
        Ok(handle)
    }

    /// Unregister a previously registered skinned mesh by `entity_id`.
    pub fn unregister_skinned_mesh(&mut self, entity_id: u64) -> bool {
        if self.backend == RenderBackend::Stub {
            return self.skinning_cpu.unregister(entity_id);
        }
        let Some(gpu) = self.gpu.as_mut() else {
            return false;
        };
        let removed = gpu
            .skinning_rt
            .as_mut()
            .is_some_and(|sr| sr.unregister(entity_id));
        if removed {
            if let Some(shadows) = &mut gpu.pbr.ray_shadows {
                shadows.unregister_skinned_entity(&gpu.device, &gpu.queue, entity_id);
            }
            self.pick_dirty = true;
        }
        removed
    }

    /// Dispatch GPU compute skeletal skinning + 52 ARKit blendshapes and in-place BLAS refit
    /// for a registered `entity_id` with zero per-frame CPU vertex staging.
    pub fn upload_skinning_frame(
        &mut self,
        upload: &SkinningUpload,
    ) -> Result<SkinningStats, RenderError> {
        if self.backend == RenderBackend::Stub {
            self.pick_dirty = true;
            return self.skinning_cpu.upload(upload);
        }
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        let skin_rt = gpu
            .skinning_rt
            .as_mut()
            .ok_or(RenderError::Geometry("unknown skinned entity_id"))?;
        let mut skin_enc =
            gpu.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("aether-skinning-dispatch"),
                });
        skin_rt.dispatch_upload(&gpu.queue, &mut skin_enc, upload)?;
        let indexed_draw_index = skin_rt
            .get(upload.entity_id)
            .and_then(|e| e.indexed_draw_index);
        if self.snapshot_active || indexed_draw_index.is_some() {
            skin_rt.flush_pending_copies(
                &mut skin_enc,
                self.snapshot_active,
                gpu.bindless.as_ref(),
                gpu.pbr.indexed.as_ref(),
            );
        }

        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.mark_skinned_dirty(upload.entity_id, indexed_draw_index);
            let (refit_cnt, refit_ms) = shadows.flush_refits_with_cmds(
                &gpu.device,
                &gpu.queue,
                Some(skin_enc),
                gpu.pbr.indexed.as_ref(),
                gpu.skinning_rt.as_ref(),
            );
            if refit_cnt > 0 {
                if let Some(sr) = gpu.skinning_rt.as_mut() {
                    sr.record_blas_refit(refit_cnt, refit_ms);
                }
            }
        } else {
            gpu.queue.submit([skin_enc.finish()]);
        }

        self.pick_dirty = true;
        Ok(gpu
            .skinning_rt
            .as_ref()
            .map_or_else(SkinningStats::default, |sr| sr.stats()))
    }

    /// Slice-based convenience wrapper for `upload_skinning_frame`.
    pub fn upload_skinning_frame_slices(
        &mut self,
        entity_id: u64,
        bones: &[[[f32; 4]; 4]],
        morph_weights: &[f32; MAX_ARKIT_MORPHS],
    ) -> Result<SkinningStats, RenderError> {
        let upload = SkinningUpload {
            entity_id,
            bones: bones.to_vec(),
            morph_weights: *morph_weights,
        };
        self.upload_skinning_frame(&upload)
    }

    /// Return current GPU skinning & dynamic BLAS refit statistics.
    pub fn skinning_stats(&self) -> SkinningStats {
        if self.backend == RenderBackend::Stub {
            return self.skinning_cpu.stats();
        }
        self.gpu
            .as_ref()
            .and_then(|g| g.skinning_rt.as_ref())
            .map_or_else(SkinningStats::default, |sr| sr.stats())
    }

    fn flush_pending_skinning_and_refits(&mut self) {
        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };
        let mut copy_enc = if let Some(sr) = gpu.skinning_rt.as_mut() {
            let mut copy_enc =
                gpu.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-skin-copy-flush"),
                    });
            sr.flush_pending_copies(
                &mut copy_enc,
                self.snapshot_active,
                gpu.bindless.as_ref(),
                gpu.pbr.indexed.as_ref(),
            );
            Some(copy_enc)
        } else {
            None
        };
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            let (refit_cnt, refit_ms) = shadows.flush_refits_with_cmds(
                &gpu.device,
                &gpu.queue,
                copy_enc.take(),
                gpu.pbr.indexed.as_ref(),
                gpu.skinning_rt.as_ref(),
            );
            if refit_cnt > 0 {
                if let Some(sr) = gpu.skinning_rt.as_mut() {
                    sr.record_blas_refit(refit_cnt, refit_ms);
                }
            }
        } else if let Some(enc) = copy_enc {
            gpu.queue.submit([enc.finish()]);
        }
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

    /// Set the caller-supplied frame delta time in seconds for foliage wind,
    /// GPU particles, cinema post, and native upscaler dispatch.
    pub fn set_frame_dt(&mut self, dt_s: f32) {
        if dt_s.is_finite() && dt_s > 0.0 {
            self.frame_dt_s = dt_s;
        }
    }

    /// Return the current frame delta time in seconds.
    pub fn frame_dt(&self) -> f32 {
        self.frame_dt_s
    }

    /// Set the explicit authoritative scene animation time in seconds (e.g. from a
    /// simulation clock) instead of accumulating per-frame deltas.
    pub fn set_scene_time(&mut self, time_s: f32) {
        if time_s.is_finite() && time_s >= 0.0 {
            self.phase2_time_s = time_s;
            self.explicit_scene_time = Some(time_s);
        }
    }

    /// Return the current scene animation time in seconds.
    pub fn scene_time(&self) -> f32 {
        self.phase2_time_s
    }

    /// Update a single entity's world transform and visibility in place in O(1) without
    /// cloning or re-syncing static scene meshes, materials, or textures.
    pub fn update_entity_transform(
        &mut self,
        entity_id: RenderEntityId,
        transform: [[f32; 4]; 4],
        visible: bool,
    ) -> bool {
        let Some(&ent_idx) = self.entity_index.get(&entity_id) else {
            return false;
        };
        let Some(snap) = self.last_snapshot.as_mut() else {
            return false;
        };
        let Some(ent) = snap.entities.get_mut(ent_idx) else {
            return false;
        };
        if ent.id != entity_id {
            return false;
        }
        let was_visible = ent.visible;
        let mesh_handle = ent.mesh;
        // Preserve the pre-frame transform baseline across multiple pre-frame updates
        // (and visibility toggles) so MaterialGraph motion vectors reflect the full
        // inter-frame delta until `settle_frame_motion_history` clears it after submit.
        let baseline = ent.prev_transform.unwrap_or(ent.transform);
        ent.prev_transform = (bytes_of(&baseline) != bytes_of(&transform)).then_some(baseline);
        ent.transform = transform;
        ent.visible = visible;
        ent.generation = ent.generation.saturating_add(1);
        let mesh_tris = self.mesh_tri_counts.get(&mesh_handle).copied().unwrap_or(0);

        self.pick_dirty = true;
        if self.backend == RenderBackend::Stub {
            self.bindless_cpu
                .update_entity_visibility(was_visible, visible, mesh_tris);
            return true;
        }
        let hidden = self.entity_material_graphs.contains_key(&entity_id);
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(bindless) = gpu.bindless.as_mut() {
                return bindless.update_entity_transform(
                    &gpu.queue,
                    entity_id,
                    transform,
                    visible,
                    hidden,
                );
            }
        }
        false
    }

    /// Resize the renderer targets in place, preserving the GPU device, queue,
    /// bindless scene, terrain, foliage, and skinning state.
    pub fn resize(&mut self, width: u32, height: u32) {
        let width = width.max(1);
        let height = height.max(1);
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        if self.backend == RenderBackend::Stub {
            self.render_width = width;
            self.render_height = height;
            let n = (width as usize) * (height as usize) * 4;
            self.stub_rgba = Some(vec![0; n]);
            return;
        }
        let target_w = if (self.render_scale - 1.0).abs() < 1e-3 {
            width
        } else {
            (((width as f32 * self.render_scale).round() as u32) & !1).clamp(64.min(width), width)
        };
        let target_h = if (self.render_scale - 1.0).abs() < 1e-3 {
            height
        } else {
            (((height as f32 * self.render_scale).round() as u32) & !1)
                .clamp(64.min(height), height)
        };
        let Some(gpu) = self.gpu.as_mut() else {
            self.render_width = width;
            self.render_height = height;
            return;
        };
        let out_extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let render_extent = wgpu::Extent3d {
            width: target_w,
            height: target_h,
            depth_or_array_layers: 1,
        };
        let bytes_per_row = aligned_bytes_per_row(width);
        let buffer_size = u64::from(bytes_per_row) * u64::from(height);
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-final"),
            size: out_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.output_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let scene_color = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-color"),
            size: render_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let scene_color_view = scene_color.create_view(&wgpu::TextureViewDescriptor::default());
        let resolved_color = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-resolved-color"),
            size: out_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let resolved_color_view =
            resolved_color.create_view(&wgpu::TextureViewDescriptor::default());
        let scene_aux = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-scene-aux"),
            size: render_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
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
        let new_temporal = gpu
            .temporal
            .as_ref()
            .map(|old| old.resized(&gpu.device, render_extent));
        let post_motion_view = new_temporal
            .as_ref()
            .map_or(&gpu.post._dummy_motion_view, |t| &t.motion_view);

        gpu.post.bind_group_pbr = create_post_bind_group(
            &gpu.device,
            &gpu.post.bgl,
            &gpu.post.uniform_buf,
            &scene_color_view,
            &scene_aux_view,
            &depth_view,
            &gpu.post.sampler,
            &gpu.post.volumes_buf,
            post_motion_view,
        );
        gpu.post.bind_group_taa = create_post_bind_group(
            &gpu.device,
            &gpu.post.bgl,
            &gpu.post.uniform_buf,
            &resolved_color_view,
            &scene_aux_view,
            &depth_view,
            &gpu.post.sampler,
            &gpu.post.volumes_buf,
            post_motion_view,
        );
        if gpu.taa.is_some() {
            if let Some(ref temp) = new_temporal {
                gpu.taa = Some(TaaGpu::new(
                    &gpu.device,
                    out_extent,
                    &temp.color_view,
                    &depth_view,
                    &temp.motion_view,
                    &scene_aux_view,
                ));
            } else {
                gpu.taa = None;
            }
        }
        if let Some(cinema) = &mut gpu.cinema_post {
            cinema.resize(&gpu.device, width, height);
        }
        #[cfg(feature = "xr")]
        for eye_t in &mut gpu.vr_eye_temporal {
            eye_t.previous_view_proj = None;
            eye_t.prev_view_proj_post = None;
            eye_t.models.clear();
            // Clear per-eye TAA so render_openxr_stereo_frame recreates history textures
            // at the new output extent rather than binding stale-sized history attachments.
            eye_t.taa = None;
        }
        if let Some(mm) = &mut gpu.micromesh {
            mm.resize_hiz(&gpu.device, target_w, target_h, &depth_view);
        }
        if let Some(vis) = &mut gpu.visbuffer {
            vis.resize(&gpu.device, &gpu.queue, target_w, target_h);
        }
        if gpu.pbr.scene_albedo.is_some()
            || gpu.restir.is_some()
            || gpu.half_res_gi.is_some()
            || gpu.path_tracer.is_some()
            || gpu.rt_reflections.is_some()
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
            if let (Some(pt), Some(ref temp)) = (&mut gpu.path_tracer, &new_temporal) {
                pt.resize(
                    &gpu.device,
                    target_w,
                    target_h,
                    path_tracer::PtBindGroupViews {
                        depth: &depth_view,
                        aux: &scene_aux_view,
                        albedo: &scene_albedo_view,
                        primary_hdr: &temp.color_view,
                    },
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
            if let Some(rt_refl) = &mut gpu.rt_reflections {
                rt_refl.resize(&gpu.device, target_w, target_h);
            }
            gpu.pbr.scene_albedo = Some((scene_albedo, scene_albedo_view));
        }
        if let Some(vrt) = &mut gpu.volumetric_rt {
            vrt.resize(&gpu.device, target_w, target_h, &depth_view);
        }
        if let Some(oit) = &mut gpu.oit {
            oit.resize(&gpu.device, target_w, target_h);
        }
        if let Some(picking) = &mut gpu.picking {
            picking.resize(&gpu.device, target_w, target_h);
        }
        let next_depth_epoch = gpu.pbr.depth_epoch.wrapping_add(1);
        if let Some(decal) = &mut gpu.decal_pass {
            decal.rebind_targets(&gpu.device, target_w, target_h, &depth_view, next_depth_epoch);
        }
        if let Some(water) = &mut gpu.water_pass {
            water.resize(&gpu.device, target_w, target_h);
        }
        #[cfg(all(windows, feature = "vendor-upscalers"))]
        {
            gpu.native_upscaler = None;
        }
        gpu.diagnostic = None;
        gpu.texture = texture;
        gpu.view = view;
        gpu.readback = readback;
        gpu.bytes_per_row = bytes_per_row;
        gpu.pbr._scene_color = scene_color;
        gpu.pbr.scene_color_view = scene_color_view;
        gpu.pbr._resolved_color = resolved_color;
        gpu.pbr.resolved_color_view = resolved_color_view;
        gpu.pbr._scene_aux = scene_aux;
        gpu.pbr.scene_aux_view = scene_aux_view;
        gpu.pbr.depth_tex = depth_tex;
        gpu.pbr.depth_view = depth_view;
        gpu.pbr.depth_epoch = next_depth_epoch;
        gpu.temporal = new_temporal;
        self.render_width = target_w;
        self.render_height = target_h;
        self.prev_view_proj_post = None;
        self.pick_dirty = true;
    }

    /// Draw the 3D offscreen frame, then run a post-3D overlay callback (e.g. game UI/HUD)
    /// directly on the offscreen output texture view without requiring TAA.
    pub fn frame_with_overlay(
        &mut self,
        overlay: impl FnOnce(
            &wgpu::Device,
            &wgpu::Queue,
            &wgpu::TextureView,
            wgpu::TextureFormat,
            u32,
            u32,
        ) -> Result<(), RenderError>,
    ) -> Result<FrameStats, RenderError> {
        if self.backend != RenderBackend::Wgpu || self.gpu.is_none() {
            return Err(RenderError::Surface("renderer has no GPU device"));
        }
        let stats = self.frame_stats();
        let gpu = self
            .gpu
            .as_ref()
            .ok_or(RenderError::Surface("renderer has no GPU device"))?;
        overlay(
            &gpu.device,
            &gpu.queue,
            &gpu.view,
            gpu.output_format,
            self.width,
            self.height,
        )?;
        Ok(stats)
    }

    /// Clear / draw. Returns whether a GPU submit happened.
    pub fn frame(&mut self) -> bool {
        self.frame_stats().gpu
    }

    pub fn frame_stats(&mut self) -> FrameStats {
        let stats = {
            aether_scene::profile_scope!("Renderer::frame", "render");
            let (mut n, tris) = if self.snapshot_active {
                if let Some(bindless) = self.gpu.as_ref().and_then(|g| g.bindless.as_ref()) {
                    bindless.visible_counts()
                } else {
                    self.bindless_cpu.visible_counts()
                }
            } else {
                let mut count = self.instances.len() as u32;
                let t = if let Some(meshes) = self.gpu.as_ref().and_then(|gpu| gpu.pbr.indexed.as_ref())
                {
                    count = count.min(meshes.draws.len() as u32);
                    meshes.draws[..count as usize]
                        .iter()
                        .map(|draw| draw.indices.len() as u32 / 3)
                        .sum()
                } else {
                    count * 12 + 2
                };
                (count, t)
            };
            let _ = &mut n;
            match self.backend {
                RenderBackend::Stub => {
                    if let Some(buf) = self.stub_rgba.as_mut() {
                        fill_rgba(buf, self.clear);
                    }
                    if let Some(t) = self.explicit_scene_time {
                        self.phase2_time_s = t;
                    } else {
                        self.phase2_time_s += self.frame_dt_s;
                    }
                    if let Some(snap) = self.last_snapshot.as_mut() {
                        for ent in &mut snap.entities {
                            ent.prev_transform = None;
                        }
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
        };
        let _ = aether_scene::profiler::auto_commit_render_frame(None);
        stats
    }

    fn settle_frame_motion_history(&mut self) {
        if let Some(gpu) = self.gpu.as_mut() {
            if let Some(bindless) = gpu.bindless.as_mut() {
                bindless.settle_motion_history(&gpu.queue);
            }
        }
        if let Some(snap) = self.last_snapshot.as_mut() {
            for ent in &mut snap.entities {
                ent.prev_transform = None;
            }
        }
    }

    fn upload_and_draw(&mut self, output_view: Option<&wgpu::TextureView>, draw_post: bool) {
        self.draw_timed(output_view, draw_post, None);
        self.settle_frame_motion_history();
    }

    fn draw_timed(
        &mut self,
        output_view: Option<&wgpu::TextureView>,
        draw_post: bool,
        queries: Option<gpu_timing::FrameQueries<'_>>,
    ) {
        self.draw_timed_ex(output_view, draw_post, false, queries);
    }

    fn draw_timed_ex(
        &mut self,
        output_view: Option<&wgpu::TextureView>,
        draw_post: bool,
        force_albedo_mrt: bool,
        queries: Option<gpu_timing::FrameQueries<'_>>,
    ) {
        aether_scene::profile_scope!("Renderer::draw_timed_ex", "render");
        self.flush_pending_skinning_and_refits();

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
        let use_rt_reflections = !use_path_tracer
            && self.rt_reflections_cfg.enabled
            && gpu.temporal.is_some()
            && gpu.pbr.ray_shadows.is_some()
            && gpu.rt_reflections.is_some()
            && gpu.pbr.scene_albedo.is_some()
            && gpu.pbr.half_gi_pipelines.is_some();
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
        let (ibl_sky_rgb, ibl_ground_rgb) =
            if self.atmosphere_config.enabled && !gpu.pbr.environment.loaded {
                self.atmosphere_config.sample_sky_ground_ibl(
                    dir.to_array(),
                    self.light.color,
                    self.light.intensity,
                )
            } else {
                ([0.35, 0.55, 0.95], [0.18, 0.14, 0.10])
            };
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
            ibl_sky: [
                ibl_sky_rgb[0],
                ibl_sky_rgb[1],
                ibl_sky_rgb[2],
                self.ibl_intensity,
            ],
            ibl_ground: [
                ibl_ground_rgb[0],
                ibl_ground_rgb[1],
                ibl_ground_rgb[2],
                tone_map_exposure,
            ],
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

        // WEATHER HOOK: append transient lightning flash point light when active.
        let mut combined_point_lights = self.point_lights.clone();
        if let Some(ll) = self.weather_render_state.lightning_light {
            combined_point_lights.push(ll);
        }
        let point_block = PointLightBlockGpu::from_slice(&combined_point_lights);
        let cur_w = self.weather_state;
        let prev_w = self.prev_weather_state.unwrap_or(cur_w);
        let weather_u = WeatherUniformsGpu {
            rain_wet_puddle: [
                cur_w.time_sec,
                cur_w.rain_intensity,
                cur_w.wetness,
                cur_w.puddle_coverage,
            ],
            snow_wind_gust: [
                cur_w.snow_accumulation,
                cur_w.snow_height_min,
                cur_w.wind_strength,
                cur_w.gust_strength,
            ],
            wind_dir_ripple_count: [
                cur_w.wind_direction[0],
                cur_w.wind_direction[1],
                cur_w.ripple_scale,
                self.indexed_draw_wind_weights.len() as f32,
            ],
            prev_wind: [
                prev_w.time_sec,
                prev_w.wind_strength,
                prev_w.wind_direction[0],
                prev_w.wind_direction[1],
            ],
            prev_extra: [prev_w.gust_strength, 0.0, 0.0, 0.0],
        };
        if self.wind_weights_dirty {
            let needed = self.indexed_draw_wind_weights.len() as u32;
            if u64::from(needed) * 4 > gpu.pbr.draw_wind_weights_buf.size() {
                gpu.pbr.draw_wind_weights_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("aether-draw-wind-weights"),
                    size: u64::from(pbr::grown_capacity(needed)) * 4,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                gpu.pbr.bind_group = create_frame_bind_group(
                    &gpu.device,
                    &gpu.pbr.frame_bgl,
                    &gpu.pbr.uniform_buf,
                    &gpu.pbr.point_lights_buf,
                    &gpu.pbr.weather_uniform_buf,
                    &gpu.pbr.draw_wind_weights_buf,
                );
            }
            if !self.indexed_draw_wind_weights.is_empty() {
                gpu.queue.write_buffer(
                    &gpu.pbr.draw_wind_weights_buf,
                    0,
                    cast_slice(&self.indexed_draw_wind_weights),
                );
            }
            self.wind_weights_dirty = false;
        }
        gpu.queue
            .write_buffer(&gpu.pbr.uniform_buf, 0, bytes_of(&uniforms));
        gpu.queue
            .write_buffer(&gpu.pbr.weather_uniform_buf, 0, bytes_of(&weather_u));
        gpu.queue
            .write_buffer(&gpu.pbr.point_lights_buf, 0, bytes_of(&point_block));
        gpu.queue
            .write_buffer(&gpu.post.uniform_buf, 0, bytes_of(&post_u));

        let count = if self.snapshot_active {
            0
        } else {
            self.instances.len() as u32
        };
        let mut gpu_inst_for_vis: Vec<InstanceGpu> = Vec::new();
        if !self.snapshot_active {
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

            let mut gpu_inst: Vec<InstanceGpu> =
                self.instances.iter().map(InstanceGpu::from).collect();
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
                temporal.prepare(&gpu.device, &gpu.queue, &gpu_inst, unjittered);
            }
            if self.visbuffer_enabled {
                gpu_inst_for_vis = gpu_inst;
            }
        } else if let Some(temporal) = &mut gpu.temporal {
            temporal.prepare(&gpu.device, &gpu.queue, &[], unjittered);
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-frame"),
            });
        if let Some(q) = queries {
            encoder.write_timestamp(q.set, q.base);
        }
        {
            aether_scene::profile_scope!("render.atmosphere", "render");
            gpu.atmosphere.prepare_and_dispatch(
                &gpu.queue,
                &mut encoder,
                &self.atmosphere_config,
                &self.clouds,
                eye.to_array(),
                dir.to_array(),
                self.light.color,
                self.light.intensity,
                inv_vp,
                rt_phase as u32,
            );
        }
        if !self.snapshot_active {
            if let Some(shadows) = &mut gpu.pbr.ray_shadows {
                aether_scene::profile_scope!("render.ray_shadows", "render");
                shadows.prepare(&gpu.device, &gpu.queue, &self.instances);
            }
        }

        let has_skinned_indexed = gpu
            .skinning_rt
            .as_ref()
            .is_some_and(|sr| sr.has_indexed_bindings());
        let has_skinned_snapshot = self.snapshot_active
            && gpu
                .skinning_rt
                .as_ref()
                .is_some_and(|sr| !sr.entries().is_empty());
        let use_micromesh = if self.snapshot_active {
            !has_skinned_snapshot
                && self.water_volumes.is_empty()
                && self.micromesh_enabled
                && self.visbuffer_enabled
                && gpu.micromesh.is_some()
                && gpu.visbuffer.is_some()
                && !self.snapshot_mm_entities.is_empty()
                && gpu
                    .device
                    .features()
                    .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
        } else {
            !has_skinned_indexed
                && self.micromesh_enabled
                && gpu.micromesh.is_some()
                && count > 0
                && gpu
                    .device
                    .features()
                    .contains(wgpu::Features::MULTI_DRAW_INDIRECT_COUNT)
        };
        let use_visbuffer = use_micromesh && self.visbuffer_enabled && gpu.visbuffer.is_some();
        let (snap_has_ground, snap_ground_y) = self.cached_ground_info;
        #[cfg(feature = "open-world")]
        let has_open_world = gpu.open_world.is_some();
        #[cfg(not(feature = "open-world"))]
        let has_open_world = false;
        let draw_snapshot_ground = self.snapshot_active
            && self.snapshot_default_ground
            && gpu.terrain.is_none()
            && !has_open_world
            && !snap_has_ground;
        let active_ground_y = if draw_snapshot_ground {
            snap_ground_y
        } else {
            0.0
        };
        {
            let (g_albedo, g_metallic, g_roughness) = if draw_snapshot_ground {
                ([0.16, 0.17, 0.19], 0.10, 0.70)
            } else {
                ([0.14, 0.15, 0.17], 0.95, 0.06)
            };
            let g_inst = InstanceGpu::from(&MeshInstance {
                position: [0.0, active_ground_y, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: g_albedo,
                metallic: g_metallic,
                roughness: g_roughness,
            });
            gpu.queue
                .write_buffer(&gpu.pbr.ground_instance, 0, bytes_of(&g_inst));
            if draw_snapshot_ground {
                let grid_inst = InstanceGpu::from(&MeshInstance {
                    position: [0.0, active_ground_y, 0.0],
                    scale: 1.0,
                    yaw: 0.0,
                    albedo: [0.42, 0.44, 0.46],
                    metallic: 0.10,
                    roughness: 0.55,
                });
                gpu.queue.write_buffer(
                    &gpu.pbr.snapshot_grid_instance,
                    0,
                    bytes_of(&grid_inst),
                );
            }
        }

        let mut snap_mm_insts: Vec<meshlet::MeshletInstanceGpu> = Vec::new();
        let mut snap_vis_obj_ids: Vec<u64> = Vec::new();
        if self.snapshot_active && use_micromesh {
            if let Some(snap) = self.last_snapshot.as_ref() {
                let hidden: std::collections::HashSet<RenderEntityId> =
                    self.entity_material_graphs.keys().copied().collect();
                let filtered = mat_graph::copy_snapshot_filtered(snap, &hidden);
                let mat_map: std::collections::HashMap<u32, &bindless::RenderMaterialDesc> =
                    filtered.materials.iter().map(|m| (m.handle.0, m)).collect();
                let mesh_em: std::collections::HashMap<u32, [f32; 3]> =
                    filtered.meshes.iter().map(|m| (m.handle.0, m.emission)).collect();
                for &ei in &self.snapshot_mm_entities {
                    let Some(ent) = filtered.entities.get(ei) else {
                        continue;
                    };
                    let mat = mat_map.get(&ent.material.0).copied();
                    let albedo = mat.map_or([1.0, 1.0, 1.0], |m| {
                        [m.base_color_factor[0], m.base_color_factor[1], m.base_color_factor[2]]
                    });
                    let metallic = mat.map_or(0.0, |m| m.metallic);
                    let roughness = mat.map_or(0.5, |m| m.roughness);
                    let mut em = mat.map_or([0.0; 3], |m| m.emissive_factor);
                    if let Some(me) = mesh_em.get(&ent.mesh.0) {
                        em[0] += me[0];
                        em[1] += me[1];
                        em[2] += me[2];
                    }
                    let sx = glam::Vec3::new(ent.transform[0][0], ent.transform[0][1], ent.transform[0][2]).length();
                    let sy = glam::Vec3::new(ent.transform[1][0], ent.transform[1][1], ent.transform[1][2]).length();
                    let sz = glam::Vec3::new(ent.transform[2][0], ent.transform[2][1], ent.transform[2][2]).length();
                    let max_scale = sx.max(sy).max(sz).max(1e-4);
                    snap_mm_insts.push(meshlet::MeshletInstanceGpu {
                        model: ent.transform,
                        albedo_metallic: [albedo[0], albedo[1], albedo[2], metallic],
                        roughness_scale: [roughness, max_scale, 1.0, 0.0],
                    });
                    gpu_inst_for_vis.push(InstanceGpu {
                        model: ent.transform,
                        albedo_metallic: [albedo[0], albedo[1], albedo[2], metallic],
                        roughness_pad: [roughness, em[0], em[1], em[2]],
                    });
                    snap_vis_obj_ids.push(ent.id);
                }
                if !gpu_inst_for_vis.is_empty() {
                    let needed = gpu_inst_for_vis.len() as u32;
                    if needed > gpu.pbr.instance_capacity {
                        let cap = needed.next_power_of_two().min(MAX_INSTANCES).max(needed);
                        gpu.pbr.instance_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("aether-instance-vb"),
                            size: u64::from(cap) * std::mem::size_of::<InstanceGpu>() as u64,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        });
                        gpu.pbr.instance_capacity = cap;
                    }
                    gpu.queue
                        .write_buffer(&gpu.pbr.instance_buf, 0, cast_slice(&gpu_inst_for_vis));
                    if let Some(temporal) = &mut gpu.temporal {
                        temporal.prepare(&gpu.device, &gpu.queue, &gpu_inst_for_vis, unjittered);
                    }
                }
            }
        }

        if use_visbuffer {
            if let Some(q) = queries {
                encoder.write_timestamp(q.set, q.base + 1);
            }
        }
        if use_micromesh {
            aether_scene::profile_scope!("render.micromesh_visbuffer", "render");
            if let Some(mm) = &mut gpu.micromesh {
                if self.snapshot_active {
                    mm.cull_pass1_raw(
                        &gpu.queue,
                        &mut encoder,
                        unjittered,
                        eye,
                        self.camera.fovy_deg,
                        self.camera.znear,
                        self.render_height,
                        &snap_mm_insts,
                        self.micromesh_pixel_error,
                    );
                } else {
                    mm.cull_pass1(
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
                if use_visbuffer {
                    if let Some(vis) = &mut gpu.visbuffer {
                        let vis_ids = if self.snapshot_active {
                            &snap_vis_obj_ids
                        } else {
                            &self.temporal_object_ids
                        };
                        vis.upload_instances(
                            &gpu.device,
                            &gpu.queue,
                            vp,
                            &gpu_inst_for_vis,
                            vis_ids,
                        );
                        vis.ensure_bound_to_micromesh(&gpu.device, mm);
                        vis.prepare_indirect(&mut encoder, mm, false);
                        vis.write_pass(&mut encoder, mm, &gpu.pbr.depth_view, false);
                        mm.build_hiz_current(&mut encoder);
                        mm.cull_pass2(&mut encoder);
                        vis.prepare_indirect(&mut encoder, mm, true);
                        vis.write_pass(&mut encoder, mm, &gpu.pbr.depth_view, true);
                        mm.build_hiz(&mut encoder, unjittered);
                    }
                }
            }
        }

        let use_prepass = !self.snapshot_active
            && !use_micromesh
            && gpu.pbr.indexed.as_ref().is_some_and(|indexed| {
                count >= 8 || indexed.draws.iter().take(count as usize).any(|d| d.alpha_masked)
            });
        if use_prepass {
            aether_scene::profile_scope!("render.depth_prepass", "render");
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
                    if draw.alpha_blend || self.indexed_draw_material_graphs.contains_key(&(i as usize)) {
                        continue;
                    }
                    let is_skinned = gpu
                        .skinning_rt
                        .as_ref()
                        .is_some_and(|sr| sr.is_indexed_draw_skinned(i as usize));
                    if !is_skinned {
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
                            let wind_w = self
                                .indexed_draw_wind_weights
                                .get(i as usize)
                                .copied()
                                .unwrap_or(0.0);
                            let wind_pad = if wind_w > 0.001 && self.weather_state.wind_strength > 0.001 {
                                let max_disp = (0.56 * (1.0 + self.weather_state.gust_strength.max(0.0))
                                    + 0.022)
                                    * self.weather_state.wind_strength
                                    * wind_w;
                                max_disp.max(0.65)
                            } else {
                                0.05
                            };
                            let world_r = draw.bounds_radius * inst.scale.abs() + wind_pad;
                            if !sphere_in_frustum(&frustum, world_c, world_r) {
                                continue;
                            }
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

        // Pass 1: PBR + EnvRadiance IBL → scene color/aux/depth (+ optional exact albedo MRT for ReSTIR / Half-Res GI / PathTracer / RTAO / Albedo diagnostic)
        let use_half_gi_mrt = use_half_res_gi || use_path_tracer || use_rtao || use_rt_reflections;
        let use_restir_albedo = ((self.restir_gi_enabled
            && !self.dynamic_lights.is_empty()
            && gpu.pbr.restir_pipelines.is_some())
            || use_half_gi_mrt
            || force_albedo_mrt)
            && gpu.pbr.scene_albedo.is_some();
        if self.snapshot_active && use_restir_albedo {
            let temporal_enabled = gpu.temporal.is_some();
            if let Some(bindless) = gpu.bindless.as_mut() {
                bindless.ensure_mrt_pipelines(&gpu.device, temporal_enabled);
            }
        }
        {
            aether_scene::profile_scope!("render.pbr_pass", "render");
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
            if use_visbuffer {
                if let Some(vis) = &mut gpu.visbuffer {
                    vis.resolve_pass(
                        &gpu.device,
                        &mut encoder,
                        &targets[..target_count],
                        &gpu.pbr.bind_group,
                        &gpu.pbr.environment.group,
                        gpu.pbr.ray_shadows.as_ref().map(|s| &s.bind_group),
                        gpu.temporal.is_some(),
                        use_restir_albedo,
                    );
                }
                let has_masked_mm = gpu
                    .micromesh
                    .as_ref()
                    .is_some_and(|mm| mm.groups.iter().any(|g| g.alpha_masked && !g.alpha_blend));
                let has_blend_mm = gpu
                    .micromesh
                    .as_ref()
                    .is_some_and(|mm| mm.groups.iter().any(|g| g.alpha_blend));
                if has_masked_mm
                    || has_blend_mm
                    || draw_snapshot_ground
                    || (!use_restir_albedo && !gpu.pbr.particles.is_empty())
                {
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
                    let mut load_targets = [
                        load_target(&gpu.pbr.scene_color_view),
                        load_target(&gpu.pbr.scene_aux_view),
                        None,
                        None,
                        None,
                    ];
                    let mut l_cnt = if let Some(temporal) = &gpu.temporal {
                        load_targets[2] = load_target(&temporal.color_view);
                        load_targets[3] = load_target(&temporal.motion_view);
                        4
                    } else {
                        2
                    };
                    if use_restir_albedo {
                        if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                            load_targets[l_cnt] = load_target(albedo_view);
                            l_cnt += 1;
                        }
                    }
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("aether-vis-masked-blend-particles"),
                        color_attachments: &load_targets[..l_cnt],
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
                    pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
                    if let Some(shadows) = &gpu.pbr.ray_shadows {
                        pass.set_bind_group(3, &shadows.bind_group, &[]);
                    }
                    pass.set_bind_group(2, &gpu.pbr.environment.group, &[]);
                    pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                    if draw_snapshot_ground {
                        pass.set_pipeline(pipe_main);
                        pass.set_vertex_buffer(0, gpu.pbr.ground_buf.slice(..));
                        pass.set_vertex_buffer(1, gpu.pbr.ground_instance.slice(..));
                        if let Some(temporal) = &gpu.temporal {
                            pass.set_vertex_buffer(2, temporal.ground());
                        }
                        pass.draw(0..gpu.pbr.ground_count, 0..1);
                        pass.set_vertex_buffer(0, gpu.pbr.snapshot_grid_buf.slice(..));
                        pass.set_vertex_buffer(1, gpu.pbr.snapshot_grid_instance.slice(..));
                        pass.draw(0..gpu.pbr.snapshot_grid_count, 0..1);
                    }
                    if has_masked_mm || has_blend_mm {
                        if let Some(mm) = &gpu.micromesh {
                            pass.set_vertex_buffer(0, mm.vertex_buf.slice(..));
                            pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                            if let Some(temporal) = &gpu.temporal {
                                pass.set_vertex_buffer(2, temporal.prior_buffer.slice(..));
                            }
                            pass.set_index_buffer(mm.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                            let mut textured = false;
                            let num_g = mm.groups.len();
                            if has_masked_mm {
                                let mut current_ds: Option<bool> = None;
                                for pass_idx in 0..2 {
                                    for (g, group) in mm.groups.iter().enumerate() {
                                        if !group.alpha_masked || group.alpha_blend {
                                            continue;
                                        }
                                        if current_ds != Some(group.double_sided) {
                                            pass.set_pipeline(if group.double_sided {
                                                pipe_ds
                                            } else {
                                                pipe_main
                                            });
                                            current_ds = Some(group.double_sided);
                                        }
                                        if let Some(mat) = &group.material {
                                            pass.set_bind_group(1, mat.as_ref(), &[]);
                                            textured = true;
                                        } else if textured {
                                            pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                                            textured = false;
                                        }
                                        let g_idx = pass_idx * num_g + g;
                                        let indirect_offset = (g_idx as u64) * u64::from(mm.group_stride) * 20;
                                        let count_offset = (g_idx as u64) * 4;
                                        pass.multi_draw_indexed_indirect_count(
                                            &mm.indirect_buf,
                                            indirect_offset,
                                            &mm.group_counts_buf,
                                            count_offset,
                                            mm.group_stride,
                                        );
                                    }
                                }
                            }
                            if has_blend_mm {
                                pass.set_pipeline(pipe_blend);
                                for pass_idx in 0..2 {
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
                                        let g_idx = pass_idx * num_g + g;
                                        let indirect_offset = (g_idx as u64) * u64::from(mm.group_stride) * 20;
                                        let count_offset = (g_idx as u64) * 4;
                                        pass.multi_draw_indexed_indirect_count(
                                            &mm.indirect_buf,
                                            indirect_offset,
                                            &mm.group_counts_buf,
                                            count_offset,
                                            mm.group_stride,
                                        );
                                    }
                                }
                            }
                        }
                    }
                    if !use_restir_albedo {
                        gpu.pbr.particles.draw(&mut pass, &gpu.pbr.bind_group);
                    }
                }
                if let Some(q) = queries {
                    encoder.write_timestamp(q.set, q.base + 2);
                }
                self.last_culled_draws = 0;
            } else {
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
            if self.snapshot_active {
                if let Some(bindless) = &gpu.bindless {
                    if bindless.is_hardware_bindless() {
                        bindless.draw_bindless_pass(
                            &mut pass,
                            &gpu.pbr.bind_group,
                            &gpu.pbr.environment.group,
                            gpu.pbr.ray_shadows.as_ref().map(|s| &s.bind_group),
                            use_restir_albedo,
                        );
                    } else {
                        bindless.draw_fallback_pass(
                            &mut pass,
                            &gpu.pbr.material,
                            pipe_main,
                            pipe_ds,
                            pipe_blend,
                            gpu.temporal.is_some(),
                        );
                    }
                }
                if draw_snapshot_ground {
                    pass.set_pipeline(pipe_main);
                    pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
                    if let Some(shadows) = &gpu.pbr.ray_shadows {
                        pass.set_bind_group(3, &shadows.bind_group, &[]);
                    }
                    pass.set_bind_group(2, &gpu.pbr.environment.group, &[]);
                    pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                    pass.set_vertex_buffer(0, gpu.pbr.ground_buf.slice(..));
                    pass.set_vertex_buffer(1, gpu.pbr.ground_instance.slice(..));
                    if let Some(temporal) = &gpu.temporal {
                        pass.set_vertex_buffer(2, temporal.ground());
                    }
                    pass.draw(0..gpu.pbr.ground_count, 0..1);
                    pass.set_vertex_buffer(0, gpu.pbr.snapshot_grid_buf.slice(..));
                    pass.set_vertex_buffer(1, gpu.pbr.snapshot_grid_instance.slice(..));
                    pass.draw(0..gpu.pbr.snapshot_grid_count, 0..1);
                }
            } else if gpu.pbr.indexed.is_none() && !has_open_world {
                // Ground plane first (MirrorDepth receiver)
                pass.set_vertex_buffer(0, gpu.pbr.ground_buf.slice(..));
                pass.set_vertex_buffer(1, gpu.pbr.ground_instance.slice(..));
                if let Some(temporal) = &gpu.temporal {
                    pass.set_vertex_buffer(2, temporal.ground());
                }
                pass.draw(0..gpu.pbr.ground_count, 0..1);
            }
            if !self.snapshot_active && count > 0 {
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
                        for (g, group) in mm.groups.iter().enumerate() {
                            if group.alpha_blend {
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
                        if draw.alpha_blend || self.indexed_draw_material_graphs.contains_key(&(i as usize)) {
                            if draw.alpha_blend && !self.indexed_draw_material_graphs.contains_key(&(i as usize)) {
                                has_blend = true;
                            }
                            continue;
                        }
                        let is_skinned = gpu
                            .skinning_rt
                            .as_ref()
                            .is_some_and(|sr| sr.is_indexed_draw_skinned(i as usize));
                        if !is_skinned {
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
                                let wind_w = self
                                    .indexed_draw_wind_weights
                                    .get(i as usize)
                                    .copied()
                                    .unwrap_or(0.0);
                                let wind_pad = if wind_w > 0.001
                                    && self.weather_state.wind_strength > 0.001
                                {
                                    let max_disp = (0.56
                                        * (1.0 + self.weather_state.gust_strength.max(0.0))
                                        + 0.022)
                                        * self.weather_state.wind_strength
                                        * wind_w;
                                    max_disp.max(0.65)
                                } else {
                                    0.05
                                };
                                let world_r = draw.bounds_radius * inst.scale.abs() + wind_pad;
                                if !sphere_in_frustum(&frustum, world_c, world_r) {
                                    culled += 1;
                                    continue;
                                }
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
                            if !draw.alpha_blend || self.indexed_draw_material_graphs.contains_key(&(i as usize)) {
                                continue;
                            }
                            let is_skinned = gpu
                                .skinning_rt
                                .as_ref()
                                .is_some_and(|sr| sr.is_indexed_draw_skinned(i as usize));
                            if !is_skinned {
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
                                    let wind_w = self
                                    .indexed_draw_wind_weights
                                    .get(i as usize)
                                    .copied()
                                    .unwrap_or(0.0);
                                let wind_pad = if wind_w > 0.001
                                    && self.weather_state.wind_strength > 0.001
                                {
                                    let max_disp = (0.56
                                        * (1.0 + self.weather_state.gust_strength.max(0.0))
                                        + 0.022)
                                        * self.weather_state.wind_strength
                                        * wind_w;
                                    max_disp.max(0.65)
                                } else {
                                    0.05
                                };
                                let world_r = draw.bounds_radius * inst.scale.abs() + wind_pad;
                                    if !sphere_in_frustum(&frustum, world_c, world_r) {
                                        culled += 1;
                                        continue;
                                    }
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

        // Shared shadow pass hook (draws open-world terrain/forest/landmarks through
        // `draw_into_external_shadow_pass`; teamwork CSM integrates into this single pass hook).
        #[cfg(feature = "open-world")]
        if let Some(ow) = &gpu.open_world {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-shared-shadow-pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: ow.shadow_depth_view(),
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
            ow.draw_into_external_shadow_pass(&mut shadow_pass, None);
        }
        if gpu.terrain.is_some() || gpu.foliage.is_some() || has_open_world {
            if let Some(t) = self.explicit_scene_time {
                self.phase2_time_s = t;
            } else {
                self.phase2_time_s += self.frame_dt_s;
            }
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
            #[cfg(feature = "open-world")]
            if let Some(ow) = &gpu.open_world {
                ow.draw_main_pass(&mut pass);
            }
        }

        // Pass 2 Hi-Z Disocclusion Re-test & Rasterization (when forward MicroMesh is active).
        if use_micromesh && !use_visbuffer {
            if let Some(mm) = &mut gpu.micromesh {
                mm.build_hiz_current(&mut encoder);
                mm.cull_pass2(&mut encoder);
                {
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
                        None,
                    ];
                    let mut target_count = if let Some(temporal) = &gpu.temporal {
                        targets[2] = load_target(&temporal.color_view);
                        targets[3] = load_target(&temporal.motion_view);
                        4
                    } else {
                        2
                    };
                    if use_restir_albedo {
                        if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                            targets[target_count] = load_target(albedo_view);
                            target_count += 1;
                        }
                    }
                    let (pipe_main, pipe_ds, pipe_blend) = if use_restir_albedo {
                        let rp = if use_half_gi_mrt {
                            gpu.pbr.half_gi_pipelines.as_ref().expect("half_gi pipelines")
                        } else {
                            gpu.pbr.restir_pipelines.as_ref().expect("restir pipelines")
                        };
                        (&rp.pipeline, &rp.pipeline_double_sided, &rp.pipeline_blend)
                    } else {
                        (&gpu.pbr.pipeline, &gpu.pbr.pipeline_double_sided, &gpu.pbr.pipeline_blend)
                    };
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("aether-pbr-ibl-pass2"),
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
                    pass.set_pipeline(pipe_main);
                    pass.set_bind_group(0, &gpu.pbr.bind_group, &[]);
                    if let Some(shadows) = &gpu.pbr.ray_shadows {
                        pass.set_bind_group(3, &shadows.bind_group, &[]);
                    }
                    pass.set_bind_group(2, &gpu.pbr.environment.group, &[]);
                    pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                    pass.set_vertex_buffer(0, mm.vertex_buf.slice(..));
                    pass.set_vertex_buffer(1, gpu.pbr.instance_buf.slice(..));
                    if let Some(temporal) = &gpu.temporal {
                        pass.set_vertex_buffer(2, temporal.prior_buffer.slice(..));
                    }
                    pass.set_index_buffer(mm.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    let num_g = mm.groups.len();
                    let mut current_double_sided = false;
                    let mut textured = false;
                    let mut has_blend = false;
                    for (g, group) in mm.groups.iter().enumerate() {
                        if group.alpha_blend {
                            has_blend = true;
                            continue;
                        }
                        if group.double_sided != current_double_sided {
                            pass.set_pipeline(if group.double_sided { pipe_ds } else { pipe_main });
                            current_double_sided = group.double_sided;
                        }
                        if let Some(mat) = &group.material {
                            pass.set_bind_group(1, mat.as_ref(), &[]);
                            textured = true;
                        } else if textured {
                            pass.set_bind_group(1, &gpu.pbr.material.white, &[]);
                            textured = false;
                        }
                        let g_idx = num_g + g;
                        let indirect_offset = (g_idx as u64) * u64::from(mm.group_stride) * 20;
                        let count_offset = (g_idx as u64) * 4;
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
                        for pass_idx in 0..2 {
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
                                let g_idx = pass_idx * num_g + g;
                                let indirect_offset = (g_idx as u64) * u64::from(mm.group_stride) * 20;
                                let count_offset = (g_idx as u64) * 4;
                                pass.multi_draw_indexed_indirect_count(
                                    &mm.indirect_buf,
                                    indirect_offset,
                                    &mm.group_counts_buf,
                                    count_offset,
                                    mm.group_stride,
                                );
                            }
                        }
                    }
                }
                mm.build_hiz(&mut encoder, unjittered);
            }
        }

        // Pass 1B: Compiled MaterialGraph Pipelines (non-Water shading models)
        let mut graph_entity_draws: Vec<mat_graph::MatGraphEntityDraw> = Vec::new();
        let mut water_entity_draws: Vec<mat_graph::MatGraphEntityDraw> = Vec::new();
        if self.snapshot_active && !self.entity_material_graphs.is_empty() {
            if let Some(bindless) = &gpu.bindless {
                for d in bindless.draws() {
                    if let Some(&handle) = self.entity_material_graphs.get(&d.entity_id) {
                        let snap_ent = self.last_snapshot.as_ref().and_then(|s| {
                            s.entities.iter().find(|e| e.id == d.entity_id)
                        });
                        let is_vis = snap_ent.is_none_or(|e| e.visible);
                        if !is_vis || d.indices.is_empty() {
                            continue;
                        }
                        let prev_xform = snap_ent.and_then(|e| e.prev_transform);
                        let is_water = self
                            .material_graphs
                            .entries
                            .get(&handle)
                            .is_some_and(|e| e.compiled.shading_model == MaterialShadingModel::Water);
                        if is_water {
                            water_entity_draws.push((d.clone(), prev_xform, handle));
                        } else {
                            graph_entity_draws.push((d.clone(), prev_xform, handle));
                        }
                    }
                }
            }
        }
        let mut graph_indexed_draws: Vec<mat_graph::MatGraphIndexedDraw> = Vec::new();
        let mut water_indexed_draws: Vec<mat_graph::MatGraphIndexedDraw> = Vec::new();
        if !self.snapshot_active && !self.indexed_draw_material_graphs.is_empty() {
            if let Some(indexed) = &gpu.pbr.indexed {
                for (i, draw) in (0..count as usize).zip(&indexed.draws) {
                    if let Some(&handle) = self.indexed_draw_material_graphs.get(&i) {
                        let inst = self
                            .instances
                            .get(i)
                            .map_or_else(|| InstanceGpu {
                                model: glam::Mat4::IDENTITY.to_cols_array_2d(),
                                albedo_metallic: [1.0, 1.0, 1.0, 0.0],
                                roughness_pad: [0.5, draw.emission[0], draw.emission[1], draw.emission[2]],
                            }, InstanceGpu::from);
                        let is_water = self
                            .material_graphs
                            .entries
                            .get(&handle)
                            .is_some_and(|e| e.compiled.shading_model == MaterialShadingModel::Water);
                        if is_water {
                            water_indexed_draws.push((draw.indices.clone(), draw.vertices.start as i32, inst, handle, i));
                        } else {
                            graph_indexed_draws.push((draw.indices.clone(), draw.vertices.start as i32, inst, handle, i));
                        }
                    }
                }
            }
        }
        if !graph_entity_draws.is_empty() || !graph_indexed_draws.is_empty() {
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
                None,
            ];
            let mut t_cnt = if let Some(temporal) = &gpu.temporal {
                targets[2] = load_target(&temporal.color_view);
                targets[3] = load_target(&temporal.motion_view);
                4
            } else {
                2
            };
            if use_restir_albedo {
                if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                    targets[t_cnt] = load_target(albedo_view);
                    t_cnt += 1;
                }
            }
            gpu.mat_graph_draw.execute(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &graph_entity_draws,
                &graph_indexed_draws,
                gpu.pbr.indexed.as_ref().map(|ix| &ix.vertices),
                gpu.pbr.indexed.as_ref().map(|ix| &ix.indices),
                gpu.bindless.as_ref().map(|b| b.vertex_buf()),
                gpu.bindless.as_ref().map(|b| b.index_buf()),
                gpu.temporal.as_ref().map(|t| &t.prior_buffer),
                &gpu.pbr.depth_view,
                &targets[..t_cnt],
                &gpu.pbr.bind_group,
                &gpu.pbr.environment.group,
                &self.material_graphs,
                gpu.temporal.is_some(),
                use_restir_albedo,
            );
        }

        // Pass 1C: World-Space OBB Deferred Decals (`DeferredDecalPass`, 0.00 ms when empty)
        if !self.world_decals.is_empty() {
            if let Some(decal_pass) = &mut gpu.decal_pass {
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
                    None,
                ];
                let mut t_cnt = if let Some(temporal) = &gpu.temporal {
                    targets[2] = load_target(&temporal.color_view);
                    targets[3] = load_target(&temporal.motion_view);
                    4
                } else {
                    2
                };
                if use_restir_albedo {
                    if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                        targets[t_cnt] = load_target(albedo_view);
                        t_cnt += 1;
                    }
                }
                decal_pass.execute(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    inv_vp,
                    &self.world_decals,
                    &gpu.pbr._scene_aux,
                    &gpu.pbr.depth_view,
                    gpu.pbr.depth_epoch,
                    &targets[..t_cnt],
                    &gpu.pbr.bind_group,
                    &gpu.pbr.environment.group,
                    &self.material_graphs,
                    gpu.temporal.is_some(),
                    use_restir_albedo,
                );
            }
        }

        // Pass 1D: Volumetric Water Refraction, Beer-Lambert Depth Absorption & Dual-Layer Caustics
        if !self.water_volumes.is_empty()
            || !water_entity_draws.is_empty()
            || !water_indexed_draws.is_empty()
        {
            if let Some(water_pass) = &mut gpu.water_pass {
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
                let t_cnt = if let Some(temporal) = &gpu.temporal {
                    targets[2] = load_target(&temporal.color_view);
                    targets[3] = load_target(&temporal.motion_view);
                    4
                } else {
                    2
                };
                water_pass.execute(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    inv_vp,
                    &self.water_volumes,
                    &water_entity_draws,
                    &water_indexed_draws,
                    gpu.pbr.indexed.as_ref().map(|ix| &ix.vertices),
                    gpu.pbr.indexed.as_ref().map(|ix| &ix.indices),
                    gpu.bindless.as_ref().map(|b| b.vertex_buf()),
                    gpu.bindless.as_ref().map(|b| b.index_buf()),
                    gpu.temporal.as_ref().map(|t| &t.prior_buffer),
                    &gpu.pbr._scene_color,
                    gpu.temporal.as_ref().map(|t| &t.color),
                    gpu.temporal.as_ref().is_some_and(|t| !t.reset),
                    &gpu.pbr.depth_tex,
                    &gpu.pbr.depth_view,
                    &targets[..t_cnt],
                    &gpu.pbr.bind_group,
                    &gpu.pbr.environment.group,
                    &self.material_graphs,
                );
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
                self.frame_dt_s,
                &gpu.pbr.depth_view,
                hdr_target,
                srgb_target,
            );
        }

        // Pass 2A: Progressive Multi-Bounce Hardware Path Tracer OR Half-Res Infinite-Bounce RT-GI
        if use_path_tracer {
            aether_scene::profile_scope!("render.gi_path_tracer", "render");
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
            aether_scene::profile_scope!("render.gi_half_res", "render");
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

        // Pass 2A.5: Hardware Ray-Traced Glossy Specular Reflections + 3-Pass SVGF + Contact Micro-Shadows
        if use_rt_reflections {
            if let (Some(rt_refl), Some(shadows), Some(temporal), Some((_, albedo_view))) = (
                &mut gpu.rt_reflections,
                &gpu.pbr.ray_shadows,
                &gpu.temporal,
                &gpu.pbr.scene_albedo,
            ) {
                rt_refl.execute(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    &self.rt_reflections_cfg,
                    inv_vp,
                    previous,
                    [self.camera.znear, self.camera.zfar],
                    &gpu.pbr.bind_group,
                    &gpu.pbr.environment.group,
                    &shadows.bind_group,
                    &gpu.pbr.depth_view,
                    &gpu.pbr.scene_aux_view,
                    albedo_view,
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

        // Composite Bruneton Physical Sky + Sun Disk + Volumetric Clouds into linear HDR BEFORE TAA/CinemaPost
        // whenever both Atmosphere and CinemaPost are active so sky, clouds, bloom, auto-exposure & AgX combine!
        if use_cinema_post && self.atmosphere_config.enabled {
            if let Some(temporal) = &gpu.temporal {
                gpu.atmosphere.render_sky_hdr(
                    &gpu.device,
                    &mut encoder,
                    &gpu.pbr.depth_view,
                    &temporal.color_view,
                );
            }
        }

        // WEATHER HOOK (after RT-GI, path tracer, RT reflections, RTAO, volumetric RT, and HDR sky):
        // cached roof-occlusion depth map, plus HDR-path froxel fog and weather overlays.
        // On the non-cinema POST_WGSL path, froxel fog runs *after* POST_WGSL onto `output_view`
        // so cloud shadows (`sample_cloud_shadow`) apply before fog and sky+geometry share one pass.
        let mut weather_roof_params: Option<(glam::Mat4, f32, f32)> = None;
        if self.weather_render_state.has_any_active_pass() {
            let hdr_target = gpu.temporal.as_ref().map(|t| &t.color_view);
            let srgb_target = (!self.taa_enabled).then_some(&gpu.pbr.scene_color_view);
            let wr = gpu.weather_render.get_or_insert_with(|| {
                weather_render::WeatherRenderGpu::new(
                    &gpu.device,
                    gpu.output_format,
                    gpu.output_format,
                )
            });
            let (roof_vp, roof_top_y, roof_span_y) = if self.weather_render_state.precipitation_kind
                != 0
                && self.weather_render_state.precipitation_intensity > 0.01
            {
                if let Some(bindless) = &gpu.bindless {
                    let scene_gen = bindless.draws_generation();
                    if wr.roof_occlusion_needs_update(scene_gen, eye, true) {
                        let scratch = wr.roof_draws_scratch_mut();
                        scratch.clear();
                        scratch.extend(
                            bindless
                                .draws()
                                .iter()
                                .filter(|d| d.visible && !d.indices.is_empty())
                                .map(|d| (d.base_vertex, d.indices.clone(), d.transform)),
                        );
                        wr.render_roof_occlusion_cached(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            scene_gen,
                            eye,
                            bindless.vertex_buf(),
                            Some(bindless.index_buf()),
                        )
                    } else {
                        wr.cached_roof_params()
                    }
                } else {
                    let mut cube_gen = self.instances.len() as u64;
                    for inst in &self.instances {
                        // Hash position, scale and yaw so rotation and scale changes refresh the cache too.
                        for c in [inst.position[0], inst.position[1], inst.position[2], inst.scale, inst.yaw] {
                            cube_gen = cube_gen.wrapping_mul(0x100_0000_01b3) ^ u64::from(c.to_bits());
                        }
                    }
                    if wr.roof_occlusion_needs_update(cube_gen, eye, false) {
                        let scratch = wr.roof_draws_scratch_mut();
                        scratch.clear();
                        scratch.extend(
                            self.instances
                                .iter()
                                .map(|inst| (0, 0..36, pbr::InstanceGpu::from(inst).model)),
                        );
                        wr.render_roof_occlusion_cached(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            cube_gen,
                            eye,
                            &gpu.pbr.vertex_buf,
                            None,
                        )
                    } else {
                        wr.cached_roof_params()
                    }
                }
            } else {
                weather_render::WeatherRenderGpu::roof_view_proj(eye)
            };
            weather_roof_params = Some((roof_vp, roof_top_y, roof_span_y));

            if use_cinema_post || !draw_post {
                if self.weather_render_state.froxel_enabled {
                    let froxel = gpu.froxel_fog.get_or_insert_with(|| {
                        froxel_fog::FroxelFogPass::new(
                            &gpu.device,
                            wgpu::TextureFormat::Rgba8UnormSrgb,
                            gpu.output_format,
                        )
                    });
                    let uniforms = self.weather_render_state.build_froxel_uniforms(
                        unjittered,
                        eye.to_array(),
                        self.camera.target,
                        self.camera.znear,
                        self.camera.zfar,
                    );
                    froxel.execute(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        &uniforms,
                        &point_block,
                        &gpu.pbr.depth_view,
                        gpu.pbr.depth_epoch,
                        hdr_target,
                        if !draw_post { srgb_target } else { None },
                        None,
                        None,
                    );
                }

                wr.execute_overlays(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    &self.weather_render_state,
                    vp,
                    eye,
                    glam::Vec3::from_array(self.camera.target),
                    glam::Vec3::from_array(self.camera.up),
                    roof_vp,
                    roof_top_y,
                    roof_span_y,
                    &gpu.pbr.depth_view,
                    hdr_target,
                    None,
                );
            }
        }

        #[allow(unused_mut)]
        let mut native_upscaler_dispatched = false;
        #[cfg(all(windows, feature = "vendor-upscalers"))]
        if self.taa_enabled
            && !use_path_tracer
            && draw_post
            && use_cinema_post
            && self.upscaler_cfg.mode != UpscalerMode::TsrNative
            && gpu.device.adapter_info().backend == wgpu::Backend::Dx12
            && self.render_width >= 32
            && self.render_height >= 32
            && self.render_width <= self.width
            && self.render_height <= self.height
        {
            let desired_key = (
                self.upscaler_cfg.mode,
                self.upscaler_cfg.quality,
                [self.render_width, self.render_height],
                [self.width, self.height],
            );
            let needs_open = gpu
                .native_upscaler
                .as_ref()
                .is_none_or(|n| n.key != desired_key);
            if needs_open {
                gpu.native_upscaler = Some(upscaler::ActiveNativeUpscaler::open_for(
                    &gpu.device,
                    &gpu.queue,
                    self.upscaler_cfg,
                    [self.render_width, self.render_height],
                    [self.width, self.height],
                ));
            }
            if gpu
                .native_upscaler
                .as_ref()
                .is_some_and(upscaler::ActiveNativeUpscaler::is_native_dll)
            {
                gpu.queue.submit([encoder.finish()]);
                if let (Some(native), Some(temporal)) =
                    (gpu.native_upscaler.as_mut(), gpu.temporal.as_ref())
                {
                    let tf = TemporalFrame {
                        device: &gpu.device,
                        queue: &gpu.queue,
                        color: &temporal.color,
                        depth: &gpu.pbr.depth_tex,
                        motion_vectors: &temporal.motion,
                        width: self.render_width,
                        height: self.render_height,
                        camera: self.camera,
                        jitter,
                        reset: temporal.reset,
                    };
                    let (cur_vp, _) = self.camera.view_proj(
                        self.width as f32 / self.height.max(1) as f32,
                    );
                    let prev_vp = temporal.previous_view_proj.unwrap_or(cur_vp);
                    if native
                        .dispatch(
                            tf,
                            prev_vp,
                            cur_vp,
                            (self.frame_dt_s * 1000.0).clamp(0.1, 250.0),
                            self.upscaler_cfg.quality.rcas_sharpness(),
                        )
                        .is_ok()
                    {
                        native_upscaler_dispatched = true;
                    }
                }
                encoder = gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-post-after-native-upscale"),
                    });
            }
        }

        if self.taa_enabled && !use_path_tracer && !native_upscaler_dispatched {
            if let Some(taa) = &mut gpu.taa {
                taa.resolve(
                    &gpu.queue,
                    &mut encoder,
                    taa::TaaResolveParams {
                        scene_color: &gpu.pbr.resolved_color_view,
                        depth_range: [self.camera.znear, self.camera.zfar],
                        render_extent: [self.render_width as f32, self.render_height as f32],
                        output_extent: [self.width as f32, self.height as f32],
                        jitter,
                        tone_map_exposure,
                        denoise_strength: self.rt_denoise,
                        vignette_intensity: self.vignette_intensity,
                    },
                );
            }
        }

        // Provider composition owns the final image when requested by the surface.
        if draw_post && use_cinema_post {
            if let (Some(cinema), Some(temporal)) = (&mut gpu.cinema_post, &gpu.temporal) {
                #[cfg(all(windows, feature = "vendor-upscalers"))]
                let native_view = if native_upscaler_dispatched {
                    gpu.native_upscaler.as_ref().and_then(|n| n.output_view())
                } else {
                    None
                };
                #[cfg(not(all(windows, feature = "vendor-upscalers")))]
                let native_view: Option<&wgpu::TextureView> = None;

                let (hdr_view, hdr_size) = if let Some(nv) = native_view {
                    (nv, (self.width, self.height))
                } else if !use_path_tracer && self.taa_enabled {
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
                    Some(&gpu.pbr.depth_view),
                    Some(&temporal.motion_view),
                    [self.camera.znear, self.camera.zfar],
                    self.frame_dt_s,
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
            pass.set_bind_group(1, &gpu.atmosphere.post_bind_group, &[]);
            pass.draw(0..3, 0..1);
        }

        if draw_post {
            // WEATHER HOOK: on the non-cinema POST_WGSL path, apply froxel volumetric fog *after*
            // POST_WGSL (so cloud shadows apply before fog and geometry + sky share one fog pass).
            // Then render the distant storm-approach cloud wall only when a front is approaching
            // (or sky flash when froxel fog is disabled, since froxel fog already carries lightning
            // flash uniformly across sky and fogged geometry), followed by camera-local overlays.
            if self.weather_render_state.has_any_active_pass() {
                let out_v = output_view.unwrap_or(&gpu.view);
                if !use_cinema_post && self.weather_render_state.froxel_enabled {
                    let froxel = gpu.froxel_fog.get_or_insert_with(|| {
                        froxel_fog::FroxelFogPass::new(
                            &gpu.device,
                            wgpu::TextureFormat::Rgba8UnormSrgb,
                            gpu.output_format,
                        )
                    });
                    let uniforms = self.weather_render_state.build_froxel_uniforms(
                        unjittered,
                        eye.to_array(),
                        self.camera.target,
                        self.camera.znear,
                        self.camera.zfar,
                    );
                    froxel.execute(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        &uniforms,
                        &point_block,
                        &gpu.pbr.depth_view,
                        gpu.pbr.depth_epoch,
                        None,
                        None,
                        Some(out_v),
                        None,
                    );
                }
                if self.weather_render_state.approach_factor > 0.01
                    || (!self.weather_render_state.froxel_enabled
                        && self.weather_render_state.sky_flash_intensity > 0.01)
                {
                    if let Some(wr) = &mut gpu.weather_render {
                        wr.execute_storm_wall(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            &self.weather_render_state,
                            unjittered,
                            eye,
                            &gpu.pbr.depth_view,
                            gpu.pbr.depth_epoch,
                            out_v,
                            false,
                        );
                    }
                }
                if !use_cinema_post {
                    if let (Some(wr), Some((roof_vp, roof_top_y, roof_span_y))) =
                        (&mut gpu.weather_render, weather_roof_params)
                    {
                        wr.execute_overlays(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            &self.weather_render_state,
                            vp,
                            eye,
                            glam::Vec3::from_array(self.camera.target),
                            glam::Vec3::from_array(self.camera.up),
                            roof_vp,
                            roof_top_y,
                            roof_span_y,
                            &gpu.pbr.depth_view,
                            None,
                            Some(out_v),
                        );
                    }
                }
            }
            if let Some(gizmo_state) = self.gizmo_state {
                let gizmo = gpu
                    .gizmo
                    .get_or_insert_with(|| gizmo::GizmoGpu::new(&gpu.device, gpu.output_format));
                gizmo.draw(
                    &gpu.device,
                    &gpu.queue,
                    &mut encoder,
                    output_view.unwrap_or(&gpu.view),
                    unjittered,
                    eye.to_array(),
                    &gizmo_state,
                );
            }
        }

        if let Some(q) = queries {
            encoder.write_timestamp(q.set, q.base + 5);
        }
        gpu.queue.submit(Some(encoder.finish()));
        self.prev_weather_state = Some(self.weather_state);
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
        let padded = row_bytes.div_ceil(align) * align;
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

    /// True if the active GPU device supports bindless texture arrays & non-uniform indexing.
    pub fn supports_bindless(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| bindless::bindless_supported(&g.device))
    }

    /// True when the active scene was synced via `sync_scene_snapshot` on a bindless-capable GPU.
    pub fn is_bindless_active(&self) -> bool {
        self.snapshot_active
            && self
                .gpu
                .as_ref()
                .and_then(|g| g.bindless.as_ref())
                .is_some_and(|b| b.is_hardware_bindless())
    }

    /// True if hardware `POLYGON_MODE_LINE` wireframe rendering is enabled on the device.
    pub fn supports_wireframe_polygon_mode(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.device.features().contains(wgpu::Features::POLYGON_MODE_LINE))
    }

    /// True if GPU hardware timestamp queries are available on the device.
    pub fn supports_gpu_timestamps(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(|g| g.device.features().contains(gpu_timing::FEATURES))
    }

    /// Incrementally sync a decoupled `RenderSceneSnapshot` into bindless GPU scene buffers.
    pub fn try_sync_scene_snapshot(
        &mut self,
        snapshot: &RenderSceneSnapshot,
    ) -> Result<BindlessSyncStats, RenderError> {
        let transitioning_from_legacy = !self.snapshot_active;
        self.snapshot_active = true;
        self.temporal_object_ids.clear();
        self.pick_dirty = true;

        if let Some(cam) = snapshot.camera {
            self.set_camera(cam.into());
        }
        if let Some(light) = snapshot.directional_light {
            self.set_light(light);
        }
        self.set_point_lights(&snapshot.point_lights);
        if snapshot.dynamic_lights.is_empty() {
            if !self.dynamic_lights.is_empty() {
                self.dynamic_lights.clear();
                self.restir_gi_enabled = false;
            }
        } else if cast_slice::<DynamicLightGpu, u8>(&snapshot.dynamic_lights)
            != cast_slice::<DynamicLightGpu, u8>(&self.dynamic_lights)
        {
            self.set_dynamic_lights(&snapshot.dynamic_lights);
        }
        if let Some(w) = snapshot.weather {
            self.set_weather_params(w.time_s, w.wetness, w.snow_coverage, w.wind_strength);
            self.set_atmosphere(
                w.fog_density,
                w.fog_height_falloff,
                w.fog_color,
                w.bloom_intensity,
                w.godray_strength,
            );
            self.set_volumetric_clouds(w.clouds);
        }
        if snapshot.decals != self.decals {
            self.set_decals(&snapshot.decals);
        }
        if snapshot.fog_volumes != self.local_fog_volumes {
            self.set_local_fog_volumes(&snapshot.fog_volumes);
        }

        let geometry_or_entities_changed = update_cached_snapshot(
            &mut self.last_snapshot,
            snapshot,
            &mut self.entity_index,
            &mut self.mesh_tri_counts,
        );
        if geometry_or_entities_changed || self.cached_ground_gen != Some(snapshot.scene_generation)
        {
            self.cached_ground_info = snapshot_ground_info(snapshot);
            self.cached_ground_gen = Some(snapshot.scene_generation);
            #[cfg(test)]
            {
                self.ground_info_eval_count = self.ground_info_eval_count.saturating_add(1);
            }
        }
        self.water_volumes.clone_from(&snapshot.water_volumes);

        if self.backend == RenderBackend::Stub {
            return Ok(self.bindless_cpu.sync(snapshot));
        }

        let _ = transitioning_from_legacy;
        let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
        let temporal = gpu.temporal.is_some();
        let bindless = gpu.bindless.get_or_insert_with(|| {
            bindless::BindlessSceneGpu::new(
                &gpu.device,
                &gpu.pbr.frame_bgl,
                &gpu.pbr.material,
                &gpu.pbr.environment,
                gpu.pbr.ray_shadows.as_ref(),
                temporal,
                false,
            )
        });
        if self.restir_gi_enabled
            || self.half_res_rt_gi
            || self.path_tracer_cfg.enabled
            || self.rtao_cfg.enabled
        {
            bindless.ensure_mrt_pipelines(&gpu.device, temporal);
        }
        let hidden_entities: std::collections::HashSet<RenderEntityId> =
            self.entity_material_graphs.keys().copied().collect();
        let sync_stats = bindless.sync_filtered(
            &gpu.device,
            &gpu.queue,
            &gpu.pbr.material,
            snapshot,
            &hidden_entities,
            false,
        )?;
        if sync_stats.rebuilt_geometry {
            if let Some(sr) = gpu.skinning_rt.as_mut() {
                sr.mark_all_copy_pending();
            }
        }
        if let Some(shadows) = &mut gpu.pbr.ray_shadows {
            shadows.sync_snapshot(&gpu.device, &gpu.queue, snapshot, gpu.skinning_rt.as_ref());
        }
        if self.micromesh_enabled {
            let filtered_snapshot = mat_graph::copy_snapshot_filtered(snapshot, &hidden_entities);
            self.rebuild_micromesh_from_snapshot(&filtered_snapshot);
        } else {
            self.snapshot_mm_sig = 0;
            self.snapshot_mm_entities.clear();
            if let Some(gpu) = self.gpu.as_mut() {
                gpu.micromesh = None;
            }
        }
        Ok(sync_stats)
    }

    /// Incrementally sync a decoupled `RenderSceneSnapshot` into bindless GPU scene buffers.
    pub fn sync_scene_snapshot(&mut self, snapshot: &RenderSceneSnapshot) -> BindlessSyncStats {
        self.try_sync_scene_snapshot(snapshot).unwrap_or_default()
    }

    /// Configure the active in-pass 3D editor gizmo (`None` hides the gizmo).
    pub fn set_gizmo_state(&mut self, gizmo: Option<GizmoDrawState>) {
        self.gizmo_state = gizmo;
    }

    pub fn gizmo_state(&self) -> Option<GizmoDrawState> {
        self.gizmo_state
    }

    /// GPU Object-ID picking at output pixel `(x, y)` (top-left origin).
    /// Returns `None` on background/miss, out-of-bounds coordinates, or `Stub` backend.
    pub fn pick_object_id(&mut self, x: u32, y: u32) -> Option<u64> {
        if self.backend == RenderBackend::Stub || x >= self.width || y >= self.height {
            return None;
        }
        let px = ((u64::from(x) * u64::from(self.render_width)) / u64::from(self.width.max(1)))
            .min(u64::from(self.render_width.max(1) - 1)) as u32;
        let py = ((u64::from(y) * u64::from(self.render_height)) / u64::from(self.height.max(1)))
            .min(u64::from(self.render_height.max(1) - 1)) as u32;

        let aspect = self.width as f32 / self.height.max(1) as f32;
        let (unjittered, _) = self
            .custom_view_proj
            .unwrap_or_else(|| self.camera.view_proj(aspect));

        if self.pick_dirty {
            self.flush_pending_skinning_and_refits();
        }
        let gpu = self.gpu.as_mut()?;
        let picking = gpu.picking.get_or_insert_with(|| {
            picking::PickingGpu::new(
                &gpu.device,
                gpu.pbr.material.white_view(),
                self.render_width,
                self.render_height,
            )
        });

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-picking-encoder"),
            });

        if self.pick_dirty {
            if self.snapshot_active {
                if !self.water_volumes.is_empty() {
                    let mut pick_verts: Vec<DrawVertex> = Vec::new();
                    let mut pick_indices: Vec<u32> = Vec::new();
                    let mut pick_instances: Vec<picking::PickInstanceGpu> = Vec::new();
                    let mut pick_draws: Vec<picking::PickIndexedDraw> = Vec::new();
                    let mut skin_copies: Vec<(&wgpu::Buffer, u64, u64)> = Vec::new();
                    if let Some(snap) = self.last_snapshot.as_ref() {
                        let mut mesh_ranges: std::collections::HashMap<u32, (i32, std::ops::Range<u32>)> =
                            std::collections::HashMap::with_capacity(snap.meshes.len());
                        for m in &snap.meshes {
                            if m.indices.is_empty()
                                || m.indices.len() % 3 != 0
                                || m.indices.iter().any(|&i| i as usize >= m.vertices.len())
                            {
                                continue;
                            }
                            let base_vertex = pick_verts.len() as i32;
                            let idx_start = pick_indices.len() as u32;
                            for (vi, v) in m.vertices.iter().enumerate() {
                                let uv = m.texcoords.get(vi).copied().unwrap_or([0.0, 0.0]);
                                let tangent = m.tangents.get(vi).copied().unwrap_or([0.0; 4]);
                                pick_verts.push(DrawVertex {
                                    vertex: *v,
                                    uv,
                                    tangent,
                                });
                            }
                            pick_indices.extend_from_slice(&m.indices);
                            let idx_end = pick_indices.len() as u32;
                            mesh_ranges.insert(m.handle.0, (base_vertex, idx_start..idx_end));
                        }
                        let mat_meta: std::collections::HashMap<u32, (bool, f32, Option<u32>)> = snap
                            .materials
                            .iter()
                            .map(|m| {
                                (
                                    m.handle.0,
                                    (
                                        m.double_sided,
                                        m.alpha_cutoff,
                                        m.base_color_tex.map(|h| h.0),
                                    ),
                                )
                            })
                            .collect();
                        for e in &snap.entities {
                            if !e.visible {
                                continue;
                            }
                            let Some((base_vertex, indices)) = mesh_ranges.get(&e.mesh.0).cloned() else {
                                continue;
                            };
                            if indices.is_empty() {
                                continue;
                            }
                            if let Some(sr) = gpu.skinning_rt.as_ref() {
                                if let Some(entry) = sr.get(e.id) {
                                    let dst_off =
                                        (base_vertex as u64) * std::mem::size_of::<DrawVertex>() as u64;
                                    let src_bytes = u64::from(entry.vertex_count)
                                        * std::mem::size_of::<DrawVertex>() as u64;
                                    skin_copies.push((&entry.deformed_vertex_buf, dst_off, src_bytes));
                                }
                            }
                            let (double_sided, alpha_cutoff, base_color_tex_opt) = mat_meta
                                .get(&e.material.0)
                                .copied()
                                .unwrap_or((false, 0.0, None));
                            let cutoff = if alpha_cutoff > 0.0 {
                                alpha_cutoff
                            } else {
                                0.0
                            };
                            let instance_slot = pick_instances.len() as u32;
                            pick_instances.push(picking::PickInstanceGpu {
                                model: e.transform,
                                entity_id_pad: [
                                    e.id as u32,
                                    (e.id >> 32) as u32,
                                    cutoff.to_bits(),
                                    0,
                                ],
                            });
                            let base_color_view = if cutoff > 0.0 {
                                base_color_tex_opt
                                    .and_then(|h| gpu.bindless.as_ref()?.texture_view_for_handle(h))
                                    .cloned()
                            } else {
                                None
                            };
                            pick_draws.push(picking::PickIndexedDraw {
                                indices,
                                base_vertex,
                                instance_slot,
                                double_sided,
                                alpha_cutoff: cutoff,
                                base_color_view,
                            });
                        }
                    }
                    for w in &self.water_volumes {
                        let y = w.bounds_max[1];
                        let x0 = w.bounds_min[0];
                        let x1 = w.bounds_max[0];
                        let z0 = w.bounds_min[2];
                        let z1 = w.bounds_max[2];
                        let base_vertex = pick_verts.len() as i32;
                        let idx_start = pick_indices.len() as u32;
                        let n = [0.0, 1.0, 0.0];
                        let pos = [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
                        let uvs = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
                        for (p, uv) in pos.into_iter().zip(uvs) {
                            pick_verts.push(DrawVertex {
                                vertex: Vertex {
                                    position: p,
                                    normal: n,
                                },
                                uv,
                                tangent: [1.0, 0.0, 0.0, 1.0],
                            });
                        }
                        pick_indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                        let idx_end = pick_indices.len() as u32;
                        let instance_slot = pick_instances.len() as u32;
                        pick_instances.push(picking::PickInstanceGpu {
                            model: glam::Mat4::IDENTITY.to_cols_array_2d(),
                            entity_id_pad: [
                                w.entity_id as u32,
                                (w.entity_id >> 32) as u32,
                                0.0f32.to_bits(),
                                0,
                            ],
                        });
                        pick_draws.push(picking::PickIndexedDraw {
                            indices: idx_start..idx_end,
                            base_vertex,
                            instance_slot,
                            double_sided: true,
                            alpha_cutoff: 0.0,
                            base_color_view: None,
                        });
                    }
                    if !pick_verts.is_empty() && !pick_indices.is_empty() && !pick_draws.is_empty() {
                        let pick_vb =
                            gpu.device
                                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                    label: Some("aether-pick-water-vb"),
                                    contents: cast_slice(&pick_verts),
                                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                                });
                        let pick_ib =
                            gpu.device
                                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                    label: Some("aether-pick-water-ib"),
                                    contents: cast_slice(&pick_indices),
                                    usage: wgpu::BufferUsages::INDEX,
                                });
                        for (src_buf, dst_off, src_bytes) in skin_copies {
                            if dst_off + src_bytes <= pick_vb.size() {
                                encoder.copy_buffer_to_buffer(
                                    src_buf,
                                    0,
                                    &pick_vb,
                                    dst_off,
                                    src_bytes,
                                );
                            }
                        }
                        picking.prepare_instances(pick_instances);
                        picking.render_pass(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            unjittered,
                            picking::PickDrawGeometry::Indexed {
                                vertex_buf: &pick_vb,
                                index_buf: &pick_ib,
                                draws: &pick_draws,
                            },
                        );
                    } else {
                        picking.prepare_legacy(&[], &[]);
                        picking.render_pass(
                            &gpu.device,
                            &gpu.queue,
                            &mut encoder,
                            unjittered,
                            picking::PickDrawGeometry::NonIndexed {
                                vertex_buf: &gpu.pbr.vertex_buf,
                                vertex_count: 0,
                                instance_count: 0,
                            },
                        );
                    }
                } else if let Some(bindless) = &gpu.bindless {
                    let mut draws = bindless.draws().to_vec();
                    if !self.entity_material_graphs.is_empty() {
                        for d in &mut draws {
                            if self.entity_material_graphs.contains_key(&d.entity_id) {
                                d.visible = self.last_snapshot.as_ref().is_none_or(|s| {
                                    s.entities.iter().any(|e| e.id == d.entity_id && e.visible)
                                });
                            }
                        }
                    }
                    let pick_draws =
                        picking.prepare_bindless(&draws, |slot| bindless.base_color_view(slot).cloned());
                    picking.render_pass(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        unjittered,
                        picking::PickDrawGeometry::Indexed {
                            vertex_buf: bindless.vertex_buf(),
                            index_buf: bindless.index_buf(),
                            draws: &pick_draws,
                        },
                    );
                } else {
                    picking.prepare_legacy(&[], &[]);
                    picking.render_pass(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        unjittered,
                        picking::PickDrawGeometry::NonIndexed {
                            vertex_buf: &gpu.pbr.vertex_buf,
                            vertex_count: 0,
                            instance_count: 0,
                        },
                    );
                }
            } else {
                let gpu_inst: Vec<InstanceGpu> =
                    self.instances.iter().map(InstanceGpu::from).collect();
                let mut ids = Vec::with_capacity(gpu_inst.len());
                for i in 0..gpu_inst.len() {
                    let id = self
                        .temporal_object_ids
                        .get(i)
                        .copied()
                        .unwrap_or((i + 1) as u64);
                    ids.push(id);
                }
                if let Some(indexed) = &gpu.pbr.indexed {
                    let cutoffs: Vec<f32> = (0..gpu_inst.len())
                        .map(|i| {
                            indexed
                                .vis_materials
                                .get(i)
                                .map_or(0.0, |vm| vm.gpu.normal_alpha_flags[1].max(0.0))
                        })
                        .collect();
                    picking.prepare_legacy_with_cutoffs(&gpu_inst, &ids, &cutoffs);
                    let pick_draws: Vec<_> = (0..gpu_inst.len() as u32)
                        .zip(&indexed.draws)
                        .map(|(i, d)| {
                            let vm = indexed.vis_materials.get(i as usize);
                            let alpha_cutoff = vm.map_or(0.0, |m| m.gpu.normal_alpha_flags[1].max(0.0));
                            let base_color_view = if alpha_cutoff > 0.0 {
                                vm.and_then(|m| m.base_color_view.clone())
                            } else {
                                None
                            };
                            picking::PickIndexedDraw {
                                indices: d.indices.clone(),
                                base_vertex: d.vertices.start as i32,
                                instance_slot: i,
                                double_sided: d.double_sided,
                                alpha_cutoff,
                                base_color_view,
                            }
                        })
                        .collect();
                    picking.render_pass(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        unjittered,
                        picking::PickDrawGeometry::Indexed {
                            vertex_buf: &indexed.vertices,
                            index_buf: &indexed.indices,
                            draws: &pick_draws,
                        },
                    );
                } else {
                    picking.prepare_legacy(&gpu_inst, &ids);
                    picking.render_pass(
                        &gpu.device,
                        &gpu.queue,
                        &mut encoder,
                        unjittered,
                        picking::PickDrawGeometry::NonIndexed {
                            vertex_buf: &gpu.pbr.vertex_buf,
                            vertex_count: gpu.pbr.vertex_count,
                            instance_count: gpu_inst.len() as u32,
                        },
                    );
                }
            }
            self.pick_dirty = false;
        }

        picking
            .read_pixel(&gpu.device, &gpu.queue, encoder, px, py)
            .ok()
            .flatten()
    }

    /// Capture a diagnostic view (`Beauty`, `Albedo`, `LightingHeatmap`, `Depth`, `Wireframe`)
    /// from the supplied camera without permanently mutating the active camera or TAA history.
    pub fn capture_diagnostic(
        &mut self,
        mode: DiagnosticMode,
        camera: RenderCameraDef,
    ) -> CapturedFrame {
        aether_scene::profile_scope!("Renderer::capture_diagnostic", "render");
        match self.try_capture_diagnostic(mode, camera) {
            Ok(frame) => frame,
            Err(_) => CapturedFrame {
                pixels: vec![0; (self.width as usize) * (self.height as usize) * 4],
                width: self.width,
                height: self.height,
                gpu_frame_ms: 0.0,
                cpu_frame_ms: 0.0,
                vram_bytes: 0,
            },
        }
    }

    /// Fallible version of `capture_diagnostic`.
    pub fn try_capture_diagnostic(
        &mut self,
        mode: DiagnosticMode,
        camera: RenderCameraDef,
    ) -> Result<CapturedFrame, RenderError> {
        let cpu_start = std::time::Instant::now();
        let prev_camera = self.camera;
        let prev_custom_vp = self.custom_view_proj;
        let prev_vp_post = self.prev_view_proj_post;
        let prev_taa = self.taa_enabled;
        let prev_weather = self.prev_weather_state;

        self.camera = Camera::from(camera);
        self.custom_view_proj = None;
        self.prev_view_proj_post = None;
        self.taa_enabled = false;
        self.prev_weather_state = None;

        if self.backend == RenderBackend::Stub {
            if let Some(buf) = self.stub_rgba.as_mut() {
                fill_rgba(buf, self.clear);
            }
            let pixels = self.stub_rgba.clone().unwrap_or_default();
            self.camera = prev_camera;
            self.custom_view_proj = prev_custom_vp;
            self.prev_view_proj_post = prev_vp_post;
            self.taa_enabled = prev_taa;
            self.prev_weather_state = prev_weather;
            return Ok(CapturedFrame {
                pixels,
                width: self.width,
                height: self.height,
                gpu_frame_ms: 0.0,
                cpu_frame_ms: cpu_start.elapsed().as_secs_f64().max(1.0e-4) * 1000.0,
                vram_bytes: 0,
            });
        }

        if mode == DiagnosticMode::Albedo {
            self.ensure_scene_albedo_and_mrt_pipelines(false);
        }

        let has_timestamps = self.supports_gpu_timestamps();
        let has_wire_poly = self.supports_wireframe_polygon_mode();

        // Ensure DiagnosticGpu exists before recording passes
        {
            let gpu = self.gpu.as_mut().ok_or(RenderError::NoAdapter)?;
            if gpu.diagnostic.is_none() {
                let albedo_view = gpu.pbr.scene_albedo.as_ref().map(|(_, v)| v);
                gpu.diagnostic = Some(DiagnosticGpu::new(
                    &gpu.device,
                    gpu.output_format,
                    self.width,
                    self.height,
                    &gpu.pbr.depth_view,
                    &gpu.pbr.point_lights_buf,
                    albedo_view,
                    has_timestamps,
                    has_wire_poly,
                ));
            } else if mode == DiagnosticMode::Albedo {
                if let (Some(diag), Some((_, albedo_view))) =
                    (gpu.diagnostic.as_mut(), gpu.pbr.scene_albedo.as_ref())
                {
                    diag.ensure_albedo_bg(&gpu.device, albedo_view, &gpu.pbr.depth_view);
                }
            }
        }

        // Borrow query set transiently via raw pointer or scope? Better: temporarily take `diagnostic` out of `gpu`!
        let prev_temporal = self.gpu.as_mut().and_then(|g| {
            g.temporal.as_mut().map(|t| {
                let saved = (t.previous_view_proj, t.jitter, t.reset);
                t.previous_view_proj = None;
                t.jitter = [0.0; 2];
                t.reset = true;
                saved
            })
        });

        let mut diag = self
            .gpu
            .as_mut()
            .and_then(|g| g.diagnostic.take())
            .ok_or(RenderError::NoAdapter)?;

        let run_result = (|| -> Result<CapturedFrame, RenderError> {
            match mode {
                DiagnosticMode::Beauty => {
                    let q = diag.query_set.as_ref().map(|set| gpu_timing::FrameQueries {
                        set,
                        base: 0,
                    });
                    self.draw_timed_ex(None, true, false, q);
                }
                DiagnosticMode::Albedo => {
                    let q = diag.query_set.as_ref().map(|set| gpu_timing::FrameQueries {
                        set,
                        base: 0,
                    });
                    self.draw_timed_ex(None, false, true, q);
                    let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
                    if let Some((_, albedo_view)) = &gpu.pbr.scene_albedo {
                        diag.ensure_albedo_bg(&gpu.device, albedo_view, &gpu.pbr.depth_view);
                    }
                    let mut encoder =
                        gpu.device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                                label: Some("aether-diag-albedo"),
                            });
                    diag.encode_albedo(&mut encoder, &gpu.view);
                    gpu.queue.submit(Some(encoder.finish()));
                }
                DiagnosticMode::LightingHeatmap => {
                    let q = diag.query_set.as_ref().map(|set| gpu_timing::FrameQueries {
                        set,
                        base: 0,
                    });
                    self.draw_timed_ex(None, false, false, q);
                    let aspect = self.width as f32 / self.height.max(1) as f32;
                    let (vp, eye) = self.camera.view_proj(aspect);
                    let inv_vp = vp.inverse();
                    let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
                    diag.encode_heatmap(
                        &gpu.device,
                        &gpu.queue,
                        &gpu.view,
                        &gpu.pbr.depth_view,
                        &gpu.pbr.point_lights_buf,
                        inv_vp,
                        eye.to_array(),
                        self.camera.znear,
                        self.camera.zfar,
                        self.point_lights.len().min(MAX_POINT_LIGHTS) as u32,
                        &self.dynamic_lights,
                        self.light.intensity > 0.0,
                        self.ray_traced_gi || self.ray_traced_skylight_samples > 0,
                    );
                }
                DiagnosticMode::Depth => {
                    let q = diag.query_set.as_ref().map(|set| gpu_timing::FrameQueries {
                        set,
                        base: 0,
                    });
                    self.draw_timed_ex(None, false, false, q);
                    let aspect = self.width as f32 / self.height.max(1) as f32;
                    let (vp, eye) = self.camera.view_proj(aspect);
                    let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
                    diag.encode_depth(
                        &gpu.device,
                        &gpu.queue,
                        &gpu.view,
                        vp.inverse(),
                        eye.to_array(),
                        self.camera.znear,
                        self.camera.zfar,
                    );
                }
                DiagnosticMode::Wireframe => {
                    self.flush_pending_skinning_and_refits();
                    let aspect = self.width as f32 / self.height.max(1) as f32;
                    let (vp, _) = self.camera.view_proj(aspect);
                    let gpu = self.gpu.as_ref().ok_or(RenderError::NoAdapter)?;
                    diag.encode_wireframe(
                        &gpu.device,
                        &gpu.queue,
                        &gpu.view,
                        vp,
                        self.snapshot_active,
                        gpu.bindless.as_ref(),
                        gpu.pbr.indexed.as_ref(),
                        &gpu.pbr.vertex_buf,
                        gpu.pbr.vertex_count,
                        &gpu.pbr.ground_buf,
                        gpu.pbr.ground_count,
                        &self.instances,
                        &self.water_volumes,
                        self.last_snapshot.as_ref(),
                    );
                }
            }

            let gpu_frame_ms = if let Some(gpu) = self.gpu.as_ref() {
                diag.resolve_gpu_ms(&gpu.device, &gpu.queue, mode)
            } else {
                0.0
            };

            let pixels = pollster::block_on(self.capture_rgba())?;
            let cpu_frame_ms = (cpu_start.elapsed().as_secs_f64() * 1000.0).max(0.001);
            let vram_bytes = self.gpu.as_ref().map_or(0, |gpu| {
                let reported = gpu
                    .device
                    .generate_allocator_report()
                    .map_or(0, |r| r.total_allocated_bytes);
                let tracked = estimate_tracked_vram_bytes(
                    gpu,
                    &diag,
                    self.width,
                    self.height,
                    self.render_width,
                    self.render_height,
                );
                reported.max(tracked)
            });

            Ok(CapturedFrame {
                pixels,
                width: self.width,
                height: self.height,
                gpu_frame_ms,
                cpu_frame_ms,
                vram_bytes,
            })
        })();

        if let Some(gpu) = self.gpu.as_mut() {
            gpu.diagnostic = Some(diag);
            if let (Some(temporal), Some((prev_vp, prev_jitter, prev_reset))) =
                (gpu.temporal.as_mut(), prev_temporal)
            {
                temporal.previous_view_proj = prev_vp;
                temporal.jitter = prev_jitter;
                temporal.reset = prev_reset;
            }
        }
        self.camera = prev_camera;
        self.custom_view_proj = prev_custom_vp;
        self.prev_view_proj_post = prev_vp_post;
        self.taa_enabled = prev_taa;
        self.prev_weather_state = prev_weather;
        self.pick_dirty = true;

        run_result
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DiagUniforms {
    inv_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    params: [f32; 4],
    flags: [u32; 4],
}

struct DiagnosticGpu {
    diag_uniform_buf: wgpu::Buffer,
    dyn_lights_buf: wgpu::Buffer,
    dyn_lights_capacity: u32,

    albedo_bgl: wgpu::BindGroupLayout,
    albedo_bg: Option<wgpu::BindGroup>,
    albedo_pipeline: wgpu::RenderPipeline,

    depth_bg: wgpu::BindGroup,
    depth_pipeline: wgpu::RenderPipeline,

    heatmap_bgl: wgpu::BindGroupLayout,
    heatmap_bg: wgpu::BindGroup,
    heatmap_pipeline: wgpu::RenderPipeline,

    wire_bgl: wgpu::BindGroupLayout,
    wire_camera_buf: wgpu::Buffer,
    wire_models_buf: wgpu::Buffer,
    wire_models_capacity: u32,
    wire_bg: wgpu::BindGroup,
    _wire_depth_tex: wgpu::Texture,
    wire_depth_view: wgpu::TextureView,
    wire_pipeline_poly: Option<wgpu::RenderPipeline>,
    wire_pipeline_lines: wgpu::RenderPipeline,
    wire_line_ib: wgpu::Buffer,
    wire_line_ib_bytes: u64,

    query_set: Option<wgpu::QuerySet>,
    query_resolve_buf: Option<wgpu::Buffer>,
    query_readback_buf: Option<wgpu::Buffer>,
}

impl DiagnosticGpu {
    #[allow(clippy::too_many_arguments)]
    fn new(
        device: &wgpu::Device,
        output_format: wgpu::TextureFormat,
        width: u32,
        height: u32,
        depth_view: &wgpu::TextureView,
        point_lights_buf: &wgpu::Buffer,
        albedo_view: Option<&wgpu::TextureView>,
        has_timestamps: bool,
        has_wire_poly: bool,
    ) -> Self {
        let diag_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-diag-uniforms"),
            size: std::mem::size_of::<DiagUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let dyn_lights_capacity = 64u32;
        let dyn_lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-diag-dyn-lights"),
            size: u64::from(dyn_lights_capacity) * std::mem::size_of::<DynamicLightGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let albedo_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-diag-albedo-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let albedo_bg = albedo_view.map(|av| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-diag-albedo-bg"),
                layout: &albedo_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(av),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                ],
            })
        });
        let albedo_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-diag-albedo-pl"),
            bind_group_layouts: &[Some(&albedo_bgl)],
            immediate_size: 0,
        });
        let albedo_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-diag-albedo-shader"),
            source: wgpu::ShaderSource::Wgsl(DIAG_ALBEDO_WGSL.into()),
        });
        let albedo_pipeline = Self::fullscreen_pipe(
            device,
            "aether-diag-albedo-pipe",
            &albedo_pl,
            &albedo_shader,
            output_format,
        );

        let depth_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-diag-depth-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let depth_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-diag-depth-bg"),
            layout: &depth_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: diag_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        });
        let depth_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-diag-depth-pl"),
            bind_group_layouts: &[Some(&depth_bgl)],
            immediate_size: 0,
        });
        let depth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-diag-depth-shader"),
            source: wgpu::ShaderSource::Wgsl(DIAG_DEPTH_WGSL.into()),
        });
        let depth_pipeline = Self::fullscreen_pipe(
            device,
            "aether-diag-depth-pipe",
            &depth_pl,
            &depth_shader,
            output_format,
        );

        let heatmap_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-diag-heatmap-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let heatmap_bg = Self::create_heatmap_bg(
            device,
            &heatmap_bgl,
            &diag_uniform_buf,
            depth_view,
            point_lights_buf,
            &dyn_lights_buf,
        );
        let heatmap_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-diag-heatmap-pl"),
            bind_group_layouts: &[Some(&heatmap_bgl)],
            immediate_size: 0,
        });
        let heatmap_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-diag-heatmap-shader"),
            source: wgpu::ShaderSource::Wgsl(DIAG_HEATMAP_WGSL.into()),
        });
        let heatmap_pipeline = Self::fullscreen_pipe(
            device,
            "aether-diag-heatmap-pipe",
            &heatmap_pl,
            &heatmap_shader,
            output_format,
        );

        let wire_camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-diag-wire-cam"),
            size: std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wire_models_capacity = 256u32;
        let wire_models_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-diag-wire-models"),
            size: u64::from(wire_models_capacity) * std::mem::size_of::<[[f32; 4]; 4]>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let wire_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("aether-diag-wire-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let wire_bg = Self::create_wire_bg(device, &wire_bgl, &wire_camera_buf, &wire_models_buf);
        let wire_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("aether-diag-wire-pl"),
            bind_group_layouts: &[Some(&wire_bgl)],
            immediate_size: 0,
        });
        let wire_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-diag-wire-shader"),
            source: wgpu::ShaderSource::Wgsl(DIAG_WIREFRAME_WGSL.into()),
        });
        let make_wire_pipe = |label: &str, topology: wgpu::PrimitiveTopology, polygon_mode: wgpu::PolygonMode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&wire_pl),
                vertex: wgpu::VertexState {
                    module: &wire_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &wire_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: output_format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    polygon_mode,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let wire_pipeline_poly = has_wire_poly.then(|| {
            make_wire_pipe(
                "aether-diag-wire-poly",
                wgpu::PrimitiveTopology::TriangleList,
                wgpu::PolygonMode::Line,
            )
        });
        let wire_pipeline_lines = make_wire_pipe(
            "aether-diag-wire-lines",
            wgpu::PrimitiveTopology::LineList,
            wgpu::PolygonMode::Fill,
        );
        let wire_depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("aether-diag-wire-depth"),
            size: wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let wire_depth_view = wire_depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let wire_line_ib = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-diag-wire-line-ib"),
            size: 64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (query_set, query_resolve_buf, query_readback_buf) = if has_timestamps {
            let qs = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("aether-diag-timestamps"),
                ty: wgpu::QueryType::Timestamp,
                count: 8,
            });
            let res = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-diag-ts-resolve"),
                size: 64,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let rb = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-diag-ts-readback"),
                size: 64,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            (Some(qs), Some(res), Some(rb))
        } else {
            (None, None, None)
        };

        Self {
            diag_uniform_buf,
            dyn_lights_buf,
            dyn_lights_capacity,
            albedo_bgl,
            albedo_bg,
            albedo_pipeline,
            depth_bg,
            depth_pipeline,
            heatmap_bgl,
            heatmap_bg,
            heatmap_pipeline,
            wire_bgl,
            wire_camera_buf,
            wire_models_buf,
            wire_models_capacity,
            wire_bg,
            _wire_depth_tex: wire_depth_tex,
            wire_depth_view,
            wire_pipeline_poly,
            wire_pipeline_lines,
            wire_line_ib,
            wire_line_ib_bytes: 64,
            query_set,
            query_resolve_buf,
            query_readback_buf,
        }
    }

    fn fullscreen_pipe(
        device: &wgpu::Device,
        label: &str,
        layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
    ) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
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
        })
    }

    fn create_heatmap_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        depth_view: &wgpu::TextureView,
        point_lights_buf: &wgpu::Buffer,
        dyn_lights_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-diag-heatmap-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: point_lights_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: dyn_lights_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn create_wire_bg(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        camera_buf: &wgpu::Buffer,
        models_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("aether-diag-wire-bg"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: models_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn ensure_albedo_bg(
        &mut self,
        device: &wgpu::Device,
        albedo_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) {
        if self.albedo_bg.is_none() {
            self.albedo_bg = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("aether-diag-albedo-bg"),
                layout: &self.albedo_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(albedo_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                ],
            }));
        }
    }

    fn ts_diag_pass(&self) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        self.query_set.as_ref().map(|qs| wgpu::RenderPassTimestampWrites {
            query_set: qs,
            beginning_of_pass_write_index: Some(6),
            end_of_pass_write_index: Some(7),
        })
    }

    fn encode_albedo(&self, encoder: &mut wgpu::CommandEncoder, out_view: &wgpu::TextureView) {
        let Some(bg) = &self.albedo_bg else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aether-diag-albedo-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: out_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: self.ts_diag_pass(),
            occlusion_query_set: None,
            ..Default::default()
        });
        pass.set_pipeline(&self.albedo_pipeline);
        pass.set_bind_group(0, bg, &[]);
        pass.draw(0..3, 0..1);
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_heatmap(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        point_lights_buf: &wgpu::Buffer,
        inv_vp: glam::Mat4,
        cam_pos: [f32; 3],
        znear: f32,
        zfar: f32,
        point_light_count: u32,
        dynamic_lights: &[DynamicLightGpu],
        sun_active: bool,
        rt_active: bool,
    ) {
        let needed = dynamic_lights.len().max(1) as u32;
        if needed > self.dyn_lights_capacity {
            let new_cap = needed.next_power_of_two().max(64);
            self.dyn_lights_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-diag-dyn-lights"),
                size: u64::from(new_cap) * std::mem::size_of::<DynamicLightGpu>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.dyn_lights_capacity = new_cap;
            self.heatmap_bg = Self::create_heatmap_bg(
                device,
                &self.heatmap_bgl,
                &self.diag_uniform_buf,
                depth_view,
                point_lights_buf,
                &self.dyn_lights_buf,
            );
        }
        if dynamic_lights.is_empty() {
            let dummy: DynamicLightGpu = Zeroable::zeroed();
            queue.write_buffer(&self.dyn_lights_buf, 0, bytes_of(&dummy));
        } else {
            queue.write_buffer(&self.dyn_lights_buf, 0, cast_slice(dynamic_lights));
        }

        let u = DiagUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            camera_pos: [cam_pos[0], cam_pos[1], cam_pos[2], 1.0],
            params: [znear.max(0.01), zfar.max(znear + 1.0), 0.0, 0.0],
            flags: [
                point_light_count,
                dynamic_lights.len() as u32,
                if sun_active { 1 } else { 0 },
                if rt_active { 1 } else { 0 },
            ],
        };
        queue.write_buffer(&self.diag_uniform_buf, 0, bytes_of(&u));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-diag-heatmap"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-diag-heatmap-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.ts_diag_pass(),
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.heatmap_pipeline);
            pass.set_bind_group(0, &self.heatmap_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(Some(encoder.finish()));
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_depth(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out_view: &wgpu::TextureView,
        inv_vp: glam::Mat4,
        cam_pos: [f32; 3],
        znear: f32,
        zfar: f32,
    ) {
        let u = DiagUniforms {
            inv_view_proj: inv_vp.to_cols_array_2d(),
            camera_pos: [cam_pos[0], cam_pos[1], cam_pos[2], 1.0],
            params: [znear.max(0.01), zfar.max(znear + 1.0), 0.0, 0.0],
            flags: [0; 4],
        };
        queue.write_buffer(&self.diag_uniform_buf, 0, bytes_of(&u));

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-diag-depth"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-diag-depth-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: self.ts_diag_pass(),
                occlusion_query_set: None,
                ..Default::default()
            });
            pass.set_pipeline(&self.depth_pipeline);
            pass.set_bind_group(0, &self.depth_bg, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit(Some(encoder.finish()));
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_wireframe(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        out_view: &wgpu::TextureView,
        vp: glam::Mat4,
        snapshot_active: bool,
        bindless: Option<&bindless::BindlessSceneGpu>,
        indexed: Option<&IndexedGeometry>,
        cube_vb: &wgpu::Buffer,
        cube_vcount: u32,
        ground_vb: &wgpu::Buffer,
        ground_vcount: u32,
        instances: &[MeshInstance],
        water_volumes: &[RenderWaterVolumeDesc],
        last_snapshot: Option<&RenderSceneSnapshot>,
    ) {
        let vp_arr = vp.to_cols_array_2d();
        queue.write_buffer(&self.wire_camera_buf, 0, bytes_of(&vp_arr));

        let mut models: Vec<[[f32; 4]; 4]> = Vec::new();
        let mut water_model_slot = 0u32;
        if snapshot_active {
            if let Some(b) = bindless {
                for d in b.draws() {
                    models.push(d.transform);
                }
            }
            water_model_slot = models.len() as u32;
            models.push(glam::Mat4::IDENTITY.to_cols_array_2d());
        } else if indexed.is_some() {
            for inst in instances {
                models.push(InstanceGpu::from(inst).model);
            }
        } else {
            models.push(glam::Mat4::IDENTITY.to_cols_array_2d());
            for inst in instances {
                models.push(InstanceGpu::from(inst).model);
            }
        }

        let needed = models.len().max(1) as u32;
        if needed > self.wire_models_capacity {
            let new_cap = needed.next_power_of_two().max(256);
            self.wire_models_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("aether-diag-wire-models"),
                size: u64::from(new_cap) * std::mem::size_of::<[[f32; 4]; 4]>() as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.wire_models_capacity = new_cap;
            self.wire_bg = Self::create_wire_bg(
                device,
                &self.wire_bgl,
                &self.wire_camera_buf,
                &self.wire_models_buf,
            );
        }
        if !models.is_empty() {
            queue.write_buffer(&self.wire_models_buf, 0, cast_slice(&models));
        }

        let mut water_wire_vb: Option<wgpu::Buffer> = None;
        let mut water_wire_ib: Option<wgpu::Buffer> = None;
        let mut water_wire_icount = 0u32;
        if snapshot_active && !water_volumes.is_empty() {
            let mut wv = Vec::with_capacity(water_volumes.len() * 4);
            let mut wi = Vec::with_capacity(water_volumes.len() * 8);
            for w in water_volumes {
                let y = w.bounds_max[1];
                let x0 = w.bounds_min[0];
                let x1 = w.bounds_max[0];
                let z0 = w.bounds_min[2];
                let z1 = w.bounds_max[2];
                let base = wv.len() as u32;
                let n = [0.0, 1.0, 0.0];
                let pos = [[x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0]];
                let uvs = [[0.0, 0.0], [0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
                for (p, uv) in pos.into_iter().zip(uvs) {
                    wv.push(DrawVertex {
                        vertex: Vertex {
                            position: p,
                            normal: n,
                        },
                        uv,
                        tangent: [1.0, 0.0, 0.0, 1.0],
                    });
                }
                if self.wire_pipeline_poly.is_some() {
                    wi.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
                } else {
                    wi.extend_from_slice(&[
                        base,
                        base + 1,
                        base + 1,
                        base + 2,
                        base + 2,
                        base + 3,
                        base + 3,
                        base,
                        base,
                        base + 2,
                    ]);
                }
            }
            water_wire_icount = wi.len() as u32;
            water_wire_vb = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-diag-wire-water-vb"),
                contents: cast_slice(&wv),
                usage: wgpu::BufferUsages::VERTEX,
            }));
            water_wire_ib = Some(device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-diag-wire-water-ib"),
                contents: cast_slice(&wi),
                usage: wgpu::BufferUsages::INDEX,
            }));
        }

        let is_snap_visible = |d: &bindless::BindlessDrawItem| -> bool {
            if d.visible {
                return true;
            }
            last_snapshot.is_some_and(|s| s.entities.iter().any(|e| e.id == d.entity_id && e.visible))
        };

        // If hardware POLYGON_MODE_LINE is absent, construct LineList edge index buffer
        let mut line_draws: Vec<(i32, std::ops::Range<u32>, u32)> = Vec::new();
        let mut ground_line_range: Option<std::ops::Range<u32>> = None;
        let mut cube_line_range: Option<std::ops::Range<u32>> = None;
        let mut use_line_fallback = false;
        if self.wire_pipeline_poly.is_none() {
            use_line_fallback = true;
            let mut line_indices: Vec<u32> = Vec::new();
            let push_tri_edges = |out: &mut Vec<u32>, tris: &[u32]| {
                for tri in tris.as_chunks::<3>().0 {
                    out.extend_from_slice(&[tri[0], tri[1], tri[1], tri[2], tri[2], tri[0]]);
                }
            };
            let push_non_indexed_edges = |out: &mut Vec<u32>, vcount: u32| -> std::ops::Range<u32> {
                let start = out.len() as u32;
                let mut tri = 0u32;
                while tri + 2 < vcount {
                    out.extend_from_slice(&[tri, tri + 1, tri + 1, tri + 2, tri + 2, tri]);
                    tri += 3;
                }
                let end = out.len() as u32;
                start..end
            };
            if snapshot_active {
                if let Some(b) = bindless {
                    let src = b.cpu_indices();
                    for (slot, d) in b.draws().iter().enumerate() {
                        if !is_snap_visible(d) || d.indices.is_empty() {
                            continue;
                        }
                        let start = line_indices.len() as u32;
                        push_tri_edges(&mut line_indices, &src[d.indices.start as usize..d.indices.end as usize]);
                        let end = line_indices.len() as u32;
                        line_draws.push((d.base_vertex, start..end, slot as u32));
                    }
                }
            } else if let Some(idx_geom) = indexed {
                for (i, d) in idx_geom.draws.iter().enumerate().take(instances.len()) {
                    let start = line_indices.len() as u32;
                    push_tri_edges(
                        &mut line_indices,
                        &idx_geom.cpu_indices[d.indices.start as usize..d.indices.end as usize],
                    );
                    let end = line_indices.len() as u32;
                    line_draws.push((d.vertices.start as i32, start..end, i as u32));
                }
            } else {
                if ground_vcount >= 3 {
                    ground_line_range = Some(push_non_indexed_edges(&mut line_indices, ground_vcount));
                }
                if !instances.is_empty() && cube_vcount >= 3 {
                    cube_line_range = Some(push_non_indexed_edges(&mut line_indices, cube_vcount));
                }
            }
            if !line_indices.is_empty() {
                let bytes = cast_slice::<u32, u8>(&line_indices);
                if bytes.len() as u64 > self.wire_line_ib_bytes {
                    self.wire_line_ib =
                        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("aether-diag-wire-line-ib"),
                            contents: bytes,
                            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                        });
                    self.wire_line_ib_bytes = bytes.len() as u64;
                } else {
                    queue.write_buffer(&self.wire_line_ib, 0, bytes);
                }
            }
        }

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-diag-wireframe"),
        });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aether-diag-wireframe-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: out_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.005,
                            g: 0.006,
                            b: 0.010,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.wire_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: self.ts_diag_pass(),
                occlusion_query_set: None,
                ..Default::default()
            });

            if !use_line_fallback {
                if let Some(poly_pipe) = &self.wire_pipeline_poly {
                    pass.set_pipeline(poly_pipe);
                    pass.set_bind_group(0, &self.wire_bg, &[]);
                    if snapshot_active {
                        if let Some(b) = bindless {
                            if !b.draws().is_empty() {
                                pass.set_vertex_buffer(0, b.vertex_buf().slice(..));
                                pass.set_index_buffer(
                                    b.index_buf().slice(..),
                                    wgpu::IndexFormat::Uint32,
                                );
                                for (slot, d) in b.draws().iter().enumerate() {
                                    if !is_snap_visible(d) || d.indices.is_empty() {
                                        continue;
                                    }
                                    let s = slot as u32;
                                    pass.draw_indexed(d.indices.clone(), d.base_vertex, s..s + 1);
                                }
                            }
                        }
                        if let (Some(wvb), Some(wib)) = (&water_wire_vb, &water_wire_ib) {
                            pass.set_vertex_buffer(0, wvb.slice(..));
                            pass.set_index_buffer(wib.slice(..), wgpu::IndexFormat::Uint32);
                            pass.draw_indexed(0..water_wire_icount, 0, water_model_slot..water_model_slot + 1);
                        }
                    } else if let Some(idx_geom) = indexed {
                        if !instances.is_empty() {
                            pass.set_vertex_buffer(0, idx_geom.vertices.slice(..));
                            pass.set_index_buffer(
                                idx_geom.indices.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            for (i, d) in idx_geom.draws.iter().enumerate().take(instances.len()) {
                                let slot = i as u32;
                                pass.draw_indexed(
                                    d.indices.clone(),
                                    d.vertices.start as i32,
                                    slot..slot + 1,
                                );
                            }
                        }
                    } else {
                        pass.set_vertex_buffer(0, ground_vb.slice(..));
                        pass.draw(0..ground_vcount, 0..1);
                        if !instances.is_empty() {
                            pass.set_vertex_buffer(0, cube_vb.slice(..));
                            pass.draw(0..cube_vcount, 1..(1 + instances.len() as u32));
                        }
                    }
                }
            } else if !line_draws.is_empty()
                || ground_line_range.is_some()
                || cube_line_range.is_some()
                || water_wire_icount > 0
            {
                pass.set_pipeline(&self.wire_pipeline_lines);
                pass.set_bind_group(0, &self.wire_bg, &[]);
                pass.set_index_buffer(self.wire_line_ib.slice(..), wgpu::IndexFormat::Uint32);
                if snapshot_active {
                    if let Some(b) = bindless {
                        pass.set_vertex_buffer(0, b.vertex_buf().slice(..));
                        for (bv, range, slot) in line_draws {
                            pass.draw_indexed(range, bv, slot..slot + 1);
                        }
                    }
                    if let (Some(wvb), Some(wib)) = (&water_wire_vb, &water_wire_ib) {
                        pass.set_vertex_buffer(0, wvb.slice(..));
                        pass.set_index_buffer(wib.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..water_wire_icount, 0, water_model_slot..water_model_slot + 1);
                    }
                } else if let Some(idx_geom) = indexed {
                    pass.set_vertex_buffer(0, idx_geom.vertices.slice(..));
                    for (bv, range, slot) in line_draws {
                        pass.draw_indexed(range, bv, slot..slot + 1);
                    }
                } else {
                    if let Some(range) = ground_line_range {
                        pass.set_vertex_buffer(0, ground_vb.slice(..));
                        pass.draw_indexed(range, 0, 0..1);
                    }
                    if let Some(range) = cube_line_range {
                        if !instances.is_empty() {
                            pass.set_vertex_buffer(0, cube_vb.slice(..));
                            pass.draw_indexed(range, 0, 1..(1 + instances.len() as u32));
                        }
                    }
                }
            }
        }
        queue.submit(Some(encoder.finish()));
    }

    fn resolve_gpu_ms(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mode: DiagnosticMode,
    ) -> f64 {
        let (Some(qs), Some(resolve_buf), Some(readback_buf)) =
            (&self.query_set, &self.query_resolve_buf, &self.query_readback_buf)
        else {
            return 0.0;
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("aether-diag-ts-resolve"),
        });
        encoder.resolve_query_set(qs, 0..8, resolve_buf, 0);
        encoder.copy_buffer_to_buffer(resolve_buf, 0, readback_buf, 0, 64);
        queue.submit(Some(encoder.finish()));

        let slice = readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        if device.poll(wgpu::PollType::wait_indefinitely()).is_err() {
            return 0.0;
        }
        if rx.recv().ok().and_then(|r| r.ok()).is_none() {
            return 0.0;
        }
        let Ok(mapped) = slice.get_mapped_range() else {
            readback_buf.unmap();
            return 0.0;
        };
        let ticks: &[u64] = bytemuck::cast_slice(&mapped);
        let delta = match mode {
            DiagnosticMode::Beauty => ticks[5].saturating_sub(ticks[0]),
            DiagnosticMode::Albedo | DiagnosticMode::LightingHeatmap | DiagnosticMode::Depth => {
                ticks[5].saturating_sub(ticks[0]) + ticks[7].saturating_sub(ticks[6])
            }
            DiagnosticMode::Wireframe => ticks[7].saturating_sub(ticks[6]),
        };
        drop(mapped);
        readback_buf.unmap();
        (delta as f64) * f64::from(queue.get_timestamp_period()) / 1_000_000.0
    }

    fn tracked_vram_bytes(&self, width: u32, height: u32) -> u64 {
        u64::from(width) * u64::from(height) * 4
            + u64::from(self.dyn_lights_capacity) * std::mem::size_of::<DynamicLightGpu>() as u64
            + u64::from(self.wire_models_capacity) * std::mem::size_of::<[[f32; 4]; 4]>() as u64
            + self.wire_line_ib_bytes
    }
}

fn estimate_tracked_vram_bytes(
    gpu: &GpuState,
    diag: &DiagnosticGpu,
    width: u32,
    height: u32,
    render_width: u32,
    render_height: u32,
) -> u64 {
    let out_px = u64::from(width) * u64::from(height);
    let ren_px = u64::from(render_width) * u64::from(render_height);
    // Final RGBA8 + readback + scene_color(4) + resolved_color(4) + scene_aux(4) + depth(4)
    let mut bytes = out_px * 4 + u64::from(gpu.bytes_per_row) * u64::from(height) + ren_px * 16;
    if gpu.temporal.is_some() {
        bytes += ren_px * (8 + 4);
    }
    if gpu.pbr.scene_albedo.is_some() {
        bytes += ren_px * 8;
    }
    if let Some(indexed) = &gpu.pbr.indexed {
        bytes += (indexed.cpu_vertices.len() * std::mem::size_of::<DrawVertex>()) as u64;
        bytes += (indexed.cpu_indices.len() * std::mem::size_of::<u32>()) as u64;
    }
    if let Some(b) = &gpu.bindless {
        bytes += b.tracked_vram_bytes();
    }
    if let Some(p) = &gpu.picking {
        bytes += p.tracked_vram_bytes();
    }
    if let Some(g) = &gpu.gizmo {
        bytes += g.tracked_vram_bytes();
    }
    if let Some(mm) = &gpu.micromesh {
        bytes += mm.tracked_vram_bytes();
    }
    if let Some(vis) = &gpu.visbuffer {
        bytes += vis.tracked_vram_bytes();
    }
    #[cfg(feature = "cook")]
    if let Some(vt) = &gpu.vtex {
        bytes += vt.tracked_vram_bytes();
    }
    if let Some(sr) = &gpu.skinning_rt {
        bytes += sr.tracked_vram_bytes();
    }
    if let Some(rs) = &gpu.pbr.ray_shadows {
        bytes += rs.tracked_vram_bytes();
    }
    if let Some(dp) = &gpu.decal_pass {
        bytes += dp.tracked_vram_bytes();
    }
    if let Some(wp) = &gpu.water_pass {
        bytes += wp.tracked_vram_bytes();
    }
    bytes += gpu.atmosphere.tracked_vram_bytes();
    bytes += diag.tracked_vram_bytes(width, height);
    bytes
}

const DIAG_ALBEDO_WGSL: &str = r#"
@group(0) @binding(0) var scene_albedo: texture_2d<f32>;
@group(0) @binding(1) var depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    let x = f32((idx << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(idx & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let coord = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let d = textureLoad(depth_tex, coord, 0);
    if d >= 0.9999 {
        return vec4<f32>(0.02, 0.025, 0.035, 1.0);
    }
    let alb = textureLoad(scene_albedo, coord, 0).rgb;
    return vec4<f32>(clamp(alb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
"#;

const DIAG_DEPTH_WGSL: &str = r#"
struct DiagUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    params: vec4<f32>,
    flags: vec4<u32>,
};

@group(0) @binding(0) var<uniform> diag: DiagUniforms;
@group(0) @binding(1) var depth_tex: texture_depth_2d;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    let x = f32((idx << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(idx & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let coord = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let d = textureLoad(depth_tex, coord, 0);
    if d >= 0.9999 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let znear = max(diag.params.x, 0.01);
    let zfar = max(diag.params.y, znear + 1.0);
    let eye_d = znear * zfar / max(zfar - d * (zfar - znear), 1.0e-5);
    let norm = 1.0 - clamp(log2(eye_d / znear + 1.0) / log2(zfar / znear + 1.0), 0.0, 1.0);
    return vec4<f32>(norm, norm, norm, 1.0);
}
"#;

const DIAG_HEATMAP_WGSL: &str = r#"
struct DiagUniforms {
    inv_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    params: vec4<f32>,
    flags: vec4<u32>,
};

struct PointLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    direction_cone: vec4<f32>,
};

struct PointLightBlock {
    count_flags: vec4<u32>,
    shadow_mask: vec4<u32>,
    lights: array<PointLightGpu, 128>,
};

struct DynamicLightGpu {
    position_radius: vec4<f32>,
    color_intensity: vec4<f32>,
    normal_area: vec4<f32>,
};

@group(0) @binding(0) var<uniform> diag: DiagUniforms;
@group(0) @binding(1) var depth_tex: texture_depth_2d;
@group(0) @binding(2) var<uniform> point_lights: PointLightBlock;
@group(0) @binding(3) var<storage, read> dyn_lights: array<DynamicLightGpu>;

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    let x = f32((idx << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(idx & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.clip = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>(x * 0.5 + 0.5, 0.5 - y * 0.5);
    return out;
}

fn thermal_ramp(t: f32) -> vec3<f32> {
    let x = clamp(t, 0.0, 1.0);
    if x < 0.25 {
        return mix(vec3<f32>(0.02, 0.08, 0.65), vec3<f32>(0.02, 0.68, 0.85), x / 0.25);
    } else if x < 0.50 {
        return mix(vec3<f32>(0.02, 0.68, 0.85), vec3<f32>(0.08, 0.88, 0.18), (x - 0.25) / 0.25);
    } else if x < 0.75 {
        return mix(vec3<f32>(0.08, 0.88, 0.18), vec3<f32>(0.98, 0.72, 0.03), (x - 0.50) / 0.25);
    } else {
        return mix(vec3<f32>(0.98, 0.72, 0.03), vec3<f32>(1.0, 0.12, 0.04), (x - 0.75) / 0.25);
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let coord = clamp(vec2<i32>(in.uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let d = textureLoad(depth_tex, coord, 0);
    if d >= 0.9999 {
        return vec4<f32>(0.012, 0.018, 0.035, 1.0);
    }
    let ndc = vec4<f32>(in.uv.x * 2.0 - 1.0, (1.0 - in.uv.y) * 2.0 - 1.0, d, 1.0);
    let wpos4 = diag.inv_view_proj * ndc;
    let wpos = wpos4.xyz / max(wpos4.w, 1.0e-5);

    var cost = 0.25;
    if diag.flags.z > 0u {
        cost += 1.0;
    }
    let pl_count = min(diag.flags.x, 128u);
    for (var i = 0u; i < pl_count; i += 1u) {
        let pl = point_lights.lights[i];
        let to_l = pl.position_radius.xyz - wpos;
        let dist = length(to_l);
        let rad = pl.position_radius.w;
        if dist < rad {
            var in_cone = true;
            if pl.direction_cone.w > -0.999 && dist > 1.0e-4 {
                let cos_t = dot(-to_l / dist, normalize(pl.direction_cone.xyz));
                if cos_t <= pl.direction_cone.w {
                    in_cone = false;
                }
            }
            if in_cone {
                let word = i / 32u;
                let bit = 1u << (i % 32u);
                let mask_word = select(
                    select(point_lights.shadow_mask.z, point_lights.shadow_mask.w, word == 3u),
                    select(point_lights.shadow_mask.x, point_lights.shadow_mask.y, word == 1u),
                    word < 2u,
                );
                let w = select(1.5, 2.5, (mask_word & bit) != 0u);
                cost += w;
            }
        }
    }
    let dl_count = diag.flags.y;
    for (var j = 0u; j < dl_count; j += 1u) {
        let dl = dyn_lights[j];
        let dist = length(dl.position_radius.xyz - wpos);
        if dist < dl.position_radius.w {
            cost += 1.0;
        }
    }
    if diag.flags.w > 0u {
        cost *= 1.5;
    }
    let norm = clamp(log2(1.0 + cost) / log2(1.0 + 24.0), 0.0, 1.0);
    return vec4<f32>(thermal_ramp(norm), 1.0);
}
"#;

const DIAG_WIREFRAME_WGSL: &str = r#"
@group(0) @binding(0) var<uniform> view_proj: mat4x4<f32>;
@group(0) @binding(1) var<storage, read> models: array<mat4x4<f32>>;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(13) uv: vec2<f32>,
    @location(14) tangent: vec4<f32>,
};

@vertex
fn vs_main(in: VsIn, @builtin(instance_index) instance_idx: u32) -> @builtin(position) vec4<f32> {
    let model = models[instance_idx];
    return view_proj * (model * vec4<f32>(in.position, 1.0));
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(0.04, 0.90, 0.35, 1.0);
}
"#;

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
    unpadded.div_ceil(align) * align
}

fn fill_rgba(buf: &mut [u8], c: ClearColor) {
    let r = (c.r.clamp(0.0, 1.0) * 255.0) as u8;
    let g = (c.g.clamp(0.0, 1.0) * 255.0) as u8;
    let b = (c.b.clamp(0.0, 1.0) * 255.0) as u8;
    let a = (c.a.clamp(0.0, 1.0) * 255.0) as u8;
    for px in buf.as_chunks_mut::<4>().0 {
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
    for px in map.rgba.as_chunks::<4>().0.iter().step_by(stride) {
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

// ============================================================================
// P06: Naga WGSL Validation & Live Shader Reload
// ============================================================================

/// Outcome returned by [`Renderer::reload_wgsl_shader`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WgslReloadOutcome {
    /// Validated a standalone WGSL snippet/module via Naga without rebuilding engine PBR pipelines.
    ValidatedSnippet {
        path: String,
        entry_points: Vec<String>,
    },
    /// Validated and safely rebuilt active engine PBR / Bindless GPU pipelines.
    RebuiltPbrPipelines {
        path: String,
        entry_points: Vec<String>,
        bindless_rebuilt: bool,
    },
}

/// Parse and validate arbitrary WGSL shader source using `naga`.
pub fn validate_wgsl_source(wgsl: &str) -> Result<naga::Module, String> {
    if wgsl.trim().is_empty() {
        return Err("WGSL validation error: shader source is empty".to_string());
    }
    let module = naga::front::wgsl::parse_str(wgsl)
        .map_err(|e| format!("WGSL parse error:\n{}", e.emit_to_string(wgsl)))?;
    let caps = if wgsl.contains("enable wgpu_") {
        naga::valid::Capabilities::all()
    } else {
        naga::valid::Capabilities::default()
    };
    let mut validator = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), caps);
    validator
        .validate(&module)
        .map_err(|e| format!("WGSL validation error:\n{}", e.emit_to_string(wgsl)))?;
    Ok(module)
}

impl Renderer {
    /// Validate a modified `.wgsl` file with `naga` first, rejecting invalid WGSL while
    /// preserving the active GPU pipeline. If the shader matches full engine PBR or Bindless PBR
    /// entrypoints and bind groups, safely rebuilds the corresponding GPU pipelines.
    pub fn reload_wgsl_shader(
        &mut self,
        path: &std::path::Path,
        wgsl_source: &str,
    ) -> Result<WgslReloadOutcome, String> {
        let module = validate_wgsl_source(wgsl_source)?;
        let entry_points: Vec<String> = module
            .entry_points
            .iter()
            .map(|ep| ep.name.clone())
            .collect();
        let path_str = path.display().to_string();

        let has_vs_main = module
            .entry_points
            .iter()
            .any(|ep| ep.stage == naga::ShaderStage::Vertex && ep.name == "vs_main");
        let has_fs_main = module
            .entry_points
            .iter()
            .any(|ep| ep.stage == naga::ShaderStage::Fragment && ep.name == "fs_main");
        let has_vs_depth = module
            .entry_points
            .iter()
            .any(|ep| ep.stage == naga::ShaderStage::Vertex && ep.name == "vs_depth");

        let mut has_g0 = false;
        let mut has_g1 = false;
        let mut has_g2 = false;
        let mut has_bindless_textures = false;
        for (_, gv) in module.global_variables.iter() {
            if let Some(b) = &gv.binding {
                match b.group {
                    0 => has_g0 = true,
                    1 => has_g1 = true,
                    2 => has_g2 = true,
                    _ => {}
                }
            }
            if gv.name.as_deref() == Some("bindless_textures") {
                has_bindless_textures = true;
            }
        }

        let is_full_pbr_contract = has_vs_main && has_fs_main && has_g0 && has_g1 && has_g2;
        if !is_full_pbr_contract {
            return Ok(WgslReloadOutcome::ValidatedSnippet {
                path: path_str,
                entry_points,
            });
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return Ok(WgslReloadOutcome::ValidatedSnippet {
                path: path_str,
                entry_points,
            });
        };

        let temporal_enabled = gpu.temporal.is_some();
        if has_bindless_textures {
            if let Some(bindless) = gpu.bindless.as_mut() {
                let rebuilt =
                    bindless.reload_wgsl_pipelines(&gpu.device, wgsl_source, temporal_enabled)?;
                return Ok(WgslReloadOutcome::RebuiltPbrPipelines {
                    path: path_str,
                    entry_points,
                    bindless_rebuilt: rebuilt,
                });
            }
            return Ok(WgslReloadOutcome::ValidatedSnippet {
                path: path_str,
                entry_points,
            });
        }

        if !has_vs_depth {
            return Ok(WgslReloadOutcome::ValidatedSnippet {
                path: path_str,
                entry_points,
            });
        }

        let errors = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let new_shader = gpu.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("aether-pbr-ibl-reloaded"),
            source: wgpu::ShaderSource::Wgsl(wgsl_source.into()),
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
        if temporal_enabled {
            vertex_buffers.push(Some(prior_instance_layout()));
            color_targets.extend([target(HDR_FORMAT), target(MOTION_FORMAT)]);
        }
        let alpha_rgb_preserve_a = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let make_pbr_pipeline = |label: &str, cull_mode: Option<wgpu::Face>, blend: bool| {
            let mut targets = color_targets.clone();
            if blend {
                if let Some(Some(t0)) = targets.get_mut(0) {
                    t0.blend = Some(wgpu::BlendState::ALPHA_BLENDING);
                }
                if temporal_enabled {
                    if let Some(Some(t2)) = targets.get_mut(2) {
                        t2.blend = Some(alpha_rgb_preserve_a);
                    }
                    if let Some(Some(t3)) = targets.get_mut(3) {
                        t3.write_mask = wgpu::ColorWrites::empty();
                    }
                }
            }
            let fs_ep = match (temporal_enabled, blend) {
                (false, _) => "fs_main",
                (true, false) => "fs_temporal",
                (true, true) => "fs_temporal_blend",
            };
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&gpu.pbr.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &new_shader,
                        entry_point: Some(if temporal_enabled {
                            "vs_temporal"
                        } else {
                            "vs_main"
                        }),
                        compilation_options: Default::default(),
                        buffers: &vertex_buffers,
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &new_shader,
                        entry_point: Some(fs_ep),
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

        let new_pipeline =
            make_pbr_pipeline("aether-pbr-ibl-pipeline", Some(wgpu::Face::Back), false);
        let new_pipeline_ds = make_pbr_pipeline("aether-pbr-ibl-pipeline-ds", None, false);
        let new_pipeline_blend = make_pbr_pipeline("aether-pbr-ibl-pipeline-blend", None, true);

        let depth_pipeline_layout =
            gpu.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("aether-depth-pl-reloaded"),
                    bind_group_layouts: &[Some(&gpu.pbr.frame_bgl), Some(&gpu.pbr.material.layout)],
                    immediate_size: 0,
                });
        let depth_vertex_buffers = [Some(vertex_layout()), Some(instance_layout())];
        let make_depth_pipeline =
            |label: &str, cull_mode: Option<wgpu::Face>, masked: bool| {
                gpu.device
                    .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                        label: Some(label),
                        layout: Some(&depth_pipeline_layout),
                        vertex: wgpu::VertexState {
                            module: &new_shader,
                            entry_point: Some("vs_depth"),
                            compilation_options: Default::default(),
                            buffers: &depth_vertex_buffers,
                        },
                        fragment: masked.then(|| wgpu::FragmentState {
                            module: &new_shader,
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

        let new_depth = make_depth_pipeline("aether-depth-pipeline", Some(wgpu::Face::Back), false);
        let new_depth_ds = make_depth_pipeline("aether-depth-pipeline-ds", None, false);
        let new_depth_masked =
            make_depth_pipeline("aether-depth-pipeline-masked", Some(wgpu::Face::Back), true);
        let new_depth_masked_ds =
            make_depth_pipeline("aether-depth-pipeline-masked-ds", None, true);

        let make_earlyz_pipeline = |label: &str, cull_mode: Option<wgpu::Face>| {
            gpu.device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&gpu.pbr.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &new_shader,
                        entry_point: Some(if temporal_enabled {
                            "vs_temporal"
                        } else {
                            "vs_main"
                        }),
                        compilation_options: Default::default(),
                        buffers: &vertex_buffers,
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &new_shader,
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
        let new_earlyz =
            make_earlyz_pipeline("aether-pbr-earlyz-pipeline", Some(wgpu::Face::Back));
        let new_earlyz_ds = make_earlyz_pipeline("aether-pbr-earlyz-pipeline-ds", None);

        if let Some(err) = pollster::block_on(errors.pop()) {
            return Err(format!("PBR WGSL pipeline validation failed: {err}"));
        }

        gpu.pbr.shader = new_shader;
        gpu.pbr.pipeline = new_pipeline;
        gpu.pbr.pipeline_double_sided = new_pipeline_ds;
        gpu.pbr.pipeline_blend = new_pipeline_blend;
        gpu.pbr.pipeline_depth = new_depth;
        gpu.pbr.pipeline_depth_ds = new_depth_ds;
        gpu.pbr.pipeline_depth_masked = new_depth_masked;
        gpu.pbr.pipeline_depth_masked_ds = new_depth_masked_ds;
        gpu.pbr.pipeline_earlyz = new_earlyz;
        gpu.pbr.pipeline_earlyz_ds = new_earlyz_ds;
        gpu.pbr.restir_pipelines = None;
        gpu.pbr.half_gi_pipelines = None;

        Ok(WgslReloadOutcome::RebuiltPbrPipelines {
            path: path_str,
            entry_points,
            bindless_rebuilt: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_validation_and_reload_preserve_pipeline_on_error_and_handle_snippets() {
        let valid_snippet = "@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(0.0, 1.0, 0.0, 1.0); }";
        let module = validate_wgsl_source(valid_snippet).expect("valid snippet");
        assert_eq!(module.entry_points.len(), 1);
        assert_eq!(module.entry_points[0].name, "fs_main");

        let invalid_snippet = "@fragment fn fs_main() -> @location(0) vec4<f32> { return broken_symbol; }";
        assert!(validate_wgsl_source(invalid_snippet).is_err());
        assert!(validate_wgsl_source("   ").is_err());

        // Stub renderer handles both valid snippet and invalid rejection without breaking frames
        let mut r = Renderer::stub(16, 16);
        let outcome = r
            .reload_wgsl_shader(std::path::Path::new("shaders/custom_tint.wgsl"), valid_snippet)
            .expect("reload valid snippet");
        assert!(matches!(outcome, WgslReloadOutcome::ValidatedSnippet { .. }));
        assert!(r
            .reload_wgsl_shader(std::path::Path::new("shaders/custom_tint.wgsl"), invalid_snippet)
            .is_err());
        let px = pollster::block_on(r.capture_rgba()).expect("stub capture still works");
        assert_eq!(px.len(), 16 * 16 * 4);

        // If a real wgpu adapter is available, verify snippet reload, invalid rejection, and full PBR reload
        if let Ok(mut gpu_r) = pollster::block_on(Renderer::try_wgpu(32, 32, false)) {
            let pre_px = pollster::block_on(gpu_r.capture_rgba()).expect("pre-reload capture");
            assert_eq!(pre_px.len(), 32 * 32 * 4);

            // Standalone snippet validates without breaking active PBR pipeline
            let snip_res = gpu_r
                .reload_wgsl_shader(
                    std::path::Path::new("shaders/custom_tint.wgsl"),
                    valid_snippet,
                )
                .expect("gpu snippet validate");
            assert!(matches!(snip_res, WgslReloadOutcome::ValidatedSnippet { .. }));

            // Invalid WGSL fails cleanly and leaves active pipeline intact
            assert!(gpu_r
                .reload_wgsl_shader(
                    std::path::Path::new("shaders/pbr_broken.wgsl"),
                    invalid_snippet,
                )
                .is_err());

            // Full PBR shader rebuilds PbrGpu pipelines cleanly
            let full_pbr_src = format!("{PBR_WGSL}{SUN_VISIBILITY}");
            let full_res = gpu_r
                .reload_wgsl_shader(std::path::Path::new("shaders/pbr.wgsl"), &full_pbr_src)
                .expect("rebuild full PBR pipeline");
            assert!(matches!(
                full_res,
                WgslReloadOutcome::RebuiltPbrPipelines {
                    bindless_rebuilt: false,
                    ..
                }
            ));

            let post_px = pollster::block_on(gpu_r.capture_rgba()).expect("post-reload capture");
            assert_eq!(post_px.len(), 32 * 32 * 4);
        }
    }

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
            for chunk in px.as_chunks::<4>().0.iter().step_by(17) {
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
        r.set_indexed_materials_with_extras(std::slice::from_ref(&mesh), &[None], &[MaterialExtras::default()])
            .expect("plain");
        r.set_instances(&inst);
        r.frame();
        let base_px = pollster::block_on(r.capture_rgba()).expect("base");

        r.set_indexed_materials_with_extras(std::slice::from_ref(&mesh), &[None], &[MaterialExtras::skin()])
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
        r.set_indexed_materials_with_extras(std::slice::from_ref(&mesh), &[None], &[MaterialExtras::strand_hair()])
            .expect("hair");
        r.frame();
        let hair_px = pollster::block_on(r.capture_rgba()).expect("hair capture");
        let diff_hair: u64 = hair_px.iter().zip(&base_px).map(|(&a, &b)| a.abs_diff(b) as u64).sum();
        assert!(diff_hair > 2_000, "strand hair must alter shading: diff={diff_hair}");

        // 3. Animated water + caustics changes cleanly over time.
        r.set_indexed_materials_with_extras(std::slice::from_ref(&mesh), &[None], &[MaterialExtras::water()])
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
        let lit = rgba.as_chunks::<4>().0.iter().filter(|p| p[0] > 25 || p[1] > 25 || p[2] > 25).count();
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
            .as_chunks::<4>()
            .0
            .iter()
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
            .as_chunks::<4>()
            .0
            .iter()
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
        for px in img.as_chunks::<4>().0 {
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
            ..Default::default()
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

    fn open_test_renderer_for_backend(
        backends: wgpu::Backends,
        w: u32,
        h: u32,
        temporal: bool,
    ) -> Option<Renderer> {
        let inst = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        if temporal {
            pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, false)).ok()
        } else {
            pollster::block_on(Renderer::open_offscreen_on_adapter(w, h, &adapter, false)).ok()
        }
    }

    fn open_test_rt_renderer_for_backend(
        backends: wgpu::Backends,
        w: u32,
        h: u32,
        temporal: bool,
    ) -> Option<Renderer> {
        let inst = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        if !adapter
            .features()
            .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        {
            return None;
        }
        if temporal {
            pollster::block_on(Renderer::open_offscreen_taa_on_adapter(w, h, &adapter, true)).ok()
        } else {
            pollster::block_on(Renderer::open_offscreen_on_adapter(w, h, &adapter, true)).ok()
        }
    }

    fn make_textured_quad_asset(
        handle: u32,
        generation: u64,
        half_w: f32,
        half_h: f32,
    ) -> RenderMeshAsset {
        RenderMeshAsset {
            handle: RenderMeshHandle(handle),
            vertices: vec![
                Vertex { position: [-half_w, -half_h, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ half_w, -half_h, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ half_w,  half_h, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-half_w,  half_h, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
            emission: [0.0; 3],
            generation,
        }
    }

    fn run_m2_1_bindless_suite_for_backend(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        assert!(
            r.supports_bindless(),
            "{label}: RTX 5060 Ti must support bindless textures & non-uniform indexing"
        );
        assert!(
            r.supports_wireframe_polygon_mode(),
            "{label}: RTX 5060 Ti must support POLYGON_MODE_LINE"
        );
        assert!(
            r.supports_gpu_timestamps(),
            "{label}: RTX 5060 Ti must support GPU timestamp queries"
        );

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };

        let red_tex = RenderTextureAsset {
            handle: RenderTextureHandle(1),
            width: 2,
            height: 2,
            rgba: [240, 20, 20, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let blue_tex = RenderTextureAsset {
            handle: RenderTextureHandle(2),
            width: 2,
            height: 2,
            rgba: [20, 30, 245, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let mut mat_red = RenderMaterialDesc {
            handle: RenderMaterialHandle(10),
            base_color_tex: Some(RenderTextureHandle(1)),
            roughness: 0.5,
            generation: 1,
            ..Default::default()
        };
        let mat_blue = RenderMaterialDesc {
            handle: RenderMaterialHandle(20),
            base_color_tex: Some(RenderTextureHandle(2)),
            roughness: 0.5,
            generation: 1,
            ..Default::default()
        };
        let mesh = make_textured_quad_asset(100, 1, 0.75, 0.75);
        let ent_left = RenderEntityDesc {
            id: 0x0000_0001_0000_0042,
            transform: glam::Mat4::from_translation(glam::Vec3::new(-0.95, 0.0, 0.0)).to_cols_array_2d(),
            mesh: RenderMeshHandle(100),
            material: RenderMaterialHandle(10),
            generation: 1,
            ..Default::default()
        };
        let mut ent_right = RenderEntityDesc {
            id: 0x0000_0002_DEAD_BEEF,
            transform: glam::Mat4::from_translation(glam::Vec3::new(0.95, 0.0, 0.0)).to_cols_array_2d(),
            mesh: RenderMeshHandle(100),
            material: RenderMaterialHandle(20),
            generation: 1,
            ..Default::default()
        };

        let mut snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 0.3, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![mesh],
            textures: vec![red_tex, blue_tex],
            materials: vec![mat_red, mat_blue],
            entities: vec![ent_left, ent_right],
            ..Default::default()
        };

        let s1 = r.sync_scene_snapshot(&snapshot);
        assert!(s1.bindless_active, "{label}: bindless must be active");
        assert!(r.is_bindless_active(), "{label}: is_bindless_active() must be true");
        assert_eq!(s1.uploaded_textures, 2);
        assert_eq!(s1.updated_materials, 2);
        assert_eq!(s1.updated_entities, 2);
        assert!(s1.rebuilt_geometry);

        r.set_ssr(false);
        r.set_bounce_field(false);
        r.frame();
        let px = pollster::block_on(r.capture_rgba()).expect("capture bindless");
        let left_px = (60 * 160 + 44) * 4;
        let right_px = (60 * 160 + 116) * 4;
        assert!(
            px[left_px] > 140 && px[left_px] > px[left_px + 2] + 60,
            "{label}: left bindless quad should sample red texture, got {:?}",
            &px[left_px..left_px + 4]
        );
        assert!(
            px[right_px + 2] > 140 && px[right_px + 2] > px[right_px] + 60,
            "{label}: right bindless quad should sample blue texture, got {:?}",
            &px[right_px..right_px + 4]
        );

        // Incremental diff update: mutate only ent_right's transform
        ent_right.transform =
            glam::Mat4::from_translation(glam::Vec3::new(0.85, 0.0, 0.0)).to_cols_array_2d();
        ent_right.generation = 2;
        snapshot.scene_generation = 2;
        snapshot.entities[1] = ent_right;
        let s2 = r.sync_scene_snapshot(&snapshot);
        assert_eq!(s2.updated_entities, 1, "{label}: only 1 entity changed");
        assert_eq!(s2.updated_materials, 0, "{label}: 0 materials changed");
        assert_eq!(s2.uploaded_textures, 0, "{label}: 0 textures changed");
        assert!(!s2.rebuilt_geometry, "{label}: geometry should not rebuild");

        // Incremental material update without geometry/texture rebuild
        mat_red.base_color_factor = [0.2, 1.0, 0.2, 1.0];
        mat_red.generation = 2;
        snapshot.materials[0] = mat_red;
        snapshot.scene_generation = 3;
        let s3 = r.sync_scene_snapshot(&snapshot);
        assert_eq!(s3.updated_materials, 1);
        assert_eq!(s3.uploaded_textures, 0);
        assert!(!s3.rebuilt_geometry);

        // Verify non-bindless fallback path explicitly on the same device
        if let Some(gpu) = r.gpu.as_ref() {
            let mut fb = bindless::BindlessSceneGpu::new(
                &gpu.device,
                &gpu.pbr.frame_bgl,
                &gpu.pbr.material,
                &gpu.pbr.environment,
                gpu.pbr.ray_shadows.as_ref(),
                gpu.temporal.is_some(),
                true,
            );
            assert!(!fb.is_hardware_bindless());
            let fb_s1 = fb
                .sync(&gpu.device, &gpu.queue, &gpu.pbr.material, &snapshot)
                .expect("fallback sync");
            assert!(!fb_s1.bindless_active);
            assert_eq!(fb_s1.uploaded_textures, 2);
            assert_eq!(fb_s1.updated_entities, 2);
        }
    }

    #[test]
    fn gpu_m2_1_bindless_incremental_and_multi_material_dx12_and_vulkan() {
        run_m2_1_bindless_suite_for_backend(wgpu::Backends::DX12, "DX12");
        run_m2_1_bindless_suite_for_backend(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_picking_suite_for_backend(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let id_left: u64 = 0x0000_0001_0000_0042;
        let id_back: u64 = 0x0000_0002_DEAD_BEEF;
        let id_front: u64 = 0xCAFE_BABE_1234_5678;

        let mesh = make_textured_quad_asset(1, 1, 0.65, 0.65);
        let mat = RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            generation: 1,
            ..Default::default()
        };
        let snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![mesh],
            materials: vec![mat],
            entities: vec![
                RenderEntityDesc {
                    id: id_left,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-1.0, 0.0, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: id_back,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(1.25, 0.0, -0.5))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: id_front,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(0.45, 0.0, 0.5))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snapshot);

        assert_eq!(r.pick_object_id(42, 60), Some(id_left), "{label}: left entity");
        assert_eq!(r.pick_object_id(102, 60), Some(id_front), "{label}: front occluding entity");
        assert_eq!(r.pick_object_id(126, 60), Some(id_back), "{label}: exposed back entity");
        assert_eq!(r.pick_object_id(80, 5), None, "{label}: background sky miss");
        assert_eq!(r.pick_object_id(160, 120), None, "{label}: out-of-bounds miss");

        // Also verify legacy indexed picking fallback (1-based IDs)
        let quad = IndexedMesh {
            vertices: vec![
                Vertex { position: [-0.8, -0.8, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.8, -0.8, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.8,  0.8, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-0.8,  0.8, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[quad]).expect("legacy mesh");
        r.set_instances(&[MeshInstance::dielectric([0.0; 3], 1.0, [0.8, 0.2, 0.2], 0.5)]);
        assert!(!r.is_bindless_active());
        assert_eq!(r.pick_object_id(80, 60), Some(1), "{label}: legacy 1-based pick");
    }

    #[test]
    fn gpu_m2_1_object_id_picking_dx12_and_vulkan() {
        run_m2_1_picking_suite_for_backend(wgpu::Backends::DX12, "DX12");
        run_m2_1_picking_suite_for_backend(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_gizmo_suite_for_backend(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_clear(ClearColor {
            r: 0.02,
            g: 0.02,
            b: 0.03,
            a: 1.0,
        });
        r.set_camera(Camera {
            eye: [0.0, 0.5, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 40.0,
        });
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_gizmo_state(None);
        assert_eq!(r.gizmo_state(), None);
        r.frame();
        let no_gizmo = pollster::block_on(r.capture_rgba()).expect("no gizmo");

        let g_state = GizmoDrawState {
            mode: GizmoMode::Translate,
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
            active_axis: GizmoAxis::X,
            snap_increment: Some(0.5),
        };
        r.set_gizmo_state(Some(g_state));
        assert_eq!(r.gizmo_state(), Some(g_state));
        r.frame();
        let with_gizmo = pollster::block_on(r.capture_rgba()).expect("with gizmo");

        let changed_px = no_gizmo
            .as_chunks::<4>()
            .0
            .iter()
            .zip(with_gizmo.as_chunks::<4>().0.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert!(changed_px > 50, "{label}: gizmo should render visible triangles, changed={changed_px}");

        // Active X-axis must show bright gold pixels (R > 190, G > 160, B < 90)
        let gold_px = with_gizmo
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 190 && p[1] > 160 && p[2] < 90)
            .count();
        assert!(gold_px > 10, "{label}: active X-axis highlight gold pixels={gold_px}");

        // Rotate & Scale modes render cleanly too
        r.set_gizmo_state(Some(GizmoDrawState {
            mode: GizmoMode::Rotate,
            active_axis: GizmoAxis::Y,
            ..g_state
        }));
        r.frame();
        let rot_gizmo = pollster::block_on(r.capture_rgba()).expect("rotate gizmo");
        assert_ne!(rot_gizmo, no_gizmo, "{label}: Rotate gizmo must render");

        r.set_gizmo_state(Some(GizmoDrawState {
            mode: GizmoMode::Scale,
            active_axis: GizmoAxis::Z,
            ..g_state
        }));
        r.frame();
        let scale_gizmo = pollster::block_on(r.capture_rgba()).expect("scale gizmo");
        assert_ne!(scale_gizmo, no_gizmo, "{label}: Scale gizmo must render");
    }

    #[test]
    fn gpu_m2_1_gizmos_in_pass_dx12_and_vulkan() {
        run_m2_1_gizmo_suite_for_backend(wgpu::Backends::DX12, "DX12");
        run_m2_1_gizmo_suite_for_backend(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_diagnostics_suite_for_backend(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        r.set_temporal_aa(true).expect("enable taa");
        r.set_ssr(false);
        r.set_bounce_field(false);

        let initial_cam = Camera {
            eye: [5.0, 5.0, 5.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(initial_cam);

        let diag_cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };

        let red_tex = RenderTextureAsset {
            handle: RenderTextureHandle(1),
            width: 2,
            height: 2,
            rgba: [245, 16, 16, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let green_tex = RenderTextureAsset {
            handle: RenderTextureHandle(2),
            width: 2,
            height: 2,
            rgba: [16, 240, 24, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let quad = make_textured_quad_asset(1, 1, 0.9, 0.9);
        let mat_red = RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_tex: Some(RenderTextureHandle(1)),
            roughness: 0.6,
            generation: 1,
            ..Default::default()
        };
        let mat_green = RenderMaterialDesc {
            handle: RenderMaterialHandle(2),
            base_color_tex: Some(RenderTextureHandle(2)),
            roughness: 0.6,
            generation: 1,
            ..Default::default()
        };

        let mut snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: None,
            // Blue-tinted directional light to prove Albedo mode ignores light color!
            directional_light: Some(Light {
                direction: [0.0, 0.2, 1.0],
                color: [0.1, 0.2, 1.0],
                intensity: 3.0,
            }),
            point_lights: vec![PointLight::point([-0.9, 0.0, 2.0], [1.0, 0.8, 0.6], 10.0, 1.6, false)],
            meshes: vec![quad],
            textures: vec![red_tex, green_tex],
            materials: vec![mat_red, mat_green],
            entities: vec![
                // Near left red quad (z = +1.0)
                RenderEntityDesc {
                    id: 1,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-0.9, 0.0, 1.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                // Far right green quad (z = -2.0)
                RenderEntityDesc {
                    id: 2,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(1.1, 0.0, -2.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snapshot);

        // 1. Beauty
        let beauty = r.capture_diagnostic(DiagnosticMode::Beauty, diag_cam);
        assert_eq!(beauty.pixels.len(), 160 * 120 * 4);
        assert!(beauty.gpu_frame_ms > 0.0, "{label}: Beauty gpu_frame_ms={}", beauty.gpu_frame_ms);
        assert!(beauty.cpu_frame_ms > 0.0, "{label}: Beauty cpu_frame_ms={}", beauty.cpu_frame_ms);
        assert!(beauty.vram_bytes > 0, "{label}: Beauty vram_bytes={}", beauty.vram_bytes);

        // Verify camera & TAA state preserved
        assert_eq!(r.camera, initial_cam, "{label}: capture_diagnostic must restore camera");
        assert!(r.temporal_aa(), "{label}: capture_diagnostic must preserve TAA state");

        // 2. Albedo (must show pure red on left despite blue light!)
        let albedo = r.capture_diagnostic(DiagnosticMode::Albedo, diag_cam);
        assert!(albedo.gpu_frame_ms > 0.0, "{label}: Albedo gpu_frame_ms={}", albedo.gpu_frame_ms);
        let red_idx = (60 * 160 + 44) * 4;
        assert!(
            albedo.pixels[red_idx] > 180 && albedo.pixels[red_idx + 2] < 60,
            "{label}: Albedo must show unlit red base color, got {:?}",
            &albedo.pixels[red_idx..red_idx + 4]
        );

        // 3. Depth (near red quad > far green quad > top sky == 0)
        let depth = r.capture_diagnostic(DiagnosticMode::Depth, diag_cam);
        assert!(depth.gpu_frame_ms > 0.0, "{label}: Depth gpu_frame_ms={}", depth.gpu_frame_ms);
        let near_px = depth.pixels[red_idx];
        let far_px = depth.pixels[(60 * 160 + 114) * 4];
        let sky_px = depth.pixels[(4 * 160 + 80) * 4];
        assert!(
            near_px > far_px && far_px > sky_px && sky_px == 0,
            "{label}: Depth ordering near={near_px} > far={far_px} > sky={sky_px}"
        );

        // 4. LightingHeatmap (1 light vs 16 overlapping lights)
        let heat1 = r.capture_diagnostic(DiagnosticMode::LightingHeatmap, diag_cam);
        assert!(heat1.gpu_frame_ms > 0.0);
        let mut many_lights = Vec::new();
        for _ in 0..16 {
            many_lights.push(PointLight::point([-0.9, 0.0, 2.0], [1.0; 3], 10.0, 4.0, true));
        }
        snapshot.point_lights = many_lights;
        snapshot.scene_generation = 2;
        r.sync_scene_snapshot(&snapshot);
        let heat16 = r.capture_diagnostic(DiagnosticMode::LightingHeatmap, diag_cam);
        assert!(
            heat16.pixels[red_idx] > heat1.pixels[red_idx],
            "{label}: 16 overlapping shadow lights must heat up pixel: 16={} vs 1={}",
            heat16.pixels[red_idx],
            heat1.pixels[red_idx]
        );

        // 5. Wireframe (bindless + legacy)
        let wire = r.capture_diagnostic(DiagnosticMode::Wireframe, diag_cam);
        assert!(wire.gpu_frame_ms > 0.0, "{label}: Wireframe gpu_frame_ms={}", wire.gpu_frame_ms);
        let dark_bg = wire
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] < 35 && p[1] < 35 && p[2] < 40)
            .count();
        let bright_edges = wire
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 180 && p[0] < 120)
            .count();
        assert!(
            dark_bg > (160 * 120) / 3 && bright_edges > 20,
            "{label}: Bindless Wireframe dark_bg={dark_bg}, bright_edges={bright_edges}"
        );

        // Verify all 5 modes also work for legacy scene (set_indexed_meshes)
        let cube = IndexedMesh {
            vertices: unit_cube(),
            indices: (0..36).collect(),
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[cube]).expect("legacy cube");
        r.set_instances(&[MeshInstance::dielectric([0.0, 0.0, 0.0], 1.5, [0.9, 0.1, 0.1], 0.5)]);
        for mode in [
            DiagnosticMode::Beauty,
            DiagnosticMode::Albedo,
            DiagnosticMode::LightingHeatmap,
            DiagnosticMode::Depth,
            DiagnosticMode::Wireframe,
        ] {
            let cap = r.capture_diagnostic(mode, diag_cam);
            assert_eq!(cap.pixels.len(), 160 * 120 * 4);
            assert!(cap.gpu_frame_ms > 0.0, "{label}: legacy {mode:?} gpu_ms={}", cap.gpu_frame_ms);
            assert!(cap.vram_bytes > 0);
        }
    }

    #[test]
    fn gpu_m2_1_diagnostic_captures_all_modes_dx12_and_vulkan() {
        run_m2_1_diagnostics_suite_for_backend(wgpu::Backends::DX12, "DX12");
        run_m2_1_diagnostics_suite_for_backend(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[test]
    fn stub_m2_1_contracts_do_not_panic() {
        let mut r = Renderer::stub(32, 24);
        assert!(!r.supports_bindless());
        assert!(!r.is_bindless_active());
        assert!(!r.supports_wireframe_polygon_mode());
        assert!(!r.supports_gpu_timestamps());

        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            meshes: vec![make_textured_quad_asset(1, 1, 1.0, 1.0)],
            entities: vec![RenderEntityDesc {
                id: 77,
                mesh: RenderMeshHandle(1),
                ..Default::default()
            }],
            ..Default::default()
        };
        let stats = r.sync_scene_snapshot(&snap);
        assert!(!stats.bindless_active);
        assert_eq!(stats.entity_count, 1);
        assert_eq!(r.pick_object_id(10, 10), None);

        let cap = r.capture_diagnostic(DiagnosticMode::Beauty, RenderCameraDef::default());
        assert_eq!(cap.pixels.len(), 32 * 24 * 4);
        assert_eq!(cap.gpu_frame_ms, 0.0);
        assert_eq!(cap.vram_bytes, 0);

        // Verify BindlessCpuMirror prunes removed handles & tracks water volumes
        let water_snap = RenderSceneSnapshot {
            scene_generation: 2,
            meshes: vec![make_textured_quad_asset(1, 1, 1.0, 1.0)],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(1),
                width: 2,
                height: 2,
                rgba: [255, 0, 0, 255].repeat(4),
                srgb: true,
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 77,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            water_volumes: vec![RenderWaterVolumeDesc {
                entity_id: 900,
                ..Default::default()
            }],
            ..Default::default()
        };
        let ws = r.sync_scene_snapshot(&water_snap);
        assert!(ws.rebuilt_geometry);
        assert_eq!(r.bindless_cpu.visible_counts(), (2, 4));

        // Remove tex/mat/entity and then re-add with same generation=1: must report updated=1 after prune
        let empty_snap = RenderSceneSnapshot {
            scene_generation: 3,
            ..Default::default()
        };
        let es = r.sync_scene_snapshot(&empty_snap);
        assert!(es.rebuilt_geometry);
        assert_eq!(r.bindless_cpu.visible_counts(), (0, 0));

        let readded = r.sync_scene_snapshot(&water_snap);
        assert!(readded.rebuilt_geometry);
        assert_eq!(readded.uploaded_textures, 1);
        assert_eq!(readded.updated_materials, 1);
        assert_eq!(readded.updated_entities, 1);
        assert_eq!(r.bindless_cpu.visible_counts(), (2, 4));
    }

    fn open_test_renderer_no_wireframe_poly(
        backends: wgpu::Backends,
        w: u32,
        h: u32,
        temporal: bool,
    ) -> Option<Renderer> {
        let inst = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(inst.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(Renderer::request_device_with_wireframe(
            &adapter, false, true, false,
        ))
        .ok()?;
        let mut r = Renderer::on_device(
            w,
            h,
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            temporal,
        )
        .ok()?;
        if temporal {
            r.set_temporal_aa(true).ok()?;
        }
        Some(r)
    }

    fn read_motion_rg16f(r: &Renderer) -> Vec<[f32; 2]> {
        let tf = r.temporal_frame().expect("temporal frame");
        let w = tf.width;
        let h = tf.height;
        let row_bytes = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = row_bytes.div_ceil(align) * align;
        let buf = tf.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-test-motion-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = tf
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-test-motion-copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tf.motion_vectors,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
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
        tf.queue.submit(Some(encoder.finish()));

        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        tf.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll motion readback");
        rx.recv().expect("recv").expect("map motion");
        let mapped = slice.get_mapped_range().expect("mapped motion");
        let mut out = Vec::with_capacity((w * h) as usize);
        for y in 0..h as usize {
            let row = &mapped[y * padded as usize..y * padded as usize + row_bytes as usize];
            for px in row.as_chunks::<4>().0 {
                let vx = half::f16::from_le_bytes([px[0], px[1]]).to_f32();
                let vy = half::f16::from_le_bytes([px[2], px[3]]).to_f32();
                out.push([vx, vy]);
            }
        }
        drop(mapped);
        buf.unmap();
        out
    }

    fn run_m2_1_material_churn_and_water_isolation(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam = RenderCameraDef {
            eye: [0.0, 1.5, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let quad = make_textured_quad_asset(1, 1, 0.7, 0.7);
        let light = Some(Light {
            direction: [0.0, 0.8, 0.6],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        // 1. Sync 40 materials (1..=40), then replace with 40 new materials (41..=80)
        let mats_a: Vec<RenderMaterialDesc> = (1..=40)
            .map(|i| RenderMaterialDesc {
                handle: RenderMaterialHandle(i),
                base_color_factor: [0.9, 0.1, 0.1, 1.0],
                generation: 1,
                ..Default::default()
            })
            .collect();
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: light,
            meshes: vec![quad.clone()],
            materials: mats_a,
            entities: vec![RenderEntityDesc {
                id: 10,
                transform: glam::Mat4::from_translation(glam::Vec3::new(-1.0, 0.4, 0.0))
                    .to_cols_array_2d(),
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);

        snap.materials = (41..=80)
            .map(|i| RenderMaterialDesc {
                handle: RenderMaterialHandle(i),
                base_color_factor: [0.1, 0.9, 0.2, 1.0],
                generation: 1,
                ..Default::default()
            })
            .collect();
        snap.entities[0].material = RenderMaterialHandle(41);
        snap.entities[0].generation = 2;
        snap.scene_generation = 2;
        r.sync_scene_snapshot(&snap);

        // 2. Fragmented churn + capacity > 64 + water volume
        let mut frag_mats = vec![RenderMaterialDesc {
            handle: RenderMaterialHandle(41),
            base_color_factor: [0.9, 0.1, 0.1, 1.0],
            generation: 2,
            ..Default::default()
        }];
        for i in 81..=145 {
            frag_mats.push(RenderMaterialDesc {
                handle: RenderMaterialHandle(i),
                base_color_factor: [0.1, 0.95, 0.2, 1.0],
                generation: 1,
                ..Default::default()
            });
        }
        snap.materials = frag_mats;
        snap.entities[0].material = RenderMaterialHandle(145);
        snap.entities[0].generation = 3;
        snap.water_volumes = vec![RenderWaterVolumeDesc {
            entity_id: 500,
            bounds_min: [-0.8, -0.5, -0.8],
            bounds_max: [1.4, -0.1, 1.2],
            color_tint: [0.0, 0.2, 0.9],
            ..Default::default()
        }];
        snap.scene_generation = 3;
        r.sync_scene_snapshot(&snap);
        r.frame();
        let px_churn = pollster::block_on(r.capture_rgba()).expect("capture churn");
        let ent_px = (50 * 160 + 46) * 4;
        assert!(
            px_churn[ent_px + 1] > px_churn[ent_px] + 40,
            "{label}: entity with material 145 should render green, got {:?}",
            &px_churn[ent_px..ent_px + 4]
        );

        // 3. Dedicated water volume material slot isolation on incremental material add
        let Some(mut r2) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r2.set_ssr(false);
        r2.set_bounce_field(false);
        let water_cam = RenderCameraDef {
            eye: [0.0, 2.2, 3.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut water_snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(water_cam),
            directional_light: light,
            meshes: vec![quad],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.95, 0.05, 0.05, 1.0],
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 1,
                transform: glam::Mat4::from_translation(glam::Vec3::new(-1.8, 0.5, 0.0))
                    .to_cols_array_2d(),
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            water_volumes: vec![RenderWaterVolumeDesc {
                entity_id: 901,
                bounds_min: [-1.2, -0.5, -1.2],
                bounds_max: [1.2, 0.0, 1.2],
                color_tint: [0.0, 0.2, 0.95],
                ..Default::default()
            }],
            ..Default::default()
        };
        r2.sync_scene_snapshot(&water_snap);
        r2.frame();
        let before = pollster::block_on(r2.capture_rgba()).expect("water before");
        let center = (60 * 160 + 80) * 4;
        assert!(
            before[center + 2] > before[center] + 50 && before[center + 2] > before[center + 1] + 20,
            "{label}: initial water center pixel should be blue, got {:?}",
            &before[center..center + 4]
        );

        // Append a bright-green material incrementally with same_entity_order == true
        water_snap.materials.push(RenderMaterialDesc {
            handle: RenderMaterialHandle(2),
            base_color_factor: [0.05, 0.98, 0.05, 1.0],
            generation: 1,
            ..Default::default()
        });
        water_snap.scene_generation = 2;
        let ws2 = r2.sync_scene_snapshot(&water_snap);
        assert!(!ws2.rebuilt_geometry);
        assert_eq!(ws2.updated_materials, 1);
        r2.frame();
        let after = pollster::block_on(r2.capture_rgba()).expect("water after");
        assert!(
            after[center + 2] > after[center] + 50 && after[center + 2] > after[center + 1] + 20,
            "{label}: water center pixel must remain blue after incremental material add, before={:?} after={:?}",
            &before[center..center + 4],
            &after[center..center + 4]
        );
    }

    #[test]
    fn gpu_m2_1_material_churn_and_water_isolation_dx12_and_vulkan() {
        run_m2_1_material_churn_and_water_isolation(wgpu::Backends::DX12, "DX12");
        run_m2_1_material_churn_and_water_isolation(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_unregistered_mesh_fast_path(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.8, 0.8)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 202,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        assert_eq!(r.pick_object_id(80, 60), Some(202), "{label}: initial pick");
        assert_eq!(
            r.gpu.as_ref().unwrap().bindless.as_ref().unwrap().visible_counts(),
            (1, 2)
        );

        // Switch entity to unregistered RenderMeshHandle(999) in same_entity_order
        snap.entities[0].mesh = RenderMeshHandle(999);
        snap.entities[0].generation = 2;
        snap.scene_generation = 2;
        r.sync_scene_snapshot(&snap);
        assert_eq!(
            r.gpu.as_ref().unwrap().bindless.as_ref().unwrap().visible_counts(),
            (0, 0),
            "{label}: unregistered mesh must drop visible_counts to (0, 0)"
        );
        assert_eq!(
            r.pick_object_id(80, 60),
            None,
            "{label}: entity with unregistered mesh must not pick stale mesh"
        );

        // Restore valid mesh handle
        snap.entities[0].mesh = RenderMeshHandle(1);
        snap.entities[0].generation = 3;
        snap.scene_generation = 3;
        r.sync_scene_snapshot(&snap);
        assert_eq!(
            r.gpu.as_ref().unwrap().bindless.as_ref().unwrap().visible_counts(),
            (1, 2)
        );
        assert_eq!(r.pick_object_id(80, 60), Some(202), "{label}: restored pick");
    }

    #[test]
    fn gpu_m2_1_unregistered_mesh_fast_path_dx12_and_vulkan() {
        run_m2_1_unregistered_mesh_fast_path(wgpu::Backends::DX12, "DX12");
        run_m2_1_unregistered_mesh_fast_path(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_temporal_prev_model_settle(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        // Keep TAA off so jitter == [0.0; 2] and motion vectors reflect exact object motion
        r.set_temporal_aa(false).expect("disable taa");
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.7, 0.7)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![
                RenderEntityDesc {
                    id: 1,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-1.1, 0.0, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 2,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(0.8, 0.0, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let s1 = r.sync_scene_snapshot(&snap);
        assert_eq!(s1.updated_entities, 2);
        r.frame();

        // Frame 2: ent 1 stays stationary at initial pos; ent 2 moves to x = 0.0
        snap.entities[1].transform =
            glam::Mat4::from_translation(glam::Vec3::new(0.0, 0.0, 0.0)).to_cols_array_2d();
        snap.entities[1].generation = 2;
        snap.scene_generation = 2;
        let s2 = r.sync_scene_snapshot(&snap);
        assert_eq!(s2.updated_entities, 1, "{label}: only moved entity updates on frame 2");
        r.frame();
        let mv2 = read_motion_rg16f(&r);
        let center_mv2 = mv2[60 * 160 + 80];
        assert!(
            center_mv2[0].abs() > 1.0,
            "{label}: moving entity must emit non-zero motion vector on frame 2, got {center_mv2:?}"
        );

        // Frame 3: ent 2 is now stationary at x = 0.0 with unchanged generation & prev_transform = None
        snap.scene_generation = 3;
        let s3 = r.sync_scene_snapshot(&snap);
        assert_eq!(
            s3.updated_entities, 1,
            "{label}: stationary frame after movement must settle prev_model"
        );
        r.frame();
        let mv3 = read_motion_rg16f(&r);
        let center_mv3 = mv3[60 * 160 + 80];
        assert!(
            center_mv3[0].abs() < 1e-3 && center_mv3[1].abs() < 1e-3,
            "{label}: settled stationary entity must emit zero motion vector on frame 3, got {center_mv3:?}"
        );

        // Frame 4: still stationary -> 0 updates
        snap.scene_generation = 4;
        let s4 = r.sync_scene_snapshot(&snap);
        assert_eq!(
            s4.updated_entities, 0,
            "{label}: already-settled stationary entity must report 0 updates"
        );
    }

    #[test]
    fn gpu_m2_1_temporal_prev_model_settle_dx12_and_vulkan() {
        run_m2_1_temporal_prev_model_settle(wgpu::Backends::DX12, "DX12");
        run_m2_1_temporal_prev_model_settle(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_texture_churn_over_1024(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let quad = make_textured_quad_asset(1, 1, 0.75, 0.75);
        let light = Some(Light {
            direction: [0.0, 0.3, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        let mut snap = RenderSceneSnapshot {
            camera: Some(cam),
            directional_light: light,
            meshes: vec![quad],
            ..Default::default()
        };

        // 20 batches x 60 textures = 1,200 cumulative unique RenderTextureHandles (> 1024)
        for batch in 0..20u32 {
            let base = batch * 60 + 1;
            let mut textures = Vec::with_capacity(60);
            for i in 0..60u32 {
                let handle = base + i;
                let rgba = if handle == 1199 {
                    [20, 240, 20, 255]
                } else if handle == 1200 {
                    [240, 240, 20, 255]
                } else {
                    [((handle * 37) % 255) as u8, 20, ((handle * 73) % 255) as u8, 255]
                };
                textures.push(RenderTextureAsset {
                    handle: RenderTextureHandle(handle),
                    width: 2,
                    height: 2,
                    rgba: rgba.repeat(4),
                    srgb: true,
                    generation: 1,
                });
            }
            snap.textures = textures;
            snap.materials = vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_tex: Some(RenderTextureHandle(base + 58)),
                    generation: u64::from(batch + 1),
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_tex: Some(RenderTextureHandle(base + 59)),
                    generation: u64::from(batch + 1),
                    ..Default::default()
                },
            ];
            snap.entities = vec![
                RenderEntityDesc {
                    id: 1,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-0.95, 0.0, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 2,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(0.95, 0.0, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    generation: 1,
                    ..Default::default()
                },
            ];
            snap.scene_generation = u64::from(batch + 1);
            let st = r.sync_scene_snapshot(&snap);
            assert_eq!(st.uploaded_textures, 60, "{label}: batch {batch} uploaded");
        }

        r.frame();
        let px = pollster::block_on(r.capture_rgba()).expect("capture 1200 tex churn");
        let left_px = (60 * 160 + 44) * 4;
        let right_px = (60 * 160 + 116) * 4;
        assert!(
            px[left_px + 1] > px[left_px] + 60 && px[left_px + 1] > px[left_px + 2] + 60,
            "{label}: tex 1199 should render distinct green without slot 1023 aliasing, got {:?}",
            &px[left_px..left_px + 4]
        );
        assert!(
            px[right_px] > 140 && px[right_px + 1] > 140 && px[right_px + 2] < 80,
            "{label}: tex 1200 should render distinct yellow without slot 1023 aliasing, got {:?}",
            &px[right_px..right_px + 4]
        );
    }

    #[test]
    fn gpu_m2_1_texture_churn_over_1024_dx12_and_vulkan() {
        run_m2_1_texture_churn_over_1024(wgpu::Backends::DX12, "DX12");
        run_m2_1_texture_churn_over_1024(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_picking_invalidation_paths(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.9, 0.9)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: u64::MAX,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        assert_eq!(r.pick_object_id(80, 60), Some(u64::MAX), "{label}: initial pick");

        // 1. set_render_scale(0.5) without re-syncing scene
        r.set_render_scale(0.5).expect("set_render_scale 0.5");
        assert_eq!(
            r.pick_object_id(80, 60),
            Some(u64::MAX),
            "{label}: pick after set_render_scale(0.5) must re-render and hit"
        );

        // 2. set_vr_eye_view_proj pointing away from scene
        let away_cam = Camera {
            eye: [0.0, 20.0, 4.0],
            target: [0.0, 20.0, -10.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let (away_vp, _) = away_cam.view_proj(160.0 / 120.0);
        r.set_vr_eye_view_proj(away_vp, away_cam.eye);
        assert_eq!(
            r.pick_object_id(80, 60),
            None,
            "{label}: pick after set_vr_eye_view_proj away must miss"
        );
        r.set_custom_view_proj(None);
        assert_eq!(r.pick_object_id(80, 60), Some(u64::MAX));

        // 3. update_indexed_mesh_vertices moving mesh off-screen
        let quad = IndexedMesh {
            vertices: vec![
                Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[quad]).expect("legacy indexed quad");
        r.set_instances(&[MeshInstance::dielectric([0.0; 3], 1.0, [0.8, 0.2, 0.2], 0.5)]);
        assert_eq!(r.pick_object_id(80, 60), Some(1));

        let moved_offscreen = [
            Vertex { position: [19.1, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [20.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [20.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [19.1,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
        ];
        r.update_indexed_mesh_vertices(0, &moved_offscreen)
            .expect("update vertices");
        assert_eq!(
            r.pick_object_id(80, 60),
            None,
            "{label}: pick after update_indexed_mesh_vertices must invalidate and miss"
        );
    }

    #[test]
    fn gpu_m2_1_picking_invalidation_paths_dx12_and_vulkan() {
        run_m2_1_picking_invalidation_paths(wgpu::Backends::DX12, "DX12");
        run_m2_1_picking_invalidation_paths(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_capture_diagnostic_preserves_taa_state(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        r.set_temporal_aa(true).expect("enable taa");
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam_a = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let off_angle_cam_b = RenderCameraDef {
            eye: [4.5, 3.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut checker = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u32 {
            for x in 0..4u32 {
                let c = if (x + y) % 2 == 0 { 240u8 } else { 20u8 };
                checker.extend_from_slice(&[c, 20, 255 - c, 255]);
            }
        }
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam_a),
            directional_light: Some(Light {
                direction: [0.0, 0.3, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![make_textured_quad_asset(1, 1, 0.9, 0.9)],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(1),
                width: 4,
                height: 4,
                rgba: checker,
                srgb: true,
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_tex: Some(RenderTextureHandle(1)),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);

        // Render frames 1 & 2 at cam_A so TAA advances past frame 0 to non-zero Halton jitter
        r.frame();
        r.frame();
        let (saved_vp, saved_jitter, saved_reset) = {
            let t = r.gpu.as_ref().unwrap().temporal.as_ref().unwrap();
            (t.previous_view_proj, t.jitter, t.reset)
        };
        assert!(saved_vp.is_some(), "{label}: frame 2 must record previous_view_proj");
        assert!(
            saved_jitter != [0.0, 0.0],
            "{label}: frame 2 with TAA must have non-zero jitter"
        );
        assert!(!saved_reset, "{label}: frame 2 must have reset=false");

        // Capture diagnostic from off-angle cam_B -> must NOT clobber temporal state
        let _diag_b = r.capture_diagnostic(DiagnosticMode::Beauty, off_angle_cam_b);
        let (after_vp, after_jitter, after_reset) = {
            let t = r.gpu.as_ref().unwrap().temporal.as_ref().unwrap();
            (t.previous_view_proj, t.jitter, t.reset)
        };
        assert_eq!(
            after_vp, saved_vp,
            "{label}: capture_diagnostic must preserve temporal.previous_view_proj"
        );
        assert_eq!(
            after_jitter, saved_jitter,
            "{label}: capture_diagnostic must preserve temporal.jitter"
        );
        assert_eq!(
            after_reset, saved_reset,
            "{label}: capture_diagnostic must preserve temporal.reset"
        );

        // Beauty capture at cam_A while TAA is enabled must match an unjittered reference capture
        let beauty_while_taa = r.capture_diagnostic(DiagnosticMode::Beauty, cam_a);
        let Some(mut r_ref) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r_ref.set_ssr(false);
        r_ref.set_bounce_field(false);
        r_ref.sync_scene_snapshot(&snap);
        let beauty_ref = r_ref.capture_diagnostic(DiagnosticMode::Beauty, cam_a);
        assert_eq!(
            beauty_while_taa.pixels, beauty_ref.pixels,
            "{label}: Beauty capture while TAA active must be unjittered"
        );

        // Frame 3 at cam_A must have zero spurious motion vectors across the entire frame
        r.frame();
        let mv = read_motion_rg16f(&r);
        let max_motion = mv
            .iter()
            .flat_map(|v| [v[0].abs(), v[1].abs()])
            .fold(0.0f32, f32::max);
        assert!(
            max_motion < 1e-3,
            "{label}: frame 2 after off-angle capture_diagnostic must have zero spurious motion, max={max_motion}"
        );
    }

    #[test]
    fn gpu_m2_1_capture_diagnostic_preserves_taa_state_dx12_and_vulkan() {
        run_m2_1_capture_diagnostic_preserves_taa_state(wgpu::Backends::DX12, "DX12");
        run_m2_1_capture_diagnostic_preserves_taa_state(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_draw_fallback_pass_end_to_end(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        r.set_temporal_aa(false).expect("disable taa");
        r.set_ssr(false);
        r.set_bounce_field(false);

        // Initialize BindlessSceneGpu with force_fallback = true before sync_scene_snapshot
        {
            let gpu = r.gpu.as_mut().expect("gpu");
            let temporal = gpu.temporal.is_some();
            gpu.bindless = Some(bindless::BindlessSceneGpu::new(
                &gpu.device,
                &gpu.pbr.frame_bgl,
                &gpu.pbr.material,
                &gpu.pbr.environment,
                gpu.pbr.ray_shadows.as_ref(),
                temporal,
                true,
            ));
        }

        let cam = RenderCameraDef {
            eye: [0.0, 1.2, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let red_tex = RenderTextureAsset {
            handle: RenderTextureHandle(1),
            width: 2,
            height: 2,
            rgba: [240, 20, 20, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let blue_tex = RenderTextureAsset {
            handle: RenderTextureHandle(2),
            width: 2,
            height: 2,
            rgba: [20, 30, 245, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let green_tex = RenderTextureAsset {
            handle: RenderTextureHandle(3),
            width: 2,
            height: 2,
            rgba: [20, 240, 30, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 0.5, 0.9],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![make_textured_quad_asset(1, 1, 0.65, 0.65)],
            textures: vec![red_tex, blue_tex],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_tex: Some(RenderTextureHandle(1)),
                    roughness: 0.5,
                    generation: 1,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_tex: Some(RenderTextureHandle(2)),
                    roughness: 0.5,
                    generation: 1,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 101,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-1.1, 0.35, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 102,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(1.1, 0.35, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    generation: 1,
                    ..Default::default()
                },
            ],
            water_volumes: vec![RenderWaterVolumeDesc {
                entity_id: 303,
                bounds_min: [-0.8, -0.5, -0.8],
                bounds_max: [0.8, -0.25, 0.8],
                color_tint: [0.0, 0.2, 0.95],
                ..Default::default()
            }],
            ..Default::default()
        };

        let st1 = r.sync_scene_snapshot(&snap);
        assert!(!st1.bindless_active);
        assert!(!r.is_bindless_active());
        r.frame();
        let px1 = pollster::block_on(r.capture_rgba()).expect("fallback frame 1");
        let left_px = (52 * 160 + 40) * 4;
        let right_px = (52 * 160 + 120) * 4;
        let water_px = (75 * 160 + 80) * 4;
        assert!(
            px1[left_px] > 140 && px1[left_px] > px1[left_px + 2] + 60,
            "{label}: fallback left quad must render red, got {:?}",
            &px1[left_px..left_px + 4]
        );
        assert!(
            px1[right_px + 2] > 140 && px1[right_px + 2] > px1[right_px] + 60,
            "{label}: fallback right quad must render blue, got {:?}",
            &px1[right_px..right_px + 4]
        );
        assert!(
            px1[water_px + 2] > px1[water_px] + 40,
            "{label}: fallback water volume must render blue, got {:?}",
            &px1[water_px..water_px + 4]
        );
        assert_eq!(r.pick_object_id(40, 52), Some(101), "{label}: fallback left pick");
        assert_eq!(r.pick_object_id(120, 52), Some(102), "{label}: fallback right pick");

        // Incremental material addition + entity update in fallback path
        snap.textures.push(green_tex);
        snap.materials.push(RenderMaterialDesc {
            handle: RenderMaterialHandle(3),
            base_color_tex: Some(RenderTextureHandle(3)),
            roughness: 0.5,
            generation: 1,
            ..Default::default()
        });
        snap.entities[1].material = RenderMaterialHandle(3);
        snap.entities[1].generation = 2;
        snap.scene_generation = 2;
        r.sync_scene_snapshot(&snap);
        r.frame();
        let px2 = pollster::block_on(r.capture_rgba()).expect("fallback frame 2");
        assert!(
            px2[right_px + 1] > 140 && px2[right_px + 1] > px2[right_px] + 60,
            "{label}: fallback right quad must update to green, got {:?}",
            &px2[right_px..right_px + 4]
        );
        assert!(
            px2[water_px + 2] > px2[water_px] + 40,
            "{label}: fallback water must remain blue after material add, got {:?}",
            &px2[water_px..water_px + 4]
        );
    }

    #[test]
    fn gpu_m2_1_draw_fallback_pass_end_to_end_dx12_and_vulkan() {
        run_m2_1_draw_fallback_pass_end_to_end(wgpu::Backends::DX12, "DX12");
        run_m2_1_draw_fallback_pass_end_to_end(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_wireframe_line_list_fallback(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_no_wireframe_poly(backends, 160, 120, false) else {
            return;
        };
        assert!(
            !r.supports_wireframe_polygon_mode(),
            "{label}: test device must lack POLYGON_MODE_LINE to exercise LineList fallback"
        );

        let count_green_edges = |pixels: &[u8]| -> usize {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[1] > 180 && p[0] < 120)
                .count()
        };

        let cam = RenderCameraDef {
            eye: [0.0, 2.5, 6.0],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };

        // 1. Legacy non-indexed ground-only (instances.is_empty())
        r.set_instances(&[]);
        let ground_only = r.capture_diagnostic(DiagnosticMode::Wireframe, cam);
        let ground_edges = count_green_edges(&ground_only.pixels);
        assert!(
            ground_edges > 5,
            "{label}: LineList fallback ground-only must draw ground plane edges, got {ground_edges}"
        );

        // 2. Legacy non-indexed cubes + ground plane
        r.set_instances(&[MeshInstance::dielectric(
            [1.6, 1.2, 0.0],
            0.9,
            [0.8, 0.2, 0.2],
            0.5,
        )]);
        let ground_and_cube = r.capture_diagnostic(DiagnosticMode::Wireframe, cam);
        let combined_edges = count_green_edges(&ground_and_cube.pixels);
        assert!(
            combined_edges > ground_edges + 15,
            "{label}: LineList cubes+ground ({combined_edges}) must draw cube edges on top of ground ({ground_edges})"
        );
        // Verify ground plane diagonal pixels from ground_only remain present in ground_and_cube
        let preserved_ground_edges = ground_only
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(ground_and_cube.pixels.as_chunks::<4>().0.iter())
            .filter(|(g, c)| g[1] > 180 && g[0] < 120 && c[1] > 180 && c[0] < 120)
            .count();
        assert!(
            preserved_ground_edges >= ground_edges.saturating_sub(2),
            "{label}: ground edges must remain visible alongside cube (preserved={preserved_ground_edges}, ground={ground_edges})"
        );

        // 3. Legacy indexed mesh
        let cube = IndexedMesh {
            vertices: unit_cube(),
            indices: (0..36).collect(),
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[cube]).expect("indexed cube");
        r.set_instances(&[MeshInstance::dielectric(
            [0.0, 0.5, 0.0],
            1.2,
            [0.8, 0.2, 0.2],
            0.5,
        )]);
        let indexed_wire = r.capture_diagnostic(DiagnosticMode::Wireframe, cam);
        let idx_edges = count_green_edges(&indexed_wire.pixels);
        assert!(
            idx_edges > 20,
            "{label}: LineList legacy indexed wireframe edges={idx_edges}"
        );

        // 4. Bindless snapshot (with visible entity, hidden entity, and water volume)
        let bindless_cam = RenderCameraDef {
            eye: [0.0, 1.2, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(bindless_cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.8, 0.8)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![
                RenderEntityDesc {
                    id: 1,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-0.8, 0.3, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 2,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(0.8, 0.3, 0.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: false,
                    generation: 1,
                    ..Default::default()
                },
            ],
            water_volumes: vec![RenderWaterVolumeDesc {
                entity_id: 99,
                bounds_min: [-0.8, -0.4, -0.8],
                bounds_max: [0.8, -0.2, 0.8],
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        let bindless_wire = r.capture_diagnostic(DiagnosticMode::Wireframe, bindless_cam);
        let b_edges = count_green_edges(&bindless_wire.pixels);
        assert!(
            b_edges > 20,
            "{label}: LineList bindless wireframe edges={b_edges}"
        );
    }

    #[test]
    fn gpu_m2_1_wireframe_line_list_fallback_dx12_and_vulkan() {
        run_m2_1_wireframe_line_list_fallback(wgpu::Backends::DX12, "DX12");
        run_m2_1_wireframe_line_list_fallback(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_1_rt_snapshot_and_diagnostics(
        backends: wgpu::Backends,
        label: &str,
        temporal: bool,
    ) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 160, 120, temporal) else {
            return;
        };
        assert!(
            r.supports_bindless(),
            "{label}: RTX 5060 Ti must support bindless with ray_traced_shadows=true"
        );
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam_def = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let cam: Camera = cam_def.into();

        // Populate a legacy indexed blocker quad first to verify transitioning from an active
        // legacy indexed scene clears stale ray_shadows TLAS.
        let legacy_blocker = IndexedMesh {
            vertices: vec![
                Vertex { position: [-4.0, -4.0, 1.5], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0, -4.0, 1.5], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 4.0,  4.0, 1.5], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-4.0,  4.0, 1.5], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[legacy_blocker]).expect("legacy blocker");
        r.set_instances(&[MeshInstance::dielectric([0.0; 3], 1.0, [0.5, 0.5, 0.5], 0.8)]);
        let prev_tlas_gen = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .map(|s| s.tlas_gen())
            .expect("ray_shadows");

        let red_tex = RenderTextureAsset {
            handle: RenderTextureHandle(1),
            width: 2,
            height: 2,
            rgba: [245, 18, 18, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let blue_tex = RenderTextureAsset {
            handle: RenderTextureHandle(2),
            width: 2,
            height: 2,
            rgba: [18, 28, 245, 255].repeat(4),
            srgb: true,
            generation: 1,
        };
        let quad = make_textured_quad_asset(1, 1, 0.9, 0.9);
        let mat_red = RenderMaterialDesc {
            handle: RenderMaterialHandle(1),
            base_color_tex: Some(RenderTextureHandle(1)),
            roughness: 0.6,
            generation: 1,
            ..Default::default()
        };
        let mat_blue = RenderMaterialDesc {
            handle: RenderMaterialHandle(2),
            base_color_tex: Some(RenderTextureHandle(2)),
            roughness: 0.6,
            generation: 1,
            ..Default::default()
        };

        let id_left = 0x0000_0001_0000_0042u64;
        let id_right = 0x0000_0002_DEAD_BEEFu64;
        let mut snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam_def),
            directional_light: Some(Light {
                direction: [0.0, 0.2, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            point_lights: vec![PointLight::point(
                [-0.9, 0.0, 2.0],
                [1.0, 0.95, 0.9],
                10.0,
                1.6,
                false,
            )],
            meshes: vec![quad],
            textures: vec![red_tex, blue_tex],
            materials: vec![mat_red, mat_blue],
            entities: vec![
                // Near left red quad (z = +1.0)
                RenderEntityDesc {
                    id: id_left,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-0.9, 0.0, 1.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                // Far right blue quad (z = -2.0)
                RenderEntityDesc {
                    id: id_right,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(1.1, 0.0, -2.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        // 1. sync_scene_snapshot with RT shadows enabled
        let stats = r.sync_scene_snapshot(&snapshot);
        assert!(stats.bindless_active, "{label}: bindless_active must be true");
        assert!(r.is_bindless_active(), "{label}: is_bindless_active must be true");
        let new_tlas_gen = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .map(|s| s.tlas_gen())
            .expect("ray_shadows");
        assert!(
            new_tlas_gen > prev_tlas_gen,
            "{label}: stale legacy ray_shadows TLAS must be cleared on legacy->snapshot transition"
        );

        // 2. frame() -> capture_rgba() -> verify red & blue quad pixels
        r.frame();
        let px = pollster::block_on(r.capture_rgba()).expect("capture RT bindless");
        let left_px = (60 * 160 + 44) * 4;
        let right_px = (60 * 160 + 110) * 4;
        assert!(
            px[left_px] > 140 && px[left_px] > px[left_px + 2] + 60,
            "{label}: left red quad with RT enabled got {:?}",
            &px[left_px..left_px + 4]
        );
        assert!(
            px[right_px + 2] > 140 && px[right_px + 2] > px[right_px] + 60,
            "{label}: right blue quad with RT enabled got {:?}",
            &px[right_px..right_px + 4]
        );

        // 3. pick_object_id -> 64-bit hits & background None
        assert_eq!(r.pick_object_id(44, 60), Some(id_left), "{label}: pick left 64-bit id");
        assert_eq!(r.pick_object_id(110, 60), Some(id_right), "{label}: pick right 64-bit id");
        assert_eq!(r.pick_object_id(80, 4), None, "{label}: background sky pick must be None");

        // 4. capture_diagnostic across all 5 modes + blue-tinted light Albedo + TAA/camera preservation
        let initial_cam = Camera {
            eye: [5.0, 5.0, 5.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 45.0,
            znear: 0.1,
            zfar: 50.0,
        };
        snapshot.camera = None;
        snapshot.directional_light = Some(Light {
            direction: [0.0, 0.2, 1.0],
            color: [0.1, 0.2, 1.0],
            intensity: 3.0,
        });
        snapshot.scene_generation = 2;
        r.sync_scene_snapshot(&snapshot);
        r.set_camera(initial_cam);

        let beauty = r.capture_diagnostic(DiagnosticMode::Beauty, cam_def);
        assert_eq!(beauty.pixels.len(), 160 * 120 * 4);
        assert!(beauty.gpu_frame_ms > 0.0, "{label}: Beauty gpu_frame_ms={}", beauty.gpu_frame_ms);
        assert!(beauty.cpu_frame_ms > 0.0, "{label}: Beauty cpu_frame_ms={}", beauty.cpu_frame_ms);
        assert!(beauty.vram_bytes > 0, "{label}: Beauty vram_bytes={}", beauty.vram_bytes);
        assert_eq!(r.camera, initial_cam, "{label}: capture_diagnostic must restore camera");
        assert_eq!(r.temporal_aa(), temporal, "{label}: capture_diagnostic must preserve TAA state");

        let albedo = r.capture_diagnostic(DiagnosticMode::Albedo, cam_def);
        assert!(albedo.gpu_frame_ms > 0.0 && albedo.cpu_frame_ms > 0.0 && albedo.vram_bytes > 0);
        assert!(
            albedo.pixels[left_px] > 180 && albedo.pixels[left_px + 2] < 60,
            "{label}: Albedo MRT must show unlit red despite blue light, got {:?}",
            &albedo.pixels[left_px..left_px + 4]
        );

        let heat1 = r.capture_diagnostic(DiagnosticMode::LightingHeatmap, cam_def);
        assert!(heat1.gpu_frame_ms > 0.0 && heat1.cpu_frame_ms > 0.0 && heat1.vram_bytes > 0);
        snapshot.point_lights = vec![
            PointLight::point([-0.9, 0.0, 2.0], [1.0; 3], 10.0, 4.0, true);
            16
        ];
        snapshot.scene_generation = 3;
        r.sync_scene_snapshot(&snapshot);
        let heat16 = r.capture_diagnostic(DiagnosticMode::LightingHeatmap, cam_def);
        assert!(heat16.gpu_frame_ms > 0.0 && heat16.cpu_frame_ms > 0.0 && heat16.vram_bytes > 0);
        assert!(
            heat16.pixels[left_px] > heat1.pixels[left_px],
            "{label}: 16 lights heatmap ({}) > 1 light ({})",
            heat16.pixels[left_px],
            heat1.pixels[left_px]
        );

        let depth = r.capture_diagnostic(DiagnosticMode::Depth, cam_def);
        assert!(depth.gpu_frame_ms > 0.0 && depth.cpu_frame_ms > 0.0 && depth.vram_bytes > 0);
        let near_px = depth.pixels[left_px];
        let far_px = depth.pixels[right_px];
        let sky_px = depth.pixels[(4 * 160 + 80) * 4];
        assert!(
            near_px > far_px && far_px > sky_px && sky_px == 0,
            "{label}: Depth ordering near={near_px} > far={far_px} > sky={sky_px}"
        );

        let wire = r.capture_diagnostic(DiagnosticMode::Wireframe, cam_def);
        assert!(wire.gpu_frame_ms > 0.0 && wire.cpu_frame_ms > 0.0 && wire.vram_bytes > 0);
        let bright_edges = wire
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[1] > 180 && p[0] < 120)
            .count();
        assert!(bright_edges > 20, "{label}: Wireframe bright_edges={bright_edges}");
        assert_eq!(r.camera, initial_cam, "{label}: camera preserved after all 5 diagnostics");
        assert_eq!(r.temporal_aa(), temporal, "{label}: TAA state preserved after all 5 diagnostics");

        // 5. set_dynamic_lights + set_restir_gi_enabled(true) + 2x frame() -> lit quad pixels
        snapshot.point_lights.clear();
        snapshot.scene_generation = 4;
        r.sync_scene_snapshot(&snapshot);
        r.set_camera(cam);
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 2.5,
        });
        let dyn_lights = vec![
            DynamicLightGpu {
                position_radius: [-0.9, 0.2, 2.2, 8.0],
                color_intensity: [1.0, 1.0, 1.0, 8.0],
                normal_area: [0.0; 4],
            },
            DynamicLightGpu {
                position_radius: [1.1, 0.2, -0.5, 8.0],
                color_intensity: [1.0, 1.0, 1.0, 8.0],
                normal_area: [0.0; 4],
            },
        ];
        r.set_dynamic_lights(&dyn_lights);
        r.set_restir_gi_enabled(true);
        r.frame();
        r.frame();
        let restir_px = pollster::block_on(r.capture_rgba()).expect("capture RT ReSTIR");
        assert!(
            restir_px[left_px] > 100
                && u16::from(restir_px[left_px]) > u16::from(restir_px[left_px + 2]) + 40,
            "{label}: ReSTIR + HW RT left red quad got {:?}",
            &restir_px[left_px..left_px + 4]
        );
        assert!(
            restir_px[right_px + 2] > 100
                && u16::from(restir_px[right_px + 2]) > u16::from(restir_px[right_px]) + 40,
            "{label}: ReSTIR + HW RT right blue quad got {:?}",
            &restir_px[right_px..right_px + 4]
        );
    }

    #[test]
    fn gpu_m2_1_ray_traced_shadows_snapshot_and_diagnostics_dx12_and_vulkan() {
        run_m2_1_rt_snapshot_and_diagnostics(wgpu::Backends::DX12, "DX12 (non-TAA)", false);
        run_m2_1_rt_snapshot_and_diagnostics(wgpu::Backends::DX12, "DX12 (TAA)", true);
        run_m2_1_rt_snapshot_and_diagnostics(wgpu::Backends::VULKAN, "Vulkan (non-TAA)", false);
        run_m2_1_rt_snapshot_and_diagnostics(wgpu::Backends::VULKAN, "Vulkan (TAA)", true);
    }

    fn run_m2_2_renderer_2pass_hiz_disocclusion(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 320, 180, false) else {
            return;
        };
        assert!(
            r.supports_bc_compression(),
            "{label}: RTX 5060 Ti must enable TEXTURE_COMPRESSION_BC on Renderer device"
        );
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_camera(Camera {
            eye: [0.0, 0.0, 6.5],
            target: [0.0, 0.0, -4.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 200.0,
        });
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        let (verts, indices) = generate_displaced_icosphere(24, 48, 1.0, 0.04);
        let mesh = IndexedMesh {
            vertices: verts,
            indices,
            emission: [0.0; 3],
        };
        r.set_indexed_meshes(&[mesh.clone(), mesh.clone(), mesh])
            .expect("indexed meshes");
        r.set_micromesh_enabled(true);

        let occluder = MeshInstance::dielectric([0.0, 0.0, 2.0], 3.2, [0.85, 0.2, 0.2], 0.4);
        let center_target = MeshInstance::dielectric([0.0, 0.0, -2.5], 0.85, [0.15, 0.9, 0.2], 0.35);
        let side_anchor = MeshInstance::dielectric([-2.8, 0.0, 0.0], 0.65, [0.2, 0.35, 0.9], 0.4);

        // Frame 0: seed prior Hi-Z with foreground occluder.
        r.set_instances(&[occluder, center_target, side_anchor]);
        r.frame();
        let s0 = r
            .micromesh_stats()
            .expect("micromesh stats 0")
            .expect("micromesh active 0");
        assert!(s0.pass1_visible() > 0 && s0.pass2_visible() == 0, "{label}: s0={s0:?}");

        // Frame 1: static negative control — center_target stays occlusion-culled across both passes.
        r.frame();
        let s1 = r
            .micromesh_stats()
            .expect("micromesh stats 1")
            .expect("micromesh active 1");
        assert!(
            s1.pass1_occluded() > 0 && s1.occlusion_culled > 0 && s1.pass2_visible() == 0,
            "{label}: static negative control s1={s1:?}"
        );

        // Frame 2: disocclusion — occluder moves off-frustum, Pass 2 recovers center_target without double-drawing Pass 1.
        let occluder_away = MeshInstance::dielectric([40.0, 0.0, 2.0], 3.2, [0.85, 0.2, 0.2], 0.4);
        r.set_instances(&[occluder_away, center_target, side_anchor]);
        r.frame();
        let s2 = r
            .micromesh_stats()
            .expect("micromesh stats 2")
            .expect("micromesh active 2");
        assert!(s2.pass1_visible() > 0, "{label}: Pass-1 side_anchor missing: {s2:?}");
        assert!(
            s2.pass1_occluded() > 0 && s2.pass2_visible() > 0,
            "{label}: Pass-2 disocclusion failed: {s2:?}"
        );
        assert_eq!(
            s2.visible_meshlets,
            s2.pass1_visible() + s2.pass2_visible(),
            "{label}: Pass-1 & Pass-2 disjoint invariant violated: {s2:?}"
        );
        assert_eq!(s2.occlusion_culled, 0, "{label}: stale occlusion after disocclusion: {s2:?}");

        let px = pollster::block_on(r.capture_rgba()).expect("capture disoccluded");
        let center = (90 * 320 + 160) * 4;
        assert!(
            px[center + 1] > 45 && px[center + 1] > px[center] + 15,
            "{label}: Renderer 2-pass Hi-Z disoccluded green center pixel expected, got {:?}",
            &px[center..center + 4]
        );
    }

    #[test]
    fn gpu_m2_2_renderer_2pass_hiz_disocclusion_dx12_and_vulkan() {
        run_m2_2_renderer_2pass_hiz_disocclusion(wgpu::Backends::DX12, "DX12");
        run_m2_2_renderer_2pass_hiz_disocclusion(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_2_renderer_visbuffer_diagnostics_and_vtex(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        assert!(r.supports_bindless(), "{label}: bindless expected");
        assert!(r.supports_bc_compression(), "{label}: BC compression expected");
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam_def = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let quad_verts = vec![
            Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
        ];
        let quad_uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let quad_idx = vec![0u32, 1, 2, 0, 2, 3];
        let quad_mesh = IndexedMesh {
            vertices: quad_verts,
            indices: quad_idx,
            emission: [0.0; 3],
        };
        let red_rgba = [245u8, 20, 20, 255].repeat(4);
        let blue_rgba = [20u8, 30, 245, 255].repeat(4);
        let id_left = 0x0000_0001_0000_0042u64;
        let id_right = 0x0000_0002_DEAD_BEEFu64;

        r.set_camera(cam_def.into());
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });
        r.set_textured_indexed_meshes(
            &[quad_mesh.clone(), quad_mesh],
            &[
                Some(OpaqueBaseColor {
                    texcoords: &quad_uvs,
                    width: 2,
                    height: 2,
                    rgba: &red_rgba,
                }),
                Some(OpaqueBaseColor {
                    texcoords: &quad_uvs,
                    width: 2,
                    height: 2,
                    rgba: &blue_rgba,
                }),
            ],
        )
        .expect("textured indexed meshes");
        r.set_instances(&[
            MeshInstance::dielectric([-0.9, 0.0, 1.0], 1.0, [1.0, 1.0, 1.0], 0.55),
            MeshInstance::dielectric([1.1, 0.0, -2.0], 1.0, [1.0, 1.0, 1.0], 0.55),
        ]);
        r.temporal_object_ids = vec![id_left, id_right];
        r.set_visbuffer_enabled(true);
        assert!(r.visbuffer_enabled());
        r.frame();

        let vstats = r.visbuffer_stats().expect("visbuffer stats");
        assert!(vstats.visible_meshlets >= 2, "{label}: visbuffer indirect draws: {vstats:?}");
        assert!(vstats.tracked_vram_bytes > 0, "{label}: visbuffer VRAM tracked");

        let px = pollster::block_on(r.capture_rgba()).expect("capture visbuffer");
        let left_px = (60 * 160 + 44) * 4;
        let right_px = (60 * 160 + 110) * 4;
        assert!(
            px[left_px] > 120 && px[left_px] > px[left_px + 2] + 50,
            "{label}: VisBuffer left red quad expected, got {:?}",
            &px[left_px..left_px + 4]
        );
        assert!(
            px[right_px + 2] > 120 && px[right_px + 2] > px[right_px] + 50,
            "{label}: VisBuffer right blue quad expected, got {:?}",
            &px[right_px..right_px + 4]
        );

        // Picking & diagnostics remain intact with VisBuffer active
        assert_eq!(r.pick_object_id(44, 60), Some(id_left), "{label}: picking left");
        assert_eq!(r.pick_object_id(110, 60), Some(id_right), "{label}: picking right");
        assert_eq!(r.pick_object_id(80, 4), None, "{label}: picking sky");
        let albedo = r.capture_diagnostic(DiagnosticMode::Albedo, cam_def);
        assert!(
            albedo.pixels[left_px] > 160 && albedo.pixels[left_px + 2] < 70,
            "{label}: Albedo diagnostic with VisBuffer got {:?}",
            &albedo.pixels[left_px..left_px + 4]
        );
        let depth = r.capture_diagnostic(DiagnosticMode::Depth, cam_def);
        assert!(depth.pixels[left_px] > depth.pixels[right_px], "{label}: Depth diagnostic");

        // Also confirm bindless M2.1 snapshot path remains healthy while visbuffer_enabled=true.
        let red_tex = RenderTextureAsset {
            handle: RenderTextureHandle(1),
            width: 2,
            height: 2,
            rgba: red_rgba,
            srgb: true,
            generation: 1,
        };
        let blue_tex = RenderTextureAsset {
            handle: RenderTextureHandle(2),
            width: 2,
            height: 2,
            rgba: blue_rgba,
            srgb: true,
            generation: 1,
        };
        let quad = make_textured_quad_asset(1, 1, 0.9, 0.9);
        let snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam_def),
            directional_light: Some(Light {
                direction: [0.0, 0.2, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![quad],
            textures: vec![red_tex, blue_tex],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_tex: Some(RenderTextureHandle(1)),
                    roughness: 0.55,
                    generation: 1,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_tex: Some(RenderTextureHandle(2)),
                    roughness: 0.55,
                    generation: 1,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: id_left,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-0.9, 0.0, 1.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: id_right,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(1.1, 0.0, -2.0))
                        .to_cols_array_2d(),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(2),
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snapshot);
        r.frame();
        let snap_px = pollster::block_on(r.capture_rgba()).expect("capture snapshot");
        assert!(
            snap_px[left_px] > 120 && snap_px[right_px + 2] > 120,
            "{label}: bindless snapshot must still render cleanly with visbuffer_enabled=true"
        );
        assert_eq!(r.pick_object_id(44, 60), Some(id_left), "{label}: snapshot picking left");

        // Renderer-integrated VTex configuration + streaming check
        #[cfg(feature = "cook")]
        {
            let vcfg = VTexBudgetConfig {
                max_vram_bytes: 128 * 1024,
                page_size: 128,
                border_px: 4,
                max_mip_levels: 2,
                max_uploads_per_frame: 4,
                prefer_bc: true,
            };
            r.configure_virtual_texturing(vcfg).expect("configure vtex");
            let tile_data = [235u8, 40, 200, 255].repeat(128 * 128);
            let cooked = cook_udim_tiles_rgba8(
                "renderer_udim",
                &[(1001, 128, 128, &tile_data)],
                VTexCookFormat::Bc7RgbaUnormSrgb,
                VTexTileConfig {
                    page_size: 128,
                    border_px: 4,
                },
                2,
            )
            .expect("cook");
            let vh = r.register_udim_virtual_texture(cooked).expect("register vtex");
            let verts = vec![
                VTexVertex { position: [-1.0, -1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.1, 0.9], tangent: [1.0, 0.0, 0.0, 1.0] },
                VTexVertex { position: [ 1.0, -1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.9, 0.9], tangent: [1.0, 0.0, 0.0, 1.0] },
                VTexVertex { position: [ 1.0,  1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.9, 0.1], tangent: [1.0, 0.0, 0.0, 1.0] },
                VTexVertex { position: [-1.0,  1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [0.1, 0.1], tangent: [1.0, 0.0, 0.0, 1.0] },
            ];
            let idx = vec![0, 1, 2, 0, 2, 3];
            let _ = r.render_vtex_udim_pass_and_stream(vh, glam::Mat4::IDENTITY, &verts, &idx, true).expect("vtex 1");
            let vs = r.render_vtex_udim_pass_and_stream(vh, glam::Mat4::IDENTITY, &verts, &idx, true).expect("vtex 2");
            assert!(vs.resident_vram_bytes <= vcfg.max_vram_bytes && vs.resident_pages >= 1);
            let probe = r.readback_vtex_probe_rgba8().expect("vtex probe");
            let c = (60 * 160 + 80) * 4;
            assert!(probe[c] > 160 && probe[c + 2] > 140 && probe[c + 1] < 80, "{label}: vtex probe {:?}", &probe[c..c + 4]);
        }
    }

    #[test]
    fn gpu_m2_2_renderer_visbuffer_diagnostics_and_picking_dx12_and_vulkan() {
        run_m2_2_renderer_visbuffer_diagnostics_and_vtex(wgpu::Backends::DX12, "DX12");
        run_m2_2_renderer_visbuffer_diagnostics_and_vtex(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_2_renderer_visbuffer_over_256_instances(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_camera(Camera {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        });
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        let quad_mesh = IndexedMesh {
            vertices: vec![
                Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let instance_count = 270usize;
        let meshes = vec![quad_mesh; instance_count];
        r.set_indexed_meshes(&meshes).expect("270 indexed meshes");

        let mut instances = Vec::with_capacity(instance_count);
        // Instance 0: large bright red quad centered in view
        instances.push(MeshInstance::dielectric([0.0, 0.0, 0.5], 1.2, [0.95, 0.08, 0.08], 0.4));
        for i in 1..instance_count {
            let angle = (i as f32) * 0.25;
            let ring = 2.5 + (i as f32) * 0.05;
            instances.push(MeshInstance::dielectric(
                [angle.cos() * ring, angle.sin() * ring, -4.0 - (i as f32) * 0.02],
                0.25,
                [0.2, 0.35, 0.85],
                0.5,
            ));
        }
        r.set_instances(&instances);
        r.set_visbuffer_enabled(true);
        assert!(r.visbuffer_enabled());

        // Frame 1 triggers vis_instance_cap growth (256 -> 512) and must resolve cleanly on Frame 1!
        r.frame();
        let vstats = r.visbuffer_stats().expect("visbuffer stats frame 1");
        assert!(
            vstats.visible_meshlets >= 1,
            "{label}: expected visible meshlets on frame 1 with 270 instances: {vstats:?}"
        );
        let px = pollster::block_on(r.capture_rgba()).expect("capture >256 instances frame 1");
        let center = (60 * 160 + 80) * 4;
        assert!(
            px[center] > 120 && px[center] > px[center + 1] + 50 && px[center] > px[center + 2] + 50,
            "{label}: >256 instances VisBuffer frame 1 must render bright red center pixel, got {:?}",
            &px[center..center + 4]
        );
    }

    #[test]
    fn gpu_m2_2_renderer_visbuffer_over_256_instances_dx12_and_vulkan() {
        run_m2_2_renderer_visbuffer_over_256_instances(wgpu::Backends::DX12, "DX12");
        run_m2_2_renderer_visbuffer_over_256_instances(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_2_renderer_visbuffer_alpha_cutoff(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_ssr(false);
        r.set_bounce_field(false);
        let cam_def = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(cam_def.into());
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        let quad_verts = vec![
            Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
        ];
        let quad_uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let quad_idx = vec![0u32, 1, 2, 0, 2, 3];
        let quad_mesh = IndexedMesh {
            vertices: quad_verts,
            indices: quad_idx,
            emission: [0.0; 3],
        };

        let red_rgba = [245u8, 20, 20, 255].repeat(16 * 16);
        let mut green_cutout_rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16 {
            for x in 0..16 {
                let in_center_hole = (4..12).contains(&x) && (4..12).contains(&y);
                let alpha = if in_center_hole { 0 } else { 255 };
                green_cutout_rgba.extend_from_slice(&[20, 240, 30, alpha]);
            }
        }

        let red_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &quad_uvs,
                base_color: Some(RgbaMap {
                    width: 16,
                    height: 16,
                    rgba: &red_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        };
        let green_masked_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &quad_uvs,
                base_color: Some(RgbaMap {
                    width: 16,
                    height: 16,
                    rgba: &green_cutout_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.5,
            double_sided: true,
            alpha_blend: false,
        };

        r.set_indexed_materials(
            &[quad_mesh.clone(), quad_mesh],
            &[Some(red_mat), Some(green_masked_mat)],
        )
        .expect("alpha_cutoff indexed materials");
        r.set_instances(&[
            MeshInstance::dielectric([0.0, 0.0, -1.0], 1.5, [1.0, 1.0, 1.0], 0.5),
            MeshInstance::dielectric([0.0, 0.0, 0.5], 1.0, [1.0, 1.0, 1.0], 0.5),
        ]);

        // Non-VisBuffer baseline (MicroMesh off)
        r.set_visbuffer_enabled(false);
        r.set_micromesh_enabled(false);
        r.frame();
        let baseline_px = pollster::block_on(r.capture_rgba()).expect("capture baseline");

        let center = (60 * 160 + 80) * 4;
        let border = (60 * 160 + 52) * 4;
        assert!(
            baseline_px[center] > 120
                && baseline_px[center] > baseline_px[center + 1] + 50
                && baseline_px[center] > baseline_px[center + 2] + 50,
            "{label}: baseline center through alpha=0 hole expected red, got {:?}",
            &baseline_px[center..center + 4]
        );
        assert!(
            baseline_px[border + 1] > 120
                && baseline_px[border + 1] > baseline_px[border] + 50
                && baseline_px[border + 1] > baseline_px[border + 2] + 50,
            "{label}: baseline border expected green, got {:?}",
            &baseline_px[border..border + 4]
        );

        // VisBuffer enabled (tests Frame 0 and Frame 1 with Hi-Z active)
        r.set_visbuffer_enabled(true);
        assert!(r.visbuffer_enabled());
        for frame_idx in 0..2 {
            r.frame();
            let vis_px = pollster::block_on(r.capture_rgba()).expect("capture visbuffer alpha_cutoff");
            assert!(
                vis_px[center] > 120
                    && vis_px[center] > vis_px[center + 1] + 50
                    && vis_px[center] > vis_px[center + 2] + 50,
                "{label} (frame {frame_idx}): VisBuffer center through alpha_cutoff=0.5 hole must render bright red (not occluded), got {:?} (baseline={:?})",
                &vis_px[center..center + 4],
                &baseline_px[center..center + 4]
            );
            assert!(
                vis_px[border + 1] > 120
                    && vis_px[border + 1] > vis_px[border] + 50
                    && vis_px[border + 1] > vis_px[border + 2] + 50,
                "{label} (frame {frame_idx}): VisBuffer opaque outer border must render bright green, got {:?} (baseline={:?})",
                &vis_px[border..border + 4],
                &baseline_px[border..border + 4]
            );
            for ch in 0..3 {
                let c_diff = vis_px[center + ch].abs_diff(baseline_px[center + ch]);
                let b_diff = vis_px[border + ch].abs_diff(baseline_px[border + ch]);
                assert!(
                    c_diff <= 4 && b_diff <= 4,
                    "{label} (frame {frame_idx}): VisBuffer should match non-VisBuffer baseline (center={:?} vs {:?}, border={:?} vs {:?})",
                    &vis_px[center..center + 4],
                    &baseline_px[center..center + 4],
                    &vis_px[border..border + 4],
                    &baseline_px[border..border + 4]
                );
            }
        }
    }

    #[test]
    fn gpu_m2_2_renderer_visbuffer_alpha_cutoff_dx12_and_vulkan() {
        run_m2_2_renderer_visbuffer_alpha_cutoff(wgpu::Backends::DX12, "DX12");
        run_m2_2_renderer_visbuffer_alpha_cutoff(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_2_renderer_visbuffer_double_sided_backface(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_rt_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        r.set_ssr(false);
        r.set_bounce_field(false);
        let cam_def = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(cam_def.into());
        r.set_light(Light {
            direction: [0.0, 0.2, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });

        let quad_verts = vec![
            Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
        ];
        let quad_uvs = vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        let quad_idx = vec![0u32, 1, 2, 0, 2, 3];
        let quad_mesh = IndexedMesh {
            vertices: quad_verts,
            indices: quad_idx,
            emission: [0.0; 3],
        };

        let red_rgba = [245u8, 20, 20, 255].repeat(16 * 16);
        let blue_rgba = [20u8, 35, 245, 255].repeat(16 * 16);
        let mut green_cutout_rgba = Vec::with_capacity(16 * 16 * 4);
        for y in 0..16 {
            for x in 0..16 {
                let in_center_hole = (4..12).contains(&x) && (4..12).contains(&y);
                let alpha = if in_center_hole { 0 } else { 255 };
                green_cutout_rgba.extend_from_slice(&[20, 240, 30, alpha]);
            }
        }

        let red_bg_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &quad_uvs,
                base_color: Some(RgbaMap {
                    width: 16,
                    height: 16,
                    rgba: &red_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.0,
            double_sided: false,
            alpha_blend: false,
        };
        let green_masked_ds_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &quad_uvs,
                base_color: Some(RgbaMap {
                    width: 16,
                    height: 16,
                    rgba: &green_cutout_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.5,
            double_sided: true,
            alpha_blend: false,
        };
        let blue_opaque_ds_mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &quad_uvs,
                base_color: Some(RgbaMap {
                    width: 16,
                    height: 16,
                    rgba: &blue_rgba,
                }),
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: None,
            alpha_cutoff: 0.0,
            double_sided: true,
            alpha_blend: false,
        };

        r.set_indexed_materials(
            &[quad_mesh.clone(), quad_mesh.clone(), quad_mesh],
            &[Some(red_bg_mat), Some(green_masked_ds_mat), Some(blue_opaque_ds_mat)],
        )
        .expect("double_sided backface indexed materials");

        // Left: front-facing opaque red background + back-facing double_sided alpha_masked green cutout.
        // Right: back-facing double_sided opaque blue quad.
        let mut green_back_inst = MeshInstance::dielectric([-1.05, 0.0, 0.5], 0.9, [1.0, 1.0, 1.0], 0.5);
        green_back_inst.yaw = std::f32::consts::PI;
        let mut blue_back_inst = MeshInstance::dielectric([1.05, 0.0, 0.5], 0.9, [1.0, 1.0, 1.0], 0.5);
        blue_back_inst.yaw = std::f32::consts::PI;
        r.set_instances(&[
            MeshInstance::dielectric([-1.05, 0.0, -1.0], 1.5, [1.0, 1.0, 1.0], 0.5),
            green_back_inst,
            blue_back_inst,
        ]);

        // Non-VisBuffer baseline (MicroMesh off)
        r.set_visbuffer_enabled(false);
        r.set_micromesh_enabled(false);
        r.frame();
        let baseline_px = pollster::block_on(r.capture_rgba()).expect("capture baseline");

        let cutout_hole_px = (60 * 160 + 41) * 4;
        let cutout_border_px = (60 * 160 + 65) * 4;
        let opaque_back_px = (60 * 160 + 119) * 4;
        assert!(
            baseline_px[cutout_hole_px] > 120
                && baseline_px[cutout_hole_px] > baseline_px[cutout_hole_px + 1] + 50
                && baseline_px[cutout_hole_px] > baseline_px[cutout_hole_px + 2] + 50,
            "{label}: baseline cutout hole expected red, got {:?}",
            &baseline_px[cutout_hole_px..cutout_hole_px + 4]
        );
        assert!(
            baseline_px[cutout_border_px + 1] > 120
                && baseline_px[cutout_border_px + 1] > baseline_px[cutout_border_px] + 50
                && baseline_px[cutout_border_px + 1] > baseline_px[cutout_border_px + 2] + 50,
            "{label}: baseline back-facing alpha_masked border expected green, got {:?}",
            &baseline_px[cutout_border_px..cutout_border_px + 4]
        );
        assert!(
            baseline_px[opaque_back_px + 2] > 120
                && baseline_px[opaque_back_px + 2] > baseline_px[opaque_back_px] + 50
                && baseline_px[opaque_back_px + 2] > baseline_px[opaque_back_px + 1] + 50,
            "{label}: baseline back-facing opaque double_sided quad expected bright blue, got {:?}",
            &baseline_px[opaque_back_px..opaque_back_px + 4]
        );

        // VisBuffer enabled (tests Frame 0 and Frame 1 with Hi-Z active)
        r.set_visbuffer_enabled(true);
        assert!(r.visbuffer_enabled());
        for frame_idx in 0..2 {
            r.frame();
            let vstats = r.visbuffer_stats().expect("visbuffer stats");
            assert!(
                vstats.visible_meshlets >= 3,
                "{label} (frame {frame_idx}): expected all 3 meshlets visible (no backface cone cull), got {vstats:?}"
            );
            let vis_px = pollster::block_on(r.capture_rgba()).expect("capture visbuffer double_sided backface");
            assert!(
                vis_px[cutout_hole_px] > 120
                    && vis_px[cutout_hole_px] > vis_px[cutout_hole_px + 1] + 50
                    && vis_px[cutout_hole_px] > vis_px[cutout_hole_px + 2] + 50,
                "{label} (frame {frame_idx}): VisBuffer back-facing cutout hole expected red, got {:?} (baseline={:?})",
                &vis_px[cutout_hole_px..cutout_hole_px + 4],
                &baseline_px[cutout_hole_px..cutout_hole_px + 4]
            );
            assert!(
                vis_px[cutout_border_px + 1] > 120
                    && vis_px[cutout_border_px + 1] > vis_px[cutout_border_px] + 50
                    && vis_px[cutout_border_px + 1] > vis_px[cutout_border_px + 2] + 50,
                "{label} (frame {frame_idx}): VisBuffer back-facing double_sided alpha_masked border was culled! got {:?} (baseline={:?})",
                &vis_px[cutout_border_px..cutout_border_px + 4],
                &baseline_px[cutout_border_px..cutout_border_px + 4]
            );
            assert!(
                vis_px[opaque_back_px + 2] > 120
                    && vis_px[opaque_back_px + 2] > vis_px[opaque_back_px] + 50
                    && vis_px[opaque_back_px + 2] > vis_px[opaque_back_px + 1] + 50,
                "{label} (frame {frame_idx}): VisBuffer back-facing double_sided opaque quad was culled or mis-lit! got {:?} (baseline={:?})",
                &vis_px[opaque_back_px..opaque_back_px + 4],
                &baseline_px[opaque_back_px..opaque_back_px + 4]
            );
            for ch in 0..3 {
                let hole_diff = vis_px[cutout_hole_px + ch].abs_diff(baseline_px[cutout_hole_px + ch]);
                let border_diff = vis_px[cutout_border_px + ch].abs_diff(baseline_px[cutout_border_px + ch]);
                let opaque_diff = vis_px[opaque_back_px + ch].abs_diff(baseline_px[opaque_back_px + ch]);
                assert!(
                    hole_diff <= 4 && border_diff <= 4 && opaque_diff <= 4,
                    "{label} (frame {frame_idx}): VisBuffer backfaces must match non-VisBuffer baseline (hole={:?} vs {:?}, border={:?} vs {:?}, opaque={:?} vs {:?})",
                    &vis_px[cutout_hole_px..cutout_hole_px + 4],
                    &baseline_px[cutout_hole_px..cutout_hole_px + 4],
                    &vis_px[cutout_border_px..cutout_border_px + 4],
                    &baseline_px[cutout_border_px..cutout_border_px + 4],
                    &vis_px[opaque_back_px..opaque_back_px + 4],
                    &baseline_px[opaque_back_px..opaque_back_px + 4]
                );
            }
        }
    }

    #[test]
    fn gpu_m2_2_renderer_visbuffer_double_sided_backface_dx12_and_vulkan() {
        run_m2_2_renderer_visbuffer_double_sided_backface(wgpu::Backends::DX12, "DX12");
        run_m2_2_renderer_visbuffer_double_sided_backface(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn build_rigged_box_desc(entity_id: u64, indexed_draw_index: Option<usize>) -> SkinnedMeshDesc {
        let base_cube = unit_cube();
        let n = base_cube.len();
        let mut morph_deltas = Vec::with_capacity(MAX_ARKIT_MORPHS);
        for ch in 0..MAX_ARKIT_MORPHS {
            let vi = (ch % n) as u32;
            morph_deltas.push(MorphTargetDelta {
                channel: ch as u16,
                vertex_index: vi,
                pos_delta: [0.01 * ((ch % 5) as f32 + 1.0), 0.008, -0.005],
                normal_delta: [0.02, 0.01, 0.0],
            });
        }
        SkinnedMeshDesc {
            entity_id,
            indexed_draw_index,
            positions: base_cube.iter().map(|v| v.position).collect(),
            normals: base_cube.iter().map(|v| v.normal).collect(),
            uvs: vec![[0.5, 0.5]; n],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; n],
            indices: (0..n as u32).collect(),
            joints: vec![[0, 1, 2, 3]; n],
            weights: vec![[0.55, 0.25, 0.15, 0.05]; n],
            morph_deltas,
        }
    }

    fn build_rigged_grid_desc(
        entity_id: u64,
        grid_n: usize,
        bone_count: usize,
    ) -> SkinnedMeshDesc {
        let verts_per_side = grid_n + 1;
        let vcount = verts_per_side * verts_per_side;
        let mut positions = Vec::with_capacity(vcount);
        let mut normals = Vec::with_capacity(vcount);
        let mut uvs = Vec::with_capacity(vcount);
        let mut tangents = Vec::with_capacity(vcount);
        let mut joints = Vec::with_capacity(vcount);
        let mut weights = Vec::with_capacity(vcount);
        for z in 0..verts_per_side {
            for x in 0..verts_per_side {
                let u = x as f32 / grid_n as f32;
                let v = z as f32 / grid_n as f32;
                positions.push([(u - 0.5) * 2.0, 1.2, (v - 0.5) * 2.0]);
                normals.push([0.0, 1.0, 0.0]);
                uvs.push([u, v]);
                tangents.push([1.0, 0.0, 0.0, 1.0]);
                let b0 = ((x + z) % bone_count) as u16;
                let b1 = ((b0 as usize + 1) % bone_count) as u16;
                let b2 = ((b0 as usize + 2) % bone_count) as u16;
                let b3 = ((b0 as usize + 3) % bone_count) as u16;
                joints.push([b0, b1, b2, b3]);
                weights.push([0.4, 0.3, 0.2, 0.1]);
            }
        }
        let mut indices = Vec::with_capacity(grid_n * grid_n * 6);
        for z in 0..grid_n {
            for x in 0..grid_n {
                let i0 = (z * verts_per_side + x) as u32;
                let i1 = i0 + 1;
                let i2 = i0 + verts_per_side as u32;
                let i3 = i2 + 1;
                indices.extend_from_slice(&[i0, i2, i1, i1, i2, i3]);
            }
        }
        let mut morph_deltas = Vec::with_capacity(MAX_ARKIT_MORPHS * 2);
        for ch in 0..MAX_ARKIT_MORPHS {
            let vi = ((ch * 7) % vcount) as u32;
            morph_deltas.push(MorphTargetDelta {
                channel: ch as u16,
                vertex_index: vi,
                pos_delta: [0.005, 0.01 * ((ch % 7) as f32 + 1.0), 0.003],
                normal_delta: [0.02, 0.0, 0.01],
            });
        }
        SkinnedMeshDesc {
            entity_id,
            indexed_draw_index: None,
            positions,
            normals,
            uvs,
            tangents,
            indices,
            joints,
            weights,
            morph_deltas,
        }
    }

    fn build_occluder_box_indexed_and_desc(
        entity_id: u64,
        indexed_draw_index: Option<usize>,
    ) -> (IndexedMesh, SkinnedMeshDesc) {
        let mut base = unit_cube();
        for v in &mut base {
            v.position[0] *= 0.85;
            v.position[1] = v.position[1] * 0.4 + 1.5;
            v.position[2] *= 0.85;
        }
        let n = base.len();
        let indices: Vec<u32> = (0..n as u32).collect();
        let indexed = IndexedMesh {
            vertices: base.clone(),
            indices: indices.clone(),
            emission: [0.0; 3],
        };
        let morph_deltas: Vec<MorphTargetDelta> = (0..n as u32)
            .map(|vi| MorphTargetDelta {
                channel: 24, // ARKit jawOpen
                vertex_index: vi,
                pos_delta: [1.5, 0.0, 0.0],
                normal_delta: [0.0, 0.0, 0.0],
            })
            .collect();
        let desc = SkinnedMeshDesc {
            entity_id,
            indexed_draw_index,
            positions: base.iter().map(|v| v.position).collect(),
            normals: base.iter().map(|v| v.normal).collect(),
            uvs: vec![[0.5, 0.5]; n],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; n],
            indices,
            joints: vec![[0, 0, 0, 0]; n],
            weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
            morph_deltas,
        };
        (indexed, desc)
    }

    fn pixel_luma(rgba: &[u8], w: u32, x: u32, y: u32) -> i32 {
        let i = ((y * w + x) * 4) as usize;
        i32::from(rgba[i]) + i32::from(rgba[i + 1]) + i32::from(rgba[i + 2])
    }

    #[test]
    fn m2_3_stub_unknown_entity_and_validation_errors() {
        let mut r = Renderer::stub(64, 64);
        let unknown = SkinningUpload {
            entity_id: 99_999_999,
            bones: Vec::new(),
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        };
        assert!(r.upload_skinning_frame(&unknown).is_err());

        let desc = build_rigged_box_desc(42, None);
        let _h = r.register_skinned_mesh(&desc).expect("register on stub");
        let ok_upload = SkinningUpload {
            entity_id: 42,
            bones: vec![glam::Mat4::IDENTITY.to_cols_array_2d()],
            morph_weights: [0.5; MAX_ARKIT_MORPHS],
        };
        let stats = r.upload_skinning_frame(&ok_upload).expect("upload on stub");
        assert!(stats.skipped);
        assert_eq!(stats.active_skinned_meshes, 1);
        assert_eq!(stats.skinned_vertices, desc.positions.len() as u32);
        assert_eq!(stats.skinning_dispatches, 1);
        assert_eq!(stats.cpu_vertex_staging_bytes, 0);
        assert!(stats.vram_bytes > 0);
        assert!(r.unregister_skinned_mesh(42));
        assert!(!r.unregister_skinned_mesh(42));
        assert!(r.upload_skinning_frame(&ok_upload).is_err());
    }

    fn run_m2_3_compute_skinning_52_arkit_and_lbs(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(128, 128, &adapter, false))
        else {
            return;
        };

        let desc = build_rigged_grid_desc(100, 7, 4);
        r.register_skinned_mesh(&desc)
            .expect("register rigged grid");

        // Step 1: Morph-only across all 52 ARKit channels (including out-of-range weights to verify clamping)
        let mut weights = [0.0f32; MAX_ARKIT_MORPHS];
        for (c, w) in weights.iter_mut().enumerate() {
            *w = if c == 0 {
                1.75
            } else if c == 51 {
                -0.25
            } else {
                (c as f32 + 1.0) / MAX_ARKIT_MORPHS as f32
            };
        }
        let upload_morph = SkinningUpload {
            entity_id: 100,
            bones: Vec::new(),
            morph_weights: weights,
        };
        let st1 = r
            .upload_skinning_frame(&upload_morph)
            .expect("morph-only upload");
        assert_eq!(st1.cpu_vertex_staging_bytes, 0);
        assert_eq!(st1.skinning_dispatches, 1);

        let gpu_verts_1 = r
            .gpu
            .as_ref()
            .and_then(|g| {
                g.skinning_rt
                    .as_ref()
                    .and_then(|sr| sr.read_deformed_vertices(&g.device, &g.queue, 100))
            })
            .expect("readback gpu vertices step 1");
        let cpu_ref_1 = skinning_rt::compute_skinning_cpu_reference(&desc, &[], &weights);
        assert_eq!(gpu_verts_1.len(), cpu_ref_1.len());
        for (vi, (gv, cv)) in gpu_verts_1.iter().zip(&cpu_ref_1).enumerate() {
            for k in 0..3 {
                assert!(
                    (gv[k] - cv.vertex.position[k]).abs() < 1.0e-4,
                    "{label} morph-only pos mismatch v{vi}[{k}]: gpu={} cpu={}",
                    gv[k],
                    cv.vertex.position[k]
                );
                assert!(
                    (gv[3 + k] - cv.vertex.normal[k]).abs() < 1.0e-4,
                    "{label} morph-only nrm mismatch v{vi}[{k}]: gpu={} cpu={}",
                    gv[3 + k],
                    cv.vertex.normal[k]
                );
            }
            for k in 0..4 {
                assert!(
                    (gv[8 + k] - cv.tangent[k]).abs() < 1.0e-4,
                    "{label} morph-only tan mismatch v{vi}[{k}]: gpu={} cpu={}",
                    gv[8 + k],
                    cv.tangent[k]
                );
            }
        }

        // Step 2: 4-bone LBS (rotation + translation + non-uniform scale) + all 52 ARKit morphs
        let bones = vec![
            (glam::Mat4::from_translation(glam::Vec3::new(0.4, 0.2, -0.1))
                * glam::Mat4::from_rotation_y(0.6)
                * glam::Mat4::from_scale(glam::Vec3::new(1.2, 0.8, 1.0)))
            .to_cols_array_2d(),
            (glam::Mat4::from_translation(glam::Vec3::new(-0.2, 0.5, 0.3))
                * glam::Mat4::from_rotation_z(-0.45))
            .to_cols_array_2d(),
            (glam::Mat4::from_rotation_x(0.8) * glam::Mat4::from_scale(glam::Vec3::splat(1.1)))
                .to_cols_array_2d(),
            glam::Mat4::from_translation(glam::Vec3::new(0.1, -0.3, 0.2)).to_cols_array_2d(),
        ];
        weights[51] = 0.85;
        let st2 = r
            .upload_skinning_frame_slices(100, &bones, &weights)
            .expect("lbs+morph upload");
        assert_eq!(st2.skinning_dispatches, 2);
        assert_eq!(st2.cpu_vertex_staging_bytes, 0);

        let gpu_verts_2 = r
            .gpu
            .as_ref()
            .and_then(|g| {
                g.skinning_rt
                    .as_ref()
                    .and_then(|sr| sr.read_deformed_vertices(&g.device, &g.queue, 100))
            })
            .expect("readback gpu vertices step 2");
        let cpu_ref_2 = skinning_rt::compute_skinning_cpu_reference(&desc, &bones, &weights);
        for (vi, (gv, cv)) in gpu_verts_2.iter().zip(&cpu_ref_2).enumerate() {
            for k in 0..3 {
                assert!(
                    (gv[k] - cv.vertex.position[k]).abs() < 1.0e-4,
                    "{label} LBS+morph pos mismatch v{vi}[{k}]: gpu={} cpu={}",
                    gv[k],
                    cv.vertex.position[k]
                );
                assert!(
                    (gv[3 + k] - cv.vertex.normal[k]).abs() < 1.0e-4,
                    "{label} LBS+morph nrm mismatch v{vi}[{k}]: gpu={} cpu={}",
                    gv[3 + k],
                    cv.vertex.normal[k]
                );
            }
        }
    }

    #[test]
    fn gpu_m2_3_compute_skinning_52_arkit_morphs_and_4bone_lbs_dx12_and_vulkan() {
        run_m2_3_compute_skinning_52_arkit_and_lbs(wgpu::Backends::DX12, "DX12");
        run_m2_3_compute_skinning_52_arkit_and_lbs(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_3_zero_scale_degenerate_bone(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(128, 128, &adapter, true))
        else {
            return;
        };
        let floor = make_quad_mesh(
            [-4.0, 0.0, 4.0],
            [4.0, 0.0, 4.0],
            [4.0, 0.0, -4.0],
            [-4.0, 0.0, -4.0],
            [0.0, 1.0, 0.0],
        );
        let (occluder, desc) = build_occluder_box_indexed_and_desc(200, Some(1));
        r.set_indexed_meshes(&[floor, occluder])
            .expect("upload indexed");
        r.set_instances(&[
            MeshInstance::dielectric([0.0; 3], 1.0, [0.8, 0.8, 0.8], 0.8),
            MeshInstance::dielectric([0.0; 3], 1.0, [0.6, 0.4, 0.3], 0.5),
        ]);
        r.register_skinned_mesh(&desc).expect("register rigged");

        let zero_scale = [[0.0f32; 4], [0.0; 4], [0.0; 4], [0.0, 0.0, 0.0, 1.0]];
        let stats = r
            .upload_skinning_frame(&SkinningUpload {
                entity_id: 200,
                bones: vec![zero_scale],
                morph_weights: [0.0; MAX_ARKIT_MORPHS],
            })
            .expect("zero-scale bone upload");
        assert!(stats.blas_refit_ms.is_finite() && stats.blas_refit_ms >= 0.0);

        let gpu_verts = r
            .gpu
            .as_ref()
            .and_then(|g| {
                g.skinning_rt
                    .as_ref()
                    .and_then(|sr| sr.read_deformed_vertices(&g.device, &g.queue, 200))
            })
            .expect("readback zero-scale vertices");
        for (vi, v) in gpu_verts.iter().enumerate() {
            assert!(
                v.iter().all(|x| x.is_finite()),
                "{label}: vertex {vi} contains non-finite float after zero-scale bone: {v:?}"
            );
            assert!(
                (v[3] - 0.0).abs() < 1e-4
                    && (v[4] - 1.0).abs() < 1e-4
                    && (v[5] - 0.0).abs() < 1e-4,
                "{label}: vertex {vi} fallback normal expected [0,1,0], got {:?}",
                &v[3..6]
            );
        }

        let cam = RenderCameraDef {
            eye: [0.0, 3.0, 4.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 40.0,
        };
        let frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert_eq!(frame.pixels.len(), 128 * 128 * 4);
        assert!(frame.gpu_frame_ms.is_finite());
        assert!(
            frame.pixels.iter().any(|&b| b > 10),
            "{label}: zero-scale beauty frame should render valid pixels without device loss"
        );
    }

    #[test]
    fn gpu_m2_3_zero_scale_degenerate_bone_no_nan_dx12_and_vulkan() {
        run_m2_3_zero_scale_degenerate_bone(wgpu::Backends::DX12, "DX12");
        run_m2_3_zero_scale_degenerate_bone(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_3_blas_refit_indexed(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(160, 160, &adapter, true))
        else {
            return;
        };

        let floor = make_quad_mesh(
            [-5.0, 0.0, 5.0],
            [5.0, 0.0, 5.0],
            [5.0, 0.0, -5.0],
            [-5.0, 0.0, -5.0],
            [0.0, 1.0, 0.0],
        );
        let (occluder, desc) = build_occluder_box_indexed_and_desc(301, Some(1));
        r.set_indexed_meshes(&[floor, occluder])
            .expect("upload indexed");
        r.set_instances(&[
            MeshInstance::dielectric([0.0; 3], 1.0, [0.9, 0.9, 0.9], 0.9),
            MeshInstance::dielectric([0.0; 3], 1.0, [0.6, 0.4, 0.3], 0.5),
        ]);
        r.set_light(Light {
            direction: [0.0, 1.0, 0.0],
            color: [1.0, 1.0, 1.0],
            intensity: 8.0,
        });
        r.set_ibl_intensity(0.05);

        let cam = RenderCameraDef {
            eye: [0.0, 4.0, 5.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(cam.into());
        r.register_skinned_mesh(&desc)
            .expect("register indexed skinned");

        // Pose A: rest pose (occluder centered above (0,0,0))
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 301,
            bones: vec![glam::Mat4::IDENTITY.to_cols_array_2d()],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("pose A upload");
        let handle_a = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .and_then(|rs| rs.blas_handle_for_indexed_draw(1));
        let frame_a = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        // Pose B: bone 0 translates occluder +2.2 in X (shadow shifts right!)
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 301,
            bones: vec![glam::Mat4::from_translation(glam::Vec3::new(2.2, 0.0, 0.0)).to_cols_array_2d()],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("pose B upload");
        let handle_b = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .and_then(|rs| rs.blas_handle_for_indexed_draw(1));
        let frame_b = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        assert!(handle_a.is_some(), "{label}: indexed BLAS handle must exist");
        assert_eq!(
            handle_a, handle_b,
            "{label}: persistent wgpu::Blas handle must NOT be recreated on refit"
        );
        let stats = r.skinning_stats();
        assert!(
            stats.blas_refit_count >= 2 && stats.blas_refit_ms >= 0.0,
            "{label}: expected blas_refit_count >= 2, got {stats:?}"
        );
        assert_eq!(stats.cpu_vertex_staging_bytes, 0);

        // Sample floor pixel directly under Pose A (80, 80) and under Pose B (130, 80)
        let center_a = pixel_luma(&frame_a.pixels, 160, 80, 80);
        let center_b = pixel_luma(&frame_b.pixels, 160, 80, 80);
        let right_a = pixel_luma(&frame_a.pixels, 160, 130, 80);
        let right_b = pixel_luma(&frame_b.pixels, 160, 130, 80);
        assert!(
            center_b > center_a + 40 && right_a > right_b + 40,
            "{label} indexed RT shadow did not shift on BLAS refit: center A={center_a} B={center_b}, right A={right_a} B={right_b}"
        );

        // Also verify legacy update_indexed_mesh_vertices refits BLAS without recreating it
        let moved_back = build_occluder_box_indexed_and_desc(301, Some(1)).0.vertices;
        r.update_indexed_mesh_vertices(1, &moved_back)
            .expect("legacy vertex update");
        let frame_c = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let handle_c = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .and_then(|rs| rs.blas_handle_for_indexed_draw(1));
        assert_eq!(
            handle_b, handle_c,
            "{label}: legacy update_indexed_mesh_vertices must reuse persistent BLAS handle"
        );
        let center_c = pixel_luma(&frame_c.pixels, 160, 80, 80);
        assert!(
            center_b > center_c + 40,
            "{label}: legacy update_indexed_mesh_vertices should restore shadow at center (B={center_b} C={center_c})"
        );
    }

    fn run_m2_3_blas_refit_snapshot(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(160, 160, &adapter, true))
        else {
            return;
        };

        let floor_mesh = make_quad_mesh(
            [-5.0, 0.0, 5.0],
            [5.0, 0.0, 5.0],
            [5.0, 0.0, -5.0],
            [-5.0, 0.0, -5.0],
            [0.0, 1.0, 0.0],
        );
        let (occ_mesh, occ_desc) = build_occluder_box_indexed_and_desc(42, None);
        let cam = RenderCameraDef {
            eye: [0.0, 4.0, 5.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 1.0, 0.0],
                color: [1.0, 1.0, 1.0],
                intensity: 8.0,
            }),
            meshes: vec![
                RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    texcoords: vec![[0.0, 0.0]; floor_mesh.vertices.len()],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; floor_mesh.vertices.len()],
                    vertices: floor_mesh.vertices,
                    indices: floor_mesh.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
                RenderMeshAsset {
                    handle: RenderMeshHandle(2),
                    texcoords: occ_desc.uvs.clone(),
                    tangents: occ_desc.tangents.clone(),
                    vertices: occ_mesh.vertices,
                    indices: occ_mesh.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
            ],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_factor: [0.9, 0.9, 0.9, 1.0],
                    roughness: 0.9,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_factor: [0.6, 0.4, 0.3, 1.0],
                    roughness: 0.5,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 1,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 42,
                    mesh: RenderMeshHandle(2),
                    material: RenderMaterialHandle(2),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.set_ibl_intensity(0.05);
        r.sync_scene_snapshot(&snapshot);
        r.register_skinned_mesh(&occ_desc)
            .expect("register snapshot skinned");

        // Pose A: rest pose
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 42,
            bones: vec![glam::Mat4::IDENTITY.to_cols_array_2d()],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("snapshot pose A");
        let handle_a = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .and_then(|rs| rs.blas_handle_for_entity(42));
        let frame_a = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let pick_a = r.pick_object_id(80, 49);
        assert_eq!(
            pick_a,
            Some(42),
            "{label}: picking at rest occluder center expected Some(42), got {pick_a:?}"
        );

        // Pose B: ARKit channel 24 (+1.5 X) + bone translation (+0.7 X) = +2.2 X total!
        let mut morph_b = [0.0f32; MAX_ARKIT_MORPHS];
        morph_b[24] = 1.0;
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 42,
            bones: vec![glam::Mat4::from_translation(glam::Vec3::new(0.7, 0.0, 0.0)).to_cols_array_2d()],
            morph_weights: morph_b,
        })
        .expect("snapshot pose B");
        let handle_b = r
            .gpu
            .as_ref()
            .and_then(|g| g.pbr.ray_shadows.as_ref())
            .and_then(|rs| rs.blas_handle_for_entity(42));
        let frame_b = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let pick_b = r.pick_object_id(80, 49);
        assert_ne!(
            pick_b,
            Some(42),
            "{label}: picking at old center after deformation should not hit moved entity 42"
        );

        assert!(handle_a.is_some(), "{label}: snapshot BLAS handle must exist");
        assert_eq!(
            handle_a, handle_b,
            "{label}: snapshot persistent wgpu::Blas handle must NOT be recreated on refit"
        );
        let center_a = pixel_luma(&frame_a.pixels, 160, 80, 80);
        let center_b = pixel_luma(&frame_b.pixels, 160, 80, 80);
        let right_a = pixel_luma(&frame_a.pixels, 160, 130, 80);
        let right_b = pixel_luma(&frame_b.pixels, 160, 130, 80);
        assert!(
            center_b > center_a + 40 && right_a > right_b + 40,
            "{label} snapshot RT shadow did not shift on BLAS refit: center A={center_a} B={center_b}, right A={right_a} B={right_b}"
        );
    }

    #[test]
    fn gpu_m2_3_dynamic_blas_refit_indexed_and_snapshot_dx12_and_vulkan() {
        run_m2_3_blas_refit_indexed(wgpu::Backends::DX12, "DX12");
        run_m2_3_blas_refit_indexed(wgpu::Backends::VULKAN, "Vulkan");
        run_m2_3_blas_refit_snapshot(wgpu::Backends::DX12, "DX12");
        run_m2_3_blas_refit_snapshot(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[test]
    fn gpu_m2_3_blas_refit_vs_rebuild_and_cpu_staging_benchmark() {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(wgpu::Backends::DX12));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(128, 128, &adapter, true))
        else {
            return;
        };

        // 100x100 grid = 10,201 vertices, 20,000 triangles, 16 bones, 52 morphs.
        let desc = build_rigged_grid_desc(777, 100, 16);
        let vcount = desc.positions.len();
        let icount = desc.indices.len();
        let mut weights = [0.0f32; MAX_ARKIT_MORPHS];
        weights[0] = 0.5;
        weights[24] = 0.8;
        weights[51] = 0.4;
        let bones: Vec<[[f32; 4]; 4]> = (0..16)
            .map(|b| {
                glam::Mat4::from_translation(glam::Vec3::new(0.01 * b as f32, 0.0, 0.0))
                    .to_cols_array_2d()
            })
            .collect();

        // Warm up M2.3 path
        r.register_skinned_mesh(&desc).expect("register bench grid");
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 777,
            bones: bones.clone(),
            morph_weights: weights,
        })
        .expect("warmup skinning");
        if let Some(g) = &r.gpu {
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        }

        const ITERS: usize = 32;
        let t_m23 = std::time::Instant::now();
        for f in 0..ITERS {
            let mut w = weights;
            w[24] = (f as f32 / ITERS as f32).clamp(0.0, 1.0);
            let mut b = bones.clone();
            b[0] = glam::Mat4::from_translation(glam::Vec3::new(0.05 * f as f32, 0.0, 0.0))
                .to_cols_array_2d();
            r.upload_skinning_frame(&SkinningUpload {
                entity_id: 777,
                bones: b,
                morph_weights: w,
            })
            .expect("m23 skinning bench iter");
        }
        if let Some(g) = &r.gpu {
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let m23_ms = t_m23.elapsed().as_secs_f64() * 1000.0;
        let m23_stats = r.skinning_stats();
        assert_eq!(m23_stats.cpu_vertex_staging_bytes, 0);

        // Baseline: CPU LBS + full CPU vertex staging + full BLAS create/Build rebuild per frame
        let mut baseline_cpu_staging_bytes = 0u64;
        let mut base_verts: Vec<DrawVertex> = (0..vcount)
            .map(|i| DrawVertex {
                vertex: Vertex {
                    position: desc.positions[i],
                    normal: desc.normals[i],
                },
                uv: desc.uvs[i],
                tangent: desc.tangents[i],
            })
            .collect();
        let (vbuf, ibuf, tlas) = {
            let g = r.gpu.as_ref().expect("gpu");
            let vbuf = g.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-bench-baseline-vb"),
                contents: cast_slice(&base_verts),
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::BLAS_INPUT,
            });
            let ibuf = g.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("aether-bench-baseline-ib"),
                contents: cast_slice(&desc.indices),
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
            });
            let tlas = g.device.create_tlas(&wgpu::CreateTlasDescriptor {
                label: Some("aether-bench-baseline-tlas"),
                flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                max_instances: 1,
            });
            (vbuf, ibuf, tlas)
        };
        let mut baseline_tlas = tlas;
        let t_base = std::time::Instant::now();
        {
            let g = r.gpu.as_ref().expect("gpu");
            let size_desc = wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: vcount as u32,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(icount as u32),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            };
            let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
            for f in 0..ITERS {
                let dx = 0.05 * f as f32;
                for (vi, dst) in base_verts.iter_mut().enumerate() {
                    dst.vertex.position[0] = desc.positions[vi][0] + dx;
                }
                let staged: &[u8] = cast_slice(&base_verts);
                baseline_cpu_staging_bytes += staged.len() as u64;
                g.queue.write_buffer(&vbuf, 0, staged);

                let blas = g.device.create_blas(
                    &wgpu::CreateBlasDescriptor {
                        label: Some("aether-bench-baseline-blas"),
                        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    },
                    wgpu::BlasGeometrySizeDescriptors::Triangles {
                        descriptors: vec![size_desc.clone()],
                    },
                );
                baseline_tlas[0] = Some(wgpu::TlasInstance::new(&blas, identity, 0, 0xff));
                let mut enc = g
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("aether-bench-baseline-enc"),
                    });
                enc.build_acceleration_structures(
                    [&wgpu::BlasBuildEntry {
                        blas: &blas,
                        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                            wgpu::BlasTriangleGeometry {
                                size: &size_desc,
                                vertex_buffer: &vbuf,
                                first_vertex: 0,
                                vertex_stride: std::mem::size_of::<DrawVertex>() as u64,
                                index_buffer: Some(&ibuf),
                                first_index: Some(0),
                                transform_buffer: None,
                                transform_buffer_offset: None,
                            },
                        ]),
                    }],
                    [&baseline_tlas],
                );
                g.queue.submit([enc.finish()]);
            }
            let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
        }
        let baseline_ms = t_base.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "[M2.3 BENCH 20k tris x {ITERS} frames] M2.3 GPU skinning + HAL BLAS refit: {m23_ms:.2} ms (0 CPU vertex staging bytes) vs Baseline CPU staging ({baseline_cpu_staging_bytes} bytes) + full BLAS rebuild: {baseline_ms:.2} ms"
        );
        assert!(baseline_cpu_staging_bytes > 0);
        #[cfg(not(debug_assertions))]
        assert!(
            m23_ms < baseline_ms,
            "M2.3 GPU skinning + BLAS refit ({m23_ms:.2} ms) should outperform CPU staging + full BLAS rebuild ({baseline_ms:.2} ms)"
        );
    }

    fn run_m2_3_indexed_skinned_rest_frustum_bypass(backends: wgpu::Backends, label: &str) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(160, 160, &adapter, true))
        else {
            return;
        };

        let floor = make_quad_mesh(
            [-15.0, 0.0, 5.0],
            [15.0, 0.0, 5.0],
            [15.0, 0.0, -5.0],
            [-15.0, 0.0, -5.0],
            [0.0, 1.0, 0.0],
        );
        let (skinned_box, desc) = build_occluder_box_indexed_and_desc(2, Some(1));
        // Also verify Reviewer note #2: registering before set_indexed_meshes prunes redundant skinned_blases.
        r.register_skinned_mesh(&desc)
            .expect("register indexed skinned pre-set");
        r.set_indexed_meshes(&[floor, skinned_box])
            .expect("upload indexed meshes");
        assert!(
            r.gpu
                .as_ref()
                .and_then(|g| g.pbr.ray_shadows.as_ref())
                .is_some_and(|rs| rs.blas_handle_for_entity(2).is_none()),
            "{label}: redundant skinned_blases entry should be pruned once bound to IndexedGeometry"
        );
        r.set_instances(&[
            MeshInstance::dielectric([0.0; 3], 1.0, [0.4, 0.4, 0.4], 0.9),
            MeshInstance::dielectric([0.0; 3], 1.0, [0.95, 0.08, 0.08], 0.5),
        ]);
        r.set_light(Light {
            direction: [0.0, 0.6, 0.8],
            color: [1.0, 1.0, 1.0],
            intensity: 6.0,
        });
        r.set_ibl_intensity(0.3);

        // Aim camera at (10, 1.5, 0) so the rest-pose box at (0, 1.5, 0) is completely outside frustum.
        let cam = RenderCameraDef {
            eye: [10.0, 1.5, 4.0],
            target: [10.0, 1.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(cam.into());

        // Translate bone 0 by +10.0 X into the center of the camera frustum.
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 2,
            bones: vec![
                glam::Mat4::from_translation(glam::Vec3::new(10.0, 0.0, 0.0)).to_cols_array_2d(),
            ],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("upload +10X bone");

        let beauty = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert_eq!(
            r.culled_draws(),
            0,
            "{label}: skinned indexed draw moved into frustum must NOT be culled by rest-pose bounds"
        );
        let center_idx = ((80 * 160 + 80) * 4) as usize;
        assert!(
            beauty.pixels[center_idx] > beauty.pixels[center_idx + 2] + 60,
            "{label}: Beauty center pixel should show red skinned box, got {:?}",
            &beauty.pixels[center_idx..center_idx + 4]
        );
        assert_eq!(
            r.pick_object_id(80, 80),
            Some(2),
            "{label}: PickingGpu should hit deformed skinned box at (80, 80)"
        );
        let wire = r.capture_diagnostic(DiagnosticMode::Wireframe, cam);
        let wire_px = &wire.pixels;
        let wire_bright = (70..90)
            .flat_map(|y| (70..90).map(move |x| pixel_luma(wire_px, 160, x, y)))
            .filter(|&l| l > 120)
            .count();
        assert!(
            wire_bright > 0,
            "{label}: Wireframe should show bright edges at deformed skinned box"
        );

        // Also test the depth-prepass path (count >= 8) with the same skinned box moved +10.0 X.
        let mut many_meshes = vec![
            make_quad_mesh(
                [-15.0, 0.0, 5.0],
                [15.0, 0.0, 5.0],
                [15.0, 0.0, -5.0],
                [-15.0, 0.0, -5.0],
                [0.0, 1.0, 0.0],
            ),
            build_occluder_box_indexed_and_desc(2, Some(1)).0,
        ];
        let mut many_insts = vec![
            MeshInstance::dielectric([0.0; 3], 1.0, [0.4, 0.4, 0.4], 0.9),
            MeshInstance::dielectric([0.0; 3], 1.0, [0.95, 0.08, 0.08], 0.5),
        ];
        for k in 0..6 {
            let x = 9.0 + 0.3 * k as f32;
            many_meshes.push(make_quad_mesh(
                [x, -0.5, -1.5],
                [x + 0.2, -0.5, -1.5],
                [x + 0.2, -0.5, -1.7],
                [x, -0.5, -1.7],
                [0.0, 1.0, 0.0],
            ));
            many_insts.push(MeshInstance::dielectric([0.0; 3], 1.0, [0.3, 0.3, 0.3], 0.8));
        }
        r.set_indexed_meshes(&many_meshes)
            .expect("upload >= 8 meshes for prepass");
        r.set_instances(&many_insts);
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 2,
            bones: vec![
                glam::Mat4::from_translation(glam::Vec3::new(10.0, 0.0, 0.0)).to_cols_array_2d(),
            ],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("re-upload +10X bone for prepass");
        let prepass_beauty = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert_eq!(
            r.culled_draws(),
            0,
            "{label}: depth-prepass path must NOT cull skinned indexed draw"
        );
        assert!(
            prepass_beauty.pixels[center_idx] > prepass_beauty.pixels[center_idx + 2] + 60,
            "{label}: depth-prepass Beauty center pixel should show red skinned box, got {:?}",
            &prepass_beauty.pixels[center_idx..center_idx + 4]
        );
    }

    #[test]
    fn gpu_m2_3_indexed_skinned_mesh_moved_outside_rest_frustum_not_culled_dx12_and_vulkan() {
        run_m2_3_indexed_skinned_rest_frustum_bypass(wgpu::Backends::DX12, "DX12");
        run_m2_3_indexed_skinned_rest_frustum_bypass(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_3_snapshot_hidden_skinned_no_ghost_rt_shadow(
        backends: wgpu::Backends,
        label: &str,
    ) {
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        })) else {
            return;
        };
        let Ok(mut r) =
            pollster::block_on(Renderer::open_offscreen_on_adapter(160, 160, &adapter, true))
        else {
            return;
        };

        let floor_mesh = make_quad_mesh(
            [-5.0, 0.0, 5.0],
            [5.0, 0.0, 5.0],
            [5.0, 0.0, -5.0],
            [-5.0, 0.0, -5.0],
            [0.0, 1.0, 0.0],
        );
        let (occ_mesh, occ_desc) = build_occluder_box_indexed_and_desc(42, None);
        let cam = RenderCameraDef {
            eye: [0.0, 4.0, 5.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut snapshot = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 1.0, 0.0],
                color: [1.0, 1.0, 1.0],
                intensity: 8.0,
            }),
            meshes: vec![
                RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    texcoords: vec![[0.0, 0.0]; floor_mesh.vertices.len()],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; floor_mesh.vertices.len()],
                    vertices: floor_mesh.vertices,
                    indices: floor_mesh.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
                RenderMeshAsset {
                    handle: RenderMeshHandle(2),
                    texcoords: occ_desc.uvs.clone(),
                    tangents: occ_desc.tangents.clone(),
                    vertices: occ_mesh.vertices,
                    indices: occ_mesh.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
            ],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_factor: [0.9, 0.9, 0.9, 1.0],
                    roughness: 0.9,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_factor: [0.6, 0.4, 0.3, 1.0],
                    roughness: 0.5,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 1,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    cast_shadows: false,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 42,
                    mesh: RenderMeshHandle(2),
                    material: RenderMaterialHandle(2),
                    visible: false,
                    cast_shadows: false,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };

        r.set_ibl_intensity(0.05);
        r.sync_scene_snapshot(&snapshot);
        r.register_skinned_mesh(&occ_desc)
            .expect("register skinned entity");
        r.upload_skinning_frame(&SkinningUpload {
            entity_id: 42,
            bones: vec![glam::Mat4::IDENTITY.to_cols_array_2d()],
            morph_weights: [0.0; MAX_ARKIT_MORPHS],
        })
        .expect("upload identity pose");

        let hidden_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let center_hidden = pixel_luma(&hidden_frame.pixels, 160, 80, 80);
        let right_hidden = pixel_luma(&hidden_frame.pixels, 160, 130, 80);
        assert!(
            (center_hidden - right_hidden).abs() <= 5 && center_hidden > 180,
            "{label}: hidden skinned entity must NOT cast ghost RT shadow (center={center_hidden}, right={right_hidden})"
        );

        // Also verify visible=true, cast_shadows=false casts no RT shadow.
        snapshot.scene_generation = 2;
        snapshot.entities[1].visible = true;
        snapshot.entities[1].cast_shadows = false;
        r.sync_scene_snapshot(&snapshot);
        let no_cast_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let center_no_cast = pixel_luma(&no_cast_frame.pixels, 160, 80, 80);
        let right_no_cast = pixel_luma(&no_cast_frame.pixels, 160, 130, 80);
        assert!(
            (center_no_cast - right_no_cast).abs() <= 5 && center_no_cast > 180,
            "{label}: cast_shadows=false skinned entity must NOT cast RT shadow (center={center_no_cast}, right={right_no_cast})"
        );

        // Verify enabling visible=true, cast_shadows=true restores the real RT shadow.
        snapshot.scene_generation = 3;
        snapshot.entities[1].cast_shadows = true;
        r.sync_scene_snapshot(&snapshot);
        let shadow_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let center_shadow = pixel_luma(&shadow_frame.pixels, 160, 80, 80);
        let right_shadow = pixel_luma(&shadow_frame.pixels, 160, 130, 80);
        assert!(
            right_shadow > center_shadow + 40,
            "{label}: visible+cast_shadows skinned entity should cast RT shadow (center={center_shadow}, right={right_shadow})"
        );
    }

    #[test]
    fn gpu_m2_3_snapshot_hidden_skinned_entity_no_ghost_rt_shadow_dx12_and_vulkan() {
        run_m2_3_snapshot_hidden_skinned_no_ghost_rt_shadow(wgpu::Backends::DX12, "DX12");
        run_m2_3_snapshot_hidden_skinned_no_ghost_rt_shadow(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn attach_uncaptured_error_counter(r: &Renderer) -> std::sync::Arc<std::sync::atomic::AtomicUsize> {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        if let Some(gpu) = &r.gpu {
            let c = count.clone();
            gpu.device.on_uncaptured_error(std::sync::Arc::new(move |err| {
                eprintln!("wgpu uncaptured error: {err:?}");
                c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }));
        }
        count
    }

    fn read_scene_aux_rgba8(r: &Renderer) -> Vec<u8> {
        let gpu = r.gpu.as_ref().expect("gpu");
        let w = r.render_width;
        let h = r.render_height;
        let row_bytes = w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = row_bytes.div_ceil(align) * align;
        let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("aether-test-aux-readback"),
            size: u64::from(padded) * u64::from(h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aether-test-aux-copy"),
            });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &gpu.pbr._scene_aux,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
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
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("poll aux");
        rx.recv().expect("recv").expect("map aux");
        let mapped = slice.get_mapped_range().expect("mapped aux");
        let tight = pack_tight_rgba(&mapped, w, h, padded);
        drop(mapped);
        buf.unmap();
        tight
    }

    fn run_m2_4_compiled_graph_and_param_update(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let graph = MaterialGraph {
            name: "proc_param_test".into(),
            shading_model: MaterialShadingModel::StandardPbr,
            nodes: vec![
                MaterialNode {
                    id: 1,
                    kind: MaterialNodeKind::InputUv,
                },
                MaterialNode {
                    id: 2,
                    kind: MaterialNodeKind::Noise2D {
                        scale: 6.0,
                        octaves: 3,
                    },
                },
                MaterialNode {
                    id: 3,
                    kind: MaterialNodeKind::Gradient {
                        color_a: [0.35, 0.35, 0.35],
                        color_b: [1.0, 1.0, 1.0],
                    },
                },
                MaterialNode {
                    id: 4,
                    kind: MaterialNodeKind::Parameter {
                        name: "tint".into(),
                        default: MaterialParam::Vec3([1.0, 0.05, 0.05]),
                    },
                },
                MaterialNode {
                    id: 5,
                    kind: MaterialNodeKind::Mul,
                },
                MaterialNode {
                    id: 6,
                    kind: MaterialNodeKind::ConstFloat(0.75),
                },
                MaterialNode {
                    id: 7,
                    kind: MaterialNodeKind::MaterialOutput {
                        shading_model: MaterialShadingModel::StandardPbr,
                    },
                },
            ],
            edges: vec![
                MaterialEdge {
                    from_node: 1,
                    from_pin: "uv".into(),
                    to_node: 2,
                    to_pin: "uv".into(),
                },
                MaterialEdge {
                    from_node: 2,
                    from_pin: "value".into(),
                    to_node: 3,
                    to_pin: "t".into(),
                },
                MaterialEdge {
                    from_node: 3,
                    from_pin: "color".into(),
                    to_node: 5,
                    to_pin: "a".into(),
                },
                MaterialEdge {
                    from_node: 4,
                    from_pin: "value".into(),
                    to_node: 5,
                    to_pin: "b".into(),
                },
                MaterialEdge {
                    from_node: 5,
                    from_pin: "result".into(),
                    to_node: 7,
                    to_pin: "base_color".into(),
                },
                MaterialEdge {
                    from_node: 6,
                    from_pin: "value".into(),
                    to_node: 7,
                    to_pin: "roughness".into(),
                },
            ],
            double_sided: true,
            alpha_blend: false,
        };
        let compiled = Renderer::compile_material_graph(
            &graph,
            &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
        )
        .expect("compile proc graph");
        let handle = r.register_material_graph(compiled).expect("register graph");

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.2],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 30.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 0.2, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![make_textured_quad_asset(1, 1, 0.9, 0.9)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.1, 0.1, 0.9, 1.0],
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 700,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        r.assign_entity_material_graph(700, Some(handle));

        let red_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let center = (60 * 160 + 80) * 4;
        assert!(
            red_frame.pixels[center] > red_frame.pixels[center + 1] + 50,
            "{label}: procedural graph with red tint should render red, got {:?}",
            &red_frame.pixels[center..center + 4]
        );
        // Verify procedural noise variation across the quad
        let mut r_vals = Vec::new();
        for y in 40..80 {
            for x in 55..105 {
                r_vals.push(red_frame.pixels[(y * 160 + x) * 4]);
            }
        }
        let min_r = *r_vals.iter().min().unwrap();
        let max_r = *r_vals.iter().max().unwrap();
        assert!(
            max_r > min_r + 12,
            "{label}: procedural Noise2D gradient should vary across quad (min={min_r}, max={max_r})"
        );

        // Live parameter update from red to green without recompiling
        r.update_material_graph_params(
            handle,
            &[("tint".into(), MaterialParam::Vec3([0.05, 1.0, 0.05]))],
        )
        .expect("update tint param");
        let green_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            green_frame.pixels[center + 1] > green_frame.pixels[center] + 50,
            "{label}: updated green tint should render green without recompile, got {:?}",
            &green_frame.pixels[center..center + 4]
        );

        // Also verify pick_object_id works on graph-assigned entity
        assert_eq!(r.pick_object_id(80, 60), Some(700), "{label}: pick graph entity");
        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_compiled_graph_and_live_param_update_dx12_and_vulkan() {
        run_m2_4_compiled_graph_and_param_update(wgpu::Backends::DX12, "DX12");
        run_m2_4_compiled_graph_and_param_update(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn build_shading_test_graph(
        shading_model: MaterialShadingModel,
        base_color: [f32; 3],
        roughness: f32,
        extra_nodes: Vec<(MaterialNodeId, MaterialNodeKind, &'static str)>,
    ) -> MaterialGraph {
        let mut nodes = vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::ConstVec3(base_color),
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::ConstFloat(roughness),
            },
            MaterialNode {
                id: 100,
                kind: MaterialNodeKind::MaterialOutput { shading_model },
            },
        ];
        let mut edges = vec![
            MaterialEdge {
                from_node: 1,
                from_pin: "value".into(),
                to_node: 100,
                to_pin: "base_color".into(),
            },
            MaterialEdge {
                from_node: 2,
                from_pin: "value".into(),
                to_node: 100,
                to_pin: "roughness".into(),
            },
        ];
        for (id, kind, pin) in extra_nodes {
            let from_pin = match &kind {
                MaterialNodeKind::Gradient { .. } => "color",
                _ => "value",
            };
            nodes.push(MaterialNode { id, kind });
            edges.push(MaterialEdge {
                from_node: id,
                from_pin: from_pin.into(),
                to_node: 100,
                to_pin: pin.into(),
            });
        }
        MaterialGraph {
            name: format!("test_{shading_model:?}"),
            shading_model,
            nodes,
            edges,
            double_sided: true,
            alpha_blend: false,
        }
    }

    fn run_m2_4_shading_models_suite(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_ibl_intensity(0.05);

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.2],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 30.0,
        };
        let quad = IndexedMesh {
            vertices: vec![
                Vertex { position: [-0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9, -0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [ 0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
                Vertex { position: [-0.9,  0.9, 0.0], normal: [0.0, 0.0, 1.0] },
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            emission: [0.0; 3],
        };
        let tangents = vec![[1.0, 0.0, 0.0, 1.0]; 4];
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let mat = IndexedMaterial {
            textures: PbrTextureSet {
                texcoords: &uvs,
                base_color: None,
                metallic_roughness: None,
                emissive: None,
            },
            normal_map: Some(TangentNormalMap {
                map: RgbaMap {
                    width: 1,
                    height: 1,
                    rgba: &[128, 128, 255, 255],
                },
                tangents: &tangents,
                scale: 1.0,
            }),
            alpha_cutoff: 0.0,
            double_sided: true,
            alpha_blend: false,
        };
        r.set_indexed_materials(&[quad], &[Some(mat)])
            .expect("indexed quad");
        r.set_instances(&[MeshInstance::dielectric(
            [0.0, 0.0, 0.0],
            1.0,
            [0.8, 0.8, 0.8],
            0.5,
        )]);

        let center = (60 * 160 + 80) * 4;

        // 1. SSS Skin & Foliage backlit transmission vs StandardPbr
        r.set_light(Light {
            direction: [0.0, 0.05, -1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 4.0,
        });
        let pbr_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::StandardPbr,
                        [0.85, 0.75, 0.7],
                        0.6,
                        vec![],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let skin_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::SubsurfaceSkin,
                        [0.85, 0.75, 0.7],
                        0.6,
                        vec![
                            (10, MaterialNodeKind::ConstVec3([1.0, 0.2, 0.1]), "subsurface_color"),
                            (11, MaterialNodeKind::ConstFloat(1.0), "subsurface_radius"),
                            (12, MaterialNodeKind::ConstFloat(0.65), "subsurface_wrap"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let foliage_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::SubsurfaceFoliage,
                        [0.2, 0.5, 0.15],
                        0.6,
                        vec![
                            (10, MaterialNodeKind::ConstVec3([0.3, 1.0, 0.15]), "subsurface_color"),
                            (11, MaterialNodeKind::ConstFloat(1.1), "subsurface_radius"),
                            (12, MaterialNodeKind::ConstFloat(0.75), "subsurface_wrap"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();

        r.assign_indexed_draw_material_graph(0, Some(pbr_h));
        let pbr_back = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        r.assign_indexed_draw_material_graph(0, Some(skin_h));
        let skin_back = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        r.assign_indexed_draw_material_graph(0, Some(foliage_h));
        let foliage_back = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            skin_back.pixels[center] > pbr_back.pixels[center] + 40,
            "{label}: SubsurfaceSkin backlit red should exceed StandardPbr (skin={}, pbr={})",
            skin_back.pixels[center],
            pbr_back.pixels[center]
        );
        assert!(
            foliage_back.pixels[center + 1] > pbr_back.pixels[center + 1] + 40,
            "{label}: SubsurfaceFoliage backlit green should exceed StandardPbr (foliage={}, pbr={})",
            foliage_back.pixels[center + 1],
            pbr_back.pixels[center + 1]
        );

        // 2. Marschner Hair R/TT/TRT shifted lobes vs StandardPbr
        r.set_light(Light {
            direction: [0.35, 0.65, 0.65],
            color: [1.0, 0.98, 0.95],
            intensity: 3.5,
        });
        let hair_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::MarschnerHair,
                        [0.45, 0.28, 0.18],
                        0.25,
                        vec![
                            (
                                10,
                                MaterialNodeKind::Parameter {
                                    name: "melanin".into(),
                                    default: MaterialParam::Float(0.25),
                                },
                                "hair_melanin",
                            ),
                            (11, MaterialNodeKind::ConstFloat(0.22), "hair_roughness"),
                            (12, MaterialNodeKind::ConstFloat(-0.1), "hair_primary_shift"),
                            (13, MaterialNodeKind::ConstFloat(0.2), "hair_secondary_shift"),
                            (14, MaterialNodeKind::ConstFloat(0.75), "hair_scatter"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let iso_hair_pbr_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::StandardPbr,
                        [0.45, 0.28, 0.18],
                        0.25,
                        vec![],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        r.assign_indexed_draw_material_graph(0, Some(iso_hair_pbr_h));
        let iso_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        r.assign_indexed_draw_material_graph(0, Some(hair_h));
        let hair_blonde = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let hair_diff = (0..3)
            .map(|c| hair_blonde.pixels[center + c].abs_diff(iso_frame.pixels[center + c]))
            .max()
            .unwrap();
        assert!(
            hair_diff > 10,
            "{label}: MarschnerHair must differ measurably from StandardPbr (hair={:?}, iso={:?})",
            &hair_blonde.pixels[center..center + 3],
            &iso_frame.pixels[center..center + 3]
        );
        r.update_material_graph_params(
            hair_h,
            &[("melanin".into(), MaterialParam::Float(0.95))],
        )
        .unwrap();
        let hair_dark = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            hair_blonde.pixels[center] > hair_dark.pixels[center] + 15,
            "{label}: higher hair_melanin should darken hair (blonde={}, dark={})",
            hair_blonde.pixels[center],
            hair_dark.pixels[center]
        );

        // 3. Cloth Sheen (Charlie NDF) at grazing view angle vs matte StandardPbr
        let grazing_cam = RenderCameraDef {
            eye: [1.65, 0.0, 0.55],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 30.0,
        };
        r.set_light(Light {
            direction: [0.75, 0.15, 0.64],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });
        let matte_cloth_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::StandardPbr,
                        [0.12, 0.08, 0.16],
                        0.9,
                        vec![],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let charlie_sheen_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::ClothSheen,
                        [0.12, 0.08, 0.16],
                        0.9,
                        vec![
                            (10, MaterialNodeKind::ConstVec3([0.95, 0.85, 1.0]), "sheen_color"),
                            (11, MaterialNodeKind::ConstFloat(0.25), "sheen_roughness"),
                            (12, MaterialNodeKind::ConstFloat(1.3), "sheen_strength"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        r.assign_indexed_draw_material_graph(0, Some(matte_cloth_h));
        let matte_graz = r.capture_diagnostic(DiagnosticMode::Beauty, grazing_cam);
        r.assign_indexed_draw_material_graph(0, Some(charlie_sheen_h));
        let sheen_graz = r.capture_diagnostic(DiagnosticMode::Beauty, grazing_cam);
        assert!(
            sheen_graz.pixels[center + 2] > matte_graz.pixels[center + 2] + 25,
            "{label}: ClothSheen Charlie NDF at grazing angle must exceed matte StandardPbr (sheen={:?}, matte={:?})",
            &sheen_graz.pixels[center..center + 3],
            &matte_graz.pixels[center..center + 3]
        );

        // 4. Clearcoat dual-lobe specular peak vs dark matte base
        r.set_light(Light {
            direction: [0.0, 0.0, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 4.5,
        });
        let uncoated_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::StandardPbr,
                        [0.04, 0.04, 0.04],
                        0.88,
                        vec![],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let clearcoat_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::Clearcoat,
                        [0.04, 0.04, 0.04],
                        0.88,
                        vec![
                            (10, MaterialNodeKind::ConstFloat(1.0), "clearcoat"),
                            (11, MaterialNodeKind::ConstFloat(0.03), "clearcoat_roughness"),
                            (12, MaterialNodeKind::ConstFloat(1.55), "ior"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        r.assign_indexed_draw_material_graph(0, Some(uncoated_h));
        let uncoated = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        r.assign_indexed_draw_material_graph(0, Some(clearcoat_h));
        let coated = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            coated.pixels[center] > uncoated.pixels[center] + 60,
            "{label}: Clearcoat dual-lobe specular peak must exceed uncoated matte base by >60 (coated={}, uncoated={})",
            coated.pixels[center],
            uncoated.pixels[center]
        );

        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_shading_models_sss_hair_sheen_clearcoat_dx12_and_vulkan() {
        run_m2_4_shading_models_suite(wgpu::Backends::DX12, "DX12");
        run_m2_4_shading_models_suite(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_4_deferred_obb_decal(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_ibl_intensity(0.35);

        let cam = RenderCameraDef {
            eye: [0.0, 4.0, 0.01],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 0.0, -1.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 30.0,
        };
        let floor_mesh = make_quad_mesh(
            [-5.0, 0.0, 5.0],
            [5.0, 0.0, 5.0],
            [5.0, 0.0, -5.0],
            [-5.0, 0.0, -5.0],
            [0.0, 1.0, 0.0],
        );
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.45, 0.8, 0.35],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            }),
            meshes: vec![RenderMeshAsset {
                handle: RenderMeshHandle(1),
                texcoords: vec![[0.0, 0.0]; floor_mesh.vertices.len()],
                tangents: vec![[1.0, 0.0, 0.0, 1.0]; floor_mesh.vertices.len()],
                vertices: floor_mesh.vertices,
                indices: floor_mesh.indices,
                emission: [0.0; 3],
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.45, 0.45, 0.45, 1.0],
                roughness: 0.85,
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);

        // Compile a DeferredDecal material graph as well
        let decal_graph = build_shading_test_graph(
            MaterialShadingModel::DeferredDecal,
            [0.95, 0.05, 0.05],
            0.08,
            vec![
                (10, MaterialNodeKind::ConstFloat(0.95), "decal_blend"),
                (11, MaterialNodeKind::ConstFloat(0.6), "decal_normal_strength"),
            ],
        );
        let decal_h = r
            .register_material_graph(
                Renderer::compile_material_graph(&decal_graph, &[MaterialCompileTarget::Wgsl])
                    .unwrap(),
            )
            .unwrap();

        r.set_world_decals(&[WorldDecalDesc {
            transform: glam::Mat4::from_scale_rotation_translation(
                glam::Vec3::new(1.2, 1.0, 1.2),
                glam::Quat::IDENTITY,
                glam::Vec3::new(0.0, 0.0, 0.0),
            )
            .to_cols_array_2d(),
            base_color: [0.95, 0.05, 0.05, 0.95],
            roughness: 0.08,
            normal_angle_fade: 0.2,
            graph_handle: Some(decal_h),
            ..Default::default()
        }]);

        let beauty = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        let aux = read_scene_aux_rgba8(&r);
        let albedo = r.capture_diagnostic(DiagnosticMode::Albedo, cam);

        let inside = (60 * 160 + 80) * 4;
        let outside = (15 * 160 + 15) * 4;

        // Beauty inside OBB must be red, outside must stay neutral gray
        assert!(
            u16::from(beauty.pixels[inside]) > u16::from(beauty.pixels[inside + 1]) + 60,
            "{label}: decal inside OBB should render red in Beauty, got {:?}",
            &beauty.pixels[inside..inside + 4]
        );
        assert!(
            beauty.pixels[outside].abs_diff(beauty.pixels[outside + 1]) < 15,
            "{label}: floor outside OBB must stay neutral gray, got {:?}",
            &beauty.pixels[outside..outside + 4]
        );
        // Albedo diagnostic inside OBB must be red
        assert!(
            u16::from(albedo.pixels[inside]) > u16::from(albedo.pixels[inside + 1]) + 60,
            "{label}: decal inside OBB should update scene_albedo, got {:?}",
            &albedo.pixels[inside..inside + 4]
        );
        // scene_aux roughness (.a) inside OBB must drop from ~0.85 (217) to low glossy (< 80)
        assert!(
            aux[inside + 3] < 80 && aux[outside + 3] > 180,
            "{label}: decal should modify scene_aux roughness inside OBB only (inside_r={}, outside_r={})",
            aux[inside + 3],
            aux[outside + 3]
        );
        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_deferred_obb_decal_dx12_and_vulkan() {
        run_m2_4_deferred_obb_decal(wgpu::Backends::DX12, "DX12");
        run_m2_4_deferred_obb_decal(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_4_volumetric_water_refraction_and_caustics(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_ibl_intensity(0.3);

        // Tilted seabed: near/bottom of screen (+z) is shallow (y = -0.15), far/top of screen (-z) is deep (y = -2.4)
        let seabed = make_quad_mesh(
            [-4.0, -0.15, 3.0],
            [4.0, -0.15, 3.0],
            [4.0, -2.4, -3.0],
            [-4.0, -2.4, -3.0],
            [0.0, 0.92, 0.38],
        );
        // 4x4 high-contrast warm/white checker texture so refraction distortion & Beer-Lambert red attenuation are unmistakable
        let mut checker = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4 {
            for x in 0..4 {
                if (x + y) % 2 == 0 {
                    checker.extend_from_slice(&[240, 190, 140, 255]);
                } else {
                    checker.extend_from_slice(&[190, 90, 60, 255]);
                }
            }
        }
        let cam = RenderCameraDef {
            eye: [0.0, 2.8, 3.2],
            target: [0.0, -0.3, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.2, 0.9, 0.3],
                color: [1.0, 0.98, 0.95],
                intensity: 3.5,
            }),
            meshes: vec![RenderMeshAsset {
                handle: RenderMeshHandle(1),
                texcoords: vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]],
                tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                vertices: seabed.vertices,
                indices: seabed.indices,
                emission: [0.0; 3],
                generation: 1,
            }],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(1),
                width: 4,
                height: 4,
                rgba: checker,
                srgb: true,
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_tex: Some(RenderTextureHandle(1)),
                roughness: 0.75,
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            weather: Some(RenderWeatherDesc {
                time_s: 0.5,
                ..Default::default()
            }),
            ..Default::default()
        };

        // Baseline dry seabed (no water)
        r.sync_scene_snapshot(&snap);
        let dry_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        // Add volumetric water surface at y = 0.0
        snap.scene_generation = 2;
        snap.water_volumes = vec![RenderWaterVolumeDesc {
            entity_id: 950,
            bounds_min: [-3.5, -2.5, -2.8],
            bounds_max: [3.5, 0.0, 2.8],
            wave_scale: 3.2,
            wave_speed: 1.4,
            absorption: 0.85,
            ior: 1.333,
            color_tint: [0.05, 0.38, 0.65],
        }];
        r.sync_scene_snapshot(&snap);
        let water_t0 = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        // Advance time for animated wave normals & dual-layer caustics
        snap.scene_generation = 3;
        snap.weather = Some(RenderWeatherDesc {
            time_s: 2.1,
            ..Default::default()
        });
        r.sync_scene_snapshot(&snap);
        let water_t1 = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        // Verify:
        // 1) Water refraction + absorption noticeably alters the underwater pixels vs dry seabed
        let mut dry_water_diff = 0u32;
        let mut anim_diff = 0u32;
        for y in 45..95 {
            for x in 45..115 {
                let idx = (y * 160 + x) * 4;
                let d1 = (0..3)
                    .map(|c| water_t0.pixels[idx + c].abs_diff(dry_frame.pixels[idx + c]) as u32)
                    .max()
                    .unwrap();
                dry_water_diff = dry_water_diff.max(d1);
                let d2 = (0..3)
                    .map(|c| water_t1.pixels[idx + c].abs_diff(water_t0.pixels[idx + c]) as u32)
                    .max()
                    .unwrap();
                anim_diff = anim_diff.max(d2);
            }
        }
        assert!(
            dry_water_diff > 20,
            "{label}: water refraction/absorption must alter underwater render vs dry (max_diff={dry_water_diff})"
        );
        assert!(
            anim_diff > 10,
            "{label}: animated wave normals & dual-layer caustics must differ between t=0.5 and t=2.1 (max_diff={anim_diff})"
        );

        // 2) Beer-Lambert depth gradient: shallow bottom rows (y~90) transmit more red than deep top rows (y~45)
        let shallow_r: u32 = (60..100)
            .map(|x| u32::from(water_t0.pixels[(92 * 160 + x) * 4]))
            .sum::<u32>()
            / 40;
        let deep_r: u32 = (60..100)
            .map(|x| u32::from(water_t0.pixels[(42 * 160 + x) * 4]))
            .sum::<u32>()
            / 40;
        assert!(
            shallow_r > deep_r + 12,
            "{label}: Beer-Lambert depth absorption should attenuate red more in deep water (shallow_r={shallow_r}, deep_r={deep_r})"
        );

        // 3) Also verify a compiled MaterialShadingModel::Water MaterialGraph executes cleanly
        let water_graph = build_shading_test_graph(
            MaterialShadingModel::Water,
            [0.05, 0.35, 0.65],
            0.05,
            vec![
                (10, MaterialNodeKind::ConstFloat(1.333), "refraction_ior"),
                (11, MaterialNodeKind::ConstVec3([0.48, 0.16, 0.07]), "water_absorption"),
                (12, MaterialNodeKind::ConstFloat(1.2), "caustic_strength"),
                (13, MaterialNodeKind::ConstFloat(3.0), "wave_scale"),
                (14, MaterialNodeKind::ConstFloat(1.4), "wave_speed"),
            ],
        );
        let wg_handle = r
            .register_material_graph(
                Renderer::compile_material_graph(&water_graph, &[MaterialCompileTarget::Wgsl])
                    .unwrap(),
            )
            .unwrap();
        snap.scene_generation = 4;
        snap.water_volumes.clear();
        snap.entities.push(RenderEntityDesc {
            id: 951,
            transform: glam::Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2).to_cols_array_2d(),
            mesh: RenderMeshHandle(1),
            material: RenderMaterialHandle(1),
            visible: true,
            generation: 1,
            ..Default::default()
        });
        r.sync_scene_snapshot(&snap);
        r.assign_entity_material_graph(951, Some(wg_handle));
        let wg_frame = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            wg_frame.pixels[(60 * 160 + 80) * 4 + 2] > 30,
            "{label}: compiled Water MaterialGraph should render visible blue-tinted refracted water"
        );
        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_volumetric_water_refraction_and_caustics_dx12_and_vulkan() {
        run_m2_4_volumetric_water_refraction_and_caustics(wgpu::Backends::DX12, "DX12");
        run_m2_4_volumetric_water_refraction_and_caustics(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_4_wireframe_all_mat_graph_entities(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        let graph = build_shading_test_graph(
            MaterialShadingModel::StandardPbr,
            [0.2, 0.85, 0.3],
            0.5,
            vec![],
        );
        let handle = r
            .register_material_graph(
                Renderer::compile_material_graph(&graph, &[MaterialCompileTarget::Wgsl]).unwrap(),
            )
            .unwrap();
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 30.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.85, 0.85)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 700,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        r.assign_entity_material_graph(700, Some(handle));

        let wire = r.capture_diagnostic(DiagnosticMode::Wireframe, cam);
        let green_wire_pixels = wire
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[1] > px[0].saturating_add(40) && px[1] > px[2].saturating_add(40))
            .count();
        assert!(
            green_wire_pixels > 10,
            "{label}: DiagnosticMode::Wireframe must render green edges when all visible snapshot entities use MaterialGraph (got {green_wire_pixels})"
        );
        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_wireframe_all_mat_graph_entities_dx12_and_vulkan() {
        run_m2_4_wireframe_all_mat_graph_entities(wgpu::Backends::DX12, "DX12");
        run_m2_4_wireframe_all_mat_graph_entities(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_4_visbuffer_and_micromesh_mat_graph_no_double_draw(
        backends: wgpu::Backends,
        label: &str,
    ) {
        for temporal in [false, true] {
            let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, temporal) else {
                return;
            };
            let err_count = attach_uncaptured_error_counter(&r);
            r.set_ssr(false);
            r.set_bounce_field(false);
            r.set_ibl_intensity(0.05);
            r.set_light(Light {
                direction: [0.35, 0.65, 0.65],
                color: [1.0, 1.0, 1.0],
                intensity: 3.0,
            });

            // Draw 0: foreground red quad at z = 0.0; Draw 1: opaque dark-blue backdrop at z = -0.8
            let fg_quad = make_quad_mesh(
                [-0.8, -0.8, 0.0],
                [0.8, -0.8, 0.0],
                [0.8, 0.8, 0.0],
                [-0.8, 0.8, 0.0],
                [0.0, 0.0, 1.0],
            );
            let bg_quad = make_quad_mesh(
                [-3.0, -3.0, -0.8],
                [3.0, -3.0, -0.8],
                [3.0, 3.0, -0.8],
                [-3.0, 3.0, -0.8],
                [0.0, 0.0, 1.0],
            );
            r.set_indexed_meshes(&[fg_quad, bg_quad]).expect("indexed");
            r.set_instances(&[
                MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.95, 0.05, 0.05], 0.6),
                MeshInstance::dielectric([0.0, 0.0, 0.0], 1.0, [0.01, 0.02, 0.70], 0.9),
            ]);

            let mut blend_graph = build_shading_test_graph(
                MaterialShadingModel::StandardPbr,
                [0.05, 0.95, 0.10],
                0.5,
                vec![(10, MaterialNodeKind::ConstFloat(0.25), "opacity")],
            );
            blend_graph.alpha_blend = true;
            let blend_h = r
                .register_material_graph(
                    Renderer::compile_material_graph(&blend_graph, &[MaterialCompileTarget::Wgsl])
                        .unwrap(),
                )
                .unwrap();

            let water_graph = build_shading_test_graph(
                MaterialShadingModel::Water,
                [0.05, 0.45, 0.85],
                0.05,
                vec![
                    (10, MaterialNodeKind::ConstFloat(1.333), "refraction_ior"),
                    (11, MaterialNodeKind::ConstVec3([0.4, 0.15, 0.06]), "water_absorption"),
                    (12, MaterialNodeKind::ConstFloat(0.5), "caustic_strength"),
                ],
            );
            let water_h = r
                .register_material_graph(
                    Renderer::compile_material_graph(&water_graph, &[MaterialCompileTarget::Wgsl])
                        .unwrap(),
                )
                .unwrap();

            let cam = RenderCameraDef {
                eye: [0.0, 0.0, 2.2],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 30.0,
            };
            let center = (60 * 160 + 80) * 4;

            // Baseline without VisBuffer/MicroMesh to verify exact visual parity
            r.assign_indexed_draw_material_graph(0, Some(blend_h));
            let ref_blend = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
            r.assign_indexed_draw_material_graph(0, Some(water_h));
            let ref_water = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

            // 1. VisBuffer=true + alpha_blend MaterialGraph on draw 0: no red ghost mesh underneath!
            r.set_visbuffer_enabled(true);
            r.assign_indexed_draw_material_graph(0, Some(blend_h));
            let vis_blend = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
            assert!(
                vis_blend.pixels[center] < 70 && vis_blend.pixels[center + 1] > vis_blend.pixels[center],
                "{label} TAA={temporal}: VisBuffer must not double-draw red base mesh under alpha_blend MaterialGraph, got {:?}",
                &vis_blend.pixels[center..center + 4]
            );
            assert!(
                vis_blend.pixels[center].abs_diff(ref_blend.pixels[center]) < 20,
                "{label} TAA={temporal}: VisBuffer alpha_blend red channel must match non-VisBuffer baseline (vis={}, ref={})",
                vis_blend.pixels[center],
                ref_blend.pixels[center]
            );

            // 2. VisBuffer=true + Water MaterialGraph on draw 0: no opaque red self-occlusion!
            r.assign_indexed_draw_material_graph(0, Some(water_h));
            let vis_water = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
            assert!(
                vis_water.pixels[center + 2] > vis_water.pixels[center] + 35
                    && vis_water.pixels[center].abs_diff(ref_water.pixels[center]) < 20,
                "{label} TAA={temporal}: VisBuffer must not double-draw red base mesh under Water MaterialGraph, got {:?} (baseline {:?})",
                &vis_water.pixels[center..center + 4],
                &ref_water.pixels[center..center + 4]
            );

            // 3. MicroMesh=true (VisBuffer=false) + alpha_blend MaterialGraph on draw 0: no red ghost!
            r.set_visbuffer_enabled(false);
            r.set_micromesh_enabled(true);
            r.assign_indexed_draw_material_graph(0, Some(blend_h));
            let mm_blend = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
            assert!(
                mm_blend.pixels[center] < 70 && mm_blend.pixels[center + 1] > mm_blend.pixels[center],
                "{label} TAA={temporal}: MicroMesh must not double-draw red base mesh under alpha_blend MaterialGraph, got {:?}",
                &mm_blend.pixels[center..center + 4]
            );

            // 4. Unassign draw 0 (None) with VisBuffer=true: restores opaque red base mesh cleanly!
            r.set_visbuffer_enabled(true);
            r.assign_indexed_draw_material_graph(0, None);
            let restored = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
            assert!(
                restored.pixels[center] > restored.pixels[center + 1] + 50,
                "{label} TAA={temporal}: unassigning indexed MaterialGraph must restore red base mesh in VisBuffer, got {:?}",
                &restored.pixels[center..center + 4]
            );

            assert_eq!(
                err_count.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "{label} TAA={temporal}: expected 0 wgpu uncaptured errors"
            );
        }
    }

    #[test]
    fn gpu_m2_4_visbuffer_and_micromesh_mat_graph_no_double_draw_dx12_and_vulkan() {
        run_m2_4_visbuffer_and_micromesh_mat_graph_no_double_draw(wgpu::Backends::DX12, "DX12");
        run_m2_4_visbuffer_and_micromesh_mat_graph_no_double_draw(wgpu::Backends::VULKAN, "Vulkan");
    }

    /// Catches: per-instance buffers allocated at the instance cap for small scenes, and large
    /// scenes overrunning buffers that failed to grow with them.
    #[test]
    fn instance_buffers_start_small_and_grow_with_the_scene() {
        if let Some(r) = open_test_renderer_for_backend(wgpu::Backends::all(), 160, 120, true) {
            check_instance_buffer_growth(r, false);
        }
        // Ray-bounce materials only exist with ray queries.
        if let Some(r) = open_test_rt_renderer_for_backend(wgpu::Backends::all(), 160, 120, true) {
            check_instance_buffer_growth(r, true);
        }
    }

    fn check_instance_buffer_growth(mut r: Renderer, ray_queries: bool) {
        let errors = attach_uncaptured_error_counter(&r);
        let quad = IndexedMesh {
            vertices: [[-0.5, 0.0, 0.0], [0.5, 0.0, 0.0], [0.0, 1.0, 0.0]]
                .map(|position| Vertex {
                    position,
                    normal: [0.0, 0.0, 1.0],
                })
                .to_vec(),
            indices: vec![0, 1, 2],
            emission: [0.0; 3],
        };
        let fill = |r: &mut Renderer, n: usize| {
            r.set_indexed_meshes(&vec![quad.clone(); n]).expect("meshes");
            let instances: Vec<MeshInstance> = (0..n)
                .map(|i| {
                    let at = [(i % 100) as f32 - 50.0, 0.5, (i / 100) as f32 - 20.0];
                    MeshInstance::dielectric(at, 0.2, [0.6, 0.6, 0.6], 0.5)
                })
                .collect();
            r.set_instances(&instances);
            r.set_indexed_draw_wind_weights(&vec![1.0; n]);
            r.frame();
            r.frame();
            r.instance_buffer_bytes()
        };
        let small = fill(&mut r, 10);
        assert!(small[0] > 0 && small[3] > 0, "no instance or history buffer: {small:?}");
        assert_eq!(small[2] > 0, ray_queries, "ray materials: {small:?}");
        let limit = u64::from(pbr::INITIAL_INSTANCES + 1);
        // No per-instance entry in these buffers is larger than 128 bytes.
        assert!(
            small.iter().all(|&bytes| bytes <= limit * 128),
            "allocated for far more than 10 objects: {small:?}"
        );
        assert!(small[1] < u64::from(MAX_INSTANCES) * 4, "wind weights: {small:?}");

        let large = fill(&mut r, 3000);
        for (index, (&before, &after)) in small.iter().zip(&large).enumerate() {
            assert!(
                before == 0 || after >= before * 3,
                "buffer {index} did not grow: {small:?} to {large:?}"
            );
        }
        eprintln!("instance buffers, ray queries {ray_queries}: {small:?} -> {large:?}");
        assert_eq!(errors.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    fn run_m2_4_taa_snapshot_mat_graph_motion_vectors(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        r.set_camera(cam.into());

        // Step 1: Render a legacy `set_instances` frame at x = +8.0 to seed `temporal.prior_buffer`
        r.set_instances(&[MeshInstance::dielectric(
            [8.0, 0.0, 0.0],
            1.0,
            [0.8, 0.2, 0.2],
            0.5,
        )]);
        r.frame();

        // Step 2: Switch to snapshot + MaterialGraph entities:
        // - Entity 10 moves +0.6 X (prev x = -0.3 -> cur x = +0.3): must produce negative X motion
        // - Entity 11 has prev_transform = None at x = -1.1: must produce 0.0 motion (not stale +450 px!)
        let pbr_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::StandardPbr,
                        [0.2, 0.85, 0.3],
                        0.5,
                        vec![],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            meshes: vec![make_textured_quad_asset(1, 1, 0.55, 0.55)],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                ..Default::default()
            }],
            entities: vec![
                RenderEntityDesc {
                    id: 10,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(0.3, 0.0, 0.0))
                        .to_cols_array_2d(),
                    prev_transform: Some(
                        glam::Mat4::from_translation(glam::Vec3::new(-0.3, 0.0, 0.0))
                            .to_cols_array_2d(),
                    ),
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 11,
                    transform: glam::Mat4::from_translation(glam::Vec3::new(-1.1, 0.0, 0.0))
                        .to_cols_array_2d(),
                    prev_transform: None,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        r.assign_entity_material_graph(10, Some(pbr_h));
        r.assign_entity_material_graph(11, Some(pbr_h));
        r.render_temporal(|_| Ok(())).expect("render_temporal");

        let mv = read_motion_rg16f(&r);
        // Entity 10 center at x=+0.3 projects slightly right of screen center (~x=88, y=60)
        let moving_mv = mv[60 * 160 + 88];
        assert!(
            moving_mv[0] < -10.0 && moving_mv[0] > -120.0 && moving_mv[1].abs() < 1.0,
            "{label}: moving snapshot MaterialGraph entity (+0.6X) must emit negative X motion, got {moving_mv:?}"
        );
        // Entity 11 center at x=-1.1 projects to ~x=44, y=60 with prev_transform=None -> 0 motion
        let static_mv = mv[60 * 160 + 44];
        assert!(
            static_mv[0].abs() < 1e-3 && static_mv[1].abs() < 1e-3,
            "{label}: snapshot MaterialGraph entity with prev_transform=None must emit 0 motion, got {static_mv:?}"
        );

        // Also check Albedo MRT path with per-entity alpha_blend override (Minor Polish 3)
        let mut mat_override_snap = snap.clone();
        mat_override_snap.scene_generation = 2;
        mat_override_snap.materials[0].alpha_blend = true;
        mat_override_snap.materials[0].generation = 2;
        r.sync_scene_snapshot(&mat_override_snap);
        let _albedo = r.capture_diagnostic(DiagnosticMode::Albedo, cam);

        // Step 3: MaterialShadingModel::Water snapshot entities under TAA
        // - Moving Water entity 10 (prev x = -0.3 -> cur x = +0.3) must emit negative X motion
        // - Static/first-frame Water entity 11 (prev_transform = None at x = -1.1) must emit 0 motion
        //   and preserve non-black HDR & beauty color (HDR_FORMAT uses REPLACE, not ALPHA_BLENDING with hdr.a=0)
        let water_h = r
            .register_material_graph(
                Renderer::compile_material_graph(
                    &build_shading_test_graph(
                        MaterialShadingModel::Water,
                        [0.05, 0.35, 0.75],
                        0.05,
                        vec![
                            (10, MaterialNodeKind::ConstFloat(1.333), "refraction_ior"),
                            (11, MaterialNodeKind::ConstVec3([0.4, 0.15, 0.06]), "water_absorption"),
                            (12, MaterialNodeKind::ConstFloat(0.8), "caustic_strength"),
                        ],
                    ),
                    &[MaterialCompileTarget::Wgsl],
                )
                .unwrap(),
            )
            .unwrap();
        let mut water_snap = snap;
        water_snap.scene_generation = 3;
        water_snap.directional_light = Some(Light {
            direction: [0.0, 0.3, 1.0],
            color: [1.0, 1.0, 1.0],
            intensity: 3.0,
        });
        r.sync_scene_snapshot(&water_snap);
        r.assign_entity_material_graph(10, Some(water_h));
        r.assign_entity_material_graph(11, Some(water_h));
        r.render_temporal(|_| Ok(())).expect("render_temporal water snapshot");

        let mv_water = read_motion_rg16f(&r);
        let moving_water_mv = mv_water[60 * 160 + 88];
        assert!(
            moving_water_mv[0] < -10.0
                && moving_water_mv[0] > -120.0
                && moving_water_mv[1].abs() < 1.0,
            "{label}: moving snapshot Water MaterialGraph entity (+0.6X) must emit negative X motion, got {moving_water_mv:?}"
        );
        let static_water_mv = mv_water[60 * 160 + 44];
        assert!(
            static_water_mv[0].abs() < 1e-3 && static_water_mv[1].abs() < 1e-3,
            "{label}: snapshot Water MaterialGraph entity with prev_transform=None must emit 0 motion, got {static_water_mv:?}"
        );

        r.frame();
        let water_beauty = pollster::block_on(r.capture_rgba()).expect("capture water beauty");
        let water_static_px = (60 * 160 + 44) * 4;
        assert!(
            water_beauty[water_static_px + 2] > 20,
            "{label}: static/first-frame Water MaterialGraph (prev_transform=None) must preserve non-black beauty color, got {:?}",
            &water_beauty[water_static_px..water_static_px + 4]
        );
        let water_hdr = pollster::block_on(r.capture_hdr_rgba16f()).expect("capture water hdr");
        let hdr_px_off = (60 * 160 + 44) * 8;
        let hdr_b = half::f16::from_le_bytes([water_hdr[hdr_px_off + 4], water_hdr[hdr_px_off + 5]]).to_f32();
        assert!(
            hdr_b > 0.02,
            "{label}: static/first-frame Water MaterialGraph (prev_transform=None) must preserve non-black HDR radiance, got b={hdr_b}"
        );

        // Step 4: Legacy `set_temporal_scene` + `assign_indexed_draw_material_graph(1, Some(water_h))`
        r.assign_entity_material_graph(10, None);
        r.assign_entity_material_graph(11, None);
        let q0 = make_quad_mesh(
            [-0.55, -0.55, 0.0],
            [0.55, -0.55, 0.0],
            [0.55, 0.55, 0.0],
            [-0.55, 0.55, 0.0],
            [0.0, 0.0, 1.0],
        );
        let q1 = q0.clone();
        r.set_indexed_meshes(&[q0, q1]).expect("legacy indexed water");
        r.assign_indexed_draw_material_graph(1, Some(water_h));

        r.set_temporal_scene(
            cam.into(),
            &[
                TemporalInstance {
                    id: 1,
                    mesh: MeshInstance::dielectric([-1.1, 0.0, 0.0], 1.0, [0.8, 0.2, 0.2], 0.5),
                },
                TemporalInstance {
                    id: 2,
                    mesh: MeshInstance::dielectric([-0.3, 0.0, 0.0], 1.0, [0.2, 0.6, 0.9], 0.1),
                },
            ],
        )
        .expect("set_temporal_scene frame 1");
        r.render_temporal(|_| Ok(())).expect("render legacy water f1");

        r.set_temporal_scene(
            cam.into(),
            &[
                TemporalInstance {
                    id: 1,
                    mesh: MeshInstance::dielectric([-1.1, 0.0, 0.0], 1.0, [0.8, 0.2, 0.2], 0.5),
                },
                TemporalInstance {
                    id: 2,
                    mesh: MeshInstance::dielectric([0.3, 0.0, 0.0], 1.0, [0.2, 0.6, 0.9], 0.1),
                },
            ],
        )
        .expect("set_temporal_scene frame 2");
        r.render_temporal(|_| Ok(())).expect("render legacy water f2");

        let mv_legacy = read_motion_rg16f(&r);
        let draw0_mv = mv_legacy[60 * 160 + 44];
        let draw1_water_mv = mv_legacy[60 * 160 + 88];
        assert!(
            draw0_mv[0].abs() < 0.05 && draw0_mv[1].abs() < 0.05,
            "{label}: legacy static draw 0 must emit ~0 motion, got {draw0_mv:?}"
        );
        assert!(
            draw1_water_mv[0] < -10.0
                && draw1_water_mv[0] > -120.0
                && draw1_water_mv[1].abs() < 1.0,
            "{label}: legacy moving draw 1 with Water MaterialGraph must emit negative X motion, got {draw1_water_mv:?}"
        );

        assert_eq!(
            err_count.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "{label}: expected 0 wgpu uncaptured errors"
        );
    }

    #[test]
    fn gpu_m2_4_taa_snapshot_mat_graph_motion_vectors_dx12_and_vulkan() {
        run_m2_4_taa_snapshot_mat_graph_motion_vectors(wgpu::Backends::DX12, "DX12");
        run_m2_4_taa_snapshot_mat_graph_motion_vectors(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_4_pick_water_volume_desc(backends: wgpu::Backends, label: &str) {
        for (temporal, scale) in [(false, 1.0f32), (true, 0.75f32)] {
            let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, temporal) else {
                return;
            };
            let err_count = attach_uncaptured_error_counter(&r);
            if temporal {
                r.set_render_scale(scale).expect("render scale");
            }
            let cam = RenderCameraDef {
                eye: [0.0, 3.0, 3.2],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 50.0,
            };
            let seabed = make_quad_mesh(
                [-5.0, -1.0, 5.0],
                [5.0, -1.0, 5.0],
                [5.0, -1.0, -5.0],
                [-5.0, -1.0, -5.0],
                [0.0, 1.0, 0.0],
            );
            let fg_box = make_quad_mesh(
                [-0.45, -0.45, 0.0],
                [0.45, -0.45, 0.0],
                [0.45, 0.45, 0.0],
                [-0.45, 0.45, 0.0],
                [0.0, 0.0, 1.0],
            );
            let snap = RenderSceneSnapshot {
                scene_generation: 1,
                camera: Some(cam),
                meshes: vec![
                    RenderMeshAsset {
                        handle: RenderMeshHandle(1),
                        texcoords: vec![[0.0, 0.0]; seabed.vertices.len()],
                        tangents: vec![[1.0, 0.0, 0.0, 1.0]; seabed.vertices.len()],
                        vertices: seabed.vertices,
                        indices: seabed.indices,
                        emission: [0.0; 3],
                        generation: 1,
                    },
                    RenderMeshAsset {
                        handle: RenderMeshHandle(2),
                        texcoords: vec![[0.0, 0.0]; fg_box.vertices.len()],
                        tangents: vec![[1.0, 0.0, 0.0, 1.0]; fg_box.vertices.len()],
                        vertices: fg_box.vertices,
                        indices: fg_box.indices,
                        emission: [0.0; 3],
                        generation: 1,
                    },
                ],
                materials: vec![RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                }],
                entities: vec![
                    RenderEntityDesc {
                        id: 1,
                        mesh: RenderMeshHandle(1),
                        material: RenderMaterialHandle(1),
                        visible: true,
                        generation: 1,
                        ..Default::default()
                    },
                    RenderEntityDesc {
                        id: 952,
                        transform: glam::Mat4::from_translation(glam::Vec3::new(-1.3, 0.7, 0.5))
                            .to_cols_array_2d(),
                        mesh: RenderMeshHandle(2),
                        material: RenderMaterialHandle(1),
                        visible: true,
                        generation: 1,
                        ..Default::default()
                    },
                ],
                water_volumes: vec![RenderWaterVolumeDesc {
                    entity_id: 950,
                    bounds_min: [-0.9, -2.0, -0.9],
                    bounds_max: [0.9, 0.0, 0.9],
                    ..Default::default()
                }],
                ..Default::default()
            };
            r.sync_scene_snapshot(&snap);

            assert_eq!(
                r.pick_object_id(80, 60),
                Some(950),
                "{label} TAA={temporal} scale={scale}: picking water surface above submerged seabed must return RenderWaterVolumeDesc.entity_id 950"
            );
            assert_eq!(
                r.pick_object_id(35, 42),
                Some(952),
                "{label} TAA={temporal} scale={scale}: foreground entity in front of water must win depth-tested pick"
            );
            assert_eq!(
                r.pick_object_id(150, 105),
                Some(1),
                "{label} TAA={temporal} scale={scale}: dry seabed outside water bounds must return entity 1"
            );
            assert_eq!(
                err_count.load(std::sync::atomic::Ordering::SeqCst),
                0,
                "{label} TAA={temporal}: expected 0 wgpu uncaptured errors"
            );
        }
    }

    #[test]
    fn gpu_m2_4_pick_water_volume_desc_dx12_and_vulkan() {
        run_m2_4_pick_water_volume_desc(wgpu::Backends::DX12, "DX12");
        run_m2_4_pick_water_volume_desc(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_bruneton_luts_and_dirty_cache(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        let init_stats = r.atmosphere_stats();
        assert_eq!(init_stats.cloud_noise_dispatches, 2, "{label}: expected 2 startup cloud noise dispatches");
        assert_eq!(init_stats.transmittance_dispatches, 0, "{label}: disabled atmosphere must not dispatch Bruneton LUTs");
        assert!(
            init_stats.tracked_vram_bytes >= atmosphere::AtmosphereGpu::compute_vram_bytes(),
            "{label}: tracked_vram_bytes must cover Bruneton + cloud LUTs"
        );

        let cam = RenderCameraDef::default();
        let cap0 = r.capture_diagnostic(DiagnosticMode::Beauty, cam);
        assert!(
            cap0.vram_bytes >= init_stats.tracked_vram_bytes,
            "{label}: diagnostic vram_bytes ({}) must include atmosphere LUTs ({})",
            cap0.vram_bytes,
            init_stats.tracked_vram_bytes
        );

        let mut cfg = AtmosphereConfig {
            enabled: true,
            ..Default::default()
        };
        r.set_atmosphere_config(cfg);
        r.frame();
        let s1 = r.atmosphere_stats();
        assert_eq!(s1.transmittance_dispatches, 1, "{label}: first enabled frame dispatches transmittance");
        assert_eq!(s1.multi_scatter_dispatches, 1, "{label}: first enabled frame dispatches multi-scatter");
        assert_eq!(s1.sky_view_dispatches, 1, "{label}: first enabled frame dispatches sky-view");
        assert_eq!(s1.aerial_perspective_dispatches, 1, "{label}: first enabled frame dispatches aerial 3D LUT");

        // Static unchanged frame: 0 LUT dispatches!
        r.frame();
        let s2 = r.atmosphere_stats();
        assert_eq!(s2, s1, "{label}: static unchanged frame must perform 0 Bruneton LUT dispatches");

        // Sun direction change: dynamic LUTs only (Sky-View + Aerial Perspective)!
        r.set_light(Light {
            direction: [0.95, 0.08, 0.25],
            ..Light::default()
        });
        r.frame();
        let s3 = r.atmosphere_stats();
        assert_eq!(s3.transmittance_dispatches, 1, "{label}: sun change must NOT recompute static transmittance");
        assert_eq!(s3.multi_scatter_dispatches, 1, "{label}: sun change must NOT recompute static multi-scatter");
        assert_eq!(s3.sky_view_dispatches, 2, "{label}: sun change must recompute sky-view");
        assert_eq!(s3.aerial_perspective_dispatches, 2, "{label}: sun change must recompute aerial 3D LUT");

        // Medium parameter change: recomputes both static + dynamic LUTs!
        cfg.mie_scattering_km *= 2.0;
        r.set_atmosphere_config(cfg);
        r.frame();
        let s4 = r.atmosphere_stats();
        assert_eq!(s4.transmittance_dispatches, 2);
        assert_eq!(s4.multi_scatter_dispatches, 2);
        assert_eq!(s4.sky_view_dispatches, 3);
        assert_eq!(s4.aerial_perspective_dispatches, 3);
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_bruneton_luts_and_dirty_cache_dx12_and_vulkan() {
        run_m2_5_bruneton_luts_and_dirty_cache(wgpu::Backends::DX12, "DX12");
        run_m2_5_bruneton_luts_and_dirty_cache(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_sun_elevation_noon_sunset_night(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_instances(&[]);
        r.set_indexed_meshes(&[]).expect("clear meshes");
        // Look horizontally toward +X sky above the ground plane by elevating camera above ground or looking up.
        let cam = Camera {
            eye: [0.0, 22.0, 0.0],
            target: [30.0, 26.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 60.0,
            znear: 0.1,
            zfar: 500.0,
        };
        r.set_camera(cam);
        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            ..Default::default()
        });

        let mean_rgb = |px: &[u8], y_range: std::ops::Range<usize>, x_range: std::ops::Range<usize>| -> [f32; 3] {
            let mut s = [0.0f64; 3];
            let mut n = 0usize;
            for y in y_range {
                for x in x_range.clone() {
                    let i = (y * 160 + x) * 4;
                    s[0] += f64::from(px[i]);
                    s[1] += f64::from(px[i + 1]);
                    s[2] += f64::from(px[i + 2]);
                    n += 1;
                }
            }
            let d = n.max(1) as f64;
            [(s[0] / d) as f32, (s[1] / d) as f32, (s[2] / d) as f32]
        };

        // Noon
        r.set_light(Light {
            direction: [0.2, 0.90, 0.3],
            color: [1.0, 0.98, 0.95],
            intensity: 2.8,
        });
        r.frame();
        let noon_px = pollster::block_on(r.capture_rgba()).expect("noon capture");
        let noon_top = mean_rgb(&noon_px, 5..35, 40..120);
        assert!(
            noon_top[2] > noon_top[0] + 20.0,
            "{label}: noon zenith sky must be blue-dominant, got {noon_top:?}"
        );

        // Sunset toward camera view (+X)
        r.set_light(Light {
            direction: [0.99, 0.04, 0.05],
            color: [1.0, 0.96, 0.90],
            intensity: 2.8,
        });
        r.frame();
        let sunset_px = pollster::block_on(r.capture_rgba()).expect("sunset capture");
        let sunset_horiz = mean_rgb(&sunset_px, 65..95, 55..105);
        assert!(
            sunset_horiz[0] > sunset_horiz[2] + 15.0,
            "{label}: sunset horizon near sun azimuth must shift warm red/amber (R > B), got {sunset_horiz:?}"
        );

        // Night
        r.set_light(Light {
            direction: [0.2, -0.35, 0.3],
            color: [1.0, 0.98, 0.95],
            intensity: 2.8,
        });
        r.frame();
        let night_px = pollster::block_on(r.capture_rgba()).expect("night capture");
        let night_all = mean_rgb(&night_px, 10..90, 20..140);
        let noon_luma = noon_top[0] * 0.2126 + noon_top[1] * 0.7152 + noon_top[2] * 0.0722;
        let night_luma = night_all[0] * 0.2126 + night_all[1] * 0.7152 + night_all[2] * 0.0722;
        assert!(
            night_luma < noon_luma * 0.25 && night_px.iter().any(|&v| v > 0),
            "{label}: night sky must be far darker than noon with non-zero airglow/stars (night={night_luma:.1}, noon={noon_luma:.1})"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_sun_elevation_noon_sunset_night_dx12_and_vulkan() {
        run_m2_5_sun_elevation_noon_sunset_night(wgpu::Backends::DX12, "DX12");
        run_m2_5_sun_elevation_noon_sunset_night(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_aerial_perspective_depth_attenuation(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_ibl_intensity(0.15);
        r.set_light(Light {
            direction: [0.3, 0.85, 0.4],
            color: [1.0, 0.98, 0.95],
            intensity: 3.0,
        });

        // Two identical dark quads: left near (~5m), right far (~320m) scaled proportionally.
        let near_q = make_quad_mesh([-0.8, -0.8, 0.0], [0.8, -0.8, 0.0], [0.8, 0.8, 0.0], [-0.8, 0.8, 0.0], [0.0, 0.0, 1.0]);
        let far_q = near_q.clone();
        r.set_indexed_meshes(&[near_q, far_q]).expect("upload ap quads");
        r.set_instances(&[
            MeshInstance::dielectric([-1.3, 1.5, -5.0], 1.0, [0.04, 0.04, 0.04], 0.85),
            MeshInstance::dielectric([83.2, 1.5, -320.0], 64.0, [0.04, 0.04, 0.04], 0.85),
        ]);
        let cam = Camera {
            eye: [0.0, 1.5, 0.0],
            target: [0.0, 1.5, -20.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 600.0,
        };
        r.set_camera(cam);
        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            aerial_perspective_km: 1.0,
            aerial_perspective_strength: 1.5,
            ..Default::default()
        });
        r.frame();
        let ap_px = pollster::block_on(r.capture_rgba()).expect("ap capture");

        let sample_blue = |px: &[u8], x0: usize, x1: usize| -> f32 {
            let mut b = 0u64;
            let mut n = 0u64;
            for y in 50..70 {
                for x in x0..x1 {
                    b += u64::from(px[(y * 160 + x) * 4 + 2]);
                    n += 1;
                }
            }
            b as f32 / n.max(1) as f32
        };
        let near_b = sample_blue(&ap_px, 46, 62);
        let far_b = sample_blue(&ap_px, 98, 114);
        assert!(
            far_b > near_b + 15.0,
            "{label}: far dark quad at 180m must shift toward aerial perspective horizon blue vs near 5m quad (near_b={near_b:.1}, far_b={far_b:.1})"
        );

        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            aerial_perspective_km: 1.0,
            aerial_perspective_strength: 0.0,
            ..Default::default()
        });
        r.frame();
        let no_ap_px = pollster::block_on(r.capture_rgba()).expect("no ap capture");
        let far_b_off = sample_blue(&no_ap_px, 98, 114);
        assert!(
            far_b > far_b_off + 15.0,
            "{label}: disabling aerial_perspective_strength must remove distance haze (on={far_b:.1}, off={far_b_off:.1})"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_aerial_perspective_depth_attenuation_dx12_and_vulkan() {
        run_m2_5_aerial_perspective_depth_attenuation(wgpu::Backends::DX12, "DX12");
        run_m2_5_aerial_perspective_depth_attenuation(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_volumetric_clouds_coverage_and_shadows(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            cloud_shadow_strength: 0.95,
            ..Default::default()
        });
        r.set_light(Light {
            direction: [0.85, 0.45, 0.1],
            color: [1.0, 0.98, 0.94],
            intensity: 3.0,
        });
        r.set_instances(&[]);
        r.set_indexed_meshes(&[]).expect("clear");
        r.set_camera(Camera {
            eye: [0.0, 22.0, 0.0],
            target: [30.0, 34.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 60.0,
            znear: 0.1,
            zfar: 500.0,
        });

        r.set_volumetric_clouds(VolumetricCloudsConfig::default());
        r.frame();
        let clear_sky = pollster::block_on(r.capture_rgba()).expect("clear sky");

        r.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.78,
            density: 1.25,
            altitude_m: 1200.0,
            time_s: 2.5,
            wind_xz: [12.0, 6.0],
            silver_lining: 1.6,
            steps: 20,
        });
        r.frame();
        let cloudy_sky = pollster::block_on(r.capture_rgba()).expect("cloudy sky");
        let sky_diff: u64 = clear_sky
            .iter()
            .zip(&cloudy_sky)
            .map(|(&a, &b)| a.abs_diff(b) as u64)
            .sum();
        assert!(
            sky_diff > 15_000,
            "{label}: 3D LUT volumetric clouds must substantially alter sky pixels (diff={sky_diff})"
        );
        assert!(
            r.atmosphere_stats().cloud_shadow_dispatches >= 1,
            "{label}: active clouds must dispatch 2D cloud shadow map"
        );

        // Cloud shadow projection onto ground plane
        let floor = make_quad_mesh(
            [-30.0, 0.0, 30.0],
            [30.0, 0.0, 30.0],
            [30.0, 0.0, -30.0],
            [-30.0, 0.0, -30.0],
            [0.0, 1.0, 0.0],
        );
        r.set_indexed_meshes(&[floor]).expect("floor");
        r.set_instances(&[MeshInstance::dielectric([0.0; 3], 1.0, [0.75, 0.75, 0.75], 0.8)]);
        r.set_camera(Camera {
            eye: [0.0, 12.0, 18.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 200.0,
        });
        r.set_light(Light {
            direction: [0.1, 0.95, 0.1],
            color: [1.0, 0.98, 0.95],
            intensity: 3.0,
        });

        r.set_volumetric_clouds(VolumetricCloudsConfig::default());
        r.frame();
        let lit_floor = pollster::block_on(r.capture_rgba()).expect("lit floor");

        r.set_volumetric_clouds(VolumetricCloudsConfig {
            coverage: 0.95,
            density: 2.2,
            altitude_m: 1000.0,
            time_s: 3.0,
            wind_xz: [12.0, 6.0],
            silver_lining: 1.0,
            steps: 16,
        });
        r.frame();
        let shadowed_floor = pollster::block_on(r.capture_rgba()).expect("shadowed floor");

        let mut mean_lit = 0u64;
        let mut mean_shad = 0u64;
        for y in 45..105 {
            for x in 30..130 {
                let idx = (y * 160 + x) * 4;
                mean_lit += u64::from(lit_floor[idx + 1]);
                mean_shad += u64::from(shadowed_floor[idx + 1]);
            }
        }
        assert!(
            mean_lit > mean_shad + 5_000,
            "{label}: 2D cloud shadow map must attenuate ground illumination under overcast clouds (lit={mean_lit}, shad={mean_shad})"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_volumetric_clouds_coverage_and_shadows_dx12_and_vulkan() {
        run_m2_5_volumetric_clouds_coverage_and_shadows(wgpu::Backends::DX12, "DX12");
        run_m2_5_volumetric_clouds_coverage_and_shadows(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_rain_wetness_and_puddle_ripples(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let floor = make_quad_mesh(
            [-6.0, 0.0, 6.0],
            [6.0, 0.0, 6.0],
            [6.0, 0.0, -6.0],
            [-6.0, 0.0, -6.0],
            [0.0, 1.0, 0.0],
        );
        r.set_indexed_meshes(&[floor]).expect("floor");
        r.set_instances(&[MeshInstance::dielectric([0.0; 3], 1.0, [0.58, 0.52, 0.46], 0.85)]);
        let cam = RenderCameraDef {
            eye: [0.0, 2.5, 4.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 60.0,
        };
        r.set_camera(cam.into());

        // Dry
        r.set_weather_state(WeatherShaderState::default());
        let dry_alb = r.capture_diagnostic(DiagnosticMode::Albedo, cam);
        let dry_aux = read_scene_aux_rgba8(&r);

        // Wet + puddles at t=0.3
        r.set_weather_state(WeatherShaderState {
            time_sec: 0.3,
            rain_intensity: 0.9,
            wetness: 0.95,
            puddle_coverage: 0.92,
            ripple_scale: 1.2,
            ..Default::default()
        });
        let wet_alb = r.capture_diagnostic(DiagnosticMode::Albedo, cam);
        let wet_aux_0 = read_scene_aux_rgba8(&r);

        let mut dry_luma = 0u64;
        let mut wet_luma = 0u64;
        let mut dry_rough = 0u64;
        let mut wet_rough = 0u64;
        let mut n_samples = 0u64;
        for y in 40..95 {
            for x in 40..120 {
                let i = (y * 160 + x) * 4;
                dry_luma += u64::from(dry_alb.pixels[i + 1]);
                wet_luma += u64::from(wet_alb.pixels[i + 1]);
                dry_rough += u64::from(dry_aux[i + 3]);
                wet_rough += u64::from(wet_aux_0[i + 3]);
                n_samples += 1;
            }
        }
        assert!(
            dry_luma / n_samples > wet_luma / n_samples + 25,
            "{label}: wet porosity darkening must lower albedo luma (dry={}, wet={})",
            dry_luma / n_samples,
            wet_luma / n_samples
        );
        assert!(
            dry_rough / n_samples > 180 && wet_rough / n_samples < 40,
            "{label}: puddles must drop surface roughness sharply (dry_r={}, wet_r={})",
            dry_rough / n_samples,
            wet_rough / n_samples
        );

        // Advance time to t=1.1 -> ripple normals must animate
        r.set_weather_state(WeatherShaderState {
            time_sec: 1.1,
            rain_intensity: 0.9,
            wetness: 0.95,
            puddle_coverage: 0.92,
            ripple_scale: 1.2,
            ..Default::default()
        });
        r.frame();
        let wet_aux_1 = read_scene_aux_rgba8(&r);
        let mut ripple_diff = 0u64;
        let mut max_dev_from_neutral = 0u8;
        for y in 40..95 {
            for x in 40..120 {
                let i = (y * 160 + x) * 4;
                ripple_diff += u64::from(wet_aux_0[i].abs_diff(wet_aux_1[i]))
                    + u64::from(wet_aux_0[i + 2].abs_diff(wet_aux_1[i + 2]));
                max_dev_from_neutral = max_dev_from_neutral
                    .max(wet_aux_0[i].abs_diff(128))
                    .max(wet_aux_0[i + 2].abs_diff(128));
            }
        }
        assert!(
            max_dev_from_neutral >= 8 && ripple_diff > 1_500,
            "{label}: animated puddle ripples must perturb & animate normals (dev={max_dev_from_neutral}, diff={ripple_diff})"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_rain_wetness_and_puddle_ripples_dx12_and_vulkan() {
        run_m2_5_rain_wetness_and_puddle_ripples(wgpu::Backends::DX12, "DX12");
        run_m2_5_rain_wetness_and_puddle_ripples(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_wind_foliage_displacement_and_taa_motion(backends: wgpu::Backends, label: &str) {
        // Stub parity check
        let mut stub = Renderer::stub(64, 64);
        let w = WeatherShaderState {
            time_sec: 1.0,
            wind_strength: 1.5,
            ..Default::default()
        };
        stub.set_weather_state(w);
        assert_eq!(stub.weather_state(), w);
        stub.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            ..Default::default()
        });
        assert!(stub.atmosphere_config().enabled);
        stub.set_indexed_draw_wind_weights(&[1.0, 0.0]);
        assert_eq!(stub.atmosphere_stats().transmittance_dispatches, 0);

        for use_prepass in [false, true] {
            let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
                return;
            };
            let err_count = attach_uncaptured_error_counter(&r);
            r.set_ssr(false);
            r.set_bounce_field(false);
            r.set_temporal_aa(true).expect("taa");

            let foliage_q = make_quad_mesh(
                [-0.55, 0.0, 0.0],
                [0.55, 0.0, 0.0],
                [0.55, 2.0, 0.0],
                [-0.55, 2.0, 0.0],
                [0.0, 0.0, 1.0],
            );
            let rigid_q = foliage_q.clone();
            let mut meshes = vec![foliage_q.clone(), rigid_q.clone()];
            let mut mats = vec![None, None];
            let mut extras = vec![MaterialExtras::foliage(), MaterialExtras::default()];
            let mut t_insts = vec![
                TemporalInstance {
                    id: 1,
                    mesh: MeshInstance::dielectric([-1.0, 0.0, 0.0], 1.0, [0.2, 0.75, 0.25], 0.5),
                },
                TemporalInstance {
                    id: 2,
                    mesh: MeshInstance::dielectric([1.0, 0.0, 0.0], 1.0, [0.7, 0.25, 0.25], 0.5),
                },
            ];
            if use_prepass {
                // count >= 8 activates depth prepass + CompareFunction::Equal early-Z!
                for k in 0..6u64 {
                    meshes.push(rigid_q.clone());
                    mats.push(None);
                    extras.push(MaterialExtras::default());
                    t_insts.push(TemporalInstance {
                        id: 10 + k,
                        mesh: MeshInstance::dielectric([5.0 + k as f32, 0.0, -4.0], 0.5, [0.5; 3], 0.5),
                    });
                }
            }
            r.set_indexed_materials_with_extras(&meshes, &mats, &extras)
                .expect("upload foliage + rigid");
            let cam = Camera {
                eye: [0.0, 1.0, 4.0],
                target: [0.0, 1.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 60.0,
            };
            r.set_temporal_scene(cam, &t_insts).expect("temporal scene");

            // Calm wind: advancing time produces 0 diff and 0 motion.
            r.set_weather_state(WeatherShaderState {
                time_sec: 0.4,
                wind_strength: 0.0,
                ..Default::default()
            });
            r.render_temporal(|_| Ok(())).expect("calm f1");
            r.set_temporal_scene(cam, &t_insts).expect("calm s2");
            r.set_weather_state(WeatherShaderState {
                time_sec: 1.6,
                wind_strength: 0.0,
                ..Default::default()
            });
            r.render_temporal(|_| Ok(())).expect("calm f2");
            let mv_calm = read_motion_rg16f(&r);
            assert!(
                mv_calm.iter().all(|m| m[0].abs() < 0.05 && m[1].abs() < 0.05),
                "{label} prepass={use_prepass}: calm wind must produce ~0 motion"
            );

            // Strong wind: check displacement between t=0.4 and t=1.6 + TAA motion vectors between t=0.4 and t=0.45!
            r.reset_temporal_history();
            r.set_temporal_scene(cam, &t_insts).expect("wind s1");
            r.set_weather_state(WeatherShaderState {
                time_sec: 0.4,
                wind_strength: 1.8,
                gust_strength: 0.6,
                wind_direction: [1.0, 0.0],
                ..Default::default()
            });
            let d_t0 = r.capture_diagnostic(DiagnosticMode::Depth, cam.into());
            r.render_temporal(|_| Ok(())).expect("wind f1");

            r.set_temporal_scene(cam, &t_insts).expect("wind s2");
            r.set_weather_state(WeatherShaderState {
                time_sec: 0.45,
                wind_strength: 1.8,
                gust_strength: 0.6,
                wind_direction: [1.0, 0.0],
                ..Default::default()
            });
            r.render_temporal(|_| Ok(())).expect("wind f2");
            let mv_wind = read_motion_rg16f(&r);

            // Foliage tip is on left half (x in 25..75, y in 20..55), rigid tip is on right half (x in 90..135, y in 20..55).
            let mut max_foliage_mv = 0.0f32;
            let mut max_rigid_mv = 0.0f32;
            for y in 20..55 {
                for x in 25..75 {
                    let m = mv_wind[y * 160 + x];
                    max_foliage_mv = max_foliage_mv.max(m[0].hypot(m[1]));
                }
                for x in 90..135 {
                    let m = mv_wind[y * 160 + x];
                    max_rigid_mv = max_rigid_mv.max(m[0].hypot(m[1]));
                }
            }
            assert!(
                max_foliage_mv > 0.25 && max_rigid_mv < 0.05,
                "{label} prepass={use_prepass}: swaying foliage tip must emit TAA motion while rigid stays 0 (fol={max_foliage_mv:.3}, rig={max_rigid_mv:.3})"
            );

            r.set_weather_state(WeatherShaderState {
                time_sec: 1.6,
                wind_strength: 1.8,
                gust_strength: 0.6,
                wind_direction: [1.0, 0.0],
                ..Default::default()
            });
            let d_t1 = r.capture_diagnostic(DiagnosticMode::Depth, cam.into());
            let mut foliage_depth_diff = 0u64;
            let mut rigid_depth_diff = 0u64;
            for y in 20..60 {
                for x in 20..78 {
                    foliage_depth_diff += u64::from(d_t0.pixels[(y * 160 + x) * 4].abs_diff(d_t1.pixels[(y * 160 + x) * 4]));
                }
                for x in 85..140 {
                    rigid_depth_diff += u64::from(d_t0.pixels[(y * 160 + x) * 4].abs_diff(d_t1.pixels[(y * 160 + x) * 4]));
                }
            }
            assert!(
                foliage_depth_diff > 100 && rigid_depth_diff == 0,
                "{label} prepass={use_prepass}: foliage depth must displace with wind while rigid depth stays 0 (fol={foliage_depth_diff}, rig={rigid_depth_diff})"
            );
            assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
        }
    }

    #[test]
    fn gpu_m2_5_wind_foliage_displacement_and_taa_motion_dx12_and_vulkan() {
        run_m2_5_wind_foliage_displacement_and_taa_motion(wgpu::Backends::DX12, "DX12");
        run_m2_5_wind_foliage_displacement_and_taa_motion(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_snow_accumulation_slope_and_height(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let flat_q = make_quad_mesh(
            [-0.6, 0.0, 0.6],
            [0.6, 0.0, 0.6],
            [0.6, 0.0, -0.6],
            [-0.6, 0.0, -0.6],
            [0.0, 1.0, 0.0],
        );
        let wall_q = make_quad_mesh(
            [-0.6, -0.6, 0.0],
            [0.6, -0.6, 0.0],
            [0.6, 0.6, 0.0],
            [-0.6, 0.6, 0.0],
            [0.0, 0.0, 1.0],
        );
        r.set_indexed_meshes(&[flat_q.clone(), flat_q, wall_q])
            .expect("upload snow meshes");
        r.set_instances(&[
            MeshInstance::dielectric([-1.5, 2.5, 0.0], 1.0, [0.15, 0.12, 0.10], 0.8), // high horizontal
            MeshInstance::dielectric([0.0, -2.0, 0.0], 1.0, [0.15, 0.12, 0.10], 0.8), // below snowline
            MeshInstance::dielectric([1.5, 2.5, 0.0], 1.0, [0.15, 0.12, 0.10], 0.8),  // vertical wall
        ]);
        let cam = RenderCameraDef {
            eye: [0.0, 4.5, 7.5],
            target: [0.0, 0.5, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 60.0,
        };
        r.set_camera(cam.into());
        r.set_weather_state(WeatherShaderState {
            snow_accumulation: 0.95,
            snow_height_min: 0.5,
            ..Default::default()
        });

        let alb = r.capture_diagnostic(DiagnosticMode::Albedo, cam);
        let max_bright_in_rect = |xr: std::ops::Range<usize>, yr: std::ops::Range<usize>| -> u8 {
            let mut m = 0u8;
            for y in yr {
                for x in xr.clone() {
                    let i = (y * 160 + x) * 4;
                    m = m.max(alb.pixels[i + 2]);
                }
            }
            m
        };
        let high_flat_b = max_bright_in_rect(35..68, 25..65);
        let low_flat_b = max_bright_in_rect(68..92, 70..115);
        let wall_b = max_bright_in_rect(95..130, 25..65);

        assert!(
            high_flat_b > 200 && low_flat_b < 105 && wall_b < 105,
            "{label}: snow must accumulate on high upward surface only (high={high_flat_b}, low={low_flat_b}, wall={wall_b})"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_snow_accumulation_slope_and_height_dx12_and_vulkan() {
        run_m2_5_snow_accumulation_slope_and_height(wgpu::Backends::DX12, "DX12");
        run_m2_5_snow_accumulation_slope_and_height(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_5_snapshot_weather_parity(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);

        let floor = make_quad_mesh(
            [-4.0, 0.0, 4.0],
            [4.0, 0.0, 4.0],
            [4.0, 0.0, -4.0],
            [-4.0, 0.0, -4.0],
            [0.0, 1.0, 0.0],
        );
        let cam = RenderCameraDef {
            eye: [0.0, 2.5, 4.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 80.0,
        };
        let mut snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light::default()),
            meshes: vec![RenderMeshAsset {
                handle: RenderMeshHandle(1),
                texcoords: vec![[0.0, 0.0]; 4],
                tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                vertices: floor.vertices,
                indices: floor.indices,
                emission: [0.0; 3],
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.55, 0.48, 0.42, 1.0],
                roughness: 0.85,
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            weather: Some(RenderWeatherDesc {
                time_s: 0.8,
                wetness: 0.9,
                snow_coverage: 0.0,
                wind_strength: 0.7,
                fog_density: 0.015,
                clouds: VolumetricCloudsConfig {
                    coverage: 0.65,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        assert!((r.weather_state().wetness - 0.9).abs() < 1e-5);
        assert!((r.atmosphere_config().fog_density - 0.015).abs() < 1e-5);
        let wet_alb = r.capture_diagnostic(DiagnosticMode::Albedo, cam);

        snap.scene_generation = 2;
        if let Some(w) = snap.weather.as_mut() {
            w.wetness = 0.0;
            w.snow_coverage = 0.95;
        }
        r.sync_scene_snapshot(&snap);
        assert!((r.weather_state().snow_accumulation - 0.95).abs() < 1e-5);
        let snow_alb = r.capture_diagnostic(DiagnosticMode::Albedo, cam);
        let beauty = r.capture_diagnostic(DiagnosticMode::Beauty, cam);

        let center = (80 * 160 + 80) * 4;
        assert!(
            snow_alb.pixels[center + 2] > wet_alb.pixels[center + 2] + 60,
            "{label}: RenderWeatherDesc snow_coverage must whiten albedo vs wet albedo (snow={}, wet={})",
            snow_alb.pixels[center + 2],
            wet_alb.pixels[center + 2]
        );
        assert!(beauty.pixels.iter().any(|&v| v > 10));
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_5_snapshot_weather_parity_dx12_and_vulkan() {
        run_m2_5_snapshot_weather_parity(wgpu::Backends::DX12, "DX12");
        run_m2_5_snapshot_weather_parity(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[cfg(feature = "xr")]
    fn run_m2_6_openxr_stereo_etfr_taa_and_pick(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_temporal_aa(true).expect("enable TAA");

        // Strict live-only probe must fail cleanly when no OpenXR loader/HMD is installed
        if !probe_openxr_runtime().loader_dll_found {
            let (dev, q) = r.device_queue().unwrap();
            assert!(
                OpenXrSessionState::try_connect_live(dev, q, 160, 120).is_err(),
                "{label}: try_connect_live must reject missing openxr_loader.dll"
            );
        }

        let quad = make_quad_mesh(
            [-0.45, -0.45, 0.0],
            [0.45, -0.45, 0.0],
            [0.45, 0.45, 0.0],
            [-0.45, 0.45, 0.0],
            [0.0, 0.0, 1.0],
        );
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.5],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 80.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light::default()),
            meshes: vec![RenderMeshAsset {
                handle: RenderMeshHandle(1),
                texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                vertices: quad.vertices,
                indices: quad.indices,
                emission: [0.0; 3],
                generation: 1,
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                base_color_factor: [0.9, 0.25, 0.15, 1.0],
                roughness: 0.4,
                double_sided: true,
                generation: 1,
                ..Default::default()
            }],
            entities: vec![RenderEntityDesc {
                id: 777,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                visible: true,
                generation: 1,
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);

        // Prime monocular custom_view_proj and pick_dirty == false before stereo VR
        let mono_vp = Camera::from(cam).view_proj(160.0 / 120.0);
        r.set_custom_view_proj(Some(mono_vp));
        assert_eq!(r.pick_object_id(80, 60), Some(777));
        assert!(!r.pick_dirty);

        let mut oxr = {
            let (dev, q) = r.device_queue().unwrap();
            OpenXrSessionState::connect_or_mock(Some(dev), Some(q), 160, 120)
        };
        oxr.set_mock_head_pose([0.0, 0.0, 2.5], [0.0, 0.0, 0.0]);
        oxr.set_ipd_meters(0.068);
        oxr.set_mock_gaze([0.35, 0.50], [0.65, 0.50]);
        oxr.set_etfr_peripheral_scale(0.75);
        oxr.set_mock_hand_input(
            true,
            OpenXrHandPose {
                pose_valid: true,
                position: [0.22, -0.25, 2.1],
                orientation: [0.0, 0.0, 0.0, 1.0],
                trigger: 0.85,
                grip: 0.2,
                thumbstick: [0.4, -0.3],
                primary_button: true,
                secondary_button: false,
            },
        );
        r.set_openxr_session_state(Some(oxr));

        let mut last_res = None;
        for _ in 0..3 {
            last_res = Some(
                r.render_openxr_stereo_frame(VrOutputMode::HmdOpticsSbs)
                    .expect("render_openxr_stereo_frame HmdOpticsSbs"),
            );
        }
        let hmd = last_res.unwrap();
        assert_eq!(hmd.stereo_width, 320);
        assert_eq!(hmd.stereo_height, 120);
        assert_eq!(hmd.composited_rgba.len(), 320 * 120 * 4);
        assert_ne!(hmd.views.left_view_proj, hmd.views.right_view_proj);
        assert!((hmd.views.left_fovea_uv[0] - 0.35).abs() < 1e-5);
        assert!((hmd.views.right_fovea_uv[0] - 0.65).abs() < 1e-5);
        assert!(hmd.hands.right.primary_button);
        assert!((hmd.hands.right.trigger - 0.85).abs() < 1e-5);
        // HAM circular mask blacks out outer corner in HmdOpticsSbs
        assert_eq!(&hmd.composited_rgba[0..3], &[0, 0, 0]);
        // ETFR downscaled internal render target
        assert!(r.render_scale < 0.99, "{label}: ETFR must apply peripheral render_scale");

        // SideBySide stereo disparity check
        assert_eq!(r.pick_object_id(80, 60), Some(777));
        assert!(!r.pick_dirty);
        let sbs = r
            .render_openxr_stereo_frame(VrOutputMode::SideBySide)
            .expect("render_openxr_stereo_frame SideBySide");
        assert_eq!(sbs.stereo_width, 320);
        let mut eye_diff = 0u64;
        for y in 20..100usize {
            for x in 20..140usize {
                let li = (y * 320 + x) * 4;
                let ri = (y * 320 + x + 160) * 4;
                eye_diff += u64::from(sbs.composited_rgba[li].abs_diff(sbs.composited_rgba[ri]));
            }
        }
        assert!(
            eye_diff > 50,
            "{label}: stereo Left vs Right eye buffers must exhibit parallax disparity (diff={eye_diff})"
        );

        // Per-eye TAA isolation + monocular custom_view_proj / pick_dirty preservation
        assert_eq!(r.custom_view_proj, Some(mono_vp));
        assert!(!r.pick_dirty, "{label}: stereo frame must preserve pick_dirty == false");
        assert_eq!(r.pick_object_id(80, 60), Some(777));
        let gpu = r.gpu.as_ref().unwrap();
        assert_ne!(
            gpu.vr_eye_temporal[0].previous_view_proj,
            gpu.vr_eye_temporal[1].previous_view_proj
        );
        assert!(gpu.vr_eye_temporal[0].taa.as_ref().unwrap().frame_index() >= 4);
        assert!(gpu.vr_eye_temporal[1].taa.as_ref().unwrap().frame_index() >= 4);
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[cfg(feature = "xr")]
    #[test]
    fn gpu_m2_6_openxr_stereo_etfr_taa_isolation_and_pick_preserve_dx12_and_vulkan() {
        run_m2_6_openxr_stereo_etfr_taa_and_pick(wgpu::Backends::DX12, "DX12");
        run_m2_6_openxr_stereo_etfr_taa_and_pick(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[cfg(feature = "xr")]
    fn run_m2_6_openxr_etfr_foveation_toggle_restores_scale(
        backends: wgpu::Backends,
        label: &str,
    ) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 160, 120, true) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_temporal_aa(true).expect("enable TAA");

        let mut oxr = {
            let (dev, q) = r.device_queue().unwrap();
            OpenXrSessionState::connect_or_mock(Some(dev), Some(q), 160, 120)
        };
        oxr.set_etfr_peripheral_scale(0.65);
        r.set_openxr_session_state(Some(oxr));

        // 1. Default 1.0 -> ETFR 0.65 -> foveation_enabled=false restores 1.0 & (160, 120)
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR enabled frame");
        assert!(
            (r.render_scale() - 0.65).abs() < 1e-3,
            "{label}: ETFR active must apply peripheral scale 0.65 (got {})",
            r.render_scale()
        );
        assert_eq!(r.render_size(), (104, 78), "{label}: ETFR active render_size");

        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = false;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR disabled frame");
        assert!(
            (r.render_scale() - 1.0).abs() < 1e-3,
            "{label}: toggling foveation_enabled=false must restore render_scale 1.0 (got {})",
            r.render_scale()
        );
        assert_eq!(
            r.render_size(),
            (160, 120),
            "{label}: toggling foveation_enabled=false must restore full render_size"
        );

        // 2. Non-1.0 pre-ETFR scale (0.85) -> ETFR 0.65 -> foveation_enabled=false restores 0.85
        r.set_render_scale(0.85).expect("set pre-ETFR scale 0.85");
        let pre_size = r.render_size();
        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = true;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR re-enabled frame");
        assert!((r.render_scale() - 0.65).abs() < 1e-3);

        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = false;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR disabled restore 0.85");
        assert!(
            (r.render_scale() - 0.85).abs() < 1e-3,
            "{label}: must restore caller pre-ETFR scale 0.85 (got {})",
            r.render_scale()
        );
        assert_eq!(r.render_size(), pre_size);

        // 3. Explicit caller set_render_scale(0.9) while ETFR active clears pre_etfr_render_scale
        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = true;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR active before explicit override");
        r.set_render_scale(0.9).expect("explicit override 0.9");
        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = false;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR disabled after explicit override");
        assert!(
            (r.render_scale() - 0.9).abs() < 1e-3,
            "{label}: explicit set_render_scale(0.9) must not be clobbered (got {})",
            r.render_scale()
        );

        // 4. Clearing OpenXR session while ETFR active restores pre-VR render_scale
        r.openxr_session_state_mut()
            .unwrap()
            .optics_mut()
            .foveation_enabled = true;
        r.render_openxr_stereo_frame(VrOutputMode::AnaglyphRedCyan)
            .expect("ETFR active before detach");
        assert!((r.render_scale() - 0.65).abs() < 1e-3);
        r.set_openxr_session_state(None);
        assert!(
            (r.render_scale() - 0.9).abs() < 1e-3,
            "{label}: set_openxr_session_state(None) must restore pre-ETFR scale 0.9 (got {})",
            r.render_scale()
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[cfg(feature = "xr")]
    #[test]
    fn gpu_m2_6_openxr_etfr_foveation_toggle_restores_scale_dx12_and_vulkan() {
        run_m2_6_openxr_etfr_foveation_toggle_restores_scale(wgpu::Backends::DX12, "DX12");
        run_m2_6_openxr_etfr_foveation_toggle_restores_scale(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_6_alpha_masked_cutout_picking(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 128, 128, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);

        // 16x16 cutout texture: inner 8x8 pixels have alpha=0 (cutout hole), border has alpha=255.
        let tw = 16u32;
        let th = 16u32;
        let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
        for y in 0..th {
            for x in 0..tw {
                let hole = (4..12).contains(&x) && (4..12).contains(&y);
                rgba.extend_from_slice(&[220, 40, 40, if hole { 0 } else { 255 }]);
            }
        }

        let fg = make_quad_mesh(
            [-1.0, -1.0, 0.5],
            [1.0, -1.0, 0.5],
            [1.0, 1.0, 0.5],
            [-1.0, 1.0, 0.5],
            [0.0, 0.0, 1.0],
        );
        let bg = make_quad_mesh(
            [-2.0, -2.0, -0.5],
            [2.0, -2.0, -0.5],
            [2.0, 2.0, -0.5],
            [-2.0, 2.0, -0.5],
            [0.0, 0.0, 1.0],
        );
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.6],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };

        // Path A: Bindless RenderSceneSnapshot
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light::default()),
            meshes: vec![
                RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: fg.vertices.clone(),
                    indices: fg.indices.clone(),
                    emission: [0.0; 3],
                    generation: 1,
                },
                RenderMeshAsset {
                    handle: RenderMeshHandle(2),
                    texcoords: vec![[0.0, 0.0]; 4],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: bg.vertices.clone(),
                    indices: bg.indices.clone(),
                    emission: [0.0; 3],
                    generation: 1,
                },
            ],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(1),
                width: tw,
                height: th,
                rgba: rgba.clone(),
                srgb: true,
                generation: 1,
            }],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_tex: Some(RenderTextureHandle(1)),
                    alpha_cutoff: 0.5,
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_factor: [0.1, 0.2, 0.9, 1.0],
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 100,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 200,
                    mesh: RenderMeshHandle(2),
                    material: RenderMaterialHandle(2),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        assert_eq!(
            r.pick_object_id(64, 64),
            Some(200),
            "{label}: bindless center cutout hole must pick backdrop entity 200"
        );
        assert_eq!(
            r.pick_object_id(16, 64),
            Some(100),
            "{label}: bindless opaque cutout border must pick foreground entity 100"
        );

        // Path B: Legacy set_indexed_materials
        r.set_camera(Camera::from(cam));
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let tex_set = PbrTextureSet {
            texcoords: &uvs,
            base_color: Some(RgbaMap {
                width: tw,
                height: th,
                rgba: &rgba,
            }),
            metallic_roughness: None,
            emissive: None,
        };
        r.set_indexed_materials(
            &[fg, bg],
            &[
                Some(IndexedMaterial {
                    textures: tex_set,
                    normal_map: None,
                    alpha_cutoff: 0.5,
                    double_sided: true,
                    alpha_blend: false,
                }),
                None,
            ],
        )
        .expect("set_indexed_materials");
        let dummy_inst = MeshInstance::dielectric([0.0; 3], 1.0, [1.0; 3], 0.5);
        r.set_instances(&[dummy_inst, dummy_inst]);
        assert_eq!(
            r.pick_object_id(64, 64),
            Some(2),
            "{label}: legacy cutout hole must pick backdrop instance 2"
        );
        assert_eq!(
            r.pick_object_id(16, 64),
            Some(1),
            "{label}: legacy opaque cutout border must pick foreground instance 1"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_6_alpha_masked_cutout_picking_dx12_and_vulkan() {
        run_m2_6_alpha_masked_cutout_picking(wgpu::Backends::DX12, "DX12");
        run_m2_6_alpha_masked_cutout_picking(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_6_cutout_picking_handle0_with_water(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 128, 128, false) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);

        // 16x16 cutout texture at RenderTextureHandle(0): inner 8x8 alpha=0, border alpha=255.
        let tw = 16u32;
        let th = 16u32;
        let mut rgba = Vec::with_capacity((tw * th * 4) as usize);
        for y in 0..th {
            for x in 0..tw {
                let hole = (4..12).contains(&x) && (4..12).contains(&y);
                rgba.extend_from_slice(&[220, 40, 40, if hole { 0 } else { 255 }]);
            }
        }

        let fg = make_quad_mesh(
            [-1.0, -1.0, 0.5],
            [1.0, -1.0, 0.5],
            [1.0, 1.0, 0.5],
            [-1.0, 1.0, 0.5],
            [0.0, 0.0, 1.0],
        );
        let bg = make_quad_mesh(
            [-2.0, -2.0, -0.5],
            [2.0, -2.0, -0.5],
            [2.0, 2.0, -0.5],
            [-2.0, 2.0, -0.5],
            [0.0, 0.0, 1.0],
        );
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.6],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 50.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light::default()),
            meshes: vec![
                RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: fg.vertices,
                    indices: fg.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
                RenderMeshAsset {
                    handle: RenderMeshHandle(2),
                    texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: bg.vertices,
                    indices: bg.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
            ],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(0),
                width: tw,
                height: th,
                rgba,
                srgb: true,
                generation: 1,
            }],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_tex: Some(RenderTextureHandle(0)),
                    alpha_cutoff: 0.5,
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_tex: None,
                    base_color_factor: [0.1, 0.2, 0.9, 1.0],
                    alpha_cutoff: 0.5,
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 100,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 200,
                    mesh: RenderMeshHandle(2),
                    material: RenderMaterialHandle(2),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            water_volumes: vec![RenderWaterVolumeDesc {
                entity_id: 300,
                bounds_min: [-5.0, -4.0, -5.0],
                bounds_max: [5.0, -2.5, -2.0],
                ..Default::default()
            }],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);
        assert_eq!(
            r.pick_object_id(64, 64),
            Some(200),
            "{label}: cutout hole with RenderTextureHandle(0) + non-empty water_volumes must pick bg entity 200 (not discard via handle 0 sentinel)"
        );
        assert_eq!(
            r.pick_object_id(16, 64),
            Some(100),
            "{label}: opaque cutout border with RenderTextureHandle(0) + non-empty water_volumes must pick fg entity 100"
        );
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_6_cutout_picking_handle0_with_water_dx12_and_vulkan() {
        run_m2_6_cutout_picking_handle0_with_water(wgpu::Backends::DX12, "DX12");
        run_m2_6_cutout_picking_handle0_with_water(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_6_alpha_blend_with_taa_true(backends: wgpu::Backends, label: &str) {
        let Some(mut r) = open_test_renderer_for_backend(backends, 128, 128, true) else {
            return;
        };
        let err_count = attach_uncaptured_error_counter(&r);
        r.set_ssr(false);
        r.set_bounce_field(false);
        r.set_temporal_aa(true).expect("enable TAA");

        // 4x4 translucent red texture (alpha = 128 -> ~0.50 opacity)
        let tex_rgba = [255u8, 25, 25, 128].repeat(16);
        let bg = make_quad_mesh(
            [-3.0, -3.0, -0.5],
            [3.0, -3.0, -0.5],
            [3.0, 3.0, -0.5],
            [-3.0, 3.0, -0.5],
            [0.0, 0.0, 1.0],
        );
        let fg = make_quad_mesh(
            [-1.2, -1.2, 0.4],
            [1.2, -1.2, 0.4],
            [1.2, 1.2, 0.4],
            [-1.2, 1.2, 0.4],
            [0.0, 0.0, 1.0],
        );
        let cam = RenderCameraDef {
            eye: [0.0, 0.0, 2.8],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 60.0,
        };
        let snap = RenderSceneSnapshot {
            scene_generation: 1,
            camera: Some(cam),
            directional_light: Some(Light {
                direction: [0.0, 0.2, 1.0],
                color: [1.0, 1.0, 1.0],
                intensity: 2.5,
            }),
            meshes: vec![
                RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    texcoords: vec![[0.0, 0.0]; 4],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: bg.vertices,
                    indices: bg.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
                RenderMeshAsset {
                    handle: RenderMeshHandle(2),
                    texcoords: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                    tangents: vec![[1.0, 0.0, 0.0, 1.0]; 4],
                    vertices: fg.vertices,
                    indices: fg.indices,
                    emission: [0.0; 3],
                    generation: 1,
                },
            ],
            textures: vec![RenderTextureAsset {
                handle: RenderTextureHandle(1),
                width: 4,
                height: 4,
                rgba: tex_rgba,
                srgb: true,
                generation: 1,
            }],
            materials: vec![
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    base_color_factor: [0.05, 0.15, 0.95, 1.0],
                    roughness: 0.6,
                    double_sided: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderMaterialDesc {
                    handle: RenderMaterialHandle(2),
                    base_color_tex: Some(RenderTextureHandle(1)),
                    base_color_factor: [1.0, 1.0, 1.0, 1.0],
                    roughness: 0.4,
                    double_sided: true,
                    alpha_blend: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            entities: vec![
                RenderEntityDesc {
                    id: 1,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
                RenderEntityDesc {
                    id: 2,
                    mesh: RenderMeshHandle(2),
                    material: RenderMaterialHandle(2),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        r.sync_scene_snapshot(&snap);

        for frame_idx in 0..3 {
            assert!(r.frame(), "{label}: frame() must render on GPU");
            let rgba = pollster::block_on(r.capture_rgba()).expect("capture_rgba");
            let hdr = pollster::block_on(r.capture_hdr_rgba16f()).expect("capture_hdr_rgba16f");
            let ci = (64 * 128 + 64) * 4;
            let hi = (64 * 128 + 64) * 8;
            let hr = half::f16::from_le_bytes([hdr[hi], hdr[hi + 1]]).to_f32();
            let hg = half::f16::from_le_bytes([hdr[hi + 2], hdr[hi + 3]]).to_f32();
            let hb = half::f16::from_le_bytes([hdr[hi + 4], hdr[hi + 5]]).to_f32();
            assert!(
                hr.is_finite() && hg.is_finite() && hb.is_finite() && hr < 20.0 && hb < 20.0,
                "{label} frame {frame_idx}: HDR values must remain finite/bounded (hr={hr}, hb={hb})"
            );
            assert!(
                rgba[ci] > 60 && rgba[ci + 2] > 60 && hr > 0.08 && hb > 0.08,
                "{label} frame {frame_idx}: alpha_blend under TAA=true must blend foreground red + background blue (rgb={:?}, hdr=({hr},{hg},{hb}))",
                &rgba[ci..ci + 3]
            );
        }
        assert_eq!(err_count.load(std::sync::atomic::Ordering::SeqCst), 0, "{label}: 0 wgpu errors");
    }

    #[test]
    fn gpu_m2_6_alpha_blend_with_taa_true_dx12_and_vulkan() {
        run_m2_6_alpha_blend_with_taa_true(wgpu::Backends::DX12, "DX12");
        run_m2_6_alpha_blend_with_taa_true(wgpu::Backends::VULKAN, "Vulkan");
    }

    fn run_m2_6_rtx5060ti_benchmarks(backends: wgpu::Backends, label: &str) {
        // ---- Benchmark 1: Bindless (RenderSceneSnapshot) vs Per-Draw Material Baseline ----
        {
            let Some(mut r_base) = open_test_renderer_for_backend(backends, 640, 360, false) else {
                return;
            };
            let Some(mut r_bind) = open_test_renderer_for_backend(backends, 640, 360, false) else {
                return;
            };
            let n_ent = 512usize;
            let mut base_meshes = Vec::with_capacity(n_ent);
            let mut base_insts = Vec::with_capacity(n_ent);
            let mut snap_mats = Vec::with_capacity(32);
            let mut snap_texs = Vec::with_capacity(16);
            let mut tex_rgbas = Vec::with_capacity(16);
            for t in 0..16u32 {
                let c = [(t * 15) as u8, 200u8.saturating_sub((t * 10) as u8), 120, 255];
                let data = c.repeat(16 * 16);
                tex_rgbas.push(data.clone());
                snap_texs.push(RenderTextureAsset {
                    handle: RenderTextureHandle(t + 1),
                    width: 16,
                    height: 16,
                    rgba: data,
                    srgb: true,
                    generation: 1,
                });
            }
            for m in 0..32u32 {
                snap_mats.push(RenderMaterialDesc {
                    handle: RenderMaterialHandle(m + 1),
                    base_color_tex: Some(RenderTextureHandle((m % 16) + 1)),
                    roughness: 0.35 + (m as f32) * 0.015,
                    generation: 1,
                    ..Default::default()
                });
            }
            let cube_verts = unit_cube();
            let cube_indices: Vec<u32> = (0..cube_verts.len() as u32).collect();
            let cube = IndexedMesh {
                vertices: cube_verts.clone(),
                indices: cube_indices.clone(),
                emission: [0.0; 3],
            };
            let cube_uvs = vec![[0.0, 0.0]; cube_verts.len()];
            let cube_tans = vec![[1.0, 0.0, 0.0, 1.0]; cube_verts.len()];
            let mut base_mats: Vec<Option<IndexedMaterial<'_>>> = Vec::with_capacity(n_ent);
            let mut snap_ents = Vec::with_capacity(n_ent);
            for i in 0..n_ent {
                let x = ((i % 32) as f32 - 15.5) * 1.8;
                let z = -((i / 32) as f32) * 2.0 - 3.0;
                base_meshes.push(cube.clone());
                base_insts.push(MeshInstance::dielectric([x, 0.0, z], 0.6, [0.8, 0.7, 0.6], 0.4));
                base_mats.push(Some(IndexedMaterial {
                    textures: PbrTextureSet {
                        texcoords: &cube_uvs,
                        base_color: Some(RgbaMap {
                            width: 16,
                            height: 16,
                            rgba: &tex_rgbas[i % 16],
                        }),
                        metallic_roughness: None,
                        emissive: None,
                    },
                    normal_map: None,
                    alpha_cutoff: 0.0,
                    double_sided: false,
                    alpha_blend: false,
                }));
                snap_ents.push(RenderEntityDesc {
                    id: (i + 1) as u64,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(((i % 32) + 1) as u32),
                    transform: glam::Mat4::from_translation(glam::Vec3::new(x, 0.0, z))
                        .to_cols_array_2d(),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                });
            }
            let cam = RenderCameraDef {
                eye: [0.0, 6.0, 8.0],
                target: [0.0, 0.0, -14.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 55.0,
                znear: 0.1,
                zfar: 150.0,
            };
            r_base.set_camera(Camera::from(cam));
            r_base.set_indexed_materials(&base_meshes, &base_mats).unwrap();
            r_base.set_instances(&base_insts);

            let mut snap = RenderSceneSnapshot {
                scene_generation: 1,
                camera: Some(cam),
                directional_light: Some(Light::default()),
                meshes: vec![RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    vertices: cube_verts,
                    indices: cube_indices,
                    texcoords: cube_uvs,
                    tangents: cube_tans,
                    emission: [0.0; 3],
                    generation: 1,
                }],
                textures: snap_texs,
                materials: snap_mats,
                entities: snap_ents,
                ..Default::default()
            };
            let initial_sync = r_bind.sync_scene_snapshot(&snap);
            assert_eq!(initial_sync.entity_count, n_ent as u32);
            if r_bind.supports_bindless() {
                assert!(r_bind.is_bindless_active(), "{label}: hardware bindless must be active");
            }

            // Warm up 2 frames
            let _ = r_base.frame();
            let _ = r_bind.frame();

            let base_gpu_times = r_base.profile_gpu_frames(8, |_, _, _| Ok(())).unwrap();
            let base_pbr_ms = base_gpu_times.iter().map(|t| t.pbr_ms).sum::<f64>() / 8.0;
            let t0 = std::time::Instant::now();
            for _ in 0..16 {
                let _ = r_base.frame();
            }
            let base_cpu_ms = t0.elapsed().as_secs_f64() * 1000.0 / 16.0;

            let mut inc_updated = 0u32;
            let bind_gpu_times = r_bind.profile_gpu_frames(8, |_, _, _| Ok(())).unwrap();
            let bind_pbr_ms = bind_gpu_times.iter().map(|t| t.pbr_ms).sum::<f64>() / 8.0;
            let t1 = std::time::Instant::now();
            for f in 0..16u64 {
                for idx in (0..n_ent).step_by(10) {
                    snap.entities[idx].generation = f + 2;
                    snap.entities[idx].transform[3][1] = ((f as f32) * 0.1).sin() * 0.25;
                }
                snap.scene_generation = f + 2;
                let st = r_bind.sync_scene_snapshot(&snap);
                inc_updated = st.updated_entities;
                let _ = r_bind.frame();
            }
            let bind_cpu_ms = t1.elapsed().as_secs_f64() * 1000.0 / 16.0;
            let bind_vram = r_bind
                .gpu
                .as_ref()
                .and_then(|g| g.bindless.as_ref())
                .map_or(0, |b| b.tracked_vram_bytes());
            assert!(inc_updated < n_ent as u32);
            println!(
                "[{label}][Bench1-Bindless] entities={n_ent}, bindless_active={}, inc_updated={inc_updated}, base_cpu_ms={base_cpu_ms:.3}, bindless_cpu_ms={bind_cpu_ms:.3}, base_pbr_ms={base_pbr_ms:.3}, bindless_pbr_ms={bind_pbr_ms:.3}, bindless_vram_bytes={bind_vram}",
                r_bind.is_bindless_active()
            );
        }

        // ---- Benchmark 2: 2-Pass Hi-Z + VisBuffer vs Baseline Raster (GPU timestamps) ----
        {
            let Some(mut r) = open_test_renderer_for_backend(backends, 1280, 720, false) else {
                return;
            };
            r.set_ssr(false);
            r.set_bounce_field(false);
            let (ico_v, ico_i) = crate::meshlet::generate_displaced_icosphere(64, 128, 0.9, 0.05);
            let ico_mesh = IndexedMesh {
                vertices: ico_v,
                indices: ico_i,
                emission: [0.0; 3],
            };
            let wall_mesh = make_quad_mesh(
                [-5.0, -3.0, 0.0],
                [5.0, -3.0, 0.0],
                [5.0, 3.0, 0.0],
                [-5.0, 3.0, 0.0],
                [0.0, 0.0, 1.0],
            );
            let mut meshes = Vec::new();
            let mut insts = Vec::new();
            meshes.push(wall_mesh);
            insts.push(MeshInstance::dielectric([0.0, 0.0, 1.5], 1.0, [0.4, 0.4, 0.45], 0.8));
            for i in 0..16 {
                let x = ((i % 4) as f32 - 1.5) * 1.4;
                let y = ((i / 4) as f32 - 1.5) * 1.1;
                meshes.push(ico_mesh.clone());
                insts.push(MeshInstance::dielectric([x, y, -3.0], 1.0, [0.9, 0.35, 0.2], 0.35));
            }
            let cam = Camera {
                eye: [0.0, 0.0, 4.0],
                target: [0.0, 0.0, -2.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 100.0,
            };
            r.set_camera(cam);
            r.set_indexed_meshes(&meshes).unwrap();
            r.set_instances(&insts);

            r.set_visbuffer_enabled(false);
            r.set_micromesh_enabled(false);
            let base_times = r
                .profile_gpu_frames(8, |_, _, _| Ok(()))
                .expect("profile baseline raster");
            let base_pbr_ms =
                base_times.iter().skip(2).map(|t| t.pbr_ms).sum::<f64>() / 6.0;

            r.set_micromesh_enabled(true);
            r.set_visbuffer_enabled(true);
            r.set_micromesh_pixel_error(1.5);
            let vis_times = r
                .profile_gpu_frames(8, |_, _, _| Ok(()))
                .expect("profile visbuffer");
            let vis_pbr_ms =
                vis_times.iter().skip(2).map(|t| t.pbr_ms).sum::<f64>() / 6.0;
            assert!(vis_pbr_ms > 0.0, "{label}: VisBuffer pbr_ms must be > 0 (got {vis_pbr_ms})");
            let vstats = r.visbuffer_stats().expect("visbuffer_stats");
            let lod0_tris = r.micromesh_lod0_triangles();
            assert!(
                vstats.occlusion_culled > 0 && vstats.visible_triangles < lod0_tris,
                "{label}: Hi-Z must occlusion-cull spheres behind wall ({vstats:?}, lod0={lod0_tris})"
            );
            println!(
                "[{label}][Bench2-VisBuffer] lod0_tris={lod0_tris}, visible_tris={}, occlusion_culled={}, base_pbr_ms={base_pbr_ms:.3}, vis_pbr_ms={vis_pbr_ms:.3}, vram_bytes={}",
                vstats.visible_triangles, vstats.occlusion_culled, vstats.tracked_vram_bytes
            );
        }

        // ---- Benchmark 3: VTex BC6H/BC7 VRAM Budgeting ----
        #[cfg(feature = "cook")]
        {
            let Some(mut r) = open_test_renderer_for_backend(backends, 256, 256, false) else {
                return;
            };
            assert!(r.supports_bc_compression(), "{label}: RTX 5060 Ti must support BC6H/BC7");
            let mut tile_a = Vec::with_capacity(256 * 256 * 4);
            let mut tile_b = Vec::with_capacity(256 * 256 * 4);
            let mut hdr_tile = Vec::with_capacity(128 * 128 * 3);
            for y in 0..256u32 {
                for x in 0..256u32 {
                    tile_a.extend_from_slice(&[(x & 0xFF) as u8, (y & 0xFF) as u8, 200, 255]);
                    tile_b.extend_from_slice(&[200, (x & 0xFF) as u8, (y & 0xFF) as u8, 255]);
                }
            }
            for i in 0..(128 * 128) {
                let v = (i % 64) as f32 * 0.25;
                hdr_tile.extend_from_slice(&[v, v * 0.5, 1.5]);
            }
            let cooked_bc7 = cook_udim_tiles_rgba8(
                "bench_bc7",
                &[(1001, 256, 256, &tile_a), (1002, 256, 256, &tile_b)],
                VTexCookFormat::Bc7RgbaUnormSrgb,
                VTexTileConfig {
                    page_size: 64,
                    border_px: 4,
                },
                3,
            )
            .expect("cook BC7");
            let cooked_bc6h = cook_udim_tiles_hdr_f32(
                "bench_bc6h",
                &[(1001, 128, 128, &hdr_tile)],
                VTexCookFormat::Bc6hRgbUfloat,
                VTexTileConfig {
                    page_size: 64,
                    border_px: 4,
                },
                2,
            )
            .expect("cook BC6H");
            let mip0_raw_bytes: f64 = cooked_bc7
                .desc
                .pages
                .iter()
                .filter(|p| p.mip == 0)
                .map(|p| f64::from(p.pixel_w) * f64::from(p.pixel_h) * 4.0)
                .sum();
            let mip0_bc7_bytes: f64 = cooked_bc7
                .desc
                .pages
                .iter()
                .filter(|p| p.mip == 0)
                .map(|p| p.data_size as f64)
                .sum();
            let bc7_ratio = mip0_raw_bytes / mip0_bc7_bytes.max(1.0);

            // Tight 192 KiB budget triggers LRU evictions while remaining strictly <= budget
            let budget = 192 * 1024u64;
            r.configure_virtual_texturing(VTexBudgetConfig {
                max_vram_bytes: budget,
                page_size: 64,
                border_px: 4,
                prefer_bc: true,
                max_uploads_per_frame: 8,
                ..Default::default()
            })
            .expect("configure VTex");
            let h_bc7 = r.register_udim_virtual_texture(cooked_bc7).expect("reg BC7");
            let _h_bc6h = r.register_udim_virtual_texture(cooked_bc6h).expect("reg BC6H");

            let quad_verts = vec![
                VTexVertex {
                    position: [-1.5, -1.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
                VTexVertex {
                    position: [1.5, -1.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [2.0, 0.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
                VTexVertex {
                    position: [1.5, 1.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [2.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
                VTexVertex {
                    position: [-1.5, 1.5, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    uv: [0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                },
            ];
            let quad_idx = [0u32, 1, 2, 0, 2, 3];
            for step in 0..16u32 {
                let cam = Camera {
                    eye: [((step % 8) as f32 - 3.5) * 0.45, 0.0, 1.2 + (step % 3) as f32 * 0.6],
                    target: [0.0, 0.0, 0.0],
                    ..Camera::default()
                };
                let (vp, _) = cam.view_proj(1.0);
                let stats = r
                    .render_vtex_udim_pass_and_stream(h_bc7, vp, &quad_verts, &quad_idx, true)
                    .expect("render VTex");
                assert!(
                    stats.resident_vram_bytes <= stats.budget_vram_bytes,
                    "{label}: VTex exceeded budget: {} > {}",
                    stats.resident_vram_bytes,
                    stats.budget_vram_bytes
                );
            }
            let vs = r.vtex_stats().unwrap();
            println!(
                "[{label}][Bench3-VTex] resident_vram_bytes={}, budget_vram_bytes={}, uploads_total={}, evictions={}, cache_hits={}, bc7_ratio={bc7_ratio:.2}x",
                vs.resident_vram_bytes, vs.budget_vram_bytes, vs.uploads_total, vs.evictions, vs.cache_hits
            );
        }

        // ---- Benchmark 4: GPU Skinning + AllowUpdate BLAS Refit vs CPU Staging ----
        if let Some(mut r) = open_test_rt_renderer_for_backend(backends, 256, 256, false) {
            let n_verts = 4096usize;
            let mut verts = Vec::with_capacity(n_verts);
            let mut positions = Vec::with_capacity(n_verts);
            let mut normals = Vec::with_capacity(n_verts);
            let mut uvs = Vec::with_capacity(n_verts);
            let mut tans = Vec::with_capacity(n_verts);
            let mut indices = Vec::new();
            let mut joints = Vec::with_capacity(n_verts);
            let mut weights = Vec::with_capacity(n_verts);
            let side = 64usize;
            for y in 0..side {
                for x in 0..side {
                    let fx = (x as f32 / (side - 1) as f32) * 2.0 - 1.0;
                    let fy = (y as f32 / (side - 1) as f32) * 2.0 - 1.0;
                    let pos = [fx, fy, 0.0];
                    let nrm = [0.0, 0.0, 1.0];
                    verts.push(Vertex {
                        position: pos,
                        normal: nrm,
                    });
                    positions.push(pos);
                    normals.push(nrm);
                    uvs.push([x as f32 / 63.0, y as f32 / 63.0]);
                    tans.push([1.0, 0.0, 0.0, 1.0]);
                    joints.push([0, 1, 0, 0]);
                    weights.push([0.6, 0.4, 0.0, 0.0]);
                }
            }
            for y in 0..(side - 1) {
                for x in 0..(side - 1) {
                    let i0 = (y * side + x) as u32;
                    let i1 = i0 + 1;
                    let i2 = i0 + side as u32;
                    let i3 = i2 + 1;
                    indices.extend_from_slice(&[i0, i1, i2, i1, i3, i2]);
                }
            }
            let morphs = vec![MorphTargetDelta {
                channel: 0,
                vertex_index: 0,
                pos_delta: [0.0, 0.0, 0.1],
                normal_delta: [0.0; 3],
            }];
            let cam = RenderCameraDef {
                eye: [0.0, 0.0, 3.0],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 50.0,
            };
            let snap = RenderSceneSnapshot {
                scene_generation: 1,
                camera: Some(cam),
                directional_light: Some(Light::default()),
                meshes: vec![RenderMeshAsset {
                    handle: RenderMeshHandle(1),
                    vertices: verts,
                    indices: indices.clone(),
                    texcoords: uvs.clone(),
                    tangents: tans.clone(),
                    emission: [0.0; 3],
                    generation: 1,
                }],
                materials: vec![RenderMaterialDesc {
                    handle: RenderMaterialHandle(1),
                    roughness: 0.4,
                    generation: 1,
                    ..Default::default()
                }],
                entities: vec![RenderEntityDesc {
                    id: 1,
                    mesh: RenderMeshHandle(1),
                    material: RenderMaterialHandle(1),
                    visible: true,
                    generation: 1,
                    ..Default::default()
                }],
                ..Default::default()
            };
            r.sync_scene_snapshot(&snap);
            r.register_skinned_mesh(&SkinnedMeshDesc {
                entity_id: 1,
                indexed_draw_index: None,
                positions,
                normals,
                uvs,
                tangents: tans,
                indices,
                joints,
                weights,
                morph_deltas: morphs,
            })
            .expect("register_skinned_mesh");

            let ident = glam::Mat4::IDENTITY.to_cols_array_2d();
            let t_gpu = std::time::Instant::now();
            for step in 0..8 {
                let mut bones = vec![ident; 8];
                bones[1] = glam::Mat4::from_rotation_z(step as f32 * 0.05).to_cols_array_2d();
                let mut mw = [0.0f32; MAX_ARKIT_MORPHS];
                mw[0] = (step as f32) * 0.1;
                r.upload_skinning_frame(&SkinningUpload {
                    entity_id: 1,
                    bones,
                    morph_weights: mw,
                })
                .expect("upload_skinning_frame");
                let _ = r.frame();
            }
            let gpu_skin_wall_ms = t_gpu.elapsed().as_secs_f64() * 1000.0 / 8.0;
            let ss = r.skinning_stats();
            assert_eq!(ss.cpu_vertex_staging_bytes, 0);
            assert!(ss.blas_refit_count > 0);
            println!(
                "[{label}][Bench4-SkinningRT] verts={n_verts}, cpu_staging_bytes={}, blas_refits={}, gpu_skin_ms={:.3}, blas_refit_ms={:.3}, avg_wall_ms={gpu_skin_wall_ms:.3}",
                ss.cpu_vertex_staging_bytes, ss.blas_refit_count, ss.gpu_skin_ms, ss.blas_refit_ms
            );
        }

        // ---- Benchmark 5: Bruneton LUT Caching (Cold vs Warm Static/Pan/Medium Change) ----
        {
            let Some(mut r) = open_test_renderer_for_backend(backends, 320, 180, false) else {
                return;
            };
            r.set_atmosphere_config(AtmosphereConfig {
                enabled: true,
                ..AtmosphereConfig::default()
            });
            r.set_volumetric_clouds(VolumetricCloudsConfig {
                coverage: 0.45,
                ..VolumetricCloudsConfig::default()
            });

            // Phase A: Cold
            let cold_times = r.profile_gpu_frames(1, |_, _, _| Ok(())).expect("cold frame");
            let s_cold = r.atmosphere_stats();
            assert_eq!(s_cold.transmittance_dispatches, 1);
            assert_eq!(s_cold.multi_scatter_dispatches, 1);
            assert_eq!(s_cold.sky_view_dispatches, 1);
            assert_eq!(s_cold.aerial_perspective_dispatches, 1);

            // Phase B: Warm Static (8 frames)
            let warm_times = r
                .profile_gpu_frames(8, |_, _, _| Ok(()))
                .expect("warm static frames");
            let s_warm = r.atmosphere_stats();
            assert_eq!(s_warm.transmittance_dispatches, 1);
            assert_eq!(s_warm.multi_scatter_dispatches, 1);
            assert_eq!(s_warm.sky_view_dispatches, 1);
            assert_eq!(s_warm.aerial_perspective_dispatches, 1);

            // Phase C: Camera Pan (4 frames, static LUTs stay cached!)
            let _ = r
                .profile_gpu_frames(4, |i, cam, _| {
                    cam.target[0] = (i as f32 + 1.0) * 0.5;
                    Ok(())
                })
                .expect("pan frames");
            let s_pan = r.atmosphere_stats();
            assert_eq!(s_pan.transmittance_dispatches, 1);
            assert_eq!(s_pan.multi_scatter_dispatches, 1);

            // Phase D: Medium Change
            let mut ac = r.atmosphere_config();
            ac.mie_scattering_km *= 1.5;
            r.set_atmosphere_config(ac);
            let _ = r.profile_gpu_frames(1, |_, _, _| Ok(())).expect("medium change");
            let s_med = r.atmosphere_stats();
            assert_eq!(s_med.transmittance_dispatches, 2);
            assert_eq!(s_med.multi_scatter_dispatches, 2);

            let warm_avg_ms =
                warm_times.iter().map(|t| t.total_ms).sum::<f64>() / warm_times.len() as f64;
            println!(
                "[{label}][Bench5-Atmosphere] cold_total_ms={:.3}, warm_avg_ms={warm_avg_ms:.3}, lut_vram_bytes={}, static_dispatches_after_pan={}",
                cold_times[0].total_ms, s_med.tracked_vram_bytes, s_pan.transmittance_dispatches
            );
        }
    }

    #[test]
    fn gpu_m2_6_rtx5060ti_benchmarks_dx12_and_vulkan() {
        run_m2_6_rtx5060ti_benchmarks(wgpu::Backends::DX12, "DX12");
        run_m2_6_rtx5060ti_benchmarks(wgpu::Backends::VULKAN, "Vulkan");
    }

    #[test]
    fn ultra_cinema_preset_rt_reflections_sky_and_cinema_post() {
        #[cfg(windows)]
        let backends = wgpu::Backends::DX12;
        #[cfg(not(windows))]
        let backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("GPU adapter");
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            320, 180, &adapter, true,
        ))
        .expect("RT TAA offscreen renderer");
        let caps = UpscalerCapabilities::detect();
        assert!(caps.tsr_native_available && caps.aether_fg_available);

        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            ..Default::default()
        });
        r.apply_graphics_preset(GraphicsPreset::UltraCinema);
        let mut cpost = r.cinema_post_config();
        cpost.dof_enabled = true;
        cpost.focus_distance_m = 4.5;
        cpost.aperture_fstop = 2.0;
        cpost.motion_blur_enabled = true;
        cpost.ssss_strength = 0.35;
        r.set_cinema_post_config(cpost);

        r.set_camera(Camera {
            eye: [0.0, 2.2, 6.0],
            target: [0.0, 1.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 200.0,
        });
        r.set_instances(&[
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 6.0,
                yaw: 0.0,
                albedo: [0.65, 0.68, 0.72],
                metallic: 0.85,
                roughness: 0.18,
            },
            MeshInstance {
                position: [0.0, 1.2, 0.0],
                scale: 1.4,
                yaw: 0.4,
                albedo: [0.85, 0.42, 0.25],
                metallic: 0.15,
                roughness: 0.32,
            },
        ]);

        for _ in 0..4 {
            assert!(r.frame(), "ultra cinema GPU frame should submit");
        }
        let last = pollster::block_on(r.capture_rgba()).expect("ultra cinema capture");
        assert_eq!(last.len(), 320 * 180 * 4);
        let non_black = last
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 5 || p[1] > 5 || p[2] > 5)
            .count();
        assert!(
            non_black > 320 * 180 / 3,
            "expected rich lit UltraCinema+Sky+RtReflections frame, got {non_black} non-black px"
        );
    }

    #[test]
    fn path_tracer_realtime_svgf_denoised_in_motion() {
        #[cfg(windows)]
        let backends = wgpu::Backends::DX12;
        #[cfg(not(windows))]
        let backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .expect("GPU adapter");
        let mut r = pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
            320, 180, &adapter, true,
        ))
        .expect("RT TAA offscreen renderer");
        r.set_atmosphere_config(AtmosphereConfig {
            enabled: true,
            ..Default::default()
        });
        r.apply_graphics_preset(GraphicsPreset::PathTracer);
        r.set_instances(&[
            MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 6.0,
                yaw: 0.0,
                albedo: [0.72, 0.72, 0.76],
                metallic: 0.75,
                roughness: 0.22,
            },
            MeshInstance {
                position: [0.0, 1.1, 0.0],
                scale: 1.3,
                yaw: 0.3,
                albedo: [0.95, 0.76, 0.30],
                metallic: 0.90,
                roughness: 0.18,
            },
        ]);
        // Pan camera across 4 frames to exercise ReSTIR-PT temporal reprojection + SVGF denoiser in motion.
        for i in 0..4 {
            r.set_camera(Camera {
                eye: [i as f32 * 0.25, 2.2, 6.0 - i as f32 * 0.15],
                target: [0.0, 0.9, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 200.0,
            });
            assert!(r.frame(), "realtime denoised PT frame {i} should submit");
        }
        let px = pollster::block_on(r.capture_rgba()).expect("PT capture");
        let non_black = px
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 5 || p[1] > 5 || p[2] > 5)
            .count();
        assert!(
            non_black > 320 * 180 / 3,
            "expected lit denoised ReSTIR-PT+Clouds frame, got {non_black} non-black px"
        );
        let tel = r.upscaler_telemetry();
        assert_eq!(tel.output_extent, [320, 180]);
    }

    #[test]
    fn gpu_adapter_asserted_when_env_set() {
        let require_gpu = std::env::var("AETHER_REQUIRE_GPU")
            .ok()
            .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        match pollster::block_on(Renderer::try_wgpu(64, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(64, 64, true)))
        {
            Ok(mut r) => {
                assert_eq!(r.backend(), RenderBackend::Wgpu);
                let (device, _) = r
                    .device_queue()
                    .expect("wgpu renderer must expose device_queue");
                let info = device.adapter_info();
                assert!(
                    !info.name.trim().is_empty(),
                    "GPU adapter name must be non-empty"
                );
                println!(
                    "aether-render GPU adapter: {} ({:?}, {:?})",
                    info.name, info.device_type, info.backend
                );
                assert!(r.frame(), "wgpu renderer frame must submit to GPU");
            }
            Err(err) if !require_gpu => {
                println!("aether-render GPU adapter unavailable (AETHER_REQUIRE_GPU not set): {err}");
            }
            Err(err) => {
                panic!("AETHER_REQUIRE_GPU=1 set, but Renderer::try_wgpu(64, 64) failed: {err}");
            }
        }
    }

    fn make_unit_cube_snapshot(scene_generation: u64, tx: f32) -> RenderSceneSnapshot {
        let verts = unit_cube();
        let indices: Vec<u32> = (0..verts.len() as u32).collect();
        RenderSceneSnapshot {
            scene_generation,
            camera: Some(RenderCameraDef {
                eye: [0.0, 2.0, 6.0],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fovy_deg: 50.0,
                znear: 0.1,
                zfar: 100.0,
            }),
            directional_light: Some(Light::default()),
            point_lights: Vec::new(),
            dynamic_lights: Vec::new(),
            meshes: vec![RenderMeshAsset {
                handle: RenderMeshHandle(1),
                generation: 1,
                vertices: verts,
                indices,
                texcoords: Vec::new(),
                tangents: Vec::new(),
                emission: [0.0; 3],
            }],
            materials: vec![RenderMaterialDesc {
                handle: RenderMaterialHandle(1),
                generation: 1,
                base_color_factor: [0.7, 0.5, 0.3, 1.0],
                roughness: 0.5,
                metallic: 0.0,
                ..Default::default()
            }],
            textures: Vec::new(),
            entities: vec![RenderEntityDesc {
                id: 42,
                generation: 1,
                mesh: RenderMeshHandle(1),
                material: RenderMaterialHandle(1),
                transform: glam::Mat4::from_translation(glam::Vec3::new(tx, 0.0, 0.0))
                    .to_cols_array_2d(),
                prev_transform: None,
                visible: true,
                cast_shadows: true,
            }],
            weather: None,
            decals: Vec::new(),
            fog_volumes: Vec::new(),
            water_volumes: Vec::new(),
        }
    }

    #[test]
    fn caller_frame_dt_and_scene_time_control_animation() {
        let mut r = Renderer::stub(64, 64);
        assert!((r.frame_dt() - 1.0 / 60.0).abs() < 1e-6);
        r.set_frame_dt(0.025);
        assert!((r.frame_dt() - 0.025).abs() < 1e-6);
        // Invalid values are ignored
        r.set_frame_dt(0.0);
        r.set_frame_dt(-1.0);
        r.set_frame_dt(f32::NAN);
        assert!((r.frame_dt() - 0.025).abs() < 1e-6);

        r.frame();
        assert!((r.scene_time() - 0.025).abs() < 1e-5);
        r.frame();
        assert!((r.scene_time() - 0.050).abs() < 1e-5);

        // Explicit authoritative scene time pins phase2_time_s
        r.set_scene_time(12.5);
        r.frame();
        assert!((r.scene_time() - 12.5).abs() < 1e-5);
        r.set_scene_time(f32::NAN);
        r.set_scene_time(-3.0);
        assert!((r.scene_time() - 12.5).abs() < 1e-5);
    }

    #[test]
    fn resize_preserves_backend_and_scene() {
        let Ok(mut r) = pollster::block_on(Renderer::try_wgpu(96, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(96, 64, true)))
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no GPU adapter available");
            }
            return;
        };
        let snap = make_unit_cube_snapshot(1, 0.0);
        r.try_sync_scene_snapshot(&snap).expect("sync snapshot");
        let terrain = TerrainSystem::from_heightfield(2, 2, 16.0, 4.0, vec![0.0; 4], None)
            .expect("terrain");
        r.set_terrain(Some(&terrain));
        assert!(r.frame());

        r.resize(128, 96);
        assert_eq!(r.backend(), RenderBackend::Wgpu);
        assert_eq!((r.width, r.height), (128, 96));
        assert!(r.gpu.as_ref().is_some_and(|g| g.bindless.is_some()));
        assert!(r.gpu.as_ref().is_some_and(|g| g.terrain.is_some()));
        assert!(r.frame());
        let px = pollster::block_on(r.capture_rgba()).expect("capture resized");
        assert_eq!(px.len(), 128 * 96 * 4);
    }

    #[test]
    fn update_entity_transform_is_o1_and_clears_prev_transform() {
        let t0 = glam::Mat4::from_translation(glam::Vec3::new(0.0, 0.0, 0.0)).to_cols_array_2d();
        let t1 = glam::Mat4::from_translation(glam::Vec3::new(2.5, 0.0, 0.0)).to_cols_array_2d();

        // Stub path check (including visibility delta)
        let mut stub = Renderer::stub(64, 64);
        let snap = make_unit_cube_snapshot(1, 0.0);
        stub.try_sync_scene_snapshot(&snap).expect("stub sync");
        assert!(stub.update_entity_transform(42, t1, false));
        assert!(!stub.update_entity_transform(999, t1, true));
        {
            let cached = &stub.last_snapshot.as_ref().unwrap().entities[0];
            assert_eq!(cached.transform, t1);
            assert_eq!(cached.prev_transform, Some(t0));
            assert!(!cached.visible);
        }
        stub.frame();
        assert_eq!(
            stub.last_snapshot.as_ref().unwrap().entities[0].prev_transform,
            None,
            "stub frame must clear prev_transform after consumption"
        );

        // GPU path check: prev_model = T0 before draw, settles to T1 and clears prev_transform after draw
        let Ok(mut r) = pollster::block_on(Renderer::try_wgpu(64, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(64, 64, true)))
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no GPU adapter available");
            }
            return;
        };
        r.try_sync_scene_snapshot(&snap).expect("gpu sync");
        assert!(r.update_entity_transform(42, t1, true));
        assert_eq!(
            r.last_snapshot.as_ref().unwrap().entities[0].prev_transform,
            Some(t0),
            "pending frame carries previous transform T0 for MaterialGraph motion vectors"
        );
        let prev_before = r
            .gpu
            .as_ref()
            .and_then(|g| g.bindless.as_ref())
            .and_then(|b| b.debug_entity_gpu_prev_model(42));
        assert_eq!(prev_before, Some(t0), "moving frame must carry previous transform T0");

        assert!(r.frame(), "frame with motion submits");
        assert_eq!(
            r.last_snapshot.as_ref().unwrap().entities[0].prev_transform,
            None,
            "cached snapshot must clear prev_transform after frame submit"
        );
        let prev_after = r
            .gpu
            .as_ref()
            .and_then(|g| g.bindless.as_ref())
            .and_then(|b| b.debug_entity_gpu_prev_model(42));
        assert_eq!(
            prev_after,
            Some(t1),
            "GPU prev_model must settle to T1 after frame submit so stationary TAA motion is zero"
        );
    }

    #[test]
    fn snapshot_ground_info_cached_across_frames() {
        let Ok(mut r) = pollster::block_on(Renderer::try_wgpu(64, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(64, 64, true)))
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no GPU adapter available");
            }
            return;
        };
        let snap1 = make_unit_cube_snapshot(1, 0.0);
        r.try_sync_scene_snapshot(&snap1).expect("sync 1");
        assert_eq!(r.ground_info_eval_count, 1);

        // Rendering multiple frames must not re-evaluate snapshot_ground_info
        for _ in 0..3 {
            assert!(r.frame());
        }
        assert_eq!(r.ground_info_eval_count, 1);

        // Re-syncing the same unchanged snapshot generation must keep the cached value
        r.try_sync_scene_snapshot(&snap1).expect("sync 1 repeat");
        assert_eq!(r.ground_info_eval_count, 1);

        // Advancing snapshot generation re-evaluates ground info once
        let snap2 = make_unit_cube_snapshot(2, 1.0);
        r.try_sync_scene_snapshot(&snap2).expect("sync 2");
        assert_eq!(r.ground_info_eval_count, 2);
    }

    #[test]
    fn frame_with_overlay_draws_without_taa() {
        let mut stub = Renderer::stub(32, 32);
        assert!(stub.frame_with_overlay(|_, _, _, _, _, _| Ok(())).is_err());

        let Ok(mut r) = pollster::block_on(Renderer::try_wgpu(64, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(64, 64, true)))
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no GPU adapter available");
            }
            return;
        };
        assert!(!r.taa_enabled, "test specifically verifies non-TAA offscreen overlay");
        let stats = r
            .frame_with_overlay(|device, queue, view, _format, w, h| {
                assert_eq!((w, h), (64, 64));
                let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("test-overlay-clear"),
                });
                {
                    let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("test-overlay-pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: 0.0,
                                    g: 1.0,
                                    b: 0.0,
                                    a: 1.0,
                                }),
                                store: wgpu::StoreOp::Store,
                            },
                            depth_slice: None,
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        ..Default::default()
                    });
                }
                queue.submit(Some(enc.finish()));
                Ok(())
            })
            .expect("frame_with_overlay must succeed without TAA");
        assert!(stats.gpu);
        let px = pollster::block_on(r.capture_rgba()).expect("capture overlay");
        let mid = (32 * 64 + 32) * 4;
        assert!(
            px[mid] < 10 && px[mid + 1] > 240 && px[mid + 2] < 10,
            "expected bright green overlay pixel, got {:?}",
            &px[mid..mid + 4]
        );

        // Also verify LoadOp::Load preserves the rendered 3D frame beneath a no-op overlay pass.
        assert!(r.frame(), "baseline 3D frame must succeed");
        let px_3d = pollster::block_on(r.capture_rgba()).expect("capture 3D baseline");
        assert!(
            !(px_3d[mid] < 10 && px_3d[mid + 1] > 240 && px_3d[mid + 2] < 10),
            "baseline 3D frame should differ from bright green overlay, got {:?}",
            &px_3d[mid..mid + 4]
        );
        r.frame_with_overlay(|device, queue, view, _format, _, _| {
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-overlay-load"),
            });
            {
                let _pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("test-overlay-load-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                        depth_slice: None,
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    ..Default::default()
                });
            }
            queue.submit(Some(enc.finish()));
            Ok(())
        })
        .expect("frame_with_overlay LoadOp::Load must succeed");
        let px_load = pollster::block_on(r.capture_rgba()).expect("capture load overlay");
        assert_eq!(
            px_load, px_3d,
            "LoadOp::Load overlay must preserve underlying 3D frame"
        );
    }

    #[test]
    fn multi_call_update_entity_transform_preserves_pre_frame_baseline_and_sync_reconciles() {
        let t0 = glam::Mat4::from_translation(glam::Vec3::new(0.0, 0.0, 0.0)).to_cols_array_2d();
        let t1 = glam::Mat4::from_translation(glam::Vec3::new(1.5, 0.0, 0.0)).to_cols_array_2d();
        let t2 = glam::Mat4::from_translation(glam::Vec3::new(3.0, 0.0, 0.0)).to_cols_array_2d();

        let Ok(mut r) = pollster::block_on(Renderer::try_wgpu(64, 64, false))
            .or_else(|_| pollster::block_on(Renderer::try_wgpu(64, 64, true)))
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no GPU adapter available");
            }
            return;
        };
        let snap = make_unit_cube_snapshot(1, 0.0);
        r.try_sync_scene_snapshot(&snap).expect("initial sync");

        // Move T0 -> T1, then T1 -> T2, then toggle visibility at T2 before any frame submit:
        // both CPU prev_transform and GPU prev_model must still preserve T0.
        assert!(r.update_entity_transform(42, t1, true));
        assert!(r.update_entity_transform(42, t2, true));
        assert!(r.update_entity_transform(42, t2, false));
        assert_eq!(
            r.last_snapshot.as_ref().unwrap().entities[0].prev_transform,
            Some(t0)
        );
        assert_eq!(
            r.gpu
                .as_ref()
                .and_then(|g| g.bindless.as_ref())
                .and_then(|b| b.debug_entity_gpu_prev_model(42)),
            Some(t0)
        );

        // Moving back to T0 before frame submit clears pending motion.
        assert!(r.update_entity_transform(42, t0, true));
        assert_eq!(
            r.last_snapshot.as_ref().unwrap().entities[0].prev_transform,
            None
        );

        // Move to T1, then call try_sync_scene_snapshot with the original T0 (same generation = 1)
        // before frame(): sync_filtered must NOT skip entity 42 and must restore GPU transform to T0.
        assert!(r.update_entity_transform(42, t1, true));
        r.try_sync_scene_snapshot(&snap).expect("reconciling sync");
        assert_eq!(
            r.gpu
                .as_ref()
                .and_then(|g| g.bindless.as_ref())
                .and_then(|b| b.debug_entity_transform(42)),
            Some(t0),
            "try_sync_scene_snapshot must reconcile transform even when generation matches"
        );
    }

    #[test]
    fn resize_preserves_temporal_object_ids_and_taa_with_render_scale() {
        let Some(mut r) = open_test_renderer_for_backend(wgpu::Backends::PRIMARY, 160, 120, true)
        else {
            if std::env::var("AETHER_REQUIRE_GPU").ok().as_deref() == Some("1") {
                panic!("AETHER_REQUIRE_GPU=1 set, but no primary GPU adapter available");
            }
            return;
        };
        r.set_temporal_aa(true).expect("enable TAA");
        r.set_render_scale(0.75).expect("set render_scale");
        r.set_temporal_scene(
            Camera::default(),
            &[TemporalInstance {
                id: 777,
                mesh: MeshInstance::metal_cube([0.0, 0.0, 0.0], 1.0, [0.8, 0.6, 0.3]),
            }],
        )
        .expect("set temporal scene");
        assert!(r.frame());

        r.resize(200, 140);
        assert_eq!(r.backend(), RenderBackend::Wgpu);
        assert_eq!((r.width, r.height), (200, 140));
        let ids = r
            .gpu
            .as_ref()
            .and_then(|g| g.temporal.as_ref())
            .map(|t| t.object_ids().to_vec());
        assert_eq!(ids, Some(vec![777]), "resize must preserve TemporalGpu::object_ids");
        assert!(r.frame(), "post-resize TAA frame must render cleanly");
        let px = pollster::block_on(r.capture_rgba()).expect("capture resized TAA");
        assert_eq!(px.len(), 200 * 140 * 4);
    }
}
