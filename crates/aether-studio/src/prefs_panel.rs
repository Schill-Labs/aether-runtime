//! Editor preferences (kept per user, next to the layout file) and the preferences window:
//! general settings with steppers and checkboxes, and the keyboard-shortcut editor.

use crate::chrome_ui::fit_text;
use crate::keymap::{self, Chord, Keymap, VK_CONTROL, VK_MENU, VK_SHIFT};
use crate::theme::{color, draw_icon, radius, space, type_scale, ButtonKind, Icon};
use crate::ui::{PanelId, Rect, UiBuilder, UiInputState};
use crate::ui_renderer::UiDrawList;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Settings that outlive a session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Fly speed of the viewport camera, in metres per second.
    pub camera_speed: f32,
    pub ui_scale: f32,
    /// Seconds between autosaves of unsaved work; 0 turns autosave off.
    pub autosave_secs: u32,
    /// Older copies of a scene kept when it is saved.
    pub backups_keep: u32,
    pub show_grid: bool,
    /// Draw jiggle chains, colliders and wind in the viewport.
    pub show_jiggle: bool,
    pub snap_enabled: bool,
    pub snap_translate_m: f32,
    pub snap_rotate_deg: f32,
    pub snap_scale: f32,
    /// Draw only when something changed (an idle editor then uses almost no GPU).
    pub render_on_demand: bool,
    /// Shortcut changes: action id to chord text.
    pub bindings: BTreeMap<String, String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            camera_speed: 6.0,
            ui_scale: 1.0,
            autosave_secs: 120,
            backups_keep: 3,
            show_grid: false,
            show_jiggle: false,
            snap_enabled: false,
            snap_translate_m: 0.25,
            snap_rotate_deg: 15.0,
            snap_scale: 0.1,
            render_on_demand: true,
            bindings: BTreeMap::new(),
        }
    }
}

impl Prefs {
    /// Read the file; a missing or unreadable one gives the defaults.
    pub fn load(path: &Path) -> Self {
        let mut prefs: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        prefs.clamp();
        prefs
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(path, json).map_err(|e| format!("write {}: {e}", path.display()))
    }

    /// Keep every value in a range the editor can use.
    pub fn clamp(&mut self) {
        self.camera_speed = self.camera_speed.clamp(1.0, 60.0);
        self.ui_scale = self.ui_scale.clamp(0.75, 2.5);
        self.autosave_secs = if self.autosave_secs == 0 { 0 } else { self.autosave_secs.clamp(10, 3600) };
        self.backups_keep = self.backups_keep.clamp(0, 20);
        self.snap_translate_m = self.snap_translate_m.clamp(0.01, 100.0);
        self.snap_rotate_deg = self.snap_rotate_deg.clamp(1.0, 180.0);
        self.snap_scale = self.snap_scale.clamp(0.01, 10.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PrefsTab {
    #[default]
    General,
    Shortcuts,
}

/// The preferences window.
#[derive(Clone, Debug, Default)]
pub struct PrefsPanel {
    pub open: bool,
    pub tab: PrefsTab,
    /// First shortcut row shown.
    pub scroll: usize,
    /// The action waiting for a key press.
    pub recording: Option<String>,
    /// Why the last rebind was refused.
    pub message: Option<String>,
}

const ROW_H: f32 = 28.0;

/// Next autosave interval after the current one.
fn next_autosave(secs: u32, up: bool) -> u32 {
    const STEPS: [u32; 6] = [0, 30, 60, 120, 300, 600];
    let i = STEPS.iter().position(|&s| s >= secs).unwrap_or(STEPS.len() - 1);
    let i = if up { (i + 1).min(STEPS.len() - 1) } else { i.saturating_sub(1) };
    STEPS[i]
}

fn autosave_label(secs: u32) -> String {
    match secs {
        0 => "Off".to_string(),
        s if s < 60 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}

impl PrefsPanel {
    pub fn show(&mut self, tab: PrefsTab) {
        self.open = true;
        self.tab = tab;
        self.recording = None;
        self.message = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.recording = None;
    }

    pub fn wheel(&mut self, delta: f32) {
        let step = (delta.abs() * 3.0).ceil() as usize;
        if delta < 0.0 {
            self.scroll += step;
        } else {
            self.scroll = self.scroll.saturating_sub(step);
        }
    }

    /// While a shortcut is being recorded, the next chord goes to it. Returns true when the
    /// keys were consumed.
    pub fn capture(&mut self, input: &UiInputState, keymap: &mut Keymap) -> bool {
        let Some(id) = self.recording.clone() else {
            return false;
        };
        for &vk in &input.just_pressed_keys {
            if vk == 0x1B {
                self.recording = None;
                self.message = None;
                return true;
            }
            if matches!(vk, VK_CONTROL | VK_SHIFT | VK_MENU) || keymap::vk_name(vk).is_none() {
                continue;
            }
            let chord = Chord::new(
                input.ctrl || input.pressed_keys.contains(&VK_CONTROL),
                input.shift || input.pressed_keys.contains(&VK_SHIFT),
                input.alt || input.pressed_keys.contains(&VK_MENU),
                vk,
            );
            match keymap.set(&id, chord) {
                Ok(()) => {
                    self.recording = None;
                    self.message = None;
                }
                Err(e) => self.message = Some(e),
            }
            return true;
        }
        true
    }

    /// Draw the window over `window`, with the card inside `area`. Returns true when a
    /// setting or a shortcut changed.
    pub fn render(
        &mut self,
        ui: &mut UiBuilder,
        window: Rect,
        area: Rect,
        prefs: &mut Prefs,
        keymap: &mut Keymap,
    ) -> bool {
        let mut changed = false;
        ui.draw.set_clip(None);
        ui.hit_regions.clear();
        ui.draw.push_rect(
            [window.x, window.y, window.w, window.h],
            [0.04, 0.04, 0.05, 0.82],
            color::CLEAR,
            0.0,
            0.0,
        );
        let w = (area.w - 32.0).clamp(420.0, 760.0);
        let h = (area.h - 32.0).clamp(300.0, 560.0).min(area.h);
        let card = Rect::new(area.x + (area.w - w) * 0.5, area.y + (area.h - h) * 0.5, w, h);
        ui.draw.push_rect(
            [card.x, card.y, card.w, card.h],
            color::SURFACE_1,
            color::SEPARATOR,
            1.0,
            radius::MD * 2.0,
        );
        let body = ui.ui_scale * type_scale::BODY;
        let cap = ui.ui_scale * type_scale::CAPTION;
        let pad = 20.0;
        let inner = Rect::new(card.x + pad, card.y + pad, card.w - 2.0 * pad, card.h - 2.0 * pad);
        ui.draw.push_text(inner.x, inner.y, ui.ui_scale * type_scale::TITLE * 1.3, color::TEXT, "Preferences");
        if ui.button_styled(
            PanelId::Viewport,
            "prefs.close",
            Rect::new(inner.right() - 28.0, inner.y - 4.0, 28.0, 26.0),
            "",
            false,
            ButtonKind::Ghost,
            Some(Icon::Close),
        ) {
            self.close();
            return changed;
        }
        let mut tx = inner.x;
        for (tab, name) in [(PrefsTab::General, "General"), (PrefsTab::Shortcuts, "Keyboard shortcuts")] {
            let tw = UiDrawList::measure_text_width(name, body) + 24.0;
            if ui.button_styled(
                PanelId::Viewport,
                &format!("prefs.tab.{}", if tab == PrefsTab::General { "general" } else { "shortcuts" }),
                Rect::new(tx, inner.y + 30.0, tw, 26.0),
                name,
                self.tab == tab,
                ButtonKind::Ghost,
                None,
            ) {
                self.tab = tab;
                self.recording = None;
                self.message = None;
            }
            tx += tw + space::XS;
        }
        let top = inner.y + 66.0;
        match self.tab {
            PrefsTab::General => changed |= self.general(ui, inner, top, prefs, body, cap),
            PrefsTab::Shortcuts => changed |= self.shortcuts(ui, inner, top, keymap, body, cap),
        }
        if changed {
            prefs.clamp();
        }
        changed
    }

    fn general(&mut self, ui: &mut UiBuilder, inner: Rect, top: f32, prefs: &mut Prefs, body: f32, cap: f32) -> bool {
        let mut changed = false;
        let mut y = top;
        let label_w = inner.w * 0.5;
        let control_x = inner.x + label_w;
        let row = |ui: &mut UiBuilder, y: f32, id: &str, label: &str, hint: &str| -> Rect {
            ui.draw.push_text(inner.x, y + 5.0, body, color::TEXT, label);
            if !hint.is_empty() {
                let hw = UiDrawList::measure_text_width(hint, cap);
                ui.draw.push_text(control_x - hw - 10.0, y + 7.0, cap, color::TEXT_DISABLED, hint);
            }
            let _ = id;
            Rect::new(control_x, y, 190.0, 24.0)
        };

        macro_rules! stepper {
            ($id:literal, $label:literal, $hint:literal, $text:expr, $dec:block, $inc:block) => {{
                let r = row(ui, y, $id, $label, $hint);
                let (dec, inc) = stepper(ui, $id, r, &$text);
                if dec {
                    $dec;
                    changed = true;
                }
                if inc {
                    $inc;
                    changed = true;
                }
                y += ROW_H;
            }};
        }
        macro_rules! check {
            ($id:literal, $label:literal, $hint:literal, $field:expr) => {{
                let r = row(ui, y, $id, $label, $hint);
                if checkbox(ui, $id, Rect::new(r.x, r.y, 24.0, 24.0), $field) {
                    $field = !$field;
                    changed = true;
                }
                y += ROW_H;
            }};
        }

        stepper!(
            "prefs.camera_speed",
            "Camera speed",
            "m/s while flying",
            format!("{:.0} m/s", prefs.camera_speed),
            { prefs.camera_speed -= 1.0 },
            { prefs.camera_speed += 1.0 }
        );
        stepper!(
            "prefs.ui_scale",
            "Interface size",
            "",
            format!("{:.0}%", prefs.ui_scale * 100.0),
            { prefs.ui_scale -= 0.125 },
            { prefs.ui_scale += 0.125 }
        );
        stepper!(
            "prefs.autosave",
            "Autosave unsaved work every",
            "",
            autosave_label(prefs.autosave_secs),
            { prefs.autosave_secs = next_autosave(prefs.autosave_secs, false) },
            { prefs.autosave_secs = next_autosave(prefs.autosave_secs, true) }
        );
        stepper!(
            "prefs.backups",
            "Older copies kept when saving",
            "",
            format!("{}", prefs.backups_keep),
            { prefs.backups_keep = prefs.backups_keep.saturating_sub(1) },
            { prefs.backups_keep += 1 }
        );
        check!("prefs.render_on_demand", "Draw only when something changes", "saves the GPU when idle", prefs.render_on_demand);
        check!("prefs.show_grid", "Show the grid", "", prefs.show_grid);
        check!("prefs.show_jiggle", "Show jiggle", "chains, colliders and wind in the viewport", prefs.show_jiggle);
        check!("prefs.snap", "Snap while moving, turning and scaling", "", prefs.snap_enabled);
        stepper!(
            "prefs.snap_move",
            "Grid step",
            "",
            format!("{} m", trim(prefs.snap_translate_m)),
            { prefs.snap_translate_m = step_value(prefs.snap_translate_m, false) },
            { prefs.snap_translate_m = step_value(prefs.snap_translate_m, true) }
        );
        stepper!(
            "prefs.snap_rotate",
            "Angle step",
            "",
            format!("{} deg", trim(prefs.snap_rotate_deg)),
            { prefs.snap_rotate_deg = (prefs.snap_rotate_deg - 5.0).max(1.0) },
            { prefs.snap_rotate_deg += 5.0 }
        );
        stepper!(
            "prefs.snap_scale",
            "Scale step",
            "",
            trim(prefs.snap_scale),
            { prefs.snap_scale = step_value(prefs.snap_scale, false) },
            { prefs.snap_scale = step_value(prefs.snap_scale, true) }
        );
        let _ = y;
        ui.draw.push_text(
            inner.x,
            inner.bottom() - 14.0,
            cap,
            color::TEXT_DISABLED,
            "Saved automatically for this user.",
        );
        changed
    }

    fn shortcuts(&mut self, ui: &mut UiBuilder, inner: Rect, top: f32, keymap: &mut Keymap, body: f32, cap: f32) -> bool {
        let mut changed = false;
        let foot = 52.0;
        let list_h = (inner.bottom() - foot - top).max(ROW_H);
        let rows = (list_h / ROW_H).floor() as usize;
        let all: Vec<_> = keymap::actions().collect();
        self.scroll = self.scroll.min(all.len().saturating_sub(rows));
        ui.draw.set_clip(Some(Rect::new(inner.x, top, inner.w, list_h).clip_u32()));
        for (i, def) in all.iter().skip(self.scroll).take(rows).enumerate() {
            let y = top + i as f32 * ROW_H;
            if i % 2 == 0 {
                ui.draw.push_rect([inner.x, y, inner.w, ROW_H], [1.0, 1.0, 1.0, 0.03], color::CLEAR, 0.0, 0.0);
            }
            ui.draw.push_text(inner.x + 8.0, y + 7.0, body, color::TEXT, def.label);
            let gw = UiDrawList::measure_text_width(def.group, cap);
            ui.draw.push_text(inner.x + inner.w * 0.5 - gw - 12.0, y + 9.0, cap, color::TEXT_DISABLED, def.group);
            let recording = self.recording.as_deref() == Some(def.id);
            let text = if recording {
                "Press keys...".to_string()
            } else {
                keymap.chord(def.id).map_or("(none)".to_string(), |c| c.label())
            };
            let btn = Rect::new(inner.x + inner.w * 0.5, y + 2.0, 170.0, ROW_H - 4.0);
            if ui.button_styled(
                PanelId::Viewport,
                &format!("prefs.key.{}", def.id),
                btn,
                &fit_text(&text, body, btn.w - 16.0),
                recording,
                ButtonKind::Normal,
                None,
            ) {
                self.recording = if recording { None } else { Some(def.id.to_string()) };
                self.message = None;
            }
            if !keymap.is_default(def.id)
                && ui.button_styled(
                    PanelId::Viewport,
                    &format!("prefs.key_reset.{}", def.id),
                    Rect::new(btn.right() + 6.0, y + 2.0, 24.0, ROW_H - 4.0),
                    "",
                    false,
                    ButtonKind::Ghost,
                    Some(Icon::Reset),
                )
            {
                keymap.reset(def.id);
                changed = true;
            }
        }
        ui.draw.set_clip(None);
        // Scrollbar.
        if all.len() > rows {
            let f0 = self.scroll as f32 / all.len() as f32;
            let f1 = ((self.scroll + rows) as f32 / all.len() as f32).min(1.0);
            ui.draw.push_rect(
                [inner.right() - 4.0, top + f0 * list_h, 3.0, (f1 - f0) * list_h],
                color::SURFACE_HOVER,
                color::CLEAR,
                0.0,
                1.5,
            );
        }
        let fy = inner.bottom() - foot + 8.0;
        if let Some(msg) = &self.message {
            draw_icon(&mut ui.draw, [inner.x, fy + 2.0, 14.0, 14.0], color::ERROR, Icon::Close);
            ui.draw.push_text(inner.x + 20.0, fy + 3.0, body, color::ERROR, &fit_text(msg, body, inner.w - 200.0));
        } else if self.recording.is_some() {
            ui.draw.push_text(inner.x, fy + 3.0, body, color::ACCENT_HOVER, "Press the new keys. Esc cancels.");
        } else {
            ui.draw.push_text(inner.x, fy + 3.0, cap, color::TEXT_MUTED, "Click a shortcut, then press the keys you want.");
        }
        if ui.button_styled(
            PanelId::Viewport,
            "prefs.key_reset_all",
            Rect::new(inner.right() - 130.0, fy, 130.0, 26.0),
            "Reset all",
            false,
            ButtonKind::Normal,
            Some(Icon::Reset),
        ) {
            keymap.reset_all();
            self.message = None;
            changed = true;
        }
        if self.recording.is_none() && self.message.is_none() {
            // keep layout stable
        }
        changed
    }
}

pub(crate) fn trim(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Next value in a 1-2.5-5 ladder.
pub(crate) fn step_value(v: f32, up: bool) -> f32 {
    const LADDER: [f32; 13] = [0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 2.5, 5.0, 10.0, 25.0, 100.0];
    let i = LADDER.iter().position(|&x| x >= v - 1e-4).unwrap_or(LADDER.len() - 1);
    let i = if up { (i + 1).min(LADDER.len() - 1) } else { i.saturating_sub(1) };
    LADDER[i]
}

/// `[-] value [+]`. Returns (minus clicked, plus clicked).
pub(crate) fn stepper(ui: &mut UiBuilder, id: &str, r: Rect, text: &str) -> (bool, bool) {
    let dec = ui.button_styled(
        PanelId::Viewport,
        &format!("{id}.dec"),
        Rect::new(r.x, r.y, 28.0, r.h),
        "-",
        false,
        ButtonKind::Normal,
        None,
    );
    let inc = ui.button_styled(
        PanelId::Viewport,
        &format!("{id}.inc"),
        Rect::new(r.right() - 28.0, r.y, 28.0, r.h),
        "+",
        false,
        ButtonKind::Normal,
        None,
    );
    let scale = ui.ui_scale * type_scale::BODY;
    let w = UiDrawList::measure_text_width(text, scale);
    ui.draw.push_text(r.x + (r.w - w) * 0.5, r.y + 5.0, scale, color::TEXT, text);
    (dec, inc)
}

/// A checkbox; true when clicked.
pub(crate) fn checkbox(ui: &mut UiBuilder, id: &str, r: Rect, on: bool) -> bool {
    let (hover, clicked) = ui.hit(PanelId::Viewport, id, r);
    ui.draw.push_rect(
        [r.x, r.y, r.w, r.h],
        if on { color::ACCENT } else { color::SURFACE_2 },
        if hover { color::ACCENT_HOVER } else { color::SEPARATOR },
        1.0,
        radius::SM,
    );
    if on {
        draw_icon(&mut ui.draw, [r.x + 4.0, r.y + 4.0, r.w - 8.0, r.h - 8.0], color::TEXT, Icon::Check);
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_round_trip_and_clamp() {
        let dir = std::env::temp_dir().join(format!("aether_prefs_{}", std::process::id()));
        let path = dir.join("prefs.json");
        let mut p = Prefs { camera_speed: 12.0, snap_translate_m: 0.5, ..Prefs::default() };
        p.bindings.insert("tool_move".into(), "Q".into());
        p.save(&path).unwrap();
        assert_eq!(Prefs::load(&path), p);
        std::fs::write(&path, r#"{"camera_speed": 9999, "ui_scale": 0.0}"#).unwrap();
        let q = Prefs::load(&path);
        assert_eq!(q.camera_speed, 60.0);
        assert_eq!(q.ui_scale, 0.75);
        assert_eq!(Prefs::load(&dir.join("missing.json")), Prefs::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ladders_step_both_ways() {
        assert_eq!(step_value(0.25, true), 0.5);
        assert_eq!(step_value(0.25, false), 0.1);
        assert_eq!(next_autosave(120, true), 300);
        assert_eq!(next_autosave(30, false), 0);
    }
}
