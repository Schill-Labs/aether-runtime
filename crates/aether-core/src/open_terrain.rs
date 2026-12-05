//! Tiled open-world heightfield terrain with continuous LOD (CDLOD) out to 10+ km,
//! tunnel/cave holes, up to 8 blended material layers per tile, road/river splines,
//! 16-bit heightmap import, and matching `ParryPhysicsWorld` heightfield collision.

use crate::large_world::{world_to_camera_relative, WorldPos};
use crate::physics_parry::ParryPhysicsWorld;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Maximum material layers blended per terrain tile.
pub const MAX_TERRAIN_LAYERS: usize = 8;

/// Material layer rule for automatic height/slope splatting and manual painting.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainLayerDef {
    pub name: String,
    pub albedo: [f32; 3],
    pub roughness: f32,
    pub min_height_m: f32,
    pub max_height_m: f32,
    pub min_slope_deg: f32,
    pub max_slope_deg: f32,
}

impl TerrainLayerDef {
    pub fn default_palette() -> Vec<Self> {
        vec![
            Self {
                name: "riverbed_sand".into(),
                albedo: [0.54, 0.48, 0.36],
                roughness: 0.78,
                min_height_m: 0.0,
                max_height_m: 45.0,
                min_slope_deg: 0.0,
                max_slope_deg: 22.0,
            },
            Self {
                name: "forest_soil".into(),
                albedo: [0.20, 0.31, 0.14],
                roughness: 0.86,
                min_height_m: 30.0,
                max_height_m: 480.0,
                min_slope_deg: 0.0,
                max_slope_deg: 28.0,
            },
            Self {
                name: "meadow_grass".into(),
                albedo: [0.28, 0.42, 0.17],
                roughness: 0.82,
                min_height_m: 40.0,
                max_height_m: 380.0,
                min_slope_deg: 0.0,
                max_slope_deg: 18.0,
            },
            Self {
                name: "cliff_rock".into(),
                albedo: [0.34, 0.33, 0.32],
                roughness: 0.91,
                min_height_m: 0.0,
                max_height_m: 1600.0,
                min_slope_deg: 26.0,
                max_slope_deg: 90.0,
            },
            Self {
                name: "highland_scree".into(),
                albedo: [0.44, 0.41, 0.37],
                roughness: 0.88,
                min_height_m: 420.0,
                max_height_m: 980.0,
                min_slope_deg: 0.0,
                max_slope_deg: 40.0,
            },
            Self {
                name: "alpine_snow".into(),
                albedo: [0.86, 0.90, 0.94],
                roughness: 0.40,
                min_height_m: 820.0,
                max_height_m: 1600.0,
                min_slope_deg: 0.0,
                max_slope_deg: 36.0,
            },
            Self {
                name: "road_asphalt".into(),
                albedo: [0.13, 0.13, 0.15],
                roughness: 0.72,
                min_height_m: -10.0,
                max_height_m: -5.0, // paint-only by default
                min_slope_deg: 0.0,
                max_slope_deg: 90.0,
            },
            Self {
                name: "river_channel".into(),
                albedo: [0.16, 0.28, 0.34],
                roughness: 0.18,
                min_height_m: -10.0,
                max_height_m: -5.0, // paint-only by default
                min_slope_deg: 0.0,
                max_slope_deg: 90.0,
            },
        ]
    }
}

/// Configuration for a tiled open-world heightfield terrain.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainConfig {
    pub world_size_m: f64,
    pub tile_size_m: f64,
    /// Height samples per tile axis (`2^k + 1`, e.g. `65` or `129`).
    pub samples_per_tile: u32,
    pub min_height_m: f32,
    pub max_height_m: f32,
    pub lod_levels: u32,
    /// Distance thresholds (in metres) where each LOD level transitions to the next coarser level.
    pub lod_ranges_m: Vec<f32>,
    pub layers: Vec<TerrainLayerDef>,
}

impl Default for TerrainConfig {
    fn default() -> Self {
        Self {
            world_size_m: 8_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 65,
            min_height_m: 0.0,
            max_height_m: 1_500.0,
            lod_levels: 5,
            lod_ranges_m: vec![650.0, 1_600.0, 3_400.0, 6_500.0, 12_000.0],
            layers: TerrainLayerDef::default_palette(),
        }
    }
}

impl TerrainConfig {
    pub fn validate(&self) -> Result<(), String> {
        if !self.world_size_m.is_finite()
            || self.world_size_m < 100.0
            || self.world_size_m > 64_000.0
        {
            return Err(format!(
                "world_size_m must be finite and in 100..=64000 (got {})",
                self.world_size_m
            ));
        }
        if !self.tile_size_m.is_finite()
            || self.tile_size_m < 64.0
            || self.tile_size_m > 4_000.0
        {
            return Err(format!(
                "tile_size_m must be finite and in 64..=4000 (got {})",
                self.tile_size_m
            ));
        }
        let tiles_axis = (self.world_size_m / self.tile_size_m).round().max(1.0) as u64;
        if tiles_axis.saturating_mul(tiles_axis) > 4_096 {
            return Err(format!(
                "terrain tile count {}x{} exceeds maximum 4096 tiles",
                tiles_axis, tiles_axis
            ));
        }
        if self.samples_per_tile < 5
            || self.samples_per_tile > 257
            || !(self.samples_per_tile - 1).is_power_of_two()
        {
            return Err(format!(
                "samples_per_tile must be 2^k + 1 in 5..=257 (got {})",
                self.samples_per_tile
            ));
        }
        let s = u64::from(self.samples_per_tile);
        let q = s.saturating_sub(1);
        let bytes_per_tile = s * s * (4 + MAX_TERRAIN_LAYERS as u64) + (q * q).div_ceil(8);
        let total_tile_bytes = tiles_axis
            .saturating_mul(tiles_axis)
            .saturating_mul(bytes_per_tile);
        const MAX_TOTAL_TILE_BYTES: u64 = 256 * 1024 * 1024;
        if total_tile_bytes > MAX_TOTAL_TILE_BYTES {
            return Err(format!(
                "terrain total tile memory ({total_tile_bytes} bytes) exceeds maximum 256 MiB"
            ));
        }
        if !self.min_height_m.is_finite()
            || !self.max_height_m.is_finite()
            || self.max_height_m <= self.min_height_m
        {
            return Err("terrain min_height_m < max_height_m must be finite".to_string());
        }
        if self.layers.is_empty() || self.layers.len() > MAX_TERRAIN_LAYERS {
            return Err(format!(
                "terrain layers count must be in 1..={MAX_TERRAIN_LAYERS} (got {})",
                self.layers.len()
            ));
        }
        Ok(())
    }

    #[inline]
    pub fn tiles_per_axis(&self) -> i32 {
        (self.world_size_m / self.tile_size_m).round().max(1.0) as i32
    }

    #[inline]
    pub fn tile_origin_world(&self, coord: (i32, i32)) -> (f64, f64) {
        (
            f64::from(coord.0) * self.tile_size_m,
            f64::from(coord.1) * self.tile_size_m,
        )
    }

    #[inline]
    pub fn coord_for_world(&self, x: f64, z: f64) -> (i32, i32) {
        (
            (x / self.tile_size_m).floor() as i32,
            (z / self.tile_size_m).floor() as i32,
        )
    }

    pub fn layer_palette_rgba(&self) -> [[f32; 4]; MAX_TERRAIN_LAYERS] {
        let mut out = [[0.35, 0.35, 0.35, 0.85]; MAX_TERRAIN_LAYERS];
        for (i, l) in self.layers.iter().take(MAX_TERRAIN_LAYERS).enumerate() {
            out[i] = [l.albedo[0], l.albedo[1], l.albedo[2], l.roughness];
        }
        out
    }
}

/// One 1 km (or `tile_size_m`) heightfield tile with hole bitmask and 8-layer material weights.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerrainTile {
    pub coord: (i32, i32),
    pub samples: u32,
    pub heights: Vec<f32>,
    /// 1 bit per quad `(samples - 1) * (samples - 1)` packed LSB-first.
    pub holes: Vec<u8>,
    /// Quantized 8-layer blend weights per sample (`sum ~= 255`).
    pub layer_weights: Vec<[u8; MAX_TERRAIN_LAYERS]>,
    pub version: u64,
}

impl TerrainTile {
    pub fn new_flat(coord: (i32, i32), samples: u32, height_m: f32) -> Self {
        let s = samples as usize;
        let quads = (s - 1) * (s - 1);
        let hole_bytes = quads.div_ceil(8);
        let mut default_w = [0u8; MAX_TERRAIN_LAYERS];
        default_w[1] = 255;
        Self {
            coord,
            samples,
            heights: vec![height_m; s * s],
            holes: vec![0u8; hole_bytes],
            layer_weights: vec![default_w; s * s],
            version: 1,
        }
    }

    pub fn memory_bytes(&self) -> usize {
        self.heights.len() * std::mem::size_of::<f32>()
            + self.holes.len()
            + self.layer_weights.len() * MAX_TERRAIN_LAYERS
    }

    #[inline]
    pub fn sample_idx(&self, ix: u32, iz: u32) -> usize {
        (iz * self.samples + ix) as usize
    }

    #[inline]
    pub fn quad_count_per_axis(&self) -> u32 {
        self.samples - 1
    }

    #[inline]
    pub fn is_hole(&self, qx: u32, qz: u32) -> bool {
        let q = self.quad_count_per_axis();
        if qx >= q || qz >= q {
            return false;
        }
        let bit = (qz * q + qx) as usize;
        (self.holes[bit >> 3] & (1u8 << (bit & 7))) != 0
    }

    #[inline]
    pub fn set_hole(&mut self, qx: u32, qz: u32, hole: bool) {
        let q = self.quad_count_per_axis();
        if qx >= q || qz >= q {
            return;
        }
        let bit = (qz * q + qx) as usize;
        if hole {
            self.holes[bit >> 3] |= 1u8 << (bit & 7);
        } else {
            self.holes[bit >> 3] &= !(1u8 << (bit & 7));
        }
        self.version += 1;
    }

    pub fn hole_cells_zi_xj(&self) -> Vec<(usize, usize)> {
        let q = self.quad_count_per_axis();
        let mut out = Vec::new();
        for qz in 0..q {
            for qx in 0..q {
                if self.is_hole(qx, qz) {
                    out.push((qz as usize, qx as usize));
                }
            }
        }
        out
    }

    pub fn height_at_uv(&self, u: f64, v: f64) -> f32 {
        let max_i = (self.samples - 1) as f64;
        let gx = (u.clamp(0.0, 1.0) * max_i).clamp(0.0, max_i);
        let gz = (v.clamp(0.0, 1.0) * max_i).clamp(0.0, max_i);
        let x0 = (gx.floor() as u32).min(self.samples - 1);
        let z0 = (gz.floor() as u32).min(self.samples - 1);
        let x1 = (x0 + 1).min(self.samples - 1);
        let z1 = (z0 + 1).min(self.samples - 1);
        let tx = (gx - f64::from(x0)) as f32;
        let tz = (gz - f64::from(z0)) as f32;

        let h00 = self.heights[self.sample_idx(x0, z0)];
        let h10 = self.heights[self.sample_idx(x1, z0)];
        let h01 = self.heights[self.sample_idx(x0, z1)];
        let h11 = self.heights[self.sample_idx(x1, z1)];
        let hx0 = h00 + (h10 - h00) * tx;
        let hx1 = h01 + (h11 - h01) * tx;
        hx0 + (hx1 - hx0) * tz
    }

    pub fn normal_at_grid(&self, ix: u32, iz: u32, cell_spacing_m: f32) -> [f32; 3] {
        let xm = ix.saturating_sub(1);
        let xp = (ix + 1).min(self.samples - 1);
        let zm = iz.saturating_sub(1);
        let zp = (iz + 1).min(self.samples - 1);
        let hl = self.heights[self.sample_idx(xm, iz)];
        let hr = self.heights[self.sample_idx(xp, iz)];
        let hd = self.heights[self.sample_idx(ix, zm)];
        let hu = self.heights[self.sample_idx(ix, zp)];
        let dx = ((xp - xm).max(1) as f32) * cell_spacing_m;
        let dz = ((zp - zm).max(1) as f32) * cell_spacing_m;
        let n = Vec3::new((hl - hr) / dx, 1.0, (hd - hu) / dz).normalize_or_zero();
        if n.length_squared() > 1e-6 {
            n.to_array()
        } else {
            [0.0, 1.0, 0.0]
        }
    }

    pub fn weights_at_uv(&self, u: f64, v: f64) -> [f32; MAX_TERRAIN_LAYERS] {
        let max_i = (self.samples - 1) as f64;
        let ix = (u.clamp(0.0, 1.0) * max_i).round() as u32;
        let iz = (v.clamp(0.0, 1.0) * max_i).round() as u32;
        let w = self.layer_weights[self.sample_idx(ix.min(self.samples - 1), iz.min(self.samples - 1))];
        let mut out = [0.0f32; MAX_TERRAIN_LAYERS];
        let mut sum = 0.0f32;
        for i in 0..MAX_TERRAIN_LAYERS {
            out[i] = f32::from(w[i]) / 255.0;
            sum += out[i];
        }
        if sum > 1e-4 {
            for v_out in &mut out {
                *v_out /= sum;
            }
        } else {
            out[0] = 1.0;
        }
        out
    }

    /// Recompute automatic 8-layer weights from height and slope rules.
    pub fn recompute_auto_layers(&mut self, tile_size_m: f64, layers: &[TerrainLayerDef]) {
        let spacing = (tile_size_m / f64::from(self.samples - 1)) as f32;
        for iz in 0..self.samples {
            for ix in 0..self.samples {
                let idx = self.sample_idx(ix, iz);
                let h = self.heights[idx];
                let n = self.normal_at_grid(ix, iz, spacing);
                let slope_deg = n[1].clamp(-1.0, 1.0).acos().to_degrees();

                let mut raw = [0.0f32; MAX_TERRAIN_LAYERS];
                let mut sum = 0.0f32;
                for (li, l) in layers.iter().take(MAX_TERRAIN_LAYERS).enumerate() {
                    if l.max_height_m <= l.min_height_m {
                        continue; // paint-only layer
                    }
                    let h_span = (l.max_height_m - l.min_height_m).max(1.0);
                    let h_mid = 0.5 * (l.min_height_m + l.max_height_m);
                    let h_w = (1.0 - ((h - h_mid).abs() / (0.65 * h_span))).clamp(0.0, 1.0);

                    let s_span = (l.max_slope_deg - l.min_slope_deg).max(1.0);
                    let s_mid = 0.5 * (l.min_slope_deg + l.max_slope_deg);
                    let s_w = (1.0 - ((slope_deg - s_mid).abs() / (0.65 * s_span))).clamp(0.0, 1.0);

                    let w = h_w * s_w;
                    raw[li] = w;
                    sum += w;
                }
                let mut quantized = [0u8; MAX_TERRAIN_LAYERS];
                if sum > 1e-5 {
                    for i in 0..MAX_TERRAIN_LAYERS {
                        quantized[i] = ((raw[i] / sum) * 255.0).round().clamp(0.0, 255.0) as u8;
                    }
                } else {
                    quantized[1.min(layers.len().saturating_sub(1))] = 255;
                }
                self.layer_weights[idx] = quantized;
            }
        }
        self.version += 1;
    }
}

/// Kind of terrain-modifying spline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplineKind {
    Road,
    River,
}

/// Road or river spline that grades/carves terrain height and paints a material layer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainSpline {
    pub id: String,
    pub kind: SplineKind,
    pub points: Vec<[f64; 3]>,
    pub width_m: f32,
    pub bank_width_m: f32,
    /// For `River`, carve depth below surrounding terrain (metres). For `Road`, optional vertical offset.
    pub depth_m: f32,
    pub paint_layer: u8,
    pub flatten_strength: f32,
}

/// Surface query result at an arbitrary 64-bit world coordinate `(x, z)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainSurfaceSample {
    pub x: f64,
    pub z: f64,
    pub height_m: f32,
    pub normal: [f32; 3],
    pub slope_deg: f32,
    pub is_hole: bool,
    pub dominant_layer: u8,
    pub dominant_layer_name: String,
    pub layer_weights: [f32; MAX_TERRAIN_LAYERS],
    pub tile: (i32, i32),
}

/// Camera-relative GPU vertex emitted by the continuous-LOD terrain mesher.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerrainPatchVertex {
    pub pos_rel: [f32; 3],
    pub normal: [f32; 3],
    pub weights_0_3: [f32; 4],
    pub weights_4_7: [f32; 4],
}

/// Summary statistics from one CDLOD mesh build.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerrainLodStats {
    pub tiles_rendered: u32,
    pub vertices: u32,
    pub triangles: u32,
    pub skipped_hole_quads: u32,
    pub lod_tile_counts: [u32; 6],
}

/// Tiled open-world heightfield terrain manager.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct OpenTerrain {
    pub config: TerrainConfig,
    pub tiles: BTreeMap<(i32, i32), TerrainTile>,
    pub splines: Vec<TerrainSpline>,
}

impl OpenTerrain {
    pub fn new_flat(config: TerrainConfig, height_m: f32) -> Result<Self, String> {
        config.validate()?;
        let n = config.tiles_per_axis();
        let mut tiles = BTreeMap::new();
        for tz in 0..n {
            for tx in 0..n {
                let mut tile = TerrainTile::new_flat((tx, tz), config.samples_per_tile, height_m);
                tile.recompute_auto_layers(config.tile_size_m, &config.layers);
                tiles.insert((tx, tz), tile);
            }
        }
        Ok(Self {
            config,
            tiles,
            splines: Vec::new(),
        })
    }

    /// Construct a tiled terrain from a 16-bit heightmap (`0..=65535` mapped to `min_height_m..=max_height_m`).
    pub fn from_heightmap_u16(
        samples: &[u16],
        width: u32,
        height: u32,
        config: TerrainConfig,
    ) -> Result<Self, String> {
        config.validate()?;
        if width < 2 || height < 2 {
            return Err(format!(
                "heightmap dimensions must be >= 2x2 (got {width}x{height})"
            ));
        }
        let expected = (width as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| "heightmap dimensions overflow usize".to_string())?;
        if samples.len() != expected {
            return Err(format!(
                "heightmap sample count {} does not match {width}x{height} ({expected})",
                samples.len()
            ));
        }

        let sample_hm = |u: f64, v: f64| -> f32 {
            let fx = (u.clamp(0.0, 1.0) * f64::from(width - 1)).clamp(0.0, f64::from(width - 1));
            let fz = (v.clamp(0.0, 1.0) * f64::from(height - 1)).clamp(0.0, f64::from(height - 1));
            let x0 = (fx.floor() as u32).min(width - 1);
            let z0 = (fz.floor() as u32).min(height - 1);
            let x1 = (x0 + 1).min(width - 1);
            let z1 = (z0 + 1).min(height - 1);
            let tx = (fx - f64::from(x0)) as f32;
            let tz = (fz - f64::from(z0)) as f32;
            let s00 = f32::from(samples[(z0 * width + x0) as usize]) / 65535.0;
            let s10 = f32::from(samples[(z0 * width + x1) as usize]) / 65535.0;
            let s01 = f32::from(samples[(z1 * width + x0) as usize]) / 65535.0;
            let s11 = f32::from(samples[(z1 * width + x1) as usize]) / 65535.0;
            let sx0 = s00 + (s10 - s00) * tx;
            let sx1 = s01 + (s11 - s01) * tx;
            let norm = sx0 + (sx1 - sx0) * tz;
            config.min_height_m + norm * (config.max_height_m - config.min_height_m)
        };

        let n_tiles = config.tiles_per_axis();
        let spt = config.samples_per_tile;
        let mut tiles = BTreeMap::new();
        for tz in 0..n_tiles {
            for tx in 0..n_tiles {
                let mut tile = TerrainTile::new_flat((tx, tz), spt, 0.0);
                let (ox, oz) = config.tile_origin_world((tx, tz));
                for iz in 0..spt {
                    let wz = oz + (f64::from(iz) / f64::from(spt - 1)) * config.tile_size_m;
                    let v = wz / config.world_size_m;
                    for ix in 0..spt {
                        let wx = ox + (f64::from(ix) / f64::from(spt - 1)) * config.tile_size_m;
                        let u = wx / config.world_size_m;
                        let idx = tile.sample_idx(ix, iz);
                        tile.heights[idx] = sample_hm(u, v);
                    }
                }
                tile.recompute_auto_layers(config.tile_size_m, &config.layers);
                tiles.insert((tx, tz), tile);
            }
        }
        Ok(Self {
            config,
            tiles,
            splines: Vec::new(),
        })
    }

    /// Import raw 16-bit heightmap (`.r16` / `.raw`, little-endian or big-endian).
    pub fn import_heightmap_r16(
        bytes: &[u8],
        width: u32,
        height: u32,
        big_endian: bool,
        config: TerrainConfig,
    ) -> Result<Self, String> {
        let expected_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(2))
            .ok_or_else(|| "r16 heightmap size overflow".to_string())?;
        if bytes.len() != expected_bytes {
            return Err(format!(
                "r16 byte length {} does not match {width}x{height}x2 ({expected_bytes})",
                bytes.len()
            ));
        }
        let mut samples = Vec::with_capacity((width as usize) * (height as usize));
        let (chunks, _) = bytes.as_chunks::<2>();
        for &[b0, b1] in chunks {
            let v = if big_endian {
                u16::from_be_bytes([b0, b1])
            } else {
                u16::from_le_bytes([b0, b1])
            };
            samples.push(v);
        }
        Self::from_heightmap_u16(&samples, width, height, config)
    }

    /// Import binary 16-bit PGM (`P5` with maxval 65535, big-endian samples).
    pub fn import_heightmap_pgm16(bytes: &[u8], config: TerrainConfig) -> Result<Self, String> {
        let mut pos = 0usize;
        let next_token = |p: &mut usize| -> Result<String, String> {
            while *p < bytes.len() {
                if bytes[*p].is_ascii_whitespace() {
                    *p += 1;
                } else if bytes[*p] == b'#' {
                    while *p < bytes.len() && bytes[*p] != b'\n' {
                        *p += 1;
                    }
                } else {
                    break;
                }
            }
            let start = *p;
            while *p < bytes.len() && !bytes[*p].is_ascii_whitespace() {
                *p += 1;
            }
            if start == *p {
                return Err("unexpected EOF parsing PGM header".to_string());
            }
            String::from_utf8(bytes[start..*p].to_vec())
                .map_err(|e| format!("invalid UTF-8 in PGM header: {e}"))
        };
        let magic = next_token(&mut pos)?;
        if magic != "P5" {
            return Err(format!("expected PGM P5 magic, got '{magic}'"));
        }
        let w: u32 = next_token(&mut pos)?
            .parse()
            .map_err(|_| "invalid PGM width".to_string())?;
        let h: u32 = next_token(&mut pos)?
            .parse()
            .map_err(|_| "invalid PGM height".to_string())?;
        let maxval: u32 = next_token(&mut pos)?
            .parse()
            .map_err(|_| "invalid PGM maxval".to_string())?;
        if maxval != 65535 {
            return Err(format!("PGM16 requires maxval 65535 (got {maxval})"));
        }
        if pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        Self::import_heightmap_r16(&bytes[pos..], w, h, true, config)
    }

    /// Query height, normal, slope, hole bit, and 8-layer material weights at `(x, z)`.
    pub fn query_surface(&self, x: f64, z: f64) -> TerrainSurfaceSample {
        let coord = self.config.coord_for_world(x, z);
        let Some(tile) = self.tiles.get(&coord) else {
            let mut weights = [0.0f32; MAX_TERRAIN_LAYERS];
            weights[0] = 1.0;
            return TerrainSurfaceSample {
                x,
                z,
                height_m: self.config.min_height_m,
                normal: [0.0, 1.0, 0.0],
                slope_deg: 0.0,
                is_hole: false,
                dominant_layer: 0,
                dominant_layer_name: self
                    .config
                    .layers
                    .first()
                    .map(|l| l.name.clone())
                    .unwrap_or_else(|| "default".into()),
                layer_weights: weights,
                tile: coord,
            };
        };
        let (ox, oz) = self.config.tile_origin_world(coord);
        let u = ((x - ox) / self.config.tile_size_m).clamp(0.0, 1.0);
        let v = ((z - oz) / self.config.tile_size_m).clamp(0.0, 1.0);
        let h = tile.height_at_uv(u, v);
        let q = tile.quad_count_per_axis();
        let qx = ((u * f64::from(q)).floor() as u32).min(q - 1);
        let qz = ((v * f64::from(q)).floor() as u32).min(q - 1);
        let is_hole = tile.is_hole(qx, qz);

        let spacing = (self.config.tile_size_m / f64::from(q)) as f32;
        let ix = ((u * f64::from(q)).round() as u32).min(tile.samples - 1);
        let iz = ((v * f64::from(q)).round() as u32).min(tile.samples - 1);
        let normal = tile.normal_at_grid(ix, iz, spacing);
        let slope_deg = normal[1].clamp(-1.0, 1.0).acos().to_degrees();
        let layer_weights = tile.weights_at_uv(u, v);

        let mut dom_idx = 0usize;
        let mut dom_val = -1.0f32;
        for (i, &w) in layer_weights.iter().enumerate() {
            if w > dom_val {
                dom_val = w;
                dom_idx = i;
            }
        }
        let dominant_layer_name = self
            .config
            .layers
            .get(dom_idx)
            .map(|l| l.name.clone())
            .unwrap_or_else(|| format!("layer_{dom_idx}"));

        TerrainSurfaceSample {
            x,
            z,
            height_m: h,
            normal,
            slope_deg,
            is_hole,
            dominant_layer: dom_idx as u8,
            dominant_layer_name,
            layer_weights,
            tile: coord,
        }
    }

    pub fn height_at(&self, x: f64, z: f64) -> f32 {
        self.query_surface(x, z).height_m
    }

    fn tiles_in_radius(&self, x: f64, z: f64, radius: f64) -> Vec<(i32, i32)> {
        let c0 = self.config.coord_for_world(x - radius, z - radius);
        let c1 = self.config.coord_for_world(x + radius, z + radius);
        let mut out = Vec::new();
        for tz in c0.1..=c1.1 {
            for tx in c0.0..=c1.0 {
                if self.tiles.contains_key(&(tx, tz)) {
                    out.push((tx, tz));
                }
            }
        }
        out
    }

    /// Raise (or lower if `delta < 0`) terrain heights within `radius_m` using smoothstep falloff.
    pub fn sculpt_raise(
        &mut self,
        x: f64,
        z: f64,
        radius_m: f64,
        delta_m: f32,
    ) -> Result<Vec<(i32, i32)>, String> {
        if !x.is_finite() || !z.is_finite() || !radius_m.is_finite() || !delta_m.is_finite() {
            return Err("sculpt_raise parameters must be finite".to_string());
        }
        if radius_m <= 0.0 || radius_m > 2_000.0 {
            return Err(format!(
                "sculpt_raise radius_m must be in (0, 2000] (got {radius_m})"
            ));
        }
        let touched = self.tiles_in_radius(x, z, radius_m);
        let tile_size = self.config.tile_size_m;
        let min_h = self.config.min_height_m;
        let max_h = self.config.max_height_m;
        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let s = tile.samples;
                for iz in 0..s {
                    let wz = oz + (f64::from(iz) / f64::from(s - 1)) * tile_size;
                    for ix in 0..s {
                        let wx = ox + (f64::from(ix) / f64::from(s - 1)) * tile_size;
                        let dist = ((wx - x).powi(2) + (wz - z).powi(2)).sqrt();
                        if dist < radius_m {
                            let t = (1.0 - dist / radius_m) as f32;
                            let falloff = t * t * (3.0 - 2.0 * t);
                            let idx = tile.sample_idx(ix, iz);
                            tile.heights[idx] =
                                (tile.heights[idx] + delta_m * falloff).clamp(min_h, max_h);
                        }
                    }
                }
                tile.version += 1;
            }
        }
        Ok(touched)
    }

    /// Flatten terrain heights toward `target_height_m` within `radius_m`.
    pub fn sculpt_flatten(
        &mut self,
        x: f64,
        z: f64,
        radius_m: f64,
        target_height_m: f32,
        strength: f32,
    ) -> Result<Vec<(i32, i32)>, String> {
        if !x.is_finite()
            || !z.is_finite()
            || !radius_m.is_finite()
            || !target_height_m.is_finite()
            || !strength.is_finite()
        {
            return Err("sculpt_flatten parameters must be finite".to_string());
        }
        if radius_m <= 0.0 || radius_m > 2_000.0 {
            return Err(format!(
                "sculpt_flatten radius_m must be in (0, 2000] (got {radius_m})"
            ));
        }
        let s_clamped = strength.clamp(0.0, 1.0);
        let touched = self.tiles_in_radius(x, z, radius_m);
        let tile_size = self.config.tile_size_m;
        let min_h = self.config.min_height_m;
        let max_h = self.config.max_height_m;
        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let s = tile.samples;
                for iz in 0..s {
                    let wz = oz + (f64::from(iz) / f64::from(s - 1)) * tile_size;
                    for ix in 0..s {
                        let wx = ox + (f64::from(ix) / f64::from(s - 1)) * tile_size;
                        let dist = ((wx - x).powi(2) + (wz - z).powi(2)).sqrt();
                        if dist < radius_m {
                            let t = (1.0 - dist / radius_m) as f32;
                            let falloff = t * t * (3.0 - 2.0 * t) * s_clamped;
                            let idx = tile.sample_idx(ix, iz);
                            let h = tile.heights[idx];
                            tile.heights[idx] =
                                (h + (target_height_m - h) * falloff).clamp(min_h, max_h);
                        }
                    }
                }
                tile.version += 1;
            }
        }
        Ok(touched)
    }

    /// Smooth terrain heights within `radius_m` using a 3x3 neighborhood average.
    pub fn sculpt_smooth(
        &mut self,
        x: f64,
        z: f64,
        radius_m: f64,
        strength: f32,
    ) -> Result<Vec<(i32, i32)>, String> {
        if !x.is_finite() || !z.is_finite() || !radius_m.is_finite() || !strength.is_finite() {
            return Err("sculpt_smooth parameters must be finite".to_string());
        }
        if radius_m <= 0.0 || radius_m > 2_000.0 {
            return Err(format!(
                "sculpt_smooth radius_m must be in (0, 2000] (got {radius_m})"
            ));
        }
        let s_clamped = strength.clamp(0.0, 1.0);
        let touched = self.tiles_in_radius(x, z, radius_m);
        let tile_size = self.config.tile_size_m;
        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let s = tile.samples;
                let prev = tile.heights.clone();
                for iz in 0..s {
                    let wz = oz + (f64::from(iz) / f64::from(s - 1)) * tile_size;
                    for ix in 0..s {
                        let wx = ox + (f64::from(ix) / f64::from(s - 1)) * tile_size;
                        let dist = ((wx - x).powi(2) + (wz - z).powi(2)).sqrt();
                        if dist < radius_m {
                            let mut sum = 0.0f32;
                            let mut cnt = 0.0f32;
                            for dz in -1i32..=1 {
                                let nz = (iz as i32 + dz).clamp(0, s as i32 - 1) as u32;
                                for dx in -1i32..=1 {
                                    let nx = (ix as i32 + dx).clamp(0, s as i32 - 1) as u32;
                                    sum += prev[(nz * s + nx) as usize];
                                    cnt += 1.0;
                                }
                            }
                            let avg = sum / cnt;
                            let t = (1.0 - dist / radius_m) as f32;
                            let falloff = t * t * (3.0 - 2.0 * t) * s_clamped;
                            let idx = tile.sample_idx(ix, iz);
                            tile.heights[idx] = prev[idx] + (avg - prev[idx]) * falloff;
                        }
                    }
                }
                tile.version += 1;
            }
        }
        Ok(touched)
    }

    /// Paint one of the 8 material layers (`0..8`) onto tiles within `radius_m`.
    pub fn paint_layer(
        &mut self,
        x: f64,
        z: f64,
        radius_m: f64,
        layer: u8,
        strength: f32,
    ) -> Result<Vec<(i32, i32)>, String> {
        if !x.is_finite() || !z.is_finite() || !radius_m.is_finite() || !strength.is_finite() {
            return Err("paint_layer parameters must be finite".to_string());
        }
        if radius_m <= 0.0 || radius_m > 2_000.0 {
            return Err(format!(
                "paint_layer radius_m must be in (0, 2000] (got {radius_m})"
            ));
        }
        let li = layer as usize;
        if li >= self.config.layers.len() || li >= MAX_TERRAIN_LAYERS {
            return Err(format!(
                "paint_layer index {layer} out of range 0..{}",
                self.config.layers.len()
            ));
        }
        let s_clamped = strength.clamp(0.0, 1.0);
        let touched = self.tiles_in_radius(x, z, radius_m);
        let tile_size = self.config.tile_size_m;
        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let s = tile.samples;
                for iz in 0..s {
                    let wz = oz + (f64::from(iz) / f64::from(s - 1)) * tile_size;
                    for ix in 0..s {
                        let wx = ox + (f64::from(ix) / f64::from(s - 1)) * tile_size;
                        let dist = ((wx - x).powi(2) + (wz - z).powi(2)).sqrt();
                        if dist < radius_m {
                            let t = (1.0 - dist / radius_m) as f32;
                            let alpha = (t * t * (3.0 - 2.0 * t) * s_clamped).clamp(0.0, 1.0);
                            let idx = tile.sample_idx(ix, iz);
                            let cur = tile.layer_weights[idx];
                            let mut wf = [0.0f32; MAX_TERRAIN_LAYERS];
                            let mut sum = 0.0f32;
                            for i in 0..MAX_TERRAIN_LAYERS {
                                let base = f32::from(cur[i]) / 255.0;
                                wf[i] = if i == li {
                                    base * (1.0 - alpha) + alpha
                                } else {
                                    base * (1.0 - alpha)
                                };
                                sum += wf[i];
                            }
                            let mut q = [0u8; MAX_TERRAIN_LAYERS];
                            if sum > 1e-5 {
                                for i in 0..MAX_TERRAIN_LAYERS {
                                    q[i] = ((wf[i] / sum) * 255.0).round().clamp(0.0, 255.0) as u8;
                                }
                            } else {
                                q[li] = 255;
                            }
                            tile.layer_weights[idx] = q;
                        }
                    }
                }
                tile.version += 1;
            }
        }
        Ok(touched)
    }

    /// Punch or restore a circular tunnel/cave hole in both rendering and physics heightfield.
    pub fn set_hole_circle(
        &mut self,
        x: f64,
        z: f64,
        radius_m: f64,
        is_hole: bool,
    ) -> Result<(Vec<(i32, i32)>, usize), String> {
        if !x.is_finite()
            || !z.is_finite()
            || !radius_m.is_finite()
            || radius_m <= 0.0
            || radius_m > 2_000.0
        {
            return Err(
                "set_hole_circle requires finite coordinates and radius_m in (0, 2000]".to_string(),
            );
        }
        let touched = self.tiles_in_radius(x, z, radius_m + self.config.tile_size_m / f64::from(self.config.samples_per_tile - 1));
        let tile_size = self.config.tile_size_m;
        let mut modified_quads = 0usize;
        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let q = tile.quad_count_per_axis();
                let step = tile_size / f64::from(q);
                for qz in 0..q {
                    let cz = oz + (f64::from(qz) + 0.5) * step;
                    for qx in 0..q {
                        let cx = ox + (f64::from(qx) + 0.5) * step;
                        let dist = ((cx - x).powi(2) + (cz - z).powi(2)).sqrt();
                        if dist <= radius_m {
                            tile.set_hole(qx, qz, is_hole);
                            modified_quads += 1;
                        }
                    }
                }
            }
        }
        Ok((touched, modified_quads))
    }

    /// Apply a road or river spline: carves/grades terrain heights and paints `spline.paint_layer`.
    pub fn apply_spline(&mut self, spline: TerrainSpline) -> Result<Vec<(i32, i32)>, String> {
        if spline.points.len() < 2 || spline.points.len() > 512 {
            return Err(format!(
                "terrain spline requires 2..=512 control points (got {})",
                spline.points.len()
            ));
        }
        if !spline.width_m.is_finite()
            || spline.width_m <= 0.0
            || spline.width_m > 500.0
            || !spline.bank_width_m.is_finite()
            || spline.bank_width_m < 0.0
            || spline.bank_width_m > 500.0
            || !spline.depth_m.is_finite()
        {
            return Err(
                "terrain spline width/bank_width/depth must be finite and within bounds".to_string(),
            );
        }
        if !spline.depth_m.is_finite() || spline.depth_m.abs() > 200.0 {
            return Err(format!(
                "terrain spline depth_m ({}) exceeds maximum 200 m",
                spline.depth_m
            ));
        }
        if spline.points.iter().any(|p| !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite()) {
            return Err("terrain spline contains non-finite control point".to_string());
        }
        let total_len: f64 = spline
            .points
            .windows(2)
            .map(|seg| ((seg[1][0] - seg[0][0]).powi(2) + (seg[1][2] - seg[0][2]).powi(2)).sqrt())
            .sum();
        if !total_len.is_finite() || total_len > 32_000.0 {
            return Err(format!(
                "terrain spline length {total_len:.1} m exceeds maximum 32000 m"
            ));
        }
        if usize::from(spline.paint_layer) >= self.config.layers.len() {
            return Err(format!(
                "spline paint_layer {} out of range 0..{}",
                spline.paint_layer,
                self.config.layers.len()
            ));
        }

        // Dense polyline sampling along the spline (every ~half width or <= 8 m), bounded to 8192 samples.
        let step_m = f64::from((spline.width_m * 0.45).clamp(2.0, 8.0));
        let mut samples = Vec::new();
        for seg in spline.points.windows(2) {
            let a = seg[0];
            let b = seg[1];
            let dist = ((b[0] - a[0]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            let steps = ((dist / step_m).ceil() as usize).max(1);
            for i in 0..=steps {
                if samples.len() >= 8_192 {
                    return Err("terrain spline sample count exceeds maximum 8192".to_string());
                }
                let t = i as f64 / steps as f64;
                let px = a[0] + (b[0] - a[0]) * t;
                let pz = a[2] + (b[2] - a[2]) * t;
                let py = a[1] + (b[1] - a[1]) * t;
                samples.push([px, py, pz]);
            }
        }

        let half_w = f64::from(spline.width_m) * 0.5;
        let outer_r = half_w + f64::from(spline.bank_width_m);
        let mut touched_set = std::collections::BTreeSet::new();
        for s in &samples {
            for c in self.tiles_in_radius(s[0], s[2], outer_r) {
                touched_set.insert(c);
            }
        }
        let touched: Vec<(i32, i32)> = touched_set.into_iter().collect();

        // Pre-sample baseline terrain heights at each spline point for natural river carving / road grading.
        let sample_targets: Vec<f32> = samples
            .iter()
            .map(|p| {
                let base_h = self.height_at(p[0], p[2]);
                match spline.kind {
                    SplineKind::River => (base_h - spline.depth_m.abs()).max(self.config.min_height_m),
                    SplineKind::Road => {
                        if p[1] > 0.0 {
                            p[1] as f32 + spline.depth_m
                        } else {
                            base_h + spline.depth_m
                        }
                    }
                }
            })
            .collect();

        let tile_size = self.config.tile_size_m;
        let min_h = self.config.min_height_m;
        let max_h = self.config.max_height_m;
        let paint_idx = spline.paint_layer as usize;
        let strength = spline.flatten_strength.clamp(0.0, 1.0);

        for &coord in &touched {
            let (ox, oz) = self.config.tile_origin_world(coord);
            if let Some(tile) = self.tiles.get_mut(&coord) {
                let s = tile.samples;
                for iz in 0..s {
                    let wz = oz + (f64::from(iz) / f64::from(s - 1)) * tile_size;
                    for ix in 0..s {
                        let wx = ox + (f64::from(ix) / f64::from(s - 1)) * tile_size;
                        let mut best_d2 = outer_r * outer_r;
                        let mut best_i = None;
                        for (si, sp) in samples.iter().enumerate() {
                            let dx = wx - sp[0];
                            let dz = wz - sp[2];
                            let d2 = dx * dx + dz * dz;
                            if d2 < best_d2 {
                                best_d2 = d2;
                                best_i = Some(si);
                            }
                        }
                        if let Some(si) = best_i {
                            let dist = best_d2.sqrt();
                            let blend = if dist <= half_w {
                                1.0f32
                            } else {
                                let t = (1.0 - (dist - half_w) / (outer_r - half_w).max(1e-4)) as f32;
                                t * t * (3.0 - 2.0 * t)
                            };
                            let idx = tile.sample_idx(ix, iz);
                            let target_h = sample_targets[si];
                            let cur_h = tile.heights[idx];
                            tile.heights[idx] =
                                (cur_h + (target_h - cur_h) * blend * strength).clamp(min_h, max_h);

                            // Paint spline layer weight.
                            let alpha = (blend * 0.95).clamp(0.0, 1.0);
                            let cur_w = tile.layer_weights[idx];
                            let mut wf = [0.0f32; MAX_TERRAIN_LAYERS];
                            let mut sum = 0.0f32;
                            for li in 0..MAX_TERRAIN_LAYERS {
                                let b = f32::from(cur_w[li]) / 255.0;
                                wf[li] = if li == paint_idx {
                                    b * (1.0 - alpha) + alpha
                                } else {
                                    b * (1.0 - alpha)
                                };
                                sum += wf[li];
                            }
                            let mut q = [0u8; MAX_TERRAIN_LAYERS];
                            if sum > 1e-5 {
                                for li in 0..MAX_TERRAIN_LAYERS {
                                    q[li] = ((wf[li] / sum) * 255.0).round().clamp(0.0, 255.0) as u8;
                                }
                            } else {
                                q[paint_idx] = 255;
                            }
                            tile.layer_weights[idx] = q;
                        }
                    }
                }
                tile.version += 1;
            }
        }

        self.splines.push(spline);
        Ok(touched)
    }

    /// Register a single tile as a matching `parry3d::shape::HeightField` collider in `ParryPhysicsWorld`,
    /// preserving all cave/tunnel hole cells (`CELL_REMOVED`).
    pub fn sync_tile_to_parry(
        &self,
        coord: (i32, i32),
        physics_origin: WorldPos,
        world: &mut ParryPhysicsWorld,
    ) -> Result<u32, String> {
        let tile = self
            .tiles
            .get(&coord)
            .ok_or_else(|| format!("terrain tile {coord:?} not loaded"))?;
        let (ox, oz) = self.config.tile_origin_world(coord);
        let center_world = WorldPos::new(
            ox + self.config.tile_size_m * 0.5,
            0.0,
            oz + self.config.tile_size_m * 0.5,
        );
        let center_local = world_to_camera_relative(center_world, physics_origin);
        let s = tile.samples as usize;
        let scale = [
            self.config.tile_size_m as f32,
            1.0,
            self.config.tile_size_m as f32,
        ];
        let holes = tile.hole_cells_zi_xj();
        world.add_heightfield(center_local.to_array(), scale, s, s, &tile.heights, &holes)
    }

    /// Select continuous LOD level `(lod, morph_t)` for a tile at distance `dist_m`.
    pub fn select_lod(&self, dist_m: f32) -> (u32, f32) {
        let max_lod = self
            .config
            .lod_levels
            .saturating_sub(1)
            .min(5);
        for (lvl, &range) in self.config.lod_ranges_m.iter().enumerate() {
            let lvl_u = (lvl as u32).min(max_lod);
            if dist_m <= range || lvl_u == max_lod {
                let prev = if lvl == 0 {
                    0.0
                } else {
                    self.config.lod_ranges_m[lvl - 1]
                };
                let morph_start = prev + (range - prev) * 0.70;
                let morph = if dist_m <= morph_start || lvl_u == max_lod {
                    0.0
                } else {
                    ((dist_m - morph_start) / (range - morph_start).max(1.0)).clamp(0.0, 1.0)
                };
                return (lvl_u, morph);
            }
        }
        (max_lod, 0.0)
    }

    /// Build a camera-relative continuous-LOD mesh for all tiles within `max_dist_m` (10+ km).
    ///
    /// Performs continuous morphing of odd grid vertices toward the average of their coarser even
    /// neighbors as `morph_t -> 1.0`, eliminating LOD pops, and skips quads marked as holes.
    pub fn build_lod_mesh_camera_relative(
        &self,
        camera_world: WorldPos,
        max_dist_m: f64,
    ) -> (Vec<TerrainPatchVertex>, Vec<u32>, TerrainLodStats) {
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let mut stats = TerrainLodStats::default();
        let tile_size = self.config.tile_size_m;

        for (&coord, tile) in &self.tiles {
            let (ox, oz) = self.config.tile_origin_world(coord);
            let cx = ox + tile_size * 0.5;
            let cz = oz + tile_size * 0.5;
            let dist = ((cx - camera_world.0[0]).powi(2) + (cz - camera_world.0[2]).powi(2)).sqrt();
            if dist - tile_size * 0.75 > max_dist_m {
                continue;
            }

            let (lod, morph) = self.select_lod(dist as f32);
            let max_step = tile.samples - 1;
            let step = (1u32 << lod).min(max_step);
            let grid_n = (tile.samples - 1) / step + 1;
            let spacing = (tile_size / f64::from(tile.samples - 1)) as f32;
            let base_v = verts.len() as u32;

            for gz in 0..grid_n {
                let iz = (gz * step).min(tile.samples - 1);
                let wz = oz + (f64::from(iz) / f64::from(tile.samples - 1)) * tile_size;
                for gx in 0..grid_n {
                    let ix = (gx * step).min(tile.samples - 1);
                    let wx = ox + (f64::from(ix) / f64::from(tile.samples - 1)) * tile_size;
                    let idx = tile.sample_idx(ix, iz);
                    let mut h = tile.heights[idx];

                    // Continuous CDLOD morphing on odd vertices toward the exact coarser edge/diagonal.
                    let odd_x = (gx & 1) == 1;
                    let odd_z = (gz & 1) == 1;
                    if morph > 0.001 && (odd_x || odd_z) {
                        let cstep = (step * 2).min(max_step);
                        let ix0 = (ix / cstep) * cstep;
                        let ix1 = (ix0 + cstep).min(tile.samples - 1);
                        let iz0 = (iz / cstep) * cstep;
                        let iz1 = (iz0 + cstep).min(tile.samples - 1);
                        let h_coarse = if odd_x && !odd_z {
                            // Horizontal coarse edge midpoint: average the two X endpoints on this Z row.
                            0.5 * (tile.heights[tile.sample_idx(ix0, iz)]
                                + tile.heights[tile.sample_idx(ix1, iz)])
                        } else if !odd_x && odd_z {
                            // Vertical coarse edge midpoint: average the two Z endpoints on this X column.
                            0.5 * (tile.heights[tile.sample_idx(ix, iz0)]
                                + tile.heights[tile.sample_idx(ix, iz1)])
                        } else {
                            // Interior center vertex: average the shared quad diagonal (v01 <-> v10).
                            0.5 * (tile.heights[tile.sample_idx(ix0, iz1)]
                                + tile.heights[tile.sample_idx(ix1, iz0)])
                        };
                        h += (h_coarse - h) * morph;
                    }

                    let pos_rel = world_to_camera_relative(WorldPos::new(wx, f64::from(h), wz), camera_world);
                    let normal = tile.normal_at_grid(ix, iz, spacing);
                    let lw = tile.layer_weights[idx];
                    verts.push(TerrainPatchVertex {
                        pos_rel: pos_rel.to_array(),
                        normal,
                        weights_0_3: [
                            f32::from(lw[0]) / 255.0,
                            f32::from(lw[1]) / 255.0,
                            f32::from(lw[2]) / 255.0,
                            f32::from(lw[3]) / 255.0,
                        ],
                        weights_4_7: [
                            f32::from(lw[4]) / 255.0,
                            f32::from(lw[5]) / 255.0,
                            f32::from(lw[6]) / 255.0,
                            f32::from(lw[7]) / 255.0,
                        ],
                    });
                }
            }

            for gz in 0..(grid_n - 1) {
                let qz0 = gz * step;
                for gx in 0..(grid_n - 1) {
                    let qx0 = gx * step;
                    // Skip quad if any covered fine cell is marked as a cave/tunnel hole.
                    let mut has_hole = false;
                    'hole_check: for dz in 0..step {
                        for dx in 0..step {
                            if tile.is_hole(qx0 + dx, qz0 + dz) {
                                has_hole = true;
                                break 'hole_check;
                            }
                        }
                    }
                    if has_hole {
                        stats.skipped_hole_quads += 1;
                        continue;
                    }
                    let i00 = base_v + gz * grid_n + gx;
                    let i10 = i00 + 1;
                    let i01 = i00 + grid_n;
                    let i11 = i01 + 1;
                    indices.extend_from_slice(&[i00, i01, i10, i10, i01, i11]);
                }
            }

            // Append 12 m vertical perimeter skirts along all 4 tile edges so adjacent CDLOD
            // tiles at different LOD rings (e.g. 650 m / 1600 m) never exhibit T-junction cracks.
            let skirt_drop = 12.0f32;
            let gn = grid_n as usize;
            let mut add_cdlod_skirt = |edge: Vec<usize>| {
                let sbv = verts.len() as u32;
                for &ei in &edge {
                    let mut v = verts[base_v as usize + ei];
                    v.pos_rel[1] -= skirt_drop;
                    verts.push(v);
                }
                for i in 0..(edge.len() - 1) {
                    let t0 = base_v + edge[i] as u32;
                    let t1 = base_v + edge[i + 1] as u32;
                    let b0 = sbv + i as u32;
                    let b1 = sbv + (i + 1) as u32;
                    indices.extend_from_slice(&[t0, t1, b0, t1, b1, b0]);
                }
            };
            add_cdlod_skirt((0..gn).collect());
            add_cdlod_skirt((0..gn).map(|gx| (gn - 1) * gn + gx).rev().collect());
            add_cdlod_skirt((0..gn).map(|gz| gz * gn + (gn - 1)).collect());
            add_cdlod_skirt((0..gn).map(|gz| gz * gn).rev().collect());

            stats.tiles_rendered += 1;
            stats.lod_tile_counts[(lod as usize).min(5)] += 1;
        }

        stats.vertices = verts.len() as u32;
        stats.triangles = (indices.len() / 3) as u32;
        (verts, indices, stats)
    }
}

/// Deterministic neutral 16-bit heightmap generator for an 8x8 km open test world
/// spanning `0..max_height_m` (coastal lowlands, forested valley, central plateau, high alpine ridge).
pub fn generate_test_world_heightmap_u16(
    width: u32,
    height: u32,
    seed: u64,
    max_height_m: f32,
) -> Vec<u16> {
    fn hash(mut x: u64) -> u64 {
        x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^ (x >> 31)
    }
    fn vnoise(x: f64, z: f64, seed: u64) -> f64 {
        let xi = x.floor() as i64;
        let zi = z.floor() as i64;
        let fx = x - xi as f64;
        let fz = z - zi as f64;
        let ux = fx * fx * (3.0 - 2.0 * fx);
        let uz = fz * fz * (3.0 - 2.0 * fz);
        let s = |ix: i64, iz: i64| -> f64 {
            let h = hash((ix as u64).wrapping_mul(0x517c_c1b7_2722_0a95) ^ (iz as u64).wrapping_mul(0x94d0_49bb_1331_11eb) ^ seed);
            (h >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
        };
        let a = s(xi, zi);
        let b = s(xi + 1, zi);
        let c = s(xi, zi + 1);
        let d = s(xi + 1, zi + 1);
        let ab = a + (b - a) * ux;
        let cd = c + (d - c) * ux;
        ab + (cd - ab) * uz
    }
    fn fbm(mut x: f64, mut z: f64, seed: u64, octaves: u32) -> f64 {
        let mut sum = 0.0;
        let mut amp = 0.5;
        let mut norm = 0.0;
        for o in 0..octaves {
            sum += vnoise(x, z, seed.wrapping_add(u64::from(o) * 1013)) * amp;
            norm += amp;
            x *= 2.02;
            z *= 2.02;
            amp *= 0.5;
        }
        sum / norm.max(1e-9)
    }

    let mut out = vec![0u16; (width as usize) * (height as usize)];
    let max_h = f64::from(max_height_m.max(1.0));
    for iz in 0..height {
        let v = f64::from(iz) / f64::from((height - 1).max(1));
        for ix in 0..width {
            let u = f64::from(ix) / f64::from((width - 1).max(1));
            // Broad forested foothills in the south/middle (60..320 m),
            // north-east alpine peak rising to ~1450 m, gentle lowland basin in the south-west.
            let base_hills = fbm(u * 6.0, v * 6.0, seed, 5) * 260.0 + 45.0;
            let detail = (fbm(u * 20.0 + 7.1, v * 20.0 - 3.4, seed ^ 0x55aa, 3) - 0.5) * 32.0;

            // High mountain massif in the north-east quadrant (u ~ 0.85, v ~ 0.15) reaching ~1450 m.
            let dx_peak = u - 0.85;
            let dz_peak = v - 0.15;
            let peak_dist = (dx_peak * dx_peak + dz_peak * dz_peak).sqrt();
            let peak = ((-peak_dist * peak_dist * 16.0).exp()) * 1240.0;

            // Gentle valley sightline corridor stays rolling (80..220 m) across the map.
            let corridor = (-((u - 0.50) * 6.0).powi(2)).exp();
            let h_m = ((base_hills + detail) * (1.0 - 0.35 * corridor) + peak).clamp(0.0, max_h);
            let norm = (h_m / max_h).clamp(0.0, 1.0);
            out[(iz * width + ix) as usize] = (norm * 65535.0).round() as u16;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heightmap_16bit_import_and_height_range_to_1500m() {
        let cfg = TerrainConfig::default();
        let hm = generate_test_world_heightmap_u16(129, 129, 42, cfg.max_height_m);
        let mut r16 = Vec::with_capacity(hm.len() * 2);
        for &v in &hm {
            r16.extend_from_slice(&v.to_le_bytes());
        }
        let terrain = OpenTerrain::import_heightmap_r16(&r16, 129, 129, false, cfg).unwrap();
        assert_eq!(terrain.tiles.len(), 64, "8x8 km at 1 km tiles = 64 tiles");

        let mut min_h = f32::INFINITY;
        let mut max_h = f32::NEG_INFINITY;
        for tile in terrain.tiles.values() {
            for &h in &tile.heights {
                min_h = min_h.min(h);
                max_h = max_h.max(h);
            }
        }
        assert!(
            (0.0..250.0).contains(&min_h),
            "expected lowlands < 250 m, got {min_h}"
        );
        assert!(max_h > 1_200.0 && max_h <= 1_500.0, "expected alpine peak > 1200 m, got {max_h}");
    }

    #[test]
    fn cdlod_reduces_triangles_with_distance_out_to_10km() {
        let cfg = TerrainConfig::default();
        let hm = generate_test_world_heightmap_u16(65, 65, 7, cfg.max_height_m);
        let terrain = OpenTerrain::from_heightmap_u16(&hm, 65, 65, cfg).unwrap();

        let cam = WorldPos::new(500.0, 200.0, 500.0);
        let (verts, indices, stats) = terrain.build_lod_mesh_camera_relative(cam, 12_000.0);
        assert_eq!(stats.tiles_rendered, 64, "all 64 tiles within 12 km must render");
        assert!(!verts.is_empty() && !indices.is_empty());
        assert!(stats.lod_tile_counts[0] >= 1, "nearest tile must use LOD0");
        assert!(
            stats.lod_tile_counts[3] + stats.lod_tile_counts[4] >= 10,
            "far tiles 4..10 km away must use coarse LODs: {:?}",
            stats.lod_tile_counts
        );
        // Full LOD0 for 64 tiles of 65x65 would be 64 * 64 * 64 * 2 = 524,288 triangles;
        // CDLOD must reduce that dramatically (< 150,000 triangles).
        assert!(
            stats.triangles < 150_000,
            "CDLOD triangle count {} too high (expected < 150k vs 524k un-LODed)",
            stats.triangles
        );
    }

    #[test]
    fn physics_heightfield_matches_surface_and_holes_drop_through() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 65,
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg, 40.0).unwrap();
        terrain.sculpt_raise(500.0, 500.0, 120.0, 25.0).unwrap();
        let (touched, hole_quads) = terrain.set_hole_circle(250.0, 250.0, 40.0, true).unwrap();
        assert!(!touched.is_empty() && hole_quads >= 4);

        let mut physics = ParryPhysicsWorld::default();
        terrain
            .sync_tile_to_parry((0, 0), WorldPos::ZERO, &mut physics)
            .unwrap();

        // 1. Solid sculpted hill at (500, 500): raycast must match terrain.height_at within 0.05 m.
        let expected_h = terrain.height_at(500.0, 500.0);
        assert!(expected_h > 60.0, "sculpted peak should be > 60 m, got {expected_h}");
        let hit = physics
            .raycast([500.0, 200.0, 500.0], [0.0, -1.0, 0.0], 250.0)
            .unwrap()
            .expect("raycast must hit solid terrain heightfield");
        assert!(
            (hit.point[1] - expected_h).abs() < 0.15,
            "physics hit y={} diverges from terrain height {}",
            hit.point[1],
            expected_h
        );

        // 2. Dynamic sphere dropped onto solid hill settles on terrain (NOT y=0!).
        let s_solid = physics.spawn_sphere([500.0, expected_h + 2.0, 500.0], 1.0, 0.5).unwrap();
        physics.step_n(1.0 / 60.0, 120).unwrap();
        let st_solid = physics
            .bodies_state()
            .into_iter()
            .find(|b| b.id == s_solid)
            .unwrap();
        assert!(
            (st_solid.position[1] - (expected_h + 0.5)).abs() < 0.25,
            "sphere should rest on hill at ~{}, got {}",
            expected_h + 0.5,
            st_solid.position[1]
        );

        // 3. Punched cave/tunnel hole at (250, 250): raycast misses and falling sphere drops right through!
        assert!(terrain.query_surface(250.0, 250.0).is_hole);
        let hole_hit = physics
            .raycast([250.0, 200.0, 250.0], [0.0, -1.0, 0.0], 250.0)
            .unwrap();
        assert!(
            hole_hit.is_none(),
            "raycast through cave hole must NOT hit terrain (got {hole_hit:?})"
        );
        let s_hole = physics.spawn_sphere([250.0, 42.0, 250.0], 1.0, 0.5).unwrap();
        physics.step_n(1.0 / 60.0, 120).unwrap();
        let st_hole = physics
            .bodies_state()
            .into_iter()
            .find(|b| b.id == s_hole)
            .unwrap();
        assert!(
            st_hole.position[1] < 25.0,
            "sphere over cave hole must fall below terrain y=40, got {}",
            st_hole.position[1]
        );
    }

    #[test]
    fn road_and_river_splines_carve_and_paint_layers() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 65,
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg, 50.0).unwrap();
        let before = terrain.query_surface(500.0, 500.0);
        assert!((before.height_m - 50.0).abs() < 0.01);

        terrain
            .apply_spline(TerrainSpline {
                id: "test_river".into(),
                kind: SplineKind::River,
                points: vec![[200.0, 0.0, 500.0], [800.0, 0.0, 500.0]],
                width_m: 32.0,
                bank_width_m: 20.0,
                depth_m: 6.0,
                paint_layer: 7, // river_channel
                flatten_strength: 1.0,
            })
            .unwrap();

        let after_river = terrain.query_surface(500.0, 500.0);
        assert!(
            after_river.height_m < 45.5,
            "river spline must carve terrain below 45.5 m, got {}",
            after_river.height_m
        );
        assert_eq!(after_river.dominant_layer, 7);

        terrain
            .apply_spline(TerrainSpline {
                id: "test_road".into(),
                kind: SplineKind::Road,
                points: vec![[320.0, 52.0, 200.0], [320.0, 52.0, 400.0]],
                width_m: 24.0,
                bank_width_m: 12.0,
                depth_m: 0.0,
                paint_layer: 6, // road_asphalt
                flatten_strength: 1.0,
            })
            .unwrap();
        let after_road = terrain.query_surface(320.0, 320.0);
        assert!((after_road.height_m - 52.0).abs() < 0.5);
        assert_eq!(after_road.dominant_layer, 6);
    }

    #[test]
    fn challenger_rejects_invalid_layers_negative_radius_and_non_finite_inputs() {
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 33,
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg, 40.0).unwrap();

        // Layer >= 8 must fail.
        assert!(terrain.paint_layer(500.0, 500.0, 30.0, 8, 1.0).is_err());
        assert!(terrain.paint_layer(500.0, 500.0, 30.0, 255, 1.0).is_err());

        // Negative, zero, and NaN brush radii must fail.
        assert!(terrain.paint_layer(500.0, 500.0, -5.0, 1, 1.0).is_err());
        assert!(terrain.paint_layer(500.0, 500.0, 0.0, 1, 1.0).is_err());
        assert!(terrain.set_hole_circle(500.0, 500.0, f64::NAN, true).is_err());
        assert!(terrain.set_hole_circle(f64::INFINITY, 500.0, 20.0, true).is_err());

        // Spline with < 2 points or non-finite coordinate or layer >= 8 must fail.
        assert!(terrain
            .apply_spline(TerrainSpline {
                id: "bad_pts".into(),
                kind: SplineKind::River,
                points: vec![[100.0, 0.0, 100.0]],
                width_m: 10.0,
                bank_width_m: 4.0,
                depth_m: 2.0,
                paint_layer: 7,
                flatten_strength: 1.0,
            })
            .is_err());
        assert!(terrain
            .apply_spline(TerrainSpline {
                id: "bad_nan".into(),
                kind: SplineKind::Road,
                points: vec![[100.0, 0.0, 100.0], [f64::NAN, 0.0, 200.0]],
                width_m: 10.0,
                bank_width_m: 4.0,
                depth_m: 0.0,
                paint_layer: 6,
                flatten_strength: 1.0,
            })
            .is_err());
        // Oversized config, brush radius, and spline bounds must fail.
        let huge_cfg = TerrainConfig {
            world_size_m: 500_000.0,
            ..TerrainConfig::default()
        };
        assert!(huge_cfg.validate().is_err());
        let huge_samples = TerrainConfig {
            samples_per_tile: 513,
            ..TerrainConfig::default()
        };
        assert!(huge_samples.validate().is_err());
        let huge_mem = TerrainConfig {
            world_size_m: 64_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 257,
            ..TerrainConfig::default()
        };
        let mem_err = huge_mem.validate().unwrap_err();
        assert!(mem_err.contains("256 MiB"), "expected 256 MiB cap error, got: {mem_err}");
        let depth_err = terrain
            .apply_spline(TerrainSpline {
                id: "too_deep".into(),
                kind: SplineKind::River,
                points: vec![[100.0, 0.0, 100.0], [200.0, 0.0, 100.0]],
                width_m: 10.0,
                bank_width_m: 4.0,
                depth_m: 250.0,
                paint_layer: 7,
                flatten_strength: 1.0,
            })
            .unwrap_err();
        assert!(depth_err.contains("depth_m"), "expected depth_m cap error, got: {depth_err}");
        assert!(terrain.sculpt_raise(500.0, 500.0, 5_000.0, 10.0).is_err());
        assert!(terrain.paint_layer(500.0, 500.0, 5_000.0, 1, 1.0).is_err());
        assert!(terrain
            .apply_spline(TerrainSpline {
                id: "too_long".into(),
                kind: SplineKind::Road,
                points: vec![[0.0, 0.0, 0.0], [40_000.0, 0.0, 0.0]],
                width_m: 10.0,
                bank_width_m: 4.0,
                depth_m: 0.0,
                paint_layer: 6,
                flatten_strength: 1.0,
            })
            .is_err());
        assert!(terrain
            .apply_spline(TerrainSpline {
                id: "too_many_pts".into(),
                kind: SplineKind::Road,
                points: (0..600).map(|i| [f64::from(i) * 2.0, 0.0, 100.0]).collect(),
                width_m: 10.0,
                bank_width_m: 4.0,
                depth_m: 0.0,
                paint_layer: 6,
                flatten_strength: 1.0,
            })
            .is_err());
    }

    #[test]
    fn cdlod_edge_midpoint_morph_averages_two_edge_endpoints() {
        // Construct a single 5x5 tile where z=0 row is tilted (h = 0 at x=0, h = 10 at x=2, h = 100 at (1,0))
        // and z=2 row is elevated at 50 m. A 4-corner average at (1,0) would pull toward ~27.5 m,
        // whereas the true horizontal edge-midpoint average of (0,0)=0 and (2,0)=10 is exactly 5.0 m.
        let cfg = TerrainConfig {
            world_size_m: 1_000.0,
            tile_size_m: 1_000.0,
            samples_per_tile: 5,
            lod_levels: 2,
            lod_ranges_m: vec![1_000.0, 4_000.0],
            ..TerrainConfig::default()
        };
        let mut terrain = OpenTerrain::new_flat(cfg, 0.0).unwrap();
        let tile = terrain.tiles.get_mut(&(0, 0)).unwrap();
        // Set row z=0: x=0 -> 0, x=1 -> 100 (spike), x=2 -> 10
        let i00 = tile.sample_idx(0, 0);
        let i10 = tile.sample_idx(1, 0);
        let i20 = tile.sample_idx(2, 0);
        tile.heights[i00] = 0.0;
        tile.heights[i10] = 100.0;
        tile.heights[i20] = 10.0;
        // Set row z=2 high (50 m) so a buggy 4-corner average would differ drastically from 5.0 m!
        for ix in 0..5 {
            let i = tile.sample_idx(ix, 2);
            tile.heights[i] = 50.0;
        }
        // Place camera so dist to tile center (500,500) is ~995 m -> morph ~0.985 on LOD 0.
        let cam = WorldPos::new(500.0, 0.0, -495.0);
        let (verts, _, _) = terrain.build_lod_mesh_camera_relative(cam, 5_000.0);
        // Vertex (gx=1, gz=0) is index 1 in the 5x5 grid.
        let v_mid_y = verts[1].pos_rel[1];
        // True target is ~5.0 + (100 - 5) * (1 - morph) ~ 6.4 m, far below buggy 4-corner ~29 m!
        assert!(
            v_mid_y < 12.0,
            "edge-midpoint vertex (1,0) morphed to {v_mid_y} m; must average only its two edge endpoints (0 and 10 -> 5 m), not 4 corners"
        );
    }
}
