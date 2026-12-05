//! Retained data-driven UI tree, flexbox/grid/anchor/scroll layout solver, theme & colorblind
//! remapping, reactive data bindings, focus/gamepad navigation, drag-and-drop state machine,
//! and GPU-ready draw command list (`UiDrawList`).
//!
//! Screens are pure JSON-serializable data (`UiScreenDoc`), so AI agents and designers can author
//! and edit screens without writing engine code.

use crate::ui_font::{shape_text, FontStack, GlyphAtlas, TextAlign};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::ops::Range;

// ============================================================================
// Theme & Colorblind Remapping
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorblindProfile {
    #[default]
    Off,
    Protanopia,
    Deuteranopia,
    Tritanopia,
}

/// Data-driven UI theme (neutral high-legibility palette).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiTheme {
    pub name: String,
    pub panel_bg: [f32; 4],
    pub panel_bg_elevated: [f32; 4],
    pub panel_border: [f32; 4],
    pub text_primary: [f32; 4],
    pub text_secondary: [f32; 4],
    pub accent_primary: [f32; 4],
    pub accent_positive: [f32; 4],
    pub accent_warning: [f32; 4],
    pub accent_danger: [f32; 4],
    pub focus_ring: [f32; 4],
    pub corner_radius: f32,
    pub border_width: f32,
    pub colorblind: ColorblindProfile,
    pub high_contrast: bool,
    pub hud_scale: f32,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            name: "aether_neutral_dark".to_string(),
            panel_bg: [0.07, 0.08, 0.10, 0.90],
            panel_bg_elevated: [0.11, 0.13, 0.16, 0.94],
            panel_border: [0.36, 0.42, 0.50, 0.65],
            text_primary: [0.94, 0.95, 0.97, 1.0],
            text_secondary: [0.60, 0.65, 0.71, 1.0],
            accent_primary: [0.32, 0.58, 0.89, 1.0],
            accent_positive: [0.31, 0.72, 0.47, 1.0],
            accent_warning: [0.88, 0.63, 0.19, 1.0],
            accent_danger: [0.86, 0.30, 0.27, 1.0],
            focus_ring: [0.40, 0.72, 1.0, 0.95],
            corner_radius: 4.0,
            border_width: 1.0,
            colorblind: ColorblindProfile::Off,
            high_contrast: false,
            hud_scale: 1.0,
        }
    }
}

impl UiTheme {
    /// Apply active colorblind & high-contrast remapping to an RGBA color.
    pub fn map_color(&self, rgba: [f32; 4]) -> [f32; 4] {
        let [r, g, b, a] = rgba;
        let mut out = match self.colorblind {
            ColorblindProfile::Off => [r, g, b, a],
            ColorblindProfile::Protanopia => [
                (0.567 * r + 0.433 * g).clamp(0.0, 1.0),
                (0.558 * r + 0.442 * g).clamp(0.0, 1.0),
                (0.242 * g + 0.758 * b).clamp(0.0, 1.0),
                a,
            ],
            ColorblindProfile::Deuteranopia => [
                (0.625 * r + 0.375 * g).clamp(0.0, 1.0),
                (0.700 * r + 0.300 * g).clamp(0.0, 1.0),
                (0.300 * g + 0.700 * b).clamp(0.0, 1.0),
                a,
            ],
            ColorblindProfile::Tritanopia => [
                (0.950 * r + 0.050 * g).clamp(0.0, 1.0),
                (0.433 * g + 0.567 * b).clamp(0.0, 1.0),
                (0.475 * g + 0.525 * b).clamp(0.0, 1.0),
                a,
            ],
        };
        if self.high_contrast {
            let luma = 0.299 * out[0] + 0.587 * out[1] + 0.114 * out[2];
            if luma > 0.45 {
                out[0] = (out[0] * 1.15).min(1.0);
                out[1] = (out[1] * 1.15).min(1.0);
                out[2] = (out[2] * 1.15).min(1.0);
            } else {
                out[0] *= 0.75;
                out[1] *= 0.75;
                out[2] *= 0.75;
                out[3] = (out[3] * 1.15).min(1.0);
            }
        }
        out
    }

    pub fn effective_border_width(&self, w: f32) -> f32 {
        if self.high_contrast {
            (w * 1.5).max(1.5)
        } else {
            w
        }
    }
}

// ============================================================================
// Data Model & Template Bindings
// ============================================================================

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum UiValue {
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    List(Vec<UiValue>),
    Map(BTreeMap<String, UiValue>),
}

impl UiValue {
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            UiValue::Float(v) => Some(*v),
            UiValue::Int(v) => Some(*v as f64),
            UiValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            UiValue::Bool(b) => Some(*b),
            UiValue::Int(i) => Some(*i != 0),
            UiValue::Float(f) => Some(f.abs() > 1e-6),
            _ => None,
        }
    }

    pub fn format_with_spec(&self, precision: Option<usize>) -> String {
        match self {
            UiValue::Bool(b) => if *b { "ON" } else { "OFF" }.to_string(),
            UiValue::Int(i) => i.to_string(),
            UiValue::Float(f) => match precision {
                Some(p) => format!("{:.*}", p, f),
                None => {
                    if (f - f.round()).abs() < 1e-4 {
                        format!("{:.0}", f)
                    } else {
                        format!("{:.1}", f)
                    }
                }
            },
            UiValue::Text(s) => s.clone(),
            UiValue::List(l) => format!("[{} items]", l.len()),
            UiValue::Map(m) => format!("{{{} keys}}", m.len()),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UiDataModel {
    pub values: BTreeMap<String, UiValue>,
}

impl UiDataModel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(&mut self, key: impl Into<String>, value: UiValue) {
        self.values.insert(key.into(), value);
    }

    pub fn set_f32(&mut self, key: impl Into<String>, value: f32) {
        self.values.insert(key.into(), UiValue::Float(f64::from(value)));
    }

    pub fn set_i64(&mut self, key: impl Into<String>, value: i64) {
        self.values.insert(key.into(), UiValue::Int(value));
    }

    pub fn set_bool(&mut self, key: impl Into<String>, value: bool) {
        self.values.insert(key.into(), UiValue::Bool(value));
    }

    pub fn set_text(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.values.insert(key.into(), UiValue::Text(value.into()));
    }

    pub fn get(&self, key: &str) -> Option<&UiValue> {
        self.values.get(key)
    }

    pub fn get_f32(&self, key: &str) -> Option<f32> {
        self.values.get(key)?.as_f64().map(|v| v as f32)
    }

    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.values.get(key)?.as_bool()
    }

    /// Interpolate `{key}` and `{key:.1}` placeholders against the data model.
    pub fn interpolate(&self, template: &str) -> String {
        if !template.contains('{') {
            return template.to_string();
        }
        let mut out = String::with_capacity(template.len() + 16);
        let bytes = template.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                if let Some(rel_end) = template[i + 1..].find('}') {
                    let expr = &template[i + 1..i + 1 + rel_end];
                    let (key, prec) = if let Some((k, fmt)) = expr.split_once(':') {
                        let p = fmt.strip_prefix('.').and_then(|d| d.parse::<usize>().ok());
                        (k.trim(), p)
                    } else {
                        (expr.trim(), None)
                    };
                    if let Some(val) = self.values.get(key) {
                        out.push_str(&val.format_with_spec(prec));
                    } else {
                        out.push('{');
                        out.push_str(expr);
                        out.push('}');
                    }
                    i += rel_end + 2;
                    continue;
                }
            }
            if let Some(ch) = template[i..].chars().next() {
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        out
    }
}

// ============================================================================
// Retained Screen Document Schema (Data-Driven Authoring)
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAnchor {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    CenterLeft,
    Center,
    CenterRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiSize {
    #[default]
    Auto,
    Px(f32),
    Percent(f32),
    Fill,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiAlign {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UiTextAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl From<UiTextAlign> for TextAlign {
    fn from(v: UiTextAlign) -> Self {
        match v {
            UiTextAlign::Left => TextAlign::Left,
            UiTextAlign::Center => TextAlign::Center,
            UiTextAlign::Right => TextAlign::Right,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UiNodeKind {
    #[default]
    Stack,
    Row {
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        align: UiAlign,
    },
    Column {
        #[serde(default)]
        gap: f32,
        #[serde(default)]
        align: UiAlign,
    },
    Grid {
        cols: u32,
        cell_w: f32,
        cell_h: f32,
        #[serde(default)]
        gap: f32,
    },
    Scroll {
        #[serde(default)]
        scroll_y: f32,
        #[serde(default)]
        gap: f32,
    },
    Panel {
        #[serde(default)]
        bg: Option<[f32; 4]>,
        #[serde(default)]
        border: Option<[f32; 4]>,
        #[serde(default)]
        border_width: Option<f32>,
        #[serde(default)]
        corner_radius: Option<f32>,
    },
    NineSlice {
        texture: String,
        /// `[left, top, right, bottom]` border margins in pixels.
        border: [f32; 4],
        #[serde(default)]
        tint: Option<[f32; 4]>,
    },
    Image {
        texture: String,
        #[serde(default)]
        uv_rect: Option<[f32; 4]>,
        #[serde(default)]
        tint: Option<[f32; 4]>,
    },
    Text {
        text: String,
        #[serde(default = "default_font_size")]
        font_size: f32,
        #[serde(default)]
        color: Option<[f32; 4]>,
        #[serde(default)]
        align: UiTextAlign,
        #[serde(default)]
        wrap: bool,
        #[serde(default)]
        max_lines: Option<usize>,
    },
    ProgressBar {
        value: f32,
        #[serde(default)]
        min: f32,
        #[serde(default = "default_one")]
        max: f32,
        #[serde(default)]
        fill_color: Option<[f32; 4]>,
        #[serde(default)]
        track_color: Option<[f32; 4]>,
        #[serde(default)]
        corner_radius: f32,
    },
    RadialArc {
        /// Progress in `[0, 1]`.
        value: f32,
        #[serde(default = "default_start_deg")]
        start_deg: f32,
        #[serde(default = "default_sweep_deg")]
        sweep_deg: f32,
        #[serde(default = "default_thickness")]
        thickness: f32,
        #[serde(default)]
        color: Option<[f32; 4]>,
        #[serde(default)]
        track_color: Option<[f32; 4]>,
    },
    Button {
        label: String,
        action_id: String,
        #[serde(default = "default_font_size")]
        font_size: f32,
        #[serde(default)]
        bg: Option<[f32; 4]>,
        #[serde(default)]
        border: Option<[f32; 4]>,
        #[serde(default)]
        text_color: Option<[f32; 4]>,
        #[serde(default)]
        hold_sec: f32,
    },
    Slider {
        value: f32,
        #[serde(default)]
        min: f32,
        #[serde(default = "default_one")]
        max: f32,
        #[serde(default)]
        label: Option<String>,
    },
    Toggle {
        checked: bool,
        #[serde(default)]
        label: Option<String>,
    },
    Spacer,
}

fn default_font_size() -> f32 {
    16.0
}
fn default_one() -> f32 {
    1.0
}
fn default_start_deg() -> f32 {
    -90.0
}
fn default_sweep_deg() -> f32 {
    360.0
}
fn default_thickness() -> f32 {
    4.0
}
fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiBindings {
    pub text: Option<String>,
    pub value: Option<String>,
    pub visible: Option<String>,
    pub opacity: Option<String>,
    pub checked: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiNodeSpec {
    pub id: String,
    pub kind: UiNodeKind,
    pub anchor: UiAnchor,
    /// Offset from anchor in logical pixels (`[x, y]`).
    pub offset: [f32; 2],
    /// Optional percent offset relative to parent (`[x_pct, y_pct]` in `0..100`).
    pub offset_pct: Option<[f32; 2]>,
    pub width: UiSize,
    pub height: UiSize,
    /// `[left, top, right, bottom]` inner padding in logical pixels.
    pub padding: [f32; 4],
    /// `[left, top, right, bottom]` outer margin in logical pixels.
    pub margin: [f32; 4],
    pub flex_grow: f32,
    pub z_index: i32,
    pub clip_children: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_one")]
    pub opacity: f32,
    pub focusable: bool,
    pub draggable: bool,
    pub drop_target: bool,
    pub tooltip: Option<String>,
    pub bindings: UiBindings,
    pub children: Vec<UiNodeSpec>,
}

impl Default for UiNodeSpec {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: UiNodeKind::Stack,
            anchor: UiAnchor::TopLeft,
            offset: [0.0, 0.0],
            offset_pct: None,
            width: UiSize::Auto,
            height: UiSize::Auto,
            padding: [0.0; 4],
            margin: [0.0; 4],
            flex_grow: 0.0,
            z_index: 0,
            clip_children: false,
            visible: true,
            opacity: 1.0,
            focusable: false,
            draggable: false,
            drop_target: false,
            tooltip: None,
            bindings: UiBindings::default(),
            children: Vec::new(),
        }
    }
}

impl UiNodeSpec {
    pub fn new(id: impl Into<String>, kind: UiNodeKind) -> Self {
        let focusable = matches!(
            kind,
            UiNodeKind::Button { .. } | UiNodeKind::Slider { .. } | UiNodeKind::Toggle { .. }
        );
        Self {
            id: id.into(),
            kind,
            focusable,
            ..Self::default()
        }
    }

    pub fn with_size(mut self, w: UiSize, h: UiSize) -> Self {
        self.width = w;
        self.height = h;
        self
    }

    pub fn with_anchor(mut self, anchor: UiAnchor, offset: [f32; 2]) -> Self {
        self.anchor = anchor;
        self.offset = offset;
        self
    }

    pub fn with_padding(mut self, p: [f32; 4]) -> Self {
        self.padding = p;
        self
    }

    pub fn with_children(mut self, children: Vec<UiNodeSpec>) -> Self {
        self.children = children;
        self
    }
}

/// Complete data-driven UI screen document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiScreenDoc {
    pub name: String,
    pub reference_width: f32,
    pub reference_height: f32,
    pub theme: UiTheme,
    pub root: UiNodeSpec,
}

impl Default for UiScreenDoc {
    fn default() -> Self {
        Self {
            name: "untitled_screen".to_string(),
            reference_width: 1920.0,
            reference_height: 1080.0,
            theme: UiTheme::default(),
            root: UiNodeSpec::new("root", UiNodeKind::Stack)
                .with_size(UiSize::Fill, UiSize::Fill),
        }
    }
}

// ============================================================================
// Resolved Layout, Hit-Testing, Focus & Drag-and-Drop
// ============================================================================

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl ResolvedRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    pub fn center(&self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedNodeInfo {
    pub id: String,
    pub rect: ResolvedRect,
    pub visible: bool,
    pub focusable: bool,
    pub draggable: bool,
    pub drop_target: bool,
    pub z_index: i32,
    pub clip: Option<[u32; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DragPayload {
    pub source_id: String,
    pub item_id: String,
    pub label: String,
    pub size_cells: [u32; 2],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DropEvent {
    pub source_id: String,
    pub target_id: String,
    pub payload: DragPayload,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FocusNavDir {
    Up,
    Down,
    Left,
    Right,
}

// ============================================================================
// GPU-Ready Draw List (Consumed by `aether_render::UiRenderPass`)
// ============================================================================

pub const UI_QUAD_MODE_RECT: u32 = 0;
pub const UI_QUAD_MODE_MSDF_GLYPH: u32 = 1;
pub const UI_QUAD_MODE_NINESLICE: u32 = 2;
pub const UI_QUAD_MODE_RADIAL_ARC: u32 = 3;

/// Single instanced 2D UI quad.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiDrawQuad {
    /// `[x, y, w, h]` in physical pixels.
    pub rect: [f32; 4],
    /// `[u0, v0, u1, v1]` in normalized atlas/texture space.
    pub uv_rect: [f32; 4],
    /// Linear/sRGB RGBA fill or glyph color.
    pub color: [f32; 4],
    /// Border color (mode 0) or track color (mode 3).
    pub border_color: [f32; 4],
    /// Mode 0: `[corner_radius, border_width, 0.0, 0.0]`
    /// Mode 1: `[px_range, 0.0, 1.0, 0.0]`
    /// Mode 2: `[border_l, border_t, 2.0, border_r]`
    /// Mode 3: `[start_rad, sweep_rad, 3.0, inner_ratio]`
    pub params: [f32; 4],
    /// Extra per-mode parameters (e.g. Mode 2 `[border_b, 0, 0, 0]`, Mode 3 `[value, thickness_px, 0, 0]`).
    pub extra: [f32; 4],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiDrawBatch {
    pub clip: Option<[u32; 4]>,
    pub range: Range<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct UiDrawList {
    pub quads: Vec<UiDrawQuad>,
    pub batches: Vec<UiDrawBatch>,
    pub current_clip: Option<[u32; 4]>,
    pub text_runs: usize,
}

impl UiDrawList {
    pub fn clear(&mut self) {
        self.quads.clear();
        self.batches.clear();
        self.current_clip = None;
        self.text_runs = 0;
    }

    pub fn set_clip(&mut self, clip: Option<[u32; 4]>) {
        self.current_clip = clip;
    }

    pub fn push_quad(&mut self, quad: UiDrawQuad) {
        if !quad.rect[2].is_finite()
            || !quad.rect[3].is_finite()
            || quad.rect[2] <= 0.0
            || quad.rect[3] <= 0.0
        {
            return;
        }
        let idx = self.quads.len() as u32;
        self.quads.push(quad);
        if let Some(last) = self.batches.last_mut() {
            if last.clip == self.current_clip && last.range.end == idx {
                last.range.end = idx + 1;
                return;
            }
        }
        self.batches.push(UiDrawBatch {
            clip: self.current_clip,
            range: idx..(idx + 1),
        });
    }

    pub fn push_rect(
        &mut self,
        rect: [f32; 4],
        color: [f32; 4],
        border_color: [f32; 4],
        border_width: f32,
        corner_radius: f32,
    ) {
        self.push_quad(UiDrawQuad {
            rect,
            uv_rect: [0.0; 4],
            color,
            border_color,
            params: [corner_radius, border_width, UI_QUAD_MODE_RECT as f32, 0.0],
            extra: [0.0; 4],
        });
    }

    pub fn push_nineslice(
        &mut self,
        rect: [f32; 4],
        tint: [f32; 4],
        border: [f32; 4],
        uv_rect: [f32; 4],
    ) {
        self.push_quad(UiDrawQuad {
            rect,
            uv_rect,
            color: tint,
            border_color: [0.0; 4],
            params: [border[0], border[1], UI_QUAD_MODE_NINESLICE as f32, border[2]],
            extra: [border[3], 0.0, 0.0, 0.0],
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_radial_arc(
        &mut self,
        rect: [f32; 4],
        value: f32,
        start_deg: f32,
        sweep_deg: f32,
        thickness_px: f32,
        color: [f32; 4],
        track_color: [f32; 4],
    ) {
        let radius = (rect[2].min(rect[3]) * 0.5).max(1.0);
        let inner_ratio = (1.0 - thickness_px / radius).clamp(0.0, 0.98);
        self.push_quad(UiDrawQuad {
            rect,
            uv_rect: [0.0, 0.0, 1.0, 1.0],
            color,
            border_color: track_color,
            params: [
                start_deg.to_radians(),
                sweep_deg.to_radians(),
                UI_QUAD_MODE_RADIAL_ARC as f32,
                inner_ratio,
            ],
            extra: [value.clamp(0.0, 1.0), thickness_px, 0.0, 0.0],
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn push_text(
        &mut self,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
        x: f32,
        y: f32,
        font_size_px: f32,
        color: [f32; 4],
        text: &str,
        max_width: Option<f32>,
        max_lines: Option<usize>,
        align: TextAlign,
    ) {
        if text.is_empty() || color[3] <= 0.001 || font_size_px <= 0.5 {
            return;
        }
        self.text_runs += 1;
        let shaped = shape_text(fonts, atlas, text, font_size_px, max_width, max_lines, align);
        for g in shaped.glyphs {
            self.push_quad(UiDrawQuad {
                rect: [x + g.rect[0], y + g.rect[1], g.rect[2], g.rect[3]],
                uv_rect: g.uv_rect,
                color,
                border_color: [0.0; 4],
                params: [atlas.px_range, 0.0, UI_QUAD_MODE_MSDF_GLYPH as f32, 0.0],
                extra: [0.0; 4],
            });
        }
    }
}

// ============================================================================
// Retained UI Runtime (Layout, Hit-Test, Focus, Drag-and-Drop, Draw Gen)
// ============================================================================

#[derive(Clone, Debug, Default)]
pub struct UiRuntime {
    pub screen: UiScreenDoc,
    pub data: UiDataModel,
    pub resolved: Vec<ResolvedNodeInfo>,
    pub rects_by_id: BTreeMap<String, ResolvedRect>,
    pub hovered_id: Option<String>,
    pub focused_id: Option<String>,
    pub pressed_id: Option<String>,
    pub active_drag: Option<DragPayload>,
    pub drag_cursor: [f32; 2],
    pub scroll_offsets: BTreeMap<String, f32>,
}

impl UiRuntime {
    pub fn new(screen: UiScreenDoc) -> Self {
        Self {
            screen,
            ..Self::default()
        }
    }

    pub fn set_screen(&mut self, screen: UiScreenDoc) {
        self.screen = screen;
    }

    pub fn resolve_and_build(
        &mut self,
        viewport_w: f32,
        viewport_h: f32,
        dpi_scale: f32,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
        out: &mut UiDrawList,
    ) {
        let vw = viewport_w.max(1.0);
        let vh = viewport_h.max(1.0);
        let scale = (dpi_scale.max(0.5) * self.screen.theme.hud_scale.clamp(0.5, 2.0))
            * (vh / self.screen.reference_height.max(360.0));

        self.resolved.clear();
        self.rects_by_id.clear();
        out.clear();

        let root_bounds = ResolvedRect {
            x: 0.0,
            y: 0.0,
            w: vw,
            h: vh,
        };
        let root_clone = self.screen.root.clone();
        self.layout_and_emit(
            &root_clone,
            root_bounds,
            scale,
            1.0,
            None,
            fonts,
            atlas,
            out,
        );

        // If a drag is active, draw a floating ghost card at the cursor.
        if let Some(drag) = &self.active_drag {
            out.set_clip(None);
            let gw = (drag.size_cells[0].max(1) as f32 * 56.0 * scale).clamp(48.0, 260.0);
            let gh = (drag.size_cells[1].max(1) as f32 * 56.0 * scale).clamp(40.0, 220.0);
            let gx = self.drag_cursor[0] - gw * 0.5;
            let gy = self.drag_cursor[1] - gh * 0.5;
            let theme = &self.screen.theme;
            out.push_rect(
                [gx, gy, gw, gh],
                [0.14, 0.17, 0.20, 0.88],
                theme.map_color(theme.accent_warning),
                2.0 * scale,
                4.0 * scale,
            );
            out.push_text(
                fonts,
                atlas,
                gx + 8.0 * scale,
                gy + 8.0 * scale,
                14.0 * scale,
                theme.map_color(theme.text_primary),
                &drag.label,
                Some(gw - 16.0 * scale),
                Some(2),
                TextAlign::Left,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn layout_and_emit(
        &mut self,
        node: &UiNodeSpec,
        parent: ResolvedRect,
        scale: f32,
        parent_opacity: f32,
        parent_clip: Option<[u32; 4]>,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
        out: &mut UiDrawList,
    ) {
        let visible = node
            .bindings
            .visible
            .as_deref()
            .and_then(|k| self.data.get_bool(k))
            .unwrap_or(node.visible);
        if !visible {
            return;
        }
        let local_opacity = node
            .bindings
            .opacity
            .as_deref()
            .and_then(|k| self.data.get_f32(k))
            .unwrap_or(node.opacity)
            .clamp(0.0, 1.0);
        let eff_opacity = parent_opacity * local_opacity;
        if eff_opacity <= 0.001 {
            return;
        }

        let rect = self.compute_node_rect(node, parent, scale, fonts, atlas);
        if !node.id.is_empty() {
            self.rects_by_id.insert(node.id.clone(), rect);
            self.resolved.push(ResolvedNodeInfo {
                id: node.id.clone(),
                rect,
                visible: true,
                focusable: node.focusable,
                draggable: node.draggable,
                drop_target: node.drop_target,
                z_index: node.z_index,
                clip: parent_clip,
            });
        }

        out.set_clip(parent_clip);
        self.emit_node_visuals(node, rect, scale, eff_opacity, fonts, atlas, out);

        // Compute inner content area after padding.
        let inner = ResolvedRect {
            x: rect.x + node.padding[0] * scale,
            y: rect.y + node.padding[1] * scale,
            w: (rect.w - (node.padding[0] + node.padding[2]) * scale).max(0.0),
            h: (rect.h - (node.padding[1] + node.padding[3]) * scale).max(0.0),
        };

        let child_clip = if node.clip_children || matches!(node.kind, UiNodeKind::Scroll { .. }) {
            let c = rect_to_clip(rect);
            Some(intersect_clip(parent_clip, c))
        } else {
            parent_clip
        };

        if node.children.is_empty() {
            return;
        }

        match &node.kind {
            UiNodeKind::Row { gap, align } => {
                let g = *gap * scale;
                let total_flex: f32 = node.children.iter().map(|c| c.flex_grow.max(0.0)).sum();
                let mut fixed_w = 0.0f32;
                let mut child_sizes = Vec::with_capacity(node.children.len());
                for c in &node.children {
                    let mw = self.measure_child_w(c, inner.w, scale, fonts, atlas);
                    let mh = self.measure_child_h(c, inner.h, scale, fonts, atlas);
                    if c.flex_grow <= 0.0 {
                        fixed_w += mw + (c.margin[0] + c.margin[2]) * scale;
                    }
                    child_sizes.push((mw, mh));
                }
                let gaps_w = g * node.children.len().saturating_sub(1) as f32;
                let rem_w = (inner.w - fixed_w - gaps_w).max(0.0);
                let mut cx = inner.x;
                for (c, (mw, mh)) in node.children.iter().zip(child_sizes) {
                    let cw = if c.flex_grow > 0.0 && total_flex > 0.0 {
                        rem_w * (c.flex_grow / total_flex)
                    } else {
                        mw
                    };
                    let ch = match align {
                        UiAlign::Stretch => inner.h,
                        _ => mh.min(inner.h),
                    };
                    let cy = match align {
                        UiAlign::Center => inner.y + (inner.h - ch) * 0.5,
                        UiAlign::End => inner.y + inner.h - ch,
                        _ => inner.y,
                    };
                    let slot = ResolvedRect {
                        x: cx + c.margin[0] * scale,
                        y: cy + c.margin[1] * scale,
                        w: cw,
                        h: ch,
                    };
                    self.layout_and_emit(c, slot, scale, eff_opacity, child_clip, fonts, atlas, out);
                    cx += cw + (c.margin[0] + c.margin[2]) * scale + g;
                }
            }
            UiNodeKind::Column { gap, .. } | UiNodeKind::Scroll { gap, .. } => {
                let g = *gap * scale;
                let scroll_y = match node.kind {
                    UiNodeKind::Scroll { scroll_y, .. } => self
                        .scroll_offsets
                        .get(&node.id)
                        .copied()
                        .unwrap_or(scroll_y)
                        * scale,
                    _ => 0.0,
                };
                let align_mode = match node.kind {
                    UiNodeKind::Column { align, .. } => align,
                    _ => UiAlign::Stretch,
                };
                let total_flex: f32 = node.children.iter().map(|c| c.flex_grow.max(0.0)).sum();
                let mut fixed_h = 0.0f32;
                let mut child_sizes = Vec::with_capacity(node.children.len());
                for c in &node.children {
                    let mw = self.measure_child_w(c, inner.w, scale, fonts, atlas);
                    let mh = self.measure_child_h(c, inner.h, scale, fonts, atlas);
                    if c.flex_grow <= 0.0 {
                        fixed_h += mh + (c.margin[1] + c.margin[3]) * scale;
                    }
                    child_sizes.push((mw, mh));
                }
                let gaps_h = g * node.children.len().saturating_sub(1) as f32;
                let rem_h = (inner.h - fixed_h - gaps_h).max(0.0);
                let mut cy = inner.y - scroll_y;
                for (c, (mw, mh)) in node.children.iter().zip(child_sizes) {
                    let ch = if c.flex_grow > 0.0 && total_flex > 0.0 {
                        rem_h * (c.flex_grow / total_flex)
                    } else {
                        mh
                    };
                    let cw = match align_mode {
                        UiAlign::Stretch => inner.w,
                        _ => mw.min(inner.w),
                    };
                    let cx = match align_mode {
                        UiAlign::Center => inner.x + (inner.w - cw) * 0.5,
                        UiAlign::End => inner.x + inner.w - cw,
                        _ => inner.x,
                    };
                    let slot = ResolvedRect {
                        x: cx + c.margin[0] * scale,
                        y: cy + c.margin[1] * scale,
                        w: cw,
                        h: ch,
                    };
                    self.layout_and_emit(c, slot, scale, eff_opacity, child_clip, fonts, atlas, out);
                    cy += ch + (c.margin[1] + c.margin[3]) * scale + g;
                }
            }
            UiNodeKind::Grid {
                cols,
                cell_w,
                cell_h,
                gap,
            } => {
                let c_count = (*cols).max(1) as usize;
                let cw = *cell_w * scale;
                let ch = *cell_h * scale;
                let g = *gap * scale;
                for (idx, child) in node.children.iter().enumerate() {
                    let col = idx % c_count;
                    let row = idx / c_count;
                    let slot = ResolvedRect {
                        x: inner.x + col as f32 * (cw + g),
                        y: inner.y + row as f32 * (ch + g),
                        w: cw,
                        h: ch,
                    };
                    self.layout_and_emit(
                        child,
                        slot,
                        scale,
                        eff_opacity,
                        child_clip,
                        fonts,
                        atlas,
                        out,
                    );
                }
            }
            _ => {
                // Stack / Panel / generic container: children positioned by anchor & offset.
                let mut ordered: Vec<&UiNodeSpec> = node.children.iter().collect();
                ordered.sort_by_key(|c| c.z_index);
                for child in ordered {
                    self.layout_and_emit(
                        child,
                        inner,
                        scale,
                        eff_opacity,
                        child_clip,
                        fonts,
                        atlas,
                        out,
                    );
                }
            }
        }
    }

    fn measure_child_w(
        &self,
        node: &UiNodeSpec,
        avail_w: f32,
        scale: f32,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
    ) -> f32 {
        match node.width {
            UiSize::Px(v) => v * scale,
            UiSize::Percent(p) => avail_w * (p * 0.01),
            UiSize::Fill => avail_w,
            UiSize::Auto => match &node.kind {
                UiNodeKind::Text {
                    text, font_size, ..
                } => {
                    let s = self.resolve_text(node, text);
                    let shaped = shape_text(
                        fonts,
                        atlas,
                        &s,
                        *font_size * scale,
                        None,
                        None,
                        TextAlign::Left,
                    );
                    shaped.width + (node.padding[0] + node.padding[2]) * scale
                }
                UiNodeKind::Button {
                    label, font_size, ..
                } => {
                    let s = self.resolve_text(node, label);
                    let shaped = shape_text(
                        fonts,
                        atlas,
                        &s,
                        *font_size * scale,
                        None,
                        None,
                        TextAlign::Left,
                    );
                    shaped.width + 24.0 * scale
                }
                _ => avail_w,
            },
        }
    }

    fn measure_child_h(
        &self,
        node: &UiNodeSpec,
        avail_h: f32,
        scale: f32,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
    ) -> f32 {
        match node.height {
            UiSize::Px(v) => v * scale,
            UiSize::Percent(p) => avail_h * (p * 0.01),
            UiSize::Fill => avail_h,
            UiSize::Auto => match &node.kind {
                UiNodeKind::Text {
                    text,
                    font_size,
                    max_lines,
                    ..
                } => {
                    let s = self.resolve_text(node, text);
                    let shaped = shape_text(
                        fonts,
                        atlas,
                        &s,
                        *font_size * scale,
                        None,
                        *max_lines,
                        TextAlign::Left,
                    );
                    shaped.height + (node.padding[1] + node.padding[3]) * scale
                }
                UiNodeKind::Button { font_size, .. } => *font_size * scale * 2.0,
                UiNodeKind::ProgressBar { .. } => 8.0 * scale,
                UiNodeKind::Slider { .. } => 28.0 * scale,
                UiNodeKind::Toggle { .. } => 28.0 * scale,
                _ => avail_h,
            },
        }
    }

    fn compute_node_rect(
        &self,
        node: &UiNodeSpec,
        parent: ResolvedRect,
        scale: f32,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
    ) -> ResolvedRect {
        if node.anchor == UiAnchor::Stretch {
            return ResolvedRect {
                x: parent.x + node.offset[0] * scale,
                y: parent.y + node.offset[1] * scale,
                w: (parent.w - node.offset[0] * 2.0 * scale).max(0.0),
                h: (parent.h - node.offset[1] * 2.0 * scale).max(0.0),
            };
        }
        let w = self.measure_child_w(node, parent.w, scale, fonts, atlas);
        let h = self.measure_child_h(node, parent.h, scale, fonts, atlas);
        let (ox, oy) = if let Some([px, py]) = node.offset_pct {
            (parent.w * (px * 0.01), parent.h * (py * 0.01))
        } else {
            (node.offset[0] * scale, node.offset[1] * scale)
        };
        let (ax, ay) = match node.anchor {
            UiAnchor::TopLeft => (parent.x, parent.y),
            UiAnchor::TopCenter => (parent.x + (parent.w - w) * 0.5, parent.y),
            UiAnchor::TopRight => (parent.x + parent.w - w, parent.y),
            UiAnchor::CenterLeft => (parent.x, parent.y + (parent.h - h) * 0.5),
            UiAnchor::Center => (
                parent.x + (parent.w - w) * 0.5,
                parent.y + (parent.h - h) * 0.5,
            ),
            UiAnchor::CenterRight => (parent.x + parent.w - w, parent.y + (parent.h - h) * 0.5),
            UiAnchor::BottomLeft => (parent.x, parent.y + parent.h - h),
            UiAnchor::BottomCenter => (parent.x + (parent.w - w) * 0.5, parent.y + parent.h - h),
            UiAnchor::BottomRight => (parent.x + parent.w - w, parent.y + parent.h - h),
            UiAnchor::Stretch => (parent.x, parent.y),
        };
        ResolvedRect {
            x: ax + ox,
            y: ay + oy,
            w,
            h,
        }
    }

    fn resolve_text(&self, node: &UiNodeSpec, raw: &str) -> String {
        if let Some(bind_key) = &node.bindings.text {
            if let Some(val) = self.data.get(bind_key) {
                return val.format_with_spec(None);
            }
        }
        self.data.interpolate(raw)
    }

    #[allow(clippy::too_many_arguments)]
    fn emit_node_visuals(
        &self,
        node: &UiNodeSpec,
        rect: ResolvedRect,
        scale: f32,
        opacity: f32,
        fonts: &FontStack,
        atlas: &mut GlyphAtlas,
        out: &mut UiDrawList,
    ) {
        let theme = &self.screen.theme;
        let is_hovered = !node.id.is_empty() && self.hovered_id.as_deref() == Some(&node.id);
        let is_focused = !node.id.is_empty() && self.focused_id.as_deref() == Some(&node.id);
        let mul_alpha = |mut c: [f32; 4]| {
            c = theme.map_color(c);
            c[3] *= opacity;
            c
        };

        match &node.kind {
            UiNodeKind::Panel {
                bg,
                border,
                border_width,
                corner_radius,
            } => {
                let fill = mul_alpha(bg.unwrap_or(theme.panel_bg));
                let mut bcol = mul_alpha(border.unwrap_or(theme.panel_border));
                if is_focused {
                    bcol = mul_alpha(theme.focus_ring);
                }
                let bw = theme.effective_border_width(border_width.unwrap_or(theme.border_width))
                    * scale;
                let cr = corner_radius.unwrap_or(theme.corner_radius) * scale;
                out.push_rect([rect.x, rect.y, rect.w, rect.h], fill, bcol, bw, cr);
            }
            UiNodeKind::NineSlice { border, tint, .. } => {
                let col = mul_alpha(tint.unwrap_or(theme.panel_bg_elevated));
                let b = [
                    border[0] * scale,
                    border[1] * scale,
                    border[2] * scale,
                    border[3] * scale,
                ];
                out.push_nineslice([rect.x, rect.y, rect.w, rect.h], col, b, [0.0, 0.0, 1.0, 1.0]);
            }
            UiNodeKind::Image { uv_rect, tint, .. } => {
                let col = mul_alpha(tint.unwrap_or([1.0, 1.0, 1.0, 1.0]));
                let uv = uv_rect.unwrap_or([0.0, 0.0, 1.0, 1.0]);
                out.push_nineslice([rect.x, rect.y, rect.w, rect.h], col, [0.0; 4], uv);
            }
            UiNodeKind::Text {
                text,
                font_size,
                color,
                align,
                wrap,
                max_lines,
            } => {
                let resolved = self.resolve_text(node, text);
                let col = mul_alpha(color.unwrap_or(theme.text_primary));
                let max_w = if *wrap {
                    Some((rect.w - (node.padding[0] + node.padding[2]) * scale).max(16.0))
                } else {
                    None
                };
                out.push_text(
                    fonts,
                    atlas,
                    rect.x + node.padding[0] * scale,
                    rect.y + node.padding[1] * scale,
                    *font_size * scale,
                    col,
                    &resolved,
                    max_w,
                    *max_lines,
                    (*align).into(),
                );
            }
            UiNodeKind::ProgressBar {
                value,
                min,
                max,
                fill_color,
                track_color,
                corner_radius,
            } => {
                let v = node
                    .bindings
                    .value
                    .as_deref()
                    .and_then(|k| self.data.get_f32(k))
                    .unwrap_or(*value);
                let denom = (*max - *min).abs().max(1e-5);
                let frac = ((v - *min) / denom).clamp(0.0, 1.0);
                let track = mul_alpha(track_color.unwrap_or([1.0, 1.0, 1.0, 0.18]));
                let fill = mul_alpha(fill_color.unwrap_or(theme.text_primary));
                let cr = *corner_radius * scale;
                out.push_rect([rect.x, rect.y, rect.w, rect.h], track, [0.0; 4], 0.0, cr);
                if frac > 0.001 {
                    out.push_rect(
                        [rect.x, rect.y, rect.w * frac, rect.h],
                        fill,
                        [0.0; 4],
                        0.0,
                        cr,
                    );
                }
            }
            UiNodeKind::RadialArc {
                value,
                start_deg,
                sweep_deg,
                thickness,
                color,
                track_color,
            } => {
                let v = node
                    .bindings
                    .value
                    .as_deref()
                    .and_then(|k| self.data.get_f32(k))
                    .unwrap_or(*value);
                let col = mul_alpha(color.unwrap_or(theme.text_primary));
                let track = mul_alpha(track_color.unwrap_or([1.0, 1.0, 1.0, 0.16]));
                out.push_radial_arc(
                    [rect.x, rect.y, rect.w, rect.h],
                    v,
                    *start_deg,
                    *sweep_deg,
                    *thickness * scale,
                    col,
                    track,
                );
            }
            UiNodeKind::Button {
                label,
                font_size,
                bg,
                border,
                text_color,
                ..
            } => {
                let base_bg = bg.unwrap_or(theme.panel_bg_elevated);
                let mut fill = mul_alpha(base_bg);
                if is_hovered {
                    fill[0] = (fill[0] + 0.08).min(1.0);
                    fill[1] = (fill[1] + 0.08).min(1.0);
                    fill[2] = (fill[2] + 0.08).min(1.0);
                }
                let bcol = if is_focused || is_hovered {
                    mul_alpha(theme.focus_ring)
                } else {
                    mul_alpha(border.unwrap_or(theme.panel_border))
                };
                let bw = theme.effective_border_width(if is_focused { 2.0 } else { 1.0 }) * scale;
                out.push_rect(
                    [rect.x, rect.y, rect.w, rect.h],
                    fill,
                    bcol,
                    bw,
                    theme.corner_radius * scale,
                );
                let txt = self.resolve_text(node, label);
                let tcol = mul_alpha(text_color.unwrap_or(theme.text_primary));
                let fpx = *font_size * scale;
                let ty = rect.y + ((rect.h - fpx * 1.15) * 0.5).max(0.0);
                out.push_text(
                    fonts,
                    atlas,
                    rect.x + 8.0 * scale,
                    ty,
                    fpx,
                    tcol,
                    &txt,
                    Some((rect.w - 16.0 * scale).max(8.0)),
                    Some(1),
                    TextAlign::Center,
                );
            }
            UiNodeKind::Slider {
                value,
                min,
                max,
                label,
            } => {
                let v = node
                    .bindings
                    .value
                    .as_deref()
                    .and_then(|k| self.data.get_f32(k))
                    .unwrap_or(*value);
                let frac = ((v - *min) / (*max - *min).abs().max(1e-5)).clamp(0.0, 1.0);
                let track_h = 6.0 * scale;
                let track_y = rect.y + (rect.h - track_h) * 0.5;
                out.push_rect(
                    [rect.x, track_y, rect.w, track_h],
                    mul_alpha([1.0, 1.0, 1.0, 0.18]),
                    [0.0; 4],
                    0.0,
                    3.0 * scale,
                );
                out.push_rect(
                    [rect.x, track_y, rect.w * frac, track_h],
                    mul_alpha(theme.accent_warning),
                    [0.0; 4],
                    0.0,
                    3.0 * scale,
                );
                let knob = 14.0 * scale;
                out.push_rect(
                    [
                        rect.x + rect.w * frac - knob * 0.5,
                        rect.y + (rect.h - knob) * 0.5,
                        knob,
                        knob,
                    ],
                    mul_alpha(theme.text_primary),
                    mul_alpha(theme.panel_border),
                    1.0 * scale,
                    knob * 0.5,
                );
                if let Some(lbl) = label {
                    out.push_text(
                        fonts,
                        atlas,
                        rect.x,
                        rect.y - 16.0 * scale,
                        13.0 * scale,
                        mul_alpha(theme.text_secondary),
                        lbl,
                        None,
                        Some(1),
                        TextAlign::Left,
                    );
                }
            }
            UiNodeKind::Toggle { checked, label } => {
                let on = node
                    .bindings
                    .checked
                    .as_deref()
                    .and_then(|k| self.data.get_bool(k))
                    .unwrap_or(*checked);
                let pill_w = 40.0 * scale;
                let pill_h = 20.0 * scale;
                let py = rect.y + (rect.h - pill_h) * 0.5;
                let bg = if on {
                    mul_alpha(theme.accent_positive)
                } else {
                    mul_alpha([0.22, 0.25, 0.28, 0.9])
                };
                out.push_rect(
                    [rect.x, py, pill_w, pill_h],
                    bg,
                    mul_alpha(theme.panel_border),
                    1.0 * scale,
                    pill_h * 0.5,
                );
                let knob = 14.0 * scale;
                let kx = if on {
                    rect.x + pill_w - knob - 3.0 * scale
                } else {
                    rect.x + 3.0 * scale
                };
                out.push_rect(
                    [kx, py + 3.0 * scale, knob, knob],
                    mul_alpha(theme.text_primary),
                    [0.0; 4],
                    0.0,
                    knob * 0.5,
                );
                if let Some(lbl) = label {
                    out.push_text(
                        fonts,
                        atlas,
                        rect.x + pill_w + 10.0 * scale,
                        rect.y + (rect.h - 16.0 * scale) * 0.5,
                        15.0 * scale,
                        mul_alpha(theme.text_primary),
                        lbl,
                        None,
                        Some(1),
                        TextAlign::Left,
                    );
                }
            }
            _ => {}
        }
    }

    /// Hit-test topmost interactive or visible node at physical pixel `(px, py)`.
    pub fn hit_test(&self, px: f32, py: f32) -> Option<&ResolvedNodeInfo> {
        self.resolved.iter().rev().find(|n| {
            if !n.visible || !n.rect.contains(px, py) {
                return false;
            }
            if let Some(c) = n.clip {
                if px < c[0] as f32
                    || py < c[1] as f32
                    || px > (c[0] + c[2]) as f32
                    || py > (c[1] + c[3]) as f32
                {
                    return false;
                }
            }
            n.focusable || n.draggable || n.drop_target
        })
    }

    /// Hit-test topmost drop target at `(px, py)`.
    pub fn hit_test_drop_target(&self, px: f32, py: f32) -> Option<String> {
        self.resolved
            .iter()
            .rev()
            .find(|n| n.visible && n.drop_target && n.rect.contains(px, py))
            .map(|n| n.id.clone())
    }

    pub fn update_pointer(&mut self, px: f32, py: f32) {
        self.drag_cursor = [px, py];
        self.hovered_id = self.hit_test(px, py).map(|n| n.id.clone());
    }

    pub fn begin_drag(&mut self, payload: DragPayload, px: f32, py: f32) {
        self.drag_cursor = [px, py];
        self.active_drag = Some(payload);
    }

    pub fn update_drag(&mut self, px: f32, py: f32) {
        self.drag_cursor = [px, py];
    }

    pub fn end_drag(&mut self, px: f32, py: f32) -> Option<DropEvent> {
        self.drag_cursor = [px, py];
        let payload = self.active_drag.take()?;
        let target_id = self.hit_test_drop_target(px, py)?;
        Some(DropEvent {
            source_id: payload.source_id.clone(),
            target_id,
            payload,
        })
    }

    /// Directional focus navigation for keyboard / gamepad D-pad & stick.
    pub fn move_focus(&mut self, dir: FocusNavDir) -> Option<String> {
        let focusables: Vec<&ResolvedNodeInfo> = self
            .resolved
            .iter()
            .filter(|n| n.visible && n.focusable)
            .collect();
        if focusables.is_empty() {
            return None;
        }
        let Some(cur_id) = self.focused_id.as_deref() else {
            let first = focusables[0].id.clone();
            self.focused_id = Some(first.clone());
            return Some(first);
        };
        let Some(cur) = focusables.iter().find(|n| n.id == cur_id) else {
            let first = focusables[0].id.clone();
            self.focused_id = Some(first.clone());
            return Some(first);
        };
        let [cx, cy] = cur.rect.center();
        let mut best: Option<(&ResolvedNodeInfo, f32)> = None;
        for cand in &focusables {
            if cand.id == cur.id {
                continue;
            }
            let [tx, ty] = cand.rect.center();
            let dx = tx - cx;
            let dy = ty - cy;
            let valid = match dir {
                FocusNavDir::Up => dy < -4.0,
                FocusNavDir::Down => dy > 4.0,
                FocusNavDir::Left => dx < -4.0,
                FocusNavDir::Right => dx > 4.0,
            };
            if !valid {
                continue;
            }
            let primary = match dir {
                FocusNavDir::Up | FocusNavDir::Down => dy.abs(),
                FocusNavDir::Left | FocusNavDir::Right => dx.abs(),
            };
            let secondary = match dir {
                FocusNavDir::Up | FocusNavDir::Down => dx.abs(),
                FocusNavDir::Left | FocusNavDir::Right => dy.abs(),
            };
            let score = primary + secondary * 2.5;
            if best.is_none_or(|(_, bs)| score < bs) {
                best = Some((cand, score));
            }
        }
        if let Some((next, _)) = best {
            let id = next.id.clone();
            self.focused_id = Some(id.clone());
            Some(id)
        } else {
            Some(cur_id.to_string())
        }
    }
}

fn rect_to_clip(r: ResolvedRect) -> [u32; 4] {
    [
        r.x.max(0.0).floor() as u32,
        r.y.max(0.0).floor() as u32,
        r.w.max(0.0).ceil() as u32,
        r.h.max(0.0).ceil() as u32,
    ]
}

fn intersect_clip(parent: Option<[u32; 4]>, child: [u32; 4]) -> [u32; 4] {
    let Some(p) = parent else { return child };
    let x0 = p[0].max(child[0]);
    let y0 = p[1].max(child[1]);
    let x1 = (p[0].saturating_add(p[2])).min(child[0].saturating_add(child[2]));
    let y1 = (p[1].saturating_add(p[3])).min(child[1].saturating_add(child[3]));
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

// ============================================================================
// Pure-Rust Software Fallback Rasterizer (Stub / No-GPU CI Fallback Only)
// ============================================================================

/// Software fallback rasterizer for `UiDrawList` into RGBA8 (used only when no GPU adapter exists).
pub fn rasterize_draw_list_software(
    width: u32,
    height: u32,
    clear: [u8; 4],
    atlas: &GlyphAtlas,
    draw_list: &UiDrawList,
) -> Vec<u8> {
    let mut fb = vec![0u8; (width * height * 4) as usize];
    for px in fb.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&clear);
    }
    for batch in &draw_list.batches {
        let (cx0, cy0, cx1, cy1) = match batch.clip {
            Some(c) => (
                c[0].min(width),
                c[1].min(height),
                c[0].saturating_add(c[2]).min(width),
                c[1].saturating_add(c[3]).min(height),
            ),
            None => (0, 0, width, height),
        };
        for qi in batch.range.clone() {
            let Some(q) = draw_list.quads.get(qi as usize) else {
                continue;
            };
            let x0 = (q.rect[0].floor() as i32).max(cx0 as i32).min(cx1 as i32) as u32;
            let y0 = (q.rect[1].floor() as i32).max(cy0 as i32).min(cy1 as i32) as u32;
            let x1 = ((q.rect[0] + q.rect[2]).ceil() as i32)
                .max(cx0 as i32)
                .min(cx1 as i32) as u32;
            let y1 = ((q.rect[1] + q.rect[3]).ceil() as i32)
                .max(cy0 as i32)
                .min(cy1 as i32) as u32;
            let mode = q.params[2].round() as u32;
            for py in y0..y1 {
                for px in x0..x1 {
                    let u = ((px as f32 + 0.5) - q.rect[0]) / q.rect[2].max(1e-4);
                    let v = ((py as f32 + 0.5) - q.rect[1]) / q.rect[3].max(1e-4);
                    let col = match mode {
                        UI_QUAD_MODE_MSDF_GLYPH => {
                            let au = q.uv_rect[0] + (q.uv_rect[2] - q.uv_rect[0]) * u;
                            let av = q.uv_rect[1] + (q.uv_rect[3] - q.uv_rect[1]) * v;
                            let tx = ((au * atlas.width as f32) as u32).min(atlas.width - 1);
                            let ty = ((av * atlas.height as f32) as u32).min(atlas.height - 1);
                            let ai = ((ty * atlas.width + tx) * 4) as usize;
                            let r = f32::from(atlas.pixels[ai]) / 255.0;
                            let g = f32::from(atlas.pixels[ai + 1]) / 255.0;
                            let b = f32::from(atlas.pixels[ai + 2]) / 255.0;
                            let sd = r.min(g).max(r.max(g).min(b));
                            let cov = ((sd - 0.5) * 6.0 + 0.5).clamp(0.0, 1.0);
                            [q.color[0], q.color[1], q.color[2], q.color[3] * cov]
                        }
                        UI_QUAD_MODE_RADIAL_ARC => {
                            let dx = u * 2.0 - 1.0;
                            let dy = v * 2.0 - 1.0;
                            let r = (dx * dx + dy * dy).sqrt();
                            let inner = q.params[3];
                            if r > 1.0 || r < inner {
                                [0.0; 4]
                            } else {
                                let ang = dy.atan2(dx);
                                let rel = (ang - q.params[0]).rem_euclid(std::f32::consts::TAU);
                                let sweep = q.params[1].abs().max(1e-4);
                                if rel <= sweep * q.extra[0] {
                                    q.color
                                } else if rel <= sweep {
                                    q.border_color
                                } else {
                                    [0.0; 4]
                                }
                            }
                        }
                        _ => {
                            let bw = q.params[1];
                            let lx = (px as f32 + 0.5) - q.rect[0];
                            let ly = (py as f32 + 0.5) - q.rect[1];
                            let on_border = bw > 0.0
                                && (lx < bw
                                    || ly < bw
                                    || lx > q.rect[2] - bw
                                    || ly > q.rect[3] - bw);
                            if on_border { q.border_color } else { q.color }
                        }
                    };
                    if col[3] <= 0.001 {
                        continue;
                    }
                    let idx = ((py * width + px) * 4) as usize;
                    let a = col[3].clamp(0.0, 1.0);
                    let inv = 1.0 - a;
                    fb[idx] = ((col[0].clamp(0.0, 1.0) * 255.0) * a + f32::from(fb[idx]) * inv)
                        .round() as u8;
                    fb[idx + 1] = ((col[1].clamp(0.0, 1.0) * 255.0) * a
                        + f32::from(fb[idx + 1]) * inv)
                        .round() as u8;
                    fb[idx + 2] = ((col[2].clamp(0.0, 1.0) * 255.0) * a
                        + f32::from(fb[idx + 2]) * inv)
                        .round() as u8;
                    fb[idx + 3] = ((a + (f32::from(fb[idx + 3]) / 255.0) * inv).min(1.0) * 255.0)
                        .round() as u8;
                }
            }
        }
    }
    fb
}

// ============================================================================
// Unit Tests
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_solver_computes_exact_row_column_grid_and_anchor_rects_at_1080p_and_4k() {
        let doc = UiScreenDoc {
            name: "layout_test".to_string(),
            reference_width: 1920.0,
            reference_height: 1080.0,
            theme: UiTheme::default(),
            root: UiNodeSpec::new("root", UiNodeKind::Stack)
                .with_size(UiSize::Fill, UiSize::Fill)
                .with_children(vec![
                    UiNodeSpec::new(
                        "top_bar",
                        UiNodeKind::Row {
                            gap: 10.0,
                            align: UiAlign::Center,
                        },
                    )
                    .with_anchor(UiAnchor::TopCenter, [0.0, 20.0])
                    .with_size(UiSize::Px(400.0), UiSize::Px(40.0))
                    .with_children(vec![
                        UiNodeSpec::new("a", UiNodeKind::Spacer)
                            .with_size(UiSize::Px(100.0), UiSize::Px(30.0)),
                        UiNodeSpec::new("b", UiNodeKind::Spacer)
                            .with_size(UiSize::Px(100.0), UiSize::Px(30.0)),
                    ]),
                    UiNodeSpec::new(
                        "inv_grid",
                        UiNodeKind::Grid {
                            cols: 3,
                            cell_w: 50.0,
                            cell_h: 50.0,
                            gap: 6.0,
                        },
                    )
                    .with_anchor(UiAnchor::BottomRight, [-20.0, -20.0])
                    .with_size(UiSize::Px(162.0), UiSize::Px(106.0))
                    .with_children(vec![
                        UiNodeSpec::new("c0", UiNodeKind::Spacer),
                        UiNodeSpec::new("c1", UiNodeKind::Spacer),
                        UiNodeSpec::new("c2", UiNodeKind::Spacer),
                        UiNodeSpec::new("c3", UiNodeKind::Spacer),
                    ]),
                ]),
        };

        let fonts = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();
        let mut rt = UiRuntime::new(doc);
        let mut dl = UiDrawList::default();

        // 1080p @ 1.0 DPI -> scale = 1.0
        rt.resolve_and_build(1920.0, 1080.0, 1.0, &fonts, &mut atlas, &mut dl);
        let top = rt.rects_by_id["top_bar"];
        assert!((top.x - 760.0).abs() < 0.5);
        assert!((top.y - 20.0).abs() < 0.5);
        assert!((rt.rects_by_id["b"].x - (rt.rects_by_id["a"].x + 110.0)).abs() < 0.5);
        let c3 = rt.rects_by_id["c3"];
        let c0 = rt.rects_by_id["c0"];
        assert!((c3.y - (c0.y + 56.0)).abs() < 0.5);

        // 4K (3840x2160) @ 1.0 DPI -> scale = 2.0
        rt.resolve_and_build(3840.0, 2160.0, 1.0, &fonts, &mut atlas, &mut dl);
        let top_4k = rt.rects_by_id["top_bar"];
        assert!((top_4k.w - 800.0).abs() < 0.5);
        assert!((top_4k.x - 1520.0).abs() < 0.5);
    }

    #[test]
    fn data_bindings_interpolate_templates_and_control_visibility() {
        let mut model = UiDataModel::new();
        model.set_i64("ammo_mag", 24);
        model.set_i64("ammo_res", 96);
        model.set_f32("weight", 18.42);
        model.set_bool("show_warn", false);

        assert_eq!(model.interpolate("{ammo_mag} / {ammo_res}"), "24 / 96");
        assert_eq!(model.interpolate("{weight:.1} KG"), "18.4 KG");

        let mut hidden_node = UiNodeSpec::new(
            "warn_text",
            UiNodeKind::Text {
                text: "LOW AMMO".to_string(),
                font_size: 18.0,
                color: None,
                align: UiTextAlign::Left,
                wrap: false,
                max_lines: None,
            },
        );
        hidden_node.bindings.visible = Some("show_warn".to_string());

        let doc = UiScreenDoc {
            root: UiNodeSpec::new("root", UiNodeKind::Stack)
                .with_size(UiSize::Fill, UiSize::Fill)
                .with_children(vec![hidden_node]),
            ..UiScreenDoc::default()
        };
        let fonts = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();
        let mut rt = UiRuntime::new(doc);
        rt.data = model;
        let mut dl = UiDrawList::default();

        rt.resolve_and_build(1280.0, 720.0, 1.0, &fonts, &mut atlas, &mut dl);
        assert!(!rt.rects_by_id.contains_key("warn_text"));

        rt.data.set_bool("show_warn", true);
        rt.resolve_and_build(1280.0, 720.0, 1.0, &fonts, &mut atlas, &mut dl);
        assert!(rt.rects_by_id.contains_key("warn_text"));
        assert_eq!(dl.text_runs, 1);
    }

    #[test]
    fn drag_and_drop_and_directional_focus_navigation_work() {
        let mut slot_a = UiNodeSpec::new(
            "slot_a",
            UiNodeKind::Button {
                label: "Bandage".to_string(),
                action_id: "select_a".to_string(),
                font_size: 14.0,
                bg: None,
                border: None,
                text_color: None,
                hold_sec: 0.0,
            },
        )
        .with_anchor(UiAnchor::TopLeft, [20.0, 20.0])
        .with_size(UiSize::Px(80.0), UiSize::Px(80.0));
        slot_a.draggable = true;
        slot_a.drop_target = true;

        let mut slot_b = UiNodeSpec::new(
            "slot_b",
            UiNodeKind::Button {
                label: "Empty".to_string(),
                action_id: "select_b".to_string(),
                font_size: 14.0,
                bg: None,
                border: None,
                text_color: None,
                hold_sec: 0.0,
            },
        )
        .with_anchor(UiAnchor::TopLeft, [140.0, 20.0])
        .with_size(UiSize::Px(80.0), UiSize::Px(80.0));
        slot_b.drop_target = true;

        let doc = UiScreenDoc {
            root: UiNodeSpec::new("root", UiNodeKind::Stack)
                .with_size(UiSize::Fill, UiSize::Fill)
                .with_children(vec![slot_a, slot_b]),
            ..UiScreenDoc::default()
        };
        let fonts = FontStack::with_system_defaults();
        let mut atlas = GlyphAtlas::default();
        let mut rt = UiRuntime::new(doc);
        let mut dl = UiDrawList::default();
        rt.resolve_and_build(1920.0, 1080.0, 1.0, &fonts, &mut atlas, &mut dl);

        // Directional focus navigation
        assert_eq!(rt.move_focus(FocusNavDir::Right).as_deref(), Some("slot_a"));
        assert_eq!(rt.move_focus(FocusNavDir::Right).as_deref(), Some("slot_b"));
        assert_eq!(rt.move_focus(FocusNavDir::Left).as_deref(), Some("slot_a"));

        // Drag from slot_a -> drop on slot_b
        rt.begin_drag(
            DragPayload {
                source_id: "slot_a".to_string(),
                item_id: "bandage".to_string(),
                label: "Bandage".to_string(),
                size_cells: [1, 1],
            },
            60.0,
            60.0,
        );
        rt.update_drag(180.0, 60.0);
        let drop_ev = rt.end_drag(180.0, 60.0).expect("must drop on slot_b");
        assert_eq!(drop_ev.source_id, "slot_a");
        assert_eq!(drop_ev.target_id, "slot_b");
        assert_eq!(drop_ev.payload.item_id, "bandage");
    }
}
