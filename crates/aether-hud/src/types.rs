//! Core geometric, color, typography, anchor, DPI/scale, aspect, and safe-area types.

use serde::{Deserialize, Serialize};

fn default_one() -> f32 {
    1.0
}

fn default_line_height() -> f32 {
    1.25
}

fn default_font_family() -> String {
    "sans".to_string()
}

fn default_font_size() -> f32 {
    16.0
}

/// Axis-aligned 2D rectangle in logical UI pixels (origin top-left, +X right, +Y down).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// Left edge X coordinate.
    pub x: f32,
    /// Top edge Y coordinate.
    pub y: f32,
    /// Width in logical pixels.
    pub w: f32,
    /// Height in logical pixels.
    pub h: f32,
}

impl Rect {
    /// Construct a new rectangle.
    #[inline]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Right edge (`x + w`).
    #[inline]
    pub fn right(self) -> f32 {
        self.x + self.w
    }

    /// Bottom edge (`y + h`).
    #[inline]
    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    /// Geometric center point `[cx, cy]`.
    #[inline]
    pub fn center(self) -> [f32; 2] {
        [self.x + self.w * 0.5, self.y + self.h * 0.5]
    }

    /// Area in square pixels (`w * h`, clamped to 0 for degenerate rects).
    #[inline]
    pub fn area(self) -> f32 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    /// True if all coordinates are finite and width/height are non-negative.
    #[inline]
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.w.is_finite()
            && self.h.is_finite()
            && self.w >= 0.0
            && self.h >= 0.0
    }

    /// True when point `[px, py]` lies inside `[x, right]` x `[y, bottom]`.
    #[inline]
    pub fn contains_point(self, p: [f32; 2]) -> bool {
        p[0] >= self.x && p[0] <= self.right() && p[1] >= self.y && p[1] <= self.bottom()
    }

    /// True when `self` lies completely inside `outer` (with floating-point tolerance).
    #[inline]
    pub fn is_within(self, outer: Rect, eps: f32) -> bool {
        self.x + eps >= outer.x
            && self.y + eps >= outer.y
            && self.right() - eps <= outer.right()
            && self.bottom() - eps <= outer.bottom()
    }

    /// Intersection rectangle of `self` and `other`, or `None` if disjoint/touching.
    #[inline]
    pub fn intersection(self, other: Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 > x0 && y1 > y0 {
            Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
        } else {
            None
        }
    }

    /// True when two rects overlap with positive area strictly greater than `eps`.
    #[inline]
    pub fn overlaps(self, other: Rect, eps: f32) -> bool {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        (x1 - x0) > eps && (y1 - y0) > eps
    }

    /// Inset rectangle by `edges`, clamping width/height to zero.
    #[inline]
    pub fn inset(self, edges: Edges) -> Rect {
        let w = (self.w - edges.left - edges.right).max(0.0);
        let h = (self.h - edges.top - edges.bottom).max(0.0);
        Rect::new(self.x + edges.left, self.y + edges.top, w, h)
    }

    /// Expand rectangle outward by `edges`.
    #[inline]
    pub fn expand(self, edges: Edges) -> Rect {
        Rect::new(
            self.x - edges.left,
            self.y - edges.top,
            (self.w + edges.left + edges.right).max(0.0),
            (self.h + edges.top + edges.bottom).max(0.0),
        )
    }

    /// Clamp rectangle position so it stays inside `bounds` (without shrinking unless larger).
    #[inline]
    pub fn clamp_within(self, bounds: Rect) -> Rect {
        let max_x = (bounds.right() - self.w).max(bounds.x);
        let max_y = (bounds.bottom() - self.h).max(bounds.y);
        Rect::new(
            self.x.clamp(bounds.x, max_x),
            self.y.clamp(bounds.y, max_y),
            self.w.min(bounds.w),
            self.h.min(bounds.h),
        )
    }
}

/// Top/right/bottom/left edge insets (padding, margins, borders, safe-area insets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edges {
    /// Top inset.
    #[serde(default)]
    pub top: f32,
    /// Right inset (or logical end in LTR).
    #[serde(default)]
    pub right: f32,
    /// Bottom inset.
    #[serde(default)]
    pub bottom: f32,
    /// Left inset (or logical start in LTR).
    #[serde(default)]
    pub left: f32,
}

impl Edges {
    /// Zero inset on all four sides.
    pub const ZERO: Self = Self {
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
        left: 0.0,
    };

    /// Uniform inset on all four sides.
    #[inline]
    pub const fn uniform(v: f32) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    /// Symmetric vertical (`top`/`bottom`) and horizontal (`left`/`right`) insets.
    #[inline]
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    /// Construct explicit edges.
    #[inline]
    pub const fn new(top: f32, right: f32, bottom: f32, left: f32) -> Self {
        Self {
            top,
            right,
            bottom,
            left,
        }
    }

    /// Sum of left and right edges.
    #[inline]
    pub fn horizontal(self) -> f32 {
        self.left + self.right
    }

    /// Sum of top and bottom edges.
    #[inline]
    pub fn vertical(self) -> f32 {
        self.top + self.bottom
    }

    /// Mirror left and right edges for Right-to-Left (RTL) layout flow.
    #[inline]
    pub const fn mirrored_rtl(self) -> Self {
        Self {
            top: self.top,
            right: self.left,
            bottom: self.bottom,
            left: self.right,
        }
    }

    /// Element-wise maximum of two edge sets (used to merge hardware + title-safe insets).
    #[inline]
    pub fn max_per_side(self, other: Self) -> Self {
        Self {
            top: self.top.max(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
            left: self.left.max(other.left),
        }
    }

    /// True if all four values are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.top.is_finite()
            && self.right.is_finite()
            && self.bottom.is_finite()
            && self.left.is_finite()
    }
}

/// Straight-alpha sRGB color (`0.0..=1.0` per channel).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    /// Red channel in sRGB `[0, 1]`.
    pub r: f32,
    /// Green channel in sRGB `[0, 1]`.
    pub g: f32,
    /// Blue channel in sRGB `[0, 1]`.
    pub b: f32,
    /// Alpha channel `[0, 1]`.
    #[serde(default = "default_one")]
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

impl Color {
    /// Opaque white.
    pub const WHITE: Self = Self::rgba(1.0, 1.0, 1.0, 1.0);
    /// Opaque black.
    pub const BLACK: Self = Self::rgba(0.0, 0.0, 0.0, 1.0);
    /// Fully transparent black.
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);

    /// Construct RGBA color.
    #[inline]
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Construct opaque RGB color.
    #[inline]
    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    /// Construct color from 8-bit sRGB channels.
    #[inline]
    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: f32::from(a) / 255.0,
        }
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` hex color strings.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let s = hex.strip_prefix('#').unwrap_or(hex);
        let bytes = match s.len() {
            6 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                (r, g, b, 255)
            }
            8 => {
                let r = u8::from_str_radix(&s[0..2], 16).ok()?;
                let g = u8::from_str_radix(&s[2..4], 16).ok()?;
                let b = u8::from_str_radix(&s[4..6], 16).ok()?;
                let a = u8::from_str_radix(&s[6..8], 16).ok()?;
                (r, g, b, a)
            }
            _ => return None,
        };
        Some(Self::from_rgba8(bytes.0, bytes.1, bytes.2, bytes.3))
    }

    /// Copy with modified alpha.
    #[inline]
    pub fn with_alpha(self, a: f32) -> Self {
        Self {
            a: a.clamp(0.0, 1.0),
            ..self
        }
    }

    /// Multiply alpha by `factor`.
    #[inline]
    pub fn mul_alpha(self, factor: f32) -> Self {
        Self {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }

    /// Component-wise linear interpolation.
    #[inline]
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }

    /// Porter-Duff source-over compositing of `self` over opaque/translucent `backdrop`.
    #[inline]
    pub fn composite_over(self, backdrop: Self) -> Self {
        let sa = self.a.clamp(0.0, 1.0);
        let da = backdrop.a.clamp(0.0, 1.0);
        let out_a = sa + da * (1.0 - sa);
        if out_a <= 1e-6 {
            return Self::TRANSPARENT;
        }
        Self {
            r: (self.r * sa + backdrop.r * da * (1.0 - sa)) / out_a,
            g: (self.g * sa + backdrop.g * da * (1.0 - sa)) / out_a,
            b: (self.b * sa + backdrop.b * da * (1.0 - sa)) / out_a,
            a: out_a,
        }
    }

    /// Relative luminance per WCAG 2.1 (`0.0` black .. `1.0` white).
    ///
    /// Uses the WCAG 2.1 sRGB linearization threshold `0.04045` and Rec. 709 coefficients.
    #[inline]
    pub fn relative_luminance(self) -> f32 {
        fn linearize(c: f32) -> f32 {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }

    /// WCAG 2.1 contrast ratio between `self` (foreground) and `background` (`1.0..=21.0`).
    ///
    /// Semi-transparent foregrounds are alpha-composited over `background` first.
    #[inline]
    pub fn contrast_ratio(self, background: Self) -> f32 {
        let bg_opaque = background.composite_over(Self::BLACK);
        let fg_composited = self.composite_over(bg_opaque);
        let l1 = fg_composited.relative_luminance();
        let l2 = bg_opaque.relative_luminance();
        let (lighter, darker) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (lighter + 0.05) / (darker + 0.05)
    }

    /// True if all channels are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.r.is_finite() && self.g.is_finite() && self.b.is_finite() && self.a.is_finite()
    }
}

/// Writing / layout flow direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextDirection {
    /// Left-to-right (Latin, CJK, Cyrillic).
    #[default]
    Ltr,
    /// Right-to-left (Arabic, Hebrew, Persian, Urdu).
    Rtl,
    /// Inherit from parent or detect from active locale / strong Unicode characters.
    Auto,
}

impl TextDirection {
    /// Resolve `Auto` against an inherited direction (defaulting to `Ltr`).
    #[inline]
    pub fn resolve(self, inherited: Self) -> Self {
        match self {
            Self::Ltr => Self::Ltr,
            Self::Rtl => Self::Rtl,
            Self::Auto => match inherited {
                Self::Rtl => Self::Rtl,
                Self::Ltr | Self::Auto => Self::Ltr,
            },
        }
    }

    /// True if resolved direction is RTL.
    #[inline]
    pub fn is_rtl(self) -> bool {
        matches!(self, Self::Rtl)
    }
}

/// Logical horizontal text alignment (flips automatically in RTL).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextAlign {
    /// Leading edge (left in LTR, right in RTL).
    #[default]
    Start,
    /// Horizontally centered.
    Center,
    /// Trailing edge (right in LTR, left in RTL).
    End,
}

/// Font weight classification.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FontWeight {
    /// Regular (400).
    #[default]
    Regular,
    /// Medium (500).
    Medium,
    /// Semi-bold (600).
    SemiBold,
    /// Bold (700).
    Bold,
}

impl FontWeight {
    /// True when weight qualifies as bold for WCAG large-text threshold (14pt / 18.66px bold).
    #[inline]
    pub fn is_bold(self) -> bool {
        matches!(self, Self::SemiBold | Self::Bold)
    }
}

/// Typography descriptor passed to [`crate::text::TextMeasurer`] and emitted on text draw commands.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FontSpec {
    /// Logical font family identifier (resolved by the renderer's font atlas).
    #[serde(default = "default_font_family")]
    pub family: String,
    /// Font size in logical pixels.
    #[serde(default = "default_font_size")]
    pub size: f32,
    /// Weight variant.
    #[serde(default)]
    pub weight: FontWeight,
    /// Line-height multiplier (default `1.25`).
    #[serde(default = "default_line_height")]
    pub line_height: f32,
    /// Extra tracking between glyphs in logical pixels.
    #[serde(default)]
    pub letter_spacing: f32,
}

impl Default for FontSpec {
    fn default() -> Self {
        Self {
            family: default_font_family(),
            size: default_font_size(),
            weight: FontWeight::Regular,
            line_height: default_line_height(),
            letter_spacing: 0.0,
        }
    }
}

impl FontSpec {
    /// Convenience constructor.
    pub fn new(family: impl Into<String>, size: f32, weight: FontWeight) -> Self {
        Self {
            family: family.into(),
            size,
            weight,
            line_height: default_line_height(),
            letter_spacing: 0.0,
        }
    }

    /// True if the font qualifies as WCAG 2.1 "large text" (`>= 24px` normal or `>= 18.66px` bold).
    #[inline]
    pub fn is_wcag_large_text(&self) -> bool {
        self.size >= 24.0 || (self.weight.is_bold() && self.size >= 18.66)
    }
}

/// Drop shadow hint for text legibility over bright or noisy 3D scenes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextShadow {
    /// Offset in logical pixels `[dx, dy]`.
    pub offset: [f32; 2],
    /// Shadow color.
    pub color: Color,
}

/// Normalized anchor box inside the parent rect (`0.0..=1.0` on X and Y).
///
/// Matches Unreal UMG `FAnchors`, Unity `RectTransform`, and Godot `Control` anchors:
/// when `min == max`, the widget is pinned to a point and sized via `size`/`pivot`;
/// when `min != max`, the widget stretches between the anchor bounds minus margins/offsets.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AnchorRect {
    /// Top-left anchor fraction `[x, y]`.
    pub min: [f32; 2],
    /// Bottom-right anchor fraction `[x, y]`.
    pub max: [f32; 2],
}

impl Default for AnchorRect {
    fn default() -> Self {
        Self::TOP_LEFT
    }
}

impl AnchorRect {
    /// Pin to top-left corner `(0, 0)`.
    pub const TOP_LEFT: Self = Self::point(0.0, 0.0);
    /// Pin to top-center `(0.5, 0)`.
    pub const TOP_CENTER: Self = Self::point(0.5, 0.0);
    /// Pin to top-right `(1, 0)`.
    pub const TOP_RIGHT: Self = Self::point(1.0, 0.0);
    /// Pin to center-left `(0, 0.5)`.
    pub const CENTER_LEFT: Self = Self::point(0.0, 0.5);
    /// Pin to exact center `(0.5, 0.5)`.
    pub const CENTER: Self = Self::point(0.5, 0.5);
    /// Pin to center-right `(1, 0.5)`.
    pub const CENTER_RIGHT: Self = Self::point(1.0, 0.5);
    /// Pin to bottom-left `(0, 1)`.
    pub const BOTTOM_LEFT: Self = Self::point(0.0, 1.0);
    /// Pin to bottom-center `(0.5, 1)`.
    pub const BOTTOM_CENTER: Self = Self::point(0.5, 1.0);
    /// Pin to bottom-right `(1, 1)`.
    pub const BOTTOM_RIGHT: Self = Self::point(1.0, 1.0);
    /// Stretch across full parent bounds `(0, 0) -> (1, 1)`.
    pub const FULL_RECT: Self = Self {
        min: [0.0, 0.0],
        max: [1.0, 1.0],
    };
    /// Stretch horizontally across top edge.
    pub const STRETCH_TOP: Self = Self {
        min: [0.0, 0.0],
        max: [1.0, 0.0],
    };
    /// Stretch horizontally across bottom edge.
    pub const STRETCH_BOTTOM: Self = Self {
        min: [0.0, 1.0],
        max: [1.0, 1.0],
    };

    /// Point anchor (`min == max`).
    #[inline]
    pub const fn point(x: f32, y: f32) -> Self {
        Self {
            min: [x, y],
            max: [x, y],
        }
    }

    /// Mirror horizontal anchors for RTL layout (`x' = 1.0 - x`).
    #[inline]
    pub const fn mirrored_rtl(self) -> Self {
        Self {
            min: [1.0 - self.max[0], self.min[1]],
            max: [1.0 - self.min[0], self.max[1]],
        }
    }

    /// True when anchor stretches horizontally (`max.x > min.x`).
    #[inline]
    pub fn stretches_x(self) -> bool {
        (self.max[0] - self.min[0]).abs() > 1e-5
    }

    /// True when anchor stretches vertically (`max.y > min.y`).
    #[inline]
    pub fn stretches_y(self) -> bool {
        (self.max[1] - self.min[1]).abs() > 1e-5
    }

    /// True when all anchor coordinates are finite.
    #[inline]
    pub fn is_finite(self) -> bool {
        self.min[0].is_finite()
            && self.min[1].is_finite()
            && self.max[0].is_finite()
            && self.max[1].is_finite()
    }
}

/// Named anchor presets for concise JSON documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorPreset {
    /// Top-left corner with pivot `(0, 0)`.
    TopLeft,
    /// Top-center with pivot `(0.5, 0)`.
    TopCenter,
    /// Top-right with pivot `(1, 0)`.
    TopRight,
    /// Center-left with pivot `(0, 0.5)`.
    CenterLeft,
    /// Exact center with pivot `(0.5, 0.5)`.
    Center,
    /// Center-right with pivot `(1, 0.5)`.
    CenterRight,
    /// Bottom-left with pivot `(0, 1)`.
    BottomLeft,
    /// Bottom-center with pivot `(0.5, 1)`.
    BottomCenter,
    /// Bottom-right with pivot `(1, 1)`.
    BottomRight,
    /// Stretch across full parent bounds.
    FullRect,
    /// Stretch horizontally along top edge.
    StretchTop,
    /// Stretch horizontally along bottom edge.
    StretchBottom,
}

impl AnchorPreset {
    /// Return `(AnchorRect, default_pivot)` for this preset.
    pub const fn to_anchor_and_pivot(self) -> (AnchorRect, [f32; 2]) {
        match self {
            Self::TopLeft => (AnchorRect::TOP_LEFT, [0.0, 0.0]),
            Self::TopCenter => (AnchorRect::TOP_CENTER, [0.5, 0.0]),
            Self::TopRight => (AnchorRect::TOP_RIGHT, [1.0, 0.0]),
            Self::CenterLeft => (AnchorRect::CENTER_LEFT, [0.0, 0.5]),
            Self::Center => (AnchorRect::CENTER, [0.5, 0.5]),
            Self::CenterRight => (AnchorRect::CENTER_RIGHT, [1.0, 0.5]),
            Self::BottomLeft => (AnchorRect::BOTTOM_LEFT, [0.0, 1.0]),
            Self::BottomCenter => (AnchorRect::BOTTOM_CENTER, [0.5, 1.0]),
            Self::BottomRight => (AnchorRect::BOTTOM_RIGHT, [1.0, 1.0]),
            Self::FullRect => (AnchorRect::FULL_RECT, [0.5, 0.5]),
            Self::StretchTop => (AnchorRect::STRETCH_TOP, [0.5, 0.0]),
            Self::StretchBottom => (AnchorRect::STRETCH_BOTTOM, [0.5, 1.0]),
        }
    }
}

/// Resolution match rule for [`ScaleMode::ScaleWithScreenSize`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MatchMode {
    /// Unity CanvasScaler log-weighted blend (`0.0` = width, `1.0` = height, `0.5` = geometric mean).
    MatchWidthOrHeight {
        /// Weight in `[0.0, 1.0]`.
        weight: f32,
    },
    /// Scale by `min(w/ref_w, h/ref_h)` so the entire reference frame fits inside the screen.
    Expand,
    /// Scale by `max(w/ref_w, h/ref_h)` to fill the screen.
    Shrink,
    /// Unreal UMG default: scale by `min(w, h) / min(ref_w, ref_h)`.
    #[default]
    ShortestSide,
    /// Scale by `max(w, h) / max(ref_w, ref_h)`.
    LongestSide,
}

/// DPI and resolution scaling policy for a HUD document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum ScaleMode {
    /// Fixed logical-to-physical multiplier independent of window resolution.
    ConstantPixelSize {
        /// Scale factor (default `1.0`).
        #[serde(default = "default_one")]
        scale: f32,
    },
    /// Scale proportional to OS/display DPI (`dpi_scale * 96.0 / target_dpi`).
    ConstantPhysicalSize {
        /// Target baseline DPI (typically `96.0` on desktop).
        target_dpi: f32,
    },
    /// Scale relative to a reference design resolution (e.g. `1920x1080`).
    ScaleWithScreenSize {
        /// Reference canvas size `[width, height]`.
        reference: [f32; 2],
        /// Rule for reconciling differing aspect ratios.
        #[serde(default)]
        match_mode: MatchMode,
    },
    /// Unreal-style piecewise-linear DPI curve mapping shortest physical side (px) to scale factor.
    DpiCurve {
        /// Sorted `[shortest_side_px, scale]` control points.
        points: Vec<[f32; 2]>,
    },
}

impl Default for ScaleMode {
    fn default() -> Self {
        Self::ScaleWithScreenSize {
            reference: [1920.0, 1080.0],
            match_mode: MatchMode::ShortestSide,
        }
    }
}

impl ScaleMode {
    /// Compute the deterministic logical-to-physical scale factor for `viewport`.
    pub fn compute_scale(&self, viewport: &Viewport) -> f32 {
        let pw = viewport.physical_width.max(1.0);
        let ph = viewport.physical_height.max(1.0);
        let raw = match self {
            Self::ConstantPixelSize { scale } => *scale,
            Self::ConstantPhysicalSize { target_dpi } => {
                let dpi = (viewport.dpi_scale.max(0.25) * 96.0).max(1.0);
                dpi / target_dpi.max(1.0)
            }
            Self::ScaleWithScreenSize {
                reference,
                match_mode,
            } => {
                let rw = reference[0].max(1.0);
                let rh = reference[1].max(1.0);
                match match_mode {
                    MatchMode::MatchWidthOrHeight { weight } => {
                        let w = weight.clamp(0.0, 1.0);
                        let log_w = (pw / rw).log2();
                        let log_h = (ph / rh).log2();
                        2.0_f32.powf(log_w * (1.0 - w) + log_h * w)
                    }
                    MatchMode::Expand => (pw / rw).min(ph / rh),
                    MatchMode::Shrink => (pw / rw).max(ph / rh),
                    MatchMode::ShortestSide => pw.min(ph) / rw.min(rh),
                    MatchMode::LongestSide => pw.max(ph) / rw.max(rh),
                }
            }
            Self::DpiCurve { points } => eval_dpi_curve(points, pw.min(ph)),
        };
        if raw.is_finite() && raw > 0.01 {
            raw
        } else {
            1.0
        }
    }
}

fn eval_dpi_curve(points: &[[f32; 2]], x: f32) -> f32 {
    if points.is_empty() {
        return 1.0;
    }
    let mut sorted: Vec<[f32; 2]> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    if sorted.is_empty() {
        return 1.0;
    }
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]));
    if x <= sorted[0][0] {
        return sorted[0][1];
    }
    let last = sorted[sorted.len() - 1];
    if x >= last[0] {
        return last[1];
    }
    for win in sorted.windows(2) {
        let [x0, y0] = win[0];
        let [x1, y1] = win[1];
        if x >= x0 && x <= x1 {
            let span = x1 - x0;
            if span <= 1e-6 {
                return y1;
            }
            let t = (x - x0) / span;
            return y0 + (y1 - y0) * t;
        }
    }
    last[1]
}

/// How the active HUD root canvas handles non-standard aspect ratios (e.g., 21:9, 32:9, 4:3, 9:16).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AspectMode {
    /// Fill the entire logical viewport.
    #[default]
    Stretch,
    /// Clamp active HUD frame aspect to `[min_aspect, max_aspect]`, centered in viewport.
    ///
    /// Widely used in AAA PC titles to pin corner HUD elements to a comfortable 16:9 or 21:9
    /// viewing cone on 32:9 super-ultrawide monitors.
    ClampAspect {
        /// Minimum aspect ratio (`width / height`, e.g. `1.333` for 4:3).
        min_aspect: f32,
        /// Maximum aspect ratio (`width / height`, e.g. `2.388` for 21:9 or `1.778` for 16:9).
        max_aspect: f32,
    },
    /// Lock the HUD canvas to an exact aspect ratio, centered with letterbox/pillarbox margins.
    Letterbox {
        /// Target aspect ratio (`width / height`).
        target_aspect: f32,
    },
}

impl AspectMode {
    /// Compute the active canvas rectangle inside a logical viewport of `[w, h]`.
    pub fn compute_canvas_rect(self, logical_w: f32, logical_h: f32) -> Rect {
        let lw = logical_w.max(1.0);
        let lh = logical_h.max(1.0);
        let current = lw / lh;
        match self {
            Self::Stretch => Rect::new(0.0, 0.0, lw, lh),
            Self::ClampAspect {
                min_aspect,
                max_aspect,
            } => {
                let lo = min_aspect.max(0.1);
                let hi = max_aspect.max(lo);
                if current > hi {
                    let target_w = lh * hi;
                    Rect::new((lw - target_w) * 0.5, 0.0, target_w, lh)
                } else if current < lo {
                    let target_h = lw / lo;
                    Rect::new(0.0, (lh - target_h) * 0.5, lw, target_h)
                } else {
                    Rect::new(0.0, 0.0, lw, lh)
                }
            }
            Self::Letterbox { target_aspect } => {
                let target = target_aspect.max(0.1);
                if current > target {
                    let target_w = lh * target;
                    Rect::new((lw - target_w) * 0.5, 0.0, target_w, lh)
                } else {
                    let target_h = lw / target;
                    Rect::new(0.0, (lh - target_h) * 0.5, lw, target_h)
                }
            }
        }
    }
}

/// Industry-standard safe-area overscan presets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafeAreaPreset {
    /// No additional safe-area margin (only hardware cutouts apply).
    None,
    /// Console TV Title-Safe (90% inner zone = 5% inset per side; Sony/Xbox/Nintendo TRC).
    #[default]
    ConsoleTitleSafe,
    /// Console TV Action-Safe (93% inner zone = 3.5% inset per side).
    ConsoleActionSafe,
    /// Handheld / Steam Deck / Switch safe bezel margin (2.5% inset per side).
    HandheldSafe,
}

impl SafeAreaPreset {
    /// Normalized inset fraction per side (`0.0..0.5`).
    #[inline]
    pub const fn inset_fraction(self) -> f32 {
        match self {
            Self::None => 0.0,
            Self::ConsoleTitleSafe => 0.05,
            Self::ConsoleActionSafe => 0.035,
            Self::HandheldSafe => 0.025,
        }
    }
}

/// Safe-area configuration for a HUD document.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum SafeAreaConfig {
    /// Use a built-in console/handheld preset.
    Preset {
        /// Preset name.
        preset: SafeAreaPreset,
    },
    /// Normalized fractions of the canvas width/height.
    Normalized {
        /// Fractional insets (`0.0..0.45`).
        insets: Edges,
    },
    /// Explicit logical pixel insets.
    Logical {
        /// Logical pixel insets.
        insets: Edges,
    },
}

impl Default for SafeAreaConfig {
    fn default() -> Self {
        Self::Preset {
            preset: SafeAreaPreset::ConsoleTitleSafe,
        }
    }
}

impl SafeAreaConfig {
    /// Compute logical pixel insets for `canvas_rect`, merged with hardware `viewport_safe_insets`.
    pub fn resolve_safe_rect(self, canvas_rect: Rect, hardware_logical_insets: Edges) -> Rect {
        let cfg = match self {
            Self::Preset { preset } => {
                let f = preset.inset_fraction();
                Edges::symmetric(canvas_rect.h * f, canvas_rect.w * f)
            }
            Self::Normalized { insets } => Edges::new(
                canvas_rect.h * insets.top.clamp(0.0, 0.45),
                canvas_rect.w * insets.right.clamp(0.0, 0.45),
                canvas_rect.h * insets.bottom.clamp(0.0, 0.45),
                canvas_rect.w * insets.left.clamp(0.0, 0.45),
            ),
            Self::Logical { insets } => Edges::new(
                insets.top.max(0.0),
                insets.right.max(0.0),
                insets.bottom.max(0.0),
                insets.left.max(0.0),
            ),
        };
        let merged = cfg.max_per_side(Edges::new(
            hardware_logical_insets.top.max(0.0),
            hardware_logical_insets.right.max(0.0),
            hardware_logical_insets.bottom.max(0.0),
            hardware_logical_insets.left.max(0.0),
        ));
        canvas_rect.inset(merged)
    }
}

/// Physical viewport description supplied by the host/renderer each frame.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    /// Render target width in physical pixels.
    pub physical_width: f32,
    /// Render target height in physical pixels.
    pub physical_height: f32,
    /// Platform DPI scale factor (`1.0` = 96 DPI, `2.0` = HiDPI/Retina).
    #[serde(default = "default_one")]
    pub dpi_scale: f32,
    /// Hardware cutout/notch/overscan insets in physical pixels.
    #[serde(default)]
    pub safe_insets: Edges,
    /// Root layout/text direction (`Auto` resolves from active locale).
    #[serde(default)]
    pub direction: TextDirection,
}

impl Viewport {
    /// Standard 1920x1080 16:9 desktop viewport.
    pub fn hd_1080p() -> Self {
        Self {
            physical_width: 1920.0,
            physical_height: 1080.0,
            dpi_scale: 1.0,
            safe_insets: Edges::ZERO,
            direction: TextDirection::Auto,
        }
    }

    /// Construct a custom physical viewport.
    pub fn new(width: f32, height: f32) -> Self {
        Self {
            physical_width: width,
            physical_height: height,
            dpi_scale: 1.0,
            safe_insets: Edges::ZERO,
            direction: TextDirection::Auto,
        }
    }

    /// Resolve logical viewport, aspect-clamped canvas rect, safe rect, and scale factor.
    pub fn resolve(
        &self,
        scale_mode: &ScaleMode,
        aspect_mode: AspectMode,
        safe_area: SafeAreaConfig,
        locale_direction: TextDirection,
    ) -> ResolvedViewport {
        let scale_factor = scale_mode.compute_scale(self);
        let logical_w = (self.physical_width.max(1.0)) / scale_factor;
        let logical_h = (self.physical_height.max(1.0)) / scale_factor;
        let logical_rect = Rect::new(0.0, 0.0, logical_w, logical_h);
        let canvas_rect = aspect_mode.compute_canvas_rect(logical_w, logical_h);

        // Convert physical hardware insets into logical pixels and subtract canvas pillar/letterbox offset.
        let hw_logical = Edges::new(
            (self.safe_insets.top / scale_factor - canvas_rect.y).max(0.0),
            (self.safe_insets.right / scale_factor - (logical_w - canvas_rect.right())).max(0.0),
            (self.safe_insets.bottom / scale_factor - (logical_h - canvas_rect.bottom())).max(0.0),
            (self.safe_insets.left / scale_factor - canvas_rect.x).max(0.0),
        );
        let safe_rect = safe_area.resolve_safe_rect(canvas_rect, hw_logical);
        let direction = self.direction.resolve(locale_direction);

        ResolvedViewport {
            physical_size: [self.physical_width, self.physical_height],
            scale_factor,
            logical_rect,
            canvas_rect,
            safe_rect,
            direction,
        }
    }
}

/// Output of resolving physical viewport + scale mode + aspect clamp + safe area.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResolvedViewport {
    /// Original physical viewport dimensions.
    pub physical_size: [f32; 2],
    /// Computed logical-to-physical scale factor.
    pub scale_factor: f32,
    /// Full logical screen rect (`0, 0, logical_w, logical_h`).
    pub logical_rect: Rect,
    /// Aspect-clamped or letterboxed active HUD canvas rect.
    pub canvas_rect: Rect,
    /// Safe area inside `canvas_rect` after overscan & hardware cutouts.
    pub safe_rect: Rect,
    /// Effective root layout direction (`Ltr` or `Rtl`).
    pub direction: TextDirection,
}
