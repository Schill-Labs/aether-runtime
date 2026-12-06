//! 16-bit tiled heightfield storage, bilinear/bicubic sampling, normals, slope, and curvature.
//!
//! Tiles store `u16` height samples (`0..=65535` mapped linearly to `[min_height_m, max_height_m]`)
//! at resolution `2^k + 1` per axis so adjacent tiles share boundary vertices cleanly and align
//! directly with quadtree LOD subdivisions.

use crate::noise::ProceduralTerrainConfig;
use aether_diag::{codes, Diagnostic, Report};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Maximum supported height samples per tile axis (`2^10 + 1`).
pub const MAX_TILE_RESOLUTION: u32 = 1025;
/// Minimum supported height samples per tile axis (`2^2 + 1`).
pub const MIN_TILE_RESOLUTION: u32 = 5;

/// Heightfield interpolation mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SampleMode {
    /// Piecewise-linear 2x2 interpolation (fast, exact at vertices).
    #[default]
    Bilinear,
    /// Separable 4x4 Catmull-Rom cubic interpolation (C1-smooth, exact at vertices).
    Bicubic,
}

/// Integer tile coordinate `(x, z)` in tile-grid space.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct TileCoord {
    /// Tile index along world +X.
    pub x: i32,
    /// Tile index along world +Z.
    pub z: i32,
}

impl TileCoord {
    /// Construct a tile coordinate.
    #[inline]
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }
}

/// Shared spatial specification for a [`TiledHeightmap`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainSpec {
    /// Samples per tile edge (`2^k + 1`, e.g. `17`, `33`, `65`, `129`, `257`).
    pub tile_resolution: u32,
    /// Physical size of one tile along X and Z in meters.
    pub tile_size_m: f32,
    /// Elevation in meters represented by `u16::MIN` (`0`).
    pub min_height_m: f32,
    /// Elevation in meters represented by `u16::MAX` (`65535`).
    pub max_height_m: f32,
    /// World-space `[x, z]` origin of tile `(0, 0)`'s minimum corner.
    #[serde(default)]
    pub world_origin_xz: [f64; 2],
}

impl Default for TerrainSpec {
    fn default() -> Self {
        Self {
            tile_resolution: 65,
            tile_size_m: 256.0,
            min_height_m: 0.0,
            max_height_m: 512.0,
            world_origin_xz: [0.0, 0.0],
        }
    }
}

impl TerrainSpec {
    /// Validate specification invariants and return an `aether-diag` [`Report`].
    pub fn validate(&self) -> Report {
        let mut diags = Vec::new();
        if self.tile_resolution < MIN_TILE_RESOLUTION
            || self.tile_resolution > MAX_TILE_RESOLUTION
            || !(self.tile_resolution - 1).is_power_of_two()
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!(
                        "tile_resolution must be 2^k + 1 in {MIN_TILE_RESOLUTION}..={MAX_TILE_RESOLUTION} (got {})",
                        self.tile_resolution
                    ),
                )
                .with_span("spec.tile_resolution"),
            );
        }
        if !self.tile_size_m.is_finite() || self.tile_size_m <= 0.0 || self.tile_size_m > 32_768.0 {
            diags.push(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_RANGE,
                    format!(
                        "tile_size_m must be finite and in (0, 32768] (got {})",
                        self.tile_size_m
                    ),
                )
                .with_span("spec.tile_size_m"),
            );
        }
        if !self.min_height_m.is_finite()
            || !self.max_height_m.is_finite()
            || self.max_height_m <= self.min_height_m
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_RANGE,
                    format!(
                        "height range must be finite with min_height_m < max_height_m (got {}..{})",
                        self.min_height_m, self.max_height_m
                    ),
                )
                .with_span("spec.height_range"),
            );
        }
        if !self.world_origin_xz[0].is_finite() || !self.world_origin_xz[1].is_finite() {
            diags.push(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_RANGE,
                    "world_origin_xz must contain finite coordinates",
                )
                .with_span("spec.world_origin_xz"),
            );
        }
        Report::from_diagnostics(diags)
    }

    /// Number of quads (intervals) per tile axis (`tile_resolution - 1`).
    #[inline]
    pub const fn quads_per_tile(&self) -> u32 {
        self.tile_resolution.saturating_sub(1)
    }

    /// World-space spacing in meters between adjacent height samples.
    #[inline]
    pub fn cell_size_m(&self) -> f32 {
        self.tile_size_m / self.quads_per_tile().max(1) as f32
    }

    /// Vertical height range in meters (`max_height_m - min_height_m`).
    #[inline]
    pub fn height_span_m(&self) -> f32 {
        self.max_height_m - self.min_height_m
    }

    /// Convert a quantized 16-bit sample into elevation in meters.
    #[inline]
    pub fn u16_to_height(&self, raw: u16) -> f32 {
        self.min_height_m + (f32::from(raw) / 65535.0) * self.height_span_m()
    }

    /// Quantize an elevation in meters into a clamped 16-bit sample.
    #[inline]
    pub fn height_to_u16(&self, height_m: f32) -> u16 {
        let span = self.height_span_m();
        if span <= 0.0 || !height_m.is_finite() {
            return 0;
        }
        let norm = ((height_m - self.min_height_m) / span).clamp(0.0, 1.0);
        (norm * 65535.0).round() as u16
    }

    /// World-space minimum `[x, z]` corner of `tile`.
    #[inline]
    pub fn tile_origin_xz(&self, tile: TileCoord) -> [f64; 2] {
        [
            self.world_origin_xz[0] + f64::from(tile.x) * f64::from(self.tile_size_m),
            self.world_origin_xz[1] + f64::from(tile.z) * f64::from(self.tile_size_m),
        ]
    }

    /// World-space `[x, z]` coordinates of sample `(ix, iz)` inside `tile`.
    #[inline]
    pub fn sample_world_xz(&self, tile: TileCoord, ix: u32, iz: u32) -> [f64; 2] {
        let origin = self.tile_origin_xz(tile);
        let cell = f64::from(self.cell_size_m());
        [
            origin[0] + f64::from(ix) * cell,
            origin[1] + f64::from(iz) * cell,
        ]
    }

    /// Tile coordinate containing world `(x, z)`.
    #[inline]
    pub fn tile_for_world(&self, x: f64, z: f64) -> TileCoord {
        let ts = f64::from(self.tile_size_m);
        TileCoord {
            x: ((x - self.world_origin_xz[0]) / ts).floor() as i32,
            z: ((z - self.world_origin_xz[1]) / ts).floor() as i32,
        }
    }
}

/// One 16-bit heightfield tile (`resolution * resolution` samples, row-major in Z then X).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeightTile {
    /// Grid coordinate of this tile.
    pub coord: TileCoord,
    /// Samples per edge (`2^k + 1`).
    pub resolution: u32,
    /// Quantized 16-bit heights (`iz * resolution + ix`).
    pub heights: Vec<u16>,
    /// Minimum quantized sample in this tile (cached for fast AABB/LOD culling).
    pub min_u16: u16,
    /// Maximum quantized sample in this tile (cached for fast AABB/LOD culling).
    pub max_u16: u16,
}

impl HeightTile {
    /// Construct a flat tile initialized to `fill_u16`.
    pub fn new_flat(coord: TileCoord, resolution: u32, fill_u16: u16) -> Self {
        let count = (resolution as usize) * (resolution as usize);
        Self {
            coord,
            resolution,
            heights: vec![fill_u16; count],
            min_u16: fill_u16,
            max_u16: fill_u16,
        }
    }

    /// Construct a tile from an existing `u16` buffer and compute min/max bounds.
    pub fn from_u16(coord: TileCoord, resolution: u32, heights: Vec<u16>) -> Result<Self, Report> {
        let expected = (resolution as usize).saturating_mul(resolution as usize);
        if heights.len() != expected {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!(
                        "tile ({}, {}) sample count {} does not match {}x{} ({expected})",
                        coord.x,
                        coord.z,
                        heights.len(),
                        resolution,
                        resolution
                    ),
                )
                .with_span("tile.heights"),
            ));
        }
        let mut tile = Self {
            coord,
            resolution,
            heights,
            min_u16: u16::MAX,
            max_u16: u16::MIN,
        };
        tile.recompute_bounds();
        Ok(tile)
    }

    /// Linear sample index for local coordinates `(ix, iz)`.
    #[inline]
    pub fn idx(&self, ix: u32, iz: u32) -> usize {
        (iz as usize) * (self.resolution as usize) + (ix as usize)
    }

    /// Read quantized height at `(ix, iz)` (clamped to tile bounds).
    #[inline]
    pub fn get_u16(&self, ix: u32, iz: u32) -> u16 {
        let cx = ix.min(self.resolution - 1);
        let cz = iz.min(self.resolution - 1);
        self.heights[self.idx(cx, cz)]
    }

    /// Write quantized height at `(ix, iz)` and expand cached bounds.
    #[inline]
    pub fn set_u16(&mut self, ix: u32, iz: u32, val: u16) {
        if ix < self.resolution && iz < self.resolution {
            let i = self.idx(ix, iz);
            self.heights[i] = val;
            self.min_u16 = self.min_u16.min(val);
            self.max_u16 = self.max_u16.max(val);
        }
    }

    /// Recompute exact `min_u16` and `max_u16` bounds from the height samples.
    pub fn recompute_bounds(&mut self) {
        if self.heights.is_empty() {
            self.min_u16 = 0;
            self.max_u16 = 0;
            return;
        }
        let mut lo = u16::MAX;
        let mut hi = u16::MIN;
        for &h in &self.heights {
            lo = lo.min(h);
            hi = hi.max(h);
        }
        self.min_u16 = lo;
        self.max_u16 = hi;
    }

    /// Heap memory footprint of the 16-bit height buffer in bytes.
    #[inline]
    pub fn height_bytes(&self) -> usize {
        self.heights.len() * std::mem::size_of::<u16>()
    }
}

/// Second-order surface curvature metrics at a terrain point.
///
/// Sign convention matches Gaea / World Machine / Unreal auto-layering:
/// positive values denote **convex** ridges/peaks; negative values denote **concave** valleys/crevices.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CurvatureSample {
    /// Mean convexity `-0.5 * (d2h/dx2 + d2h/dz2)` in `1/m`.
    pub mean_convexity: f32,
    /// Profile curvature along the direction of steepest slope in `1/m`.
    pub profile: f32,
    /// Plan (contour) curvature perpendicular to the slope direction in `1/m`.
    pub plan: f32,
    /// Scale-normalized curvature mapped into `[-1.0, 1.0]` via `tanh` for layer/scatter rules.
    pub normalized: f32,
}

/// Complete terrain surface query at world coordinate `(x, z)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SurfacePoint {
    /// World-space `[x, y, z]` position in meters.
    pub position: [f64; 3],
    /// Sampled elevation in meters.
    pub height_m: f32,
    /// Unit surface normal (Y-up).
    pub normal: [f32; 3],
    /// Surface slope angle from horizontal in degrees (`0.0..=90.0`).
    pub slope_deg: f32,
    /// Local surface curvature metrics.
    pub curvature: CurvatureSample,
    /// Tile containing `(x, z)`.
    pub tile: TileCoord,
    /// True when `(x, z)` lies inside a loaded tile (false when clamped to boundary).
    pub in_bounds: bool,
}

/// Tiled 16-bit heightfield terrain with seamless cross-tile sampling and derivatives.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TiledHeightmap {
    /// Shared tile resolution, physical scale, and elevation range.
    pub spec: TerrainSpec,
    /// Loaded tiles keyed by integer tile coordinate in deterministic order.
    pub tiles: BTreeMap<TileCoord, HeightTile>,
}

impl TiledHeightmap {
    /// Create an empty tiled heightmap after validating `spec`.
    pub fn new(spec: TerrainSpec) -> Result<Self, Report> {
        let report = spec.validate();
        if !report.ok {
            return Err(report);
        }
        Ok(Self {
            spec,
            tiles: BTreeMap::new(),
        })
    }

    /// Create a rectangular grid of flat tiles `[0..tiles_x) x [0..tiles_z)` at `height_m`.
    pub fn new_flat(
        spec: TerrainSpec,
        tiles_x: i32,
        tiles_z: i32,
        height_m: f32,
    ) -> Result<Self, Report> {
        if tiles_x <= 0 || tiles_z <= 0 {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!("tile grid counts must be positive (got {tiles_x}x{tiles_z})"),
                )
                .with_span("tiles"),
            ));
        }
        let mut hm = Self::new(spec)?;
        let fill = spec.height_to_u16(height_m);
        for tz in 0..tiles_z {
            for tx in 0..tiles_x {
                let coord = TileCoord::new(tx, tz);
                hm.tiles.insert(
                    coord,
                    HeightTile::new_flat(coord, spec.tile_resolution, fill),
                );
            }
        }
        Ok(hm)
    }

    /// Procedurally synthesize a rectangular tile grid `[0..tiles_x) x [0..tiles_z)` using
    /// deterministic world-space fBm + Musgrave ridged multifractals.
    ///
    /// Because noise is evaluated directly at global world `(x, z)`, adjacent tiles share identical
    /// boundary elevations without any stitching artifacts.
    pub fn generate_procedural(
        spec: TerrainSpec,
        tiles_x: i32,
        tiles_z: i32,
        gen: &ProceduralTerrainConfig,
    ) -> Result<Self, Report> {
        if tiles_x <= 0 || tiles_z <= 0 {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!("tile grid counts must be positive (got {tiles_x}x{tiles_z})"),
                )
                .with_span("tiles"),
            ));
        }
        let mut hm = Self::new(spec)?;
        let res = spec.tile_resolution;
        for tz in 0..tiles_z {
            for tx in 0..tiles_x {
                let coord = TileCoord::new(tx, tz);
                let mut heights = Vec::with_capacity((res as usize) * (res as usize));
                for iz in 0..res {
                    for ix in 0..res {
                        let [wx, wz] = spec.sample_world_xz(coord, ix, iz);
                        let norm = gen.sample_normalized(wx, wz);
                        let raw = (norm.clamp(0.0, 1.0) * 65535.0).round() as u16;
                        heights.push(raw);
                    }
                }
                hm.tiles
                    .insert(coord, HeightTile::from_u16(coord, res, heights)?);
            }
        }
        Ok(hm)
    }

    /// Generate a single procedural tile at `coord` independently (identical to generating it as
    /// part of a larger grid).
    pub fn generate_procedural_tile(
        spec: TerrainSpec,
        coord: TileCoord,
        gen: &ProceduralTerrainConfig,
    ) -> Result<HeightTile, Report> {
        let report = spec.validate();
        if !report.ok {
            return Err(report);
        }
        let res = spec.tile_resolution;
        let mut heights = Vec::with_capacity((res as usize) * (res as usize));
        for iz in 0..res {
            for ix in 0..res {
                let [wx, wz] = spec.sample_world_xz(coord, ix, iz);
                let norm = gen.sample_normalized(wx, wz);
                let raw = (norm.clamp(0.0, 1.0) * 65535.0).round() as u16;
                heights.push(raw);
            }
        }
        HeightTile::from_u16(coord, res, heights)
    }

    /// Insert or replace a tile after validating its resolution matches `self.spec`.
    pub fn insert_tile(&mut self, tile: HeightTile) -> Result<(), Report> {
        if tile.resolution != self.spec.tile_resolution {
            return Err(Report::single(
                Diagnostic::new(
                    &codes::TER_HEIGHTMAP_DIM,
                    format!(
                        "tile resolution {} does not match TerrainSpec {}",
                        tile.resolution, self.spec.tile_resolution
                    ),
                )
                .with_span("tile.resolution"),
            ));
        }
        self.tiles.insert(tile.coord, tile);
        Ok(())
    }

    /// Bounding tile coordinates `(min_coord, max_coord)` inclusive, or `None` if empty.
    pub fn tile_bounds(&self) -> Option<(TileCoord, TileCoord)> {
        let mut iter = self.tiles.keys();
        let first = *iter.next()?;
        let mut min_c = first;
        let mut max_c = first;
        for &c in iter {
            min_c.x = min_c.x.min(c.x);
            min_c.z = min_c.z.min(c.z);
            max_c.x = max_c.x.max(c.x);
            max_c.z = max_c.z.max(c.z);
        }
        Some((min_c, max_c))
    }

    /// World-space XZ bounding box `(min_xz, max_xz)` across loaded tiles, or `None` if empty.
    pub fn world_bounds_xz(&self) -> Option<([f64; 2], [f64; 2])> {
        let (min_c, max_c) = self.tile_bounds()?;
        let min_xz = self.spec.tile_origin_xz(min_c);
        let ts = f64::from(self.spec.tile_size_m);
        let max_origin = self.spec.tile_origin_xz(max_c);
        Some((min_xz, [max_origin[0] + ts, max_origin[1] + ts]))
    }

    /// True if world `(x, z)` lies within any loaded tile (inclusive of outer tile edges).
    pub fn contains_world_xz(&self, x: f64, z: f64) -> bool {
        let coord = self.spec.tile_for_world(x, z);
        if self.tiles.contains_key(&coord) {
            return true;
        }
        // Handle exact outer positive edge (e.g. x == tile_size_m on a 1-tile map).
        let q = i64::from(self.spec.quads_per_tile());
        let cell = f64::from(self.spec.cell_size_m());
        let gx = ((x - self.spec.world_origin_xz[0]) / cell).round() as i64;
        let gz = ((z - self.spec.world_origin_xz[1]) / cell).round() as i64;
        let fx = (x - self.spec.world_origin_xz[0]) / cell;
        let fz = (z - self.spec.world_origin_xz[1]) / cell;
        if (fx - gx as f64).abs() <= 1e-6 || (fz - gz as f64).abs() <= 1e-6 {
            let tx_alt = if gx.rem_euclid(q) == 0 {
                coord.x - 1
            } else {
                coord.x
            };
            let tz_alt = if gz.rem_euclid(q) == 0 {
                coord.z - 1
            } else {
                coord.z
            };
            if self.tiles.contains_key(&TileCoord::new(tx_alt, coord.z))
                || self.tiles.contains_key(&TileCoord::new(coord.x, tz_alt))
                || self.tiles.contains_key(&TileCoord::new(tx_alt, tz_alt))
            {
                return true;
            }
        }
        false
    }

    /// Synchronize shared border samples between all adjacent loaded tiles symmetrically.
    ///
    /// Guarantees that east/west, north/south edges, and 4-way tile corners have bit-identical
    /// 16-bit heights across neighboring tiles.
    pub fn stitch_tile_borders(&mut self) {
        let last = self.spec.quads_per_tile();
        let coords: Vec<TileCoord> = self.tiles.keys().copied().collect();

        // Stitch E/W edges.
        for &c in &coords {
            let east = TileCoord::new(c.x + 1, c.z);
            if !self.tiles.contains_key(&east) {
                continue;
            }
            for iz in 0..=last {
                let a = self.tiles[&c].get_u16(last, iz);
                let b = self.tiles[&east].get_u16(0, iz);
                if a != b {
                    let avg = (u32::from(a) + u32::from(b)).div_ceil(2) as u16;
                    self.tiles.get_mut(&c).unwrap().set_u16(last, iz, avg);
                    self.tiles.get_mut(&east).unwrap().set_u16(0, iz, avg);
                }
            }
        }

        // Stitch N/S edges.
        for &c in &coords {
            let south = TileCoord::new(c.x, c.z + 1);
            if !self.tiles.contains_key(&south) {
                continue;
            }
            for ix in 0..=last {
                let a = self.tiles[&c].get_u16(ix, last);
                let b = self.tiles[&south].get_u16(ix, 0);
                if a != b {
                    let avg = (u32::from(a) + u32::from(b)).div_ceil(2) as u16;
                    self.tiles.get_mut(&c).unwrap().set_u16(ix, last, avg);
                    self.tiles.get_mut(&south).unwrap().set_u16(ix, 0, avg);
                }
            }
        }

        // Resolve 4-way shared corners to one exact value.
        for &c in &coords {
            let e = TileCoord::new(c.x + 1, c.z);
            let s = TileCoord::new(c.x, c.z + 1);
            let se = TileCoord::new(c.x + 1, c.z + 1);
            let corners = [(c, last, last), (e, 0, last), (s, last, 0), (se, 0, 0)];
            let mut sum = 0u32;
            let mut count = 0u32;
            for (tc, ix, iz) in corners {
                if let Some(tile) = self.tiles.get(&tc) {
                    sum += u32::from(tile.get_u16(ix, iz));
                    count += 1;
                }
            }
            if count > 1 {
                let avg = ((sum + count / 2) / count) as u16;
                for (tc, ix, iz) in corners {
                    if let Some(tile) = self.tiles.get_mut(&tc) {
                        tile.set_u16(ix, iz, avg);
                    }
                }
            }
        }

        for tile in self.tiles.values_mut() {
            tile.recompute_bounds();
        }
    }

    /// Read quantized 16-bit height at global integer sample index `(gx, gz)`, resolving seamlessly
    /// across tile boundaries.
    pub fn sample_u16_global(&self, gx: i64, gz: i64) -> Option<u16> {
        let q = i64::from(self.spec.quads_per_tile());
        let tx = gx.div_euclid(q) as i32;
        let tz = gz.div_euclid(q) as i32;
        let ix = gx.rem_euclid(q) as u32;
        let iz = gz.rem_euclid(q) as u32;

        if let Some(tile) = self.tiles.get(&TileCoord::new(tx, tz)) {
            return Some(tile.get_u16(ix, iz));
        }
        // Check shared boundary sample on previous neighbor tiles.
        if ix == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx - 1, tz)) {
                return Some(tile.get_u16(q as u32, iz));
            }
        }
        if iz == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx, tz - 1)) {
                return Some(tile.get_u16(ix, q as u32));
            }
        }
        if ix == 0 && iz == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx - 1, tz - 1)) {
                return Some(tile.get_u16(q as u32, q as u32));
            }
        }
        None
    }

    /// Read elevation in meters at global sample `(gx, gz)`, clamping cleanly to loaded bounds.
    pub fn sample_discrete_clamped(&self, gx: i64, gz: i64) -> f32 {
        if let Some(raw) = self.sample_u16_global(gx, gz) {
            return self.spec.u16_to_height(raw);
        }
        let Some((min_c, max_c)) = self.tile_bounds() else {
            return self.spec.min_height_m;
        };
        let q = i64::from(self.spec.quads_per_tile());
        let min_gx = i64::from(min_c.x) * q;
        let max_gx = (i64::from(max_c.x) + 1) * q;
        let min_gz = i64::from(min_c.z) * q;
        let max_gz = (i64::from(max_c.z) + 1) * q;
        let cgx = gx.clamp(min_gx, max_gx);
        let cgz = gz.clamp(min_gz, max_gz);
        if let Some(raw) = self.sample_u16_global(cgx, cgz) {
            return self.spec.u16_to_height(raw);
        }
        self.spec.min_height_m
    }

    /// Sample terrain elevation in meters at arbitrary world `(x, z)` using `mode`.
    pub fn sample_height(&self, x: f64, z: f64, mode: SampleMode) -> f32 {
        if self.tiles.is_empty() {
            return self.spec.min_height_m;
        }
        let cell = f64::from(self.spec.cell_size_m());
        let gx = (x - self.spec.world_origin_xz[0]) / cell;
        let gz = (z - self.spec.world_origin_xz[1]) / cell;
        let x0 = gx.floor() as i64;
        let z0 = gz.floor() as i64;
        let fx = (gx - x0 as f64) as f32;
        let fz = (gz - z0 as f64) as f32;

        match mode {
            SampleMode::Bilinear => {
                let h00 = self.sample_discrete_clamped(x0, z0);
                let h10 = self.sample_discrete_clamped(x0 + 1, z0);
                let h01 = self.sample_discrete_clamped(x0, z0 + 1);
                let h11 = self.sample_discrete_clamped(x0 + 1, z0 + 1);
                let hx0 = h00 + (h10 - h00) * fx;
                let hx1 = h01 + (h11 - h01) * fx;
                hx0 + (hx1 - hx0) * fz
            }
            SampleMode::Bicubic => {
                let mut rows = [0.0f32; 4];
                for (rz, dz) in (-1..=2i64).enumerate() {
                    let p0 = self.sample_discrete_clamped(x0 - 1, z0 + dz);
                    let p1 = self.sample_discrete_clamped(x0, z0 + dz);
                    let p2 = self.sample_discrete_clamped(x0 + 1, z0 + dz);
                    let p3 = self.sample_discrete_clamped(x0 + 2, z0 + dz);
                    rows[rz] = catmull_rom(p0, p1, p2, p3, fx);
                }
                catmull_rom(rows[0], rows[1], rows[2], rows[3], fz)
                    .clamp(self.spec.min_height_m, self.spec.max_height_m)
            }
        }
    }

    /// Sample unit surface normal (Y-up) at world `(x, z)` using cross-tile finite differences.
    pub fn sample_normal(&self, x: f64, z: f64, mode: SampleMode) -> Vec3 {
        let Some((min_xz, max_xz)) = self.world_bounds_xz() else {
            return Vec3::Y;
        };
        let step = f64::from(self.spec.cell_size_m());
        let x_lo = (x - step).clamp(min_xz[0], max_xz[0]);
        let x_hi = (x + step).clamp(min_xz[0], max_xz[0]);
        let z_lo = (z - step).clamp(min_xz[1], max_xz[1]);
        let z_hi = (z + step).clamp(min_xz[1], max_xz[1]);

        let dh_dx = if x_hi > x_lo {
            (self.sample_height(x_hi, z, mode) - self.sample_height(x_lo, z, mode))
                / (x_hi - x_lo) as f32
        } else {
            0.0
        };
        let dh_dz = if z_hi > z_lo {
            (self.sample_height(x, z_hi, mode) - self.sample_height(x, z_lo, mode))
                / (z_hi - z_lo) as f32
        } else {
            0.0
        };
        Vec3::new(-dh_dx, 1.0, -dh_dz).normalize_or(Vec3::Y)
    }

    /// Sample surface slope angle in radians (`0.0..=FRAC_PI_2`) at world `(x, z)`.
    #[inline]
    pub fn sample_slope_rad(&self, x: f64, z: f64, mode: SampleMode) -> f32 {
        self.sample_normal(x, z, mode).y.clamp(-1.0, 1.0).acos()
    }

    /// Sample surface slope angle in degrees (`0.0..=90.0`) at world `(x, z)`.
    #[inline]
    pub fn sample_slope_deg(&self, x: f64, z: f64, mode: SampleMode) -> f32 {
        self.sample_slope_rad(x, z, mode).to_degrees()
    }

    /// Sample second-order surface curvature (Zevenbergen & Thorne 1987 3x3 stencil) at `(x, z)`.
    pub fn sample_curvature(&self, x: f64, z: f64, mode: SampleMode) -> CurvatureSample {
        if self.tiles.is_empty() {
            return CurvatureSample::default();
        }
        let step_f64 = f64::from(self.spec.cell_size_m());
        let step = step_f64 as f32;
        let inv_step2 = 1.0 / (step * step);

        let hc = self.sample_height(x, z, mode);
        let h_xm = self.sample_height(x - step_f64, z, mode);
        let h_xp = self.sample_height(x + step_f64, z, mode);
        let h_zm = self.sample_height(x, z - step_f64, mode);
        let h_zp = self.sample_height(x, z + step_f64, mode);
        let h_mm = self.sample_height(x - step_f64, z - step_f64, mode);
        let h_pm = self.sample_height(x + step_f64, z - step_f64, mode);
        let h_mp = self.sample_height(x - step_f64, z + step_f64, mode);
        let h_pp = self.sample_height(x + step_f64, z + step_f64, mode);

        let dh_dx = (h_xp - h_xm) / (2.0 * step);
        let dh_dz = (h_zp - h_zm) / (2.0 * step);
        let dxx = (h_xp - 2.0 * hc + h_xm) * inv_step2;
        let dzz = (h_zp - 2.0 * hc + h_zm) * inv_step2;
        let dxz = (h_pp - h_pm - h_mp + h_mm) * (0.25 * inv_step2);

        let mean_convexity = -0.5 * (dxx + dzz);
        let grad2 = dh_dx * dh_dx + dh_dz * dh_dz;
        let (profile, plan) = if grad2 > 1e-8 {
            let p =
                -(dxx * dh_dx * dh_dx + 2.0 * dxz * dh_dx * dh_dz + dzz * dh_dz * dh_dz) / grad2;
            let q =
                -(dxx * dh_dz * dh_dz - 2.0 * dxz * dh_dx * dh_dz + dzz * dh_dx * dh_dx) / grad2;
            (p, q)
        } else {
            (mean_convexity, mean_convexity)
        };
        let normalized = (mean_convexity * step * 2.0).tanh();

        CurvatureSample {
            mean_convexity,
            profile,
            plan,
            normalized,
        }
    }

    /// Query height, normal, slope, curvature, and bounds status at world `(x, z)`.
    pub fn sample_surface(&self, x: f64, z: f64, mode: SampleMode) -> SurfacePoint {
        let height_m = self.sample_height(x, z, mode);
        let normal = self.sample_normal(x, z, mode);
        let slope_deg = normal.y.clamp(-1.0, 1.0).acos().to_degrees();
        let curvature = self.sample_curvature(x, z, mode);
        SurfacePoint {
            position: [x, f64::from(height_m), z],
            height_m,
            normal: normal.to_array(),
            slope_deg,
            curvature,
            tile: self.spec.tile_for_world(x, z),
            in_bounds: self.contains_world_xz(x, z),
        }
    }

    /// Extract a contiguous row-major `f32` grid covering all loaded tiles' bounding rectangle.
    ///
    /// Returns `(heights_m, width, height, min_tile_coord)`.
    pub fn extract_contiguous_f32(&self) -> Option<(Vec<f32>, usize, usize, TileCoord)> {
        let (min_c, max_c) = self.tile_bounds()?;
        let q = self.spec.quads_per_tile() as usize;
        let tiles_x = (max_c.x - min_c.x + 1) as usize;
        let tiles_z = (max_c.z - min_c.z + 1) as usize;
        let width = tiles_x * q + 1;
        let height = tiles_z * q + 1;
        let base_gx = i64::from(min_c.x) * (q as i64);
        let base_gz = i64::from(min_c.z) * (q as i64);

        let mut grid = Vec::with_capacity(width * height);
        for gz in 0..height {
            for gx in 0..width {
                let h = self.sample_discrete_clamped(base_gx + gx as i64, base_gz + gz as i64);
                grid.push(h);
            }
        }
        Some((grid, width, height, min_c))
    }

    /// Write a contiguous `f32` height grid (originating at `min_c`) back into loaded 16-bit tiles.
    pub fn write_contiguous_f32(
        &mut self,
        grid: &[f32],
        width: usize,
        height: usize,
        min_c: TileCoord,
    ) {
        let q = self.spec.quads_per_tile() as usize;
        let res = self.spec.tile_resolution;
        let spec = self.spec;
        for tile in self.tiles.values_mut() {
            let ox = (tile.coord.x - min_c.x) as isize * (q as isize);
            let oz = (tile.coord.z - min_c.z) as isize * (q as isize);
            if ox < 0 || oz < 0 {
                continue;
            }
            let (ox, oz) = (ox as usize, oz as usize);
            if ox + q >= width || oz + q >= height {
                continue;
            }
            for iz in 0..res {
                let gz = oz + iz as usize;
                for ix in 0..res {
                    let gx = ox + ix as usize;
                    let raw = spec.height_to_u16(grid[gz * width + gx]);
                    let idx = tile.idx(ix, iz);
                    tile.heights[idx] = raw;
                }
            }
            tile.recompute_bounds();
        }
    }
}

/// 1D Catmull-Rom cubic interpolation (`a = -0.5`) through `p1` at `t=0` and `p2` at `t=1`.
#[inline]
fn catmull_rom(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}
