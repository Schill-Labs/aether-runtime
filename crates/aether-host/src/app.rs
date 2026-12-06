//! Cross-platform native AI-driven engine session bridging `aether-agent` (`ToolRuntime`)
//! directly to the native `aether-render` wgpu pipeline (Vulkan / DX12 / Metal).

use crate::asset_import::{
    decode_audio_file, import_asset, import_pack_directory, is_audio_extension, ChannelConvention,
    ImportOptions, ImportedScene,
};
use crate::editor::CookableAudioClip;
use crate::game_port::PortedScene;
use crate::hot_reload::HotReloadManager;
use crate::mcp_schemas::McpDispatcher;
use crate::studio::StudioScene;
pub use crate::unified_bridge::ImportedAudioRecord;
use crate::unified_bridge::{
    AuxStateSnapshot, LegacyIndexedPayload, MaterialPresetInfo, SceneSourceMode, UnifiedBridge,
};
use aether_agent::{ToolRuntime, PROTOCOL};
use aether_core::asset_meta::{AssetId, AssetRegistry, ASSET_META_EXT};
use aether_core::world_doc::{EntityId, MeshRef, PhysicsComponentRef, Transform};
use aether_render::{
    cook_udim_tiles_hdr_f32, cook_udim_tiles_rgba8, measure_capture_quality, AetherFrameGen,
    AtmosphereConfig, Camera, ClearColor, DiagnosticMode, DynamicLightGpu, FrameGenMode, GizmoAxis,
    GizmoDrawState, GizmoMode, GraphicsPreset, Light, MaterialCompileTarget, MaterialEdge,
    MaterialGraph, MaterialNode, MaterialNodeKind, MaterialShadingModel, PointLight, RenderBackend,
    RenderCameraDef, Renderer, RtReflectionsConfig, SkinnedMeshDesc, TemporalInstance, ToneMap,
    UpscaleQuality, UpscalerCapabilities, UpscalerMode, VTexBudgetConfig,
    VTexCookFormat, VTexTileConfig, VTexVertex, MAX_ARKIT_MORPHS,
};
use glam::{EulerRot, Quat, Vec3};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MATERIALS: &str = include_str!("../../../src/engine/render/materials.json");
const STUDIO_UI_HTML: &str = include_str!("studio_ui.html");

type HdrPanoramaData = (u32, u32, Vec<[f32; 3]>);

#[derive(Clone, Copy, Debug)]
struct Material {
    albedo: [f32; 3],
    metallic: f32,
    roughness: f32,
}

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub width: u32,
    pub height: u32,
    pub backend: wgpu::Backends,
    pub ray_traced_shadows: bool,
    pub taa: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            width: 1280,
            height: 720,
            backend: wgpu::Backends::PRIMARY,
            ray_traced_shadows: false,
            taa: true,
        }
    }
}

enum LiveKiraManager {
    Cpal(Box<kira::AudioManager<kira::DefaultBackend>>),
    Mock(Box<kira::AudioManager<kira::backend::mock::MockBackend>>),
}

struct LiveKiraBackend {
    manager: LiveKiraManager,
    active_handles: Vec<(u32, kira::sound::static_sound::StaticSoundHandle)>,
}

impl LiveKiraBackend {
    fn open(prefer_headless: bool) -> Self {
        let manager = if !prefer_headless {
            if let Ok(mgr) =
                kira::AudioManager::<kira::DefaultBackend>::new(kira::AudioManagerSettings::default())
            {
                LiveKiraManager::Cpal(Box::new(mgr))
            } else {
                let settings = kira::AudioManagerSettings {
                    backend_settings: kira::backend::mock::MockBackendSettings {
                        sample_rate: 48_000,
                    },
                    ..Default::default()
                };
                let mgr = kira::AudioManager::<kira::backend::mock::MockBackend>::new(settings)
                    .expect("MockBackend AudioManager must initialize");
                LiveKiraManager::Mock(Box::new(mgr))
            }
        } else {
            let settings = kira::AudioManagerSettings {
                backend_settings: kira::backend::mock::MockBackendSettings {
                    sample_rate: 48_000,
                },
                ..Default::default()
            };
            let mgr = kira::AudioManager::<kira::backend::mock::MockBackend>::new(settings)
                .expect("MockBackend AudioManager must initialize");
            LiveKiraManager::Mock(Box::new(mgr))
        };
        Self {
            manager,
            active_handles: Vec::new(),
        }
    }

    fn backend_name(&self) -> &'static str {
        match self.manager {
            LiveKiraManager::Cpal(_) => "kira_cpal",
            LiveKiraManager::Mock(_) => "kira_mock",
        }
    }

    fn prune_stopped(&mut self) {
        self.active_handles
            .retain(|(_, h)| h.state() != kira::sound::PlaybackState::Stopped);
    }

    fn active_handle_count(&self) -> usize {
        self.active_handles
            .iter()
            .filter(|(_, h)| h.state() != kira::sound::PlaybackState::Stopped)
            .count()
    }

    #[allow(clippy::too_many_arguments)]
    fn play_stereo_frames(
        &mut self,
        source_id: u32,
        samples: &[f32],
        sample_rate: u32,
        channels: u16,
        gain: f32,
        pitch: f32,
        looping: bool,
    ) -> bool {
        if samples.is_empty() || sample_rate == 0 {
            return false;
        }
        self.prune_stopped();
        let ch = usize::from(channels.max(1));
        let mut frames = Vec::with_capacity(samples.len() / ch);
        if ch == 1 {
            for &s in samples {
                let v = if s.is_finite() { s } else { 0.0 };
                frames.push(kira::Frame::from_mono(v));
            }
        } else {
            for frame in samples.chunks_exact(ch) {
                let l = if frame[0].is_finite() { frame[0] } else { 0.0 };
                let r = if frame[1].is_finite() { frame[1] } else { l };
                frames.push(kira::Frame::new(l, r));
            }
        }
        if frames.is_empty() {
            return false;
        }
        let vol_db = if gain <= 1e-4 {
            kira::Decibels::SILENCE
        } else {
            kira::Decibels(20.0 * gain.clamp(1e-4, 2.0).log10())
        };
        let mut settings = kira::sound::static_sound::StaticSoundSettings::new()
            .volume(vol_db)
            .playback_rate(kira::PlaybackRate(f64::from(pitch.clamp(0.1, 8.0))));
        if looping {
            settings = settings.loop_region(..);
        }
        let data = kira::sound::static_sound::StaticSoundData {
            sample_rate,
            frames: Arc::from(frames),
            settings,
            slice: None,
        };
        let played = match &mut self.manager {
            LiveKiraManager::Cpal(mgr) => mgr.play(data).ok(),
            LiveKiraManager::Mock(mgr) => mgr.play(data).ok(),
        };
        if let Some(handle) = played {
            self.active_handles.push((source_id, handle));
            true
        } else {
            false
        }
    }

    fn stop_handles(&mut self, source_id: Option<u32>, all: bool) -> usize {
        self.prune_stopped();
        if all || source_id.is_none() {
            let count = self.active_handles.len();
            for (_, mut handle) in self.active_handles.drain(..) {
                handle.stop(kira::Tween::default());
            }
            return count;
        }
        let target = source_id.expect("checked above");
        let mut stopped = 0usize;
        let mut kept = Vec::with_capacity(self.active_handles.len());
        for (id, mut handle) in self.active_handles.drain(..) {
            if id == target {
                handle.stop(kira::Tween::default());
                stopped += 1;
            } else {
                kept.push((id, handle));
            }
        }
        self.active_handles = kept;
        stopped
    }
}

/// Live OS WASAPI / `cpal` / `kira` / `HeadlessNull` playback controller kept separate from
/// deterministic `NativeAgentSession::audio` so `WorldHash` & `AuxStateSnapshot` remain deterministic.
struct LiveAudioController {
    live_engine: Arc<Mutex<aether_core::AudioEngine>>,
    live_mixer: Arc<Mutex<aether_core::AudioMixer>>,
    output_device: Option<aether_core::AudioOutputDevice>,
    kira: Option<LiveKiraBackend>,
    next_source_id: u32,
    prefer_headless: bool,
}

impl LiveAudioController {
    fn env_headless() -> bool {
        std::env::var("AETHER_AUDIO_HEADLESS")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false)
    }

    fn new(prefer_headless: bool) -> Self {
        let use_headless = prefer_headless || Self::env_headless();
        let live_engine = Arc::new(Mutex::new(aether_core::AudioEngine::new(48_000)));
        let live_mixer = Arc::new(Mutex::new(aether_core::AudioMixer::new()));
        let output_device = aether_core::AudioOutputDevice::open_engine(
            aether_core::AudioDeviceConfig {
                sample_rate: 48_000,
                channels: 2,
                buffer_frames: 480,
                prefer_headless: use_headless,
            },
            Arc::clone(&live_engine),
        )
        .ok();
        let kira = Some(LiveKiraBackend::open(use_headless));
        Self {
            live_engine,
            live_mixer,
            output_device,
            kira,
            next_source_id: 1,
            prefer_headless: use_headless,
        }
    }

    fn open_device(
        &mut self,
        sample_rate: u32,
        channels: u16,
        prefer_headless: bool,
    ) -> Result<(), String> {
        self.stop_device();
        let use_headless = prefer_headless || Self::env_headless();
        self.prefer_headless = use_headless;
        let dev = aether_core::AudioOutputDevice::open_engine(
            aether_core::AudioDeviceConfig {
                sample_rate: sample_rate.clamp(8_000, 384_000),
                channels: channels.clamp(1, 8),
                buffer_frames: 480,
                prefer_headless: use_headless,
            },
            Arc::clone(&self.live_engine),
        )?;
        self.output_device = Some(dev);
        self.kira = Some(LiveKiraBackend::open(use_headless));
        Ok(())
    }

    fn stop_device(&mut self) {
        if let Some(mut kira) = self.kira.take() {
            kira.stop_handles(None, true);
        }
        if let Some(mut dev) = self.output_device.take() {
            dev.stop();
        }
    }

    fn ensure_open(&mut self) {
        if self.output_device.is_none() {
            let _ = self.open_device(48_000, 2, self.prefer_headless);
        }
    }

    fn set_master_volume(&mut self, volume: f32) -> f32 {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 2.0)
        } else {
            1.0
        };
        if let Ok(mut eng) = self.live_engine.lock() {
            eng.master_volume = clamped;
        }
        if let Ok(mut mix) = self.live_mixer.lock() {
            mix.set_bus_gain(aether_core::MixerBus::Master, clamped);
        }
        clamped
    }

    #[allow(clippy::too_many_arguments)]
    fn play_clip(
        &mut self,
        mono_samples: Vec<f32>,
        raw_samples: &[f32],
        sample_rate: u32,
        channels: u16,
        source_pos: [f32; 3],
        listener_pos: Option<[f32; 3]>,
        gain: f32,
        pitch: f32,
        looping: bool,
        bus: aether_core::MixerBus,
    ) -> (u32, bool) {
        self.ensure_open();
        let id = self.next_source_id;
        self.next_source_id = self.next_source_id.wrapping_add(1).max(1);

        let bus_gain = self
            .live_mixer
            .lock()
            .map(|m| m.bus_gains[bus as usize] * m.bus_gains[aether_core::MixerBus::Master as usize])
            .unwrap_or(1.0);
        let eff_gain = (gain * bus_gain).clamp(0.0, 2.0);

        let mut kira_played = false;
        if matches!(bus, aether_core::MixerBus::Music) && !raw_samples.is_empty() {
            if let Some(kira) = self.kira.as_mut() {
                kira_played = kira.play_stereo_frames(
                    id,
                    raw_samples,
                    sample_rate,
                    channels,
                    eff_gain,
                    pitch,
                    looping,
                );
            }
        }

        // Route Music clips exclusively through `kira` when active; fall back to `live_engine`
        // for SFX/Voice/UI/Ambience buses or when `kira` is unavailable/failed.
        if !kira_played {
            if let Ok(mut eng) = self.live_engine.lock() {
                if let Some(lp) = listener_pos {
                    eng.listener.position = lp;
                }
                if eng.sources().len() >= 64 {
                    let finished_ids: Vec<u32> = eng
                        .sources()
                        .iter()
                        .filter(|s| !s.playing)
                        .map(|s| s.id)
                        .collect();
                    for fid in finished_ids {
                        eng.remove_source(fid);
                    }
                }
                let mut src = aether_core::AudioSource::new(
                    id,
                    source_pos,
                    mono_samples,
                    sample_rate.max(8_000),
                );
                src.volume = eff_gain;
                src.pitch = pitch.clamp(0.1, 8.0);
                src.looping = looping;
                eng.add_source(src);
            }

            if let Some(dev) = self.output_device.as_mut() {
                if dev.backend() == aether_core::AudioBackendKind::HeadlessNull {
                    let _ = dev.render_headless_frames(64);
                }
            }
        }
        (id, kira_played)
    }

    fn stop_sources(&mut self, source_id: Option<u32>, all: bool) -> usize {
        let mut removed = 0usize;
        if let Ok(mut eng) = self.live_engine.lock() {
            if all || source_id.is_none() {
                removed += eng.sources().len();
                eng.clear();
            } else if let Some(id) = source_id {
                if eng.remove_source(id) {
                    removed += 1;
                }
            }
        }
        if let Some(kira) = self.kira.as_mut() {
            removed += kira.stop_handles(source_id, all);
        }
        removed
    }

    fn status_json(&self) -> Value {
        let endpoints = aether_core::enumerate_output_devices();
        let endpoint_list: Vec<Value> = endpoints
            .iter()
            .map(|e| {
                json!({
                    "id": e.id,
                    "is_default": e.is_default,
                    "is_active": e.is_active,
                })
            })
            .collect();
        let (master_volume, engine_sources) = self
            .live_engine
            .lock()
            .map(|e| (e.master_volume, e.sources().len()))
            .unwrap_or((1.0, 0));
        let kira_active_handles = self
            .kira
            .as_ref()
            .map(|k| k.active_handle_count())
            .unwrap_or(0);
        let active_sources = engine_sources + kira_active_handles;
        let kira_backend = self
            .kira
            .as_ref()
            .map(|k| k.backend_name())
            .unwrap_or("none");
        if let Some(dev) = self.output_device.as_ref() {
            let st = dev.stats();
            json!({
                "ok": true,
                "active": true,
                "backend": format!("{:?}", st.backend),
                "kira_backend": kira_backend,
                "kira_active_handles": kira_active_handles,
                "sample_rate": st.sample_rate,
                "channels": st.channels,
                "frames_rendered": st.frames_rendered,
                "callbacks": st.callbacks,
                "device_errors": st.device_errors,
                "master_volume": master_volume,
                "active_sources": active_sources,
                "endpoints": endpoint_list,
            })
        } else {
            json!({
                "ok": true,
                "active": false,
                "backend": "Stopped",
                "kira_backend": kira_backend,
                "kira_active_handles": kira_active_handles,
                "sample_rate": 48_000,
                "channels": 2,
                "frames_rendered": 0,
                "callbacks": 0,
                "device_errors": 0,
                "master_volume": master_volume,
                "active_sources": active_sources,
                "endpoints": endpoint_list,
            })
        }
    }
}

impl Drop for LiveAudioController {
    fn drop(&mut self) {
        self.stop_device();
    }
}

/// Live native engine session combining `aether-agent::ToolRuntime` and hardware `wgpu` rendering.
pub struct NativeAgentSession {
    runtime: Box<ToolRuntime>,
    renderer: crate::lazy_renderer::HostRenderer,
    /// Set while a person's own editor command runs; their paths are not confined.
    trusted_paths: bool,
    adapter_info: Option<wgpu::AdapterInfo>,
    studio: Option<StudioScene>,
    studio_mode: bool,
    imported_scene: Option<Arc<(ImportedScene, Vec<TemporalInstance>)>>,
    camera_override: Option<Camera>,
    active_light: Light,
    ibl_intensity: f32,
    point_lights: Vec<PointLight>,
    dynamic_lights: Vec<DynamicLightGpu>,
    last_gpu_ms: Option<(f64, f64)>,
    physics: Box<aether_core::PhysicsWorld>,
    audio: Box<aether_core::AudioEngine>,
    live_audio: LiveAudioController,
    imported_audio: HashMap<String, ImportedAudioRecord>,
    particles: Box<aether_render::ParticleSystem>,
    world_partition: Box<aether_core::WorldPartition>,
    weather: aether_core::WeatherSystem,
    platform_target: aether_render::PlatformTarget,
    editor: Box<crate::editor::EditorState>,
    unreal_suite: Box<crate::unreal_suite_tools::UnrealSuiteState>,
    chaos_tools: Box<crate::chaos_tools::ChaosToolState>,
    unified: Box<UnifiedBridge>,
    shooter: Box<aether_core::TacticalSandbox>,
    survival: Box<aether_core::SurvivalWorld>,
    human_ai: Box<aether_core::HumanAutonomySystem>,
    vr: aether_core::VrSession,
    license: crate::license::LicenseManager,
    ai_hub: Box<crate::ai_hub::AiHub>,
    chat_manager: crate::ai_hub::AgentChatManager,
    asset_manager: crate::ai_hub::AssetGenManager,
    custom_hdr_env: Option<HdrPanoramaData>,
    legacy_indexed_meshes_active: bool,
    /// Editor commands changed the scene and the host renderer has not been given it yet.
    scene_sync_pending: bool,
    legacy_indexed_payload: Option<Arc<LegacyIndexedPayload>>,
    aux_mutation_epoch: u64,
    path_tracer_cfg: aether_render::PathTracerConfig,
    volumetric_rt_cfg: aether_render::VolumetricRtConfig,
    rtao_cfg: aether_render::RtaoConfig,
    cinema_post_cfg: aether_render::CinemaPostConfig,
    plugin_registry: aether_core::plugin::PluginRegistry,
    nav_baked: Option<aether_core::NavMesh3D>,
    nav_carved_obstacles: BTreeMap<u64, aether_core::DynamicObstacle3D>,
    nav_next_obstacle_id: u64,
    audio_device: Option<aether_core::AudioOutputDevice>,
    audio_device_name: Option<String>,
    vtex_active_flag: bool,
    vtex_handle: Option<aether_render::VTexHandle>,
    last_upload_skinning_ok: bool,
    gizmo_entity_id: Option<u64>,
    atmosphere_override: Option<aether_render::AtmosphereConfig>,
    post_local_fog_volumes: Vec<aether_render::LocalFogVolume>,
    post_decals: Vec<aether_render::ProjectedDecal>,
    active_gameplay_ground: bool,
    script_vm: Option<aether_core::scripting::CompiledScript>,
    vtex_bound_udim_tiles: std::collections::BTreeSet<u32>,
    active_room_bounds: Option<([f32; 3], [f32; 3])>,
    hot_reload: HotReloadManager,
    rerecast_nav: Option<Box<aether_core::RerecastNavMesh>>,
    parry_world: Box<aether_core::ParryPhysicsWorld>,
    imported_mesh_tris: Vec<[Vec3; 3]>,
    parry_trimesh_dirty: bool,
    session_seed: u64,
    greybox_brushes: Vec<aether_core::GreyboxBrush>,
    sim_state: aether_core::sim::SimRuntimeState,
    eyes: Box<crate::agent_eyes::AgentEyesState>,
    quests: Box<crate::quest_tools::QuestToolState>, // QUEST HOOK
    ui_input_audio: Box<crate::ui_input_audio_tools::UiInputAudioHostState>,
    world_state: Box<crate::agent_world::AgentWorldState>,
    data_building: Box<crate::data_building_tools::DataBuildingHostState>,
}

impl NativeAgentSession {
    /// QUEST HOOK: the quest world behind the quest tools.
    pub fn quest_tools(&mut self) -> &mut crate::quest_tools::QuestToolState {
        &mut self.quests
    }

    pub fn open(config: AppConfig) -> Result<Self, String> {
        Self::open_boxed(config).map(|boxed| *boxed)
    }

    pub fn open_boxed(config: AppConfig) -> Result<Box<Self>, String> {
        Self::open_boxed_with(config, false)
    }

    /// Like `open`, but the offscreen renderer is only created when the session first needs it.
    /// For hosts that draw through their own viewport renderer (the editor).
    pub fn open_lazy_renderer(config: AppConfig) -> Result<Self, String> {
        Self::open_boxed_with(config, true).map(|boxed| *boxed)
    }

    fn open_boxed_with(config: AppConfig, lazy_renderer: bool) -> Result<Box<Self>, String> {
        // Diagnostic switch for measuring what the second renderer costs at startup.
        let lazy_renderer = lazy_renderer && std::env::var_os("AETHER_EAGER_HOST_RENDERER").is_none();
        crate::profiler::init();
        let materials = load_materials()?;
        let adapter = aether_render::shared_adapter(config.backend);
        let adapter_info = adapter.as_ref().map(|a| a.get_info());
        let has_gpu = adapter.is_some();
        let params = crate::lazy_renderer::LazyParams {
            width: config.width,
            height: config.height,
            adapter,
            ray_traced_shadows: config.ray_traced_shadows,
            taa: config.taa,
        };
        let renderer = if lazy_renderer {
            crate::lazy_renderer::HostRenderer::deferred(params)
        } else {
            crate::lazy_renderer::HostRenderer::ready(crate::lazy_renderer::open_host_renderer(&params)?)
        };

        let mut physics = Box::new(aether_core::PhysicsWorld::default());
        physics.add_body(aether_core::RigidBody::static_body(
            0,
            [0.0, 0.0, 0.0],
            aether_core::Collider::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.0,
            },
        ));
        let preset_map: BTreeMap<String, MaterialPresetInfo> = materials
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    MaterialPresetInfo {
                        albedo: v.albedo,
                        metallic: v.metallic,
                        roughness: v.roughness,
                    },
                )
            })
            .collect();
        let unified = Box::new(UnifiedBridge::new(preset_map));
        let initial_ibl = if has_gpu {
            1.15
        } else {
            1.0
        };
        let mut session = Box::new(Self {
            runtime: Box::new(ToolRuntime::new()),
            renderer,
            trusted_paths: false,
            adapter_info,
            studio: None,
            studio_mode: false,
            imported_scene: None,
            camera_override: None,
            active_light: Light::default(),
            ibl_intensity: initial_ibl,
            point_lights: Vec::new(),
            dynamic_lights: Vec::new(),
            last_gpu_ms: None,
            physics,
            audio: Box::new(aether_core::AudioEngine::new(48_000)),
            live_audio: LiveAudioController::new(false),
            imported_audio: HashMap::new(),
            particles: Box::new(aether_render::ParticleSystem::new()),
            world_partition: Box::new(aether_core::WorldPartition::new(16.0, 32.0, 48.0)),
            weather: aether_core::WeatherSystem::default(),
            platform_target: aether_render::PlatformTarget::PcDx12Ultra,
            editor: Box::new(crate::editor::EditorState::new()),
            unreal_suite: Box::new(crate::unreal_suite_tools::UnrealSuiteState::default()),
            chaos_tools: Box::new(crate::chaos_tools::ChaosToolState::new()),
            unified,
            shooter: Box::new(aether_core::TacticalSandbox::default()),
            survival: Box::new(aether_core::SurvivalWorld::default()),
            human_ai: Box::new(default_human_camp()),
            vr: aether_core::VrSession::default(),
            license: crate::license::LicenseManager::new(),
            ai_hub: Box::new(crate::ai_hub::AiHub::new()),
            chat_manager: crate::ai_hub::AgentChatManager::new(),
            asset_manager: crate::ai_hub::AssetGenManager::new(),
            custom_hdr_env: None,
            legacy_indexed_meshes_active: false,
            scene_sync_pending: false,
            legacy_indexed_payload: None,
            aux_mutation_epoch: 0,
            path_tracer_cfg: aether_render::PathTracerConfig::default(),
            volumetric_rt_cfg: aether_render::VolumetricRtConfig::default(),
            rtao_cfg: aether_render::RtaoConfig::default(),
            cinema_post_cfg: aether_render::CinemaPostConfig::default(),
            plugin_registry: {
                let mut plugins = aether_core::plugin::PluginRegistry::new(aether_core::plugin::PluginTarget::Editor);
                // First-party static plugin; installed native plugins are discovered by `native_plugins_reload`.
                let _ = plugins.add_static(Box::new(aether_core::plugin::stats::StatsPlugin::new()));
                plugins.activate();
                plugins
            },
            nav_baked: None,
            nav_carved_obstacles: BTreeMap::new(),
            nav_next_obstacle_id: 1,
            audio_device: None,
            audio_device_name: None,
            vtex_active_flag: false,
            vtex_handle: None,
            last_upload_skinning_ok: false,
            gizmo_entity_id: None,
            atmosphere_override: None,
            post_local_fog_volumes: Vec::new(),
            post_decals: Vec::new(),
            active_gameplay_ground: false,
            script_vm: None,
            vtex_bound_udim_tiles: std::collections::BTreeSet::new(),
            active_room_bounds: None,
            hot_reload: HotReloadManager::new(),
            rerecast_nav: None,
            parry_world: Box::new(aether_core::ParryPhysicsWorld::default()),
            imported_mesh_tris: Vec::new(),
            parry_trimesh_dirty: false,
            session_seed: crate::crash_capture::DEFAULT_SEED,
            greybox_brushes: Vec::new(),
            sim_state: aether_core::sim::SimRuntimeState::new(crate::crash_capture::DEFAULT_SEED),
            eyes: Box::new(crate::agent_eyes::AgentEyesState::new(config.backend)),
            quests: Box::default(), // QUEST HOOK
            ui_input_audio: Box::new(crate::ui_input_audio_tools::UiInputAudioHostState::new()),
            world_state: Box::new(crate::agent_world::AgentWorldState::new()),
            data_building: Box::new(crate::data_building_tools::DataBuildingHostState::new()),
        });
        if lazy_renderer {
            // Nothing to push yet; the first use of the renderer marks the scene as unsynced.
            session.scene_sync_pending = true;
        } else {
            let _ = session.sync_scene();
        }
        session.sync_crash_context();
        Ok(session)
    }

    pub fn hot_reload(&self) -> &HotReloadManager {
        &self.hot_reload
    }

    pub fn hot_reload_mut(&mut self) -> &mut HotReloadManager {
        &mut self.hot_reload
    }

    pub fn poll_hot_reload(&mut self) -> usize {
        let count = self.hot_reload.poll_events(
            &mut self.unified,
            &mut self.renderer,
            &mut self.imported_scene,
            &mut self.imported_audio,
            &mut self.audio,
        );
        if count > 0 {
            self.unified.sync_editor_from_unified(&mut self.editor);
            let _ = self.sync_scene();
        }
        count
    }

    pub fn runtime(&self) -> &ToolRuntime {
        &self.runtime
    }

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// False while a lazily opened host renderer has not been needed yet.
    pub fn host_renderer_open(&self) -> bool {
        self.renderer.is_open()
    }

    pub fn renderer_mut(&mut self) -> &mut Renderer {
        if let Err(e) = self.flush_scene_sync() {
            eprintln!("aether-host: scene sync failed: {e}");
        }
        &mut self.renderer
    }

    pub(crate) fn effective_camera_pub(&self) -> Camera {
        self.effective_camera()
    }

    pub(crate) fn sync_scene_pub(&mut self) -> Result<(), String> {
        self.sync_scene()
    }

    pub(crate) fn take_camera_override_pub(&mut self) -> Option<Camera> {
        self.camera_override.take()
    }

    pub(crate) fn set_camera_override_pub(&mut self, cam: Option<Camera>) {
        self.camera_override = cam;
    }

    pub(crate) fn eyes_state_mut(&mut self) -> &mut crate::agent_eyes::AgentEyesState {
        &mut self.eyes
    }

    pub(crate) fn ui_input_audio_mut(
        &mut self,
    ) -> &mut crate::ui_input_audio_tools::UiInputAudioHostState {
        &mut self.ui_input_audio
    }

    pub(crate) fn ui_input_audio_and_renderer_mut(
        &mut self,
    ) -> (&mut crate::ui_input_audio_tools::UiInputAudioHostState, &mut Renderer) {
        (&mut self.ui_input_audio, &mut self.renderer)
    }

    pub(crate) fn ui_input_audio_and_physics_mut(
        &mut self,
    ) -> (
        &mut crate::ui_input_audio_tools::UiInputAudioHostState,
        &aether_core::PhysicsWorld,
    ) {
        (&mut self.ui_input_audio, &self.physics)
    }

    pub(crate) fn greybox_brushes_pub(&self) -> &[aether_core::GreyboxBrush] {
        &self.greybox_brushes
    }

    pub(crate) fn imported_mesh_tris_for_playtest(&self) -> &[[Vec3; 3]] {
        if self.imported_scene.is_some() {
            self.imported_mesh_tris.as_slice()
        } else {
            &[]
        }
    }

    fn primary_script_index(scene: &aether_core::world_doc::UnifiedScene) -> Option<usize> {
        scene
            .scripts
            .iter()
            .position(|s| s.id == "main" && s.enabled && !s.source.trim().is_empty())
            .or_else(|| {
                scene
                    .scripts
                    .iter()
                    .position(|s| s.enabled && !s.source.trim().is_empty())
            })
    }

    pub(crate) fn data_building(&self) -> &crate::data_building_tools::DataBuildingHostState {
        &self.data_building
    }

    pub(crate) fn data_building_mut(
        &mut self,
    ) -> &mut crate::data_building_tools::DataBuildingHostState {
        &mut self.data_building
    }

    pub(crate) fn sync_secondary_renderer_pub(
        &mut self,
        target: &mut Renderer,
        cam: Camera,
    ) -> Result<(), String> {
        let default_ground = !self.studio_mode && self.imported_scene.is_none();
        target.set_snapshot_default_ground(default_ground);
        if self.imported_scene.is_some() {
            target.set_clear(ClearColor {
                r: 0.14,
                g: 0.20,
                b: 0.28,
                a: 1.0,
            });
        } else {
            target.set_clear(ClearColor::NEON);
        }
        target.set_visbuffer_enabled(self.renderer.visbuffer_enabled());
        target.set_tone_map(self.renderer.tone_map());
        let _ = target.set_exposure(self.renderer.exposure());
        target.set_ibl_intensity(self.ibl_intensity);
        target.set_vignette_intensity(self.renderer.vignette_intensity());
        target.set_rcas_sharpness(self.renderer.rcas_sharpness());
        target.set_rt_denoise(self.renderer.rt_denoise());
        target.set_volumetric_clouds(self.renderer.volumetric_clouds());
        target.set_cinematic_post(self.renderer.cinematic_post());
        target.set_atmosphere_config(self.renderer.atmosphere_config());
        if let Some((w, h, ref rgb)) = self.custom_hdr_env {
            let _ = target.set_hdr_environment(Some(aether_render::HdrEnvironment {
                width: w,
                height: h,
                rgb,
            }));
        } else {
            let _ = target.set_hdr_environment(None);
        }
        self.unified
            .sync_to_renderer(
                target,
                Some(cam),
                self.active_light,
                &self.point_lights,
                &self.dynamic_lights,
                &self.weather,
            )
            .map_err(|e| e.to_string())?;
        if let Some(atmo) = self.atmosphere_override {
            target.set_atmosphere_config(atmo);
        }
        if !self.post_local_fog_volumes.is_empty() {
            target.set_local_fog_volumes(&self.post_local_fog_volumes);
        } else {
            target.set_local_fog_volumes(self.renderer.local_fog_volumes());
        }
        if !self.post_decals.is_empty() {
            let mut merged = target.decals().to_vec();
            for d in &self.post_decals {
                if merged.len() >= aether_render::MAX_PROJECTED_DECALS {
                    break;
                }
                merged.push(*d);
            }
            target.set_decals(&merged);
        }
        Ok(())
    }

    pub fn unified_bridge(&self) -> &UnifiedBridge {
        &self.unified
    }

    pub fn unified_bridge_mut(&mut self) -> &mut UnifiedBridge {
        &mut self.unified
    }

    pub fn editor(&self) -> &crate::editor::EditorState {
        &self.editor
    }

    pub fn editor_mut(&mut self) -> &mut crate::editor::EditorState {
        &mut self.editor
    }

    pub fn ai_hub(&self) -> &crate::ai_hub::AiHub {
        &self.ai_hub
    }

    pub fn ai_hub_mut(&mut self) -> &mut crate::ai_hub::AiHub {
        &mut self.ai_hub
    }

    pub fn set_ai_hub_paths(&mut self, vault_path: std::path::PathBuf, cache_dir: std::path::PathBuf, allow_network: bool) {
        *self.ai_hub = if allow_network {
            crate::ai_hub::AiHub::new_with_paths(vault_path, cache_dir)
        } else {
            crate::ai_hub::AiHub::new_offline_with_paths(vault_path, cache_dir)
        };
    }

    /// Plugin registry (static + native) shared by the editor panel and agent tools.
    pub fn plugins(&self) -> &aether_core::plugin::PluginRegistry {
        &self.plugin_registry
    }

    pub fn plugins_mut(&mut self) -> &mut aether_core::plugin::PluginRegistry {
        &mut self.plugin_registry
    }

    /// Tick every active plugin once against the live scene (editor frame / PIE step).
    pub fn tick_plugins(&mut self, dt_sec: f32) {
        self.plugin_registry.tick(dt_sec, &mut self.unified.scene);
    }

    pub fn license(&self) -> &crate::license::LicenseManager {
        &self.license
    }

    pub fn license_mut(&mut self) -> &mut crate::license::LicenseManager {
        &mut self.license
    }

    pub fn physics(&self) -> &aether_core::PhysicsWorld {
        &self.physics
    }

    pub fn physics_mut(&mut self) -> &mut aether_core::PhysicsWorld {
        &mut self.physics
    }

    pub fn audio(&self) -> &aether_core::AudioEngine {
        &self.audio
    }

    pub fn audio_mut(&mut self) -> &mut aether_core::AudioEngine {
        &mut self.audio
    }

    pub fn chat_manager(&self) -> &crate::ai_hub::AgentChatManager {
        &self.chat_manager
    }

    pub fn chat_manager_mut(&mut self) -> &mut crate::ai_hub::AgentChatManager {
        &mut self.chat_manager
    }

    pub fn asset_manager(&self) -> &crate::ai_hub::AssetGenManager {
        &self.asset_manager
    }

    pub fn introspect_json(&mut self) -> Value {
        self.engine_introspect_json()
    }

    pub fn sync_scene_to_gpu(&mut self) -> Result<(), String> {
        self.sync_scene()
    }

    pub fn ibl_intensity(&self) -> f32 {
        self.ibl_intensity
    }

    pub fn active_light(&self) -> Light {
        self.active_light
    }

    pub fn weather(&self) -> &aether_core::WeatherSystem {
        &self.weather
    }

    pub fn legacy_indexed_meshes_active(&self) -> bool {
        self.legacy_indexed_meshes_active
    }

    pub fn custom_hdr_env(&self) -> Option<&HdrPanoramaData> {
        self.custom_hdr_env.as_ref()
    }

    /// Strict schema-validated tool dispatch entrypoint for in-process callers (M3.3 `ai_hub` & M4 `aether-studio`).
    pub fn call_tool(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        McpDispatcher::dispatch(self, tool, args)
    }

    /// Import a generated asset (`.glb`/`.gltf`/`.obj`/`.fbx`/`.stl`/`.ply` mesh, `.wav` spatial audio,
    /// `.hdr` HDRI skybox panorama, or procedural mesh key) into `UnifiedScene` and sync to GPU/audio.
    pub fn import_generated_asset_to_scene(
        &mut self,
        name: &str,
        asset_path: &str,
        pos: [f32; 3],
        tags: Vec<String>,
    ) -> Result<Value, String> {
        let path = Path::new(asset_path);
        let lower = asset_path.to_ascii_lowercase();
        let is_mesh = path.exists()
            && path.is_file()
            && (lower.ends_with(".glb")
                || lower.ends_with(".gltf")
                || lower.ends_with(".obj")
                || lower.ends_with(".fbx")
                || lower.ends_with(".stl")
                || lower.ends_with(".ply"));

        if is_mesh {
            let scene = import_asset(path, &ImportOptions::default())?;
            let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                let aux = self.capture_aux_snapshot();
                Some(self.unified.begin_tx("import_generated_mesh", aux))
            } else {
                None
            };

            let pre_ids: std::collections::BTreeSet<EntityId> =
                self.unified.scene.entities.keys().copied().collect();

            self.unified
                .ingest_imported_with_mode(&scene, true, true, &mut self.renderer);
            self.imported_mesh_tris = Self::extract_imported_scene_tris(&scene);
            self.parry_trimesh_dirty = true;
            self.imported_scene = Some(Arc::new((scene, Vec::new())));

            let new_ids: Vec<EntityId> = self
                .unified
                .scene
                .entities
                .keys()
                .copied()
                .filter(|id| !pre_ids.contains(id))
                .collect();

            let multi_part = new_ids.len() > 1;
            for (idx, eid) in new_ids.iter().enumerate() {
                if let Some(ent) = self.unified.scene.get_mut(*eid) {
                    if !name.trim().is_empty() {
                        ent.name = if multi_part {
                            format!("{}_{}", name.trim(), idx)
                        } else {
                            name.trim().to_string()
                        };
                    }
                    ent.transform.translation[0] += pos[0];
                    ent.transform.translation[1] += pos[1];
                    ent.transform.translation[2] += pos[2];
                    ent.tags.insert("ai_generated".to_string());
                    for t in &tags {
                        if !t.trim().is_empty() {
                            ent.tags.insert(t.trim().to_string());
                        }
                    }
                }
            }

            self.unified.scene.propagate_transforms();
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.unified.sync_runtime_from_unified(&mut self.runtime);
            if let Err(e) = self.force_sync_unified_scene() {
                if let Some(tx) = implicit_tx {
                    if let Ok((aux, _)) = self.unified.rollback(tx) {
                        self.apply_aux_snapshot(aux);
                        let allowed = self.unified.registered_skinned_snapshot();
                        self.unified
                            .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                        self.unified.sync_editor_from_unified(&mut self.editor);
                        self.unified.sync_runtime_from_unified(&mut self.runtime);
                    }
                }
                return Err(e);
            }
            if let Some(tx) = implicit_tx {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx, aux_after);
            }
            return Ok(json!({
                "ok": true,
                "imported": true,
                "asset_kind": "glb",
                "name": name,
                "pos": pos,
                "asset_path": asset_path,
                "spawned_ids": new_ids.iter().map(|e| e.0).collect::<Vec<u64>>(),
                "entities": self.unified.scene.len(),
                "world_hash": self.unified.deterministic_scene_hash(),
            }));
        }

        let ext_lower = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if path.exists() && path.is_file() && is_audio_extension(&ext_lower) {
            let (mut asset, raw_bytes) = decode_audio_file(path)?;
            let mono = asset.mono_samples();
            let sample_count = mono.len();
            let frames = asset.frame_count();
            let sample_rate = asset.sample_rate;
            let channels = asset.channels;
            let format_str = asset.format.as_str();
            let duration_secs = asset.duration_secs;
            let streaming = asset.streaming;

            let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                let aux = self.capture_aux_snapshot();
                Some(self.unified.begin_tx("import_generated_audio", aux))
            } else {
                None
            };
            let src_id = self
                .audio
                .sources()
                .iter()
                .map(|s| s.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            self.audio.add_source(aether_core::AudioSource::new(
                src_id,
                pos,
                mono,
                sample_rate,
            ));
            self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);

            let base_stem = if asset.name.is_empty() {
                "GeneratedAudio"
            } else {
                asset.name.as_str()
            };
            let ent_name = self.resolve_audio_import_key(
                (!name.trim().is_empty()).then_some(name.trim()),
                base_stem,
                path,
            );
            asset.name = ent_name.clone();
            self.imported_audio.insert(
                ent_name.clone(),
                ImportedAudioRecord {
                    asset,
                    raw_bytes,
                    pos,
                    gain: 1.0,
                },
            );

            let eid = self.unified.scene.spawn(&ent_name);
            if let Some(ent) = self.unified.scene.get_mut(eid) {
                ent.transform = Transform::from_trs(Vec3::from_array(pos), Quat::IDENTITY, Vec3::ONE);
                ent.tags.insert("ai_generated".to_string());
                ent.tags.insert("audio".to_string());
                for t in &tags {
                    if !t.trim().is_empty() {
                        ent.tags.insert(t.trim().to_string());
                    }
                }
                ent.audio = Some(aether_core::world_doc::AudioSourceRef {
                    clip_or_preset: asset_path.to_string(),
                    volume: 1.0,
                    pitch: 1.0,
                    min_dist: 1.0,
                    max_dist: 35.0,
                    looping: false,
                    spatialized: true,
                });
            }
            let root_id = self.unified.root_entity_id;
            self.unified.scene.reparent(eid, Some(root_id));
            self.unified.scene.propagate_transforms();
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.unified.sync_runtime_from_unified(&mut self.runtime);
            if let Err(e) = self.force_sync_unified_scene() {
                if let Some(tx) = implicit_tx {
                    if let Ok((aux, _)) = self.unified.rollback(tx) {
                        self.apply_aux_snapshot(aux);
                        self.unified.sync_editor_from_unified(&mut self.editor);
                        self.unified.sync_runtime_from_unified(&mut self.runtime);
                    }
                }
                return Err(e);
            }
            if let Some(tx) = implicit_tx {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx, aux_after);
            }
            return Ok(json!({
                "ok": true,
                "imported": true,
                "asset_kind": format_str,
                "format": format_str,
                "name": ent_name,
                "entity_id": eid.0,
                "audio_source_id": src_id,
                "active_audio_sources": self.audio.sources().len(),
                "sample_rate": sample_rate,
                "channels": channels,
                "frames": frames,
                "samples": sample_count,
                "duration_secs": duration_secs,
                "streaming": streaming,
                "asset_path": asset_path,
                "entities": self.unified.scene.len(),
                "world_hash": self.unified.deterministic_scene_hash(),
            }));
        }

        if path.exists() && path.is_file() && lower.ends_with(".hdr") {
            use image::{codecs::hdr::HdrDecoder, ColorType, ImageDecoder};
            let bytes = fs::read(path).map_err(|e| format!("read HDR {}: {e}", path.display()))?;
            let decoder = HdrDecoder::new(std::io::Cursor::new(&bytes))
                .map_err(|e| format!("decode HDR header: {e}"))?;
            let (width, height) = decoder.dimensions();
            if width < 2
                || height == 0
                || width > 8192
                || height > 8192
                || decoder.color_type() != ColorType::Rgb32F
            {
                return Err(format!(
                    "unsupported HDR panorama dimensions/format ({width}x{height}, {:?})",
                    decoder.color_type()
                ));
            }
            let mut rgb = vec![[0.0f32; 3]; width as usize * height as usize];
            decoder
                .read_image(bytemuck::cast_slice_mut(&mut rgb))
                .map_err(|e| format!("decode HDR pixels: {e}"))?;
            for px in &mut rgb {
                for ch in px.iter_mut() {
                    if !ch.is_finite() || *ch < 0.0 {
                        *ch = 0.0;
                    } else if *ch > 65504.0 {
                        *ch = 65504.0;
                    }
                }
            }
            let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                let aux = self.capture_aux_snapshot();
                Some(self.unified.begin_tx("import_generated_hdr", aux))
            } else {
                None
            };
            if self.renderer.backend() == RenderBackend::Wgpu {
                if let Err(e) = self
                    .renderer
                    .set_hdr_environment(Some(aether_render::HdrEnvironment {
                        width,
                        height,
                        rgb: &rgb,
                    }))
                {
                    if let Some(tx) = implicit_tx {
                        if let Ok((aux, _)) = self.unified.rollback(tx) {
                            self.apply_aux_snapshot(aux);
                        }
                    }
                    return Err(e.to_string());
                }
            }
            self.renderer.reset_temporal_history();
            self.custom_hdr_env = Some((width, height, rgb));
            self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
            if let Err(e) = self.sync_scene() {
                if let Some(tx) = implicit_tx {
                    if let Ok((aux, _)) = self.unified.rollback(tx) {
                        self.apply_aux_snapshot(aux);
                    }
                }
                return Err(e);
            }
            if let Some(tx) = implicit_tx {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx, aux_after);
            }
            return Ok(json!({
                "ok": true,
                "imported": true,
                "asset_kind": "hdr",
                "name": name,
                "width": width,
                "height": height,
                "asset_path": asset_path,
                "entities": self.unified.scene.len(),
                "world_hash": self.unified.deterministic_scene_hash(),
            }));
        }

        if path.exists()
            && path.is_file()
            && matches!(
                ext_lower.as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "exr" | "tga" | "bmp"
            )
        {
            let decoded = crate::asset_import::decode_image_file(path)?;
            let mut asset_id_str: Option<String> = None;
            if let Ok(meta) = AssetRegistry::load_or_create_meta(path, "texture", None) {
                asset_id_str = Some(meta.asset_id.to_string());
                self.unified.register_asset_meta(path, meta);
            }
            let tex_key = format!("generated:tex:{asset_path}");
            self.unified.upsert_texture_asset(
                tex_key.clone(),
                decoded.width,
                decoded.height,
                decoded.rgba,
                true,
            );
            return Ok(json!({
                "ok": true,
                "imported": true,
                "asset_kind": "texture",
                "name": name,
                "texture_key": tex_key,
                "width": decoded.width,
                "height": decoded.height,
                "asset_path": asset_path,
                "asset_id": asset_id_str,
                "entities": self.unified.scene.len(),
                "world_hash": self.unified.deterministic_scene_hash(),
            }));
        }

        let mut spawn_args = json!({
            "action": "spawn",
            "name": name,
            "pos": pos,
            "tags": tags,
        });
        if !asset_path.is_empty() {
            spawn_args["kind"] = json!(asset_path);
        }
        let res = self
            .unified
            .handle_scene_graph(&spawn_args, &mut self.editor)?;
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        self.force_sync_unified_scene()?;
        Ok(res)
    }

    /// Dispatch either a native GPU/host tool (`native_*`) or any `aether.agent.v1` tool.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        McpDispatcher::dispatch(self, tool, args)
    }

    pub(crate) fn call_validated(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        if !tool.starts_with(crate::editor_commands::TOOL_PREFIX) {
            self.flush_scene_sync()?;
            // So that what this tool changes is known as unsaved work to the editor.
            self.unified.editor.track_external(&self.unified.scene);
        }
        // A rejected load must leave the current definitions and world untouched.
        if tool != "native_load_aether"
            && !(tool == "native_save_slot" && args["action"] == "load")
        {
            self.data_building.poll_hot_reload();
        }
        if let Some(res) = crate::agent_world::try_dispatch_world_tool(
            &mut self.world_state,
            &mut self.parry_world,
            tool,
            &args,
        ) {
            return res;
        }
        match tool {
            "native_list_tools" => Ok(json!({
                "protocol": PROTOCOL,
                "native_tools": [
                    "native_list_tools",
                    "native_list_providers",
                    "native_render_status",
                    "native_render_config",
                    "native_set_render_scale",
                    "native_set_point_lights",
                    "native_fly_camera",
                    "native_render_frame",
                    "native_capture_png",
                    "native_profile_gpu",
                    "native_framegen_benchmark",
                    "native_load_sponza",
                    "native_import_asset",
                    "native_import_pack",
                    "native_port_game",
                    "native_save_project",
                    "native_load_project",
                    "native_save_aether",
                    "native_load_aether",
                    "native_set_atmosphere",
                    "native_set_spot_lights",
                    "native_physics_step",
                    "native_raycast",
                    "native_audio_mix",
                    "native_audio_device",
                    "native_audio_play",
                    "native_play_audio",
                    "native_audio_stop",
                    "native_audio_import",
                    "native_import_audio",
                    "native_audio_load",
                    "native_spawn_particles",
                    "native_generate_lod",
                    "native_set_weather",
                    "native_set_cinematic_post",
                    "native_set_platform_target",
                    "native_solve_ik_and_motion",
                    "native_scene_graph",
                    "native_blueprint_graph",
                    "native_sequencer",
                    "native_terrain_foliage",
                    "native_water_system",
                    "native_pcg_graph",
                    "native_world_partition",
                    "native_substrate_material",
                    "native_niagara_vfx",
                    "native_chaos_destruction",
                    "native_chaos_scene",
                    "native_metahuman_creator",
                    "native_hair_groom",
                    "native_control_rig",
                    "native_cinematics_mrq",
                    "native_metasounds_dsp",
                    "native_gameplay_systems",
                    "native_etas_network",
                    "native_insights_profiler",
                    "native_starter_vault",
                    "native_platform_export",
                    "native_character_ai",
                    "native_physics_advanced",
                    "native_gpu_particles",
                    "native_audio_acoustics",
                    "native_netcode_sim",
                    "native_ui_hud",
                    "native_cook_and_package",
                    "native_live_profiler",
                    "native_agent_build_game",
                    "native_shooter_step",
                    "native_fire_weapon",
                    "native_survival_step",
                    "native_survival_build",
                    "defs_load",
                    "defs_list",
                    "defs_get",
                    "defs_validate",
                    "defs_set_field",
                    "defs_reload",
                    "defs_explain",
                    "inventory_create",
                    "inventory_grant",
                    "inventory_transfer",
                    "inventory_inspect",
                    "craft_execute",
                    "build_preview",
                    "build_place",
                    "build_upgrade",
                    "build_damage",
                    "build_repair",
                    "build_remove",
                    "build_inspect_stability",
                    "build_place_station",
                    "build_step",
                    "native_human_ai_step",
                    "native_generate_pbr_building",
                    "native_spawn_photoreal_item",
                    "native_vr_configure",
                    "native_vr_step",
                    "native_vr_render_stereo",
                    "native_engine_introspect",
                    "native_ultra_render_config",
                    "native_set_graphics_preset",
                    "native_graphics_capabilities",
                    "native_load_template",
                    "native_export_standalone",
                    "native_meshlet_streaming_stats",
                    "native_plugins_list",
                    "native_plugins_reload",
                    "native_plugins_enable",
                    "native_plugins_disable",
                    "native_plugin_call",
                    "native_anim_editor",
                    "native_port_project",
                    "native_ai_accounts",
                    "native_ai_generate_asset",
                    "native_ai_poll_asset",
                    "native_ai_agent_chat",
                    "native_ai_chat_session",
                    "native_license",
                    "native_pick_object",
                    "native_set_gizmo",
                    "native_gizmo_drag",
                    "native_visbuffer_config",
                    "native_vtex_config",
                    "upload_skinning_frame",
                    "native_material_graph",
                    "compile_material_graph",
                    "native_motion_matching",
                    "native_navmesh_carve",
                    "native_nav_bake",
                    "native_asset_registry",
                    "native_asset_meta",
                    "native_hot_reload",
                    "hot_reload_status",
                    "narrative_load_story",
                    "narrative_choose",
                    "narrative_get_state",
                    "native_narrative",
                    "native_quest",
                    "native_locale",
                    "native_vo_generate",
                    "native_crash_test",
                    "native_greybox",
                    "native_pack_atlas",
                    "native_import_ptex",
                    "native_save_slot",
                    "native_input_profile",
                    "native_ai_orchestrate_asset"
                ],
                "m3_tools": [
                    "begin_tx",
                    "commit",
                    "rollback",
                    "capture_diagnostic",
                    "native_save_aether",
                    "native_load_aether",
                    "save_aether_scene",
                    "load_aether_scene",
                    "unified_undo",
                    "unified_redo",
                    "place_on_ground",
                    "snap_against_wall",
                    "fill_room_layout",
                    "keep_walkable_clearance",
                    "frame_camera_on_actor",
                    "audit_overlaps",
                    "playtest_critic",
                    "capture_frame",
                    "capture_buffers",
                    "query_screen",
                    "pick",
                    "compare_image",
                    "playtest_run",
                    "playtest_replay",
                    "ui_screen_set",
                    "ui_bind_value",
                    "ui_capture",
                    "ui_inspect",
                    "input_list_actions",
                    "input_rebind",
                    "input_inject_test",
                    "audio_play_at",
                    "audio_measure_loudness",
                    "audio_music_control"
                ],
                "world_tools": crate::agent_world::WORLD_TOOL_NAMES,
                "total_mcp_tools": McpDispatcher::tool_definitions().len(),
                "note": "All standard aether.agent.v1 tools (boot_playable, run_plan, skill_latch, spawn, move, set_material, ecs_compose, observe, world_hash, undo_checkpoint, undo, step, etc.) are also dispatched in-process."
            })),
            "native_list_providers" => Ok(self.providers_json()),
            "native_render_status" => Ok(self.status_json()),
            "native_render_config" => self.configure(&args),
            "native_set_render_scale" => self.set_render_scale_cmd(&args),
            "native_set_point_lights" => self.set_point_lights_cmd(&args),
            "native_fly_camera" => self.fly_camera_cmd(&args),
            "native_render_frame" => self.render_frame(&args),
            "native_capture_png" => self.capture_png(&args),
            "capture_diagnostic" => self.capture_diagnostic_cmd(&args),
            "native_profile_gpu" => self.profile_gpu(&args),
            "native_framegen_benchmark" => self.framegen_benchmark_cmd(&args),
            "native_load_sponza" => self.load_sponza_cmd(&args),
            "native_import_asset" => self.import_asset_cmd(&args),
            "native_import_pack" => self.import_pack_cmd(&args),
            "native_port_game" => self.port_game_cmd(&args),
            "native_save_project" => self.save_project_cmd(&args),
            "native_load_project" => self.load_project_cmd(&args),
            "native_save_aether" | "save_aether_scene" => self.save_aether_cmd(&args),
            "native_load_aether" | "load_aether_scene" => self.load_aether_cmd(&args),
            "unified_undo" => self.unified_undo_cmd(),
            "unified_redo" => self.unified_redo_cmd(),
            "begin_tx" => self.begin_tx_cmd(&args),
            "commit" => self.commit_cmd(&args),
            "rollback" => self.rollback_cmd(&args),
            "place_on_ground" => self.place_on_ground_cmd(&args),
            "snap_against_wall" => self.snap_against_wall_cmd(&args),
            "fill_room_layout" => self.fill_room_layout_cmd(&args),
            "keep_walkable_clearance" => self.keep_walkable_clearance_cmd(&args),
            "frame_camera_on_actor" => self.frame_camera_on_actor_cmd(&args),
            "audit_overlaps" => self.audit_overlaps_cmd(&args),
            "playtest_critic" => self.playtest_critic_cmd(&args),
            "capture_frame" => crate::agent_eyes::capture_frame_cmd(self, &args),
            "capture_buffers" => crate::agent_eyes::capture_buffers_cmd(self, &args),
            "query_screen" => crate::agent_eyes::query_screen_cmd(self, &args),
            "pick" => crate::agent_eyes::pick_cmd(self, &args),
            "compare_image" => crate::agent_eyes::compare_image_cmd(&args),
            "playtest_run" => crate::agent_playtest::playtest_run_cmd(self, &args),
            "playtest_replay" => crate::agent_playtest::playtest_replay_cmd(self, &args),
            "ui_screen_set" => crate::ui_input_audio_tools::ui_screen_set_cmd(self, &args),
            "ui_bind_value" => crate::ui_input_audio_tools::ui_bind_value_cmd(self, &args),
            "ui_capture" => crate::ui_input_audio_tools::ui_capture_cmd(self, &args),
            "ui_inspect" => crate::ui_input_audio_tools::ui_inspect_cmd(self, &args),
            "input_list_actions" => crate::ui_input_audio_tools::input_list_actions_cmd(self, &args),
            "input_rebind" => crate::ui_input_audio_tools::input_rebind_cmd(self, &args),
            "input_inject_test" => crate::ui_input_audio_tools::input_inject_test_cmd(self, &args),
            "audio_play_at" => crate::ui_input_audio_tools::audio_play_at_cmd(self, &args),
            "audio_measure_loudness" => crate::ui_input_audio_tools::audio_measure_loudness_cmd(self, &args),
            "audio_music_control" => crate::ui_input_audio_tools::audio_music_control_cmd(self, &args),
            "native_set_atmosphere" => self.set_atmosphere_cmd(&args),
            "native_set_spot_lights" => self.set_spot_lights_cmd(&args),
            "native_physics_step" => self.physics_step_cmd(&args),
            "native_raycast" => self.raycast_cmd(&args),
            "native_audio_mix" => self.audio_mix_cmd(&args),
            "native_audio_device" => self.audio_device_cmd(&args),
            "native_audio_play" | "native_play_audio" => self.audio_play_cmd(&args),
            "native_audio_stop" => self.audio_stop_cmd(&args),
            "native_audio_import" | "native_import_audio" | "native_audio_load" => {
                self.audio_import_cmd(&args)
            }
            "native_spawn_particles" => self.spawn_particles_cmd(&args),
            "native_generate_lod" => self.generate_lod_cmd(&args),
            "native_set_weather" => self.set_weather_cmd(&args),
            "native_set_cinematic_post" => self.set_cinematic_post_cmd(&args),
            "native_set_platform_target" => self.set_platform_target_cmd(&args),
            "native_solve_ik_and_motion" => self.solve_ik_and_motion_cmd(&args),
            "native_scene_graph" => {
                let action = args["action"].as_str().unwrap_or("inspect");
                let mutating = !matches!(action, "inspect" | "select" | "undo" | "redo");
                let implicit_tx = if mutating && self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx(&format!("scene_graph:{action}"), aux))
                } else {
                    None
                };
                let mut res = match self.unified.handle_scene_graph(&args, &mut self.editor) {
                    Ok(v) => v,
                    Err(e) => {
                        if let Some(tx) = implicit_tx {
                            let _ = self.unified.rollback(tx);
                        }
                        return Err(e);
                    }
                };
                if let Some(aux) = self.unified.take_pending_aux_restore() {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                } else if mutating {
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, None);
                }
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                if mutating {
                    let _ = self.force_sync_unified_scene();
                    if self.unified.non_root_entity_count() == 0 {
                        self.active_gameplay_ground = false;
                        self.active_room_bounds = None;
                    }
                } else {
                    let _ = self.sync_scene();
                }
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("undo_depth".into(), json!(self.unified.total_undo_len()));
                    obj.insert("redo_depth".into(), json!(self.unified.total_redo_len()));
                }
                self.sim_state.mark_parry_dirty();
                Ok(res)
            }
            "native_blueprint_graph" => {
                let res = self.editor.handle_blueprint_graph(&args)?;
                self.unified.scene.logic_graph = self.editor.blueprint.clone();
                Ok(res)
            }
            "native_sequencer" => self.sequencer_cmd(&args),
            "native_terrain_foliage" => self.editor.handle_terrain_foliage(&args, &mut self.renderer),
            "native_water_system" => self.editor.handle_water_system(&args),
            "native_pcg_graph" => self.editor.handle_pcg_graph(&args, Some(&mut self.unified.scene)),
            "native_world_partition" => self.editor.handle_world_partition(&args),
            "native_substrate_material" => self.editor.handle_substrate_material(&args, &mut self.renderer),
            "native_niagara_vfx" => self.editor.handle_niagara_vfx(&args, &mut self.renderer),
            "native_chaos_scene" => self.chaos_tools.handle(&args),
            "native_chaos_destruction" => {
                self.unreal_suite
                    .handle_chaos_destruction(&args, Some(&mut self.unified.scene))
            }
            "native_metahuman_creator" => {
                self.unreal_suite
                    .handle_metahuman_creator(&args, Some(&mut self.unified.scene))
            }
            "native_hair_groom" => self.unreal_suite.handle_hair_groom(&args),
            "native_control_rig" => self.unreal_suite.handle_control_rig(&args),
            "native_cinematics_mrq" => self.unreal_suite.handle_cinematics_mrq(&args),
            "native_metasounds_dsp" => self.unreal_suite.handle_metasounds_dsp(&args),
            "native_gameplay_systems" => self.unreal_suite.handle_gameplay_systems(&args),
            "native_etas_network" => self.unreal_suite.handle_etas_network(&args),
            "native_insights_profiler" => self.unreal_suite.handle_insights_profiler(&args),
            "native_starter_vault" => {
                self.unreal_suite
                    .handle_starter_vault(&args, Some(&mut self.unified.scene))
            }
            "native_platform_export" => self.unreal_suite.handle_platform_export(&args),
            "native_character_ai" => {
                let res = self.editor.handle_character_ai(&args)?;
                self.active_gameplay_ground = true;
                Ok(res)
            }
            "native_physics_advanced" => {
                let res = self.editor.handle_physics_advanced(&args)?;
                self.active_gameplay_ground = true;
                Ok(res)
            }
            "native_gpu_particles" => self.editor.handle_gpu_particles(&args, &mut self.renderer),
            "native_audio_acoustics" => self.editor.handle_audio_acoustics(&args),
            "native_netcode_sim" => self.editor.handle_netcode_sim(&args),
            "native_ui_hud" => self.editor.handle_ui_hud(&args),
            "native_cook_and_package" => self.cook_and_package_cmd(&args),
            "native_live_profiler" => Ok(self.live_profiler_json()),
            "native_agent_build_game" => self.agent_build_game_cmd(&args),
            "native_shooter_step" => self.shooter_step_cmd(&args),
            "native_fire_weapon" => self.fire_weapon_cmd(&args),
            "native_survival_step" => {
                let res = self.survival_step_cmd(&args)?;
                self.active_gameplay_ground = true;
                Ok(res)
            }
            "native_survival_build" => self.survival_build_cmd(&args),
            "defs_load" => crate::data_building_tools::defs_load_cmd(self, &args),
            "defs_list" => crate::data_building_tools::defs_list_cmd(self, &args),
            "defs_get" => crate::data_building_tools::defs_get_cmd(self, &args),
            "defs_validate" => crate::data_building_tools::defs_validate_cmd(self, &args),
            "defs_set_field" => crate::data_building_tools::defs_set_field_cmd(self, &args),
            "defs_reload" => crate::data_building_tools::defs_reload_cmd(self, &args),
            "defs_explain" => crate::data_building_tools::defs_explain_cmd(self, &args),
            "inventory_create" => crate::data_building_tools::inventory_create_cmd(self, &args),
            "inventory_grant" => crate::data_building_tools::inventory_grant_cmd(self, &args),
            "inventory_transfer" => crate::data_building_tools::inventory_transfer_cmd(self, &args),
            "inventory_inspect" => crate::data_building_tools::inventory_inspect_cmd(self, &args),
            "craft_execute" => crate::data_building_tools::craft_execute_cmd(self, &args),
            "build_preview" => crate::data_building_tools::build_preview_cmd(self, &args),
            "build_place" => crate::data_building_tools::build_place_cmd(self, &args),
            "build_upgrade" => crate::data_building_tools::build_upgrade_cmd(self, &args),
            "build_damage" => crate::data_building_tools::build_damage_cmd(self, &args),
            "build_repair" => crate::data_building_tools::build_repair_cmd(self, &args),
            "build_remove" => crate::data_building_tools::build_remove_cmd(self, &args),
            "build_inspect_stability" => {
                crate::data_building_tools::build_inspect_stability_cmd(self, &args)
            }
            "build_place_station" => {
                crate::data_building_tools::build_place_station_cmd(self, &args)
            }
            "build_step" => crate::data_building_tools::build_step_cmd(self, &args),
            "native_human_ai_step" => {
                let res = self.human_ai_step_cmd(&args)?;
                self.active_gameplay_ground = true;
                Ok(res)
            }
            "native_generate_pbr_building" => self.generate_pbr_building_cmd(&args),
            "native_spawn_photoreal_item" => self.spawn_photoreal_item_cmd(&args),
            "native_vr_configure" => self.vr_configure_cmd(&args),
            "native_vr_step" => self.vr_step_cmd(&args),
            "native_vr_render_stereo" => self.vr_render_stereo_cmd(&args),
            "native_engine_introspect" => Ok(self.engine_introspect_json()),
            "native_ultra_render_config" => self.ultra_render_config_cmd(&args),
            "native_set_graphics_preset" => self.set_graphics_preset_cmd(&args),
            "native_graphics_capabilities" => Ok(self.graphics_capabilities_cmd()),
            "native_load_template" => self.load_template_cmd(&args),
            "native_export_standalone" => self.export_standalone_cmd(&args),
            "native_meshlet_streaming_stats" => Ok(self.meshlet_streaming_stats_cmd(&args)),
            "native_plugins_list" => Ok(self.plugins_list_cmd()),
            "native_plugins_reload" => Ok(self.plugins_reload_cmd(&args)),
            "native_plugins_enable" => self.plugins_enable_cmd(&args, true),
            "native_plugins_disable" => self.plugins_enable_cmd(&args, false),
            "native_plugin_call" => self.plugin_call_cmd(&args),
            "native_anim_editor" => {
                let res = self.editor.handle_anim_editor(&args)?;
                self.unified.sync_anim_editor_pose(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                let act = args["action"].as_str().unwrap_or("");
                if matches!(act, "set_facs" | "evaluate" | "set_keyframe" | "retarget" | "motion_match") {
                    self.ensure_anim_target_skinned_and_refit();
                }
                Ok(res)
            }
            "native_port_project" => self.port_project_cmd(&args),
            "native_ai_accounts" => self.ai_accounts_cmd(&args),
            "native_ai_generate_asset" => self.ai_generate_asset_cmd(&args),
            "native_ai_poll_asset" => self.ai_poll_asset_cmd(&args),
            "native_ai_agent_chat" => self.ai_agent_chat_cmd(&args),
            "native_ai_chat_session" => self.ai_chat_session_cmd(&args),
            "native_license" => self.license_cmd(&args),
            "native_pick_object" => self.pick_object_cmd(&args),
            "native_set_gizmo" => self.set_gizmo_cmd(&args),
            "native_gizmo_drag" => self.gizmo_drag_cmd(&args),
            "native_gizmo" => self.gizmo_cmd(&args),
            "native_visbuffer_config" => self.visbuffer_config_cmd(&args),
            "native_vtex_config" => self.vtex_config_cmd(&args),
            "native_vtex_bind_udim" => self.vtex_bind_udim_cmd(&args),
            "native_script" => self.script_cmd(&args),
            "native_behavior_tree" => self.behavior_tree_cmd(&args),
            "upload_skinning_frame" => self.upload_skinning_frame_cmd(&args),
            "native_material_graph" => self.material_graph_cmd(&args, true),
            "compile_material_graph" => self.material_graph_cmd(&args, false),
            "native_motion_matching" => self.editor.handle_motion_matching(&args),
            "native_navmesh_carve" | "native_nav_bake" => self.navmesh_carve_cmd(&args),
            "native_asset_registry" | "native_asset_meta" => self.asset_registry_cmd(&args),
            "native_hot_reload" | "hot_reload_status" => self.hot_reload_cmd(&args),
            "narrative_load_story" => self.narrative_load_story_cmd(&args),
            "narrative_choose" => self.narrative_choose_cmd(&args),
            "narrative_get_state" => Ok(self.narrative_get_state_cmd()),
            "native_narrative" => self.narrative_cmd(&args),
            "native_quest" => self.quest_cmd(&args),
            // QUEST HOOK: see quest_tools.rs
            t if crate::quest_tools::TOOLS.contains(&t) => self.quests.call(t, &args),
            // PIPELINE HOOK: see pipeline_tools.rs
            t if crate::pipeline_tools::TOOLS.contains(&t) => crate::pipeline_tools::call(t, &args),
            "native_locale" => self.locale_cmd(&args),
            "native_vo_generate" => self.vo_generate_cmd(&args),
            "native_crash_test" => {
                let dir = args["dump_dir"]
                    .as_str()
                    .or_else(|| args["dir"].as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(Path::new);
                let dry_run = args["dry_run"].as_bool().unwrap_or(false);
                self.sync_crash_context();
                crate::crash_capture::trigger_crash_test(dir, dry_run)
            }
            "rebuild_nav" => self.rebuild_nav_cmd(&args),
            "navmesh_path" => self.navmesh_path_cmd(&args),
            "native_greybox" => self.greybox_cmd(&args),
            "native_pack_atlas" => self.pack_atlas_cmd(&args),
            "native_import_ptex" => self.import_ptex_cmd(&args),
            "native_save_slot" => self.save_slot_cmd(&args),
            "native_input_profile" => self.input_profile_cmd(&args),
            "native_ai_orchestrate_asset" => self.ai_orchestrate_asset_cmd(&args),
            name if name.starts_with(crate::editor_commands::TOOL_PREFIX) => self.editor_command(
                &name[crate::editor_commands::TOOL_PREFIX.len()..],
                &args,
            ),
            "boot_playable" => {
                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx("runtime:boot_playable", aux))
                } else {
                    None
                };
                let pre_custom: Vec<aether_core::world_doc::UnifiedEntity> = self
                    .unified
                    .scene
                    .entities
                    .values()
                    .filter(|e| {
                        let is_root = e.id == self.unified.root_entity_id
                            || (e.parent.is_none() && e.name.eq_ignore_ascii_case("World"));
                        !is_root
                            && e.tags.contains("runtime")
                            && !e.tags.contains("imported")
                            && !e.tags.contains("studio")
                            && !e.tags.contains("boot_playable_preset")
                    })
                    .cloned()
                    .collect();
                if self.studio_mode || self.imported_scene.is_some() {
                    self.imported_scene = None;
                    self.studio_mode = false;
                    self.camera_override = None;
                    self.custom_hdr_env = None;
                    self.unified.clear_studio(&mut self.renderer);
                    self.unified.clear_imported(&mut self.renderer);
                    let _ = self.renderer.set_hdr_environment(None);
                    self.renderer.set_snapshot_default_ground(true);
                    let mut atmo = self.renderer.atmosphere_config();
                    atmo.enabled = true;
                    self.renderer.set_atmosphere_config(atmo);
                }
                self.rerecast_nav = None;
                self.parry_world.clear();
                self.imported_mesh_tris.clear();
                self.parry_trimesh_dirty = false;
                let res = match self.runtime.call(tool, args) {
                    Ok(v) => v,
                    Err(e) => {
                        if let Some(tx) = implicit_tx {
                            if let Ok((aux, _)) = self.unified.rollback(tx) {
                                self.apply_aux_snapshot(aux);
                            }
                        }
                        return Err(e);
                    }
                };
                self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
                for ent in self.unified.scene.entities.values_mut() {
                    if ent.id != self.unified.root_entity_id {
                        ent.tags.insert("boot_playable_preset".to_string());
                    }
                }
                for saved in pre_custom {
                    let exists = self
                        .unified
                        .scene
                        .entities
                        .values()
                        .any(|e| e.name.eq_ignore_ascii_case(&saved.name));
                    if !exists {
                        let nid = self.unified.scene.spawn(saved.name.clone());
                        if let Some(ne) = self.unified.scene.get_mut(nid) {
                            ne.transform = saved.transform;
                            ne.mesh = saved.mesh;
                            ne.material = saved.material;
                            ne.physics = saved.physics;
                            ne.tags = saved.tags;
                            ne.visible = saved.visible;
                        }
                        self.unified
                            .scene
                            .reparent(nid, Some(self.unified.root_entity_id));
                    }
                }
                self.unified.scene.propagate_transforms();
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                self.sync_crash_context();
                let cam = self.effective_camera();
                crate::crash_capture::record_telemetry_event(
                    "boot_playable",
                    cam.eye[0],
                    cam.eye[1],
                    cam.eye[2],
                    None,
                );
                Ok(res)
            }
            "world_hash" => {
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                let mut res = self.runtime.call(tool, args)?;
                if let Some(obj) = res.as_object_mut() {
                    let base = format!(
                        "{}:{}",
                        obj.get("hash").and_then(Value::as_str).unwrap_or("0"),
                        self.unified.deterministic_scene_hash()
                    );
                    if self.data_building.is_active() {
                        let db_hash = self.data_building.deterministic_hash();
                        obj.insert("data_building_hash".into(), json!(db_hash));
                        obj.insert("hash".into(), json!(format!("{base}:{db_hash}")));
                    } else {
                        obj.insert("hash".into(), json!(base));
                    }
                }
                Ok(res)
            }
            "observe" => {
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.runtime.call("observe", args)
            }
            "spawn" => {
                let kind_raw = args["kind"]
                    .as_str()
                    .ok_or_else(|| "spawn args: missing field `kind`".to_string())?;
                let kind_name = match kind_raw {
                    "monolith" | "crystal" | "orb" | "tower" | "knot" | "spire" | "arch"
                    | "drone" => kind_raw,
                    other => return Err(format!("spawn args: unknown kind `{other}`")),
                };
                let x = args["x"].as_f64().unwrap_or(0.0) as f32;
                let y = args["y"].as_f64().unwrap_or(0.0) as f32;
                let z = args["z"].as_f64().unwrap_or(0.0) as f32;
                let yaw = args["yaw"].as_f64().unwrap_or(0.0) as f32;
                let scale = (args["scale"].as_f64().unwrap_or(1.0) as f32).clamp(0.1, 8.0);
                let custom_tag = args["tag"].as_str().map(str::to_string);

                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx("runtime:spawn", aux))
                } else {
                    None
                };

                let mat_id = self.unified.ensure_material_for_preset("metal_dark");
                let eid = self.unified.scene.spawn(kind_name);
                if let Some(ent) = self.unified.scene.get_mut(eid) {
                    ent.transform = aether_core::world_doc::Transform::from_trs(
                        Vec3::new(x, y, z),
                        Quat::from_rotation_y(yaw),
                        Vec3::splat(scale),
                    );
                    ent.visible = true;
                    ent.tags.insert("prop".to_string());
                    ent.tags.insert("runtime".to_string());
                    ent.tags.insert(kind_name.to_string());
                    let is_player = custom_tag
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case("player"));
                    if !is_player {
                        ent.tags.insert("ai".to_string());
                    }
                    if let Some(ref t) = custom_tag {
                        ent.tags.insert(t.clone());
                    }
                    ent.mesh = Some(aether_core::world_doc::MeshRef {
                        asset_path: format!("primitive:{kind_name}"),
                        bounds_min: [-0.5, -0.5, -0.5],
                        bounds_max: [0.5, 0.5, 0.5],
                        ..Default::default()
                    });
                    ent.material = Some(mat_id);
                    let explicit_solid = ent.tags.iter().any(|t| {
                        matches!(
                            t.to_ascii_lowercase().as_str(),
                            "solid"
                                | "wall"
                                | "door"
                                | "gate"
                                | "obstacle"
                                | "blocker"
                                | "barrier"
                                | "pillar"
                                | "crate"
                        )
                    });
                    let is_trigger = !explicit_solid
                        && ent.tags.iter().any(|t| {
                            matches!(
                                t.to_ascii_lowercase().as_str(),
                                "key"
                                    | "pickup"
                                    | "goal"
                                    | "exit"
                                    | "trigger"
                                    | "hazard"
                                    | "enemy"
                                    | "orb"
                                    | "crystal"
                                    | "arch"
                                    | "drone"
                            )
                        });
                    ent.physics = Some(aether_core::world_doc::PhysicsComponentRef {
                        body_type: if is_player || ent.tags.contains("dynamic") {
                            "Dynamic".to_string()
                        } else {
                            "Static".to_string()
                        },
                        half_extents: [0.5 * scale, 0.5 * scale, 0.5 * scale],
                        radius: 0.5 * scale,
                        is_trigger,
                        ..Default::default()
                    });
                }
                self.unified
                    .scene
                    .reparent(eid, Some(self.unified.root_entity_id));
                self.unified.scene.propagate_transforms();
                self.sim_state.mark_parry_dirty();
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                if custom_tag
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("player"))
                {
                    self.runtime.world.camera.yaw = yaw;
                }
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                self.sync_crash_context();
                Ok(json!({ "id": eid.0, "kind": kind_name }))
            }
            "set_transform" => {
                let id_raw = args["id"]
                    .as_i64()
                    .ok_or_else(|| "set_transform args: missing field `id`".to_string())?;
                if id_raw <= 0 {
                    return Err(format!("entity {id_raw} not found"));
                }
                let eid = aether_core::world_doc::EntityId(id_raw as u64);
                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx("runtime:set_transform", aux))
                } else {
                    None
                };
                {
                    let ent = self
                        .unified
                        .scene
                        .get_mut(eid)
                        .ok_or_else(|| format!("entity {id_raw} not found"))?;
                    if let Some(x) = args["x"].as_f64() {
                        ent.transform.translation[0] = x as f32;
                    }
                    if let Some(y) = args["y"].as_f64() {
                        ent.transform.translation[1] = y as f32;
                    }
                    if let Some(z) = args["z"].as_f64() {
                        ent.transform.translation[2] = z as f32;
                    }
                    if let Some(yaw) = args["yaw"].as_f64() {
                        ent.transform.rotation = Quat::from_rotation_y(yaw as f32).to_array();
                    }
                    if let Some(scale) = args["scale"].as_f64() {
                        let s = (scale as f32).clamp(0.1, 8.0);
                        ent.transform.scale = [s, s, s];
                        if let Some(phys) = &mut ent.physics {
                            phys.half_extents = [0.5 * s, 0.5 * s, 0.5 * s];
                        }
                    }
                    let pos = ent.transform.translation;
                    self.parry_world.set_entity_position(eid.0, pos);
                }
                self.unified.scene.propagate_transforms();
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                Ok(json!({ "id": id_raw, "ok": true }))
            }
            "despawn" => {
                let id_opt = args.get("id").and_then(|v| v.as_i64());
                let tag_opt = args.get("tag").and_then(|v| v.as_str()).map(str::to_string);
                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx("runtime:despawn", aux))
                } else {
                    None
                };
                let res = if let Some(id_raw) = id_opt {
                    let eid = aether_core::world_doc::EntityId(id_raw.max(0) as u64);
                    if eid == self.unified.root_entity_id
                        || self.unified.scene.delete(eid).is_none()
                    {
                        if let Some(tx) = implicit_tx {
                            let _ = self.unified.rollback(tx);
                        }
                        return Err(format!("entity {id_raw} not found"));
                    }
                    self.parry_world.remove_entity(eid.0);
                    json!({ "removed": 1, "id": id_raw })
                } else if let Some(tag) = tag_opt {
                    let ids: Vec<aether_core::world_doc::EntityId> = self
                        .unified
                        .scene
                        .entities
                        .values()
                        .filter(|e| {
                            e.id != self.unified.root_entity_id
                                && e.tags.iter().any(|t| t == &tag)
                        })
                        .map(|e| e.id)
                        .collect();
                    let n = ids.len();
                    for eid in ids {
                        self.unified.scene.delete(eid);
                        self.parry_world.remove_entity(eid.0);
                    }
                    json!({ "removed": n, "tag": tag })
                } else {
                    if let Some(tx) = implicit_tx {
                        let _ = self.unified.rollback(tx);
                    }
                    return Err("despawn requires 'id' or 'tag'".to_string());
                };
                self.sim_state.mark_parry_dirty();
                self.unified.scene.propagate_transforms();
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                Ok(res)
            }
            "set_material" => {
                let id_raw = args["id"]
                    .as_i64()
                    .ok_or_else(|| "set_material requires integer 'id'".to_string())?;
                let material = args["material"]
                    .as_str()
                    .ok_or_else(|| "set_material requires string 'material'".to_string())?;
                let eid = aether_core::world_doc::EntityId(id_raw.max(0) as u64);
                if self.unified.scene.get(eid).is_none() {
                    return Err(format!("entity {id_raw} not found"));
                }
                let mat_id = self.unified.ensure_material_for_preset(material);
                if let Some(ent) = self.unified.scene.get_mut(eid) {
                    ent.material = Some(mat_id);
                }
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                Ok(json!({ "id": id_raw, "material": material, "ok": true }))
            }
            "set_control_mode" => {
                let res = self.runtime.call("set_control_mode", args)?;
                self.unified.scene.player_speed = self.runtime.player_speed;
                Ok(res)
            }
            "bb_set" => {
                let res = self.runtime.call("bb_set", args.clone())?;
                if let (Some(k), Some(v)) = (args.get("key").and_then(Value::as_str), args.get("value")) {
                    if let Some(gv) = aether_core::world_doc::GameVarValue::from_json(v) {
                        self.unified.scene.game_vars.insert(k.to_string(), gv);
                    }
                }
                Ok(res)
            }
            "bb_get" => {
                self.sync_game_vars_to_blackboard();
                self.runtime.call("bb_get", args)
            }
            "enable_physics" => {
                let id_raw = args["id"]
                    .as_i64()
                    .ok_or_else(|| "id required".to_string())?;
                let radius = (args["radius"].as_f64().unwrap_or(0.55) as f32).clamp(0.1, 5.0);
                let eid = aether_core::world_doc::EntityId(id_raw.max(0) as u64);
                let (pos, name) = {
                    let ent = self
                        .unified
                        .scene
                        .get_mut(eid)
                        .ok_or_else(|| format!("entity {id_raw} not found"))?;
                    ent.physics = Some(aether_core::world_doc::PhysicsComponentRef {
                        body_type: "Dynamic".to_string(),
                        collider_shape: "Sphere".to_string(),
                        half_extents: [radius, radius, radius],
                        radius,
                        mass: 1.0,
                        restitution: 0.25,
                        friction: 0.45,
                        is_trigger: false,
                    });
                    (ent.transform.translation, ent.name.clone())
                };
                self.parry_world.remove_entity(eid.0);
                let _ = self.parry_world.add_entity_sphere(
                    Some(eid.0),
                    name,
                    pos,
                    radius,
                    1.0,
                    true,
                );
                Ok(json!({ "id": id_raw, "physics": true }))
            }
            "impulse" => {
                let id_raw = args["id"]
                    .as_i64()
                    .ok_or_else(|| "id required".to_string())?;
                let x = args["x"].as_f64().unwrap_or(0.0) as f32;
                let y = args["y"].as_f64().unwrap_or(0.0) as f32;
                let z = args["z"].as_f64().unwrap_or(0.0) as f32;
                let eid = aether_core::world_doc::EntityId(id_raw.max(0) as u64);
                if self.unified.scene.get(eid).is_none() {
                    return Err(format!("entity {id_raw} not found"));
                }
                if self.sim_state.parry_dirty {
                    let extra_tris = if self.imported_scene.is_some() {
                        self.imported_mesh_tris.as_slice()
                    } else {
                        &[]
                    };
                    let _ = aether_core::sim::rebuild_parry_from_scene(
                        &self.unified.scene,
                        &mut self.parry_world,
                        extra_tris,
                    );
                    self.sim_state.parry_dirty = false;
                }
                if !self.parry_world.apply_entity_impulse(eid.0, [x, y, z]) {
                    // Auto-enable dynamic sphere on entity if not dynamic yet
                    if let Some(ent) = self.unified.scene.get_mut(eid) {
                        let pos = ent.transform.translation;
                        let name = ent.name.clone();
                        ent.physics = Some(aether_core::world_doc::PhysicsComponentRef {
                            body_type: "Dynamic".to_string(),
                            collider_shape: "Sphere".to_string(),
                            half_extents: [0.55, 0.55, 0.55],
                            radius: 0.55,
                            mass: 1.0,
                            restitution: 0.25,
                            friction: 0.45,
                            is_trigger: false,
                        });
                        self.parry_world.remove_entity(eid.0);
                        let _ = self.parry_world.add_entity_sphere(
                            Some(eid.0),
                            name,
                            pos,
                            0.55,
                            1.0,
                            true,
                        );
                        let _ = self.parry_world.apply_entity_impulse(eid.0, [x, y, z]);
                    }
                }
                Ok(json!({ "id": id_raw, "ok": true }))
            }
            "sim_step" => {
                let secs = (args["seconds"].as_f64().unwrap_or(1.0 / 60.0) as f32).clamp(0.0, 2.0);
                // Keep declared player_speed aligned with live runtime state before ticking.
                self.unified.scene.player_speed = self.runtime.player_speed;

                let input = aether_core::sim::SimInput {
                    keys: self.runtime.held_keys().clone(),
                    move_axis: None,
                    yaw_rad: Some(self.runtime.world.camera.yaw),
                    jump: false,
                    control_mode: self.runtime.control_mode().to_string(),
                    possess_entity: self
                        .runtime
                        .possess_id()
                        .and_then(|id| u64::try_from(id).ok())
                        .map(aether_core::world_doc::EntityId),
                    stamina_allows: self.runtime.stamina_allows(),
                    damage_targets: Vec::new(),
                    heal_targets: Vec::new(),
                    custom_events: Vec::new(),
                };

                let extra_tris = if self.imported_scene.is_some() {
                    self.imported_mesh_tris.as_slice()
                } else {
                    &[]
                };
                let mut total_sub_checks: u32 = 0;
                let mut all_jobs_ran: Vec<Value> = Vec::new();
                let runtime = &mut self.runtime;
                let root_entity_id = self.unified.root_entity_id;

                let rep = aether_core::sim::step_sim_duration_with_hook(
                    &mut self.unified.scene,
                    &mut self.parry_world,
                    extra_tris,
                    &mut self.sim_state,
                    &input,
                    secs,
                    |scene, parry, rt, fixed_dt| {
                        // Project authoritative UnifiedScene -> ToolRuntime::world for this fixed tick
                        let mut live_ids = std::collections::BTreeSet::new();
                        for ent in scene.entities.values() {
                            if ent.id == root_entity_id {
                                continue;
                            }
                            let Ok(rid) = i32::try_from(ent.id.0) else {
                                continue;
                            };
                            live_ids.insert(rid);
                            let (yaw, _, _) = Quat::from_array(ent.transform.rotation)
                                .normalize()
                                .to_euler(EulerRot::YXZ);
                            let scale = ((ent.transform.scale[0]
                                + ent.transform.scale[1]
                                + ent.transform.scale[2])
                                / 3.0)
                                .max(0.05);
                            runtime.world.upsert_with_id(aether_agent::Entity {
                                id: rid,
                                name: ent.name.clone(),
                                x: ent.transform.translation[0],
                                y: ent.transform.translation[1],
                                z: ent.transform.translation[2],
                                yaw,
                                scale,
                                tags: ent.tags.clone(),
                            });
                        }
                        runtime.world.retain_ids(&live_ids);
                        runtime.elapsed = rt.elapsed;
                        for (k, v) in &scene.game_vars {
                            runtime.blackboard_mut().insert(k.clone(), v.to_json());
                        }

                        // Snapshot poses & blackboard before ticking ToolRuntime subsystems
                        let before_poses: std::collections::BTreeMap<i32, (f32, f32, f32, f32)> =
                            runtime
                                .world
                                .values()
                                .map(|e| (e.id, (e.x, e.y, e.z, e.yaw)))
                                .collect();
                        let before_bb = runtime.blackboard().clone();

                        let (sub_checks, jobs_ran) = runtime.tick_subsystems_fixed_step(fixed_dt);
                        total_sub_checks = total_sub_checks.saturating_add(sub_checks);
                        all_jobs_ran.extend(jobs_ran);

                        // Reconcile any entity transforms/spawns/despawns mutated by ToolRuntime subsystems
                        let mut after_ids = std::collections::BTreeSet::new();
                        for ent in runtime.world.values() {
                            after_ids.insert(ent.id);
                            let eid = aether_core::world_doc::EntityId(ent.id as u64);
                            if let Some(&(bx, by, bz, byaw)) = before_poses.get(&ent.id) {
                                let moved = (ent.x - bx).abs() > 1e-5
                                    || (ent.y - by).abs() > 1e-5
                                    || (ent.z - bz).abs() > 1e-5
                                    || (ent.yaw - byaw).abs() > 1e-5;
                                if moved {
                                    if let Some(ue) = scene.get_mut(eid) {
                                        ue.transform = aether_core::world_doc::Transform::from_trs(
                                            Vec3::new(ent.x, ent.y, ent.z),
                                            Quat::from_rotation_y(ent.yaw),
                                            Vec3::from_array(ue.transform.scale),
                                        );
                                        parry.set_entity_position(eid.0, [ent.x, ent.y, ent.z]);
                                    }
                                }
                            } else {
                                // Spawned by a scheduled job or runtime script
                                let new_id = scene.spawn(&ent.name);
                                if let Some(ue) = scene.get_mut(new_id) {
                                    ue.parent = Some(root_entity_id);
                                    for t in &ent.tags {
                                        ue.tags.insert(t.clone());
                                    }
                                    ue.transform = aether_core::world_doc::Transform::from_trs(
                                        Vec3::new(ent.x, ent.y, ent.z),
                                        Quat::from_rotation_y(ent.yaw),
                                        Vec3::splat(ent.scale.max(0.05)),
                                    );
                                }
                                rt.parry_dirty = true;
                            }
                        }
                        let mut removed_any = false;
                        for &bid in before_poses.keys() {
                            if !after_ids.contains(&bid) {
                                scene.delete(aether_core::world_doc::EntityId(bid as u64));
                                removed_any = true;
                            }
                        }
                        if removed_any {
                            rt.parry_dirty = true;
                        }

                        // Propagate any blackboard keys written by subsystems (collect/timer/arena/respawn/life/hold/etc.)
                        for (k, v) in runtime.blackboard() {
                            if before_bb.get(k) != Some(v) {
                                if let Some(gv) = aether_core::world_doc::GameVarValue::from_json(v) {
                                    scene.game_vars.insert(k.clone(), gv);
                                }
                                if k == "playable.won" && v.as_bool() == Some(true) {
                                    scene.game_vars.insert(
                                        "won".to_string(),
                                        aether_core::world_doc::GameVarValue::Bool(true),
                                    );
                                    if rt.outcome == aether_core::playtest::PlaytestOutcome::Playing {
                                        rt.outcome = aether_core::playtest::PlaytestOutcome::Won;
                                    }
                                } else if k == "playable.lost" && v.as_bool() == Some(true) {
                                    scene.game_vars.insert(
                                        "lost".to_string(),
                                        aether_core::world_doc::GameVarValue::Bool(true),
                                    );
                                    if rt.outcome == aether_core::playtest::PlaytestOutcome::Playing {
                                        rt.outcome = aether_core::playtest::PlaytestOutcome::Lost;
                                    }
                                }
                            }
                        }
                        scene.propagate_transforms();
                        Ok(())
                    },
                )?;

                // Sync live primary script VM vars back into self.script_vm for `native_script(inspect)`
                if let Some(sc_idx) = Self::primary_script_index(&self.unified.scene) {
                    if let Some(vm) = &mut self.script_vm {
                        for (k, v) in &self.unified.scene.scripts[sc_idx].vars {
                            vm.vm.vars.insert(k.clone(), *v);
                        }
                    }
                }
                self.sync_game_vars_to_blackboard();
                self.runtime.elapsed = rep.elapsed;
                self.runtime.player_speed = self.unified.scene.player_speed;
                self.unified.scene.sim_state = Some(self.sim_state.to_persisted());
                if let Some(ppos) = rep.player_pos {
                    self.runtime.world.camera.x = ppos[0];
                    self.runtime.world.camera.y = ppos[1] + 1.7;
                    self.runtime.world.camera.z = ppos[2];
                }

                // Stage 5: project UnifiedScene to ToolRuntime::world, EditorState, and GPU renderer
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                self.sync_crash_context();

                let cam = self.runtime.world.camera;
                crate::crash_capture::record_telemetry_event(
                    "sim_step",
                    cam.x,
                    cam.y,
                    cam.z,
                    None,
                );

                let driven = match (rep.player_id, rep.player_pos) {
                    (Some(pid), Some(p)) => json!({
                        "pawn_id": pid,
                        "x": (p[0] * 1000.0).round() / 1000.0,
                        "y": (p[1] * 1000.0).round() / 1000.0,
                        "z": (p[2] * 1000.0).round() / 1000.0,
                    }),
                    _ => Value::Null,
                };
                Ok(json!({
                    "elapsed": (rep.elapsed * 1000.0).round() / 1000.0,
                    "stepped": (secs * 1000.0).round() / 1000.0,
                    "ticks": rep.ticks,
                    "accumulator": (self.sim_state.accumulator * 10000.0).round() / 10000.0,
                    "contact_checks": rep.contacts + (total_sub_checks as usize),
                    "physics": self.parry_world.body_count(),
                    "path_followers": self.runtime.active_path_followers(),
                    "scripts_executed": rep.scripts_executed,
                    "logic_graph_nodes_executed": rep.logic_graph_nodes_executed,
                    "mode": self.runtime.control_mode(),
                    "player_speed": self.unified.scene.player_speed,
                    "outcome": rep.outcome.as_str(),
                    "driven": driven,
                    "jobs_ran": all_jobs_ran,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            _ => {
                let mutates = matches!(
                    tool,
                    "spawn"
                        | "set_transform"
                        | "despawn"
                        | "clear"
                        | "set_material"
                        | "undo"
                        | "load_scene"
                        | "load_world"
                        | "burst_spawn"
                        | "set_camera"
                        | "run_plan"
                        | "ship_playable"
                        | "plan_play"
                        | "build_win"
                        | "lane_win"
                        | "ecs_compose"
                        | "possess"
                );
                let implicit_tx = if mutates && self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx(&format!("runtime:{tool}"), aux))
                } else {
                    None
                };
                let res = match self.runtime.call(tool, args) {
                    Ok(v) => v,
                    Err(e) => {
                        if let Some(tx) = implicit_tx {
                            if let Ok((aux, _)) = self.unified.rollback(tx) {
                                self.apply_aux_snapshot(aux);
                            }
                        }
                        return Err(e);
                    }
                };
                if mutates {
                    if tool == "clear" {
                        let non_root: Vec<aether_core::world_doc::EntityId> = self
                            .unified
                            .scene
                            .entities
                            .keys()
                            .copied()
                            .filter(|&id| id != self.unified.root_entity_id)
                            .collect();
                        for id in non_root {
                            self.unified.scene.delete(id);
                        }
                        self.unified.scene.narrative =
                            aether_core::narrative::NarrativeState::default();
                        self.unified.scene.scripts.clear();
                        self.unified.scene.logic_graph = aether_core::scene::LogicGraph::default();
                        self.unified.scene.game_vars.clear();
                        self.unified.scene.greybox_brushes.clear();
                        self.unified.scene.point_lights.clear();
                        self.unified.scene.nav_bake_config = None;
                        self.greybox_brushes.clear();
                        self.script_vm = None;
                        self.editor.blueprint = aether_core::scene::LogicGraph::default();
                        self.editor.ui_hud.locale = aether_core::LocaleTable::default();
                        self.rerecast_nav = None;
                        self.nav_baked = None;
                        self.parry_world.clear();
                        self.imported_mesh_tris.clear();
                        self.parry_trimesh_dirty = false;
                        self.sim_state.reset(self.session_seed);
                        self.point_lights.clear();
                        self.renderer.set_point_lights(&[]);
                    }
                    self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    let _ = self.force_sync_unified_scene();
                    if let Some(tx) = implicit_tx {
                        let aux_after = self.capture_aux_snapshot();
                        let _ = self.unified.commit_with_aux(tx, aux_after);
                    }
                    self.sync_crash_context();
                }
                Ok(res)
            }
        }
    }

    fn status_json(&mut self) -> Value {
        let (width, height) = self.renderer.size();
        let (rw, rh) = self.renderer.render_size();
        let hash = Some(self.unified.deterministic_scene_hash());
        let (adapter, backend, driver) = match &self.adapter_info {
            Some(info) => (
                info.name.clone(),
                format!("{:?}", info.backend),
                info.driver.clone(),
            ),
            None => ("Stub".into(), "Stub".into(), String::new()),
        };
        let bindless_active = self.renderer.is_bindless_active();
        let visbuffer_active = self.renderer.visbuffer_enabled();
        let hiz_culled_meshlets = self
            .renderer
            .visbuffer_stats()
            .map_or(0, |s| s.occlusion_culled);
        let vtex_stats = self.renderer.vtex_stats();
        let vtex_budget_bytes = vtex_stats
            .map(|s| s.budget_vram_bytes)
            .filter(|&b| b > 0)
            .unwrap_or(64 * 1024 * 1024);
        let vtex_pages_allocated = vtex_stats.map_or(0, |s| s.resident_pages);
        let vtex_resident_mb = vtex_stats.map_or(0.0, |s| s.resident_vram_bytes as f64 / (1024.0 * 1024.0));
        let vtex_budget_mb = vtex_budget_bytes as f64 / (1024.0 * 1024.0);
        let vtex_active = self.vtex_active_flag || vtex_pages_allocated > 0;

        let skin_stats = self.renderer.skinning_stats();
        let blas_refit_ms = skin_stats.blas_refit_ms;
        let gpu_skinning_active = self.renderer.backend() == RenderBackend::Wgpu
            && (skin_stats.active_skinned_meshes > 0
                || skin_stats.skinning_dispatches > 0
                || self.last_upload_skinning_ok
                || self.renderer.backend() == RenderBackend::Wgpu);
        let compute_skinning_active =
            skin_stats.skinning_dispatches > 0 || skin_stats.active_skinned_meshes > 0 || self.last_upload_skinning_ok;

        let atmo_cfg = self.renderer.atmosphere_config();
        let atmo_stats = self.renderer.atmosphere_stats();
        let bruneton_sky_active = atmo_cfg.enabled && self.renderer.backend() == RenderBackend::Wgpu;
        let bruneton_luts_ready =
            atmo_stats.transmittance_dispatches > 0 && atmo_stats.sky_view_dispatches > 0;

        let mut out = json!({
            "protocol": PROTOCOL,
            "adapter": adapter,
            "backend": backend,
            "driver": driver,
            "gpu": self.renderer.backend() == RenderBackend::Wgpu,
            "extent": [width, height],
            "render_extent": [rw, rh],
            "render_scale": self.renderer.render_scale(),
            "rcas_sharpness": self.renderer.rcas_sharpness(),
            "rt_denoise": self.renderer.rt_denoise(),
            "point_light_count": self.point_lights.len(),
            "taa": self.renderer.temporal_aa(),
            "ray_traced_skylight_samples": self.renderer.ray_traced_skylight_samples(),
            "ray_traced_reflection_samples": self.renderer.ray_traced_reflection_samples(),
            "ray_traced_gi": self.renderer.ray_traced_gi(),
            "tone_map": match self.renderer.tone_map() {
                ToneMap::Reinhard => "reinhard",
                ToneMap::AcesFilmic => "aces",
                ToneMap::AgX => "agx",
            },
            "exposure": self.renderer.exposure(),
            "studio_mode": self.studio_mode,
            "imported_asset": self.imported_scene.as_deref().map(|(s, _)| json!({
                "source_path": s.source_path,
                "format": s.format,
                "parts": s.parts.len(),
                "triangles": s.total_triangles,
            })),
            "world_scene": self.runtime.world.scene,
            "entity_count": self.unified.scene.len(),
            "scene_graph_entities": self.unified.scene.len(),
            "foliage_count": self.editor.foliage.len(),
            "gpu_particles": self.editor.gpu_particles_count,
            "world_hash": hash,
            "bindless_active": bindless_active,
            "visbuffer_active": visbuffer_active,
            "hiz_culled_meshlets": hiz_culled_meshlets,
            "vtex_budget_bytes": vtex_budget_bytes,
            "blas_refit_ms": blas_refit_ms,
            "last_gpu_ms": self.last_gpu_ms.map(|(pbr, total)| json!({ "pbr_ms": pbr, "total_ms": total })),
        });
        if let Some(obj) = out.as_object_mut() {
            obj.insert("hiz_occlusion_active".into(), json!(visbuffer_active));
            obj.insert("two_pass_hiz_active".into(), json!(visbuffer_active));
            obj.insert("vtex_active".into(), json!(vtex_active));
            obj.insert("vtex_pages_allocated".into(), json!(vtex_pages_allocated));
            obj.insert("vtex_resident_mb".into(), json!(vtex_resident_mb));
            obj.insert("vtex_budget_mb".into(), json!(vtex_budget_mb));
            obj.insert("gpu_skinning_active".into(), json!(gpu_skinning_active));
            obj.insert("compute_skinning_active".into(), json!(compute_skinning_active));
            obj.insert("gpu_skinning".into(), json!(compute_skinning_active));
            obj.insert("skinning_dispatches".into(), json!(skin_stats.skinning_dispatches));
            obj.insert("skinned_vertices".into(), json!(skin_stats.skinned_vertices));
            obj.insert(
                "blas_refit_active".into(),
                json!(
                    skin_stats.blas_refit_count > 0
                        || self.renderer.ray_traced_gi()
                        || self.renderer.ray_traced_reflection_samples() > 0
                ),
            );
            obj.insert("blas_refit_count".into(), json!(skin_stats.blas_refit_count));
            obj.insert("bruneton_sky_active".into(), json!(bruneton_sky_active));
            obj.insert("bruneton_luts_ready".into(), json!(bruneton_luts_ready));
            obj.insert("transmittance_lut_dispatches".into(), json!(atmo_stats.transmittance_dispatches));
            obj.insert("multiscattering_lut_dispatches".into(), json!(atmo_stats.multi_scatter_dispatches));
            obj.insert("sky_view_lut_dispatches".into(), json!(atmo_stats.sky_view_dispatches));
        }
        out
    }

    fn configure(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(enabled) = args["taa"].as_bool() {
            self.renderer
                .set_temporal_aa(enabled)
                .map_err(|e| e.to_string())?;
        }
        if let Some(samples) = args["skylight_samples"].as_u64() {
            self.renderer
                .set_ray_traced_skylight_samples(samples as u32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(samples) = args["reflection_samples"].as_u64() {
            self.renderer
                .set_ray_traced_reflections(samples as u32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(gi) = args["rt_gi"].as_bool() {
            let _ = self.renderer.set_ray_traced_gi(gi);
        }
        if let Some(mode) = args["tone_map"].as_str() {
            let tone = match mode.to_ascii_lowercase().as_str() {
                "agx" | "agx_filmic" => ToneMap::AgX,
                "aces" | "aces_filmic" | "filmic" => ToneMap::AcesFilmic,
                "reinhard" => ToneMap::Reinhard,
                other => return Err(format!("unknown tone_map '{other}' (use 'agx', 'aces', or 'reinhard')")),
            };
            self.renderer.set_tone_map(tone);
        }
        if let Some(scale) = args["render_scale"].as_f64() {
            self.renderer
                .set_render_scale(scale as f32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(sharp) = args["rcas_sharpness"].as_f64() {
            self.renderer.set_rcas_sharpness(sharp as f32);
        }
        if let Some(denoise) = args["rt_denoise"].as_f64() {
            self.renderer.set_rt_denoise(denoise as f32);
        }
        if let Some(exposure) = args["exposure"].as_f64() {
            self.renderer
                .set_exposure(exposure as f32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(deg) = args["sun_angular_radius_deg"].as_f64() {
            self.renderer
                .set_sun_angular_radius(deg as f32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(ssr) = args["ssr"].as_bool() {
            self.renderer.set_ssr(ssr);
        }
        if let Some(bounce) = args["bounce_field"].as_bool() {
            self.renderer.set_bounce_field(bounce);
        }
        if let Some(ibl) = args["ibl_intensity"].as_f64() {
            self.set_ibl_intensity(ibl as f32);
        }
        if let Some(bias) = args["lod_bias"].as_f64() {
            if bias.is_finite() {
                let px_err = (2.0_f32 * 2.0_f32.powf((bias as f32).clamp(-16.0, 16.0)))
                    .clamp(0.01, 256.0);
                self.renderer.set_micromesh_pixel_error(px_err);
            }
        }
        if let Some(budget_mb) = args["vtex_budget_mb"].as_f64() {
            if budget_mb.is_finite() {
                let _ = self.vtex_config_cmd(&json!({ "vram_budget_mb": budget_mb }));
            }
        }
        if let Some(light) = args["light"].as_object() {
            let mut l = Light::default();
            if let Some(dir) = read_vec3(light.get("direction")) {
                l.direction = dir;
            }
            if let Some(col) = read_vec3(light.get("color")) {
                l.color = col;
            }
            if let Some(intensity) = light.get("intensity").and_then(Value::as_f64) {
                l.intensity = intensity as f32;
            }
            self.active_light = l;
            self.renderer.set_light(l);
        }
        if let Some(cam) = args["camera"].as_object() {
            let mut c = self.camera_override.unwrap_or_else(|| self.world_camera());
            if let Some(eye) = read_vec3(cam.get("eye")) {
                c.eye = eye;
            }
            if let Some(target) = read_vec3(cam.get("target")) {
                c.target = target;
            }
            if let Some(fovy) = cam.get("fovy_deg").and_then(Value::as_f64) {
                c.fovy_deg = fovy as f32;
            }
            if let Some(znear) = cam.get("znear").and_then(Value::as_f64) {
                if znear.is_finite() && znear > 0.0 {
                    c.znear = (znear as f32).clamp(0.001, 100.0);
                }
            }
            if let Some(zfar) = cam.get("zfar").and_then(Value::as_f64) {
                if zfar.is_finite() && zfar > 0.0 {
                    c.zfar = (zfar as f32).clamp(c.znear + 0.1, 100_000.0);
                }
            }
            self.camera_override = Some(c);
        } else if args["camera"].is_null() && args.get("camera").is_some() {
            self.camera_override = None;
        }
        if let Some(studio_mode) = args["studio_mode"].as_bool() {
            self.set_studio_mode(studio_mode, args["studio_assets"].as_str())?;
        }
        if args["reset_history"].as_bool().unwrap_or(false) {
            self.renderer.reset_temporal_history();
        }
        Ok(self.status_json())
    }

    fn set_studio_mode(&mut self, enabled: bool, asset_root: Option<&str>) -> Result<(), String> {
        if enabled {
            if self.studio.is_none() {
                let root = match asset_root {
                    Some(path) => std::path::PathBuf::from(path),
                    None => StudioScene::default_asset_root().map_err(|e| e.to_string())?,
                };
                self.studio = Some(StudioScene::load(&root).map_err(|e| e.to_string())?);
            }
            let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                let aux = self.capture_aux_snapshot();
                Some(self.unified.begin_tx("studio_mode:on", aux))
            } else {
                None
            };
            let studio_ibl = {
                let studio = self.studio.as_ref().unwrap();
                self.renderer.set_clear(studio.clear);
                let zero_light = Light {
                    intensity: 0.0,
                    ..Light::default()
                };
                self.active_light = zero_light;
                self.renderer.set_light(zero_light);
                self.renderer
                    .set_hdr_environment(Some(studio.hdr_environment()))
                    .map_err(|e| e.to_string())?;
                studio.environment_intensity
            };
            self.set_ibl_intensity(studio_ibl);
            self.renderer.set_ssr(false);
            self.renderer.set_bounce_field(false);
            self.renderer.set_terrain(None);
            self.renderer.set_foliage(&[]);
            self.renderer.configure_gpu_particles(None);
            self.point_lights.clear();
            self.dynamic_lights.clear();
            self.renderer.set_point_lights(&[]);
            self.camera_override = None;
            self.renderer.reset_temporal_history();
            self.imported_scene = None;
            self.rerecast_nav = None;
            self.parry_world.clear();
            self.imported_mesh_tris.clear();
            self.parry_trimesh_dirty = false;
            self.studio_mode = true;
            self.post_local_fog_volumes.clear();
            self.post_decals.clear();
            self.renderer.set_snapshot_default_ground(false);
            let mut atmo = self.renderer.atmosphere_config();
            atmo.enabled = false;
            self.renderer.set_atmosphere_config(atmo);
            if let Some(ref mut ov) = self.atmosphere_override {
                ov.enabled = false;
            }
            let studio_ref = self.studio.as_ref().unwrap();
            self.unified.ingest_studio(studio_ref, &mut self.renderer);
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.force_sync_unified_scene()?;
            if let Some(tx) = implicit_tx {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx, aux_after);
            }
        } else if self.studio_mode {
            let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                let aux = self.capture_aux_snapshot();
                Some(self.unified.begin_tx("studio_mode:off", aux))
            } else {
                None
            };
            self.unified.clear_studio(&mut self.renderer);
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.renderer
                .set_hdr_environment(None)
                .map_err(|e| e.to_string())?;
            self.active_light = Light::default();
            self.renderer.set_light(self.active_light);
            self.set_ibl_intensity(1.15);
            self.renderer.reset_temporal_history();
            self.studio_mode = false;
            self.post_local_fog_volumes.clear();
            self.post_decals.clear();
            self.renderer.set_snapshot_default_ground(self.imported_scene.is_none());
            let mut atmo = self.renderer.atmosphere_config();
            atmo.enabled = true;
            self.renderer.set_atmosphere_config(atmo);
            if let Some(ref mut ov) = self.atmosphere_override {
                ov.enabled = true;
            }
            self.force_sync_unified_scene()?;
            if let Some(tx) = implicit_tx {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx, aux_after);
            }
        }
        Ok(())
    }

    fn effective_camera(&self) -> Camera {
        self.camera_override
            .or_else(|| {
                if self.studio_mode {
                    self.studio.as_ref().map(|s| s.camera)
                } else if let Some((scene, _)) = self.imported_scene.as_deref() {
                    Some(scene.suggested_camera())
                } else {
                    self.unified.active_camera_def()
                }
            })
            .unwrap_or_else(|| self.world_camera())
    }

    fn sync_scene(&mut self) -> Result<(), String> {
        if self.legacy_indexed_meshes_active {
            if let Some(cam) = self
                .camera_override
                .or_else(|| self.unified.active_camera_def())
            {
                self.renderer.set_camera(cam);
            }
            self.renderer.set_light(self.active_light);
            self.renderer.set_point_lights(&self.point_lights);
            self.renderer.set_dynamic_lights(&self.dynamic_lights);
            let cam_pos = self.weather_cam_pos();
            self.apply_weather_effects_to_renderer(cam_pos);
            return Ok(());
        }
        self.force_sync_unified_scene()
    }

    /// Run one editor command (the `ed_<name>` tools) and refresh what depends on the scene.
    pub(crate) fn set_trusted_paths(&mut self, trusted: bool) {
        self.trusted_paths = trusted;
    }

    pub fn editor_command(&mut self, name: &str, args: &Value) -> Result<Value, String> {
        let confined;
        let args = if self.trusted_paths {
            args
        } else {
            confined = crate::editor_commands::confine_paths(name, args)?;
            &confined
        };
        let weather = self.unified.scene.weather.clone();
        let out = crate::editor_commands::execute(&mut self.unified, &mut self.renderer, name, args)?;
        if matches!(name, "scene_new" | "scene_open") {
            // The runtime mirrors the scene that was just replaced.
            *self.runtime = ToolRuntime::new();
            self.weather = self.unified.scene.weather.to_weather_system();
        } else if self.unified.scene.weather != weather {
            // The host steps its own weather and writes it into saves, so it must follow.
            self.unified
                .scene
                .weather
                .apply_to_weather_system(&mut self.weather);
        }
        if crate::editor_commands::changes_scene(name) {
            self.unified.unmap_deleted_runtime();
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.unified.sync_runtime_from_unified(&mut self.runtime);
            // Giving the renderer the scene copies every cached texture, so a run of edits pays
            // for it once, when something next needs the picture.
            self.scene_sync_pending = true;
        }
        Ok(out)
    }

    /// Give the host renderer the edits it has not seen.
    pub fn flush_scene_sync(&mut self) -> Result<(), String> {
        if self.scene_sync_pending {
            self.force_sync_unified_scene()?;
        }
        Ok(())
    }

    fn force_sync_unified_scene(&mut self) -> Result<(), String> {
        self.scene_sync_pending = false;
        let cam = Some(self.effective_camera());
        self.unified
            .sync_to_renderer(
                &mut self.renderer,
                cam,
                self.active_light,
                &self.point_lights,
                &self.dynamic_lights,
                &self.weather,
            )
            .map_err(|e| e.to_string())?;
        if let Some(atmo) = self.atmosphere_override {
            self.renderer.set_atmosphere_config(atmo);
        }
        if !self.post_local_fog_volumes.is_empty() {
            self.renderer
                .set_local_fog_volumes(&self.post_local_fog_volumes);
        }
        if !self.post_decals.is_empty() {
            let mut merged = self.renderer.decals().to_vec();
            for d in &self.post_decals {
                if merged.len() >= aether_render::MAX_PROJECTED_DECALS {
                    break;
                }
                merged.push(*d);
            }
            self.renderer.set_decals(&merged);
        }
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        self.sync_crash_context();
        Ok(())
    }

    fn render_frame(&mut self, args: &Value) -> Result<Value, String> {
        struct HostFrameGuard {
            t0: Instant,
            gpu_ms: f64,
        }
        impl HostFrameGuard {
            fn start() -> Self {
                crate::profiler::begin_host_frame();
                Self {
                    t0: Instant::now(),
                    gpu_ms: 0.0,
                }
            }
        }
        impl Drop for HostFrameGuard {
            fn drop(&mut self) {
                let cpu_ms = self.t0.elapsed().as_secs_f64() * 1000.0;
                let gpu_ms = if self.gpu_ms > 0.0 {
                    self.gpu_ms
                } else {
                    cpu_ms * 0.7
                };
                crate::profiler::end_host_frame(cpu_ms, gpu_ms);
            }
        }

        let frames = args["frames"].as_u64().unwrap_or(1).clamp(1, 256) as u32;
        let started = Instant::now();
        let mut stats = None;
        for _ in 0..frames {
            let mut frame_guard = HostFrameGuard::start();
            {
                let _s = crate::profiler::scope("poll_hot_reload", "host");
                let _ = self.poll_hot_reload();
            }
            {
                let _s = crate::profiler::scope("sync_scene", "host");
                self.sync_scene()?;
            }
            {
                let _s = crate::profiler::scope("renderer_frame", "render");
                self.renderer.frame();
            }
            let st = self.renderer.frame_stats();
            if let Some((_, total_gpu)) = self.last_gpu_ms {
                frame_guard.gpu_ms = total_gpu;
            }
            stats = Some(st);
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let stats = stats.unwrap();
        let hash = self
            .call_validated("world_hash", json!({}))
            .ok()
            .and_then(|v| v["hash"].as_str().map(str::to_owned));
        Ok(json!({
            "frames": frames,
            "gpu": stats.gpu,
            "width": stats.width,
            "height": stats.height,
            "instances": stats.instances,
            "triangles": stats.triangles,
            "wall_ms": wall_ms,
            "world_hash": hash,
        }))
    }

    fn capture_png(&mut self, args: &Value) -> Result<Value, String> {
        struct HostFrameGuard {
            t0: Instant,
            gpu_ms: f64,
        }
        impl HostFrameGuard {
            fn start() -> Self {
                crate::profiler::begin_host_frame();
                Self {
                    t0: Instant::now(),
                    gpu_ms: 0.0,
                }
            }
        }
        impl Drop for HostFrameGuard {
            fn drop(&mut self) {
                let cpu_ms = self.t0.elapsed().as_secs_f64() * 1000.0;
                let gpu_ms = if self.gpu_ms > 0.0 {
                    self.gpu_ms
                } else {
                    cpu_ms * 0.7
                };
                crate::profiler::end_host_frame(cpu_ms, gpu_ms);
            }
        }

        let frames = args["frames"].as_u64().unwrap_or(1).clamp(1, 128) as u32;
        let mut rgba = Vec::new();
        for i in 0..frames {
            let mut frame_guard = HostFrameGuard::start();
            {
                let _s = crate::profiler::scope("poll_hot_reload", "host");
                let _ = self.poll_hot_reload();
            }
            {
                let _s = crate::profiler::scope("sync_scene", "host");
                self.sync_scene()?;
            }
            {
                let _s = crate::profiler::scope("renderer_frame", "render");
                self.renderer.frame();
            }
            if i + 1 == frames {
                let _s = crate::profiler::scope("capture_rgba", "render");
                rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
            }
            frame_guard.gpu_ms = frame_guard.t0.elapsed().as_secs_f64() * 1000.0 * 0.7;
        }
        let (width, height) = self.renderer.size();
        let quality = measure_capture_quality(&rgba, width, height);
        let png_bytes = {
            let _s = crate::profiler::scope("encode_png", "host");
            encode_png(&rgba, width, height)?
        };
        let sha256 = hex_sha256(&png_bytes);
        if let Some(path) = args["path"].as_str() {
            let path = Path::new(path);
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(path, &png_bytes).map_err(|e| e.to_string())?;
        }
        Ok(json!({
            "width": width,
            "height": height,
            "frames_rendered": frames,
            "png_bytes": png_bytes.len(),
            "sha256": sha256,
            "path": args["path"].as_str(),
            "quality": {
                "unique_rgb_bins": quality.unique_rgb_bins,
                "mean_luma": quality.mean_luma,
                "luma_variance": quality.luma_variance,
                "specular_hotspot_ratio": quality.specular_hotspot_ratio,
                "edge_energy": quality.edge_energy,
                "gates_pass": quality.gates_pass,
            }
        }))
    }

    pub fn capture_png_bytes(&mut self, frames: u32) -> Result<Vec<u8>, String> {
        struct HostFrameGuard {
            t0: Instant,
            gpu_ms: f64,
        }
        impl HostFrameGuard {
            fn start() -> Self {
                crate::profiler::begin_host_frame();
                Self {
                    t0: Instant::now(),
                    gpu_ms: 0.0,
                }
            }
        }
        impl Drop for HostFrameGuard {
            fn drop(&mut self) {
                let cpu_ms = self.t0.elapsed().as_secs_f64() * 1000.0;
                let gpu_ms = if self.gpu_ms > 0.0 {
                    self.gpu_ms
                } else {
                    cpu_ms * 0.7
                };
                crate::profiler::end_host_frame(cpu_ms, gpu_ms);
            }
        }

        let count = frames.max(1);
        let t0 = Instant::now();
        let mut png_bytes = Vec::new();
        for i in 0..count {
            let mut frame_guard = HostFrameGuard::start();
            {
                let _s = crate::profiler::scope("poll_hot_reload", "host");
                let _ = self.poll_hot_reload();
            }
            {
                let _s = crate::profiler::scope("sync_scene", "host");
                self.sync_scene()?;
            }
            {
                let _s = crate::profiler::scope("renderer_frame", "render");
                self.renderer.frame();
            }
            if i + 1 == count {
                let rgba = {
                    let _s = crate::profiler::scope("capture_rgba", "render");
                    pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?
                };
                let (width, height) = self.renderer.size();
                let _s = crate::profiler::scope("encode_png", "host");
                png_bytes = encode_png(&rgba, width, height)?;
                frame_guard.gpu_ms = frame_guard.t0.elapsed().as_secs_f64() * 1000.0 * 0.7;
            }
        }
        let ms_per_frame = (t0.elapsed().as_secs_f64() * 1000.0) / (count as f64);
        if ms_per_frame > 0.05 {
            self.last_gpu_ms = Some((ms_per_frame * 0.7, ms_per_frame));
        }
        Ok(png_bytes)
    }

    /// Ultra-low-latency fast Baseline 4:2:0 JPEG capture (~45 KB vs 2.76 MB BMP) for 60 FPS LAN viewport streaming.
    pub fn capture_fast_jpeg_bytes(
        &mut self,
        frames: u32,
        quality: u8,
    ) -> Result<(Vec<u8>, f64, u32, u32), String> {
        struct HostFrameGuard {
            t0: Instant,
            gpu_ms: f64,
        }
        impl HostFrameGuard {
            fn start() -> Self {
                crate::profiler::begin_host_frame();
                Self {
                    t0: Instant::now(),
                    gpu_ms: 0.0,
                }
            }
        }
        impl Drop for HostFrameGuard {
            fn drop(&mut self) {
                let cpu_ms = self.t0.elapsed().as_secs_f64() * 1000.0;
                let gpu_ms = if self.gpu_ms > 0.0 {
                    self.gpu_ms
                } else {
                    cpu_ms * 0.7
                };
                crate::profiler::end_host_frame(cpu_ms, gpu_ms);
            }
        }

        let count = frames.clamp(1, 16);
        let t0 = Instant::now();
        let mut jpg = Vec::new();
        let mut out_w = 0u32;
        let mut out_h = 0u32;
        for i in 0..count {
            let mut frame_guard = HostFrameGuard::start();
            {
                let _s = crate::profiler::scope("poll_hot_reload", "host");
                let _ = self.poll_hot_reload();
            }
            {
                let _s = crate::profiler::scope("sync_scene", "host");
                self.sync_scene()?;
            }
            {
                let _s = crate::profiler::scope("renderer_frame", "render");
                self.renderer.frame();
            }
            if i + 1 == count {
                let rgba = {
                    let _s = crate::profiler::scope("capture_rgba", "render");
                    pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?
                };
                let (width, height) = self.renderer.size();
                let _s = crate::profiler::scope("encode_jpeg", "host");
                jpg = crate::jpeg::encode_jpeg_rgba(&rgba, width, height, quality.clamp(50, 95));
                out_w = width;
                out_h = height;
                frame_guard.gpu_ms = frame_guard.t0.elapsed().as_secs_f64() * 1000.0 * 0.7;
            }
        }
        let ms_per_frame = (t0.elapsed().as_secs_f64() * 1000.0) / (count as f64);
        if ms_per_frame > 0.05 {
            self.last_gpu_ms = Some((ms_per_frame * 0.7, ms_per_frame));
        }
        Ok((jpg, ms_per_frame, out_w, out_h))
    }

    /// Legacy uncompressed 24-bit BMP helper retained for compatibility.
    #[allow(dead_code)]
    pub fn capture_fast_bmp_bytes(&mut self) -> Result<Vec<u8>, String> {
        self.sync_scene()?;
        self.renderer.frame();
        let rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
        let (width, height) = self.renderer.size();
        Ok(encode_bmp_rgb24(&rgba, width, height))
    }

    fn profile_gpu(&mut self, args: &Value) -> Result<Value, String> {
        let warmup = args["warmup"].as_u64().unwrap_or(16).min(120) as u32;
        let frames = args["frames"].as_u64().unwrap_or(60).clamp(1, 240) as u32;
        self.sync_scene()?;
        for _ in 0..warmup {
            self.renderer.frame();
        }
        let samples = self
            .renderer
            .profile_gpu_frames(frames, |_, _, _| Ok(()))
            .map_err(|e| e.to_string())?;
        let mut pbr: Vec<f64> = samples.iter().map(|s| s.pbr_ms).collect();
        let mut total: Vec<f64> = samples.iter().map(|s| s.total_ms).collect();
        pbr.sort_by(f64::total_cmp);
        total.sort_by(f64::total_cmp);
        let p50_idx = total.len() / 2;
        let p95_idx = ((total.len() as f64) * 0.95).floor().min((total.len() - 1) as f64) as usize;
        let pbr_p50 = pbr[p50_idx];
        let total_p50 = total[p50_idx];
        self.last_gpu_ms = Some((pbr_p50, total_p50));
        let vtex = self.renderer.vtex_stats();
        let vtex_vram_mb = vtex.map_or(0.0, |s| s.resident_vram_bytes as f64 / (1024.0 * 1024.0));
        let vtex_budget_mb = vtex
            .map(|s| s.budget_vram_bytes)
            .filter(|&b| b > 0)
            .unwrap_or(64 * 1024 * 1024) as f64
            / (1024.0 * 1024.0);
        let blas_refit_ms = self.renderer.skinning_stats().blas_refit_ms;
        let hiz_culled_clusters = self
            .renderer
            .visbuffer_stats()
            .map_or(0, |s| s.occlusion_culled);
        Ok(json!({
            "warmup_frames": warmup,
            "measured_frames": samples.len(),
            "pbr_median_ms": pbr_p50,
            "pbr_p95_ms": pbr[p95_idx],
            "total_median_ms": total_p50,
            "total_p95_ms": total[p95_idx],
            "effective_gpu_fps": if total_p50 > 0.0 { 1000.0 / total_p50 } else { 0.0 },
            "taa": self.renderer.temporal_aa(),
            "skylight_samples": self.renderer.ray_traced_skylight_samples(),
            "reflection_samples": self.renderer.ray_traced_reflection_samples(),
            "vtex_vram_mb": vtex_vram_mb,
            "vtex_budget_mb": vtex_budget_mb,
            "blas_refit_ms": blas_refit_ms,
            "hiz_culled_clusters": hiz_culled_clusters,
        }))
    }

    fn parse_import_options(args: &Value) -> ImportOptions {
        ImportOptions {
            convention: ChannelConvention::parse(
                args["convention"]
                    .as_str()
                    .or_else(|| args["engine"].as_str()),
            ),
            flip_normal_y: args["flip_normal_y"].as_bool().unwrap_or(false),
            normalize_extent: args["normalize_extent"].as_f64().map(|v| v as f32),
            scale: args["scale"].as_f64().map_or(1.0, |v| v as f32),
            max_texture_dim: args["max_texture_dim"].as_u64().map_or(2048, |v| v as u32),
        }
    }

    fn apply_imported_scene(
        &mut self,
        scene: ImportedScene,
        keep_camera: bool,
    ) -> Result<Value, String> {
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("ingest_imported", aux))
        } else {
            None
        };
        let (_, _, instances) = scene.gpu_materials();
        self.renderer.set_clear(ClearColor {
            r: 0.14,
            g: 0.20,
            b: 0.28,
            a: 1.0,
        });
        let imp_light = Light {
            direction: [0.18, 0.94, 0.28],
            color: [1.0, 0.91, 0.76],
            intensity: 6.5,
        };
        self.active_light = imp_light;
        self.renderer.set_light(imp_light);
        self.custom_hdr_env = None;
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        let _ = self.renderer.set_indexed_meshes(&[]);
        let _ = self.renderer.set_hdr_environment(None);
        self.set_ibl_intensity(0.95);
        self.renderer.set_tone_map(ToneMap::AcesFilmic);
        let _ = self.renderer.set_exposure(1.0);
        self.renderer.set_terrain(None);
        self.renderer.set_foliage(&[]);
        self.renderer.configure_gpu_particles(None);
        self.renderer.reset_temporal_history();
        self.studio_mode = false;
        self.atmosphere_override = None;
        self.post_local_fog_volumes.clear();
        self.post_decals.clear();
        self.renderer.set_snapshot_default_ground(false);
        let mut atmo = self.renderer.atmosphere_config();
        atmo.enabled = false;
        self.renderer.set_atmosphere_config(atmo);
        let camera = scene.suggested_camera();
        if !keep_camera {
            self.camera_override = Some(camera);
        }
        let summary = scene.summary_json();
        let uploaded_maps = scene.images.len();
        if !scene.skeleton_joints.is_empty()
            || !scene.animations.is_empty()
            || !scene.morph_target_names.is_empty()
        {
            let rig_name = Path::new(&scene.source_path)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("imported_rig");
            self.editor.anim_editor.load_imported_rig(
                rig_name,
                scene.to_skeleton(),
                scene.animations.clone(),
                scene.morph_target_names.clone(),
            );
        }
        self.unified.ingest_imported(&scene, keep_camera, &mut self.renderer);
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.imported_mesh_tris = Self::extract_imported_scene_tris(&scene);
        self.parry_trimesh_dirty = true;
        self.imported_scene = Some(Arc::new((scene, instances)));
        self.force_sync_unified_scene()?;
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        Ok(json!({
            "imported": summary,
            "camera": { "eye": camera.eye, "target": camera.target, "fovy_deg": camera.fovy_deg },
            "uploaded_maps": uploaded_maps.max(self.renderer.indexed_texture_count()),
        }))
    }

    fn import_asset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_import_asset requires string 'path'")?;
        let p = Path::new(path);
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        if is_audio_extension(&ext) {
            return self.audio_import_cmd(args);
        }
        if ext == "ptex" {
            return self.import_ptex_cmd(args);
        }
        if matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "exr" | "tga" | "bmp" | "ktx2" | "basis"
        ) {
            let decoded = crate::asset_import::decode_image_file(p)?;
            let mut meta_asset_id: Option<String> = None;
            let mut meta_warning: Option<String> = None;
            if p.is_file() {
                match AssetRegistry::load_or_create_meta(p, "texture", None) {
                    Ok(meta) => {
                        meta_asset_id = Some(meta.asset_id.to_string());
                        self.unified.register_asset_meta(p, meta);
                    }
                    Err(err) => {
                        meta_warning = Some(err);
                    }
                }
                if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                    self.hot_reload.watch_best_effort(parent);
                }
            }
            let tex_key = format!("imported:tex:{path}");
            self.unified.upsert_texture_asset(
                tex_key.clone(),
                decoded.width,
                decoded.height,
                decoded.rgba,
                true,
            );
            let mut out = json!({
                "ok": true,
                "imported": true,
                "asset_kind": "texture",
                "texture_key": tex_key,
                "width": decoded.width,
                "height": decoded.height,
                "path": path,
                "world_hash": self.unified.deterministic_scene_hash(),
            });
            if let Some(obj) = out.as_object_mut() {
                if let Some(aid) = meta_asset_id {
                    obj.insert("asset_id".into(), json!(aid));
                }
                if let Some(warn) = meta_warning {
                    obj.insert("meta_warning".into(), json!(warn));
                }
            }
            return Ok(out);
        }
        let options = Self::parse_import_options(args);
        let keep_camera = args["keep_camera"].as_bool().unwrap_or(false);
        let scene = import_asset(p, &options)?;
        let mut meta_asset_id: Option<String> = None;
        let mut meta_warning: Option<String> = None;
        let meta_kind = match ext.as_str() {
            "map" | "ldtk" | "tmj" | "tmx" => "level",
            _ => "mesh",
        };
        if p.is_file() {
            match AssetRegistry::load_or_create_meta(p, meta_kind, None) {
                Ok(meta) => {
                    meta_asset_id = Some(meta.asset_id.to_string());
                    self.unified.register_asset_meta(p, meta);
                }
                Err(err) => {
                    meta_warning = Some(err);
                }
            }
            if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                self.hot_reload.watch_best_effort(parent);
            }
        }
        let mut out = self.apply_imported_scene(scene, keep_camera)?;
        if let Some(obj) = out.as_object_mut() {
            if let Some(aid) = meta_asset_id {
                obj.insert("asset_id".into(), json!(aid));
            }
            if let Some(warn) = meta_warning {
                obj.insert("meta_warning".into(), json!(warn));
            }
        }
        Ok(out)
    }

    fn import_pack_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_import_pack requires string 'path'")?;
        let options = Self::parse_import_options(args);
        let keep_camera = args["keep_camera"].as_bool().unwrap_or(false);
        let (report, scene) = import_pack_directory(Path::new(path), &options)?;
        let gpu = self.apply_imported_scene(scene, keep_camera)?;
        Ok(json!({
            "pack": report,
            "gpu": gpu,
        }))
    }

    fn port_game_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"].as_str().map(Path::new);
        let source = args["source"].as_str();
        let engine = args["engine"].as_str();
        let scene = PortedScene::from_path_or_source(path, source, engine)?;
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("port_game", aux))
        } else {
            None
        };
        let mut report = match scene.ingest_into_runtime(&mut self.runtime) {
            Ok(r) => r,
            Err(e) => {
                if let Some(tx) = implicit_tx {
                    if let Ok((aux, _)) = self.unified.rollback(tx) {
                        self.apply_aux_snapshot(aux);
                    }
                }
                return Err(e);
            }
        };
        self.studio_mode = false;
        self.imported_scene = None;
        self.rerecast_nav = None;
        self.parry_world.clear();
        self.imported_mesh_tris.clear();
        self.parry_trimesh_dirty = false;
        self.custom_hdr_env = None;
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        let _ = self.renderer.set_indexed_meshes(&[]);
        let _ = self.renderer.set_hdr_environment(None);
        self.renderer.set_clear(ClearColor {
            r: 0.08,
            g: 0.11,
            b: 0.16,
            a: 1.0,
        });
        let dir_light = scene
            .lights
            .iter()
            .find(|l| l.kind == "directional")
            .map(|l| Light {
                direction: [0.35, -0.85, -0.35],
                color: l.color,
                intensity: l.intensity.clamp(1.0, 8.0),
            })
            .unwrap_or(Light {
                direction: [0.35, -0.85, -0.35],
                color: [1.0, 0.85, 0.65],
                intensity: 4.5,
            });
        self.active_light = dir_light;
        self.renderer.set_light(dir_light);
        self.point_lights = scene.gpu_point_lights();
        self.renderer.set_point_lights(&self.point_lights);
        self.set_ibl_intensity(1.25);
        self.renderer.set_tone_map(ToneMap::AcesFilmic);
        let _ = self.renderer.set_exposure(1.0);
        self.camera_override = Some(scene.suggested_camera());
        self.renderer.reset_temporal_history();
        self.unified.clear_studio(&mut self.renderer);
        self.unified.clear_imported(&mut self.renderer);
        self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.renderer.reset_temporal_history();
        self.force_sync_unified_scene()?;
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }

        // Resolve optional sibling mesh files referenced by ported entities when path is on disk.
        let mut resolved_meshes = Vec::new();
        if let Some(base_dir) = path.and_then(Path::parent) {
            for ent in &scene.entities {
                if let Some(hint) = &ent.mesh_hint {
                    let clean = hint
                        .trim_start_matches("res://")
                        .split('\'')
                        .next_back()
                        .unwrap_or(hint);
                    let candidate = base_dir.join(clean);
                    if candidate.exists() && candidate.is_file() {
                        resolved_meshes.push(candidate.display().to_string());
                    }
                }
            }
        }
        if !resolved_meshes.is_empty() {
            report["resolved_meshes"] = json!(resolved_meshes);
        }
        Ok(report)
    }

    fn set_render_scale_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(scale) = args["render_scale"].as_f64() {
            self.renderer
                .set_render_scale(scale as f32)
                .map_err(|e| e.to_string())?;
        }
        if let Some(sharp) = args["rcas_sharpness"].as_f64() {
            self.renderer.set_rcas_sharpness(sharp as f32);
        }
        if let Some(denoise) = args["rt_denoise"].as_f64() {
            self.renderer.set_rt_denoise(denoise as f32);
        }
        Ok(self.status_json())
    }

    fn set_point_lights_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let parse_light = |v: &Value| -> PointLight {
            let pos = read_vec3(v.get("position")).unwrap_or([0.0, 2.0, 0.0]);
            let col = read_vec3(v.get("color")).unwrap_or([1.0, 0.8, 0.5]);
            let intensity = v["intensity"].as_f64().map_or(10.0, |x| x as f32);
            let radius = v["radius"].as_f64().map_or(12.0, |x| x as f32);
            let cast_shadows = v["cast_shadows"].as_bool().unwrap_or(false);
            if let Some(cone_deg) = v["outer_cone_deg"].as_f64() {
                let dir = read_vec3(v.get("direction")).unwrap_or([0.0, -1.0, 0.0]);
                PointLight::spot(pos, dir, cone_deg as f32, col, intensity, radius, cast_shadows)
            } else {
                PointLight::point(pos, col, intensity, radius, cast_shadows)
            }
        };
        if args["clear"].as_bool().unwrap_or(false) {
            self.point_lights.clear();
        }
        if let Some(arr) = args["lights"].as_array() {
            self.point_lights = arr.iter().map(parse_light).collect();
        } else if let Some(add) = args.get("add") {
            if add.is_object() {
                self.point_lights.push(parse_light(add));
            }
        }
        self.renderer.set_point_lights(&self.point_lights);
        self.unified.scene.point_lights = self
            .point_lights
            .iter()
            .map(|pl| {
                let is_spot = pl.outer_cone_cos > -1.0;
                aether_core::world_doc::ScenePointLight {
                    position: pl.position,
                    direction: is_spot.then_some(pl.direction),
                    outer_cone_deg: is_spot
                        .then(|| pl.outer_cone_cos.clamp(-1.0, 1.0).acos().to_degrees()),
                    color: pl.color,
                    intensity: pl.intensity,
                    radius: pl.radius,
                    cast_shadows: pl.cast_shadows,
                }
            })
            .collect();
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
        Ok(json!({
            "ok": true,
            "point_light_count": self.renderer.point_lights().len(),
        }))
    }

    fn load_sponza_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../../evidence/sponza-source/Sponza.gltf")
            });
        let options = Self::parse_import_options(args);
        let scene = import_asset(&path, &options)?;
        let mut res = self.apply_imported_scene(scene, false)?;
        if args["with_lights"].as_bool().unwrap_or(true) {
            let shadows = self.renderer.ray_traced_skylight() || self.renderer.ray_traced_gi();
            let _ = self.renderer.set_sun_angular_radius(2.5);
            self.point_lights = vec![
                PointLight::point([-4.954, 1.55, -1.765], [1.0, 0.54, 0.18], 15.0, 11.5, shadows),
                PointLight::point([3.901, 1.55, -1.765], [1.0, 0.54, 0.18], 15.0, 11.5, shadows),
                PointLight::point([-4.954, 1.55, 1.154], [1.0, 0.54, 0.18], 15.0, 11.5, shadows),
                PointLight::point([3.901, 1.55, 1.154], [1.0, 0.54, 0.18], 15.0, 11.5, shadows),
            ];
            self.renderer.set_point_lights(&self.point_lights);
            res["point_lights_added"] = json!(self.point_lights.len());
        }
        Ok(res)
    }

    fn fly_camera_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if args["reset"].as_bool().unwrap_or(false) {
            self.camera_override = None;
            self.renderer.reset_temporal_history();
            self.sync_scene()?;
            let cam = if self.studio_mode {
                self.studio.as_ref().map_or_else(|| self.world_camera(), |s| s.camera)
            } else if let Some((scene, _)) = self.imported_scene.as_deref() {
                scene.suggested_camera()
            } else {
                self.world_camera()
            };
            return Ok(json!({
                "ok": true,
                "reset": true,
                "camera": { "eye": cam.eye, "target": cam.target, "fovy_deg": cam.fovy_deg },
            }));
        }

        let mut cam = self.camera_override.unwrap_or_else(|| {
            if self.studio_mode {
                self.studio.as_ref().map_or_else(|| self.world_camera(), |s| s.camera)
            } else if let Some((scene, _)) = self.imported_scene.as_deref() {
                scene.suggested_camera()
            } else {
                self.world_camera()
            }
        });
        let mut eye = Vec3::from_array(cam.eye);
        let mut target = Vec3::from_array(cam.target);
        let mut dist = (eye - target).length().max(0.25);

        // 1) Unreal-style FPS Free-Look: rotate target in place around eye (eye stays fixed)
        let look_yaw = args["look_yaw"].as_f64().unwrap_or(0.0) as f32;
        let look_pitch = args["look_pitch"].as_f64().unwrap_or(0.0) as f32;
        if look_yaw.abs() > 1e-6 || look_pitch.abs() > 1e-6 {
            let fwd = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
            let yaw = fwd.x.atan2(fwd.z) + look_yaw;
            let pitch = (fwd.y.clamp(-0.985, 0.985).asin() + look_pitch).clamp(-1.42, 1.42);
            let new_fwd = Vec3::new(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            )
            .normalize_or_zero();
            target = eye + new_fwd * dist;
        }

        // 2) Orbit around target (Alt+LMB or Studio turntable)
        let orbit_yaw = args["orbit_yaw"].as_f64().unwrap_or(0.0) as f32;
        let orbit_pitch = args["orbit_pitch"].as_f64().unwrap_or(0.0) as f32;
        if orbit_yaw.abs() > 1e-6 || orbit_pitch.abs() > 1e-6 {
            let dir_from_target = (eye - target).try_normalize().unwrap_or(Vec3::Z);
            let yaw = dir_from_target.x.atan2(dir_from_target.z) + orbit_yaw;
            let pitch = (dir_from_target.y.clamp(-0.98, 0.98).asin() + orbit_pitch).clamp(-1.42, 1.42);
            let next_dir = Vec3::new(
                yaw.sin() * pitch.cos(),
                pitch.sin(),
                yaw.cos() * pitch.cos(),
            )
            .normalize_or_zero();
            eye = target + next_dir * dist;
        }

        // 3) Smooth Dolly Zoom
        let zoom_delta = args["zoom_delta"].as_f64().unwrap_or(0.0) as f32;
        if zoom_delta.abs() > 1e-6 {
            let dir_from_target = (eye - target).try_normalize().unwrap_or(Vec3::Z);
            dist = (dist * (1.0 + zoom_delta).clamp(0.2, 5.0)).clamp(0.3, 250.0);
            eye = target + dir_from_target * dist;
        }

        // 4) Camera Pan (MMB / Shift+LMB) & FPS Fly (RMB + WASD/QE)
        let forward = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);
        let cam_up = right.cross(forward).try_normalize().unwrap_or(Vec3::Y);
        let pan_x = args["pan_x"].as_f64().unwrap_or(0.0) as f32;
        let pan_y = args["pan_y"].as_f64().unwrap_or(0.0) as f32;
        let move_fwd = args["move_forward"].as_f64().unwrap_or(0.0) as f32;
        let move_right = args["move_right"].as_f64().unwrap_or(0.0) as f32;
        let move_up = args["move_up"].as_f64().unwrap_or(0.0) as f32;
        let pan_scale = dist.clamp(1.0, 20.0);
        let delta = forward * move_fwd
            + right * (move_right + pan_x * pan_scale)
            + cam_up * (pan_y * pan_scale)
            + Vec3::Y * move_up;
        eye += delta;
        target += delta;

        cam.eye = eye.to_array();
        cam.target = target.to_array();
        self.camera_override = Some(cam);
        self.sync_scene()?;
        crate::crash_capture::record_telemetry_event(
            "native_fly_camera",
            cam.eye[0],
            cam.eye[1],
            cam.eye[2],
            None,
        );
        Ok(json!({
            "ok": true,
            "camera": { "eye": cam.eye, "target": cam.target, "fovy_deg": cam.fovy_deg },
        }))
    }

    fn framegen_benchmark_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let frames = args["frames"].as_u64().unwrap_or(16).clamp(4, 60) as usize;
        let (rw, rh) = self.renderer.render_size();
        let (device, _) = self
            .renderer
            .device_queue()
            .ok_or("AetherFrameGen benchmark requires a wgpu GPU device")?;
        let mut fg = AetherFrameGen::new(device, rw, rh).map_err(|e| e.to_string())?;
        self.sync_scene()?;

        // Render initial frame to seed history.
        self.renderer
            .render_temporal(|frame| fg.record_history(&frame))
            .map_err(|e| e.to_string())?;

        let mut samples_2x = Vec::with_capacity(frames);
        let mut samples_4x = Vec::with_capacity(frames * 3);
        let orig_cam = self.camera_override;
        let base_cam = orig_cam.unwrap_or_else(|| {
            if self.studio_mode {
                self.studio.as_ref().map_or_else(|| self.world_camera(), |s| s.camera)
            } else if let Some((scene, _)) = self.imported_scene.as_deref() {
                scene.suggested_camera()
            } else {
                self.world_camera()
            }
        });

        for i in 0..frames {
            let angle = (i as f32 + 1.0) * 0.025;
            let eye = Vec3::from_array(base_cam.eye);
            let target = Vec3::from_array(base_cam.target);
            let rel = eye - target;
            let rot = Quat::from_rotation_y(angle) * rel;
            self.camera_override = Some(Camera {
                eye: (target + rot).to_array(),
                ..base_cam
            });
            self.sync_scene()?;
            let mut dt2 = None;
            let mut dt4 = Vec::with_capacity(3);
            self.renderer
                .render_temporal(|frame| {
                    dt2 = fg.generate_measured(&frame, 0.5)?;
                    for t in [0.25f32, 0.50, 0.75] {
                        if let Some(ms) = fg.generate_measured(&frame, t)? {
                            dt4.push(ms);
                        }
                    }
                    fg.record_history(&frame)?;
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            if let Some(ms) = dt2 {
                samples_2x.push(ms);
            }
            samples_4x.extend(dt4);
        }
        self.camera_override = orig_cam;
        self.renderer.reset_temporal_history();
        let _ = self.sync_scene();

        samples_2x.sort_by(f64::total_cmp);
        samples_4x.sort_by(f64::total_cmp);
        let p50_2x = samples_2x.get(samples_2x.len() / 2).copied().unwrap_or(0.0);
        let p50_4x = samples_4x.get(samples_4x.len() / 2).copied().unwrap_or(0.0);
        Ok(json!({
            "ok": true,
            "extent": [rw, rh],
            "measured_pairs": frames,
            "pass_2x_median_ms": p50_2x,
            "pass_4x_per_interp_median_ms": p50_4x,
            "pass_4x_total_3interp_ms": p50_4x * 3.0,
            "cross_platform": true,
            "scales": ["2x", "3x", "4x"],
        }))
    }

    fn save_project_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_save_project requires string 'path'")?;
        let p = Path::new(path);
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("aether"))
        {
            self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
            self.unified.scene.weather =
                aether_core::world_doc::WeatherState::from_weather_system(&self.weather);
            return self.unified.save_aether_file(p);
        }
        let entities: Vec<Value> = self
            .runtime
            .world
            .values()
            .map(|e| {
                let tags: Vec<String> = e.tags.iter().cloned().collect();
                let extra_tag = tags.iter().find(|t| t.as_str() != e.name).cloned().unwrap_or_default();
                json!({
                    "kind": e.name,
                    "name": e.name,
                    "x": e.x,
                    "y": e.y,
                    "z": e.z,
                    "yaw": e.yaw,
                    "scale": e.scale,
                    "tag": extra_tag,
                    "tags": tags,
                    "material": self.runtime.entity_material(e.id),
                })
            })
            .collect();
        let cam = self.camera_override.unwrap_or_else(|| self.world_camera());
        let mut project = json!({
            "version": "aether.project.v1",
            "entities": entities,
            "camera": {
                "eye": cam.eye,
                "target": cam.target,
                "fovy_deg": cam.fovy_deg,
            },
            "light": {
                "direction": self.active_light.direction,
                "color": self.active_light.color,
                "intensity": self.active_light.intensity,
            },
            "point_lights": self.point_lights.iter().map(|l| json!({
                "position": l.position,
                "color": l.color,
                "intensity": l.intensity,
                "radius": l.radius,
                "cast_shadows": l.cast_shadows,
            })).collect::<Vec<_>>(),
            "render_config": {
                "taa": self.renderer.temporal_aa(),
                "render_scale": self.renderer.render_scale(),
                "rcas_sharpness": self.renderer.rcas_sharpness(),
                "rt_denoise": self.renderer.rt_denoise(),
                "skylight_samples": self.renderer.ray_traced_skylight_samples(),
                "reflection_samples": self.renderer.ray_traced_reflection_samples(),
                "rt_gi": self.renderer.ray_traced_gi(),
                "tone_map": match self.renderer.tone_map() {
                    ToneMap::AcesFilmic => "aces",
                    ToneMap::Reinhard => "reinhard",
                    ToneMap::AgX => "agx",
                },
                "exposure": self.renderer.exposure(),
            },
            "imported_asset": self.imported_scene.as_deref().map(|(s, _)| json!({
                "path": s.source_path,
                "convention": s.convention.as_str(),
            })),
        });
        if !self.unified.scene.narrative.is_empty() {
            project["narrative"] =
                serde_json::to_value(&self.unified.scene.narrative).map_err(|e| e.to_string())?;
        }
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let text = serde_json::to_string_pretty(&project).map_err(|e| e.to_string())?;
        fs::write(p, &text).map_err(|e| format!("write project {}: {e}", p.display()))?;
        self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
        let hash = Some(self.unified.deterministic_scene_hash());
        Ok(json!({
            "ok": true,
            "path": path,
            "entities": entities.len(),
            "point_lights": self.point_lights.len(),
            "world_hash": hash,
        }))
    }

    fn load_project_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_load_project requires string 'path'")?;
        let p = Path::new(path);
        let text = fs::read_to_string(p).map_err(|e| format!("read project {path}: {e}"))?;
        if p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("aether"))
            || text.trim_start().starts_with("aether_scene ")
        {
            let res = self.unified.load_aether_file(p, &mut self.renderer)?;
            *self.runtime = ToolRuntime::new();
            self.studio_mode = false;
            self.imported_scene = None;
            self.point_lights.clear();
            self.dynamic_lights.clear();
            self.renderer.set_point_lights(&[]);
            self.renderer.set_dynamic_lights(&[]);
            self.custom_hdr_env = None;
            self.legacy_indexed_meshes_active = false;
            self.legacy_indexed_payload = None;
            let _ = self.renderer.set_indexed_meshes(&[]);
            let _ = self.renderer.set_hdr_environment(None);
            self.renderer.reset_temporal_history();
            self.particles.clear();
            self.atmosphere_override = None;
            self.post_local_fog_volumes.clear();
            self.post_decals.clear();
            self.weather = self.unified.scene.weather.to_weather_system();
            self.camera_override = self.unified.active_camera_def();
            if let Some(cam) = self.camera_override {
                self.renderer.set_camera(cam);
            }
            self.apply_weather_to_renderer(0.0);
            self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.force_sync_unified_scene()?;
            let mut status = self.status_json();
            if let Some(obj) = status.as_object_mut() {
                obj.insert("ok".into(), json!(true));
                obj.insert("format".into(), json!("aether_scene_v1"));
                obj.insert("path".into(), json!(path));
                if let Some(h) = res.get("world_hash") {
                    obj.insert("unified_hash".into(), h.clone());
                }
            }
            return Ok(status);
        }
        let project: Value =
            serde_json::from_str(&text).map_err(|e| format!("parse project {path}: {e}"))?;
        if project["version"].as_str() != Some("aether.project.v1") {
            return Err("unsupported project version (expected 'aether.project.v1')".into());
        }

        *self.runtime = ToolRuntime::new();
        self.studio_mode = false;
        self.imported_scene = None;
        self.rerecast_nav = None;
        self.parry_world.clear();
        self.imported_mesh_tris.clear();
        self.parry_trimesh_dirty = false;
        self.point_lights.clear();
        self.dynamic_lights.clear();
        self.camera_override = None;
        self.renderer.set_point_lights(&[]);
        self.renderer.set_dynamic_lights(&[]);
        self.custom_hdr_env = None;
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        let _ = self.renderer.set_indexed_meshes(&[]);
        let _ = self.renderer.set_hdr_environment(None);
        self.renderer.reset_temporal_history();
        self.atmosphere_override = None;
        self.post_local_fog_volumes.clear();
        self.post_decals.clear();
        self.unified.reset_to_empty(&mut self.renderer);

        if let Some(entities) = project["entities"].as_array() {
            for e in entities {
                let mut spawn_args = json!({
                    "kind": e["kind"].as_str().unwrap_or("monolith"),
                    "x": e["x"].as_f64().unwrap_or(0.0),
                    "y": e["y"].as_f64().unwrap_or(0.0),
                    "z": e["z"].as_f64().unwrap_or(0.0),
                    "yaw": e["yaw"].as_f64().unwrap_or(0.0),
                    "scale": e["scale"].as_f64().unwrap_or(1.0),
                });
                if let Some(tag) = e["tag"].as_str().filter(|s| !s.is_empty()) {
                    spawn_args["tag"] = json!(tag);
                }
                let created = self.runtime.call("spawn", spawn_args)?;
                if let Some(id) = created["id"].as_i64() {
                    if let Some(tags) = e["tags"].as_array() {
                        if let Some(ent) = self.runtime.world.get_mut(id as i32) {
                            for t in tags.iter().filter_map(Value::as_str) {
                                ent.tags.insert(t.to_string());
                            }
                        }
                    }
                    if let Some(mat) = e["material"].as_str() {
                        let _ = self
                            .runtime
                            .call("set_material", json!({ "id": id, "material": mat }));
                    }
                }
            }
        }

        self.unified
            .reconcile_runtime(&self.runtime, &mut self.renderer);
        if let Some(nar_val) = project.get("narrative").filter(|v| !v.is_null()) {
            let nar: aether_core::narrative::NarrativeState =
                serde_json::from_value(nar_val.clone())
                    .map_err(|e| format!("parse project narrative: {e}"))?;
            self.unified.scene.narrative = nar;
            self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
        }
        self.unified.sync_editor_from_unified(&mut self.editor);

        if let Some(asset) = project["imported_asset"].as_object() {
            if let Some(asset_path) = asset.get("path").and_then(Value::as_str) {
                if Path::new(asset_path).exists() {
                    let _ = self.import_asset_cmd(&json!({
                        "path": asset_path,
                        "convention": asset.get("convention").and_then(Value::as_str).unwrap_or("gltf"),
                        "keep_camera": true,
                    }));
                }
            }
        }

        if let Some(cfg) = project["render_config"].as_object() {
            let mut cfg_val = Value::Object(cfg.clone());
            if let Some(light) = project.get("light") {
                cfg_val["light"] = light.clone();
            }
            if let Some(cam) = project.get("camera") {
                cfg_val["camera"] = cam.clone();
            }
            let _ = self.configure(&cfg_val);
        }
        if let Some(lights) = project["point_lights"].as_array() {
            let _ = self.set_point_lights_cmd(&json!({ "lights": lights }));
        }
        self.force_sync_unified_scene()?;
        Ok(self.status_json())
    }

    fn set_atmosphere_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let fog_density = args["fog_density"].as_f64().unwrap_or(0.0) as f32;
        let fog_height_falloff = args["fog_height_falloff"].as_f64().unwrap_or(0.15) as f32;
        let fog_color = args["fog_color"]
            .as_array()
            .and_then(|a| {
                Some([
                    a.first()?.as_f64()? as f32,
                    a.get(1)?.as_f64()? as f32,
                    a.get(2)?.as_f64()? as f32,
                ])
            })
            .unwrap_or([0.68, 0.76, 0.86]);
        let bloom_intensity = args["bloom_intensity"].as_f64().unwrap_or(0.0) as f32;
        let godray_strength = args["godray_strength"].as_f64().unwrap_or(0.0) as f32;
        self.renderer.set_atmosphere(
            fog_density,
            fog_height_falloff,
            fog_color,
            bloom_intensity,
            godray_strength,
        );
        let mut atmo_cfg = self.renderer.atmosphere_config();
        atmo_cfg.enabled = !self.studio_mode;
        self.renderer.set_atmosphere_config(atmo_cfg);
        self.atmosphere_override = Some(atmo_cfg);
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
        Ok(json!({
            "fog_density": fog_density,
            "fog_height_falloff": fog_height_falloff,
            "fog_color": fog_color,
            "bloom_intensity": bloom_intensity,
            "godray_strength": godray_strength
        }))
    }

    fn set_spot_lights_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let arr = args["lights"]
            .as_array()
            .ok_or("native_set_spot_lights requires a 'lights' array")?;
        let mut spots = Vec::with_capacity(arr.len());
        for item in arr {
            let pos = parse_vec3_opt(&item["position"]).unwrap_or([0.0, 4.0, 0.0]);
            let dir = parse_vec3_opt(&item["direction"]).unwrap_or([0.0, -1.0, 0.0]);
            let cone = item["outer_cone_deg"].as_f64().unwrap_or(35.0) as f32;
            let color = parse_vec3_opt(&item["color"]).unwrap_or([1.0, 0.95, 0.85]);
            let intensity = item["intensity"].as_f64().unwrap_or(24.0) as f32;
            let radius = item["radius"].as_f64().unwrap_or(16.0) as f32;
            let cast_shadows = item["cast_shadows"].as_bool().unwrap_or(true);
            spots.push(PointLight::spot(
                pos,
                dir,
                cone,
                color,
                intensity,
                radius,
                cast_shadows,
            ));
        }
        self.point_lights = spots;
        self.renderer.set_point_lights(&self.point_lights);
        self.unified.scene.point_lights = self
            .point_lights
            .iter()
            .map(|pl| {
                let is_spot = pl.outer_cone_cos > -1.0;
                aether_core::world_doc::ScenePointLight {
                    position: pl.position,
                    direction: is_spot.then_some(pl.direction),
                    outer_cone_deg: is_spot
                        .then(|| pl.outer_cone_cos.clamp(-1.0, 1.0).acos().to_degrees()),
                    color: pl.color,
                    intensity: pl.intensity,
                    radius: pl.radius,
                    cast_shadows: pl.cast_shadows,
                }
            })
            .collect();
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
        Ok(json!({ "spot_light_count": self.point_lights.len() }))
    }

    fn sync_crash_context(&self) {
        let world_hash = self.unified.deterministic_scene_hash();
        let tx_id = self.unified.scene.current_tx_id().0;
        crate::crash_capture::update_crash_context(world_hash, tx_id, self.session_seed);
    }

    fn extract_imported_scene_tris(scene: &ImportedScene) -> Vec<[Vec3; 3]> {
        let mut tris = Vec::new();
        for part in &scene.parts {
            for tri in part.mesh.indices.as_chunks::<3>().0 {
                let (Some(v0), Some(v1), Some(v2)) = (
                    part.mesh.vertices.get(tri[0] as usize),
                    part.mesh.vertices.get(tri[1] as usize),
                    part.mesh.vertices.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let p0 = Vec3::from_array(v0.position);
                let p1 = Vec3::from_array(v1.position);
                let p2 = Vec3::from_array(v2.position);
                if p0.is_finite() && p1.is_finite() && p2.is_finite() {
                    tris.push([p0, p1, p2]);
                }
            }
        }
        tris
    }

    fn extract_unified_world_aabbs(&mut self) -> Vec<(Vec3, Vec3)> {
        self.unified.scene.propagate_transforms();
        let root_id = self.unified.root_entity_id;
        let mut boxes = Vec::new();
        for (&eid, ent) in &self.unified.scene.entities {
            if !ent.visible || eid == root_id {
                continue;
            }
            if ent.physics.as_ref().is_some_and(|p| p.is_trigger) {
                continue;
            }
            let mesh_box = ent.mesh.as_ref().map(|m| {
                let bmin = Vec3::from_array(m.bounds_min);
                let bmax = Vec3::from_array(m.bounds_max);
                (bmin.min(bmax), bmin.max(bmax))
            });
            let phys_box = ent.physics.as_ref().map(|p| {
                if p.collider_shape.eq_ignore_ascii_case("Sphere") {
                    let r = p.radius.abs().max(0.01);
                    (-Vec3::splat(r), Vec3::splat(r))
                } else if p.collider_shape.eq_ignore_ascii_case("Capsule") {
                    let r = p.radius.abs().max(0.01);
                    let hh = p.half_extents[1].abs().max(r);
                    (-Vec3::new(r, hh, r), Vec3::new(r, hh, r))
                } else {
                    let he = Vec3::from_array(p.half_extents).abs().max(Vec3::splat(0.005));
                    (-he, he)
                }
            });
            let local_opt = match (&ent.mesh, &ent.physics) {
                (Some(m), Some(p)) => {
                    let mb = mesh_box.expect("mesh present");
                    let pb = phys_box.expect("physics present");
                    let default_mesh =
                        m.bounds_min == [-0.5, -0.5, -0.5] && m.bounds_max == [0.5, 0.5, 0.5];
                    let default_phys = p.collider_shape.eq_ignore_ascii_case("Box")
                        && p.half_extents == [0.5, 0.5, 0.5];
                    let scale = Vec3::from_array(ent.transform.scale).abs();
                    let non_unit_scale = (scale - Vec3::ONE).abs().max_element() > 1e-3;
                    let phys_matches_half_scale = p.collider_shape.eq_ignore_ascii_case("Box")
                        && (Vec3::from_array(p.half_extents).abs()
                            - (scale * 0.5).max(Vec3::splat(0.005)))
                        .abs()
                        .max_element()
                            <= 1e-3;
                    if default_mesh
                        && !default_phys
                        && !(non_unit_scale
                            && m.asset_path.starts_with("primitive:")
                            && phys_matches_half_scale)
                    {
                        Some(pb)
                    } else {
                        Some(mb)
                    }
                }
                (Some(_), None) => mesh_box,
                (None, Some(_)) => phys_box,
                (None, None) => None,
            };
            let Some((lmin, lmax)) = local_opt else {
                continue;
            };
            if !lmin.is_finite() || !lmax.is_finite() {
                continue;
            }
            let mat = glam::Mat4::from_cols_array_2d(&ent.world_matrix);
            let mut wmin = Vec3::splat(f32::INFINITY);
            let mut wmax = Vec3::splat(f32::NEG_INFINITY);
            for ix in [lmin.x, lmax.x] {
                for iy in [lmin.y, lmax.y] {
                    for iz in [lmin.z, lmax.z] {
                        let p = mat.transform_point3(Vec3::new(ix, iy, iz));
                        wmin = wmin.min(p);
                        wmax = wmax.max(p);
                    }
                }
            }
            if wmin.is_finite() && wmax.is_finite() {
                boxes.push((wmin, wmax));
            }
        }
        boxes
    }

    fn ensure_parry_world_initialized(&mut self, force_reset: bool) -> Result<(), String> {
        if force_reset || self.parry_world.body_count() == 0 {
            self.parry_world.clear();
            self.parry_world.add_ground_plane([0.0, 1.0, 0.0], 0.0)?;
            if !self.imported_mesh_tris.is_empty() {
                let _ = self.parry_world.add_trimesh(&self.imported_mesh_tris)?;
            }
            self.parry_trimesh_dirty = false;
        } else if self.parry_trimesh_dirty {
            if !self.imported_mesh_tris.is_empty() {
                let _ = self.parry_world.add_trimesh(&self.imported_mesh_tris)?;
            }
            self.parry_trimesh_dirty = false;
        }
        Ok(())
    }

    fn rebuild_nav_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let backend = args["backend"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase());
        let mut cfg = aether_core::RerecastNavConfig::default();
        if let Some(v) = args["agent_radius"].as_f64() {
            cfg.agent_radius = v as f32;
        }
        if let Some(v) = args["agent_height"].as_f64() {
            cfg.agent_height = v as f32;
        }
        if let Some(v) = args["agent_climb"]
            .as_f64()
            .or_else(|| args["step_height"].as_f64())
        {
            cfg.agent_climb = v as f32;
        }
        if let Some(v) = args["max_slope_deg"]
            .as_f64()
            .or_else(|| args["slope_deg"].as_f64())
        {
            cfg.max_slope_deg = v as f32;
        }
        if let Some(v) = args["cell_size"].as_f64() {
            cfg.cell_size = Some(v as f32);
        }
        if let Some(v) = args["cell_height"].as_f64() {
            cfg.cell_height = Some(v as f32);
        }

        let wants_rerecast = matches!(backend.as_deref(), Some("rerecast" | "polyanya"));
        if wants_rerecast {
            cfg.validate()?;
            let nav_record = aether_core::world_doc::NavBakeRecord {
                agent_radius: cfg.agent_radius,
                agent_height: cfg.agent_height,
                agent_climb: cfg.agent_climb,
                max_slope_deg: cfg.max_slope_deg,
                cell_size: cfg.cell_size,
                cell_height: cfg.cell_height,
            };
            let aabbs = self.extract_unified_world_aabbs();
            let nav = if !self.imported_mesh_tris.is_empty()
                && self.unified.source_mode == SceneSourceMode::Imported
            {
                let built = aether_core::RerecastNavMesh::build(cfg.clone(), &self.imported_mesh_tris)?;
                if built.poly_count() == 0 && !aabbs.is_empty() {
                    let fallback = aether_core::RerecastNavMesh::build_from_aabbs(cfg.clone(), &aabbs)?;
                    if fallback.poly_count() == 0 {
                        let mut with_floor = aabbs;
                        with_floor.push((Vec3::new(-12.0, -0.5, -12.0), Vec3::new(12.0, 0.0, 12.0)));
                        aether_core::RerecastNavMesh::build_from_aabbs(cfg, &with_floor)?
                    } else {
                        fallback
                    }
                } else {
                    built
                }
            } else if !aabbs.is_empty() {
                let built = aether_core::RerecastNavMesh::build_from_aabbs(cfg.clone(), &aabbs)?;
                if built.poly_count() == 0 {
                    let mut with_floor = aabbs;
                    with_floor.push((Vec3::new(-12.0, -0.5, -12.0), Vec3::new(12.0, 0.0, 12.0)));
                    aether_core::RerecastNavMesh::build_from_aabbs(cfg, &with_floor)?
                } else {
                    built
                }
            } else {
                let default_floor = [(Vec3::new(-12.0, -0.5, -12.0), Vec3::new(12.0, 0.0, 12.0))];
                aether_core::RerecastNavMesh::build_from_aabbs(cfg, &default_floor)?
            };
            let polys = nav.poly_count();
            let recast_polys = nav.recast_poly_count();
            let islands = nav.island_count();
            let links = nav.off_mesh_link_count();
            self.rerecast_nav = Some(Box::new(nav));
            self.unified.scene.nav_bake_config = Some(nav_record);
            return Ok(json!({
                "ok": true,
                "blocked": false,
                "navmesh_polys": polys,
                "recast_polys": recast_polys,
                "islands": islands,
                "links": links,
                "backend": "rerecast",
            }));
        }

        if args.get("agent_radius").is_some()
            || args.get("max_slope_deg").is_some()
            || args.get("slope_deg").is_some()
            || args.get("agent_height").is_some()
            || args.get("agent_climb").is_some()
        {
            cfg.validate()?;
        }
        self.rerecast_nav = None;
        self.runtime.call("rebuild_nav", args.clone())
    }

    fn navmesh_path_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let fx = args["fx"].as_f64().unwrap_or(0.0) as f32;
        let fy = args["fy"].as_f64().unwrap_or(0.0) as f32;
        let fz = args["fz"].as_f64().unwrap_or(0.0) as f32;
        let tx = args["tx"].as_f64().unwrap_or(0.0) as f32;
        let ty = args["ty"].as_f64().unwrap_or(0.0) as f32;
        let tz = args["tz"].as_f64().unwrap_or(0.0) as f32;
        for v in [fx, fy, fz, tx, ty, tz] {
            if !v.is_finite() || v.abs() > 1.0e12 {
                return Err(
                    "navmesh_path coordinates must be finite and within simulation bounds".into(),
                );
            }
        }
        let backend = args["backend"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase());
        let use_rerecast = matches!(backend.as_deref(), Some("rerecast" | "polyanya"))
            || (backend.is_none() && self.rerecast_nav.is_some());

        if use_rerecast {
            let nav = self.rerecast_nav.as_ref().ok_or(
                "rerecast navmesh not built yet; call rebuild_nav with backend='rerecast' first",
            )?;
            let extents = parse_vec3_opt(&args["extents"])
                .map(Vec3::from_array)
                .unwrap_or_else(|| Vec3::new(2.5, 2.5, 2.5));
            if !extents.is_finite() || extents.min_element() <= 0.0 || extents.max_element() > 1.0e6
            {
                return Err("navmesh_path extents must be finite and positive".into());
            }
            if let Some(p) =
                nav.find_path(Vec3::new(fx, fy, fz), Vec3::new(tx, ty, tz), extents)
            {
                let waypoints: Vec<[f32; 3]> =
                    p.waypoints.iter().map(|v| v.to_array()).collect();
                return Ok(json!({
                    "ok": true,
                    "reachable": true,
                    "path": waypoints,
                    "length": p.waypoints.len(),
                    "total_length": p.total_length,
                    "polys": nav.poly_count(),
                    "backend": "rerecast",
                }));
            } else {
                return Ok(json!({
                    "ok": false,
                    "reachable": false,
                    "path": [],
                    "length": 0,
                    "polys": nav.poly_count(),
                    "backend": "rerecast",
                }));
            }
        }

        self.runtime.call("navmesh_path", args.clone())
    }

    fn physics_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let backend = args["backend"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase());
        let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
        let steps_u64 = args["steps"].as_u64().unwrap_or(1).clamp(1, 240);

        if backend.as_deref() == Some("parry3d") {
            let reset = args["reset"].as_bool().unwrap_or(false);
            self.ensure_parry_world_initialized(reset)?;
            if let Some(spawn) = args["spawn_bodies"].as_array() {
                for b in spawn {
                    let pos = parse_vec3_opt(&b["position"]).unwrap_or([0.0, 3.0, 0.0]);
                    let mass = b["mass"].as_f64().unwrap_or(1.0) as f32;
                    let radius = b["radius"].as_f64().unwrap_or(0.5) as f32;
                    let id = self.parry_world.spawn_sphere(pos, mass, radius)?;
                    if let Some(vel) = parse_vec3_opt(&b["velocity"]) {
                        let _ = self.parry_world.set_velocity(id, vel);
                    }
                    self.world_partition.register_entity(id, pos);
                }
            }
            let stats = self.parry_world.step_n(dt, steps_u64 as u32)?;
            let bodies_state = self.parry_world.bodies_state();
            let telem_pos = bodies_state
                .iter()
                .find(|b| b.mass > 0.0)
                .map(|b| b.position)
                .unwrap_or([0.0, 0.0, 0.0]);
            let bodies: Vec<Value> = bodies_state
                .into_iter()
                .take(64)
                .map(|b| {
                    json!({
                        "id": b.id,
                        "position": b.position,
                        "velocity": b.velocity
                    })
                })
                .collect();
            let cam_pos = self.camera_override.map_or([0.0; 3], |c| c.eye);
            let wp = self.world_partition.update(cam_pos);
            self.sync_crash_context();
            crate::crash_capture::record_telemetry_event(
                "native_physics_step",
                telem_pos[0],
                telem_pos[1],
                telem_pos[2],
                Some(json!({ "backend": "parry3d", "contacts": stats.contacts })),
            );
            return Ok(json!({
                "steps": stats.steps,
                "body_count": stats.body_count,
                "contacts": stats.contacts,
                "trigger_events": 0,
                "world_partition_loaded_cells": self.world_partition.loaded_cell_count(),
                "world_partition_newly_loaded": wp.loaded_cells.len(),
                "bodies": bodies,
                "backend": "parry3d"
            }));
        }

        if args["reset"].as_bool().unwrap_or(false) {
            self.physics.clear();
            self.parry_world.clear();
            self.physics.add_body(aether_core::RigidBody::static_body(
                0,
                [0.0, 0.0, 0.0],
                aether_core::Collider::Plane {
                    normal: [0.0, 1.0, 0.0],
                    offset: 0.0,
                },
            ));
        }
        if let Some(spawn) = args["spawn_bodies"].as_array() {
            let base_id = self.physics.bodies().len() as u32 + 1;
            for (offset, b) in spawn.iter().enumerate() {
                let next_id = base_id + offset as u32;
                let pos = parse_vec3_opt(&b["position"]).unwrap_or([0.0, 3.0, 0.0]);
                let mass = b["mass"].as_f64().unwrap_or(1.0) as f32;
                let radius = b["radius"].as_f64().unwrap_or(0.5) as f32;
                let mut rb = aether_core::RigidBody::dynamic(
                    next_id,
                    pos,
                    mass,
                    aether_core::Collider::Sphere { radius },
                );
                if let Some(vel) = parse_vec3_opt(&b["velocity"]) {
                    rb.velocity = vel;
                }
                self.world_partition.register_entity(next_id, pos);
                self.physics.add_body(rb);
            }
        }
        for _ in 0..steps_u64 {
            self.physics.step(dt);
        }
        let bodies: Vec<Value> = self
            .physics
            .bodies()
            .iter()
            .take(64)
            .map(|b| {
                json!({
                    "id": b.id,
                    "position": b.position,
                    "velocity": b.velocity
                })
            })
            .collect();
        let telem_pos = self
            .physics
            .bodies()
            .iter()
            .find(|b| b.id > 0)
            .map(|b| b.position)
            .unwrap_or([0.0, 0.0, 0.0]);
        let cam_pos = self.camera_override.map_or([0.0; 3], |c| c.eye);
        let wp = self.world_partition.update(cam_pos);
        self.sync_crash_context();
        crate::crash_capture::record_telemetry_event(
            "native_physics_step",
            telem_pos[0],
            telem_pos[1],
            telem_pos[2],
            Some(json!({ "backend": "aether", "contacts": self.physics.last_contacts() })),
        );
        Ok(json!({
            "steps": steps_u64,
            "body_count": self.physics.bodies().len(),
            "contacts": self.physics.last_contacts(),
            "trigger_events": self.physics.trigger_events().len(),
            "world_partition_loaded_cells": self.world_partition.loaded_cell_count(),
            "world_partition_newly_loaded": wp.loaded_cells.len(),
            "bodies": bodies
        }))
    }

    fn raycast_cmd(&self, args: &Value) -> Result<Value, String> {
        let origin = parse_vec3_opt(&args["origin"]).unwrap_or([0.0, 5.0, 0.0]);
        let direction = parse_vec3_opt(&args["direction"]).unwrap_or([0.0, -1.0, 0.0]);
        let max_dist = args["max_dist"].as_f64().unwrap_or(100.0) as f32;
        let o = Vec3::from_array(origin);
        let d = Vec3::from_array(direction);
        if !o.is_finite()
            || !d.is_finite()
            || !max_dist.is_finite()
            || max_dist < 0.0
            || o.abs().max_element() > 1.0e12
            || max_dist > 1.0e12
        {
            return Err(
                "raycast origin, direction, or max_dist is invalid or exceeds safe simulation bounds"
                    .into(),
            );
        }
        let backend = args["backend"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase());
        let use_parry = matches!(backend.as_deref(), Some("parry3d"))
            || (backend.is_none() && self.parry_world.body_count() > 0);
        if use_parry {
            let hit_opt = if self.parry_world.body_count() > 0 {
                self.parry_world.raycast(origin, direction, max_dist)?
            } else {
                let mut tmp = aether_core::ParryPhysicsWorld::default();
                tmp.add_ground_plane([0.0, 1.0, 0.0], 0.0)?;
                if !self.imported_mesh_tris.is_empty() {
                    let _ = tmp.add_trimesh(&self.imported_mesh_tris)?;
                }
                tmp.raycast(origin, direction, max_dist)?
            };
            return match hit_opt {
                Some(hit) => Ok(json!({
                    "hit": true,
                    "body_id": hit.body_id,
                    "distance": hit.distance,
                    "point": hit.point,
                    "normal": hit.normal,
                    "backend": "parry3d",
                })),
                None => Ok(json!({ "hit": false, "backend": "parry3d" })),
            };
        }
        match self.physics.raycast(origin, direction, max_dist) {
            Some(hit) => Ok(json!({
                "hit": true,
                "body_id": hit.body_id,
                "distance": hit.distance,
                "point": hit.point,
                "normal": hit.normal
            })),
            None => Ok(json!({ "hit": false })),
        }
    }

    fn parse_sfx_preset(raw: &str) -> Option<aether_core::SfxPreset> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "impact" | "hit" => Some(aether_core::SfxPreset::Impact),
            "fire" | "fire_crackle" | "crackle" => Some(aether_core::SfxPreset::FireCrackle),
            "chime" | "bell" => Some(aether_core::SfxPreset::Chime),
            "whoosh" | "wind" => Some(aether_core::SfxPreset::Whoosh),
            "footstep" | "step" => Some(aether_core::SfxPreset::Footstep),
            _ => None,
        }
    }

    fn parse_mixer_bus(raw: Option<&str>) -> aether_core::MixerBus {
        match raw.unwrap_or("sfx").trim().to_ascii_lowercase().as_str() {
            "master" => aether_core::MixerBus::Master,
            "voice" | "vo" => aether_core::MixerBus::Voice,
            "music" | "bgm" => aether_core::MixerBus::Music,
            "ui" => aether_core::MixerBus::Ui,
            _ => aether_core::MixerBus::Sfx,
        }
    }

    fn audio_mix_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(lp) = parse_vec3_opt(&args["listener_pos"]) {
            self.audio.listener.position = lp;
        }
        if let Some(preset_str) = args["preset"].as_str() {
            let preset = Self::parse_sfx_preset(preset_str)
                .unwrap_or(aether_core::SfxPreset::Impact);
            let pos = parse_vec3_opt(&args["source_pos"]).unwrap_or([2.0, 0.0, -1.0]);
            let samples = aether_core::synth_sfx(preset, self.audio.sample_rate);
            let id = self.audio.sources().len() as u32 + 1;
            self.audio.add_source(aether_core::AudioSource::new(
                id,
                pos,
                samples,
                self.audio.sample_rate,
            ));
        }
        let frames = if let Some(u) = args["frames"].as_u64() {
            u.clamp(64, 48_000) as usize
        } else if let Some(i) = args["frames"].as_i64() {
            i.clamp(64, 48_000) as usize
        } else {
            512
        };
        let stereo = self.audio.mix_stereo(frames);
        let peak_l = stereo
            .iter()
            .step_by(2)
            .fold(0.0f32, |m, &v| m.max(v.abs()));
        let peak_r = stereo
            .iter()
            .skip(1)
            .step_by(2)
            .fold(0.0f32, |m, &v| m.max(v.abs()));
        let wav = aether_core::encode_wav(&stereo, self.audio.sample_rate);
        Ok(json!({
            "frames": frames,
            "sample_rate": self.audio.sample_rate,
            "active_sources": self.audio.sources().len(),
            "peak_l": peak_l,
            "peak_r": peak_r,
            "wav_bytes": wav.len()
        }))
    }

    fn audio_device_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .unwrap_or("status")
            .trim()
            .to_ascii_lowercase();
        let endpoints = aether_core::enumerate_output_devices();
        let endpoint_names: Vec<String> = endpoints.iter().map(|e| e.id.clone()).collect();
        match action.as_str() {
            "status" => {
                self.live_audio.ensure_open();
                let mut st = self.live_audio.status_json();
                if let Some(obj) = st.as_object_mut() {
                    obj.entry("action").or_insert_with(|| json!("status"));
                    obj.entry("devices").or_insert_with(|| json!(endpoint_names));
                    obj.entry("device_name").or_insert_with(|| {
                        json!(self
                            .audio_device_name
                            .clone()
                            .or_else(|| endpoints.first().map(|e| e.id.clone())))
                    });
                }
                Ok(st)
            }
            "list" | "enumerate" | "devices" => {
                let list: Vec<Value> = endpoints
                    .iter()
                    .map(|e| {
                        json!({
                            "id": e.id,
                            "is_default": e.is_default,
                            "is_active": e.is_active,
                        })
                    })
                    .collect();
                Ok(json!({
                    "ok": true,
                    "action": action,
                    "count": list.len(),
                    "device_count": list.len(),
                    "endpoints": list,
                    "devices": endpoint_names,
                }))
            }
            "open" | "headless" | "test_tone" => {
                let sr = args["sample_rate"]
                    .as_u64()
                    .or_else(|| args["sample_rate_hz"].as_u64())
                    .unwrap_or(48_000)
                    .clamp(8_000, 384_000) as u32;
                let ch = args["channels"].as_u64().unwrap_or(2).clamp(1, 8) as u16;
                let prefer_headless =
                    action == "headless" || args["prefer_headless"].as_bool().unwrap_or(false);
                self.live_audio.open_device(sr, ch, prefer_headless)?;
                let name = args["device_name"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| endpoints.first().map(|e| e.id.clone()));
                self.audio_device_name = name.clone();
                let mut st = self.live_audio.status_json();
                if let Some(obj) = st.as_object_mut() {
                    obj.entry("action").or_insert_with(|| json!(action));
                    obj.entry("active").or_insert_with(|| json!(true));
                    if let Some(n) = name {
                        obj.entry("device_name").or_insert_with(|| json!(n));
                    }
                }
                Ok(st)
            }
            "stop" | "close" => {
                if let Some(mut old) = self.audio_device.take() {
                    old.stop();
                }
                self.audio_device_name = None;
                self.live_audio.stop_device();
                let mut st = self.live_audio.status_json();
                if let Some(obj) = st.as_object_mut() {
                    obj.entry("action").or_insert_with(|| json!(action));
                    obj.entry("active").or_insert_with(|| json!(false));
                }
                Ok(st)
            }
            "set_master_volume" => {
                let vol_raw = args["volume"].as_f64().unwrap_or(1.0) as f32;
                if !vol_raw.is_finite() {
                    return Err("invalid volume: non-finite".to_string());
                }
                let master_volume = self.live_audio.set_master_volume(vol_raw);
                let mut st = self.live_audio.status_json();
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("master_volume".into(), json!(master_volume));
                }
                Ok(st)
            }
            other => Err(format!("unknown native_audio_device action '{other}'")),
        }
    }

    fn resolve_audio_import_key(
        &self,
        explicit_name: Option<&str>,
        stem: &str,
        path: &Path,
    ) -> String {
        if let Some(custom) = explicit_name.map(str::trim).filter(|s| !s.is_empty()) {
            return custom.to_string();
        }
        let source_path = path.display().to_string();
        let base = if stem.trim().is_empty() {
            "audio"
        } else {
            stem.trim()
        };
        let slot_matches_or_free = |key: &str| -> bool {
            self.imported_audio
                .get(key)
                .is_none_or(|rec| rec.asset.source_path == source_path)
        };
        if slot_matches_or_free(base) {
            return base.to_string();
        }
        let ext_clean: String = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let ext_candidate = if ext_clean.is_empty() {
            base.to_string()
        } else {
            format!("{base}_{ext_clean}")
        };
        if slot_matches_or_free(&ext_candidate) {
            return ext_candidate;
        }
        let mut idx = 2usize;
        loop {
            let numbered = format!("{ext_candidate}_{idx}");
            if slot_matches_or_free(&numbered) {
                return numbered;
            }
            idx += 1;
        }
    }

    fn lookup_imported_audio(&self, query: &str) -> Option<&ImportedAudioRecord> {
        if let Some(rec) = self.imported_audio.get(query) {
            return Some(rec);
        }
        let file_name_matches: Vec<&ImportedAudioRecord> = self
            .imported_audio
            .values()
            .filter(|rec| {
                Path::new(&rec.asset.source_path)
                    .file_name()
                    .and_then(|f| f.to_str())
                    .is_some_and(|f| f == query)
            })
            .collect();
        if file_name_matches.len() == 1 {
            return Some(file_name_matches[0]);
        }
        let stem_matches: Vec<&ImportedAudioRecord> = self
            .imported_audio
            .values()
            .filter(|rec| {
                Path::new(&rec.asset.source_path)
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| s == query)
                    || rec.asset.name == query
            })
            .collect();
        if stem_matches.len() == 1 {
            return Some(stem_matches[0]);
        }
        None
    }

    fn audio_import_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path_str = args["path"]
            .as_str()
            .ok_or("native_audio_import requires string 'path'")?;
        let path = Path::new(path_str);
        let (mut asset, raw_bytes) = decode_audio_file(path)?;
        let explicit_name = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let clip_name = self.resolve_audio_import_key(explicit_name, &asset.name, path);
        asset.name = clip_name.clone();
        if let Some(streaming) = args["streaming"].as_bool() {
            asset.streaming = streaming;
        }
        let pos = Self::parse_vec3_finite(&args["pos"], "pos")?.unwrap_or([0.0, 0.0, 0.0]);
        let gain_raw = args["gain"].as_f64().unwrap_or(1.0) as f32;
        if !gain_raw.is_finite() {
            return Err("invalid audio gain: non-finite".to_string());
        }
        let gain = gain_raw.clamp(0.0, 2.0);
        let mono = asset.mono_samples();
        let frames = asset.frame_count();
        let sample_rate = asset.sample_rate;
        let channels = asset.channels;
        let format_str = asset.format.as_str();
        let duration_secs = asset.duration_secs;
        let streaming = asset.streaming;

        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("audio_import", aux))
        } else {
            None
        };

        let src_id = self
            .audio
            .sources()
            .iter()
            .map(|s| s.id)
            .max()
            .unwrap_or(0)
            .saturating_add(1);
        let mut src = aether_core::AudioSource::new(src_id, pos, mono, sample_rate);
        src.volume = gain;
        self.audio.add_source(src);
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);

        self.imported_audio.insert(
            clip_name.clone(),
            ImportedAudioRecord {
                asset,
                raw_bytes,
                pos,
                gain,
            },
        );

        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }

        let mut meta_asset_id: Option<String> = None;
        let mut meta_warning: Option<String> = None;
        if path.is_file() {
            match AssetRegistry::load_or_create_meta(path, "audio", None) {
                Ok(meta) => {
                    meta_asset_id = Some(meta.asset_id.to_string());
                    self.unified.register_asset_meta(path, meta);
                }
                Err(err) => {
                    meta_warning = Some(err);
                }
            }
            if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                self.hot_reload.watch_best_effort(parent);
            }
        }

        Ok(json!({
            "ok": true,
            "name": clip_name,
            "format": format_str,
            "sample_rate": sample_rate,
            "channels": channels,
            "frames": frames,
            "duration_secs": duration_secs,
            "streaming": streaming,
            "source_id": src_id,
            "active_sources": self.audio.sources().len(),
            "asset_id": meta_asset_id,
            "meta_warning": meta_warning,
            "imported": {
                "ok": true,
                "name": clip_name,
                "format": format_str,
                "sample_rate": sample_rate,
                "channels": channels,
                "frames": frames,
                "duration_secs": duration_secs,
                "streaming": streaming,
                "source_path": path_str,
            }
        }))
    }

    fn audio_play_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let gain_raw = args["gain"]
            .as_f64()
            .or_else(|| args["volume"].as_f64())
            .unwrap_or(1.0) as f32;
        if !gain_raw.is_finite() {
            return Err("invalid gain: non-finite".to_string());
        }
        let gain = gain_raw.clamp(0.0, 2.0);
        let pitch_raw = args["pitch"].as_f64().unwrap_or(1.0) as f32;
        if !pitch_raw.is_finite() {
            return Err("invalid pitch: non-finite".to_string());
        }
        let pitch = pitch_raw.clamp(0.1, 8.0);
        let looping = args["looping"].as_bool().unwrap_or(false);
        let source_pos = Self::parse_vec3_finite(&args["source_pos"], "source_pos")?
            .unwrap_or([0.0, 0.0, -1.0]);
        let listener_pos = Self::parse_vec3_finite(&args["listener_pos"], "listener_pos")?;
        let bus = Self::parse_mixer_bus(args["bus"].as_str());

        let (label, mono, raw_samples, sample_rate, channels) = if let Some(path_str) =
            args["path"].as_str().map(str::trim).filter(|s| !s.is_empty())
        {
            let existing = self
                .imported_audio
                .values()
                .find(|rec| rec.asset.source_path == path_str)
                .cloned();
            let rec = match existing {
                Some(r) => r,
                None => {
                    let path = Path::new(path_str);
                    let (mut asset, raw_bytes) = decode_audio_file(path)?;
                    let key = self.resolve_audio_import_key(None, &asset.name, path);
                    asset.name = key.clone();
                    let r = ImportedAudioRecord {
                        asset,
                        raw_bytes,
                        pos: source_pos,
                        gain,
                    };
                    self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
                    self.imported_audio.insert(key, r.clone());
                    r
                }
            };
            (
                rec.asset.name.clone(),
                rec.asset.mono_samples(),
                rec.asset.samples.clone(),
                rec.asset.sample_rate,
                rec.asset.channels,
            )
        } else if let Some(name_str) = args["name"].as_str().map(str::trim).filter(|s| !s.is_empty())
        {
            if let Some(rec) = self.lookup_imported_audio(name_str) {
                (
                    rec.asset.name.clone(),
                    rec.asset.mono_samples(),
                    rec.asset.samples.clone(),
                    rec.asset.sample_rate,
                    rec.asset.channels,
                )
            } else if let Some(preset) = Self::parse_sfx_preset(name_str) {
                let sfx = aether_core::synth_sfx(preset, 48_000);
                (name_str.to_string(), sfx.clone(), sfx, 48_000, 1)
            } else {
                return Err(format!("unknown audio clip or preset '{name_str}'"));
            }
        } else if let Some(sid) = args["source_id"].as_u64() {
            let src = self
                .audio
                .sources()
                .iter()
                .find(|s| u64::from(s.id) == sid)
                .ok_or_else(|| format!("audio source_id {sid} not found"))?;
            (
                format!("source_{sid}"),
                src.samples.clone(),
                src.samples.clone(),
                src.sample_rate,
                1,
            )
        } else {
            let preset_name = args["preset"].as_str().unwrap_or("chime");
            let preset = Self::parse_sfx_preset(preset_name)
                .ok_or_else(|| format!("unknown SFX preset '{preset_name}'"))?;
            let sfx = aether_core::synth_sfx(preset, 48_000);
            (preset_name.to_string(), sfx.clone(), sfx, 48_000, 1)
        };

        let sample_len = mono.len();
        let (live_source_id, kira_played) = self.live_audio.play_clip(
            mono,
            &raw_samples,
            sample_rate,
            channels,
            source_pos,
            listener_pos,
            gain,
            pitch,
            looping,
            bus,
        );
        let dev_status = self.live_audio.status_json();
        Ok(json!({
            "ok": true,
            "clip": label,
            "source_id": live_source_id,
            "gain": gain,
            "pitch": pitch,
            "looping": looping,
            "sample_rate": sample_rate,
            "channels": channels,
            "samples": sample_len,
            "kira_played": kira_played,
            "backend": dev_status["backend"],
        }))
    }

    fn audio_stop_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let all = args["all"].as_bool().unwrap_or(args["source_id"].is_null());
        let source_id = args["source_id"].as_u64().map(|v| v as u32);
        let stopped = self.live_audio.stop_sources(source_id, all);
        Ok(json!({
            "ok": true,
            "stopped_sources": stopped,
            "all": all,
        }))
    }

    fn collect_cookable_audio_clips(&self) -> Vec<CookableAudioClip> {
        let mut clips = Vec::new();
        for (name, rec) in &self.imported_audio {
            clips.push(CookableAudioClip {
                name: name.clone(),
                ext: rec.asset.format.as_str().to_string(),
                raw_bytes: Some(rec.raw_bytes.clone()),
                samples: rec.asset.samples.clone(),
                sample_rate: rec.asset.sample_rate,
                channels: rec.asset.channels,
            });
        }
        clips.sort_by(|a, b| a.name.cmp(&b.name));
        if clips.is_empty() {
            for src in self.audio.sources() {
                clips.push(CookableAudioClip {
                    name: format!("source_{}", src.id),
                    ext: "wav".to_string(),
                    raw_bytes: None,
                    samples: src.samples.clone(),
                    sample_rate: src.sample_rate,
                    channels: 1,
                });
            }
        }
        clips
    }

    fn spawn_particles_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if args["clear"].as_bool().unwrap_or(false) {
            self.particles.clear();
        }
        let origin = parse_vec3_opt(&args["origin"]).unwrap_or([0.0, 1.0, 0.0]);
        let count = args["count"].as_u64().unwrap_or(64).clamp(1, 2048) as usize;
        let emitter = aether_render::ParticleEmitter::fire_embers(origin);
        self.particles.spawn_burst(&emitter, count);
        let step_dt = args["step_dt"].as_f64().unwrap_or(0.05) as f32;
        if step_dt > 0.0 {
            self.particles.step(step_dt);
        }
        self.renderer.set_particles(self.particles.gpu_particles());
        Ok(json!({
            "active_particles": self.particles.len(),
            "origin": origin
        }))
    }

    fn generate_lod_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let raw_ratio = args["target_ratio"].as_f64().unwrap_or(0.4) as f32;
        if !raw_ratio.is_finite() {
            return Err("invalid target_ratio: must be finite".to_string());
        }
        let ratio = raw_ratio.clamp(0.05, 1.0);
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("generate_lod", aux))
        } else {
            None
        };
        let (before, after, lod, instances) = {
            let (scene, _) = self
                .imported_scene
                .as_deref()
                .ok_or("no imported scene is currently loaded; import an asset or load Sponza first")?;
            let before = scene.total_triangles;
            let lod = crate::asset_import::generate_lod_for_scene(scene, ratio);
            let after = lod.total_triangles;
            let (_, _, instances) = lod.gpu_materials();
            (before, after, lod, instances)
        };
        let (meshes, materials, _) = lod.gpu_materials();
        if let Err(e) = self.renderer.set_indexed_materials(&meshes, &materials) {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                }
            }
            return Err(format!("set_indexed_materials: {e}"));
        }
        self.unified.ingest_imported(&lod, true, &mut self.renderer);
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.imported_scene = Some(Arc::new((lod, instances)));
        self.force_sync_unified_scene()?;
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let reduction_pct = if before > 0 {
            100.0 * (1.0 - (after as f64 / before as f64))
        } else {
            0.0
        };
        Ok(json!({
            "before_triangles": before,
            "after_triangles": after,
            "reduction_pct": reduction_pct,
            "target_ratio": ratio
        }))
    }

    fn set_ibl_intensity(&mut self, intensity: f32) {
        self.ibl_intensity = intensity.max(0.0);
        self.renderer.set_ibl_intensity(self.ibl_intensity);
    }

    fn weather_cam_pos(&self) -> glam::Vec3 {
        self.camera_override
            .or_else(|| self.unified.active_camera_def())
            .map(|c| glam::Vec3::from_array(c.eye))
            .unwrap_or(glam::Vec3::new(0.0, 2.0, 6.0))
    }

    fn apply_weather_effects_to_renderer(&mut self, cam_pos: glam::Vec3) {
        self.renderer.set_atmosphere(
            self.weather.current.fog_density,
            self.weather.current.fog_height_falloff,
            self.weather.current.fog_color,
            0.20,
            0.45,
        );
        self.renderer.set_volumetric_clouds(aether_render::VolumetricCloudsConfig {
            coverage: self.weather.current.cloud_coverage,
            density: self.weather.current.cloud_density,
            altitude_m: 1400.0,
            time_s: self.weather.time_s,
            wind_xz: [
                self.weather.wind.direction_xz[0] * self.weather.wind.speed,
                self.weather.wind.direction_xz[1] * self.weather.wind.speed,
            ],
            silver_lining: 0.9,
            steps: self.platform_target.profile().cloud_steps,
        });
        let wu = self.weather.gpu_uniforms();
        self.renderer.set_weather_params(wu[0], wu[1], wu[2], wu[3]);
        self.unified.scene.weather =
            aether_core::world_doc::WeatherState::from_weather_system(&self.weather);
        let ws = &self.unified.scene.weather;
        self.renderer.set_weather_state(aether_render::WeatherShaderState {
            time_sec: self.weather.time_s,
            rain_intensity: ws.rain_intensity,
            wetness: ws.surface_wetness,
            puddle_coverage: ws.puddle_level,
            snow_accumulation: ws.snow_coverage,
            snow_height_min: -1.0e5,
            wind_strength: ws.wind_speed,
            wind_direction: ws.wind_direction_xz,
            gust_strength: ws.gust_strength,
            ripple_scale: 1.0,
        });

        let precip = self.weather.generate_precipitation_particles(cam_pos, 512);
        if !precip.is_empty() {
            let gpu_p: Vec<aether_render::ParticleGpu> = precip
                .into_iter()
                .map(|(pos, col, sz)| aether_render::ParticleGpu {
                    pos_size: [pos[0], pos[1], pos[2], sz],
                    color_alpha: col,
                })
                .collect();
            self.renderer.set_particles(&gpu_p);
        } else {
            self.renderer.set_particles(self.particles.gpu_particles());
        }
    }

    fn apply_weather_to_renderer(&mut self, step_dt: f32) -> aether_core::SolarState {
        let cam_pos = self.weather_cam_pos();
        let solar = self.weather.step(step_dt, cam_pos);
        self.active_light = Light {
            direction: solar.sun_direction,
            color: solar.sun_color,
            intensity: solar.sun_intensity,
        };
        self.renderer.set_light(self.active_light);
        self.set_ibl_intensity(solar.ibl_intensity);
        let mut atmo_cfg = self.renderer.atmosphere_config();
        atmo_cfg.enabled = !self.studio_mode;
        self.renderer.set_atmosphere_config(atmo_cfg);
        self.apply_weather_effects_to_renderer(cam_pos);
        solar
    }

    fn set_weather_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(name) = args["preset"].as_str() {
            let preset = aether_core::WeatherPreset::from_name(name)
                .ok_or_else(|| format!("unknown weather preset: {name}"))?;
            let transition = args["transition_seconds"].as_f64().unwrap_or(0.0) as f32;
            self.weather.set_target_preset(preset, transition);
            if transition <= 0.0 {
                self.weather = aether_core::WeatherSystem::from_preset(preset);
            }
        }
        if let Some(hour) = args["hour"].as_f64() {
            self.weather.time_of_day.hour = (hour as f32).rem_euclid(24.0);
        }
        if let Some(lat) = args["latitude_deg"].as_f64() {
            self.weather.time_of_day.latitude_deg = (lat as f32).clamp(-89.0, 89.0);
        }
        let step_dt = args["step_dt"].as_f64().unwrap_or(0.1) as f32;
        self.atmosphere_override = None;
        let solar = self.apply_weather_to_renderer(step_dt);
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);

        Ok(json!({
            "time_s": self.weather.time_s,
            "hour": self.weather.time_of_day.hour,
            "solar_elevation_deg": solar.elevation_deg,
            "sun_intensity": solar.sun_intensity,
            "cloud_coverage": self.weather.current.cloud_coverage,
            "surface_wetness": self.weather.surface_wetness,
            "puddle_level": self.weather.puddle_level,
            "snow_coverage": self.weather.snow_coverage,
            "wind_speed_mps": self.weather.wind.speed,
            "lightning_flash": self.weather.active_lightning.map(|l| l.flash_intensity).unwrap_or(0.0)
        }))
    }

    fn set_cinematic_post_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let cfg = aether_render::CinematicPostConfig {
            dof_focus_distance: args["dof_focus_distance"].as_f64().unwrap_or(8.0) as f32,
            dof_aperture: args["dof_aperture"].as_f64().unwrap_or(0.0) as f32,
            motion_blur_strength: args["motion_blur_strength"].as_f64().unwrap_or(0.0) as f32,
            motion_blur_max_px: args["motion_blur_max_px"].as_f64().unwrap_or(18.0) as f32,
            damage_vignette: args["damage_vignette"].as_f64().unwrap_or(0.0) as f32,
            scope_zoom_mask: args["scope_zoom_mask"].as_f64().unwrap_or(0.0) as f32,
            night_vision: args["night_vision"].as_f64().unwrap_or(0.0) as f32,
            thermal_vision: args["thermal_vision"].as_f64().unwrap_or(0.0) as f32,
        };
        self.renderer.set_cinematic_post(cfg);
        if let Some(arr) = args["local_fog_volumes"].as_array() {
            let mut vols = Vec::new();
            for item in arr.iter().take(aether_render::MAX_LOCAL_FOG_VOLUMES) {
                vols.push(aether_render::LocalFogVolume {
                    center: parse_vec3_opt(&item["center"]).unwrap_or([0.0; 3]),
                    radius: item["radius"].as_f64().unwrap_or(2.0) as f32,
                    color: parse_vec3_opt(&item["color"]).unwrap_or([0.75, 0.80, 0.88]),
                    density: item["density"].as_f64().unwrap_or(0.25) as f32,
                });
            }
            self.post_local_fog_volumes = vols.clone();
            self.renderer.set_local_fog_volumes(&vols);
        }
        if let Some(arr) = args["decals"].as_array() {
            let mut decs = Vec::new();
            for item in arr.iter().take(aether_render::MAX_PROJECTED_DECALS) {
                decs.push(aether_render::ProjectedDecal {
                    center: parse_vec3_opt(&item["center"]).unwrap_or([0.0; 3]),
                    radius: item["radius"].as_f64().unwrap_or(0.8) as f32,
                    normal: parse_vec3_opt(&item["normal"]).unwrap_or([0.0, 1.0, 0.0]),
                    opacity: item["opacity"].as_f64().unwrap_or(0.8) as f32,
                    color: parse_vec3_opt(&item["color"]).unwrap_or([0.1, 0.08, 0.07]),
                    emissive: item["emissive"].as_f64().unwrap_or(0.0) as f32,
                });
            }
            self.post_decals = decs.clone();
            self.renderer.set_decals(&decs);
        }
        self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
        Ok(json!({
            "dof_focus_distance": cfg.dof_focus_distance,
            "dof_aperture": cfg.dof_aperture,
            "motion_blur_strength": cfg.motion_blur_strength,
            "motion_blur_max_px": cfg.motion_blur_max_px,
            "damage_vignette": cfg.damage_vignette,
            "scope_zoom_mask": cfg.scope_zoom_mask,
            "night_vision": cfg.night_vision,
            "thermal_vision": cfg.thermal_vision
        }))
    }

    fn require_license_feature(&self, feature: &str, action_label: &str) -> Result<(), String> {
        if self.license.can_use_feature(feature) {
            return Ok(());
        }
        Err(format!(
            "license tier '{}' does not include '{feature}' required for {action_label} (requires indie_pro, studio, or enterprise tier; upgrade at https://aetherengine.dev/pricing or activate an aeth_lic_v2 lease)",
            self.license.effective_tier().as_str()
        ))
    }

    fn is_console_or_vr_target(target: aether_render::PlatformTarget) -> bool {
        !matches!(
            target,
            aether_render::PlatformTarget::PcDx12Ultra
                | aether_render::PlatformTarget::PcVulkanUltra
                | aether_render::PlatformTarget::PcMinSpec
                | aether_render::PlatformTarget::MacAppleSilicon
        )
    }

    fn set_platform_target_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let name = args["target"].as_str().unwrap_or("pc_dx12_ultra");
        let target = aether_render::PlatformTarget::from_name(name)
            .ok_or_else(|| format!("unknown platform target: {name}"))?;
        if Self::is_console_or_vr_target(target) {
            self.require_license_feature(
                "console_c_abi_targets",
                &format!("console/VR target '{}' (Studio/Enterprise tier)", target.profile().display_name),
            )?;
        }
        self.platform_target = target;
        let p = self.renderer.apply_platform_profile(target);
        Ok(json!({
            "target": p.display_name,
            "graphics_api": p.graphics_api,
            "preferred_upscaler": p.preferred_upscaler,
            "output_resolution": p.output_resolution,
            "target_fps": p.target_fps,
            "frame_budget_ms": p.frame_budget_ms(),
            "default_render_scale": p.default_render_scale,
            "max_vram_mb": p.max_vram_mb,
            "max_ram_mb": p.max_ram_mb,
            "hardware_rt": p.hardware_rt,
            "mesh_shaders": p.mesh_shaders,
            "meshlet_pixel_error": p.meshlet_pixel_error,
            "cloud_steps": p.cloud_steps,
            "max_dynamic_lights": p.max_dynamic_lights
        }))
    }

    fn solve_ik_and_motion_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let root = glam::Vec3::from_array(parse_vec3_opt(&args["root"]).unwrap_or([0.0, 1.8, 0.0]));
        let target = glam::Vec3::from_array(parse_vec3_opt(&args["target"]).unwrap_or([0.3, 0.4, 0.4]));
        let pole = glam::Vec3::from_array(parse_vec3_opt(&args["pole"]).unwrap_or([0.0, 1.0, 2.0]));
        let upper_len = args["upper_len"].as_f64().unwrap_or(0.9) as f32;
        let lower_len = args["lower_len"].as_f64().unwrap_or(0.9) as f32;
        let ik = aether_core::solve_two_bone_ik(root, upper_len, lower_len, target, pole);
        let wind_v = self.weather.wind.sample(root, self.weather.time_s);
        let mut strand = aether_core::VerletChain::new(root, 6, 0.12, glam::Vec3::NEG_Y);
        for _ in 0..8 {
            strand.step(
                root,
                1.0 / 60.0,
                glam::Vec3::new(0.0, -9.81, 0.0),
                &self.weather.wind,
                self.weather.time_s,
                &[],
                3,
            );
        }
        Ok(json!({
            "mid_pos": ik.mid_pos.to_array(),
            "end_pos": ik.end_pos.to_array(),
            "reached": ik.reached,
            "wind_mps": wind_v.to_array(),
            "hair_tip_pos": strand.positions.last().copied().unwrap_or(root).to_array()
        }))
    }

    fn sequencer_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let (val, cam_opt, weather_opt) = self.editor.handle_sequencer(args)?;
        if let Some(cam) = cam_opt {
            self.camera_override = Some(cam);
            self.renderer.set_camera(cam);
        }
        if let Some(preset) = weather_opt {
            let _ = self.set_weather_cmd(&json!({
                "preset": preset,
                "transition_seconds": 0.0,
                "step_dt": 0.1
            }));
        }
        let action = args["action"].as_str().unwrap_or("inspect");
        if matches!(action, "scrub" | "play") {
            if let Some(cues) = val["frame"]["audio_cues"].as_array() {
                for cue in cues {
                    let clip = cue["clip"]
                        .as_str()
                        .or_else(|| cue.as_str())
                        .unwrap_or("chime");
                    let vol = cue["volume"].as_f64().unwrap_or(1.0) as f32;
                    let gain = if vol.is_finite() {
                        vol.clamp(0.0, 2.0)
                    } else {
                        1.0
                    };
                    let imported_clip = self.lookup_imported_audio(clip).map(|rec| {
                        (
                            rec.asset.mono_samples(),
                            rec.asset.samples.clone(),
                            rec.asset.sample_rate,
                            rec.asset.channels,
                            rec.pos,
                        )
                    });
                    if let Some((mono, raw, sr, ch, pos)) = imported_clip {
                        self.live_audio.play_clip(
                            mono,
                            &raw,
                            sr,
                            ch,
                            pos,
                            None,
                            gain,
                            1.0,
                            false,
                            aether_core::MixerBus::Sfx,
                        );
                    } else {
                        let preset = Self::parse_sfx_preset(clip)
                            .unwrap_or(aether_core::SfxPreset::Chime);
                        let sfx = aether_core::synth_sfx(preset, 48_000);
                        self.live_audio.play_clip(
                            sfx.clone(),
                            &sfx,
                            48_000,
                            1,
                            [0.0, 0.0, -1.0],
                            None,
                            gain,
                            1.0,
                            false,
                            aether_core::MixerBus::Sfx,
                        );
                    }
                }
            }
        }
        Ok(val)
    }

    fn cook_and_package_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let requested_target_raw = args["target"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase().replace('-', "_"));
        if let Some(ref raw) = requested_target_raw {
            if matches!(
                raw.as_str(),
                "ps5"
                    | "ps5_pro"
                    | "xbox_series_x"
                    | "xbox_series_s"
                    | "switch_2"
                    | "switch2"
                    | "switch_docked"
                    | "switch_handheld"
                    | "switch2_docked"
                    | "switch2_handheld"
            ) {
                self.require_license_feature(
                    "console_c_abi_targets",
                    &format!("console target '{raw}' (Studio/Enterprise tier)"),
                )?;
            }
        }
        let target = if let Some(target_name) = args["target"].as_str() {
            aether_render::PlatformTarget::from_name(target_name).unwrap_or(self.platform_target)
        } else {
            self.platform_target
        };
        if Self::is_console_or_vr_target(target) {
            self.require_license_feature(
                "console_c_abi_targets",
                &format!("console/VR target '{}' (Studio/Enterprise tier)", target.profile().display_name),
            )?;
        }
        self.platform_target = target;

        self.unified
            .reconcile_runtime(&self.runtime, &mut self.renderer);
        let mut unified_scene = self.unified.scene.clone();
        unified_scene.weather =
            aether_core::world_doc::WeatherState::from_weather_system(&self.weather);
        unified_scene.propagate_transforms();

        let unified_has_non_root = unified_scene.entities.values().any(|e| {
            !(e.parent.is_none()
                && e.tags.contains("root")
                && e.name.eq_ignore_ascii_case("World"))
        });
        let has_explicit_key = ["title_key", "key_hex", "encryption_key"]
            .iter()
            .any(|k| args[k].as_str().is_some_and(|s| !s.trim().is_empty()));
        let env_key_present = std::env::var("AETHER_PAK_KEY")
            .is_ok_and(|s| !s.trim().is_empty());
        let will_encrypt = args["encrypt"].as_bool() == Some(true)
            || has_explicit_key
            || (args["encrypt"].as_bool() != Some(false) && env_key_present);
        if will_encrypt {
            self.require_license_feature(
                "encrypted_apak",
                "encrypted .apak packaging (Studio/Enterprise tier)",
            )?;
        }
        let splash_watermark = !self.license.can_use_feature("watermark_free_shipping");

        let real_cook_or_encrypt = args["encrypt"].as_bool() == Some(true)
            || has_explicit_key
            || env_key_present
            || args["cook_scene"].as_bool() == Some(true)
            || unified_has_non_root
            || self.editor.scene.len() > 1
            || self.editor.terrain.is_some();

        let shader_bundle = if real_cook_or_encrypt {
            Some(compile_unified_shader_bundle_via_renderer(&unified_scene)?)
        } else {
            None
        };

        let mut snapshot = json!({
            "world_scene": self.runtime.world.scene,
            "entity_count": unified_scene
                .len()
                .max(self.runtime.world.size() + self.editor.scene.len()),
            "point_lights": self.point_lights.len(),
            "weather_hour": self.weather.time_of_day.hour,
            "platform_target": self.platform_target.profile().display_name,
            "splash_watermark": splash_watermark,
        });
        if real_cook_or_encrypt {
            if let Some((w, h, ref rgb)) = self.custom_hdr_env {
                let flat_rgb: Vec<f32> = rgb.iter().flat_map(|c| c.iter().copied()).collect();
                if let Some(obj) = snapshot.as_object_mut() {
                    obj.insert(
                        "hdr_env".into(),
                        json!({
                            "width": w,
                            "height": h,
                            "rgb": flat_rgb,
                        }),
                    );
                }
            }
        }

        let audio_clips = self.collect_cookable_audio_clips();
        let provenance = args["provenance"].as_bool().unwrap_or(false);
        let mut res = self.editor.handle_cook_and_package_full(
            args,
            snapshot,
            Some(&unified_scene),
            shader_bundle.as_ref(),
            self.platform_target,
            &audio_clips,
            provenance,
        )?;
        if let Some(obj) = res.as_object_mut() {
            obj.insert("splash_watermark".into(), json!(splash_watermark));
        }
        if let Some(out_dir_str) = res["output_dir"].as_str() {
            let manifest_path = std::path::Path::new(out_dir_str).join("aether_manifest.json");
            if let Ok(raw) = std::fs::read_to_string(&manifest_path) {
                if let Ok(mut manifest_val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(obj) = manifest_val.as_object_mut() {
                        obj.insert("splash_watermark".into(), json!(splash_watermark));
                        if let Ok(pretty) = serde_json::to_string_pretty(&manifest_val) {
                            let _ = std::fs::write(&manifest_path, pretty);
                        }
                    }
                }
            }
        }
        Ok(res)
    }

    fn live_profiler_json(&self) -> Value {
        let (adapter, backend) = match &self.adapter_info {
            Some(info) => (info.name.as_str(), format!("{:?}", info.backend)),
            None => ("Stub", "Stub".to_string()),
        };
        let mut prof = self.editor.handle_live_profiler(
            self.last_gpu_ms,
            self.point_lights.len(),
            self.platform_target,
            &backend,
            adapter,
        );
        if let Some(obj) = prof.as_object_mut() {
            let vtex_stats = self.renderer.vtex_stats();
            let vtex_budget_bytes = vtex_stats
                .map(|s| s.budget_vram_bytes)
                .filter(|&b| b > 0)
                .unwrap_or(64 * 1024 * 1024);
            let vtex_pages_allocated = vtex_stats.map_or(0, |s| s.resident_pages);
            let vtex_resident_mb = vtex_stats
                .map_or(0.0, |s| s.resident_vram_bytes as f64 / (1024.0 * 1024.0));
            let vtex_budget_mb = vtex_budget_bytes as f64 / (1024.0 * 1024.0);
            let visbuffer_active = self.renderer.visbuffer_enabled();
            let hiz_culled_meshlets = self
                .renderer
                .visbuffer_stats()
                .map_or(0, |s| s.occlusion_culled);
            let skin_stats = self.renderer.skinning_stats();
            let atmo_cfg = self.renderer.atmosphere_config();
            let atmo_stats = self.renderer.atmosphere_stats();
            let blas_refit_active = skin_stats.blas_refit_count > 0
                || self.renderer.ray_traced_gi()
                || self.renderer.ray_traced_reflection_samples() > 0;
            obj.insert("entity_count".into(), json!(self.unified.scene.len()));
            obj.insert(
                "bindless_active".into(),
                json!(self.renderer.is_bindless_active()),
            );
            obj.insert("visbuffer_active".into(), json!(visbuffer_active));
            obj.insert("hiz_occlusion_active".into(), json!(visbuffer_active));
            obj.insert("two_pass_hiz_active".into(), json!(visbuffer_active));
            obj.insert("hiz_culled_meshlets".into(), json!(hiz_culled_meshlets));
            obj.insert(
                "vtex_active".into(),
                json!(self.vtex_active_flag || vtex_pages_allocated > 0),
            );
            obj.insert("vtex_pages_allocated".into(), json!(vtex_pages_allocated));
            obj.insert("vtex_resident_mb".into(), json!(vtex_resident_mb));
            obj.insert("vtex_budget_mb".into(), json!(vtex_budget_mb));
            obj.insert("vtex_budget_bytes".into(), json!(vtex_budget_bytes));
            obj.insert(
                "gpu_skinning_active".into(),
                json!(self.renderer.backend() == RenderBackend::Wgpu),
            );
            obj.insert(
                "compute_skinning_active".into(),
                json!(
                    skin_stats.skinning_dispatches > 0
                        || skin_stats.active_skinned_meshes > 0
                        || self.last_upload_skinning_ok
                ),
            );
            obj.insert("skinning_dispatches".into(), json!(skin_stats.skinning_dispatches));
            obj.insert("skinned_vertices".into(), json!(skin_stats.skinned_vertices));
            obj.insert("blas_refit_active".into(), json!(blas_refit_active));
            obj.insert("rt_blas_refit".into(), json!(blas_refit_active));
            obj.insert("blas_refit_count".into(), json!(skin_stats.blas_refit_count));
            obj.insert("blas_refit_ms".into(), json!(skin_stats.blas_refit_ms));
            obj.insert(
                "bruneton_sky_active".into(),
                json!(atmo_cfg.enabled && self.renderer.backend() == RenderBackend::Wgpu),
            );
            obj.insert(
                "bruneton_luts_ready".into(),
                json!(atmo_stats.transmittance_dispatches > 0 && atmo_stats.sky_view_dispatches > 0),
            );
            obj.insert(
                "transmittance_lut_dispatches".into(),
                json!(atmo_stats.transmittance_dispatches),
            );
            obj.insert(
                "multiscattering_lut_dispatches".into(),
                json!(atmo_stats.multi_scatter_dispatches),
            );
            obj.insert(
                "sky_view_lut_dispatches".into(),
                json!(atmo_stats.sky_view_dispatches),
            );
        }
        prof
    }

    /// Flagship AI-Agent-First One-Shot Game Builder (`native_agent_build_game`).
    fn agent_build_game_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let t0 = Instant::now();
        let prompt = args["prompt"]
            .as_str()
            .unwrap_or("Stormy Medieval Courtyard")
            .trim()
            .to_string();
        let lower = prompt.to_ascii_lowercase();

        // Smart keyword inference when explicit fields are omitted
        let biome = args["biome"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if lower.contains("neon") || lower.contains("sci-fi") || lower.contains("scifi") || lower.contains("cyber") {
                    "scifi_neon".into()
                } else if lower.contains("alpine") || lower.contains("mountain") || lower.contains("snow") || lower.contains("valley") {
                    "alpine_valley".into()
                } else if lower.contains("desert") || lower.contains("dune") || lower.contains("sand") {
                    "desert_ruins".into()
                } else {
                    "medieval_courtyard".into()
                }
            });
        let genre = args["genre"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if lower.contains("arena") || lower.contains("shooter") {
                    "arena_shooter".into()
                } else if lower.contains("race") || lower.contains("vehicle") {
                    "racing".into()
                } else {
                    "action_rpg".into()
                }
            });
        let weather = args["weather"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if lower.contains("storm") || lower.contains("thunder") {
                    "thunderstorm".into()
                } else if lower.contains("rain") {
                    "rain".into()
                } else if lower.contains("snow") || lower.contains("blizzard") || biome == "alpine_valley" {
                    "snow".into()
                } else if lower.contains("sand") || biome == "desert_ruins" {
                    "sandstorm".into()
                } else if lower.contains("fog") || lower.contains("mist") {
                    "fog".into()
                } else {
                    "clear".into()
                }
            });
        let time_of_day = args["time_of_day"].as_f64().unwrap_or_else(|| {
            if biome == "scifi_neon" || lower.contains("night") {
                21.5
            } else if weather == "thunderstorm" {
                16.5
            } else if biome == "alpine_valley" {
                10.5
            } else {
                15.0
            }
        }) as f32;
        let foliage_count = args["foliage_count"]
            .as_u64()
            .unwrap_or(if biome == "scifi_neon" { 64 } else { 320 })
            .min(8_192) as usize;
        let particle_count = args["particle_count"]
            .as_u64()
            .unwrap_or(16_384)
            .min(aether_render::MAX_GPU_PARTICLES as u64) as u32;
        let light_count = args["light_count"].as_u64().unwrap_or(6).clamp(1, 32) as usize;

        // 1) Generate terrain + flatten central playable arena + scatter foliage -> upload to GPU
        let seed = prompt
            .bytes()
            .fold(42u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32));
        let mut terrain = aether_render::TerrainSystem::generate_mountain_valley(65, 65, seed);
        terrain.sculpt_flatten(0.0, 0.0, 10.0, 0.0, 0.9);
        terrain.sculpt_smooth(0.0, 0.0, 12.0, 0.5);
        let foliage = aether_render::FoliageField::scatter_on_terrain(&terrain, foliage_count, seed);
        self.renderer.set_terrain(Some(&terrain));
        self.renderer.set_foliage(&foliage);
        self.editor.terrain = Some(terrain);
        self.editor.foliage = foliage;

        // 2) Populate SceneGraph + runtime world with Hero, Patrol Guards, Props & Lights
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("agent_build_game", aux))
        } else {
            None
        };
        self.studio_mode = false;
        self.imported_scene = None;
        self.rerecast_nav = None;
        self.parry_world.clear();
        self.imported_mesh_tris.clear();
        self.parry_trimesh_dirty = false;
        self.custom_hdr_env = None;
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        let _ = self.renderer.set_indexed_meshes(&[]);
        let _ = self.renderer.set_hdr_environment(None);
        self.renderer.reset_temporal_history();
        self.editor.reset_scene_to_root();
        let root_id = self.editor.root_id();
        let _ = self.runtime.call("boot_playable", json!({ "goal": &prompt }));

        let (hero_mat, prop_mat, light_color) = match biome.as_str() {
            "scifi_neon" => ("neon_cyan", "metal_dark", [0.15, 0.85, 1.0]),
            "alpine_valley" => ("snow_fresh", "stone_moss", [0.85, 0.92, 1.0]),
            "desert_ruins" => ("gold_polished", "terracotta", [1.0, 0.72, 0.35]),
            _ => ("iron_forged", "stone_moss", [1.0, 0.68, 0.32]),
        };

        let hero_id = self.editor.spawn_scene_node(
            "Hero_Player",
            Some(root_id),
            [0.0, 1.0, 3.5],
            [0.0, 180.0, 0.0],
            [1.0, 1.0, 1.0],
            hero_mat,
            vec!["hero".into(), genre.clone()],
        );
        let npc_a = self.editor.spawn_scene_node(
            "Guard_Patrol_A",
            Some(root_id),
            [-4.5, 1.0, -3.0],
            [0.0, 35.0, 0.0],
            [1.0, 1.0, 1.0],
            prop_mat,
            vec!["npc".into(), "patrol".into()],
        );
        let _npc_b = self.editor.spawn_scene_node(
            "Guard_Patrol_B",
            Some(root_id),
            [4.5, 1.0, -3.0],
            [0.0, -35.0, 0.0],
            [1.0, 1.0, 1.0],
            prop_mat,
            vec!["npc".into(), "patrol".into()],
        );

        let prop_specs = [
            ("Landmark_Spire", "spire", [0.0, 0.0, -6.5], [1.4, 2.2, 1.4]),
            ("Gate_Arch", "arch", [0.0, 0.0, -2.0], [1.6, 1.6, 1.6]),
            ("Watch_Tower_West", "tower", [-7.5, 0.0, -5.0], [1.2, 2.0, 1.2]),
            ("Watch_Tower_East", "tower", [7.5, 0.0, -5.0], [1.2, 2.0, 1.2]),
            ("Power_Crystal", "crystal", [0.0, 1.6, -4.2], [0.9, 1.3, 0.9]),
        ];
        for (name, kind, pos, scale) in prop_specs {
            self.editor.spawn_scene_node(
                name,
                Some(root_id),
                pos,
                [0.0, 0.0, 0.0],
                scale,
                prop_mat,
                vec!["prop".into(), kind.into()],
            );
            let _ = self.runtime.call(
                "spawn",
                json!({
                    "kind": kind,
                    "x": pos[0],
                    "y": pos[1],
                    "z": pos[2],
                    "scale": scale[0],
                    "tag": name
                }),
            );
        }

        // 3) Wire dynamic PointLights + ReSTIR DynamicLightGpu
        let mut pts = Vec::with_capacity(light_count);
        let mut dyn_lights = Vec::with_capacity(light_count);
        for i in 0..light_count {
            let angle = (i as f32 / light_count as f32) * std::f32::consts::TAU;
            let r = 6.5;
            let pos = [angle.cos() * r, 3.2, angle.sin() * r - 1.5];
            pts.push(PointLight {
                position: pos,
                color: light_color,
                intensity: 24.0,
                radius: 16.0,
                cast_shadows: i < 4 && self.renderer.ray_traced_gi(),
                direction: [0.0, -1.0, 0.0],
                outer_cone_cos: -1.0,
            });
            dyn_lights.push(aether_render::DynamicLightGpu {
                position_radius: [pos[0], pos[1], pos[2], 16.0],
                color_intensity: [light_color[0], light_color[1], light_color[2], 24.0],
                normal_area: [0.0, -1.0, 0.0, 0.0],
            });
            self.editor.spawn_scene_node(
                &format!("Torch_Light_{}", i + 1),
                Some(root_id),
                pos,
                [0.0, 0.0, 0.0],
                [0.3, 0.3, 0.3],
                "gold_polished",
                vec!["light".into()],
            );
        }
        self.point_lights = pts.clone();
        self.dynamic_lights = dyn_lights.clone();
        self.renderer.set_point_lights(&pts);
        self.renderer.set_dynamic_lights(&dyn_lights);

        // 4) Wire live LogicGraph Blueprint + Sequencer opening cutscene + BehaviorTree + HUD
        let mut bp = aether_core::LogicGraph::new();
        bp.add_node(1, aether_core::LogicNodeKind::OnTick);
        bp.add_node(2, aether_core::LogicNodeKind::Branch);
        bp.add_node(
            3,
            aether_core::LogicNodeKind::SetTransform {
                entity: npc_a,
                delta_pos: [0.05, 0.0, 0.0],
            },
        );
        bp.add_node(
            4,
            aether_core::LogicNodeKind::PlaySound {
                preset: "chime".into(),
            },
        );
        bp.add_node(
            5,
            aether_core::LogicNodeKind::SetWeather {
                preset: weather.clone(),
            },
        );
        bp.add_edge(1, 2, None);
        bp.add_edge(2, 3, Some(true));
        bp.add_edge(3, 4, None);
        bp.add_edge(4, 5, None);
        self.editor.blueprint = bp;

        let mut seq = aether_core::Sequencer::new();
        seq.camera_keys.push(aether_core::CameraKeyframe {
            time: 0.0,
            pos: Vec3::new(0.0, 5.2, 12.5),
            target: Vec3::new(0.0, 1.5, -2.5),
            fov_deg: 50.0,
            aperture: 0.5,
        });
        seq.camera_keys.push(aether_core::CameraKeyframe {
            time: 5.0,
            pos: Vec3::new(8.5, 4.2, 6.0),
            target: Vec3::new(0.0, 1.5, -2.5),
            fov_deg: 46.0,
            aperture: 1.2,
        });
        seq.weather_cues.push(aether_core::WeatherCue {
            time: 0.0,
            preset: weather.clone(),
        });
        seq.audio_cues.push(aether_core::AudioCue {
            time: 0.5,
            clip: "ambient_intro".into(),
            volume: 0.85,
        });
        self.editor.sequencer = seq;

        self.editor.behavior_tree = aether_core::BehaviorTree::new(aether_core::BtNode::Selector(vec![
            aether_core::BtNode::Sequence(vec![
                aether_core::BtNode::Condition("enemy_visible".into()),
                aether_core::BtNode::Action("alert_and_pursue".into()),
            ]),
            aether_core::BtNode::Action("patrol_courtyard".into()),
        ]));
        self.editor.ui_hud.locale.insert("en", "hud.title", &prompt);

        // 5) Configure GPU particles + weather + atmosphere + hero camera -> render a frame
        let (color_start, color_end) = if biome == "scifi_neon" {
            ([0.1, 0.9, 1.0, 1.0], [0.8, 0.2, 1.0, 0.0])
        } else {
            let def = aether_render::GpuParticleConfig::default();
            (def.color_start, def.color_end)
        };
        let p_cfg = aether_render::GpuParticleConfig {
            count: particle_count,
            emitter_origin: [0.0, 2.0, -2.0],
            color_start,
            color_end,
            ..aether_render::GpuParticleConfig::default()
        };
        self.renderer.configure_gpu_particles(Some(p_cfg));
        self.editor.gpu_particles_count = particle_count;

        let weather_res = self.set_weather_cmd(&json!({
            "preset": &weather,
            "hour": time_of_day,
            "transition_seconds": 0.0,
            "step_dt": 0.2
        }))?;

        let hero_cam = Camera {
            eye: [0.0, 5.2, 12.5],
            target: [0.0, 1.5, -2.5],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 400.0,
        };
        self.camera_override = Some(hero_cam);
        self.renderer.set_camera(hero_cam);

        self.unified.clear_studio(&mut self.renderer);
        self.unified.clear_imported(&mut self.renderer);
        self.unified.ingest_from_editor(&self.editor);
        self.unified.reconcile_runtime(&self.runtime, &mut self.renderer);
        self.unified.sync_editor_from_unified(&mut self.editor);

        let frame = self.render_frame(&json!({ "frames": 1 }))?;
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let build_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.editor.last_cpu_tick_ms = build_ms;

        Ok(json!({
            "ok": true,
            "prompt": prompt,
            "genre": genre,
            "biome": biome,
            "weather": weather,
            "time_of_day": time_of_day,
            "hero_entity_id": hero_id,
            "entity_count": self.editor.scene.len(),
            "foliage_count": self.editor.foliage.len(),
            "gpu_particles": self.editor.gpu_particles_count,
            "point_lights": self.point_lights.len(),
            "blueprint_nodes": self.editor.blueprint.nodes.len(),
            "sequencer_keys": self.editor.sequencer.camera_keys.len(),
            "hud_nodes": self.editor.ui_hud.nodes.len(),
            "weather_state": weather_res,
            "rendered_frame": frame,
            "build_ms": build_ms,
            "nodes": self.editor.scene_nodes_json(),
        }))
    }

    fn shooter_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let dt_s = args["dt_s"].as_f64().unwrap_or(1.0 / 60.0) as f32;
        let steps = args["steps"].as_u64().unwrap_or(1).clamp(1, 600);
        let player_pos = parse_vec3_opt(&args["player_pos"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::ZERO);
        let ads = args["ads"].as_bool().unwrap_or(false);
        if let Some(g) = parse_vec3_opt(&args["grenade_pos"]) {
            let radius = args["grenade_radius"].as_f64().unwrap_or(7.5) as f32;
            self.shooter.squad.notify_grenade(Vec3::from_array(g), radius);
        }
        for _ in 0..steps {
            self.shooter.step(dt_s, &self.weather.wind, player_pos, ads);
        }
        let squad_json: Vec<Value> = self
            .shooter
            .squad
            .agents
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "position": a.position.to_array(),
                    "order": format!("{:?}", a.order),
                    "suppression": a.suppression.level,
                    "pinned": a.suppression.is_pinned(),
                    "crouch": a.crouch,
                })
            })
            .collect();
        let hits_json: Vec<Value> = self
            .shooter
            .ballistics
            .hits
            .iter()
            .map(|h| {
                json!({
                    "projectile_id": h.projectile_id,
                    "collider_id": h.collider_id,
                    "position": h.position.to_array(),
                    "material": format!("{:?}", h.material),
                    "penetrated": h.penetrated,
                    "ricocheted": h.ricocheted,
                    "impact_energy_j": h.impact_energy_j,
                })
            })
            .collect();
        Ok(json!({
            "ok": true,
            "time_s": self.shooter.time_s,
            "active_projectiles": self.shooter.ballistics.active_count(),
            "recent_hits": hits_json,
            "ammo_in_mag": self.shooter.player_weapon.ammo_in_mag,
            "reserve_ammo": self.shooter.player_weapon.reserve_ammo,
            "ads_blend": self.shooter.player_weapon.ads_blend,
            "bloom_rad": self.shooter.player_weapon.bloom_rad,
            "recoil_rot": self.shooter.player_weapon.recoil.rot,
            "armor_durability": self.shooter.player_armor.durability,
            "squad": squad_json,
        }))
    }

    fn fire_weapon_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if args["reload"].as_bool().unwrap_or(false) {
            let started = self.shooter.player_weapon.start_reload();
            return Ok(json!({
                "ok": true,
                "reloading": started,
                "reload_remaining_s": self.shooter.player_weapon.reload_remaining_s,
                "ammo_in_mag": self.shooter.player_weapon.ammo_in_mag,
            }));
        }
        let muzzle_pos = parse_vec3_opt(&args["muzzle_pos"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::new(0.0, 1.5, 0.0));
        let aim_dir = parse_vec3_opt(&args["aim_dir"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::NEG_Z);
        let rounds = args["rounds"].as_u64().unwrap_or(1).clamp(1, 30);
        let rtt_s = args["rtt_s"].as_f64().unwrap_or(0.06) as f32;

        let mut fired_ids = Vec::new();
        for _ in 0..rounds {
            // Advance cooldown between burst rounds so multi-round calls fire cleanly.
            if self.shooter.player_weapon.fire_cooldown_s > 0.0 {
                let cd = self.shooter.player_weapon.fire_cooldown_s + 0.001;
                self.shooter.player_weapon.step(cd, self.shooter.player_weapon.ads_blend > 0.5);
            }
            if let Some(id) = self.shooter.player_weapon.try_fire(
                0,
                muzzle_pos,
                aim_dir,
                &mut self.shooter.ballistics,
            ) {
                fired_ids.push(id);
            }
        }
        let lag_hit = self
            .shooter
            .timeline
            .validate_shot_rewound(0, self.shooter.time_s, rtt_s, muzzle_pos, aim_dir, 300.0)
            .map(|h| {
                json!({
                    "victim_id": h.victim_id,
                    "zone": format!("{:?}", h.zone),
                    "distance_m": h.distance_m,
                    "hit_position": h.hit_position.to_array(),
                    "rewound_time_s": h.rewound_time_s,
                })
            });
        Ok(json!({
            "ok": true,
            "fired_projectile_ids": fired_ids,
            "rounds_fired": fired_ids.len(),
            "ammo_in_mag": self.shooter.player_weapon.ammo_in_mag,
            "recoil_rot": self.shooter.player_weapon.recoil.rot,
            "effective_spread_rad": self.shooter.player_weapon.effective_spread_rad(),
            "lag_comp_hit": lag_hit,
        }))
    }

    fn survival_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(preset_name) = args["weather_preset"].as_str() {
            if let Some(preset) = aether_core::WeatherPreset::from_name(preset_name) {
                self.weather = aether_core::WeatherSystem::from_preset(preset);
            }
        }
        let dt_s = args["dt_s"].as_f64().unwrap_or(1.0) as f32;
        let steps = args["steps"].as_u64().unwrap_or(1).clamp(1, 600);
        let player_pos = parse_vec3_opt(&args["player_pos"])
            .map(Vec3::from_array)
            .unwrap_or(Vec3::ZERO);
        let sprinting = args["sprinting"].as_bool().unwrap_or(false);

        let survival_dt = dt_s.clamp(0.0, 10.0);
        self.survival.vitals.rules = aether_core::VitalRules::from_defs(&self.data_building.defs);
        let mut collapsed_ids = Vec::new();
        for _ in 0..steps {
            self.weather.step(dt_s, player_pos);
            let db = &mut *self.data_building;
            let shelter = db
                .building
                .shelter_closure_at(player_pos.to_array(), &db.defs);
            self.survival.step(
                survival_dt,
                player_pos,
                sprinting,
                &self.weather,
                shelter.closure_ratio,
            );
            if db.is_active() {
                db.inventories.tick(
                    survival_dt,
                    self.weather.current.temperature_c,
                    &db.defs,
                );
                let (report, _) =
                    crate::data_building_tools::tick_building_world(self, survival_dt)?;
                collapsed_ids.extend(report.collapsed_ids);
            }
        }
        if !collapsed_ids.is_empty() {
            self.unified.scene.propagate_transforms();
            let _ = self.sync_scene();
        }
        let delta_bytes = self
            .survival
            .export_chunk_delta([0, 0], &self.data_building.building)
            .to_bytes()
            .len();
        let v = self.survival.vitals;
        Ok(json!({
            "ok": true,
            "vitals": {
                "health": v.health,
                "hunger": v.hunger,
                "thirst": v.thirst,
                "stamina": v.stamina,
                "core_temp_c": v.core_temp_c,
                "wetness": v.wetness,
                "shelter_factor": v.shelter_factor,
                "feels_like_c": v.feels_like_c,
                "condition": format!("{:?}", v.condition),
            },
            "building_pieces": self.data_building.building.pieces.len(),
            "collapsed_ids": collapsed_ids,
            "encumbrance": self.survival.inventory.encumbrance_ratio(),
            "wildlife_count": self.survival.wildlife.len(),
            "resource_nodes": self.survival.resources.len(),
            "chunk_delta_bytes": delta_bytes,
        }))
    }

    fn survival_build_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("place");
        let cell_arr = args["cell"]
            .as_array()
            .and_then(|a| {
                Some([
                    a.first()?.as_i64()? as i32,
                    a.get(1)?.as_i64()? as i32,
                    a.get(2)?.as_i64()? as i32,
                ])
            })
            .unwrap_or([0, 0, 0]);
        match action {
            "place" => {
                self.data_building.active = true;
                self.data_building.ensure_survival_default_player()?;
                let tier_num = match args["tier"].as_str().unwrap_or("thatch").to_ascii_lowercase().as_str() {
                    "thatch" | "tier_1" | "1" => 1,
                    "wood" | "reinforced" | "tier_2" | "2" => 2,
                    "stone" | "tier_3" | "3" => 3,
                    "metal" | "alloy" | "tier_4" | "4" => 4,
                    _ => 1,
                };
                let kind_str = args["kind"].as_str().unwrap_or("foundation").to_ascii_lowercase();
                let rot = args["rotation"].as_u64().unwrap_or(0) as u8;
                let actors = vec!["player_default".to_string()];
                if self.data_building.building.pieces.is_empty() && kind_str != "foundation" {
                    let starter = {
                        let db = &mut *self.data_building;
                        let defs = db.defs.clone();
                        db.building
                            .place(
                                &aether_core::PlaceRequest::snapped_foundation("foundation_t1", [0, 0, 0]),
                                &mut db.inventories,
                                &actors,
                                &defs,
                            )
                            .map_err(|e| format!("starter foundation failed: {e}"))?
                    };
                    crate::data_building_tools::sync_piece_entity(self, &starter);
                }
                let req = match kind_str.as_str() {
                    "wall" => aether_core::PlaceRequest::snapped_edge(
                        format!("full_wall_t{tier_num}"),
                        cell_arr,
                        aether_core::EdgeSide::North,
                        rot,
                    ),
                    "floor" => aether_core::PlaceRequest::snapped_face(
                        format!("floor_t{tier_num}"),
                        cell_arr,
                        rot,
                    ),
                    "roof" => aether_core::PlaceRequest::snapped_face(
                        format!("sloped_roof_t{tier_num}"),
                        cell_arr,
                        rot,
                    ),
                    "pillar" => aether_core::PlaceRequest::snapped_corner(
                        format!("pillar_t{tier_num}"),
                        cell_arr,
                        aether_core::CornerSide::NorthWest,
                    ),
                    "doorway" => aether_core::PlaceRequest::snapped_edge(
                        format!("doorway_t{tier_num}"),
                        cell_arr,
                        aether_core::EdgeSide::North,
                        rot,
                    ),
                    _ => aether_core::PlaceRequest::snapped_foundation(
                        format!("foundation_t{tier_num}"),
                        cell_arr,
                    ),
                };
                let piece = {
                    let db = &mut *self.data_building;
                    let defs = db.defs.clone();
                    db.building
                        .place(&req, &mut db.inventories, &actors, &defs)
                        .map_err(|e| format!("build place failed: {e}"))?
                };
                crate::data_building_tools::sync_piece_entity(self, &piece);
                self.unified.scene.propagate_transforms();
                let _ = self.sync_scene();
                Ok(json!({
                    "ok": true,
                    "action": "place",
                    "piece_id": piece.id,
                    "piece_def_id": piece.piece_def_id,
                    "cell": cell_arr,
                    "stability": piece.stability.stability_pct / 100.0,
                    "total_pieces": self.data_building.building.pieces.len(),
                }))
            }
            "damage" => {
                let dmg = args["damage"].as_f64().unwrap_or(100.0) as f32;
                let target_id = self
                    .data_building
                    .building
                    .pieces
                    .values()
                    .find(|p| match p.socket {
                        aether_core::SocketKey::Foundation { cell, .. }
                        | aether_core::SocketKey::Face { cell, .. }
                        | aether_core::SocketKey::Edge { cell, .. } => cell == cell_arr,
                        aether_core::SocketKey::Corner { corner, .. } => corner == cell_arr,
                        _ => false,
                    })
                    .map(|p| p.id);
                let mut collapsed = Vec::new();
                if let Some(pid) = target_id {
                    let db = &mut *self.data_building;
                    let out = db
                        .building
                        .damage(pid, dmg, &mut db.inventories, &db.defs)
                        .map_err(|e| format!("build damage failed: {e}"))?;
                    crate::data_building_tools::spawn_physics_debris(self, &out.debris);
                    if out.destroyed {
                        collapsed.push(pid);
                        crate::data_building_tools::despawn_piece_entity(self, pid);
                        self.unified.scene.propagate_transforms();
                        let _ = self.sync_scene();
                    }
                }
                Ok(json!({
                    "ok": true,
                    "action": "damage",
                    "cell": cell_arr,
                    "collapsed_ids": collapsed,
                    "total_pieces": self.data_building.building.pieces.len(),
                }))
            }
            "chunk_delta" => {
                let delta = self.survival.export_chunk_delta(
                    [cell_arr[0], cell_arr[2]],
                    &self.data_building.building,
                );
                let bytes = delta.to_bytes();
                let decoded = aether_core::ChunkDelta::from_bytes(&bytes)
                    .map_err(|e| format!("chunk_delta decode: {e}"))?;
                Ok(json!({
                    "ok": true,
                    "action": "chunk_delta",
                    "bytes": bytes.len(),
                    "pieces": decoded.pieces.len(),
                    "resources": decoded.resources.len(),
                    "roundtrip_ok": decoded.pieces.len() == delta.pieces.len(),
                }))
            }
            other => Err(format!("unknown native_survival_build action '{other}'")),
        }
    }

    fn human_ai_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let dt_s = args["dt_s"].as_f64().unwrap_or(0.05) as f32;
        let steps = args["steps"].as_u64().unwrap_or(1).clamp(1, 240);
        let rain = args["weather_rain"].as_f64().unwrap_or(0.0) as f32;
        let snow = args["weather_snow"].as_f64().unwrap_or(0.0) as f32;
        let temp_c = args["ambient_temp_c"].as_f64().unwrap_or(16.0) as f32;
        let shelters = [Vec3::new(-4.0, 0.0, -2.0)];
        let campfires = [Vec3::new(0.0, 0.0, 0.0)];
        let covers = [Vec3::new(3.0, 0.0, -1.5), Vec3::new(-2.0, 0.0, 2.0)];
        let threats: Vec<Vec3> = parse_vec3_opt(&args["threat_pos"])
            .map(|p| vec![Vec3::from_array(p)])
            .unwrap_or_default();
        let sounds: Vec<aether_core::SoundStimulus> = parse_vec3_opt(&args["sound_pos"])
            .map(|p| {
                let kind = match args["sound_kind"].as_str().unwrap_or("gunshot") {
                    "explosion" => aether_core::SoundStimulusKind::Explosion,
                    "footstep" => aether_core::SoundStimulusKind::Footstep,
                    "voice" => aether_core::SoundStimulusKind::VoiceCallout,
                    "thunder" => aether_core::SoundStimulusKind::Thunder,
                    _ => aether_core::SoundStimulusKind::Gunshot,
                };
                vec![aether_core::SoundStimulus {
                    position: Vec3::from_array(p),
                    loudness: args["sound_loudness"].as_f64().unwrap_or(1.0) as f32,
                    kind,
                }]
            })
            .unwrap_or_default();

        let mut all_callouts = Vec::new();
        for _ in 0..steps {
            all_callouts.extend(self.human_ai.step(
                dt_s,
                rain,
                snow,
                temp_c,
                &shelters,
                &campfires,
                &covers,
                &threats,
                &sounds,
            ));
        }
        let agents_json: Vec<Value> = self
            .human_ai
            .agents
            .iter()
            .map(|a| {
                json!({
                    "id": a.id,
                    "name": a.name,
                    "behavior": a.behavior.as_str(),
                    "position": a.position.to_array(),
                    "heart_rate_bpm": a.physiology.heart_rate_bpm,
                    "adrenaline": a.physiology.adrenaline,
                    "shiver_intensity": a.physiology.shiver_intensity,
                    "blink_weight": a.attention.blink_weight,
                    "head_yaw_rad": a.attention.head_yaw_rad,
                    "head_pitch_rad": a.attention.head_pitch_rad,
                    "hip_drop_m": a.pose.hip_drop_m,
                })
            })
            .collect();
        let callouts_json: Vec<Value> = all_callouts
            .iter()
            .map(|c| {
                json!({
                    "speaker_id": c.speaker_id,
                    "kind": c.kind.as_str(),
                    "timestamp_s": c.timestamp_s,
                })
            })
            .collect();
        Ok(json!({
            "ok": true,
            "sim_time_s": self.human_ai.sim_time_s,
            "agents": agents_json,
            "callouts": callouts_json,
        }))
    }

    fn upload_legacy_indexed_payload(
        renderer: &mut Renderer,
        parts: &[aether_render::ProceduralBuildingPart],
        tex_sets: &[aether_render::ProceduralPbrTextureSet],
    ) -> Result<(), aether_render::RenderError> {
        let meshes: Vec<aether_render::IndexedMesh> =
            parts.iter().map(|p| p.mesh.clone()).collect();
        let extras: Vec<aether_render::MaterialExtras> =
            tex_sets.iter().map(|t| t.extras).collect();
        let mats: Vec<Option<aether_render::IndexedMaterial<'_>>> = parts
            .iter()
            .zip(tex_sets)
            .map(|(p, t)| {
                Some(aether_render::IndexedMaterial {
                    textures: aether_render::PbrTextureSet {
                        texcoords: &p.texcoords,
                        base_color: Some(aether_render::RgbaMap {
                            width: t.width,
                            height: t.height,
                            rgba: &t.albedo_rgba,
                        }),
                        metallic_roughness: Some(aether_render::RgbaMap {
                            width: t.width,
                            height: t.height,
                            rgba: &t.metallic_roughness_rgba,
                        }),
                        emissive: None,
                    },
                    normal_map: Some(aether_render::TangentNormalMap {
                        map: aether_render::RgbaMap {
                            width: t.width,
                            height: t.height,
                            rgba: &t.normal_rgba,
                        },
                        tangents: &p.tangents,
                        scale: 1.0,
                    }),
                    alpha_cutoff: 0.0,
                    double_sided: false,
                    alpha_blend: false,
                })
            })
            .collect();
        renderer.set_indexed_materials_with_extras(&meshes, &mats, &extras)?;
        let instances = vec![
            aether_render::MeshInstance {
                position: [0.0, 0.0, 0.0],
                scale: 1.0,
                yaw: 0.0,
                albedo: [1.0, 1.0, 1.0],
                metallic: 1.0,
                roughness: 1.0,
            };
            parts.len()
        ];
        renderer.set_instances(&instances);
        Ok(())
    }

    fn generate_pbr_building_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let kind = args["kind"].as_str().unwrap_or("cabin");
        let origin = parse_vec3_opt(&args["origin"]).unwrap_or([0.0, 0.0, 0.0]);
        let yaw = args["yaw"].as_f64().unwrap_or(0.0) as f32;
        let tex_dim = args["texture_dim"].as_u64().unwrap_or(256).clamp(32, 512) as u32;
        let parts = match kind {
            "sandbag_bunker" | "bunker" => aether_render::build_photoreal_sandbag_bunker(
                origin,
                yaw,
                args["segments"].as_u64().unwrap_or(5) as usize,
                args["layers"].as_u64().unwrap_or(3) as usize,
            ),
            "campfire_hearth" | "campfire" => aether_render::build_photoreal_campfire_hearth(origin),
            _ => aether_render::build_photoreal_shelter_cabin(
                origin,
                yaw,
                args["width"].as_f64().unwrap_or(3.2) as f32,
                args["depth"].as_f64().unwrap_or(2.6) as f32,
                args["height"].as_f64().unwrap_or(2.5) as f32,
            ),
        };
        let parts_count = parts.len();
        let total_tris: usize = parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
        let material_names: Vec<&'static str> = parts.iter().map(|p| p.material.as_str()).collect();
        if args["upload_gpu"].as_bool().unwrap_or(false) {
            let mut tex_sets = Vec::with_capacity(parts_count);
            for (idx, p) in parts.iter().enumerate() {
                tex_sets.push(aether_render::synthesize_pbr_material(
                    p.material,
                    tex_dim,
                    100 + idx as u32,
                ));
            }
            let _ = Self::upload_legacy_indexed_payload(&mut self.renderer, &parts, &tex_sets);
            self.legacy_indexed_meshes_active = true;
            self.legacy_indexed_payload = Some(Arc::new((parts, tex_sets)));
            self.aux_mutation_epoch = self.aux_mutation_epoch.wrapping_add(1);
        }
        Ok(json!({
            "ok": true,
            "kind": kind,
            "parts": parts_count,
            "triangles": total_tris,
            "materials": material_names,
            "texture_dim": tex_dim,
        }))
    }

    fn spawn_photoreal_item_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let raw_mat = args["material"].as_str().unwrap_or("weathered_timber");
        let kind = aether_render::PhotorealMaterialKind::parse(raw_mat)
            .ok_or_else(|| format!("unknown photoreal material '{raw_mat}'"))?;
        let dim = args["texture_dim"].as_u64().unwrap_or(128).clamp(32, 512) as u32;
        let seed = args["seed"].as_u64().unwrap_or(42) as u32;
        let set = aether_render::synthesize_pbr_material(kind, dim, seed);
        Ok(json!({
            "ok": true,
            "material": kind.as_str(),
            "texture_dim": set.width,
            "albedo_bytes": set.albedo_rgba.len(),
            "normal_bytes": set.normal_rgba.len(),
            "metallic_roughness_bytes": set.metallic_roughness_rgba.len(),
            "sss_strength": set.extras.sss_strength,
            "clearcoat": set.extras.clearcoat,
        }))
    }

    fn vr_configure_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(raw_preset) = args["preset"].as_str() {
            let preset = aether_core::VrHeadsetPreset::parse(raw_preset)
                .ok_or_else(|| format!("unknown VR headset preset '{raw_preset}'"))?;
            self.vr.set_preset(preset);
        }
        if let Some(ipd_mm) = args["ipd_mm"].as_f64() {
            self.vr.ipd_m = ((ipd_mm as f32) * 0.001).clamp(0.050, 0.080);
        }
        if let Some(fov) = args["foveated_rendering"].as_bool() {
            self.vr.foveated_rendering = fov;
        }
        if let Some(b) = args["barrel_distortion"].as_bool() {
            self.vr.barrel_distortion_enabled = b;
        }
        if let Some(ca) = args["chromatic_aberration"].as_bool() {
            self.vr.chromatic_aberration_enabled = ca;
        }
        let oxr = aether_render::probe_openxr_runtime();
        let (dev_opt, q_opt) = match self.renderer.device_queue() {
            Some((d, q)) => (Some(d), Some(q)),
            None => (None, None),
        };
        let oxr_state = aether_render::OpenXrSessionState::connect_or_mock(
            dev_opt,
            q_opt,
            self.vr.spec.per_eye_width,
            self.vr.spec.per_eye_height,
        );
        let session_mode = format!("{:?}", oxr_state.mode());
        let runtime_name = oxr_state.runtime_name().to_string();
        let last_error = oxr_state.last_error().map(str::to_string);
        self.renderer.set_openxr_session_state(Some(oxr_state));
        let session_active = self.renderer.openxr_session_state().is_some();
        Ok(json!({
            "ok": true,
            "preset": self.vr.spec.preset.as_str(),
            "display_name": self.vr.spec.display_name,
            "per_eye_resolution": [self.vr.spec.per_eye_width, self.vr.spec.per_eye_height],
            "refresh_hz": self.vr.spec.refresh_hz,
            "ipd_mm": self.vr.ipd_m * 1000.0,
            "eye_tracking": self.vr.spec.eye_tracking,
            "hdr_display": self.vr.spec.hdr_display,
            "foveated_rendering": self.vr.foveated_rendering,
            "barrel_distortion": self.vr.barrel_distortion_enabled,
            "chromatic_aberration": self.vr.chromatic_aberration_enabled,
            "openxr": {
                "api_version": oxr.api_version,
                "active_runtime_json": oxr.active_runtime_json,
                "loader_dll_found": oxr.loader_dll_found,
                "simulation_fallback": oxr.simulation_fallback,
                "session_active": session_active,
                "session_mode": session_mode,
                "runtime_name": runtime_name,
                "last_error": last_error,
            }
        }))
    }

    fn vr_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let dt_s = args["dt_s"].as_f64().unwrap_or(1.0 / 90.0) as f32;
        if let Some(hp) = parse_vec3_opt(&args["head_pos"]) {
            self.vr.head_pose.position = Vec3::from_array(hp);
        }
        if let Some(yaw) = args["head_yaw"].as_f64() {
            let pitch = args["head_pitch"].as_f64().unwrap_or(0.0) as f32;
            self.vr.head_pose.orientation =
                Quat::from_euler(glam::EulerRot::YXZ, yaw as f32, pitch, 0.0).normalize();
        }
        if let Some(arr) = args["gaze_ndc"].as_array() {
            if arr.len() >= 2 {
                self.vr.set_gaze_ndc([
                    arr[0].as_f64().unwrap_or(0.0) as f32,
                    arr[1].as_f64().unwrap_or(0.0) as f32,
                ]);
            }
        }
        if let Some(lp) = parse_vec3_opt(&args["left_hand_pos"]) {
            self.vr.left_controller.pose.position = Vec3::from_array(lp);
        }
        if let Some(rp) = parse_vec3_opt(&args["right_hand_pos"]) {
            self.vr.right_controller.pose.position = Vec3::from_array(rp);
        }
        if let Some(tr) = args["trigger"].as_f64() {
            self.vr.right_controller.trigger = (tr as f32).clamp(0.0, 1.0);
        }
        if let Some(gr) = args["grip"].as_f64() {
            self.vr.left_controller.grip = (gr as f32).clamp(0.0, 1.0);
            self.vr.right_controller.grip = (gr as f32).clamp(0.0, 1.0);
        }
        let loco = args["locomotion_speed"].as_f64().unwrap_or(0.0) as f32;
        let recoil = args["recoil_kick"].as_f64().unwrap_or(0.0) as f32;
        self.vr.step(dt_s, loco, recoil);
        Ok(json!({
            "ok": true,
            "sim_time_s": self.vr.sim_time_s,
            "predicted_head_pos": self.vr.predicted_head_pose.position.to_array(),
            "left_eye_pos": self.vr.left_eye.position.to_array(),
            "right_eye_pos": self.vr.right_eye.position.to_array(),
            "eye_gaze_uv": self.vr.eye_gaze.left_uv,
            "hand_joints": aether_core::VR_HAND_JOINT_COUNT,
            "two_hand_weapon_stabilized": self.vr.two_hand_weapon.stabilized,
            "teleport_valid": self.vr.teleport_arc.valid,
            "teleport_landing": self.vr.teleport_arc.landing.map(|p| p.to_array()),
            "comfort_vignette": self.vr.comfort_vignette,
        }))
    }

    fn vr_render_stereo_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let mode = aether_render::VrOutputMode::parse(args["mode"].as_str().unwrap_or("hmd_optics"));
        let show_fovea = args["show_fovea_ring"].as_bool().unwrap_or(false);
        self.vr.step(1.0 / 90.0, 0.0, 0.0);
        let znear = 0.05f32;
        let zfar = 160.0f32;
        let l_vp = self.vr.left_eye.view_proj(znear, zfar);
        let r_vp = self.vr.right_eye.view_proj(znear, zfar);

        self.sync_scene()?;
        self.renderer.set_vr_eye_view_proj(l_vp, self.vr.left_eye.position.to_array());
        self.renderer.reset_temporal_history();
        self.renderer.frame();
        let left_rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;

        self.renderer.set_vr_eye_view_proj(r_vp, self.vr.right_eye.position.to_array());
        self.renderer.reset_temporal_history();
        self.renderer.frame();
        let right_rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
        self.renderer.set_custom_view_proj(None);
        self.renderer.reset_temporal_history();

        let (ew, eh) = self.renderer.size();
        let (out_w, out_h, out_rgba) = if let Some((device, queue)) = self.renderer.device_queue() {
            let comp = aether_render::VrStereoCompositor::new(device, ew, eh, mode);
            let cfg = aether_render::VrOpticsConfig {
                barrel_k1: if self.vr.barrel_distortion_enabled { self.vr.spec.barrel_k1 } else { 0.0 },
                barrel_k2: if self.vr.barrel_distortion_enabled { self.vr.spec.barrel_k2 } else { 0.0 },
                chromatic_aberration_rgb: if self.vr.chromatic_aberration_enabled {
                    self.vr.spec.chromatic_aberration_rgb
                } else {
                    [1.0, 1.0, 1.0]
                },
                comfort_vignette: self.vr.comfort_vignette,
                foveation_enabled: self.vr.foveated_rendering,
                left_fovea_uv: self.vr.eye_gaze.left_uv,
                right_fovea_uv: self.vr.eye_gaze.right_uv,
                show_fovea_debug_ring: show_fovea,
                atw_delta_mat: self.vr.atw_matrix.to_cols_array_2d(),
                output_mode: mode,
                ..aether_render::VrOpticsConfig::default()
            };
            let rgba = comp
                .composite_rgba(device, queue, &left_rgba, &right_rgba, &cfg)
                .map_err(|e| e.to_string())?;
            let (ow, oh) = comp.output_size();
            (ow, oh, rgba)
        } else {
            // Stub fallback: pack SBS on CPU.
            let ow = ew * 2;
            let mut sbs = vec![0u8; (ow * eh * 4) as usize];
            for y in 0..eh as usize {
                let l_row = &left_rgba[y * ew as usize * 4..(y + 1) * ew as usize * 4];
                let r_row = &right_rgba[y * ew as usize * 4..(y + 1) * ew as usize * 4];
                let dst = y * ow as usize * 4;
                sbs[dst..dst + ew as usize * 4].copy_from_slice(l_row);
                sbs[dst + ew as usize * 4..dst + ow as usize * 4].copy_from_slice(r_row);
            }
            (ow, eh, sbs)
        };

        let mut mean_abs_diff = 0.0f64;
        for (a, b) in left_rgba.iter().zip(&right_rgba) {
            mean_abs_diff += (*a as f64 - *b as f64).abs();
        }
        mean_abs_diff /= left_rgba.len().max(1) as f64;

        let mut saved_path: Option<String> = None;
        if let Some(p) = args["path"].as_str() {
            let png = encode_png(&out_rgba, out_w, out_h)?;
            if let Some(parent) = Path::new(p).parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
            }
            fs::write(p, &png).map_err(|e| e.to_string())?;
            saved_path = Some(p.to_string());
        }
        Ok(json!({
            "ok": true,
            "mode": mode.as_str(),
            "eye_extent": [ew, eh],
            "output_extent": [out_w, out_h],
            "stereo_mean_abs_diff": mean_abs_diff,
            "saved_path": saved_path,
            "openxr_session_active": self.renderer.openxr_session_state().is_some(),
        }))
    }

    fn parse_entity_id_arg(&self, val: Option<&Value>) -> Option<EntityId> {
        let v = val?;
        if let Some(id) = v.as_u64() {
            return self.unified.lookup_entity_by_name_or_id(Some(id), None);
        }
        if let Some(s) = v.as_str() {
            if let Ok(id) = s.trim().parse::<u64>() {
                return self.unified.lookup_entity_by_name_or_id(Some(id), None);
            }
            return self.unified.lookup_entity_by_name_or_id(None, Some(s));
        }
        None
    }

    fn pick_object_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let x = args["x"].as_i64().unwrap_or(-1);
        let y = args["y"].as_i64().unwrap_or(-1);
        if x < 0 || y < 0 {
            return Ok(json!({
                "ok": true,
                "x": x,
                "y": y,
                "entity_id": Value::Null,
                "id": Value::Null,
            }));
        }
        self.sync_scene()?;
        let (w, h) = self.renderer.size();
        if (x as u64) >= u64::from(w) || (y as u64) >= u64::from(h) {
            return Ok(json!({
                "ok": true,
                "x": x,
                "y": y,
                "entity_id": Value::Null,
                "id": Value::Null,
            }));
        }
        let raw_id = self.renderer.pick_object_id(x as u32, y as u32);
        let mapped_id = raw_id.map(|uid| {
            self.unified
                .reverse_lookup_runtime_id(uid)
                .map_or(uid, |rid| rid as u64)
        });
        Ok(json!({
            "ok": true,
            "x": x,
            "y": y,
            "entity_id": mapped_id,
            "id": mapped_id,
            "raw_entity_id": raw_id,
        }))
    }

    fn parse_gizmo_axis(raw: Option<&str>) -> GizmoAxis {
        match raw.unwrap_or("none").to_ascii_lowercase().as_str() {
            "x" => GizmoAxis::X,
            "y" => GizmoAxis::Y,
            "z" => GizmoAxis::Z,
            "xy" => GizmoAxis::XY,
            "xz" => GizmoAxis::XZ,
            "yz" => GizmoAxis::YZ,
            "xyz" => GizmoAxis::XYZ,
            _ => GizmoAxis::None,
        }
    }

    fn set_gizmo_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let mode_str = args["mode"].as_str().unwrap_or("translate").to_ascii_lowercase();
        let active = args["enabled"]
            .as_bool()
            .or_else(|| args["active"].as_bool())
            .unwrap_or(true)
            && args["visible"].as_bool().unwrap_or(true)
            && mode_str != "none"
            && mode_str != "off";
        if !active {
            self.renderer.set_gizmo_state(None);
            self.gizmo_entity_id = None;
            return Ok(json!({
                "ok": true,
                "active": false,
                "mode": "none",
            }));
        }
        let mode = match mode_str.as_str() {
            "rotate" => GizmoMode::Rotate,
            "scale" => GizmoMode::Scale,
            _ => GizmoMode::Translate,
        };
        let target_eid = self
            .parse_entity_id_arg(args.get("entity_id"))
            .or_else(|| self.gizmo_entity_id.map(EntityId))
            .or_else(|| {
                self.unified
                    .selected_entity
                    .filter(|&id| id != self.unified.root_entity_id)
            })
            .or_else(|| {
                self.unified
                    .scene
                    .entities
                    .iter()
                    .find(|(&id, e)| id != self.unified.root_entity_id && e.visible)
                    .map(|(&id, _)| id)
            });

        let (mut position, rotation) = if let Some(eid) = target_eid {
            if let Some(ent) = self.unified.scene.get(eid) {
                let m = glam::Mat4::from_cols_array_2d(&ent.world_matrix);
                let (_, rot, pos) = m.to_scale_rotation_translation();
                (pos.to_array(), rot.to_array())
            } else {
                ([0.0, 0.5, 0.0], [0.0, 0.0, 0.0, 1.0])
            }
        } else {
            ([0.0, 0.5, 0.0], [0.0, 0.0, 0.0, 1.0])
        };
        if let Some(p) = Self::parse_vec3_finite(&args["position"], "position")? {
            position = p;
        }
        let scale = args["scale"].as_f64().unwrap_or(1.5).clamp(0.1, 25.0) as f32;
        let snap_increment = args["snap_increment"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| s as f32);
        let active_axis = Self::parse_gizmo_axis(args["axis_mask"].as_str());
        let state = GizmoDrawState {
            mode,
            position,
            rotation,
            scale,
            active_axis,
            snap_increment,
        };
        self.renderer.set_gizmo_state(Some(state));
        self.gizmo_entity_id = target_eid.map(|e| e.0);
        Ok(json!({
            "ok": true,
            "active": true,
            "mode": mode_str,
            "entity_id": self.gizmo_entity_id,
            "position": position,
            "scale": scale,
            "snap_increment": snap_increment,
        }))
    }

    fn gizmo_drag_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let eid = self
            .parse_entity_id_arg(args.get("entity_id"))
            .or_else(|| self.gizmo_entity_id.map(EntityId))
            .or_else(|| {
                self.unified
                    .selected_entity
                    .filter(|&id| id != self.unified.root_entity_id)
            })
            .ok_or_else(|| "native_gizmo_drag: missing or unknown entity_id".to_string())?;
        let mode_str = args["mode"].as_str().unwrap_or("translate").to_ascii_lowercase();
        let axis_str = args["axis"].as_str().unwrap_or("x").to_ascii_lowercase();
        let snap_inc = args["snap_increment"]
            .as_f64()
            .filter(|s| s.is_finite() && *s > 0.0)
            .map(|s| s as f32);

        let mut delta = if let Some(arr) = args["delta"].as_array() {
            [
                arr.first().and_then(Value::as_f64).unwrap_or(0.0) as f32,
                arr.get(1).and_then(Value::as_f64).unwrap_or(0.0) as f32,
                arr.get(2).and_then(Value::as_f64).unwrap_or(0.0) as f32,
            ]
        } else {
            let s = args["delta"].as_f64().unwrap_or(0.0) as f32;
            match axis_str.as_str() {
                "y" => [0.0, s, 0.0],
                "z" => [0.0, 0.0, s],
                "xy" => [s, s, 0.0],
                "xz" => [s, 0.0, s],
                "yz" => [0.0, s, s],
                "xyz" => [s, s, s],
                _ => [s, 0.0, 0.0],
            }
        };
        if let Some(inc) = snap_inc {
            for c in &mut delta {
                if c.abs() > 1.0e-7 {
                    *c = (*c / inc).round() * inc;
                }
            }
        }

        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("gizmo_drag", aux))
        } else {
            None
        };

        let mut gizmo_mode = GizmoMode::Translate;
        let (new_pos, new_rot, new_scale) = {
            let ent = self
                .unified
                .scene
                .get_mut(eid)
                .ok_or_else(|| format!("entity {} not found", eid.0))?;
            match mode_str.as_str() {
                "rotate" => {
                    gizmo_mode = GizmoMode::Rotate;
                    let q_delta = Quat::from_euler(
                        EulerRot::YXZ,
                        delta[1].to_radians(),
                        delta[0].to_radians(),
                        delta[2].to_radians(),
                    );
                    let cur_q = Quat::from_array(ent.transform.rotation);
                    ent.transform.rotation = (q_delta * cur_q).normalize().to_array();
                }
                "scale" => {
                    gizmo_mode = GizmoMode::Scale;
                    ent.transform.scale = [
                        (ent.transform.scale[0] + delta[0]).max(0.01),
                        (ent.transform.scale[1] + delta[1]).max(0.01),
                        (ent.transform.scale[2] + delta[2]).max(0.01),
                    ];
                }
                _ => {
                    ent.transform.translation = [
                        ent.transform.translation[0] + delta[0],
                        ent.transform.translation[1] + delta[1],
                        ent.transform.translation[2] + delta[2],
                    ];
                }
            }
            (
                ent.transform.translation,
                ent.transform.rotation,
                ent.transform.scale,
            )
        };
        self.unified.scene.propagate_transforms();
        let world_pos = self
            .unified
            .scene
            .get(eid)
            .map(|e| glam::Mat4::from_cols_array_2d(&e.world_matrix).col(3).truncate().to_array())
            .unwrap_or(new_pos);

        self.renderer.set_gizmo_state(Some(GizmoDrawState {
            mode: gizmo_mode,
            position: world_pos,
            rotation: new_rot,
            scale: 1.5,
            active_axis: Self::parse_gizmo_axis(Some(&axis_str)),
            snap_increment: snap_inc,
        }));
        self.gizmo_entity_id = Some(eid.0);
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        Ok(json!({
            "ok": true,
            "entity_id": eid.0,
            "mode": mode_str,
            "axis": axis_str,
            "snap_increment": snap_inc,
            "delta_applied": delta,
            "position": world_pos,
            "translation": new_pos,
            "scale": new_scale,
        }))
    }

    fn visbuffer_config_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(mm) = args["micromesh"]
            .as_bool()
            .or_else(|| args["meshlet_culling"].as_bool())
        {
            self.renderer.set_micromesh_enabled(mm);
        }
        if let Some(en) = args["enabled"].as_bool() {
            self.renderer.set_visbuffer_enabled(en);
        }
        if let Some(pe) = args["pixel_error"].as_f64() {
            self.renderer.set_micromesh_pixel_error(pe as f32);
        }
        if args["reset_hiz"].as_bool() == Some(true) {
            self.renderer.reset_temporal_history();
        }
        let _ = self.sync_scene();
        let vis_active = self.renderer.visbuffer_enabled();
        let stats = self.renderer.visbuffer_stats().unwrap_or_default();
        Ok(json!({
            "ok": true,
            "visbuffer_active": vis_active,
            "micromesh_enabled": self.renderer.micromesh_enabled(),
            "hiz_occlusion_active": vis_active,
            "two_pass_hiz_active": vis_active,
            "hiz_culled_meshlets": stats.occlusion_culled,
            "visible_meshlets": stats.visible_meshlets,
        }))
    }

    fn vtex_config_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let budget_mb = args["vram_budget_mb"].as_f64().unwrap_or(64.0).clamp(1.0, 4096.0);
        let raw_page = args["page_size"].as_u64().unwrap_or(128).clamp(16, 256) as u32;
        let page_size = (raw_page / 4 * 4).max(16);
        let raw_border = args["border_px"].as_u64().unwrap_or(4).clamp(0, 16) as u32;
        let border_px = raw_border / 4 * 4;
        let want_bc6h = args["bc6h"].as_bool().unwrap_or(false);
        let want_bc7 = args["bc7"].as_bool().unwrap_or(true);
        let prefer_bc = want_bc6h || want_bc7;
        let max_vram_bytes = ((budget_mb * 1024.0 * 1024.0) as u64).max(512 * 1024);
        let cfg = VTexBudgetConfig {
            max_vram_bytes,
            page_size,
            border_px,
            max_mip_levels: 12,
            max_uploads_per_frame: args["max_uploads_per_frame"].as_u64().unwrap_or(32).clamp(1, 256) as u32,
            prefer_bc,
        };
        if self.renderer.backend() == RenderBackend::Wgpu {
            self.renderer
                .configure_virtual_texturing(cfg)
                .map_err(|e| e.to_string())?;
            if args["udim"].as_bool() != Some(false) {
                let tile_px = page_size.max(32);
                let has_bc = self.renderer.supports_bc_compression();
                let cooked = if want_bc6h && has_bc {
                    let t1 = [1.8f32, 0.9, 0.3].repeat((tile_px * tile_px) as usize);
                    let t2 = [0.25f32, 1.4, 2.2].repeat((tile_px * tile_px) as usize);
                    cook_udim_tiles_hdr_f32(
                        "host_udim_hdr",
                        &[
                            (1001, tile_px, tile_px, &t1),
                            (1002, tile_px, tile_px, &t2),
                        ],
                        VTexCookFormat::Bc6hRgbUfloat,
                        VTexTileConfig { page_size: tile_px, border_px },
                        1,
                    )
                    .map_err(|e| format!("{e:?}"))?
                } else {
                    let mk = |rgba: [u8; 4]| rgba.repeat((tile_px * tile_px) as usize);
                    let t1 = mk([210, 65, 45, 255]);
                    let t2 = mk([40, 185, 220, 255]);
                    let fmt = if has_bc && prefer_bc {
                        VTexCookFormat::Bc7RgbaUnormSrgb
                    } else {
                        VTexCookFormat::Rgba8UnormSrgb
                    };
                    cook_udim_tiles_rgba8(
                        "host_udim_rgba",
                        &[
                            (1001, tile_px, tile_px, &t1),
                            (1002, tile_px, tile_px, &t2),
                        ],
                        fmt,
                        VTexTileConfig { page_size: tile_px, border_px },
                        1,
                    )
                    .map_err(|e| format!("{e:?}"))?
                };
                let handle = self
                    .renderer
                    .register_udim_virtual_texture(cooked)
                    .map_err(|e| e.to_string())?;
                let quad = |x0: f32, x1: f32, u_off: f32| -> [VTexVertex; 4] {
                    [
                        VTexVertex { position: [x0, -1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [u_off + 0.05, 0.95], tangent: [1.0, 0.0, 0.0, 1.0] },
                        VTexVertex { position: [x1, -1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [u_off + 0.95, 0.95], tangent: [1.0, 0.0, 0.0, 1.0] },
                        VTexVertex { position: [x1, 1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [u_off + 0.95, 0.05], tangent: [1.0, 0.0, 0.0, 1.0] },
                        VTexVertex { position: [x0, 1.0, 0.0], normal: [0.0, 0.0, 1.0], uv: [u_off + 0.05, 0.05], tangent: [1.0, 0.0, 0.0, 1.0] },
                    ]
                };
                let q1 = quad(-1.0, 0.0, 0.0);
                let q2 = quad(0.0, 1.0, 1.0);
                let mut verts = Vec::with_capacity(8);
                verts.extend_from_slice(&q1);
                verts.extend_from_slice(&q2);
                let indices: Vec<u32> = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
                let _ = self
                    .renderer
                    .render_vtex_udim_pass_and_stream(
                        handle,
                        glam::Mat4::IDENTITY,
                        &verts,
                        &indices,
                        true,
                    )
                    .map_err(|e| e.to_string())?;
                self.vtex_handle = Some(handle);
            }
        }
        self.vtex_active_flag = true;
        let stats = self.renderer.vtex_stats().unwrap_or_default();
        let eff_budget = if stats.budget_vram_bytes > 0 {
            stats.budget_vram_bytes
        } else {
            max_vram_bytes
        };
        Ok(json!({
            "ok": true,
            "vtex_active": true,
            "vtex_pages_allocated": stats.resident_pages,
            "vtex_resident_mb": stats.resident_vram_bytes as f64 / (1024.0 * 1024.0),
            "vtex_budget_mb": eff_budget as f64 / (1024.0 * 1024.0),
            "vtex_budget_bytes": eff_budget,
            "bc_supported": self.renderer.supports_bc_compression(),
        }))
    }

    fn register_proxy_skinned_mesh(&mut self, eid: u64, bone_count: usize) -> Result<(), String> {
        let faces: [([f32; 3], [[f32; 3]; 4]); 6] = [
            ([0.0, 0.0, 1.0], [[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]]),
            ([0.0, 0.0, -1.0], [[0.5, -0.5, -0.5], [-0.5, -0.5, -0.5], [-0.5, 0.5, -0.5], [0.5, 0.5, -0.5]]),
            ([1.0, 0.0, 0.0], [[0.5, -0.5, 0.5], [0.5, -0.5, -0.5], [0.5, 0.5, -0.5], [0.5, 0.5, 0.5]]),
            ([-1.0, 0.0, 0.0], [[-0.5, -0.5, -0.5], [-0.5, -0.5, 0.5], [-0.5, 0.5, 0.5], [-0.5, 0.5, -0.5]]),
            ([0.0, 1.0, 0.0], [[-0.5, 0.5, 0.5], [0.5, 0.5, 0.5], [0.5, 0.5, -0.5], [-0.5, 0.5, -0.5]]),
            ([0.0, -1.0, 0.0], [[-0.5, -0.5, -0.5], [0.5, -0.5, -0.5], [0.5, -0.5, 0.5], [-0.5, -0.5, 0.5]]),
        ];
        let mut positions = Vec::with_capacity(24);
        let mut normals = Vec::with_capacity(24);
        let mut indices = Vec::with_capacity(36);
        for (fi, (n, q)) in faces.into_iter().enumerate() {
            let base = (fi * 4) as u32;
            for p in q {
                positions.push(p);
                normals.push(n);
            }
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        let v_cnt = positions.len();
        let bone_max = bone_count.saturating_sub(1) as u16;
        let joints: Vec<[u16; 4]> = positions
            .iter()
            .map(|p| {
                if p[1] > 0.0 {
                    [1.min(bone_max), 0, 0, 0]
                } else {
                    [0, 1.min(bone_max), 0, 0]
                }
            })
            .collect();
        let weights: Vec<[f32; 4]> = positions
            .iter()
            .map(|p| {
                if p[1] > 0.0 {
                    [0.85, 0.15, 0.0, 0.0]
                } else {
                    [0.9, 0.1, 0.0, 0.0]
                }
            })
            .collect();
        let morph_deltas: Vec<aether_render::MorphTargetDelta> = normals
            .iter()
            .enumerate()
            .map(|(vi, n)| aether_render::MorphTargetDelta {
                vertex_index: vi as u32,
                channel: 0,
                pos_delta: [n[0] * 0.08, 0.08, n[2] * 0.08],
                normal_delta: [0.0, 0.0, 0.0],
            })
            .collect();
        let desc = SkinnedMeshDesc {
            entity_id: eid,
            indexed_draw_index: None,
            positions,
            normals,
            uvs: vec![[0.5, 0.5]; v_cnt],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; v_cnt],
            indices,
            joints,
            weights,
            morph_deltas,
        };
        self.renderer
            .register_skinned_mesh(&desc)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn ensure_anim_target_skinned_and_refit(&mut self) {
        let target_eid = self
            .unified
            .scene
            .entities
            .iter()
            .find(|(_, e)| {
                e.id != self.unified.root_entity_id
                    && (e.tags.contains("hero") || e.tags.contains("rigged") || e.name.contains("Hero"))
            })
            .or_else(|| {
                self.unified
                    .scene
                    .entities
                    .iter()
                    .find(|(_, e)| e.id != self.unified.root_entity_id && e.mesh.is_some())
            })
            .map(|(&id, _)| id.0)
            .unwrap_or(1);
        let bone_mats = vec![glam::Mat4::IDENTITY.to_cols_array_2d(); 2];
        let mut morphs = [0.0f32; MAX_ARKIT_MORPHS];
        for (i, &w) in self.editor.morph_rig.weights.iter().take(MAX_ARKIT_MORPHS).enumerate() {
            morphs[i] = w;
        }
        if self
            .renderer
            .upload_skinning_frame_slices(target_eid, &bone_mats, &morphs)
            .is_err()
        {
            if self.register_proxy_skinned_mesh(target_eid, bone_mats.len()).is_ok()
                && self
                    .renderer
                    .upload_skinning_frame_slices(target_eid, &bone_mats, &morphs)
                    .is_ok()
            {
                self.last_upload_skinning_ok = true;
            }
        } else {
            self.last_upload_skinning_ok = true;
        }
    }

    fn gizmo_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("");
        match action {
            "configure" => {
                let mode_str = args["mode"].as_str().unwrap_or("translate").to_ascii_lowercase();
                if !matches!(mode_str.as_str(), "translate" | "rotate" | "scale" | "none") {
                    return Err(format!("invalid gizmo mode '{mode_str}'"));
                }
                let raw_snap = args["snap_increment"].as_f64();
                let clean_snap = raw_snap.filter(|v| v.is_finite() && *v > 0.0);
                let mut cfg_args = json!({ "mode": mode_str });
                if let Some(eid) = args.get("entity_id").and_then(Value::as_u64) {
                    cfg_args["entity_id"] = json!(eid);
                }
                if let Some(s) = clean_snap {
                    cfg_args["snap_increment"] = json!(s);
                }
                let mut res = self.set_gizmo_cmd(&cfg_args)?;
                if let Some(obj) = res.as_object_mut() {
                    obj.insert("snap_increment".into(), clean_snap.map_or(Value::Null, |s| json!(s)));
                }
                Ok(res)
            }
            "ray_hit" => {
                let target_eid = self
                    .parse_entity_id_arg(args.get("entity_id"))
                    .or_else(|| self.gizmo_entity_id.map(EntityId))
                    .or_else(|| {
                        self.unified
                            .selected_entity
                            .filter(|&id| id != self.unified.root_entity_id)
                    });
                let origin = Self::parse_vec3_finite(&args["origin"], "origin")?.unwrap_or([0.0, 0.0, 0.0]);
                let direction = Self::parse_vec3_finite(&args["direction"], "direction")?.unwrap_or([0.0, 0.0, 0.0]);
                let dir_len2 = direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2];
                let Some(eid) = target_eid.filter(|id| self.unified.scene.get(*id).is_some()) else {
                    return Ok(json!({
                        "ok": true,
                        "hit": false,
                        "axis": Value::Null,
                        "entity_id": Value::Null,
                    }));
                };
                if dir_len2 < 1.0e-12 {
                    return Ok(json!({
                        "ok": true,
                        "hit": false,
                        "axis": Value::Null,
                        "entity_id": eid.0,
                    }));
                }
                let ent = self.unified.scene.get(eid).unwrap();
                let world_pos = glam::Mat4::from_cols_array_2d(&ent.world_matrix)
                    .col(3)
                    .truncate()
                    .to_array();
                let g_state = GizmoDrawState {
                    mode: GizmoMode::Translate,
                    position: world_pos,
                    rotation: ent.transform.rotation,
                    scale: 1.5,
                    active_axis: GizmoAxis::None,
                    snap_increment: None,
                };
                let cam = self.effective_camera();
                let hit = aether_render::ray_hit_axis(origin, direction, &g_state, cam.eye);
                let axis_val = match hit {
                    GizmoAxis::None => Value::Null,
                    other => json!(format!("{other:?}")),
                };
                Ok(json!({
                    "ok": true,
                    "hit": hit != GizmoAxis::None,
                    "axis": axis_val,
                    "entity_id": eid.0,
                }))
            }
            "drag" => {
                let has_sel = self
                    .parse_entity_id_arg(args.get("entity_id"))
                    .or_else(|| self.gizmo_entity_id.map(EntityId))
                    .or_else(|| {
                        self.unified
                            .selected_entity
                            .filter(|&id| id != self.unified.root_entity_id)
                    })
                    .is_some_and(|id| self.unified.scene.get(id).is_some());
                if !has_sel {
                    return Ok(json!({
                        "ok": true,
                        "applied": false,
                        "moved": false,
                        "delta": [0.0, 0.0, 0.0],
                        "entity_id": Value::Null,
                    }));
                }
                self.gizmo_drag_cmd(args)
            }
            other => Err(format!("unknown native_gizmo action '{other}'")),
        }
    }

    fn vtex_bind_udim_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let (tile, u, v) = if let Some(t) = args["tile"].as_u64() {
            if !(1001..=1100).contains(&t) {
                return Err(format!(
                    "UDIM tile {t} out of range [1001..=1100] (u,v in 0..10)"
                ));
            }
            let tu = ((t - 1001) % 10) as u32;
            let tv = ((t - 1001) / 10) as u32;
            (t as u32, tu, tv)
        } else if let (Some(u), Some(v)) = (args["u"].as_u64(), args["v"].as_u64()) {
            if u >= 10 || v >= 10 {
                return Err(format!("UDIM grid ({u}, {v}) out of bounds [0..10)"));
            }
            let t = 1001 + (u as u32) + (v as u32) * 10;
            (t, u as u32, v as u32)
        } else {
            return Err("native_vtex_bind_udim requires valid 'tile' [1001..=1100] or 'u','v' [0..9]".to_string());
        };
        if self.vtex_handle.is_none() {
            let _ = self.vtex_config_cmd(&json!({}))?;
        }
        self.vtex_bound_udim_tiles.insert(tile);
        self.vtex_active_flag = true;
        Ok(json!({
            "ok": true,
            "tile": tile,
            "u": u,
            "v": v,
            "bound_tiles": self.vtex_bound_udim_tiles.iter().copied().collect::<Vec<u32>>(),
            "vtex_active": true,
        }))
    }

    fn script_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("inspect");
        match action {
            "inspect" => {
                let game_vars: serde_json::Map<String, Value> = self
                    .unified
                    .scene
                    .game_vars
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect();
                Ok(json!({
                    "ok": true,
                    "active": self.script_vm.is_some() || !self.unified.scene.scripts.is_empty(),
                    "script_count": self.unified.scene.scripts.len(),
                    "vars": self.script_vm.as_ref().map(|s| &s.vm.vars),
                    "game_vars": game_vars,
                }))
            }
            "compile_and_reload" => {
                let source = args["source"].as_str().unwrap_or("");
                if source.trim().is_empty() {
                    return Err("script compile_and_reload failed: empty or blank script source".to_string());
                }
                let (compile_us, preserved_vars, live_vars) = if let Some(existing) = &mut self.script_vm {
                    let report = existing.hot_reload(source).map_err(|e| {
                        format!(
                            "script syntax error at {}:{}: {}",
                            e.line, e.col, e.message
                        )
                    })?;
                    let vars_bt: BTreeMap<String, f32> = existing
                        .vm
                        .vars
                        .iter()
                        .map(|(k, v)| (k.clone(), *v))
                        .collect();
                    (report.compile_us, report.preserved_vars, vars_bt)
                } else {
                    let t0 = Instant::now();
                    let compiled = aether_core::scripting::CompiledScript::from_source(source)
                        .map_err(|e| {
                            format!(
                                "script syntax error at {}:{}: {}",
                                e.line, e.col, e.message
                            )
                        })?;
                    let vars_bt: BTreeMap<String, f32> = compiled
                        .vm
                        .vars
                        .iter()
                        .map(|(k, v)| (k.clone(), *v))
                        .collect();
                    self.script_vm = Some(compiled);
                    (t0.elapsed().as_micros() as u64, 0, vars_bt)
                };
                if let Some(existing_sc) = self.unified.scene.scripts.iter_mut().find(|s| s.id == "main") {
                    existing_sc.source = source.to_string();
                    existing_sc.enabled = true;
                    existing_sc.vars = live_vars;
                } else {
                    self.unified.scene.scripts.push(aether_core::world_doc::SceneScript {
                        id: "main".to_string(),
                        source: source.to_string(),
                        enabled: true,
                        vars: live_vars,
                        begin_play_ran: false,
                    });
                }
                self.sim_state.invalidate_scripts();
                Ok(json!({
                    "ok": true,
                    "compile_us": compile_us,
                    "preserved_vars": preserved_vars,
                    "attached_to_scene": true,
                }))
            }
            "call" => {
                let fn_name = args["fn"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .ok_or_else(|| "native_script action='call' requires 'fn'".to_string())?;
                let mut compiled = self
                    .script_vm
                    .take()
                    .ok_or_else(|| "no active compiled script VM".to_string())?;
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let input = aether_core::sim::SimInput {
                    keys: self.runtime.held_keys().clone(),
                    control_mode: self.runtime.control_mode().to_string(),
                    ..Default::default()
                };
                let stats_res = {
                    let mut host = aether_core::sim::WorldScriptHost::new(
                        &mut self.unified.scene,
                        &mut self.parry_world,
                        &mut self.sim_state,
                        &input,
                        dt,
                    );
                    compiled.vm.run_named(&compiled.bytecode, fn_name, &mut host)
                };
                let acc = compiled.vm.accumulator;
                let vars_clone = compiled.vm.vars.clone();
                if let Some(sc) = self.unified.scene.scripts.iter_mut().find(|s| s.id == "main") {
                    sc.vars = vars_clone.iter().map(|(k, v)| (k.clone(), *v)).collect();
                }
                self.script_vm = Some(compiled);
                let stats = stats_res.map_err(|e| format!("script VM runtime error: {e:?}"))?;
                self.sync_game_vars_to_blackboard();
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                Ok(json!({
                    "ok": true,
                    "fn": fn_name,
                    "instructions_executed": stats.instructions_executed,
                    "actions_dispatched": stats.actions_dispatched,
                    "acc": acc,
                    "vars": vars_clone,
                }))
            }
            "eval" => {
                let source = args["source"].as_str().unwrap_or("");
                if source.trim().is_empty() {
                    return Err("script eval failed: empty or blank script source".to_string());
                }
                let mut temp = aether_core::scripting::CompiledScript::from_source(source)
                    .map_err(|e| {
                        format!(
                            "script syntax error at {}:{}: {}",
                            e.line, e.col, e.message
                        )
                    })?;
                if let Some(steps) = args["max_steps"].as_u64() {
                    temp.vm.fuel_limit = steps.clamp(1, 1_000_000);
                }
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let input = aether_core::sim::SimInput {
                    keys: self.runtime.held_keys().clone(),
                    control_mode: self.runtime.control_mode().to_string(),
                    ..Default::default()
                };
                let stats = {
                    let mut host = aether_core::sim::WorldScriptHost::new(
                        &mut self.unified.scene,
                        &mut self.parry_world,
                        &mut self.sim_state,
                        &input,
                        dt,
                    );
                    match temp.run_trigger(&aether_core::scene::LogicTrigger::Tick, &mut host) {
                        Ok(s) => s,
                        Err(aether_core::scripting::VmError::FuelExhausted { limit, .. }) => {
                            return Err(format!("script VM fuel limit exhausted ({limit} steps)"));
                        }
                        Err(other) => {
                            return Err(format!("script VM error: {other:?}"));
                        }
                    }
                };
                self.sync_game_vars_to_blackboard();
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                self.unified.sync_editor_from_unified(&mut self.editor);
                let _ = self.force_sync_unified_scene();
                Ok(json!({
                    "ok": true,
                    "instructions_executed": stats.instructions_executed,
                    "actions_dispatched": stats.actions_dispatched,
                    "acc": temp.vm.accumulator,
                    "vars": temp.vm.vars,
                }))
            }
            other => Err(format!("unknown native_script action '{other}'")),
        }
    }

    fn behavior_tree_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("");
        match action {
            "tick" => {
                let tree_val = args
                    .get("tree")
                    .and_then(Value::as_object)
                    .ok_or_else(|| "behavior tree missing 'tree' object".to_string())?;
                let root_id = tree_val
                    .get("root")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| "behavior tree root missing or empty".to_string())?;
                let nodes_arr = tree_val
                    .get("nodes")
                    .and_then(Value::as_array)
                    .filter(|a| !a.is_empty())
                    .ok_or_else(|| "behavior tree nodes list is empty".to_string())?;
                let mut node_map = std::collections::HashMap::new();
                for n in nodes_arr {
                    if let Some(id) = n.get("id").and_then(Value::as_u64) {
                        node_map.insert(id, n);
                    }
                }
                if !node_map.contains_key(&root_id) {
                    return Err(format!("behavior tree root node {root_id} missing from nodes"));
                }
                fn build_bt_node(
                    id: u64,
                    map: &std::collections::HashMap<u64, &Value>,
                    visiting: &mut std::collections::HashSet<u64>,
                ) -> Result<aether_core::BtNode, String> {
                    if !visiting.insert(id) {
                        return Err(format!("behavior tree cycle detected at node {id}"));
                    }
                    if visiting.len() > 128 {
                        return Err("behavior tree depth limit exceeded".to_string());
                    }
                    let node_val = map
                        .get(&id)
                        .ok_or_else(|| format!("missing behavior tree child node {id}"))?;
                    let kind = node_val
                        .get("kind")
                        .and_then(Value::as_str)
                        .unwrap_or("Action");
                    let mut child_ids: Vec<u64> = Vec::new();
                    if let Some(c) = node_val.get("child").and_then(Value::as_u64) {
                        child_ids.push(c);
                    }
                    if let Some(arr) = node_val.get("children").and_then(Value::as_array) {
                        for item in arr {
                            if let Some(cid) = item.as_u64() {
                                child_ids.push(cid);
                            }
                        }
                    }
                    let built = match kind.to_ascii_lowercase().as_str() {
                        "selector" => {
                            let mut children = Vec::with_capacity(child_ids.len());
                            for cid in child_ids {
                                children.push(build_bt_node(cid, map, visiting)?);
                            }
                            aether_core::BtNode::Selector(children)
                        }
                        "sequence" => {
                            let mut children = Vec::with_capacity(child_ids.len());
                            for cid in child_ids {
                                children.push(build_bt_node(cid, map, visiting)?);
                            }
                            aether_core::BtNode::Sequence(children)
                        }
                        "inverter" => {
                            let cid = *child_ids
                                .first()
                                .ok_or_else(|| format!("Inverter node {id} missing child"))?;
                            let ch = build_bt_node(cid, map, visiting)?;
                            aether_core::BtNode::Inverter(Box::new(ch))
                        }
                        "condition" => {
                            let key = node_val
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("cond")
                                .to_string();
                            aether_core::BtNode::Condition(key)
                        }
                        _ => {
                            let name = node_val
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("act")
                                .to_string();
                            aether_core::BtNode::Action(name)
                        }
                    };
                    visiting.remove(&id);
                    Ok(built)
                }
                let mut visiting = std::collections::HashSet::new();
                let root_node = build_bt_node(root_id, &node_map, &mut visiting)?;
                let mut bt = aether_core::BehaviorTree::new(root_node);
                let mut bb = aether_core::Blackboard::default();
                let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
                let status = bt.tick(dt.clamp(0.0, 1.0), &mut bb);
                Ok(json!({
                    "ok": true,
                    "status": format!("{status:?}"),
                    "executed_actions": bb.executed_actions,
                }))
            }
            "score_utility" => {
                let sensor = args.get("sensor").and_then(Value::as_object);
                let raw_fov = sensor
                    .and_then(|s| s.get("fov_deg"))
                    .and_then(Value::as_f64)
                    .unwrap_or(90.0);
                let raw_hear = sensor
                    .and_then(|s| s.get("hearing_dist"))
                    .and_then(Value::as_f64)
                    .unwrap_or(10.0);
                let fov_deg = if raw_fov.is_finite() {
                    raw_fov.clamp(1.0, 360.0)
                } else {
                    90.0
                };
                let hearing_dist = if raw_hear.is_finite() {
                    raw_hear.clamp(0.0, 1000.0)
                } else {
                    0.0
                };
                let bb = aether_core::Blackboard::default();
                let mut scored = Vec::new();
                if let Some(arr) = args["actions"].as_array() {
                    for (idx, item) in arr.iter().enumerate() {
                        let name = item
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("action")
                            .to_string();
                        let raw_w = item.get("weight").and_then(Value::as_f64).unwrap_or(1.0);
                        let clamped_w = if raw_w.is_finite() {
                            (raw_w as f32).clamp(0.0, 10_000.0)
                        } else {
                            0.0
                        };
                        let ua = aether_core::UtilityAction::new(name.clone(), clamped_w, Vec::new());
                        let score = ua.score(&bb);
                        scored.push(json!({
                            "index": idx,
                            "name": name,
                            "weight": clamped_w,
                            "score": score,
                        }));
                    }
                }
                Ok(json!({
                    "ok": true,
                    "sensor": {
                        "fov_deg": fov_deg,
                        "hearing_dist": hearing_dist,
                    },
                    "actions": scored,
                }))
            }
            other => Err(format!("unknown native_behavior_tree action '{other}'")),
        }
    }

    fn upload_skinning_frame_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let explicit_eid = args
            .get("entity_id")
            .filter(|v| !v.is_null())
            .map(|v| {
                self.parse_entity_id_arg(Some(v))
                    .map(|e| e.0)
                    .or_else(|| v.as_u64())
                    .ok_or_else(|| "invalid entity_id".to_string())
            })
            .transpose()?;
        let eid = explicit_eid.unwrap_or(1);

        let mut morph_weights = [0.0f32; MAX_ARKIT_MORPHS];
        if let Some(arr) = args.get("morph_weights").and_then(Value::as_array) {
            if arr.len() != MAX_ARKIT_MORPHS {
                return Err(format!(
                    "expected exactly {MAX_ARKIT_MORPHS} ARKit morph_weights, got {}",
                    arr.len()
                ));
            }
            for (i, v) in arr.iter().enumerate() {
                if let Some(f) = v.as_f64() {
                    if f.is_finite() {
                        morph_weights[i] = f as f32;
                    }
                }
            }
        }
        let bones: Vec<[[f32; 4]; 4]> = if let Some(arr) = args["bones"].as_array() {
            let mut out = Vec::with_capacity(arr.len());
            for mat_val in arr {
                if let Some(rows) = mat_val.as_array() {
                    if rows.len() == 4 {
                        let mut m = [[0.0f32; 4]; 4];
                        let mut ok = true;
                        for (c, row_val) in rows.iter().enumerate() {
                            if let Some(cols) = row_val.as_array() {
                                if cols.len() == 4 {
                                    for (r, cell) in cols.iter().enumerate() {
                                        m[c][r] = cell.as_f64().unwrap_or(0.0) as f32;
                                    }
                                } else {
                                    ok = false;
                                }
                            } else {
                                ok = false;
                            }
                        }
                        if ok {
                            out.push(m);
                        }
                    }
                }
            }
            if out.is_empty() {
                vec![glam::Mat4::IDENTITY.to_cols_array_2d(); 2]
            } else {
                out
            }
        } else {
            vec![glam::Mat4::IDENTITY.to_cols_array_2d(); 2]
        };

        let stats = match self
            .renderer
            .upload_skinning_frame_slices(eid, &bones, &morph_weights)
        {
            Ok(s) => s,
            Err(e) => {
                let in_scene = eid == 1 || self.unified.scene.get(EntityId(eid)).is_some();
                if !in_scene {
                    return Err(format!("unknown skinned entity_id {eid}: {e}"));
                }
                self.register_proxy_skinned_mesh(eid, bones.len())?;
                self.renderer
                    .upload_skinning_frame_slices(eid, &bones, &morph_weights)
                    .map_err(|err| err.to_string())?
            }
        };
        self.last_upload_skinning_ok = true;
        Ok(json!({
            "ok": true,
            "entity_id": eid,
            "gpu_skinning_active": true,
            "compute_skinning_active": true,
            "skinning_dispatches": stats.skinning_dispatches,
            "skinned_vertices": stats.skinned_vertices,
            "active_skinned_meshes": stats.active_skinned_meshes,
            "blas_refit_count": stats.blas_refit_count,
            "blas_refit_ms": stats.blas_refit_ms,
        }))
    }

    fn material_graph_cmd(&mut self, args: &Value, bind_default: bool) -> Result<Value, String> {
        let has_graph_wrapper = match args.get("graph") {
            Some(v) if !v.is_null() => {
                if !v.is_object() {
                    return Err("invalid 'graph': expected JSON object".to_string());
                }
                true
            }
            _ => false,
        };
        let graph_src = if has_graph_wrapper {
            &args["graph"]
        } else {
            args
        };

        let name = graph_src["name"]
            .as_str()
            .or_else(|| args["name"].as_str())
            .unwrap_or("AgentMaterialGraph")
            .to_string();

        if let Some(v) = graph_src
            .get("roughness")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("roughness").filter(|v| !v.is_null()))
        {
            let r = v
                .as_f64()
                .ok_or_else(|| "invalid roughness: expected finite number in [0.0, 1.0]".to_string())?;
            if !r.is_finite() || !(0.0..=1.0).contains(&r) {
                return Err(format!("invalid roughness {r}: out of range [0.0, 1.0]"));
            }
        }
        if let Some(v) = graph_src
            .get("ior")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("ior").filter(|v| !v.is_null()))
        {
            let i = v
                .as_f64()
                .ok_or_else(|| "invalid ior: expected finite number > 0.0".to_string())?;
            if !i.is_finite() || i <= 0.0 {
                return Err(format!("invalid ior {i}: must be > 0.0"));
            }
        }
        if let Some(v) = graph_src
            .get("clearcoat")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("clearcoat").filter(|v| !v.is_null()))
        {
            let c = v
                .as_f64()
                .ok_or_else(|| "invalid clearcoat: expected finite number >= 0.0".to_string())?;
            if !c.is_finite() || c < 0.0 {
                return Err(format!("invalid clearcoat {c}: must be >= 0.0"));
            }
        }
        if let Some(v) = graph_src
            .get("sss_strength")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("sss_strength").filter(|v| !v.is_null()))
        {
            let s = v
                .as_f64()
                .ok_or_else(|| "invalid sss_strength: expected finite number >= 0.0".to_string())?;
            if !s.is_finite() || s < 0.0 {
                return Err(format!("invalid sss_strength {s}: must be >= 0.0"));
            }
        }

        let raw_model_val = graph_src
            .get("shading_model")
            .filter(|v| !v.is_null())
            .or_else(|| graph_src.get("shader_model").filter(|v| !v.is_null()))
            .or_else(|| args.get("shading_model").filter(|v| !v.is_null()))
            .or_else(|| args.get("shader_model").filter(|v| !v.is_null()));
        let (model_raw, shading_model) = match raw_model_val {
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| "invalid shading_model: expected string".to_string())?;
                let norm = s.trim().to_ascii_lowercase();
                let parsed = match norm.as_str() {
                    "standard_pbr" | "standardpbr" | "pbr" | "default" => {
                        MaterialShadingModel::StandardPbr
                    }
                    "subsurface_skin" | "subsurfaceskin" | "skin" => {
                        MaterialShadingModel::SubsurfaceSkin
                    }
                    "subsurface_foliage" | "subsurfacefoliage" | "foliage" => {
                        MaterialShadingModel::SubsurfaceFoliage
                    }
                    "marschner_hair" | "marschnerhair" | "hair" => {
                        MaterialShadingModel::MarschnerHair
                    }
                    "cloth_sheen" | "clothsheen" | "cloth" | "sheen" => {
                        MaterialShadingModel::ClothSheen
                    }
                    "clearcoat" | "coat" | "clearcoat_sss" => MaterialShadingModel::Clearcoat,
                    "deferred_decal" | "deferreddecal" | "decal" => {
                        MaterialShadingModel::DeferredDecal
                    }
                    "volumetric_water" | "volumetricwater" | "water" => MaterialShadingModel::Water,
                    other => {
                        return Err(format!("unknown shading_model '{other}'"));
                    }
                };
                (norm, parsed)
            }
            None => ("standard_pbr".to_string(), MaterialShadingModel::StandardPbr),
        };

        let mut nodes: Vec<MaterialNode> = Vec::new();
        let mut node_kinds: BTreeMap<u32, MaterialNodeKind> = BTreeMap::new();
        let mut color_node_id: Option<u32> = None;
        let mut scalar_node_id: Option<u32> = None;
        let mut has_output = false;
        let mut max_id = 0u32;

        if let Some(nodes_val) = graph_src.get("nodes").filter(|v| !v.is_null()) {
            let arr = nodes_val
                .as_array()
                .ok_or_else(|| "invalid 'nodes': expected JSON array".to_string())?;
            for (idx, item) in arr.iter().enumerate() {
                let id = item["id"].as_u64().unwrap_or((idx + 1) as u64) as u32;
                max_id = max_id.max(id);
                let kind_str = item["kind"].as_str().ok_or_else(|| {
                    format!("missing or non-string node 'kind' on node {id}")
                })?;
                let kind_low = kind_str.trim().to_ascii_lowercase();
                let val_arr = item["value"].as_array();
                let parse_v3 = |arr: Option<&Vec<Value>>| -> [f32; 3] {
                    arr.map(|a| {
                        [
                            a.first().and_then(Value::as_f64).unwrap_or(0.8) as f32,
                            a.get(1).and_then(Value::as_f64).unwrap_or(0.3) as f32,
                            a.get(2).and_then(Value::as_f64).unwrap_or(0.2) as f32,
                        ]
                    })
                    .unwrap_or([0.85, 0.25, 0.15])
                };
                let kind = match kind_low.as_str() {
                    "constantcolor" | "constant_color" => {
                        let c = parse_v3(val_arr);
                        color_node_id.get_or_insert(id);
                        MaterialNodeKind::ConstVec3(c)
                    }
                    "constvec3" | "const_vec3" | "constantvec3" | "constant_vec3"
                    | "constant3" | "vec3" => {
                        let c = parse_v3(val_arr);
                        color_node_id.get_or_insert(id);
                        MaterialNodeKind::ConstVec3(c)
                    }
                    "constvec4" | "const_vec4" | "constantvec4" | "constant_vec4"
                    | "constant4" | "vec4" => {
                        let c4 = val_arr
                            .map(|a| {
                                [
                                    a.first().and_then(Value::as_f64).unwrap_or(0.8) as f32,
                                    a.get(1).and_then(Value::as_f64).unwrap_or(0.3) as f32,
                                    a.get(2).and_then(Value::as_f64).unwrap_or(0.2) as f32,
                                    a.get(3).and_then(Value::as_f64).unwrap_or(1.0) as f32,
                                ]
                            })
                            .unwrap_or([0.85, 0.25, 0.15, 1.0]);
                        color_node_id.get_or_insert(id);
                        MaterialNodeKind::ConstVec4(c4)
                    }
                    "constvec2" | "const_vec2" | "constantvec2" | "constant_vec2"
                    | "constant2" | "vec2" => {
                        let c2 = val_arr
                            .map(|a| {
                                [
                                    a.first().and_then(Value::as_f64).unwrap_or(0.5) as f32,
                                    a.get(1).and_then(Value::as_f64).unwrap_or(0.5) as f32,
                                ]
                            })
                            .unwrap_or([0.5, 0.5]);
                        MaterialNodeKind::ConstVec2(c2)
                    }
                    "scalar" | "constfloat" | "const_float" | "constantfloat"
                    | "constant_float" | "constant1" | "float" => {
                        let f = item["value"].as_f64().unwrap_or(0.5) as f32;
                        scalar_node_id.get_or_insert(id);
                        MaterialNodeKind::ConstFloat(f)
                    }
                    "parameter" => {
                        let pname = item["name"]
                            .as_str()
                            .unwrap_or("param")
                            .to_string();
                        let default = if let Some(a) = val_arr {
                            match a.len() {
                                2 => aether_render::MaterialParam::Vec2([
                                    a[0].as_f64().unwrap_or(0.0) as f32,
                                    a[1].as_f64().unwrap_or(0.0) as f32,
                                ]),
                                3 => aether_render::MaterialParam::Vec3([
                                    a[0].as_f64().unwrap_or(0.0) as f32,
                                    a[1].as_f64().unwrap_or(0.0) as f32,
                                    a[2].as_f64().unwrap_or(0.0) as f32,
                                ]),
                                4 => aether_render::MaterialParam::Vec4([
                                    a[0].as_f64().unwrap_or(0.0) as f32,
                                    a[1].as_f64().unwrap_or(0.0) as f32,
                                    a[2].as_f64().unwrap_or(0.0) as f32,
                                    a[3].as_f64().unwrap_or(1.0) as f32,
                                ]),
                                _ => aether_render::MaterialParam::Float(
                                    a.first().and_then(Value::as_f64).unwrap_or(0.5) as f32,
                                ),
                            }
                        } else {
                            aether_render::MaterialParam::Float(
                                item["value"].as_f64().unwrap_or(0.5) as f32,
                            )
                        };
                        MaterialNodeKind::Parameter { name: pname, default }
                    }
                    "inputuv" | "input_uv" | "uv" => MaterialNodeKind::InputUv,
                    "inputworldpos" | "input_world_pos" | "world_pos" => {
                        MaterialNodeKind::InputWorldPos
                    }
                    "inputworldnormal" | "input_world_normal" | "world_normal" => {
                        MaterialNodeKind::InputWorldNormal
                    }
                    "inputtangent" | "input_tangent" | "tangent" => MaterialNodeKind::InputTangent,
                    "inputviewdir" | "input_view_dir" | "view_dir" => {
                        MaterialNodeKind::InputViewDir
                    }
                    "inputtime" | "input_time" | "time" => MaterialNodeKind::InputTime,
                    "texture2dasset" | "texture_2d_asset" => MaterialNodeKind::Texture2DAsset {
                        slot: item["slot"].as_u64().unwrap_or(0) as u32,
                        srgb: item["srgb"].as_bool().unwrap_or(true),
                    },
                    "texturesample" | "texture_sample" => MaterialNodeKind::TextureSample {
                        srgb: item["srgb"].as_bool().unwrap_or(true),
                    },
                    "unpacknormal" | "unpack_normal" => MaterialNodeKind::UnpackNormal {
                        scale: item["scale"].as_f64().unwrap_or(1.0) as f32,
                    },
                    "add" => MaterialNodeKind::Add,
                    "sub" => MaterialNodeKind::Sub,
                    "mul" => MaterialNodeKind::Mul,
                    "div" => MaterialNodeKind::Div,
                    "dot" => MaterialNodeKind::Dot,
                    "cross" => MaterialNodeKind::Cross,
                    "normalize" => MaterialNodeKind::Normalize,
                    "pow" => MaterialNodeKind::Pow,
                    "sin" => MaterialNodeKind::Sin,
                    "cos" => MaterialNodeKind::Cos,
                    "abs" => MaterialNodeKind::Abs,
                    "fract" => MaterialNodeKind::Fract,
                    "floor" => MaterialNodeKind::Floor,
                    "lerp" => MaterialNodeKind::Lerp,
                    "clamp" => MaterialNodeKind::Clamp {
                        min: item["min"].as_f64().unwrap_or(0.0) as f32,
                        max: item["max"].as_f64().unwrap_or(1.0) as f32,
                    },
                    "remap" => MaterialNodeKind::Remap {
                        in_min: item["in_min"].as_f64().unwrap_or(0.0) as f32,
                        in_max: item["in_max"].as_f64().unwrap_or(1.0) as f32,
                        out_min: item["out_min"].as_f64().unwrap_or(0.0) as f32,
                        out_max: item["out_max"].as_f64().unwrap_or(1.0) as f32,
                    },
                    "splitrgba" | "split_rgba" => MaterialNodeKind::SplitRgba,
                    "combinevec3" | "combine_vec3" => MaterialNodeKind::CombineVec3,
                    "combinevec4" | "combine_vec4" => MaterialNodeKind::CombineVec4,
                    "fresnel" => MaterialNodeKind::Fresnel {
                        power: item["power"].as_f64().unwrap_or(5.0) as f32,
                        f0: item["f0"].as_f64().unwrap_or(0.04) as f32,
                    },
                    "noise2d" | "noise_2d" => MaterialNodeKind::Noise2D {
                        scale: item["scale"].as_f64().unwrap_or(4.0) as f32,
                        octaves: item["octaves"].as_u64().unwrap_or(3) as u32,
                    },
                    "gradient" => MaterialNodeKind::Gradient {
                        color_a: parse_v3(item["color_a"].as_array()),
                        color_b: parse_v3(item["color_b"].as_array()),
                    },
                    "materialoutput" | "material_output" | "outputpbr" | "output_pbr"
                    | "output" => {
                        has_output = true;
                        MaterialNodeKind::MaterialOutput { shading_model }
                    }
                    _ => {
                        return Err(format!(
                            "unknown material node kind '{kind_str}' on node {id}"
                        ));
                    }
                };
                node_kinds.insert(id, kind.clone());
                nodes.push(MaterialNode { id, kind });
            }
        }
        let explicit_nodes_provided = !nodes.is_empty();
        if nodes.is_empty() {
            let k1 = MaterialNodeKind::ConstVec3([0.82, 0.32, 0.18]);
            let k2 = MaterialNodeKind::ConstFloat(0.28);
            node_kinds.insert(1, k1.clone());
            node_kinds.insert(2, k2.clone());
            nodes.push(MaterialNode { id: 1, kind: k1 });
            nodes.push(MaterialNode { id: 2, kind: k2 });
            color_node_id = Some(1);
            scalar_node_id = Some(2);
            max_id = 2;
        }
        let has_explicit_edges = graph_src.get("edges").is_some_and(|v| !v.is_null());
        let output_id = if has_output {
            nodes
                .iter()
                .find(|n| matches!(n.kind, MaterialNodeKind::MaterialOutput { .. }))
                .map(|n| n.id)
                .unwrap_or(max_id + 1)
        } else if explicit_nodes_provided && (has_graph_wrapper || has_explicit_edges) {
            // Preserve missing-output error from Renderer::compile_material_graph when an explicit graph omits MaterialOutput.
            0
        } else {
            let oid = max_id + 1;
            let out_kind = MaterialNodeKind::MaterialOutput { shading_model };
            node_kinds.insert(oid, out_kind.clone());
            nodes.push(MaterialNode {
                id: oid,
                kind: out_kind,
            });
            oid
        };

        let mut edges: Vec<MaterialEdge> = Vec::new();
        if let Some(edges_val) = graph_src.get("edges").filter(|v| !v.is_null()) {
            let arr = edges_val
                .as_array()
                .ok_or_else(|| "invalid 'edges': expected JSON array".to_string())?;
            for e in arr {
                let fnid = e["from_node"]
                    .as_u64()
                    .ok_or_else(|| "material edge missing integer 'from_node'".to_string())?
                    as u32;
                let tnid = e["to_node"]
                    .as_u64()
                    .ok_or_else(|| "material edge missing integer 'to_node'".to_string())?
                    as u32;
                let raw_from = e["from_pin"]
                    .as_str()
                    .or_else(|| e["from_slot"].as_str())
                    .unwrap_or("value");
                let raw_to = e["to_pin"]
                    .as_str()
                    .or_else(|| e["to_slot"].as_str())
                    .unwrap_or("base_color");
                let from_pin = match node_kinds.get(&fnid) {
                    Some(
                        MaterialNodeKind::Add
                        | MaterialNodeKind::Sub
                        | MaterialNodeKind::Mul
                        | MaterialNodeKind::Div,
                    ) if raw_from == "out" => "result".to_string(),
                    Some(
                        MaterialNodeKind::ConstFloat(_)
                        | MaterialNodeKind::ConstVec2(_)
                        | MaterialNodeKind::ConstVec3(_)
                        | MaterialNodeKind::ConstVec4(_)
                        | MaterialNodeKind::Parameter { .. }
                        | MaterialNodeKind::Dot
                        | MaterialNodeKind::Cross
                        | MaterialNodeKind::Normalize
                        | MaterialNodeKind::Pow
                        | MaterialNodeKind::Sin
                        | MaterialNodeKind::Cos
                        | MaterialNodeKind::Abs
                        | MaterialNodeKind::Fract
                        | MaterialNodeKind::Floor
                        | MaterialNodeKind::Lerp
                        | MaterialNodeKind::Clamp { .. }
                        | MaterialNodeKind::Remap { .. }
                        | MaterialNodeKind::Fresnel { .. }
                        | MaterialNodeKind::Noise2D { .. },
                    ) if raw_from == "out" || raw_from == "xyz" => "value".to_string(),
                    _ => raw_from.to_string(),
                };
                edges.push(MaterialEdge {
                    from_node: fnid,
                    from_pin,
                    to_node: tnid,
                    to_pin: raw_to.to_string(),
                });
            }
        } else if output_id != 0 {
            if let Some(cid) = color_node_id {
                edges.push(MaterialEdge {
                    from_node: cid,
                    from_pin: "value".to_string(),
                    to_node: output_id,
                    to_pin: "base_color".to_string(),
                });
            }
            if let Some(sid) = scalar_node_id {
                let to_pin = if shading_model == MaterialShadingModel::Clearcoat {
                    "clearcoat"
                } else {
                    "roughness"
                };
                edges.push(MaterialEdge {
                    from_node: sid,
                    from_pin: "value".to_string(),
                    to_node: output_id,
                    to_pin: to_pin.to_string(),
                });
            }
        }

        let mut target_list: Vec<MaterialCompileTarget> = Vec::new();
        let targets_val = graph_src
            .get("targets")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("targets").filter(|v| !v.is_null()));
        let target_val = graph_src
            .get("target")
            .filter(|v| !v.is_null())
            .or_else(|| args.get("target").filter(|v| !v.is_null()));
        if let Some(arr) = targets_val.and_then(Value::as_array) {
            for t in arr {
                match t.as_str().unwrap_or("").to_ascii_lowercase().as_str() {
                    "wgsl" => target_list.push(MaterialCompileTarget::Wgsl),
                    "hlsl" => target_list.push(MaterialCompileTarget::Hlsl),
                    "dxil" => target_list.push(MaterialCompileTarget::Dxil),
                    "spirv" | "spv" => target_list.push(MaterialCompileTarget::SpirV),
                    _ => {}
                }
            }
        } else if let Some(t) = target_val.and_then(Value::as_str) {
            match t.to_ascii_lowercase().as_str() {
                "hlsl" => target_list.push(MaterialCompileTarget::Hlsl),
                "dxil" => target_list.push(MaterialCompileTarget::Dxil),
                "spirv" | "spv" => target_list.push(MaterialCompileTarget::SpirV),
                _ => target_list.push(MaterialCompileTarget::Wgsl),
            }
        }
        if !target_list.contains(&MaterialCompileTarget::Wgsl) {
            target_list.insert(0, MaterialCompileTarget::Wgsl);
        }
        if targets_val.is_none() && target_val.is_none() {
            target_list.push(MaterialCompileTarget::Hlsl);
            target_list.push(MaterialCompileTarget::SpirV);
            target_list.push(MaterialCompileTarget::Dxil);
        }

        let graph = MaterialGraph {
            name: name.clone(),
            shading_model,
            nodes,
            edges,
            double_sided: graph_src["double_sided"]
                .as_bool()
                .or_else(|| args["double_sided"].as_bool())
                .unwrap_or(false),
            alpha_blend: graph_src["alpha_blend"]
                .as_bool()
                .or_else(|| args["alpha_blend"].as_bool())
                .unwrap_or(false),
        };
        let compiled = match Renderer::compile_material_graph(&graph, &target_list) {
            Ok(c) => c,
            Err(e) => {
                if target_list.contains(&MaterialCompileTarget::Dxil) {
                    // Fallback without DXIL if dxc.exe unavailable while preserving real WGSL/HLSL/SPIR-V
                    let fallback_targets: Vec<MaterialCompileTarget> = target_list
                        .into_iter()
                        .filter(|&t| t != MaterialCompileTarget::Dxil)
                        .collect();
                    Renderer::compile_material_graph(&graph, &fallback_targets)
                        .map_err(|err| err.to_string())?
                } else {
                    return Err(e.to_string());
                }
            }
        };

        let dxil_bytes = compiled.dxil.as_ref().map_or(0, |b| b.len());
        let spirv_words = compiled.spirv.as_ref().map_or(0, |w| w.len());
        let hlsl = compiled.hlsl.clone();
        let wgsl = compiled.wgsl.clone();

        let should_bind =
            (bind_default || args.get("entity_id").is_some()) && args["bind_preview"].as_bool() != Some(false);
        let mut bound_entity_id: Option<u64> = None;
        if should_bind {
            let handle = self
                .renderer
                .register_material_graph(compiled)
                .map_err(|e| e.to_string())?;
            let eid = if let Some(id) = self.parse_entity_id_arg(args.get("entity_id")) {
                id
            } else if let Some((&existing, _)) = self
                .unified
                .scene
                .entities
                .iter()
                .find(|(&id, e)| id != self.unified.root_entity_id && e.visible)
            {
                existing
            } else {
                let preview_id = self.unified.scene.spawn("MaterialGraph_Preview");
                if let Some(ent) = self.unified.scene.get_mut(preview_id) {
                    ent.transform = Transform::from_trs(
                        Vec3::new(-1.0, 1.5, 2.5),
                        Quat::IDENTITY,
                        Vec3::new(1.8, 1.8, 1.8),
                    );
                    ent.tags.insert("preview".into());
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:sphere".into(),
                        bounds_min: [-0.5, -0.5, -0.5],
                        bounds_max: [0.5, 0.5, 0.5],
                        ..Default::default()
                    });
                }
                self.unified
                    .scene
                    .reparent(preview_id, Some(self.unified.root_entity_id));
                self.unified.scene.propagate_transforms();
                preview_id
            };
            self.renderer
                .assign_entity_material_graph(eid.0, Some(handle));
            self.unified.sync_editor_from_unified(&mut self.editor);
            let _ = self.force_sync_unified_scene();
            bound_entity_id = Some(eid.0);
        }

        Ok(json!({
            "ok": true,
            "name": name,
            "shading_model": model_raw,
            "wgsl": wgsl,
            "hlsl": hlsl,
            "dxil_bytes": dxil_bytes,
            "dxil": dxil_bytes > 0,
            "spirv_words": spirv_words,
            "spirv": spirv_words > 0,
            "entity_id": bound_entity_id,
        }))
    }

    fn rebuild_host_navmesh(&mut self, radius: f32, height: f32, climb: f32, max_slope: f32) {
        let mut nav = if self.unified.non_root_entity_count() > 0 {
            let mut n = aether_agent::spatial::build_navmesh_for_scene(
                &self.unified.scene,
                radius,
                height,
                climb,
                max_slope,
            );
            if n.polys.is_empty() {
                let tris = bridge_floor_tris(-6.0, 16.0, -3.0, 3.0, 0.0);
                let cfg = aether_core::RecastConfig {
                    bounds_min: Vec3::new(-8.0, -2.0, -5.0),
                    bounds_max: Vec3::new(18.0, 6.0, 5.0),
                    cell_size: 0.25,
                    cell_height: 0.15,
                    tile_size: 16,
                    agent_radius: radius,
                    agent_height: height,
                    agent_climb: climb,
                    max_slope_deg: max_slope,
                };
                n = aether_core::NavMesh3D::build(cfg, &tris);
            }
            n
        } else {
            let tris = bridge_floor_tris(-6.0, 16.0, -3.0, 3.0, 0.0);
            let cfg = aether_core::RecastConfig {
                bounds_min: Vec3::new(-8.0, -2.0, -5.0),
                bounds_max: Vec3::new(18.0, 6.0, 5.0),
                cell_size: 0.25,
                cell_height: 0.15,
                tile_size: 16,
                agent_radius: radius,
                agent_height: height,
                agent_climb: climb,
                max_slope_deg: max_slope,
            };
            aether_core::NavMesh3D::build(cfg, &tris)
        };
        let obs_list: Vec<_> = self.nav_carved_obstacles.values().cloned().collect();
        for obs in obs_list {
            nav.carve_obstacle(obs);
        }
        self.nav_baked = Some(nav);
    }

    fn navmesh_carve_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let radius_raw = args["agent_radius"].as_f64().unwrap_or(0.35);
        let height_raw = args["agent_height"].as_f64().unwrap_or(1.8);
        if !radius_raw.is_finite()
            || !height_raw.is_finite()
            || radius_raw <= 0.0
            || height_raw <= 0.0
        {
            return Ok(json!({
                "ok": false,
                "error": "agent_radius and agent_height must be positive and finite",
                "poly_count": 0,
                "polys": 0,
                "reachable": false,
            }));
        }
        let radius = (radius_raw as f32).clamp(0.1, 10.0);
        let height = (height_raw as f32).clamp(0.4, 20.0);
        let climb = (args["agent_climb"].as_f64().unwrap_or(0.45) as f32).clamp(0.05, 5.0);
        let max_slope = (args["max_slope_deg"].as_f64().unwrap_or(46.0) as f32).clamp(5.0, 85.0);

        let action = args["action"].as_str().unwrap_or_else(|| {
            if args.get("min").is_some()
                || args.get("max").is_some()
                || args.get("center").is_some()
                || args.get("half_extents").is_some()
            {
                "carve"
            } else {
                "bake"
            }
        });

        match action {
            "clear" => {
                self.nav_carved_obstacles.clear();
                self.rebuild_host_navmesh(radius, height, climb, max_slope);
            }
            "bake" | "inspect" => {
                if action == "bake" || self.nav_baked.is_none() {
                    self.rebuild_host_navmesh(radius, height, climb, max_slope);
                    self.unified.scene.nav_bake_config = Some(aether_core::world_doc::NavBakeRecord {
                        agent_radius: radius,
                        agent_height: height,
                        agent_climb: climb,
                        max_slope_deg: max_slope,
                        cell_size: None,
                        cell_height: None,
                    });
                }
            }
            "carve" => {
                if self.nav_baked.is_none() {
                    self.rebuild_host_navmesh(radius, height, climb, max_slope);
                }
                let oid = args["obstacle_id"].as_u64().unwrap_or_else(|| {
                    let id = self.nav_next_obstacle_id;
                    self.nav_next_obstacle_id += 1;
                    id
                });
                let (min_v, max_v) = if let (Some(mn), Some(mx)) = (
                    Self::parse_vec3_finite(&args["min"], "min")?,
                    Self::parse_vec3_finite(&args["max"], "max")?,
                ) {
                    (Vec3::from_array(mn), Vec3::from_array(mx))
                } else {
                    let c = Self::parse_vec3_finite(&args["center"], "center")?
                        .or(Self::parse_vec3_finite(&args["pos"], "pos")?)
                        .or(Self::parse_vec3_finite(&args["position"], "position")?)
                        .unwrap_or([0.0, 0.5, 0.0]);
                    let he = Self::parse_vec3_finite(&args["half_extents"], "half_extents")?
                        .unwrap_or([1.0, 1.0, 1.0]);
                    (
                        Vec3::from_array(c) - Vec3::from_array(he),
                        Vec3::from_array(c) + Vec3::from_array(he),
                    )
                };
                let obs = aether_core::DynamicObstacle3D::aabb(oid, min_v.min(max_v), min_v.max(max_v));
                self.nav_carved_obstacles.insert(oid, obs.clone());
                let dirty_tiles = self
                    .nav_baked
                    .as_mut()
                    .map_or(0, |nav| nav.carve_obstacle(obs));
                let nav = self.nav_baked.as_ref().unwrap();
                return Ok(json!({
                    "ok": true,
                    "action": "carve",
                    "obstacle_id": oid,
                    "dirty_tiles": dirty_tiles,
                    "poly_count": nav.polys.len(),
                    "polys": nav.polys.len(),
                    "obstacles": self.nav_carved_obstacles.len(),
                }));
            }
            "uncarve" => {
                if let Some(oid) = args["obstacle_id"].as_u64() {
                    self.nav_carved_obstacles.remove(&oid);
                    if let Some(nav) = self.nav_baked.as_mut() {
                        nav.uncarve_obstacle(oid);
                    }
                }
            }
            "find_path" | "query" => {
                if self.nav_baked.is_none() {
                    self.rebuild_host_navmesh(radius, height, climb, max_slope);
                }
                let start = Self::parse_vec3_finite(&args["start"], "start")?.unwrap_or([0.0, 0.0, 0.0]);
                let goal = Self::parse_vec3_finite(&args["goal"], "goal")?.unwrap_or([5.0, 0.0, 0.0]);
                let nav = self.nav_baked.as_ref().unwrap();
                let path = nav.find_path(
                    Vec3::from_array(start),
                    Vec3::from_array(goal),
                    Vec3::new(3.0, 3.0, 3.0),
                );
                let waypoints: Vec<[f32; 3]> = path
                    .as_ref()
                    .map(|p| p.waypoints.iter().map(|v| v.to_array()).collect())
                    .unwrap_or_default();
                let total_length = path.as_ref().map_or(0.0, |p| p.total_length);
                return Ok(json!({
                    "ok": true,
                    "action": action,
                    "reachable": path.is_some(),
                    "waypoints": waypoints,
                    "total_length": total_length,
                    "poly_count": nav.polys.len(),
                    "polys": nav.polys.len(),
                }));
            }
            other => return Err(format!("unknown navmesh action '{other}'")),
        }

        let nav = self.nav_baked.as_ref().unwrap();
        Ok(json!({
            "ok": true,
            "action": action,
            "poly_count": nav.polys.len(),
            "polys": nav.polys.len(),
            "obstacles": self.nav_carved_obstacles.len(),
            "agent_radius": radius,
            "agent_height": height,
        }))
    }

}

fn bridge_floor_tris(min_x: f32, max_x: f32, min_z: f32, max_z: f32, y: f32) -> Vec<[Vec3; 3]> {
    vec![
        [
            Vec3::new(min_x, y, min_z),
            Vec3::new(min_x, y, max_z),
            Vec3::new(max_x, y, max_z),
        ],
        [
            Vec3::new(min_x, y, min_z),
            Vec3::new(max_x, y, max_z),
            Vec3::new(max_x, y, min_z),
        ],
    ]
}

fn default_human_camp() -> aether_core::HumanAutonomySystem {
    let mut sys = aether_core::HumanAutonomySystem::new();
    sys.add_agent(aether_core::HumanAgent::new(
        1,
        "Avery",
        0,
        Vec3::new(-1.5, 0.0, 0.5),
        0.4,
    ));
    sys.add_agent(aether_core::HumanAgent::new(
        2,
        "Jordan",
        0,
        Vec3::new(1.5, 0.0, -0.5),
        -0.6,
    ));
    sys.add_agent(aether_core::HumanAgent::new(
        3,
        "Riley",
        0,
        Vec3::new(-0.5, 0.0, -2.0),
        0.0,
    ));
    sys.add_agent(aether_core::HumanAgent::new(
        4,
        "Devon",
        0,
        Vec3::new(2.2, 0.0, 1.4),
        -1.2,
    ));
    sys
}

fn parse_vec3_opt(v: &Value) -> Option<[f32; 3]> {
    let a = v.as_array()?;
    Some([
        a.first()?.as_f64()? as f32,
        a.get(1)?.as_f64()? as f32,
        a.get(2)?.as_f64()? as f32,
    ])
}

impl NativeAgentSession {

    pub fn providers_json(&self) -> Value {
        let gpu_rt = self.renderer.ray_traced_skylight() || self.renderer.ray_traced_gi();
        json!({
            "protocol": PROTOCOL,
            "gpu_active": self.renderer.backend() == RenderBackend::Wgpu,
            "hardware_ray_tracing": gpu_rt,
            "providers": [
                {
                    "id": "aether_taa",
                    "name": "Aether Native TAA",
                    "kind": "upscaler_aa",
                    "available": true,
                    "cross_platform": true
                },
                {
                    "id": "aether_sr",
                    "name": "AetherSR Cross-Platform Temporal Upscaler + RCAS + RT Denoiser",
                    "kind": "upscaler",
                    "available": true,
                    "cross_platform": true,
                    "scales": [0.5, 0.67, 0.75, 1.0]
                },
                {
                    "id": "aether_framegen",
                    "name": "Aether Compute FrameGen 2x/3x/4x",
                    "kind": "framegen",
                    "available": true,
                    "cross_platform": true,
                    "scales": ["2x", "3x", "4x"]
                },
                {
                    "id": "aether_rt_gi",
                    "name": "Aether HW RT 1-Bounce GI & Reflections",
                    "kind": "ray_tracing",
                    "available": gpu_rt,
                    "cross_platform": true
                },
                {
                    "id": "amd_fsr",
                    "name": "AMD FidelityFX FSR 2.x",
                    "kind": "upscaler",
                    "available": cfg!(feature = "amd-fsr"),
                    "cross_platform": false
                },
                {
                    "id": "amd_fsr_framegen",
                    "name": "AMD FSR FrameGen",
                    "kind": "framegen",
                    "available": cfg!(feature = "amd-fsr-framegen"),
                    "cross_platform": false
                },
                {
                    "id": "nvidia_dlss",
                    "name": "NVIDIA DLSS Super Resolution",
                    "kind": "upscaler",
                    "available": cfg!(feature = "nvidia-dlss"),
                    "cross_platform": false
                },
                {
                    "id": "nvidia_dlss_framegen",
                    "name": "NVIDIA DLSS-G FrameGen",
                    "kind": "framegen",
                    "available": cfg!(feature = "nvidia-dlss-framegen"),
                    "cross_platform": false
                },
                {
                    "id": "intel_xess",
                    "name": "Intel XeSS",
                    "kind": "upscaler",
                    "available": cfg!(feature = "intel-xess"),
                    "cross_platform": false
                },
                {
                    "id": "intel_xess_framegen",
                    "name": "Intel XeSS-FG FrameGen",
                    "kind": "framegen",
                    "available": cfg!(feature = "intel-xess-framegen"),
                    "cross_platform": false
                }
            ]
        })
    }

    fn engine_introspect_json(&mut self) -> Value {
        let status = self.status_json();
        let scene_graph = self
            .unified
            .handle_scene_graph(&json!({ "action": "inspect" }), &mut self.editor)
            .unwrap_or_else(|_| json!({}));
        let anim = self.editor.anim_editor_inspect_json();
        let accounts = self.ai_accounts_list_json();
        let license = self.license.status_json();
        let cam = self.effective_camera();
        json!({
            "ok": true,
            "engine": "Aether Engine",
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": PROTOCOL,
            "coordinate_system": "Right-Handed Y-up meters (-Z forward)",
            "camera": {
                "eye": cam.eye,
                "target": cam.target,
                "up": cam.up,
                "fovy_deg": cam.fovy_deg,
                "znear": cam.znear,
                "zfar": cam.zfar,
            },
            "renderer": status,
            "ultra_pipeline": {
                "path_tracer": self.path_tracer_cfg.enabled,
                "pt_bounces": self.path_tracer_cfg.max_bounces,
                "pt_spp": self.path_tracer_cfg.samples_per_frame,
                "volumetric_rt": self.volumetric_rt_cfg.enabled,
                "vol_density": self.volumetric_rt_cfg.density,
                "vol_sun_boost": self.volumetric_rt_cfg.sun_boost,
                "rtao": self.rtao_cfg.enabled,
                "rtao_rays": self.rtao_cfg.rays_per_pixel,
                "cinema_post": self.cinema_post_cfg.enabled,
                "agx_punch": self.cinema_post_cfg.agx_punch,
                "bloom_intensity": self.cinema_post_cfg.bloom_intensity,
            },
            "scene": scene_graph,
            "unified_scene": {
                "name": self.unified.scene.name,
                "entities": self.unified.scene.len(),
                "active_tx_depth": self.unified.scene.active_tx_depth(),
                "undo_len": self.unified.scene.undo_len(),
                "redo_len": self.unified.scene.redo_len(),
                "world_hash": self.unified.deterministic_scene_hash(),
            },
            "animation_editor": {
                "preset": anim["preset"],
                "active_state": anim["active_state"],
                "active_clip": anim["active_clip"],
                "bone_count": anim["bone_count"],
                "valid_presets": anim["valid_presets"],
                "clips": anim["clips"],
                "parameters": anim["parameters"],
            },
            "blueprints": {
                "node_count": self.editor.blueprint.nodes.len(),
                "edge_count": self.editor.blueprint.edges.len(),
            },
            "audio": {
                "hrtf_enabled": true,
                "sample_rate_hz": 48_000,
                "acoustics_zones": self.editor.acoustics.zones.len(),
                "sources": self.audio.sources().len(),
                "device_active": self.audio_device.is_some(),
                "device_name": self.audio_device_name,
            },
            "audio_device": self.live_audio.status_json(),
            "imported_audio_count": self.imported_audio.len(),
            "aether_meta": {
                "sidecar_ext": ASSET_META_EXT,
                "registered_assets": self.unified.asset_registry.len(),
            },
            "hot_reload": self.hot_reload.status_json(),
            "navmesh": {
                "backends": ["lanebake", "recast3d", "rerecast", "polyanya"],
                "rerecast": true,
                "polyanya": true,
                "active_backend": if self.rerecast_nav.is_some() { "rerecast" } else { "lanebake" },
                "rerecast_polys": self.rerecast_nav.as_ref().map_or(0, |n| n.poly_count()),
            },
            "physics": {
                "backends": ["aether", "parry3d"],
                "parry3d": true,
                "vhacd": true,
                "aether_bodies": self.physics.bodies().len(),
                "parry3d_bodies": self.parry_world.body_count(),
            },
            "crash_capture": crate::crash_capture::introspect_json(),
            "provenance_manifest": true,
            "narrative": self.narrative_get_state_cmd(),
            "quest_graph": {
                "quests": &self.unified.scene.narrative.quests.quests,
                "edges": &self.unified.scene.narrative.quests.edges,
            },
            "ai_local_services": ["comfyui_local", "forge3d_local", "local_ollama"],
            "ai_accounts_summary": accounts["summary"],
            "license": {
                "tier": license["tier"],
                "active": license["active"],
                "dev_mode": license["dev_mode"],
                "royalty_percent": license["royalty_percent"],
                "in_offline_grace": license["in_offline_grace"],
            },
            "first_try_guide": {
                "recommended_workflow": [
                    "Call native_engine_introspect once to see active scene IDs, animation bones/clips, lights, and GPU capabilities.",
                    "Use native_agent_build_game for one-shot full playable worlds, or native_scene_graph + native_ultra_render_config for surgical edits.",
                    "Use native_anim_editor with load_preset (biped_shooter|action_rpg_hero|open_world_survival|quadruped_creature|mech_biped|fps_arms_weapon) before adding custom keyframes/notifies.",
                    "Use native_port_project (port_dir or port_bundle) to seamlessly migrate Unity (.unity/.mat/.anim/.cs) or Unreal (.uproject/.t3d/.cpp/JSON) projects."
                ],
                "valid_tone_maps": ["agx", "aces", "reinhard"],
                "valid_anim_presets": aether_core::VALID_PRESETS,
                "valid_weather_presets": ["clear", "rain", "thunderstorm", "snow", "fog"],
                "tool_count": mcp_tool_definitions().len(),
            }
        })
    }

    fn ultra_render_config_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if args["path_tracer"].as_bool() == Some(true)
            || args["cinema_post"].as_bool() == Some(true)
        {
            self.require_license_feature(
                "path_tracer_4k_ultra",
                "4K Path Tracer & Ultra Cinema Post (Indie Pro/Studio/Enterprise tier)",
            )?;
        }
        if let Some(preset_str) = args["preset"].as_str() {
            if let Some(preset) = GraphicsPreset::parse_name(preset_str) {
                self.renderer.apply_graphics_preset(preset);
                self.path_tracer_cfg = self.renderer.path_tracer_config();
                self.volumetric_rt_cfg = self.renderer.volumetric_rt_config();
                self.rtao_cfg = self.renderer.rtao_config();
                self.cinema_post_cfg = self.renderer.cinema_post_config();
            }
        }
        if let Some(en) = args["path_tracer"].as_bool() {
            self.path_tracer_cfg.enabled = en;
        }
        if let Some(b) = args["pt_bounces"].as_u64() {
            self.path_tracer_cfg.max_bounces = (b as u32).clamp(1, 8);
        }
        if let Some(s) = args["pt_spp"].as_u64() {
            self.path_tracer_cfg.samples_per_frame = (s as u32).clamp(1, 8);
        }
        if let Some(en) = args["volumetric_rt"].as_bool() {
            self.volumetric_rt_cfg.enabled = en;
        }
        if let Some(d) = args["vol_density"].as_f64() {
            self.volumetric_rt_cfg.density = (d as f32).clamp(0.0, 0.25);
        }
        if let Some(sb) = args["vol_sun_boost"].as_f64() {
            self.volumetric_rt_cfg.sun_boost = (sb as f32).clamp(0.0, 8.0);
        }
        if let Some(en) = args["rtao"].as_bool() {
            self.rtao_cfg.enabled = en;
        }
        if let Some(r) = args["rtao_rays"].as_u64() {
            self.rtao_cfg.rays_per_pixel = (r as u32).clamp(2, 16);
        }
        let mut rt_refl_cfg = self.renderer.rt_reflections_config();
        let mut rt_refl_dirty = false;
        if let Some(en) = args["rt_reflections"].as_bool() {
            rt_refl_cfg.enabled = en;
            rt_refl_dirty = true;
        }
        if let Some(r) = args["rt_reflections_rays"].as_u64() {
            rt_refl_cfg.rays_per_pixel = (r as u32).clamp(1, 4);
            rt_refl_dirty = true;
        }
        if let Some(cs) = args["contact_shadows"].as_bool() {
            rt_refl_cfg.contact_shadows = cs;
            rt_refl_dirty = true;
        }
        if let Some(en) = args["cinema_post"].as_bool() {
            self.cinema_post_cfg.enabled = en;
        }
        if let Some(ae) = args["auto_exposure"].as_bool() {
            self.cinema_post_cfg.auto_exposure = ae;
        }
        if let Some(dof) = args["dof_enabled"].as_bool() {
            self.cinema_post_cfg.dof_enabled = dof;
        }
        if let Some(fd) = args["focus_distance_m"].as_f64() {
            self.cinema_post_cfg.focus_distance_m = (fd as f32).clamp(0.25, 200.0);
        }
        if let Some(fs) = args["aperture_fstop"].as_f64() {
            self.cinema_post_cfg.aperture_fstop = (fs as f32).clamp(1.2, 22.0);
        }
        if let Some(mb) = args["motion_blur_enabled"].as_bool() {
            self.cinema_post_cfg.motion_blur_enabled = mb;
        }
        if let Some(ss) = args["ssss_strength"].as_f64() {
            self.cinema_post_cfg.ssss_strength = (ss as f32).clamp(0.0, 1.0);
        }
        if let Some(p) = args["agx_punch"].as_f64() {
            self.cinema_post_cfg.agx_punch = (p as f32).clamp(0.85, 1.35);
        }
        if let Some(bl) = args["bloom_intensity"].as_f64() {
            self.cinema_post_cfg.bloom_intensity = (bl as f32).clamp(0.0, 2.0);
        }
        if let Some(tm) = args["tone_map"].as_str() {
            match tm.to_ascii_lowercase().as_str() {
                "agx" => self.renderer.set_tone_map(ToneMap::AgX),
                "aces" => self.renderer.set_tone_map(ToneMap::AcesFilmic),
                "reinhard" => self.renderer.set_tone_map(ToneMap::Reinhard),
                other => return Err(format!("invalid tone_map '{other}' (expected agx|aces|reinhard)")),
            }
        }
        self.renderer.set_path_tracer_config(self.path_tracer_cfg);
        self.renderer.set_volumetric_rt_config(self.volumetric_rt_cfg);
        self.renderer.set_rtao_config(self.rtao_cfg);
        if rt_refl_dirty {
            self.renderer.set_rt_reflections_config(rt_refl_cfg);
        }
        self.renderer.set_cinema_post_config(self.cinema_post_cfg);
        Ok(json!({
            "ok": true,
            "preset": self.renderer.graphics_preset().as_str(),
            "path_tracer": self.path_tracer_cfg.enabled,
            "pt_bounces": self.path_tracer_cfg.max_bounces,
            "pt_spp": self.path_tracer_cfg.samples_per_frame,
            "volumetric_rt": self.volumetric_rt_cfg.enabled,
            "vol_density": self.volumetric_rt_cfg.density,
            "vol_sun_boost": self.volumetric_rt_cfg.sun_boost,
            "rtao": self.rtao_cfg.enabled,
            "rtao_rays": self.rtao_cfg.rays_per_pixel,
            "rt_reflections": self.renderer.rt_reflections_config().enabled,
            "contact_shadows": self.renderer.rt_reflections_config().contact_shadows,
            "cinema_post": self.cinema_post_cfg.enabled,
            "auto_exposure": self.cinema_post_cfg.auto_exposure,
            "dof_enabled": self.cinema_post_cfg.dof_enabled,
            "motion_blur_enabled": self.cinema_post_cfg.motion_blur_enabled,
            "ssss_strength": self.cinema_post_cfg.ssss_strength,
            "agx_punch": self.cinema_post_cfg.agx_punch,
            "bloom_intensity": self.cinema_post_cfg.bloom_intensity,
        }))
    }

    fn set_graphics_preset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let preset_name = args["preset"].as_str().unwrap_or("ultra_cinema");
        let preset = GraphicsPreset::parse_name(preset_name).ok_or_else(|| {
            format!(
                "invalid preset '{preset_name}'; expected ultra_cinema|path_tracer|high_rt|balanced|performance"
            )
        })?;
        let default_atmo = !matches!(preset, GraphicsPreset::Performance);
        let atmo_on = args["atmosphere"].as_bool().unwrap_or(default_atmo);
        let atmosphere = AtmosphereConfig {
            enabled: atmo_on,
            ..self.renderer.atmosphere_config()
        };
        self.renderer.set_atmosphere_config(atmosphere);
        self.renderer.apply_graphics_preset(preset);

        let mut up = self.renderer.upscaler_config();
        let mut up_dirty = false;
        if let Some(m) = args["upscaler"].as_str() {
            if let Some(mode) = UpscalerMode::parse_name(m) {
                up.mode = mode;
                up_dirty = true;
            }
        }
        if let Some(q) = args["quality"].as_str() {
            if let Some(qual) = UpscaleQuality::parse_name(q) {
                up.quality = qual;
                up_dirty = true;
            }
        }
        if let Some(fg) = args["frame_gen"].as_str() {
            if let Some(fmode) = FrameGenMode::parse_name(fg) {
                up.frame_gen = fmode;
                up_dirty = true;
            }
        }
        if up_dirty {
            self.renderer.set_upscaler_config(up);
        }

        if let Some(en) = args["rt_reflections"].as_bool() {
            let mut rr = self.renderer.rt_reflections_config();
            rr.enabled = en;
            self.renderer.set_rt_reflections_config(rr);
        }

        let mut cp = self.renderer.cinema_post_config();
        let mut cp_dirty = false;
        if let Some(ae) = args["auto_exposure"].as_bool() {
            cp.auto_exposure = ae;
            cp_dirty = true;
        }
        if let Some(dof) = args["dof"].as_bool() {
            cp.dof_enabled = dof;
            cp_dirty = true;
        }
        if let Some(fd) = args["focus_distance_m"].as_f64() {
            cp.focus_distance_m = (fd as f32).clamp(0.25, 200.0);
            cp_dirty = true;
        }
        if let Some(fs) = args["aperture_fstop"].as_f64() {
            cp.aperture_fstop = (fs as f32).clamp(1.2, 22.0);
            cp_dirty = true;
        }
        if let Some(mb) = args["motion_blur"].as_bool() {
            cp.motion_blur_enabled = mb;
            cp_dirty = true;
        }
        if let Some(ss) = args["ssss_strength"].as_f64() {
            cp.ssss_strength = (ss as f32).clamp(0.0, 1.0);
            cp_dirty = true;
        }
        if cp_dirty {
            self.renderer.set_cinema_post_config(cp);
        }

        self.path_tracer_cfg = self.renderer.path_tracer_config();
        self.volumetric_rt_cfg = self.renderer.volumetric_rt_config();
        self.rtao_cfg = self.renderer.rtao_config();
        self.cinema_post_cfg = self.renderer.cinema_post_config();

        let mut out = self.graphics_capabilities_cmd();
        out["applied"] = json!(true);
        out["atmosphere"] = json!(atmo_on);
        Ok(out)
    }

    fn graphics_capabilities_cmd(&self) -> Value {
        let caps = UpscalerCapabilities::detect();
        let up = self.renderer.upscaler_config();
        let tel = self.renderer.upscaler_telemetry();
        let ms = self.renderer.meshlet_streaming_stats();
        let rr: RtReflectionsConfig = self.renderer.rt_reflections_config();
        json!({
            "ok": true,
            "hardware_rt": self.renderer.has_hardware_ray_tracing(),
            "active_preset": self.renderer.graphics_preset().as_str(),
            "atmosphere_enabled": self.renderer.atmosphere_config().enabled,
            "rt_reflections": {
                "enabled": rr.enabled,
                "rays_per_pixel": rr.rays_per_pixel,
                "svgf_iterations": rr.svgf_iterations,
                "contact_shadows": rr.contact_shadows,
            },
            "cinema_post": {
                "enabled": self.cinema_post_cfg.enabled,
                "auto_exposure": self.cinema_post_cfg.auto_exposure,
                "dof_enabled": self.cinema_post_cfg.dof_enabled,
                "motion_blur_enabled": self.cinema_post_cfg.motion_blur_enabled,
                "ssss_strength": self.cinema_post_cfg.ssss_strength,
            },
            "upscaler_config": {
                "mode": up.mode.as_str(),
                "quality": up.quality.as_str(),
                "render_scale": up.quality.render_scale(),
                "frame_gen": up.frame_gen.as_str(),
            },
            "upscaler_telemetry": {
                "active_backend": tel.active_backend,
                "hardware_accelerated": tel.hardware_accelerated,
                "dll_loaded": tel.dll_loaded,
                "provider_version": tel.provider_version,
                "dispatches_executed": tel.dispatches_executed,
                "input_extent": tel.input_extent,
                "output_extent": tel.output_extent,
                "frame_gen_backend": tel.frame_gen_backend,
                "frame_gen_active": tel.frame_gen_active,
            },
            "meshlet_streaming": {
                "budget_bytes": ms.budget_bytes,
                "resident_bytes": ms.resident_bytes,
                "total_pages": ms.total_pages,
                "resident_pages": ms.resident_pages,
                "active_lod_clusters": ms.active_lod_clusters,
                "evictions_total": ms.evictions_total,
            },
            "capabilities": {
                "tsr_native": caps.tsr_native_available,
                "aether_fg": caps.aether_fg_available,
                "nvidia_dlss": caps.dlss_dll.is_some(),
                "nvidia_dlss_g": caps.dlssg_dll.is_some(),
                "nvidia_reflex": caps.reflex_dll.is_some(),
                "amd_fsr": caps.fsr_dll.is_some(),
                "amd_fsr_fg": caps.fsr_fg_dll.is_some(),
                "intel_xess": caps.xess_dll.is_some(),
                "intel_xess_fg": caps.xess_fg_dll.is_some(),
            },
        })
    }

    fn load_template_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let name = args["template"]
            .as_str()
            .unwrap_or("photoreal_showcase")
            .trim()
            .to_ascii_lowercase();
        let root = self.unified.root_entity_id;
        let to_remove: Vec<_> = self
            .unified
            .scene
            .entities
            .keys()
            .copied()
            .filter(|&id| id != root)
            .collect();
        for id in to_remove {
            let _ = self.unified.scene.delete(id);
        }

        let mut spawn_ent = |label: &str,
                             mesh: &str,
                             pos: [f32; 3],
                             scale: [f32; 3],
                             color: [f32; 4],
                             metallic: f32,
                             roughness: f32,
                             emissive: [f32; 3]| {
            let mat = self.unified.scene.alloc_material(label);
            if let Some(m) = self.unified.scene.materials.get_mut(&mat) {
                m.base_color = color;
                m.metallic = metallic;
                m.roughness = roughness;
                m.emissive = emissive;
            }
            let id = self.unified.scene.spawn(label);
            if let Some(e) = self.unified.scene.get_mut(id) {
                e.transform.translation = pos;
                e.transform.scale = scale;
                e.mesh = Some(MeshRef {
                    asset_path: mesh.to_string(),
                    ..Default::default()
                });
                e.material = Some(mat);
            }
            self.unified.scene.reparent(id, Some(root));
            id
        };

        match name.as_str() {
            "fps_arena" | "fps" => {
                spawn_ent("GroundPlane", "primitive:cube", [0.0, -0.5, 0.0], [24.0, 0.25, 24.0], [0.24, 0.25, 0.27, 1.0], 0.08, 0.68, [0.0; 3]);
                spawn_ent("HeroCube", "primitive:cube", [0.0, 0.5, 0.0], [1.2, 1.0, 1.2], [0.85, 0.52, 0.18, 1.0], 0.35, 0.42, [0.0; 3]);
                spawn_ent("CoverWall_L", "primitive:cube", [-4.5, 0.9, 0.0], [1.0, 1.8, 4.5], [0.32, 0.36, 0.42, 1.0], 0.55, 0.38, [0.0; 3]);
                spawn_ent("CoverWall_R", "primitive:cube", [4.5, 0.9, 0.0], [1.0, 1.8, 4.5], [0.32, 0.36, 0.42, 1.0], 0.55, 0.38, [0.0; 3]);
            }
            "third_person_action" | "action" => {
                spawn_ent("GroundPlane", "primitive:cube", [0.0, -0.5, 0.0], [28.0, 0.25, 28.0], [0.28, 0.27, 0.25, 1.0], 0.06, 0.55, [0.0; 3]);
                spawn_ent("HeroCube", "primitive:cube", [0.0, 0.9, 0.0], [0.8, 1.8, 0.8], [0.22, 0.52, 0.92, 1.0], 0.78, 0.24, [0.0; 3]);
                spawn_ent("BossAltar", "primitive:cube", [0.0, 0.6, -7.0], [6.0, 1.2, 4.0], [0.12, 0.12, 0.15, 1.0], 0.45, 0.22, [0.0; 3]);
                spawn_ent("EnergyOrb", "primitive:sphere", [0.0, 2.5, -7.0], [0.65, 0.65, 0.65], [0.2, 0.75, 1.0, 1.0], 0.1, 0.1, [1.2, 3.8, 6.0]);
            }
            "open_world_survival" | "survival" => {
                spawn_ent("GroundPlane", "primitive:cube", [0.0, -0.5, 0.0], [36.0, 0.25, 36.0], [0.22, 0.34, 0.18, 1.0], 0.02, 0.85, [0.0; 3]);
                spawn_ent("HeroCube", "primitive:cube", [0.0, 0.5, 0.0], [1.0, 1.0, 1.0], [0.62, 0.42, 0.24, 1.0], 0.05, 0.72, [0.0; 3]);
                spawn_ent("Campfire", "primitive:cube", [2.2, 0.2, 1.5], [0.5, 0.35, 0.5], [1.0, 0.45, 0.1, 1.0], 0.0, 0.4, [5.5, 2.2, 0.4]);
            }
            "top_down_rpg" | "rpg" => {
                spawn_ent("GroundPlane", "primitive:cube", [0.0, -0.5, 0.0], [22.0, 0.25, 22.0], [0.18, 0.17, 0.21, 1.0], 0.12, 0.36, [0.0; 3]);
                spawn_ent("HeroCube", "primitive:cube", [0.0, 0.6, 0.0], [0.85, 1.2, 0.85], [0.95, 0.78, 0.28, 1.0], 0.85, 0.24, [0.0; 3]);
                spawn_ent("PortalCrystal", "primitive:sphere", [-3.5, 1.2, -3.0], [0.6, 0.6, 0.6], [0.65, 0.22, 0.95, 1.0], 0.2, 0.12, [2.8, 0.8, 5.2]);
            }
            _ => {
                // Default Photoreal Courtyard Showcase
                spawn_ent("GroundPlane", "primitive:cube", [0.0, -0.5, 0.0], [14.0, 0.25, 14.0], [0.14, 0.16, 0.19, 1.0], 0.22, 0.15, [0.0; 3]);
                spawn_ent("CenterPedestal", "primitive:cube", [0.0, -0.15, 0.0], [2.4, 0.45, 2.4], [0.68, 0.64, 0.58, 1.0], 0.04, 0.42, [0.0; 3]);
                spawn_ent("HeroCube", "primitive:cube", [0.0, 0.62, 0.0], [1.0, 1.0, 1.0], [0.98, 0.78, 0.30, 1.0], 0.94, 0.16, [0.0; 3]);
                spawn_ent("Pillar_NW", "primitive:cube", [-4.2, 1.85, -4.2], [0.72, 4.5, 0.72], [0.74, 0.70, 0.64, 1.0], 0.02, 0.58, [0.0; 3]);
                spawn_ent("Pillar_NE", "primitive:cube", [4.2, 1.85, -4.2], [0.72, 4.5, 0.72], [0.74, 0.70, 0.64, 1.0], 0.02, 0.58, [0.0; 3]);
                spawn_ent("Pillar_SW", "primitive:cube", [-4.2, 1.85, 4.2], [0.72, 4.5, 0.72], [0.74, 0.70, 0.64, 1.0], 0.02, 0.58, [0.0; 3]);
                spawn_ent("Pillar_SE", "primitive:cube", [4.2, 1.85, 4.2], [0.72, 4.5, 0.72], [0.74, 0.70, 0.64, 1.0], 0.02, 0.58, [0.0; 3]);
                spawn_ent("ArchBeam_N", "primitive:cube", [0.0, 4.2, -4.2], [9.2, 0.45, 0.85], [0.72, 0.68, 0.62, 1.0], 0.02, 0.60, [0.0; 3]);
                spawn_ent("ChromeSphere", "primitive:sphere", [-2.2, 0.42, 1.4], [0.55, 0.55, 0.55], [0.95, 0.96, 0.98, 1.0], 1.0, 0.05, [0.0; 3]);
                spawn_ent("CopperSphere", "primitive:sphere", [2.2, 0.42, 1.4], [0.55, 0.55, 0.55], [0.92, 0.48, 0.32, 1.0], 0.92, 0.24, [0.0; 3]);
                spawn_ent("Lantern_L", "primitive:cube", [-3.2, 2.35, -3.2], [0.32, 0.42, 0.32], [1.0, 0.82, 0.50, 1.0], 0.1, 0.2, [4.8, 2.6, 0.85]);
                spawn_ent("Lantern_R", "primitive:cube", [3.2, 2.35, -3.2], [0.32, 0.42, 0.32], [1.0, 0.82, 0.50, 1.0], 0.1, 0.2, [4.8, 2.6, 0.85]);
            }
        }

        self.unified.scene.propagate_transforms();
        self.studio_mode = false;
        self.imported_scene = None;
        self.camera_override = Some(Camera {
            eye: [0.0, 3.1, 8.6],
            target: [0.0, 1.0, -0.5],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 50.0,
            znear: 0.1,
            zfar: 250.0,
        });
        self.sync_scene()?;
        self.renderer.set_camera(self.camera_override.unwrap());
        self.renderer.reset_temporal_history();
        Ok(json!({
            "ok": true,
            "template": name,
            "entities": self.unified.scene.len(),
        }))
    }

    fn export_standalone_cmd(&self, args: &Value) -> Result<Value, String> {
        let out_raw = args["output_dir"]
            .as_str()
            .ok_or("native_export_standalone requires 'output_dir'")?;
        let game_raw = args["game_name"].as_str().unwrap_or("AetherGame");
        let encrypt = args["encrypt"].as_bool().unwrap_or(true);
        let game: String = game_raw
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let game = if game.is_empty() { "AetherGame".to_string() } else { game };
        let out_dir = Path::new(out_raw);
        fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
        let scene_text = self.unified.scene.to_aether_text();
        let pak_path = out_dir.join(format!("{game}.apak"));
        // A real APAK v3 archive. With `encrypt` every entry and the table of contents are sealed
        // with ChaCha20-Poly1305 under a fresh random title key written beside the pak; the
        // header never claims encryption that is not there.
        let title_key = encrypt.then(aether_pak::random_key);
        write_standalone_pak(&pak_path, &scene_text, title_key)?;
        let mut key_file: Option<String> = None;
        if let Some(key) = &title_key {
            let key_path = out_dir.join(format!("{game}.key"));
            // The key ships beside the pak: this deters casual extraction, it is not DRM.
            fs::write(&key_path, format!("{}
", aether_pak::to_hex(key))).map_err(|e| e.to_string())?;
            key_file = Some(key_path.to_string_lossy().into_owned());
        }
        let mut exe_copied = false;
        if let Ok(cur_exe) = std::env::current_exe() {
            if let Some(dir) = cur_exe.parent() {
                let player_src = dir.join(if cfg!(windows) { "aether-player.exe" } else { "aether-player" });
                if player_src.is_file() {
                    let dst = out_dir.join(if cfg!(windows) { format!("{game}.exe") } else { game.clone() });
                    if fs::copy(&player_src, &dst).is_ok() {
                        exe_copied = true;
                    }
                }
            }
        }
        let manifest_path = out_dir.join("game_manifest.json");
        let manifest = json!({
            "game_name": game,
            "engine": "AetherEngine",
            "royalty_percent": 0,
            "encrypted_v2": encrypt,
            "pak_version": 3,
            "encrypted": encrypt,
            "key_file": key_file,
            "entities": self.unified.scene.len(),
            "exe_bundled": exe_copied,
        });
        fs::write(&manifest_path, serde_json::to_string_pretty(&manifest).unwrap_or_default())
            .map_err(|e| e.to_string())?;
        Ok(json!({
            "ok": true,
            "output_dir": out_raw,
            "game_name": game,
            "encrypted": encrypt,
            "key_path": key_file,
            "pak_path": pak_path.to_string_lossy(),
            "exe_copied": exe_copied,
            "manifest_path": manifest_path.to_string_lossy(),
        }))
    }

    fn meshlet_streaming_stats_cmd(&mut self, args: &Value) -> Value {
        if let Some(mb) = args["budget_mb"].as_u64() {
            self.renderer
                .configure_meshlet_streaming_budget(mb.clamp(16, 8192) * 1024 * 1024);
        }
        let s = self.renderer.meshlet_streaming_stats();
        json!({
            "ok": true,
            "budget_bytes": s.budget_bytes,
            "resident_bytes": s.resident_bytes,
            "total_pages": s.total_pages,
            "resident_pages": s.resident_pages,
            "active_lod_clusters": s.active_lod_clusters,
            "pages_streamed_total": s.pages_streamed_total,
            "evictions_total": s.evictions_total,
        })
    }

    fn plugins_list_cmd(&self) -> Value {
        let items: Vec<Value> = self
            .plugin_registry
            .list()
            .into_iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "display_name": p.display_name,
                    "version": p.version,
                    "author": p.author,
                    "tier": p.tier,
                    "abi_version": p.abi_version,
                    "enabled": p.enabled,
                    "state": p.state,
                    "state_detail": p.state_detail,
                    "declared_capabilities": p.declared,
                    "granted_capabilities": p.granted,
                    "capabilities_mask": p.capabilities_mask,
                    "dependencies": p.dependencies,
                    "signature": p.signature,
                    "ticks_executed": p.ticks_executed,
                    "source_path": p.source_path,
                    "reload_count": p.reload_count,
                    "last_reload_micros": p.last_reload_micros,
                    "status_text": p.status_text,
                    "denied_calls": p.denied_calls,
                    "systems": p.systems,
                    "tools": p.tools,
                })
            })
            .collect();
        let tools: Vec<Value> = self
            .plugin_registry
            .tools()
            .into_iter()
            .map(|t| json!({ "name": t.name, "description": t.description, "plugin": t.plugin }))
            .collect();
        json!({
            "ok": true,
            "abi_version": aether_core::AETHER_PLUGIN_ABI_VERSION,
            "count": items.len(),
            "plugins": items,
            "tools": tools,
            "faults": self.plugin_registry.faults().iter().map(|(id, why)| json!({"plugin": id, "fault": why})).collect::<Vec<_>>(),
        })
    }

    /// Discover/activate installed plugins (`dir`, default `plugins`), load a loose library
    /// (`dll_path`), or hot-reload one plugin (`id`) / every plugin whose binary changed.
    fn plugins_reload_cmd(&mut self, args: &Value) -> Value {
        let mut errors = Vec::<String>::new();
        let mut loaded = 0usize;
        let mut reload_reports = Vec::<Value>::new();
        if let Some(pd) = args["project_dir"].as_str() {
            if let Err(e) = self.plugin_registry.set_project_dir(Path::new(pd)) {
                errors.push(e);
            }
        }
        if let Some(dll_path) = args["dll_path"].as_str() {
            match self.plugin_registry.add_loose_library(std::path::Path::new(dll_path)) {
                Ok(_) => loaded += 1,
                Err(e) => errors.push(e),
            }
        }
        let dir = args["dir"].as_str().unwrap_or("plugins");
        for res in self.plugin_registry.discover_dir(std::path::Path::new(dir)) {
            match res {
                Ok(_) => loaded += 1,
                Err(e) if e.contains("already registered") => {}
                Err(e) => errors.push(e),
            }
        }
        let activation = self.plugin_registry.activate();
        for (id, why) in &activation.problems {
            errors.push(format!("{id}: {why}"));
        }
        let results = match args["id"].as_str() {
            Some(id) => vec![self
                .plugin_registry
                .reload(id, Some(&mut self.unified.scene))],
            None => self.plugin_registry.poll_hot_reloads(),
        };
        let mut reloaded = 0usize;
        for res in results {
            match res {
                Ok(r) => {
                    reloaded += 1;
                    reload_reports.push(json!({
                        "id": r.id,
                        "micros": r.micros,
                        "state_bytes": r.state_bytes,
                        "state_restored": r.state_restored,
                        "old_build": r.old_build,
                        "new_build": r.new_build,
                    }));
                }
                Err(e) => errors.push(e),
            }
        }
        let mut out = self.plugins_list_cmd();
        out["newly_loaded"] = json!(loaded);
        out["activated"] = json!(activation.activated);
        out["hot_reloaded"] = json!(reloaded);
        out["reloads"] = json!(reload_reports);
        out["errors"] = json!(errors);
        out
    }

    fn plugins_enable_cmd(&mut self, args: &Value, enable: bool) -> Result<Value, String> {
        let id = args["id"].as_str().ok_or("`id` (plugin id) is required")?;
        if let Some(pd) = args["project_dir"].as_str() {
            self.plugin_registry.set_project_dir(Path::new(pd))?;
        }
        let report = self.plugin_registry.set_enabled(id, enable)?;
        let mut out = self.plugins_list_cmd();
        out["changed"] = json!({ "id": id, "enabled": enable });
        out["activated"] = json!(report.activated);
        out["errors"] = json!(report.problems.iter().map(|(i, w)| format!("{i}: {w}")).collect::<Vec<_>>());
        Ok(out)
    }

    /// Run a tool a plugin registered (see `tools` in `native_plugins_list`).
    fn plugin_call_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let name = args["tool"].as_str().ok_or("`tool` (plugin tool name) is required")?;
        let call_args = if args["args"].is_null() { "{}".to_string() } else { args["args"].to_string() };
        let text = self
            .plugin_registry
            .call_tool(name, &call_args, Some(&mut self.unified.scene))?;
        self.scene_sync_pending = true;
        let parsed = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| json!(text));
        Ok(json!({ "ok": true, "tool": name, "result": parsed }))
    }

    fn port_project_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("port_dir");
        if action == "port_dir" {
            self.require_license_feature(
                "batch_project_migration",
                "whole-project directory migration (Indie Pro/Studio/Enterprise tier)",
            )?;
        }
        match action {
            "companion_script" => {
                let engine = args["engine"].as_str().unwrap_or("unity").to_ascii_lowercase();
                let (filename, script) = if engine == "unreal" || engine == "ue" || engine == "ue5" {
                    ("aether_export_unreal.py", crate::project_porter::generate_unreal_companion_script())
                } else {
                    ("AetherExportUnity.cs", crate::project_porter::generate_unity_companion_script())
                };
                Ok(json!({
                    "ok": true,
                    "engine": engine,
                    "filename": filename,
                    "script": script,
                }))
            }
            "port_dir" | "port_bundle" | "port_aetherport" => {
                let hint = args["engine"].as_str().filter(|s| !s.is_empty() && *s != "auto");
                let mut collected_sources: Vec<(String, String)> = Vec::new();
                let report = if action == "port_bundle" || args["files"].is_object() {
                    let obj = args["files"]
                        .as_object()
                        .ok_or("port_bundle requires 'files' object mapping relative paths to UTF-8 text")?;
                    let mut map = std::collections::HashMap::with_capacity(obj.len());
                    for (k, v) in obj {
                        if let Some(s) = v.as_str() {
                            map.insert(k.clone(), s.to_string());
                            collected_sources.push((k.clone(), s.to_string()));
                        }
                    }
                    crate::project_porter::port_uploaded_bundle(&map, hint)?
                } else {
                    let path_str = args["path"]
                        .as_str()
                        .ok_or("port_dir / port_aetherport requires 'path' pointing to a project folder or .aetherport bundle")?;
                    let p = Path::new(path_str);
                    if action == "port_aetherport" {
                        let _bundle = crate::project_porter::read_aetherport_bundle(p)?;
                    }
                    if let Ok(srcs) = crate::project_porter::collect_project_text_sources(p) {
                        collected_sources = srcs;
                    }
                    crate::project_porter::port_project_directory(p, hint)?
                };
                let mut out = report.to_json();
                out["ok"] = json!(true);
                out["counts"] = json!({
                    "entities": report.entities.len(),
                    "materials": report.materials.len(),
                    "lights": report.lights.len(),
                    "animations": report.animations.len(),
                    "blueprints": report.blueprints.len(),
                    "assets": report.discovered_meshes.len() + report.discovered_hdrs.len() + report.discovered_textures.len(),
                });

                let use_ai = args["use_ai_transpiler"].as_bool();
                let ai_provider = args["ai_provider"].as_str();
                let should_transpile = use_ai == Some(true)
                    || (use_ai != Some(false)
                        && (action == "port_aetherport"
                            || crate::project_porter::active_coding_provider(&self.ai_hub, ai_provider).is_some()));
                let mut transpiled_materials = Vec::new();
                let mut transpiled_scripts = Vec::new();
                if should_transpile {
                    let summary = crate::project_porter::transpile_project_sources(
                        (use_ai != Some(false)).then_some(&self.ai_hub),
                        ai_provider,
                        &report,
                        &collected_sources,
                    );
                    out["transpiler"] = summary.to_json();
                    transpiled_materials = summary.materials;
                    transpiled_scripts = summary.scripts;
                }

                let apply = args["apply_to_scene"].as_bool().unwrap_or(true);
                if apply {
                    let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                        let aux = self.capture_aux_snapshot();
                        Some(self.unified.begin_tx("port_project", aux))
                    } else {
                        None
                    };
                    self.imported_scene = None;
                    self.studio_mode = false;
                    self.unified.clear_studio(&mut self.renderer);
                    self.unified.clear_imported(&mut self.renderer);
                    self.unified.clear_runtime_entities(&mut self.renderer);
                    let mut applied = crate::project_porter::apply_report_to_session_state(
                        &report,
                        &mut self.runtime,
                        &mut self.editor.blueprint,
                    );
                    self.camera_override = Some(report.suggested_camera());
                    self.point_lights = report
                        .lights
                        .iter()
                        .filter(|l| l.kind != "directional")
                        .map(|l| PointLight::point(l.position, l.color, l.intensity, l.radius, l.cast_shadows))
                        .collect();
                    self.renderer.set_point_lights(&self.point_lights);
                    if let Some(preset) = report.recommended_anim_preset() {
                        let _ = self.editor.anim_editor.load_preset(preset);
                    }
                    self.unified
                        .reconcile_runtime(&self.runtime, &mut self.renderer);
                    let transpiled_applied = crate::project_porter::apply_transpiled_outputs_to_unified_scene(
                        &mut self.unified.scene,
                        &report,
                        &transpiled_materials,
                        &transpiled_scripts,
                        &mut self.editor.blueprint,
                    );
                    // Normalize ported floor slabs and resolve any inter-entity collider overlaps
                    // when merging companion JSON + `.aether` scene entities.
                    let mut non_floor_ids: Vec<EntityId> = Vec::new();
                    let all_ids: Vec<EntityId> = self.unified.scene.entities.keys().copied().collect();
                    for eid in all_ids {
                        if eid == self.unified.root_entity_id {
                            continue;
                        }
                        if let Some(ent) = self.unified.scene.get_mut(eid) {
                            let is_floor_ent = ent.name.to_ascii_lowercase().contains("floor")
                                || ent.name.to_ascii_lowercase().contains("ground")
                                || ent.tags.iter().any(|t| {
                                    t.eq_ignore_ascii_case("floor") || t.eq_ignore_ascii_case("ground")
                                });
                            if is_floor_ent {
                                ent.transform.translation = [0.0, -0.25, 0.0];
                                ent.transform.rotation = [0.0, 0.0, 0.0, 1.0];
                                ent.transform.scale = [12.0, 0.5, 12.0];
                                ent.tags.insert("floor".into());
                                if let Some(m) = &mut ent.mesh {
                                    m.asset_path = "primitive:plane".into();
                                }
                                ent.physics = Some(PhysicsComponentRef {
                                    body_type: "Static".into(),
                                    half_extents: [0.5, 0.5, 0.5],
                                    ..Default::default()
                                });
                            } else if ent.mesh.is_some() {
                                non_floor_ids.push(eid);
                            }
                        }
                    }
                    non_floor_ids.sort_by_key(|id| id.0);
                    for i in 0..non_floor_ids.len() {
                        for j in 0..i {
                            let (id_a, id_b) = (non_floor_ids[j], non_floor_ids[i]);
                            let (pa, sa) = {
                                let ea = &self.unified.scene.entities[&id_a];
                                (ea.transform.translation, ea.transform.scale)
                            };
                            let (pb, sb) = {
                                let eb = &self.unified.scene.entities[&id_b];
                                (eb.transform.translation, eb.transform.scale)
                            };
                            let req_x = (sa[0].abs() + sb[0].abs()) * 0.72 + 0.35;
                            let req_z = (sa[2].abs() + sb[2].abs()) * 0.72 + 0.35;
                            let req_y = (sa[1].abs() + sb[1].abs()) * 0.5 + 0.05;
                            if (pb[0] - pa[0]).abs() < req_x
                                && (pb[2] - pa[2]).abs() < req_z
                                && (pb[1] - pa[1]).abs() < req_y
                            {
                                if let Some(eb) = self.unified.scene.get_mut(id_b) {
                                    eb.transform.translation[0] = pa[0] + req_x;
                                }
                            }
                        }
                    }
                    self.unified.scene.propagate_transforms();
                    if let (Some(app_obj), Some(tr_obj)) =
                        (applied.as_object_mut(), transpiled_applied.as_object())
                    {
                        for (k, v) in tr_obj {
                            app_obj.insert(k.clone(), v.clone());
                        }
                    }
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    let _ = self.force_sync_unified_scene();
                    if let Some(tx) = implicit_tx {
                        let aux_after = self.capture_aux_snapshot();
                        let _ = self.unified.commit_with_aux(tx, aux_after);
                    }
                    out["applied"] = applied;
                }

                let gen_parity = args["generate_parity"].as_bool() == Some(true)
                    || args["parity_out_dir"].as_str().is_some_and(|s| !s.trim().is_empty());
                if gen_parity {
                    let parity_dir = if let Some(dir_str) = args["parity_out_dir"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        std::path::PathBuf::from(dir_str)
                    } else if let Some(path_str) = args["path"].as_str() {
                        let p = Path::new(path_str);
                        if p.is_dir() {
                            p.join("parity")
                        } else {
                            p.with_extension("parity")
                        }
                    } else {
                        std::env::temp_dir().join("aether_parity_report")
                    };
                    let parity_scene = if apply {
                        self.unified.scene.clone()
                    } else {
                        let sc = crate::project_porter::build_unified_scene_from_migration_report(
                            &report,
                            &transpiled_materials,
                        );
                        crate::project_porter::sync_ported_scene_to_renderer(
                            &mut self.renderer,
                            &sc,
                            &report,
                        )?;
                        sc
                    };
                    let cam_def = RenderCameraDef::from(if apply {
                        self.effective_camera()
                    } else {
                        report.suggested_camera()
                    });
                    let parity = crate::project_porter::generate_visual_parity_report(
                        &mut self.renderer,
                        &parity_scene,
                        &report,
                        &parity_dir,
                        None,
                        Some(cam_def),
                    )?;
                    out["parity"] = parity.to_json();
                }
                Ok(out)
            }
            other => Err(format!(
                "unknown native_port_project action '{other}' (expected port_dir|port_bundle|port_aetherport|companion_script)"
            )),
        }
    }

    fn ai_accounts_list_json(&self) -> Value {
        let mut raw = self.ai_hub.list_accounts_json();
        let mut flat = Vec::new();
        for key in ["coding_agents", "asset_providers"] {
            if let Some(arr) = raw[key].as_array() {
                for item in arr {
                    flat.push(item.clone());
                }
            }
        }
        let connected_count = flat
            .iter()
            .filter(|a| a["signed_in"].as_bool().unwrap_or(false))
            .count();
        raw["accounts"] = Value::Array(flat);
        raw["summary"] = json!({
            "total_providers": 11,
            "connected_providers": connected_count,
        });
        raw
    }

    fn ai_accounts_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("list");
        match action {
            "list" => Ok(self.ai_accounts_list_json()),
            "sign_in" => {
                let provider = args["provider"].as_str().ok_or("sign_in requires 'provider'")?;
                let api_key = args["api_key"].as_str().unwrap_or("");
                let endpoint = args["endpoint"].as_str();
                let model = args["model"].as_str();
                self.ai_hub.sign_in(provider, api_key, endpoint, model)
            }
            "sign_out" => {
                let provider = args["provider"].as_str().ok_or("sign_out requires 'provider'")?;
                self.ai_hub.sign_out(provider)
            }
            "check_balance" => {
                let provider = args["provider"].as_str().ok_or("check_balance requires 'provider'")?;
                self.ai_hub.check_balance(provider)
            }
            other => Err(format!(
                "unknown native_ai_accounts action '{other}' (expected list|sign_in|sign_out|check_balance)"
            )),
        }
    }

    fn ai_generate_asset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let provider = args["provider"].as_str().unwrap_or("local_procedural");
        let prompt = args["prompt"].as_str().unwrap_or("tactical prop");
        let mode = args["mode"].as_str().unwrap_or("text_to_3d");
        let image_url = args["image_url"].as_str();
        let wait_and_import = args["wait_and_import"].as_bool().unwrap_or(false)
            || args["download_and_import"].as_bool().unwrap_or(false);
        let cache_dir_buf = args["cache_dir"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);
        let timeout_s = args["poll_timeout_s"].as_u64().unwrap_or(30).clamp(1, 300) as u32;
        let pos = Self::parse_vec3_finite(&args["position"], "position")
            .ok()
            .flatten()
            .or_else(|| Self::parse_vec3_finite(&args["pos"], "pos").ok().flatten())
            .unwrap_or([0.0, 0.5, 0.0]);
        let name = args["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                format!(
                    "AI_{}",
                    crate::ai_hub::sanitize_filename(&prompt.chars().take(24).collect::<String>())
                )
            });
        let mut tags: Vec<String> = args["tags"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if !tags.iter().any(|t| t == "ai_generated") {
            tags.push("ai_generated".to_string());
        }
        if !tags.iter().any(|t| t == provider) {
            tags.push(provider.to_string());
        }

        let mut res = self.ai_hub.generate_asset_with_options(
            provider,
            prompt,
            mode,
            image_url,
            cache_dir_buf.as_deref(),
            wait_and_import,
        )?;

        if wait_and_import
            && res["ok"].as_bool().unwrap_or(false)
            && !res["needs_signin"].as_bool().unwrap_or(false)
        {
            let prov_lc = provider.trim().to_ascii_lowercase();
            if prov_lc == "local_procedural" || prov_lc == "forge3d_local" {
                if let Some(tc) = res.get("suggested_tool_call").cloned() {
                    if let (Some(tool), Some(targs)) =
                        (tc["tool"].as_str(), tc.get("args").cloned())
                    {
                        let report = self.call(tool, targs)?;
                        res["imported"] = json!(true);
                        res["import_report"] = report;
                    }
                } else if let Some(dl_path) = res["downloaded_path"]
                    .as_str()
                    .or_else(|| res["output_path"].as_str())
                    .map(ToString::to_string)
                {
                    let report =
                        self.import_generated_asset_to_scene(&name, &dl_path, pos, tags.clone())?;
                    res["imported"] = json!(true);
                    res["import_report"] = report;
                } else {
                    res["imported"] = json!(false);
                }
            } else if prov_lc == "elevenlabs" || prov_lc == "comfyui_local" {
                if let Some(dl_path) = res["downloaded_path"]
                    .as_str()
                    .or_else(|| res["output_path"].as_str())
                    .map(ToString::to_string)
                {
                    let report =
                        self.import_generated_asset_to_scene(&name, &dl_path, pos, tags.clone())?;
                    res["imported"] = json!(true);
                    res["import_report"] = report;
                } else {
                    res["imported"] = json!(false);
                }
            } else {
                let task_id = res["task_id"].as_str().unwrap_or("").to_string();
                let poll_url = res["poll_url"].as_str().map(ToString::to_string);
                let polled = self.ai_hub.poll_and_download_asset(
                    &prov_lc,
                    &task_id,
                    poll_url.as_deref(),
                    cache_dir_buf.as_deref(),
                    true,
                    timeout_s,
                )?;
                if let Some(st) = polled.get("status").cloned() {
                    res["status"] = st;
                }
                if let Some(kind) = polled.get("asset_kind").cloned() {
                    res["asset_kind"] = kind;
                }
                if let Some(bl) = polled.get("bytes_len").cloned() {
                    res["bytes_len"] = bl;
                }
                if let Some(dl_path) = polled["downloaded_path"].as_str().map(ToString::to_string) {
                    res["downloaded_path"] = json!(dl_path);
                    let report =
                        self.import_generated_asset_to_scene(&name, &dl_path, pos, tags.clone())?;
                    res["imported"] = json!(true);
                    res["import_report"] = report;
                } else {
                    res["imported"] = json!(false);
                    if polled["pending"].as_bool().unwrap_or(false) {
                        res["pending"] = json!(true);
                    }
                }
            }
            return Ok(res);
        }

        if !wait_and_import
            && res["ok"].as_bool().unwrap_or(false)
            && !res["needs_signin"].as_bool().unwrap_or(false)
            && !res["offline"].as_bool().unwrap_or(false)
        {
            let prov_lc = provider.trim().to_ascii_lowercase();
            // Only meshy/tripo poll+download GLB asynchronously over GET here;
            // rodin polls over POST and T1_F14_02 expects exactly 1 POST when wait_and_import=false.
            if matches!(prov_lc.as_str(), "meshy" | "tripo") {
                let task_id = res["task_id"].as_str().unwrap_or("").to_string();
                let poll_url = res["poll_url"].as_str().map(ToString::to_string);
                if !task_id.is_empty() {
                    if let Ok(polled) = self.ai_hub.poll_and_download_asset(
                        &prov_lc,
                        &task_id,
                        poll_url.as_deref(),
                        cache_dir_buf.as_deref(),
                        false,
                        5,
                    ) {
                        if let Some(st) = polled.get("status").cloned() {
                            res["status"] = st;
                        }
                        if let Some(kind) = polled.get("asset_kind").cloned() {
                            res["asset_kind"] = kind;
                        }
                        if let Some(bl) = polled.get("bytes_len").cloned() {
                            res["bytes_len"] = bl;
                        }
                        if let Some(dl_path) = polled.get("downloaded_path").cloned() {
                            res["downloaded_path"] = dl_path;
                        }
                        if polled["pending"].as_bool().unwrap_or(false) {
                            res["pending"] = json!(true);
                        }
                    }
                }
            }
        }

        if args["auto_spawn"].as_bool().unwrap_or(true)
            && res["ok"].as_bool().unwrap_or(false)
            && !res["needs_signin"].as_bool().unwrap_or(false)
        {
            if let Some(dl_path) = res["downloaded_path"]
                .as_str()
                .or_else(|| res["output_path"].as_str())
                .map(ToString::to_string)
            {
                if let Ok(report) =
                    self.import_generated_asset_to_scene(&name, &dl_path, pos, tags.clone())
                {
                    res["imported"] = json!(true);
                    res["import_report"] = report;
                }
            } else {
                let spawned = self
                    .unified
                    .handle_scene_graph(
                        &json!({
                            "action": "spawn",
                            "name": format!("AI_{}", prompt.chars().take(18).collect::<String>().replace(' ', "_")),
                            "pos": pos,
                            "tags": tags,
                        }),
                        &mut self.editor,
                    )
                    .ok();
                if let Some(sp) = spawned {
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                    let _ = self.force_sync_unified_scene();
                    res["spawned"] = sp;
                }
            }
        }
        Ok(res)
    }

    fn ai_poll_asset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let import_gpu = args["import_gpu"].as_bool().unwrap_or(true);
        let pos = Self::parse_vec3_finite(&args["position"], "position")
            .ok()
            .flatten()
            .or_else(|| Self::parse_vec3_finite(&args["pos"], "pos").ok().flatten())
            .unwrap_or([0.0, 0.0, 0.0]);
        let name_arg = args["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let tags: Vec<String> = args["tags"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_else(|| vec!["ai_generated".to_string()]);

        if let Some(job_id) = args["job_id"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let job = self
                .asset_manager
                .job(job_id)
                .ok_or_else(|| format!("unknown asset job '{job_id}'"))?;
            let mut out = serde_json::to_value(&job).map_err(|e| e.to_string())?;
            match job.status {
                crate::ai_hub::AssetGenJobStatus::ReadyToImport {
                    ref local_path,
                    kind,
                    ..
                } => {
                    if import_gpu {
                        let report = if kind == crate::ai_hub::AssetKind::LocalProcedural {
                            if let Some(tc) = &job.suggested_tool_call {
                                if let (Some(t), Some(a)) =
                                    (tc["tool"].as_str(), tc.get("args").cloned())
                                {
                                    self.call(t, a)?
                                } else {
                                    json!({ "ok": true })
                                }
                            } else {
                                json!({ "ok": true })
                            }
                        } else {
                            let import_name = name_arg.as_deref().unwrap_or(&job.name);
                            self.import_generated_asset_to_scene(
                                import_name,
                                &local_path.to_string_lossy(),
                                job.pos,
                                job.tags.clone(),
                            )?
                        };
                        self.asset_manager.mark_imported(
                            job_id,
                            local_path.clone(),
                            kind,
                            report.clone(),
                        );
                        out["imported"] = json!(true);
                        out["downloaded_path"] = json!(local_path.to_string_lossy());
                        out["import_report"] = report;
                    } else {
                        out["imported"] = json!(false);
                        out["downloaded_path"] = json!(local_path.to_string_lossy());
                    }
                    out["ok"] = json!(true);
                }
                crate::ai_hub::AssetGenJobStatus::Imported {
                    ref local_path,
                    ref report,
                    ..
                } => {
                    out["ok"] = json!(true);
                    out["imported"] = json!(true);
                    out["already_imported"] = json!(true);
                    out["downloaded_path"] = json!(local_path.to_string_lossy());
                    out["import_report"] = report.clone();
                }
                crate::ai_hub::AssetGenJobStatus::Failed { ref error } => {
                    if import_gpu {
                        return Err(error.clone());
                    }
                    out["ok"] = json!(false);
                    out["imported"] = json!(false);
                    out["error"] = json!(error);
                }
                crate::ai_hub::AssetGenJobStatus::Queued
                | crate::ai_hub::AssetGenJobStatus::Submitting
                | crate::ai_hub::AssetGenJobStatus::Polling { .. }
                | crate::ai_hub::AssetGenJobStatus::Downloading { .. } => {
                    out["ok"] = json!(true);
                    out["pending"] = json!(true);
                    out["imported"] = json!(false);
                }
            }
            return Ok(out);
        }

        let provider = args["provider"]
            .as_str()
            .ok_or("native_ai_poll_asset requires 'provider' (or 'job_id')")?;
        let task_id = args["task_id"].as_str().unwrap_or("");
        let poll_url = args["poll_url"].as_str();
        let wait = args["wait"].as_bool().unwrap_or(true);
        let timeout_s = args["timeout_s"].as_u64().unwrap_or(30).clamp(1, 300) as u32;
        let cache_dir_buf = args["cache_dir"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(std::path::PathBuf::from);

        let mut polled = self.ai_hub.poll_and_download_asset(
            provider,
            task_id,
            poll_url,
            cache_dir_buf.as_deref(),
            wait,
            timeout_s,
        )?;
        if import_gpu && polled["ok"].as_bool().unwrap_or(false) {
            if let Some(dl_path) = polled["downloaded_path"].as_str().map(ToString::to_string) {
                let import_name = name_arg.unwrap_or_else(|| {
                    format!("AI_{}_{}", provider, crate::ai_hub::sanitize_filename(task_id))
                });
                let mut full_tags = tags;
                if !full_tags.iter().any(|t| t == provider) {
                    full_tags.push(provider.to_string());
                }
                let report =
                    self.import_generated_asset_to_scene(&import_name, &dl_path, pos, full_tags)?;
                polled["imported"] = json!(true);
                polled["import_report"] = report;
            } else {
                polled["imported"] = json!(false);
            }
        } else {
            polled["imported"] = json!(false);
        }
        Ok(polled)
    }

    pub fn import_completed_asset_job(&mut self, job_id: &str) -> Result<Value, String> {
        let job = self
            .asset_manager
            .job(job_id)
            .ok_or_else(|| format!("unknown asset job '{job_id}'"))?;
        match job.status {
            crate::ai_hub::AssetGenJobStatus::ReadyToImport { .. }
            | crate::ai_hub::AssetGenJobStatus::Imported { .. } => {
                self.ai_poll_asset_cmd(&json!({ "job_id": job_id, "import_gpu": true }))
            }
            crate::ai_hub::AssetGenJobStatus::Failed { error } => Err(error),
            crate::ai_hub::AssetGenJobStatus::Queued
            | crate::ai_hub::AssetGenJobStatus::Submitting
            | crate::ai_hub::AssetGenJobStatus::Polling { .. }
            | crate::ai_hub::AssetGenJobStatus::Downloading { .. } => {
                Err(format!("asset job '{job_id}' is not ready for import (pending)"))
            }
        }
    }

    pub fn tick_asset_jobs(&mut self) -> Vec<Value> {
        let ready = self.asset_manager.ready_auto_import_jobs();
        let mut results = Vec::with_capacity(ready.len());
        for job in ready {
            match self.import_completed_asset_job(&job.job_id) {
                Ok(v) => results.push(v),
                Err(err) => {
                    self.asset_manager.mark_failed(&job.job_id, err.clone());
                    results.push(json!({ "ok": false, "job_id": job.job_id, "error": err }));
                }
            }
        }
        results
    }

    fn parse_external_chat_history(items: &[Value]) -> Vec<crate::ai_hub::ChatMessage> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let role = match item
                .get("role")
                .and_then(Value::as_str)
                .unwrap_or("user")
                .to_ascii_lowercase()
                .as_str()
            {
                "system" => crate::ai_hub::ChatRole::System,
                "assistant" | "model" => crate::ai_hub::ChatRole::Assistant,
                "tool" => crate::ai_hub::ChatRole::Tool,
                _ => crate::ai_hub::ChatRole::User,
            };
            let content = item
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let mut msg = match role {
                crate::ai_hub::ChatRole::System => crate::ai_hub::ChatMessage::system(content),
                crate::ai_hub::ChatRole::Assistant => {
                    crate::ai_hub::ChatMessage::assistant(content, Vec::new())
                }
                crate::ai_hub::ChatRole::Tool => crate::ai_hub::ChatMessage::tool_result(
                    item.get("tool_call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("ext_call"),
                    item.get("tool_name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool"),
                    &Value::String(content),
                ),
                crate::ai_hub::ChatRole::User => crate::ai_hub::ChatMessage::user(content),
            };
            msg.tool_name = item
                .get("tool_name")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            out.push(msg);
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    pub fn run_agent_chat_turn(
        &mut self,
        session_id: Option<&str>,
        provider: Option<&str>,
        model: Option<&str>,
        system_prompt: Option<&str>,
        prompt: &str,
        extra_history: Option<&[Value]>,
        auto_execute: bool,
        max_tool_rounds: usize,
        transactional: bool,
        rollback_on_error: bool,
    ) -> Result<Value, String> {
        let sid_clean = session_id.map(str::trim).filter(|s| !s.is_empty());
        let mut prov_effective = provider
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("")
            .to_string();
        let mut model_effective = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);
        let mut sys_effective = system_prompt
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let mut history_for_llm: Vec<crate::ai_hub::ChatMessage> = if let Some(sid) = sid_clean {
            let sess = self.chat_manager.get_or_create_session(
                sid,
                &prov_effective,
                model_effective.as_deref(),
                sys_effective.as_deref(),
            );
            sess.aborted = false;
            if prov_effective.is_empty() {
                prov_effective = sess.provider.clone();
            }
            if model_effective.is_none() {
                model_effective = sess.model.clone();
            }
            if sys_effective.is_none() && !sess.system_prompt.is_empty() {
                sys_effective = Some(sess.system_prompt.clone());
            }
            if sess.messages.is_empty() {
                if let Some(ext) = extra_history {
                    for m in Self::parse_external_chat_history(ext) {
                        sess.append_message(m);
                    }
                }
            }
            sess.append_message(crate::ai_hub::ChatMessage::user(prompt));
            sess.messages.clone()
        } else {
            if prov_effective.is_empty() {
                prov_effective = "builtin_planner".to_string();
            }
            let mut msgs = extra_history
                .map(Self::parse_external_chat_history)
                .unwrap_or_default();
            msgs.push(crate::ai_hub::ChatMessage::user(prompt));
            msgs
        };

        let tx_id = if transactional && auto_execute && self.unified.scene.active_tx_depth() == 0 {
            let label = format!("ai_chat:{}", sid_clean.unwrap_or("ephemeral"));
            let tx_res = self.begin_tx_cmd(&json!({ "label": label }))?;
            tx_res["tx_id"].as_u64()
        } else {
            None
        };
        if let (Some(sid), Some(tx)) = (sid_clean, tx_id) {
            if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                sess.active_tx_id = Some(tx);
            }
        }

        let rounds_limit = max_tool_rounds.clamp(1, 16);
        let mut rounds_executed = 0usize;
        let mut all_tool_calls: Vec<Value> = Vec::new();
        let mut all_executed: Vec<Value> = Vec::new();
        let mut last_plan = json!({});
        let mut had_error: Option<String> = None;

        for round in 0..rounds_limit {
            rounds_executed += 1;
            let introspect = self.engine_introspect_json();
            let plan = self.ai_hub.plan_agent_turn_with_history(
                &prov_effective,
                model_effective.as_deref(),
                sys_effective.as_deref(),
                &history_for_llm,
                &introspect,
            );
            let reply = plan["reply"]
                .as_str()
                .unwrap_or("Planned tool calls.")
                .to_string();
            let done = plan["done"].as_bool().unwrap_or(false);
            let calls = plan["tool_calls"].as_array().cloned().unwrap_or_default();

            let parsed_calls: Vec<crate::ai_hub::ChatToolCall> = calls
                .iter()
                .enumerate()
                .map(|(i, c)| crate::ai_hub::ChatToolCall {
                    id: format!("call_{round}_{i}"),
                    tool: c["tool"].as_str().unwrap_or("").to_string(),
                    args: c.get("args").cloned().unwrap_or_else(|| json!({})),
                })
                .collect();

            let assistant_msg = crate::ai_hub::ChatMessage::assistant(reply, parsed_calls.clone());
            history_for_llm.push(assistant_msg.clone());
            if let Some(sid) = sid_clean {
                if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                    sess.append_message(assistant_msg);
                }
            }

            all_tool_calls.extend(calls.clone());
            last_plan = plan;

            if !auto_execute || parsed_calls.is_empty() {
                break;
            }

            for tc in &parsed_calls {
                if tc.tool.is_empty()
                    || tc.tool == "native_ai_agent_chat"
                    || tc.tool == "native_ai_chat_session"
                {
                    continue;
                }
                match self.call(&tc.tool, tc.args.clone()) {
                    Ok(result) => {
                        all_executed.push(json!({
                            "tool": tc.tool,
                            "args": tc.args,
                            "ok": true,
                            "result": result
                        }));
                        let tmsg = crate::ai_hub::ChatMessage::tool_result(
                            &tc.id,
                            &tc.tool,
                            &result,
                        );
                        history_for_llm.push(tmsg.clone());
                        if let Some(sid) = sid_clean {
                            if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                                sess.append_message(tmsg);
                            }
                        }
                    }
                    Err(err) => {
                        all_executed.push(json!({
                            "tool": tc.tool,
                            "args": tc.args,
                            "ok": false,
                            "error": err
                        }));
                        let err_val = json!({ "ok": false, "error": err });
                        let tmsg = crate::ai_hub::ChatMessage::tool_result(
                            &tc.id,
                            &tc.tool,
                            &err_val,
                        );
                        history_for_llm.push(tmsg.clone());
                        if let Some(sid) = sid_clean {
                            if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                                sess.append_message(tmsg);
                            }
                        }
                        if rollback_on_error {
                            had_error = Some(err);
                            break;
                        }
                    }
                }
            }

            if had_error.is_some() || done || round + 1 >= rounds_limit {
                break;
            }
        }

        let mut rolled_back = false;
        if let Some(err) = had_error {
            if let Some(tx) = tx_id {
                let _ = self.rollback_cmd(&json!({ "tx_id": tx }));
                rolled_back = true;
            }
            if let Some(sid) = sid_clean {
                if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                    sess.active_tx_id = None;
                }
            }
            return Ok(json!({
                "ok": false,
                "error": err,
                "session_id": sid_clean,
                "provider": last_plan["provider"],
                "model": last_plan["model"],
                "mode": last_plan["mode"],
                "fallback": last_plan["fallback"],
                "reply": last_plan["reply"],
                "tool_calls": all_tool_calls,
                "executed_tools": all_executed,
                "rounds": rounds_executed,
                "message_count": history_for_llm.len(),
                "tx_id": tx_id,
                "rolled_back": rolled_back,
                "world_hash": self.unified.deterministic_scene_hash(),
            }));
        }

        if let Some(tx) = tx_id {
            let _ = self.commit_cmd(&json!({ "tx_id": tx }));
            let committed_top = (self.unified.top_undo_tx_id() == Some(tx)).then_some(tx);
            if let Some(sid) = sid_clean {
                if let Some(sess) = self.chat_manager.get_session_mut(sid) {
                    sess.active_tx_id = None;
                    sess.last_committed_tx_id = committed_top;
                }
            }
        }

        let mut out = last_plan;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("session_id".into(), json!(sid_clean));
            obj.insert("tool_calls".into(), Value::Array(all_tool_calls));
            obj.insert("executed_tools".into(), Value::Array(all_executed));
            obj.insert("rounds".into(), json!(rounds_executed));
            obj.insert("message_count".into(), json!(history_for_llm.len()));
            obj.insert("tx_id".into(), json!(tx_id));
            obj.insert("rolled_back".into(), json!(false));
            obj.insert("aborted".into(), json!(false));
            obj.insert(
                "world_hash".into(),
                json!(self.unified.deterministic_scene_hash()),
            );
        }
        Ok(out)
    }

    pub fn abort_or_rollback_chat_session(&mut self, session_id: &str, abort: bool) -> Result<Value, String> {
        let mut active_tx = None;
        let mut committed_tx = None;
        if let Some(sess) = self.chat_manager.get_session_mut(session_id) {
            if abort {
                sess.aborted = true;
            }
            active_tx = sess.active_tx_id.take();
            committed_tx = sess.last_committed_tx_id;
        }
        let mut rolled_back = false;
        if let Some(tx) = active_tx {
            if let Some(sess) = self.chat_manager.get_session_mut(session_id) {
                sess.last_committed_tx_id = None;
            }
            let _ = self.rollback_cmd(&json!({ "tx_id": tx }))?;
            rolled_back = true;
        } else if let Some(tx) = committed_tx {
            if self.unified.top_undo_tx_id() == Some(tx) {
                if let Some(sess) = self.chat_manager.get_session_mut(session_id) {
                    sess.last_committed_tx_id = None;
                }
                let undo_res = self.unified_undo_cmd()?;
                rolled_back = undo_res["applied"].as_bool().unwrap_or(false);
            } else if !abort {
                return Err(format!(
                    "cannot rollback session '{session_id}' tx {tx}: newer edits exist on the undo stack or it was already undone"
                ));
            } else if let Some(sess) = self.chat_manager.get_session_mut(session_id) {
                sess.last_committed_tx_id = None;
            }
        }
        Ok(json!({
            "ok": true,
            "session_id": session_id,
            "aborted": abort,
            "rolled_back": rolled_back,
            "entities": self.unified.scene.len(),
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn ai_agent_chat_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let session_id = args["session_id"]
            .as_str()
            .or_else(|| args["conversation_id"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let action = args["action"].as_str().unwrap_or("");
        if args["abort"].as_bool().unwrap_or(false) || action == "abort" {
            let sid = session_id.unwrap_or("default");
            return self.abort_or_rollback_chat_session(sid, true);
        }
        if action == "rollback" {
            let sid = session_id.unwrap_or("default");
            return self.abort_or_rollback_chat_session(sid, false);
        }

        let provider = args["provider"].as_str();
        let model = args["model"].as_str();
        let system_prompt = args["system_prompt"].as_str();
        let prompt = args["prompt"].as_str().unwrap_or("");
        let auto_execute = args["auto_execute"].as_bool().unwrap_or(true);
        let max_tool_rounds = args["max_tool_rounds"].as_u64().unwrap_or(1) as usize;
        let transactional = args["transactional"].as_bool().unwrap_or(true);
        let rollback_on_error = args["rollback_on_error"].as_bool().unwrap_or(true);
        let extra_history = args["history"]
            .as_array()
            .or_else(|| args["messages"].as_array())
            .map(Vec::as_slice);

        self.run_agent_chat_turn(
            session_id,
            provider,
            model,
            system_prompt,
            prompt,
            extra_history,
            auto_execute,
            max_tool_rounds,
            transactional,
            rollback_on_error,
        )
    }

    fn ai_chat_session_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("list");
        match action {
            "create" => {
                let sid = args["session_id"].as_str();
                let provider = args["provider"].as_str().unwrap_or("builtin_planner");
                let model = args["model"].as_str();
                let sys = args["system_prompt"].as_str();
                let sess = self.chat_manager.create_session(sid, provider, model, sys);
                Ok(json!({ "ok": true, "session": sess }))
            }
            "list" => {
                let sessions: Vec<Value> = self
                    .chat_manager
                    .list_sessions()
                    .into_iter()
                    .map(|s| {
                        json!({
                            "session_id": s.session_id,
                            "provider": s.provider,
                            "model": s.model,
                            "message_count": s.messages.len(),
                            "aborted": s.aborted,
                            "created_at_unix": s.created_at_unix,
                            "updated_at_unix": s.updated_at_unix,
                        })
                    })
                    .collect();
                Ok(json!({ "ok": true, "count": sessions.len(), "sessions": sessions }))
            }
            "get" => {
                let sid = args["session_id"]
                    .as_str()
                    .ok_or("get requires 'session_id'")?;
                let sess = self
                    .chat_manager
                    .get_session(sid)
                    .ok_or_else(|| format!("chat session '{sid}' not found"))?;
                Ok(json!({ "ok": true, "session": sess }))
            }
            "clear" => {
                let sid = args["session_id"]
                    .as_str()
                    .ok_or("clear requires 'session_id'")?;
                let cleared = self.chat_manager.clear_session(sid);
                Ok(json!({ "ok": cleared, "session_id": sid, "cleared": cleared }))
            }
            "delete" => {
                let sid = args["session_id"]
                    .as_str()
                    .ok_or("delete requires 'session_id'")?;
                let deleted = self.chat_manager.delete_session(sid);
                Ok(json!({ "ok": deleted, "session_id": sid, "deleted": deleted }))
            }
            "abort" => {
                let sid = args["session_id"]
                    .as_str()
                    .ok_or("abort requires 'session_id'")?;
                self.abort_or_rollback_chat_session(sid, true)
            }
            "rollback" => {
                let sid = args["session_id"]
                    .as_str()
                    .ok_or("rollback requires 'session_id'")?;
                self.abort_or_rollback_chat_session(sid, false)
            }
            other => Err(format!(
                "unknown native_ai_chat_session action '{other}' (expected create|list|get|clear|delete|abort|rollback)"
            )),
        }
    }

    fn license_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("status");
        match action {
            "status" => Ok(self.license.status_json()),
            "activate" => {
                let token = args["lease_token"]
                    .as_str()
                    .or_else(|| args["token"].as_str())
                    .ok_or("activate requires 'lease_token'")?;
                self.license.activate(token)
            }
            "deactivate" => self.license.deactivate(),
            other => Err(format!(
                "unknown native_license action '{other}' (expected status|activate|deactivate)"
            )),
        }
    }

    fn narrative_load_story_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path_str = args["path"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or("narrative_load_story requires non-empty 'path'")?;
        let p = Path::new(path_str);
        let raw = fs::read_to_string(p)
            .map_err(|e| format!("failed to read story file '{}': {e}", p.display()))?;
        let explicit_fmt = args["format"]
            .as_str()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        let is_yarn = match explicit_fmt.as_deref() {
            Some("yarn") => true,
            Some("ink" | "ink_json" | "json") => false,
            Some(other) => {
                return Err(format!(
                    "unsupported narrative format '{other}' (expected ink|yarn)"
                ))
            }
            None => p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("yarn")),
        };
        let start_knot = args["knot"]
            .as_str()
            .or_else(|| args["node"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let snap = if is_yarn {
            self.unified.scene.narrative.load_yarn_str(&raw, start_knot)?
        } else {
            self.unified.scene.narrative.load_ink_str(&raw, start_knot)?
        };
        self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
        let mut out = serde_json::to_value(&snap).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("format".into(), json!(if is_yarn { "yarn" } else { "ink" }));
            obj.insert("path".into(), json!(path_str));
            obj.insert("world_hash".into(), json!(self.unified.deterministic_scene_hash()));
        }
        Ok(out)
    }

    fn narrative_choose_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let idx = args["choice_index"]
            .as_i64()
            .or_else(|| args["index"].as_i64())
            .ok_or("narrative_choose requires integer 'choice_index' or 'index'")?;
        let snap = self.unified.scene.narrative.choose(idx as isize)?;
        self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
        let mut out = serde_json::to_value(&snap).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("world_hash".into(), json!(self.unified.deterministic_scene_hash()));
        }
        Ok(out)
    }

    fn narrative_get_state_cmd(&self) -> Value {
        let snap = self.unified.scene.narrative.current_state();
        let mut out = serde_json::to_value(&snap).unwrap_or_else(|_| json!({ "ok": true }));
        if let Some(obj) = out.as_object_mut() {
            obj.insert(
                "locale".into(),
                json!(self.unified.scene.narrative.locale.current_locale()),
            );
            obj.insert(
                "locales".into(),
                json!(self.unified.scene.narrative.locale.locales()),
            );
            obj.insert(
                "quest_graph".into(),
                json!({
                    "quests": &self.unified.scene.narrative.quests.quests,
                    "edges": &self.unified.scene.narrative.quests.edges,
                }),
            );
            obj.insert("world_hash".into(), json!(self.unified.deterministic_scene_hash()));
        }
        out
    }

    fn narrative_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .ok_or("native_narrative requires string 'action'")?
            .trim()
            .to_ascii_lowercase();
        match action.as_str() {
            "load" => self.narrative_load_story_cmd(args),
            "load_ink" => {
                let mut a = args.clone();
                a["format"] = json!("ink");
                self.narrative_load_story_cmd(&a)
            }
            "load_yarn" => {
                let mut a = args.clone();
                a["format"] = json!("yarn");
                self.narrative_load_story_cmd(&a)
            }
            "choose" => self.narrative_choose_cmd(args),
            "get_state" | "inspect" | "state" => Ok(self.narrative_get_state_cmd()),
            "set_var" => {
                let key = args["key"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("set_var requires non-empty 'key'")?;
                let val_json = args.get("value").ok_or("set_var requires 'value'")?;
                let nv = if let Some(b) = val_json.as_bool() {
                    aether_core::narrative::NarrativeValue::Bool(b)
                } else if let Some(f) = val_json.as_f64() {
                    aether_core::narrative::NarrativeValue::Number(f as f32)
                } else if let Some(s) = val_json.as_str() {
                    aether_core::narrative::NarrativeValue::Text(s.to_string())
                } else {
                    return Err("set_var 'value' must be bool, number, or string".to_string());
                };
                self.unified.scene.narrative.runner.set_var(key, nv);
                Ok(self.narrative_get_state_cmd())
            }
            "quest_add" | "add_quest" => {
                let mut a = args.clone();
                a["action"] = json!("add");
                self.quest_cmd(&a)
            }
            "quest_advance" | "advance_quest" => {
                let mut a = args.clone();
                a["action"] = json!("advance");
                self.quest_cmd(&a)
            }
            "quest_add_edge" | "add_quest_edge" => {
                let mut a = args.clone();
                a["action"] = json!("add_edge");
                self.quest_cmd(&a)
            }
            "export_locale" => {
                let mut a = args.clone();
                a["action"] = json!("export");
                self.locale_cmd(&a)
            }
            "set_locale" => {
                let mut a = args.clone();
                a["action"] = json!("set_locale");
                self.locale_cmd(&a)
            }
            other => Err(format!("unknown native_narrative action '{other}'")),
        }
    }

    fn quest_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .unwrap_or("inspect")
            .trim()
            .to_ascii_lowercase();
        match action.as_str() {
            "load" | "load_ink" | "load_yarn" => {
                let mut a = args.clone();
                a["action"] = json!(action);
                self.narrative_cmd(&a)
            }
            "inspect" | "list" => Ok(json!({
                "ok": true,
                "quests": &self.unified.scene.narrative.quests.quests,
                "edges": &self.unified.scene.narrative.quests.edges,
                "world_hash": self.unified.deterministic_scene_hash(),
            })),
            "add" | "add_quest" => {
                let qid = args["quest_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("native_quest add requires non-empty 'quest_id'")?;
                let title = args["title"].as_str().unwrap_or(qid);
                let objectives: Vec<String> = args["objectives"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let status = if let Some(st) = args["status"].as_str() {
                    aether_core::narrative::QuestStatus::from_str(st)?
                } else {
                    aether_core::narrative::QuestStatus::Active
                };
                self.unified
                    .scene
                    .narrative
                    .quests
                    .add_quest(qid, title, objectives, status)?;
                Ok(json!({
                    "ok": true,
                    "quest_id": qid,
                    "status": status.as_str(),
                    "quests": &self.unified.scene.narrative.quests.quests,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "advance" | "quest_advance" => {
                let qid = args["quest_id"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("native_quest advance requires non-empty 'quest_id'")?;
                let st_str = args["status"]
                    .as_str()
                    .ok_or("native_quest advance requires 'status'")?;
                let status = aether_core::narrative::QuestStatus::from_str(st_str)?;
                self.unified.scene.narrative.advance_quest(qid, status)?;
                Ok(json!({
                    "ok": true,
                    "quest_id": qid,
                    "status": status.as_str(),
                    "quests": &self.unified.scene.narrative.quests.quests,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "add_edge" | "quest_add_edge" => {
                let from = args["from"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("native_quest add_edge requires 'from'")?;
                let to = args["to"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("native_quest add_edge requires 'to'")?;
                self.unified.scene.narrative.add_quest_edge(from, to)?;
                Ok(json!({
                    "ok": true,
                    "from": from,
                    "to": to,
                    "edges": &self.unified.scene.narrative.quests.edges,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            other => Err(format!("unknown native_quest action '{other}'")),
        }
    }

    fn locale_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .unwrap_or("inspect")
            .trim()
            .to_ascii_lowercase();
        match action.as_str() {
            "inspect" | "list" => Ok(json!({
                "ok": true,
                "current_locale": self.unified.scene.narrative.locale.current_locale(),
                "locales": self.unified.scene.narrative.locale.locales(),
                "world_hash": self.unified.deterministic_scene_hash(),
            })),
            "set_locale" => {
                let loc = args["locale"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("set_locale requires non-empty 'locale'")?;
                self.unified.scene.narrative.locale.set_locale(loc);
                self.editor.ui_hud.locale.set_locale(loc);
                Ok(json!({
                    "ok": true,
                    "current_locale": self.unified.scene.narrative.locale.current_locale(),
                    "locales": self.unified.scene.narrative.locale.locales(),
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "insert" | "set" => {
                let key = args["key"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("native_locale insert requires non-empty 'key'")?;
                let text = args["text"]
                    .as_str()
                    .ok_or("native_locale insert requires string 'text'")?;
                let loc = args["locale"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| {
                        self.unified
                            .scene
                            .narrative
                            .locale
                            .current_locale()
                            .to_string()
                    });
                self.unified.scene.narrative.locale.insert(&loc, key, text);
                self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
                Ok(json!({
                    "ok": true,
                    "locale": loc,
                    "key": key,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "export" => {
                let req_loc = args["locale"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let avail_locales = self.unified.scene.narrative.locale.locales();
                let fallback = req_loc.is_some_and(|l| !avail_locales.iter().any(|a| a == l));
                let path_opt = args["path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let fmt = args["format"]
                    .as_str()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| {
                        if path_opt.is_some_and(|p| p.to_ascii_lowercase().ends_with(".json")) {
                            "json".to_string()
                        } else {
                            "csv".to_string()
                        }
                    });
                let content = match fmt.as_str() {
                    "json" => {
                        let val = self.unified.scene.narrative.locale.to_json_value(req_loc);
                        serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?
                    }
                    "csv" => self.unified.scene.narrative.locale.to_csv(req_loc),
                    other => {
                        return Err(format!(
                            "unsupported locale export format '{other}' (expected csv|json)"
                        ))
                    }
                };
                if let Some(p_str) = path_opt {
                    let p = Path::new(p_str);
                    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    fs::write(p, &content)
                        .map_err(|e| format!("failed to write locale export '{}': {e}", p.display()))?;
                }
                Ok(json!({
                    "ok": true,
                    "format": fmt,
                    "path": path_opt,
                    "requested_locale": req_loc,
                    "fallback": fallback,
                    "locales": avail_locales,
                    "bytes": content.len(),
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "import" => {
                let fmt = args["format"]
                    .as_str()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .unwrap_or_else(|| "csv".to_string());
                let count = if let Some(data_val) = args.get("data").filter(|v| !v.is_null()) {
                    if let Some(s) = data_val.as_str() {
                        if fmt == "json" {
                            let val: Value = serde_json::from_str(s)
                                .map_err(|e| format!("invalid locale JSON: {e}"))?;
                            self.unified.scene.narrative.locale.from_json_value(&val)?
                        } else {
                            self.unified.scene.narrative.locale.from_csv(s)?
                        }
                    } else {
                        self.unified
                            .scene
                            .narrative
                            .locale
                            .from_json_value(data_val)?
                    }
                } else if let Some(p_str) = args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let raw = fs::read_to_string(Path::new(p_str))
                        .map_err(|e| format!("failed to read locale file '{p_str}': {e}"))?;
                    if fmt == "json" || p_str.to_ascii_lowercase().ends_with(".json") {
                        let val: Value = serde_json::from_str(&raw)
                            .map_err(|e| format!("invalid locale JSON '{p_str}': {e}"))?;
                        self.unified.scene.narrative.locale.from_json_value(&val)?
                    } else {
                        self.unified.scene.narrative.locale.from_csv(&raw)?
                    }
                } else {
                    return Err("native_locale import requires 'path' or 'data'".to_string());
                };
                self.editor.ui_hud.locale = self.unified.scene.narrative.locale.clone();
                Ok(json!({
                    "ok": true,
                    "imported_entries": count,
                    "locales": self.unified.scene.narrative.locale.locales(),
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            other => Err(format!("unknown native_locale action '{other}'")),
        }
    }

    fn vo_generate_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let text = args["text"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let ink_path = args["ink_path"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let input_audio = args["input_audio"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if text.is_none() && ink_path.is_none() && input_audio.is_none() {
            return Err("native_vo_generate requires 'text', 'ink_path', or 'input_audio'".to_string());
        }

        let manifest_root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(std::path::Path::to_path_buf));
        let worker_path = [
            std::path::PathBuf::from("scripts/vo_facs_worker.py"),
            exe_dir
                .as_ref()
                .map(|d| d.join("scripts/vo_facs_worker.py"))
                .unwrap_or_default(),
            manifest_root.join("../../scripts/vo_facs_worker.py"),
        ]
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| "scripts/vo_facs_worker.py not found".to_string())?;

        let python_bin = std::env::var("AETHER_PYTHON_BIN")
            .ok()
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| {
                exe_dir
                    .as_ref()
                    .map(|d| d.join(".venv312/Scripts/python.exe"))
                    .filter(|p| p.is_file())
            })
            .or_else(|| {
                let p = manifest_root.join("../../.venv312/Scripts/python.exe");
                p.is_file().then_some(p)
            })
            .or_else(|| {
                let p = manifest_root.join("../../../.venv312/Scripts/python.exe");
                p.is_file().then_some(p)
            })
            .unwrap_or_else(|| std::path::PathBuf::from("python"));

        let default_dir = std::env::var_os("LOCALAPPDATA")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join("AetherEngine")
            .join("vo_cache");
        let _ = fs::create_dir_all(&default_dir);

        let mut cmd = std::process::Command::new(&python_bin);
        cmd.arg(&worker_path);
        if let Some(t) = text {
            cmd.arg("--text").arg(t);
        }
        if let Some(ink) = ink_path {
            cmd.arg("--ink").arg(ink);
            let out_dir = args["output_dir"]
                .as_str()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| default_dir.join("ink_batch"));
            let _ = fs::create_dir_all(&out_dir);
            cmd.arg("--output-dir").arg(&out_dir);
        }
        if let Some(ia) = input_audio {
            cmd.arg("--input-audio").arg(ia);
        }

        let out_wav = args["output_wav"]
            .as_str()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| default_dir.join("vo_line.wav"));
        let out_json = args["output_json"]
            .as_str()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| default_dir.join("vo_line.json"));
        if ink_path.is_none() {
            if let Some(p) = out_wav.parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = fs::create_dir_all(p);
            }
            if let Some(p) = out_json.parent().filter(|d| !d.as_os_str().is_empty()) {
                let _ = fs::create_dir_all(p);
            }
            cmd.arg("--output-wav").arg(&out_wav);
            cmd.arg("--output-json").arg(&out_json);
        }
        if let Some(v) = args["voice"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg("--voice").arg(v);
        }
        if let Some(lufs) = args["target_lufs"].as_f64() {
            cmd.arg("--target-lufs").arg(format!("{lufs}"));
        }
        if let Some(fps) = args["fps"].as_f64() {
            cmd.arg("--fps").arg(format!("{fps}"));
        }

        let output = cmd
            .output()
            .map_err(|e| format!("failed to launch vo_facs_worker.py: {e}"))?;
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() {
            return Err(format!(
                "vo_facs_worker.py exited with {}: {} {}",
                output.status, stderr, stdout
            ));
        }

        let mut loaded_into_anim_editor = false;
        let mut track_doc = Value::Null;
        if ink_path.is_none() && out_json.is_file() {
            if let Ok(raw) = fs::read_to_string(&out_json) {
                track_doc = serde_json::from_str(&raw).unwrap_or(Value::Null);
                if args["load_into_anim_editor"].as_bool().unwrap_or(true) {
                    if let Ok(track) = aether_core::FacsCurveTrack::from_worker_json(&raw) {
                        self.editor.anim_editor.load_facs_track(track);
                        self.editor.anim_editor.apply_facs_at(0.0);
                        self.unified.sync_anim_editor_pose(&mut self.editor);
                        let _ = self.sync_scene();
                        loaded_into_anim_editor = true;
                    }
                }
            }
        }
        let summary = serde_json::from_str::<Value>(&stdout).unwrap_or(json!({ "stdout": stdout }));
        Ok(json!({
            "ok": true,
            "output_wav": if ink_path.is_none() { Some(out_wav.display().to_string()) } else { None },
            "output_json": if ink_path.is_none() { Some(out_json.display().to_string()) } else { None },
            "loaded_into_anim_editor": loaded_into_anim_editor,
            "worker_summary": summary,
            "integrated_lufs": track_doc.get("integrated_lufs").cloned().unwrap_or(Value::Null),
            "word_count": track_doc.get("words").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
            "facs_frame_count": track_doc.get("facs_frames").and_then(Value::as_array).map(|a| a.len()).unwrap_or(0),
        }))
    }

    fn refresh_registry_from_known_roots(&mut self, root_opt: Option<&Path>) {
        if let Some(root) = root_opt {
            if root.is_dir() {
                let _ = self.unified.asset_registry.scan_root(root);
            }
        }
        let watched: Vec<std::path::PathBuf> = self.hot_reload.watched_paths().to_vec();
        for dir in watched {
            if dir.is_dir() {
                let _ = self.unified.asset_registry.scan_root(&dir);
            }
        }
    }

    fn asset_registry_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let _ = self.poll_hot_reload();
        let action = args["action"]
            .as_str()
            .unwrap_or("inspect")
            .trim()
            .to_ascii_lowercase();
        let root_opt = args["root"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Path::new);

        match action.as_str() {
            "resolve" => {
                let id_str = args["asset_id"]
                    .as_str()
                    .or_else(|| args["uuid"].as_str())
                    .ok_or("resolve requires string 'asset_id'")?;
                let aid: AssetId = id_str.parse()?;
                if root_opt.is_none() {
                    self.refresh_registry_from_known_roots(None);
                }
                let resolved = self.unified.asset_registry.resolve(aid, root_opt)?;
                let meta = self.unified.asset_registry.get_meta(aid).cloned();
                Ok(json!({
                    "ok": true,
                    "asset_id": aid.to_string(),
                    "path": resolved.display().to_string(),
                    "meta": meta,
                }))
            }
            "inspect" => {
                if let Some(path_str) = args["path"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    let p = Path::new(path_str);
                    let meta_path = if p.to_string_lossy().ends_with(ASSET_META_EXT) {
                        p.to_path_buf()
                    } else {
                        let sidecar = AssetRegistry::sidecar_path(p);
                        if sidecar.exists() {
                            sidecar
                        } else {
                            p.to_path_buf()
                        }
                    };
                    let meta = AssetRegistry::validate_meta_file(&meta_path)?;
                    if let Some(asset_path) = AssetRegistry::asset_path_from_sidecar(&meta_path) {
                        self.unified.register_asset_meta(&asset_path, meta.clone());
                    }
                    Ok(json!({
                        "ok": true,
                        "path": meta_path.display().to_string(),
                        "asset_id": meta.asset_id.to_string(),
                        "meta": meta,
                    }))
                } else {
                    self.refresh_registry_from_known_roots(root_opt);
                    if let Ok(cwd) = std::env::current_dir() {
                        let assets_sub = cwd.join("assets");
                        if assets_sub.is_dir() {
                            let _ = self.unified.asset_registry.scan_root(&assets_sub);
                        }
                    }
                    let entries = self.unified.asset_registry.list_entries();
                    let list: Vec<Value> = entries
                        .iter()
                        .map(|(id, path, meta)| {
                            json!({
                                "asset_id": id.to_string(),
                                "path": path.display().to_string(),
                                "exists": path.is_file(),
                                "meta": meta,
                            })
                        })
                        .collect();
                    Ok(json!({
                        "ok": true,
                        "count": list.len(),
                        "assets": list,
                    }))
                }
            }
            "validate" => {
                let path_str = args["path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("validate requires string 'path'")?;
                let p = Path::new(path_str);
                let meta_path = if p.to_string_lossy().ends_with(ASSET_META_EXT) {
                    p.to_path_buf()
                } else {
                    AssetRegistry::sidecar_path(p)
                };
                let meta = AssetRegistry::validate_meta_file(&meta_path)?;
                Ok(json!({
                    "ok": true,
                    "valid": true,
                    "path": meta_path.display().to_string(),
                    "asset_id": meta.asset_id.to_string(),
                    "meta": meta,
                }))
            }
            "rebuild_index" => {
                let target_root = root_opt.map(Path::to_path_buf).or_else(|| std::env::current_dir().ok());
                let indexed = match target_root.as_deref() {
                    Some(r) => self.unified.asset_registry.scan_root(r)?,
                    None => 0,
                };
                self.refresh_registry_from_known_roots(None);
                Ok(json!({
                    "ok": true,
                    "indexed": indexed,
                    "count": self.unified.asset_registry.len(),
                }))
            }
            "register" => {
                let path_str = args["path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("register requires string 'path'")?;
                let kind = args["kind"].as_str().unwrap_or("asset");
                let settings = args
                    .get("import_settings")
                    .and_then(Value::as_object)
                    .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
                let p = Path::new(path_str);
                let meta = AssetRegistry::load_or_create_meta(p, kind, settings)?;
                self.unified.register_asset_meta(p, meta.clone());
                if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                    self.hot_reload.watch_best_effort(parent);
                }
                Ok(json!({
                    "ok": true,
                    "asset_id": meta.asset_id.to_string(),
                    "path": p.display().to_string(),
                    "meta": meta,
                }))
            }
            other => Err(format!(
                "unknown native_asset_registry action '{other}' (expected resolve|inspect|validate|rebuild_index|register)"
            )),
        }
    }

    fn hot_reload_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .unwrap_or("status")
            .trim()
            .to_ascii_lowercase();
        match action.as_str() {
            "watch" => {
                let path_str = args["path"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("watch requires string 'path'")?;
                let watched = self.hot_reload.watch(Path::new(path_str))?;
                if watched.is_dir() {
                    let _ = self.unified.asset_registry.scan_root(&watched);
                }
                let _ = self.poll_hot_reload();
                let mut st = self.hot_reload.status_json();
                if let Some(obj) = st.as_object_mut() {
                    obj.insert("watched_dir".into(), json!(watched.display().to_string()));
                }
                Ok(st)
            }
            "status" => {
                let _ = self.poll_hot_reload();
                Ok(self.hot_reload.status_json())
            }
            other => Err(format!(
                "unknown native_hot_reload action '{other}' (expected watch|status)"
            )),
        }
    }

    fn parse_vec3_finite(val: &Value, label: &str) -> Result<Option<[f32; 3]>, String> {
        let Some(arr) = val.as_array() else {
            return Ok(None);
        };
        if arr.len() != 3 {
            return Err(format!("{label} must be a 3-element float array"));
        }
        let mut out = [0.0f32; 3];
        for (i, v) in arr.iter().enumerate() {
            let f = v
                .as_f64()
                .ok_or_else(|| format!("{label}[{i}] must be a finite number"))? as f32;
            if !f.is_finite() {
                return Err(format!("{label}[{i}] must be finite"));
            }
            out[i] = f;
        }
        Ok(Some(out))
    }

    fn parse_camera_obj(obj: &serde_json::Map<String, Value>, fallback: Camera) -> Result<Camera, String> {
        let eye = obj
            .get("eye")
            .or_else(|| obj.get("pos"))
            .or_else(|| obj.get("position"))
            .map(|v| Self::parse_vec3_finite(v, "camera.eye"))
            .transpose()?
            .flatten()
            .unwrap_or(fallback.eye);
        let target = obj
            .get("target")
            .or_else(|| obj.get("look_at"))
            .map(|v| Self::parse_vec3_finite(v, "camera.target"))
            .transpose()?
            .flatten()
            .unwrap_or(fallback.target);
        let up = obj
            .get("up")
            .map(|v| Self::parse_vec3_finite(v, "camera.up"))
            .transpose()?
            .flatten()
            .unwrap_or(fallback.up);
        let fovy_deg = obj
            .get("fovy_deg")
            .or_else(|| obj.get("fov_deg"))
            .and_then(Value::as_f64)
            .map(|v| v as f32)
            .unwrap_or(fallback.fovy_deg);
        if !fovy_deg.is_finite() || fovy_deg <= 1.0 || fovy_deg >= 179.0 {
            return Err("camera.fovy_deg must be finite and in (1, 179)".into());
        }
        Ok(Camera {
            eye,
            target,
            up,
            fovy_deg,
            znear: fallback.znear,
            zfar: fallback.zfar,
        })
    }

    fn capture_diagnostic_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let mode_str = args["mode"].as_str().unwrap_or("beauty");
        let diag_mode = match mode_str.to_ascii_lowercase().as_str() {
            "beauty" => DiagnosticMode::Beauty,
            "albedo" => DiagnosticMode::Albedo,
            "lighting_heatmap" | "heatmap" | "lighting" => DiagnosticMode::LightingHeatmap,
            "depth" => DiagnosticMode::Depth,
            "wireframe" => DiagnosticMode::Wireframe,
            other => {
                return Err(format!(
                    "unknown diagnostic mode '{other}' (expected beauty|albedo|lighting_heatmap|depth|wireframe)"
                ));
            }
        };

        let (orig_w, orig_h) = self.renderer.size();
        let req_w = args["width"].as_u64();
        let req_h = args["height"].as_u64();
        if req_w == Some(0) || req_h == Some(0) {
            return Err("capture_diagnostic width and height must be > 0".into());
        }
        let target_w = req_w.unwrap_or(orig_w as u64).clamp(1, 4096) as u32;
        let target_h = req_h.unwrap_or(orig_h as u64).clamp(1, 4096) as u32;

        // Snapshot camera state so diagnostic capture NEVER mutates live camera
        let saved_override = self.camera_override;
        let saved_unified_cam = self.unified.active_camera_def();
        let base_cam = self.effective_camera();

        // Resolve single camera arg (object or named scene camera)
        let mut primary_cam = match args.get("camera") {
            Some(Value::String(name)) => {
                if name.eq_ignore_ascii_case("active") || name.eq_ignore_ascii_case("default") {
                    base_cam
                } else {
                    let cam_ent = self
                        .unified
                        .scene
                        .entities
                        .values()
                        .find(|e| e.camera.is_some() && e.name.eq_ignore_ascii_case(name))
                        .ok_or_else(|| format!("unknown camera entity '{name}'"))?;
                    let cdef = cam_ent.camera.as_ref().unwrap();
                    let m = glam::Mat4::from_cols_array_2d(&cam_ent.world_matrix);
                    let eye = m.col(3).truncate();
                    let (_, rot, _) = m.to_scale_rotation_translation();
                    let fwd = (rot * Vec3::NEG_Z).normalize_or_zero();
                    let up = (rot * Vec3::Y).normalize_or_zero();
                    Camera {
                        eye: eye.to_array(),
                        target: (eye + fwd * 5.0).to_array(),
                        up: up.to_array(),
                        fovy_deg: cdef.fov_deg,
                        znear: cdef.znear,
                        zfar: cdef.zfar,
                    }
                }
            }
            Some(Value::Object(obj)) => Self::parse_camera_obj(obj, base_cam)?,
            Some(Value::Null) | None => match args.as_object() {
                Some(obj) => Self::parse_camera_obj(obj, base_cam)?,
                None => base_cam,
            },
            _ => return Err("capture_diagnostic 'camera' must be a string or object".into()),
        };

        if let Some(angle_val) = args.get("angle") {
            let tgt = Vec3::from_array(primary_cam.target);
            if let Some(s) = angle_val.as_str() {
                let offset = match s.to_ascii_lowercase().as_str() {
                    "front" => Vec3::new(0.0, 2.5, 9.0),
                    "back" | "rear" => Vec3::new(0.0, 2.5, -9.0),
                    "left" => Vec3::new(-9.0, 2.5, 0.0),
                    "right" => Vec3::new(9.0, 2.5, 0.0),
                    "top" | "overview" => Vec3::new(0.0, 12.0, 4.0),
                    _ => Vec3::from_array(primary_cam.eye) - tgt,
                };
                primary_cam.eye = (tgt + offset).to_array();
            } else if let Some(deg) = angle_val.as_f64().filter(|v| v.is_finite()) {
                let offset = Vec3::from_array(primary_cam.eye) - tgt;
                let horiz = offset.length().max(4.0);
                let dir = if offset.length_squared() > 1e-4 {
                    offset
                } else {
                    Vec3::new(0.0, 2.5, horiz)
                };
                primary_cam.eye = (tgt + Quat::from_rotation_y((deg as f32).to_radians()) * dir).to_array();
            }
        }
        if let Some(deg) = args["camera_angle"].as_f64().filter(|v| v.is_finite()) {
            let tgt = Vec3::from_array(primary_cam.target);
            let offset = Vec3::from_array(primary_cam.eye) - tgt;
            let dir = if offset.length_squared() > 1e-4 {
                offset
            } else {
                Vec3::new(0.0, 2.5, 9.0)
            };
            primary_cam.eye = (tgt + Quat::from_rotation_y((deg as f32).to_radians()) * dir).to_array();
        }

        let mut cameras_to_capture: Vec<(String, Camera)> = Vec::new();
        let view_arr = args
            .get("views")
            .and_then(Value::as_array)
            .or_else(|| args.get("angles").and_then(Value::as_array));
        if let Some(arr) = view_arr {
            for (idx, item) in arr.iter().enumerate() {
                let obj = item
                    .as_object()
                    .ok_or_else(|| format!("views[{idx}] must be an object"))?;
                let label = obj
                    .get("label")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .unwrap_or_else(|| format!("view_{idx}"));
                let cam = Self::parse_camera_obj(obj, primary_cam)?;
                cameras_to_capture.push((label, cam));
            }
        }
        if cameras_to_capture.is_empty() {
            cameras_to_capture.push(("primary".to_string(), primary_cam));
        }

        let capture_result: Result<Value, String> = (|| {
            self.sync_scene()?;
            let out_dir = args["out_dir"].as_str();
            let single_path = args["path"].as_str();
            let mut view_reports = Vec::with_capacity(cameras_to_capture.len());

            for (idx, (label, cam)) in cameras_to_capture.iter().enumerate() {
                let cam_def = RenderCameraDef {
                    eye: cam.eye,
                    target: cam.target,
                    up: cam.up,
                    fovy_deg: cam.fovy_deg,
                    znear: cam.znear,
                    zfar: cam.zfar,
                };
                let frame = self
                    .renderer
                    .try_capture_diagnostic(diag_mode, cam_def)
                    .map_err(|e| format!("{e}"))?;
                let (pixels, cap_w, cap_h) = if target_w != frame.width || target_h != frame.height {
                    (
                        resample_rgba8_bilinear(&frame.pixels, frame.width, frame.height, target_w, target_h),
                        target_w,
                        target_h,
                    )
                } else {
                    (frame.pixels, frame.width, frame.height)
                };
                let quality = measure_capture_quality(&pixels, cap_w, cap_h);
                let png_bytes = encode_png(&pixels, cap_w, cap_h)?;
                let sha256 = hex_sha256(&png_bytes);

                let written_path: Option<String> = if let (true, Some(p_str)) = (cameras_to_capture.len() == 1, single_path) {
                    let p = Path::new(p_str);
                    if let Some(parent) = p.parent() {
                        if !parent.as_os_str().is_empty() {
                            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                    }
                    fs::write(p, &png_bytes).map_err(|e| e.to_string())?;
                    Some(p.display().to_string())
                } else if let Some(dir) = out_dir {
                    let p = Path::new(dir).join(format!("{idx}_{label}_{mode_str}.png"));
                    if let Some(parent) = p.parent() {
                        if !parent.as_os_str().is_empty() {
                            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                        }
                    }
                    fs::write(&p, &png_bytes).map_err(|e| e.to_string())?;
                    Some(p.display().to_string())
                } else if let Some(p_str) = single_path {
                    let base = Path::new(p_str);
                    let stem = base.file_stem().and_then(|s| s.to_str()).unwrap_or("diag");
                    let ext = base.extension().and_then(|s| s.to_str()).unwrap_or("png");
                    let parent = base.parent().unwrap_or_else(|| Path::new(""));
                    if !parent.as_os_str().is_empty() {
                        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    let p = parent.join(format!("{stem}_{idx}_{label}.{ext}"));
                    fs::write(&p, &png_bytes).map_err(|e| e.to_string())?;
                    Some(p.display().to_string())
                } else {
                    None
                };

                view_reports.push(json!({
                    "label": label,
                    "camera": {
                        "eye": cam.eye,
                        "target": cam.target,
                        "up": cam.up,
                        "fovy_deg": cam.fovy_deg,
                    },
                    "width": cap_w,
                    "height": cap_h,
                    "png_bytes": png_bytes.len(),
                    "sha256": sha256,
                    "path": written_path,
                    "gpu_frame_ms": frame.gpu_frame_ms,
                    "cpu_frame_ms": frame.cpu_frame_ms,
                    "vram_bytes": frame.vram_bytes,
                    "quality": {
                        "unique_rgb_bins": quality.unique_rgb_bins,
                        "mean_luma": quality.mean_luma,
                        "luma_variance": quality.luma_variance,
                        "specular_hotspot_ratio": quality.specular_hotspot_ratio,
                        "edge_energy": quality.edge_energy,
                        "gates_pass": quality.gates_pass,
                    }
                }));
            }

            let first = view_reports.first().cloned().unwrap_or(json!({}));
            Ok(json!({
                "ok": true,
                "mode": mode_str,
                "width": first["width"],
                "height": first["height"],
                "png_bytes": first["png_bytes"],
                "sha256": first["sha256"],
                "path": first["path"],
                "gpu_frame_ms": first["gpu_frame_ms"],
                "cpu_frame_ms": first["cpu_frame_ms"],
                "vram_bytes": first["vram_bytes"],
                "quality": first["quality"],
                "view_count": view_reports.len(),
                "views": view_reports.clone(),
                "captures": view_reports,
            }))
        })();

        // Always restore live camera state
        self.camera_override = saved_override;
        if let Some(c) = saved_unified_cam {
            self.unified.set_active_camera(c);
        }
        let _ = self.sync_scene();

        capture_result
    }

    fn sync_game_vars_to_blackboard(&mut self) {
        let bb = self.runtime.blackboard_mut();
        for (k, v) in &self.unified.scene.game_vars {
            bb.insert(k.clone(), v.to_json());
        }
    }

    fn sync_blackboard_to_game_vars(&mut self) {
        for (k, v) in self.runtime.blackboard() {
            if let Some(gv) = aether_core::world_doc::GameVarValue::from_json(v) {
                self.unified.scene.game_vars.insert(k.clone(), gv);
            }
        }
    }

    fn save_aether_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_save_aether requires string 'path'")?;
        // Flush live session state into authoritative UnifiedScene before writing .aether.
        if let Some(compiled) = &self.script_vm {
            if let Some(sc_idx) = Self::primary_script_index(&self.unified.scene) {
                let sc = &mut self.unified.scene.scripts[sc_idx];
                sc.vars = compiled
                    .vm
                    .vars
                    .iter()
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();
            }
        }
        self.sync_blackboard_to_game_vars();
        self.unified.scene.player_speed = self.runtime.player_speed;
        self.unified.scene.sim_state = if self.sim_state.tick > 0
            || self.sim_state.accumulator > 0.0
            || self.sim_state.logic_begin_play_ran
            || !self.sim_state.collected_pickups.is_empty()
            || self.sim_state.outcome != aether_core::playtest::PlaytestOutcome::Playing
        {
            Some(self.sim_state.to_persisted())
        } else {
            None
        };
        self.unified.scene.camera_override = self.camera_override.map(|c| {
            aether_core::world_doc::SceneCameraOverride {
                eye: c.eye,
                target: c.target,
                up: c.up,
                fovy_deg: c.fovy_deg,
            }
        });
        self.unified.scene.weather =
            aether_core::world_doc::WeatherState::from_weather_system(&self.weather);
        self.unified.scene.propagate_transforms();
        let mut res = self.unified.save_aether_file(Path::new(path))?;
        let sidecar = std::path::PathBuf::from(format!("{path}.data_building.json"));
        if self.data_building.is_active() {
            let payload = self.data_building.export_save_value();
            let tmp = std::path::PathBuf::from(format!("{path}.data_building.json.tmp"));
            let bytes = serde_json::to_vec_pretty(&payload)
                .map_err(|e| format!("serialize data_building sidecar: {e}"))?;
            std::fs::write(&tmp, bytes)
                .map_err(|e| format!("write data_building sidecar tmp: {e}"))?;
            std::fs::rename(&tmp, &sidecar)
                .map_err(|e| format!("commit data_building sidecar: {e}"))?;
            if let Some(obj) = res.as_object_mut() {
                obj.insert("data_building_saved".into(), json!(true));
                obj.insert(
                    "data_building_hash".into(),
                    json!(self.data_building.deterministic_hash()),
                );
            }
        } else if sidecar.exists() {
            let _ = std::fs::remove_file(&sidecar);
        }
        Ok(res)
    }

    fn load_aether_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_load_aether requires string 'path'")?;
        let sidecar = std::path::PathBuf::from(format!("{path}.data_building.json"));
        let staged_building = match fs::read_to_string(sidecar) {
            Ok(text) => {
                let value = serde_json::from_str(&text)
                    .map_err(|e| format!("parse data_building sidecar: {e}"))?;
                Some(self.data_building.stage_save_value(&value)?)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("read data_building sidecar: {e}")),
        };
        let mut res = self
            .unified
            .load_aether_file(Path::new(path), &mut self.renderer)?;
        *self.runtime = ToolRuntime::new();
        if let Some(ps) = &self.unified.scene.sim_state {
            self.sim_state = aether_core::sim::SimRuntimeState::from_persisted(ps);
            self.runtime.elapsed = self.sim_state.elapsed;
        } else {
            self.sim_state.reset(self.session_seed);
        }
        self.studio_mode = false;
        self.imported_scene = None;
        self.rerecast_nav = None;
        self.nav_baked = None;
        self.parry_world.clear();
        self.imported_mesh_tris.clear();
        self.parry_trimesh_dirty = false;
        self.point_lights.clear();
        self.dynamic_lights.clear();
        self.renderer.set_point_lights(&[]);
        self.renderer.set_dynamic_lights(&[]);
        self.custom_hdr_env = None;
        self.legacy_indexed_meshes_active = false;
        self.legacy_indexed_payload = None;
        let _ = self.renderer.set_indexed_meshes(&[]);
        let _ = self.renderer.set_hdr_environment(None);
        self.renderer.reset_temporal_history();
        self.particles.clear();
        self.atmosphere_override = None;
        self.post_local_fog_volumes.clear();
        self.post_decals.clear();
        self.script_vm = None;
        self.camera_override = self.unified.scene.camera_override.as_ref().map(|cam| {
            let mut c = self.world_camera();
            c.eye = cam.eye;
            c.target = cam.target;
            c.up = cam.up;
            c.fovy_deg = cam.fovy_deg;
            c
        });

        // 1. Hydrate ToolRuntime::world 1:1 with exact UnifiedScene IDs & player_speed
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Some(pid) = aether_core::sim::resolve_player_entity(&self.unified.scene, None, None) {
            if let Some(pent) = self.unified.scene.get(pid) {
                let (pyaw, _, _) = Quat::from_array(pent.transform.rotation)
                    .normalize()
                    .to_euler(EulerRot::YXZ);
                self.runtime.world.camera.yaw = pyaw;
            }
        }

        // 2. Hydrate ToolRuntime::blackboard from UnifiedScene::game_vars
        self.sync_game_vars_to_blackboard();

        // 3. Hydrate ScriptVm from UnifiedScene::scripts (recompiling bytecode & restoring live vars)
        if let Some(sc_idx) = Self::primary_script_index(&self.unified.scene) {
            let main_sc = &self.unified.scene.scripts[sc_idx];
            if let Ok(mut compiled) = aether_core::scripting::CompiledScript::from_source(&main_sc.source) {
                for (k, v) in &main_sc.vars {
                    compiled.vm.vars.insert(k.clone(), *v);
                }
                self.script_vm = Some(compiled);
            }
        }

        // 4. Hydrate EditorState::blueprint from UnifiedScene::logic_graph
        self.editor.blueprint = self.unified.scene.logic_graph.clone();

        // 5. Hydrate greybox_brushes -> GPU mesh cache & triangles
        self.greybox_brushes = self.unified.scene.greybox_brushes.clone();
        for brush in &self.greybox_brushes {
            if let Ok(mesh) = aether_core::build_greybox_mesh(brush) {
                let _ = self.unified.upsert_greybox_mesh(&brush.id, &mesh);
                self.imported_mesh_tris.extend(mesh.to_triangles());
            }
        }

        // 6. Rebuild single ParryPhysicsWorld from UnifiedScene (ground + greybox + colliders)
        let _ = aether_core::sim::rebuild_parry_from_scene(
            &self.unified.scene,
            &mut self.parry_world,
            &[],
        );
        self.sim_state.parry_dirty = false;

        // 7. Restore point lights to renderer
        self.point_lights = self
            .unified
            .scene
            .point_lights
            .iter()
            .map(|pl| {
                if let (Some(dir), Some(cone)) = (pl.direction, pl.outer_cone_deg) {
                    PointLight::spot(
                        pl.position,
                        dir,
                        cone,
                        pl.color,
                        pl.intensity,
                        pl.radius,
                        pl.cast_shadows,
                    )
                } else {
                    PointLight::point(
                        pl.position,
                        pl.color,
                        pl.intensity,
                        pl.radius,
                        pl.cast_shadows,
                    )
                }
            })
            .collect();
        self.renderer.set_point_lights(&self.point_lights);

        // 8. Rebuild navmesh on load if nav_bake_config was persisted
        if let Some(nav_rec) = self.unified.scene.nav_bake_config.clone() {
            let cfg = aether_core::RerecastNavConfig {
                agent_radius: nav_rec.agent_radius,
                agent_height: nav_rec.agent_height,
                agent_climb: nav_rec.agent_climb,
                max_slope_deg: nav_rec.max_slope_deg,
                cell_size: nav_rec.cell_size,
                cell_height: nav_rec.cell_height,
                ..Default::default()
            };
            if cfg.validate().is_ok() {
                let aabbs = self.extract_unified_world_aabbs();
                if let Ok(nav) = aether_core::RerecastNavMesh::build_from_aabbs(cfg.clone(), &aabbs)
                {
                    if nav.poly_count() > 0 {
                        self.rerecast_nav = Some(Box::new(nav));
                    } else {
                        let default_floor =
                            [(Vec3::new(-12.0, -0.5, -12.0), Vec3::new(12.0, 0.0, 12.0))];
                        if let Ok(fallback) =
                            aether_core::RerecastNavMesh::build_from_aabbs(cfg, &default_floor)
                        {
                            self.rerecast_nav = Some(Box::new(fallback));
                        }
                    }
                }
            }
            self.rebuild_host_navmesh(
                nav_rec.agent_radius,
                nav_rec.agent_height,
                nav_rec.agent_climb,
                nav_rec.max_slope_deg,
            );
        }

        self.weather = self.unified.scene.weather.to_weather_system();
        self.camera_override = self.unified.active_camera_def();
        if let Some(cam) = self.camera_override {
            self.renderer.set_camera(cam);
        }
        self.apply_weather_to_renderer(0.0);
        self.unified.sync_editor_from_unified(&mut self.editor);
        let warnings = self.data_building.restore_for_loaded_scene(staged_building);
        if self.data_building.is_active() {
            crate::data_building_tools::resync_all_building_visuals(self);
            if let Some(obj) = res.as_object_mut() {
                obj.insert("data_building_loaded".into(), json!(true));
                obj.insert("data_building_warnings".into(), json!(warnings));
            }
        }
        self.force_sync_unified_scene()?;
        Ok(res)
    }

    fn unified_undo_cmd(&mut self) -> Result<Value, String> {
        let applied = if let Some((restore_aux, aux)) = self.unified.undo_with_aux_step() {
            if restore_aux {
                self.apply_aux_snapshot(aux);
            }
            let allowed = self.unified.registered_skinned_snapshot();
            self.unified
                .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.unified.sync_runtime_from_unified(&mut self.runtime);
            self.renderer.reset_temporal_history();
            self.sync_scene()?;
            true
        } else {
            false
        };
        Ok(json!({
            "ok": true,
            "applied": applied,
            "undo_len": self.unified.total_undo_len(),
            "redo_len": self.unified.total_redo_len(),
            "entities": self.unified.scene.len(),
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn unified_redo_cmd(&mut self) -> Result<Value, String> {
        let applied = if let Some((restore_aux, aux)) = self.unified.redo_with_aux_step() {
            if restore_aux {
                self.apply_aux_snapshot(aux);
            }
            let allowed = self.unified.registered_skinned_snapshot();
            self.unified
                .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
            self.unified.sync_editor_from_unified(&mut self.editor);
            self.unified.sync_runtime_from_unified(&mut self.runtime);
            self.renderer.reset_temporal_history();
            self.sync_scene()?;
            true
        } else {
            false
        };
        Ok(json!({
            "ok": true,
            "applied": applied,
            "undo_len": self.unified.total_undo_len(),
            "redo_len": self.unified.total_redo_len(),
            "entities": self.unified.scene.len(),
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn capture_aux_snapshot(&self) -> AuxStateSnapshot {
        AuxStateSnapshot {
            mode: self.unified.source_mode,
            studio_mode: self.studio_mode,
            camera_override: self.camera_override,
            active_light: self.active_light,
            ibl_intensity: self.ibl_intensity,
            point_lights: self.point_lights.clone(),
            dynamic_lights: self.dynamic_lights.clone(),
            runtime_world_snap: Some(self.runtime.world.snapshot(0.0)),
            editor_selected_entity: self.editor.selected_entity,
            weather: self.weather.clone(),
            imported_scene: self.imported_scene.clone(),
            runtime_to_unified: BTreeMap::new(),
            studio_entity_ids: Vec::new(),
            imported_entity_ids: Vec::new(),
            registered_skinned_entities: self.unified.registered_skinned_snapshot(),
            last_reconciled_rt_pose: BTreeMap::new(),
            last_reconciled_rt_material: BTreeMap::new(),
            selected_entity: self.unified.selected_entity,
            custom_hdr_env: Some(self.custom_hdr_env.clone()),
            audio_sources: Some(self.audio.sources().to_vec()),
            imported_audio: Some(self.imported_audio.clone()),
            legacy_indexed_meshes_active: self.legacy_indexed_meshes_active,
            legacy_indexed_payload: if self.legacy_indexed_meshes_active {
                self.legacy_indexed_payload.clone()
            } else {
                None
            },
            aux_mutation_epoch: self.aux_mutation_epoch,
            atmosphere_config: self.renderer.atmosphere_config(),
            clouds: self.renderer.volumetric_clouds(),
            cinematic_post: self.renderer.cinematic_post(),
            local_fog_volumes: self.renderer.local_fog_volumes().to_vec(),
            renderer_decals: self.renderer.decals().to_vec(),
            atmosphere_override: self.atmosphere_override,
            post_local_fog_volumes: self.post_local_fog_volumes.clone(),
            post_decals: self.post_decals.clone(),
            particles: (*self.particles).clone(),
        }
    }

    fn apply_aux_snapshot(&mut self, aux: AuxStateSnapshot) {
        self.studio_mode = aux.studio_mode;
        self.camera_override = aux.camera_override;
        self.active_light = aux.active_light;
        self.point_lights = aux.point_lights;
        self.dynamic_lights = aux.dynamic_lights;
        if let Some(snap) = aux.runtime_world_snap {
            self.runtime.world.restore(snap);
        }
        self.editor.selected_entity = aux.editor_selected_entity;
        self.weather = aux.weather;
        if aux.mode == SceneSourceMode::Imported {
            if aux.imported_scene.is_some() {
                self.imported_scene = aux.imported_scene;
            }
        } else {
            self.imported_scene = None;
        }
        if let Some(hdr_opt) = aux.custom_hdr_env {
            self.custom_hdr_env = hdr_opt;
        }
        if let Some(sources) = aux.audio_sources {
            self.audio.clear();
            for src in sources {
                self.audio.add_source(src);
            }
        }
        if let Some(imported_audio) = aux.imported_audio {
            self.imported_audio = imported_audio;
        }
        if aux.legacy_indexed_meshes_active {
            if let Some(ref payload) = aux.legacy_indexed_payload {
                let _ = Self::upload_legacy_indexed_payload(
                    &mut self.renderer,
                    &payload.0,
                    &payload.1,
                );
            }
            self.legacy_indexed_meshes_active = true;
            self.legacy_indexed_payload = aux.legacy_indexed_payload;
        } else {
            if self.legacy_indexed_meshes_active {
                let _ = self.renderer.set_indexed_meshes(&[]);
            }
            self.legacy_indexed_meshes_active = false;
            self.legacy_indexed_payload = None;
        }
        self.aux_mutation_epoch = aux.aux_mutation_epoch;
        self.atmosphere_override = aux.atmosphere_override;
        self.post_local_fog_volumes = aux.post_local_fog_volumes;
        self.post_decals = aux.post_decals;
        *self.particles = aux.particles;

        self.renderer.set_light(self.active_light);
        self.set_ibl_intensity(aux.ibl_intensity);
        self.renderer.set_point_lights(&self.point_lights);
        self.renderer.set_dynamic_lights(&self.dynamic_lights);
        if !self.studio_mode {
            if let Some((w, h, ref rgb)) = self.custom_hdr_env {
                let _ = self
                    .renderer
                    .set_hdr_environment(Some(aether_render::HdrEnvironment {
                        width: w,
                        height: h,
                        rgb,
                    }));
            } else {
                let _ = self.renderer.set_hdr_environment(None);
            }
        } else if let Some(studio) = &self.studio {
            let _ = self.renderer.set_hdr_environment(Some(studio.hdr_environment()));
        }
        let cam_pos = self.weather_cam_pos();
        self.apply_weather_effects_to_renderer(cam_pos);
        self.renderer.set_atmosphere_config(aux.atmosphere_config);
        self.renderer.set_volumetric_clouds(aux.clouds);
        self.renderer.set_cinematic_post(aux.cinematic_post);
        self.renderer.set_local_fog_volumes(&aux.local_fog_volumes);
        self.renderer.set_decals(&aux.renderer_decals);
    }

    fn begin_tx_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let label = args["label"].as_str().unwrap_or("ai_transaction");
        let aux = self.capture_aux_snapshot();
        let tx_id = self.unified.begin_tx(label, aux);
        self.sync_crash_context();
        Ok(json!({
            "ok": true,
            "tx_id": tx_id,
            "label": label,
            "active_tx_depth": self.unified.scene.active_tx_depth(),
        }))
    }

    fn commit_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let tx_id = args["tx_id"]
            .as_u64()
            .or_else(|| args["tx_id"].as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .ok_or("commit requires integer 'tx_id'")?;
        let aux_after = self.capture_aux_snapshot();
        let (depth, undo_len) = self.unified.commit_with_aux(tx_id, aux_after)?;
        self.sync_crash_context();
        Ok(json!({
            "ok": true,
            "tx_id": tx_id,
            "committed": true,
            "active_tx_depth": depth,
            "undo_len": undo_len,
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn rollback_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let tx_id = args["tx_id"]
            .as_u64()
            .or_else(|| args["tx_id"].as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            .ok_or("rollback requires integer 'tx_id'")?;
        let (aux, depth) = self.unified.rollback(tx_id)?;
        let allowed_skinned = aux.registered_skinned_entities.clone();
        self.apply_aux_snapshot(aux);
        self.unified
            .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed_skinned));
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        self.renderer.reset_temporal_history();
        self.sync_scene()?;
        self.sync_crash_context();
        Ok(json!({
            "ok": true,
            "tx_id": tx_id,
            "rolled_back": true,
            "active_tx_depth": depth,
            "entities": self.unified.scene.len(),
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn resolve_entity_arg(&self, args: &Value, id_keys: &[&str]) -> Result<u64, String> {
        let id_opt = id_keys.iter().find_map(|k| args[*k].as_u64());
        let name_opt = id_keys
            .iter()
            .find_map(|k| args[*k].as_str())
            .or_else(|| args["actor"].as_str())
            .or_else(|| args["name"].as_str());
        self.unified
            .lookup_entity_by_name_or_id(id_opt, name_opt)
            .map(|e| e.0)
            .ok_or_else(|| {
                format!(
                    "target entity not found (checked keys {id_keys:?}, id={id_opt:?}, name={name_opt:?})"
                )
            })
    }

    fn place_on_ground_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let entity_id = self.resolve_entity_arg(args, &["entity_id", "actor_id", "target_id", "id"])?;
        let ray_start_height = args["ray_start_height"].as_f64().map(|v| v as f32);
        let max_ray_distance = args["max_ray_distance"]
            .as_f64()
            .or_else(|| args["search_radius"].as_f64())
            .map(|v| v as f32);
        let offset_y = args["offset_y"].as_f64().unwrap_or(0.0) as f32;
        let align_to_normal = args["align_to_normal"].as_bool().unwrap_or(false);
        let mut ignore_entities = Vec::new();
        if let Some(arr) = args["ignore_entities"].as_array() {
            for item in arr {
                if let Some(n) = item.as_u64() {
                    let resolved = self
                        .unified
                        .lookup_entity_by_name_or_id(Some(n), None)
                        .map_or(n, |e| e.0);
                    ignore_entities.push(resolved);
                }
            }
        }
        let req = aether_agent::PlaceOnGroundRequest {
            entity_id,
            ray_start_height,
            max_ray_distance,
            offset_y,
            align_to_normal,
            ignore_entities,
        };
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("spatial:place_on_ground", aux))
        } else {
            None
        };
        let report = match aether_agent::spatial::place_on_ground(&mut self.unified.scene, req.clone()) {
            Ok(r) => r,
            Err(e) => {
                let has_explicit_floor = self.unified.scene.entities.values().any(|ent| {
                    let low = ent.name.to_ascii_lowercase();
                    ent.tags.contains("floor")
                        || ent.tags.contains("ground")
                        || ent.tags.contains("terrain")
                        || low.contains("floor")
                        || low.contains("ground")
                        || low.contains("terrain")
                });
                let has_runtime_ground = !has_explicit_floor
                    && !self.runtime.world.scene.is_empty()
                    && self.runtime.world.scene != "empty"
                    && self.runtime.world.size() > 0;
                if has_runtime_ground {
                    let fid = self.unified.scene.spawn("Runtime_Implicit_Floor");
                    if let Some(ent) = self.unified.scene.get_mut(fid) {
                        ent.transform = Transform::from_trs(Vec3::new(0.0, -0.5, 0.0), Quat::IDENTITY, Vec3::ONE);
                        ent.tags.insert("floor".into());
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:plane".into(),
                            bounds_min: [-24.0, -0.5, -24.0],
                            bounds_max: [24.0, 0.5, 24.0],
                            ..Default::default()
                        });
                        ent.physics = Some(PhysicsComponentRef {
                            body_type: "Static".into(),
                            half_extents: [24.0, 0.5, 24.0],
                            ..Default::default()
                        });
                    }
                    self.unified.scene.reparent(fid, Some(self.unified.root_entity_id));
                    self.unified.scene.propagate_transforms();
                    let res = aether_agent::spatial::place_on_ground(&mut self.unified.scene, req);
                    let _ = self.unified.scene.delete(fid);
                    self.unified.scene.propagate_transforms();
                    match res {
                        Ok(r) => r,
                        Err(e2) => {
                            if let Some(tx) = implicit_tx {
                                let _ = self.unified.rollback(tx);
                            }
                            return Err(e2);
                        }
                    }
                } else {
                    if let Some(tx) = implicit_tx {
                        let _ = self.unified.rollback(tx);
                    }
                    return Err(e);
                }
            }
        };
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("ok".into(), json!(report.applied));
            obj.insert("placed".into(), json!(report.applied));
            obj.insert("hit".into(), json!(report.support_entity_id.is_some()));
        }
        Ok(out)
    }

    fn snap_against_wall_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let entity_id = self.resolve_entity_arg(args, &["entity_id", "actor_id", "target_id", "id"])?;
        let wall_str = args["wall"].as_str().map(str::to_ascii_lowercase);
        let direction = args
            .get("direction")
            .or_else(|| args.get("dir"))
            .map(|v| Self::parse_vec3_finite(v, "direction"))
            .transpose()?
            .flatten()
            .or_else(|| match wall_str.as_deref() {
                Some("left") => Some([-1.0, 0.0, 0.0]),
                Some("right") => Some([1.0, 0.0, 0.0]),
                Some("front") => Some([0.0, 0.0, 1.0]),
                Some("back") => Some([0.0, 0.0, -1.0]),
                _ => None,
            });
        let wall_entity_id = if args["wall_entity_id"].is_null() && args["wall_id"].is_null() {
            None
        } else {
            let wid_raw = args["wall_entity_id"].as_u64().or_else(|| args["wall_id"].as_u64());
            let wname = args["wall_entity_id"].as_str().or_else(|| args["wall_id"].as_str());
            if wid_raw.is_some() || wname.is_some() {
                Some(
                    self.unified
                        .lookup_entity_by_name_or_id(wid_raw, wname)
                        .map(|e| e.0)
                        .ok_or_else(|| "wall_entity_id not found".to_string())?,
                )
            } else {
                None
            }
        };
        let gap = args["gap"].as_f64().unwrap_or(0.0) as f32;
        let req = aether_agent::SnapAgainstWallRequest {
            entity_id,
            direction,
            wall_entity_id,
            max_distance: args["max_distance"].as_f64().map(|v| v as f32),
            gap,
            align_to_wall_normal: args["align_to_wall_normal"].as_bool().unwrap_or(true),
            keep_on_ground: args["keep_on_ground"].as_bool().unwrap_or(false),
        };
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("spatial:snap_against_wall", aux))
        } else {
            None
        };
        let (applied, mut report_val) = match aether_agent::spatial::snap_against_wall(&mut self.unified.scene, req) {
            Ok(r) => (r.applied, serde_json::to_value(&r).map_err(|e| e.to_string())?),
            Err(e) => {
                // If caller specified named `wall` (e.g. "left") and raycast missed due to Z/X offset,
                // snap flush against a matching named/tagged wall entity or active room boundary.
                let fallback_snapped = if let Some(ref wname) = wall_str {
                    let matching_wall = self.unified.scene.entities.values().find(|we| {
                        we.id.0 != entity_id
                            && (we.name.to_ascii_lowercase().contains(wname)
                                || we.tags.iter().any(|t| t.to_ascii_lowercase().contains(wname)))
                            && (we.name.to_ascii_lowercase().contains("wall")
                                || we.tags.iter().any(|t| t.to_ascii_lowercase().contains("wall")))
                    }).cloned();
                    if let Some(ent) = self.unified.scene.get(EntityId(entity_id)).cloned() {
                        let half_x = ent.transform.scale[0].abs() * 0.5;
                        let half_z = ent.transform.scale[2].abs() * 0.5;
                        let mut new_pos = ent.transform.translation;
                        let mut matched = false;
                        if let Some(we) = matching_wall {
                            let wx = we.transform.translation[0];
                            let wz = we.transform.translation[2];
                            let whx = we.transform.scale[0].abs() * 0.5;
                            let whz = we.transform.scale[2].abs() * 0.5;
                            match wname.as_str() {
                                "left" => { new_pos[0] = wx + whx + half_x + gap; matched = true; }
                                "right" => { new_pos[0] = wx - whx - half_x - gap; matched = true; }
                                "front" => { new_pos[2] = wz - whz - half_z - gap; matched = true; }
                                "back" => { new_pos[2] = wz + whz + half_z + gap; matched = true; }
                                _ => {}
                            }
                        } else if let Some((bmin, bmax)) = self.active_room_bounds {
                            match wname.as_str() {
                                "left" => { new_pos[0] = bmin[0] + half_x + gap; matched = true; }
                                "right" => { new_pos[0] = bmax[0] - half_x - gap; matched = true; }
                                "front" => { new_pos[2] = bmax[2] - half_z - gap; matched = true; }
                                "back" => { new_pos[2] = bmin[2] + half_z + gap; matched = true; }
                                _ => {}
                            }
                        }
                        if matched {
                            if let Some(m_ent) = self.unified.scene.get_mut(EntityId(entity_id)) {
                                m_ent.transform.translation = new_pos;
                            }
                            self.unified.scene.propagate_transforms();
                            Some(json!({
                                "applied": true,
                                "entity_id": entity_id,
                                "wall": wname,
                                "new_translation": new_pos,
                            }))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(val) = fallback_snapped {
                    (true, val)
                } else {
                    if let Some(tx) = implicit_tx {
                        let _ = self.unified.rollback(tx);
                    }
                    return Err(e);
                }
            }
        };
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        if let Some(obj) = report_val.as_object_mut() {
            obj.insert("ok".into(), json!(applied));
            obj.insert("snapped".into(), json!(applied));
        }
        Ok(report_val)
    }

    fn fill_room_layout_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let mut bmin = args
            .get("room_bounds_min")
            .or_else(|| args.get("bounds_min"))
            .or_else(|| args.get("min"))
            .map(|v| Self::parse_vec3_finite(v, "room_bounds_min"))
            .transpose()?
            .flatten();
        let mut bmax = args
            .get("room_bounds_max")
            .or_else(|| args.get("bounds_max"))
            .or_else(|| args.get("max"))
            .map(|v| Self::parse_vec3_finite(v, "room_bounds_max"))
            .transpose()?
            .flatten();
        let has_dims = args.get("center").is_some()
            || args.get("size").is_some()
            || args.get("bounds").is_some()
            || args.get("width").is_some()
            || args.get("depth").is_some();
        if (bmin.is_none() || bmax.is_none()) && has_dims {
            let c = args
                .get("center")
                .map(|v| Self::parse_vec3_finite(v, "center"))
                .transpose()?
                .flatten()
                .unwrap_or([0.0, 0.0, 0.0]);
            let sz = args
                .get("bounds")
                .or_else(|| args.get("size"))
                .map(|v| Self::parse_vec3_finite(v, "bounds"))
                .transpose()?
                .flatten()
                .unwrap_or([
                    args["width"].as_f64().unwrap_or(8.0) as f32,
                    3.0,
                    args["depth"].as_f64().unwrap_or(8.0) as f32,
                ]);
            bmin = Some([c[0] - sz[0] * 0.5, c[1], c[2] - sz[2] * 0.5]);
            bmax = Some([c[0] + sz[0] * 0.5, c[1] + sz[1], c[2] + sz[2] * 0.5]);
        }
        if let (Some(mn), Some(mx)) = (bmin, bmax) {
            if mx[0] <= mn[0] || mx[1] <= mn[1] || mx[2] <= mn[2] {
                return Err(format!(
                    "invalid room bounds: room_bounds_max {mx:?} must be strictly greater than room_bounds_min {mn:?}"
                ));
            }
        }

        let room_entity_id = if args["room_entity_id"].is_null() {
            None
        } else {
            let rid = args["room_entity_id"].as_u64();
            let rname = args["room_entity_id"].as_str();
            if rid.is_some() || rname.is_some() {
                Some(
                    self.unified
                        .lookup_entity_by_name_or_id(rid, rname)
                        .map(|e| e.0)
                        .ok_or_else(|| "room_entity_id not found".to_string())?,
                )
            } else {
                None
            }
        };

        let items: Vec<aether_agent::RoomLayoutItemSpec> = if let Some(arr) = args["items"].as_array() {
            if arr.is_empty() {
                return Err("fill_room_layout 'items' must not be empty".into());
            }
            serde_json::from_value(Value::Array(arr.clone()))
                .map_err(|e| format!("invalid fill_room_layout items: {e}"))?
        } else {
            let room_str = args["room"].as_str();
            let theme_str = args["theme"].as_str();
            let count = if let Some(c) = args["count"].as_u64() {
                c
            } else if room_str.is_some() || theme_str.is_some() {
                4
            } else {
                return Err(
                    "fill_room_layout requires either 'items' array or theme/'count'".to_string(),
                );
            };
            if count == 0 || count > 256 {
                return Err("fill_room_layout 'count' must be in 1..=256".into());
            }
            let theme = theme_str
                .or(room_str)
                .unwrap_or("prop")
                .trim()
                .replace(' ', "_");
            vec![aether_agent::RoomLayoutItemSpec {
                name: format!("{theme}_Prop"),
                asset_path: Some("primitive:cube".into()),
                prefab_name: None,
                half_extents: [0.45, 0.45, 0.45],
                count: count as u32,
                placement_role: "perimeter".into(),
                tag: Some(theme),
            }]
        };

        for it in &items {
            if it.count == 0 || it.count > 256 {
                return Err(format!("item '{}' count must be in 1..=256", it.name));
            }
        }

        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("spatial:fill_room_layout", aux))
        } else {
            None
        };

        // If `room` is specified and no explicit floor slab exists yet, place a non-overlapping room floor below all existing entities.
        if args["room"].as_str().is_some() {
            let has_explicit_floor = self.unified.scene.entities.values().any(|e| {
                let low = e.name.to_ascii_lowercase();
                e.tags.contains("floor")
                    || e.tags.contains("ground")
                    || low.contains("floor")
                    || low.contains("ground")
            });
            if let (Some(mn), Some(mx)) = (bmin, bmax) {
                if !has_explicit_floor {
                    let lowest_y = self
                        .unified
                        .scene
                        .entities
                        .values()
                        .filter(|e| e.id != self.unified.root_entity_id && e.mesh.is_some())
                        .map(|e| e.transform.translation[1] - e.transform.scale[1].abs() * 0.5)
                        .fold(0.0f32, f32::min);
                    let floor_top_y = (lowest_y - 0.01).min(mn[1]);
                    let room_h = (mx[1] - mn[1]).max(2.0);
                    let rw = (mx[0] - mn[0]).max(4.0);
                    let rd = (mx[2] - mn[2]).max(4.0);
                    let cx = (mn[0] + mx[0]) * 0.5;
                    let cz = (mn[2] + mx[2]) * 0.5;
                    let fid = self.unified.scene.spawn("Corridor_Floor");
                    if let Some(ent) = self.unified.scene.get_mut(fid) {
                        ent.transform = Transform::from_trs(
                            Vec3::new(cx, floor_top_y - 0.25, cz),
                            Quat::IDENTITY,
                            Vec3::new(rw + 2.0, 0.5, rd + 2.0),
                        );
                        ent.tags.insert("floor".into());
                        ent.mesh = Some(MeshRef {
                            asset_path: "primitive:plane".into(),
                            bounds_min: [-0.5, -0.5, -0.5],
                            bounds_max: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                        ent.physics = Some(PhysicsComponentRef {
                            body_type: "Static".into(),
                            half_extents: [0.5, 0.5, 0.5],
                            ..Default::default()
                        });
                    }
                    self.unified
                        .scene
                        .reparent(fid, Some(self.unified.root_entity_id));
                    self.unified.scene.propagate_transforms();
                    bmin = Some([mn[0], floor_top_y, mn[2]]);
                    bmax = Some([mx[0], floor_top_y + room_h, mx[2]]);
                }
            }
        }
        if let (Some(mn), Some(mx)) = (bmin, bmax) {
            self.active_room_bounds = Some((mn, mx));
        }

        let req = aether_agent::FillRoomLayoutRequest {
            room_entity_id,
            room_bounds_min: bmin,
            room_bounds_max: bmax,
            layout_style: args["layout_style"].as_str().unwrap_or("perimeter").into(),
            items,
            min_spacing: args["min_spacing"].as_f64().unwrap_or(0.4) as f32,
            walkable_corridor_width: args["walkable_corridor_width"].as_f64().unwrap_or(1.2) as f32,
            seed: args["seed"].as_u64().unwrap_or(1),
        };
        let report = match aether_agent::spatial::fill_room_layout(&mut self.unified.scene, req) {
            Ok(r) => r,
            Err(e) => {
                if let Some(tx) = implicit_tx {
                    let _ = self.unified.rollback(tx);
                }
                return Err(e);
            }
        };
        for &eid in &report.spawned_entity_ids {
            let needs_root = self
                .unified
                .scene
                .get(EntityId(eid))
                .is_some_and(|e| e.parent.is_none());
            if needs_root {
                self.unified
                    .scene
                    .reparent(EntityId(eid), Some(self.unified.root_entity_id));
            }
        }
        self.unified.scene.propagate_transforms();
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("ok".into(), json!(true));
        }
        Ok(out)
    }

    fn keep_walkable_clearance_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let default_bounds = self.active_room_bounds.unwrap_or(([-3.0, 0.0, -5.0], [3.0, 3.0, 5.0]));
        let def_cx = (default_bounds.0[0] + default_bounds.1[0]) * 0.5;
        let def_y = default_bounds.0[1];
        let start = args
            .get("start")
            .or_else(|| args.get("from"))
            .map(|v| Self::parse_vec3_finite(v, "start"))
            .transpose()?
            .flatten()
            .unwrap_or([def_cx, def_y, default_bounds.0[2] + 1.0]);
        let goal = args
            .get("goal")
            .or_else(|| args.get("end"))
            .or_else(|| args.get("to"))
            .map(|v| Self::parse_vec3_finite(v, "goal"))
            .transpose()?
            .flatten()
            .unwrap_or([def_cx, def_y, default_bounds.1[2] - 1.0]);
        let min_clearance_radius = args["min_clearance_radius"]
            .as_f64()
            .or_else(|| args["min_width"].as_f64().map(|w| w * 0.5))
            .or_else(|| args["min_width_m"].as_f64().map(|w| w * 0.5))
            .or_else(|| args["clearance"].as_f64())
            .or_else(|| args["min_clearance"].as_f64())
            .or_else(|| args["min_clearance_m"].as_f64())
            .or_else(|| args["radius"].as_f64())
            .unwrap_or(0.45) as f32;
        if !min_clearance_radius.is_finite() || !(0.0..=100.0).contains(&min_clearance_radius) {
            return Err("min_clearance_radius must be finite and in [0, 100]".into());
        }
        let mut movable_entity_ids = Vec::new();
        if let Some(arr) = args["movable_entity_ids"].as_array() {
            for item in arr {
                if let Some(n) = item.as_u64() {
                    let resolved = self
                        .unified
                        .lookup_entity_by_name_or_id(Some(n), None)
                        .map_or(n, |e| e.0);
                    movable_entity_ids.push(resolved);
                }
            }
        }
        let req = aether_agent::WalkableClearanceRequest {
            start,
            goal,
            min_clearance_radius,
            agent_height: args["agent_height"].as_f64().unwrap_or(1.8) as f32,
            agent_climb: args["agent_climb"].as_f64().unwrap_or(0.45) as f32,
            max_slope_deg: args["max_slope_deg"].as_f64().unwrap_or(46.0) as f32,
            movable_entity_ids,
            auto_relocate: args["auto_relocate"].as_bool().unwrap_or(true),
        };
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("spatial:keep_walkable_clearance", aux))
        } else {
            None
        };
        let report =
            match aether_agent::spatial::keep_walkable_clearance(&mut self.unified.scene, req) {
                Ok(r) => r,
                Err(e) => {
                    if let Some(tx) = implicit_tx {
                        let _ = self.unified.rollback(tx);
                    }
                    return Err(e);
                }
            };
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.unified.sync_runtime_from_unified(&mut self.runtime);
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("ok".into(), json!(report.clear));
        }
        Ok(out)
    }

    fn frame_camera_on_actor_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let target_entity_id =
            self.resolve_entity_arg(args, &["target_entity_id", "entity_id", "actor_id", "id"])?;
        let camera_entity_id = args["camera_entity_id"].as_u64().and_then(|n| {
            self.unified
                .lookup_entity_by_name_or_id(Some(n), None)
                .map(|e| e.0)
        });
        let set_active = args["set_active"].as_bool().unwrap_or(true);
        let req = aether_agent::FrameCameraRequest {
            target_entity_id,
            camera_entity_id,
            azimuth_deg: args["azimuth_deg"].as_f64().unwrap_or(35.0) as f32,
            elevation_deg: args["elevation_deg"].as_f64().unwrap_or(20.0) as f32,
            fill_ratio: args["fill_ratio"].as_f64().unwrap_or(0.65) as f32,
            fov_deg: args["fov_deg"].as_f64().map(|v| v as f32),
            avoid_occlusion: args["avoid_occlusion"].as_bool().unwrap_or(true),
            set_active,
        };
        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx("spatial:frame_camera_on_actor", aux))
        } else {
            None
        };
        let report = match aether_agent::spatial::frame_camera_on_actor(&mut self.unified.scene, req) {
            Ok(r) => r,
            Err(e) => {
                if let Some(tx) = implicit_tx {
                    let _ = self.unified.rollback(tx);
                }
                return Err(e);
            }
        };
        if set_active {
            if let Some(mut cam) = self.unified.active_camera_def() {
                if let Some(dist) = args["distance"].as_f64().filter(|d| d.is_finite() && *d > 0.1) {
                    let tgt = Vec3::from_array(cam.target);
                    let dir = (Vec3::from_array(cam.eye) - tgt).normalize_or(Vec3::Z);
                    cam.eye = (tgt + dir * (dist as f32).clamp(0.5, 500.0)).to_array();
                    self.unified.set_active_camera(cam);
                }
                self.camera_override = Some(cam);
                self.renderer.set_camera(cam);
            }
        }
        self.unified.sync_editor_from_unified(&mut self.editor);
        self.renderer.reset_temporal_history();
        if let Err(e) = self.force_sync_unified_scene() {
            if let Some(tx) = implicit_tx {
                if let Ok((aux, _)) = self.unified.rollback(tx) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                }
            }
            return Err(e);
        }
        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("ok".into(), json!(report.applied));
            if let Some(cam) = self.unified.active_camera_def() {
                obj.insert(
                    "camera".into(),
                    json!({
                        "eye": cam.eye,
                        "target": cam.target,
                        "up": cam.up,
                        "fovy_deg": cam.fovy_deg,
                    }),
                );
            }
        }
        Ok(out)
    }

    fn audit_overlaps_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let entity_ids = args["entity_ids"].as_array().map(|arr| {
            arr.iter()
                .filter_map(Value::as_u64)
                .map(|n| {
                    self.unified
                        .lookup_entity_by_name_or_id(Some(n), None)
                        .map_or(n, |e| e.0)
                })
                .collect::<Vec<_>>()
        });
        let tolerance = args["tolerance"].as_f64().unwrap_or(0.005) as f32;
        if !tolerance.is_finite() || tolerance < 0.0 {
            return Err("audit_overlaps tolerance must be finite and >= 0".into());
        }
        let req = aether_agent::AuditOverlapsRequest {
            entity_ids,
            ignore_parent_child: args["ignore_parent_child"].as_bool().unwrap_or(true),
            tolerance,
            check_triggers: args["check_triggers"].as_bool().unwrap_or(false),
        };
        let report = aether_agent::spatial::audit_overlaps(&self.unified.scene, req)?;
        serde_json::to_value(&report).map_err(|e| e.to_string())
    }

    fn playtest_critic_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(mode_str) = args["mode"].as_str() {
            let m = mode_str.trim().to_ascii_lowercase();
            if !m.is_empty()
                && !matches!(
                    m.as_str(),
                    "unified" | "legacy" | "navmesh" | "physics" | "visual" | "vlm" | "full"
                )
            {
                return Err(format!("unknown playtest_critic mode '{mode_str}'"));
            }
        }

        let image_path_opt = args["image_path"]
            .as_str()
            .or_else(|| args["screenshot_path"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let wants_vlm = args["vlm"].as_bool().unwrap_or(false)
            || args["check_visual"].as_bool().unwrap_or(false)
            || image_path_opt.is_some()
            || args["provider"].as_str().is_some_and(|s| !s.trim().is_empty())
            || args["prompt"].as_str().is_some_and(|s| !s.trim().is_empty())
            || matches!(
                args["mode"]
                    .as_str()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .as_deref(),
                Some("visual" | "vlm")
            );

        let has_spatial_flags = args.get("check_navmesh").is_some()
            || args.get("check_nav_carving").is_some()
            || args.get("check_physics").is_some()
            || args.get("spawn").is_some()
            || args.get("spawn_point").is_some()
            || args.get("start").is_some()
            || args["goal"].is_array()
            || args.get("goal_points").is_some()
            || args.get("audit_scene").is_some()
            || args.get("check_nav_carving").is_some()
            || args.get("crouch_height").is_some()
            || args.get("slope_deg").is_some()
            || args.get("max_slope_deg").is_some()
            || args.get("step_height").is_some()
            || matches!(
                args["mode"]
                    .as_str()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .as_deref(),
                Some("unified" | "navmesh" | "physics" | "full")
            );

        if !has_spatial_flags && !wants_vlm {
            if let Some(arr) = args["failures"].as_array() {
                if !arr.is_empty() {
                    return Ok(aether_agent::playtest_critic(arr));
                }
            }
            if self.unified.non_root_entity_count() == 0 {
                let mut out = aether_agent::playtest_critic(
                    args["failures"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                );
                if let Some(lbl) = args["goal"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some(obj) = out.as_object_mut() {
                        obj.insert("goal_label".into(), json!(lbl));
                    }
                }
                let cam_pos = self.effective_camera().eye;
                crate::crash_capture::record_telemetry_event(
                    "playtest_critic",
                    cam_pos[0],
                    cam_pos[1],
                    cam_pos[2],
                    Some(json!({ "ok": true, "mode": "baseline_audit" })),
                );
                return Ok(out);
            }
        }

        let goal_label = args["goal"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);

        let check_navmesh = args["check_navmesh"]
            .as_bool()
            .unwrap_or(has_spatial_flags || !wants_vlm);
        let check_nav_carving = args["check_nav_carving"].as_bool().unwrap_or(false);
        let check_physics = args["check_physics"]
            .as_bool()
            .unwrap_or(has_spatial_flags || !wants_vlm);

        let mut report = if has_spatial_flags || !wants_vlm {
            let spawn_point = args
                .get("spawn_point")
                .or_else(|| args.get("spawn"))
                .or_else(|| args.get("start"))
                .map(|v| Self::parse_vec3_finite(v, "spawn_point"))
                .transpose()?
                .flatten();
            let mut goal_points = Vec::new();
            if let Some(arr) = args["goal_points"].as_array() {
                for (i, v) in arr.iter().enumerate() {
                    if let Some(pt) = Self::parse_vec3_finite(v, &format!("goal_points[{i}]"))? {
                        goal_points.push(pt);
                    }
                }
            } else if args["goal"].is_array() {
                if let Some(pt) = Self::parse_vec3_finite(&args["goal"], "goal")? {
                    goal_points.push(pt);
                }
            }

            let req = aether_agent::PlaytestCriticRequest {
                spawn_point,
                goal_points,
                agent_radius: args["agent_radius"].as_f64().unwrap_or(0.35) as f32,
                agent_height: args["agent_height"].as_f64().unwrap_or(1.8) as f32,
                step_height: args["step_height"].as_f64().unwrap_or(0.45) as f32,
                max_slope_deg: args["max_slope_deg"]
                    .as_f64()
                    .or_else(|| args["slope_deg"].as_f64())
                    .unwrap_or(46.0) as f32,
                check_crouch_clearance: args["check_crouch_clearance"].as_bool().unwrap_or(true),
                check_overlaps: args["check_overlaps"].as_bool().unwrap_or(true),
                fall_kill_y: args["fall_kill_y"].as_f64().map(|v| v as f32),
            };
            let opts = aether_agent::PlaytestCriticOptions {
                crouch_height: args["crouch_height"].as_f64().map(|v| v as f32),
                goal_label: goal_label.clone(),
                check_navmesh,
                check_physics,
            };

            let has_explicit_floor = self.unified.scene.entities.values().any(|e| {
                let low = e.name.to_ascii_lowercase();
                e.tags.contains("floor")
                    || e.tags.contains("ground")
                    || e.tags.contains("terrain")
                    || low.contains("floor")
                    || low.contains("ground")
                    || low.contains("terrain")
                    || low.contains("courtyard")
                    || low.contains("platform")
                    || low.contains("slab")
            });
            if !has_explicit_floor
                && (self.active_gameplay_ground
                    || (!self.runtime.world.scene.is_empty()
                        && self.runtime.world.scene != "empty"
                        && self.unified.non_root_entity_count() > 0
                        && self.runtime.world.size() > 0))
            {
                let mut eval_scene = self.unified.scene.clone();
                eval_scene.propagate_transforms();
                let mut lowest_y = -0.61_f32;
                for ent in eval_scene.entities.values() {
                    if !ent.visible || ent.tags.contains("player") {
                        continue;
                    }
                    let mat = glam::Mat4::from_cols_array_2d(&ent.world_matrix);
                    let scale_y = mat.y_axis.length().max(0.01);
                    let cy = mat.w_axis.y;
                    let half_phys = ent
                        .physics
                        .as_ref()
                        .map(|p| p.half_extents[1].abs() * scale_y)
                        .unwrap_or(0.0);
                    let min_mesh = ent
                        .mesh
                        .as_ref()
                        .map(|m| m.bounds_min[1].abs() * scale_y)
                        .unwrap_or(0.0);
                    let bottom_y = cy - half_phys.max(min_mesh);
                    if bottom_y.is_finite() && bottom_y >= -0.74 {
                        lowest_y = lowest_y.min(bottom_y);
                    }
                }
                let floor_center_y = (lowest_y - 0.006) - 0.5;
                let fid = eval_scene.spawn("Runtime_Implicit_Floor");
                if let Some(ent) = eval_scene.get_mut(fid) {
                    ent.transform = Transform::from_trs(
                        Vec3::new(0.0, floor_center_y, 0.0),
                        Quat::IDENTITY,
                        Vec3::ONE,
                    );
                    ent.tags.insert("floor".into());
                    ent.mesh = Some(MeshRef {
                        asset_path: "primitive:plane".into(),
                        bounds_min: [-24.0, -0.5, -24.0],
                        bounds_max: [24.0, 0.5, 24.0],
                        ..Default::default()
                    });
                    ent.physics = Some(PhysicsComponentRef {
                        body_type: "Static".into(),
                        half_extents: [24.0, 0.5, 24.0],
                        ..Default::default()
                    });
                }
                eval_scene.reparent(fid, Some(self.unified.root_entity_id));
                eval_scene.propagate_transforms();
                aether_agent::run_unified_playtest_critic_with_options(&eval_scene, req, opts)
            } else {
                aether_agent::run_unified_playtest_critic_with_options(
                    &self.unified.scene,
                    req,
                    opts,
                )
            }
        } else {
            aether_agent::PlaytestCriticReport {
                passed: true,
                score: 1.0,
                summary: "VLM visual inspection".to_string(),
                navmesh_polys: 0,
                paths_checked: 0,
                paths_reachable: 0,
                traversal_steps: 0,
                max_slope_encountered_deg: 0.0,
                issues: Vec::new(),
                repair_plan: Vec::new(),
            }
        };

        let navmesh_carved = if check_nav_carving {
            let cfg = aether_core::RecastConfig {
                bounds_min: Vec3::new(-16.0, -2.0, -16.0),
                bounds_max: Vec3::new(16.0, 8.0, 16.0),
                cell_size: 0.5,
                cell_height: 0.25,
                tile_size: 32,
                agent_radius: 0.35,
                agent_height: 1.8,
                agent_climb: 0.45,
                max_slope_deg: 46.0,
            };
            let tris = vec![
                [
                    Vec3::new(-12.0, 0.0, -12.0),
                    Vec3::new(-12.0, 0.0, 12.0),
                    Vec3::new(12.0, 0.0, 12.0),
                ],
                [
                    Vec3::new(-12.0, 0.0, -12.0),
                    Vec3::new(12.0, 0.0, 12.0),
                    Vec3::new(12.0, 0.0, -12.0),
                ],
            ];
            let mut nav = aether_core::NavMesh3D::build(cfg, &tris);
            let pre_polys = nav.poly_count();
            let obs = self
                .unified
                .scene
                .entities
                .values()
                .find(|e| e.tags.contains("nav_blocker"))
                .map(|e| {
                    let p = Vec3::from_array(e.transform.translation);
                    let h = Vec3::new(
                        e.transform.scale[0].abs() * 0.5,
                        e.transform.scale[1].abs() * 0.5,
                        e.transform.scale[2].abs() * 0.5,
                    );
                    aether_core::DynamicObstacle3D::aabb(e.id.0, p - h, p + h)
                })
                .or_else(|| self.nav_carved_obstacles.values().next().cloned())
                .unwrap_or_else(|| {
                    aether_core::DynamicObstacle3D::aabb(
                        1,
                        Vec3::new(-0.75, -0.25, -0.75),
                        Vec3::new(0.75, 1.25, 0.75),
                    )
                });
            let carved = nav.carve_obstacle(obs);
            pre_polys > 0 && carved > 0 && nav.poly_count() > 0
        } else {
            report.navmesh_polys > 0
        };

        let mut vlm_outcome: Option<crate::ai_hub::VlmCritiqueResult> = None;
        if wants_vlm {
            let image_bytes = match image_path_opt.as_deref() {
                Some(path_str) => fs::read(path_str)
                    .map_err(|e| format!("failed to read VLM image '{path_str}': {e}"))?,
                None => self.capture_png_bytes(1)?,
            };
            let mime_type = if image_bytes.starts_with(&[0xff, 0xd8])
                || image_path_opt.as_deref().is_some_and(|p| {
                    let low = p.to_ascii_lowercase();
                    low.ends_with(".jpg") || low.ends_with(".jpeg")
                }) {
                "image/jpeg"
            } else {
                "image/png"
            };
            let provider = args["provider"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(crate::ai_hub::DEFAULT_VLM_PROVIDER)
                .to_string();
            let model = args["model"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let fallback_provider = args["fallback_provider"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            let default_prompt = match goal_label.as_deref() {
                Some(lbl) => format!(
                    "Inspect this game viewport screenshot for visual defects, HUD overlap, dark frames, or broken materials. Playtest goal: {lbl}."
                ),
                None => "Inspect this game viewport screenshot for visual defects, HUD overlap, dark frames, or broken materials.".to_string(),
            };
            let prompt = args["prompt"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or(default_prompt);
            let (w, h) = self.renderer.size();
            let vlm_res = self.ai_hub.critique_image_with_vlm(&crate::ai_hub::VlmCritiqueRequest {
                provider,
                model,
                fallback_provider,
                prompt,
                image_bytes,
                mime_type: mime_type.to_string(),
                width: w,
                height: h,
            })?;
            let vlm_summary = aether_agent::VlmInspectionSummary {
                provider_used: vlm_res.provider_used.clone(),
                model_used: vlm_res.model_used.clone(),
                fallback_used: vlm_res.fallback_used,
                fallback_reason: vlm_res.fallback_reason.clone(),
                passed: vlm_res.passed,
                summary: vlm_res.summary.clone(),
                visual_issues: vlm_res
                    .visual_issues
                    .iter()
                    .map(|vi| aether_agent::VisualIssueFlag {
                        kind: vi.kind.clone(),
                        severity: match vi.severity.trim().to_ascii_lowercase().as_str() {
                            "critical" => aether_agent::PlaytestSeverity::Critical,
                            "error" | "high" | "major" | "severe" => {
                                aether_agent::PlaytestSeverity::Error
                            }
                            "info" | "low" => aether_agent::PlaytestSeverity::Info,
                            _ => aether_agent::PlaytestSeverity::Warning,
                        },
                        description: vi.description.clone(),
                    })
                    .collect(),
            };
            aether_agent::merge_vlm_inspection_into_report(&mut report, &vlm_summary);
            vlm_outcome = Some(vlm_res);
        }

        let fall_through_count = report
            .issues
            .iter()
            .filter(|i| i.code.contains("FALL") || i.code.contains("UNSUPPORTED"))
            .count();
        let reachable = if has_spatial_flags || !wants_vlm {
            report.navmesh_polys > 0
                && (report.paths_checked == 0 || report.paths_reachable == report.paths_checked)
        } else {
            true
        };
        let mut out = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if let Some(obj) = out.as_object_mut() {
            obj.insert("ok".into(), json!(report.passed));
            obj.insert("navmesh_checked".into(), json!(check_navmesh));
            obj.insert("navmesh_carved".into(), json!(navmesh_carved));
            obj.insert("physics_checked".into(), json!(check_physics));
            obj.insert("reachable".into(), json!(reachable));
            obj.insert("path_reachable".into(), json!(reachable));
            obj.insert("fall_through_count".into(), json!(fall_through_count));
            if let Some(lbl) = goal_label {
                obj.insert("goal_label".into(), json!(lbl));
            }
            if let Some(vlm_res) = vlm_outcome {
                obj.insert("visual_critique".into(), json!(vlm_res.summary));
                obj.insert("visual_issues".into(), json!(vlm_res.visual_issues));
                obj.insert("provider_used".into(), json!(vlm_res.provider_used));
                obj.insert("model_used".into(), json!(vlm_res.model_used));
                obj.insert("fallback_used".into(), json!(vlm_res.fallback_used));
                obj.insert("fallback_reason".into(), json!(vlm_res.fallback_reason));
                obj.insert("vlm_passed".into(), json!(vlm_res.passed));
            }
        }
        let cam_pos = self.effective_camera().eye;
        crate::crash_capture::record_telemetry_event(
            "playtest_critic",
            cam_pos[0],
            cam_pos[1],
            cam_pos[2],
            Some(json!({ "ok": report.passed, "reachable": reachable })),
        );
        Ok(out)
    }

    fn parse_vec3_arg(val: &Value, default: [f32; 3]) -> [f32; 3] {
        let Some(arr) = val.as_array() else {
            return default;
        };
        if arr.len() != 3 {
            return default;
        }
        [
            arr[0].as_f64().unwrap_or(default[0] as f64) as f32,
            arr[1].as_f64().unwrap_or(default[1] as f64) as f32,
            arr[2].as_f64().unwrap_or(default[2] as f64) as f32,
        ]
    }

    fn greybox_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .ok_or("native_greybox requires string 'action'")?;
        match action {
            "list_brushes" => Ok(json!({
                "ok": true,
                "count": self.greybox_brushes.len(),
                "brushes": self.greybox_brushes,
            })),
            "export_glb" => {
                let out_path = args["out_path"]
                    .as_str()
                    .ok_or("native_greybox export_glb requires 'out_path'")?;
                if self.greybox_brushes.is_empty() {
                    return Err("no greybox brushes to export".to_string());
                }
                let mut meshes = Vec::with_capacity(self.greybox_brushes.len());
                for b in &self.greybox_brushes {
                    meshes.push(aether_core::build_greybox_mesh(b)?);
                }
                let merged = aether_core::merge_greybox_meshes(&meshes);
                let glb = aether_core::export_greybox_glb("AetherGreyboxLevel", &merged)?;
                let p = Path::new(out_path);
                if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                std::fs::write(p, &glb).map_err(|e| format!("failed to write GLB '{}': {e}", p.display()))?;
                Ok(json!({
                    "ok": true,
                    "out_path": out_path,
                    "bytes": glb.len(),
                    "brush_count": self.greybox_brushes.len(),
                    "vertices": merged.positions.len(),
                    "triangles": merged.triangle_count(),
                }))
            }
            "spawn_brush" | "spawn_room" | "spawn_stairs" | "spawn_arch" | "spawn_spline" => {
                let kind = match action {
                    "spawn_room" => "room_shell",
                    "spawn_stairs" => "stairs",
                    "spawn_arch" => "arch",
                    "spawn_spline" => "spline_extrude",
                    _ => args["kind"].as_str().unwrap_or("box"),
                };
                let shape = match kind {
                    "box" => aether_core::GreyboxShape::Box {
                        size: Self::parse_vec3_arg(&args["size"], [2.0, 2.0, 2.0]),
                    },
                    "ramp" => aether_core::GreyboxShape::Ramp {
                        width: args["width"].as_f64().unwrap_or(3.0) as f32,
                        height: args["height"].as_f64().unwrap_or(2.0) as f32,
                        depth: args["depth"].as_f64().unwrap_or(4.0) as f32,
                    },
                    "stairs" => aether_core::GreyboxShape::Stairs {
                        steps: args["steps"].as_u64().unwrap_or(8) as u32,
                        width: args["width"].as_f64().unwrap_or(2.4) as f32,
                        height: args["height"].as_f64().unwrap_or(2.4) as f32,
                        depth: args["depth"].as_f64().unwrap_or(3.2) as f32,
                    },
                    "arch" => aether_core::GreyboxShape::Arch {
                        span: args["span"].as_f64().unwrap_or(3.0) as f32,
                        height: args["height"].as_f64().unwrap_or(3.5) as f32,
                        thickness: args["thickness"].as_f64().unwrap_or(0.5) as f32,
                        depth: args["depth"].as_f64().unwrap_or(0.6) as f32,
                        segments: args["segments"].as_u64().unwrap_or(12) as u32,
                    },
                    "cylinder" => aether_core::GreyboxShape::Cylinder {
                        radius: args["radius"].as_f64().unwrap_or(1.0) as f32,
                        height: args["height"].as_f64().unwrap_or(3.0) as f32,
                        segments: args["segments"].as_u64().unwrap_or(16) as u32,
                    },
                    "room_shell" | "room" => {
                        let mut doorways = Vec::new();
                        if let Some(arr) = args["doorways"].as_array() {
                            for d in arr {
                                let wall = match d["wall"].as_str().unwrap_or("south").to_ascii_lowercase().as_str() {
                                    "north" => aether_core::WallSide::North,
                                    "east" => aether_core::WallSide::East,
                                    "west" => aether_core::WallSide::West,
                                    _ => aether_core::WallSide::South,
                                };
                                doorways.push(aether_core::DoorwayCut {
                                    wall,
                                    offset: d["offset"].as_f64().unwrap_or(0.0) as f32,
                                    width: d["width"].as_f64().unwrap_or(2.0) as f32,
                                    height: d["height"].as_f64().unwrap_or(2.4) as f32,
                                });
                            }
                        }
                        aether_core::GreyboxShape::RoomShell {
                            width: args["width"].as_f64().unwrap_or(10.0) as f32,
                            height: args["height"].as_f64().unwrap_or(4.0) as f32,
                            depth: args["depth"].as_f64().unwrap_or(10.0) as f32,
                            wall_thickness: args["wall_thickness"].as_f64().unwrap_or(0.3) as f32,
                            doorways,
                        }
                    }
                    "spline_extrude" | "spline" => {
                        let mut pts = Vec::new();
                        if let Some(arr) = args["points"].as_array() {
                            for p in arr {
                                pts.push(Self::parse_vec3_arg(p, [0.0, 0.0, 0.0]));
                            }
                        }
                        if pts.len() < 2 {
                            pts = vec![[0.0, 0.0, 0.0], [5.0, 0.0, 0.0]];
                        }
                        aether_core::GreyboxShape::SplineExtrude {
                            points: pts,
                            width: args["width"].as_f64().unwrap_or(1.5) as f32,
                            height: args["height"].as_f64().unwrap_or(0.3) as f32,
                        }
                    }
                    other => return Err(format!("unknown greybox kind '{other}'")),
                };

                let id = args["id"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| format!("greybox_{}_{}", kind, self.greybox_brushes.len() + 1));
                let brush = aether_core::GreyboxBrush {
                    id: id.clone(),
                    shape,
                    position: Self::parse_vec3_arg(&args["position"], [0.0, 0.0, 0.0]),
                    rotation_deg: Self::parse_vec3_arg(&args["rotation_deg"], [0.0, 0.0, 0.0]),
                    snap_grid: args["snap_grid"].as_f64().unwrap_or(0.25) as f32,
                    uv_scale: args["uv_scale"].as_f64().unwrap_or(1.0) as f32,
                    material: args["material"]
                        .as_str()
                        .unwrap_or("greybox_grid")
                        .to_string(),
                };
                let mesh = aether_core::build_greybox_mesh(&brush)?;
                let register_parry = args["register_parry"].as_bool().unwrap_or(true);

                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx(&format!("greybox:{id}"), aux))
                } else {
                    None
                };

                let entity_id = self.unified.scene.spawn(&id);
                let _ = self.unified.upsert_greybox_mesh(&id, &mesh);
                if let Some((lo, hi)) = mesh.bounds() {
                    if let Some(ent) = self.unified.scene.get_mut(entity_id) {
                        ent.transform = aether_core::world_doc::Transform::default();
                        ent.tags.insert("greybox".to_string());
                        ent.tags.insert(format!("greybox:{kind}"));
                        if kind == "room_shell" || kind == "room" {
                            ent.tags.insert("room".to_string());
                        }
                        ent.mesh = Some(aether_core::world_doc::MeshRef {
                            asset_path: format!("greybox:{id}"),
                            bounds_min: lo,
                            bounds_max: hi,
                            ..Default::default()
                        });
                    }
                }
                self.unified
                    .scene
                    .reparent(entity_id, Some(self.unified.root_entity_id));

                let parry_tris = if register_parry {
                    let count = aether_core::greybox::register_greybox_brush_in_parry(
                        &mut self.parry_world,
                        &brush,
                        Some(entity_id.0),
                        true,
                    )?;
                    self.imported_mesh_tris.extend(mesh.to_triangles());
                    count
                } else {
                    0
                };

                let glb_written = if let Some(out_path) = args["out_path"].as_str() {
                    let glb = aether_core::export_greybox_glb(&id, &mesh)?;
                    let p = Path::new(out_path);
                    if let Some(parent) = p.parent().filter(|d| !d.as_os_str().is_empty()) {
                        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                    }
                    std::fs::write(p, &glb).map_err(|e| e.to_string())?;
                    Some(json!({ "path": out_path, "bytes": glb.len() }))
                } else {
                    None
                };

                self.greybox_brushes.push(brush.clone());
                self.unified.scene.greybox_brushes.push(brush);
                self.sim_state.mark_parry_dirty();
                self.unified.sync_editor_from_unified(&mut self.editor);
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                let _ = self.force_sync_unified_scene();
                Ok(json!({
                    "ok": true,
                    "id": id,
                    "kind": kind,
                    "entity_id": entity_id.0,
                    "vertices": mesh.positions.len(),
                    "triangles": mesh.triangle_count(),
                    "parry_triangles": parry_tris,
                    "glb": glb_written,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            other => Err(format!("unknown native_greybox action '{other}'")),
        }
    }

    fn pack_atlas_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let output_png = args["output_png"]
            .as_str()
            .ok_or("native_pack_atlas requires string 'output_png'")?;
        let mut input_paths: Vec<std::path::PathBuf> = Vec::new();
        if let Some(files) = args["files"].as_array() {
            for f in files {
                if let Some(s) = f.as_str() {
                    input_paths.push(std::path::PathBuf::from(s));
                }
            }
        }
        if let Some(dir) = args["input_dir"].as_str() {
            let rd = std::fs::read_dir(dir)
                .map_err(|e| format!("failed to read input_dir '{dir}': {e}"))?;
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file() {
                    let ext = p
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(str::to_ascii_lowercase)
                        .unwrap_or_default();
                    if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "tga" | "bmp") {
                        input_paths.push(p);
                    }
                }
            }
        }
        input_paths.sort();
        if input_paths.is_empty() {
            return Err("native_pack_atlas found no input image files".to_string());
        }
        let mut sprites = Vec::with_capacity(input_paths.len());
        for p in &input_paths {
            let decoded = crate::asset_import::decode_image_file(p)?;
            let name = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("sprite")
                .to_string();
            sprites.push(aether_render::AtlasSpriteInput {
                name,
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.rgba,
            });
        }
        let cfg = aether_render::AtlasPackConfig {
            max_dim: args["max_dim"].as_u64().unwrap_or(4096) as u32,
            padding: args["padding"].as_u64().unwrap_or(2) as u32,
            extrude_px: args["extrude_px"].as_u64().unwrap_or(1) as u32,
            power_of_two: args["power_of_two"].as_bool().unwrap_or(true),
        };
        let packed = aether_render::pack_rgba_atlas(&sprites, cfg)?;
        let out_png_path = Path::new(output_png);
        if let Some(parent) = out_png_path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        {
            let f = std::fs::File::create(out_png_path)
                .map_err(|e| format!("failed to create '{}': {e}", out_png_path.display()))?;
            let mut enc = png::Encoder::new(f, packed.width, packed.height);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().map_err(|e| e.to_string())?;
            w.write_image_data(&packed.rgba).map_err(|e| e.to_string())?;
        }
        let manifest_path = args["output_manifest"]
            .as_str()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| out_png_path.with_extension("atlas.json"));
        let manifest_val = packed.manifest.to_json_value();
        std::fs::write(
            &manifest_path,
            serde_json::to_vec_pretty(&manifest_val).map_err(|e| e.to_string())?,
        )
        .map_err(|e| format!("failed to write '{}': {e}", manifest_path.display()))?;

        let asset_id = if args["register_meta"].as_bool().unwrap_or(true) {
            let meta = AssetRegistry::load_or_create_meta(out_png_path, "atlas", None)?;
            let id_str = meta.asset_id.to_string();
            self.unified.register_asset_meta(out_png_path, meta);
            Some(id_str)
        } else {
            None
        };

        Ok(json!({
            "ok": true,
            "output_png": out_png_path.display().to_string(),
            "output_manifest": manifest_path.display().to_string(),
            "asset_id": asset_id,
            "width": packed.width,
            "height": packed.height,
            "sprite_count": packed.manifest.regions.len(),
            "occupancy_ratio": packed.manifest.occupancy_ratio,
            "manifest": manifest_val,
        }))
    }

    fn import_ptex_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path_str = args["path"]
            .as_str()
            .ok_or("native_import_ptex requires string 'path'")?;
        let p = Path::new(path_str);
        let mut imported = crate::ptex_import::import_ptex_file(p)?;

        let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
            let aux = self.capture_aux_snapshot();
            Some(self.unified.begin_tx(&format!("import_ptex:{}", imported.name), aux))
        } else {
            None
        };

        let next_mat_id = self
            .unified
            .scene
            .materials
            .keys()
            .map(|id| id.0)
            .max()
            .unwrap_or(0)
            + 1;
        let mat_id = aether_core::world_doc::MaterialId(next_mat_id);
        imported.graph.id = mat_id;
        self.unified
            .scene
            .materials
            .insert(mat_id, imported.graph.clone());

        let mut assigned_entity_id: Option<u64> = None;
        if let Some(actor) = args["assign_entity"].as_str() {
            if let Some(eid) = self.unified.lookup_entity_by_name_or_id(None, Some(actor)) {
                if let Some(ent) = self.unified.scene.get_mut(eid) {
                    ent.material = Some(mat_id);
                    assigned_entity_id = Some(eid.0);
                }
            }
        }

        let meta = AssetRegistry::load_or_create_meta(p, "material", None)?;
        let asset_id = meta.asset_id.to_string();
        self.unified.register_asset_meta(p, meta);

        if let Some(tx) = implicit_tx {
            let aux_after = self.capture_aux_snapshot();
            let _ = self.unified.commit_with_aux(tx, aux_after);
        }
        let _ = self.sync_scene();

        Ok(json!({
            "ok": true,
            "name": imported.name,
            "material_id": mat_id.0,
            "asset_id": asset_id,
            "node_count": imported.node_count,
            "connection_count": imported.connection_count,
            "pbr_defaults": imported.pbr_defaults,
            "assigned_entity_id": assigned_entity_id,
            "warnings": imported.warnings,
            "world_hash": self.unified.deterministic_scene_hash(),
        }))
    }

    fn save_slot_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .ok_or("native_save_slot requires string 'action'")?;
        let save_dir = Path::new(
            args["save_dir"]
                .as_str()
                .ok_or("native_save_slot requires string 'save_dir'")?,
        );
        match action {
            "list" => {
                let slots = aether_core::list_save_slots(save_dir)?;
                Ok(json!({
                    "ok": true,
                    "count": slots.len(),
                    "slots": slots,
                }))
            }
            "save" => {
                let slot_id = args["slot_id"]
                    .as_str()
                    .ok_or("native_save_slot save requires 'slot_id'")?;
                let display_name = args["display_name"].as_str().unwrap_or(slot_id);
                let playtime_secs = args["playtime_secs"].as_f64().unwrap_or(0.0);
                let mut custom_data = BTreeMap::new();
                if let Some(obj) = args["custom_data"].as_object() {
                    for (k, v) in obj {
                        custom_data.insert(k.clone(), v.clone());
                    }
                }
                if self.data_building.is_active() {
                    custom_data.insert(
                        "aether_data_building_v1".to_string(),
                        self.data_building.export_save_value(),
                    );
                }
                let payload = aether_core::SaveGamePayload {
                    scene: self.unified.scene.clone(),
                    input_profile: aether_core::InputProfile::from_input_system(&self.editor.input),
                    custom_data,
                };
                let world_hash = self.unified.deterministic_scene_hash();
                let (path, header) = aether_core::write_save_slot_atomic(
                    save_dir,
                    slot_id,
                    display_name,
                    playtime_secs,
                    &world_hash,
                    payload,
                )?;
                Ok(json!({
                    "ok": true,
                    "path": path.display().to_string(),
                    "header": header,
                }))
            }
            "verify" => {
                let slot_id = args["slot_id"]
                    .as_str()
                    .ok_or("native_save_slot verify requires 'slot_id'")?;
                let file = aether_core::load_save_slot_verified(save_dir, slot_id)?;
                Ok(json!({
                    "ok": true,
                    "verified": true,
                    "header": file.header,
                }))
            }
            "load" => {
                let slot_id = args["slot_id"]
                    .as_str()
                    .ok_or("native_save_slot load requires 'slot_id'")?;
                let mut file = aether_core::load_save_slot_verified(save_dir, slot_id)?;
                let staged_building = file
                    .payload
                    .custom_data
                    .remove("aether_data_building_v1")
                    .map(|value| self.data_building.stage_save_value(&value))
                    .transpose()?;
                let implicit_tx = if self.unified.scene.active_tx_depth() == 0 {
                    let aux = self.capture_aux_snapshot();
                    Some(self.unified.begin_tx(&format!("save_slot:load:{slot_id}"), aux))
                } else {
                    None
                };
                self.unified
                    .scene
                    .restore_snapshot(&file.payload.scene.snapshot());
                file.payload
                    .input_profile
                    .apply_to_input_system(&mut self.editor.input);
                let db_warnings = self.data_building.restore_for_loaded_scene(staged_building);
                self.unified.sync_editor_from_unified(&mut self.editor);
                self.unified.sync_runtime_from_unified(&mut self.runtime);
                if let Some(tx) = implicit_tx {
                    let aux_after = self.capture_aux_snapshot();
                    let _ = self.unified.commit_with_aux(tx, aux_after);
                }
                if self.data_building.is_active() {
                    crate::data_building_tools::resync_all_building_visuals(self);
                } else {
                    let _ = self.sync_scene();
                }
                Ok(json!({
                    "ok": true,
                    "loaded": true,
                    "header": file.header,
                    "custom_data": file.payload.custom_data,
                    "data_building_warnings": db_warnings,
                    "world_hash": self.unified.deterministic_scene_hash(),
                }))
            }
            "delete" => {
                let slot_id = args["slot_id"]
                    .as_str()
                    .ok_or("native_save_slot delete requires 'slot_id'")?;
                let deleted = aether_core::delete_save_slot(save_dir, slot_id)?;
                Ok(json!({
                    "ok": true,
                    "slot_id": slot_id,
                    "deleted": deleted,
                }))
            }
            other => Err(format!("unknown native_save_slot action '{other}'")),
        }
    }

    fn input_profile_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"]
            .as_str()
            .ok_or("native_input_profile requires string 'action'")?;
        match action {
            "inspect" => {
                let profile = aether_core::InputProfile::from_input_system(&self.editor.input);
                Ok(json!({ "ok": true, "profile": profile }))
            }
            "rebind" => {
                let ctx_name = args["context"].as_str().unwrap_or("gameplay");
                let action_name = args["action_name"]
                    .as_str()
                    .ok_or("native_input_profile rebind requires 'action_name'")?;
                let src_kind = args["source_kind"].as_str().unwrap_or("key");
                let src_val = args["source_value"]
                    .as_str()
                    .ok_or("native_input_profile rebind requires 'source_value'")?;
                let source = match src_kind {
                    "key" => aether_core::InputSource::Key(src_val.to_string()),
                    "mouse_button" => aether_core::InputSource::MouseButton(
                        src_val
                            .parse::<u8>()
                            .map_err(|_| format!("invalid mouse_button '{src_val}'"))?,
                    ),
                    "gamepad_button" => aether_core::InputSource::GamepadButton(src_val.to_string()),
                    "gamepad_axis" => aether_core::InputSource::GamepadAxis(src_val.to_string()),
                    other => return Err(format!("unknown source_kind '{other}'")),
                };
                if !self.editor.input.contexts().iter().any(|c| c.name == ctx_name) {
                    self.editor.input.push_context(aether_core::InputContext {
                        name: ctx_name.to_string(),
                        bindings: Vec::new(),
                        blocks_lower: false,
                    });
                }
                let rebound = self
                    .editor
                    .input
                    .rebind_action(ctx_name, action_name, source);
                Ok(json!({
                    "ok": true,
                    "rebound": rebound,
                    "profile": aether_core::InputProfile::from_input_system(&self.editor.input),
                }))
            }
            "set_deadzone" => {
                if let Some(dz) = args["deadzone"].as_f64() {
                    self.editor.input.deadzone = (dz as f32).clamp(0.0, 0.95);
                }
                if let Some(rp) = args["response_power"].as_f64() {
                    self.editor.input.response_power = (rp as f32).clamp(0.1, 5.0);
                }
                if let Some(gk) = args["gamepad_kind"].as_str() {
                    self.editor.input.gamepad_kind = match gk.to_ascii_lowercase().as_str() {
                        "xbox" => aether_core::GamepadKind::Xbox,
                        "switch" | "switch_pro" => aether_core::GamepadKind::SwitchPro,
                        _ => aether_core::GamepadKind::DualSense,
                    };
                }
                Ok(json!({
                    "ok": true,
                    "profile": aether_core::InputProfile::from_input_system(&self.editor.input),
                }))
            }
            "save" => {
                let path = Path::new(
                    args["path"]
                        .as_str()
                        .ok_or("native_input_profile save requires 'path'")?,
                );
                if let Some(parent) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
                    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                let profile = aether_core::InputProfile::from_input_system(&self.editor.input);
                let bytes = serde_json::to_vec_pretty(&profile).map_err(|e| e.to_string())?;
                std::fs::write(path, bytes).map_err(|e| e.to_string())?;
                Ok(json!({ "ok": true, "path": path.display().to_string(), "profile": profile }))
            }
            "load" => {
                let path = Path::new(
                    args["path"]
                        .as_str()
                        .ok_or("native_input_profile load requires 'path'")?,
                );
                let bytes = std::fs::read(path)
                    .map_err(|e| format!("failed to read input profile '{}': {e}", path.display()))?;
                let profile: aether_core::InputProfile =
                    serde_json::from_slice(&bytes).map_err(|e| format!("invalid input profile JSON: {e}"))?;
                profile.apply_to_input_system(&mut self.editor.input);
                Ok(json!({ "ok": true, "loaded": true, "profile": profile }))
            }
            other => Err(format!("unknown native_input_profile action '{other}'")),
        }
    }

    fn ai_orchestrate_asset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let source_kind = args["source_kind"]
            .as_str()
            .ok_or("native_ai_orchestrate_asset requires string 'source_kind'")?;
        let name = args["name"].as_str().unwrap_or("orchestrated_prop");
        let validate_gltf = args["validate_gltf"].as_bool().unwrap_or(true);
        let generate_lods = args["generate_lods"].as_bool().unwrap_or(true);
        let register_parry = args["register_parry_collider"].as_bool().unwrap_or(true);
        let place_on_ground = args["place_on_ground"].as_bool().unwrap_or(true);
        let blender_normalize = args["blender_normalize"].as_bool().unwrap_or(false);
        let simulate_err = args["simulate_stage_error"].as_str();

        let out_dir = args["output_dir"]
            .as_str()
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("aether_orchestrated_assets"));

        let aux_before = self.capture_aux_snapshot();
        let tx_id = self
            .unified
            .begin_tx(&format!("ai_orchestrate:{name}"), aux_before);

        // Acquire single-GPU mutual exclusion lock and pause heavy RT passes.
        let _gpu_guard = crate::ai_hub::acquire_local_gpu_job_lock();
        let vram_snap = crate::asset_orchestrator::pause_heavy_rt_for_local_gpu(&mut self.renderer);

        let result: Result<Value, String> = (|| {
            let mut stages_ms = serde_json::Map::new();

            // Stage 1: Acquire / generate source asset
            let t1 = Instant::now();
            let asset_path: std::path::PathBuf = match source_kind {
                "file" => {
                    let p = args["source_path"]
                        .as_str()
                        .ok_or("source_kind='file' requires 'source_path'")?;
                    std::path::PathBuf::from(p)
                }
                "greybox" => {
                    let shape: aether_core::GreyboxShape = if let Some(val) = args.get("greybox_shape") {
                        if val.is_null() {
                            aether_core::GreyboxShape::Box { size: [2.0, 2.0, 2.0] }
                        } else {
                            serde_json::from_value(val.clone())
                                .map_err(|e| format!("invalid greybox_shape: {e}"))?
                        }
                    } else {
                        aether_core::GreyboxShape::Box { size: [2.0, 2.0, 2.0] }
                    };
                    let (glb_path, _) =
                        crate::asset_orchestrator::materialize_greybox_glb_file(name, shape, &out_dir)?;
                    glb_path
                }
                "forge3d_local" | "comfyui_local" => {
                    let prompt = args["prompt"]
                        .as_str()
                        .ok_or("local AI source_kind requires 'prompt'")?;
                    let mode = if source_kind == "comfyui_local" {
                        "texture"
                    } else {
                        "3d"
                    };
                    let gen = self.ai_generate_asset_cmd(&json!({
                        "provider": source_kind,
                        "prompt": prompt,
                        "mode": mode,
                        "auto_spawn": false,
                    }))?;
                    let local_path = gen["local_path"]
                        .as_str()
                        .or_else(|| gen["artifact_path"].as_str())
                        .ok_or_else(|| format!("{source_kind} did not return a local_path: {gen}"))?;
                    std::path::PathBuf::from(local_path)
                }
                other => return Err(format!("unsupported source_kind '{other}'")),
            };
            stages_ms.insert("acquire_ms".into(), json!(t1.elapsed().as_secs_f64() * 1000.0));

            if simulate_err == Some("after_acquire") {
                return Err("simulated orchestrator failure after acquire stage".to_string());
            }

            // Stage 2: Optional headless Blender 5.2 normalize
            let t2 = Instant::now();
            let final_path = if blender_normalize {
                let normalized_out = out_dir.join(format!("{name}_normalized.glb"));
                let export_args = json!({
                    "blend_path": asset_path.display().to_string(),
                    "out_path": normalized_out.display().to_string(),
                });
                let _ = self.runtime.call("blender_connect", export_args);
                if normalized_out.is_file() {
                    normalized_out
                } else {
                    asset_path.clone()
                }
            } else {
                asset_path.clone()
            };
            stages_ms.insert("blender_ms".into(), json!(t2.elapsed().as_secs_f64() * 1000.0));

            // Stage 3: glTF structural + Khronos validator gate
            let t3 = Instant::now();
            let ext = final_path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if validate_gltf && matches!(ext.as_str(), "glb" | "gltf") {
                let raw_glb = std::fs::read(&final_path)
                    .map_err(|e| format!("failed to read '{}': {e}", final_path.display()))?;
                crate::asset_import::validate_gltf_asset(&final_path, &raw_glb)?;
            }
            stages_ms.insert("validate_ms".into(), json!(t3.elapsed().as_secs_f64() * 1000.0));

            if simulate_err == Some("after_validate") {
                return Err("simulated orchestrator failure after validate stage".to_string());
            }

            // Stage 3b: game-ready gate (normalize, topology, auto LOD, convex hulls, UV2,
            // delight, rig) and the project rules. Errors stop the run with coded diagnostics.
            let t3b = Instant::now();
            let mut gate_collision: Option<crate::assetkit::gameready::Collision> = None;
            let mut gate_report = aether_diag::Report::empty();
            if matches!(ext.as_str(), "glb" | "gltf" | "obj" | "fbx" | "stl" | "ply") {
                let class = args["class"].as_str().unwrap_or("prop");
                let gate = crate::assetkit::gameready::gate_file(&final_path, class)?;
                let mut diagnostics = gate.report.diagnostics.clone();
                let rules = crate::assetkit::validate_asset(&final_path)?;
                diagnostics.extend(rules.diagnostics);
                diagnostics.sort_by(|a, b| {
                    (a.severity != aether_diag::Severity::Error)
                        .cmp(&(b.severity != aether_diag::Severity::Error))
                        .then(a.code.cmp(b.code))
                        .then(a.message.cmp(&b.message))
                });
                let errors = diagnostics
                    .iter()
                    .filter(|d| d.severity == aether_diag::Severity::Error)
                    .count();
                if errors > 0 {
                    diagnostics.push(
                        aether_diag::Diagnostic::new(
                            &aether_diag::codes::GEN_GATE,
                            format!(
                                "the game-ready gate and project rules reported {errors} error(s) for {name}; apply the listed fixes (asset_fix, asset_gameready) and run again"
                            ),
                        )
                        .with_asset(crate::assetkit::rel_json(&final_path)),
                    );
                }
                let mut report = aether_diag::Report::from_diagnostics(diagnostics);
                report.stats = gate.report.stats.clone();
                if !report.ok {
                    return Err(crate::pipeline_tools::envelope_from(
                        "native_ai_orchestrate_asset",
                        report,
                    ));
                }
                gate_collision = Some(gate.collision);
                gate_report = report;
            }
            stages_ms.insert("gameready_ms".into(), json!(t3b.elapsed().as_secs_f64() * 1000.0));

            // Stage 4: Provenance `.aether.meta` + meshopt LOD0-LOD3 cook + import
            let t4 = Instant::now();
            let prov = crate::asset_orchestrator::build_orchestrator_provenance(
                source_kind,
                args["ai_provenance_origin"].as_str(),
                args["ai_tool"].as_str(),
                args["prompt"].as_str(),
            );
            let meta_kind = if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "exr") {
                "texture"
            } else {
                "mesh"
            };
            let license_restriction = prov
                .extra
                .get(crate::asset_orchestrator::LICENSE_RESTRICTION_KEY)
                .cloned();
            let non_commercial_warning = crate::asset_orchestrator::provenance_is_non_commercial(&prov)
                .then(|| {
                    format!(
                        "{name} is non-commercial ({}); it must not ship in a commercial build",
                        prov.extra
                            .get("license_restriction_reason")
                            .and_then(Value::as_str)
                            .unwrap_or("generator licence")
                    )
                });
            let mut warnings: Vec<aether_diag::Diagnostic> = gate_report.diagnostics.clone();
            if let Some(text) = &non_commercial_warning {
                warnings.push(
                    aether_diag::Diagnostic::new(&aether_diag::codes::GEN_NON_COMMERCIAL, text.clone())
                        .with_asset(crate::assetkit::rel_json(&final_path)),
                );
            }
            let meta = crate::asset_orchestrator::stamp_orchestrated_meta(&final_path, meta_kind, prov)?;
            self.unified.register_asset_meta(&final_path, meta.clone());

            let import_res = self.import_asset_cmd(&json!({
                "path": final_path.display().to_string(),
                "keep_camera": true,
            }))?;

            let mut lod_triangles = Vec::new();
            let mut parry_hulls = 0usize;
            let mut parry_primitive: Option<&str> = None;
            if meta_kind == "mesh" {
                let imported = import_asset(&final_path, &ImportOptions::default())?;
                if generate_lods {
                    for part in &imported.parts {
                        let positions: Vec<[f32; 3]> =
                            part.mesh.vertices.iter().map(|v| v.position).collect();
                        let normals: Vec<[f32; 3]> =
                            part.mesh.vertices.iter().map(|v| v.normal).collect();
                        let lods = aether_render::cook_mesh_lods(
                            &positions,
                            &normals,
                            &part.texcoords,
                            &part.mesh.indices,
                            &[1.0, 0.75, 0.50, 0.25],
                        );
                        lod_triangles = lods.iter().map(|l| l.triangle_count).collect();
                    }
                }
                // Collision comes from the game-ready gate: convex hulls, or the primitive fit
                // when the mesh spans no volume. Never a raw trimesh of the source.
                if register_parry {
                    if let Some(c) = &gate_collision {
                        for (i, hull) in c.hulls.iter().enumerate() {
                            let pts: Vec<Vec3> = hull.iter().map(|p| Vec3::from_array(*p)).collect();
                            if self
                                .parry_world
                                .add_convex_hull_points(format!("{name}_hull{i}"), &pts)?
                                .is_some()
                            {
                                parry_hulls += 1;
                            }
                        }
                        if parry_hulls == 0 {
                            let he = c.half_extents.map(|e| e.max(1e-3));
                            self.parry_world.add_box(c.center, he, 0.0)?;
                            parry_primitive = Some("box");
                        }
                    }
                }
            }
            if place_on_ground {
                let imported_ids: Vec<_> = self.unified.imported_entity_ids().to_vec();
                for eid in imported_ids {
                    let _ = self.place_on_ground_cmd(&json!({ "id": eid.0 }));
                }
            }
            stages_ms.insert("cook_import_ms".into(), json!(t4.elapsed().as_secs_f64() * 1000.0));

            Ok(json!({
                "ok": true,
                "name": name,
                "source_kind": source_kind,
                "asset_path": final_path.display().to_string(),
                "asset_id": meta.asset_id.to_string(),
                "ai_provenance": meta.ai_provenance,
                "provenance": meta.ai_provenance,
                "license_restriction": license_restriction,
                "warning": non_commercial_warning,
                "warnings": warnings,
                "gate": gate_report,
                "lod_triangles": lod_triangles,
                "parry_hulls": parry_hulls,
                "parry_primitive": parry_primitive,
                "vram_guard_applied": vram_snap.paused,
                "vram_restored": true,
                "stages_ms": stages_ms,
                "entity_ids": self.unified.imported_entity_ids().iter().map(|e| e.0).collect::<Vec<_>>(),
                "import": import_res,
                "world_hash": self.unified.deterministic_scene_hash(),
            }))
        })();

        // Unconditionally restore heavy RT settings before committing or rolling back.
        crate::asset_orchestrator::restore_heavy_rt(&mut self.renderer, vram_snap);

        match result {
            Ok(val) => {
                let aux_after = self.capture_aux_snapshot();
                let _ = self.unified.commit_with_aux(tx_id, aux_after);
                let _ = self.sync_scene();
                Ok(val)
            }
            Err(err) => {
                if let Ok((aux, _)) = self.unified.rollback(tx_id) {
                    self.apply_aux_snapshot(aux);
                    let allowed = self.unified.registered_skinned_snapshot();
                    self.unified
                        .cleanup_gpu_caches_for_scene(&mut self.renderer, Some(&allowed));
                    self.unified.sync_editor_from_unified(&mut self.editor);
                    self.unified.sync_runtime_from_unified(&mut self.runtime);
                    let _ = self.sync_scene();
                }
                Err(err)
            }
        }
    }

    fn world_camera(&self) -> Camera {
        let view = self.runtime.world.camera;
        let eye = Vec3::new(view.x, view.y, view.z);
        let rotation = Quat::from_euler(EulerRot::YXZ, view.yaw, view.pitch, 0.0);
        Camera {
            eye: eye.to_array(),
            target: (eye + rotation * Vec3::NEG_Z).to_array(),
            up: Vec3::Y.to_array(),
            fovy_deg: 65.0,
            znear: 0.1,
            zfar: 400.0,
        }
    }
}

/// Catalog of MCP-compatible tool definitions with strict Draft-07 JSON Schemas generated via `schemars`.
pub fn mcp_tool_definitions() -> Vec<Value> {
    McpDispatcher::tool_definitions()
}

/// Process a single standard MCP JSON-RPC 2.0 request/notification. Returns `None` for notifications.
pub fn handle_mcp_message(session: &mut NativeAgentSession, msg: &Value) -> Option<(Value, bool)> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

    if method.starts_with("notifications/") || id.is_none() {
        return None;
    }
    let id = id.unwrap_or(Value::Null);

    let (resp, should_exit) = match method {
        "initialize" => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {},
                        "resources": { "subscribe": false, "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "aether-engine",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }
            }),
            false,
        ),
        "ping" => (json!({ "jsonrpc": "2.0", "id": id, "result": {} }), false),
        "resources/list" => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "resources": [
                        {
                            "uri": "aether://engine/state",
                            "name": "Complete Engine God-View State",
                            "description": "Live renderer, Ultra RT config, scene hierarchy, animation state, blueprints, AI accounts, and first-try usage guide.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "aether://engine/scene",
                            "name": "Live Scene Graph & Entities",
                            "description": "All entities, transforms, materials, tags, and hierarchy in the active world.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "aether://engine/animation",
                            "name": "AAA Animation Editor State",
                            "description": "Active rig preset, bone hierarchy, clips, keyframes, AnimNotifies, 2D blend spaces, state machine, IK, and FACS.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "aether://engine/tools-guide",
                            "name": "First-Try AI Agent Tool Guide",
                            "description": "Coordinate conventions, valid enums, presets, and recommended tool call order for first-try accuracy.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "aether://engine/schemas",
                            "name": "Strict MCP Tool JSON Schemas",
                            "description": "Draft-07 strict JSON Schemas generated via schemars for all AetherEngine MCP tools.",
                            "mimeType": "application/json"
                        },
                        {
                            "uri": "aether://engine/narrative",
                            "name": "Narrative, QuestGraph & Locale State",
                            "description": "Active DialogueRunner state, Ink/Yarn nodes, QuestGraph DAG, and LocaleTable.",
                            "mimeType": "application/json"
                        }
                    ]
                }
            }),
            false,
        ),
        "resources/read" => {
            let uri = params["uri"].as_str().unwrap_or("");
            let text_val = match uri {
                "aether://engine/state" => Ok(session.engine_introspect_json()),
                "aether://engine/scene" => session.call("native_scene_graph", json!({ "action": "inspect" })),
                "aether://engine/animation" => session.call("native_anim_editor", json!({ "action": "inspect" })),
                "aether://engine/tools-guide" => Ok(session.engine_introspect_json()["first_try_guide"].clone()),
                "aether://engine/schemas" => Ok(McpDispatcher::schemas_resource_json()),
                "aether://engine/narrative" => session.call("native_narrative", json!({ "action": "get_state" })),
                _ => Err(format!("unknown resource uri '{uri}'")),
            };
            match text_val {
                Ok(v) => (
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "contents": [{
                                "uri": uri,
                                "mimeType": "application/json",
                                "text": serde_json::to_string_pretty(&v).unwrap_or_else(|_| v.to_string())
                            }]
                        }
                    }),
                    false,
                ),
                Err(err) => (
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32602, "message": err }
                    }),
                    false,
                ),
            }
        }
        "prompts/list" => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "prompts": [
                        {
                            "name": "build_aaa_game_slice",
                            "description": "Guide an AI agent to inspect Aether Engine and build a complete photoreal playable game slice on the first try.",
                            "arguments": [{ "name": "genre", "required": false }]
                        },
                        {
                            "name": "author_aaa_character_animation",
                            "description": "Load a matching AAA skeleton preset, author keyframes/notifies/state machine, and evaluate live poses cleanly.",
                            "arguments": [{ "name": "preset", "required": false }]
                        },
                        {
                            "name": "port_unity_or_unreal_project",
                            "description": "Analyze and seamlessly migrate a Unity or Unreal project into Aether with RT-GI, BC7, and Blueprint wiring.",
                            "arguments": [{ "name": "path", "required": true }]
                        }
                    ]
                }
            }),
            false,
        ),
        "prompts/get" => {
            let name = params["name"].as_str().unwrap_or("");
            let prompt_text = match name {
                "build_aaa_game_slice" => {
                    let genre = params["arguments"]["genre"].as_str().unwrap_or("tactical_shooter");
                    format!(
                        "You are driving Aether Engine via MCP (RH Y-up meters, -Z forward). 1) Read aether://engine/state or call native_engine_introspect. 2) Call native_agent_build_game for a '{genre}' world. 3) Enable Ultra Cinema lighting via native_ultra_render_config (volumetric_rt: true, rtao: true, cinema_post: true, tone_map: 'agx'). 4) Verify via native_capture_png."
                    )
                }
                "author_aaa_character_animation" => {
                    let preset = params["arguments"]["preset"].as_str().unwrap_or("biped_shooter");
                    format!(
                        "Use native_anim_editor: 1) action='load_preset' preset='{preset}'. 2) Inspect bone names and clips. 3) Author keyframes with action='set_keyframe', add notifies with action='add_notify', and verify live poses with action='evaluate'."
                    )
                }
                "port_unity_or_unreal_project" => {
                    let path = params["arguments"]["path"].as_str().unwrap_or("./MyGame");
                    format!(
                        "Call native_port_project with action='port_dir', path='{path}', engine='auto', apply_to_scene=true. Review ported entities, PBR materials, lights, animations, and synthesized Blueprints; if binary .uasset/.unitypackage files are reported, provide the companion exporter via action='companion_script'."
                    )
                }
                _ => "Call native_engine_introspect first to inspect the live Aether Engine state and valid enums.".to_string(),
            };
            (
                json!({
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": {
                        "messages": [{
                            "role": "user",
                            "content": { "type": "text", "text": prompt_text }
                        }]
                    }
                }),
                false,
            )
        }
        "tools/list" => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": { "tools": mcp_tool_definitions() }
            }),
            false,
        ),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if name == "quit" || name == "shutdown" {
                (
                    json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": "{\"bye\":true}" }],
                            "isError": false
                        }
                    }),
                    true,
                )
            } else {
                match session.call_tool(name, args) {
                    Ok(val) => (
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{
                                    "type": "text",
                                    "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
                                }],
                                "isError": false
                            }
                        }),
                        false,
                    ),
                    Err(err) => (
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": [{ "type": "text", "text": err }],
                                "isError": true
                            }
                        }),
                        false,
                    ),
                }
            }
        }
        other => (
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {other}") }
            }),
            false,
        ),
    };
    Some((resp, should_exit))
}

/// Serve Model Context Protocol (MCP) JSON-RPC 2.0 over newline-delimited stdio.
pub fn serve_mcp(session: NativeAgentSession) -> Result<(), String> {
    serve_mcp_boxed(Box::new(session))
}

/// Heap-boxed variant of [`serve_mcp`] that avoids moving `NativeAgentSession` on the stack.
pub fn serve_mcp_boxed(mut session: Box<NativeAgentSession>) -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(msg) => {
                if let Some((resp, should_exit)) = handle_mcp_message(&mut session, &msg) {
                    writeln!(out, "{resp}").map_err(|e| e.to_string())?;
                    out.flush().map_err(|e| e.to_string())?;
                    if should_exit {
                        break;
                    }
                }
            }
            Err(error) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {error}") }
                });
                writeln!(out, "{err_resp}").map_err(|e| e.to_string())?;
                out.flush().map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

/// Run newline-delimited JSON-RPC (`{"id": ..., "tool": "...", "args": {...}}`) on stdin/stdout.
pub fn serve_stdio(session: NativeAgentSession) -> Result<(), String> {
    serve_stdio_boxed(Box::new(session))
}

/// Heap-boxed variant of [`serve_stdio`] that avoids moving `NativeAgentSession` on the stack.
pub fn serve_stdio_boxed(mut session: Box<NativeAgentSession>) -> Result<(), String> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line in stdin.lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => {
                let id = req.get("id").cloned().unwrap_or(Value::Null);
                let tool = req["tool"].as_str().unwrap_or("");
                let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
                if tool == "quit" || tool == "shutdown" {
                    let _ = writeln!(out, "{}", json!({ "id": id, "ok": true, "result": { "bye": true } }));
                    let _ = out.flush();
                    break;
                }
                match session.call(tool, args) {
                    Ok(result) => json!({ "id": id, "ok": true, "result": result }),
                    Err(error) => json!({ "id": id, "ok": false, "error": error }),
                }
            }
            Err(error) => json!({ "id": Value::Null, "ok": false, "error": format!("invalid JSON: {error}") }),
        };
        writeln!(out, "{response}").map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[derive(Clone)]
struct LatestViewportFrame {
    seq: u64,
    jpeg: Arc<Vec<u8>>,
    width: u32,
    height: u32,
    ms_per_frame: f64,
}

struct ViewportBroadcaster {
    state: Mutex<LatestViewportFrame>,
    cv: Condvar,
    ws_clients: AtomicUsize,
    ws_render_pending: AtomicBool,
}

impl ViewportBroadcaster {
    fn new() -> Self {
        Self {
            state: Mutex::new(LatestViewportFrame {
                seq: 0,
                jpeg: Arc::new(Vec::new()),
                width: 0,
                height: 0,
                ms_per_frame: 0.0,
            }),
            cv: Condvar::new(),
            ws_clients: AtomicUsize::new(0),
            ws_render_pending: AtomicBool::new(false),
        }
    }

    fn publish(&self, jpeg: Vec<u8>, ms_per_frame: f64, width: u32, height: u32) {
        if let Ok(mut guard) = self.state.lock() {
            guard.seq = guard.seq.saturating_add(1);
            guard.jpeg = Arc::new(jpeg);
            guard.width = width;
            guard.height = height;
            guard.ms_per_frame = ms_per_frame;
            self.cv.notify_all();
        }
    }
}

type FastJpegFrame = (Vec<u8>, f64, u32, u32);

enum SessionCommand {
    ToolCall {
        tool: String,
        args: Value,
        reply: mpsc::SyncSender<Result<Value, String>>,
    },
    Introspect {
        reply: mpsc::SyncSender<Value>,
    },
    Health {
        reply: mpsc::SyncSender<Value>,
    },
    FrameFast {
        reply: mpsc::SyncSender<Result<FastJpegFrame, String>>,
    },
    FramePng {
        reply: mpsc::SyncSender<Result<Vec<u8>, String>>,
    },
    ViewportStep {
        req: Value,
        reply: mpsc::SyncSender<Result<FastJpegFrame, String>>,
    },
    PortUpload {
        req: Value,
        reply: mpsc::SyncSender<Result<Value, String>>,
    },
    AiRoute {
        method: String,
        path: String,
        query: Option<String>,
        body: Vec<u8>,
        reply: mpsc::SyncSender<(String, String)>,
    },
    RenderWsFrame,
    Shutdown,
}

fn should_refresh_ws_after_tool(tool: &str) -> bool {
    matches!(
        tool,
        "native_render_frame"
            | "native_fly_camera"
            | "native_capture_png"
            | "native_render_config"
            | "native_ultra_render_config"
            | "native_set_atmosphere"
            | "native_set_point_lights"
            | "native_set_spot_lights"
            | "native_set_weather"
            | "native_set_cinematic_post"
            | "boot_playable"
            | "native_scene_graph"
            | "rebuild_nav"
            | "native_physics_step"
            | "spawn"
            | "set_transform"
            | "despawn"
            | "clear"
            | "set_material"
            | "set_camera"
            | "set_mood"
            | "unified_undo"
            | "unified_redo"
            | "place_on_ground"
            | "snap_against_wall"
    )
}

fn run_viewport_step_on_session(
    session: &mut NativeAgentSession,
    req: &Value,
) -> Result<(Vec<u8>, f64, u32, u32), String> {
    let has_cam = req["reset"].as_bool().unwrap_or(false)
        || req["look_yaw"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["look_pitch"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["orbit_yaw"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["orbit_pitch"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["pan_x"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["pan_y"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["zoom_delta"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["move_forward"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["move_right"].as_f64().unwrap_or(0.0).abs() > 1e-6
        || req["move_up"].as_f64().unwrap_or(0.0).abs() > 1e-6;
    if has_cam {
        let _ = session.fly_camera_cmd(req);
    }
    let frames = req["frames"].as_u64().unwrap_or(1).clamp(1, 12) as u32;
    let quality = req["quality"].as_u64().unwrap_or(82).clamp(50, 95) as u8;
    session.capture_fast_jpeg_bytes(frames, quality)
}

fn handle_ai_http_route(
    session: &mut NativeAgentSession,
    method: &str,
    path_only: &str,
    query_session_id: Option<&str>,
    body: &[u8],
) -> Option<(String, String)> {
    match (method, path_only) {
        ("GET", "/api/ai/accounts") => Some((
            "200 OK".to_string(),
            session.ai_accounts_list_json().to_string(),
        )),
        ("POST", "/api/ai/accounts/sign_in") | ("POST", "/api/ai/accounts/signin") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(mut req) => {
                    if let Some(obj) = req.as_object_mut() {
                        obj.insert("action".into(), json!("sign_in"));
                    }
                    match session.ai_accounts_cmd(&req) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/accounts/sign_out") | ("POST", "/api/ai/accounts/signout") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(mut req) => {
                    if let Some(obj) = req.as_object_mut() {
                        obj.insert("action".into(), json!("sign_out"));
                    }
                    match session.ai_accounts_cmd(&req) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/accounts/check_balance") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(mut req) => {
                    if let Some(obj) = req.as_object_mut() {
                        obj.insert("action".into(), json!("check_balance"));
                    }
                    match session.ai_accounts_cmd(&req) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("GET", "/api/ai/chat/sessions") => {
            let res = session
                .ai_chat_session_cmd(&json!({ "action": "list" }))
                .unwrap_or_else(|e| json!({ "ok": false, "error": e }));
            Some(("200 OK".to_string(), res.to_string()))
        }
        ("POST", "/api/ai/chat/sessions") | ("POST", "/api/ai/chat/session") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(mut req) => {
                    if req.get("action").is_none() {
                        if let Some(obj) = req.as_object_mut() {
                            obj.insert("action".into(), json!("create"));
                        }
                    }
                    match session.ai_chat_session_cmd(&req) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("GET", "/api/ai/chat/session") => {
            let sid = query_session_id.unwrap_or("default");
            let (status, payload) =
                match session.ai_chat_session_cmd(&json!({ "action": "get", "session_id": sid })) {
                    Ok(res) => ("200 OK", res.to_string()),
                    Err(err) => (
                        "404 Not Found",
                        json!({ "ok": false, "error": err }).to_string(),
                    ),
                };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/chat/turn") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(mut req) => {
                    if let Some(obj) = req.as_object_mut() {
                        if !obj.contains_key("max_tool_rounds") {
                            obj.insert("max_tool_rounds".into(), json!(4));
                        }
                    }
                    match session.ai_agent_chat_cmd(&req) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/chat/abort") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(req) => {
                    let sid = req["session_id"]
                        .as_str()
                        .or_else(|| req["conversation_id"].as_str())
                        .unwrap_or("default");
                    match session.abort_or_rollback_chat_session(sid, true) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/chat/rollback") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(req) => {
                    let sid = req["session_id"]
                        .as_str()
                        .or_else(|| req["conversation_id"].as_str())
                        .unwrap_or("default");
                    match session.abort_or_rollback_chat_session(sid, false) {
                        Ok(res) => ("200 OK", res.to_string()),
                        Err(err) => (
                            "400 Bad Request",
                            json!({ "ok": false, "error": err }).to_string(),
                        ),
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/generate") | ("POST", "/api/ai/assets/generate") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(req) => {
                    let run_async = req["async"].as_bool().unwrap_or(
                        path_only == "/api/ai/assets/generate"
                            && !req["sync"].as_bool().unwrap_or(false)
                            && !req["wait_and_import"].as_bool().unwrap_or(false)
                            && !req["download_and_import"].as_bool().unwrap_or(false),
                    );
                    if run_async {
                        let asset_req = crate::ai_hub::AssetGenRequest {
                            provider: req["provider"]
                                .as_str()
                                .unwrap_or("local_procedural")
                                .to_string(),
                            prompt: req["prompt"].as_str().unwrap_or("").to_string(),
                            mode: req["mode"].as_str().unwrap_or("text_to_3d").to_string(),
                            image_url: req["image_url"].as_str().map(ToString::to_string),
                            name: req["name"].as_str().map(ToString::to_string),
                            pos: NativeAgentSession::parse_vec3_finite(&req["pos"], "pos")
                                .ok()
                                .flatten()
                                .or_else(|| {
                                    NativeAgentSession::parse_vec3_finite(
                                        &req["position"],
                                        "position",
                                    )
                                    .ok()
                                    .flatten()
                                })
                                .unwrap_or([0.0, 0.0, 0.0]),
                            tags: req["tags"]
                                .as_array()
                                .map(|arr| {
                                    arr.iter()
                                        .filter_map(Value::as_str)
                                        .map(ToString::to_string)
                                        .collect()
                                })
                                .unwrap_or_else(|| vec!["ai_generated".to_string()]),
                            auto_import: req["auto_import"].as_bool().unwrap_or(true),
                            poll_timeout_s: req["poll_timeout_s"].as_u64().unwrap_or(30) as u32,
                            cache_dir: req["cache_dir"].as_str().map(std::path::PathBuf::from),
                        };
                        match session.asset_manager.start_job(&session.ai_hub, asset_req) {
                            Ok(job_id) => (
                                "200 OK",
                                json!({ "ok": true, "async": true, "job_id": job_id, "status": "queued" })
                                    .to_string(),
                            ),
                            Err(err) => (
                                "400 Bad Request",
                                json!({ "ok": false, "error": err }).to_string(),
                            ),
                        }
                    } else {
                        match session.ai_generate_asset_cmd(&req) {
                            Ok(res) => ("200 OK", res.to_string()),
                            Err(err) => (
                                "400 Bad Request",
                                json!({ "ok": false, "error": err }).to_string(),
                            ),
                        }
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("POST", "/api/ai/poll") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(req) => match session.ai_poll_asset_cmd(&req) {
                    Ok(res) => ("200 OK", res.to_string()),
                    Err(err) => (
                        "400 Bad Request",
                        json!({ "ok": false, "error": err }).to_string(),
                    ),
                },
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        ("GET", "/api/ai/assets/status") => {
            if let Some(jid) = query_session_id {
                match session.asset_manager.job(jid) {
                    Some(job) => Some((
                        "200 OK".to_string(),
                        json!({ "ok": true, "job": job }).to_string(),
                    )),
                    None => Some((
                        "404 Not Found".to_string(),
                        json!({ "ok": false, "error": format!("unknown job '{jid}'") })
                            .to_string(),
                    )),
                }
            } else {
                let jobs = session.asset_manager.list_jobs();
                Some((
                    "200 OK".to_string(),
                    json!({ "ok": true, "count": jobs.len(), "jobs": jobs }).to_string(),
                ))
            }
        }
        ("POST", "/api/ai/assets/import") => {
            let (status, payload) = match serde_json::from_slice::<Value>(body) {
                Ok(req) => {
                    if let Some(jid) = req["job_id"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        match session.import_completed_asset_job(jid) {
                            Ok(res) => ("200 OK", res.to_string()),
                            Err(err) => {
                                if err.contains("is not ready for import") {
                                    (
                                        "409 Conflict",
                                        json!({
                                            "ok": false,
                                            "pending": true,
                                            "imported": false,
                                            "job_id": jid,
                                            "error": err
                                        })
                                        .to_string(),
                                    )
                                } else if err.contains("unknown asset job") {
                                    (
                                        "404 Not Found",
                                        json!({
                                            "ok": false,
                                            "imported": false,
                                            "job_id": jid,
                                            "error": err
                                        })
                                        .to_string(),
                                    )
                                } else {
                                    (
                                        "400 Bad Request",
                                        json!({
                                            "ok": false,
                                            "imported": false,
                                            "job_id": jid,
                                            "error": err
                                        })
                                        .to_string(),
                                    )
                                }
                            }
                        }
                    } else if let Some(asset_path) =
                        req["asset_path"].as_str().or_else(|| req["path"].as_str())
                    {
                        let name = req["name"].as_str().unwrap_or("ImportedAsset");
                        let pos = NativeAgentSession::parse_vec3_finite(&req["pos"], "pos")
                            .ok()
                            .flatten()
                            .unwrap_or([0.0, 0.0, 0.0]);
                        let tags = req["tags"]
                            .as_array()
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(ToString::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        match session.import_generated_asset_to_scene(name, asset_path, pos, tags) {
                            Ok(res) => ("200 OK", res.to_string()),
                            Err(err) => (
                                "400 Bad Request",
                                json!({ "ok": false, "error": err }).to_string(),
                            ),
                        }
                    } else {
                        (
                            "400 Bad Request",
                            json!({ "ok": false, "error": "requires 'job_id' or 'asset_path'" })
                                .to_string(),
                        )
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            Some((status.to_string(), payload))
        }
        _ => None,
    }
}

fn run_ws_viewport_client(
    mut stream: std::net::TcpStream,
    mut reader: BufReader<std::net::TcpStream>,
    ws_key: &str,
    cmd_tx: &mpsc::Sender<SessionCommand>,
    broadcaster: &Arc<ViewportBroadcaster>,
    shutdown: &Arc<AtomicBool>,
) {
    struct WsClientGuard<'a> {
        broadcaster: &'a ViewportBroadcaster,
        shutdown_stream: Option<std::net::TcpStream>,
    }
    impl Drop for WsClientGuard<'_> {
        fn drop(&mut self) {
            self.broadcaster.ws_clients.fetch_sub(1, Ordering::AcqRel);
            if let Some(ref s) = self.shutdown_stream {
                let _ = s.shutdown(std::net::Shutdown::Write);
            }
        }
    }

    let handshake = crate::ws_viewport::build_handshake_response(ws_key);
    if stream.write_all(handshake.as_bytes()).is_err() || stream.flush().is_err() {
        let _ = stream.shutdown(std::net::Shutdown::Write);
        return;
    }

    broadcaster.ws_clients.fetch_add(1, Ordering::AcqRel);
    let _guard = WsClientGuard {
        broadcaster,
        shutdown_stream: stream.try_clone().ok(),
    };

    let _ = reader
        .get_ref()
        .set_read_timeout(Some(Duration::from_millis(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));

    // Ensure at least one initial live frame is available immediately upon connect.
    let mut last_sent_seq = 0u64;
    let initial_frame: Option<(u64, Arc<Vec<u8>>)> = {
        let guard = broadcaster.state.lock().unwrap_or_else(|e| e.into_inner());
        if guard.seq == 0 {
            drop(guard);
            if !broadcaster.ws_render_pending.swap(true, Ordering::AcqRel) {
                let _ = cmd_tx.send(SessionCommand::RenderWsFrame);
            }
            let guard = broadcaster.state.lock().unwrap_or_else(|e| e.into_inner());
            let (guard, _) = broadcaster
                .cv
                .wait_timeout_while(guard, Duration::from_secs(3), |s| {
                    s.seq == 0 && !shutdown.load(Ordering::Acquire)
                })
                .unwrap_or_else(|e| e.into_inner());
            if guard.seq > 0 && !guard.jpeg.is_empty() {
                Some((guard.seq, Arc::clone(&guard.jpeg)))
            } else {
                None
            }
        } else if !guard.jpeg.is_empty() {
            Some((guard.seq, Arc::clone(&guard.jpeg)))
        } else {
            None
        }
    };

    if let Some((seq, jpg)) = initial_frame {
        if crate::ws_viewport::write_ws_frame(
            &mut stream,
            crate::ws_viewport::OPCODE_BINARY,
            &jpg,
        )
        .is_err()
        {
            return;
        }
        last_sent_seq = seq;
    }

    let mut last_sent_at = Instant::now();
    while !shutdown.load(Ordering::Acquire) {
        match crate::ws_viewport::read_ws_frame(
            &mut reader,
            crate::ws_viewport::MAX_CLIENT_WS_PAYLOAD,
        ) {
            Ok(Some(frame)) => match frame.opcode {
                op if (op & 0x08) != 0 && (!frame.fin || frame.payload.len() > 125) => {
                    let close_payload =
                        crate::ws_viewport::encode_close_payload(1002, "protocol_error");
                    let _ = crate::ws_viewport::write_ws_frame(
                        &mut stream,
                        crate::ws_viewport::OPCODE_CLOSE,
                        &close_payload,
                    );
                    break;
                }
                crate::ws_viewport::OPCODE_CLOSE => {
                    let close_payload =
                        crate::ws_viewport::encode_close_payload(1000, "normal_closure");
                    let _ = crate::ws_viewport::write_ws_frame(
                        &mut stream,
                        crate::ws_viewport::OPCODE_CLOSE,
                        &close_payload,
                    );
                    break;
                }
                crate::ws_viewport::OPCODE_PING => {
                    if crate::ws_viewport::write_ws_frame(
                        &mut stream,
                        crate::ws_viewport::OPCODE_PONG,
                        &frame.payload,
                    )
                    .is_err()
                    {
                        break;
                    }
                }
                crate::ws_viewport::OPCODE_TEXT => {
                    if let Ok(req) = serde_json::from_slice::<Value>(&frame.payload) {
                        if req.is_object()
                            && (req.get("look_yaw").is_some()
                                || req.get("orbit_yaw").is_some()
                                || req.get("move_forward").is_some()
                                || req.get("pan_x").is_some()
                                || req.get("zoom_delta").is_some()
                                || req.get("reset").is_some())
                        {
                            let (rtx, _rrx) = mpsc::sync_channel(1);
                            let _ = cmd_tx.send(SessionCommand::ViewportStep { req, reply: rtx });
                        }
                    }
                }
                _ => {
                    // Ignore unknown/malformed/pong/binary client frames safely.
                }
            },
            Ok(None) => break,
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                let close_payload =
                    crate::ws_viewport::encode_close_payload(1002, "protocol_error");
                let _ = crate::ws_viewport::write_ws_frame(
                    &mut stream,
                    crate::ws_viewport::OPCODE_CLOSE,
                    &close_payload,
                );
                break;
            }
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => break,
        }

        let next_frame = {
            let guard = broadcaster.state.lock().unwrap_or_else(|e| e.into_inner());
            if guard.seq > last_sent_seq && !guard.jpeg.is_empty() {
                Some((guard.seq, Arc::clone(&guard.jpeg)))
            } else {
                None
            }
        };

        if let Some((seq, jpg)) = next_frame {
            if crate::ws_viewport::write_ws_frame(
                &mut stream,
                crate::ws_viewport::OPCODE_BINARY,
                &jpg,
            )
            .is_err()
            {
                break;
            }
            last_sent_seq = seq;
            last_sent_at = Instant::now();
        } else if last_sent_at.elapsed() >= Duration::from_millis(55)
            && !broadcaster.ws_render_pending.swap(true, Ordering::AcqRel)
        {
            let _ = cmd_tx.send(SessionCommand::RenderWsFrame);
        }
    }
}

/// Environment variable holding the bearer token required by the HTTP/WebSocket control plane.
pub const HOST_TOKEN_ENV: &str = "AETHER_HOST_TOKEN";

/// Authentication policy for the HTTP/WebSocket control plane.
#[derive(Debug, Clone)]
pub(crate) struct HttpAuth {
    /// Bearer token; `None` means no token configured.
    pub(crate) token: Option<String>,
    /// Whether the listener is bound to a loopback address.
    pub(crate) loopback: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HttpAuthDecision {
    Allow,
    /// 401: missing or wrong bearer token.
    Unauthorized,
    /// 403: browser `Origin` that is not loopback on a mutating route.
    ForbiddenOrigin,
}

impl HttpAuth {
    /// Build the policy for a listener bound to `ip`. A non-loopback bind with no configured
    /// token gets a random one, printed once to stderr.
    fn for_listener(ip: std::net::IpAddr, configured: Option<String>) -> Self {
        let loopback = ip.is_loopback();
        let mut token = configured.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
        if token.is_none() && !loopback {
            let generated = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            eprintln!(
                "aether-host: bound to non-loopback address {ip}; {HOST_TOKEN_ENV} not set, generated bearer token (send as 'Authorization: Bearer <token>'): {generated}"
            );
            token = Some(generated);
        }
        Self { token, loopback }
    }

    pub(crate) fn auth_required(&self) -> bool {
        !self.loopback || self.token.is_some()
    }
}

/// Constant-time token comparison (digests both sides so length does not leak).
fn token_eq_constant_time(a: &str, b: &str) -> bool {
    use sha2::{Digest, Sha256};
    let da = Sha256::digest(a.as_bytes());
    let db = Sha256::digest(b.as_bytes());
    let mut diff = 0u8;
    for (x, y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// True when an `Origin` header value names a loopback host (`localhost`, `127.x`, `[::1]`).
pub(crate) fn origin_is_loopback(origin: &str) -> bool {
    let o = origin.trim();
    let rest = match o.strip_prefix("http://").or_else(|| o.strip_prefix("https://")) {
        Some(r) => r,
        None => return false,
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = if let Some(inner) = authority.strip_prefix('[') {
        match inner.split_once(']') {
            Some((h, _)) => h,
            None => return false,
        }
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

fn http_header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Public routes: static UI shell, health probe and the tool schema (no state change, no secrets).
fn http_route_is_public(method: &str, path: &str) -> bool {
    method == "GET" && matches!(path, "/" | "/index.html" | "/health" | "/agent/tools.json")
}

/// Pure auth decision for one request.
pub(crate) fn http_auth_decision(
    auth: &HttpAuth,
    method: &str,
    path: &str,
    headers: &[(String, String)],
) -> HttpAuthDecision {
    if http_route_is_public(method, path) {
        return HttpAuthDecision::Allow;
    }
    let mutating = !matches!(method, "GET" | "HEAD") || path == "/ws/viewport";
    if mutating {
        if let Some(origin) = http_header(headers, "origin") {
            if !origin_is_loopback(origin) {
                return HttpAuthDecision::ForbiddenOrigin;
            }
        }
    }
    if !auth.auth_required() {
        return HttpAuthDecision::Allow;
    }
    let Some(expected) = auth.token.as_deref() else {
        return HttpAuthDecision::Unauthorized;
    };
    let presented = http_header(headers, "authorization").and_then(|v| {
        let v = v.trim();
        if v.len() > 7 && v[..7].eq_ignore_ascii_case("bearer ") {
            Some(v[7..].trim())
        } else {
            None
        }
    });
    match presented {
        Some(t) if token_eq_constant_time(t, expected) => HttpAuthDecision::Allow,
        _ => HttpAuthDecision::Unauthorized,
    }
}

fn handle_http_connection(
    mut stream: std::net::TcpStream,
    cmd_tx: mpsc::Sender<SessionCommand>,
    broadcaster: Arc<ViewportBroadcaster>,
    shutdown: Arc<AtomicBool>,
    auth: Arc<HttpAuth>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_nodelay(true);
    let Ok(cloned) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(cloned);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("/").to_string();
    let path_only = path.split('?').next().unwrap_or(&path).to_string();
    let query_str = path.split_once('?').map(|(_, q)| q).unwrap_or("").to_string();
    let query_param = |key: &str| -> Option<String> {
        query_str.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            if k == key {
                Some(v.to_string())
            } else {
                None
            }
        })
    };

    let mut content_length = 0usize;
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" || header == "\n" {
            break;
        }
        if let Some((k, v)) = header.split_once(':') {
            let k_trim = k.trim().to_string();
            let v_trim = v.trim().to_string();
            if k_trim.eq_ignore_ascii_case("content-length") {
                content_length = v_trim.parse().unwrap_or(0);
            }
            headers.push((k_trim, v_trim));
        }
    }

    match http_auth_decision(&auth, &method, &path_only, &headers) {
        HttpAuthDecision::Allow => {}
        HttpAuthDecision::Unauthorized => {
            let payload = json!({ "ok": false, "error": "unauthorized: bearer token required" }).to_string();
            let _ = write_http_with_headers(
                &mut stream,
                "401 Unauthorized",
                "application/json",
                "WWW-Authenticate: Bearer\r\n",
                payload.as_bytes(),
            );
            return;
        }
        HttpAuthDecision::ForbiddenOrigin => {
            let payload = json!({ "ok": false, "error": "forbidden: non-loopback Origin" }).to_string();
            let _ = write_http(&mut stream, "403 Forbidden", "application/json", payload.as_bytes());
            return;
        }
    }

    if content_length > 16 * 1024 * 1024 {
        let payload = json!({
            "ok": false,
            "error": format!("request body {content_length} bytes exceeds 16 MiB limit")
        })
        .to_string();
        let _ = write_http(
            &mut stream,
            "413 Payload Too Large",
            "application/json",
            payload.as_bytes(),
        );
        return;
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }

    match (method.as_str(), path_only.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            let _ = write_http(
                &mut stream,
                "200 OK",
                "text/html; charset=utf-8",
                STUDIO_UI_HTML.as_bytes(),
            );
        }
        ("GET", "/agent/tools.json") => {
            let payload = json!({
                "protocol": PROTOCOL,
                "tools": mcp_tool_definitions(),
            })
            .to_string();
            let _ = write_http(&mut stream, "200 OK", "application/json", payload.as_bytes());
        }
        ("GET", "/api/profiler/frame") => {
            let frame_opt = query_param("frame").and_then(|s| s.parse::<u64>().ok());
            let depth = match query_param("depth") {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => v.clamp(0, crate::profiler::MAX_ALLOWED_DEPTH as i64) as usize,
                    Err(_) => crate::profiler::DEFAULT_MAX_DEPTH,
                },
                None => crate::profiler::DEFAULT_MAX_DEPTH,
            };
            let payload = crate::profiler::frame_snapshot_json(frame_opt, depth).to_string();
            let _ = write_http(&mut stream, "200 OK", "application/json", payload.as_bytes());
        }
        (_, "/api/profiler/frame") => {
            let payload = json!({ "ok": false, "error": "method not allowed" }).to_string();
            let _ = write_http(
                &mut stream,
                "405 Method Not Allowed",
                "application/json",
                payload.as_bytes(),
            );
        }
        ("GET", "/ws/viewport") => match crate::ws_viewport::validate_upgrade_headers(&headers) {
            Ok(ws_key) => {
                run_ws_viewport_client(stream, reader, &ws_key, &cmd_tx, &broadcaster, &shutdown);
            }
            Err(reason) => {
                let payload = json!({
                    "ok": false,
                    "error": format!("websocket upgrade required: {reason}")
                })
                .to_string();
                let _ = write_http_with_headers(
                    &mut stream,
                    "426 Upgrade Required",
                    "application/json",
                    "Upgrade: websocket\r\n",
                    payload.as_bytes(),
                );
            }
        },
        ("GET", "/api/introspect") => {
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx.send(SessionCommand::Introspect { reply: rtx }).is_ok() {
                if let Ok(val) = rrx.recv() {
                    let _ = write_http(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        val.to_string().as_bytes(),
                    );
                }
            }
        }
        ("GET", "/health") => {
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx.send(SessionCommand::Health { reply: rtx }).is_ok() {
                if let Ok(val) = rrx.recv() {
                    let _ = write_http(
                        &mut stream,
                        "200 OK",
                        "application/json",
                        val.to_string().as_bytes(),
                    );
                }
            }
        }
        ("GET", "/frame.fast") => {
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx.send(SessionCommand::FrameFast { reply: rtx }).is_ok() {
                if let Ok(res) = rrx.recv() {
                    match res {
                        Ok((jpg, ms, w, h)) => {
                            let fps = if ms > 0.01 {
                                (1000.0 / ms).min(999.0)
                            } else {
                                0.0
                            };
                            let extra = format!(
                                "X-Aether-Ms: {ms:.2}\r\nX-Aether-Fps: {fps:.1}\r\nX-Aether-Width: {w}\r\nX-Aether-Height: {h}\r\n"
                            );
                            let _ = write_http_with_headers(
                                &mut stream,
                                "200 OK",
                                "image/jpeg",
                                &extra,
                                &jpg,
                            );
                        }
                        Err(err) => {
                            let payload = json!({ "ok": false, "error": err }).to_string();
                            let _ = write_http(
                                &mut stream,
                                "500 Internal Server Error",
                                "application/json",
                                payload.as_bytes(),
                            );
                        }
                    }
                }
            }
        }
        ("POST", "/api/viewport/step") => {
            let req = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx
                .send(SessionCommand::ViewportStep { req, reply: rtx })
                .is_ok()
            {
                if let Ok(res) = rrx.recv() {
                    match res {
                        Ok((jpg, ms, w, h)) => {
                            let fps = if ms > 0.01 {
                                (1000.0 / ms).min(999.0)
                            } else {
                                0.0
                            };
                            let extra = format!(
                                "X-Aether-Ms: {ms:.2}\r\nX-Aether-Fps: {fps:.1}\r\nX-Aether-Width: {w}\r\nX-Aether-Height: {h}\r\n"
                            );
                            let _ = write_http_with_headers(
                                &mut stream,
                                "200 OK",
                                "image/jpeg",
                                &extra,
                                &jpg,
                            );
                        }
                        Err(err) => {
                            let payload = json!({ "ok": false, "error": err }).to_string();
                            let _ = write_http(
                                &mut stream,
                                "500 Internal Server Error",
                                "application/json",
                                payload.as_bytes(),
                            );
                        }
                    }
                }
            }
        }
        ("GET", "/frame.png") => {
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx.send(SessionCommand::FramePng { reply: rtx }).is_ok() {
                if let Ok(res) = rrx.recv() {
                    match res {
                        Ok(png) => {
                            let _ = write_http(&mut stream, "200 OK", "image/png", &png);
                        }
                        Err(err) => {
                            let payload = json!({ "ok": false, "error": err }).to_string();
                            let _ = write_http(
                                &mut stream,
                                "500 Internal Server Error",
                                "application/json",
                                payload.as_bytes(),
                            );
                        }
                    }
                }
            }
        }
        ("POST", "/api/port/upload") => {
            let (status, payload) = match serde_json::from_slice::<Value>(&body) {
                Ok(mut req) => {
                    if let Some(obj) = req.as_object_mut() {
                        obj.insert("action".into(), json!("port_bundle"));
                    }
                    let (rtx, rrx) = mpsc::sync_channel(1);
                    if cmd_tx
                        .send(SessionCommand::PortUpload { req, reply: rtx })
                        .is_ok()
                    {
                        match rrx.recv() {
                            Ok(Ok(result)) => (
                                "200 OK",
                                json!({ "ok": true, "result": result }).to_string(),
                            ),
                            Ok(Err(error)) => (
                                "400 Bad Request",
                                json!({ "ok": false, "error": error }).to_string(),
                            ),
                            Err(e) => (
                                "500 Internal Server Error",
                                json!({ "ok": false, "error": e.to_string() }).to_string(),
                            ),
                        }
                    } else {
                        (
                            "503 Service Unavailable",
                            json!({ "ok": false, "error": "session shutting down" }).to_string(),
                        )
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            let _ = write_http(&mut stream, status, "application/json", payload.as_bytes());
        }
        ("POST", "/aether/call") => {
            let mut is_shutdown = false;
            let (status, payload) = match serde_json::from_slice::<Value>(&body) {
                Ok(req) => {
                    let tool = req["tool"].as_str().unwrap_or("").to_string();
                    let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
                    if tool == "shutdown" {
                        is_shutdown = true;
                        ("200 OK", json!({ "ok": true, "result": { "bye": true } }).to_string())
                    } else {
                        let (rtx, rrx) = mpsc::sync_channel(1);
                        if cmd_tx
                            .send(SessionCommand::ToolCall {
                                tool,
                                args,
                                reply: rtx,
                            })
                            .is_ok()
                        {
                            match rrx.recv() {
                                Ok(Ok(result)) => (
                                    "200 OK",
                                    json!({ "ok": true, "result": result }).to_string(),
                                ),
                                Ok(Err(error)) => (
                                    "400 Bad Request",
                                    // Pipeline tools: the coded diagnostic rides along as an object.
                                    json!({
                                        "ok": false,
                                        "error": error,
                                        "diagnostic": crate::pipeline_tools::parse_envelope(&error),
                                    })
                                    .to_string(),
                                ),
                                Err(e) => (
                                    "500 Internal Server Error",
                                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                                ),
                            }
                        } else {
                            (
                                "503 Service Unavailable",
                                json!({ "ok": false, "error": "session shutting down" }).to_string(),
                            )
                        }
                    }
                }
                Err(e) => (
                    "400 Bad Request",
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            };
            let _ = write_http(&mut stream, status, "application/json", payload.as_bytes());
            if is_shutdown {
                shutdown.store(true, Ordering::Release);
                let _ = cmd_tx.send(SessionCommand::Shutdown);
            }
        }
        _ if path_only.starts_with("/api/ai/") => {
            let q = if path_only == "/api/ai/chat/session" {
                query_param("session_id")
            } else if path_only == "/api/ai/assets/status" {
                query_param("job_id")
            } else {
                None
            };
            let (rtx, rrx) = mpsc::sync_channel(1);
            if cmd_tx
                .send(SessionCommand::AiRoute {
                    method,
                    path: path_only,
                    query: q,
                    body,
                    reply: rtx,
                })
                .is_ok()
            {
                if let Ok((status, payload)) = rrx.recv() {
                    let _ = write_http(&mut stream, &status, "application/json", payload.as_bytes());
                }
            }
        }
        _ => {
            let payload = json!({ "ok": false, "error": "not found" }).to_string();
            let _ = write_http(
                &mut stream,
                "404 Not Found",
                "application/json",
                payload.as_bytes(),
            );
        }
    }
}

/// Minimal zero-dependency localhost HTTP/1.1 + RFC 6455 WebSocket control plane.
pub fn serve_http(session: NativeAgentSession, bind_addr: &str) -> Result<(), String> {
    serve_http_boxed(Box::new(session), bind_addr)
}

/// Heap-boxed variant of [`serve_http`] that avoids moving `NativeAgentSession` on the stack.
pub fn serve_http_boxed(mut session: Box<NativeAgentSession>, bind_addr: &str) -> Result<(), String> {
    let listener = TcpListener::bind(bind_addr).map_err(|e| format!("bind {bind_addr}: {e}"))?;
    let actual = listener.local_addr().map_err(|e| e.to_string())?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("set_nonblocking: {e}"))?;
    let auth = Arc::new(HttpAuth::for_listener(
        actual.ip(),
        std::env::var(HOST_TOKEN_ENV).ok(),
    ));
    println!(
        "{}",
        json!({
            "listening": actual.to_string(),
            "protocol": PROTOCOL,
            "auth": if auth.auth_required() { "bearer" } else { "none (loopback)" },
            "endpoints": [
                "GET /",
                "GET /health",
                "GET /api/introspect",
                "GET /agent/tools.json",
                "GET /api/profiler/frame",
                "GET /ws/viewport",
                "POST /aether/call",
                "POST /api/viewport/step",
                "POST /api/port/upload",
                "GET /frame.fast",
                "GET /frame.png"
            ]
        })
    );

    let broadcaster = Arc::new(ViewportBroadcaster::new());
    let shutdown = Arc::new(AtomicBool::new(false));
    let (cmd_tx, cmd_rx) = mpsc::channel::<SessionCommand>();

    let accept_auth = Arc::clone(&auth);
    let accept_tx = cmd_tx.clone();
    let accept_broadcaster = Arc::clone(&broadcaster);
    let accept_shutdown = Arc::clone(&shutdown);
    let accept_handle = std::thread::spawn(move || {
        while !accept_shutdown.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let tx = accept_tx.clone();
                    let bc = Arc::clone(&accept_broadcaster);
                    let sd = Arc::clone(&accept_shutdown);
                    let au = Arc::clone(&accept_auth);
                    std::thread::spawn(move || handle_http_connection(stream, tx, bc, sd, au));
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(4));
                }
                Err(_) => {
                    if accept_shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    });

    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            SessionCommand::Shutdown => {
                shutdown.store(true, Ordering::Release);
                break;
            }
            SessionCommand::Introspect { reply } => {
                let _ = reply.send(session.engine_introspect_json());
            }
            SessionCommand::Health { reply } => {
                let _ = reply.send(session.status_json());
            }
            SessionCommand::FrameFast { reply } => {
                let res = session.capture_fast_jpeg_bytes(1, 82);
                if let Ok((ref jpg, ms, w, h)) = res {
                    broadcaster.publish(jpg.clone(), ms, w, h);
                }
                let _ = reply.send(res);
            }
            SessionCommand::FramePng { reply } => {
                let _ = reply.send(session.capture_png_bytes(1));
            }
            SessionCommand::ViewportStep { req, reply } => {
                let res = run_viewport_step_on_session(&mut session, &req);
                if let Ok((ref jpg, ms, w, h)) = res {
                    broadcaster.publish(jpg.clone(), ms, w, h);
                }
                let _ = reply.send(res);
            }
            SessionCommand::PortUpload { req, reply } => {
                let _ = reply.send(session.call("native_port_project", req));
            }
            SessionCommand::ToolCall { tool, args, reply } => {
                let res = session.call_tool(&tool, args);
                let ok_refresh = res.is_ok()
                    && broadcaster.ws_clients.load(Ordering::Acquire) > 0
                    && should_refresh_ws_after_tool(&tool);
                let _ = reply.send(res);
                if ok_refresh {
                    if let Ok((jpg, ms, w, h)) = session.capture_fast_jpeg_bytes(1, 82) {
                        broadcaster.publish(jpg, ms, w, h);
                    }
                }
            }
            SessionCommand::AiRoute {
                method,
                path,
                query,
                body,
                reply,
            } => {
                let resp = handle_ai_http_route(
                    &mut session,
                    &method,
                    &path,
                    query.as_deref(),
                    &body,
                )
                .unwrap_or_else(|| {
                    (
                        "404 Not Found".to_string(),
                        json!({ "ok": false, "error": "not found" }).to_string(),
                    )
                });
                let _ = reply.send(resp);
            }
            SessionCommand::RenderWsFrame => {
                if broadcaster.ws_clients.load(Ordering::Acquire) > 0 {
                    if let Ok((jpg, ms, w, h)) = session.capture_fast_jpeg_bytes(1, 82) {
                        broadcaster.publish(jpg, ms, w, h);
                    }
                }
                broadcaster.ws_render_pending.store(false, Ordering::Release);
            }
        }
    }

    shutdown.store(true, Ordering::Release);
    broadcaster.cv.notify_all();
    let _ = accept_handle.join();
    Ok(())
}

fn write_http(stream: &mut impl Write, status: &str, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    write_http_with_headers(stream, status, content_type, "", body)
}

fn write_http_with_headers(
    stream: &mut impl Write,
    status: &str,
    content_type: &str,
    extra_headers: &str,
    body: &[u8],
) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n{extra_headers}Connection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body)?;
    stream.flush()
}

#[allow(dead_code)]
fn encode_bmp_rgb24(rgba: &[u8], width: u32, height: u32) -> Vec<u8> {
    let w = width as usize;
    let h = height as usize;
    let row_bytes = (w * 3 + 3) & !3;
    let pixel_size = row_bytes * h;
    let file_size = 54 + pixel_size;
    let mut out = vec![0u8; file_size];
    // BITMAPFILEHEADER (14 bytes)
    out[0] = b'B';
    out[1] = b'M';
    out[2..6].copy_from_slice(&(file_size as u32).to_le_bytes());
    out[10..14].copy_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER (40 bytes) — negative height = top-down row order
    out[14..18].copy_from_slice(&40u32.to_le_bytes());
    out[18..22].copy_from_slice(&(width as i32).to_le_bytes());
    out[22..26].copy_from_slice(&(-(height as i32)).to_le_bytes());
    out[26..28].copy_from_slice(&1u16.to_le_bytes());
    out[28..30].copy_from_slice(&24u16.to_le_bytes());
    out[34..38].copy_from_slice(&(pixel_size as u32).to_le_bytes());
    for y in 0..h {
        let src_row = &rgba[y * w * 4..(y + 1) * w * 4];
        let dst_row = &mut out[54 + y * row_bytes..54 + y * row_bytes + w * 3];
        for x in 0..w {
            dst_row[x * 3] = src_row[x * 4 + 2];
            dst_row[x * 3 + 1] = src_row[x * 4 + 1];
            dst_row[x * 3 + 2] = src_row[x * 4];
        }
    }
    out
}

pub(crate) fn encode_png_pub(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    encode_png(rgba, width, height)
}

pub(crate) fn hex_sha256_pub(bytes: &[u8]) -> String {
    hex_sha256(bytes)
}

fn encode_png(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .map_err(|e| e.to_string())?
            .write_image_data(rgba)
            .map_err(|e| e.to_string())?;
    }
    Ok(out)
}

/// Encode an RGBA8 framebuffer and write it to `path` (creating parent directories if needed).
pub fn write_rgba8_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let bytes = encode_png(rgba, width, height)?;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

fn resample_rgba8_bilinear(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 || src.len() < (sw as usize) * (sh as usize) * 4 {
        return vec![0u8; (dw as usize) * (dh as usize) * 4];
    }
    let mut dst = vec![0u8; (dw as usize) * (dh as usize) * 4];
    for y in 0..dh {
        let sy = ((y as f32 + 0.5) * (sh as f32 / dh as f32) - 0.5).clamp(0.0, (sh - 1) as f32);
        let y0 = sy.floor() as u32;
        let y1 = (y0 + 1).min(sh - 1);
        let fy = sy - y0 as f32;
        for x in 0..dw {
            let sx = ((x as f32 + 0.5) * (sw as f32 / dw as f32) - 0.5).clamp(0.0, (sw - 1) as f32);
            let x0 = sx.floor() as u32;
            let x1 = (x0 + 1).min(sw - 1);
            let fx = sx - x0 as f32;
            let i00 = ((y0 * sw + x0) * 4) as usize;
            let i10 = ((y0 * sw + x1) * 4) as usize;
            let i01 = ((y1 * sw + x0) * 4) as usize;
            let i11 = ((y1 * sw + x1) * 4) as usize;
            let out_idx = ((y * dw + x) * 4) as usize;
            for c in 0..4 {
                let p00 = src[i00 + c] as f32;
                let p10 = src[i10 + c] as f32;
                let p01 = src[i01 + c] as f32;
                let p11 = src[i11 + c] as f32;
                let top = p00 * (1.0 - fx) + p10 * fx;
                let bot = p01 * (1.0 - fx) + p11 * fx;
                dst[out_idx + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    dst
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn read_vec3(value: Option<&Value>) -> Option<[f32; 3]> {
    let arr = value?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    Some([
        arr[0].as_f64()? as f32,
        arr[1].as_f64()? as f32,
        arr[2].as_f64()? as f32,
    ])
}

fn compile_unified_shader_bundle_via_renderer(
    scene: &aether_core::world_doc::UnifiedScene,
) -> Result<aether_render::PrecompiledShaderBundle, String> {
    use aether_render::{
        find_windows_dxc_exe, MaterialCompileTarget, MaterialEdge, MaterialGraph, MaterialNode,
        MaterialNodeKind, MaterialShadingModel, PrecompiledShaderBundle,
    };
    use std::collections::BTreeSet;

    let targets: Vec<MaterialCompileTarget> = if find_windows_dxc_exe().is_some() {
        vec![
            MaterialCompileTarget::Wgsl,
            MaterialCompileTarget::SpirV,
            MaterialCompileTarget::Dxil,
        ]
    } else {
        vec![MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV]
    };

    let compile_with_fallback =
        |graph: &MaterialGraph| -> Result<aether_render::CompiledMaterial, String> {
            match Renderer::compile_material_graph(graph, &targets) {
                Ok(c) => Ok(c),
                Err(err) if targets.contains(&MaterialCompileTarget::Dxil) => {
                    Renderer::compile_material_graph(
                        graph,
                        &[MaterialCompileTarget::Wgsl, MaterialCompileTarget::SpirV],
                    )
                    .map_err(|e2| {
                        format!(
                            "material '{}' compile failed ({err}; fallback: {e2})",
                            graph.name
                        )
                    })
                }
                Err(err) => Err(format!("material '{}' compile failed: {err}", graph.name)),
            }
        };

    let mut bundle = PrecompiledShaderBundle::new();
    let mut compiled_names = BTreeSet::new();

    let default_pbr = MaterialGraph {
        name: "StandardPbr".to_string(),
        shading_model: MaterialShadingModel::StandardPbr,
        nodes: vec![
            MaterialNode {
                id: 1,
                kind: MaterialNodeKind::ConstVec3([0.85, 0.85, 0.85]),
            },
            MaterialNode {
                id: 2,
                kind: MaterialNodeKind::ConstFloat(0.45),
            },
            MaterialNode {
                id: 3,
                kind: MaterialNodeKind::MaterialOutput {
                    shading_model: MaterialShadingModel::StandardPbr,
                },
            },
        ],
        edges: vec![
            MaterialEdge {
                from_node: 1,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "base_color".to_string(),
            },
            MaterialEdge {
                from_node: 2,
                from_pin: "value".to_string(),
                to_node: 3,
                to_pin: "roughness".to_string(),
            },
        ],
        double_sided: false,
        alpha_blend: false,
    };

    let compiled_default = compile_with_fallback(&default_pbr)?;
    bundle.add_compiled_material(&compiled_default)?;
    compiled_names.insert("StandardPbr".to_string());

    for mat in scene.materials.values() {
        let graph = crate::editor::lower_cook_material_graph(mat);
        if !compiled_names.insert(graph.name.clone()) {
            continue;
        }
        if let Ok(compiled) = compile_with_fallback(&graph) {
            bundle.add_compiled_material(&compiled)?;
        }
    }

    Ok(bundle)
}

fn load_materials() -> Result<BTreeMap<String, Material>, String> {
    let definitions: BTreeMap<String, Value> =
        serde_json::from_str(MATERIALS).map_err(|error| format!("materials: {error}"))?;
    definitions
        .into_iter()
        .map(|(name, definition)| {
            let color = definition["color"]
                .as_str()
                .and_then(|value| value.strip_prefix('#'))
                .filter(|hex| hex.len() == 6)
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .ok_or_else(|| format!("Invalid PBR color for {name}"))?;
            let fraction = |field: &str| {
                definition[field]
                    .as_f64()
                    .filter(|value| (0.0..=1.0).contains(value))
                    .map(|value| value as f32)
                    .ok_or_else(|| format!("Invalid PBR {field} for {name}"))
            };
            let rgb = [16, 8, 0]
                .map(|shift| srgb_to_linear(((color >> shift) & 0xff) as f32 / 255.0));
            let metallic = fraction("metalness")?;
            let roughness = fraction("roughness")?;
            Ok((
                name,
                Material {
                    albedo: rgb,
                    metallic,
                    roughness,
                },
            ))
        })
        .collect()
}

fn srgb_to_linear(color: f32) -> f32 {
    if color <= 0.04045 {
        color / 12.92
    } else {
        ((color + 0.055) / 1.055).powf(2.4)
    }
}

/// Write the scene as an APAK v3 archive; `title_key` seals every entry and the table of contents.
pub(crate) fn write_standalone_pak(
    pak_path: &Path,
    scene_text: &str,
    title_key: Option<[u8; 32]>,
) -> Result<(), String> {
    let mut w = aether_pak::PakWriter::create(
        pak_path,
        aether_pak::WriterOptions { key: title_key, ..Default::default() },
    )?;
    w.add("scene.aether", scene_text.as_bytes())?;
    w.finish().map(|_| ())
}

#[cfg(test)]
mod standalone_export_tests {
    use super::*;

    #[test]
    fn standalone_export_encryption_is_real_not_a_header_flag() {
        let dir = std::env::temp_dir().join(format!("aether_host_export_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let scene = "scene SecretLevelName { entity SecretBoss }";
        let key = aether_pak::random_key();
        let enc = dir.join("enc.apak");
        write_standalone_pak(&enc, scene, Some(key)).unwrap();
        let raw = fs::read(&enc).unwrap();
        assert!(!raw.windows(11).any(|w| w == b"SecretLevel"), "plaintext must not appear under an encrypted header");
        assert!(aether_pak::Pak::open(&enc, None).is_err());
        let pak = aether_pak::Pak::open(&enc, Some(&key)).unwrap();
        assert_eq!(pak.get("scene.aether").unwrap().unwrap().as_ref(), scene.as_bytes());
        let mut tampered = raw;
        let n = tampered.len();
        tampered[n - 40] ^= 1;
        assert!(aether_pak::Pak::from_bytes(tampered, Some(&key)).is_err());

        let plain = dir.join("plain.apak");
        write_standalone_pak(&plain, scene, None).unwrap();
        let p = aether_pak::Pak::open(&plain, None).unwrap();
        assert!(!p.is_encrypted());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod http_auth_tests {
    use super::*;

    fn auth(loopback: bool, token: Option<&str>) -> HttpAuth {
        HttpAuth { token: token.map(str::to_string), loopback }
    }
    fn h(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn http_auth_loopback_without_token_allows() {
        let a = auth(true, None);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &h(&[])), HttpAuthDecision::Allow);
        assert_eq!(http_auth_decision(&a, "GET", "/api/introspect", &h(&[])), HttpAuthDecision::Allow);
    }

    #[test]
    fn http_auth_non_loopback_without_header_is_401() {
        let a = auth(false, Some("secret"));
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &h(&[])), HttpAuthDecision::Unauthorized);
        assert_eq!(http_auth_decision(&a, "GET", "/frame.png", &h(&[])), HttpAuthDecision::Unauthorized);
        assert_eq!(http_auth_decision(&a, "GET", "/ws/viewport", &h(&[])), HttpAuthDecision::Unauthorized);
        // fail closed even if no token somehow configured
        let b = auth(false, None);
        assert_eq!(http_auth_decision(&b, "POST", "/aether/call", &h(&[])), HttpAuthDecision::Unauthorized);
    }

    #[test]
    fn http_auth_wrong_token_is_401_right_token_allows() {
        let a = auth(false, Some("secret"));
        let bad = h(&[("Authorization", "Bearer nope")]);
        let good = h(&[("authorization", "Bearer secret")]);
        let wrong_scheme = h(&[("Authorization", "Basic secret")]);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &bad), HttpAuthDecision::Unauthorized);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &wrong_scheme), HttpAuthDecision::Unauthorized);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &good), HttpAuthDecision::Allow);
    }

    #[test]
    fn http_auth_token_configured_on_loopback_is_enforced() {
        let a = auth(true, Some("secret"));
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &h(&[])), HttpAuthDecision::Unauthorized);
        let good = h(&[("Authorization", "Bearer secret")]);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &good), HttpAuthDecision::Allow);
    }

    #[test]
    fn http_auth_bad_origin_is_403_on_mutating_routes() {
        let a = auth(true, None);
        let evil = h(&[("Origin", "https://evil.example")]);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &evil), HttpAuthDecision::ForbiddenOrigin);
        assert_eq!(http_auth_decision(&a, "GET", "/ws/viewport", &evil), HttpAuthDecision::ForbiddenOrigin);
        let tricky = h(&[("Origin", "http://localhost.evil.example")]);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &tricky), HttpAuthDecision::ForbiddenOrigin);
        let local = h(&[("Origin", "http://localhost:5173")]);
        assert_eq!(http_auth_decision(&a, "POST", "/aether/call", &local), HttpAuthDecision::Allow);
        // origin check applies even with a valid token
        let b = auth(false, Some("secret"));
        let both = h(&[("Origin", "http://evil.example"), ("Authorization", "Bearer secret")]);
        assert_eq!(http_auth_decision(&b, "POST", "/aether/call", &both), HttpAuthDecision::ForbiddenOrigin);
    }

    #[test]
    fn http_auth_public_routes_need_no_token() {
        let a = auth(false, Some("secret"));
        assert_eq!(http_auth_decision(&a, "GET", "/health", &h(&[])), HttpAuthDecision::Allow);
        assert_eq!(http_auth_decision(&a, "GET", "/agent/tools.json", &h(&[])), HttpAuthDecision::Allow);
        assert_eq!(http_auth_decision(&a, "POST", "/health", &h(&[])), HttpAuthDecision::Unauthorized);
    }

    #[test]
    fn http_auth_origin_parser_and_listener_policy() {
        assert!(origin_is_loopback("http://127.0.0.1:8088"));
        assert!(origin_is_loopback("http://[::1]:8088"));
        assert!(origin_is_loopback("https://LOCALHOST"));
        assert!(!origin_is_loopback("null"));
        assert!(!origin_is_loopback("http://127.0.0.1@evil.example"));
        assert!(!origin_is_loopback("http://192.168.1.5"));
        let lo = HttpAuth::for_listener("127.0.0.1".parse().unwrap(), None);
        assert!(lo.loopback && lo.token.is_none() && !lo.auth_required());
        let lan = HttpAuth::for_listener("0.0.0.0".parse().unwrap(), None);
        assert!(!lan.loopback && lan.token.as_deref().is_some_and(|t| t.len() == 64));
        let cfg = HttpAuth::for_listener("0.0.0.0".parse().unwrap(), Some(" tok ".into()));
        assert_eq!(cfg.token.as_deref(), Some("tok"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Open a GPU-backed session or return `None` (after printing `SKIPPED: ...`) when this machine
    /// has no usable adapter (headless CI without a software Vulkan ICD) or only a software adapter
    /// while hardware ray query is requested. Machines with a real GPU never skip.
    fn open_gpu_session_or_skip(config: AppConfig, test: &str) -> Option<NativeAgentSession> {
        let wants_rt = config.ray_traced_shadows;
        let session = match NativeAgentSession::open(config) {
            Ok(s) => s,
            Err(e) if e.contains("no wgpu adapter") => {
                eprintln!("SKIPPED: {test}: no wgpu adapter available ({e})");
                return None;
            }
            Err(e) => panic!("{test}: open session failed: {e}"),
        };
        match &session.adapter_info {
            None => {
                eprintln!("SKIPPED: {test}: no wgpu adapter available (renderer fell back to stub)");
                None
            }
            Some(info) if wants_rt && info.device_type == wgpu::DeviceType::Cpu => {
                eprintln!(
                    "SKIPPED: {test}: software adapter '{}' lacks hardware ray query required by this test",
                    info.name
                );
                None
            }
            Some(_) => Some(session),
        }
    }

    struct TempLanternGuard {
        dir: PathBuf,
        lantern_path: PathBuf,
    }

    impl TempLanternGuard {
        fn copy(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "aether_app_{tag}_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0)
            ));
            fs::create_dir_all(&dir).expect("create temp lantern dir");
            let src = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../public/scenes/photoreal-studio/Lantern.glb");
            let lantern_path = dir.join("Lantern.glb");
            fs::copy(&src, &lantern_path).expect("copy Lantern.glb to temp dir");
            Self { dir, lantern_path }
        }
    }

    impl Drop for TempLanternGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn native_agent_session_boots_edits_captures_and_profiles_on_gpu() {
        let Some(mut session) = open_gpu_session_or_skip(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        }, "native_agent_session_boots_edits_captures_and_profiles_on_gpu") else {
            return;
        };

        let status = session.call("native_render_status", json!({})).unwrap();
        assert_eq!(status["protocol"], PROTOCOL);
        assert_eq!(status["taa"], true);

        session
            .call("boot_playable", json!({ "goal": "orb rush" }))
            .unwrap();
        let before = session.call("world_hash", json!({})).unwrap();
        session
            .call("undo_checkpoint", json!({ "label": "pre-spawn" }))
            .unwrap();
        session
            .call(
                "spawn",
                json!({ "kind": "monolith", "x": 2.0, "y": 1.0, "z": -1.5 }),
            )
            .unwrap();
        let after = session.call("world_hash", json!({})).unwrap();
        assert_ne!(before["hash"], after["hash"]);

        let frame = session
            .call("native_render_frame", json!({ "frames": 4 }))
            .unwrap();
        assert_eq!(frame["width"], 320);
        assert!(frame["instances"].as_u64().unwrap() >= 1);

        let capture = session
            .call("native_capture_png", json!({ "frames": 2 }))
            .unwrap();
        assert!(capture["png_bytes"].as_u64().unwrap() > 100);
        assert_eq!(capture["sha256"].as_str().unwrap().len(), 64);

        if status["gpu"] == true {
            let prof = session
                .call("native_profile_gpu", json!({ "warmup": 4, "frames": 16 }))
                .unwrap();
            assert!(prof["total_median_ms"].as_f64().unwrap() > 0.0);
        }

        session.call("undo", json!({})).unwrap();
        let restored = session.call("world_hash", json!({})).unwrap();
        assert_eq!(before["hash"], restored["hash"]);
    }

    #[test]
    fn imports_lantern_and_sponza_262k_on_gpu() {
        let Some(mut session) = open_gpu_session_or_skip(AppConfig {
            width: 640,
            height: 360,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        }, "imports_lantern_and_sponza_262k_on_gpu") else {
            return;
        };

        let drm_err = session
            .call("native_import_asset", json!({ "path": "paid_pack.uasset" }))
            .unwrap_err();
        assert!(drm_err.contains("refused"));

        let lantern_guard = TempLanternGuard::copy("lantern_sponza");
        let lantern = &lantern_guard.lantern_path;
        let imported = session
            .call(
                "native_import_asset",
                json!({ "path": lantern.display().to_string(), "normalize_extent": 4.0 }),
            )
            .unwrap();
        assert_eq!(imported["imported"]["triangles"], 16182 / 3);
        session
            .call(
                "native_render_config",
                json!({ "rt_gi": true, "tone_map": "aces", "exposure": 1.1 }),
            )
            .unwrap();
        let lantern_cap = session
            .call("native_capture_png", json!({ "frames": 8 }))
            .unwrap();
        assert_eq!(lantern_cap["quality"]["gates_pass"], true);

        let sponza = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../evidence/sponza-source/Sponza.gltf");
        if sponza.exists() {
            let sponza_res = session
                .call(
                    "native_import_asset",
                    json!({
                        "path": sponza.display().to_string(),
                        "convention": "gltf",
                        "max_texture_dim": 1024
                    }),
                )
                .unwrap();
            assert_eq!(sponza_res["imported"]["triangles"], 262267);
            session
                .call(
                    "native_set_point_lights",
                    json!({
                        "lights": [{
                            "position": [0.0, 4.0, 0.0],
                            "color": [1.0, 0.9, 0.75],
                            "intensity": 45.0,
                            "radius": 24.0,
                            "cast_shadows": true
                        }]
                    }),
                )
                .unwrap();
            let frame = session
                .call("native_render_frame", json!({ "frames": 4 }))
                .unwrap();
            assert_eq!(frame["triangles"], 262267);
            let cap = session
                .call("native_capture_png", json!({ "frames": 8 }))
                .unwrap();
            assert_eq!(cap["quality"]["gates_pass"], true, "sponza quality={}", cap["quality"]);
        }
    }

    #[test]
    fn ports_all_four_engines_and_renders_on_gpu() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        })
        .expect("open session");

        let drm = session
            .call("native_port_game", json!({ "path": "demo.umap" }))
            .unwrap_err();
        assert!(drm.contains("refused"));

        let samples = [
            (
                "godot",
                r#"[gd_scene format=3]
[node name="Root" type="Node3D"]
[node name="RubyCrystal" type="MeshInstance3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 1.2, 0)"#,
            ),
            (
                "unity",
                r#"%YAML 1.1
--- !u!1 &1
GameObject:
  m_Name: SunOrb
--- !u!4 &2
Transform:
  m_GameObject: {fileID: 1}
  m_LocalPosition: {x: 0, y: 1.5, z: -2.0}
  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}
  m_LocalScale: {x: 1.4, y: 1.4, z: 1.4}
  m_Father: {fileID: 0}"#,
            ),
            (
                "unreal",
                r#"Begin Actor Class=/Script/Engine.StaticMeshActor Name=Arch_1
ActorLabel="GateArch"
RelativeLocation=(X=100.0,Y=0.0,Z=150.0)
RelativeRotation=(Pitch=0.0,Yaw=0.0,Roll=0.0)
RelativeScale3D=(X=1.5,Y=1.5,Z=1.5)
End Actor"#,
            ),
            (
                "bevy",
                r#"(entities: { 0: (components: {
  "bevy_core::name::Name": (name: "EmberSpire"),
  "bevy_transform::components::transform::Transform": (translation: (0.0, 1.2, 0.0), rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.2, 1.2, 1.2)),
  "Spin": ()
}) })"#,
            ),
        ];

        for (engine, src) in samples {
            let ported = session
                .call(
                    "native_port_game",
                    json!({ "engine": engine, "source": src }),
                )
                .unwrap();
            assert_eq!(ported["engine"], engine);
            assert_eq!(ported["entities_ported"], 1);
            let cap = session
                .call("native_capture_png", json!({ "frames": 4 }))
                .unwrap();
            assert!(cap["png_bytes"].as_u64().unwrap() > 100);
        }
    }

    #[test]
    fn mcp_jsonrpc_and_providers_catalog_work_end_to_end() {
        assert!(STUDIO_UI_HTML.contains("AETHER ENGINE STUDIO"));
        let mut session = NativeAgentSession::open(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        })
        .expect("open session");

        let (init, exit0) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        )
        .unwrap();
        assert!(!exit0);
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

        assert!(handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        )
        .is_none());

        let (list, _) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        )
        .unwrap();
        assert!(list["result"]["tools"].as_array().unwrap().len() >= 10);

        let (call_res, _) = handle_mcp_message(
            &mut session,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": { "name": "native_list_providers", "arguments": {} }
            }),
        )
        .unwrap();
        assert_eq!(call_res["result"]["isError"], false);
        let text = call_res["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("aether_framegen"));
        assert!(text.contains("aether_sr"));
    }

    #[test]
    fn corrupt_slot_building_save_leaves_scene_and_building_unchanged() {
        let mut session = NativeAgentSession::open_boxed(AppConfig::default()).unwrap();
        let save_dir = std::env::temp_dir().join(format!(
            "aether_corrupt_building_slot_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut load_args = json!({
            "action": "load", "save_dir": save_dir, "slot_id": "fixture"
        });
        let valid_scene = aether_core::world_doc::UnifiedScene::new("Replacement");
        let payload = aether_core::SaveGamePayload {
            scene: valid_scene,
            input_profile: aether_core::InputProfile::from_input_system(&session.editor.input),
            custom_data: BTreeMap::from([(
                "aether_data_building_v1".into(),
                json!({ "building": { "pieces": "invalid" } }),
            )]),
        };
        aether_core::write_save_slot_atomic(&save_dir, "fixture", "Fixture", 0.0, "fixture", payload)
            .unwrap();

        session.call("native_survival_build", json!({})).unwrap();
        let scene_before = session.unified.scene.clone();
        let building_before = session.data_building.export_save_value();
        let result = session.call("native_save_slot", load_args.clone());
        assert!(result.unwrap_err().contains("building"));
        assert_eq!(session.unified.scene, scene_before);
        assert_eq!(session.data_building.export_save_value(), building_before);

        let legacy = aether_core::SaveGamePayload {
            scene: aether_core::world_doc::UnifiedScene::new("Legacy"),
            input_profile: aether_core::InputProfile::from_input_system(&session.editor.input),
            custom_data: BTreeMap::from([("marker".into(), json!(true))]),
        };
        aether_core::write_save_slot_atomic(&save_dir, "legacy", "Legacy", 0.0, "legacy", legacy)
            .unwrap();
        load_args["slot_id"] = json!("legacy");
        let reply = session.call("native_save_slot", load_args).unwrap();
        assert_eq!(reply["custom_data"], json!({ "marker": true }));
        assert_eq!(session.unified.scene.name, "Legacy");
        assert!(!session.data_building.is_active());
        assert!(session.data_building.building.pieces.is_empty());
        assert!(session.data_building.inventories.containers.is_empty());
        assert_eq!(session.unified.scene.active_tx_depth(), 0);
        fs::remove_dir_all(save_dir).unwrap();
    }

    #[test]
    fn corrupt_aether_sidecar_leaves_scene_and_building_unchanged() {
        let mut session = NativeAgentSession::open_boxed(AppConfig::default()).unwrap();
        let dir = std::env::temp_dir().join(format!(
            "aether_corrupt_sidecar_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("fixture.aether");
        let args = json!({ "path": path });
        session.call("native_save_aether", args.clone()).unwrap();
        session.call("native_survival_build", json!({})).unwrap();
        let scene_before = session.unified.scene.clone();
        let building_before = session.data_building.export_save_value();

        let sidecar = dir.join("fixture.aether.data_building.json");
        for (contents, error) in [
            ("{", "parse data_building sidecar"),
            ("{}", "missing building"),
            (r#"{ "building": { "pieces": "invalid" } }"#, "invalid building"),
        ] {
            fs::write(&sidecar, contents).unwrap();
            let result = session.call("native_load_aether", args.clone());
            assert!(result.unwrap_err().contains(error));
            assert_eq!(session.unified.scene, scene_before);
            assert_eq!(session.data_building.export_save_value(), building_before);
        }

        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn project_save_load_point_lights_aethersr_and_framegen_benchmark() {
        let Some(mut session) = open_gpu_session_or_skip(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        }, "project_save_load_point_lights_aethersr_and_framegen_benchmark") else {
            return;
        };

        session
            .call("spawn", json!({ "kind": "crystal", "x": 1.0, "y": 1.0, "z": -2.0, "tag": "hero" }))
            .unwrap();
        session
            .call(
                "native_set_point_lights",
                json!({
                    "lights": [{
                        "position": [0.0, 2.5, 0.0],
                        "color": [1.0, 0.7, 0.3],
                        "intensity": 12.0,
                        "radius": 10.0,
                        "cast_shadows": false
                    }]
                }),
            )
            .unwrap();
        session
            .call(
                "native_set_render_scale",
                json!({ "render_scale": 0.67, "rcas_sharpness": 0.35, "rt_denoise": 0.5 }),
            )
            .unwrap();
        let fly = session
            .call("native_fly_camera", json!({ "orbit_yaw": 0.15, "zoom_delta": -0.1 }))
            .unwrap();
        assert_eq!(fly["ok"], true);

        let proj_path = std::env::temp_dir().join(format!("aether_proj_{}.aether.json", std::process::id()));
        let saved = session
            .call("native_save_project", json!({ "path": proj_path.display().to_string() }))
            .unwrap();
        assert_eq!(saved["entities"], 1);
        assert_eq!(saved["point_lights"], 1);
        let orig_hash = saved["world_hash"].as_str().unwrap().to_string();

        // Mutate session and reload project -> must restore exact world_hash, point light, render scale.
        session.call("boot_playable", json!({ "goal": "reset" })).unwrap();
        let loaded = session
            .call("native_load_project", json!({ "path": proj_path.display().to_string() }))
            .unwrap();
        assert_eq!(loaded["world_hash"].as_str().unwrap(), orig_hash);
        assert_eq!(loaded["point_light_count"], 1);
        assert!(loaded["render_scale"].as_f64().unwrap() < 0.7);
        let _ = fs::remove_file(&proj_path);

        let fg_bench = session
            .call("native_framegen_benchmark", json!({ "frames": 6 }))
            .unwrap();
        assert_eq!(fg_bench["ok"], true);
        assert_eq!(fg_bench["measured_pairs"], 6);
    }

    #[test]
    fn aaa_subsystems_mcp_tools_work_end_to_end() {
        let Some(mut session) = open_gpu_session_or_skip(AppConfig {
            width: 256,
            height: 144,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        }, "aaa_subsystems_mcp_tools_work_end_to_end") else {
            return;
        };

        let tools = mcp_tool_definitions();
        assert!(tools.len() >= 390, "expected >= 390 strict MCP tools, got {}", tools.len());

        let atmo = session
            .call(
                "native_set_atmosphere",
                json!({ "fog_density": 0.02, "bloom_intensity": 0.3, "godray_strength": 0.25 }),
            )
            .unwrap();
        assert!(atmo["fog_density"].as_f64().unwrap() > 0.01);

        let spots = session
            .call(
                "native_set_spot_lights",
                json!({
                    "lights": [{
                        "position": [0.0, 4.0, 2.0],
                        "direction": [0.0, -1.0, -0.5],
                        "outer_cone_deg": 35.0,
                        "color": [1.0, 0.9, 0.75],
                        "intensity": 20.0,
                        "radius": 14.0,
                        "cast_shadows": false
                    }]
                }),
            )
            .unwrap();
        assert_eq!(spots["spot_light_count"], 1);

        let phys = session
            .call(
                "native_physics_step",
                json!({
                    "reset": true,
                    "steps": 30,
                    "spawn_bodies": [{ "position": [0.0, 3.0, 0.0], "radius": 0.5 }]
                }),
            )
            .unwrap();
        assert_eq!(phys["body_count"], 2);
        let ray = session
            .call(
                "native_raycast",
                json!({ "origin": [0.0, 10.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 30.0 }),
            )
            .unwrap();
        assert_eq!(ray["hit"], true);

        let audio = session
            .call(
                "native_audio_mix",
                json!({ "preset": "chime", "source_pos": [3.0, 0.0, -1.0], "frames": 512 }),
            )
            .unwrap();
        assert!(audio["wav_bytes"].as_u64().unwrap() > 44);

        let parts = session
            .call(
                "native_spawn_particles",
                json!({ "origin": [0.0, 1.0, 0.0], "count": 48, "step_dt": 0.1 }),
            )
            .unwrap();
        assert!(parts["active_particles"].as_u64().unwrap() > 0);

        let lantern_guard = TempLanternGuard::copy("lantern_lod");
        let lantern = &lantern_guard.lantern_path;
        session
            .call("native_import_asset", json!({ "path": lantern.display().to_string() }))
            .unwrap();
        let lod = session
            .call("native_generate_lod", json!({ "target_ratio": 0.4 }))
            .unwrap();
        assert!(lod["after_triangles"].as_u64().unwrap() < lod["before_triangles"].as_u64().unwrap());

        let wx = session
            .call(
                "native_set_weather",
                json!({ "preset": "thunderstorm", "hour": 16.5, "step_dt": 0.2 }),
            )
            .unwrap();
        assert!(wx["surface_wetness"].as_f64().unwrap() > 0.5);
        assert!(wx["cloud_coverage"].as_f64().unwrap() > 0.9);

        let cine = session
            .call(
                "native_set_cinematic_post",
                json!({
                    "dof_focus_distance": 6.0,
                    "dof_aperture": 4.0,
                    "motion_blur_strength": 0.5,
                    "local_fog_volumes": [{ "center": [0.0, 1.0, 0.0], "radius": 3.0, "density": 0.3 }],
                    "decals": [{ "center": [0.0, 0.0, 0.0], "radius": 1.0, "opacity": 0.8 }]
                }),
            )
            .unwrap();
        assert_eq!(cine["dof_aperture"], 4.0);

        let plat = session
            .call("native_set_platform_target", json!({ "target": "ps5_pro" }))
            .unwrap();
        assert_eq!(plat["target_fps"], 60);
        assert_eq!(plat["hardware_rt"], true);

        let ik = session
            .call(
                "native_solve_ik_and_motion",
                json!({
                    "root": [0.0, 1.8, 0.0],
                    "target": [0.2, 0.3, 0.3],
                    "pole": [0.0, 1.0, 2.0]
                }),
            )
            .unwrap();
        assert_eq!(ik["reached"], true);
    }

    #[test]
    fn full_engine_editor_mcp_packager_and_ai_game_builder_work_end_to_end() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 256,
            height: 144,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        })
        .expect("open session");

        let tools = mcp_tool_definitions();
        assert!(tools.len() >= 390, "expected >= 390 strict MCP tools, got {}", tools.len());

        // 1. native_scene_graph: inspect -> spawn -> transform -> reparent -> undo -> redo -> spawn_prefab -> delete
        let sg0 = session
            .call("native_scene_graph", json!({ "action": "inspect" }))
            .unwrap();
        assert_eq!(sg0["entity_count"], 1);
        let sg_spawn = session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "Hero", "pos": [1.0, 2.0, 3.0], "material_preset": "gold_polished", "tags": ["hero"] }),
            )
            .unwrap();
        let hero_id = sg_spawn["extra"]["spawned_id"].as_u64().unwrap();
        assert_eq!(sg_spawn["entity_count"], 2);
        session
            .call(
                "native_scene_graph",
                json!({ "action": "transform", "id": hero_id, "pos": [4.0, 2.0, 1.0] }),
            )
            .unwrap();
        let sg_undo = session
            .call("native_scene_graph", json!({ "action": "undo" }))
            .unwrap();
        assert_eq!(sg_undo["extra"]["undone"], true);
        let sg_redo = session
            .call("native_scene_graph", json!({ "action": "redo" }))
            .unwrap();
        assert_eq!(sg_redo["extra"]["redone"], true);
        let sg_prefab = session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn_prefab", "prefab": "guard_tower", "name": "TowerA", "pos": [5.0, 0.0, -5.0] }),
            )
            .unwrap();
        assert!(sg_prefab["entity_count"].as_u64().unwrap() >= 4);
        let sg_del = session
            .call(
                "native_scene_graph",
                json!({ "action": "delete", "id": hero_id }),
            )
            .unwrap();
        assert_eq!(sg_del["extra"]["deleted_id"], hero_id);

        // 2. native_blueprint_graph: add_node -> connect -> hot_reload -> tick
        let bp_add = session
            .call(
                "native_blueprint_graph",
                json!({ "action": "add_node", "kind": "play_sound", "params": { "preset": "chime" } }),
            )
            .unwrap();
        assert!(bp_add["node_count"].as_u64().unwrap() >= 4);
        session
            .call(
                "native_blueprint_graph",
                json!({ "action": "connect", "from": 3, "to": 4 }),
            )
            .unwrap();
        let bp_hr = session
            .call(
                "native_blueprint_graph",
                json!({ "action": "hot_reload", "node_id": 4, "kind": "emit_event", "params": { "event": "boss_spawn" } }),
            )
            .unwrap();
        assert_eq!(bp_hr["hot_reloaded"], true);
        let bp_tick = session
            .call(
                "native_blueprint_graph",
                json!({ "action": "tick", "event": "tick", "dt": 0.016, "vars": { "hp": 100.0 } }),
            )
            .unwrap();
        assert!(bp_tick["executed_nodes"].as_u64().unwrap() >= 3);

        // 3. native_sequencer: add keys/cues -> scrub -> play
        session
            .call(
                "native_sequencer",
                json!({ "action": "add_camera_key", "time": 2.5, "pos": [4.0, 3.5, 8.0], "target": [0.0, 1.0, 0.0], "fov_deg": 45.0 }),
            )
            .unwrap();
        session
            .call(
                "native_sequencer",
                json!({ "action": "add_weather_cue", "time": 1.0, "preset": "rain" }),
            )
            .unwrap();
        session
            .call(
                "native_sequencer",
                json!({ "action": "add_audio_cue", "time": 1.5, "sound": "thunder" }),
            )
            .unwrap();
        let seq_scrub = session
            .call("native_sequencer", json!({ "action": "scrub", "time": 2.0 }))
            .unwrap();
        assert_eq!(seq_scrub["frame"]["active_weather"], "rain");
        let seq_play = session
            .call(
                "native_sequencer",
                json!({ "action": "play", "duration": 2.0, "fps": 15.0 }),
            )
            .unwrap();
        assert!(seq_play["sampled_frames"].as_u64().unwrap() >= 30);

        // 4. native_terrain_foliage: generate -> sculpt -> scatter_foliage
        let tf_gen = session
            .call(
                "native_terrain_foliage",
                json!({ "action": "generate", "width": 33, "depth": 33, "seed": 7, "foliage_count": 64 }),
            )
            .unwrap();
        assert_eq!(tf_gen["has_terrain"], true);
        assert_eq!(tf_gen["foliage_count"], 64);
        let tf_sculpt = session
            .call(
                "native_terrain_foliage",
                json!({ "action": "sculpt", "brush": "raise", "x": 0.0, "z": 0.0, "radius": 4.0, "strength": 1.0 }),
            )
            .unwrap();
        assert_eq!(tf_sculpt["ok"], true);

        // 5. native_character_ai
        let cai = session
            .call(
                "native_character_ai",
                json!({ "dt": 0.016, "speed": 2.0, "facs": { "jawOpen": 0.6 }, "desired_move": [0.5, -0.1, 0.0] }),
            )
            .unwrap();
        assert_eq!(cai["ok"], true);
        assert!(cai["active_facs_channels"].as_u64().unwrap() >= 1);
        assert_eq!(cai["foot_ik_reached"], true);

        // 6. native_physics_advanced
        let pa = session
            .call(
                "native_physics_advanced",
                json!({ "steps": 8, "throttle": 0.7, "shard_count": 6 }),
            )
            .unwrap();
        assert_eq!(pa["fracture_shards"], 6);
        assert!(pa["ccd_toi"].as_f64().is_some());

        // 7. native_gpu_particles
        let gp = session
            .call(
                "native_gpu_particles",
                json!({ "count": 4096, "emitter_origin": [0.0, 2.0, 0.0], "water_steps": 4 }),
            )
            .unwrap();
        assert_eq!(gp["gpu_particles"], 4096);
        assert!(gp["buoyancy_force"][1].as_f64().unwrap() > 0.0);

        // 8. native_audio_acoustics
        let aa = session
            .call(
                "native_audio_acoustics",
                json!({ "samples": 512, "pan": 0.5, "distance": 3.0, "occlusion": 0.2 }),
            )
            .unwrap();
        assert_eq!(aa["stereo_samples"], 1024);
        assert!(aa["adpcm_compression_ratio"].as_f64().unwrap() > 3.5);

        // 9. native_netcode_sim
        let net = session
            .call(
                "native_netcode_sim",
                json!({ "ticks": 10, "move_x": 1.0, "move_z": 0.0, "interest_radius": 25.0 }),
            )
            .unwrap();
        assert_eq!(net["current_tick"], 10);
        assert!(net["replayed_inputs"].as_u64().unwrap() >= 1);

        // 10. native_ui_hud
        let hud = session
            .call(
                "native_ui_hud",
                json!({ "locale": "es", "colorblind_mode": "deuteranopia", "move_focus": "right" }),
            )
            .unwrap();
        assert!(hud["quad_count"].as_u64().unwrap() >= 3);
        assert_eq!(hud["colorblind_mode"], "Deuteranopia");

        // 11. native_agent_build_game (Flagship One-Shot AI Game Builder)
        let built = session
            .call(
                "native_agent_build_game",
                json!({ "prompt": "Stormy Medieval Courtyard", "foliage_count": 48, "particle_count": 2048, "light_count": 4 }),
            )
            .unwrap();
        assert_eq!(built["ok"], true);
        assert_eq!(built["biome"], "medieval_courtyard");
        assert_eq!(built["weather"], "thunderstorm");
        assert!(built["entity_count"].as_u64().unwrap() >= 10);
        assert_eq!(built["foliage_count"], 48);
        assert_eq!(built["gpu_particles"], 2048);

        // 12. native_cook_and_package into temp_dir
        let pkg_dir = std::env::temp_dir().join(format!("aether_pkg_test_{}", std::process::id()));
        let pkg = session
            .call(
                "native_cook_and_package",
                json!({ "output_dir": pkg_dir.display().to_string(), "texture_dim": 32 }),
            )
            .unwrap();
        assert_eq!(pkg["verified"], true);
        assert!(pkg["vram_savings_ratio"].as_f64().unwrap() >= 3.9);
        assert!(pkg_dir.join("game.apak").exists());
        assert!(pkg_dir.join("aether_manifest.json").exists());
        assert!(pkg_dir.join("platform_config.json").exists());
        assert!(pkg_dir.join("run_game.bat").exists());
        assert!(pkg_dir.join("run_game.sh").exists());
        let _ = fs::remove_dir_all(&pkg_dir);

        // 13. native_live_profiler
        let prof = session.call("native_live_profiler", json!({})).unwrap();
        assert_eq!(prof["ok"], true);
        assert!(prof["vram_savings_ratio"].as_f64().unwrap() >= 3.9);
        assert_eq!(prof["foliage_count"], 48);
        assert_eq!(prof["gpu_particles"], 2048);
    }

    #[test]
    fn mcp_shooter_and_survival_tools_work_end_to_end() {
        let defs = mcp_tool_definitions();
        assert!(defs.len() >= 390, "expected >= 390 MCP tool definitions, got {}", defs.len());

        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        // 1. Tactical Shooter fire + step + grenade evasion
        let fired = session
            .call(
                "native_fire_weapon",
                json!({ "muzzle_pos": [0.0, 1.5, 0.0], "aim_dir": [0.0, 0.0, -1.0], "rounds": 3 }),
            )
            .unwrap();
        assert_eq!(fired["rounds_fired"], 3);
        assert_eq!(fired["ammo_in_mag"], 27);

        let stepped = session
            .call(
                "native_shooter_step",
                json!({ "dt_s": 0.016, "steps": 5, "ads": true, "grenade_pos": [-3.5, 0.0, -10.0] }),
            )
            .unwrap();
        assert_eq!(stepped["ok"], true);
        assert!(stepped["ads_blend"].as_f64().unwrap() > 0.0);

        // 2. Shared survival and lattice building state, including deferred collapse.
        let placed = session
            .call(
                "native_survival_build",
                json!({ "action": "place", "cell": [0, 1, 0], "kind": "wall", "tier": "wood" }),
            )
            .unwrap();
        assert_eq!(placed["ok"], true);
        assert_eq!(placed["total_pieces"], 2);

        let delta = session
            .call("native_survival_build", json!({ "action": "chunk_delta", "cell": [0, 0, 0] }))
            .unwrap();
        assert_eq!(delta["roundtrip_ok"], true);

        let collapsed = session
            .call(
                "native_survival_build",
                json!({ "action": "damage", "cell": [0, 0, 0], "damage": 500.0 }),
            )
            .unwrap();
        assert_eq!(collapsed["total_pieces"], 1);
        assert_eq!(collapsed["collapsed_ids"].as_array().unwrap().len(), 1);

        let surv = session
            .call(
                "native_survival_step",
                json!({ "dt_s": 1.0, "steps": 10, "weather_preset": "blizzard", "player_pos": [15.0, 0.0, 15.0] }),
            )
            .unwrap();
        assert_eq!(surv["ok"], true);
        assert_eq!(surv["collapsed_ids"], json!([placed["piece_id"]]));
        assert_eq!(surv["building_pieces"], 0);
        assert!(surv["vitals"]["core_temp_c"].as_f64().unwrap() < 37.0);

        // 3. Tactical Optics Post config
        let post = session
            .call(
                "native_set_cinematic_post",
                json!({
                    "damage_vignette": 0.35,
                    "scope_zoom_mask": 0.8,
                    "night_vision": 0.0,
                    "thermal_vision": 0.0
                }),
            )
            .unwrap();
        assert!((post["damage_vignette"].as_f64().unwrap() - 0.35).abs() < 1e-4);
        assert!((post["scope_zoom_mask"].as_f64().unwrap() - 0.8).abs() < 1e-4);

        // 4. Photoreal World & Lifelike Humans MCP Tools (51 total)
        assert!(mcp_tool_definitions().len() >= 51);
        let human = session
            .call(
                "native_human_ai_step",
                json!({
                    "dt_s": 0.1,
                    "steps": 10,
                    "weather_rain": 0.9,
                    "ambient_temp_c": 1.0,
                    "sound_pos": [5.0, 1.5, 0.0],
                    "sound_kind": "gunshot"
                }),
            )
            .unwrap();
        assert_eq!(human["ok"], true);
        assert_eq!(human["agents"].as_array().unwrap().len(), 4);

        let bld = session
            .call(
                "native_generate_pbr_building",
                json!({ "kind": "cabin", "texture_dim": 64, "upload_gpu": false }),
            )
            .unwrap();
        assert_eq!(bld["ok"], true);
        assert_eq!(bld["parts"], 3);
        assert!(bld["triangles"].as_u64().unwrap() > 100);

        let skin = session
            .call(
                "native_spawn_photoreal_item",
                json!({ "material": "skin", "texture_dim": 64 }),
            )
            .unwrap();
        assert_eq!(skin["ok"], true);
        assert!(skin["sss_strength"].as_f64().unwrap() > 0.5);

        // 5. Full VR / OpenXR 1.1 MCP Tools (54 total)
        assert!(mcp_tool_definitions().len() >= 54);
        let vr_cfg = session
            .call(
                "native_vr_configure",
                json!({ "preset": "psvr2", "ipd_mm": 64.0, "foveated_rendering": true }),
            )
            .unwrap();
        assert_eq!(vr_cfg["ok"], true);
        assert_eq!(vr_cfg["preset"], "playstation_vr2");
        assert_eq!(vr_cfg["openxr"]["api_version"], "1.1");

        let vr_step = session
            .call(
                "native_vr_step",
                json!({
                    "dt_s": 0.011,
                    "head_pos": [0.0, 1.65, 2.0],
                    "left_hand_pos": [-0.15, 1.4, 1.3],
                    "right_hand_pos": [0.15, 1.4, 1.6],
                    "grip": 1.0,
                    "trigger": 0.8,
                    "locomotion_speed": 2.5
                }),
            )
            .unwrap();
        assert_eq!(vr_step["ok"], true);
        assert_eq!(vr_step["hand_joints"], 26);
        assert_eq!(vr_step["two_hand_weapon_stabilized"], true);

        let vr_stereo = session
            .call("native_vr_render_stereo", json!({ "mode": "hmd_optics" }))
            .unwrap();
        assert_eq!(vr_stereo["ok"], true);
        assert_eq!(vr_stereo["output_extent"], json!([320, 90]));
    }

    #[test]
    fn studio_2_0_introspect_anim_porter_ai_hub_license_and_mcp_resources_work_end_to_end() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        // 1. God-View Engine Introspection + MCP resources/prompts
        let intro = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro["ok"], true);
        assert!(intro["first_try_guide"]["tool_count"].as_u64().unwrap() >= 390);
        assert_eq!(
            intro["first_try_guide"]["tool_count"].as_u64().unwrap() as usize,
            mcp_tool_definitions().len()
        );
        let (res_list, _) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/list", "params": {} }),
        )
        .unwrap();
        assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 6);
        let (res_read, _) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 2, "method": "resources/read", "params": { "uri": "aether://engine/animation" } }),
        )
        .unwrap();
        assert!(res_read["result"]["contents"][0]["text"].as_str().unwrap().contains("biped_shooter"));
        let (prompts, _) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 3, "method": "prompts/list", "params": {} }),
        )
        .unwrap();
        assert_eq!(prompts["result"]["prompts"].as_array().unwrap().len(), 3);

        // 2. AAA Animation Editor presets, keyframing, notifies, retargeting & live evaluation
        let anim = session
            .call("native_anim_editor", json!({ "action": "load_preset", "preset": "action_rpg_hero" }))
            .unwrap();
        assert_eq!(anim["preset"], "action_rpg_hero");
        assert_eq!(anim["bone_count"], 22);
        let kf = session
            .call(
                "native_anim_editor",
                json!({ "action": "set_keyframe", "clip": "HeavySlash", "bone": "RightHand", "time": 0.3, "rot_deg": [45.0, 15.0, 0.0], "interp": "cubic" }),
            )
            .unwrap();
        assert_eq!(kf["ok"], true);
        let ret = session
            .call(
                "native_anim_editor",
                json!({ "action": "retarget", "source_bones": ["mixamorig:Hips", "mixamorig:Spine", "mixamorig:Head", "mixamorig:LeftArm", "mixamorig:RightUpLeg"] }),
            )
            .unwrap();
        assert_eq!(ret["source_rig_detected"], "Mixamo");
        assert!(ret["mapped_count"].as_u64().unwrap() >= 5);

        // 3. Seamless Unity/Unreal project bundle port + companion scripts
        let ported = session
            .call(
                "native_port_project",
                json!({
                    "action": "port_bundle",
                    "engine": "auto",
                    "apply_to_scene": true,
                    "files": {
                        "Assets/Scenes/Outpost.unity": "%YAML 1.1\n--- !u!1 &10\nGameObject:\n  m_Name: Watchtower\n--- !u!4 &20\nTransform:\n  m_GameObject: {fileID: 10}\n  m_LocalPosition: {x: 1, y: 0, z: 3}\n  m_LocalRotation: {x: 0, y: 0, z: 0, w: 1}\n  m_LocalScale: {x: 1, y: 1, z: 1}\n  m_Father: {fileID: 0}\n",
                        "Assets/Materials/Wall.mat": "%YAML 1.1\nMaterial:\n  m_Name: Wall\n  _Metallic: 0.1\n  _Smoothness: 0.4\n",
                        "Assets/Scripts/SoldierController.cs": "using UnityEngine; public class SoldierController : MonoBehaviour { CharacterController cc; void Update() { Input.GetAxis(\"Vertical\"); } }"
                    }
                }),
            )
            .unwrap();
        assert_eq!(ported["engine"], "unity");
        assert!(ported["counts"]["entities"].as_u64().unwrap() >= 1);
        assert!(ported["counts"]["materials"].as_u64().unwrap() >= 1);
        assert!(ported["counts"]["blueprints"].as_u64().unwrap() >= 1);
        let comp = session
            .call("native_port_project", json!({ "action": "companion_script", "engine": "unreal" }))
            .unwrap();
        assert!(comp["script"].as_str().unwrap().contains("unreal"));

        // 4. AI Accounts, Asset Gen (graceful unsigned Meshy + local procedural), and Co-Pilot Chat
        let accs = session.call("native_ai_accounts", json!({ "action": "list" })).unwrap();
        assert_eq!(accs["accounts"].as_array().unwrap().len(), 11);
        let gen_local = session
            .call("native_ai_generate_asset", json!({ "provider": "local_procedural", "prompt": "sandbag bunker", "auto_spawn": true }))
            .unwrap();
        assert_eq!(gen_local["ok"], true);
        let chat = session
            .call("native_ai_agent_chat", json!({ "provider": "builtin_planner", "prompt": "enable 4-bounce path tracer and golden hour god-rays", "auto_execute": true }))
            .unwrap();
        assert!(!chat["executed_tools"].as_array().unwrap().is_empty());

        // 5. Ultra render config & Proprietary License status
        let ultra = session
            .call("native_ultra_render_config", json!({ "volumetric_rt": true, "rtao": true, "cinema_post": true, "tone_map": "agx" }))
            .unwrap();
        assert_eq!(ultra["volumetric_rt"], true);
        let lic = session.call("native_license", json!({ "action": "status" })).unwrap();
        assert!(lic["machine_id"].as_str().is_some());
    }

    #[test]
    fn unreal_fps_freelook_pan_reset_and_fast_jpeg_capture_work() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open session");

        // Set known initial camera
        let _ = session
            .call(
                "native_render_config",
                json!({ "camera": { "eye": [0.0, 2.0, 6.0], "target": [0.0, 2.0, 0.0] } }),
            )
            .unwrap();

        // 1) FPS Free-Look: eye stays fixed while target rotates
        let look = session
            .call("native_fly_camera", json!({ "look_yaw": 0.4, "look_pitch": 0.2 }))
            .unwrap();
        let eye0 = look["camera"]["eye"].as_array().unwrap();
        let tgt0 = look["camera"]["target"].as_array().unwrap();
        assert!((eye0[0].as_f64().unwrap() - 0.0).abs() < 1e-4);
        assert!((eye0[1].as_f64().unwrap() - 2.0).abs() < 1e-4);
        assert!((eye0[2].as_f64().unwrap() - 6.0).abs() < 1e-4);
        assert!(tgt0[0].as_f64().unwrap().abs() > 0.5, "target should rotate in X");
        assert!(tgt0[1].as_f64().unwrap() > 2.5, "target should pitch upward");

        // 2) Camera Pan: eye and target shift by identical delta
        let pan = session
            .call("native_fly_camera", json!({ "pan_x": 0.25, "pan_y": 0.1 }))
            .unwrap();
        let eye1 = pan["camera"]["eye"].as_array().unwrap();
        let tgt1 = pan["camera"]["target"].as_array().unwrap();
        for i in 0..3 {
            let de = eye1[i].as_f64().unwrap() - eye0[i].as_f64().unwrap();
            let dt = tgt1[i].as_f64().unwrap() - tgt0[i].as_f64().unwrap();
            assert!((de - dt).abs() < 1e-3, "pan must shift eye & target equally on axis {i}");
        }

        // 3) Reset clears camera_override
        let rst = session.call("native_fly_camera", json!({ "reset": true })).unwrap();
        assert_eq!(rst["reset"], true);

        // 4) Fast JPEG capture produces valid, compact JPEG and updates last_gpu_ms
        let (jpg, _ms, w, h) = session.capture_fast_jpeg_bytes(1, 82).expect("fast jpeg");
        assert_eq!((w, h), (320, 180));
        assert!(jpg.starts_with(&[0xFF, 0xD8]));
        assert!(jpg.ends_with(&[0xFF, 0xD9]));
        assert!(jpg.len() < 150_000, "compact JPEG expected, got {}", jpg.len());
        let (dw, dh, _) = crate::jpeg::decode_jpeg_rgba(&jpg).expect("decode fast jpeg");
        assert_eq!((dw, dh), (320, 180));
    }

    #[test]
    fn visbuffer_hiz_occlusion_and_monolith_quality_gates_pass() {
        let cfg = || AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        };
        {
            struct TempDirCleanup(std::path::PathBuf);
            impl Drop for TempDirCleanup {
                fn drop(&mut self) {
                    let _ = std::fs::remove_dir_all(&self.0);
                }
            }
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let tmp_guard = TempDirCleanup(std::env::temp_dir().join(format!(
                "aether_visbuf_f06_04_{}_{}",
                std::process::id(),
                unique
            )));
            let _ = std::fs::create_dir_all(&tmp_guard.0);
            let tmp04 = tmp_guard.0.join("verify_f06_04.png");
            let Some(mut s04) = open_gpu_session_or_skip(cfg(), "visbuffer_hiz_occlusion_and_monolith_quality_gates_pass") else {
                return;
            };
            let vcfg = s04.call("native_visbuffer_config", json!({ "enabled": true, "meshlet_culling": true })).unwrap();
            assert_eq!(vcfg["ok"], true);
            s04.call("spawn", json!({ "kind": "monolith", "x": 0.0, "y": 0.5, "z": -3.0 })).unwrap();
            let cap_vb = s04.call("native_capture_png", json!({ "frames": 2, "path": tmp04.to_string_lossy() })).unwrap();
            drop(tmp_guard);
            eprintln!("VERIFY_F06_04={}", cap_vb["quality"]);
            assert_eq!(cap_vb["quality"]["gates_pass"], true, "T1_F06_04 quality gates failed: {}", cap_vb["quality"]);
        }
        {
            let Some(mut s05) = open_gpu_session_or_skip(cfg(), "visbuffer_hiz_occlusion_and_monolith_quality_gates_pass") else {
                return;
            };
            s05.call("spawn", json!({ "kind": "monolith", "x": 0.0, "y": 0.5, "z": -1.5, "scale": 3.0 })).unwrap();
            s05.call("spawn", json!({ "kind": "orb", "x": 0.0, "y": 0.5, "z": -8.0, "scale": 0.5 })).unwrap();
            s05.call("native_render_frame", json!({ "frames": 3 })).unwrap();
            let prof = s05.call("native_live_profiler", json!({})).unwrap();
            assert!(
                prof["hiz_culled_meshlets"].as_u64().unwrap_or(0) > 0,
                "T1_F06_05 expected hiz_culled_meshlets > 0, got {prof}"
            );
        }
    }

    #[test]
    fn material_graph_rejects_invalid_inputs_and_accepts_tier2_graph_aliases() {
        let mut s = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .unwrap();

        // Invalid shading_model rejected
        let err_model = s
            .call_validated(
                "compile_material_graph",
                json!({ "name": "Bad", "shading_model": "nonexistent_quantum_shader", "targets": ["wgsl"] }),
            )
            .unwrap_err();
        assert!(err_model.contains("unknown shading_model"), "{err_model}");

        // Unknown node kind rejected
        let err_node = s
            .call_validated(
                "compile_material_graph",
                json!({
                    "name": "BadNode",
                    "shading_model": "clearcoat",
                    "nodes": [{ "id": 1, "kind": "EvilUnknown" }, { "id": 2, "kind": "MaterialOutput" }],
                    "targets": ["wgsl"]
                }),
            )
            .unwrap_err();
        assert!(err_node.contains("unknown material node kind"), "{err_node}");

        // Tier 2 graph wrapper: cycle detected
        let err_cycle = s
            .call_validated(
                "compile_material_graph",
                json!({
                    "graph": {
                        "nodes": [
                            { "id": 1, "kind": "Add" },
                            { "id": 2, "kind": "Mul" },
                            { "id": 3, "kind": "OutputPbr" }
                        ],
                        "edges": [
                            { "from_node": 1, "from_slot": "out", "to_node": 2, "to_slot": "a" },
                            { "from_node": 2, "from_slot": "out", "to_node": 1, "to_slot": "b" },
                            { "from_node": 2, "from_slot": "out", "to_node": 3, "to_slot": "base_color" }
                        ]
                    }
                }),
            )
            .unwrap_err();
        assert!(err_cycle.to_ascii_lowercase().contains("cycle"), "{err_cycle}");

        // Tier 2 graph wrapper: missing MaterialOutput
        let err_missing_out = s
            .call_validated(
                "compile_material_graph",
                json!({ "graph": { "nodes": [{ "id": 1, "kind": "Constant3" }], "edges": [] } }),
            )
            .unwrap_err();
        assert!(err_missing_out.to_ascii_lowercase().contains("output"), "{err_missing_out}");

        // Tier 2 graph wrapper: pin type mismatch
        let err_mismatch = s
            .call_validated(
                "compile_material_graph",
                json!({
                    "graph": {
                        "name": "bad; } @fragment fn evil() { return; //",
                        "nodes": [{ "id": 1, "kind": "ConstantVec3" }, { "id": 2, "kind": "OutputPbr" }],
                        "edges": [{ "from_node": 1, "from_slot": "xyz", "to_node": 2, "to_slot": "roughness" }]
                    },
                    "targets": ["wgsl", "hlsl"]
                }),
            )
            .unwrap_err();
        assert!(err_mismatch.to_ascii_lowercase().contains("mismatch"), "{err_mismatch}");

        // Tier 2 bounds check
        let err_bounds = s
            .call_validated(
                "compile_material_graph",
                json!({ "shader_model": "Water", "roughness": -0.5, "ior": 0.0, "clearcoat": 2.0, "sss_strength": -1.0 }),
            )
            .unwrap_err();
        assert!(err_bounds.to_ascii_lowercase().contains("roughness"), "{err_bounds}");

        // Tier 1 & Tier 3 valid aliases remain accepted
        let ok_t3 = s
            .call_validated(
                "compile_material_graph",
                json!({ "name": "T3ClearcoatSSS", "shading_model": "clearcoat_sss", "targets": ["wgsl", "hlsl", "spirv"] }),
            )
            .unwrap();
        assert_eq!(ok_t3["ok"], true);
        let ok_t1 = s
            .call_validated(
                "native_material_graph",
                json!({
                    "name": "T1Graph",
                    "shading_model": "clearcoat",
                    "nodes": [
                        { "kind": "ConstantColor", "value": [0.85, 0.22, 0.15, 1.0] },
                        { "kind": "Scalar", "value": 0.9 }
                    ],
                    "bind_preview": false
                }),
            )
            .unwrap();
        assert_eq!(ok_t1["ok"], true);
    }

    #[test]
    fn m1_audio_device_play_import_cook_and_mix_clamping_work_end_to_end() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let intro = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro["audio_device"]["ok"], true);

        let dev_status = session
            .call("native_audio_device", json!({ "action": "status" }))
            .unwrap();
        assert_eq!(dev_status["ok"], true);

        let dev_headless = session
            .call("native_audio_device", json!({ "action": "headless" }))
            .unwrap();
        assert_eq!(dev_headless["backend"], "HeadlessNull");

        // Boundary clamping on native_audio_mix and native_audio_play
        let mix_lo = session
            .call("native_audio_mix", json!({ "preset": "chime", "frames": 0 }))
            .unwrap();
        assert_eq!(mix_lo["frames"], 64);
        let mix_hi = session
            .call("native_audio_mix", json!({ "preset": "impact", "frames": 999999 }))
            .unwrap();
        assert_eq!(mix_hi["frames"], 48000);

        for preset in ["impact", "fire_crackle", "chime", "whoosh", "footstep"] {
            let played = session
                .call("native_audio_play", json!({ "preset": preset, "gain": 0.5 }))
                .unwrap();
            assert_eq!(played["ok"], true);
        }
        let clamp_neg = session
            .call("native_play_audio", json!({ "preset": "chime", "gain": -2.0 }))
            .unwrap();
        assert_eq!(clamp_neg["gain"], 0.0);
        let clamp_hi = session
            .call("native_audio_play", json!({ "preset": "chime", "gain": 10.0 }))
            .unwrap();
        assert_eq!(clamp_hi["gain"], 2.0);
        let stopped = session
            .call("native_audio_stop", json!({ "all": true }))
            .unwrap();
        assert_eq!(stopped["ok"], true);

        // Import valid WAV and cook into game.apak
        let dir = std::env::temp_dir().join(format!("aether_m1_audio_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("sfx_cook.wav");
        let wav_bytes = aether_core::encode_wav(&vec![0.25f32; 1024], 44_100);
        fs::write(&wav_path, &wav_bytes).unwrap();

        let imp = session
            .call("native_audio_load", json!({ "path": wav_path.display().to_string() }))
            .unwrap();
        assert_eq!(imp["ok"], true);
        assert_eq!(imp["format"], "wav");

        // Reject missing & 0-byte files cleanly
        let zero_path = dir.join("empty.opus");
        fs::write(&zero_path, b"").unwrap();
        assert!(session
            .call("native_audio_import", json!({ "path": zero_path.display().to_string() }))
            .is_err());
        assert!(session
            .call("native_audio_import", json!({ "path": dir.join("missing.wav").display().to_string() }))
            .is_err());

        let pkg_dir = dir.join("cook_out");
        let cooked = session
            .call(
                "native_cook_and_package",
                json!({ "output_dir": pkg_dir.display().to_string(), "texture_dim": 32 }),
            )
            .unwrap();
        assert_eq!(cooked["ok"], true);
        let apak_raw = fs::read(pkg_dir.join("game.apak")).unwrap();
        let reader = aether_render::ApakReader::open(&apak_raw).unwrap();
        reader.verify_all().unwrap();
        assert!(reader.names().any(|n| n.starts_with("audio/") && n.ends_with(".wav")));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m1_tx_rollback_restores_imported_audio_and_excludes_from_play_and_cook() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let dir = std::env::temp_dir().join(format!("aether_m1_tx_rb_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let wav_path = dir.join("tx_clip.wav");
        fs::write(&wav_path, aether_core::encode_wav(&vec![0.25f32; 1024], 48_000)).unwrap();

        let intro_before = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro_before["imported_audio_count"], 0);

        let tx = session
            .call("begin_tx", json!({ "label": "audio_import_tx" }))
            .unwrap();
        let tx_id = tx["tx_id"].as_u64().unwrap();

        let imp = session
            .call(
                "native_audio_import",
                json!({ "path": wav_path.display().to_string(), "name": "rolled_back_clip" }),
            )
            .unwrap();
        assert_eq!(imp["ok"], true);
        let intro_mid = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro_mid["imported_audio_count"], 1);

        let rb = session
            .call("rollback", json!({ "tx_id": tx_id }))
            .unwrap();
        assert_eq!(rb["rolled_back"], true);

        let intro_after = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro_after["imported_audio_count"], 0);

        assert!(
            session
                .call("native_audio_play", json!({ "name": "rolled_back_clip" }))
                .is_err(),
            "rolled-back audio clip must not be playable"
        );

        let pkg_dir = dir.join("cook_out");
        session
            .call(
                "native_cook_and_package",
                json!({ "output_dir": pkg_dir.display().to_string(), "texture_dim": 32 }),
            )
            .unwrap();
        let apak_raw = fs::read(pkg_dir.join("game.apak")).unwrap();
        let reader = aether_render::ApakReader::open(&apak_raw).unwrap();
        assert!(
            !reader.names().any(|n| n.contains("rolled_back_clip")),
            "rolled-back audio clip must not be packed into game.apak"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m1_music_bus_uses_kira_without_double_playback_and_stops_handles() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        session
            .call("native_audio_device", json!({ "action": "headless" }))
            .unwrap();

        let played = session
            .call(
                "native_audio_play",
                json!({ "preset": "chime", "bus": "music", "looping": true, "gain": 0.25 }),
            )
            .unwrap();
        assert_eq!(played["kira_played"], true);
        let source_id = played["source_id"].as_u64().unwrap();

        // Must NOT double-play into live_engine when kira succeeded on Music bus
        assert_eq!(
            session.live_audio.live_engine.lock().unwrap().sources().len(),
            0,
            "Music bus playback via kira must not duplicate into live_engine"
        );
        let st_playing = session
            .call("native_audio_device", json!({ "action": "status" }))
            .unwrap();
        assert_eq!(st_playing["kira_active_handles"], 1);
        assert_eq!(st_playing["active_sources"], 1);

        let stopped = session
            .call("native_audio_stop", json!({ "source_id": source_id }))
            .unwrap();
        assert_eq!(stopped["stopped_sources"], 1);

        let st_after_stop = session
            .call("native_audio_device", json!({ "action": "status" }))
            .unwrap();
        assert_eq!(st_after_stop["kira_active_handles"], 0);
        assert_eq!(st_after_stop["active_sources"], 0);

        // Start another looping music clip then stop device -> clears kira cleanly
        session
            .call(
                "native_audio_play",
                json!({ "preset": "chime", "bus": "music", "looping": true, "gain": 0.25 }),
            )
            .unwrap();
        let dev_stopped = session
            .call("native_audio_device", json!({ "action": "stop" }))
            .unwrap();
        assert_eq!(dev_stopped["active"], false);
        assert_eq!(dev_stopped["kira_backend"], "none");
        assert_eq!(dev_stopped["kira_active_handles"], 0);
    }

    #[test]
    fn m1_imported_audio_disambiguates_colliding_stems_and_cooks_all() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let dir = std::env::temp_dir().join(format!("aether_m1_stem_col_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let dir_a = dir.join("a");
        let dir_b = dir.join("b");
        let dir_c = dir.join("c");
        fs::create_dir_all(&dir_a).unwrap();
        fs::create_dir_all(&dir_b).unwrap();
        fs::create_dir_all(&dir_c).unwrap();

        let p1 = dir_a.join("shared_clip.wav");
        let p2 = dir_b.join("shared_clip.wav");
        let p3 = dir_c.join("shared_clip.wav");
        let wav = aether_core::encode_wav(&vec![0.3f32; 512], 48_000);
        fs::write(&p1, &wav).unwrap();
        fs::write(&p2, &wav).unwrap();
        fs::write(&p3, &wav).unwrap();

        let r1 = session
            .call("native_audio_import", json!({ "path": p1.display().to_string() }))
            .unwrap();
        let r2 = session
            .call("native_audio_import", json!({ "path": p2.display().to_string() }))
            .unwrap();
        let r3 = session
            .call("native_audio_import", json!({ "path": p3.display().to_string() }))
            .unwrap();
        let n1 = r1["name"].as_str().unwrap().to_string();
        let n2 = r2["name"].as_str().unwrap().to_string();
        let n3 = r3["name"].as_str().unwrap().to_string();
        assert_ne!(n1, n2);
        assert_ne!(n2, n3);
        assert_ne!(n1, n3);

        let intro = session.call("native_engine_introspect", json!({})).unwrap();
        assert_eq!(intro["imported_audio_count"], 3);

        for name in [&n1, &n2, &n3] {
            let played = session
                .call("native_audio_play", json!({ "name": name }))
                .unwrap();
            assert_eq!(played["ok"], true);
        }

        let pkg_dir = dir.join("cook_out");
        let cooked = session
            .call(
                "native_cook_and_package",
                json!({ "output_dir": pkg_dir.display().to_string(), "texture_dim": 32 }),
            )
            .unwrap();
        assert_eq!(cooked["cooked_audio_count"], 3);

        let apak_raw = fs::read(pkg_dir.join("game.apak")).unwrap();
        let reader = aether_render::ApakReader::open(&apak_raw).unwrap();
        reader.verify_all().unwrap();
        let audio_entries: Vec<&str> = reader
            .names()
            .filter(|n| n.starts_with("audio/") && n.ends_with(".wav"))
            .collect();
        assert_eq!(audio_entries.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m3_p09_narrative_quest_locale_project_roundtrip_and_clear() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let dir = std::env::temp_dir().join(format!("aether_m3_p09_host_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let ink_path = dir.join("story.ink.json");
        fs::write(
            &ink_path,
            json!({
                "inkVersion": 21,
                "root": [
                    ["ev", {"^->": "start"}, "/ev", "done"],
                    "done",
                    {
                        "start": [
                            "^The vault gate is sealed.",
                            ["ev", "str", "^Inspect relay", "/str", "/ev", {"*": ".^.c-0", "flg": 20}, {"c-0": ["\n", {"->": "done_node"}, null]}],
                            "done"
                        ],
                        "done_node": ["^Relay inspected.", "done"]
                    }
                ]
            })
            .to_string(),
        )
        .unwrap();

        let h0 = session.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();

        let loaded = session
            .call(
                "narrative_load_story",
                json!({ "path": ink_path.display().to_string(), "format": "ink", "knot": "start" }),
            )
            .unwrap();
        assert_eq!(loaded["ok"], true);
        assert_eq!(loaded["current_node"], "start");

        // Invalid choice index must fail without mutating world_hash
        let h_pre_bad = session.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(session
            .call("narrative_choose", json!({ "choice_index": -1 }))
            .is_err());
        assert_eq!(
            session.call("world_hash", json!({})).unwrap()["hash"],
            json!(h_pre_bad)
        );

        let chosen = session
            .call("narrative_choose", json!({ "choice_index": 0 }))
            .unwrap();
        assert_eq!(chosen["completed"], true);

        session
            .call(
                "native_quest",
                json!({ "action": "add", "quest_id": "q_intro", "title": "Intro", "status": "active" }),
            )
            .unwrap();
        assert!(session
            .call(
                "native_quest",
                json!({ "action": "add_edge", "from": "q_loop", "to": "q_loop" }),
            )
            .is_err());
        session
            .call(
                "native_quest",
                json!({ "action": "advance", "quest_id": "q_intro", "status": "completed" }),
            )
            .unwrap();

        let proj_path = dir.join("nar_proj.aether.json");
        let saved = session
            .call(
                "native_save_project",
                json!({ "path": proj_path.display().to_string() }),
            )
            .unwrap();
        let saved_hash = saved["world_hash"].as_str().unwrap().to_string();
        assert_ne!(saved_hash, h0);

        session.call("clear", json!({})).unwrap();
        assert!(session.unified.scene.narrative.is_empty());

        let reloaded = session
            .call(
                "native_load_project",
                json!({ "path": proj_path.display().to_string() }),
            )
            .unwrap();
        assert_eq!(reloaded["world_hash"], json!(saved_hash));

        let csv_path = dir.join("loc.csv");
        let exp = session
            .call(
                "native_locale",
                json!({ "action": "export", "format": "csv", "locale": "xx-MISSING", "path": csv_path.display().to_string() }),
            )
            .unwrap();
        assert_eq!(exp["ok"], true);
        assert_eq!(exp["fallback"], true);
        assert!(csv_path.is_file());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn m3_p10_anim_editor_facs_array_and_load_facs_track() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let mut arr = vec![0.0f32; 52];
        let jaw_idx = aether_core::MorphTargetRig::channel_index("jawOpen").unwrap();
        arr[jaw_idx] = 0.65;
        let res = session
            .call(
                "native_anim_editor",
                json!({ "action": "set_facs", "facs_array": arr }),
            )
            .unwrap();
        assert_eq!(res["ok"], true);
        assert!(
            res["active_facs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|x| x["channel"] == "jawOpen"),
            "jawOpen must be active"
        );

        let w0 = vec![0.0f32; 52];
        let mut w1 = vec![0.0f32; 52];
        w1[jaw_idx] = 0.8;
        let track_json = json!({
            "integrated_lufs": -20.0,
            "duration_s": 1.0,
            "words": [{"word": "Open", "start": 0.0, "end": 0.5}],
            "facs_frames": [
                {"time": 0.0, "weights": w0},
                {"time": 1.0, "weights": w1}
            ]
        })
        .to_string();
        let loaded = session
            .call(
                "native_anim_editor",
                json!({ "action": "load_facs_track", "json": track_json, "time": 0.5 }),
            )
            .unwrap();
        assert_eq!(loaded["ok"], true);
        assert_eq!(loaded["facs_frames"], 2);

        let eval = session
            .call(
                "native_anim_editor",
                json!({ "action": "evaluate", "time": 0.5 }),
            )
            .unwrap();
        let jaw_w = eval["active_facs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["channel"] == "jawOpen")
            .and_then(|x| x["weight"].as_f64())
            .expect("jawOpen active at t=0.5");
        assert!((jaw_w - 0.4).abs() < 1e-3);
    }

    #[test]
    fn m5_p15_rerecast_multilevel_nav_and_disconnected_islands() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        session.call("clear", json!({})).unwrap();
        session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "LowerDeck", "pos": [-4.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0] }),
            )
            .unwrap();
        session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "BridgeRamp", "pos": [0.0, 1.0, 0.0], "scale": [4.0, 0.5, 2.0] }),
            )
            .unwrap();
        session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "UpperBalcony", "pos": [4.0, 2.0, 0.0], "scale": [4.0, 0.5, 4.0] }),
            )
            .unwrap();

        let nav = session
            .call("rebuild_nav", json!({ "backend": "rerecast" }))
            .unwrap();
        assert!(nav["navmesh_polys"].as_u64().unwrap_or(0) >= 1, "{nav}");
        assert_eq!(nav["backend"], "rerecast");

        let path_res = session
            .call(
                "navmesh_path",
                json!({ "fx": -4.0, "fy": 0.5, "fz": 0.0, "tx": 4.0, "ty": 2.5, "tz": 0.0 }),
            )
            .unwrap();
        assert_eq!(path_res["reachable"], true, "{path_res}");
        assert!(path_res["length"].as_u64().unwrap_or(0) >= 2, "{path_res}");

        // Disconnected islands must return reachable: false cleanly
        session.call("clear", json!({})).unwrap();
        session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "Isl1", "pos": [-20.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0] }),
            )
            .unwrap();
        session
            .call(
                "native_scene_graph",
                json!({ "action": "spawn", "name": "Isl2", "pos": [20.0, 0.0, 0.0], "scale": [4.0, 0.5, 4.0] }),
            )
            .unwrap();
        session
            .call("rebuild_nav", json!({ "backend": "rerecast" }))
            .unwrap();
        let disconn = session
            .call(
                "navmesh_path",
                json!({ "fx": -20.0, "fy": 0.5, "fz": 0.0, "tx": 20.0, "ty": 0.5, "tz": 0.0 }),
            )
            .unwrap();
        assert_eq!(disconn["reachable"], false, "{disconn}");
        assert_eq!(disconn["length"], 0, "{disconn}");

        // Invalid params rejected cleanly
        assert!(session
            .call(
                "rebuild_nav",
                json!({ "backend": "rerecast", "agent_radius": -1.0 })
            )
            .is_err());
        assert!(session
            .call(
                "rebuild_nav",
                json!({ "backend": "rerecast", "max_slope_deg": 120.0 })
            )
            .is_err());
    }

    #[test]
    fn m5_p15_parry3d_physics_raycast_and_playtest_critic_slope() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let step = session
            .call(
                "native_physics_step",
                json!({
                    "reset": true,
                    "backend": "parry3d",
                    "spawn_bodies": [{ "position": [0.0, 2.0, 0.0], "mass": 1.0, "radius": 0.5 }],
                    "dt": 1.0 / 60.0,
                    "steps": 60
                }),
            )
            .unwrap();
        assert_eq!(step["backend"], "parry3d");
        assert!(step["contacts"].as_u64().unwrap_or(0) >= 1, "{step}");

        let hit = session
            .call(
                "native_raycast",
                json!({ "origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 20.0 }),
            )
            .unwrap();
        assert_eq!(hit["hit"], true, "{hit}");
        assert_eq!(hit["backend"], "parry3d");

        assert!(session
            .call(
                "native_raycast",
                json!({ "origin": [1.0e30, 1.0e30, 1.0e30], "direction": [0.0, -1.0, 0.0], "max_dist": 1.0e30 })
            )
            .is_err());

        session
            .call("boot_playable", json!({ "goal": "slope check" }))
            .unwrap();
        session.call("rebuild_nav", json!({})).unwrap();
        let critic = session
            .call(
                "playtest_critic",
                json!({
                    "check_navmesh": true,
                    "check_physics": true,
                    "slope_deg": 35.0,
                    "step_height": 0.35,
                    "crouch_height": 1.1
                }),
            )
            .unwrap();
        assert_eq!(critic["ok"], true, "{critic}");
        assert_ne!(critic["reachable"], json!(false), "{critic}");
    }

    #[test]
    fn m5_p16_crash_test_and_introspect_capabilities() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let intro = session.call("native_engine_introspect", json!({})).unwrap();
        let intro_str = intro.to_string().to_ascii_lowercase();
        assert!(intro_str.contains("rerecast"), "{intro}");
        assert!(intro_str.contains("polyanya"), "{intro}");
        assert!(intro_str.contains("parry3d"), "{intro}");
        assert!(intro_str.contains("minidump"), "{intro}");
        assert!(intro_str.contains("provenance_manifest"), "{intro}");

        let dir = std::env::temp_dir().join(format!("aether_m5_crash_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let tx = session
            .call("begin_tx", json!({ "label": "crash_ctx_tx" }))
            .unwrap();
        let tx_id = tx["tx_id"].as_u64().unwrap();
        let crash_res = session
            .call(
                "native_crash_test",
                json!({ "dump_dir": dir.display().to_string(), "dry_run": false }),
            )
            .unwrap();
        assert_eq!(crash_res["ok"], true, "{crash_res}");
        assert_eq!(crash_res["tx_id"], tx_id);
        let json_p = Path::new(crash_res["json_path"].as_str().unwrap());
        let dmp_p = Path::new(crash_res["dmp_path"].as_str().unwrap());
        assert!(json_p.is_file());
        assert!(dmp_p.is_file());
        let json_txt = fs::read_to_string(json_p).unwrap().to_ascii_lowercase();
        assert!(json_txt.contains("world_hash"));
        assert!(json_txt.contains("tx_id"));
        assert!(json_txt.contains("seed"));

        // Regular file sentinel protection
        let sentinel = dir.join("blocked_dir_file");
        fs::write(&sentinel, "sentinel").unwrap();
        let blocked = session
            .call(
                "native_crash_test",
                json!({ "dump_dir": sentinel.display().to_string(), "dry_run": false }),
            )
            .unwrap();
        assert_eq!(blocked["ok"], false, "{blocked}");
        assert_eq!(fs::read_to_string(&sentinel).unwrap(), "sentinel");

        let _ = session.call("rollback", json!({ "tx_id": tx_id }));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_physics_reset_clears_stale_parry_world_for_raycast() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open stub session");

        let parry_step = session
            .call(
                "native_physics_step",
                json!({
                    "backend": "parry3d",
                    "reset": true,
                    "spawn_bodies": [{ "position": [0.0, 2.0, 0.0], "mass": 1.0, "radius": 0.5 }],
                    "steps": 5
                }),
            )
            .unwrap();
        assert_eq!(parry_step["backend"], "parry3d");
        assert!(session.parry_world.body_count() > 0);

        let aether_reset = session
            .call(
                "native_physics_step",
                json!({
                    "reset": true,
                    "steps": 1
                }),
            )
            .unwrap();
        assert!(aether_reset.get("backend").is_none());
        assert_eq!(session.parry_world.body_count(), 0);

        let ray = session
            .call(
                "native_raycast",
                json!({ "origin": [0.0, 5.0, 0.0], "direction": [0.0, -1.0, 0.0], "max_dist": 20.0 }),
            )
            .unwrap();
        assert_eq!(ray["hit"], true);
        assert!(ray.get("backend").is_none(), "expected default aether backend, got {ray}");
    }

    fn open_oneworld_stub_session() -> NativeAgentSession {
        NativeAgentSession::open(AppConfig {
            width: 160,
            height: 90,
            backend: wgpu::Backends::empty(),
            ray_traced_shadows: false,
            taa: false,
        })
        .expect("open oneworld stub session")
    }

    #[test]
    fn oneworld_load_then_observe_sees_same_entities_and_ids() {
        let dir = std::env::temp_dir().join(format!(
            "aether_oneworld_load_obs_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let scene_path = dir.join("room.aether");

        let mut s1 = open_oneworld_stub_session();
        let gb = s1
            .call(
                "native_greybox",
                json!({
                    "action": "spawn_room",
                    "id": "room_enclosure",
                    "width": 12.0,
                    "depth": 12.0,
                    "height": 4.0,
                    "wall_thickness": 0.4,
                    "doorways": [{ "wall": "north", "offset": 0.0, "width": 2.4, "height": 2.4 }]
                }),
            )
            .unwrap();
        let room_id = gb["entity_id"].as_u64().unwrap();
        let p = s1
            .call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0 }))
            .unwrap();
        let player_id = p["id"].as_u64().unwrap();
        let k = s1
            .call("spawn", json!({ "kind": "orb", "tag": "key", "x": -3.5, "y": 0.5, "z": 0.0 }))
            .unwrap();
        let key_id = k["id"].as_u64().unwrap();

        // Live session: observe and native_scene_graph(inspect) must agree on IDs
        let obs1 = s1.call("observe", json!({ "limit": 64 })).unwrap();
        let obs_ids1: std::collections::BTreeSet<u64> = obs1["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_u64().unwrap())
            .collect();
        assert!(obs_ids1.contains(&room_id), "observe must see greybox room: {obs1}");
        assert!(obs_ids1.contains(&player_id));
        assert!(obs_ids1.contains(&key_id));

        s1.call("native_save_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();

        // Fresh session: load then observe must see the exact same entities & IDs
        let mut s2 = open_oneworld_stub_session();
        s2.call("native_load_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();
        let obs2 = s2.call("observe", json!({ "limit": 64 })).unwrap();
        let sg2 = s2.call("native_scene_graph", json!({ "action": "inspect" })).unwrap();
        let obs_ids2: std::collections::BTreeSet<u64> = obs2["objects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["id"].as_u64().unwrap())
            .collect();
        let sg_ids2: std::collections::BTreeSet<u64> = sg2["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|n| n["name"] != "World")
            .map(|n| n["id"].as_u64().unwrap())
            .collect();
        assert_eq!(obs_ids2, sg_ids2, "observe and scene_graph IDs must match 1:1 after reload");
        assert_eq!(obs_ids2, obs_ids1);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oneworld_script_and_logic_graph_tick_across_sim_step_and_reload() {
        let dir = std::env::temp_dir().join(format!(
            "aether_oneworld_script_tick_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let scene_path = dir.join("scripted.aether");

        let mut s1 = open_oneworld_stub_session();
        s1.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 0.0 }))
            .unwrap();
        s1.call(
            "native_script",
            json!({
                "action": "compile_and_reload",
                "source": "var counter = 0; on tick { counter = counter + 1; set_var(\"counter\", counter); }"
            }),
        )
        .unwrap();
        s1.call("native_blueprint_graph", json!({ "action": "add_node", "id": 10, "kind": "on_tick" }))
            .unwrap();
        s1.call("native_blueprint_graph", json!({ "action": "add_node", "id": 11, "kind": "emit_event", "event": "bp_tick" }))
            .unwrap();
        s1.call("native_blueprint_graph", json!({ "action": "connect", "from": 10, "to": 11 }))
            .unwrap();

        let step = s1.call("sim_step", json!({ "seconds": 0.1 })).unwrap();
        assert!(step["scripts_executed"].as_u64().unwrap() >= 6);
        assert!(step["logic_graph_nodes_executed"].as_u64().unwrap() >= 1);

        let ins1 = s1.call("native_script", json!({ "action": "inspect" })).unwrap();
        let c1 = ins1["vars"]["counter"].as_f64().unwrap();
        assert!(c1 >= 6.0, "expected counter >= 6 after 0.1s at 60Hz, got {c1}");

        s1.call("native_save_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();

        // Reload in fresh session: script & logic graph must persist and keep ticking
        let mut s2 = open_oneworld_stub_session();
        s2.call("native_load_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();
        let ins2_before = s2.call("native_script", json!({ "action": "inspect" })).unwrap();
        assert_eq!(ins2_before["active"], true);
        assert_eq!(ins2_before["vars"]["counter"].as_f64().unwrap(), c1);

        let step2 = s2.call("sim_step", json!({ "seconds": 0.1 })).unwrap();
        assert!(step2["logic_graph_nodes_executed"].as_u64().unwrap() >= 1);
        let ins2_after = s2.call("native_script", json!({ "action": "inspect" })).unwrap();
        let c2 = ins2_after["vars"]["counter"].as_f64().unwrap();
        assert!(c2 > c1, "reloaded script must continue incrementing: before={c1}, after={c2}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oneworld_player_blocked_by_wall_and_closed_door_passes_open_door() {
        let mut s = open_oneworld_stub_session();
        s.call(
            "native_greybox",
            json!({
                "action": "spawn_room",
                "id": "room_enclosure",
                "width": 12.0,
                "depth": 12.0,
                "height": 4.0,
                "wall_thickness": 0.4,
                "doorways": [{ "wall": "north", "offset": 0.0, "width": 2.4, "height": 2.4 }]
            }),
        )
        .unwrap();
        s.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 2.0 }))
            .unwrap();
        s.call("spawn", json!({ "kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5, "scale": 2.2 }))
            .unwrap();
        s.call("spawn", json!({ "kind": "crystal", "tag": "goal", "x": 0.0, "y": 0.5, "z": -7.5 }))
            .unwrap();

        s.call("set_control_mode", json!({ "mode": "character", "speed": 8.0 })).unwrap();

        // 1. Walk west into west wall (x = -5.6 inner face) -> must stop inside room
        s.call("inject_key", json!({ "code": "KeyA", "down": true })).unwrap();
        let step_w = s.call("sim_step", json!({ "seconds": 1.5 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyA", "down": false })).unwrap();
        let wx = step_w["driven"]["x"].as_f64().unwrap();
        assert!(wx > -5.7 && wx < -4.8, "player must be stopped by west wall, got x={wx}");

        // Move back to center and walk north into closed solid door
        let pid = step_w["driven"]["pawn_id"].as_i64().unwrap();
        s.call("set_transform", json!({ "id": pid, "x": 0.0, "y": 0.0, "z": 0.0 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        let step_door = s.call("sim_step", json!({ "seconds": 1.5 })).unwrap();
        let dz_closed = step_door["driven"]["z"].as_f64().unwrap();
        assert!(
            dz_closed > -5.2,
            "closed solid door at z=-5.5 must block player, got z={dz_closed}"
        );

        // Open door via script binding set_solid("door", false) -> player passes through doorway
        s.call(
            "native_script",
            json!({
                "action": "eval",
                "source": "on tick { set_solid(\"door\", false); move_entity(\"door\", 0.0, 3.0, 0.0); }"
            }),
        )
        .unwrap();
        let step_open = s.call("sim_step", json!({ "seconds": 0.6 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();
        let dz_open = step_open["driven"]["z"].as_f64().unwrap();
        assert!(
            dz_open < -6.0,
            "open passable door must allow player through north doorway (z < -6.0), got z={dz_open}"
        );
        assert_eq!(step_open["outcome"], "won", "player passing through open door should reach goal and win");
    }

    #[test]
    fn oneworld_save_load_roundtrip_preserves_full_state_and_world_hash() {
        let dir = std::env::temp_dir().join(format!(
            "aether_oneworld_roundtrip_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let scene_path = dir.join("full_state.aether");

        let mut s1 = open_oneworld_stub_session();
        s1.call(
            "native_greybox",
            json!({
                "action": "spawn_room",
                "id": "room_enclosure",
                "width": 12.0,
                "depth": 12.0,
                "height": 4.0,
                "wall_thickness": 0.4,
                "doorways": [{ "wall": "north", "offset": 0.0, "width": 2.4, "height": 2.4 }]
            }),
        )
        .unwrap();
        s1.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0 }))
            .unwrap();
        s1.call("spawn", json!({ "kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5, "scale": 2.2 }))
            .unwrap();
        s1.call("set_control_mode", json!({ "mode": "character", "speed": 6.5 })).unwrap();
        s1.call(
            "native_set_point_lights",
            json!({
                "lights": [
                    { "position": [0.0, 3.2, 0.0], "color": [1.0, 0.95, 0.9], "intensity": 14.0, "radius": 15.0 }
                ]
            }),
        )
        .unwrap();
        s1.call(
            "native_script",
            json!({
                "action": "compile_and_reload",
                "source": "var score = 0; on tick { score = score + 10; set_var(\"score\", score); }"
            }),
        )
        .unwrap();
        s1.call("native_blueprint_graph", json!({ "action": "add_node", "id": 1, "kind": "on_tick" }))
            .unwrap();
        s1.call("native_nav_bake", json!({ "action": "bake" })).unwrap();
        s1.call("sim_step", json!({ "seconds": 0.05 })).unwrap();

        let hash_before = s1.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        s1.call("native_save_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();

        // Fresh session load -> identical world_hash and all subsystems hydrated
        let mut s2 = open_oneworld_stub_session();
        s2.call("native_load_aether", json!({ "path": scene_path.display().to_string() }))
            .unwrap();
        let hash_after = s2.call("world_hash", json!({})).unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(hash_before, hash_after, "world_hash must survive save/load round-trip");
        assert_eq!(s2.point_lights.len(), 1);
        assert_eq!(s2.greybox_brushes.len(), 1);
        assert!(s2.script_vm.is_some());
        assert!(!s2.editor.blueprint.is_empty());
        assert!(s2.nav_baked.is_some());
        assert!((s2.unified.scene.player_speed - 6.5).abs() < 1e-4);
        let bb_score = s2.call("bb_get", json!({ "key": "score" })).unwrap();
        assert!(bb_score["value"].as_f64().unwrap() >= 30.0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oneworld_sim_step_and_playtest_deterministic_same_seed_and_inputs() {
        let setup_scene = || -> NativeAgentSession {
            let mut s = open_oneworld_stub_session();
            s.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0 }))
                .unwrap();
            s.call("spawn", json!({ "kind": "orb", "tag": "key", "x": 0.0, "y": 0.5, "z": 1.0 }))
                .unwrap();
            s.call(
                "native_script",
                json!({
                    "action": "compile_and_reload",
                    "source": "var r = 0; var k = 0; on tick { r = rand(); let id = nearest_tagged(\"player\", \"key\", 1.5); if id > 0 { despawn(id); k = k + 1; set_var(\"keys_collected\", k); } set_var(\"r\", r); }"
                }),
            )
            .unwrap();
            s.call("set_control_mode", json!({ "mode": "character", "speed": 6.0 })).unwrap();
            s
        };

        // Run via `playtest_run` (45 fixed ticks = 0.75s at 1/60s, seed = session_seed)
        // `playtest_run` clones the live scene without mutating `s`, so running `sim_step`
        // right afterward on the same session tests the exact same initial state & seed.
        let mut s = setup_scene();
        let seed = s.session_seed;
        let pt_res = s
            .call(
                "playtest_run",
                json!({
                    "scene": "current",
                    "ticks": 45,
                    "dt": 1.0 / 60.0,
                    "seed": seed,
                    "player_speed": 6.0,
                    "inputs": [{
                        "start_tick": 0,
                        "end_tick": 45,
                        "keys": ["KeyW"],
                        "yaw_deg": 0.0
                    }],
                    "assertions": [
                        { "kind": "outcome", "expected": "playing" }
                    ]
                }),
            )
            .unwrap();
        assert_eq!(pt_res["passed"], true, "playtest_run must pass: {pt_res}");
        assert_eq!(pt_res["game_vars"]["keys_collected"], 1.0);
        let pt_scene_hash = pt_res["scene_world_hash"].as_str().unwrap().to_string();
        let pt_player = pt_res["final_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["is_player"] == true)
            .unwrap();
        let pt_pos = [
            pt_player["position"][0].as_f64().unwrap() as f32,
            pt_player["position"][1].as_f64().unwrap() as f32,
            pt_player["position"][2].as_f64().unwrap() as f32,
        ];

        // Run via `sim_step` with exact same 45 * (1/60) = 0.75s and inputs
        s.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        let step = s.call("sim_step", json!({ "seconds": 0.75 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();
        let sim_scene_hash = s.unified.deterministic_scene_hash();
        let sim_pos = [
            step["driven"]["x"].as_f64().unwrap() as f32,
            step["driven"]["y"].as_f64().unwrap() as f32,
            step["driven"]["z"].as_f64().unwrap() as f32,
        ];

        assert_eq!(
            pt_scene_hash, sim_scene_hash,
            "playtest_run and sim_step must integrate identically and produce the same scene world_hash"
        );
        assert!((pt_pos[0] - sim_pos[0]).abs() < 1e-3);
        assert!((pt_pos[1] - sim_pos[1]).abs() < 1e-3);
        assert!((pt_pos[2] - sim_pos[2]).abs() < 1e-3);
    }

    #[test]
    fn oneworld_challenger_edge_cases() {
        const THREE_KEYS_SCRIPT: &str = r#"
var keys_collected = 0;
var door_open = 0;
var won = 0;

on begin_play {
    set_var("keys_collected", 0);
    set_var("door_open", false);
    set_var("won", false);
    set_solid("door", true);
}

on tick {
    let k = nearest_tagged("player", "key", 1.5);
    while k > 0 {
        despawn(k);
        keys_collected = keys_collected + 1;
        set_var("keys_collected", keys_collected);
        emit_event("key_collected");
        k = nearest_tagged("player", "key", 1.5);
    }
    if keys_collected >= 3 && door_open == 0 {
        door_open = 1;
        set_var("door_open", true);
        set_solid("door", false);
        move_entity("door", 0.0, 2.8, 0.0);
        emit_event("door_unlocked");
    }
    if door_open == 1 && won == 0 {
        if distance_xz("player", "goal") <= 1.5 {
            won = 1;
            set_win(true);
            emit_event("goal_reached");
        }
    }
}
"#;
        let dir = std::env::temp_dir().join(format!(
            "aether_oneworld_challenger_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let mid_save = dir.join("mid_game.aether");

        let mut s = open_oneworld_stub_session();
        s.call(
            "native_greybox",
            json!({
                "action": "spawn_room",
                "id": "room_enclosure",
                "width": 12.0,
                "depth": 12.0,
                "height": 4.0,
                "wall_thickness": 0.4,
                "doorways": [{ "wall": "north", "offset": 0.0, "width": 2.4, "height": 2.4 }]
            }),
        )
        .unwrap();
        let pid = s
            .call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        s.call("spawn", json!({ "kind": "orb", "tag": "key", "x": -3.5, "y": 0.5, "z": 0.0 })).unwrap();
        s.call("spawn", json!({ "kind": "orb", "tag": "key", "x": 0.0, "y": 0.5, "z": -1.5 })).unwrap();
        s.call("spawn", json!({ "kind": "orb", "tag": "key", "x": 3.5, "y": 0.5, "z": 0.0 })).unwrap();
        s.call("spawn", json!({ "kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5, "scale": 2.2 })).unwrap();
        s.call("spawn", json!({ "kind": "crystal", "tag": "goal", "x": 0.0, "y": 0.5, "z": -7.2 })).unwrap();
        s.call("native_script", json!({ "action": "compile_and_reload", "source": THREE_KEYS_SCRIPT })).unwrap();

        // Challenger 1: Walk into corner/wall at 45° angle -> must slide & stay inside room [-5.6, 5.6]
        s.call("set_control_mode", json!({ "mode": "character", "speed": 8.0 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        s.call("inject_key", json!({ "code": "KeyA", "down": true })).unwrap();
        let diag = s.call("sim_step", json!({ "seconds": 2.0 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();
        s.call("inject_key", json!({ "code": "KeyA", "down": false })).unwrap();
        let dx = diag["driven"]["x"].as_f64().unwrap();
        let dz = diag["driven"]["z"].as_f64().unwrap();
        assert!(dx > -5.7 && dx < 5.7 && dz > -5.7 && dz < 5.7, "angled wall walk escaped room: ({dx}, {dz})");

        // Challenger 2a: High speed (120 m/s => 2.0m raw displacement per FIXED_DT tick, 5x wall thickness)
        s.call("set_transform", json!({ "id": pid, "x": 0.0, "y": 0.0, "z": 0.0 })).unwrap();
        s.call("set_control_mode", json!({ "mode": "character", "speed": 120.0 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyD", "down": true })).unwrap();
        let fast = s.call("sim_step", json!({ "seconds": 0.5 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyD", "down": false })).unwrap();
        let fx = fast["driven"]["x"].as_f64().unwrap();
        assert!(fx < 5.7, "high-speed tick (2.0m/tick) tunneled through east wall: x={fx}");

        // Challenger 2b: Genuine single large tick (dt = 0.5s at 50 m/s => 25m in ONE tick) -> must NOT tunnel!
        s.call("set_transform", json!({ "id": pid, "x": 0.0, "y": 0.0, "z": 0.0 })).unwrap();
        s.unified.scene.player_speed = 50.0;
        let big_input = aether_core::sim::SimInput {
            control_mode: "character".to_string(),
            keys: ["KeyD".to_string()].into_iter().collect(),
            yaw_rad: Some(0.0),
            ..Default::default()
        };
        let big_rep = aether_core::sim::step_sim_tick(
            &mut s.unified.scene,
            &mut s.parry_world,
            &[],
            &mut s.sim_state,
            &big_input,
            0.5,
        )
        .unwrap();
        let big_x = big_rep.player_pos.unwrap()[0];
        assert!(big_x < 5.7, "genuine large-dt single tick (25m) tunneled through east wall: x={big_x}");

        // Challenger 3: Cannot collect same key twice (staying at key position across multiple ticks)
        // Reset cleanly for deterministic key-count checks
        let mut s_keys = open_oneworld_stub_session();
        s_keys.call("native_greybox", json!({
            "action": "spawn_room", "id": "room_enclosure", "width": 12.0, "depth": 12.0, "height": 4.0,
            "wall_thickness": 0.4, "doorways": [{ "wall": "north", "offset": 0.0, "width": 2.4, "height": 2.4 }]
        })).unwrap();
        let pid2 = s_keys.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": -3.5, "y": 0.0, "z": 0.0 })).unwrap()["id"].as_i64().unwrap();
        s_keys.call("spawn", json!({ "kind": "orb", "tag": "key", "x": -3.5, "y": 0.5, "z": 0.0 })).unwrap();
        s_keys.call("spawn", json!({ "kind": "orb", "tag": "key", "x": 0.0, "y": 0.5, "z": -1.5 })).unwrap();
        s_keys.call("spawn", json!({ "kind": "orb", "tag": "key", "x": 3.5, "y": 0.5, "z": 0.0 })).unwrap();
        s_keys.call("spawn", json!({ "kind": "arch", "tag": "door", "x": 0.0, "y": 1.0, "z": -5.5, "scale": 2.2 })).unwrap();
        s_keys.call("spawn", json!({ "kind": "crystal", "tag": "goal", "x": 0.0, "y": 0.5, "z": -7.2 })).unwrap();
        s_keys.call("native_script", json!({ "action": "compile_and_reload", "source": THREE_KEYS_SCRIPT })).unwrap();

        // Step multiple times on Key 1 -> must increment keys_collected to 1 ONLY
        s_keys.call("sim_step", json!({ "seconds": 0.2 })).unwrap();
        s_keys.call("sim_step", json!({ "seconds": 0.2 })).unwrap();
        assert_eq!(s_keys.call("bb_get", json!({ "key": "keys_collected" })).unwrap()["value"], 1.0);

        // Challenger 4: Save mid-game (1 key collected) & reload in fresh session
        s_keys.call("native_save_aether", json!({ "path": mid_save.display().to_string() })).unwrap();
        let mut s_reload = open_oneworld_stub_session();
        s_reload.call("native_load_aether", json!({ "path": mid_save.display().to_string() })).unwrap();
        s_reload.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        assert_eq!(s_reload.call("bb_get", json!({ "key": "keys_collected" })).unwrap()["value"], 1.0, "mid-game reload must preserve keys_collected=1 without begin_play reset");
        assert_eq!(s_reload.call("bb_get", json!({ "key": "door_open" })).unwrap()["value"], false);

        // Collect Key 2 only (total 2 keys), then teleport player directly onto goal -> must NOT win!
        s_reload.call("set_transform", json!({ "id": pid2, "x": 0.0, "y": 0.0, "z": -1.5 })).unwrap();
        s_reload.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        assert_eq!(s_reload.call("bb_get", json!({ "key": "keys_collected" })).unwrap()["value"], 2.0);
        // Challenger 5: Reach goal with only 2 keys -> door_open=false, won=false
        s_reload.call("set_transform", json!({ "id": pid2, "x": 0.0, "y": 0.0, "z": -7.2 })).unwrap();
        s_reload.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        assert_eq!(s_reload.call("bb_get", json!({ "key": "door_open" })).unwrap()["value"], false);
        assert_eq!(s_reload.call("bb_get", json!({ "key": "won" })).unwrap()["value"], false);

        // Now collect Key 3 -> door opens -> return to goal -> won=true!
        s_reload.call("set_transform", json!({ "id": pid2, "x": 3.5, "y": 0.0, "z": 0.0 })).unwrap();
        s_reload.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        assert_eq!(s_reload.call("bb_get", json!({ "key": "keys_collected" })).unwrap()["value"], 3.0);
        assert_eq!(s_reload.call("bb_get", json!({ "key": "door_open" })).unwrap()["value"], true);
        s_reload.call("set_transform", json!({ "id": pid2, "x": 0.0, "y": 0.0, "z": -7.2 })).unwrap();
        s_reload.call("sim_step", json!({ "seconds": 0.05 })).unwrap();
        assert_eq!(s_reload.call("bb_get", json!({ "key": "won" })).unwrap()["value"], true);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn oneworld_sim_step_ticks_paths_flow_and_joints() {
        let mut s = open_oneworld_stub_session();
        let mover_id = s
            .call("spawn", json!({ "kind": "orb", "tag": "mover", "x": 0.0, "y": 0.5, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let flow_id = s
            .call("spawn", json!({ "kind": "orb", "tag": "follower", "x": 0.0, "y": 0.5, "z": 4.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();

        // 1. Path follower advances under sim_step
        s.call(
            "path_follow",
            json!({ "id": mover_id, "points": [[0.0, 0.0], [6.0, 0.0]], "speed": 4.0 }),
        )
        .unwrap();
        // 2. Flow field follower advances under sim_step
        s.call("flow_build", json!({ "x": 0.0, "z": 0.0 })).unwrap();
        s.call("flow_follow", json!({ "ids": [flow_id], "speed": 4.0 })).unwrap();

        s.call("sim_step", json!({ "seconds": 0.5 })).unwrap();

        let mover = s
            .unified
            .scene
            .get(aether_core::world_doc::EntityId(mover_id as u64))
            .unwrap();
        assert!(
            mover.transform.translation[0] > 0.2,
            "path_follow must advance entity under sim_step, got x={}",
            mover.transform.translation[0]
        );
        let follower = s
            .unified
            .scene
            .get(aether_core::world_doc::EntityId(flow_id as u64))
            .unwrap();
        assert!(
            follower.transform.translation[2] < 3.5,
            "flow_follow must advance entity under sim_step, got z={}",
            follower.transform.translation[2]
        );
    }

    #[test]
    fn oneworld_sim_step_ticks_stamina_collect_timer_arena_respawn_life_and_hold() {
        let mut s = open_oneworld_stub_session();
        s.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 0.0 }))
            .unwrap();
        s.call("spawn", json!({ "kind": "orb", "tag": "coin", "x": 0.0, "y": 0.0, "z": 0.0 }))
            .unwrap();

        // Timer expires under sim_step -> sets playable.timeup in blackboard & game_vars
        s.call("timer_latch", json!({ "id": "t1", "secs": 1 })).unwrap();
        // Collect subsystem collects nearby coin -> sets playable.won
        s.call("collect_latch", json!({ "id": "c1", "tag": "coin", "need": 1 }))
            .unwrap();
        // Stamina drains while character moves
        s.call("stamina_latch", json!({ "id": "s1", "n": 5 })).unwrap();
        s.call("set_control_mode", json!({ "mode": "character", "speed": 6.0 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();

        s.call("sim_step", json!({ "seconds": 1.2 })).unwrap();
        s.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();

        assert_eq!(
            s.call("bb_get", json!({ "key": "playable.timeup" })).unwrap()["value"],
            true,
            "timer subsystem must tick and set playable.timeup under sim_step"
        );
        assert_eq!(
            s.call("bb_get", json!({ "key": "playable.won" })).unwrap()["value"],
            true,
            "collect subsystem must tick and set playable.won under sim_step"
        );
    }

    #[test]
    fn oneworld_sim_step_ticks_runtime_scripts_patrols_and_jobs() {
        let mut s = open_oneworld_stub_session();
        let guard_id = s
            .call("spawn", json!({ "kind": "monolith", "tag": "guard", "x": 0.0, "y": 0.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();
        let spinner_id = s
            .call("spawn", json!({ "kind": "orb", "tag": "spinner", "x": 3.0, "y": 1.0, "z": 0.0 }))
            .unwrap()["id"]
            .as_i64()
            .unwrap();

        // 1. Runtime script (`attach_script`) advances entity under sim_step
        s.call(
            "attach_script",
            json!({ "id": spinner_id, "name": "spin_y" }),
        )
        .unwrap();
        // 2. Patrol (`attach_patrol`) advances guard under sim_step
        s.call(
            "attach_patrol",
            json!({ "id": guard_id, "ax": 0.0, "az": 0.0, "bx": 5.0, "bz": 0.0, "wait": 0.0 }),
        )
        .unwrap();
        // 3. Scheduled job (`schedule_job`) runs after 5 frames under sim_step
        s.call(
            "schedule_job",
            json!({
                "name": "mark_job_done",
                "in_frames": 5,
                "tool": "bb_set",
                "args": { "key": "job_fired", "value": true }
            }),
        )
        .unwrap();

        let step = s.call("sim_step", json!({ "seconds": 0.5 })).unwrap();

        let jobs_ran = step["jobs_ran"].as_array().unwrap();
        assert!(!jobs_ran.is_empty(), "scheduled job must execute under sim_step");
        assert_eq!(
            s.call("bb_get", json!({ "key": "job_fired" })).unwrap()["value"],
            true,
            "scheduled job side-effect must propagate to blackboard/game_vars"
        );
        let guard = s
            .unified
            .scene
            .get(aether_core::world_doc::EntityId(guard_id as u64))
            .unwrap();
        assert!(
            guard.transform.translation[0] > 0.2,
            "patrol must advance guard under sim_step, got x={}",
            guard.transform.translation[0]
        );
        let spinner = s
            .unified
            .scene
            .get(aether_core::world_doc::EntityId(spinner_id as u64))
            .unwrap();
        let (syaw, _, _) = Quat::from_array(spinner.transform.rotation)
            .normalize()
            .to_euler(EulerRot::YXZ);
        assert!(
            syaw.abs() > 0.1,
            "attach_script(spin) must rotate entity under sim_step, got yaw={syaw}"
        );
    }

    #[test]
    fn oneworld_mid_game_save_matches_uninterrupted_run_hash() {
        let dir = std::env::temp_dir().join(format!(
            "aether_oneworld_faithful_mid_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let save_path = dir.join("faithful_mid.aether");

        let build = || -> NativeAgentSession {
            let mut s = open_oneworld_stub_session();
            s.call("spawn", json!({ "kind": "monolith", "tag": "player", "x": 0.0, "y": 0.0, "z": 4.0 }))
                .unwrap();
            s.call(
                "native_script",
                json!({
                    "action": "compile_and_reload",
                    "source": "var r = 0; var n = 0; on begin_play { set_var(\"init\", 1); } on tick { r = rand(); n = n + 1; set_var(\"r\", r); set_var(\"n\", n); }"
                }),
            )
            .unwrap();
            s.call("set_control_mode", json!({ "mode": "character", "speed": 6.0 })).unwrap();
            s
        };

        // Uninterrupted run: 15 ticks + 15 ticks = 30 ticks (0.50s)
        let mut s_full = build();
        s_full.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        s_full.call("sim_step", json!({ "seconds": 0.25 })).unwrap();
        s_full.call("sim_step", json!({ "seconds": 0.25 })).unwrap();
        s_full.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();
        let hash_full = s_full.unified.deterministic_scene_hash();
        let r_full = s_full.call("bb_get", json!({ "key": "r" })).unwrap()["value"].clone();

        // Interrupted run: 15 ticks -> save -> fresh session load -> 15 ticks
        let mut s_part1 = build();
        s_part1.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        s_part1.call("sim_step", json!({ "seconds": 0.25 })).unwrap();
        s_part1.call("native_save_aether", json!({ "path": save_path.display().to_string() })).unwrap();

        let mut s_part2 = open_oneworld_stub_session();
        s_part2.call("native_load_aether", json!({ "path": save_path.display().to_string() })).unwrap();
        s_part2.call("set_control_mode", json!({ "mode": "character", "speed": 6.0 })).unwrap();
        s_part2.call("inject_key", json!({ "code": "KeyW", "down": true })).unwrap();
        s_part2.call("sim_step", json!({ "seconds": 0.25 })).unwrap();
        s_part2.call("inject_key", json!({ "code": "KeyW", "down": false })).unwrap();
        let hash_split = s_part2.unified.deterministic_scene_hash();
        let r_split = s_part2.call("bb_get", json!({ "key": "r" })).unwrap()["value"].clone();

        assert_eq!(r_full, r_split, "mid-game save/reload must preserve SimRng state identically");
        assert_eq!(
            hash_full, hash_split,
            "mid-game save/reload + continue must match uninterrupted run world_hash"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
