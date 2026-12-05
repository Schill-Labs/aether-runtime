//! Generic game UI widgets and HUD controllers built on [`crate::ui_runtime`] and
//! [`crate::ui_font`]:
//! - Data-driven HUD with configurable fade rules, activity states, and visibility modes
//! - 180° compass strip, ammo counter, health & status bar, stamina arc, squad pings,
//!   interaction prompt with dynamic glyph + hold ring, and configurable subtitles
//! - Radial wheel (mouse vector & gamepad stick)
//! - Slot inventory grid (equipment + multi-cell backpack) with drag-and-drop
//! - Filtered list & crafting queue
//! - Tabs, viewport-clamped tooltips, modal dialogs
//! - Map view with zoom, pan, configurable sector grid, and fog of war (Unknown / Seen / Visited)
//! - Settings screen (Video / Audio / Controls with live KBM + gamepad rebinding / Accessibility)

use crate::ui_font::{FontStack, GlyphAtlas, TextAlign};
use crate::ui_runtime::{
    ResolvedNodeInfo, ResolvedRect, UiAnchor, UiBindings, UiDrawList, UiNodeKind, UiNodeSpec,
    UiRuntime, UiScreenDoc, UiSize, UiTextAlign, UiTheme,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ============================================================================
// 1. HUD State, Data-Driven Configs & Fade Rules
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudActivityState {
    #[default]
    Idle,
    Aware,
    Engaged,
    Incapacitated,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudVisibilityMode {
    #[default]
    Dynamic,
    Persistent,
    Hidden,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudElementFadeSpec {
    pub fade_in_s: f32,
    pub hold_s: f32,
    pub fade_out_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudFadeConfig {
    pub compass: HudElementFadeSpec,
    pub ammo: HudElementFadeSpec,
    pub health: HudElementFadeSpec,
    pub stamina: HudElementFadeSpec,
    pub prompt: HudElementFadeSpec,
    pub persistent_min_alpha: f32,
    pub active_compass_min_alpha: f32,
}

impl Default for HudFadeConfig {
    fn default() -> Self {
        Self {
            compass: HudElementFadeSpec { fade_in_s: 0.25, hold_s: 3.5, fade_out_s: 1.0 },
            ammo: HudElementFadeSpec { fade_in_s: 0.25, hold_s: 3.5, fade_out_s: 1.0 },
            health: HudElementFadeSpec { fade_in_s: 0.25, hold_s: 3.5, fade_out_s: 1.0 },
            stamina: HudElementFadeSpec { fade_in_s: 0.20, hold_s: 1.5, fade_out_s: 0.75 },
            prompt: HudElementFadeSpec { fade_in_s: 0.12, hold_s: 0.5, fade_out_s: 0.20 },
            persistent_min_alpha: 0.75,
            active_compass_min_alpha: 0.65,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudLayoutConfig {
    pub compass_y_norm: f32,
    pub ammo_anchor_norm: [f32; 2],
    pub health_anchor_norm: [f32; 2],
    pub subtitle_y_norm: f32,
}

impl Default for HudLayoutConfig {
    fn default() -> Self {
        Self {
            compass_y_norm: 0.03,
            ammo_anchor_norm: [0.96, 0.93],
            health_anchor_norm: [0.04, 0.93],
            subtitle_y_norm: 0.87,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingConfig {
    pub max_per_player: usize,
    pub max_total: usize,
}

impl Default for PingConfig {
    fn default() -> Self {
        Self {
            max_per_player: 4,
            max_total: 16,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubtitleConfig {
    pub max_lines: usize,
    pub max_chars_per_line: usize,
    pub y_norm: f32,
    pub seconds_per_char: f32,
    pub min_duration_s: f32,
}

impl Default for SubtitleConfig {
    fn default() -> Self {
        Self {
            max_lines: 2,
            max_chars_per_line: 48,
            y_norm: 0.87,
            seconds_per_char: 0.055,
            min_duration_s: 2.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudElementTimer {
    pub fade_in_s: f32,
    pub hold_s: f32,
    pub fade_out_s: f32,
    pub alpha: f32,
    pub hold_remaining_s: f32,
    pub active_keep: bool,
}

impl HudElementTimer {
    pub fn new(fade_in_s: f32, hold_s: f32, fade_out_s: f32) -> Self {
        Self {
            fade_in_s: fade_in_s.max(0.01),
            hold_s: hold_s.max(0.0),
            fade_out_s: fade_out_s.max(0.01),
            alpha: 0.0,
            hold_remaining_s: 0.0,
            active_keep: false,
        }
    }

    pub fn from_spec(spec: HudElementFadeSpec) -> Self {
        Self::new(spec.fade_in_s, spec.hold_s, spec.fade_out_s)
    }

    pub fn trigger(&mut self) {
        self.hold_remaining_s = self.hold_s;
    }

    pub fn trigger_with_hold(&mut self, hold_s: f32) {
        self.hold_remaining_s = self.hold_remaining_s.max(hold_s);
    }

    pub fn tick(&mut self, dt: f32, min_alpha: f32) {
        let dt = dt.clamp(0.0, 0.25);
        if self.active_keep || self.hold_remaining_s > 0.0 {
            self.alpha = (self.alpha + dt / self.fade_in_s).min(1.0);
            if !self.active_keep {
                self.hold_remaining_s = (self.hold_remaining_s - dt).max(0.0);
            }
        } else {
            self.alpha = (self.alpha - dt / self.fade_out_s).max(min_alpha);
        }
        self.alpha = self.alpha.max(min_alpha).clamp(0.0, 1.0);
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudFadeController {
    pub activity_state: HudActivityState,
    pub mode: HudVisibilityMode,
    pub config: HudFadeConfig,
    pub compass: HudElementTimer,
    pub ammo: HudElementTimer,
    pub health: HudElementTimer,
    pub stamina: HudElementTimer,
    pub prompt: HudElementTimer,
    pub weapon_drawn: bool,
}

impl Default for HudFadeController {
    fn default() -> Self {
        Self::with_config(HudFadeConfig::default())
    }
}

impl HudFadeController {
    pub fn with_config(config: HudFadeConfig) -> Self {
        let mut c = Self {
            activity_state: HudActivityState::Idle,
            mode: HudVisibilityMode::Dynamic,
            compass: HudElementTimer::from_spec(config.compass),
            ammo: HudElementTimer::from_spec(config.ammo),
            health: HudElementTimer::from_spec(config.health),
            stamina: HudElementTimer::from_spec(config.stamina),
            prompt: HudElementTimer::from_spec(config.prompt),
            config,
            weapon_drawn: true,
        };
        c.compass.alpha = 0.90;
        c.compass.hold_remaining_s = c.compass.hold_s;
        c.ammo.alpha = 1.0;
        c.ammo.hold_remaining_s = c.ammo.hold_s;
        c.health.alpha = 1.0;
        c.health.hold_remaining_s = c.health.hold_s;
        c.prompt.alpha = 1.0;
        c
    }

    pub fn on_fire(&mut self) {
        self.activity_state = HudActivityState::Engaged;
        self.ammo.trigger();
        self.compass.trigger();
    }

    pub fn on_reload(&mut self) {
        self.ammo.trigger();
    }

    pub fn on_damage(&mut self) {
        self.activity_state = HudActivityState::Engaged;
        self.health.trigger();
        self.compass.trigger();
    }

    pub fn on_ping(&mut self) {
        self.compass.trigger();
    }

    pub fn tick(&mut self, dt: f32, stamina_frac: f32, bleeding: bool, has_prompt: bool) {
        let always_min: f32 = match self.mode {
            HudVisibilityMode::Persistent => self.config.persistent_min_alpha,
            HudVisibilityMode::Dynamic => 0.0,
            HudVisibilityMode::Hidden => 0.0,
        };
        if self.mode == HudVisibilityMode::Hidden {
            self.compass.active_keep = false;
            self.ammo.active_keep = false;
            self.health.active_keep = false;
            self.stamina.active_keep = false;
            self.compass.alpha = 0.0;
            self.ammo.alpha = 0.0;
            self.health.alpha = 0.0;
            self.stamina.alpha = 0.0;
            self.prompt.active_keep = has_prompt;
            if has_prompt {
                self.prompt.hold_remaining_s = self.prompt.hold_s;
            }
            self.prompt.tick(dt, 0.0);
            return;
        }

        let in_active_state = matches!(
            self.activity_state,
            HudActivityState::Aware | HudActivityState::Engaged
        );
        self.compass.active_keep = false;
        let compass_min = if in_active_state {
            always_min.max(self.config.active_compass_min_alpha)
        } else {
            always_min
        };
        self.ammo.active_keep = in_active_state && self.weapon_drawn;
        self.health.active_keep = bleeding;
        self.stamina.active_keep = stamina_frac < 0.995;
        self.prompt.active_keep = has_prompt;
        if !has_prompt {
            self.prompt.hold_remaining_s = 0.0;
        }

        self.compass.tick(dt, compass_min);
        self.ammo.tick(dt, always_min);
        self.health.tick(dt, always_min);
        self.stamina.tick(dt, 0.0);
        self.prompt.tick(dt, 0.0);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingKindDef {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub is_alert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PingCatalog {
    pub kinds: Vec<PingKindDef>,
}

impl Default for PingCatalog {
    fn default() -> Self {
        Self {
            kinds: vec![
                PingKindDef { id: "waypoint".into(), label: "WAYPOINT".into(), icon: "WP".into(), is_alert: false },
                PingKindDef { id: "target".into(), label: "TARGET".into(), icon: "!".into(), is_alert: true },
                PingKindDef { id: "supply".into(), label: "SUPPLY".into(), icon: "+".into(), is_alert: false },
                PingKindDef { id: "gather".into(), label: "GATHER".into(), icon: "*".into(), is_alert: false },
            ],
        }
    }
}

impl PingCatalog {
    pub fn find(&self, id: &str) -> Option<&PingKindDef> {
        self.kinds.iter().find(|k| k.id == id)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SquadPing {
    pub id: u32,
    pub owner_slot: u8, // 0..3
    pub kind_id: String,
    pub is_alert: bool,
    pub label: String,
    pub bearing_deg: f32,
    pub distance_m: f32,
    pub remaining_s: f32,
    pub max_lifetime_s: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompassMarker {
    pub label: String,
    pub bearing_deg: f32,
    pub is_primary: bool,
    pub distance_m: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubtitleSize {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl SubtitleSize {
    pub fn font_px(self) -> f32 {
        match self {
            SubtitleSize::Small => 20.0,
            SubtitleSize::Medium => 26.0,
            SubtitleSize::Large => 32.0,
            SubtitleSize::ExtraLarge => 38.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SubtitleEntry {
    pub speaker: String,
    pub speaker_color: [f32; 4],
    pub text: String,
    pub is_radio: bool,
    pub remaining_s: f32,
}

impl SubtitleEntry {
    pub fn with_config(
        speaker: impl Into<String>,
        text: impl Into<String>,
        is_radio: bool,
        cfg: &SubtitleConfig,
    ) -> Self {
        let txt = text.into();
        let rate = cfg.seconds_per_char.clamp(0.01, 0.5);
        let dur = (txt.chars().count() as f32 * rate).max(cfg.min_duration_s.max(0.5));
        Self {
            speaker: speaker.into(),
            speaker_color: [0.32, 0.58, 0.89, 1.0],
            text: txt,
            is_radio,
            remaining_s: dur,
        }
    }

    pub fn new(speaker: impl Into<String>, text: impl Into<String>, is_radio: bool) -> Self {
        Self::with_config(speaker, text, is_radio, &SubtitleConfig::default())
    }

    /// Wrap text according to the data-driven `SubtitleConfig` limits.
    pub fn wrapped_lines_with(&self, cfg: &SubtitleConfig) -> Vec<String> {
        let max_lines = cfg.max_lines.max(1);
        let max_chars = cfg.max_chars_per_line.max(8);
        let mut lines = Vec::new();
        let mut cur = String::new();
        for word in self.text.split_whitespace() {
            let next_len = if cur.is_empty() {
                word.chars().count()
            } else {
                cur.chars().count() + 1 + word.chars().count()
            };
            if next_len > max_chars && !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
                if lines.len() == max_lines {
                    return lines;
                }
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        if !cur.is_empty() && lines.len() < max_lines {
            lines.push(cur);
        }
        lines
    }

    /// Wrap text using the default neutral engine subtitle limits.
    pub fn wrapped_lines(&self) -> Vec<String> {
        self.wrapped_lines_with(&SubtitleConfig::default())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HudState {
    pub bearing_deg: f32,
    pub health: f32,
    pub max_health: f32,
    pub bleeding: bool,
    pub stamina: f32,
    pub ammo_mag: u32,
    pub ammo_mag_cap: u32,
    pub ammo_reserve: u32,
    pub fire_mode: String,
    pub interact_glyph: String,
    pub interact_verb: Option<String>,
    pub interact_hold_progress: f32,
    pub compass_markers: Vec<CompassMarker>,
    pub pings: Vec<SquadPing>,
    pub ping_config: PingConfig,
    pub ping_catalog: PingCatalog,
    pub subtitle: Option<SubtitleEntry>,
    pub subtitle_size: SubtitleSize,
    pub subtitle_bg_alpha: f32,
    pub subtitle_config: SubtitleConfig,
    pub layout: HudLayoutConfig,
    pub fade: HudFadeController,
    pub pulse_phase_s: f32,
}

impl Default for HudState {
    fn default() -> Self {
        Self {
            bearing_deg: 35.0,
            health: 82.0,
            max_health: 100.0,
            bleeding: false,
            stamina: 0.78,
            ammo_mag: 24,
            ammo_mag_cap: 30,
            ammo_reserve: 90,
            fire_mode: "SEMI".to_string(),
            interact_glyph: "E".to_string(),
            interact_verb: Some("Inspect Supply Crate".to_string()),
            interact_hold_progress: 0.0,
            compass_markers: vec![
                CompassMarker {
                    label: "OBJ".to_string(),
                    bearing_deg: 48.0,
                    is_primary: true,
                    distance_m: 145.0,
                },
                CompassMarker {
                    label: "CACHE".to_string(),
                    bearing_deg: 355.0,
                    is_primary: false,
                    distance_m: 62.0,
                },
            ],
            pings: vec![SquadPing {
                id: 1,
                owner_slot: 0,
                kind_id: "target".to_string(),
                is_alert: true,
                label: "TARGET".to_string(),
                bearing_deg: 68.0,
                distance_m: 84.0,
                remaining_s: 24.0,
                max_lifetime_s: 30.0,
            }],
            ping_config: PingConfig::default(),
            ping_catalog: PingCatalog::default(),
            subtitle: Some(SubtitleEntry::new(
                "DISPATCH",
                "Weather front approaching from the north ridge. Seek shelter before dusk.",
                true,
            )),
            subtitle_size: SubtitleSize::Medium,
            subtitle_bg_alpha: 0.78,
            subtitle_config: SubtitleConfig::default(),
            layout: HudLayoutConfig::default(),
            fade: HudFadeController::default(),
            pulse_phase_s: 0.0,
        }
    }
}

impl HudState {
    /// Show a subtitle whose on-screen time follows this HUD's `subtitle_config`
    /// (so a game's `seconds_per_char` and `min_duration_s` take effect).
    pub fn show_subtitle(&mut self, speaker: impl Into<String>, text: impl Into<String>, is_radio: bool) {
        self.subtitle = Some(SubtitleEntry::with_config(speaker, text, is_radio, &self.subtitle_config));
    }

    pub fn add_ping(&mut self, ping: SquadPing) {
        let max_per_player = self.ping_config.max_per_player.max(1);
        let max_total = self.ping_config.max_total.max(max_per_player);
        let owner_count = self
            .pings
            .iter()
            .filter(|p| p.owner_slot == ping.owner_slot)
            .count();
        if owner_count >= max_per_player {
            if let Some(pos) = self
                .pings
                .iter()
                .position(|p| p.owner_slot == ping.owner_slot)
            {
                self.pings.remove(pos);
            }
        }
        if self.pings.len() >= max_total {
            self.pings.remove(0);
        }
        self.pings.push(ping);
        self.fade.on_ping();
    }

    pub fn tick(&mut self, dt: f32) {
        self.pulse_phase_s += dt;
        self.pings.retain_mut(|p| {
            p.remaining_s -= dt;
            p.remaining_s > 0.0
        });
        if let Some(sub) = &mut self.subtitle {
            sub.remaining_s -= dt;
            if sub.remaining_s <= 0.0 {
                self.subtitle = None;
            }
        }
        self.fade.tick(
            dt,
            self.stamina,
            self.bleeding,
            self.interact_verb.is_some(),
        );
    }
}

fn wrap_bearing_delta(target_deg: f32, viewer_deg: f32) -> f32 {
    let mut d = (target_deg - viewer_deg + 540.0).rem_euclid(360.0) - 180.0;
    if d < -180.0 {
        d += 360.0;
    }
    d
}

fn player_slot_color(slot: u8) -> [f32; 4] {
    match slot % 4 {
        0 => [0.32, 0.58, 0.89, 1.0],
        1 => [0.88, 0.72, 0.28, 1.0],
        2 => [0.31, 0.72, 0.47, 1.0],
        _ => [0.80, 0.48, 0.76, 1.0],
    }
}

/// Emit all HUD widgets directly into `draw_list` at `(vw, vh, dpi_scale)`.
#[allow(clippy::too_many_arguments)]
pub fn emit_hud_overlay(
    hud: &HudState,
    theme: &UiTheme,
    vw: f32,
    vh: f32,
    dpi_scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let scale = (vh / 1080.0) * dpi_scale.max(0.5) * theme.hud_scale.clamp(0.5, 2.0);
    out.set_clip(None);

    // 1. 180-degree Compass Strip (top center)
    let c_alpha = hud.fade.compass.alpha;
    if c_alpha > 0.01 {
        let strip_w = vw * 0.38;
        let strip_h = 40.0 * scale;
        let sx = (vw - strip_w) * 0.5;
        let sy = vh * hud.layout.compass_y_norm.clamp(0.01, 0.25);

        // High-contrast backing plate for readability over bright sky
        out.push_rect(
            [sx, sy, strip_w, strip_h],
            [0.04, 0.05, 0.07, 0.78 * c_alpha],
            [0.45, 0.52, 0.60, 0.48 * c_alpha],
            1.2 * scale,
            4.0 * scale,
        );
        // Center bearing caret
        let center_x = sx + strip_w * 0.5;
        let mut white = theme.map_color(theme.text_primary);
        white[3] *= c_alpha;
        out.push_rect(
            [center_x - 1.5 * scale, sy, 3.0 * scale, 10.0 * scale],
            white,
            [0.0; 4],
            0.0,
            0.0,
        );

        let bearing_int = hud.bearing_deg.rem_euclid(360.0);
        let first_tick = ((bearing_int - 90.0) / 5.0).floor() as i32 * 5;
        for deg_i in (first_tick..=first_tick + 185).step_by(5) {
            let rel = deg_i as f32 - bearing_int;
            if rel.abs() > 90.0 {
                continue;
            }
            let tx = center_x + (rel / 90.0) * (strip_w * 0.48);
            let norm_deg = deg_i.rem_euclid(360);
            let is_cardinal = norm_deg % 90 == 0;
            let is_inter = norm_deg % 45 == 0;
            let tick_h = if is_cardinal {
                11.0 * scale
            } else if is_inter {
                8.0 * scale
            } else {
                4.5 * scale
            };
            let mut tc = white;
            tc[3] *= if is_cardinal { 0.95 } else { 0.62 };
            out.push_rect(
                [tx - 0.75 * scale, sy + 4.0 * scale, 1.5 * scale, tick_h],
                tc,
                [0.0; 4],
                0.0,
                0.0,
            );
            let label = match norm_deg {
                0 => Some("N"),
                45 => Some("NE"),
                90 => Some("E"),
                135 => Some("SE"),
                180 => Some("S"),
                225 => Some("SW"),
                270 => Some("W"),
                315 => Some("NW"),
                _ => None,
            };
            if let Some(lbl) = label {
                let sz = (if is_cardinal { 15.0 } else { 12.0 }) * scale;
                // Subtle drop-shadow for crisp contrast over bright skies
                out.push_text(
                    fonts,
                    atlas,
                    tx - 9.0 * scale,
                    sy + 18.0 * scale,
                    sz,
                    [0.0, 0.0, 0.0, 0.75 * c_alpha],
                    lbl,
                    Some(22.0 * scale),
                    Some(1),
                    TextAlign::Center,
                );
                out.push_text(
                    fonts,
                    atlas,
                    tx - 10.0 * scale,
                    sy + 17.0 * scale,
                    sz,
                    tc,
                    lbl,
                    Some(22.0 * scale),
                    Some(1),
                    TextAlign::Center,
                );
            }
        }

        // Objective markers on compass
        for m in &hud.compass_markers {
            let delta = wrap_bearing_delta(m.bearing_deg, bearing_int);
            let clamped = delta.clamp(-90.0, 90.0);
            let mx = center_x + (clamped / 90.0) * (strip_w * 0.48);
            let mut col = if m.is_primary {
                theme.map_color(theme.text_primary)
            } else {
                theme.map_color(theme.accent_warning)
            };
            col[3] *= c_alpha;
            let sz = if delta.abs() > 90.0 {
                7.0 * scale
            } else {
                10.0 * scale
            };
            out.push_rect(
                [mx - sz * 0.5, sy + strip_h - sz - 3.0 * scale, sz, sz],
                col,
                [0.05, 0.06, 0.07, 0.85 * c_alpha],
                1.0 * scale,
                1.5 * scale,
            );
        }

        // Squad pings on compass
        for p in &hud.pings {
            let fade_tail = (p.remaining_s / 3.0).clamp(0.0, 1.0);
            let delta = wrap_bearing_delta(p.bearing_deg, bearing_int).clamp(-90.0, 90.0);
            let px = center_x + (delta / 90.0) * (strip_w * 0.48);
            let is_alert = p.is_alert
                || hud.ping_catalog.find(&p.kind_id).is_some_and(|k| k.is_alert);
            let mut col = if is_alert {
                theme.map_color(theme.accent_danger)
            } else {
                theme.map_color(player_slot_color(p.owner_slot))
            };
            col[3] *= c_alpha * fade_tail.max(0.35);
            out.push_rect(
                [px - 5.0 * scale, sy - 6.0 * scale, 10.0 * scale, 10.0 * scale],
                col,
                [0.05, 0.06, 0.07, 0.9 * c_alpha],
                1.2 * scale,
                5.0 * scale,
            );
        }
    }

    // 2. Ammo Readout (data-driven bottom-right anchor)
    let a_alpha = hud.fade.ammo.alpha;
    if a_alpha > 0.01 {
        let box_w = 188.0 * scale;
        let box_h = 72.0 * scale;
        let ax = vw * hud.layout.ammo_anchor_norm[0].clamp(0.2, 0.99) - box_w;
        let ay = vh * hud.layout.ammo_anchor_norm[1].clamp(0.2, 0.99) - box_h;

        let mag_ratio = if hud.ammo_mag_cap > 0 {
            hud.ammo_mag as f32 / hud.ammo_mag_cap as f32
        } else {
            1.0
        };
        let mut num_col = if hud.ammo_mag == 0 {
            theme.map_color(theme.accent_danger)
        } else if mag_ratio <= 0.25 {
            theme.map_color(theme.accent_warning)
        } else {
            theme.map_color(theme.text_primary)
        };
        num_col[3] *= a_alpha;
        let mut sub_col = theme.map_color(theme.text_secondary);
        sub_col[3] *= a_alpha;

        out.push_rect(
            [ax, ay, box_w, box_h],
            [0.04, 0.05, 0.07, 0.80 * a_alpha],
            [0.42, 0.48, 0.56, 0.50 * a_alpha],
            1.2 * scale,
            4.0 * scale,
        );
        out.push_text(
            fonts,
            atlas,
            ax + 10.0 * scale,
            ay + 7.0 * scale,
            13.0 * scale,
            sub_col,
            &format!("{}  |  OPTIC", hud.fire_mode),
            Some(box_w - 20.0 * scale),
            Some(1),
            TextAlign::Right,
        );
        // Drop shadow + foreground number
        out.push_text(
            fonts,
            atlas,
            ax + 11.0 * scale,
            ay + 27.0 * scale,
            34.0 * scale,
            [0.0, 0.0, 0.0, 0.70 * a_alpha],
            &format!("{} / {}", hud.ammo_mag, hud.ammo_reserve),
            Some(box_w - 20.0 * scale),
            Some(1),
            TextAlign::Right,
        );
        out.push_text(
            fonts,
            atlas,
            ax + 10.0 * scale,
            ay + 26.0 * scale,
            34.0 * scale,
            num_col,
            &format!("{} / {}", hud.ammo_mag, hud.ammo_reserve),
            Some(box_w - 20.0 * scale),
            Some(1),
            TextAlign::Right,
        );
    }

    // 3. Health Bar + Status Indicator (data-driven bottom-left anchor, readable over bright sky)
    let h_alpha = hud.fade.health.alpha;
    if h_alpha > 0.01 {
        let hx = vw * hud.layout.health_anchor_norm[0].clamp(0.01, 0.8);
        let hy = vh * hud.layout.health_anchor_norm[1].clamp(0.2, 0.99);
        let plate_w = 216.0 * scale;
        let plate_h = 44.0 * scale;
        let plate_y = hy - plate_h;

        out.push_rect(
            [hx, plate_y, plate_w, plate_h],
            [0.04, 0.05, 0.07, 0.82 * h_alpha],
            [0.42, 0.48, 0.56, 0.50 * h_alpha],
            1.2 * scale,
            4.0 * scale,
        );

        let mut lbl_col = theme.map_color(theme.text_primary);
        lbl_col[3] *= h_alpha;
        out.push_text(
            fonts,
            atlas,
            hx + 10.0 * scale,
            plate_y + 6.0 * scale,
            13.0 * scale,
            lbl_col,
            &format!("HEALTH  {:.0}%", (hud.health / hud.max_health.max(1.0) * 100.0).clamp(0.0, 100.0)),
            Some(plate_w - 20.0 * scale),
            Some(1),
            TextAlign::Left,
        );

        let bx = hx + 10.0 * scale;
        let by = plate_y + 26.0 * scale;
        let hw = plate_w - 20.0 * scale;
        let hh = 10.0 * scale;
        let frac = (hud.health / hud.max_health.max(1.0)).clamp(0.0, 1.0);
        let mut bar_col = if hud.health < 30.0 {
            theme.map_color(theme.accent_danger)
        } else {
            theme.map_color(theme.accent_positive)
        };
        bar_col[3] *= h_alpha;
        out.push_rect(
            [bx, by, hw, hh],
            [0.14, 0.16, 0.20, 0.95 * h_alpha],
            [0.45, 0.52, 0.60, 0.65 * h_alpha],
            1.0 * scale,
            2.0 * scale,
        );
        if frac > 0.001 {
            out.push_rect([bx, by, hw * frac, hh], bar_col, [0.0; 4], 0.0, 2.0 * scale);
        }
        if hud.bleeding {
            let pulse = 0.55 + 0.45 * (hud.pulse_phase_s * std::f32::consts::TAU).sin();
            let mut bcol = theme.map_color(theme.accent_danger);
            bcol[3] *= h_alpha * pulse;
            out.push_rect(
                [hx + plate_w - 22.0 * scale, plate_y + 6.0 * scale, 12.0 * scale, 12.0 * scale],
                bcol,
                [0.05, 0.05, 0.05, 0.9 * h_alpha],
                1.0 * scale,
                6.0 * scale,
            );
        }
    }

    // 4. Stamina Radial Arc & Hip-Fire Crosshair Dot (screen center)
    let cx = vw * 0.5;
    let cy = vh * 0.5;
    out.push_rect(
        [cx - 2.0 * scale, cy - 2.0 * scale, 4.0 * scale, 4.0 * scale],
        [0.94, 0.95, 0.97, 0.90],
        [0.0, 0.0, 0.0, 0.75],
        0.8 * scale,
        2.0 * scale,
    );
    let s_alpha = hud.fade.stamina.alpha;
    if s_alpha > 0.01 {
        let r = 30.0 * scale;
        let mut sc = theme.map_color(theme.accent_primary);
        sc[3] *= 0.88 * s_alpha;
        out.push_radial_arc(
            [cx - r, cy - r, r * 2.0, r * 2.0],
            hud.stamina,
            -90.0,
            360.0,
            3.5 * scale,
            sc,
            [0.05, 0.06, 0.08, 0.45 * s_alpha],
        );
    }

    // 5. Interaction Prompt (center, below crosshair)
    let p_alpha = hud.fade.prompt.alpha;
    if p_alpha > 0.01 {
        if let Some(verb) = &hud.interact_verb {
            let py = cy + vh * 0.08;
            let pw = 260.0 * scale;
            let ph = 38.0 * scale;
            let px = cx - pw * 0.5;
            out.push_rect(
                [px, py, pw, ph],
                [0.04, 0.05, 0.07, 0.84 * p_alpha],
                [0.48, 0.54, 0.62, 0.55 * p_alpha],
                1.2 * scale,
                4.0 * scale,
            );
            // Key/button glyph cap
            let cap_sz = 26.0 * scale;
            out.push_rect(
                [px + 8.0 * scale, py + 6.0 * scale, cap_sz, cap_sz],
                [0.16, 0.20, 0.25, 0.96 * p_alpha],
                theme.map_color(theme.accent_warning),
                1.2 * scale,
                4.0 * scale,
            );
            let mut tcol = theme.map_color(theme.text_primary);
            tcol[3] *= p_alpha;
            out.push_text(
                fonts,
                atlas,
                px + 8.0 * scale,
                py + 9.0 * scale,
                16.0 * scale,
                tcol,
                &hud.interact_glyph,
                Some(cap_sz),
                Some(1),
                TextAlign::Center,
            );
            out.push_text(
                fonts,
                atlas,
                px + 44.0 * scale,
                py + 10.0 * scale,
                16.0 * scale,
                tcol,
                verb,
                Some(pw - 56.0 * scale),
                Some(1),
                TextAlign::Left,
            );
            if hud.interact_hold_progress > 0.01 {
                out.push_radial_arc(
                    [px + 4.0 * scale, py + 2.0 * scale, 34.0 * scale, 34.0 * scale],
                    hud.interact_hold_progress,
                    -90.0,
                    360.0,
                    2.5 * scale,
                    theme.map_color(theme.accent_warning),
                    [1.0, 1.0, 1.0, 0.15 * p_alpha],
                );
            }
        }
    }

    // 6. Subtitles (data-driven bottom center & wrapping limits)
    if let Some(sub) = &hud.subtitle {
        let lines = sub.wrapped_lines_with(&hud.subtitle_config);
        if !lines.is_empty() {
            let fpx = hud.subtitle_size.font_px() * scale;
            let box_w = 720.0 * scale;
            let line_h = fpx * 1.25;
            let box_h = (lines.len() as f32 * line_h) + 30.0 * scale;
            let bx = (vw - box_w) * 0.5;
            let by = vh * hud.subtitle_config.y_norm.clamp(0.5, 0.96) - box_h * 0.5;
            out.push_rect(
                [bx, by, box_w, box_h],
                [0.02, 0.03, 0.04, hud.subtitle_bg_alpha.clamp(0.0, 0.95)],
                [0.36, 0.42, 0.50, 0.45],
                1.2 * scale,
                4.0 * scale,
            );
            let header = if sub.is_radio {
                format!("{} (radio)", sub.speaker)
            } else {
                sub.speaker.clone()
            };
            out.push_text(
                fonts,
                atlas,
                bx + 12.0 * scale,
                by + 6.0 * scale,
                (fpx * 0.65).max(12.0 * scale),
                theme.map_color(sub.speaker_color),
                &header,
                Some(box_w - 24.0 * scale),
                Some(1),
                TextAlign::Center,
            );
            for (i, line) in lines.iter().enumerate() {
                out.push_text(
                    fonts,
                    atlas,
                    bx + 12.0 * scale,
                    by + 25.0 * scale + i as f32 * line_h,
                    fpx * 0.82,
                    theme.map_color(theme.text_primary),
                    line,
                    Some(box_w - 24.0 * scale),
                    Some(1),
                    TextAlign::Center,
                );
            }
        }
    }
}

// ============================================================================
// 2. Radial Wheel Widget
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RadialWheelState {
    pub title: String,
    pub open: bool,
    pub slices: Vec<String>,
    pub selected_index: Option<usize>,
    pub deadzone: f32,
}

impl Default for RadialWheelState {
    fn default() -> Self {
        Self {
            title: "QUICK WHEEL".to_string(),
            open: false,
            slices: vec![
                "Bandage".to_string(),
                "Medkit".to_string(),
                "Flare".to_string(),
                "Regroup".to_string(),
                "Need Ammo".to_string(),
                "Hold Here".to_string(),
            ],
            selected_index: None,
            deadzone: 0.22,
        }
    }
}

impl RadialWheelState {
    /// Update hovered slice from a normalized 2D vector `[-1, 1]` (mouse offset or gamepad stick).
    pub fn update_direction(&mut self, dx: f32, dy: f32) -> Option<usize> {
        if self.slices.is_empty() || !dx.is_finite() || !dy.is_finite() {
            self.selected_index = None;
            return None;
        }
        let mag = (dx * dx + dy * dy).sqrt();
        if mag < self.deadzone {
            self.selected_index = None;
            return None;
        }
        // Angle 0 at top (-Y in screen space, or +Y on stick), clockwise.
        let ang = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU);
        let n = self.slices.len();
        let sector = ((ang / std::f32::consts::TAU) * n as f32 + 0.5).floor() as usize % n;
        self.selected_index = Some(sector);
        Some(sector)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_radial_wheel(
    wheel: &RadialWheelState,
    theme: &UiTheme,
    center: [f32; 2],
    radius_px: f32,
    scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let n = wheel.slices.len().max(1);
    let r = radius_px * scale;
    let [cx, cy] = center;
    out.push_radial_arc(
        [cx - r, cy - r, r * 2.0, r * 2.0],
        1.0,
        0.0,
        360.0,
        r * 0.55,
        [0.07, 0.08, 0.09, 0.85],
        [0.0; 4],
    );

    let sweep = 360.0 / n as f32;
    for (i, label) in wheel.slices.iter().enumerate() {
        let start_deg = -90.0 + i as f32 * sweep - sweep * 0.5;
        let is_sel = wheel.selected_index == Some(i);
        if is_sel {
            out.push_radial_arc(
                [cx - r, cy - r, r * 2.0, r * 2.0],
                1.0,
                start_deg,
                sweep - 2.0,
                r * 0.55,
                [0.89, 0.69, 0.35, 0.55],
                [0.0; 4],
            );
        }
        let mid_rad = (start_deg + sweep * 0.5).to_radians();
        let lr = r * 0.72;
        let lx = cx + mid_rad.cos() * lr - 46.0 * scale;
        let ly = cy + mid_rad.sin() * lr - 10.0 * scale;
        out.push_text(
            fonts,
            atlas,
            lx,
            ly,
            14.0 * scale,
            if is_sel {
                theme.map_color(theme.accent_warning)
            } else {
                theme.map_color(theme.text_primary)
            },
            label,
            Some(92.0 * scale),
            Some(1),
            TextAlign::Center,
        );
    }

    let center_lbl = wheel
        .selected_index
        .and_then(|i| wheel.slices.get(i))
        .map(String::as_str)
        .unwrap_or(&wheel.title);
    out.push_text(
        fonts,
        atlas,
        cx - 56.0 * scale,
        cy - 9.0 * scale,
        14.0 * scale,
        theme.map_color(theme.text_primary),
        center_lbl,
        Some(112.0 * scale),
        Some(1),
        TextAlign::Center,
    );
}

// ============================================================================
// 3. Slot Inventory Grid with Multi-Cell Items & Drag-and-Drop
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InventoryItem {
    pub id: String,
    pub name: String,
    pub category: String,
    pub grid_pos: [u32; 2],   // [col, row]
    pub size_cells: [u32; 2], // [cols, rows]
    pub count: u32,
    pub max_stack: u32,
    pub weight_each_kg: f32,
    pub stats: Vec<(String, String, f32)>, // (label, value_text, bar_frac 0..1)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct InventoryWidgetState {
    pub cols: u32,
    pub rows: u32,
    pub max_weight_kg: f32,
    pub gear_slots: Vec<(String, Option<String>)>,
    pub items: Vec<InventoryItem>,
    pub selected_item_id: Option<String>,
    pub last_action_log: String,
}

impl Default for InventoryWidgetState {
    fn default() -> Self {
        Self::demo()
    }
}

impl InventoryWidgetState {
    pub fn demo() -> Self {
        Self {
            cols: 5,
            rows: 4,
            max_weight_kg: 30.0,
            gear_slots: vec![
                ("PRIMARY".to_string(), Some("Utility Carbine".to_string())),
                ("SECONDARY".to_string(), Some("Sidearm".to_string())),
                ("ARMOR".to_string(), Some("Standard Vest".to_string())),
                ("UTILITY".to_string(), Some("Field Pack".to_string())),
            ],
            items: vec![
                InventoryItem {
                    id: "ammo_mag_1".to_string(),
                    name: "AMMO MAG".to_string(),
                    category: "Ammunition".to_string(),
                    grid_pos: [0, 0],
                    size_cells: [1, 2],
                    count: 30,
                    max_stack: 30,
                    weight_each_kg: 0.04,
                    stats: vec![
                        ("CAPACITY".to_string(), "30 RDS".to_string(), 1.0),
                        ("WEIGHT".to_string(), "1.2 KG".to_string(), 0.25),
                    ],
                },
                InventoryItem {
                    id: "bandage_1".to_string(),
                    name: "BANDAGE".to_string(),
                    category: "Medical".to_string(),
                    grid_pos: [2, 0],
                    size_cells: [1, 1],
                    count: 2,
                    max_stack: 5,
                    weight_each_kg: 0.2,
                    stats: vec![
                        ("USE TIME".to_string(), "2.5s".to_string(), 0.5),
                        ("BLEED STOP".to_string(), "100%".to_string(), 1.0),
                    ],
                },
                InventoryItem {
                    id: "medkit_1".to_string(),
                    name: "MEDICAL KIT".to_string(),
                    category: "Medical".to_string(),
                    grid_pos: [3, 0],
                    size_cells: [2, 1],
                    count: 1,
                    max_stack: 1,
                    weight_each_kg: 1.4,
                    stats: vec![
                        ("USE TIME".to_string(), "3.0s".to_string(), 0.6),
                        ("HP RESTORE".to_string(), "+100".to_string(), 1.0),
                        ("BLEED RESIST".to_string(), "+80%".to_string(), 0.8),
                    ],
                },
                InventoryItem {
                    id: "timber_1".to_string(),
                    name: "PINE LOGS".to_string(),
                    category: "Building".to_string(),
                    grid_pos: [0, 2],
                    size_cells: [2, 1],
                    count: 4,
                    max_stack: 6,
                    weight_each_kg: 2.8,
                    stats: vec![
                        ("TIER".to_string(), "TIER 1".to_string(), 0.25),
                        ("WEIGHT".to_string(), "11.2 KG".to_string(), 0.72),
                    ],
                },
                InventoryItem {
                    id: "nails_1".to_string(),
                    name: "IRON NAILS".to_string(),
                    category: "Building".to_string(),
                    grid_pos: [3, 2],
                    size_cells: [1, 1],
                    count: 15,
                    max_stack: 50,
                    weight_each_kg: 0.05,
                    stats: vec![("COUNT".to_string(), "15 / 50".to_string(), 0.3)],
                },
                InventoryItem {
                    id: "ration_1".to_string(),
                    name: "RATION PACK".to_string(),
                    category: "Provisions".to_string(),
                    grid_pos: [4, 2],
                    size_cells: [1, 1],
                    count: 2,
                    max_stack: 4,
                    weight_each_kg: 0.65,
                    stats: vec![("BUFF".to_string(), "20 MIN".to_string(), 0.65)],
                },
            ],
            selected_item_id: Some("medkit_1".to_string()),
            last_action_log: "Ready".to_string(),
        }
    }

    pub fn total_weight_kg(&self) -> f32 {
        self.items
            .iter()
            .map(|it| it.weight_each_kg * it.count as f32)
            .sum()
    }

    pub fn can_place(&self, ignore_id: Option<&str>, pos: [u32; 2], size: [u32; 2]) -> bool {
        if pos[0] + size[0] > self.cols || pos[1] + size[1] > self.rows {
            return false;
        }
        for it in &self.items {
            if ignore_id == Some(it.id.as_str()) {
                continue;
            }
            let overlap_x = pos[0] < it.grid_pos[0] + it.size_cells[0]
                && pos[0] + size[0] > it.grid_pos[0];
            let overlap_y = pos[1] < it.grid_pos[1] + it.size_cells[1]
                && pos[1] + size[1] > it.grid_pos[1];
            if overlap_x && overlap_y {
                return false;
            }
        }
        true
    }

    /// Move item via drag-and-drop to `[target_col, target_row]`. Rejects out-of-bounds or collision.
    pub fn move_item(&mut self, item_id: &str, target: [u32; 2]) -> Result<(), String> {
        let idx = self
            .items
            .iter()
            .position(|i| i.id == item_id)
            .ok_or_else(|| format!("item '{item_id}' not found"))?;
        let size = self.items[idx].size_cells;
        if !self.can_place(Some(item_id), target, size) {
            return Err(format!(
                "cannot place '{}' ({}x{}) at ({}, {}): out of bounds or occupied",
                item_id, size[0], size[1], target[0], target[1]
            ));
        }
        self.items[idx].grid_pos = target;
        self.selected_item_id = Some(item_id.to_string());
        self.last_action_log = format!(
            "Moved {} to slot ({}, {})",
            self.items[idx].name, target[0], target[1]
        );
        Ok(())
    }

    pub fn rotate_item(&mut self, item_id: &str) -> Result<(), String> {
        let idx = self
            .items
            .iter()
            .position(|i| i.id == item_id)
            .ok_or_else(|| format!("item '{item_id}' not found"))?;
        let pos = self.items[idx].grid_pos;
        let rot = [self.items[idx].size_cells[1], self.items[idx].size_cells[0]];
        if !self.can_place(Some(item_id), pos, rot) {
            return Err("cannot rotate item in current position".to_string());
        }
        self.items[idx].size_cells = rot;
        Ok(())
    }

    pub fn split_stack(&mut self, item_id: &str, target: [u32; 2]) -> Result<String, String> {
        let idx = self
            .items
            .iter()
            .position(|i| i.id == item_id)
            .ok_or_else(|| format!("item '{item_id}' not found"))?;
        if self.items[idx].count < 2 {
            return Err("stack size < 2 cannot be split".to_string());
        }
        let size = self.items[idx].size_cells;
        if !self.can_place(None, target, size) {
            return Err("target slot occupied for split stack".to_string());
        }
        let half = self.items[idx].count / 2;
        self.items[idx].count -= half;
        let mut clone = self.items[idx].clone();
        clone.id = format!("{}_split_{}_{}", clone.id, target[0], target[1]);
        clone.count = half;
        clone.grid_pos = target;
        let new_id = clone.id.clone();
        self.items.push(clone);
        Ok(new_id)
    }
}

/// Emit the 3-column inventory screen (Equipment | Multi-Cell Grid | Item Details + Carry Weight).
#[allow(clippy::too_many_arguments)]
pub fn emit_inventory_screen(
    inv: &InventoryWidgetState,
    rt: &mut UiRuntime,
    theme: &UiTheme,
    vw: f32,
    vh: f32,
    dpi_scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let scale = (vh / 1080.0) * dpi_scale.max(0.5);
    out.set_clip(None);

    // Dimmed backdrop over 3D world
    out.push_rect([0.0, 0.0, vw, vh], [0.03, 0.04, 0.05, 0.72], [0.0; 4], 0.0, 0.0);

    let margin = 48.0 * scale;
    let gap = 28.0 * scale;
    let top_y = 64.0 * scale;
    let bottom_h = 74.0 * scale;
    let body_h = vh - top_y - bottom_h - margin;
    let avail_w = vw - margin * 2.0 - gap * 2.0;
    let col_left_w = avail_w * 0.30;
    let col_mid_w = avail_w * 0.42;
    let col_right_w = avail_w * 0.28;

    let left_x = margin;
    let mid_x = left_x + col_left_w + gap;
    let right_x = mid_x + col_mid_w + gap;

    // Column headers
    let h_col = theme.map_color(theme.text_primary);
    let s_col = theme.map_color(theme.text_secondary);
    out.push_text(fonts, atlas, left_x, top_y - 34.0 * scale, 22.0 * scale, h_col, "STATUS & EQUIPMENT", None, Some(1), TextAlign::Left);
    out.push_text(fonts, atlas, mid_x, top_y - 34.0 * scale, 22.0 * scale, h_col, "BACKPACK INVENTORY", None, Some(1), TextAlign::Left);
    out.push_text(fonts, atlas, right_x, top_y - 34.0 * scale, 22.0 * scale, h_col, "ITEM DETAILS", None, Some(1), TextAlign::Left);

    // Left panel: Equipment slots (dynamic layout for any configured slot count)
    out.push_rect([left_x, top_y, col_left_w, body_h], theme.panel_bg, theme.panel_border, 1.0 * scale, 4.0 * scale);
    let gear_n = inv.gear_slots.len().max(1);
    let gear_cols = if gear_n <= 4 { 1 } else { 2 };
    let gear_rows = gear_n.div_ceil(gear_cols);
    let slot_gap = 14.0 * scale;
    let slot_w = (col_left_w - 36.0 * scale - slot_gap * (gear_cols - 1) as f32) / gear_cols as f32;
    let slot_h = ((body_h - 48.0 * scale) - slot_gap * (gear_rows - 1) as f32) / gear_rows as f32;
    for (i, (slot_name, equipped)) in inv.gear_slots.iter().enumerate() {
        let col = i / gear_rows;
        let row = i % gear_rows;
        let sx = left_x + 18.0 * scale + col as f32 * (slot_w + slot_gap);
        let sy = top_y + 24.0 * scale + row as f32 * (slot_h + slot_gap);
        out.push_rect([sx, sy, slot_w, slot_h], [0.06, 0.07, 0.08, 0.85], theme.panel_border, 1.0 * scale, 3.0 * scale);
        out.push_text(fonts, atlas, sx + 8.0 * scale, sy + 6.0 * scale, 12.0 * scale, s_col, slot_name, Some(slot_w - 16.0 * scale), Some(1), TextAlign::Left);
        if let Some(eq) = equipped {
            out.push_text(fonts, atlas, sx + 8.0 * scale, sy + slot_h * 0.45, 14.0 * scale, h_col, eq, Some(slot_w - 16.0 * scale), Some(2), TextAlign::Left);
        }
    }

    // Center panel: Multi-Cell Backpack Grid
    out.push_rect([mid_x, top_y, col_mid_w, body_h], theme.panel_bg, theme.panel_border, 1.0 * scale, 4.0 * scale);
    out.push_text(
        fonts,
        atlas,
        mid_x + 18.0 * scale,
        top_y + 14.0 * scale,
        14.0 * scale,
        s_col,
        &format!("BACKPACK ({} SLOTS)  |  {}", inv.cols * inv.rows, inv.last_action_log),
        Some(col_mid_w - 36.0 * scale),
        Some(1),
        TextAlign::Left,
    );

    let grid_pad = 18.0 * scale;
    let grid_x = mid_x + grid_pad;
    let grid_y = top_y + 46.0 * scale;
    let cell_gap = 8.0 * scale;
    let cell_w = ((col_mid_w - grid_pad * 2.0) - cell_gap * (inv.cols - 1) as f32) / inv.cols as f32;
    let cell_h = ((body_h - 68.0 * scale) - cell_gap * (inv.rows - 1) as f32) / inv.rows as f32;

    for r in 0..inv.rows {
        for c in 0..inv.cols {
            let cx = grid_x + c as f32 * (cell_w + cell_gap);
            let cy = grid_y + r as f32 * (cell_h + cell_gap);
            let slot_id = format!("inv_slot_{c}_{r}");
            let rect = ResolvedRect { x: cx, y: cy, w: cell_w, h: cell_h };
            rt.rects_by_id.insert(slot_id.clone(), rect);
            rt.resolved.push(ResolvedNodeInfo {
                id: slot_id,
                rect,
                visible: true,
                focusable: true,
                draggable: false,
                drop_target: true,
                z_index: 1,
                clip: None,
            });
            out.push_rect(
                [cx, cy, cell_w, cell_h],
                [0.055, 0.065, 0.075, 0.78],
                [0.36, 0.40, 0.43, 0.40],
                1.0 * scale,
                2.0 * scale,
            );
        }
    }

    for it in &inv.items {
        let ix = grid_x + it.grid_pos[0] as f32 * (cell_w + cell_gap);
        let iy = grid_y + it.grid_pos[1] as f32 * (cell_h + cell_gap);
        let iw = it.size_cells[0] as f32 * cell_w + (it.size_cells[0] - 1) as f32 * cell_gap;
        let ih = it.size_cells[1] as f32 * cell_h + (it.size_cells[1] - 1) as f32 * cell_gap;
        let selected = inv.selected_item_id.as_deref() == Some(it.id.as_str());
        let item_id_str = format!("inv_item_{}", it.id);
        let hovered = rt.hovered_id.as_deref() == Some(item_id_str.as_str());
        let border = if selected {
            theme.map_color(theme.accent_warning)
        } else if hovered {
            theme.map_color(theme.focus_ring)
        } else {
            [0.45, 0.50, 0.56, 0.78]
        };
        out.push_rect(
            [ix, iy, iw, ih],
            if hovered { [0.16, 0.19, 0.23, 0.96] } else { [0.11, 0.13, 0.16, 0.94] },
            border,
            (if selected || hovered { 2.0 } else { 1.2 }) * scale,
            3.0 * scale,
        );
        out.push_text(
            fonts,
            atlas,
            ix + 8.0 * scale,
            iy + 8.0 * scale,
            13.0 * scale,
            h_col,
            &it.name,
            Some(iw - 16.0 * scale),
            Some(2),
            TextAlign::Left,
        );
        if it.count > 1 {
            out.push_text(
                fonts,
                atlas,
                ix + 8.0 * scale,
                iy + ih - 24.0 * scale,
                14.0 * scale,
                theme.map_color(theme.accent_warning),
                &format!("x{}", it.count),
                Some(iw - 16.0 * scale),
                Some(1),
                TextAlign::Right,
            );
        }
        let item_rect = ResolvedRect { x: ix, y: iy, w: iw, h: ih };
        rt.rects_by_id.insert(format!("inv_item_{}", it.id), item_rect);
        rt.resolved.push(ResolvedNodeInfo {
            id: format!("inv_item_{}", it.id),
            rect: item_rect,
            visible: true,
            focusable: true,
            draggable: true,
            drop_target: false,
            z_index: 2,
            clip: None,
        });
    }

    // Right panel: Item Details Card
    out.push_rect([right_x, top_y, col_right_w, body_h], theme.panel_bg, theme.panel_border, 1.0 * scale, 4.0 * scale);
    if let Some(sel) = inv
        .selected_item_id
        .as_deref()
        .and_then(|id| inv.items.iter().find(|i| i.id == id))
        .or_else(|| inv.items.first())
    {
        out.push_text(fonts, atlas, right_x + 18.0 * scale, top_y + 16.0 * scale, 13.0 * scale, s_col, "INSPECT ITEM", None, Some(1), TextAlign::Left);
        out.push_rect(
            [right_x + 18.0 * scale, top_y + 42.0 * scale, col_right_w - 36.0 * scale, 44.0 * scale],
            [0.16, 0.18, 0.17, 0.90],
            theme.panel_border,
            1.0 * scale,
            2.0 * scale,
        );
        out.push_text(fonts, atlas, right_x + 30.0 * scale, top_y + 52.0 * scale, 20.0 * scale, h_col, &sel.name, Some(col_right_w - 60.0 * scale), Some(1), TextAlign::Left);

        let mut sy = top_y + 120.0 * scale;
        for (label, val_txt, frac) in &sel.stats {
            out.push_text(fonts, atlas, right_x + 18.0 * scale, sy, 14.0 * scale, s_col, label, None, Some(1), TextAlign::Left);
            out.push_text(fonts, atlas, right_x + 18.0 * scale, sy, 14.0 * scale, h_col, val_txt, Some(col_right_w - 36.0 * scale), Some(1), TextAlign::Right);
            out.push_rect([right_x + 18.0 * scale, sy + 24.0 * scale, col_right_w - 36.0 * scale, 6.0 * scale], [1.0, 1.0, 1.0, 0.15], [0.0; 4], 0.0, 2.0 * scale);
            out.push_rect([right_x + 18.0 * scale, sy + 24.0 * scale, (col_right_w - 36.0 * scale) * frac.clamp(0.0, 1.0), 6.0 * scale], theme.map_color(theme.accent_primary), [0.0; 4], 0.0, 2.0 * scale);
            sy += 48.0 * scale;
        }

        // Action buttons: USE / DISCARD
        let btn_y = top_y + body_h - 62.0 * scale;
        let btn_w = (col_right_w - 48.0 * scale) * 0.5;
        let btn_h = 40.0 * scale;
        out.push_rect([right_x + 18.0 * scale, btn_y, btn_w, btn_h], [0.58, 0.45, 0.14, 0.90], theme.map_color(theme.accent_warning), 1.5 * scale, 3.0 * scale);
        out.push_text(fonts, atlas, right_x + 18.0 * scale, btn_y + 11.0 * scale, 16.0 * scale, h_col, "USE", Some(btn_w), Some(1), TextAlign::Center);

        out.push_rect([right_x + 30.0 * scale + btn_w, btn_y, btn_w, btn_h], [0.14, 0.15, 0.16, 0.90], theme.map_color(theme.accent_warning), 1.2 * scale, 3.0 * scale);
        out.push_text(fonts, atlas, right_x + 30.0 * scale + btn_w, btn_y + 11.0 * scale, 16.0 * scale, h_col, "DISCARD", Some(btn_w), Some(1), TextAlign::Center);
    }

    // Bottom Carry Weight Bar
    let wy = vh - bottom_h;
    let w_kg = inv.total_weight_kg();
    let w_frac = (w_kg / inv.max_weight_kg.max(1.0)).clamp(0.0, 1.0);
    let bar_w = vw - margin * 2.0;
    out.push_text(fonts, atlas, margin, wy, 18.0 * scale, h_col, "CARRY WEIGHT", None, Some(1), TextAlign::Left);
    out.push_text(
        fonts,
        atlas,
        margin,
        wy,
        18.0 * scale,
        theme.map_color(theme.accent_warning),
        &format!("{w_kg:.1} / {:.1} KG", inv.max_weight_kg),
        Some(bar_w),
        Some(1),
        TextAlign::Right,
    );
    out.push_rect([margin, wy + 28.0 * scale, bar_w, 12.0 * scale], [0.12, 0.13, 0.14, 0.9], theme.panel_border, 1.0 * scale, 3.0 * scale);
    let fill_col = if w_frac > 0.85 {
        theme.map_color(theme.accent_danger)
    } else if w_frac > 0.65 {
        theme.map_color(theme.accent_warning)
    } else {
        theme.map_color(theme.accent_positive)
    };
    out.push_rect([margin, wy + 28.0 * scale, bar_w * w_frac, 12.0 * scale], fill_col, [0.0; 4], 0.0, 3.0 * scale);
}

// ============================================================================
// 4. Filtered List & 5-Slot Crafting Queue
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CraftRecipeSpec {
    pub id: String,
    pub name: String,
    pub category: String,
    pub unlocked: bool,
    pub craft_time_s: f32,
    pub ingredients: Vec<(String, u32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CraftQueueJob {
    pub recipe_id: String,
    pub recipe_name: String,
    pub elapsed_s: f32,
    pub duration_s: f32,
    pub reserved_ingredients: Vec<(String, u32)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CraftingWidgetState {
    pub categories: Vec<String>,
    pub active_category: String,
    pub search_query: String,
    pub craftable_only: bool,
    pub recipes: Vec<CraftRecipeSpec>,
    pub stock: BTreeMap<String, u32>,
    pub selected_recipe_id: Option<String>,
    pub queue: Vec<CraftQueueJob>,
    pub max_queue: usize,
    pub completed_count: u32,
}

impl Default for CraftingWidgetState {
    fn default() -> Self {
        Self::demo()
    }
}

impl CraftingWidgetState {
    pub fn demo() -> Self {
        let mut stock = BTreeMap::new();
        stock.insert("Pine Logs".to_string(), 14);
        stock.insert("Rope".to_string(), 5);
        stock.insert("Iron Nails".to_string(), 18);
        stock.insert("Cloth Strip".to_string(), 6);
        Self {
            categories: vec![
                "Building".to_string(),
                "Medical".to_string(),
                "Tools".to_string(),
                "Ammunition".to_string(),
            ],
            active_category: "Building".to_string(),
            search_query: String::new(),
            craftable_only: false,
            recipes: vec![
                CraftRecipeSpec {
                    id: "wood_wall".to_string(),
                    name: "Timber Wall Section".to_string(),
                    category: "Building".to_string(),
                    unlocked: true,
                    craft_time_s: 4.0,
                    ingredients: vec![
                        ("Pine Logs".to_string(), 8),
                        ("Rope".to_string(), 3),
                        ("Iron Nails".to_string(), 10),
                    ],
                },
                CraftRecipeSpec {
                    id: "wood_door".to_string(),
                    name: "Reinforced Timber Door".to_string(),
                    category: "Building".to_string(),
                    unlocked: true,
                    craft_time_s: 5.0,
                    ingredients: vec![
                        ("Pine Logs".to_string(), 6),
                        ("Iron Nails".to_string(), 25),
                    ],
                },
                CraftRecipeSpec {
                    id: "metal_shelter".to_string(),
                    name: "Steel Shelter Frame".to_string(),
                    category: "Building".to_string(),
                    unlocked: false,
                    craft_time_s: 12.0,
                    ingredients: vec![("Steel Plate".to_string(), 10)],
                },
                CraftRecipeSpec {
                    id: "field_bandage".to_string(),
                    name: "Field Bandage".to_string(),
                    category: "Medical".to_string(),
                    unlocked: true,
                    craft_time_s: 2.0,
                    ingredients: vec![("Cloth Strip".to_string(), 2)],
                },
            ],
            stock,
            selected_recipe_id: Some("wood_wall".to_string()),
            queue: Vec::new(),
            max_queue: 4,
            completed_count: 0,
        }
    }

    pub fn can_craft(&self, r: &CraftRecipeSpec) -> bool {
        r.unlocked
            && r.ingredients
                .iter()
                .all(|(k, need)| self.stock.get(k).copied().unwrap_or(0) >= *need)
    }

    pub fn filtered_recipes(&self) -> Vec<&CraftRecipeSpec> {
        let q = self.search_query.to_ascii_lowercase();
        self.recipes
            .iter()
            .filter(|r| {
                (self.active_category.is_empty() || r.category == self.active_category)
                    && (q.is_empty() || r.name.to_ascii_lowercase().contains(&q))
                    && (!self.craftable_only || self.can_craft(r))
            })
            .collect()
    }

    pub fn enqueue(&mut self, recipe_id: &str) -> Result<(), String> {
        if self.queue.len() >= self.max_queue {
            return Err(format!("crafting queue is full (max {})", self.max_queue));
        }
        let r = self
            .recipes
            .iter()
            .find(|r| r.id == recipe_id)
            .cloned()
            .ok_or_else(|| format!("recipe '{recipe_id}' not found"))?;
        if !self.can_craft(&r) {
            return Err(format!("cannot craft '{}': locked or insufficient materials", r.name));
        }
        for (k, need) in &r.ingredients {
            if let Some(have) = self.stock.get_mut(k) {
                *have = have.saturating_sub(*need);
            }
        }
        self.queue.push(CraftQueueJob {
            recipe_id: r.id,
            recipe_name: r.name,
            elapsed_s: 0.0,
            duration_s: r.craft_time_s.max(0.1),
            reserved_ingredients: r.ingredients,
        });
        Ok(())
    }

    pub fn cancel_job(&mut self, index: usize) -> bool {
        if index >= self.queue.len() {
            return false;
        }
        let job = self.queue.remove(index);
        for (k, amt) in job.reserved_ingredients {
            *self.stock.entry(k).or_insert(0) += amt;
        }
        true
    }

    pub fn tick(&mut self, dt: f32) {
        if let Some(front) = self.queue.first_mut() {
            front.elapsed_s += dt;
            if front.elapsed_s >= front.duration_s {
                self.queue.remove(0);
                self.completed_count += 1;
            }
        }
    }
}

// ============================================================================
// 5. Map View with Zoom, Pan & Fog of War
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FogState {
    #[default]
    Unknown,
    Seen,
    Visited,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapMarker {
    pub label: String,
    pub norm_pos: [f32; 2], // [0..1, 0..1]
    pub color: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MapConfig {
    pub cols: usize,
    pub rows: usize,
    pub col_labels: Vec<String>,
    pub row_labels: Vec<String>,
}

impl Default for MapConfig {
    fn default() -> Self {
        Self {
            cols: 6,
            rows: 6,
            col_labels: (1..=6).map(|i| i.to_string()).collect(),
            row_labels: (0..6).map(|i| ((b'A' + i as u8) as char).to_string()).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MapWidgetState {
    pub config: MapConfig,
    pub fog: Vec<FogState>,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub player_norm_pos: [f32; 2],
    pub player_bearing_deg: f32,
    pub show_weather: bool,
    pub markers: Vec<MapMarker>,
}

impl Default for MapWidgetState {
    fn default() -> Self {
        Self::demo()
    }
}

impl MapWidgetState {
    pub fn with_config(config: MapConfig) -> Self {
        let cols = config.cols.max(1);
        let rows = config.rows.max(1);
        Self {
            config,
            fog: vec![FogState::Unknown; cols * rows],
            zoom: 1.0,
            pan: [0.0, 0.0],
            player_norm_pos: [0.5, 0.5],
            player_bearing_deg: 0.0,
            show_weather: false,
            markers: Vec::new(),
        }
    }

    pub fn demo() -> Self {
        let config = MapConfig::default();
        let total = config.cols * config.rows;
        let mut map = Self {
            config,
            fog: vec![FogState::Unknown; total],
            zoom: 1.25,
            pan: [0.0, 0.0],
            player_norm_pos: [0.52, 0.72],
            player_bearing_deg: 35.0,
            show_weather: true,
            markers: vec![
                MapMarker {
                    label: "CAMP".to_string(),
                    norm_pos: [0.46, 0.76],
                    color: [0.31, 0.72, 0.47, 1.0],
                },
                MapMarker {
                    label: "OUTPOST".to_string(),
                    norm_pos: [0.62, 0.56],
                    color: [0.88, 0.63, 0.19, 1.0],
                },
            ],
        };
        map.reveal_radius(0.52, 0.72, 0.22, FogState::Visited);
        map.reveal_radius(0.52, 0.72, 0.38, FogState::Seen);
        map
    }

    pub fn reveal_radius(&mut self, cx: f32, cy: f32, radius_norm: f32, target: FogState) {
        let cols = self.config.cols.max(1);
        let rows = self.config.rows.max(1);
        if self.fog.len() < cols * rows {
            self.fog.resize(cols * rows, FogState::Unknown);
        }
        for row in 0..rows {
            for col in 0..cols {
                let scx = (col as f32 + 0.5) / cols as f32;
                let scy = (row as f32 + 0.5) / rows as f32;
                let d = ((scx - cx).powi(2) + (scy - cy).powi(2)).sqrt();
                if d <= radius_norm {
                    let idx = row * cols + col;
                    let cur = self.fog[idx];
                    let upgraded = match (cur, target) {
                        (FogState::Visited, _) => FogState::Visited,
                        (_, FogState::Visited) => FogState::Visited,
                        (FogState::Seen, _) | (_, FogState::Seen) => FogState::Seen,
                        _ => FogState::Unknown,
                    };
                    self.fog[idx] = upgraded;
                }
            }
        }
    }

    pub fn set_zoom(&mut self, z: f32) {
        self.zoom = z.clamp(1.0, 4.0);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_map_widget(
    map: &MapWidgetState,
    theme: &UiTheme,
    rect: [f32; 4],
    scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let [x, y, w, h] = rect;
    out.push_rect(rect, [0.06, 0.08, 0.09, 0.94], theme.panel_border, 1.5 * scale, 4.0 * scale);
    let pad = 26.0 * scale;
    let gx = x + pad;
    let gy = y + pad;
    let gw = (w - pad * 1.5).max(32.0);
    let gh = (h - pad * 1.5).max(32.0);
    let cols = map.config.cols.max(1);
    let rows = map.config.rows.max(1);
    let cw = gw / cols as f32;
    let ch = gh / rows as f32;

    for row in 0..rows {
        for col in 0..cols {
            let state = map.fog.get(row * cols + col).copied().unwrap_or(FogState::Unknown);
            let fill = match state {
                FogState::Unknown => [0.09, 0.10, 0.12, 0.95],
                FogState::Seen => [0.15, 0.21, 0.22, 0.92],
                FogState::Visited => [0.20, 0.34, 0.28, 0.92],
            };
            out.push_rect(
                [gx + col as f32 * cw, gy + row as f32 * ch, cw, ch],
                fill,
                [0.40, 0.45, 0.48, 0.34],
                1.0,
                0.0,
            );
        }
        let fallback_row = format!("{}", row + 1);
        let row_lbl = map
            .config
            .row_labels
            .get(row)
            .map(String::as_str)
            .unwrap_or(&fallback_row);
        out.push_text(fonts, atlas, x + 6.0 * scale, gy + row as f32 * ch + 4.0 * scale, 12.0 * scale, theme.text_secondary, row_lbl, None, Some(1), TextAlign::Left);
    }
    for col in 0..cols {
        let fallback_col = format!("{}", col + 1);
        let col_lbl = map
            .config
            .col_labels
            .get(col)
            .map(String::as_str)
            .unwrap_or(&fallback_col);
        out.push_text(fonts, atlas, gx + col as f32 * cw + cw * 0.35, y + 6.0 * scale, 12.0 * scale, theme.text_secondary, col_lbl, None, Some(1), TextAlign::Left);
    }

    if map.show_weather {
        // Weather front band in northern sectors
        out.push_rect(
            [gx + gw * 0.30, gy + gh * 0.04, gw * 0.35, gh * 0.14],
            [0.42, 0.28, 0.56, 0.48],
            [0.65, 0.50, 0.80, 0.75],
            1.2 * scale,
            8.0 * scale,
        );
    }

    for m in &map.markers {
        let mx = gx + m.norm_pos[0].clamp(0.0, 1.0) * gw;
        let my = gy + m.norm_pos[1].clamp(0.0, 1.0) * gh;
        out.push_rect([mx - 5.0 * scale, my - 5.0 * scale, 10.0 * scale, 10.0 * scale], theme.map_color(m.color), [0.0, 0.0, 0.0, 0.9], 1.0, 5.0 * scale);
        out.push_text(fonts, atlas, mx + 8.0 * scale, my - 6.0 * scale, 11.0 * scale, theme.text_primary, &m.label, None, Some(1), TextAlign::Left);
    }

    let px = gx + map.player_norm_pos[0].clamp(0.0, 1.0) * gw;
    let py = gy + map.player_norm_pos[1].clamp(0.0, 1.0) * gh;
    out.push_rect(
        [px - 6.0 * scale, py - 6.0 * scale, 12.0 * scale, 12.0 * scale],
        theme.map_color(theme.accent_warning),
        [0.05, 0.05, 0.05, 1.0],
        1.5 * scale,
        2.0 * scale,
    );
}

// ============================================================================
// 6. Tabs, Tooltips, Modal Dialog & Settings Screen (Live Rebinding)
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModalDialogState {
    pub open: bool,
    pub title: String,
    pub body: String,
    pub confirm_label: String,
    pub cancel_label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RebindRowView {
    pub context: String,
    pub action: String,
    pub display_name: String,
    pub kbm_binding: String,
    pub gamepad_binding: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SettingsWidgetState {
    pub tabs: Vec<String>,
    pub active_tab: usize,
    pub hud_scale: f32,
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
    pub rebind_rows: Vec<RebindRowView>,
    pub listening_for_rebind: Option<(String, bool)>, // (action_name, is_gamepad)
    pub status_banner: String,
}

impl Default for SettingsWidgetState {
    fn default() -> Self {
        Self {
            tabs: vec![
                "VIDEO".to_string(),
                "AUDIO".to_string(),
                "CONTROLS".to_string(),
                "ACCESSIBILITY".to_string(),
            ],
            active_tab: 2, // Controls tab open by default for rebinding visibility
            hud_scale: 1.0,
            mouse_sensitivity: 1.0,
            invert_y: false,
            master_volume: 1.0,
            music_volume: 0.8,
            sfx_volume: 0.9,
            rebind_rows: vec![
                RebindRowView {
                    context: "on_foot".to_string(),
                    action: "interact".to_string(),
                    display_name: "Interact / Pick Up".to_string(),
                    kbm_binding: "E".to_string(),
                    gamepad_binding: "X".to_string(),
                },
                RebindRowView {
                    context: "on_foot".to_string(),
                    action: "jump".to_string(),
                    display_name: "Jump / Vault".to_string(),
                    kbm_binding: "Space".to_string(),
                    gamepad_binding: "A".to_string(),
                },
                RebindRowView {
                    context: "on_foot".to_string(),
                    action: "reload".to_string(),
                    display_name: "Reload".to_string(),
                    kbm_binding: "R".to_string(),
                    gamepad_binding: "Y".to_string(),
                },
                RebindRowView {
                    context: "on_foot".to_string(),
                    action: "sprint".to_string(),
                    display_name: "Sprint".to_string(),
                    kbm_binding: "LShift".to_string(),
                    gamepad_binding: "L3".to_string(),
                },
                RebindRowView {
                    context: "on_foot".to_string(),
                    action: "inventory_toggle".to_string(),
                    display_name: "Inventory Hub".to_string(),
                    kbm_binding: "Tab".to_string(),
                    gamepad_binding: "View".to_string(),
                },
            ],
            listening_for_rebind: None,
            status_banner: "Click any binding to rebind Keyboard or Gamepad".to_string(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_settings_screen(
    settings: &SettingsWidgetState,
    rt: &mut UiRuntime,
    theme: &UiTheme,
    vw: f32,
    vh: f32,
    dpi_scale: f32,
    fonts: &FontStack,
    atlas: &mut GlyphAtlas,
    out: &mut UiDrawList,
) {
    let scale = (vh / 1080.0) * dpi_scale.max(0.5);
    out.set_clip(None);
    out.push_rect([0.0, 0.0, vw, vh], [0.03, 0.04, 0.05, 0.78], [0.0; 4], 0.0, 0.0);

    let panel_w = vw * 0.72;
    let panel_h = vh * 0.78;
    let px = (vw - panel_w) * 0.5;
    let py = (vh - panel_h) * 0.5;
    out.push_rect([px, py, panel_w, panel_h], theme.panel_bg, theme.panel_border, 1.5 * scale, 6.0 * scale);

    out.push_text(fonts, atlas, px + 28.0 * scale, py + 22.0 * scale, 26.0 * scale, theme.text_primary, "SETTINGS", None, Some(1), TextAlign::Left);

    let reg_button = |rt: &mut UiRuntime, id: String, rect: ResolvedRect| {
        rt.rects_by_id.insert(id.clone(), rect);
        rt.resolved.push(ResolvedNodeInfo {
            id,
            rect,
            visible: true,
            focusable: true,
            draggable: false,
            drop_target: false,
            z_index: 2,
            clip: None,
        });
    };

    // Tab strip
    let tab_y = py + 66.0 * scale;
    let tab_w = 180.0 * scale;
    let tab_h = 36.0 * scale;
    for (i, tab) in settings.tabs.iter().enumerate() {
        let tx = px + 28.0 * scale + i as f32 * (tab_w + 12.0 * scale);
        let active = i == settings.active_tab;
        let tab_id = format!("settings_tab_{i}");
        let hovered = rt.hovered_id.as_deref() == Some(tab_id.as_str());
        let focused = rt.focused_id.as_deref() == Some(tab_id.as_str());
        reg_button(rt, tab_id, ResolvedRect { x: tx, y: tab_y, w: tab_w, h: tab_h });
        out.push_rect(
            [tx, tab_y, tab_w, tab_h],
            if active {
                [0.18, 0.24, 0.30, 0.96]
            } else if hovered {
                [0.14, 0.17, 0.22, 0.92]
            } else {
                [0.09, 0.10, 0.12, 0.88]
            },
            if focused || hovered {
                theme.map_color(theme.focus_ring)
            } else if active {
                theme.map_color(theme.accent_warning)
            } else {
                theme.panel_border
            },
            (if active || focused { 2.0 } else { 1.0 }) * scale,
            3.0 * scale,
        );
        out.push_text(
            fonts,
            atlas,
            tx,
            tab_y + 9.0 * scale,
            15.0 * scale,
            if active { theme.map_color(theme.accent_warning) } else { theme.text_secondary },
            tab,
            Some(tab_w),
            Some(1),
            TextAlign::Center,
        );
    }

    // Controls / Rebinding table
    let table_y = tab_y + 56.0 * scale;
    let col0_x = px + 28.0 * scale;
    let col1_x = px + panel_w * 0.50;
    let col2_x = px + panel_w * 0.74;
    let btn_w = panel_w * 0.20;

    out.push_text(fonts, atlas, col0_x, table_y, 14.0 * scale, theme.text_secondary, "ACTION", None, Some(1), TextAlign::Left);
    out.push_text(fonts, atlas, col1_x, table_y, 14.0 * scale, theme.text_secondary, "KEYBOARD / MOUSE", Some(btn_w), Some(1), TextAlign::Center);
    out.push_text(fonts, atlas, col2_x, table_y, 14.0 * scale, theme.text_secondary, "GAMEPAD", Some(btn_w), Some(1), TextAlign::Center);

    let row_h = 46.0 * scale;
    for (i, row) in settings.rebind_rows.iter().enumerate() {
        let ry = table_y + 30.0 * scale + i as f32 * (row_h + 10.0 * scale);
        out.push_rect([col0_x, ry, panel_w - 56.0 * scale, row_h], [0.08, 0.09, 0.11, 0.84], [0.35, 0.39, 0.45, 0.40], 1.0 * scale, 3.0 * scale);
        out.push_text(fonts, atlas, col0_x + 14.0 * scale, ry + 13.0 * scale, 16.0 * scale, theme.text_primary, &row.display_name, None, Some(1), TextAlign::Left);

        let kbm_listen = settings.listening_for_rebind.as_ref().is_some_and(|(a, gp)| a == &row.action && !*gp);
        let gp_listen = settings.listening_for_rebind.as_ref().is_some_and(|(a, gp)| a == &row.action && *gp);

        let kbm_id = format!("rebind_kbm_{}", row.action);
        let kbm_rect = ResolvedRect { x: col1_x, y: ry + 5.0 * scale, w: btn_w, h: row_h - 10.0 * scale };
        let kbm_hov = rt.hovered_id.as_deref() == Some(kbm_id.as_str());
        let kbm_foc = rt.focused_id.as_deref() == Some(kbm_id.as_str());
        reg_button(rt, kbm_id, kbm_rect);

        out.push_rect(
            [kbm_rect.x, kbm_rect.y, kbm_rect.w, kbm_rect.h],
            if kbm_listen {
                [0.55, 0.40, 0.12, 0.96]
            } else if kbm_hov {
                [0.20, 0.24, 0.30, 0.96]
            } else {
                [0.14, 0.16, 0.20, 0.95]
            },
            if kbm_foc || kbm_hov {
                theme.map_color(theme.focus_ring)
            } else {
                theme.map_color(theme.accent_warning)
            },
            (if kbm_listen || kbm_foc { 2.0 } else { 1.2 }) * scale,
            3.0 * scale,
        );
        out.push_text(
            fonts,
            atlas,
            col1_x,
            ry + 13.0 * scale,
            15.0 * scale,
            theme.text_primary,
            if kbm_listen { "PRESS KEY..." } else { &row.kbm_binding },
            Some(btn_w),
            Some(1),
            TextAlign::Center,
        );

        let gp_id = format!("rebind_gp_{}", row.action);
        let gp_rect = ResolvedRect { x: col2_x, y: ry + 5.0 * scale, w: btn_w, h: row_h - 10.0 * scale };
        let gp_hov = rt.hovered_id.as_deref() == Some(gp_id.as_str());
        let gp_foc = rt.focused_id.as_deref() == Some(gp_id.as_str());
        reg_button(rt, gp_id, gp_rect);

        out.push_rect(
            [gp_rect.x, gp_rect.y, gp_rect.w, gp_rect.h],
            if gp_listen {
                [0.55, 0.40, 0.12, 0.96]
            } else if gp_hov {
                [0.20, 0.24, 0.30, 0.96]
            } else {
                [0.14, 0.16, 0.20, 0.95]
            },
            if gp_foc || gp_hov {
                theme.map_color(theme.focus_ring)
            } else {
                theme.map_color(theme.accent_primary)
            },
            (if gp_listen || gp_foc { 2.0 } else { 1.2 }) * scale,
            3.0 * scale,
        );
        out.push_text(
            fonts,
            atlas,
            col2_x,
            ry + 13.0 * scale,
            15.0 * scale,
            theme.text_primary,
            if gp_listen { "PRESS BTN..." } else { &row.gamepad_binding },
            Some(btn_w),
            Some(1),
            TextAlign::Center,
        );
    }

    // Invert-Y toggle button
    let toggle_y = py + panel_h - 140.0 * scale;
    let toggle_rect = ResolvedRect { x: col0_x, y: toggle_y, w: 220.0 * scale, h: 34.0 * scale };
    let tog_hov = rt.hovered_id.as_deref() == Some("settings_toggle_invert_y");
    reg_button(rt, "settings_toggle_invert_y".to_string(), toggle_rect);
    out.push_rect(
        [toggle_rect.x, toggle_rect.y, toggle_rect.w, toggle_rect.h],
        if tog_hov { [0.20, 0.24, 0.30, 0.95] } else { [0.12, 0.14, 0.18, 0.92] },
        if tog_hov { theme.map_color(theme.focus_ring) } else { theme.panel_border },
        1.2 * scale,
        3.0 * scale,
    );
    out.push_text(
        fonts,
        atlas,
        toggle_rect.x,
        toggle_rect.y + 8.0 * scale,
        14.0 * scale,
        theme.text_primary,
        &format!("Invert Y: {}", if settings.invert_y { "ON" } else { "OFF" }),
        Some(toggle_rect.w),
        Some(1),
        TextAlign::Center,
    );

    // Status banner + Sensitivity summary at bottom
    let foot_y = py + panel_h - 90.0 * scale;
    out.push_text(
        fonts,
        atlas,
        col0_x,
        foot_y,
        15.0 * scale,
        theme.map_color(theme.accent_positive),
        &settings.status_banner,
        Some(panel_w - 56.0 * scale),
        Some(1),
        TextAlign::Left,
    );
    out.push_text(
        fonts,
        atlas,
        col0_x,
        foot_y + 32.0 * scale,
        14.0 * scale,
        theme.text_secondary,
        &format!(
            "Mouse Sensitivity: {:.0}%  |  Invert Y: {}  |  Master: {:.0}%  |  Music: {:.0}%",
            settings.mouse_sensitivity * 100.0,
            if settings.invert_y { "ON" } else { "OFF" },
            settings.master_volume * 100.0,
            settings.music_volume * 100.0,
        ),
        Some(panel_w - 56.0 * scale),
        Some(1),
        TextAlign::Left,
    );
}

/// Build a pure-data `UiScreenDoc` preset for a HUD screen (used by agent tools).
pub fn build_data_driven_hud_screen() -> UiScreenDoc {
    let mut ammo_text = UiNodeSpec::new(
        "ammo_readout",
        UiNodeKind::Text {
            text: "{ammo_mag} / {ammo_reserve}".to_string(),
            font_size: 34.0,
            color: None,
            align: UiTextAlign::Right,
            wrap: false,
            max_lines: Some(1),
        },
    )
    .with_anchor(UiAnchor::BottomRight, [-48.0, -48.0])
    .with_size(UiSize::Px(220.0), UiSize::Px(46.0));
    ammo_text.bindings.opacity = Some("hud_ammo_alpha".to_string());

    let mut health_bar = UiNodeSpec::new(
        "health_bar",
        UiNodeKind::ProgressBar {
            value: 82.0,
            min: 0.0,
            max: 100.0,
            fill_color: None,
            track_color: None,
            corner_radius: 2.0,
        },
    )
    .with_anchor(UiAnchor::BottomLeft, [48.0, -48.0])
    .with_size(UiSize::Px(180.0), UiSize::Px(8.0));
    health_bar.bindings.value = Some("health".to_string());

    let mut prompt_panel = UiNodeSpec::new(
        "interact_prompt",
        UiNodeKind::Panel {
            bg: Some([0.06, 0.07, 0.08, 0.75]),
            border: None,
            border_width: Some(1.0),
            corner_radius: Some(4.0),
        },
    )
    .with_anchor(UiAnchor::Center, [0.0, 88.0])
    .with_size(UiSize::Px(240.0), UiSize::Px(36.0))
    .with_padding([10.0, 6.0, 10.0, 6.0])
    .with_children(vec![UiNodeSpec::new(
        "prompt_label",
        UiNodeKind::Text {
            text: "[{interact_glyph}] {interact_verb}".to_string(),
            font_size: 16.0,
            color: None,
            align: UiTextAlign::Center,
            wrap: false,
            max_lines: Some(1),
        },
    )
    .with_size(UiSize::Fill, UiSize::Fill)]);
    prompt_panel.bindings = UiBindings {
        visible: Some("show_prompt".to_string()),
        ..UiBindings::default()
    };

    UiScreenDoc {
        name: "survival_hud".to_string(),
        reference_width: 1920.0,
        reference_height: 1080.0,
        theme: UiTheme::default(),
        root: UiNodeSpec::new("root", UiNodeKind::Stack)
            .with_size(UiSize::Fill, UiSize::Fill)
            .with_children(vec![ammo_text, health_bar, prompt_panel]),
    }
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_fade_rules_fade_out_in_idle_and_stay_visible_in_engaged() {
        let mut fade = HudFadeController::default();
        assert_eq!(fade.activity_state, HudActivityState::Idle);
        // Advance 10 seconds in Idle with full stamina and no bleeding -> compass & ammo fade to 0.
        for _ in 0..100 {
            fade.tick(0.1, 1.0, false, false);
        }
        assert!(fade.compass.alpha < 0.01, "compass should fade out in Idle, got {}", fade.compass.alpha);
        assert!(fade.ammo.alpha < 0.01, "ammo should fade out in Idle, got {}", fade.ammo.alpha);

        // Trigger fire -> Engaged state -> compass stays >= active_compass_min_alpha and ammo stays 1.0
        fade.on_fire();
        for _ in 0..80 {
            fade.tick(0.1, 1.0, false, false);
        }
        assert!(fade.compass.alpha >= 0.64, "compass must stay visible in Engaged");
        assert!(fade.ammo.alpha > 0.95, "ammo must stay visible in Engaged while weapon drawn");
    }

    #[test]
    fn inventory_multi_cell_drag_drop_collision_and_stack_split() {
        let mut inv = InventoryWidgetState::demo();
        let initial_w = inv.total_weight_kg();
        assert!(initial_w > 10.0);

        // Valid move of 2x1 pine logs from (0, 2) to (0, 3)
        inv.move_item("timber_1", [0, 3]).expect("valid empty slot");
        assert_eq!(inv.items.iter().find(|i| i.id == "timber_1").unwrap().grid_pos, [0, 3]);

        // Out-of-bounds move rejected (col 4 + width 2 > 5)
        assert!(inv.move_item("timber_1", [4, 3]).is_err());

        // Collision with bandage at (2, 0) rejected
        assert!(inv.move_item("timber_1", [1, 0]).is_err());

        // Split stack of nails (15 -> 8 + 7) into empty slot (1, 0)
        let new_id = inv.split_stack("nails_1", [1, 0]).expect("split nails");
        assert_eq!(inv.items.iter().find(|i| i.id == "nails_1").unwrap().count, 8);
        assert_eq!(inv.items.iter().find(|i| i.id == new_id).unwrap().count, 7);
        assert!((inv.total_weight_kg() - initial_w).abs() < 1e-4);
    }

    #[test]
    fn crafting_filter_queue_completion_and_cancel_refund() {
        let mut craft = CraftingWidgetState::demo();
        craft.craftable_only = true;
        let list = craft.filtered_recipes();
        assert_eq!(list.len(), 1, "only wood_wall is craftable in Building stock");
        assert_eq!(list[0].id, "wood_wall");

        let logs_before = craft.stock["Pine Logs"];
        craft.enqueue("wood_wall").expect("enqueue craft");
        assert_eq!(craft.stock["Pine Logs"], logs_before - 8);
        assert_eq!(craft.queue.len(), 1);

        // Cancel refunds materials in full
        assert!(craft.cancel_job(0));
        assert_eq!(craft.stock["Pine Logs"], logs_before);

        // Enqueue again and tick to completion
        craft.enqueue("wood_wall").unwrap();
        for _ in 0..50 {
            craft.tick(0.1);
        }
        assert!(craft.queue.is_empty());
        assert_eq!(craft.completed_count, 1);
    }

    #[test]
    fn map_fog_of_war_reveals_and_radial_wheel_selects_sectors() {
        let mut map = MapWidgetState::demo();
        assert_eq!(map.fog[0], FogState::Unknown);
        map.reveal_radius(0.05, 0.05, 0.15, FogState::Visited);
        assert_eq!(map.fog[0], FogState::Visited);

        let mut wheel = RadialWheelState::default();
        assert_eq!(wheel.update_direction(0.05, 0.05), None); // inside deadzone
        assert_eq!(wheel.update_direction(0.0, -0.9), Some(0)); // top slice
        assert_eq!(wheel.update_direction(0.9, 0.0), Some(2)); // 90 deg right on 6-slice wheel
        assert_eq!(wheel.update_direction(0.86, -0.5), Some(1)); // 60 deg upper-right
        assert!(wheel.selected_index.is_some());
    }

    #[test]
    fn subtitle_wraps_according_to_data_driven_config() {
        let sub = SubtitleEntry::new(
            "SCOUT",
            "This is a long radio transmission that must wrap cleanly across configured subtitle lines and character limits.",
            true,
        );
        let cfg = SubtitleConfig {
            max_lines: 2,
            max_chars_per_line: 48,
            y_norm: 0.87,
            ..SubtitleConfig::default()
        };
        let lines = sub.wrapped_lines_with(&cfg);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].chars().count() <= 48);
        assert!(lines[1].chars().count() <= 48);
    }
}

#[cfg(test)]
mod show_subtitle_tests {
    use super::*;

    #[test]
    fn show_subtitle_uses_the_hud_subtitle_config() {
        let mut hud = HudState::default();
        hud.subtitle_config.seconds_per_char = 0.2;
        hud.subtitle_config.min_duration_s = 1.0;
        hud.show_subtitle("A", "0123456789", false);
        let dur = hud.subtitle.as_ref().unwrap().remaining_s;
        assert!((dur - 2.0).abs() < 1e-4, "expected 10 chars * 0.2 s = 2.0 s, got {dur}");
    }
}
