//! Cross-platform native AI-driven engine session bridging `aether-agent` (`ToolRuntime`)
//! directly to the native `aether-render` wgpu pipeline (Vulkan / DX12 / Metal).

use crate::asset_import::{
    import_asset, import_pack_directory, ChannelConvention, ImportOptions, ImportedScene,
};
use crate::game_port::PortedScene;
use crate::studio::StudioScene;
use aether_agent::{ToolRuntime, PROTOCOL};
use aether_render::{
    measure_capture_quality, AetherFrameGen, Camera, ClearColor, Light, MeshInstance, PointLight,
    RenderBackend, Renderer, TemporalInstance, ToneMap,
};
use glam::{EulerRot, Quat, Vec3};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::Instant;

const FALLBACK_MATERIAL: &str = "metal_dark";
const MATERIALS: &str = include_str!("../../../src/engine/render/materials.json");
const STUDIO_UI_HTML: &str = include_str!("studio_ui.html");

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

/// Live native engine session combining `aether-agent::ToolRuntime` and hardware `wgpu` rendering.
pub struct NativeAgentSession {
    runtime: ToolRuntime,
    renderer: Renderer,
    adapter_info: Option<wgpu::AdapterInfo>,
    materials: BTreeMap<String, Material>,
    studio: Option<StudioScene>,
    studio_mode: bool,
    imported_scene: Option<(ImportedScene, Vec<TemporalInstance>)>,
    camera_override: Option<Camera>,
    active_light: Light,
    point_lights: Vec<PointLight>,
    last_gpu_ms: Option<(f64, f64)>,
    physics: aether_core::PhysicsWorld,
    audio: aether_core::AudioEngine,
    particles: aether_render::ParticleSystem,
    world_partition: aether_core::WorldPartition,
    weather: aether_core::WeatherSystem,
    platform_target: aether_render::PlatformTarget,
    editor: crate::editor::EditorState,
    shooter: aether_core::TacticalSandbox,
    survival: aether_core::SurvivalWorld,
    human_ai: aether_core::HumanAutonomySystem,
    vr: aether_core::VrSession,
    license: crate::license::LicenseManager,
    ai_hub: crate::ai_hub::AiHub,
    path_tracer_cfg: aether_render::PathTracerConfig,
    volumetric_rt_cfg: aether_render::VolumetricRtConfig,
    rtao_cfg: aether_render::RtaoConfig,
    cinema_post_cfg: aether_render::CinemaPostConfig,
}

impl NativeAgentSession {
    pub fn open(config: AppConfig) -> Result<Self, String> {
        let materials = load_materials()?;
        let instance = wgpu::Instance::new(aether_render::preferred_instance_descriptor(
            config.backend,
        ));
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .ok();

        let (renderer, adapter_info) = match adapter {
            Some(adapter) => {
                let info = adapter.get_info();
                let mut renderer = if config.taa {
                    pollster::block_on(Renderer::open_offscreen_taa_on_adapter(
                        config.width,
                        config.height,
                        &adapter,
                        config.ray_traced_shadows,
                    ))
                    .map_err(|e| format!("open_offscreen_taa_on_adapter: {e}"))?
                } else {
                    pollster::block_on(Renderer::open_offscreen_on_adapter(
                        config.width,
                        config.height,
                        &adapter,
                        config.ray_traced_shadows,
                    ))
                    .map_err(|e| format!("open_offscreen_on_adapter: {e}"))?
                };
                if config.ray_traced_shadows {
                    let _ = renderer.set_ray_traced_skylight_samples(if config.taa { 4 } else { 32 });
                    let _ = renderer.set_ray_traced_reflections(1);
                }
                (renderer, Some(info))
            }
            None => (Renderer::stub(config.width, config.height), None),
        };

        let mut physics = aether_core::PhysicsWorld::default();
        physics.add_body(aether_core::RigidBody::static_body(
            0,
            [0.0, 0.0, 0.0],
            aether_core::Collider::Plane {
                normal: [0.0, 1.0, 0.0],
                offset: 0.0,
            },
        ));
        Ok(Self {
            runtime: ToolRuntime::new(),
            renderer,
            adapter_info,
            materials,
            studio: None,
            studio_mode: false,
            imported_scene: None,
            camera_override: None,
            active_light: Light::default(),
            point_lights: Vec::new(),
            last_gpu_ms: None,
            physics,
            audio: aether_core::AudioEngine::new(48_000),
            particles: aether_render::ParticleSystem::new(),
            world_partition: aether_core::WorldPartition::new(16.0, 32.0, 48.0),
            weather: aether_core::WeatherSystem::default(),
            platform_target: aether_render::PlatformTarget::PcDx12Ultra,
            editor: crate::editor::EditorState::new(),
            shooter: aether_core::TacticalSandbox::default(),
            survival: aether_core::SurvivalWorld::default(),
            human_ai: default_human_camp(),
            vr: aether_core::VrSession::default(),
            license: crate::license::LicenseManager::new(),
            ai_hub: crate::ai_hub::AiHub::new(),
            path_tracer_cfg: aether_render::PathTracerConfig::default(),
            volumetric_rt_cfg: aether_render::VolumetricRtConfig::default(),
            rtao_cfg: aether_render::RtaoConfig::default(),
            cinema_post_cfg: aether_render::CinemaPostConfig::default(),
        })
    }

    pub fn runtime(&self) -> &ToolRuntime {
        &self.runtime
    }

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// Dispatch either a native GPU/host tool (`native_*`) or any `aether.agent.v1` tool.
    pub fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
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
                    "native_set_atmosphere",
                    "native_set_spot_lights",
                    "native_physics_step",
                    "native_raycast",
                    "native_audio_mix",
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
                    "native_human_ai_step",
                    "native_generate_pbr_building",
                    "native_spawn_photoreal_item",
                    "native_vr_configure",
                    "native_vr_step",
                    "native_vr_render_stereo",
                    "native_engine_introspect",
                    "native_ultra_render_config",
                    "native_anim_editor",
                    "native_port_project",
                    "native_ai_accounts",
                    "native_ai_generate_asset",
                    "native_ai_agent_chat",
                    "native_license"
                ],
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
            "native_profile_gpu" => self.profile_gpu(&args),
            "native_framegen_benchmark" => self.framegen_benchmark_cmd(&args),
            "native_load_sponza" => self.load_sponza_cmd(&args),
            "native_import_asset" => self.import_asset_cmd(&args),
            "native_import_pack" => self.import_pack_cmd(&args),
            "native_port_game" => self.port_game_cmd(&args),
            "native_save_project" => self.save_project_cmd(&args),
            "native_load_project" => self.load_project_cmd(&args),
            "native_set_atmosphere" => self.set_atmosphere_cmd(&args),
            "native_set_spot_lights" => self.set_spot_lights_cmd(&args),
            "native_physics_step" => self.physics_step_cmd(&args),
            "native_raycast" => self.raycast_cmd(&args),
            "native_audio_mix" => self.audio_mix_cmd(&args),
            "native_spawn_particles" => self.spawn_particles_cmd(&args),
            "native_generate_lod" => self.generate_lod_cmd(&args),
            "native_set_weather" => self.set_weather_cmd(&args),
            "native_set_cinematic_post" => self.set_cinematic_post_cmd(&args),
            "native_set_platform_target" => self.set_platform_target_cmd(&args),
            "native_solve_ik_and_motion" => self.solve_ik_and_motion_cmd(&args),
            "native_scene_graph" => self.editor.handle_scene_graph(&args),
            "native_blueprint_graph" => self.editor.handle_blueprint_graph(&args),
            "native_sequencer" => self.sequencer_cmd(&args),
            "native_terrain_foliage" => self.editor.handle_terrain_foliage(&args, &mut self.renderer),
            "native_character_ai" => self.editor.handle_character_ai(&args),
            "native_physics_advanced" => self.editor.handle_physics_advanced(&args),
            "native_gpu_particles" => self.editor.handle_gpu_particles(&args, &mut self.renderer),
            "native_audio_acoustics" => self.editor.handle_audio_acoustics(&args),
            "native_netcode_sim" => self.editor.handle_netcode_sim(&args),
            "native_ui_hud" => self.editor.handle_ui_hud(&args),
            "native_cook_and_package" => self.cook_and_package_cmd(&args),
            "native_live_profiler" => Ok(self.live_profiler_json()),
            "native_agent_build_game" => self.agent_build_game_cmd(&args),
            "native_shooter_step" => self.shooter_step_cmd(&args),
            "native_fire_weapon" => self.fire_weapon_cmd(&args),
            "native_survival_step" => self.survival_step_cmd(&args),
            "native_survival_build" => self.survival_build_cmd(&args),
            "native_human_ai_step" => self.human_ai_step_cmd(&args),
            "native_generate_pbr_building" => self.generate_pbr_building_cmd(&args),
            "native_spawn_photoreal_item" => self.spawn_photoreal_item_cmd(&args),
            "native_vr_configure" => self.vr_configure_cmd(&args),
            "native_vr_step" => self.vr_step_cmd(&args),
            "native_vr_render_stereo" => self.vr_render_stereo_cmd(&args),
            "native_engine_introspect" => Ok(self.engine_introspect_json()),
            "native_ultra_render_config" => self.ultra_render_config_cmd(&args),
            "native_anim_editor" => self.editor.handle_anim_editor(&args),
            "native_port_project" => self.port_project_cmd(&args),
            "native_ai_accounts" => self.ai_accounts_cmd(&args),
            "native_ai_generate_asset" => self.ai_generate_asset_cmd(&args),
            "native_ai_agent_chat" => self.ai_agent_chat_cmd(&args),
            "native_license" => self.license_cmd(&args),
            "boot_playable" => {
                if self.studio_mode || self.imported_scene.is_some() {
                    self.imported_scene = None;
                    self.studio_mode = false;
                    self.camera_override = None;
                    let _ = self.renderer.set_indexed_meshes(&[]);
                }
                self.runtime.call(tool, args)
            }
            _ => self.runtime.call(tool, args),
        }
    }

    fn status_json(&mut self) -> Value {
        let (width, height) = self.renderer.size();
        let (rw, rh) = self.renderer.render_size();
        let hash = self
            .runtime
            .call("world_hash", json!({}))
            .ok()
            .and_then(|v| v["hash"].as_str().map(str::to_owned));
        let (adapter, backend, driver) = match &self.adapter_info {
            Some(info) => (
                info.name.clone(),
                format!("{:?}", info.backend),
                info.driver.clone(),
            ),
            None => ("Stub".into(), "Stub".into(), String::new()),
        };
        json!({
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
            "imported_asset": self.imported_scene.as_ref().map(|(s, _)| json!({
                "source_path": s.source_path,
                "format": s.format,
                "parts": s.parts.len(),
                "triangles": s.total_triangles,
            })),
            "world_scene": self.runtime.world.scene,
            "entity_count": self.runtime.world.size() + self.editor.scene.len(),
            "scene_graph_entities": self.editor.scene.len(),
            "foliage_count": self.editor.foliage.len(),
            "gpu_particles": self.editor.gpu_particles_count,
            "world_hash": hash,
            "last_gpu_ms": self.last_gpu_ms.map(|(pbr, total)| json!({ "pbr_ms": pbr, "total_ms": total })),
        })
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
            self.renderer.set_ibl_intensity(ibl as f32);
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
            let studio = self.studio.as_ref().unwrap();
            let use_baked = !self.renderer.ray_traced_skylight();
            self.renderer
                .set_indexed_materials(
                    &[studio.geometry.clone(), studio.floor.geometry.clone()],
                    &[
                        Some(studio.indexed_material()),
                        Some(studio.floor.material(use_baked).into()),
                    ],
                )
                .map_err(|e| e.to_string())?;
            self.renderer.set_clear(studio.clear);
            self.renderer.set_light(Light {
                intensity: 0.0,
                ..Light::default()
            });
            self.renderer
                .set_hdr_environment(Some(studio.hdr_environment()))
                .map_err(|e| e.to_string())?;
            self.renderer.set_ibl_intensity(studio.environment_intensity);
            self.renderer.set_ssr(false);
            self.renderer.set_bounce_field(false);
            self.renderer.set_terrain(None);
            self.renderer.set_foliage(&[]);
            self.renderer.configure_gpu_particles(None);
            self.point_lights.clear();
            self.renderer.set_point_lights(&[]);
            self.camera_override = None;
            self.renderer.reset_temporal_history();
            self.imported_scene = None;
            self.studio_mode = true;
        } else if self.studio_mode {
            self.renderer
                .set_indexed_meshes(&[])
                .map_err(|e| e.to_string())?;
            self.renderer
                .set_hdr_environment(None)
                .map_err(|e| e.to_string())?;
            self.renderer.set_light(Light::default());
            self.renderer.set_ibl_intensity(1.15);
            self.renderer.reset_temporal_history();
            self.studio_mode = false;
        }
        Ok(())
    }

    fn sync_scene(&mut self) -> Result<(), String> {
        if self.studio_mode {
            let studio = self.studio.as_ref().ok_or("studio not loaded")?;
            let camera = self.camera_override.unwrap_or(studio.camera);
            let instances = [studio.instance, studio.floor.instance];
            if self.renderer.temporal_aa() {
                self.renderer
                    .set_temporal_scene(camera, &instances)
                    .map_err(|e| e.to_string())?;
            } else {
                self.renderer.set_camera(camera);
                self.renderer
                    .set_instances(&[studio.instance.mesh, studio.floor.instance.mesh]);
            }
            return Ok(());
        }
        if let Some((scene, instances)) = &self.imported_scene {
            let camera = self.camera_override.unwrap_or_else(|| scene.suggested_camera());
            if self.renderer.temporal_aa() {
                self.renderer
                    .set_temporal_scene(camera, instances)
                    .map_err(|e| e.to_string())?;
            } else {
                let meshes: Vec<_> = instances.iter().map(|i| i.mesh).collect();
                self.renderer.set_camera(camera);
                self.renderer.set_instances(&meshes);
            }
            return Ok(());
        }
        let camera = self.camera_override.unwrap_or_else(|| self.world_camera());
        let instances = self.world_temporal_instances();
        if self.renderer.temporal_aa() {
            self.renderer
                .set_temporal_scene(camera, &instances)
                .map_err(|e| e.to_string())?;
        } else {
            let meshes: Vec<_> = instances.iter().map(|i| i.mesh).collect();
            self.renderer.set_camera(camera);
            self.renderer.set_instances(&meshes);
        }
        Ok(())
    }

    fn render_frame(&mut self, args: &Value) -> Result<Value, String> {
        let frames = args["frames"].as_u64().unwrap_or(1).clamp(1, 256) as u32;
        let started = Instant::now();
        let mut stats = None;
        for _ in 0..frames {
            self.sync_scene()?;
            self.renderer.frame();
            stats = Some(self.renderer.frame_stats());
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1000.0;
        let stats = stats.unwrap();
        let hash = self
            .runtime
            .call("world_hash", json!({}))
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
        let frames = args["frames"].as_u64().unwrap_or(1).clamp(1, 128) as u32;
        for _ in 0..frames {
            self.sync_scene()?;
            self.renderer.frame();
        }
        let rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
        let (width, height) = self.renderer.size();
        let quality = measure_capture_quality(&rgba, width, height);
        let png_bytes = encode_png(&rgba, width, height)?;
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
        let count = frames.max(1);
        let t0 = Instant::now();
        for _ in 0..count {
            self.sync_scene()?;
            self.renderer.frame();
        }
        let ms_per_frame = (t0.elapsed().as_secs_f64() * 1000.0) / (count as f64);
        if ms_per_frame > 0.05 {
            self.last_gpu_ms = Some((ms_per_frame * 0.7, ms_per_frame));
        }
        let rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
        let (width, height) = self.renderer.size();
        encode_png(&rgba, width, height)
    }

    /// Ultra-low-latency fast Baseline 4:2:0 JPEG capture (~45 KB vs 2.76 MB BMP) for 60 FPS LAN viewport streaming.
    pub fn capture_fast_jpeg_bytes(
        &mut self,
        frames: u32,
        quality: u8,
    ) -> Result<(Vec<u8>, f64, u32, u32), String> {
        let count = frames.clamp(1, 16);
        let t0 = Instant::now();
        for _ in 0..count {
            self.sync_scene()?;
            self.renderer.frame();
        }
        let ms_per_frame = (t0.elapsed().as_secs_f64() * 1000.0) / (count as f64);
        if ms_per_frame > 0.05 {
            self.last_gpu_ms = Some((ms_per_frame * 0.7, ms_per_frame));
        }
        let rgba = pollster::block_on(self.renderer.capture_rgba()).map_err(|e| e.to_string())?;
        let (width, height) = self.renderer.size();
        let jpg = crate::jpeg::encode_jpeg_rgba(&rgba, width, height, quality.clamp(50, 95));
        Ok((jpg, ms_per_frame, width, height))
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
        let (meshes, materials, instances) = scene.gpu_materials();
        self.renderer
            .set_indexed_materials(&meshes, &materials)
            .map_err(|e| e.to_string())?;
        self.renderer.set_clear(ClearColor {
            r: 0.14,
            g: 0.20,
            b: 0.28,
            a: 1.0,
        });
        self.renderer.set_light(Light {
            direction: [0.18, 0.94, 0.28],
            color: [1.0, 0.91, 0.76],
            intensity: 6.5,
        });
        let _ = self.renderer.set_hdr_environment(None);
        self.renderer.set_ibl_intensity(0.95);
        self.renderer.set_tone_map(ToneMap::AcesFilmic);
        let _ = self.renderer.set_exposure(1.0);
        self.renderer.set_terrain(None);
        self.renderer.set_foliage(&[]);
        self.renderer.configure_gpu_particles(None);
        self.renderer.reset_temporal_history();
        self.studio_mode = false;
        let camera = scene.suggested_camera();
        if !keep_camera {
            self.camera_override = Some(camera);
        }
        let summary = scene.summary_json();
        self.imported_scene = Some((scene, instances));
        self.sync_scene()?;
        Ok(json!({
            "imported": summary,
            "camera": { "eye": camera.eye, "target": camera.target, "fovy_deg": camera.fovy_deg },
            "uploaded_maps": self.renderer.indexed_texture_count(),
        }))
    }

    fn import_asset_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let path = args["path"]
            .as_str()
            .ok_or("native_import_asset requires string 'path'")?;
        let options = Self::parse_import_options(args);
        let keep_camera = args["keep_camera"].as_bool().unwrap_or(false);
        let scene = import_asset(Path::new(path), &options)?;
        self.apply_imported_scene(scene, keep_camera)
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
        let mut report = scene.ingest_into_runtime(&mut self.runtime)?;
        self.studio_mode = false;
        self.imported_scene = None;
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
        self.renderer.set_ibl_intensity(1.25);
        self.renderer.set_tone_map(ToneMap::AcesFilmic);
        let _ = self.renderer.set_exposure(1.0);
        self.camera_override = Some(scene.suggested_camera());
        self.renderer.reset_temporal_history();
        self.sync_scene()?;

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
            } else if let Some((scene, _)) = &self.imported_scene {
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
            } else if let Some((scene, _)) = &self.imported_scene {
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
            } else if let Some((scene, _)) = &self.imported_scene {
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
        let project = json!({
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
            "imported_asset": self.imported_scene.as_ref().map(|(s, _)| json!({
                "path": s.source_path,
                "convention": s.convention.as_str(),
            })),
        });
        let p = Path::new(path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
        }
        let text = serde_json::to_string_pretty(&project).map_err(|e| e.to_string())?;
        fs::write(p, &text).map_err(|e| format!("write project {}: {e}", p.display()))?;
        let hash = self
            .runtime
            .call("world_hash", json!({}))
            .ok()
            .and_then(|v| v["hash"].as_str().map(str::to_owned));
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
        let text = fs::read_to_string(path).map_err(|e| format!("read project {path}: {e}"))?;
        let project: Value =
            serde_json::from_str(&text).map_err(|e| format!("parse project {path}: {e}"))?;
        if project["version"].as_str() != Some("aether.project.v1") {
            return Err("unsupported project version (expected 'aether.project.v1')".into());
        }

        self.runtime = ToolRuntime::new();
        self.studio_mode = false;
        self.imported_scene = None;
        let _ = self.renderer.set_indexed_meshes(&[]);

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
        self.sync_scene()?;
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
        Ok(json!({ "spot_light_count": self.point_lights.len() }))
    }

    fn physics_step_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if args["reset"].as_bool().unwrap_or(false) {
            self.physics.clear();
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
            let mut next_id = self.physics.bodies().len() as u32 + 1;
            for b in spawn {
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
                next_id += 1;
            }
        }
        let dt = args["dt"].as_f64().unwrap_or(1.0 / 60.0) as f32;
        let steps = args["steps"].as_u64().unwrap_or(1).clamp(1, 240);
        for _ in 0..steps {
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
        let cam_pos = self.camera_override.map_or([0.0; 3], |c| c.eye);
        let wp = self.world_partition.update(cam_pos);
        Ok(json!({
            "steps": steps,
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

    fn audio_mix_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(lp) = parse_vec3_opt(&args["listener_pos"]) {
            self.audio.listener.position = lp;
        }
        if let Some(preset_str) = args["preset"].as_str() {
            let preset = match preset_str.to_ascii_lowercase().as_str() {
                "fire" | "fire_crackle" => aether_core::SfxPreset::FireCrackle,
                "chime" => aether_core::SfxPreset::Chime,
                "whoosh" => aether_core::SfxPreset::Whoosh,
                "footstep" => aether_core::SfxPreset::Footstep,
                _ => aether_core::SfxPreset::Impact,
            };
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
        let frames = args["frames"].as_u64().unwrap_or(512).clamp(64, 48_000) as usize;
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
        let ratio = args["target_ratio"].as_f64().unwrap_or(0.4) as f32;
        let (scene, _) = self
            .imported_scene
            .as_ref()
            .ok_or("no imported scene is currently loaded; import an asset or load Sponza first")?;
        let before = scene.total_triangles;
        let lod = crate::asset_import::generate_lod_for_scene(scene, ratio);
        let after = lod.total_triangles;
        let (meshes, materials, instances) = lod.gpu_materials();
        self.renderer
            .set_indexed_materials(&meshes, &materials)
            .map_err(|e| format!("set_indexed_materials: {e}"))?;
        self.imported_scene = Some((lod, instances));
        self.sync_scene()?;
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
        let cam_pos = self
            .camera_override
            .map(|c| glam::Vec3::from_array(c.eye))
            .unwrap_or(glam::Vec3::new(0.0, 2.0, 6.0));
        let solar = self.weather.step(step_dt, cam_pos);

        // Apply live weather outputs directly to renderer sun, atmosphere, volumetric clouds, and material wetness/snow.
        self.active_light = Light {
            direction: solar.sun_direction,
            color: solar.sun_color,
            intensity: solar.sun_intensity,
        };
        self.renderer.set_light(self.active_light);
        self.renderer.set_ibl_intensity(solar.ibl_intensity);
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

        // Upload live rain/snow streaks when precipitating.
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
        }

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
            self.renderer.set_decals(&decs);
        }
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

    fn set_platform_target_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let name = args["target"].as_str().unwrap_or("pc_dx12_ultra");
        let target = aether_render::PlatformTarget::from_name(name)
            .ok_or_else(|| format!("unknown platform target: {name}"))?;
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
        Ok(val)
    }

    fn cook_and_package_cmd(&mut self, args: &Value) -> Result<Value, String> {
        if let Some(target_name) = args["target"].as_str() {
            if let Some(t) = aether_render::PlatformTarget::from_name(target_name) {
                self.platform_target = t;
            }
        }
        let snapshot = json!({
            "world_scene": self.runtime.world.scene,
            "entity_count": self.runtime.world.size() + self.editor.scene.len(),
            "point_lights": self.point_lights.len(),
            "weather_hour": self.weather.time_of_day.hour,
            "platform_target": self.platform_target.profile().display_name,
        });
        self.editor
            .handle_cook_and_package(args, snapshot, self.platform_target)
    }

    fn live_profiler_json(&self) -> Value {
        let (adapter, backend) = match &self.adapter_info {
            Some(info) => (info.name.as_str(), format!("{:?}", info.backend)),
            None => ("Stub", "Stub".to_string()),
        };
        self.editor.handle_live_profiler(
            self.last_gpu_ms,
            self.point_lights.len(),
            self.platform_target,
            &backend,
            adapter,
        )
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
        self.studio_mode = false;
        self.imported_scene = None;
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
        let mut p_cfg = aether_render::GpuParticleConfig::default();
        p_cfg.count = particle_count;
        p_cfg.emitter_origin = [0.0, 2.0, -2.0];
        if biome == "scifi_neon" {
            p_cfg.color_start = [0.1, 0.9, 1.0, 1.0];
            p_cfg.color_end = [0.8, 0.2, 1.0, 0.0];
        }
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

        let frame = self.render_frame(&json!({ "frames": 1 }))?;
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

        for _ in 0..steps {
            self.weather.step(dt_s, player_pos);
            self.survival.step(dt_s, player_pos, sprinting, &self.weather);
        }
        let delta_bytes = self.survival.export_chunk_delta([0, 0]).to_bytes().len();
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
            "building_pieces": self.survival.building.pieces.len(),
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
                let kind = match args["kind"].as_str().unwrap_or("foundation").to_ascii_lowercase().as_str() {
                    "wall" => aether_core::BuildPieceKind::Wall,
                    "floor" => aether_core::BuildPieceKind::Floor,
                    "roof" => aether_core::BuildPieceKind::Roof,
                    "pillar" => aether_core::BuildPieceKind::Pillar,
                    "doorway" => aether_core::BuildPieceKind::Doorway,
                    _ => aether_core::BuildPieceKind::Foundation,
                };
                let tier = match args["tier"].as_str().unwrap_or("wood").to_ascii_lowercase().as_str() {
                    "thatch" => aether_core::BuildTier::Thatch,
                    "stone" => aether_core::BuildTier::Stone,
                    "metal" => aether_core::BuildTier::Metal,
                    _ => aether_core::BuildTier::Wood,
                };
                let rot = args["rotation"].as_u64().unwrap_or(0) as u8;
                let id = self
                    .survival
                    .building
                    .place_piece(cell_arr, kind, tier, rot)
                    .map_err(|e| format!("build place failed: {e}"))?;
                let stability = self
                    .survival
                    .building
                    .pieces
                    .get(&cell_arr)
                    .map(|p| p.stability)
                    .unwrap_or(0.0);
                Ok(json!({
                    "ok": true,
                    "action": "place",
                    "piece_id": id,
                    "cell": cell_arr,
                    "stability": stability,
                    "total_pieces": self.survival.building.pieces.len(),
                }))
            }
            "damage" => {
                let dmg = args["damage"].as_f64().unwrap_or(100.0) as f32;
                let collapsed = self.survival.building.damage_cell(cell_arr, dmg);
                Ok(json!({
                    "ok": true,
                    "action": "damage",
                    "cell": cell_arr,
                    "collapsed_ids": collapsed,
                    "total_pieces": self.survival.building.pieces.len(),
                }))
            }
            "chunk_delta" => {
                let delta = self.survival.export_chunk_delta([cell_arr[0], cell_arr[2]]);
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
        let total_tris: usize = parts.iter().map(|p| p.mesh.indices.len() / 3).sum();
        let material_names: Vec<&str> = parts.iter().map(|p| p.material.as_str()).collect();
        if args["upload_gpu"].as_bool().unwrap_or(false) {
            let mut tex_sets = Vec::with_capacity(parts.len());
            for (idx, p) in parts.iter().enumerate() {
                tex_sets.push(aether_render::synthesize_pbr_material(
                    p.material,
                    tex_dim,
                    100 + idx as u32,
                ));
            }
            let meshes: Vec<aether_render::IndexedMesh> =
                parts.iter().map(|p| p.mesh.clone()).collect();
            let extras: Vec<aether_render::MaterialExtras> =
                tex_sets.iter().map(|t| t.extras).collect();
            let mats: Vec<Option<aether_render::IndexedMaterial<'_>>> = parts
                .iter()
                .zip(&tex_sets)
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
            let _ = self
                .renderer
                .set_indexed_materials_with_extras(&meshes, &mats, &extras);
        }
        Ok(json!({
            "ok": true,
            "kind": kind,
            "parts": parts.len(),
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
        }))
    }
}

fn default_human_camp() -> aether_core::HumanAutonomySystem {
    let mut sys = aether_core::HumanAutonomySystem::new();
    sys.add_agent(aether_core::HumanAgent::new(
        1,
        "Elena",
        0,
        Vec3::new(-1.5, 0.0, 0.5),
        0.4,
    ));
    sys.add_agent(aether_core::HumanAgent::new(
        2,
        "Marcus",
        0,
        Vec3::new(1.5, 0.0, -0.5),
        -0.6,
    ));
    sys.add_agent(aether_core::HumanAgent::new(
        3,
        "Maya",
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
            .editor
            .handle_scene_graph(&json!({ "action": "inspect" }))
            .unwrap_or_else(|_| json!({}));
        let anim = self.editor.anim_editor_inspect_json();
        let accounts = self.ai_accounts_list_json();
        let license = self.license.status_json();
        json!({
            "ok": true,
            "engine": "Aether Engine",
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": PROTOCOL,
            "coordinate_system": "Right-Handed Y-up meters (-Z forward)",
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
            "ai_accounts_summary": accounts["summary"],
            "license": {
                "tier": license["tier"],
                "active": license["active"],
                "dev_mode": license["dev_mode"],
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
        if let Some(en) = args["cinema_post"].as_bool() {
            self.cinema_post_cfg.enabled = en;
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
        self.renderer.set_cinema_post_config(self.cinema_post_cfg);
        Ok(json!({
            "ok": true,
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
        }))
    }

    fn port_project_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let action = args["action"].as_str().unwrap_or("port_dir");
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
            "port_dir" | "port_bundle" => {
                let hint = args["engine"].as_str().filter(|s| !s.is_empty() && *s != "auto");
                let report = if action == "port_bundle" || args["files"].is_object() {
                    let obj = args["files"]
                        .as_object()
                        .ok_or("port_bundle requires 'files' object mapping relative paths to UTF-8 text")?;
                    let mut map = std::collections::HashMap::with_capacity(obj.len());
                    for (k, v) in obj {
                        if let Some(s) = v.as_str() {
                            map.insert(k.clone(), s.to_string());
                        }
                    }
                    crate::project_porter::port_uploaded_bundle(&map, hint)?
                } else {
                    let path_str = args["path"]
                        .as_str()
                        .ok_or("port_dir requires 'path' pointing to a Unity/Unreal/Godot/Bevy folder")?;
                    crate::project_porter::port_project_directory(Path::new(path_str), hint)?
                };
                let mut out = report.to_json();
                out["counts"] = json!({
                    "entities": report.entities.len(),
                    "materials": report.materials.len(),
                    "lights": report.lights.len(),
                    "animations": report.animations.len(),
                    "blueprints": report.blueprints.len(),
                    "assets": report.discovered_meshes.len() + report.discovered_hdrs.len() + report.discovered_textures.len(),
                });
                let apply = args["apply_to_scene"].as_bool().unwrap_or(true);
                if apply {
                    self.imported_scene = None;
                    self.studio_mode = false;
                    let applied = crate::project_porter::apply_report_to_session_state(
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
                    out["applied"] = applied;
                }
                Ok(out)
            }
            other => Err(format!(
                "unknown native_port_project action '{other}' (expected port_dir|port_bundle|companion_script)"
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
        let mut res = self.ai_hub.generate_asset(provider, prompt, mode, image_url)?;
        if args["auto_spawn"].as_bool().unwrap_or(true)
            && res["ok"].as_bool().unwrap_or(false)
            && !res["needs_signin"].as_bool().unwrap_or(false)
        {
            let spawned = self
                .editor
                .handle_scene_graph(&json!({
                    "action": "spawn",
                    "name": format!("AI_{}", prompt.chars().take(18).collect::<String>().replace(' ', "_")),
                    "pos": [0.0, 0.5, 0.0],
                    "tags": ["ai_generated", provider],
                }))
                .ok();
            if let Some(sp) = spawned {
                res["spawned"] = sp;
            }
        }
        Ok(res)
    }

    fn ai_agent_chat_cmd(&mut self, args: &Value) -> Result<Value, String> {
        let provider = args["provider"].as_str().unwrap_or("builtin_planner");
        let prompt = args["prompt"].as_str().unwrap_or("");
        let auto_execute = args["auto_execute"].as_bool().unwrap_or(true);
        let introspect = self.engine_introspect_json();
        let mut plan = self.ai_hub.plan_agent_turn(provider, prompt, &introspect);
        let mut executed = Vec::new();
        if auto_execute {
            if let Some(calls) = plan["tool_calls"].as_array().cloned() {
                for tc in calls {
                    let tool = tc["tool"].as_str().unwrap_or("");
                    if tool.is_empty() || tool == "native_ai_agent_chat" {
                        continue;
                    }
                    let targs = tc.get("args").cloned().unwrap_or_else(|| json!({}));
                    match self.call(tool, targs.clone()) {
                        Ok(result) => executed.push(json!({ "tool": tool, "args": targs, "ok": true, "result": result })),
                        Err(err) => executed.push(json!({ "tool": tool, "args": targs, "ok": false, "error": err })),
                    }
                }
            }
        }
        plan["executed_tools"] = Value::Array(executed);
        Ok(plan)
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

    fn world_temporal_instances(&self) -> Vec<TemporalInstance> {
        let fallback = self.materials[FALLBACK_MATERIAL];
        self.runtime
            .world
            .values()
            .map(|entity| {
                let material = self
                    .runtime
                    .entity_material(entity.id)
                    .and_then(|name| self.materials.get(name))
                    .copied()
                    .unwrap_or(fallback);
                TemporalInstance {
                    id: entity.id as u64,
                    mesh: MeshInstance {
                        position: [entity.x, entity.y, entity.z],
                        scale: entity.scale,
                        yaw: entity.yaw,
                        albedo: material.albedo,
                        metallic: material.metallic,
                        roughness: material.roughness,
                    },
                }
            })
            .collect()
    }
}

/// Catalog of MCP-compatible tool definitions with JSON Schema parameters.
pub fn mcp_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "native_render_status",
            "description": "Inspect live native GPU adapter, resolution, TAA, ray-tracing GI/reflections, ACES exposure, and world state.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "native_list_providers",
            "description": "List compiled cross-platform and vendor upscaler/framegen providers (Aether TAA, Aether FrameGen 2x/3x/4x, DLSS, FSR, XeSS).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "native_render_config",
            "description": "Configure live TAA, HW RT skylight/reflections/GI, ACES Filmic or Reinhard tone mapping, exposure, HDRI Studio mode, light, or camera.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "taa": { "type": "boolean" },
                    "skylight_samples": { "type": "integer", "minimum": 0 },
                    "reflection_samples": { "type": "integer", "minimum": 0 },
                    "rt_gi": { "type": "boolean" },
                    "tone_map": { "type": "string", "enum": ["aces", "reinhard"] },
                    "exposure": { "type": "number" },
                    "studio_mode": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_render_frame",
            "description": "Advance scene sync and render N GPU frames.",
            "inputSchema": {
                "type": "object",
                "properties": { "frames": { "type": "integer", "minimum": 1, "maximum": 256 } }
            }
        }),
        json!({
            "name": "native_capture_png",
            "description": "Render and capture an RGBA8 PNG screenshot plus automated image quality telemetry gates.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "frames": { "type": "integer" },
                    "path": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "native_profile_gpu",
            "description": "Run hardware timestamp GPU frame profiling and report p50/p95 PBR and total pass timings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "warmup": { "type": "integer" },
                    "frames": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_import_asset",
            "description": "Legally import glTF/GLB/OBJ assets (with Unity MetallicSmoothness or Unreal DX normal conversions) straight onto GPU.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "convention": { "type": "string", "enum": ["gltf", "unity", "unreal", "blender", "generic"] },
                    "normalize_extent": { "type": "number" },
                    "max_texture_dim": { "type": "integer" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "native_import_pack",
            "description": "Scan a legally exported asset pack directory, refuse DRM binaries, and load primary mesh + PBR textures onto GPU.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "engine": { "type": "string" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "native_port_game",
            "description": "Parse and ingest Godot (.tscn), Unity (.unity YAML), Unreal (.t3d), or Bevy (.scn.ron) scenes into Aether with exact coordinate conversion.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "source": { "type": "string" },
                    "engine": { "type": "string", "enum": ["auto", "godot", "unity", "unreal", "bevy"] }
                }
            }
        }),
        json!({
            "name": "boot_playable",
            "description": "Boot a playable 3D Aether world in one call from a high-level goal prompt.",
            "inputSchema": {
                "type": "object",
                "properties": { "goal": { "type": "string" } }
            }
        }),
        json!({
            "name": "spawn",
            "description": "Spawn a 3D entity (monolith, crystal, orb, tower, knot, spire, arch, drone) in the live world.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "z": { "type": "number" },
                    "yaw": { "type": "number" },
                    "scale": { "type": "number" },
                    "tag": { "type": "string" }
                },
                "required": ["kind"]
            }
        }),
        json!({
            "name": "observe",
            "description": "Return compact token-minimal world entity state for agent reasoning.",
            "inputSchema": {
                "type": "object",
                "properties": { "compact": { "type": "boolean" } }
            }
        }),
        json!({
            "name": "native_set_render_scale",
            "description": "Configure AetherSR cross-platform temporal super-resolution render scale (0.5-1.0), RCAS sharpening (0.0-1.0), and edge-preserving bilateral RT denoiser (0.0-1.0).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "render_scale": { "type": "number", "minimum": 0.5, "maximum": 1.0 },
                    "rcas_sharpness": { "type": "number", "minimum": 0.0, "maximum": 1.0 },
                    "rt_denoise": { "type": "number", "minimum": 0.0, "maximum": 1.0 }
                }
            }
        }),
        json!({
            "name": "native_set_point_lights",
            "description": "Configure dynamic GPU point lights (up to 32) with optional hardware ray-traced point shadows.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "lights": { "type": "array" },
                    "add": { "type": "object" },
                    "clear": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_fly_camera",
            "description": "Orbit, zoom, or fly the live 3D camera by relative deltas.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "orbit_yaw": { "type": "number" },
                    "orbit_pitch": { "type": "number" },
                    "zoom_delta": { "type": "number" },
                    "move_forward": { "type": "number" },
                    "move_right": { "type": "number" },
                    "move_up": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_load_sponza",
            "description": "Load the 262k-triangle Khronos Sponza atrium with alpha-cutout foliage, double-sided curtains, ACES Filmic, and 4 warm RT-shadowed atrium point lights.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "with_lights": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_framegen_benchmark",
            "description": "Benchmark Aether Compute Multi-FrameGen (2x and 4x) live on the active GPU and report measured pass milliseconds.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "frames": { "type": "integer", "minimum": 4, "maximum": 60 }
                }
            }
        }),
        json!({
            "name": "native_save_project",
            "description": "Save the current world entities, camera, lights, point lights, render settings, and imported asset reference to a portable .aether.json file.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        }),
        json!({
            "name": "native_load_project",
            "description": "Load a portable .aether.json project file into the live engine session.",
            "inputSchema": {
                "type": "object",
                "properties": { "path": { "type": "string" } },
                "required": ["path"]
            }
        }),
        json!({
            "name": "native_set_atmosphere",
            "description": "Configure volumetric exponential height fog, Henyey-Greenstein sun god-rays, and thresholded HDR bloom.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "fog_density": { "type": "number" },
                    "fog_height_falloff": { "type": "number" },
                    "fog_color": { "type": "array", "items": { "type": "number" } },
                    "bloom_intensity": { "type": "number" },
                    "godray_strength": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_set_spot_lights",
            "description": "Configure up to 128 dynamic Cook-Torrance GGX spotlights with cone falloff and ReSTIR-budget HW RT shadows.",
            "inputSchema": {
                "type": "object",
                "properties": { "lights": { "type": "array" } },
                "required": ["lights"]
            }
        }),
        json!({
            "name": "native_physics_step",
            "description": "Step the pure-Rust 3D rigid-body physics world (sphere/box/capsule/plane, impulse restitution/friction) and World Partition streamer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt": { "type": "number" },
                    "steps": { "type": "integer" },
                    "reset": { "type": "boolean" },
                    "spawn_bodies": { "type": "array" }
                }
            }
        }),
        json!({
            "name": "native_raycast",
            "description": "Cast an exact analytic 3D ray against the physics world and return the closest hit body, distance, point, and normal.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "origin": { "type": "array", "items": { "type": "number" } },
                    "direction": { "type": "array", "items": { "type": "number" } },
                    "max_dist": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_audio_mix",
            "description": "Synthesize procedural 3D spatial SFX (impact/fire/chime/whoosh/footstep), mix equal-power panned Doppler stereo frames, and encode RIFF/WAV.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "preset": { "type": "string" },
                    "source_pos": { "type": "array", "items": { "type": "number" } },
                    "listener_pos": { "type": "array", "items": { "type": "number" } },
                    "frames": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_spawn_particles",
            "description": "Spawn and step GPU instanced emissive billboard particles (up to 4,096) with turbulence and upload them to the live renderer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "origin": { "type": "array", "items": { "type": "number" } },
                    "count": { "type": "integer" },
                    "step_dt": { "type": "number" },
                    "clear": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_generate_lod",
            "description": "Generate a simplified mesh LOD of the currently loaded scene using pure-Rust spatial vertex clustering and upload to GPU.",
            "inputSchema": {
                "type": "object",
                "properties": { "target_ratio": { "type": "number" } }
            }
        }),
        json!({
            "name": "native_set_weather",
            "description": "Configure real-life dynamic weather (Clear/Rain/Thunderstorm/Snow/Blizzard/Fog/Sandstorm), astronomical time-of-day, volumetric clouds, surface wetness/snow, and 3D wind precipitation.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "preset": { "type": "string" },
                    "hour": { "type": "number" },
                    "latitude_deg": { "type": "number" },
                    "transition_seconds": { "type": "number" },
                    "step_dt": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_set_cinematic_post",
            "description": "Configure physical Bokeh Depth of Field, camera Motion Blur, local 3D volumetric fog volumes, and world-space projected decals.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dof_focus_distance": { "type": "number" },
                    "dof_aperture": { "type": "number" },
                    "motion_blur_strength": { "type": "number" },
                    "motion_blur_max_px": { "type": "number" },
                    "local_fog_volumes": { "type": "array" },
                    "decals": { "type": "array" }
                }
            }
        }),
        json!({
            "name": "native_set_platform_target",
            "description": "Apply shipping AAA/AAAA hardware budgets & rendering profiles for PC (DX12/Vulkan), Mac (Apple Silicon), Xbox Series X|S, PlayStation 5 / Pro, and Nintendo Switch / Switch 2.",
            "inputSchema": {
                "type": "object",
                "properties": { "target": { "type": "string" } },
                "required": ["target"]
            }
        }),
        json!({
            "name": "native_solve_ik_and_motion",
            "description": "Solve real-time two-bone analytical IK with pole vector and step Verlet hair/cloth secondary motion under live 3D weather wind.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "root": { "type": "array", "items": { "type": "number" } },
                    "target": { "type": "array", "items": { "type": "number" } },
                    "pole": { "type": "array", "items": { "type": "number" } },
                    "upper_len": { "type": "number" },
                    "lower_len": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_scene_graph",
            "description": "Inspect, spawn, transform, reparent, delete, select, undo/redo, or instantiate prefabs in the live hierarchical SceneGraph.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["inspect", "spawn", "add", "transform", "set_transform", "reparent", "delete", "remove", "select", "set_material_preset", "undo", "redo", "spawn_prefab"] },
                    "id": { "type": "integer" },
                    "name": { "type": "string" },
                    "parent": { "type": "integer" },
                    "pos": { "type": "array", "items": { "type": "number" } },
                    "rot": { "type": "array", "items": { "type": "number" } },
                    "scale": { "type": "array", "items": { "type": "number" } },
                    "material_preset": { "type": "string" },
                    "prefab": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "native_blueprint_graph",
            "description": "Inspect, author, connect, hot-reload, compile, and tick the declarative LogicGraph visual scripting Blueprint system.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["inspect", "add_node", "connect", "hot_reload", "compile", "tick", "hot_reload_and_tick"] },
                    "kind": { "type": "string" },
                    "node_id": { "type": "integer" },
                    "from": { "type": "integer" },
                    "to": { "type": "integer" },
                    "event": { "type": "string" },
                    "dt": { "type": "number" },
                    "vars": { "type": "object" }
                }
            }
        }),
        json!({
            "name": "native_sequencer",
            "description": "Author camera keyframes, weather cues, and audio cues in the cinematic Sequencer and scrub or play cutscenes live.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["inspect", "add_camera_key", "add_weather_cue", "add_audio_cue", "add_keyframe", "scrub", "play"] },
                    "time": { "type": "number" },
                    "pos": { "type": "array", "items": { "type": "number" } },
                    "target": { "type": "array", "items": { "type": "number" } },
                    "fov_deg": { "type": "number" },
                    "aperture": { "type": "number" },
                    "preset": { "type": "string" },
                    "sound": { "type": "string" },
                    "duration": { "type": "number" },
                    "fps": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_terrain_foliage",
            "description": "Generate procedural mountain-valley heightmap terrain, sculpt with raise/flatten/smooth brushes, scatter instanced foliage, and upload live to GPU.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["generate", "sculpt", "scatter_foliage", "clear"] },
                    "width": { "type": "integer" },
                    "depth": { "type": "integer" },
                    "seed": { "type": "integer" },
                    "foliage_count": { "type": "integer" },
                    "brush": { "type": "string", "enum": ["raise", "flatten", "smooth"] },
                    "x": { "type": "number" },
                    "z": { "type": "number" },
                    "radius": { "type": "number" },
                    "strength": { "type": "number" },
                    "target_h": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_character_ai",
            "description": "Drive 52-channel FACS morph targets + phoneme lip-sync, AnimStateMachine + foot locking IK, CharacterController move_and_slide, AiPerception, and BehaviorTree.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt": { "type": "number" },
                    "speed": { "type": "number" },
                    "facs": { "type": "object" },
                    "desired_move": { "type": "array", "items": { "type": "number" } }
                }
            }
        }),
        json!({
            "name": "native_physics_advanced",
            "description": "Step JointSolver ragdoll/hinge constraints, 4-wheel VehicleRig suspension, analytic CCD sphere sweeps, and deterministic box fracture debris.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt": { "type": "number" },
                    "steps": { "type": "integer" },
                    "throttle": { "type": "number" },
                    "steer_angle": { "type": "number" },
                    "shard_count": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_gpu_particles",
            "description": "Configure compute-driven GPU particles (up to 262,144) with curl turbulence and step WaterWakeSim ripples & Archimedes buoyancy.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "count": { "type": "integer", "minimum": 0, "maximum": 262144 },
                    "emitter_origin": { "type": "array", "items": { "type": "number" } },
                    "gravity": { "type": "number" },
                    "curl_strength": { "type": "number" },
                    "clear": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_audio_acoustics",
            "description": "Run binaural HRTF ITD/ILD spatialization, AcousticWorld occlusion + Schroeder ReverbZone, AudioMixer VO ducking, and 4:1 IMA-ADPCM compression.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "samples": { "type": "integer" },
                    "pan": { "type": "number" },
                    "distance": { "type": "number" },
                    "occlusion": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_netcode_sim",
            "description": "Simulate authoritative server ticks, client-side prediction & rollback reconciliation, lag-compensation rewind, quantized deltas, and interest management.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ticks": { "type": "integer" },
                    "move_x": { "type": "number" },
                    "move_z": { "type": "number" },
                    "interest_radius": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_ui_hud",
            "description": "Build and lay out anchored HUD widgets, navigate directional gamepad focus, switch LocaleTable languages, and apply ColorblindMode accessibility filters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "locale": { "type": "string" },
                    "colorblind_mode": { "type": "string", "enum": ["none", "protanopia", "deuteranopia", "tritanopia"] },
                    "font_scale": { "type": "number" },
                    "move_focus": { "type": "string", "enum": ["up", "down", "left", "right"] },
                    "add_node": { "type": "object" }
                }
            }
        }),
        json!({
            "name": "native_cook_and_package",
            "description": "Cook PBR RGBA textures to BC7 Mode 6 (4x VRAM savings), pack into a verified .apak bundle, and export a one-click standalone playable game package.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "output_dir": { "type": "string" },
                    "output_path": { "type": "string" },
                    "target": { "type": "string" },
                    "texture_dim": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_live_profiler",
            "description": "Return live CPU/GPU/VRAM telemetry, BC7 savings ratio, entity/foliage/particle counts, platform target, and GPU adapter info.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "native_agent_build_game",
            "description": "AI-Agent-First one-shot playable game builder: generates terrain, foliage, SceneGraph hero/NPCs/props, dynamic lights, LogicGraph Blueprint, Sequencer cutscene, BehaviorTree AI, HUD, GPU particles, weather, and renders a frame in one call.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": { "type": "string" },
                    "genre": { "type": "string" },
                    "biome": { "type": "string" },
                    "weather": { "type": "string" },
                    "time_of_day": { "type": "number" },
                    "foliage_count": { "type": "integer" },
                    "particle_count": { "type": "integer" },
                    "light_count": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_shooter_step",
            "description": "Step AAA tactical shooter ballistics (3D wind, drag, penetration, ricochet), 6-DOF recoil, 64-player lag-comp timeline, and tactical squad AI.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt_s": { "type": "number" },
                    "steps": { "type": "integer" },
                    "player_pos": { "type": "array", "items": { "type": "number" } },
                    "ads": { "type": "boolean" },
                    "grenade_pos": { "type": "array", "items": { "type": "number" } },
                    "grenade_radius": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_fire_weapon",
            "description": "Fire or reload the player's tactical weapon with physical ballistics, recoil impulse, and server-side lag-compensated hit-registration.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "muzzle_pos": { "type": "array", "items": { "type": "number" } },
                    "aim_dir": { "type": "array", "items": { "type": "number" } },
                    "rounds": { "type": "integer" },
                    "reload": { "type": "boolean" },
                    "rtt_s": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_survival_step",
            "description": "Step AAA open-world survival simulation: weather-coupled thermoregulation, vitals, spoilage, crafting queue, wildlife AI, and resource regrowth.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt_s": { "type": "number" },
                    "steps": { "type": "integer" },
                    "player_pos": { "type": "array", "items": { "type": "number" } },
                    "sprinting": { "type": "boolean" },
                    "weather_preset": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "native_survival_build",
            "description": "Place or damage 3D socket-snapped base-building pieces with BFS structural stability & collapse cascades, or export binary ChunkDelta persistence.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["place", "damage", "chunk_delta"] },
                    "cell": { "type": "array", "items": { "type": "integer" } },
                    "kind": { "type": "string" },
                    "tier": { "type": "string" },
                    "rotation": { "type": "integer" },
                    "damage": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_human_ai_step",
            "description": "Step lifelike human autonomy: heart-rate/breathing physiology, acoustic sound localization, eye blinking, cold shivering, weather shelter-seeking, squad callouts, and live skeletal pose drivers.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt_s": { "type": "number" },
                    "steps": { "type": "integer" },
                    "weather_rain": { "type": "number" },
                    "weather_snow": { "type": "number" },
                    "ambient_temp_c": { "type": "number" },
                    "sound_pos": { "type": "array", "items": { "type": "number" } },
                    "sound_kind": { "type": "string" },
                    "threat_pos": { "type": "array", "items": { "type": "number" } }
                }
            }
        }),
        json!({
            "name": "native_generate_pbr_building",
            "description": "Synthesize photorealistic multi-material PBR architecture (cabin shelter, sculpted burlap sandbag bunker, or masonry campfire hearth) with tileable Albedo+Normal+MR maps.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kind": { "type": "string", "enum": ["cabin", "sandbag_bunker", "campfire_hearth"] },
                    "origin": { "type": "array", "items": { "type": "number" } },
                    "yaw": { "type": "number" },
                    "width": { "type": "number" },
                    "depth": { "type": "number" },
                    "height": { "type": "number" },
                    "texture_dim": { "type": "integer" },
                    "upload_gpu": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_spawn_photoreal_item",
            "description": "Synthesize and inspect tileable photoreal PBR material texture sets (timber, stone, concrete, corrugated_steel, brushed_steel, ripstop, skin, burlap, wet_asphalt) with MaterialExtras.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "material": { "type": "string" },
                    "texture_dim": { "type": "integer" },
                    "seed": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "native_vr_configure",
            "description": "Configure OpenXR 1.1 VR headset preset (pcvr_ultra, quest3, psvr2, vision_pro, index, beyond), IPD, eye-tracked foveated rendering, barrel distortion, and chromatic aberration, and probe live host OpenXR runtime.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "preset": { "type": "string" },
                    "ipd_mm": { "type": "number" },
                    "foveated_rendering": { "type": "boolean" },
                    "barrel_distortion": { "type": "boolean" },
                    "chromatic_aberration": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_vr_step",
            "description": "Step 6-DOF VR HMD prediction, asymmetric stereo eyes, eye-tracked foveation gaze, 26-joint OpenXR hand skeletons, physical two-handed VR weapon grip, teleport arc, and comfort vignette.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dt_s": { "type": "number" },
                    "head_pos": { "type": "array", "items": { "type": "number" } },
                    "head_yaw": { "type": "number" },
                    "head_pitch": { "type": "number" },
                    "gaze_ndc": { "type": "array", "items": { "type": "number" } },
                    "left_hand_pos": { "type": "array", "items": { "type": "number" } },
                    "right_hand_pos": { "type": "array", "items": { "type": "number" } },
                    "trigger": { "type": "number" },
                    "grip": { "type": "number" },
                    "locomotion_speed": { "type": "number" }
                }
            }
        }),
        json!({
            "name": "native_vr_render_stereo",
            "description": "Render a dual-eye asymmetric OpenXR stereo pair through the GPU VR Optics Compositor (sbs, hmd_optics with barrel+CA+HAM+ATW, or anaglyph).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["sbs", "hmd_optics", "anaglyph"] },
                    "show_fovea_ring": { "type": "boolean" },
                    "path": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "native_engine_introspect",
            "description": "Return a complete God-View snapshot of the live engine (renderer, Ultra RT config, scene hierarchy, AAA animation editor state, blueprints, AI accounts, license, and first-try tool guide).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "native_ultra_render_config",
            "description": "Configure Ultra-Photoreal DXR 1.1 Path Tracer (1..8 bounces), Volumetric RT God-Rays, 8-Ray RTAO, and 5-Mip Karis Bloom + Troy Sobotka AgX Cinema Post.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path_tracer": { "type": "boolean" },
                    "pt_bounces": { "type": "integer" },
                    "pt_spp": { "type": "integer" },
                    "volumetric_rt": { "type": "boolean" },
                    "vol_density": { "type": "number" },
                    "vol_sun_boost": { "type": "number" },
                    "rtao": { "type": "boolean" },
                    "rtao_rays": { "type": "integer" },
                    "cinema_post": { "type": "boolean" },
                    "agx_punch": { "type": "number" },
                    "bloom_intensity": { "type": "number" },
                    "tone_map": { "type": "string", "enum": ["agx", "aces", "reinhard"] }
                }
            }
        }),
        json!({
            "name": "native_anim_editor",
            "description": "Control the full AAA Animation Editor: load 6 genre rig presets (biped_shooter, action_rpg_hero, open_world_survival, quadruped_creature, mech_biped, fps_arms_weapon), edit keyframes/curves, AnimNotifies, 2D blend spaces, state machines, IK, 52 FACS facial morphs, and retarget Mixamo/UE5/Unity skeletons.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["inspect", "load_preset", "create_clip", "set_keyframe", "delete_keyframe", "mirror_pose", "add_notify", "remove_notify", "add_state", "add_transition", "set_param", "set_blendspace", "set_ik", "set_facs", "retarget", "evaluate"] },
                    "preset": { "type": "string" },
                    "clip": { "type": "string" },
                    "bone": { "type": "string" },
                    "time": { "type": "number" },
                    "pos": { "type": "array", "items": { "type": "number" } },
                    "rot_deg": { "type": "array", "items": { "type": "number" } },
                    "interp": { "type": "string", "enum": ["step", "linear", "cubic"] },
                    "event": { "type": "string" },
                    "params": { "type": "object" },
                    "source_bones": { "type": "array", "items": { "type": "string" } }
                }
            }
        }),
        json!({
            "name": "native_port_project",
            "description": "Seamlessly port an entire Unity or Unreal Engine project directory or uploaded file bundle (.unity/.prefab/.mat/.anim/.cs/.uproject/.t3d/.cpp/JSON) into Aether with automatic PBR, Blueprint, Animation, and RT upgrades, or generate official Unity/Unreal companion export scripts.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["port_dir", "port_bundle", "companion_script"] },
                    "path": { "type": "string" },
                    "engine": { "type": "string", "enum": ["auto", "unity", "unreal", "godot", "bevy"] },
                    "files": { "type": "object" },
                    "apply_to_scene": { "type": "boolean" }
                }
            }
        }),
        json!({
            "name": "native_ai_accounts",
            "description": "Manage user sign-in, masked local credentials, and live credit balances for coding AI agents (OpenAI/Codex, Claude, Gemini, Antigravity, Ollama) and 3D asset AIs (Meshy, Tripo3D, Rodin, ElevenLabs, Skybox, Forge3D).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "sign_in", "sign_out", "check_balance"] },
                    "provider": { "type": "string" },
                    "api_key": { "type": "string" },
                    "endpoint": { "type": "string" },
                    "model": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "native_ai_generate_asset",
            "description": "Generate 3D models, PBR textures, HDRI skyboxes, or SFX using the user's signed-in Meshy, Tripo3D, Rodin, ElevenLabs, Skybox, or local Forge3D account/credits and optionally spawn into the scene.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": { "type": "string" },
                    "prompt": { "type": "string" },
                    "mode": { "type": "string", "enum": ["text_to_3d", "image_to_3d", "text_to_texture", "sfx", "hdri_skybox"] },
                    "image_url": { "type": "string" },
                    "auto_spawn": { "type": "boolean" }
                },
                "required": ["prompt"]
            }
        }),
        json!({
            "name": "native_ai_agent_chat",
            "description": "Run an in-editor Codex/Antigravity-style AI Co-Pilot turn via OpenAI/Codex, Claude, Gemini, Ollama, or built-in planner with full engine introspection and automatic MCP tool execution.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "provider": { "type": "string" },
                    "prompt": { "type": "string" },
                    "auto_execute": { "type": "boolean" }
                },
                "required": ["prompt"]
            }
        }),
        json!({
            "name": "native_license",
            "description": "Inspect or activate a signed proprietary Aether Engine offline license lease (Starter, Indie Pro, Studio, Enterprise — 0% royalty).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["status", "activate", "deactivate"] },
                    "lease_token": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "world_hash",
            "description": "Return deterministic world hash over entity transforms and materials.",
            "inputSchema": { "type": "object", "properties": {} }
        })
    ]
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
                match session.call(name, args) {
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
pub fn serve_mcp(mut session: NativeAgentSession) -> Result<(), String> {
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
pub fn serve_stdio(mut session: NativeAgentSession) -> Result<(), String> {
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

/// Minimal zero-dependency localhost HTTP/1.1 control plane (`GET /health`, `POST /aether/call`, `GET /frame.png`).
pub fn serve_http(mut session: NativeAgentSession, bind_addr: &str) -> Result<(), String> {
    let listener = TcpListener::bind(bind_addr).map_err(|e| format!("bind {bind_addr}: {e}"))?;
    let actual = listener.local_addr().map_err(|e| e.to_string())?;
    println!("{}", json!({ "listening": actual.to_string(), "protocol": PROTOCOL, "endpoints": ["GET /", "GET /health", "GET /api/introspect", "GET /agent/tools.json", "POST /aether/call", "POST /api/viewport/step", "POST /api/port/upload", "GET /frame.fast", "GET /frame.png"] }));
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let _ = stream.set_nodelay(true);
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
        }
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("");
        let path = parts.next().unwrap_or("/");
        let path_only = path.split('?').next().unwrap_or(path);
        let mut content_length = 0usize;
        loop {
            let mut header = String::new();
            if reader.read_line(&mut header).unwrap_or(0) == 0 || header == "\r\n" || header == "\n" {
                break;
            }
            if let Some((k, v)) = header.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-length") {
                    content_length = v.trim().parse().unwrap_or(0);
                }
            }
        }
        let mut body = vec![0u8; content_length.min(16 * 1024 * 1024)];
        if content_length > 0 {
            let _ = reader.read_exact(&mut body);
        }
        match (method, path_only) {
            ("GET", "/") | ("GET", "/index.html") => {
                let _ = write_http(&mut stream, "200 OK", "text/html; charset=utf-8", STUDIO_UI_HTML.as_bytes());
            }
            ("GET", "/agent/tools.json") => {
                let payload = json!({
                    "protocol": PROTOCOL,
                    "tools": mcp_tool_definitions(),
                })
                .to_string();
                let _ = write_http(&mut stream, "200 OK", "application/json", payload.as_bytes());
            }
            ("GET", "/api/introspect") => {
                let payload = session.engine_introspect_json().to_string();
                let _ = write_http(&mut stream, "200 OK", "application/json", payload.as_bytes());
            }
            ("GET", "/health") => {
                let payload = session.status_json().to_string();
                let _ = write_http(&mut stream, "200 OK", "application/json", payload.as_bytes());
            }
            ("GET", "/frame.fast") => match session.capture_fast_jpeg_bytes(1, 82) {
                Ok((jpg, ms, w, h)) => {
                    let fps = if ms > 0.01 { (1000.0 / ms).min(999.0) } else { 0.0 };
                    let extra = format!(
                        "X-Aether-Ms: {ms:.2}\r\nX-Aether-Fps: {fps:.1}\r\nX-Aether-Width: {w}\r\nX-Aether-Height: {h}\r\n"
                    );
                    let _ = write_http_with_headers(&mut stream, "200 OK", "image/jpeg", &extra, &jpg);
                }
                Err(err) => {
                    let payload = json!({ "ok": false, "error": err }).to_string();
                    let _ = write_http(&mut stream, "500 Internal Server Error", "application/json", payload.as_bytes());
                }
            },
            ("POST", "/api/viewport/step") => {
                let req = serde_json::from_slice::<Value>(&body).unwrap_or_else(|_| json!({}));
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
                    let _ = session.fly_camera_cmd(&req);
                }
                let frames = req["frames"].as_u64().unwrap_or(1).clamp(1, 12) as u32;
                let quality = req["quality"].as_u64().unwrap_or(82).clamp(50, 95) as u8;
                match session.capture_fast_jpeg_bytes(frames, quality) {
                    Ok((jpg, ms, w, h)) => {
                        let fps = if ms > 0.01 { (1000.0 / ms).min(999.0) } else { 0.0 };
                        let extra = format!(
                            "X-Aether-Ms: {ms:.2}\r\nX-Aether-Fps: {fps:.1}\r\nX-Aether-Width: {w}\r\nX-Aether-Height: {h}\r\n"
                        );
                        let _ = write_http_with_headers(&mut stream, "200 OK", "image/jpeg", &extra, &jpg);
                    }
                    Err(err) => {
                        let payload = json!({ "ok": false, "error": err }).to_string();
                        let _ = write_http(&mut stream, "500 Internal Server Error", "application/json", payload.as_bytes());
                    }
                }
            }
            ("GET", "/frame.png") => match session.capture_png_bytes(1) {
                Ok(png) => {
                    let _ = write_http(&mut stream, "200 OK", "image/png", &png);
                }
                Err(err) => {
                    let payload = json!({ "ok": false, "error": err }).to_string();
                    let _ = write_http(&mut stream, "500 Internal Server Error", "application/json", payload.as_bytes());
                }
            },
            ("POST", "/api/port/upload") => {
                let (status, payload) = match serde_json::from_slice::<Value>(&body) {
                    Ok(mut req) => {
                        if let Some(obj) = req.as_object_mut() {
                            obj.insert("action".into(), json!("port_bundle"));
                        }
                        match session.call("native_port_project", req) {
                            Ok(result) => ("200 OK", json!({ "ok": true, "result": result }).to_string()),
                            Err(error) => ("400 Bad Request", json!({ "ok": false, "error": error }).to_string()),
                        }
                    }
                    Err(e) => ("400 Bad Request", json!({ "ok": false, "error": e.to_string() }).to_string()),
                };
                let _ = write_http(&mut stream, status, "application/json", payload.as_bytes());
            }
            ("POST", "/aether/call") => {
                let (status, payload) = match serde_json::from_slice::<Value>(&body) {
                    Ok(req) => {
                        let tool = req["tool"].as_str().unwrap_or("");
                        let args = req.get("args").cloned().unwrap_or_else(|| json!({}));
                        if tool == "shutdown" {
                            let resp = json!({ "ok": true, "result": { "bye": true } }).to_string();
                            let _ = write_http(&mut stream, "200 OK", "application/json", resp.as_bytes());
                            break;
                        }
                        match session.call(tool, args) {
                            Ok(result) => ("200 OK", json!({ "ok": true, "result": result }).to_string()),
                            Err(error) => ("400 Bad Request", json!({ "ok": false, "error": error }).to_string()),
                        }
                    }
                    Err(e) => ("400 Bad Request", json!({ "ok": false, "error": e.to_string() }).to_string()),
                };
                let _ = write_http(&mut stream, status, "application/json", payload.as_bytes());
            }
            _ => {
                let payload = json!({ "ok": false, "error": "not found" }).to_string();
                let _ = write_http(&mut stream, "404 Not Found", "application/json", payload.as_bytes());
            }
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_agent_session_boots_edits_captures_and_profiles_on_gpu() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        })
        .expect("open native agent session");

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
        let mut session = NativeAgentSession::open(AppConfig {
            width: 640,
            height: 360,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: true,
            taa: true,
        })
        .expect("open session");

        let drm_err = session
            .call("native_import_asset", json!({ "path": "paid_pack.uasset" }))
            .unwrap_err();
        assert!(drm_err.contains("refused"));

        let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb");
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
    fn project_save_load_point_lights_aethersr_and_framegen_benchmark() {
        let mut session = NativeAgentSession::open(AppConfig {
            width: 320,
            height: 180,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        })
        .expect("open session");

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
        let mut session = NativeAgentSession::open(AppConfig {
            width: 256,
            height: 144,
            backend: wgpu::Backends::VULKAN,
            ray_traced_shadows: false,
            taa: true,
        })
        .expect("open session");

        let tools = mcp_tool_definitions();
        assert_eq!(tools.len(), 62, "expected 62 MCP tools");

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

        let lantern = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../public/scenes/photoreal-studio/Lantern.glb");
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
        assert_eq!(tools.len(), 62, "expected 62 MCP tools");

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
        assert_eq!(defs.len(), 62, "expected 62 MCP tool definitions, got {}", defs.len());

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

        // 2. Open-World Survival step + 3D BuildingGrid place/collapse + ChunkDelta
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
        assert_eq!(collapsed["total_pieces"], 0);
        assert_eq!(collapsed["collapsed_ids"].as_array().unwrap().len(), 2);

        let surv = session
            .call(
                "native_survival_step",
                json!({ "dt_s": 1.0, "steps": 10, "weather_preset": "blizzard", "player_pos": [15.0, 0.0, 15.0] }),
            )
            .unwrap();
        assert_eq!(surv["ok"], true);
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
        assert_eq!(intro["first_try_guide"]["tool_count"], 62);
        let (res_list, _) = handle_mcp_message(
            &mut session,
            &json!({ "jsonrpc": "2.0", "id": 1, "method": "resources/list", "params": {} }),
        )
        .unwrap();
        assert_eq!(res_list["result"]["resources"].as_array().unwrap().len(), 4);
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
}
