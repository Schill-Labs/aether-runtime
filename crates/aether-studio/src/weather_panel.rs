//! Native Aether Studio Weather Front Authoring & Live Preview Panel (`// WEATHER HOOK`).
//!
//! Docked inside `WorldVfxPanel` (`WorldVfxSubTab::Weather`, preserving `StudioTab::ALL.len() == 5`).
//! Lets authors create, edit, validate, save, and hot-reload regional weather front JSON definitions
//! and preview Clear / Approach / Inside Storm / Lightning states live in the Studio 3D viewport.

use crate::ui::{PanelId, Rect, UiBuilder};
use aether_core::weather::TimeOfDay;
use aether_core::weather_fronts::{
    FrontDefStore, FrontDefinition, PrecipitationKind, RegionalWeatherSim, WeatherDamageKind,
    WeatherFrontFile,
};
use aether_render::{LightningBoltDesc, PointLight, WeatherFrontGpu, WeatherRenderState};
use glam::Vec3;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Preview mode selected in the Studio Weather panel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WeatherPreviewMode {
    #[default]
    Clear,
    Approach,
    InsideStorm,
}

impl WeatherPreviewMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Approach => "Approach",
            Self::InsideStorm => "Inside",
        }
    }
}

/// Interactive Weather Front Authoring & Live Preview panel state.
pub struct WeatherFrontPanel {
    pub defs: WeatherFrontFile,
    pub backing_path: Option<PathBuf>,
    def_store: Option<FrontDefStore>,
    pub selected_front_idx: usize,
    pub sim: RegionalWeatherSim,
    pub preview_mode: WeatherPreviewMode,
    pub live_preview: bool,
    camera_pos: Vec3,
    hot_reload_accum_s: f32,
    pending_render_state: Option<WeatherRenderState>,
    pub status: String,
}

impl Default for WeatherFrontPanel {
    fn default() -> Self {
        let defs = WeatherFrontFile::neutral_defaults();
        let sim = RegionalWeatherSim::new(2026_0101, defs.clone());
        Self {
            defs,
            backing_path: None,
            def_store: None,
            selected_front_idx: 0,
            sim,
            preview_mode: WeatherPreviewMode::Clear,
            live_preview: true,
            camera_pos: Vec3::ZERO,
            hot_reload_accum_s: 0.0,
            pending_render_state: None,
            status: "Weather fronts ready (select or edit a front and preview live)".to_string(),
        }
    }
}

impl WeatherFrontPanel {
    pub fn set_camera_pos(&mut self, pos: Vec3) {
        self.camera_pos = pos;
    }

    pub fn camera_pos(&self) -> Vec3 {
        self.camera_pos
    }

    /// Per-frame Studio live tick: polls external JSON hot reload and advances the preview
    /// simulation so lightning bolts decay/animate and drifting fronts move in real time.
    pub fn tick_live(&mut self, dt_s: f32) {
        let dt = dt_s.clamp(0.0, 0.25);
        self.hot_reload_accum_s += dt;
        if self.hot_reload_accum_s >= 0.5 {
            self.hot_reload_accum_s = 0.0;
            let _ = self.poll_hot_reload();
        }
        if self.live_preview
            && (self.preview_mode != WeatherPreviewMode::Clear || !self.sim.active_bolts().is_empty())
        {
            let had_bolts = !self.sim.active_bolts().is_empty();
            self.sim.tick(dt);
            let _ = self.sim.take_damage_events();
            let _ = self.sim.sample_listener_audio(dt, self.camera_pos);
            let _ = self.sim.take_audio_events();
            if had_bolts || !self.sim.active_bolts().is_empty() || !self.sim.active_fronts().is_empty() {
                self.refresh_preview(self.camera_pos);
            }
        }
    }

    pub fn load_json_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        let store = FrontDefStore::load(path.as_ref())?;
        self.defs = store.defs().clone();
        self.sim.reload_defs(self.defs.clone())?;
        self.backing_path = Some(path.as_ref().to_path_buf());
        self.def_store = Some(store);
        self.selected_front_idx = self.selected_front_idx.min(self.defs.fronts.len().saturating_sub(1));
        self.status = format!("Loaded {} fronts from JSON", self.defs.fronts.len());
        self.refresh_preview(self.camera_pos);
        Ok(())
    }

    pub fn save_json_file(&mut self, path: impl AsRef<Path>) -> Result<(), String> {
        if let Err(errs) = self.defs.validate() {
            let msg = format!("Validation failed: {}", errs.join("; "));
            self.status = msg.clone();
            return Err(msg);
        }
        let json = serde_json::to_string_pretty(&self.defs)
            .map_err(|e| format!("JSON serialize failed: {e}"))?;
        std::fs::write(path.as_ref(), json + "\n")
            .map_err(|e| format!("failed to write '{}': {e}", path.as_ref().display()))?;
        self.backing_path = Some(path.as_ref().to_path_buf());
        self.def_store = FrontDefStore::load(path.as_ref()).ok();
        self.status = format!("Saved & validated {} fronts", self.defs.fronts.len());
        Ok(())
    }

    pub fn poll_hot_reload(&mut self) -> Result<bool, String> {
        let Some(store) = &mut self.def_store else {
            return Ok(false);
        };
        match store.poll_reload() {
            Ok(true) => {
                self.defs = store.defs().clone();
                self.sim.reload_defs(self.defs.clone())?;
                self.selected_front_idx =
                    self.selected_front_idx.min(self.defs.fronts.len().saturating_sub(1));
                self.status = format!("Hot-reloaded {} fronts", self.defs.fronts.len());
                self.refresh_preview(self.camera_pos);
                Ok(true)
            }
            Ok(false) => Ok(false),
            Err(err) => {
                self.status = format!("Hot-reload rejected (kept prior defs): {err}");
                Err(err)
            }
        }
    }

    pub fn add_new_front(&mut self) -> usize {
        let idx = self.defs.fronts.len() + 1;
        let mut weights = BTreeMap::new();
        if let Some(r) = self.defs.regions.first() {
            weights.insert(r.id.clone(), 0.15);
        }
        self.defs.fronts.push(FrontDefinition {
            id: format!("custom_front_{idx}"),
            kind: "custom".to_string(),
            severity: 2,
            disc_radius_m: 1000.0,
            drift_velocity_mps: [3.0, 0.5],
            wind_speed_mps: 14.0,
            gust_strength_mps: 5.0,
            visibility_m: 65.0,
            duration_s: 300.0,
            lightning_rate_hz: 0.02,
            lightning_color: [0.82, 0.90, 1.0],
            tint: [0.42, 0.48, 0.56],
            approach_sky_tint: [0.28, 0.34, 0.44],
            approach_light_tint: [0.84, 0.80, 0.68],
            cloud_coverage: 0.90,
            cloud_wall_height_m: 200.0,
            precipitation_kind: PrecipitationKind::Rain,
            precipitation_intensity: 0.75,
            temperature_delta_c: -3.0,
            damage_per_second: 0.8,
            damage_kind: WeatherDamageKind::Wind,
            warning_lead_s: 180.0,
            edge_fade_s: 45.0,
            cooldown_s: 240.0,
            is_severe: false,
            region_weights: weights,
        });
        self.selected_front_idx = self.defs.fronts.len() - 1;
        let _ = self.sim.reload_defs(self.defs.clone());
        self.status = format!("Added custom_front_{idx}");
        self.selected_front_idx
    }

    pub fn selected_front(&self) -> Option<&FrontDefinition> {
        self.defs.fronts.get(self.selected_front_idx)
    }

    pub fn selected_front_mut(&mut self) -> Option<&mut FrontDefinition> {
        self.defs.fronts.get_mut(self.selected_front_idx)
    }

    /// Apply current preview mode for the selected front around `cam_pos` and queue a live
    /// [`WeatherRenderState`] for the Studio viewport renderer.
    pub fn set_preview_mode(&mut self, mode: WeatherPreviewMode, cam_pos: Vec3) {
        self.preview_mode = mode;
        let _ = self.sim.reload_defs(self.defs.clone());
        self.sim.clear_fronts();
        let def_id = self.selected_front().map(|f| f.id.clone());
        match mode {
            WeatherPreviewMode::Clear => {
                self.status = "Preview: Clear sky".to_string();
            }
            WeatherPreviewMode::Approach => {
                if let Some(id) = def_id {
                    let rad = self.selected_front().map(|f| f.disc_radius_m).unwrap_or(1000.0);
                    let lead = self.selected_front().map(|f| f.warning_lead_s).unwrap_or(180.0);
                    let _ = self
                        .sim
                        .spawn_front(&id, [cam_pos.x, cam_pos.z - (rad + 1100.0)], true);
                    self.sim.tick((lead * 0.7).clamp(1.0, 240.0));
                    self.status = format!("Preview: Approach '{id}'");
                }
            }
            WeatherPreviewMode::InsideStorm => {
                if let Some(id) = def_id {
                    let _ = self
                        .sim
                        .spawn_front(&id, [cam_pos.x, cam_pos.z - 60.0], false);
                    self.sim.tick(5.0);
                    self.status = format!("Preview: Inside '{id}'");
                }
            }
        }
        self.refresh_preview(cam_pos);
    }

    pub fn trigger_preview_lightning(&mut self, cam_pos: Vec3) {
        let color = self
            .selected_front()
            .map(|f| f.lightning_color)
            .unwrap_or([0.82, 0.90, 1.0]);
        self.sim
            .trigger_lightning_strike([cam_pos.x + 8.0, cam_pos.z - 28.0], 60.0, color);
        self.status = "Preview: Lightning bolt struck".to_string();
        self.refresh_preview(cam_pos);
    }

    pub fn step_preview(&mut self, dt_s: f32, cam_pos: Vec3) {
        self.sim.tick(dt_s);
        if self.live_preview {
            self.refresh_preview(cam_pos);
        }
    }

    pub fn refresh_preview(&mut self, cam_pos: Vec3) {
        let state = self.build_live_render_state(cam_pos);
        self.pending_render_state = Some(state);
    }

    pub fn take_pending_render_state(&mut self) -> Option<WeatherRenderState> {
        self.pending_render_state.take()
    }

    /// Build a [`WeatherRenderState`] from the Studio panel's live `RegionalWeatherSim`.
    pub fn build_live_render_state(&self, cam_pos: Vec3) -> WeatherRenderState {
        let local = self.sim.weather_at(cam_pos);
        let solar = TimeOfDay::default().evaluate(local.cloud_coverage);
        let mut fronts_gpu = Vec::new();
        for f in self.sim.active_fronts() {
            if let Some(def) = self.sim.front_def(&f.def_id) {
                let drift =
                    (f.drift_velocity_mps[0].powi(2) + f.drift_velocity_mps[1].powi(2)).sqrt();
                let edge_fade_m = (drift.max(1.0) * f.edge_fade_s.max(1.0)).max(20.0);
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
        let mut flash_color = [0.84, 0.90, 1.0];
        let mut lightning_light = None;
        for b in self.sim.active_bolts() {
            if b.flash_intensity > sky_flash {
                sky_flash = b.flash_intensity;
                flash_color = b.color;
                lightning_light = Some(PointLight::point(
                    [
                        b.ground_position[0],
                        b.ground_position[1] + 6.0,
                        b.ground_position[2],
                    ],
                    b.color,
                    b.light_intensity,
                    160.0,
                    false,
                ));
            }
            bolts_desc.push(LightningBoltDesc {
                segments: b.segments.clone(),
                color: b.color,
                width_m: 0.35,
                intensity: (b.flash_intensity * 1.4).max(1.0),
            });
        }
        let precip_tint = match local.precipitation_kind {
            PrecipitationKind::CorrosiveRain => [0.68, 0.86, 0.56],
            PrecipitationKind::Snow => [0.94, 0.97, 1.0],
            PrecipitationKind::SandAsh => [0.82, 0.68, 0.48],
            PrecipitationKind::Mist => [0.62, 0.78, 0.72],
            _ => [0.78, 0.86, 0.95],
        };

        WeatherRenderState {
            froxel_enabled: self.live_preview && self.preview_mode != WeatherPreviewMode::Clear,
            time_s: self.sim.world_time_s() as f32,
            dt_s: 1.0 / 60.0,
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
            precipitation_kind: if self.live_preview {
                local.precipitation_kind.to_gpu_id()
            } else {
                0
            },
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

    /// Render the Weather Front Authoring & Live Preview sub-panel UI.
    pub fn render_panel(&mut self, ui: &mut UiBuilder, bounds: Rect, cam_pos: Vec3) -> bool {
        let mut changed = false;
        let pad = 6.0;
        let x0 = bounds.x + pad;
        let mut y = bounds.y;

        // Row 1: Front selector buttons + "+ New"
        let mut bx = x0;
        let front_labels: Vec<String> = self.defs.fronts.iter().map(|f| f.id.clone()).collect();
        for (i, label) in front_labels.iter().enumerate() {
            let bw = 82.0;
            if bx + bw > bounds.right() - 70.0 {
                break;
            }
            let id = format!("wvfx.wth.f{i}");
            if ui.button(
                PanelId::Viewport,
                &id,
                Rect::new(bx, y, bw, 22.0),
                label,
                self.selected_front_idx == i,
            ) {
                self.selected_front_idx = i;
                self.set_preview_mode(self.preview_mode, cam_pos);
                changed = true;
            }
            bx += bw + 4.0;
        }
        if bx + 64.0 <= bounds.right() - pad
            && ui.button(
                PanelId::Viewport,
                "wvfx.wth.add",
                Rect::new(bx, y, 64.0, 22.0),
                "+ Front",
                false,
            )
        {
            self.add_new_front();
            changed = true;
        }

        // Row 2: Live preview controls (Clear / Approach / Inside / Bolt / Step +10s / Validate)
        y += 26.0;
        if y + 22.0 < bounds.bottom() - 20.0 {
            let mut px = x0;
            for mode in [
                WeatherPreviewMode::Clear,
                WeatherPreviewMode::Approach,
                WeatherPreviewMode::InsideStorm,
            ] {
                let bw = 66.0;
                if px + bw > bounds.right() - pad {
                    break;
                }
                let id = format!("wvfx.wth.mode.{}", mode.label());
                if ui.button(
                    PanelId::Viewport,
                    &id,
                    Rect::new(px, y, bw, 22.0),
                    mode.label(),
                    self.preview_mode == mode,
                ) {
                    self.set_preview_mode(mode, cam_pos);
                    changed = true;
                }
                px += bw + 4.0;
            }
            if px + 56.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.bolt",
                    Rect::new(px, y, 56.0, 22.0),
                    "Bolt",
                    false,
                )
            {
                self.trigger_preview_lightning(cam_pos);
                changed = true;
            }
            px += 60.0;
            if px + 60.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.step",
                    Rect::new(px, y, 60.0, 22.0),
                    "+10s",
                    false,
                )
            {
                self.step_preview(10.0, cam_pos);
                changed = true;
            }
            px += 64.0;
            if px + 56.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.val",
                    Rect::new(px, y, 56.0, 22.0),
                    "Check",
                    false,
                )
            {
                match self.defs.validate() {
                    Ok(()) => self.status = format!("Schema OK ({} fronts)", self.defs.fronts.len()),
                    Err(e) => self.status = format!("Invalid: {}", e.join("; ")),
                }
                changed = true;
            }
            px += 60.0;
            if px + 48.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.load",
                    Rect::new(px, y, 48.0, 22.0),
                    "Load",
                    false,
                )
            {
                let p = self
                    .backing_path
                    .clone()
                    .unwrap_or_else(|| PathBuf::from("assets/weather/example_fronts.json"));
                if let Err(err) = self.load_json_file(&p) {
                    self.status = format!("Load failed: {err}");
                }
                changed = true;
            }
            px += 52.0;
            if px + 48.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.save",
                    Rect::new(px, y, 48.0, 22.0),
                    "Save",
                    false,
                )
            {
                // Save next to the loaded file, or to a separate user file (never silently
                // overwriting the shipped `assets/weather/example_fronts.json`).
                let p = self
                    .backing_path
                    .clone()
                    .unwrap_or_else(|| PathBuf::from("assets/weather/custom_fronts.json"));
                if let Err(err) = self.save_json_file(&p) {
                    self.status = format!("Save failed: {err}");
                }
                changed = true;
            }
            px += 52.0;
            if px + 56.0 <= bounds.right() - pad
                && ui.button(
                    PanelId::Viewport,
                    "wvfx.wth.reload",
                    Rect::new(px, y, 56.0, 22.0),
                    "Reload",
                    false,
                )
            {
                match self.poll_hot_reload() {
                    Ok(true) => {}
                    Ok(false) => self.status = "Reload: file unchanged".to_string(),
                    Err(_) => {}
                }
                changed = true;
            }
        }

        // Row 3: Live parameter editing steppers for selected front (vis, wind, radius, precip)
        y += 26.0;
        if y + 22.0 < bounds.bottom() - 20.0 {
            let mut ex = x0;
            let mut edited = false;
            if ex + 50.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.vis_dn", Rect::new(ex, y, 50.0, 22.0), "Vis-", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.visibility_m = (f.visibility_m - 10.0).max(10.0);
                    edited = true;
                }
            }
            ex += 54.0;
            if ex + 50.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.vis_up", Rect::new(ex, y, 50.0, 22.0), "Vis+", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.visibility_m = (f.visibility_m + 10.0).min(1000.0);
                    edited = true;
                }
            }
            ex += 54.0;
            if ex + 52.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.wind_dn", Rect::new(ex, y, 52.0, 22.0), "Wind-", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.wind_speed_mps = (f.wind_speed_mps - 2.0).max(0.0);
                    edited = true;
                }
            }
            ex += 56.0;
            if ex + 52.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.wind_up", Rect::new(ex, y, 52.0, 22.0), "Wind+", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.wind_speed_mps = (f.wind_speed_mps + 2.0).min(45.0);
                    edited = true;
                }
            }
            ex += 56.0;
            if ex + 52.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.rad_dn", Rect::new(ex, y, 52.0, 22.0), "Rad-", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.disc_radius_m = (f.disc_radius_m - 100.0).max(100.0);
                    edited = true;
                }
            }
            ex += 56.0;
            if ex + 52.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.rad_up", Rect::new(ex, y, 52.0, 22.0), "Rad+", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.disc_radius_m = (f.disc_radius_m + 100.0).min(3000.0);
                    edited = true;
                }
            }
            ex += 56.0;
            if ex + 64.0 <= bounds.right() - pad
                && ui.button(PanelId::Viewport, "wvfx.wth.precip", Rect::new(ex, y, 64.0, 22.0), "Precip>", false)
            {
                if let Some(f) = self.selected_front_mut() {
                    f.precipitation_kind = match f.precipitation_kind {
                        PrecipitationKind::None => PrecipitationKind::Rain,
                        PrecipitationKind::Rain => PrecipitationKind::Snow,
                        PrecipitationKind::Snow => PrecipitationKind::SandAsh,
                        PrecipitationKind::SandAsh => PrecipitationKind::Mist,
                        PrecipitationKind::Mist => PrecipitationKind::CorrosiveRain,
                        PrecipitationKind::CorrosiveRain => PrecipitationKind::None,
                    };
                    edited = true;
                }
            }
            if edited {
                let _ = self.sim.reload_defs(self.defs.clone());
                self.refresh_preview(cam_pos);
                changed = true;
            }
        }

        // Compact 2D regional front radar indicator (top-right inside panel bounds).
        let radar_size = 44.0;
        let rx = bounds.right() - pad - radar_size;
        let ry = bounds.y + 26.0;
        if rx > x0 + 220.0 && ry + radar_size < bounds.bottom() - 18.0 {
            ui.draw.push_rect(
                [rx, ry, radar_size, radar_size],
                [0.10, 0.13, 0.18, 0.90],
                [0.28, 0.35, 0.45, 1.0],
                1.0,
                3.0,
            );
            let scale = radar_size / 3200.0;
            let cx = rx + radar_size * 0.5;
            let cy = ry + radar_size * 0.5;
            for f in self.sim.active_fronts() {
                let fx = cx + (f.center_xz[0] - cam_pos.x) * scale;
                let fy = cy + (f.center_xz[1] - cam_pos.z) * scale;
                let sz = (f.radius_m * scale * 0.6).clamp(5.0, radar_size * 0.7);
                let col = self
                    .sim
                    .front_def(&f.def_id)
                    .map(|d| [d.tint[0], d.tint[1], d.tint[2], 0.75])
                    .unwrap_or([0.4, 0.6, 0.9, 0.75]);
                ui.draw.push_rect(
                    [(fx - sz * 0.5).clamp(rx, rx + radar_size - sz), (fy - sz * 0.5).clamp(ry, ry + radar_size - sz), sz, sz],
                    col,
                    [0.0; 4],
                    0.0,
                    sz * 0.5,
                );
            }
            ui.draw.push_rect([cx - 2.0, cy - 2.0, 4.0, 4.0], [1.0, 0.92, 0.2, 1.0], [0.0; 4], 0.0, 2.0);
        }

        if let Some(f) = self.selected_front() {
            let lw = self.sim.weather_at(cam_pos);
            let telemetry = format!(
                "{} | vis={:.0}m rad={:.0}m wind={:.1}m/s | live vis={:.0}m wet={:.0}% app={:.0}%",
                f.id,
                f.visibility_m,
                f.disc_radius_m,
                f.wind_speed_mps,
                lw.visibility_m,
                lw.wetness * 100.0,
                lw.approach_factor * 100.0
            );
            let y_tel = y + radar_size + 6.0;
            if y_tel + 16.0 <= bounds.bottom() {
                ui.label(bounds.x + pad, y_tel, ui.palette.text_muted, &telemetry);
            }
        }

        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weather_panel_authors_validates_saves_reloads_and_previews_live() {
        let mut panel = WeatherFrontPanel::default();
        assert!(panel.defs.fronts.len() >= 5);

        // Author a new front and edit its parameters.
        let new_idx = panel.add_new_front();
        panel.selected_front_idx = new_idx;
        panel.selected_front_mut().unwrap().visibility_m = 45.0;
        panel.selected_front_mut().unwrap().wind_speed_mps = 19.0;
        assert!(panel.defs.validate().is_ok());

        // Save to temp JSON and hot-reload after external edit.
        let tmp = std::env::temp_dir().join("aether_studio_weather_panel_test.json");
        panel.save_json_file(&tmp).expect("save valid fronts JSON");
        let raw = std::fs::read_to_string(&tmp).unwrap();
        std::fs::write(&tmp, raw.replace("45.0", "52.0")).unwrap();
        assert!(panel.poll_hot_reload().expect("hot reload edited JSON"));
        assert!((panel.selected_front().unwrap().visibility_m - 52.0).abs() < 1.0e-3);
        let _ = std::fs::remove_file(&tmp);

        // Preview Clear -> Approach -> InsideStorm -> Lightning and verify live WeatherRenderState.
        panel.set_preview_mode(WeatherPreviewMode::Clear, Vec3::ZERO);
        let s_clear = panel.take_pending_render_state().expect("clear state");
        assert!(!s_clear.froxel_enabled);
        assert!(s_clear.fronts.is_empty());

        panel.set_preview_mode(WeatherPreviewMode::Approach, Vec3::ZERO);
        let s_app = panel.take_pending_render_state().expect("approach state");
        assert!(s_app.froxel_enabled);
        assert!(s_app.approach_factor > 0.1);
        assert_eq!(s_app.fronts.len(), 1);

        // Preview from a non-origin viewport camera and verify live tick animates & expires bolts.
        let cam = Vec3::new(120.0, 5.0, -340.0);
        panel.set_camera_pos(cam);
        panel.set_preview_mode(WeatherPreviewMode::InsideStorm, cam);
        let s_in = panel.take_pending_render_state().expect("inside state");
        assert!(s_in.froxel_enabled);
        assert!(s_in.precipitation_intensity > 0.5);
        assert!((s_in.fronts[0].center_radius_vis[0] - cam.x).abs() < 15.0);

        panel.trigger_preview_lightning(cam);
        let s_bolt = panel.take_pending_render_state().expect("bolt state");
        assert_eq!(s_bolt.lightning_bolts.len(), 1);
        assert!(s_bolt.lightning_light.is_some());

        // Live per-frame tick advances simulation and decays/expires the bolt.
        let t_before = panel.sim.world_time_s();
        for _ in 0..40 {
            panel.tick_live(1.0 / 60.0);
        }
        assert!(panel.sim.world_time_s() > t_before + 0.5);
        assert!(panel.sim.active_bolts().is_empty(), "live tick must animate and expire bolts");
        assert!(panel.take_pending_render_state().is_some(), "live tick must refresh viewport state");
    }
}
