//! Unit scale against the class size band, pivot to the base center, up axis to Y.

use aether_diag::codes;
use aether_diag::Diagnostic;
use serde_json::json;

use super::mesh::{bounds, largest_extent, round6, Axis, GameAsset};

/// Inclusive metres for the longest axis, inside `Rules::standard().scale_m`.
///
/// A mesh whose extent is outside the band, but whose extent in centimetres or
/// millimetres lands inside it, is converted by 0.01 or 0.001. Anything else is
/// fitted to the nearest edge of the band.
pub fn class_size_m(class: &str) -> [f64; 2] {
    match class {
        "character" => [1.0, 2.5],
        "hero" => [0.5, 25.0],
        "foliage" => [0.2, 30.0],
        "ui" => [0.01, 1.0],
        _ => [0.05, 4.0],
    }
}

/// Rotate to Y-up, scale into [`class_size_m`], then put the pivot at the base center.
///
/// Findings describe the mesh as it arrived. The positions are updated either way;
/// the caller copies them back only when applying.
pub fn normalize(asset: &mut GameAsset, class: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let name = asset.name.clone();
    if asset.source_up != Axis::Y {
        let from = asset.source_up;
        rotate_up(asset, from);
        out.push(
            Diagnostic::new(
                &codes::GEN_UP,
                format!("up axis {} rotated to Y", from.label()),
            )
            .with_asset(&name)
            .with_span("up")
            .with_fix_args(json!({ "dominant": from.label(), "up": "Y" })),
        );
        asset.source_up = Axis::Y;
    }
    let extent = largest_extent(&asset.positions);
    let [min_m, max_m] = class_size_m(class);
    let factor = scale_factor(extent, min_m, max_m);
    if (factor - 1.0).abs() > 1e-8 {
        for p in &mut asset.positions {
            for c in p.iter_mut() {
                *c = (*c as f64 * factor) as f32;
            }
        }
        out.push(
            Diagnostic::new(
                &codes::GEN_SCALE,
                format!(
                    "largest extent {} scaled by {} into {}..={} m ({class})",
                    round6(extent),
                    round6(factor),
                    round6(min_m),
                    round6(max_m)
                ),
            )
            .with_asset(&name)
            .with_span("bounds")
            .with_fix_args(json!({
                "class": class,
                "extent": round6(extent),
                "factor": round6(factor),
                "max_m": round6(max_m),
                "min_m": round6(min_m),
            })),
        );
    }
    if let Some((min, max)) = bounds(&asset.positions) {
        let shift = [-0.5 * (min[0] + max[0]), -min[1], -0.5 * (min[2] + max[2])];
        let moved = shift.iter().any(|c| c.abs() > 1e-5);
        if moved {
            for p in &mut asset.positions {
                for axis in 0..3 {
                    p[axis] += shift[axis];
                }
            }
            out.push(
                Diagnostic::new(&codes::GEN_PIVOT, "pivot moved to the base center")
                    .with_asset(&name)
                    .with_span("pivot")
                    .with_fix_args(json!({
                        "shift": [round6(f64::from(shift[0])), round6(f64::from(shift[1])), round6(f64::from(shift[2]))],
                    })),
            );
        }
    }
    out
}

fn scale_factor(extent: f64, min_m: f64, max_m: f64) -> f64 {
    if extent <= 0.0 || !extent.is_finite() {
        return 1.0;
    }
    if extent >= min_m && extent <= max_m {
        return 1.0;
    }
    for unit in [0.01, 0.001] {
        let metres = extent * unit;
        if metres >= min_m && metres <= max_m {
            return unit;
        }
    }
    if extent > max_m {
        max_m / extent
    } else {
        min_m / extent
    }
}

fn rotate_up(asset: &mut GameAsset, from: Axis) {
    for p in &mut asset.positions {
        *p = rotate(*p, from);
    }
    for n in &mut asset.normals {
        let r = rotate(*n, from);
        let len = (r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt();
        if len > 1e-8 {
            *n = [r[0] / len, r[1] / len, r[2] / len];
        }
    }
}

fn rotate(p: [f32; 3], from: Axis) -> [f32; 3] {
    let (x, y, z) = (p[0], p[1], p[2]);
    match from {
        Axis::Z => [x, z, -y],
        Axis::X => [-y, x, z],
        Axis::Y => [x, y, z],
    }
}
