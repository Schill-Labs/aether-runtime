//! Chart unwrap plus a shelf pack. Bad charts are not written.

use std::collections::HashMap;

use aether_diag::codes;
use aether_diag::Diagnostic;
use serde_json::json;

use super::mesh::GameAsset;

/// Below this, the gate emits [`codes::GEN_UV2`] and leaves `uv2` empty.
pub const MIN_QUALITY: f32 = 0.85;

/// Lightmap UVs, or a refusal.
pub struct Uv2 {
    /// 0..1. Charts whose projected area overlaps itself count as failed triangles.
    pub quality: f32,
    /// Parallel to [`Self::positions`] when [`Self::shipped`].
    pub uv2: Vec<[f32; 2]>,
    /// Positions after chart seams are split. Same as the input when no seam was needed.
    pub positions: Vec<[f32; 3]>,
    /// Normals parallel to `positions`.
    pub normals: Vec<[f32; 3]>,
    /// Texture UVs parallel to `positions`.
    pub uvs: Vec<[f32; 2]>,
    /// Indices into the split vertex buffer.
    pub indices: Vec<u32>,
    /// False when quality is under [`MIN_QUALITY`]. The vectors are then empty.
    pub shipped: bool,
}

/// Unwrap `asset` into lightmap UVs.
pub fn uv2(asset: &GameAsset) -> (Uv2, Vec<Diagnostic>) {
    let built = unwrap(asset);
    let mut diags = Vec::new();
    if !built.shipped {
        diags.push(
            Diagnostic::new(
                &codes::GEN_UV2,
                format!(
                    "lightmap UV quality {:.3} is below {:.2}",
                    built.quality, MIN_QUALITY
                ),
            )
            .with_asset(&asset.name)
            .with_span("uv2")
            .with_fix_args(json!({
                "min_quality": MIN_QUALITY,
                "quality": (built.quality as f64 * 1000.0).round() / 1000.0,
            })),
        );
    }
    (built, diags)
}

fn unwrap(asset: &GameAsset) -> Uv2 {
    let empty = Uv2 {
        quality: 0.0,
        uv2: Vec::new(),
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Vec::new(),
        indices: Vec::new(),
        shipped: false,
    };
    let tris = asset.triangle_count();
    if tris == 0 {
        return empty;
    }
    let normals = face_normals(asset);
    let charts = charts(asset, &normals);
    let mut bad = 0usize;
    let mut projected: Vec<Chart> = Vec::with_capacity(charts.len());
    for group in &charts {
        let Some(chart) = project(asset, group, &normals) else {
            bad += group.len();
            continue;
        };
        if chart.overlap || chart.zero > 0 {
            bad += chart.tris.len();
        }
        projected.push(chart);
    }
    let quality = 1.0 - bad as f32 / tris as f32;
    let covered: usize = projected.iter().map(|chart| chart.tris.len()).sum();
    if quality < MIN_QUALITY || covered != tris {
        return Uv2 { quality, ..empty };
    }
    pack(&mut projected);
    let mesh = sew(asset, &projected);
    Uv2 {
        quality,
        shipped: true,
        ..mesh
    }
}

struct Chart {
    tris: Vec<u32>,
    corners: Vec<[[f32; 2]; 3]>,
    width: f32,
    height: f32,
    overlap: bool,
    zero: usize,
    place: [f32; 2],
}

fn face_normals(asset: &GameAsset) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(asset.triangle_count());
    for tri in asset.indices.as_chunks::<3>().0.iter() {
        let pa = asset
            .positions
            .get(tri[0] as usize)
            .copied()
            .unwrap_or([0.0; 3]);
        let pb = asset
            .positions
            .get(tri[1] as usize)
            .copied()
            .unwrap_or([0.0; 3]);
        let pc = asset
            .positions
            .get(tri[2] as usize)
            .copied()
            .unwrap_or([0.0; 3]);
        let ux = pb[0] - pa[0];
        let uy = pb[1] - pa[1];
        let uz = pb[2] - pa[2];
        let vx = pc[0] - pa[0];
        let vy = pc[1] - pa[1];
        let vz = pc[2] - pa[2];
        let n = [uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx];
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len > 1e-12 {
            out.push([n[0] / len, n[1] / len, n[2] / len]);
        } else {
            out.push([0.0, 1.0, 0.0]);
        }
    }
    out
}

fn charts(asset: &GameAsset, normals: &[[f32; 3]]) -> Vec<Vec<u32>> {
    let ntris = asset.triangle_count();
    let mut edges: HashMap<(u32, u32), (u32, Option<u32>)> = HashMap::with_capacity(ntris * 2);
    for (ti, tri) in asset.indices.as_chunks::<3>().0.iter().enumerate() {
        for edge in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let key = if edge.0 < edge.1 {
                (edge.0, edge.1)
            } else {
                (edge.1, edge.0)
            };
            edges
                .entry(key)
                .and_modify(|slot| {
                    if slot.1.is_none() {
                        slot.1 = Some(ti as u32);
                    }
                })
                .or_insert((ti as u32, None));
        }
    }
    let mut neighbors = vec![Vec::new(); ntris];
    for (a, b) in edges.values() {
        if let Some(other) = b {
            neighbors[*a as usize].push(*other);
            neighbors[*other as usize].push(*a);
        }
    }
    for list in &mut neighbors {
        list.sort_unstable();
        list.dedup();
    }
    let mut owner = vec![u32::MAX; ntris];
    let mut charts = Vec::new();
    for seed in 0..ntris {
        if owner[seed] != u32::MAX {
            continue;
        }
        let id = charts.len() as u32;
        let mut chart = Vec::new();
        let mut stack = vec![seed as u32];
        owner[seed] = id;
        while let Some(cur) = stack.pop() {
            chart.push(cur);
            for &nb in &neighbors[cur as usize] {
                if owner[nb as usize] != u32::MAX {
                    continue;
                }
                let dot = normals[cur as usize][0] * normals[nb as usize][0]
                    + normals[cur as usize][1] * normals[nb as usize][1]
                    + normals[cur as usize][2] * normals[nb as usize][2];
                if dot > 0.5 {
                    owner[nb as usize] = id;
                    stack.push(nb);
                }
            }
        }
        charts.push(chart);
    }
    charts
}

fn project(asset: &GameAsset, group: &[u32], normals: &[[f32; 3]]) -> Option<Chart> {
    let mut axis = [0.0f32; 3];
    for &tri in group {
        let n = normals[tri as usize];
        axis[0] += n[0];
        axis[1] += n[1];
        axis[2] += n[2];
    }
    let drop = if axis[0].abs() >= axis[1].abs() && axis[0].abs() >= axis[2].abs() {
        0
    } else if axis[1].abs() >= axis[2].abs() {
        1
    } else {
        2
    };
    let (u, v) = match drop {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    };
    let mut corners = Vec::with_capacity(group.len());
    let mut min = [f32::MAX; 2];
    let mut max = [f32::MIN; 2];
    let mut area_sum = 0.0f32;
    let mut zero = 0usize;
    for &tri in group {
        let idx = &asset.indices[tri as usize * 3..tri as usize * 3 + 3];
        let mut uv = [[0.0; 2]; 3];
        for (corner, &vi) in uv.iter_mut().zip(idx) {
            let p = asset
                .positions
                .get(vi as usize)
                .copied()
                .unwrap_or([0.0; 3]);
            *corner = [p[u], p[v]];
            min[0] = min[0].min(corner[0]);
            min[1] = min[1].min(corner[1]);
            max[0] = max[0].max(corner[0]);
            max[1] = max[1].max(corner[1]);
        }
        let area = tri_area(uv);
        if area < 1e-12 {
            zero += 1;
        }
        area_sum += area;
        corners.push(uv);
    }
    let width = (max[0] - min[0]).max(0.0);
    let height = (max[1] - min[1]).max(0.0);
    if width <= 1e-8 || height <= 1e-8 {
        return None;
    }
    let ratio = area_sum / (width * height);
    for uv in &mut corners {
        for corner in uv.iter_mut() {
            corner[0] = (corner[0] - min[0]) / width;
            corner[1] = (corner[1] - min[1]) / height;
        }
    }
    let overlap = ratio > 1.05 || raster_overlap(&corners);
    Some(Chart {
        tris: group.to_vec(),
        corners,
        width,
        height,
        overlap,
        zero,
        place: [0.0, 0.0],
    })
}

fn raster_overlap(tris: &[[[f32; 2]; 3]]) -> bool {
    const N: i32 = 32;
    let mut owner = vec![u32::MAX; (N * N) as usize];
    for (ti, uv) in tris.iter().enumerate() {
        let mut min = [1.0f32; 2];
        let mut max = [0.0f32; 2];
        for c in uv {
            min[0] = min[0].min(c[0]);
            min[1] = min[1].min(c[1]);
            max[0] = max[0].max(c[0]);
            max[1] = max[1].max(c[1]);
        }
        let x0 = (min[0] * N as f32).floor() as i32;
        let y0 = (min[1] * N as f32).floor() as i32;
        let x1 = (max[0] * N as f32).ceil() as i32;
        let y1 = (max[1] * N as f32).ceil() as i32;
        for y in y0.clamp(0, N - 1)..=y1.clamp(0, N - 1) {
            for x in x0.clamp(0, N - 1)..=x1.clamp(0, N - 1) {
                let p = [(x as f32 + 0.5) / N as f32, (y as f32 + 0.5) / N as f32];
                if !inside(uv, p) {
                    continue;
                }
                let cell = (y * N + x) as usize;
                if owner[cell] != u32::MAX && owner[cell] != ti as u32 {
                    return true;
                }
                owner[cell] = ti as u32;
            }
        }
    }
    false
}

fn inside(uv: &[[f32; 2]; 3], p: [f32; 2]) -> bool {
    let (w0, w1, w2) = bary(uv, p);
    w0 > 0.02 && w1 > 0.02 && w2 > 0.02
}

fn bary(uv: &[[f32; 2]; 3], p: [f32; 2]) -> (f32, f32, f32) {
    let v0 = [uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]];
    let v1 = [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]];
    let v2 = [p[0] - uv[0][0], p[1] - uv[0][1]];
    let den = v0[0] * v1[1] - v1[0] * v0[1];
    if den.abs() < 1e-12 {
        return (0.0, 0.0, 0.0);
    }
    let w1 = (v2[0] * v1[1] - v1[0] * v2[1]) / den;
    let w2 = (v0[0] * v2[1] - v2[0] * v0[1]) / den;
    (1.0 - w1 - w2, w1, w2)
}

fn tri_area(uv: [[f32; 2]; 3]) -> f32 {
    let ux = uv[1][0] - uv[0][0];
    let uy = uv[1][1] - uv[0][1];
    let vx = uv[2][0] - uv[0][0];
    let vy = uv[2][1] - uv[0][1];
    (ux * vy - uy * vx).abs() * 0.5
}

fn pack(charts: &mut [Chart]) {
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by(|&a, &b| {
        charts[b]
            .height
            .total_cmp(&charts[a].height)
            .then(charts[b].width.total_cmp(&charts[a].width))
            .then(a.cmp(&b))
    });
    let atlas = charts
        .iter()
        .map(|c| c.width.max(c.height))
        .fold(0.0f32, f32::max)
        .max(1e-4);
    let mut x = 0.0f32;
    let mut y = 0.0f32;
    let mut shelf = 0.0f32;
    for id in order {
        let chart = &mut charts[id];
        if x > 0.0 && x + chart.width > atlas {
            y += shelf;
            x = 0.0;
            shelf = 0.0;
        }
        chart.place = [x, y];
        x += chart.width;
        shelf = shelf.max(chart.height);
    }
    let span = atlas.max(y + shelf).max(1e-4);
    for chart in charts.iter_mut() {
        let sx = chart.width / span;
        let sy = chart.height / span;
        let ox = chart.place[0] / span;
        let oy = chart.place[1] / span;
        for uv in &mut chart.corners {
            for corner in uv.iter_mut() {
                corner[0] = ox + corner[0] * sx;
                corner[1] = oy + corner[1] * sy;
            }
        }
    }
}

fn sew(asset: &GameAsset, charts: &[Chart]) -> Uv2 {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut uv2 = Vec::new();
    let mut indices = vec![0u32; asset.indices.len()];
    let mut map: HashMap<(u32, u32), u32> = HashMap::new();
    let has_n = asset.normals.len() == asset.positions.len();
    let has_uv = asset.uvs.len() == asset.positions.len();
    for (ci, chart) in charts.iter().enumerate() {
        for (ti, &tri) in chart.tris.iter().enumerate() {
            let src = &asset.indices[tri as usize * 3..tri as usize * 3 + 3];
            for corner in 0..3 {
                let key = (src[corner], ci as u32);
                let id = if let Some(id) = map.get(&key) {
                    *id
                } else {
                    let id = positions.len() as u32;
                    let vi = src[corner] as usize;
                    positions.push(asset.positions.get(vi).copied().unwrap_or([0.0; 3]));
                    normals.push(if has_n {
                        asset.normals[vi]
                    } else {
                        [0.0, 1.0, 0.0]
                    });
                    uvs.push(if has_uv { asset.uvs[vi] } else { [0.0, 0.0] });
                    uv2.push(chart.corners[ti][corner]);
                    map.insert(key, id);
                    id
                };
                indices[tri as usize * 3 + corner] = id;
            }
        }
    }
    Uv2 {
        quality: 0.0,
        uv2,
        positions,
        normals,
        uvs,
        indices,
        shipped: false,
    }
}
