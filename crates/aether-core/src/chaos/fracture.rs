//! Author-time fracture: pattern generation, Voronoi cells, per-piece convex hulls, cluster
//! hierarchy and bond graph. The result, [`FractureAsset`], is serialisable and is what the
//! runtime [`super::destruct::Destructible`] consumes.

use super::geom::ConvexPoly;
use super::material::MaterialPreset;
use super::pool::Rng;
use glam::{Mat3, Vec3};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const ASSET_VERSION: u32 = 1;
pub const MAX_LEAVES: usize = 60_000;

/// Fracture pattern. All patterns are deterministic given `FractureParams::seed`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Pattern {
    /// Uniformly random Voronoi sites.
    Uniform { count: usize },
    /// Sites gathered around random cluster centres (dense shards near centres).
    Clustered { clusters: usize, per_cluster: usize, spread: f32 },
    /// Concentric rings of sites around `center` in the plane perpendicular to `axis`
    /// (0=x, 1=y, 2=z), the classic glass shatter.
    Radial { center: [f32; 3], axis: u8, rings: usize, sectors: usize, layers: usize },
    /// Axis-aligned slicing into a grid of box cells.
    Slice { nx: usize, ny: usize, nz: usize, jitter: f32 },
    /// Running-bond brick layout. `size` is the brick size, rows stack along Y.
    Brick { size: [f32; 3] },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnchorRule {
    None,
    /// Leaves touching the bottom (min Y) of the bounds are static anchors.
    Bottom,
    /// Leaves touching any of the bounds faces except the top.
    BottomAndSides,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FractureParams {
    pub half_extents: [f32; 3],
    /// Optional convex source mesh (vertices relative to the asset origin). When `None`
    /// the source is the box `half_extents`.
    pub source_points: Option<Vec<[f32; 3]>>,
    pub pattern: Pattern,
    /// Number of clusters per hierarchy level, coarse to fine (e.g. `[4, 16]`). Empty =
    /// flat (level 0 intact, then leaves).
    pub cluster_levels: Vec<usize>,
    pub material: MaterialPreset,
    pub anchor: AnchorRule,
    pub seed: u64,
}

impl Default for FractureParams {
    fn default() -> Self {
        Self {
            half_extents: [1.0, 1.0, 1.0],
            source_points: None,
            pattern: Pattern::Uniform { count: 16 },
            cluster_levels: Vec::new(),
            material: MaterialPreset::Concrete,
            anchor: AnchorRule::Bottom,
            seed: 1,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeafFace {
    pub idx: Vec<u32>,
    /// Created by a fracture cut: render with the interior material.
    pub interior: bool,
}

/// One leaf piece. Geometry is relative to `center` (the volume centroid).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LeafPiece {
    pub center: [f32; 3],
    /// m^3
    pub volume: f32,
    /// Inertia tensor about the centroid for unit density (row-major 3x3).
    pub inertia_unit: [f32; 9],
    /// Axis-aligned bounding box of the hull, centre relative to `center`.
    pub aabb_center: [f32; 3],
    pub aabb_half: [f32; 3],
    pub verts: Vec<[f32; 3]>,
    pub faces: Vec<LeafFace>,
    /// Outward face planes `(nx, ny, nz, d)` relative to `center`.
    pub planes: Vec<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct BondDef {
    pub a: u32,
    pub b: u32,
    /// m^2
    pub area: f32,
    /// Face normal pointing from `a` towards `b`.
    pub normal: [f32; 3],
    pub center: [f32; 3],
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FractureAsset {
    pub version: u32,
    pub material: MaterialPreset,
    pub bounds_min: [f32; 3],
    pub bounds_max: [f32; 3],
    pub leaves: Vec<LeafPiece>,
    pub bonds: Vec<BondDef>,
    /// `cluster_of[level][leaf]` = cluster id at hierarchy level `level + 1` (level 0 is the
    /// intact whole; the last entry is the finest cluster level above the leaves).
    pub cluster_of: Vec<Vec<u32>>,
    pub cluster_counts: Vec<u32>,
    pub anchors: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FractureError {
    TooManyLeaves(usize),
    BadParams(String),
    Degenerate,
}

impl std::fmt::Display for FractureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyLeaves(n) => write!(f, "pattern would create {n} pieces (max {MAX_LEAVES})"),
            Self::BadParams(s) => write!(f, "bad fracture params: {s}"),
            Self::Degenerate => write!(f, "fracture produced no valid pieces"),
        }
    }
}

impl std::error::Error for FractureError {}

impl FractureAsset {
    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }

    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    pub fn from_json(s: &str) -> Result<Self, String> {
        let a: Self = serde_json::from_str(s).map_err(|e| e.to_string())?;
        a.validate()?;
        Ok(a)
    }

    /// Structural validation so a hostile or truncated asset cannot index out of range.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != ASSET_VERSION {
            return Err(format!("unsupported asset version {}", self.version));
        }
        let n = self.leaves.len() as u32;
        if n == 0 || n as usize > MAX_LEAVES {
            return Err("leaf count out of range".into());
        }
        for b in &self.bonds {
            if b.a >= n || b.b >= n || b.a == b.b {
                return Err("bond references invalid leaf".into());
            }
        }
        for a in &self.anchors {
            if *a >= n {
                return Err("anchor references invalid leaf".into());
            }
        }
        if self.cluster_counts.len() != self.cluster_of.len() {
            return Err("cluster level count mismatch".into());
        }
        for (l, c) in self.cluster_of.iter().enumerate() {
            if c.len() != n as usize {
                return Err("cluster map length mismatch".into());
            }
            let cnt = self.cluster_counts[l];
            if c.iter().any(|x| *x >= cnt) {
                return Err("cluster id out of range".into());
            }
        }
        for l in &self.leaves {
            let nv = l.verts.len() as u32;
            if l.faces.iter().any(|f| f.idx.iter().any(|i| *i >= nv)) {
                return Err("face index out of range".into());
            }
            if !l.volume.is_finite() || l.volume <= 0.0 {
                return Err("leaf volume invalid".into());
            }
        }
        Ok(())
    }

    /// Stable hash of the asset's topology; replication payloads carry it so a peer can
    /// reject a state list that was authored against a different asset.
    pub fn topology_hash(&self) -> u64 {
        let mut h = super::pool::StateHasher::default();
        h.u32(self.leaves.len() as u32);
        h.u32(self.bonds.len() as u32);
        for b in &self.bonds {
            h.u32(b.a);
            h.u32(b.b);
            h.f32(b.area);
        }
        h.finish()
    }

    /// Author a fracture asset.
    pub fn author(params: &FractureParams) -> Result<Self, FractureError> {
        let he = Vec3::from_array(params.half_extents);
        if !he.is_finite() || he.min_element() <= 1.0e-4 {
            return Err(FractureError::BadParams("half_extents must be positive".into()));
        }
        let mut rng = Rng::new(params.seed);
        let source = match &params.source_points {
            Some(pts) => {
                let v: Vec<Vec3> = pts.iter().map(|p| Vec3::from_array(*p)).collect();
                ConvexPoly::from_points(&v, 96).ok_or_else(|| {
                    FractureError::BadParams(
                        "source_points are not a usable convex set (need 4..=96 points)".into(),
                    )
                })?
            }
            None => ConvexPoly::from_aabb(-he, he),
        };
        let (bmin, bmax) = source.aabb();

        let est = pattern_estimate(&params.pattern, bmin, bmax);
        if est > MAX_LEAVES {
            return Err(FractureError::TooManyLeaves(est));
        }

        let mut cells: Vec<ConvexPoly> = Vec::new();
        let mut voronoi = false;
        match &params.pattern {
            Pattern::Brick { size } => {
                let s = Vec3::from_array(*size);
                if !s.is_finite() || s.min_element() <= 1.0e-3 {
                    return Err(FractureError::BadParams("brick size must be positive".into()));
                }
                for b in brick_boxes(bmin, bmax, s) {
                    cells.push(clip_to_source(&source, b.0, b.1));
                }
            }
            Pattern::Slice { nx, ny, nz, jitter } => {
                for b in slice_boxes(bmin, bmax, [*nx, *ny, *nz], *jitter, &mut rng) {
                    cells.push(clip_to_source(&source, b.0, b.1));
                }
            }
            other => {
                let sites = generate_sites(other, &source, bmin, bmax, &mut rng);
                if sites.len() < 2 {
                    return Err(FractureError::BadParams("pattern produced fewer than 2 sites".into()));
                }
                cells = voronoi_cells(&source, &sites);
                voronoi = true;
            }
        }

        // Drop empty / degenerate cells, remap neighbour tags.
        let mut remap: Vec<i32> = vec![-1; cells.len()];
        let mut kept: Vec<ConvexPoly> = Vec::new();
        for (i, c) in cells.into_iter().enumerate() {
            if c.faces.len() >= 4 && c.mass_props().volume > 1.0e-9 {
                remap[i] = kept.len() as i32;
                kept.push(c);
            }
        }
        if kept.is_empty() {
            return Err(FractureError::Degenerate);
        }
        if kept.len() > MAX_LEAVES {
            return Err(FractureError::TooManyLeaves(kept.len()));
        }

        let mut leaves = Vec::with_capacity(kept.len());
        let mut centers = Vec::with_capacity(kept.len());
        for poly in &kept {
            let mp = poly.mass_props();
            let verts_w = poly.unique_vertices();
            let mut faces = Vec::with_capacity(poly.faces.len());
            for f in &poly.faces {
                let idx: Vec<u32> = f
                    .verts
                    .iter()
                    .map(|v| {
                        verts_w
                            .iter()
                            .position(|q| q.distance_squared(*v) < 1.0e-8)
                            .unwrap_or(0) as u32
                    })
                    .collect();
                faces.push(LeafFace { idx, interior: f.interior });
            }
            let c = mp.centroid;
            let verts: Vec<[f32; 3]> = verts_w.iter().map(|v| (*v - c).to_array()).collect();
            let planes: Vec<[f32; 4]> = poly
                .planes()
                .into_iter()
                .map(|(n, d)| [n.x, n.y, n.z, d - n.dot(c)])
                .collect();
            let (mn, mx) = poly.aabb();
            let i = mp.inertia;
            leaves.push(LeafPiece {
                center: c.to_array(),
                volume: mp.volume,
                inertia_unit: [
                    i.x_axis.x, i.y_axis.x, i.z_axis.x, i.x_axis.y, i.y_axis.y, i.z_axis.y,
                    i.x_axis.z, i.y_axis.z, i.z_axis.z,
                ],
                aabb_center: (((mn + mx) * 0.5) - c).to_array(),
                aabb_half: ((mx - mn) * 0.5).to_array(),
                verts,
                faces,
                planes,
            });
            centers.push(c);
        }

        let bonds = if voronoi {
            bonds_from_cuts(&kept, &remap)
        } else {
            bonds_from_touching(&kept)
        };

        let tol = 1.0e-3 * (bmax - bmin).max_element().max(1.0);
        let mut anchors = Vec::new();
        for (i, poly) in kept.iter().enumerate() {
            let (mn, mx) = poly.aabb();
            let bottom = mn.y <= bmin.y + tol;
            let side = mn.x <= bmin.x + tol
                || mx.x >= bmax.x - tol
                || mn.z <= bmin.z + tol
                || mx.z >= bmax.z - tol;
            let anchored = match params.anchor {
                AnchorRule::None => false,
                AnchorRule::Bottom => bottom,
                AnchorRule::BottomAndSides => bottom || side,
            };
            if anchored {
                anchors.push(i as u32);
            }
        }

        let (cluster_of, cluster_counts) = build_hierarchy(&centers, &params.cluster_levels, &mut rng);

        let asset = FractureAsset {
            version: ASSET_VERSION,
            material: params.material,
            bounds_min: bmin.to_array(),
            bounds_max: bmax.to_array(),
            leaves,
            bonds,
            cluster_of,
            cluster_counts,
            anchors,
        };
        asset.validate().map_err(FractureError::BadParams)?;
        Ok(asset)
    }

    /// Cheap runtime fracture for small props: up to 64 Voronoi pieces of a box, flat
    /// hierarchy, no anchors (the prop is free to fall when its bonds go).
    pub fn quick_box(
        half_extents: [f32; 3],
        pieces: usize,
        seed: u64,
        material: MaterialPreset,
    ) -> Result<Self, FractureError> {
        Self::author(&FractureParams {
            half_extents,
            source_points: None,
            pattern: Pattern::Uniform { count: pieces.clamp(2, 64) },
            cluster_levels: Vec::new(),
            material,
            anchor: AnchorRule::None,
            seed,
        })
    }
}

fn pattern_estimate(p: &Pattern, bmin: Vec3, bmax: Vec3) -> usize {
    match p {
        Pattern::Uniform { count } => *count,
        Pattern::Clustered { clusters, per_cluster, .. } => clusters.saturating_mul(*per_cluster),
        Pattern::Radial { rings, sectors, layers, .. } => rings
            .saturating_mul(*sectors)
            .saturating_mul((*layers).max(1))
            .saturating_add(1),
        Pattern::Slice { nx, ny, nz, .. } => nx.saturating_mul(*ny).saturating_mul(*nz),
        Pattern::Brick { size } => {
            let e = bmax - bmin;
            let n = |a: f32, s: f32| ((a / s.max(1.0e-3)).ceil() as usize).saturating_add(1);
            n(e.x, size[0])
                .saturating_mul(n(e.y, size[1]))
                .saturating_mul(n(e.z, size[2]))
        }
    }
}

fn clip_to_source(source: &ConvexPoly, mn: Vec3, mx: Vec3) -> ConvexPoly {
    if source.faces.len() == 6 {
        let (smn, smx) = source.aabb();
        let a = mn.max(smn);
        let b = mx.min(smx);
        if (b - a).min_element() > 1.0e-6 {
            return ConvexPoly::from_aabb(a, b);
        }
        return ConvexPoly::default();
    }
    let mut p = ConvexPoly::from_aabb(mn, mx);
    for (n, d) in source.planes() {
        if !p.clip(n, d, false, -1) {
            return ConvexPoly::default();
        }
    }
    p
}

fn brick_boxes(bmin: Vec3, bmax: Vec3, s: Vec3) -> Vec<(Vec3, Vec3)> {
    let mut out = Vec::new();
    let ext = bmax - bmin;
    let rows = (ext.y / s.y).ceil().max(1.0) as usize;
    let layers = (ext.z / s.z).ceil().max(1.0) as usize;
    for r in 0..rows {
        let y0 = bmin.y + r as f32 * s.y;
        let y1 = (y0 + s.y).min(bmax.y);
        if y1 - y0 < 1.0e-4 {
            continue;
        }
        let off = if r % 2 == 1 { s.x * 0.5 } else { 0.0 };
        let mut x = bmin.x - off;
        while x < bmax.x - 1.0e-4 {
            let x0 = x.max(bmin.x);
            let x1 = (x + s.x).min(bmax.x);
            if x1 - x0 > 1.0e-4 {
                for l in 0..layers {
                    let z0 = bmin.z + l as f32 * s.z;
                    let z1 = (z0 + s.z).min(bmax.z);
                    if z1 - z0 > 1.0e-4 {
                        out.push((Vec3::new(x0, y0, z0), Vec3::new(x1, y1, z1)));
                    }
                }
            }
            x += s.x;
        }
    }
    out
}

fn slice_boxes(
    bmin: Vec3,
    bmax: Vec3,
    n: [usize; 3],
    jitter: f32,
    rng: &mut Rng,
) -> Vec<(Vec3, Vec3)> {
    let mut cuts: [Vec<f32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for a in 0..3 {
        let cnt = n[a].max(1);
        let lo = bmin[a];
        let hi = bmax[a];
        cuts[a].push(lo);
        for i in 1..cnt {
            let t = i as f32 / cnt as f32;
            let j = (rng.next_f32() - 0.5) * jitter.clamp(0.0, 0.9) / cnt as f32;
            cuts[a].push(lo + (hi - lo) * (t + j));
        }
        cuts[a].push(hi);
    }
    let mut out = Vec::new();
    for ix in 0..cuts[0].len() - 1 {
        for iy in 0..cuts[1].len() - 1 {
            for iz in 0..cuts[2].len() - 1 {
                out.push((
                    Vec3::new(cuts[0][ix], cuts[1][iy], cuts[2][iz]),
                    Vec3::new(cuts[0][ix + 1], cuts[1][iy + 1], cuts[2][iz + 1]),
                ));
            }
        }
    }
    out
}

fn generate_sites(p: &Pattern, source: &ConvexPoly, bmin: Vec3, bmax: Vec3, rng: &mut Rng) -> Vec<Vec3> {
    let planes = source.planes();
    let ok = |q: Vec3| planes.iter().all(|(n, d)| n.dot(q) <= *d - 1.0e-4);
    let rand_in = |rng: &mut Rng| -> Vec3 {
        for _ in 0..64 {
            let q = Vec3::new(
                rng.range(bmin.x, bmax.x),
                rng.range(bmin.y, bmax.y),
                rng.range(bmin.z, bmax.z),
            );
            if ok(q) {
                return q;
            }
        }
        (bmin + bmax) * 0.5
    };
    let mut sites: Vec<Vec3> = Vec::new();
    match p {
        Pattern::Uniform { count } => {
            for _ in 0..*count {
                sites.push(rand_in(rng));
            }
        }
        Pattern::Clustered { clusters, per_cluster, spread } => {
            for _ in 0..*clusters {
                let c = rand_in(rng);
                for _ in 0..*per_cluster {
                    let off = Vec3::new(rng.gauss(), rng.gauss(), rng.gauss()) * *spread;
                    let q = c + off;
                    sites.push(if ok(q) { q } else { c + off * 0.1 });
                }
            }
        }
        Pattern::Radial { center, axis, rings, sectors, layers } => {
            let c = Vec3::from_array(*center);
            let ax = (*axis as usize).min(2);
            let (u, v) = match ax {
                0 => (Vec3::Y, Vec3::Z),
                1 => (Vec3::Z, Vec3::X),
                _ => (Vec3::X, Vec3::Y),
            };
            let axis_v = u.cross(v);
            let extent = (bmax - bmin).max_element() * 0.5;
            let layers = (*layers).max(1);
            sites.push(c);
            for l in 0..layers {
                let h = if layers == 1 {
                    0.0
                } else {
                    ((l as f32 + 0.5) / layers as f32 - 0.5) * (bmax - bmin)[ax]
                };
                for r in 1..=*rings {
                    let rad = extent * (r as f32 / *rings as f32).powf(1.4);
                    let n = ((*sectors as f32) * (r as f32 / *rings as f32).max(0.3)).ceil() as usize;
                    let n = n.max(3);
                    let phase = rng.next_f32() * std::f32::consts::TAU;
                    for s in 0..n {
                        let a = phase + std::f32::consts::TAU * s as f32 / n as f32;
                        let jr = 1.0 + (rng.next_f32() - 0.5) * 0.25;
                        let q = c + (u * a.cos() + v * a.sin()) * rad * jr + axis_v * h;
                        if ok(q) {
                            sites.push(q);
                        }
                    }
                }
            }
        }
        _ => {}
    }
    let mut out: Vec<Vec3> = Vec::with_capacity(sites.len());
    'outer: for s in sites {
        for o in &out {
            if o.distance_squared(s) < 1.0e-8 {
                continue 'outer;
            }
        }
        out.push(s);
    }
    out
}

/// Voronoi cells of `sites` clipped to `source`; cell `i` belongs to `sites[i]` (empty when
/// the cell degenerates). Cut faces carry the neighbour site index.
fn voronoi_cells(source: &ConvexPoly, sites: &[Vec3]) -> Vec<ConvexPoly> {
    let (bmin, bmax) = source.aabb();
    let ext = (bmax - bmin).max(Vec3::splat(1.0e-3));
    let n = sites.len();
    let cs = ((ext.x * ext.y * ext.z) / n as f32)
        .cbrt()
        .max(ext.max_element() / 64.0)
        .max(1.0e-3);
    let dims = [
        ((ext.x / cs).ceil() as i32).max(1),
        ((ext.y / cs).ceil() as i32).max(1),
        ((ext.z / cs).ceil() as i32).max(1),
    ];
    let cell_of = |p: Vec3| -> [i32; 3] {
        let q = (p - bmin) / cs;
        [
            (q.x as i32).clamp(0, dims[0] - 1),
            (q.y as i32).clamp(0, dims[1] - 1),
            (q.z as i32).clamp(0, dims[2] - 1),
        ]
    };
    let flat = |c: [i32; 3]| (c[0] + dims[0] * (c[1] + dims[1] * c[2])) as usize;
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (dims[0] * dims[1] * dims[2]) as usize];
    for (i, s) in sites.iter().enumerate() {
        grid[flat(cell_of(*s))].push(i as u32);
    }
    let max_ring = dims[0].max(dims[1]).max(dims[2]);
    let mut cells = Vec::with_capacity(n);
    for (i, &si) in sites.iter().enumerate() {
        let mut poly = source.clone();
        let c0 = cell_of(si);
        let mut radius = poly.max_distance_from(si);
        let mut alive = true;
        'rings: for ring in 0..=max_ring {
            if ring >= 1 && (ring - 1) as f32 * cs > 2.0 * radius {
                break;
            }
            for dz in -ring..=ring {
                for dy in -ring..=ring {
                    for dx in -ring..=ring {
                        if dx.abs().max(dy.abs()).max(dz.abs()) != ring {
                            continue;
                        }
                        let c = [c0[0] + dx, c0[1] + dy, c0[2] + dz];
                        if c[0] < 0
                            || c[1] < 0
                            || c[2] < 0
                            || c[0] >= dims[0]
                            || c[1] >= dims[1]
                            || c[2] >= dims[2]
                        {
                            continue;
                        }
                        for &j in &grid[flat(c)] {
                            if j as usize == i {
                                continue;
                            }
                            let sj = sites[j as usize];
                            let dist = si.distance(sj);
                            if dist * 0.5 > radius {
                                continue;
                            }
                            let nrm = (sj - si) / dist;
                            let d = nrm.dot((si + sj) * 0.5);
                            if !poly.clip(nrm, d, true, j as i32) {
                                alive = false;
                                break 'rings;
                            }
                        }
                    }
                }
            }
            radius = poly.max_distance_from(si);
        }
        cells.push(if alive { poly } else { ConvexPoly::default() });
    }
    cells
}

fn bonds_from_cuts(kept: &[ConvexPoly], remap: &[i32]) -> Vec<BondDef> {
    let mut acc: BTreeMap<(u32, u32), (f32, Vec3, Vec3)> = BTreeMap::new();
    for (i, poly) in kept.iter().enumerate() {
        for f in &poly.faces {
            if f.neighbor < 0 || !f.interior {
                continue;
            }
            let j = remap.get(f.neighbor as usize).copied().unwrap_or(-1);
            if j < 0 || j as usize == i {
                continue;
            }
            let (n, area) = f.normal_and_area();
            if area < 1.0e-8 {
                continue;
            }
            let (a, b) = if (i as i32) < j { (i as u32, j as u32) } else { (j as u32, i as u32) };
            let normal = if (i as i32) < j { n } else { -n };
            let e = acc.entry((a, b)).or_insert((area, normal, f.centroid()));
            if area < e.0 {
                *e = (area, normal, f.centroid());
            }
        }
    }
    acc.into_iter()
        .map(|((a, b), (area, n, c))| BondDef {
            a,
            b,
            area,
            normal: n.to_array(),
            center: c.to_array(),
        })
        .collect()
}

fn bonds_from_touching(kept: &[ConvexPoly]) -> Vec<BondDef> {
    let boxes: Vec<(Vec3, Vec3)> = kept.iter().map(|p| p.aabb()).collect();
    let n = boxes.len();
    let mut gmin = Vec3::splat(f32::MAX);
    let mut gmax = Vec3::splat(f32::MIN);
    let mut mean = Vec3::ZERO;
    for (a, b) in &boxes {
        gmin = gmin.min(*a);
        gmax = gmax.max(*b);
        mean += *b - *a;
    }
    mean /= n as f32;
    let cs = (mean.max_element() * 1.5).max(1.0e-3);
    let ext = (gmax - gmin).max(Vec3::splat(1.0e-3));
    let dims = [
        ((ext.x / cs).ceil() as i32).max(1),
        ((ext.y / cs).ceil() as i32).max(1),
        ((ext.z / cs).ceil() as i32).max(1),
    ];
    let idx = |c: [i32; 3]| (c[0] + dims[0] * (c[1] + dims[1] * c[2])) as usize;
    let cl = |v: f32, a: usize| (((v - gmin[a]) / cs) as i32).clamp(0, dims[a] - 1);
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); (dims[0] * dims[1] * dims[2]) as usize];
    for (i, (a, b)) in boxes.iter().enumerate() {
        for z in cl(a.z, 2)..=cl(b.z, 2) {
            for y in cl(a.y, 1)..=cl(b.y, 1) {
                for x in cl(a.x, 0)..=cl(b.x, 0) {
                    grid[idx([x, y, z])].push(i as u32);
                }
            }
        }
    }
    let eps = 1.0e-4 * mean.max_element().max(1.0e-3) + 1.0e-6;
    let mut bonds = Vec::new();
    let mut cand: Vec<u32> = Vec::new();
    for i in 0..n {
        cand.clear();
        let (a, b) = boxes[i];
        for z in cl(a.z, 2)..=cl(b.z, 2) {
            for y in cl(a.y, 1)..=cl(b.y, 1) {
                for x in cl(a.x, 0)..=cl(b.x, 0) {
                    for &j in &grid[idx([x, y, z])] {
                        if j as usize > i {
                            cand.push(j);
                        }
                    }
                }
            }
        }
        cand.sort_unstable();
        cand.dedup();
        for &j in &cand {
            let (c, d) = boxes[j as usize];
            for ax in 0..3 {
                let o1 = (ax + 1) % 3;
                let o2 = (ax + 2) % 3;
                let ov1 = b[o1].min(d[o1]) - a[o1].max(c[o1]);
                let ov2 = b[o2].min(d[o2]) - a[o2].max(c[o2]);
                if ov1 <= eps || ov2 <= eps {
                    continue;
                }
                let sign = if (b[ax] - c[ax]).abs() < eps {
                    1.0
                } else if (d[ax] - a[ax]).abs() < eps {
                    -1.0
                } else {
                    continue;
                };
                let mut n = Vec3::ZERO;
                n[ax] = sign;
                let mut ctr = Vec3::ZERO;
                ctr[ax] = if sign > 0.0 { b[ax] } else { a[ax] };
                ctr[o1] = (a[o1].max(c[o1]) + b[o1].min(d[o1])) * 0.5;
                ctr[o2] = (a[o2].max(c[o2]) + b[o2].min(d[o2])) * 0.5;
                bonds.push(BondDef {
                    a: i as u32,
                    b: j,
                    area: ov1 * ov2,
                    normal: n.to_array(),
                    center: ctr.to_array(),
                });
                break;
            }
        }
    }
    bonds
}

fn build_hierarchy(centers: &[Vec3], levels: &[usize], rng: &mut Rng) -> (Vec<Vec<u32>>, Vec<u32>) {
    let n = centers.len();
    let mut cluster_of: Vec<Vec<u32>> = Vec::new();
    let mut counts: Vec<u32> = Vec::new();
    let mut prev: Vec<u32> = vec![0; n];
    let mut prev_count = 1usize;
    for &want in levels {
        if want >= n {
            break;
        }
        if want <= prev_count {
            continue;
        }
        let mut cur = vec![0u32; n];
        let mut next_id = 0u32;
        for parent in 0..prev_count as u32 {
            let members: Vec<usize> = (0..n).filter(|&i| prev[i] == parent).collect();
            if members.is_empty() {
                continue;
            }
            let m = ((want as f32 / prev_count as f32).round() as usize).clamp(1, members.len());
            let start = members[(rng.next_u64() % members.len() as u64) as usize];
            let mut seeds = vec![start];
            while seeds.len() < m {
                let mut best = members[0];
                let mut best_d = -1.0f32;
                for &i in &members {
                    let d = seeds
                        .iter()
                        .map(|&s| centers[s].distance_squared(centers[i]))
                        .fold(f32::MAX, f32::min);
                    if d > best_d {
                        best_d = d;
                        best = i;
                    }
                }
                seeds.push(best);
            }
            let mut cen: Vec<Vec3> = seeds.iter().map(|&s| centers[s]).collect();
            let mut assign = vec![0usize; members.len()];
            for _ in 0..2 {
                for (mi, &i) in members.iter().enumerate() {
                    let mut bi = 0;
                    let mut bd = f32::MAX;
                    for (k, c) in cen.iter().enumerate() {
                        let d = c.distance_squared(centers[i]);
                        if d < bd {
                            bd = d;
                            bi = k;
                        }
                    }
                    assign[mi] = bi;
                }
                let mut sum = vec![Vec3::ZERO; m];
                let mut cnt = vec![0.0f32; m];
                for (mi, &i) in members.iter().enumerate() {
                    sum[assign[mi]] += centers[i];
                    cnt[assign[mi]] += 1.0;
                }
                for k in 0..m {
                    if cnt[k] > 0.0 {
                        cen[k] = sum[k] / cnt[k];
                    }
                }
            }
            let mut id_of = vec![u32::MAX; m];
            for (mi, &i) in members.iter().enumerate() {
                let k = assign[mi];
                if id_of[k] == u32::MAX {
                    id_of[k] = next_id;
                    next_id += 1;
                }
                cur[i] = id_of[k];
            }
        }
        prev_count = next_id as usize;
        counts.push(next_id);
        cluster_of.push(cur.clone());
        prev = cur;
    }
    (cluster_of, counts)
}

/// Unit-density inertia of a leaf as a `Mat3`.
pub fn leaf_inertia_unit(l: &LeafPiece) -> Mat3 {
    let i = &l.inertia_unit;
    Mat3::from_cols(
        Vec3::new(i[0], i[3], i[6]),
        Vec3::new(i[1], i[4], i[7]),
        Vec3::new(i[2], i[5], i[8]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total_volume(a: &FractureAsset) -> f32 {
        a.leaves.iter().map(|l| l.volume).sum()
    }

    #[test]
    fn voronoi_partitions_the_box_volume() {
        let a = FractureAsset::author(&FractureParams {
            half_extents: [1.0, 0.5, 0.25],
            pattern: Pattern::Uniform { count: 40 },
            seed: 3,
            ..Default::default()
        })
        .unwrap();
        let vol = 2.0 * 1.0 * 0.5;
        assert!(
            (total_volume(&a) - vol).abs() / vol < 0.01,
            "volume {} vs {vol}",
            total_volume(&a)
        );
        assert!(a.leaves.len() >= 35);
        assert!(!a.bonds.is_empty());
        assert!(a.leaves.iter().all(|l| l.faces.iter().any(|f| f.interior)));
    }

    #[test]
    fn all_patterns_author_and_roundtrip() {
        let pats = vec![
            Pattern::Uniform { count: 20 },
            Pattern::Clustered { clusters: 4, per_cluster: 6, spread: 0.2 },
            Pattern::Radial { center: [0.0, 0.0, 0.0], axis: 2, rings: 4, sectors: 8, layers: 1 },
            Pattern::Slice { nx: 3, ny: 3, nz: 2, jitter: 0.3 },
            Pattern::Brick { size: [0.5, 0.25, 0.25] },
        ];
        for p in pats {
            let a = FractureAsset::author(&FractureParams {
                half_extents: [1.0, 1.0, 0.25],
                pattern: p.clone(),
                cluster_levels: vec![2, 6],
                seed: 5,
                ..Default::default()
            })
            .unwrap_or_else(|e| panic!("{p:?}: {e}"));
            let vol = 2.0 * 2.0 * 0.5;
            assert!((total_volume(&a) - vol).abs() / vol < 0.02, "{p:?}");
            let json = a.to_json().unwrap();
            let b = FractureAsset::from_json(&json).unwrap();
            assert_eq!(a.topology_hash(), b.topology_hash());
        }
    }

    #[test]
    fn hierarchy_is_nested() {
        let a = FractureAsset::author(&FractureParams {
            half_extents: [2.0, 1.0, 0.2],
            pattern: Pattern::Brick { size: [0.4, 0.2, 0.4] },
            cluster_levels: vec![3, 12],
            ..Default::default()
        })
        .unwrap();
        assert_eq!(a.cluster_of.len(), 2);
        let mut parent_of = std::collections::HashMap::new();
        for i in 0..a.leaves.len() {
            let p = parent_of.entry(a.cluster_of[1][i]).or_insert(a.cluster_of[0][i]);
            assert_eq!(*p, a.cluster_of[0][i], "fine cluster spans two coarse clusters");
        }
    }

    #[test]
    fn brick_wall_bonds_and_anchors() {
        let a = FractureAsset::author(&FractureParams {
            half_extents: [1.0, 0.5, 0.1],
            pattern: Pattern::Brick { size: [0.5, 0.25, 0.2] },
            ..Default::default()
        })
        .unwrap();
        assert!(!a.anchors.is_empty());
        assert!(a.anchors.len() < a.leaves.len());
        let mut deg = vec![0; a.leaves.len()];
        for b in &a.bonds {
            deg[b.a as usize] += 1;
            deg[b.b as usize] += 1;
        }
        assert!(deg.iter().copied().max().unwrap() >= 5);
    }

    #[test]
    fn bad_input_rejected() {
        assert!(FractureAsset::author(&FractureParams {
            half_extents: [0.0, 1.0, 1.0],
            ..Default::default()
        })
        .is_err());
        let r = FractureAsset::author(&FractureParams {
            pattern: Pattern::Uniform { count: 10_000_000 },
            ..Default::default()
        });
        assert!(matches!(r, Err(FractureError::TooManyLeaves(_))));
        assert!(FractureAsset::from_json("{\"version\":1}").is_err());
    }

    #[test]
    fn convex_source_points() {
        let pts: Vec<[f32; 3]> = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let a = FractureAsset::author(&FractureParams {
            source_points: Some(pts),
            pattern: Pattern::Uniform { count: 6 },
            ..Default::default()
        })
        .unwrap();
        assert!((total_volume(&a) - 1.0 / 6.0).abs() < 0.01);
    }
}
