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
        // UE5.5-inspired neutral charcoal workstation palette with crisp electric blue accents.
        Self {
            bg_toolbar: [0.102, 0.102, 0.106, 0.99],
            bg_panel: [0.118, 0.118, 0.125, 0.98],
            bg_panel_alt: [0.145, 0.145, 0.155, 0.98],
            bg_button: [0.176, 0.176, 0.188, 1.0],
            bg_button_hover: [0.235, 0.240, 0.255, 1.0],
            bg_button_active: [0.176, 0.498, 0.976, 1.0],
            border: [0.205, 0.205, 0.220, 1.0],
            text_primary: [0.93, 0.94, 0.96, 1.0],
            text_muted: [0.64, 0.66, 0.70, 1.0],
            accent_cyan: [0.176, 0.498, 0.976, 1.0],
            accent_amber: [0.96, 0.68, 0.20, 1.0],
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
            let hdr_h = 26.0 * self.ui_scale;
            self.draw.push_rect(
                [rect.x + 1.0, rect.y + 1.0, (rect.w - 2.0).max(0.0), hdr_h],
                self.palette.bg_panel_alt,
                self.palette.border,
                1.0,
                0.0,
            );
            self.draw.push_text(
                rect.x + 8.0,
                rect.y + 5.0 * self.ui_scale,
                self.ui_scale,
                self.palette.text_primary,
                label,
            );
            Rect::new(
                rect.x + 4.0,
                rect.y + hdr_h + 4.0,
                (rect.w - 8.0).max(0.0),
                (rect.h - hdr_h - 8.0).max(0.0),
            )
        } else {
            rect.inset(4.0)
        }
    }

    pub fn button(
        &mut self,
        panel: PanelId,
        id: &str,
        rect: Rect,
        label: &str,
        active: bool,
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
        }
        let clicked = hovered && self.input.left_clicked;
        if clicked {
            self.clicked_id = Some(id.to_string());
        }
        self.hit_regions.push(UiHitRegion {
            id: id.to_string(),
            rect,
            panel,
        });
        let bg = if active {
            self.palette.bg_button_active
        } else if hovered {
            self.palette.bg_button_hover
        } else {
            self.palette.bg_button
        };
        let border = if active {
            self.palette.accent_cyan
        } else {
            self.palette.border
        };
        self.draw
            .push_rect([rect.x, rect.y, rect.w, rect.h], bg, border, 1.0, 4.0);
        let text_w = UiDrawList::measure_text_width(label, self.ui_scale * 0.9);
        let tx = rect.x + ((rect.w - text_w) * 0.5).max(4.0);
        let ty = rect.y + ((rect.h - 14.0 * self.ui_scale) * 0.5).max(2.0);
        self.draw.push_text(
            tx,
            ty,
            self.ui_scale * 0.9,
            self.palette.text_primary,
            label,
        );
        clicked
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
