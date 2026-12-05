//! Flag albedo whose luminance tracks the up component of the normal.

use aether_diag::codes;
use aether_diag::Diagnostic;
use serde_json::json;

use super::mesh::{round6, GameAsset};

/// `|r|` at or above this, with at least six samples, is baked lighting.
const BAKED_R: f64 = 0.85;

/// Pearson correlation of per-vertex albedo luminance against `normal.y`.
///
/// Same threshold as `aether-validate` (`AE-VAL-0305`). No albedo, or no matching
/// normals, is not a finding.
pub fn delight_check(asset: &GameAsset) -> Vec<Diagnostic> {
    if asset.albedo.len() != asset.positions.len() || asset.normals.len() != asset.positions.len() {
        return Vec::new();
    }
    let mut samples = Vec::new();
    for (albedo, normal) in asset.albedo.iter().zip(&asset.normals) {
        let luma = (f64::from(albedo[0]) + f64::from(albedo[1]) + f64::from(albedo[2])) / 3.0;
        samples.push((luma, f64::from(normal[1])));
    }
    let Some(r) = pearson(&samples) else {
        return Vec::new();
    };
    if r.abs() < BAKED_R {
        return Vec::new();
    }
    vec![Diagnostic::new(
        &codes::GEN_BAKED,
        format!("albedo luminance tracks the up normal (r={})", round6(r)),
    )
    .with_asset(&asset.name)
    .with_span("lighting")
    .with_fix_args(json!({ "r": round6(r) }))]
}

fn pearson(samples: &[(f64, f64)]) -> Option<f64> {
    if samples.len() < 6 {
        return None;
    }
    let n = samples.len() as f64;
    let mut sx = 0.0;
    let mut sy = 0.0;
    for (x, y) in samples {
        sx += x;
        sy += y;
    }
    let mx = sx / n;
    let my = sy / n;
    let mut num = 0.0;
    let mut dx = 0.0;
    let mut dy = 0.0;
    for (x, y) in samples {
        let a = x - mx;
        let b = y - my;
        num += a * b;
        dx += a * a;
        dy += b * b;
    }
    if dx < 1e-12 || dy < 1e-12 {
        return None;
    }
    Some(num / dx.sqrt() / dy.sqrt())
}
