//! Self-contained weather integration hook for `aether-player` (`// WEATHER HOOK`).
//!
//! Keeps `scene_runtime.rs` untouched: loads `.aether` scenes into `LoadedPak`, ticks
//! `RegionalWeatherSim` every fixed step, pushes `WeatherRenderState` + per-object
//! `MaterialWeathering` to `Renderer`, emits `WeatherAudioEvent`s, and captures the
//! 4-stage `weather_lab.aether` evidence sequence + 1080p froxel GPU timings.

use crate::pak_loader::LoadedPak;
use crate::scene_runtime::RuntimeState;
use aether_core::weather::TimeOfDay;
use aether_core::weather_fronts::{
    FrontDefStore, LightningTarget, PrecipitationKind, RegionalWeatherSim, TrackedWeatherEntity,
    WeatherAudioEvent, WeatherDamageKind, WeatherFrontFile,
};
use aether_core::world_doc::UnifiedScene;
use aether_render::{
    LightningBoltDesc, PointLight, Renderer, WeatherFrontGpu, WeatherRenderState,
};
use glam::Vec3;
use serde_json::json;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Hard upper bound on retained weather audio/damage ring buffers in `PlayerWeatherHook`.
pub const PLAYER_WEATHER_LOG_CAP: usize = 256;

/// Load a text `.aether` scene directly as a [`LoadedPak`] so `RuntimeState::from_loaded_pak`
/// boots it with zero edits to `scene_runtime.rs`.
pub fn load_aether_scene_as_pak(path: &Path) -> Result<LoadedPak, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read .aether scene '{}': {e}", path.display()))?;
    let scene = UnifiedScene::from_aether_text(&text)
        .map_err(|e| format!("failed to parse .aether scene '{}': {e}", path.display()))?;
    Ok(LoadedPak {
        encrypted: false,
        version: 1,
        entry_count: 1,
        scene,
        shader_bundle: None,
        meshes: Vec::new(),
        textures: Vec::new(),
        hdr_env: None,
        manifest: None,
        anim_assets: Default::default(),
        audio: Vec::new(),
    })
}

/// Self-contained weather runtime controller wired into `aether-player/src/main.rs` via a 1-line hook.
pub struct PlayerWeatherHook {
    pub sim: RegionalWeatherSim,
    def_store: Option<FrontDefStore>,
    hot_reload_accum_s: f32,
    pub audio_events_emitted: VecDeque<WeatherAudioEvent>,
    pub thunder_events_total: u64,
    pub damage_log: Arc<Mutex<VecDeque<(u64, f32, WeatherDamageKind)>>>,
    pub damage_events_total: Arc<AtomicU64>,
}

impl PlayerWeatherHook {
    /// Weather wind (m/s) at `pos`, or `None` when the weather reports calm air so characters keep
    /// the wind authored in their jiggle document.
    pub fn wind_at(&self, pos: Vec3) -> Option<Vec3> {
        let local = self.sim.weather_at(pos);
        (local.wind_speed_mps > 1.0e-3 && local.wind_vector.is_finite()).then_some(local.wind_vector)
    }

    pub fn new(
        seed: u64,
        defs_path: Option<&Path>,
        scene: &UnifiedScene,
    ) -> Result<Self, String> {
        let (defs, def_store) = if let Some(p) = defs_path {
            let store = FrontDefStore::load(p)?;
            let d = store.defs().clone();
            (d, Some(store))
        } else {
            (WeatherFrontFile::neutral_defaults(), None)
        };
        let mut sim = RegionalWeatherSim::new(seed, defs);
        let damage_log = Arc::new(Mutex::new(VecDeque::with_capacity(PLAYER_WEATHER_LOG_CAP)));
        let damage_events_total = Arc::new(AtomicU64::new(0));
        let log_ref = damage_log.clone();
        let total_ref = damage_events_total.clone();
        sim.subscribe_weather_damage(Box::new(move |eid, amt, kind| {
            total_ref.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut guard) = log_ref.lock() {
                if guard.len() >= PLAYER_WEATHER_LOG_CAP {
                    guard.pop_front();
                }
                guard.push_back((eid, amt, kind));
            }
        }));

        // Register lightning rods and tracked weather entities from scene tags.
        for ent in scene.entities.values() {
            let pos = ent.transform.translation;
            if ent.tags.iter().any(|t| t == "lightning_rod") {
                sim.register_lightning_target(LightningTarget {
                    entity_id: ent.id.0,
                    position: [pos[0], (pos[1] - ent.transform.scale[1] * 0.5).max(0.0), pos[2]],
                    height_m: ent.transform.scale[1].max(2.0),
                    attraction_radius_m: 300.0,
                    is_rod: true,
                });
            }
            let is_exposed = ent.tags.iter().any(|t| t == "weather_exposed");
            let is_sheltered = ent.tags.iter().any(|t| t == "weather_sheltered");
            if is_exposed || is_sheltered {
                let porosity = if ent.tags.iter().any(|t| t == "non_porous") {
                    0.1
                } else {
                    0.85
                };
                sim.register_tracked_entity(TrackedWeatherEntity {
                    entity_id: ent.id.0,
                    position: pos,
                    porosity,
                    is_sheltered,
                    weathering: Default::default(),
                });
            }
        }

        Ok(Self {
            sim,
            def_store,
            hot_reload_accum_s: 0.0,
            audio_events_emitted: VecDeque::with_capacity(PLAYER_WEATHER_LOG_CAP),
            thunder_events_total: 0,
            damage_log,
            damage_events_total,
        })
    }

    /// Headless fixed-step tick + bounded draining of audio and damage queues (used by both
    /// `tick_and_sync` and the 100,000-frame bounded-memory regression test).
    pub fn tick_headless(&mut self, dt_s: f32, cam_pos: Vec3, day_factor: f32) {
        self.hot_reload_accum_s += dt_s;
        if self.hot_reload_accum_s >= 1.0 {
            self.hot_reload_accum_s = 0.0;
            if let Some(store) = &mut self.def_store {
                if let Ok(true) = store.poll_reload() {
                    let _ = self.sim.reload_defs(store.defs().clone());
                }
            }
        }
        self.sim.day_factor = day_factor;
        self.sim.tick(dt_s);
        let _ = self.sim.take_damage_events();
        let events = self.sim.sample_listener_audio(dt_s, cam_pos);
        let _ = self.sim.take_audio_events();
        for ev in events {
            if matches!(ev, WeatherAudioEvent::Thunder { .. }) {
                self.thunder_events_total += 1;
            }
            if self.audio_events_emitted.len() >= PLAYER_WEATHER_LOG_CAP {
                self.audio_events_emitted.pop_front();
            }
            self.audio_events_emitted.push_back(ev);
        }
    }

    /// Tick regional weather simulation and push `WeatherRenderState` + `MaterialWeathering` to `Renderer`.
    pub fn tick_and_sync(
        &mut self,
        dt_s: f32,
        runtime: &RuntimeState,
        renderer: &mut Renderer,
    ) {
        let cam = runtime.current_camera();
        let cam_pos = Vec3::from_array(cam.eye);
        let tod = TimeOfDay {
            hour: runtime.scene.weather.time_of_day_hour,
            latitude_deg: runtime.scene.weather.latitude_deg,
            day_of_year: runtime.scene.weather.day_of_year,
            hours_per_second: 0.0,
        };
        let solar = tod.evaluate(self.sim.weather_at(cam_pos).cloud_coverage);
        let day_factor = ((solar.elevation_deg + 4.0) / 14.0).clamp(0.0, 1.0);

        self.tick_headless(dt_s, cam_pos, day_factor);

        let state = self.build_render_state(cam_pos, dt_s, &solar);
        renderer.set_weather_render_state(state);

        for (&eid, ent) in self.sim.tracked_entities() {
            renderer.set_entity_weathering(eid, ent.weathering.to_array());
        }
    }

    pub fn build_render_state(
        &self,
        cam_pos: Vec3,
        dt_s: f32,
        solar: &aether_core::weather::SolarState,
    ) -> WeatherRenderState {
        let local = self.sim.weather_at(cam_pos);
        let mut fronts_gpu = Vec::new();
        for f in self.sim.active_fronts() {
            if let Some(def) = self.sim.front_def(&f.def_id) {
                let drift_speed =
                    (f.drift_velocity_mps[0].powi(2) + f.drift_velocity_mps[1].powi(2)).sqrt();
                let edge_fade_m = (drift_speed.max(1.0) * f.edge_fade_s.max(1.0)).max(20.0);
                fronts_gpu.push(WeatherFrontGpu {
                    center_radius_vis: [
                        f.center_xz[0],
                        f.center_xz[1],
                        f.radius_m,
                        def.visibility_m,
                    ],
                    tint_strength: [def.tint[0], def.tint[1], def.tint[2], f.active_strength()],
                    wall_approach_cloud: [
                        def.cloud_wall_height_m,
                        f.approach_factor(),
                        def.cloud_coverage,
                        edge_fade_m,
                    ],
                    approach_tint_pad: [
                        def.approach_sky_tint[0],
                        def.approach_sky_tint[1],
                        def.approach_sky_tint[2],
                        0.0,
                    ],
                });
            }
        }

        let mut bolts_desc = Vec::new();
        let mut sky_flash = 0.0f32;
        let mut flash_color = [0.85, 0.92, 1.0];
        let mut lightning_light = None;
        for b in self.sim.active_bolts() {
            if b.flash_intensity > sky_flash {
                sky_flash = b.flash_intensity;
                flash_color = b.color;
                lightning_light = Some(PointLight::point(
                    [
                        b.ground_position[0],
                        b.ground_position[1] + 4.0,
                        b.ground_position[2],
                    ],
                    b.color,
                    (b.light_intensity * 0.15).min(24.0),
                    48.0,
                    false,
                ));
            }
            bolts_desc.push(LightningBoltDesc {
                segments: b.segments.clone(),
                color: b.color,
                width_m: 0.38,
                intensity: (b.flash_intensity * 2.0).max(2.0),
            });
        }

        let precip_tint = match local.precipitation_kind {
            PrecipitationKind::CorrosiveRain => [0.68, 0.86, 0.56],
            PrecipitationKind::Snow => [0.94, 0.97, 1.0],
            PrecipitationKind::SandAsh => [0.82, 0.68, 0.48],
            PrecipitationKind::Mist => [0.62, 0.78, 0.72],
            _ => [0.82, 0.90, 0.98],
        };

        WeatherRenderState {
            froxel_enabled: true,
            time_s: self.sim.world_time_s() as f32,
            dt_s,
            base_visibility_m: self.sim.clear_visibility_at(cam_pos),
            base_fog_color: local.tint,
            fog_height_falloff: 0.0,
            sun_direction: solar.sun_direction,
            sun_color: solar.sun_color,
            sun_intensity: solar.sun_intensity,
            moon_direction: solar.moon_direction,
            moon_color: [0.70, 0.76, 0.86],
            moon_intensity: solar.moon_intensity,
            fronts: fronts_gpu,
            precipitation_kind: local.precipitation_kind.to_gpu_id(),
            precipitation_intensity: local.precipitation_intensity,
            precipitation_tint: precip_tint,
            wind_velocity: local.wind_vector.to_array(),
            wetness: local.wetness,
            puddle_level: local.puddle_level,
            snow_coverage: local.snow_coverage,
            sky_flash_intensity: sky_flash,
            sky_flash_color: flash_color,
            lightning_bolts: bolts_desc,
            lightning_light,
            approach_sky_tint: local.sky_tint,
            approach_light_tint: local.light_tint,
            approach_factor: local.approach_factor,
        }
    }
}

/// Run the 4-stage `weather_lab.aether` evidence capture (`clear`, `approach`, `inside_storm`,
/// `after`) + 1080p froxel fog GPU timestamp benchmark + visibility test table from `aether-player`.
pub fn run_weather_evidence_capture(
    scene_path: &Path,
    defs_path: Option<&Path>,
    out_dir: &Path,
    width: u32,
    height: u32,
) -> Result<(), String> {
    let scene_path = scene_path.to_path_buf();
    let defs_path = defs_path.map(Path::to_path_buf);
    let out_dir = out_dir.to_path_buf();
    let handle = std::thread::Builder::new()
        .name("weather-evidence".to_string())
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            run_weather_evidence_capture_inner(
                &scene_path,
                defs_path.as_deref(),
                &out_dir,
                width,
                height,
            )
        })
        .map_err(|e| format!("failed to spawn capture thread: {e}"))?;
    handle
        .join()
        .map_err(|_| "weather capture thread panicked".to_string())?
}

fn run_weather_evidence_capture_inner(
    scene_path: &Path,
    defs_path: Option<&Path>,
    out_dir: &Path,
    width: u32,
    height: u32,
) -> Result<(), String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create '{}': {e}", out_dir.display()))?;
    let pak = Box::new(load_aether_scene_as_pak(scene_path)?);
    let mut renderer = Box::new(pollster::block_on(Renderer::open(width, height, false)));
    let mut runtime = Box::new(RuntimeState::from_loaded_pak(Some(&pak)));
    runtime.upload_static_resources(&mut renderer, Some(&pak));
    runtime.sync_to_renderer(&mut renderer);

    let mut hook = PlayerWeatherHook::new(2026_1204, defs_path, &runtime.scene)?;
    let cam = runtime.current_camera();
    let cam_pos = Vec3::from_array(cam.eye);
    let mut stage_records = Vec::new();

    // Stage 1: Clear baseline (no active fronts).
    for _ in 0..8 {
        runtime.step(1.0 / 60.0);
        runtime.sync_to_renderer(&mut renderer);
        hook.tick_and_sync(1.0 / 60.0, &runtime, &mut renderer);
    }
    let clear_rgba = { let _ = renderer.frame_stats(); pollster::block_on(renderer.capture_rgba()) }.map_err(|e| format!("{e}"))?;
    let clear_path = out_dir.join("clear.png");
    let clear_sha = write_rgba_png(&clear_path, width, height, &clear_rgba)?;
    let lw_clear = hook.sim.weather_at(cam_pos);
    stage_records.push(json!({
        "stage": "clear",
        "file": "clear.png",
        "sha256": clear_sha,
        "visibility_m": lw_clear.visibility_m,
        "wetness": lw_clear.wetness,
        "approach_factor": lw_clear.approach_factor,
    }));

    // Stage 2: Two fronts approaching (heavy_storm leading edge ~1.1 km ahead + dust_storm).
    hook.sim
        .spawn_front("heavy_storm", [-250.0, -2300.0], true)?;
    hook.sim.spawn_front("dust_storm", [1100.0, -2600.0], true)?;
    hook.sim.tick(170.0);
    runtime.sync_to_renderer(&mut renderer);
    hook.tick_and_sync(1.0 / 60.0, &runtime, &mut renderer);
    let approach_rgba = { let _ = renderer.frame_stats(); pollster::block_on(renderer.capture_rgba()) }.map_err(|e| format!("{e}"))?;
    let approach_path = out_dir.join("approach.png");
    let approach_sha = write_rgba_png(&approach_path, width, height, &approach_rgba)?;
    let lw_approach = hook.sim.weather_at(cam_pos);
    stage_records.push(json!({
        "stage": "approach",
        "file": "approach.png",
        "sha256": approach_sha,
        "visibility_m": lw_approach.visibility_m,
        "wetness": lw_approach.wetness,
        "approach_factor": lw_approach.approach_factor,
        "active_front_count": hook.sim.active_fronts().len(),
    }));

    // Stage 3: Inside the storm (40 m heavy_storm overhead + roof-occluded rain + lightning strike on rod + flashlight in fog).
    hook.sim.clear_fronts();
    hook.sim
        .spawn_front("heavy_storm", [0.0, -100.0], false)?;
    hook.sim.tick(15.0);
    hook.sim
        .trigger_lightning_strike([4.5, -32.0], 80.0, [0.82, 0.92, 1.0]);
    for _ in 0..4 {
        runtime.step(1.0 / 60.0);
        runtime.sync_to_renderer(&mut renderer);
        hook.tick_and_sync(1.0 / 60.0, &runtime, &mut renderer);
    }
    let inside_rgba = { let _ = renderer.frame_stats(); pollster::block_on(renderer.capture_rgba()) }.map_err(|e| format!("{e}"))?;
    let inside_path = out_dir.join("inside_storm.png");
    let inside_sha = write_rgba_png(&inside_path, width, height, &inside_rgba)?;
    let lw_inside = hook.sim.weather_at(cam_pos);

    // Visibility test table while inside the 40 m front vs clear region.
    let mut vis_table = Vec::new();
    for dist in [20.0f32, 40.0, 60.0, 100.0, 200.0] {
        let q_in = hook
            .sim
            .visibility_between(cam_pos, cam_pos + Vec3::new(0.0, 0.0, -dist));
        let out_origin = Vec3::new(0.0, 1.75, 2200.0);
        let q_out = hook
            .sim
            .visibility_between(out_origin, out_origin + Vec3::new(0.0, 0.0, dist));
        vis_table.push(json!({
            "distance_m": dist,
            "inside_40m_front": {
                "transmittance": q_in.transmittance,
                "opacity": q_in.opacity,
                "can_see": q_in.can_see,
            },
            "outside_clear": {
                "transmittance": q_out.transmittance,
                "opacity": q_out.opacity,
                "can_see": q_out.can_see,
            }
        }));
    }

    let exposed_crate_w = hook.sim.tracked_entity(10).map(|e| e.weathering.to_array());
    let sheltered_crate_w = hook.sim.tracked_entity(12).map(|e| e.weathering.to_array());
    stage_records.push(json!({
        "stage": "inside_storm",
        "file": "inside_storm.png",
        "sha256": inside_sha,
        "visibility_m": lw_inside.visibility_m,
        "wetness": lw_inside.wetness,
        "puddle_level": lw_inside.puddle_level,
        "precipitation_intensity": lw_inside.precipitation_intensity,
        "active_bolts": hook.sim.active_bolts().len(),
        "exposed_crate_weathering": exposed_crate_w,
        "sheltered_crate_weathering": sheltered_crate_w,
    }));

    // Stage 4: After the storm (fronts cleared, surfaces wet/corroded and drying, thunder arrived).
    hook.sim.clear_fronts();
    for _ in 0..80 {
        hook.tick_headless(0.25, cam_pos, hook.sim.day_factor);
    }
    runtime.sync_to_renderer(&mut renderer);
    hook.tick_and_sync(1.0 / 60.0, &runtime, &mut renderer);
    let after_rgba = { let _ = renderer.frame_stats(); pollster::block_on(renderer.capture_rgba()) }.map_err(|e| format!("{e}"))?;
    let after_path = out_dir.join("after.png");
    let after_sha = write_rgba_png(&after_path, width, height, &after_rgba)?;
    let lw_after = hook.sim.weather_at(cam_pos);
    stage_records.push(json!({
        "stage": "after",
        "file": "after.png",
        "sha256": after_sha,
        "visibility_m": lw_after.visibility_m,
        "wetness": lw_after.wetness,
        "puddle_level": lw_after.puddle_level,
        "exposed_crate_weathering": hook.sim.tracked_entity(10).map(|e| e.weathering.to_array()),
        "sheltered_crate_weathering": hook.sim.tracked_entity(12).map(|e| e.weathering.to_array()),
    }));

    // 1920x1080 Froxel Volumetric Fog GPU Timestamp Benchmarks (1 front+1 spot AND 4 fronts+8 lights).
    drop(renderer);
    let mut r1080 = Box::new(pollster::block_on(Renderer::open(1920, 1080, false)));
    runtime.upload_static_resources(&mut r1080, Some(&pak));
    runtime.sync_to_renderer(&mut r1080);
    hook.sim
        .spawn_front("heavy_storm", [0.0, -100.0], false)?;
    hook.tick_and_sync(1.0 / 60.0, &runtime, &mut r1080);
    let _ = { let _ = r1080.frame_stats(); pollster::block_on(r1080.capture_rgba()) }.map_err(|e| format!("{e}"))?;
    // Warm up GPU boost clocks out of idle P-state before recording hardware timestamps.
    let _ = r1080.profile_froxel_fog_ms(64);
    let _ = r1080.profile_froxel_fog_ms(64);
    let froxel_1080p = r1080
        .profile_froxel_fog_ms(16)
        .map_err(|e| format!("1080p froxel timing failed: {e}"))?;

    // Heavy stress workload: 4 overlapping fronts + 8 spot lights at 1920x1080.
    hook.sim.spawn_front("light_rain", [200.0, -150.0], false)?;
    hook.sim.spawn_front("dust_storm", [-200.0, -250.0], false)?;
    hook.sim.spawn_front("alpine_snow", [0.0, -350.0], false)?;
    let mut stress_lights = Vec::with_capacity(8);
    for i in 0..8 {
        let x = (i as f32 - 3.5) * 3.0;
        stress_lights.push(PointLight::spot(
            [x, 2.2, -1.5],
            [0.0, -0.05, -1.0],
            16.0,
            [1.0, 0.92, 0.80],
            50.0,
            55.0,
            false,
        ));
    }
    r1080.set_point_lights(&stress_lights);
    hook.tick_and_sync(1.0 / 60.0, &runtime, &mut r1080);
    let froxel_1080p_4f8l = r1080
        .profile_froxel_fog_ms(16)
        .map_err(|e| format!("1080p 4f+8l froxel timing failed: {e}"))?;

    let bench_json = json!({
        "schema": "aether.weather.froxel_benchmark/1",
        "resolution": [1920, 1080],
        "froxel_grid": [160, 90, 128],
        "frames_averaged": 16,
        "workloads": {
            "1_front_1_spot": {
                "inject_ms": froxel_1080p.inject_ms,
                "integrate_ms": froxel_1080p.integrate_ms,
                "composite_ms": froxel_1080p.composite_ms,
                "total_ms": froxel_1080p.total_ms,
            },
            "4_fronts_8_lights": {
                "inject_ms": froxel_1080p_4f8l.inject_ms,
                "integrate_ms": froxel_1080p_4f8l.integrate_ms,
                "composite_ms": froxel_1080p_4f8l.composite_ms,
                "total_ms": froxel_1080p_4f8l.total_ms,
            }
        }
    });
    let bench_path = out_dir.join("froxel_benchmark.json");
    std::fs::write(
        &bench_path,
        serde_json::to_string_pretty(&bench_json).map_err(|e| format!("{e}"))? + "\n",
    )
    .map_err(|e| format!("failed to write '{}': {e}", bench_path.display()))?;

    let thunder_count = hook.thunder_events_total;
    let damage_count = hook.damage_events_total.load(Ordering::Relaxed);
    let damage_ring_len = hook.damage_log.lock().map(|g| g.len()).unwrap_or(0);

    let result = json!({
        "schema": "aether.weather.evidence/1",
        "resolution": [width, height],
        "froxel_grid": [160, 90, 128],
        "froxel_1080p_gpu_ms": {
            "inject_ms": froxel_1080p.inject_ms,
            "integrate_ms": froxel_1080p.integrate_ms,
            "composite_ms": froxel_1080p.composite_ms,
            "total_ms": froxel_1080p.total_ms,
        },
        "froxel_1080p_4fronts_8lights_gpu_ms": {
            "inject_ms": froxel_1080p_4f8l.inject_ms,
            "integrate_ms": froxel_1080p_4f8l.integrate_ms,
            "composite_ms": froxel_1080p_4f8l.composite_ms,
            "total_ms": froxel_1080p_4f8l.total_ms,
        },
        "thunder_events_emitted": thunder_count,
        "damage_callback_invocations": damage_count,
        "damage_ring_len": damage_ring_len,
        "stages": stage_records,
        "visibility_table": vis_table,
    });
    let result_path = out_dir.join("result.json");
    std::fs::write(
        &result_path,
        serde_json::to_string_pretty(&result).map_err(|e| format!("{e}"))? + "\n",
    )
    .map_err(|e| format!("failed to write '{}': {e}", result_path.display()))?;
    println!(
        "weather capture ok: dir={} froxel_1080p={:.3}ms (4f+8l={:.3}ms) thunder={} damage_cb={}",
        out_dir.display(),
        froxel_1080p.total_ms,
        froxel_1080p_4f8l.total_ms,
        thunder_count,
        damage_count
    );
    Ok(())
}

/// Zero-dependency standard RGBA8 PNG writer (stored DEFLATE blocks + CRC32 + Adler32).
/// Returns lowercase SHA-256 hex digest of the written PNG file.
pub fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<String, String> {
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return Err(format!(
            "RGBA length mismatch: expected {expected}, got {}",
            rgba.len()
        ));
    }
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0u8); // filter type 0 (None)
        raw.extend_from_slice(&rgba[y * row_bytes..(y + 1) * row_bytes]);
    }
    // Wrap raw scanlines in valid zlib stored-block stream (RFC 1950 + RFC 1951).
    let mut zlib = Vec::with_capacity(raw.len() + (raw.len() / 65535 + 1) * 5 + 6);
    zlib.push(0x78);
    zlib.push(0x01);
    let mut offset = 0usize;
    while offset < raw.len() {
        let len = (raw.len() - offset).min(65535);
        let is_last = offset + len == raw.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let l16 = len as u16;
        let nl16 = !l16;
        zlib.extend_from_slice(&l16.to_le_bytes());
        zlib.extend_from_slice(&nl16.to_le_bytes());
        zlib.extend_from_slice(&raw[offset..offset + len]);
        offset += len;
    }
    let adler = adler32(&raw);
    zlib.extend_from_slice(&adler.to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    push_png_chunk(&mut png, b"IHDR", &ihdr);
    push_png_chunk(&mut png, b"IDAT", &zlib);
    push_png_chunk(&mut png, b"IEND", &[]);

    std::fs::write(path, &png)
        .map_err(|e| format!("failed to write PNG '{}': {e}", path.display()))?;
    let digest = sha256_hex(&png);
    Ok(digest)
}

fn push_png_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(tag);
    out.extend_from_slice(data);
    let crc = crc32_ieee(&out[crc_start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &b in bytes {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    (s2 << 16) | s1
}

fn sha256_hex(bytes: &[u8]) -> String {
    // Reuse aether-core's deterministic SHA-256 via simple standard implementation or uuid/sha2.
    // Note: aether-player does not directly depend on sha2; compute SHA-256 directly (FIPS 180-4).
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64) * 8;
    let mut msg = bytes.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, c) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*c);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

/// Helper to resolve optional pathbuf as `Option<&Path>`.
pub fn opt_path(p: &Option<PathBuf>) -> Option<&Path> {
    p.as_deref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_weather_hook_bounded_over_100k_frames() {
        let scene_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scenes/weather_lab.aether");
        let pak = load_aether_scene_as_pak(&scene_path).expect("load weather_lab.aether");
        let mut hook = PlayerWeatherHook::new(42, None, &pak.scene).expect("init weather hook");
        let cam_pos = Vec3::new(0.0, 1.75, 2.5);
        hook.sim
            .spawn_front("heavy_storm", [0.0, -100.0], false)
            .expect("spawn heavy_storm");

        for frame in 0..100_000u32 {
            if hook.sim.active_fronts().is_empty() {
                let _ = hook.sim.spawn_front("heavy_storm", [0.0, -100.0], false);
            }
            hook.tick_headless(1.0 / 60.0, cam_pos, 1.0);
            if frame % 10_000 == 0 {
                assert!(
                    hook.audio_events_emitted.len() <= PLAYER_WEATHER_LOG_CAP,
                    "audio ring exceeded cap at frame {frame}"
                );
                assert!(
                    hook.damage_log.lock().unwrap().len() <= PLAYER_WEATHER_LOG_CAP,
                    "damage ring exceeded cap at frame {frame}"
                );
                assert_eq!(hook.sim.pending_damage_events_len(), 0);
                assert_eq!(hook.sim.pending_audio_events_len(), 0);
            }
        }

        assert!(hook.audio_events_emitted.len() <= PLAYER_WEATHER_LOG_CAP);
        assert!(hook.damage_log.lock().unwrap().len() <= PLAYER_WEATHER_LOG_CAP);
        assert_eq!(hook.sim.pending_damage_events_len(), 0);
        assert_eq!(hook.sim.pending_audio_events_len(), 0);
        assert!(
            hook.damage_events_total.load(Ordering::Relaxed) > 1000,
            "damage callbacks must have fired continuously over 100k frames"
        );
    }
}
