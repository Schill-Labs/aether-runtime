//! Self-contained player UI, input, and spatial audio integration layer (`PlayerSystems`) plus
//! the built-in `--prove-ui` proving test scene and benchmark suite.
//!
//! Designed so `aether-player/src/main.rs` integrates through small, clearly marked hooks
//! (input before tick, camera look orientation, audio after tick, UI after 3D pass) without
//! modifying `scene_runtime.rs`.

use crate::cli::BackendChoice;
use crate::scene_runtime::RuntimeState;
use aether_core::audio::SfxPreset;
use aether_core::game_audio::{
    compute_occlusion_batch, goertzel_amplitude, linear_to_db, synth_music_stem,
    AcousticReverbZone, AudioBusId, GameAudioRuntime, MusicTrack, PlaySoundRequest,
};
use aether_core::game_input::{
    monotonic_now_ns, ActiveInputDevice, GameInputSystem, GamepadBtn, GamepadState,
    InputSettingsFile, InputSourceKind, KeyCode, MouseBtn, RawInputEvent,
};
use aether_core::physics::{Collider, PhysicsWorld, RigidBody};
use aether_core::ui_font::{FontStack, GlyphAtlas, TextAlign};
use aether_core::ui_runtime::{
    rasterize_draw_list_software, DragPayload, UiDrawList, UiRuntime, UiTheme,
};
use aether_core::ui_widgets::{
    build_data_driven_hud_screen, emit_hud_overlay, emit_inventory_screen, emit_map_widget,
    emit_radial_wheel, emit_settings_screen, CraftingWidgetState, HudState, InventoryWidgetState,
    MapWidgetState, RadialWheelState, RebindRowView, SettingsWidgetState,
};
use aether_core::world_doc::{LightDef, LightKind, MeshRef, UnifiedScene};
use aether_core::{AudioDeviceConfig, AudioOutputDevice};
use aether_render::{
    encode_rgba_png, preferred_instance_descriptor, DiagnosticMode, RenderCameraDef, Renderer,
    UiRenderPass,
};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActiveOverlayScreen {
    #[default]
    HudOnly,
    Inventory,
    Crafting,
    Map,
    Settings,
    RadialWheel,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PlayerFrameInput {
    pub move_forward: f32,
    pub move_right: f32,
    pub move_up: f32,
    pub sprint: bool,
    pub jump: bool,
    pub menu_open: bool,
    pub should_quit: bool,
}

pub struct PlayerSystems {
    pub fonts: FontStack,
    pub atlas: GlyphAtlas,
    pub ui: UiRuntime,
    pub ui_pass: Option<UiRenderPass>,
    pub hud: HudState,
    pub inventory: InventoryWidgetState,
    pub crafting: CraftingWidgetState,
    pub map: MapWidgetState,
    pub settings_ui: SettingsWidgetState,
    pub radial: RadialWheelState,
    pub active_screen: ActiveOverlayScreen,
    pub input: GameInputSystem,
    pub audio: Arc<Mutex<GameAudioRuntime>>,
    _audio_device: Option<AudioOutputDevice>,
    pub settings_path: PathBuf,
    pub should_quit: bool,
    pub dpi_scale: f32,
    pub camera_yaw: f32,
    pub camera_pitch: f32,
    pub cursor_pos: [f32; 2],
    pub viewport_size: (u32, u32),
    pub focused_rebind_idx: usize,
    last_frame_earliest_event_ns: Option<u64>,
}

impl PlayerSystems {
    pub fn new(settings_path: PathBuf, open_live_audio_device: bool) -> Self {
        let audio = Arc::new(Mutex::new(GameAudioRuntime::new(48_000)));
        Self::new_shared(settings_path, audio, open_live_audio_device)
    }

    /// Build the player systems around an audio runtime shared with the scene runtime, so the
    /// whole player has one mixer and (when `open_live_audio_device`) one output device.
    pub fn new_shared(
        settings_path: PathBuf,
        audio: Arc<Mutex<GameAudioRuntime>>,
        open_live_audio_device: bool,
    ) -> Self {
        let mut input = GameInputSystem::default();
        if settings_path.exists() {
            if let Ok(saved) = InputSettingsFile::load_from_path(&settings_path) {
                input.apply_settings(saved);
            }
        }

        // The mixer itself runs lock-free on the device thread; the runtime lock only guards the
        // game-thread queues, so the audio callback never waits on it.
        let audio_device = if open_live_audio_device {
            audio.lock().ok().and_then(|mut rt| rt.attach_device(AudioDeviceConfig::default()).ok())
        } else {
            None
        };

        let mut sys = Self {
            fonts: FontStack::with_system_defaults(),
            atlas: GlyphAtlas::default(),
            ui: UiRuntime::new(build_data_driven_hud_screen()),
            ui_pass: None,
            hud: HudState::default(),
            inventory: InventoryWidgetState::demo(),
            crafting: CraftingWidgetState::demo(),
            map: MapWidgetState::demo(),
            settings_ui: SettingsWidgetState::default(),
            radial: RadialWheelState::default(),
            active_screen: ActiveOverlayScreen::HudOnly,
            input,
            audio,
            _audio_device: audio_device,
            settings_path,
            should_quit: false,
            dpi_scale: 1.0,
            camera_yaw: 0.0,
            camera_pitch: 0.0,
            cursor_pos: [640.0, 360.0],
            viewport_size: (1280, 720),
            focused_rebind_idx: 0,
            last_frame_earliest_event_ns: None,
        };
        sys.sync_settings_ui_from_input();
        sys
    }

    /// Default per-user settings path under the OS user config directory (never the working dir).
    pub fn default_user_settings_path() -> PathBuf {
        #[cfg(windows)]
        if let Ok(appdata) = std::env::var("APPDATA") {
            if !appdata.trim().is_empty() {
                return PathBuf::from(appdata)
                    .join("AetherEngine")
                    .join("input_settings.json");
            }
        }
        #[cfg(not(windows))]
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg)
                    .join("aether-engine")
                    .join("input_settings.json");
            }
        }
        #[cfg(not(windows))]
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".config")
                    .join("aether-engine")
                    .join("input_settings.json");
            }
        }
        std::env::temp_dir()
            .join("AetherEngine")
            .join("input_settings.json")
    }

    /// Start the scene's audio emitters on the shared `GameAudioRuntime` (wall occlusion, reverb
    /// zones, imported pak clips). Emitters whose clip is not loaded are reported, not faked.
    pub fn attach_scene_exclusive(&mut self, scene: &UnifiedScene) {
        if let Ok(mut eng) = self.audio.lock() {
            eng.sync_scene_emitters(scene);
        }
    }

    /// Initialize `camera_yaw` and `camera_pitch` from an existing camera look vector so the first
    /// mouse-look frame continues smoothly from the scene's initial camera orientation.
    pub fn sync_camera_angles_from(&mut self, cam: RenderCameraDef) {
        let eye = Vec3::from_array(cam.eye);
        let target = Vec3::from_array(cam.target);
        let dir = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
        self.camera_yaw = dir.x.atan2(-dir.z);
        self.camera_pitch = dir.y.clamp(-0.999, 0.999).asin().clamp(-1.45, 1.45);
    }

    /// Compute the oriented camera from `base_cam.eye` using `camera_yaw` and `camera_pitch`.
    #[cfg(test)]
    pub fn oriented_camera(&self, mut base_cam: RenderCameraDef) -> RenderCameraDef {
        let eye = Vec3::from_array(base_cam.eye);
        let cp = self.camera_pitch.cos();
        let fwd = Vec3::new(
            self.camera_yaw.sin() * cp,
            self.camera_pitch.sin(),
            -self.camera_yaw.cos() * cp,
        )
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
        let dist = (Vec3::from_array(base_cam.target) - eye)
            .length()
            .clamp(1.0, 100.0);
        base_cam.target = (eye + fwd * dist).to_array();
        base_cam
    }

    pub fn sync_settings_ui_from_input(&mut self) {
        self.settings_ui.mouse_sensitivity = self.input.settings.mouse_sensitivity;
        self.settings_ui.invert_y = self.input.settings.invert_y;
        let rows = [
            ("on_foot", "interact", "Interact / Pick Up"),
            ("on_foot", "jump", "Jump / Vault"),
            ("on_foot", "reload", "Reload"),
            ("on_foot", "sprint", "Sprint"),
            ("on_foot", "inventory_toggle", "Inventory Hub"),
        ];
        self.settings_ui.rebind_rows = rows
            .iter()
            .map(|&(ctx, act, display)| {
                let kbm = self
                    .input
                    .map
                    .contexts
                    .iter()
                    .find(|c| c.name == ctx)
                    .and_then(|c| {
                        c.bindings
                            .iter()
                            .find(|b| b.action == act && !b.source.is_gamepad())
                    })
                    .map(|b| b.source.display_label(ActiveInputDevice::KeyboardMouse))
                    .unwrap_or_else(|| "Unbound".to_string());
                let gp = self
                    .input
                    .map
                    .contexts
                    .iter()
                    .find(|c| c.name == ctx)
                    .and_then(|c| {
                        c.bindings
                            .iter()
                            .find(|b| b.action == act && b.source.is_gamepad())
                    })
                    .map(|b| b.source.display_label(ActiveInputDevice::GamepadXbox))
                    .unwrap_or_else(|| "Unbound".to_string());
                RebindRowView {
                    context: ctx.to_string(),
                    action: act.to_string(),
                    display_name: display.to_string(),
                    kbm_binding: kbm,
                    gamepad_binding: gp,
                }
            })
            .collect();
        self.hud.interact_glyph = self.input.glyph_for_action("on_foot", "interact").label;
    }

    pub fn set_active_screen(&mut self, screen: ActiveOverlayScreen) {
        let was_menu = self.active_screen != ActiveOverlayScreen::HudOnly;
        let is_menu = screen != ActiveOverlayScreen::HudOnly;
        self.active_screen = screen;
        if !is_menu {
            self.ui.active_drag = None;
            self.settings_ui.listening_for_rebind = None;
        }
        if is_menu && !was_menu {
            self.input.push_context("menu");
        } else if !is_menu && was_menu {
            self.input.pop_context();
        }
    }

    fn handle_menu_click(&mut self, x: f32, y: f32, button: MouseBtn, down: bool) {
        match self.active_screen {
            ActiveOverlayScreen::Settings => {
                if button != MouseBtn::Left || !down {
                    return;
                }
                if let Some(hit_id) = self.ui.hit_test(x, y).map(|n| n.id.clone()) {
                    if let Some(tab_str) = hit_id.strip_prefix("settings_tab_") {
                        if let Ok(idx) = tab_str.parse::<usize>() {
                            if idx < self.settings_ui.tabs.len() {
                                self.settings_ui.active_tab = idx;
                            }
                        }
                    } else if let Some(action) = hit_id.strip_prefix("rebind_kbm_") {
                        self.settings_ui.listening_for_rebind = Some((action.to_string(), false));
                        self.settings_ui.status_banner =
                            format!("Press a key to rebind '{action}' (Esc to cancel)");
                    } else if let Some(action) = hit_id.strip_prefix("rebind_gp_") {
                        self.settings_ui.listening_for_rebind = Some((action.to_string(), true));
                        self.settings_ui.status_banner =
                            format!("Press a gamepad button to rebind '{action}' (Esc to cancel)");
                    } else if hit_id == "settings_toggle_invert_y" {
                        self.input.settings.invert_y = !self.input.settings.invert_y;
                        self.sync_settings_ui_from_input();
                        match self.input.settings.save_atomic(&self.settings_path) {
                            Ok(()) => {
                                self.settings_ui.status_banner = format!(
                                    "Invert Y set to {} (saved)",
                                    if self.input.settings.invert_y { "ON" } else { "OFF" }
                                );
                            }
                            Err(e) => {
                                self.settings_ui.status_banner = format!("Invert Y toggled (save failed: {e})");
                            }
                        }
                    }
                }
            }
            ActiveOverlayScreen::Inventory => {
                if button == MouseBtn::Left {
                    if down {
                        if let Some(hit_id) = self.ui.hit_test(x, y).map(|n| n.id.clone()) {
                            if let Some(item_id) = hit_id.strip_prefix("inv_item_") {
                                if let Some(it) = self.inventory.items.iter().find(|i| i.id == item_id) {
                                    self.inventory.selected_item_id = Some(it.id.clone());
                                    self.ui.begin_drag(
                                        DragPayload {
                                            source_id: hit_id,
                                            item_id: it.id.clone(),
                                            label: it.name.clone(),
                                            size_cells: it.size_cells,
                                        },
                                        x,
                                        y,
                                    );
                                }
                            }
                        }
                    } else if let Some(drop_ev) = self.ui.end_drag(x, y) {
                        if let Some(rest) = drop_ev.target_id.strip_prefix("inv_slot_") {
                            let mut parts = rest.split('_');
                            if let (Some(cs), Some(rs)) = (parts.next(), parts.next()) {
                                if let (Ok(c), Ok(r)) = (cs.parse::<u32>(), rs.parse::<u32>()) {
                                    if let Err(err) = self.inventory.move_item(&drop_ev.payload.item_id, [c, r]) {
                                        self.inventory.last_action_log = err;
                                    }
                                }
                            }
                        }
                    }
                } else if button == MouseBtn::Right && down {
                    if let Some(hit_id) = self.ui.hit_test(x, y).map(|n| n.id.clone()) {
                        if let Some(item_id) = hit_id.strip_prefix("inv_item_") {
                            // Split stack into the first available cell
                            let item_size = self
                                .inventory
                                .items
                                .iter()
                                .find(|i| i.id == item_id)
                                .map(|i| i.size_cells);
                            if let Some(sz) = item_size {
                                'find_slot: for r in 0..self.inventory.rows {
                                    for c in 0..self.inventory.cols {
                                        if self.inventory.can_place(None, [c, r], sz) {
                                            if let Err(err) = self.inventory.split_stack(item_id, [c, r]) {
                                                self.inventory.last_action_log = err;
                                            }
                                            break 'find_slot;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn handle_settings_key_nav(&mut self, key: KeyCode) -> bool {
        if self.active_screen != ActiveOverlayScreen::Settings || self.settings_ui.rebind_rows.is_empty() {
            return false;
        }
        let n = self.settings_ui.rebind_rows.len();
        match key {
            KeyCode::Up => {
                self.focused_rebind_idx = if self.focused_rebind_idx == 0 { n - 1 } else { self.focused_rebind_idx - 1 };
                let act = &self.settings_ui.rebind_rows[self.focused_rebind_idx].action;
                self.ui.focused_id = Some(format!("rebind_kbm_{act}"));
                true
            }
            KeyCode::Down => {
                self.focused_rebind_idx = (self.focused_rebind_idx + 1) % n;
                let act = &self.settings_ui.rebind_rows[self.focused_rebind_idx].action;
                self.ui.focused_id = Some(format!("rebind_kbm_{act}"));
                true
            }
            KeyCode::Enter => {
                let act = self.settings_ui.rebind_rows[self.focused_rebind_idx % n].action.clone();
                self.settings_ui.listening_for_rebind = Some((act.clone(), false));
                self.settings_ui.status_banner = format!("Press a key to rebind '{act}' (Esc to cancel)");
                true
            }
            KeyCode::Space => {
                let act = self.settings_ui.rebind_rows[self.focused_rebind_idx % n].action.clone();
                self.settings_ui.listening_for_rebind = Some((act.clone(), true));
                self.settings_ui.status_banner = format!("Press a gamepad button to rebind '{act}' (Esc to cancel)");
                true
            }
            _ => false,
        }
    }

    /// Hook 1 (before simulation tick): ingest raw events + poll gamepads, handle live menu
    /// interaction, and resolve actions/axes.
    pub fn poll_input_before_tick(
        &mut self,
        dt: f32,
        raw_events: &[RawInputEvent],
    ) -> PlayerFrameInput {
        self.last_frame_earliest_event_ns = None;

        for &ev in raw_events {
            let ts = ev.timestamp_ns();
            if ts > 0 {
                self.last_frame_earliest_event_ns = Some(match self.last_frame_earliest_event_ns {
                    Some(prev) => prev.min(ts),
                    None => ts,
                });
            }

            if matches!(ev, RawInputEvent::FocusLost { .. }) {
                self.ui.active_drag = None;
                self.input.feed_event(ev);
                continue;
            }

            // If settings is listening for a live rebind, capture the first digital key/button!
            if let Some((action, want_gp)) = self.settings_ui.listening_for_rebind.clone() {
                if let RawInputEvent::Key { key: KeyCode::Escape, down: true, .. } = ev {
                    self.settings_ui.listening_for_rebind = None;
                    self.settings_ui.status_banner = "Rebind cancelled".to_string();
                    continue;
                }
                let captured = match ev {
                    RawInputEvent::Key { key, down: true, .. } if !want_gp => {
                        Some(InputSourceKind::Key(key))
                    }
                    RawInputEvent::Gamepad(gp, _) if want_gp && gp.buttons_mask != 0 => {
                        first_pressed_gamepad_button(gp).map(InputSourceKind::GamepadButton)
                    }
                    _ => None,
                };
                if let Some(src) = captured {
                    match self.input.rebind("on_foot", &action, want_gp, src, true) {
                        Ok(res) if res.applied => {
                            let lbl = src.display_label(if want_gp {
                                ActiveInputDevice::GamepadXbox
                            } else {
                                ActiveInputDevice::KeyboardMouse
                            });
                            match self.input.settings.save_atomic(&self.settings_path) {
                                Ok(()) => {
                                    self.settings_ui.status_banner =
                                        format!("Saved: {action} -> [{lbl}]");
                                }
                                Err(err) => {
                                    self.settings_ui.status_banner =
                                        format!("Rebound {action} -> [{lbl}] (save failed: {err})");
                                }
                            }
                        }
                        Ok(_) => {
                            self.settings_ui.status_banner =
                                format!("Rebind blocked by conflict for '{action}'");
                        }
                        Err(err) => {
                            self.settings_ui.status_banner = format!("Rebind error: {err}");
                        }
                    }
                    self.settings_ui.listening_for_rebind = None;
                    self.sync_settings_ui_from_input();
                    continue;
                }
            }

            // Route cursor & menu clicks when an overlay screen is open
            match ev {
                RawInputEvent::MouseMove { x, y, .. } => {
                    self.cursor_pos = [x, y];
                    if self.active_screen != ActiveOverlayScreen::HudOnly {
                        self.ui.update_pointer(x, y);
                        self.ui.update_drag(x, y);
                    }
                }
                RawInputEvent::MouseButton { button, down, .. }
                    if self.active_screen != ActiveOverlayScreen::HudOnly =>
                {
                    let [cx, cy] = self.cursor_pos;
                    self.handle_menu_click(cx, cy, button, down);
                }
                RawInputEvent::Key { key, down: true, .. }
                    if self.active_screen == ActiveOverlayScreen::Settings
                        && self.handle_settings_key_nav(key) =>
                {
                    continue;
                }
                _ => {}
            }

            self.input.feed_event(ev);
        }

        #[cfg(windows)]
        if let Some(gp) = win32_input::poll_xinput_gamepad() {
            let ts = monotonic_now_ns();
            if let Some((action, true)) = self.settings_ui.listening_for_rebind.clone() {
                if let Some(btn) = first_pressed_gamepad_button(gp) {
                    let src = InputSourceKind::GamepadButton(btn);
                    if let Ok(res) = self.input.rebind("on_foot", &action, true, src, true) {
                        if res.applied {
                            let lbl = src.display_label(ActiveInputDevice::GamepadXbox);
                            match self.input.settings.save_atomic(&self.settings_path) {
                                Ok(()) => {
                                    self.settings_ui.status_banner =
                                        format!("Saved: {action} -> [{lbl}]");
                                }
                                Err(err) => {
                                    self.settings_ui.status_banner =
                                        format!("Rebound {action} -> [{lbl}] (save failed: {err})");
                                }
                            }
                        }
                    }
                    self.settings_ui.listening_for_rebind = None;
                    self.sync_settings_ui_from_input();
                }
            } else {
                self.input.feed_event(RawInputEvent::Gamepad(gp, ts));
            }
        }

        let (events, axes) = self.input.step(dt);
        let is_ads = axes.get("aim").copied().unwrap_or(0.0) > 0.2;
        let mouse_look = self.input.consume_mouse_look(is_ads);

        let mut jump = false;
        for ev in &events {
            match ev.action.as_str() {
                "pause" | "ui_cancel" => {
                    if self.active_screen == ActiveOverlayScreen::HudOnly {
                        self.set_active_screen(ActiveOverlayScreen::Settings);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    }
                }
                "inventory_toggle" => {
                    if self.active_screen == ActiveOverlayScreen::Inventory {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::Inventory);
                    }
                }
                "map_toggle" => {
                    if self.active_screen == ActiveOverlayScreen::Map {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::Map);
                    }
                }
                "settings_toggle" => {
                    if self.active_screen == ActiveOverlayScreen::Settings {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::Settings);
                    }
                }
                "build_toggle" => {
                    if self.active_screen == ActiveOverlayScreen::Crafting {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::Crafting);
                    }
                }
                "quick_wheel" => {
                    if self.active_screen == ActiveOverlayScreen::RadialWheel {
                        self.set_active_screen(ActiveOverlayScreen::HudOnly);
                    } else {
                        self.set_active_screen(ActiveOverlayScreen::RadialWheel);
                    }
                }
                "jump" => jump = true,
                "reload" => {
                    self.hud.ammo_mag = self.hud.ammo_mag_cap;
                    self.hud.fade.on_reload();
                }
                "interact" => {
                    if let Ok(mut eng) = self.audio.lock() {
                        let pos = eng.listener.position;
                        let sr = eng.sample_rate;
                        eng.play_sound_at(PlaySoundRequest::spatial_preset(
                            "ui_interact",
                            SfxPreset::Chime,
                            pos,
                            AudioBusId::Ui,
                            sr,
                        ));
                    }
                }
                _ => {}
            }
        }

        let menu_open = self.active_screen != ActiveOverlayScreen::HudOnly;
        let look_yaw_delta = if menu_open {
            0.0
        } else {
            mouse_look[0] * 0.0025 + axes.get("look_x").copied().unwrap_or(0.0) * 2.2 * dt
        };
        let look_pitch_delta = if menu_open {
            0.0
        } else {
            -mouse_look[1] * 0.0025 + axes.get("look_y").copied().unwrap_or(0.0) * 1.8 * dt
        };
        self.camera_yaw += look_yaw_delta;
        self.camera_pitch = (self.camera_pitch + look_pitch_delta).clamp(-1.45, 1.45);

        PlayerFrameInput {
            move_forward: if menu_open { 0.0 } else { axes.get("move_y").copied().unwrap_or(0.0) },
            move_right: if menu_open { 0.0 } else { axes.get("move_x").copied().unwrap_or(0.0) },
            move_up: 0.0,
            sprint: axes.get("sprint").copied().unwrap_or(0.0) > 0.5,
            jump,
            menu_open,
            should_quit: self.should_quit,
        }
    }

    /// Record end-to-end latency from the earliest OS/raw event timestamp in this frame to the
    /// point where camera, simulation, and UI frame effects have taken effect.
    pub fn mark_frame_effects_applied(&mut self) {
        if let Some(ts) = self.last_frame_earliest_event_ns.take() {
            self.input.record_effect_latency_ns(ts, monotonic_now_ns());
        }
    }

    /// Hook 2 (after simulation tick): sync audio listener & trace occlusion against physics
    /// WITHOUT holding the audio mutex during raycasts.
    pub fn tick_audio_after_tick<W: aether_core::game_audio::OcclusionWorld + ?Sized>(&mut self, cam: RenderCameraDef, physics: &W, dt: f32) {
        let eye = Vec3::from_array(cam.eye);
        let target = Vec3::from_array(cam.target);
        let fwd = (target - eye).try_normalize().unwrap_or(Vec3::NEG_Z);
        let right = fwd.cross(Vec3::Y).try_normalize().unwrap_or(Vec3::X);

        self.hud.bearing_deg = fwd.x.atan2(-fwd.z).to_degrees().rem_euclid(360.0);
        self.hud.interact_glyph = self.input.glyph_for_action("on_foot", "interact").label;
        self.hud.tick(dt);
        self.crafting.tick(dt);

        // 1. Briefly lock to update listener & snapshot spatial voice positions.
        let snapshot = if let Ok(mut eng) = self.audio.lock() {
            eng.listener.position = eye.to_array();
            eng.listener.forward = fwd.to_array();
            eng.listener.right = right.to_array();
            eng.tick(dt);
            for e in eng.take_errors() {
                eprintln!("[aether-audio] {e}");
            }
            Some(eng.collect_occlusion_queries())
        } else {
            None
        };

        // 2. Run physics raycasts completely outside the audio mutex!
        if let Some(batch) = snapshot {
            if batch.listener_pos.is_finite() {
                let results = compute_occlusion_batch(
                    batch.listener_pos,
                    &batch.queries,
                    physics,
                    &batch.body_wall_loss_db,
                    batch.default_wall_loss_db,
                );
                // 3. Briefly lock again to apply occlusion results.
                if let Ok(mut eng) = self.audio.lock() {
                    eng.apply_occlusion_results(&results, dt);
                }
            }
        }
    }

    /// Build the current frame's UI draw list for `(width, height)`.
    pub fn build_draw_list(&mut self, width: u32, height: u32) -> UiDrawList {
        self.viewport_size = (width, height);
        let mut dl = UiDrawList::default();
        let theme = self.ui.screen.theme.clone();
        let (w, h, dpi) = (width as f32, height as f32, self.dpi_scale);

        if matches!(
            self.active_screen,
            ActiveOverlayScreen::HudOnly | ActiveOverlayScreen::RadialWheel
        ) {
            emit_hud_overlay(
                &self.hud,
                &theme,
                w,
                h,
                dpi,
                &self.fonts,
                &mut self.atlas,
                &mut dl,
            );
        }
        match self.active_screen {
            ActiveOverlayScreen::HudOnly => {}
            ActiveOverlayScreen::Inventory => {
                self.ui.resolved.clear();
                self.ui.rects_by_id.clear();
                emit_inventory_screen(
                    &self.inventory,
                    &mut self.ui,
                    &theme,
                    w,
                    h,
                    dpi,
                    &self.fonts,
                    &mut self.atlas,
                    &mut dl,
                );
                // Render drag ghost when dragging an inventory item
                if let Some(drag) = &self.ui.active_drag {
                    let scale = (h / 1080.0) * dpi.max(0.5);
                    let gw = 110.0 * scale;
                    let gh = 42.0 * scale;
                    let gx = self.ui.drag_cursor[0] - gw * 0.5;
                    let gy = self.ui.drag_cursor[1] - gh * 0.5;
                    dl.push_rect(
                        [gx, gy, gw, gh],
                        [0.16, 0.22, 0.28, 0.90],
                        theme.map_color(theme.accent_warning),
                        1.5 * scale,
                        4.0 * scale,
                    );
                    dl.push_text(
                        &self.fonts,
                        &mut self.atlas,
                        gx + 8.0 * scale,
                        gy + 12.0 * scale,
                        13.0 * scale,
                        theme.text_primary,
                        &drag.label,
                        Some(gw - 16.0 * scale),
                        Some(1),
                        TextAlign::Center,
                    );
                }
            }
            ActiveOverlayScreen::Settings => {
                self.ui.resolved.clear();
                self.ui.rects_by_id.clear();
                emit_settings_screen(
                    &self.settings_ui,
                    &mut self.ui,
                    &theme,
                    w,
                    h,
                    dpi,
                    &self.fonts,
                    &mut self.atlas,
                    &mut dl,
                );
            }
            ActiveOverlayScreen::Map => {
                let scale = (h / 1080.0) * dpi;
                let mw = w * 0.56;
                let mh = h * 0.72;
                emit_map_widget(
                    &self.map,
                    &theme,
                    [(w - mw) * 0.5, (h - mh) * 0.5, mw, mh],
                    scale,
                    &self.fonts,
                    &mut self.atlas,
                    &mut dl,
                );
            }
            ActiveOverlayScreen::RadialWheel => {
                let scale = (h / 1080.0) * dpi;
                emit_radial_wheel(
                    &self.radial,
                    &theme,
                    [w * 0.5, h * 0.5],
                    160.0,
                    scale,
                    &self.fonts,
                    &mut self.atlas,
                    &mut dl,
                );
            }
            ActiveOverlayScreen::Crafting => {
                emit_crafting_overlay(
                    &self.crafting,
                    &theme,
                    [w * 0.12, h * 0.12, w * 0.76, h * 0.74],
                    (h / 1080.0) * dpi,
                    &self.fonts,
                    &mut self.atlas,
                    &mut dl,
                );
            }
        }

        // Draw visible software/SDF pointer cursor whenever a menu overlay is active
        if self.active_screen != ActiveOverlayScreen::HudOnly {
            let scale = (h / 1080.0) * dpi.max(0.5);
            let [cx, cy] = self.cursor_pos;
            dl.push_rect(
                [cx - 2.0 * scale, cy - 2.0 * scale, 14.0 * scale, 14.0 * scale],
                [0.96, 0.98, 1.0, 0.95],
                [0.05, 0.06, 0.08, 0.95],
                1.8 * scale,
                7.0 * scale,
            );
            dl.push_rect(
                [cx + 3.0 * scale, cy + 3.0 * scale, 4.0 * scale, 4.0 * scale],
                theme.map_color(theme.accent_primary),
                [0.0; 4],
                0.0,
                2.0 * scale,
            );
        }

        dl
    }

    /// Hook 3 (after 3D render pass): draw UI directly onto the swapchain view before present.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_ui_after_3d(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) {
        let dl = self.build_draw_list(width, height);
        let pass = self
            .ui_pass
            .get_or_insert_with(|| UiRenderPass::new(device, queue));
        let _ = pass.render_to_view(
            device,
            queue,
            view,
            format,
            width,
            height,
            self.dpi_scale,
            None,
            &self.atlas,
            &dl,
        );
    }
}

fn first_pressed_gamepad_button(gp: GamepadState) -> Option<GamepadBtn> {
    let all = [
        GamepadBtn::South, GamepadBtn::East, GamepadBtn::West, GamepadBtn::North,
        GamepadBtn::LB, GamepadBtn::RB, GamepadBtn::L3, GamepadBtn::R3,
        GamepadBtn::Start, GamepadBtn::Select,
        GamepadBtn::DpadUp, GamepadBtn::DpadDown, GamepadBtn::DpadLeft, GamepadBtn::DpadRight,
    ];
    all.into_iter().find(|&b| gp.is_button_down(b))
}

#[allow(clippy::too_many_arguments)]
fn emit_crafting_overlay(
    craft: &CraftingWidgetState,
    theme: &UiTheme,
    rect: [f32; 4],
    scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let [x, y, w, h] = rect;
    out.push_rect(rect, theme.panel_bg, theme.panel_border, 1.5 * scale, 4.0 * scale);
    out.push_text(
        fonts,
        atlas,
        x + 16.0 * scale,
        y + 12.0 * scale,
        18.0 * scale,
        theme.text_primary,
        &format!("CRAFTING  |  CATEGORY: {}  |  QUEUE: {}/{}", craft.active_category, craft.queue.len(), craft.max_queue),
        Some(w - 32.0 * scale),
        Some(1),
        TextAlign::Left,
    );

    let list = craft.filtered_recipes();
    let row_h = 44.0 * scale;
    for (i, r) in list.iter().take(4).enumerate() {
        let ry = y + 48.0 * scale + i as f32 * (row_h + 8.0 * scale);
        let ok = craft.can_craft(r);
        let bcol = if ok { theme.accent_positive } else { theme.panel_border };
        out.push_rect([x + 16.0 * scale, ry, w * 0.52, row_h], [0.10, 0.12, 0.15, 0.90], theme.map_color(bcol), 1.2 * scale, 3.0 * scale);
        let status = if !r.unlocked { "LOCKED" } else if ok { "READY" } else { "SHORT" };
        out.push_text(fonts, atlas, x + 26.0 * scale, ry + 12.0 * scale, 14.0 * scale, theme.text_primary, &format!("{}  [{}]", r.name, status), Some(w * 0.48), Some(1), TextAlign::Left);
    }

    // Selected recipe ingredients + queue
    let rx = x + w * 0.56;
    let rw = w * 0.41;
    if let Some(sel) = craft
        .selected_recipe_id
        .as_deref()
        .and_then(|id| craft.recipes.iter().find(|r| r.id == id))
        .or_else(|| craft.recipes.first())
    {
        out.push_text(fonts, atlas, rx, y + 48.0 * scale, 16.0 * scale, theme.accent_warning, &sel.name, Some(rw), Some(1), TextAlign::Left);
        for (i, (mat, need)) in sel.ingredients.iter().enumerate() {
            let have = craft.stock.get(mat).copied().unwrap_or(0);
            let col = if have >= *need { theme.accent_positive } else { theme.accent_danger };
            out.push_text(
                fonts,
                atlas,
                rx,
                y + 78.0 * scale + i as f32 * 24.0 * scale,
                14.0 * scale,
                theme.map_color(col),
                &format!("{mat}: {have} / {need}"),
                Some(rw),
                Some(1),
                TextAlign::Left,
            );
        }
    }

    // Active queue strip at bottom (sized dynamically to craft.max_queue)
    let qy = y + h - 52.0 * scale;
    let q_slots = craft.max_queue.clamp(1, 8);
    let q_gap = 8.0 * scale;
    let q_slot_w = ((w - 32.0 * scale) - q_gap * (q_slots - 1) as f32) / q_slots as f32;
    for i in 0..q_slots {
        let qx = x + 16.0 * scale + i as f32 * (q_slot_w + q_gap);
        let job = craft.queue.get(i);
        out.push_rect(
            [qx, qy, q_slot_w, 36.0 * scale],
            if job.is_some() { [0.16, 0.22, 0.18, 0.95] } else { [0.06, 0.07, 0.09, 0.85] },
            if job.is_some() { theme.accent_warning } else { theme.panel_border },
            1.0 * scale,
            3.0 * scale,
        );
        if let Some(j) = job {
            let pct = (j.elapsed_s / j.duration_s.max(0.1)).clamp(0.0, 1.0);
            out.push_rect([qx, qy + 30.0 * scale, q_slot_w * pct, 6.0 * scale], theme.accent_positive, [0.0; 4], 0.0, 2.0 * scale);
            out.push_text(fonts, atlas, qx + 6.0 * scale, qy + 8.0 * scale, 12.0 * scale, theme.text_primary, &j.recipe_name, Some(q_slot_w - 12.0 * scale), Some(1), TextAlign::Left);
        }
    }
}

// ============================================================================
// Win32 Raw Input (Foreground-Only Mouse Look + HID Gamepad) & Backoff XInput
// ============================================================================

#[cfg(windows)]
pub mod win32_input {
    use aether_core::game_input::{
        monotonic_now_ns, parse_generic_hid_gamepad_report, ActiveInputDevice, GamepadBtn,
        GamepadState, KeyCode, MouseBtn, RawInputEvent,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::Input::XboxController::{
        XInputGetState, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_BACK,
        XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
        XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB,
        XINPUT_GAMEPAD_RIGHT_SHOULDER, XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START,
        XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y, XINPUT_STATE, XUSER_MAX_COUNT,
    };
    use windows::Win32::UI::Input::{
        GetRawInputData, GetRawInputDeviceInfoW, RegisterRawInputDevices, HRAWINPUT, RAWINPUT,
        RAWINPUTDEVICE, RAWINPUTDEVICE_FLAGS, RAWINPUTHEADER, RIDI_DEVICEINFO, RIDI_DEVICENAME,
        RID_DEVICE_INFO, RID_INPUT, RIM_TYPEHID, RIM_TYPEMOUSE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ClipCursor, GetClientRect, GetMessageTime, ShowCursor, WM_ACTIVATE, WM_INPUT, WM_KEYDOWN,
        WM_KEYUP, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
        WM_MOUSEMOVE, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
    };

    const SONY_VENDOR_ID: u32 = 0x054C;
    static OS_CURSOR_HIDDEN: AtomicBool = AtomicBool::new(false);

    /// Map Win32 `GetMessageTime()` (OS message creation timestamp in ms) onto our monotonic
    /// nanosecond clock so live input latency includes real OS message-queue delay.
    pub fn os_message_timestamp_ns() -> u64 {
        static ANCHOR: OnceLock<(i32, u64)> = OnceLock::new();
        let msg_ms = unsafe { GetMessageTime() };
        let now_ns = monotonic_now_ns();
        let &(anchor_ms, anchor_ns) = ANCHOR.get_or_init(|| (msg_ms, now_ns));
        let delta_ms = msg_ms.wrapping_sub(anchor_ms);
        if delta_ms >= 0 {
            anchor_ns
                .saturating_add((delta_ms as u64).saturating_mul(1_000_000))
                .min(now_ns)
        } else {
            now_ns
        }
    }

    /// Hide and clip the OS cursor when focused in HUD mouse-look mode, hide (unclipped) when
    /// focused in menu mode (where our software SDF cursor is drawn), and release/show on blur.
    pub fn sync_cursor_capture(hwnd: HWND, menu_open: bool, focused: bool) {
        unsafe {
            if !focused {
                let _ = ClipCursor(None);
                if OS_CURSOR_HIDDEN.swap(false, Ordering::SeqCst) {
                    ShowCursor(true);
                }
                return;
            }
            if !OS_CURSOR_HIDDEN.swap(true, Ordering::SeqCst) {
                ShowCursor(false);
            }
            if menu_open {
                let _ = ClipCursor(None);
            } else {
                let mut cr = RECT::default();
                if GetClientRect(hwnd, &mut cr).is_ok() {
                    let mut tl = POINT { x: cr.left, y: cr.top };
                    let mut br = POINT { x: cr.right, y: cr.bottom };
                    let _ = ClientToScreen(hwnd, &mut tl);
                    let _ = ClientToScreen(hwnd, &mut br);
                    let screen_rect = RECT {
                        left: tl.x,
                        top: tl.y,
                        right: br.x,
                        bottom: br.y,
                    };
                    let _ = ClipCursor(Some(&screen_rect));
                }
            }
        }
    }

    /// Always release cursor clipping and restore the OS cursor on window close/exit.
    pub fn release_cursor_capture() {
        unsafe {
            let _ = ClipCursor(None);
            if OS_CURSOR_HIDDEN.swap(false, Ordering::SeqCst) {
                ShowCursor(true);
            }
        }
    }

    /// Register foreground-only Raw Input devices (NO `RIDEV_INPUTSINK` so background apps'
    /// input never reaches the game).
    pub fn register_raw_input_devices(hwnd: HWND) {
        let devices = [
            RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x02, // Mouse (raw deltas + wheel only; clicks come from WM_*BUTTON*)
                dwFlags: RAWINPUTDEVICE_FLAGS(0),
                hwndTarget: hwnd,
            },
            RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x05, // Gamepad
                dwFlags: RAWINPUTDEVICE_FLAGS(0),
                hwndTarget: hwnd,
            },
            RAWINPUTDEVICE {
                usUsagePage: 0x01,
                usUsage: 0x04, // Joystick
                dwFlags: RAWINPUTDEVICE_FLAGS(0),
                hwndTarget: hwnd,
            },
        ];
        unsafe {
            let _ = RegisterRawInputDevices(
                &devices,
                std::mem::size_of::<RAWINPUTDEVICE>() as u32,
            );
        }
    }

    /// Decode raw mouse movement deltas and wheel ONLY (no `MouseButton` events here, because
    /// legacy `WM_LBUTTON*`/`WM_RBUTTON*`/`WM_MBUTTON*` are the single authoritative click source).
    pub fn parse_raw_mouse_delta_and_wheel(
        dx: i32,
        dy: i32,
        us_button_flags: u16,
        us_button_data: u16,
        timestamp_ns: u64,
    ) -> Vec<RawInputEvent> {
        let mut out = Vec::new();
        if dx != 0 || dy != 0 {
            out.push(RawInputEvent::MouseDelta {
                dx: dx as f32,
                dy: dy as f32,
                timestamp_ns,
            });
        }
        if (us_button_flags & 0x0400) != 0 {
            let wheel = (us_button_data as i16) as f32 / 120.0;
            out.push(RawInputEvent::MouseWheel {
                delta: wheel,
                timestamp_ns,
            });
        }
        out
    }

    /// Handle all input/focus Win32 messages cleanly in one function so `main.rs` stays minimal
    /// and easy to move onto `sim.rs`. Returns `(handled, optional_focus_change)`.
    pub fn handle_window_message(
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        queue: &mut Vec<RawInputEvent>,
    ) -> (bool, Option<bool>) {
        let ts = os_message_timestamp_ns();
        match msg {
            WM_KILLFOCUS => {
                queue.push(RawInputEvent::FocusLost { timestamp_ns: ts });
                release_cursor_capture();
                (false, Some(false))
            }
            WM_ACTIVATE => {
                let active = (wparam.0 & 0xFFFF) != 0;
                if !active {
                    queue.push(RawInputEvent::FocusLost { timestamp_ns: ts });
                    release_cursor_capture();
                }
                (false, Some(active))
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32;
                queue.push(RawInputEvent::MouseMove { x, y, timestamp_ns: ts });
                (true, None)
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP => {
                queue.push(RawInputEvent::MouseButton {
                    button: MouseBtn::Left,
                    down: msg == WM_LBUTTONDOWN,
                    timestamp_ns: ts,
                });
                (true, None)
            }
            WM_RBUTTONDOWN | WM_RBUTTONUP => {
                queue.push(RawInputEvent::MouseButton {
                    button: MouseBtn::Right,
                    down: msg == WM_RBUTTONDOWN,
                    timestamp_ns: ts,
                });
                (true, None)
            }
            WM_MBUTTONDOWN | WM_MBUTTONUP => {
                queue.push(RawInputEvent::MouseButton {
                    button: MouseBtn::Middle,
                    down: msg == WM_MBUTTONDOWN,
                    timestamp_ns: ts,
                });
                (true, None)
            }
            WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP => {
                if let Some(key) = KeyCode::from_win32_vk(wparam.0 as u32) {
                    queue.push(RawInputEvent::Key {
                        key,
                        down: matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN),
                        timestamp_ns: ts,
                    });
                }
                // Let Alt+F4 pass through to DefWindowProcW; consume other system keys like F10/Alt.
                let is_alt_f4 = matches!(msg, WM_SYSKEYDOWN | WM_SYSKEYUP) && (wparam.0 as u32) == 0x73;
                (!is_alt_f4, None)
            }
            WM_INPUT => {
                let evs = decode_wm_input(lparam, ts);
                if !evs.is_empty() {
                    queue.extend(evs);
                }
                (false, None)
            }
            _ => (false, None),
        }
    }

    fn is_xinput_hid_device(hdevice: HANDLE) -> bool {
        let mut chars = 0u32;
        unsafe {
            if GetRawInputDeviceInfoW(Some(hdevice), RIDI_DEVICENAME, None, &mut chars) != 0
                || chars == 0
            {
                return false;
            }
            let mut buf = vec![0u16; chars as usize];
            if GetRawInputDeviceInfoW(
                Some(hdevice),
                RIDI_DEVICENAME,
                Some(buf.as_mut_ptr().cast()),
                &mut chars,
            ) == u32::MAX
            {
                return false;
            }
            let name = String::from_utf16_lossy(&buf);
            // Microsoft documents that XInput-capable HID devices contain "IG_" in their device path.
            name.contains("IG_")
        }
    }

    fn hid_vendor_id(hdevice: HANDLE) -> Option<u32> {
        let mut info = RID_DEVICE_INFO {
            cbSize: std::mem::size_of::<RID_DEVICE_INFO>() as u32,
            ..Default::default()
        };
        let mut size = info.cbSize;
        unsafe {
            let res = GetRawInputDeviceInfoW(
                Some(hdevice),
                RIDI_DEVICEINFO,
                Some((&mut info as *mut RID_DEVICE_INFO).cast()),
                &mut size,
            );
            if res != u32::MAX && info.dwType == RIM_TYPEHID {
                return Some(info.Anonymous.hid.dwVendorId);
            }
        }
        None
    }

    pub fn decode_wm_input(lparam: LPARAM, timestamp_ns: u64) -> Vec<RawInputEvent> {
        let mut out = Vec::new();
        let hraw = HRAWINPUT(lparam.0 as *mut core::ffi::c_void);
        let mut size = 0u32;
        let hdr_sz = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        unsafe {
            if GetRawInputData(hraw, RID_INPUT, None, &mut size, hdr_sz) != 0 || size == 0 {
                return out;
            }
            let mut buf = vec![0u8; size as usize];
            if GetRawInputData(
                hraw,
                RID_INPUT,
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                hdr_sz,
            ) == u32::MAX
            {
                return out;
            }
            let raw = &*(buf.as_ptr() as *const RAWINPUT);
            if raw.header.dwType == RIM_TYPEMOUSE.0 {
                let m = raw.data.mouse;
                out.extend(parse_raw_mouse_delta_and_wheel(
                    m.lLastX,
                    m.lLastY,
                    m.Anonymous.Anonymous.usButtonFlags,
                    m.Anonymous.Anonymous.usButtonData,
                    timestamp_ns,
                ));
            } else if raw.header.dwType == RIM_TYPEHID.0 {
                // Skip XInput devices ("IG_") so Xbox controllers are never double-reported.
                if is_xinput_hid_device(raw.header.hDevice) {
                    return out;
                }
                let is_playstation = hid_vendor_id(raw.header.hDevice) == Some(SONY_VENDOR_ID);
                let hid = &raw.data.hid;
                let report_sz = hid.dwSizeHid as usize;
                let data_off = hdr_sz as usize + 8;
                if (8..=128).contains(&report_sz) && data_off + report_sz <= buf.len() {
                    if let Some(gp) = parse_generic_hid_gamepad_report(
                        &buf[data_off..data_off + report_sz],
                        is_playstation,
                    ) {
                        out.push(RawInputEvent::Gamepad(gp, timestamp_ns));
                    }
                }
            }
        }
        out
    }

    struct XInputSlotTracker {
        connected: [bool; 4],
        last_probe: [Option<Instant>; 4],
    }

    static XINPUT_TRACKER: Mutex<XInputSlotTracker> = Mutex::new(XInputSlotTracker {
        connected: [false; 4],
        last_probe: [None; 4],
    });

    /// Poll XInput gamepads with 500 ms backoff on disconnected slots so empty slots are not
    /// polled every frame.
    pub fn poll_xinput_gamepad() -> Option<GamepadState> {
        const DISCONNECTED_PROBE_INTERVAL: Duration = Duration::from_millis(500);
        let now = Instant::now();
        let norm_i16 = |v: i16| -> f32 {
            if v >= 0 { f32::from(v) / 32767.0 } else { f32::from(v) / 32768.0 }
        };
        let mut tracker = XINPUT_TRACKER.lock().ok()?;
        for idx in 0..XUSER_MAX_COUNT.min(4) {
            let i = idx as usize;
            if !tracker.connected[i] {
                if let Some(prev) = tracker.last_probe[i] {
                    if now.duration_since(prev) < DISCONNECTED_PROBE_INTERVAL {
                        continue;
                    }
                }
                tracker.last_probe[i] = Some(now);
            }
            let mut state = XINPUT_STATE::default();
            let res = unsafe { XInputGetState(idx, &mut state) };
            if res == 0 {
                tracker.connected[i] = true;
                let g = state.Gamepad;
                let b = g.wButtons.0;
                let mut gp = GamepadState {
                    connected: true,
                    device_kind: ActiveInputDevice::GamepadXbox,
                    left_stick: [norm_i16(g.sThumbLX), norm_i16(g.sThumbLY)],
                    right_stick: [norm_i16(g.sThumbRX), norm_i16(g.sThumbRY)],
                    left_trigger: f32::from(g.bLeftTrigger) / 255.0,
                    right_trigger: f32::from(g.bRightTrigger) / 255.0,
                    buttons_mask: 0,
                };
                gp.set_button(GamepadBtn::South, (b & XINPUT_GAMEPAD_A.0) != 0);
                gp.set_button(GamepadBtn::East, (b & XINPUT_GAMEPAD_B.0) != 0);
                gp.set_button(GamepadBtn::West, (b & XINPUT_GAMEPAD_X.0) != 0);
                gp.set_button(GamepadBtn::North, (b & XINPUT_GAMEPAD_Y.0) != 0);
                gp.set_button(GamepadBtn::LB, (b & XINPUT_GAMEPAD_LEFT_SHOULDER.0) != 0);
                gp.set_button(GamepadBtn::RB, (b & XINPUT_GAMEPAD_RIGHT_SHOULDER.0) != 0);
                gp.set_button(GamepadBtn::L3, (b & XINPUT_GAMEPAD_LEFT_THUMB.0) != 0);
                gp.set_button(GamepadBtn::R3, (b & XINPUT_GAMEPAD_RIGHT_THUMB.0) != 0);
                gp.set_button(GamepadBtn::Start, (b & XINPUT_GAMEPAD_START.0) != 0);
                gp.set_button(GamepadBtn::Select, (b & XINPUT_GAMEPAD_BACK.0) != 0);
                gp.set_button(GamepadBtn::DpadUp, (b & XINPUT_GAMEPAD_DPAD_UP.0) != 0);
                gp.set_button(GamepadBtn::DpadDown, (b & XINPUT_GAMEPAD_DPAD_DOWN.0) != 0);
                gp.set_button(GamepadBtn::DpadLeft, (b & XINPUT_GAMEPAD_DPAD_LEFT.0) != 0);
                gp.set_button(GamepadBtn::DpadRight, (b & XINPUT_GAMEPAD_DPAD_RIGHT.0) != 0);
                return Some(gp);
            } else {
                tracker.connected[i] = false;
            }
        }
        None
    }
}

// ============================================================================
// Proving Test Scene & Evidence Suite (`aether-player --prove-ui <out_dir>`)
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UiBenchStats {
    pub gpu_pass_mean_ms: Option<f64>,
    pub cpu_layout_shape_mean_ms: f64,
    pub cpu_submit_mean_ms: f64,
    pub quad_count: u32,
    pub draw_calls: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProveUiReport {
    pub backend: String,
    pub ui_1080p_mean_ms: f64,
    pub ui_4k_mean_ms: f64,
    pub hud_1080p: UiBenchStats,
    pub inventory_1080p: UiBenchStats,
    pub hud_4k: UiBenchStats,
    pub inventory_4k: UiBenchStats,
    pub input_resolver_interval: String,
    pub input_latency_p50_us: f64,
    pub input_latency_p95_us: f64,
    pub input_latency_max_us: f64,
    pub input_frame_to_gpu_present_interval: String,
    pub input_effect_latency_p50_us: f64,
    pub input_effect_latency_p95_us: f64,
    pub input_effect_latency_max_us: f64,
    pub audio_open_db_spl: f32,
    pub audio_wall_db_spl: f32,
    pub audio_occlusion_delta_db: f32,
    pub audio_pcm_open_db: f32,
    pub audio_pcm_wall_db: f32,
    pub music_crossfade_early_rms: f32,
    pub music_crossfade_mid_rms: f32,
    pub music_crossfade_late_rms: f32,
    pub music_crossfade_outgoing_early: f32,
    pub music_crossfade_outgoing_mid: f32,
    pub music_crossfade_outgoing_late: f32,
    pub music_crossfade_incoming_early: f32,
    pub music_crossfade_incoming_mid: f32,
    pub music_crossfade_incoming_late: f32,
    pub captures: Vec<String>,
}

fn build_proving_3d_scene() -> (UnifiedScene, PhysicsWorld) {
    let mut scene = UnifiedScene::new("UiInputAudioProvingScene");

    let timber_mat = scene.alloc_material("timber_wall");
    if let Some(m) = scene.materials.get_mut(&timber_mat) {
        m.base_color = [0.28, 0.22, 0.16, 1.0];
        m.roughness = 0.78;
    }
    let concrete_mat = scene.alloc_material("acoustic_wall");
    if let Some(m) = scene.materials.get_mut(&concrete_mat) {
        m.base_color = [0.42, 0.45, 0.48, 1.0];
        m.roughness = 0.65;
    }
    let crate_mat = scene.alloc_material("supply_crate");
    if let Some(m) = scene.materials.get_mut(&crate_mat) {
        m.base_color = [0.30, 0.36, 0.26, 1.0];
        m.roughness = 0.55;
    }
    let beacon_mat = scene.alloc_material("sound_beacon");
    if let Some(m) = scene.materials.get_mut(&beacon_mat) {
        m.base_color = [0.85, 0.65, 0.25, 1.0];
        m.emissive = [0.9, 0.55, 0.15];
        m.roughness = 0.35;
    }

    let wall_id = scene.spawn("AcousticConcreteWall");
    if let Some(e) = scene.entities.get_mut(&wall_id) {
        e.transform.translation = [0.0, 2.0, 0.0];
        e.transform.scale = [10.0, 4.0, 0.5];
        e.mesh = Some(MeshRef { asset_path: "primitive:cube".into(), ..Default::default() });
        e.material = Some(concrete_mat);
    }

    for (name, pos, scale, mat) in [
        ("ShelterFrameLeft", [-4.5, 1.8, -3.5], [1.2, 3.6, 4.0], timber_mat),
        ("ShelterFrameRight", [4.5, 1.8, -3.5], [1.2, 3.6, 4.0], timber_mat),
        ("SupplyCrate", [1.8, 0.6, -2.5], [1.2, 1.2, 1.2], crate_mat),
        ("AudioEmitterBeacon", [0.0, 1.5, -5.0], [0.6, 0.6, 0.6], beacon_mat),
    ] {
        let eid = scene.spawn(name);
        if let Some(e) = scene.entities.get_mut(&eid) {
            e.transform.translation = pos;
            e.transform.scale = scale;
            e.mesh = Some(MeshRef { asset_path: "primitive:cube".into(), ..Default::default() });
            e.material = Some(mat);
        }
    }

    let sun_id = scene.spawn("SunLight");
    if let Some(e) = scene.entities.get_mut(&sun_id) {
        e.light = Some(LightDef {
            kind: LightKind::Directional,
            color: [0.88, 0.92, 1.0],
            intensity: 2.8,
            ..Default::default()
        });
    }
    let camp_id = scene.spawn("WarmBeaconLight");
    if let Some(e) = scene.entities.get_mut(&camp_id) {
        e.transform.translation = [1.8, 2.4, -2.5];
        e.light = Some(LightDef {
            kind: LightKind::Point,
            color: [1.0, 0.72, 0.42],
            intensity: 14.0,
            radius: 14.0,
            ..Default::default()
        });
    }
    scene.propagate_transforms();

    let mut physics = PhysicsWorld::new([0.0, -9.81, 0.0]);
    physics.add_body(RigidBody::static_body(
        0,
        [0.0, 0.0, 0.0],
        Collider::Plane { normal: [0.0, 1.0, 0.0], offset: 0.0 },
    ));
    physics.add_body(RigidBody::static_body(
        100,
        [0.0, 2.0, 0.0],
        Collider::Box { half_extents: [5.0, 2.0, 0.25] },
    ));
    (scene, physics)
}

fn open_renderer_for_size(width: u32, height: u32, choice: BackendChoice) -> Renderer {
    let backends = match choice {
        BackendChoice::Dx12 => wgpu::Backends::DX12,
        BackendChoice::Vulkan => wgpu::Backends::VULKAN,
        BackendChoice::Auto => wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
    };
    let instance = wgpu::Instance::new(preferred_instance_descriptor(backends));
    if let Ok(adapter) = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    })) {
        if let Ok(r) = pollster::block_on(Renderer::open_offscreen_on_adapter(
            width, height, &adapter, false,
        )) {
            return r;
        }
    }
    Renderer::stub(width, height)
}

#[allow(clippy::too_many_arguments)]
fn render_composited_png(
    renderer: &mut Renderer,
    cam: RenderCameraDef,
    pass_slot: &mut Option<UiRenderPass>,
    atlas: &GlyphAtlas,
    dl: &UiDrawList,
    width: u32,
    height: u32,
    backdrop_3d: bool,
    out_path: &Path,
) -> Result<(Vec<u8>, f64), String> {
    let bg_pixels = if backdrop_3d {
        Some(
            renderer
                .try_capture_diagnostic(DiagnosticMode::Beauty, cam)
                .map_err(|e| format!("3D beauty capture failed: {e}"))?
                .pixels,
        )
    } else {
        None
    };

    let (rgba, ms) = if let Some((device, queue)) = renderer.device_queue() {
        let pass = pass_slot.get_or_insert_with(|| UiRenderPass::new(device, queue));
        let (px, m) = pass.render_offscreen_rgba(
            device,
            queue,
            width,
            height,
            1.0,
            bg_pixels.as_deref(),
            wgpu::Color { r: 0.04, g: 0.05, b: 0.06, a: 1.0 },
            atlas,
            dl,
        )?;
        (px, m.total_ms)
    } else {
        let t0 = Instant::now();
        let px = rasterize_draw_list_software(width, height, [12, 15, 18, 255], atlas, dl);
        (px, t0.elapsed().as_secs_f64() * 1000.0)
    };

    let png = encode_rgba_png(width, height, &rgba);
    std::fs::write(out_path, &png)
        .map_err(|e| format!("failed to write '{}': {e}", out_path.display()))?;
    Ok((rgba, ms))
}

fn rect_center(sys: &PlayerSystems, id: &str) -> Result<[f32; 2], String> {
    let r = sys
        .ui
        .rects_by_id
        .get(id)
        .ok_or_else(|| format!("UI rect '{id}' not found in resolved layout"))?;
    Ok([r.x + r.w * 0.5, r.y + r.h * 0.5])
}

pub fn run_prove_ui_suite(out_dir: &Path, backend: BackendChoice) -> Result<ProveUiReport, String> {
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create evidence dir: {e}"))?;

    let (scene, physics) = build_proving_3d_scene();
    let mut rt = RuntimeState::from_loaded_pak(None);
    rt.replace_scene(scene);
    rt.step(1.0 / 60.0);

    let cam = RenderCameraDef {
        eye: [6.0, 3.0, -9.5],
        target: [0.0, 1.4, -1.0],
        up: [0.0, 1.0, 0.0],
        fovy_deg: 55.0,
        znear: 0.1,
        zfar: 500.0,
    };

    let settings_file = out_dir.join("settings_rebound.json");
    let _ = std::fs::remove_file(&settings_file);
    let mut sys = PlayerSystems::new(settings_file.clone(), false);
    sys.sync_camera_angles_from(cam);
    sys.hud.bleeding = true;
    sys.hud.stamina = 0.72;
    sys.hud.fade.on_fire();
    sys.hud.tick(0.05);

    let mut r1080 = open_renderer_for_size(1920, 1080, backend);
    rt.sync_to_renderer(&mut r1080);
    let backend_name = format!("{:?}", r1080.frame_stats().backend);

    let mut pass1080: Option<UiRenderPass> = None;
    let mut captures = Vec::new();

    // 1. HUD over 3D frame at 1080p + honest GPU timestamp + CPU layout/shaping benchmark
    sys.set_active_screen(ActiveOverlayScreen::HudOnly);
    let hud_dl_1080 = sys.build_draw_list(1920, 1080);
    render_composited_png(
        &mut r1080,
        cam,
        &mut pass1080,
        &sys.atlas,
        &hud_dl_1080,
        1920,
        1080,
        true,
        &out_dir.join("hud_1080p.png"),
    )?;
    captures.push("hud_1080p.png".to_string());

    let hud_1080p = measure_ui_screen_bench(&mut sys, &mut r1080, &mut pass1080, 1920, 1080, 30);

    // 2. Inventory driven STRICTLY via synthetic mouse drag-and-drop & right-click split events!
    sys.set_active_screen(ActiveOverlayScreen::Inventory);
    let _ = sys.build_draw_list(1920, 1080);
    let pos_before = sys
        .inventory
        .items
        .iter()
        .find(|i| i.id == "timber_1")
        .map(|i| i.grid_pos)
        .ok_or_else(|| "timber_1 missing from demo inventory".to_string())?;
    let [src_x, src_y] = rect_center(&sys, "inv_item_timber_1")?;
    let [dst_x, dst_y] = rect_center(&sys, "inv_slot_0_3")?;
    let [nails_x, nails_y] = rect_center(&sys, "inv_item_nails_1")?;

    let drag_events = [
        RawInputEvent::MouseMove { x: src_x, y: src_y, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseMove { x: dst_x, y: dst_y, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseMove { x: nails_x, y: nails_y, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseButton { button: MouseBtn::Right, down: true, timestamp_ns: monotonic_now_ns() },
        RawInputEvent::MouseButton { button: MouseBtn::Right, down: false, timestamp_ns: monotonic_now_ns() },
    ];
    let _ = sys.poll_input_before_tick(1.0 / 60.0, &drag_events);
    sys.mark_frame_effects_applied();

    let pos_after = sys
        .inventory
        .items
        .iter()
        .find(|i| i.id == "timber_1")
        .map(|i| i.grid_pos)
        .ok_or_else(|| "timber_1 missing after drag".to_string())?;
    let inventory_drag_drop_verified = pos_before != pos_after && pos_after == [0, 3];
    if !inventory_drag_drop_verified {
        return Err(format!(
            "mouse-driven inventory drag-and-drop failed: before={pos_before:?}, after={pos_after:?}"
        ));
    }

    let inv_dl = sys.build_draw_list(1920, 1080);
    render_composited_png(
        &mut r1080,
        cam,
        &mut pass1080,
        &sys.atlas,
        &inv_dl,
        1920,
        1080,
        true,
        &out_dir.join("inventory_dragdrop_1080p.png"),
    )?;
    captures.push("inventory_dragdrop_1080p.png".to_string());

    // Benchmark full Inventory screen at 1080p (GPU timestamps + CPU layout/shaping)
    let inventory_1080p = measure_ui_screen_bench(&mut sys, &mut r1080, &mut pass1080, 1920, 1080, 30);

    // 3. Settings driven STRICTLY via click-to-rebind mouse + key + gamepad events!
    sys.set_active_screen(ActiveOverlayScreen::Settings);
    let _ = sys.build_draw_list(1920, 1080);
    let [kbm_x, kbm_y] = rect_center(&sys, "rebind_kbm_interact")?;
    let [gp_x, gp_y] = rect_center(&sys, "rebind_gp_jump")?;

    // Click KBM Interact bind cell -> sets listening_for_rebind -> press KeyCode::G
    let _ = sys.poll_input_before_tick(
        1.0 / 60.0,
        &[
            RawInputEvent::MouseMove { x: kbm_x, y: kbm_y, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::Key { key: KeyCode::G, down: true, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::Key { key: KeyCode::G, down: false, timestamp_ns: monotonic_now_ns() },
        ],
    );
    sys.mark_frame_effects_applied();

    // Click Gamepad Jump bind cell -> sets listening_for_rebind -> press GamepadBtn::LB (free in default map)
    let mut gp_lb = GamepadState {
        connected: true,
        device_kind: ActiveInputDevice::GamepadXbox,
        ..Default::default()
    };
    gp_lb.set_button(GamepadBtn::LB, true);
    let _ = sys.poll_input_before_tick(
        1.0 / 60.0,
        &[
            RawInputEvent::MouseMove { x: gp_x, y: gp_y, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
            RawInputEvent::Gamepad(gp_lb, monotonic_now_ns()),
        ],
    );
    sys.mark_frame_effects_applied();

    // Reload saved settings into a fresh GameInputSystem to verify persistence honestly
    let reloaded = InputSettingsFile::load_from_path(&settings_file)?;
    let mut fresh_input = GameInputSystem::default();
    fresh_input.apply_settings(reloaded);
    let kbm_ok = fresh_input.glyph_for_action("on_foot", "interact").label == "G";
    fresh_input.active_device = ActiveInputDevice::GamepadXbox;
    let gp_ok = fresh_input.glyph_for_action("on_foot", "jump").label == "LB";
    let settings_rebind_persisted = kbm_ok && gp_ok;
    if !settings_rebind_persisted {
        return Err(format!(
            "live click-to-rebind persistence check failed: kbm_ok={kbm_ok}, gp_ok={gp_ok}"
        ));
    }

    let set_dl = sys.build_draw_list(1920, 1080);
    render_composited_png(
        &mut r1080,
        cam,
        &mut pass1080,
        &sys.atlas,
        &set_dl,
        1920,
        1080,
        true,
        &out_dir.join("settings_rebind_1080p.png"),
    )?;
    captures.push("settings_rebind_1080p.png".to_string());

    // 4. Widgets showcase (Crafting queue + Map zoom/fog + Radial wheel + Multilingual Latin/Cyrillic/CJK)
    sys.crafting.enqueue("wood_wall")?;
    sys.crafting.tick(1.6);
    sys.radial.update_direction(0.86, -0.5);
    let mut multi_dl = UiDrawList::default();
    let theme = UiTheme::default();
    multi_dl.push_rect([0.0, 0.0, 1920.0, 1080.0], [0.04, 0.05, 0.06, 0.80], [0.0; 4], 0.0, 0.0);
    emit_crafting_overlay(&sys.crafting, &theme, [48.0, 48.0, 900.0, 470.0], 1.0, &sys.fonts, &mut sys.atlas, &mut multi_dl);
    emit_map_widget(&sys.map, &theme, [980.0, 48.0, 892.0, 470.0], 1.0, &sys.fonts, &mut sys.atlas, &mut multi_dl);
    emit_radial_wheel(&sys.radial, &theme, [280.0, 790.0], 170.0, 1.0, &sys.fonts, &mut sys.atlas, &mut multi_dl);
    multi_dl.push_rect([520.0, 560.0, 1352.0, 468.0], theme.panel_bg, theme.panel_border, 1.5, 4.0);
    multi_dl.push_text(&sys.fonts, &mut sys.atlas, 548.0, 584.0, 16.0, theme.text_secondary, "MTSDF TEXT SHARPNESS — LATIN / CYRILLIC / CJK", None, Some(1), TextAlign::Left);
    multi_dl.push_text(&sys.fonts, &mut sys.atlas, 548.0, 620.0, 18.0, theme.text_primary, "18px: Supply cache north of ridge — Привет, выживший — 前方发现补给箱", Some(1290.0), Some(2), TextAlign::Left);
    multi_dl.push_text(&sys.fonts, &mut sys.atlas, 548.0, 680.0, 32.0, theme.text_primary, "32px: AMMO 24/90 | СЕКТОР 2B | 安全区域", Some(1290.0), Some(2), TextAlign::Left);
    multi_dl.push_text(&sys.fonts, &mut sys.atlas, 548.0, 760.0, 56.0, theme.accent_warning, "56px: AETHER UI ENGINE", Some(1290.0), Some(1), TextAlign::Left);
    multi_dl.push_text(&sys.fonts, &mut sys.atlas, 548.0, 850.0, 22.0, theme.accent_positive, "Rebound HUD glyph verified: [G] Inspect Supply Crate  |  Gamepad: [LB] Jump", Some(1290.0), Some(2), TextAlign::Left);
    render_composited_png(
        &mut r1080,
        cam,
        &mut pass1080,
        &sys.atlas,
        &multi_dl,
        1920,
        1080,
        true,
        &out_dir.join("survival_widgets_1080p.png"),
    )?;
    captures.push("survival_widgets_1080p.png".to_string());

    // 5. UI-only capture at 1080p (no 3D backdrop)
    sys.set_active_screen(ActiveOverlayScreen::HudOnly);
    let hud_rebound_dl = sys.build_draw_list(1920, 1080);
    render_composited_png(
        &mut r1080,
        cam,
        &mut pass1080,
        &sys.atlas,
        &hud_rebound_dl,
        1920,
        1080,
        false,
        &out_dir.join("ui_only_1080p.png"),
    )?;
    captures.push("ui_only_1080p.png".to_string());

    // 6. 4K (3840x2160) HUD + Full Inventory benchmark with GPU timestamp queries
    let mut r4k = open_renderer_for_size(3840, 2160, backend);
    rt.sync_to_renderer(&mut r4k);
    let mut pass4k: Option<UiRenderPass> = None;
    sys.set_active_screen(ActiveOverlayScreen::HudOnly);
    let hud_dl_4k = sys.build_draw_list(3840, 2160);
    render_composited_png(
        &mut r4k,
        cam,
        &mut pass4k,
        &sys.atlas,
        &hud_dl_4k,
        3840,
        2160,
        true,
        &out_dir.join("hud_4k.png"),
    )?;
    captures.push("hud_4k.png".to_string());
    let hud_4k = measure_ui_screen_bench(&mut sys, &mut r4k, &mut pass4k, 3840, 2160, 30);
    sys.set_active_screen(ActiveOverlayScreen::Inventory);
    let inventory_4k = measure_ui_screen_bench(&mut sys, &mut r4k, &mut pass4k, 3840, 2160, 30);

    // 7. Spatial audio occlusion proof (open vs behind wall at equal 10m distance)
    let mut audio = GameAudioRuntime::new(48_000);
    audio.set_body_wall_loss_db(100, 24.0);
    audio.add_reverb_zone(AcousticReverbZone::new("shelter_room", [0.0, 1.5, 4.0], 10.0, 1.4, 0.45));
    let beacon_tone: Vec<f32> = (0..4800)
        .map(|i| (std::f32::consts::TAU * 880.0 * (i as f32 / 48_000.0)).sin() * 0.75)
        .collect();
    audio.play_sound_at(PlaySoundRequest {
        name: "beacon_tone".into(),
        bus: AudioBusId::World,
        priority: 3,
        spatial: true,
        position: [0.0, 1.5, -5.0],
        min_dist: 1.0,
        max_dist: 60.0,
        volume_db: 0.0,
        base_db_spl: 90.0,
        pitch: 1.0,
        looping: true,
        samples: beacon_tone,
        sample_rate: 48_000,
    });
    let open_pos = [10.0, 1.5, -5.0];
    let wall_pos = [0.0, 1.5, 5.0];
    let open_rep = audio.measure_loudness_at(open_pos, Some(&physics));
    let wall_rep = audio.measure_loudness_at(wall_pos, Some(&physics));
    audio.listener.position = open_pos;
    audio.update_acoustics(&physics, 0.0);
    let pcm_open = audio.mix_stereo(2048);
    let rms_open = (pcm_open.iter().map(|s| s * s).sum::<f32>() / pcm_open.len() as f32).sqrt();
    audio.listener.position = wall_pos;
    audio.update_acoustics(&physics, 0.0);
    let pcm_wall = audio.mix_stereo(2048);
    let rms_wall = (pcm_wall.iter().map(|s| s * s).sum::<f32>() / pcm_wall.len() as f32).sqrt();
    let occ_delta_db = open_rep.total_db_spl - wall_rep.total_db_spl;
    if occ_delta_db < 20.0 {
        return Err(format!("occlusion delta too small: {occ_delta_db:.2} dB"));
    }

    // 8. Music crossfade proof (RMS no-dropout + spectral outgoing fall & incoming rise)
    let mut music_audio = GameAudioRuntime::new(48_000);
    music_audio.set_bus_gain_db(AudioBusId::Music, 0.0);
    music_audio.music.play(MusicTrack::from_mono("exploration_stem", synth_music_stem(180.0, 4.0, 48_000), 48_000));
    music_audio.music.crossfade_to(MusicTrack::from_mono("storm_stem", synth_music_stem(440.0, 4.0, 48_000), 48_000), 1.5);
    let xf_pcm = music_audio.mix_stereo(72_000); // 1.5s stereo
    let rms_slice = |s: &[f32]| (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt();
    let xf_early = rms_slice(&xf_pcm[0..9600]);
    let xf_mid = rms_slice(&xf_pcm[67_200..76_800]);
    let xf_late = rms_slice(&xf_pcm[134_400..144_000]);
    let xf_out_early = goertzel_amplitude(&xf_pcm[0..9600], 2, 48_000, 180.0);
    let xf_out_mid = goertzel_amplitude(&xf_pcm[67_200..76_800], 2, 48_000, 180.0);
    let xf_out_late = goertzel_amplitude(&xf_pcm[134_400..144_000], 2, 48_000, 180.0);
    let xf_in_early = goertzel_amplitude(&xf_pcm[0..9600], 2, 48_000, 440.0);
    let xf_in_mid = goertzel_amplitude(&xf_pcm[67_200..76_800], 2, 48_000, 440.0);
    let xf_in_late = goertzel_amplitude(&xf_pcm[134_400..144_000], 2, 48_000, 440.0);
    let crossfade_verified = xf_early > 0.05
        && xf_mid > 0.05
        && xf_late > 0.05
        && xf_out_early > xf_out_mid
        && xf_out_mid > xf_out_late
        && xf_out_early > xf_out_late * 4.0
        && xf_in_late > xf_in_mid
        && xf_in_mid > xf_in_early
        && xf_in_late > xf_in_early * 4.0;
    if !crossfade_verified {
        return Err(format!(
            "music crossfade spectral verification failed: out=({xf_out_early:.4},{xf_out_mid:.4},{xf_out_late:.4}) in=({xf_in_early:.4},{xf_in_mid:.4},{xf_in_late:.4})"
        ));
    }

    // 9. End-to-end input-to-GPU-present latency benchmark (60 full frames including GPU UI pass submit/wait)
    let mut lat_sys = PlayerSystems::new(std::env::temp_dir().join("aether_lat_tmp.json"), false);
    lat_sys.sync_camera_angles_from(cam);
    if let Some((device, queue)) = r1080.device_queue() {
        let pass = pass1080.get_or_insert_with(|| UiRenderPass::new(device, queue));
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui_lat_target"),
            size: wgpu::Extent3d { width: 1920, height: 1080, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        for i in 0..60 {
            let ts = monotonic_now_ns();
            let evs = [
                RawInputEvent::Key { key: KeyCode::Space, down: i % 2 == 0, timestamp_ns: ts },
                RawInputEvent::MouseDelta { dx: 4.0, dy: -2.0, timestamp_ns: ts },
            ];
            let frame_in = lat_sys.poll_input_before_tick(1.0 / 60.0, &evs);
            rt.set_camera_orientation(lat_sys.camera_yaw, lat_sys.camera_pitch);
            rt.apply_camera_input(1.0 / 60.0, frame_in.move_forward, frame_in.move_right, 0.0, frame_in.sprint);
            lat_sys.tick_audio_after_tick(rt.current_camera(), &physics, 1.0 / 60.0);
            let dl = lat_sys.build_draw_list(1920, 1080);
            let _ = pass.render_to_view(device, queue, &view, format, 1920, 1080, 1.0, Some(wgpu::Color::BLACK), &lat_sys.atlas, &dl);
            let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) });
            lat_sys.mark_frame_effects_applied();
        }
    } else {
        for i in 0..60 {
            let ts = monotonic_now_ns();
            let evs = [
                RawInputEvent::Key { key: KeyCode::Space, down: i % 2 == 0, timestamp_ns: ts },
                RawInputEvent::MouseDelta { dx: 4.0, dy: -2.0, timestamp_ns: ts },
            ];
            let _ = lat_sys.poll_input_before_tick(1.0 / 60.0, &evs);
            rt.set_camera_orientation(lat_sys.camera_yaw, lat_sys.camera_pitch);
            lat_sys.tick_audio_after_tick(rt.current_camera(), &physics, 1.0 / 60.0);
            let _ = lat_sys.build_draw_list(1920, 1080);
            lat_sys.mark_frame_effects_applied();
        }
    }
    let resolver_stats = lat_sys.input.latency_stats();
    let effect_stats = lat_sys.input.effect_latency_stats();

    let ui_1080p_mean_ms = hud_1080p.gpu_pass_mean_ms.unwrap_or(hud_1080p.cpu_submit_mean_ms);
    let ui_4k_mean_ms = hud_4k.gpu_pass_mean_ms.unwrap_or(hud_4k.cpu_submit_mean_ms);

    let report = ProveUiReport {
        backend: backend_name,
        ui_1080p_mean_ms,
        ui_4k_mean_ms,
        hud_1080p,
        inventory_1080p,
        hud_4k,
        inventory_4k,
        input_resolver_interval: "event_timestamp_to_action_resolver_step".to_string(),
        input_latency_p50_us: resolver_stats.p50_us,
        input_latency_p95_us: resolver_stats.p95_us,
        input_latency_max_us: resolver_stats.max_us,
        input_frame_to_gpu_present_interval: "event_timestamp_to_camera_audio_ui_gpu_pass_complete".to_string(),
        input_effect_latency_p50_us: effect_stats.p50_us,
        input_effect_latency_p95_us: effect_stats.p95_us,
        input_effect_latency_max_us: effect_stats.max_us,
        audio_open_db_spl: open_rep.total_db_spl,
        audio_wall_db_spl: wall_rep.total_db_spl,
        audio_occlusion_delta_db: occ_delta_db,
        audio_pcm_open_db: linear_to_db(rms_open),
        audio_pcm_wall_db: linear_to_db(rms_wall),
        music_crossfade_early_rms: xf_early,
        music_crossfade_mid_rms: xf_mid,
        music_crossfade_late_rms: xf_late,
        music_crossfade_outgoing_early: xf_out_early,
        music_crossfade_outgoing_mid: xf_out_mid,
        music_crossfade_outgoing_late: xf_out_late,
        music_crossfade_incoming_early: xf_in_early,
        music_crossfade_incoming_mid: xf_in_mid,
        music_crossfade_incoming_late: xf_in_late,
        captures,
    };

    let commit_hash = std::process::Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "unknown".to_string());

    // Emit only the executable file name + CLI args (never local machine / user home paths).
    let mut args_iter = std::env::args();
    let exe_name = args_iter
        .next()
        .and_then(|a0| {
            Path::new(&a0)
                .file_name()
                .map(|f| f.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "aether-player".to_string());
    let rest_args: Vec<String> = args_iter.collect();
    let actual_command = if rest_args.is_empty() {
        exe_name
    } else {
        format!("{exe_name} {}", rest_args.join(" "))
    };

    let result_json = json!({
        "command": actual_command,
        "commit": commit_hash,
        "report": report,
        "checks": {
            "inventory_drag_drop_verified": inventory_drag_drop_verified,
            "settings_live_rebind_kbm_and_gamepad_persisted": settings_rebind_persisted,
            "spatial_wall_occlusion_quieter_by_ge_20db": occ_delta_db >= 20.0,
            "music_equal_power_crossfade_no_dropout": crossfade_verified,
        }
    });
    std::fs::write(
        out_dir.join("result.json"),
        serde_json::to_string_pretty(&result_json).unwrap(),
    )
    .map_err(|e| format!("failed to write result.json: {e}"))?;

    Ok(report)
}

fn measure_ui_screen_bench(
    sys: &mut PlayerSystems,
    renderer: &mut Renderer,
    pass_slot: &mut Option<UiRenderPass>,
    width: u32,
    height: u32,
    frames: usize,
) -> UiBenchStats {
    let n = frames.max(1);
    // Warm up glyph atlas & layout once before timing
    let mut dl = sys.build_draw_list(width, height);

    // Measure CPU layout + text shaping separately
    let t_cpu = Instant::now();
    for _ in 0..n {
        dl = sys.build_draw_list(width, height);
    }
    let cpu_layout_shape_mean_ms = (t_cpu.elapsed().as_secs_f64() * 1000.0) / n as f64;

    let Some((device, queue)) = renderer.device_queue() else {
        return UiBenchStats {
            gpu_pass_mean_ms: None,
            cpu_layout_shape_mean_ms,
            cpu_submit_mean_ms: 0.0,
            quad_count: dl.quads.len() as u32,
            draw_calls: dl.batches.len() as u32,
        };
    };

    let pass = pass_slot.get_or_insert_with(|| UiRenderPass::new(device, queue));
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ui_bench_target"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());

    // 10 warm-up frames so GPU clocks stabilize before sampling
    for _ in 0..10 {
        let _ = pass.render_to_view(device, queue, &view, format, width, height, 1.0, Some(wgpu::Color::BLACK), &sys.atlas, &dl);
    }
    let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: Some(std::time::Duration::from_secs(5)) });

    let mut gpu_sum_ms = 0.0f64;
    let mut gpu_count = 0usize;
    let mut submit_sum_ms = 0.0f64;
    let mut last_quads = 0u32;
    let mut last_draws = 0u32;

    for _ in 0..n {
        let m = pass.measure_gpu_pass_ms(
            device,
            queue,
            &view,
            format,
            width,
            height,
            1.0,
            Some(wgpu::Color::BLACK),
            &sys.atlas,
            &dl,
        );
        submit_sum_ms += m.cpu_ms;
        last_quads = m.quad_count;
        last_draws = m.draw_calls;
        if let Some(g) = m.gpu_ms {
            gpu_sum_ms += g;
            gpu_count += 1;
        }
    }

    UiBenchStats {
        gpu_pass_mean_ms: if gpu_count > 0 { Some(gpu_sum_ms / gpu_count as f64) } else { None },
        cpu_layout_shape_mean_ms,
        cpu_submit_mean_ms: submit_sum_ms / n as f64,
        quad_count: last_quads,
        draw_calls: last_draws,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mouse_delta_turns_oriented_camera_yaw_pitch_and_respects_invert_y() {
        let tmp = std::env::temp_dir().join("aether_player_mouse_look_test.json");
        let _ = std::fs::remove_file(&tmp);
        let mut sys = PlayerSystems::new(tmp, false);
        let base_cam = RenderCameraDef {
            eye: [0.0, 2.0, 5.0],
            target: [0.0, 2.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fovy_deg: 55.0,
            znear: 0.1,
            zfar: 200.0,
        };
        sys.sync_camera_angles_from(base_cam);
        let fwd0 = (Vec3::from_array(sys.oriented_camera(base_cam).target)
            - Vec3::from_array(base_cam.eye))
            .normalize();

        // Positive dx turns right (+X), negative dy pitches up (+Y)
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::MouseDelta {
                dx: 120.0,
                dy: -60.0,
                timestamp_ns: monotonic_now_ns(),
            }],
        );
        let fwd1 = (Vec3::from_array(sys.oriented_camera(base_cam).target)
            - Vec3::from_array(base_cam.eye))
            .normalize();
        assert!(fwd1.x > fwd0.x + 0.1, "positive dx must yaw camera right: {fwd0:?} -> {fwd1:?}");
        assert!(fwd1.y > fwd0.y + 0.05, "negative dy must pitch camera up: {fwd0:?} -> {fwd1:?}");

        // With invert_y = true, negative dy pitches down (-Y)
        sys.input.settings.invert_y = true;
        let pitch_before = sys.camera_pitch;
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::MouseDelta {
                dx: 0.0,
                dy: -80.0,
                timestamp_ns: monotonic_now_ns(),
            }],
        );
        assert!(
            sys.camera_pitch < pitch_before,
            "invert_y must reverse vertical mouse pitch"
        );
    }

    #[test]
    fn mouse_events_drive_inventory_drag_drop_and_settings_live_rebind() {
        let tmp = std::env::temp_dir().join("aether_player_menu_events_test.json");
        let _ = std::fs::remove_file(&tmp);
        let mut sys = PlayerSystems::new(tmp.clone(), false);

        // 1. Inventory mouse drag-and-drop
        sys.set_active_screen(ActiveOverlayScreen::Inventory);
        let _ = sys.build_draw_list(1280, 720);
        let [sx, sy] = rect_center(&sys, "inv_item_timber_1").unwrap();
        let [dx, dy] = rect_center(&sys, "inv_slot_0_3").unwrap();
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[
                RawInputEvent::MouseMove { x: sx, y: sy, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseMove { x: dx, y: dy, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
            ],
        );
        let moved_pos = sys.inventory.items.iter().find(|i| i.id == "timber_1").unwrap().grid_pos;
        assert_eq!(moved_pos, [0, 3], "mouse drag-and-drop must move item to target slot");

        // 2. Settings click-to-rebind KBM -> G + save
        sys.set_active_screen(ActiveOverlayScreen::Settings);
        let _ = sys.build_draw_list(1280, 720);
        let [kx, ky] = rect_center(&sys, "rebind_kbm_interact").unwrap();
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[
                RawInputEvent::MouseMove { x: kx, y: ky, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
            ],
        );
        assert_eq!(
            sys.settings_ui.listening_for_rebind,
            Some(("interact".to_string(), false)),
            "clicking KBM bind cell must arm listening_for_rebind"
        );
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::Key { key: KeyCode::G, down: true, timestamp_ns: monotonic_now_ns() }],
        );
        assert_eq!(sys.input.glyph_for_action("on_foot", "interact").label, "G");
        assert!(sys.settings_ui.status_banner.contains("Saved"));
        assert!(tmp.exists());
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn focus_lost_releases_held_keys_in_player_systems() {
        let tmp = std::env::temp_dir().join("aether_player_focus_lost_test.json");
        let mut sys = PlayerSystems::new(tmp, false);
        let f1 = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::Key { key: KeyCode::W, down: true, timestamp_ns: monotonic_now_ns() }],
        );
        assert!(f1.move_forward > 0.5);
        let f2 = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[RawInputEvent::FocusLost { timestamp_ns: monotonic_now_ns() }],
        );
        assert!(f2.move_forward.abs() < 1e-4, "FocusLost must clear held movement");
    }

    #[test]
    fn w_key_moves_along_look_direction_with_nonzero_initial_camera_yaw() {
        let mut rt = RuntimeState::from_loaded_pak(None);
        // Set a non-zero initial camera yaw (~1.1 rad) before syncing PlayerSystems
        rt.set_camera_orientation(1.1, -0.15);
        let cam0 = rt.current_camera();
        let initial_dir = (Vec3::from_array(cam0.target) - Vec3::from_array(cam0.eye)).normalize();
        assert!(initial_dir.x.abs() > 0.5, "test requires non-zero initial yaw");

        let tmp = std::env::temp_dir().join("aether_player_move_dir_test.json");
        let mut sys = PlayerSystems::new(tmp, false);
        sys.sync_camera_angles_from(cam0);

        // Turn further with mouse look and press W
        let frame_in = sys.poll_input_before_tick(
            0.1,
            &[
                RawInputEvent::MouseDelta { dx: 180.0, dy: 0.0, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::Key { key: KeyCode::W, down: true, timestamp_ns: monotonic_now_ns() },
            ],
        );
        rt.set_camera_orientation(sys.camera_yaw, sys.camera_pitch);
        let before_cam = rt.current_camera();
        let look_dir = (Vec3::from_array(before_cam.target) - Vec3::from_array(before_cam.eye)).normalize();

        rt.apply_camera_input(0.25, frame_in.move_forward, frame_in.move_right, 0.0, false);
        rt.step(0.016);
        let after_cam = rt.current_camera();
        let disp = Vec3::from_array(after_cam.eye) - Vec3::from_array(before_cam.eye);
        assert!(disp.length() > 0.1, "W key must move the camera forward");
        let dot = disp.normalize().dot(look_dir);
        assert!(
            dot > 0.99,
            "W movement must align with current look direction (dot={dot:.4}, disp={disp:?}, look={look_dir:?})"
        );
        // Also verify RuntimeState's AudioEngine listener forward matches the mouse-looked direction
        let listener_fwd = Vec3::from_array(rt.audio.lock().unwrap().listener.forward).normalize();
        assert!(
            listener_fwd.dot(look_dir) > 0.99,
            "AudioEngine listener forward must follow mouse look"
        );
    }

    #[test]
    fn single_mouse_click_toggles_once_and_raw_mouse_emits_no_buttons() {
        let tmp = std::env::temp_dir().join("aether_player_single_click_test.json");
        let _ = std::fs::remove_file(&tmp);
        let mut sys = PlayerSystems::new(tmp.clone(), false);

        // 1. Single left-click on Invert Y must toggle false -> true (not double-toggle back to false)
        sys.set_active_screen(ActiveOverlayScreen::Settings);
        let _ = sys.build_draw_list(1280, 720);
        assert!(!sys.input.settings.invert_y);
        let [tx, ty] = rect_center(&sys, "settings_toggle_invert_y").unwrap();
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[
                RawInputEvent::MouseMove { x: tx, y: ty, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: true, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Left, down: false, timestamp_ns: monotonic_now_ns() },
            ],
        );
        assert!(sys.input.settings.invert_y, "single click must toggle invert_y once");

        // 2. Single right-click on nails (count=15) must split exactly once (into 8 + 7, total +1 item)
        sys.set_active_screen(ActiveOverlayScreen::Inventory);
        let _ = sys.build_draw_list(1280, 720);
        let items_before = sys.inventory.items.len();
        let [nx, ny] = rect_center(&sys, "inv_item_nails_1").unwrap();
        let _ = sys.poll_input_before_tick(
            1.0 / 60.0,
            &[
                RawInputEvent::MouseMove { x: nx, y: ny, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Right, down: true, timestamp_ns: monotonic_now_ns() },
                RawInputEvent::MouseButton { button: MouseBtn::Right, down: false, timestamp_ns: monotonic_now_ns() },
            ],
        );
        assert_eq!(sys.inventory.items.len(), items_before + 1, "single right-click must split stack once");

        // 3. Raw mouse decoder must emit MouseDelta/MouseWheel ONLY and ZERO MouseButton events
        #[cfg(windows)]
        {
            let evs = win32_input::parse_raw_mouse_delta_and_wheel(12, -5, 0x0001 | 0x0004 | 0x0400, 120, 42);
            assert!(evs.iter().any(|e| matches!(e, RawInputEvent::MouseDelta { .. })));
            assert!(evs.iter().any(|e| matches!(e, RawInputEvent::MouseWheel { .. })));
            assert!(
                evs.iter().all(|e| !matches!(e, RawInputEvent::MouseButton { .. })),
                "raw mouse path must never emit MouseButton events (WM_*BUTTON* is single source)"
            );
        }
        let _ = std::fs::remove_file(&tmp);
    }
}
