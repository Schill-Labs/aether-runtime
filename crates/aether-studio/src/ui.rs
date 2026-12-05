use crate::theme::{color, draw_icon, radius, space, tooltip_text, type_scale, ButtonKind, Icon};
use crate::ui_renderer::UiDrawList;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Axis-aligned UI rectangle in logical/physical window pixels (top-left origin).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn is_non_empty(&self) -> bool {
        self.w > 0.5 && self.h > 0.5
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn intersects(&self, other: &Self) -> bool {
        let eps = 0.01;
        self.x + eps < other.right()
            && self.right() - eps > other.x
            && self.y + eps < other.bottom()
            && self.bottom() - eps > other.y
    }

    pub fn contains_rect(&self, other: &Self, tol: f32) -> bool {
        other.x >= self.x - tol
            && other.y >= self.y - tol
            && other.right() <= self.right() + tol
            && other.bottom() <= self.bottom() + tol
    }

    pub fn intersect(&self, other: &Self) -> Option<Self> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        let w = x1 - x0;
        let h = y1 - y0;
        if w > 0.5 && h > 0.5 {
            Some(Self::new(x0, y0, w, h))
        } else {
            None
        }
    }

    pub fn inset(&self, pad: f32) -> Self {
        let nw = (self.w - 2.0 * pad).max(0.0);
        let nh = (self.h - 2.0 * pad).max(0.0);
        Self::new(self.x + pad, self.y + pad, nw, nh)
    }

    pub fn clip_u32(&self) -> [u32; 4] {
        [
            self.x.max(0.0).floor() as u32,
            self.y.max(0.0).floor() as u32,
            self.w.max(0.0).ceil() as u32,
            self.h.max(0.0).ceil() as u32,
        ]
    }
}

/// Docked IDE panel identifiers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PanelId {
    Toolbar,
    Outliner,
    Viewport,
    Inspector,
    AssetBrowser,
    StatusBar,
}

impl PanelId {
    pub const fn index(self) -> usize {
        match self {
            Self::Toolbar => 0,
            Self::Outliner => 1,
            Self::Viewport => 2,
            Self::Inspector => 3,
            Self::AssetBrowser => 4,
            Self::StatusBar => 5,
        }
    }
}

/// Computed responsive IDE docking layout across any viewport resolution.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StudioLayout {
    pub screen_width: u32,
    pub screen_height: u32,
    pub toolbar: Rect,
    pub outliner: Rect,
    pub viewport: Rect,
    pub inspector: Rect,
    pub asset_browser: Rect,
    pub status_bar: Rect,
    /// Panels that are closed (or hidden by focus mode); their rectangles are empty.
    #[serde(default)]
    pub hidden: Vec<PanelId>,
}

impl StudioLayout {
    pub fn compute(width: u32, height: u32, left_ratio: f32, right_ratio: f32, bottom_ratio: f32) -> Self {
        let w = width.max(320) as f32;
        let h = height.max(240) as f32;

        let toolbar_h = (h * 0.055).clamp(36.0, 52.0);
        let status_h = (h * 0.032).clamp(22.0, 32.0);
        let body_y = toolbar_h;
        let body_h = (h - toolbar_h - status_h).max(120.0);

        let left_max = (w * 0.30).max(80.0);
        let left_min = 200.0_f32.min(left_max);
        let left_w = (w * left_ratio.clamp(0.14, 0.28)).clamp(left_min, left_max);

        let right_max = (w * 0.32).max(90.0);
        let right_min = 230.0_f32.min(right_max);
        let right_w = (w * right_ratio.clamp(0.16, 0.30)).clamp(right_min, right_max);

        let bottom_max = (body_h * 0.40).max(60.0);
        let bottom_min = 120.0_f32.min(bottom_max);
        let bottom_h = (body_h * bottom_ratio.clamp(0.18, 0.34)).clamp(bottom_min, bottom_max);

        let mid_w = (w - left_w - right_w).max(80.0);
        let upper_h = (body_h - bottom_h).max(80.0);

        Self {
            screen_width: width,
            screen_height: height,
            toolbar: Rect::new(0.0, 0.0, w, toolbar_h),
            outliner: Rect::new(0.0, body_y, left_w, upper_h),
            viewport: Rect::new(left_w, body_y, mid_w, upper_h),
            inspector: Rect::new(left_w + mid_w, body_y, right_w, upper_h),
            asset_browser: Rect::new(0.0, body_y + upper_h, w, bottom_h),
            status_bar: Rect::new(0.0, body_y + body_h, w, status_h),
            hidden: Vec::new(),
        }
    }

    /// The share of the window the 3D viewport takes, from 0 to 1.
    pub fn viewport_fraction(&self) -> f32 {
        let window = self.screen_width.max(320) as f32 * self.screen_height.max(240) as f32;
        self.viewport.w * self.viewport.h / window
    }

    pub fn panels(&self) -> [(PanelId, Rect); 6] {
        [
            (PanelId::Toolbar, self.toolbar),
            (PanelId::Outliner, self.outliner),
            (PanelId::Viewport, self.viewport),
            (PanelId::Inspector, self.inspector),
            (PanelId::AssetBrowser, self.asset_browser),
            (PanelId::StatusBar, self.status_bar),
        ]
    }

    pub fn panel_rect(&self, panel: PanelId) -> Rect {
        match panel {
            PanelId::Toolbar => self.toolbar,
            PanelId::Outliner => self.outliner,
            PanelId::Viewport => self.viewport,
            PanelId::Inspector => self.inspector,
            PanelId::AssetBrowser => self.asset_browser,
            PanelId::StatusBar => self.status_bar,
        }
    }

    /// Returns `Ok(())` if all 6 docked panels are non-empty, within screen bounds, and pairwise non-overlapping.
    pub fn validate(&self) -> Result<(), String> {
        let panels = self.panels();
        let sw = self.screen_width as f32;
        let sh = self.screen_height as f32;
        for (id, r) in &panels {
            if self.hidden.contains(id) {
                continue;
            }
            if !r.is_non_empty() {
                return Err(format!("panel {id:?} has empty rect {r:?}"));
            }
            if r.x < -0.5 || r.y < -0.5 || r.right() > sw + 0.5 || r.bottom() > sh + 0.5 {
                return Err(format!("panel {id:?} out of screen bounds {r:?} vs {sw}x{sh}"));
            }
        }
        for i in 0..panels.len() {
            for j in (i + 1)..panels.len() {
                let (id_a, ra) = panels[i];
                let (id_b, rb) = panels[j];
                if self.hidden.contains(&id_a) || self.hidden.contains(&id_b) {
                    continue;
                }
                if ra.intersects(&rb) {
                    return Err(format!("panel {id_a:?} {ra:?} overlaps {id_b:?} {rb:?}"));
                }
            }
        }
        Ok(())
    }
}

/// Interactive IDE palette (dark slate with warm amber/cyan accents).
#[derive(Clone, Copy, Debug)]
pub struct StudioPalette {
    pub bg_toolbar: [f32; 4],
    pub bg_panel: [f32; 4],
    pub bg_panel_alt: [f32; 4],
    pub bg_button: [f32; 4],
    pub bg_button_hover: [f32; 4],
    pub bg_button_active: [f32; 4],
    pub border: [f32; 4],
    pub text_primary: [f32; 4],
    pub text_muted: [f32; 4],
    pub accent_cyan: [f32; 4],
    pub accent_amber: [f32; 4],
}

impl Default for StudioPalette {
    fn default() -> Self {
        use crate::theme::color as c;
        Self {
            bg_toolbar: c::SURFACE_0,
            bg_panel: c::SURFACE_1,
            bg_panel_alt: [0.140, 0.140, 0.152, 0.98],
            bg_button: c::SURFACE_2,
            bg_button_hover: c::SURFACE_HOVER,
            bg_button_active: c::ACCENT,
            border: c::SEPARATOR,
            text_primary: c::TEXT,
            text_muted: c::TEXT_MUTED,
            accent_cyan: c::ACCENT,
            accent_amber: c::WARN,
        }
    }
}

/// Registered interactive hit region for live Win32 mouse and `--headless-ui-test`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UiHitRegion {
    pub id: String,
    pub rect: Rect,
    pub panel: PanelId,
}

/// Snapshot of pointer & keyboard modifiers passed identically from Win32 or headless UI tests.
#[derive(Clone, Debug, Default)]
pub struct UiInputState {
    pub mouse_x: f32,
    pub mouse_y: f32,
    pub mouse_dx: f32,
    pub mouse_dy: f32,
    pub left_down: bool,
    pub left_clicked: bool,
    pub left_released: bool,
    pub right_down: bool,
    pub right_clicked: bool,
    pub wheel_delta: f32,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub pressed_keys: BTreeSet<u32>,
    pub just_pressed_keys: BTreeSet<u32>,
    pub typed_chars: Vec<char>,
    pub backspace: bool,
    pub enter: bool,
}

/// Frames the pointer must rest on a control before its tooltip shows.
pub const TOOLTIP_DELAY_FRAMES: u32 = 12;

/// Immediate-mode UI draw & hit-test builder backed by [`UiDrawList`].
pub struct UiBuilder {
    pub draw: UiDrawList,
    pub hit_regions: Vec<UiHitRegion>,
    pub palette: StudioPalette,
    pub input: UiInputState,
    pub clicked_id: Option<String>,
    pub hovered_id: Option<String>,
    pub ui_scale: f32,
    /// Focus mode: leave the viewport edge undrawn.
    pub hide_viewport_border: bool,
    /// The tooltip text on show, if any (for tests).
    pub tooltip_shown: Option<String>,
    tip_candidate: Option<(String, Rect)>,
    tip_id: Option<String>,
    tip_frames: u32,
    panel_rects: [Option<Rect>; 6],
    screen_size: (u32, u32),
}

impl Default for UiBuilder {
    fn default() -> Self {
        Self::new(1.0)
    }
}

impl UiBuilder {
    pub fn new(ui_scale: f32) -> Self {
        Self {
            draw: UiDrawList::default(),
            hit_regions: Vec::new(),
            palette: StudioPalette::default(),
            input: UiInputState::default(),
            clicked_id: None,
            hovered_id: None,
            ui_scale: ui_scale.clamp(0.75, 2.5),
            hide_viewport_border: false,
            tooltip_shown: None,
            tip_candidate: None,
            tip_id: None,
            tip_frames: 0,
            panel_rects: [None; 6],
            screen_size: (0, 0),
        }
    }

    pub fn begin_frame(&mut self, input: UiInputState) {
        self.draw.clear();
        self.hit_regions.clear();
        self.input = input;
        self.clicked_id = None;
        self.hovered_id = None;
        self.panel_rects = [None; 6];
        self.screen_size = (0, 0);
    }

    pub fn set_screen_size(&mut self, width: u32, height: u32) {
        self.screen_size = (width, height);
    }

    pub fn panel_frame(&mut self, panel: PanelId, rect: Rect, title: Option<&str>) -> Rect {
        self.panel_rects[panel.index()] = Some(rect);
        let bg = match panel {
            PanelId::Toolbar | PanelId::StatusBar => self.palette.bg_toolbar,
            _ => self.palette.bg_panel,
        };
        self.draw.set_clip(Some(rect.clip_u32()));
        if panel != PanelId::Viewport {
            self.draw.push_rect(
                [rect.x, rect.y, rect.w, rect.h],
                bg,
                self.palette.border,
                1.0,
                0.0,
            );
        } else if !self.hide_viewport_border {
            // Transparent interior so 3D swapchain renders through; draw crisp border only
            self.draw.push_rect(
                [rect.x, rect.y, rect.w, rect.h],
                [0.0, 0.0, 0.0, 0.0],
                self.palette.accent_cyan,
                1.5,
                0.0,
            );
        }

        if let Some(label) = title {
            let hdr_h = 30.0 * self.ui_scale;
            self.draw.push_rect(
                [rect.x, rect.y, rect.w, hdr_h],
                self.palette.bg_panel_alt,
                color::CLEAR,
                0.0,
                0.0,
            );
            self.draw.push_rect(
                [rect.x, rect.y + hdr_h - 1.0, rect.w, 1.0],
                color::SEPARATOR,
                color::CLEAR,
                0.0,
                0.0,
            );
            self.draw.push_text(
                rect.x + space::MD,
                rect.y + (hdr_h - 14.0 * self.ui_scale) * 0.5,
                self.ui_scale * type_scale::TITLE,
                self.palette.text_primary,
                label,
            );
            Rect::new(
                rect.x + space::SM,
                rect.y + hdr_h + space::SM,
                (rect.w - 2.0 * space::SM).max(0.0),
                (rect.h - hdr_h - 2.0 * space::SM).max(0.0),
            )
        } else {
            rect.inset(4.0)
        }
    }

    /// A button in the default style for its id (the Play button is primary, the rest normal).
    pub fn button(
        &mut self,
        panel: PanelId,
        id: &str,
        rect: Rect,
        label: &str,
        active: bool,
    ) -> bool {
        let kind = match id {
            "pie.stop" => ButtonKind::Danger,
            _ => ButtonKind::Normal,
        };
        self.button_styled(panel, id, rect, label, active, kind, None)
    }

    /// A button with an explicit kind and an optional icon. With an empty `label` it is
    /// icon-only (give it a tooltip in `theme::control_info`).
    #[allow(clippy::too_many_arguments)]
    pub fn button_styled(
        &mut self,
        panel: PanelId,
        id: &str,
        rect: Rect,
        label: &str,
        active: bool,
        kind: ButtonKind,
        icon: Option<Icon>,
    ) -> bool {
        let rect = if let Some(panel_rect) = self.panel_rects[panel.index()] {
            let Some(clipped) = rect.intersect(&panel_rect) else {
                return false;
            };
            clipped
        } else if rect.is_non_empty() {
            rect
        } else {
            return false;
        };
        let hovered = rect.contains(self.input.mouse_x, self.input.mouse_y);
        if hovered {
            self.hovered_id = Some(id.to_string());
            self.tip_candidate = Some((id.to_string(), rect));
        }
        let pressed = hovered && self.input.left_down;
        let clicked = hovered && self.input.left_clicked;
        if clicked {
            self.clicked_id = Some(id.to_string());
        }
        self.hit_regions.push(UiHitRegion {
            id: id.to_string(),
            rect,
            panel,
        });
        let (bg, border, text_color) = match kind {
            ButtonKind::Primary | ButtonKind::Danger => {
                let base = if kind == ButtonKind::Primary { color::GO } else { color::STOP };
                let hot = if kind == ButtonKind::Primary { color::GO_HOVER } else { [1.0, 0.42, 0.40, 1.0] };
                let bg = if pressed { [base[0] * 0.8, base[1] * 0.8, base[2] * 0.8, 1.0] } else if hovered { hot } else { base };
                (bg, color::CLEAR, [1.0, 1.0, 1.0, 1.0])
            }
            ButtonKind::Ghost => {
                let bg = if active {
                    color::ACCENT_SOFT
                } else if pressed {
                    color::SURFACE_PRESSED
                } else if hovered {
                    color::SURFACE_HOVER
                } else {
                    color::CLEAR
                };
                let border = if active { color::ACCENT } else { color::CLEAR };
                (bg, border, if active || hovered { color::TEXT } else { [0.82, 0.84, 0.88, 1.0] })
            }
            ButtonKind::Normal => {
                let bg = if active {
                    if pressed { color::ACCENT_PRESSED } else if hovered { color::ACCENT_HOVER } else { color::ACCENT }
                } else if pressed {
                    color::SURFACE_PRESSED
                } else if hovered {
                    color::SURFACE_HOVER
                } else {
                    color::SURFACE_2
                };
                let border = if active { color::ACCENT } else { color::SEPARATOR };
                (bg, border, if active { [1.0, 1.0, 1.0, 1.0] } else { color::TEXT })
            }
        };
        let radius = if kind == ButtonKind::Ghost { radius::SM } else { radius::MD };
        self.draw
            .push_rect([rect.x, rect.y, rect.w, rect.h], bg, border, 1.0, radius);
        let scale = self.ui_scale * type_scale::BODY;
        let text_w = if label.is_empty() {
            0.0
        } else {
            UiDrawList::measure_text_width(label, scale)
        };
        let icon_px = (rect.h - 8.0).clamp(10.0, 18.0);
        let gap = if icon.is_some() && !label.is_empty() { 6.0 } else { 0.0 };
        let icon_w = if icon.is_some() { icon_px } else { 0.0 };
        let total = icon_w + gap + text_w;
        let mut x = rect.x + ((rect.w - total) * 0.5).max(4.0);
        if let Some(ic) = icon {
            draw_icon(
                &mut self.draw,
                [x, rect.y + (rect.h - icon_px) * 0.5, icon_px, icon_px],
                text_color,
                ic,
            );
            x += icon_w + gap;
        }
        if !label.is_empty() {
            let ty = rect.y + ((rect.h - 14.0 * self.ui_scale) * 0.5).max(1.0);
            self.draw.push_text(x, ty, scale, text_color, label);
        }
        clicked
    }

    /// Register a clickable area drawn by the caller. Returns (hovered, clicked).
    pub fn hit(&mut self, panel: PanelId, id: &str, rect: Rect) -> (bool, bool) {
        let rect = if let Some(panel_rect) = self.panel_rects[panel.index()] {
            let Some(clipped) = rect.intersect(&panel_rect) else {
                return (false, false);
            };
            clipped
        } else {
            rect
        };
        if !rect.is_non_empty() {
            return (false, false);
        }
        let hovered = rect.contains(self.input.mouse_x, self.input.mouse_y);
        let clicked = hovered && self.input.left_clicked;
        if hovered {
            self.hovered_id = Some(id.to_string());
            self.tip_candidate = Some((id.to_string(), rect));
        }
        if clicked {
            self.clicked_id = Some(id.to_string());
        }
        self.hit_regions.push(UiHitRegion {
            id: id.to_string(),
            rect,
            panel,
        });
        (hovered, clicked)
    }

    /// A single-line text box. Returns true when it was clicked (the caller then gives it the
    /// keyboard). Shows `placeholder` while empty and a caret while `focused`.
    pub fn text_field(
        &mut self,
        panel: PanelId,
        id: &str,
        rect: Rect,
        text: &str,
        placeholder: &str,
        focused: bool,
    ) -> bool {
        let rect = if let Some(panel_rect) = self.panel_rects[panel.index()] {
            let Some(clipped) = rect.intersect(&panel_rect) else {
                return false;
            };
            clipped
        } else {
            rect
        };
        if !rect.is_non_empty() {
            return false;
        }
        let hovered = rect.contains(self.input.mouse_x, self.input.mouse_y);
        let clicked = hovered && self.input.left_clicked;
        if hovered {
            self.hovered_id = Some(id.to_string());
        }
        if clicked {
            self.clicked_id = Some(id.to_string());
        }
        self.hit_regions.push(UiHitRegion {
            id: id.to_string(),
            rect,
            panel,
        });
        let border = if focused {
            color::ACCENT
        } else if hovered {
            color::TEXT_MUTED
        } else {
            color::SEPARATOR
        };
        self.draw
            .push_rect([rect.x, rect.y, rect.w, rect.h], color::SURFACE_0, border, 1.0, radius::SM);
        let pad = space::SM;
        let icon_px = 12.0;
        draw_icon(
            &mut self.draw,
            [rect.x + pad, rect.y + (rect.h - icon_px) * 0.5, icon_px, icon_px],
            color::TEXT_MUTED,
            Icon::Search,
        );
        let tx = rect.x + pad + icon_px + space::SM;
        let scale = self.ui_scale * type_scale::BODY;
        let room = (rect.right() - tx - pad).max(8.0);
        let ty = rect.y + ((rect.h - 14.0 * self.ui_scale) * 0.5).max(1.0);
        if text.is_empty() && !focused {
            let ph = fit_tail(placeholder, scale, room, false);
            self.draw.push_text(tx, ty, scale, color::TEXT_DISABLED, &ph);
        } else {
            let mut shown = fit_tail(text, scale, room - 6.0, true);
            if focused {
                shown.push('|');
            }
            self.draw.push_text(tx, ty, scale, color::TEXT, &shown);
        }
        clicked
    }

    /// Draw the tooltip of the control the pointer has rested on for a moment. Call last in a
    /// frame so it lies over everything.
    pub fn draw_tooltip(&mut self) {
        let Some((id, rect)) = self.tip_candidate.take() else {
            self.tip_id = None;
            self.tip_frames = 0;
            self.tooltip_shown = None;
            return;
        };
        if self.tip_id.as_deref() == Some(id.as_str()) {
            self.tip_frames += 1;
        } else {
            self.tip_id = Some(id.clone());
            self.tip_frames = 0;
        }
        self.tooltip_shown = None;
        if self.tip_frames < TOOLTIP_DELAY_FRAMES {
            return;
        }
        let Some(text) = tooltip_text(&id) else {
            return;
        };
        let scale = self.ui_scale * type_scale::BODY;
        let w = UiDrawList::measure_text_width(&text, scale) + 2.0 * space::SM;
        let h = 24.0;
        let (sw, sh) = (self.screen_size.0 as f32, self.screen_size.1 as f32);
        let mut x = rect.x;
        let mut y = rect.bottom() + space::XS + 2.0;
        if sw > 0.0 {
            x = x.min(sw - w - 4.0).max(4.0);
        }
        if sh > 0.0 && y + h > sh - 2.0 {
            y = rect.y - h - space::XS - 2.0;
        }
        self.draw.set_clip(None);
        self.draw.push_rect([x, y, w, h], color::SURFACE_0, color::SEPARATOR, 1.0, radius::SM);
        self.draw
            .push_text(x + space::SM, y + 5.0 * self.ui_scale, scale, color::TEXT, &text);
        self.tooltip_shown = Some(text);
    }

    pub fn label(&mut self, x: f32, y: f32, color: [f32; 4], text: &str) {
        self.draw.push_text(x, y, self.ui_scale * 0.9, color, text);
    }

    pub fn hit_test(&self, x: f32, y: f32) -> Option<&UiHitRegion> {
        self.hit_regions.iter().rev().find(|r| r.rect.contains(x, y))
    }

    pub fn validate_hit_regions(&self) -> Result<(), String> {
        let screen_rect = if self.screen_size.0 > 0 && self.screen_size.1 > 0 {
            Some(Rect::new(
                0.0,
                0.0,
                self.screen_size.0 as f32,
                self.screen_size.1 as f32,
            ))
        } else {
            None
        };
        for (idx, r) in self.hit_regions.iter().enumerate() {
            if !r.rect.is_non_empty() {
                return Err(format!("empty hit region '{}'", r.id));
            }
            if let Some(panel_rect) = self.panel_rects[r.panel.index()] {
                if !panel_rect.contains_rect(&r.rect, 0.5) {
                    return Err(format!(
                        "hit region '{}' ({:?}) overflows panel {:?} {:?}",
                        r.id, r.rect, r.panel, panel_rect
                    ));
                }
            }
            if let Some(sr) = screen_rect {
                if !sr.contains_rect(&r.rect, 0.5) {
                    return Err(format!(
                        "hit region '{}' ({:?}) overflows screen {:?}",
                        r.id, r.rect, sr
                    ));
                }
            }
            for other in &self.hit_regions[(idx + 1)..] {
                if r.rect.intersects(&other.rect) {
                    return Err(format!(
                        "hit region '{}' ({:?}) overlaps '{}' ({:?})",
                        r.id, r.rect, other.id, other.rect
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn validate_hit_regions_for_layout(&self, layout: &StudioLayout) -> Result<(), String> {
        let screen_rect = Rect::new(
            0.0,
            0.0,
            layout.screen_width as f32,
            layout.screen_height as f32,
        );
        for (idx, r) in self.hit_regions.iter().enumerate() {
            if !r.rect.is_non_empty() {
                return Err(format!("empty hit region '{}'", r.id));
            }
            let panel_rect = layout.panel_rect(r.panel);
            if !panel_rect.contains_rect(&r.rect, 0.5) {
                return Err(format!(
                    "hit region '{}' ({:?}) overflows panel {:?} {:?}",
                    r.id, r.rect, r.panel, panel_rect
                ));
            }
            if !screen_rect.contains_rect(&r.rect, 0.5) {
                return Err(format!(
                    "hit region '{}' ({:?}) overflows screen {:?}",
                    r.id, r.rect, screen_rect
                ));
            }
            for other in &self.hit_regions[(idx + 1)..] {
                if r.rect.intersects(&other.rect) {
                    return Err(format!(
                        "hit region '{}' ({:?}) overlaps '{}' ({:?})",
                        r.id, r.rect, other.id, other.rect
                    ));
                }
            }
        }
        Ok(())
    }
}

/// Apply this frame's typed characters and backspace to `buf`.
pub fn edit_text(buf: &mut String, input: &UiInputState) {
    for &c in &input.typed_chars {
        if !c.is_control() {
            buf.push(c);
        }
    }
    if input.backspace {
        buf.pop();
    }
}

/// `text` cut to `width` pixels: from the end (so the caret end stays visible) when
/// `keep_tail`, else with "..." after the head.
fn fit_tail(text: &str, scale: f32, width: f32, keep_tail: bool) -> String {
    if UiDrawList::measure_text_width(text, scale) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    if keep_tail {
        let mut start = 0;
        while start < chars.len() {
            let s: String = chars[start..].iter().collect();
            if UiDrawList::measure_text_width(&s, scale) <= width {
                return s;
            }
            start += 1;
        }
        String::new()
    } else {
        let mut out = String::new();
        for &c in &chars {
            let mut n = out.clone();
            n.push(c);
            n.push_str("...");
            if UiDrawList::measure_text_width(&n, scale) > width {
                break;
            }
            out.push(c);
        }
        out.push_str("...");
        out
    }
}
