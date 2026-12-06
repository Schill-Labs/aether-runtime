//! 9-slice (9-grid) texture decomposition with corner clamping and deterministic UV mapping.

use serde::{Deserialize, Serialize};

use crate::types::{Color, Edges, Rect};

fn default_true() -> bool {
    true
}

/// Specification for a 9-slice scalable UI sprite (panels, frames, buttons, tooltips).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NineSliceSpec {
    /// Texture asset path or atlas key (e.g. `textures/T_Hud_PanelFrame.png`).
    pub texture: String,
    /// Source texture dimensions in pixels `[width, height]`.
    pub texture_size: [f32; 2],
    /// Unstretched border slice sizes in source texture pixels (`top`, `right`, `bottom`, `left`).
    pub borders: Edges,
    /// Whether to emit the center patch (`false` for hollow frames).
    #[serde(default = "default_true")]
    pub fill_center: bool,
    /// Tint color multiplied with the texture.
    #[serde(default)]
    pub tint: Color,
}

impl NineSliceSpec {
    /// True if texture dimensions are positive/finite and borders do not exceed texture bounds.
    pub fn is_valid(&self) -> bool {
        let [tw, th] = self.texture_size;
        if !tw.is_finite() || !th.is_finite() || tw <= 0.0 || th <= 0.0 {
            return false;
        }
        if !self.borders.is_finite()
            || self.borders.left < 0.0
            || self.borders.right < 0.0
            || self.borders.top < 0.0
            || self.borders.bottom < 0.0
        {
            return false;
        }
        self.borders.left + self.borders.right <= tw + 1e-4
            && self.borders.top + self.borders.bottom <= th + 1e-4
    }
}

/// One generated textured quad from a 9-slice expansion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NineSlicePatch {
    /// Destination screen rect in logical pixels.
    pub rect: Rect,
    /// Normalized UV rect `[u0, v0, u1, v1]` in `[0, 1]`.
    pub uv: [f32; 4],
}

/// Decompose `spec` across `target` into up to 9 deterministic textured patches (row-major).
///
/// When `target` is smaller than `left + right` or `top + bottom`, border thicknesses scale down
/// proportionally so corners never overlap or invert (matching Unity/O3DE LyShine/UMG behavior).
pub fn compute_nine_slice_patches(target: Rect, spec: &NineSliceSpec) -> Vec<NineSlicePatch> {
    if !target.is_valid() || target.w <= 0.0 || target.h <= 0.0 || !spec.is_valid() {
        return Vec::new();
    }

    let [tw, th] = spec.texture_size;
    let b = spec.borders;

    // Clamp corner dimensions proportionally if target is smaller than borders sum.
    let h_sum = b.left + b.right;
    let v_sum = b.top + b.bottom;
    let h_scale = if h_sum > target.w && h_sum > 0.0 {
        target.w / h_sum
    } else {
        1.0
    };
    let v_scale = if v_sum > target.h && v_sum > 0.0 {
        target.h / v_sum
    } else {
        1.0
    };

    let dl = b.left * h_scale;
    let dr = b.right * h_scale;
    let dt = b.top * v_scale;
    let db = b.bottom * v_scale;

    let xs = [target.x, target.x + dl, target.right() - dr, target.right()];
    let ys = [
        target.y,
        target.y + dt,
        target.bottom() - db,
        target.bottom(),
    ];

    let us = [
        0.0,
        (b.left / tw).clamp(0.0, 1.0),
        (1.0 - b.right / tw).clamp(0.0, 1.0),
        1.0,
    ];
    let vs = [
        0.0,
        (b.top / th).clamp(0.0, 1.0),
        (1.0 - b.bottom / th).clamp(0.0, 1.0),
        1.0,
    ];

    let mut patches = Vec::with_capacity(9);
    for row in 0..3 {
        let y0 = ys[row];
        let y1 = ys[row + 1];
        let h = y1 - y0;
        if h <= 1e-4 {
            continue;
        }
        for col in 0..3 {
            if row == 1 && col == 1 && !spec.fill_center {
                continue;
            }
            let x0 = xs[col];
            let x1 = xs[col + 1];
            let w = x1 - x0;
            if w <= 1e-4 {
                continue;
            }
            patches.push(NineSlicePatch {
                rect: Rect::new(x0, y0, w, h),
                uv: [us[col], vs[row], us[col + 1], vs[row + 1]],
            });
        }
    }
    patches
}
