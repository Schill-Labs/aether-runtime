//! Box, sphere, or capsule fit, plus at most 16 convex hulls from a voxel split.

use aether_diag::codes;
use aether_diag::Diagnostic;
use parry3d::math::Vector;
use parry3d::shape::ConvexPolyhedron;
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeMap;

use super::mesh::{bounds, round6, GameAsset};

/// Hulls the gate will emit. Voxel cells past this are merged into the grid choice, not dropped.
pub const MAX_HULLS: usize = 16;

/// shortcut: hull input is strided down to this many points, raise when cook time allows.
const MAX_SAMPLES: usize = 8192;

/// Collision the cooker can turn into shapes.
#[derive(Clone, Debug, PartialEq)]
pub struct Collision {
    /// `box`, `sphere`, or `capsule`.
    pub fit: &'static str,
    /// Bounds center.
    pub center: [f32; 3],
    /// Half extents of the bounds. Capsule uses the long axis.
    pub half_extents: [f32; 3],
    /// Sphere radius, or capsule radius. Zero for a box.
    pub radius: f32,
    /// Convex hull point sets, lexicographic, at most [`MAX_HULLS`].
    pub hulls: Vec<Vec<[f32; 3]>>,
}

/// Fit a primitive and build voxel convex hulls.
///
/// A mesh with no hull (flat or fewer than four points) still gets the primitive,
/// plus [`codes::GEN_COLLISION`].
pub fn collision(asset: &GameAsset) -> (Collision, Vec<Diagnostic>) {
    let Some((min, max)) = bounds(&asset.positions) else {
        let empty = Collision {
            fit: "box",
            center: [0.0; 3],
            half_extents: [0.0; 3],
            radius: 0.0,
            hulls: Vec::new(),
        };
        return (
            empty,
            vec![Diagnostic::new(
                &codes::GEN_COLLISION,
                "mesh has no positions for a convex hull",
            )
            .with_asset(&asset.name)
            .with_span("collision")],
        );
    };
    let ext = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let center = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    let half = [0.5 * ext[0], 0.5 * ext[1], 0.5 * ext[2]];
    let (fit, radius) = primitive(&ext, &half);
    let hulls = voxel_hulls(&asset.positions, min, max);
    let built = Collision {
        fit,
        center,
        half_extents: half,
        radius,
        hulls,
    };
    let mut diags = Vec::new();
    if built.hulls.is_empty() {
        diags.push(
            Diagnostic::new(
                &codes::GEN_COLLISION,
                "convex hull was empty; the primitive fit was kept",
            )
            .with_asset(&asset.name)
            .with_span("collision")
            .with_fix_args(json!({ "fit": fit, "hulls": 0 })),
        );
    }
    (built, diags)
}

fn primitive(ext: &[f32; 3], half: &[f32; 3]) -> (&'static str, f32) {
    let mut order = [0usize, 1, 2];
    order.sort_by(|&a, &b| ext[b].total_cmp(&ext[a]));
    let long = ext[order[0]].max(0.0);
    let mid = ext[order[1]].max(0.0);
    let short = ext[order[2]].max(0.0);
    if long <= 1e-8 {
        return ("box", 0.0);
    }
    if short > 1e-8 && long / short < 1.6 {
        let radius = (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt();
        return ("sphere", radius);
    }
    if mid > 1e-8 && long > mid * 2.2 && long > short * 2.2 {
        return ("capsule", 0.5 * mid.max(short));
    }
    ("box", 0.0)
}

fn voxel_hulls(positions: &[[f32; 3]], min: [f32; 3], max: [f32; 3]) -> Vec<Vec<[f32; 3]>> {
    let samples = sample(positions);
    if samples.len() < 4 {
        return Vec::new();
    }
    let ext = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    let dims = grid_dims(&ext);
    let mut cells: BTreeMap<(u16, u16, u16), Vec<[f32; 3]>> = BTreeMap::new();
    for p in samples {
        let cell = (
            bucket(p[0], min[0], ext[0], dims[0]),
            bucket(p[1], min[1], ext[1], dims[1]),
            bucket(p[2], min[2], ext[2], dims[2]),
        );
        cells.entry(cell).or_default().push(p);
    }
    let mut hulls = Vec::new();
    for points in cells.values() {
        if let Some(hull) = hull_of(points) {
            hulls.push(hull);
        }
        if hulls.len() == MAX_HULLS {
            break;
        }
    }
    if hulls.is_empty() {
        if let Some(hull) = hull_of(positions) {
            hulls.push(hull);
        }
    }
    hulls
}

fn sample(positions: &[[f32; 3]]) -> Vec<[f32; 3]> {
    if positions.len() <= MAX_SAMPLES {
        return positions
            .iter()
            .copied()
            .filter(|p| p.iter().all(|c| c.is_finite()))
            .collect();
    }
    let step = positions.len().div_ceil(MAX_SAMPLES);
    positions
        .iter()
        .step_by(step)
        .copied()
        .filter(|p| p.iter().all(|c| c.is_finite()))
        .collect()
}

fn grid_dims(ext: &[f32; 3]) -> [usize; 3] {
    let mut dims = [1usize; 3];
    let mut cells = 1usize;
    let mut order = [0usize, 1, 2];
    order.sort_by(|&a, &b| ext[b].total_cmp(&ext[a]));
    while cells < MAX_HULLS {
        let mut grew = false;
        for axis in order {
            if ext[axis] <= 1e-4 {
                continue;
            }
            if cells * 2 <= MAX_HULLS {
                dims[axis] *= 2;
                cells *= 2;
                grew = true;
            }
            if cells >= MAX_HULLS {
                break;
            }
        }
        if !grew {
            break;
        }
    }
    dims
}

fn bucket(value: f32, min: f32, ext: f32, dim: usize) -> u16 {
    if dim <= 1 || ext <= 1e-8 {
        return 0;
    }
    let t = ((value - min) / ext).clamp(0.0, 0.999_999);
    (t * dim as f32) as u16
}

fn hull_of(points: &[[f32; 3]]) -> Option<Vec<[f32; 3]>> {
    if points.len() < 4 {
        return None;
    }
    let cloud: Vec<Vector> = points
        .iter()
        .map(|p| Vector::new(p[0], p[1], p[2]))
        .collect();
    let poly = ConvexPolyhedron::from_convex_hull(&cloud)?;
    let (verts, _) = poly.to_trimesh();
    let mut out: Vec<[f32; 3]> = verts.into_iter().map(|p| [p.x, p.y, p.z]).collect();
    quantize_sort(&mut out);
    (out.len() >= 4).then_some(out)
}

fn quantize_sort(verts: &mut Vec<[f32; 3]>) {
    for v in verts.iter_mut() {
        for c in v.iter_mut() {
            *c = round6(f64::from(*c)) as f32;
        }
    }
    verts.sort_by(|a, b| {
        a[0].total_cmp(&b[0])
            .then(a[1].total_cmp(&b[1]))
            .then(a[2].total_cmp(&b[2]))
    });
    verts.dedup_by(|a, b| a == b);
}

/// JSON sidecar written by `fix` and `gameready --apply`.
pub fn to_json(collision: &Collision) -> Vec<u8> {
    let doc = CollisionFile {
        schema: "aether.collision.v1",
        fit: collision.fit,
        center: collision.center.map(|v| round6(f64::from(v))),
        half_extents: collision.half_extents.map(|v| round6(f64::from(v))),
        radius: round6(f64::from(collision.radius)),
        hulls: collision.hulls.len(),
        vertices: collision
            .hulls
            .iter()
            .map(|hull| {
                hull.iter()
                    .map(|v| v.map(|c| round6(f64::from(c))))
                    .collect()
            })
            .collect(),
    };
    let mut text = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    text.into_bytes()
}

#[derive(Serialize)]
struct CollisionFile<'a> {
    schema: &'static str,
    fit: &'a str,
    center: [f64; 3],
    half_extents: [f64; 3],
    radius: f64,
    hulls: usize,
    vertices: Vec<Vec<[f64; 3]>>,
}
