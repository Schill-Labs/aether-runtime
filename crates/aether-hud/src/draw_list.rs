//! Render-agnostic, deterministic HUD draw-command list consumed by any renderer backend.

use serde::{Deserialize, Serialize};

use crate::types::{Color, FontSpec, Rect, TextAlign, TextDirection, TextShadow};
use crate::widgets::{MinimapBlip, MinimapShape};

/// A single render-agnostic 2D HUD draw command.
///
/// Coordinates are in logical HUD pixels; multiply by [`DrawList::scale_factor`] to convert to
/// physical render-target pixels. Clip commands (`PushClip`/`PopClip`) are guaranteed balanced.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum DrawCommand {
    /// Push an axis-aligned scissor clip rectangle (intersected with any active parent clip).
    PushClip {
        /// Scissor rectangle in logical pixels.
        rect: Rect,
        /// Owning widget id.
        widget_id: String,
    },
    /// Pop the most recent scissor clip rectangle.
    PopClip {
        /// Owning widget id.
        widget_id: String,
    },
    /// Filled and/or bordered (optionally rounded) rectangle.
    Rect {
        /// Destination rectangle in logical pixels.
        rect: Rect,
        /// Fill color (`a == 0` skips fill).
        fill: Color,
        /// Optional border stroke color.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        border_color: Option<Color>,
        /// Border thickness in logical pixels.
        border_width: f32,
        /// Corner radius in logical pixels.
        corner_radius: f32,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
    /// Textured quad (used by `Image`, icons, portraits, and expanded 9-slice patches).
    Image {
        /// Destination rectangle in logical pixels.
        rect: Rect,
        /// Texture asset path or atlas key.
        texture: String,
        /// Normalized UV rect `[u0, v0, u1, v1]`.
        uv: [f32; 4],
        /// Color tint multiplied with texture sample.
        tint: Color,
        /// Rotation around `rect.center()` in radians.
        rotation_rad: f32,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
    /// Shaped text run positioned inside `rect`.
    Text {
        /// Destination text box in logical pixels.
        rect: Rect,
        /// Final localized and binding-interpolated string.
        text: String,
        /// Typography spec.
        font: FontSpec,
        /// Text color.
        color: Color,
        /// Logical horizontal alignment.
        align: TextAlign,
        /// Resolved base direction (`Ltr` or `Rtl`).
        direction: TextDirection,
        /// Optional drop shadow.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shadow: Option<TextShadow>,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
    /// Straight line segment (crosshair arms, hitmarker ticks, segmented bar dividers).
    Line {
        /// Start point `[x, y]` in logical pixels.
        from: [f32; 2],
        /// End point `[x, y]` in logical pixels.
        to: [f32; 2],
        /// Stroke width in logical pixels.
        thickness: f32,
        /// Line color.
        color: Color,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
    /// Radial annular sector / pie sweep (ability cooldown sweep, radial menu wedge, ring gauge).
    RadialFill {
        /// Center `[x, y]` in logical pixels.
        center: [f32; 2],
        /// Inner radius (`0.0` for filled pie wedge).
        inner_radius: f32,
        /// Outer radius in logical pixels.
        outer_radius: f32,
        /// Start angle in radians (`0` = +X right, `-PI/2` = 12 o'clock top, clockwise positive).
        start_angle_rad: f32,
        /// Sweep angle in radians (clockwise positive, `2*PI` = full circle).
        sweep_angle_rad: f32,
        /// Sector fill color.
        color: Color,
        /// Optional sector outline color.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        border_color: Option<Color>,
        /// Outline width in logical pixels.
        border_width: f32,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
    /// Render-agnostic minimap compositing hook consumed by the host renderer's overlay pass.
    MinimapViewport {
        /// Computed logical bounds on screen.
        rect: Rect,
        /// Circular radar or rectangular map frame.
        shape: MinimapShape,
        /// Map rotation in radians (`0` = north up).
        rotation_rad: f32,
        /// Zoom scale factor.
        zoom: f32,
        /// Player world coordinates `[x, y]`.
        player_pos: [f32; 2],
        /// Player heading in radians.
        player_heading_rad: f32,
        /// Active blips in deterministic order.
        blips: Vec<MinimapBlip>,
        /// Z-order hint.
        z_index: i32,
        /// Originating widget id.
        widget_id: String,
    },
}

/// Complete deterministic per-frame draw list produced by [`crate::runtime::HudRuntime`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DrawList {
    /// Physical viewport size `[width, height]`.
    pub physical_viewport: [f32; 2],
    /// Logical-to-physical scale factor (`physical = logical * scale_factor`).
    pub scale_factor: f32,
    /// Active HUD canvas rect in logical pixels.
    pub canvas_rect: Rect,
    /// Resolved safe-area rect in logical pixels.
    pub safe_rect: Rect,
    /// Ordered draw commands ready for single-pass renderer submission.
    pub commands: Vec<DrawCommand>,
}

impl DrawList {
    /// Append a command.
    #[inline]
    pub fn push(&mut self, cmd: DrawCommand) {
        self.commands.push(cmd);
    }

    /// Number of commands.
    #[inline]
    pub fn len(&self) -> usize {
        self.commands.len()
    }

    /// True if empty.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Verify every `PushClip` has a matching `PopClip` and depth never goes negative.
    pub fn clips_balanced(&self) -> bool {
        let mut depth: i32 = 0;
        for cmd in &self.commands {
            match cmd {
                DrawCommand::PushClip { .. } => depth += 1,
                DrawCommand::PopClip { .. } => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
        depth == 0
    }

    /// Quantize all float values to 1/1000 px and compute a deterministic FNV-1a 64-bit snapshot digest.
    ///
    /// Suitable for deterministic golden-snapshot regression tests across OSes and architectures.
    pub fn snapshot_digest_fnv1a64(&self) -> u64 {
        let canonical = self.to_canonical_snapshot_json();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for b in canonical.as_bytes() {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
        hash
    }

    /// Produce a deterministic canonical JSON snapshot with floats rounded to 3 decimal places
    /// (eliminating `-0.0` and sub-ulp platform variance).
    pub fn to_canonical_snapshot_json(&self) -> String {
        let mut val = serde_json::to_value(self).expect("DrawList serializes to JSON");
        quantize_json_floats(&mut val);
        serde_json::to_string_pretty(&val).expect("canonical JSON")
    }
}

fn quantize_json_floats(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Number(n) => {
            if let Some(f) = n.as_f64() {
                if n.is_f64() {
                    let q = (f * 1000.0).round() / 1000.0;
                    let clean = if q == 0.0 { 0.0 } else { q };
                    if let Some(num) = serde_json::Number::from_f64(clean) {
                        *n = num;
                    }
                }
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                quantize_json_floats(item);
            }
        }
        serde_json::Value::Object(map) => {
            for val in map.values_mut() {
                quantize_json_floats(val);
            }
        }
        _ => {}
    }
}
