//! Terrain material splat maps and slope/height/curvature auto-layering rules.
//!
//! Supports up to [`MAX_SPLAT_LAYERS`] (8) blended material layers per terrain vertex with
//! smoothstep elevation/slope/curvature falloffs, deterministic world-space noise breakup,
//! height-based blending contrast (inspired by Unreal Landscape `LB_HeightBlend`), and
//! largest-remainder `u8` quantization so vertex weights always sum strictly to `255` (`1.0`).

use crate::heightmap::{SampleMode, TerrainSpec, TileCoord, TiledHeightmap};
use crate::noise::{fbm_2d, splitmix64, FbmConfig};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// Wire schema identifier for JSON splat rule documents.
pub const SPLAT_SCHEMA: &str = "aether.terrain.splat.v1";

/// Maximum number of material splat channels per terrain tile (matches `aether-render` GPU layout).
pub const MAX_SPLAT_LAYERS: usize = 8;

/// Optional world-space fBm breakup modulating an auto-layer's score before blending.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerNoiseMod {
    /// Spatial noise frequency in cycles per meter.
    pub frequency: f64,
    /// Modulation amplitude (`0.0..=1.0`, added centered around `0.0`).
    pub amplitude: f32,
    /// Number of fBm octaves (`1..=8`).
    pub octaves: u32,
    /// Per-layer seed offset mixed with the terrain seed.
    #[serde(default)]
    pub seed_offset: u64,
}

impl Default for LayerNoiseMod {
    fn default() -> Self {
        Self {
            frequency: 0.015,
            amplitude: 0.18,
            octaves: 3,
            seed_offset: 0,
        }
    }
}

/// Auto-layering rule for one terrain material splat channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplatLayerRule {
    /// Stable layer identifier (unique within a [`SplatRuleSet`]).
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Optional material asset path or GUID reference.
    #[serde(default)]
    pub material_id: Option<String>,
    /// Priority bias added when multiple layers compete (`-100..=100`).
    #[serde(default)]
    pub priority: i32,
    /// Inclusive elevation band `[min_m, max_m]` where this layer attains full height weight.
    pub height_range_m: [f32; 2],
    /// Smoothstep feather width in meters outside `height_range_m`.
    #[serde(default = "default_height_falloff")]
    pub height_falloff_m: f32,
    /// Inclusive slope band `[min_deg, max_deg]` in `0.0..=90.0`.
    pub slope_range_deg: [f32; 2],
    /// Smoothstep feather width in degrees outside `slope_range_deg`.
    #[serde(default = "default_slope_falloff")]
    pub slope_falloff_deg: f32,
    /// Optional normalized curvature band `[-1.0, 1.0]` (negative = concave valley, positive = convex ridge).
    #[serde(default)]
    pub curvature_range: Option<[f32; 2]>,
    /// Smoothstep feather width for `curvature_range`.
    #[serde(default = "default_curvature_falloff")]
    pub curvature_falloff: f32,
    /// Optional deterministic noise breakup to avoid artificial horizontal contour bands.
    #[serde(default)]
    pub noise_modulation: Option<LayerNoiseMod>,
    /// Height-blend elevation bias (`LB_HeightBlend` style offset, typically `-0.5..=0.5`).
    #[serde(default)]
    pub height_blend_bias: f32,
    /// Height-blend sharpness exponent (`>= 1.0`; higher values produce crisper material borders).
    #[serde(default = "default_blend_contrast")]
    pub height_blend_contrast: f32,
    /// Overall strength multiplier (`>= 0.0`).
    #[serde(default = "default_weight_mult")]
    pub weight_multiplier: f32,
    /// If true, auto-layering assigns weight `0` and the channel is reserved for manual painting.
    #[serde(default)]
    pub paint_only: bool,
}

fn default_height_falloff() -> f32 {
    12.0
}
fn default_slope_falloff() -> f32 {
    6.0
}
fn default_curvature_falloff() -> f32 {
    0.15
}
fn default_blend_contrast() -> f32 {
    4.0
}
fn default_weight_mult() -> f32 {
    1.0
}

/// Complete JSON-authored splat rule table for auto-layering a [`TiledHeightmap`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplatRuleSet {
    /// Must equal [`SPLAT_SCHEMA`] (`"aether.terrain.splat.v1"`).
    pub schema: String,
    /// Fallback layer index used when all auto-layer rules evaluate to zero weight.
    #[serde(default)]
    pub fallback_layer: usize,
    /// Ordered layer rules (`1..=MAX_SPLAT_LAYERS`).
    pub layers: Vec<SplatLayerRule>,
}

impl SplatRuleSet {
    /// Default 6-layer alpine forest palette matching natural elevation/slope/curvature bands.
    pub fn default_alpine_forest() -> Self {
        Self {
            schema: SPLAT_SCHEMA.to_string(),
            fallback_layer: 1,
            layers: vec![
                SplatLayerRule {
                    id: "riverbed_sand".into(),
                    name: "Riverbed Sand".into(),
                    material_id: Some("materials/terrain/riverbed_sand.mat".into()),
                    priority: 0,
                    height_range_m: [-50.0, 22.0],
                    height_falloff_m: 10.0,
                    slope_range_deg: [0.0, 20.0],
                    slope_falloff_deg: 6.0,
                    curvature_range: Some([-1.0, 0.15]),
                    curvature_falloff: 0.2,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.02,
                        amplitude: 0.12,
                        octaves: 3,
                        seed_offset: 101,
                    }),
                    height_blend_bias: -0.05,
                    height_blend_contrast: 3.5,
                    weight_multiplier: 1.0,
                    paint_only: false,
                },
                SplatLayerRule {
                    id: "forest_soil".into(),
                    name: "Forest Soil & Loam".into(),
                    material_id: Some("materials/terrain/forest_soil.mat".into()),
                    priority: 0,
                    height_range_m: [18.0, 220.0],
                    height_falloff_m: 20.0,
                    slope_range_deg: [0.0, 30.0],
                    slope_falloff_deg: 7.0,
                    curvature_range: Some([-1.0, 0.2]),
                    curvature_falloff: 0.2,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.012,
                        amplitude: 0.16,
                        octaves: 3,
                        seed_offset: 202,
                    }),
                    height_blend_bias: 0.0,
                    height_blend_contrast: 3.0,
                    weight_multiplier: 1.0,
                    paint_only: false,
                },
                SplatLayerRule {
                    id: "meadow_grass".into(),
                    name: "Meadow Grass".into(),
                    material_id: Some("materials/terrain/meadow_grass.mat".into()),
                    priority: 1,
                    height_range_m: [25.0, 180.0],
                    height_falloff_m: 18.0,
                    slope_range_deg: [0.0, 18.0],
                    slope_falloff_deg: 6.0,
                    curvature_range: None,
                    curvature_falloff: 0.15,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.016,
                        amplitude: 0.22,
                        octaves: 4,
                        seed_offset: 303,
                    }),
                    height_blend_bias: 0.08,
                    height_blend_contrast: 3.5,
                    weight_multiplier: 1.15,
                    paint_only: false,
                },
                SplatLayerRule {
                    id: "cliff_rock".into(),
                    name: "Granite Cliff Rock".into(),
                    material_id: Some("materials/terrain/cliff_rock.mat".into()),
                    priority: 4,
                    height_range_m: [-500.0, 4000.0],
                    height_falloff_m: 10.0,
                    slope_range_deg: [30.0, 90.0],
                    slope_falloff_deg: 7.0,
                    curvature_range: None,
                    curvature_falloff: 0.15,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.025,
                        amplitude: 0.15,
                        octaves: 3,
                        seed_offset: 404,
                    }),
                    height_blend_bias: 0.2,
                    height_blend_contrast: 6.0,
                    weight_multiplier: 1.35,
                    paint_only: false,
                },
                SplatLayerRule {
                    id: "highland_scree".into(),
                    name: "Highland Scree".into(),
                    material_id: Some("materials/terrain/highland_scree.mat".into()),
                    priority: 2,
                    height_range_m: [190.0, 340.0],
                    height_falloff_m: 25.0,
                    slope_range_deg: [0.0, 42.0],
                    slope_falloff_deg: 8.0,
                    curvature_range: Some([-0.2, 1.0]),
                    curvature_falloff: 0.25,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.018,
                        amplitude: 0.16,
                        octaves: 3,
                        seed_offset: 505,
                    }),
                    height_blend_bias: 0.05,
                    height_blend_contrast: 4.5,
                    weight_multiplier: 1.0,
                    paint_only: false,
                },
                SplatLayerRule {
                    id: "alpine_snow".into(),
                    name: "Alpine Snow".into(),
                    material_id: Some("materials/terrain/alpine_snow.mat".into()),
                    priority: 3,
                    height_range_m: [300.0, 4000.0],
                    height_falloff_m: 30.0,
                    slope_range_deg: [0.0, 36.0],
                    slope_falloff_deg: 7.0,
                    curvature_range: None,
                    curvature_falloff: 0.15,
                    noise_modulation: Some(LayerNoiseMod {
                        frequency: 0.01,
                        amplitude: 0.14,
                        octaves: 3,
                        seed_offset: 606,
                    }),
                    height_blend_bias: 0.15,
                    height_blend_contrast: 5.0,
                    weight_multiplier: 1.25,
                    paint_only: false,
                },
            ],
        }
    }

    /// Parse and validate a [`SplatRuleSet`] from JSON text.
    pub fn from_json(text: &str) -> Result<Self, Report> {
        let doc: Self = serde_json::from_str(text).map_err(|e| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_PARSE,
                    format!("failed to parse splat rule JSON: {e}"),
                )
                .with_span("splat"),
            )
        })?;
        let report = doc.validate();
        if !report.ok {
            return Err(report);
        }
        Ok(doc)
    }

    /// Serialize to formatted JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Validate all splat layer rules and return a coded `aether-diag` [`Report`].
    pub fn validate(&self) -> Report {
        let mut diags = Vec::new();
        if self.schema != SPLAT_SCHEMA {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCHEMA,
                    format!(
                        "unsupported splat schema '{}' (expected '{SPLAT_SCHEMA}')",
                        self.schema
                    ),
                )
                .with_span("schema"),
            );
        }
        if self.layers.is_empty() || self.layers.len() > MAX_SPLAT_LAYERS {
            diags.push(
                Diagnostic::new(
                    &codes::TER_LAYER_COUNT,
                    format!(
                        "splat layers count must be in 1..={MAX_SPLAT_LAYERS} (got {})",
                        self.layers.len()
                    ),
                )
                .with_span("layers"),
            );
        }
        if !self.layers.is_empty() && self.fallback_layer >= self.layers.len() {
            diags.push(
                Diagnostic::new(
                    &codes::TER_LAYER_INVALID,
                    format!(
                        "fallback_layer {} is out of bounds for {} layers",
                        self.fallback_layer,
                        self.layers.len()
                    ),
                )
                .with_span("fallback_layer"),
            );
        }

        let mut seen_ids = HashSet::new();
        for (i, layer) in self.layers.iter().enumerate() {
            let prefix = format!("layers[{i}]");
            if layer.id.trim().is_empty() {
                diags.push(
                    Diagnostic::new(&codes::TER_LAYER_INVALID, "layer id must not be empty")
                        .with_span(format!("{prefix}.id")),
                );
            } else if !seen_ids.insert(layer.id.as_str()) {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!("duplicate splat layer id '{}'", layer.id),
                    )
                    .with_span(format!("{prefix}.id")),
                );
            }
            if !layer.height_range_m[0].is_finite()
                || !layer.height_range_m[1].is_finite()
                || layer.height_range_m[0] > layer.height_range_m[1]
            {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' height_range_m must be finite with min <= max",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.height_range_m")),
                );
            }
            if !layer.height_falloff_m.is_finite() || layer.height_falloff_m < 0.0 {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' height_falloff_m must be finite and >= 0",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.height_falloff_m")),
                );
            }
            if !layer.slope_range_deg[0].is_finite()
                || !layer.slope_range_deg[1].is_finite()
                || layer.slope_range_deg[0] < 0.0
                || layer.slope_range_deg[1] > 90.0
                || layer.slope_range_deg[0] > layer.slope_range_deg[1]
            {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' slope_range_deg must be within 0..=90 with min <= max",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.slope_range_deg")),
                );
            }
            if !layer.slope_falloff_deg.is_finite() || layer.slope_falloff_deg < 0.0 {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' slope_falloff_deg must be finite and >= 0",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.slope_falloff_deg")),
                );
            }
            if let Some([cmin, cmax]) = layer.curvature_range {
                if !cmin.is_finite()
                    || !cmax.is_finite()
                    || cmin < -1.0
                    || cmax > 1.0
                    || cmin > cmax
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_LAYER_INVALID,
                            format!(
                                "layer '{}' curvature_range must be within -1..=1 with min <= max",
                                layer.id
                            ),
                        )
                        .with_span(format!("{prefix}.curvature_range")),
                    );
                }
            }
            if !layer.curvature_falloff.is_finite() || layer.curvature_falloff < 0.0 {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' curvature_falloff must be finite and >= 0",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.curvature_falloff")),
                );
            }
            if !layer.height_blend_bias.is_finite()
                || !layer.height_blend_contrast.is_finite()
                || layer.height_blend_contrast < 0.5
                || layer.height_blend_contrast > 32.0
            {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' height_blend_contrast must be finite and in 0.5..=32.0",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.height_blend_contrast")),
                );
            }
            if !layer.weight_multiplier.is_finite() || layer.weight_multiplier < 0.0 {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_INVALID,
                        format!(
                            "layer '{}' weight_multiplier must be finite and >= 0",
                            layer.id
                        ),
                    )
                    .with_span(format!("{prefix}.weight_multiplier")),
                );
            }
            if let Some(nm) = layer.noise_modulation {
                if !nm.frequency.is_finite()
                    || nm.frequency <= 0.0
                    || !nm.amplitude.is_finite()
                    || !(0.0..=1.0).contains(&nm.amplitude)
                    || nm.octaves == 0
                    || nm.octaves > 8
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_LAYER_INVALID,
                            format!(
                                "layer '{}' noise_modulation has invalid frequency, amplitude, or octaves",
                                layer.id
                            ),
                        )
                        .with_span(format!("{prefix}.noise_modulation")),
                    );
                }
            }
        }
        Report::from_diagnostics(diags)
    }

    /// Look up layer index by id.
    pub fn layer_index(&self, id: &str) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }
}

/// Quantized 8-channel material splat weights for one heightfield tile.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplatTile {
    /// Tile coordinate.
    pub coord: TileCoord,
    /// Samples per edge (matches [`crate::heightmap::HeightTile::resolution`]).
    pub resolution: u32,
    /// Quantized weights per vertex (`iz * resolution + ix`); every entry sums to `255`.
    pub weights: Vec<[u8; MAX_SPLAT_LAYERS]>,
}

impl SplatTile {
    /// Linear index into `weights`.
    #[inline]
    pub fn idx(&self, ix: u32, iz: u32) -> usize {
        (iz as usize) * (self.resolution as usize) + (ix as usize)
    }

    /// Read quantized weights at `(ix, iz)` clamped to tile bounds.
    #[inline]
    pub fn get_u8(&self, ix: u32, iz: u32) -> [u8; MAX_SPLAT_LAYERS] {
        let cx = ix.min(self.resolution - 1);
        let cz = iz.min(self.resolution - 1);
        self.weights[self.idx(cx, cz)]
    }
}

/// Tiled terrain splatmap synchronized with a [`TiledHeightmap`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SplatMap {
    /// Spatial spec copied from the owning heightmap.
    pub spec: TerrainSpec,
    /// Layer count (`1..=MAX_SPLAT_LAYERS`).
    pub layer_count: usize,
    /// Per-tile splat weights keyed by [`TileCoord`].
    pub tiles: BTreeMap<TileCoord, SplatTile>,
}

impl SplatMap {
    /// Evaluate continuous normalized auto-layer weights at world `(x, z)` directly from rules.
    pub fn evaluate_weights_at(
        heightmap: &TiledHeightmap,
        rules: &SplatRuleSet,
        x: f64,
        z: f64,
        seed: u64,
    ) -> [f32; MAX_SPLAT_LAYERS] {
        let surface = heightmap.sample_surface(x, z, SampleMode::Bilinear);
        let h = surface.height_m;
        let slope = surface.slope_deg;
        let curv = surface.curvature.normalized;

        let mut scores = [0.0f32; MAX_SPLAT_LAYERS];
        let mut max_score = 0.0f32;

        for (i, layer) in rules.layers.iter().take(MAX_SPLAT_LAYERS).enumerate() {
            if layer.paint_only || layer.weight_multiplier <= 0.0 {
                continue;
            }
            let w_h = band_weight(
                h,
                layer.height_range_m[0],
                layer.height_range_m[1],
                layer.height_falloff_m,
            );
            if w_h <= 0.0 {
                continue;
            }
            let w_s = band_weight(
                slope,
                layer.slope_range_deg[0],
                layer.slope_range_deg[1],
                layer.slope_falloff_deg,
            );
            if w_s <= 0.0 {
                continue;
            }
            let w_c = match layer.curvature_range {
                Some([cmin, cmax]) => band_weight(curv, cmin, cmax, layer.curvature_falloff),
                None => 1.0,
            };
            if w_c <= 0.0 {
                continue;
            }

            let mut score = w_h * w_s * w_c * layer.weight_multiplier;

            if let Some(nm) = layer.noise_modulation {
                let n = fbm_2d(
                    x,
                    z,
                    &FbmConfig {
                        seed: splitmix64(seed ^ nm.seed_offset ^ ((i as u64 + 1) * 0x9e37_79b9)),
                        frequency: nm.frequency,
                        octaves: nm.octaves,
                        lacunarity: 2.0,
                        persistence: 0.5,
                        warp_strength_m: 0.0,
                        warp_frequency: 0.0,
                    },
                ) as f32;
                let mod_factor = (1.0 + (n * 2.0 - 1.0) * nm.amplitude).max(0.0);
                score *= mod_factor;
            }

            // Height-based contrast modulation + subtle priority shift.
            let priority_bias = (layer.priority as f32) * 0.05;
            let raw = (score + layer.height_blend_bias * score + priority_bias * score).max(0.0);
            let contrasted = raw.powf(layer.height_blend_contrast.clamp(0.5, 32.0) * 0.5);
            scores[i] = contrasted;
            max_score = max_score.max(contrasted);
        }

        let sum: f32 = scores.iter().sum();
        if sum > 1e-8 {
            for w in &mut scores {
                *w /= sum;
            }
            scores
        } else {
            let mut out = [0.0f32; MAX_SPLAT_LAYERS];
            let fb = rules
                .fallback_layer
                .min(rules.layers.len().saturating_sub(1));
            out[fb] = 1.0;
            out
        }
    }

    /// Generate a tiled [`SplatMap`] across all loaded tiles of `heightmap` using `rules`.
    pub fn generate_auto(
        heightmap: &TiledHeightmap,
        rules: &SplatRuleSet,
        seed: u64,
    ) -> Result<Self, Report> {
        let report = rules.validate();
        if !report.ok {
            return Err(report);
        }
        let res = heightmap.spec.tile_resolution;
        let mut tiles = BTreeMap::new();
        for &coord in heightmap.tiles.keys() {
            let mut weights = Vec::with_capacity((res as usize) * (res as usize));
            for iz in 0..res {
                for ix in 0..res {
                    let [wx, wz] = heightmap.spec.sample_world_xz(coord, ix, iz);
                    let w = Self::evaluate_weights_at(heightmap, rules, wx, wz, seed);
                    weights.push(quantize_weights_u8(w));
                }
            }
            tiles.insert(
                coord,
                SplatTile {
                    coord,
                    resolution: res,
                    weights,
                },
            );
        }
        Ok(Self {
            spec: heightmap.spec,
            layer_count: rules.layers.len(),
            tiles,
        })
    }

    /// Sample quantized tile weights at global integer sample `(gx, gz)` seamlessly across tiles.
    pub fn sample_u8_global(&self, gx: i64, gz: i64) -> Option<[u8; MAX_SPLAT_LAYERS]> {
        let q = i64::from(self.spec.quads_per_tile());
        let tx = gx.div_euclid(q) as i32;
        let tz = gz.div_euclid(q) as i32;
        let ix = gx.rem_euclid(q) as u32;
        let iz = gz.rem_euclid(q) as u32;

        if let Some(tile) = self.tiles.get(&TileCoord::new(tx, tz)) {
            return Some(tile.get_u8(ix, iz));
        }
        if ix == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx - 1, tz)) {
                return Some(tile.get_u8(q as u32, iz));
            }
        }
        if iz == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx, tz - 1)) {
                return Some(tile.get_u8(ix, q as u32));
            }
        }
        if ix == 0 && iz == 0 {
            if let Some(tile) = self.tiles.get(&TileCoord::new(tx - 1, tz - 1)) {
                return Some(tile.get_u8(q as u32, q as u32));
            }
        }
        None
    }

    fn sample_weights_clamped_f32(&self, gx: i64, gz: i64) -> [f32; MAX_SPLAT_LAYERS] {
        let raw = if let Some(w) = self.sample_u8_global(gx, gz) {
            w
        } else {
            let Some((&min_c, &max_c)) = self.tiles.keys().min().zip(self.tiles.keys().max())
            else {
                let mut d = [0.0f32; MAX_SPLAT_LAYERS];
                d[0] = 1.0;
                return d;
            };
            let mut min_x = min_c.x;
            let mut max_x = max_c.x;
            let mut min_z = min_c.z;
            let mut max_z = max_c.z;
            for &c in self.tiles.keys() {
                min_x = min_x.min(c.x);
                max_x = max_x.max(c.x);
                min_z = min_z.min(c.z);
                max_z = max_z.max(c.z);
            }
            let q = i64::from(self.spec.quads_per_tile());
            let cgx = gx.clamp(i64::from(min_x) * q, (i64::from(max_x) + 1) * q);
            let cgz = gz.clamp(i64::from(min_z) * q, (i64::from(max_z) + 1) * q);
            self.sample_u8_global(cgx, cgz)
                .unwrap_or([255, 0, 0, 0, 0, 0, 0, 0])
        };
        let mut out = [0.0f32; MAX_SPLAT_LAYERS];
        for i in 0..MAX_SPLAT_LAYERS {
            out[i] = f32::from(raw[i]) / 255.0;
        }
        out
    }

    /// Bilinearly sample normalized 8-layer material weights at world `(x, z)`.
    pub fn sample_weights(&self, x: f64, z: f64) -> [f32; MAX_SPLAT_LAYERS] {
        let cell = f64::from(self.spec.cell_size_m());
        let gx = (x - self.spec.world_origin_xz[0]) / cell;
        let gz = (z - self.spec.world_origin_xz[1]) / cell;
        let x0 = gx.floor() as i64;
        let z0 = gz.floor() as i64;
        let fx = (gx - x0 as f64) as f32;
        let fz = (gz - z0 as f64) as f32;

        let w00 = self.sample_weights_clamped_f32(x0, z0);
        let w10 = self.sample_weights_clamped_f32(x0 + 1, z0);
        let w01 = self.sample_weights_clamped_f32(x0, z0 + 1);
        let w11 = self.sample_weights_clamped_f32(x0 + 1, z0 + 1);

        let mut out = [0.0f32; MAX_SPLAT_LAYERS];
        let mut sum = 0.0f32;
        for i in 0..MAX_SPLAT_LAYERS {
            let a = w00[i] + (w10[i] - w00[i]) * fx;
            let b = w01[i] + (w11[i] - w01[i]) * fx;
            out[i] = (a + (b - a) * fz).max(0.0);
            sum += out[i];
        }
        if sum > 1e-6 {
            for v in &mut out {
                *v /= sum;
            }
        } else {
            out[0] = 1.0;
        }
        out
    }

    /// Return `(layer_index, weight)` of the dominant material layer at world `(x, z)`.
    pub fn dominant_layer(&self, x: f64, z: f64) -> (usize, f32) {
        let w = self.sample_weights(x, z);
        let mut best_i = 0usize;
        let mut best_w = w[0];
        for (i, &val) in w.iter().enumerate().skip(1) {
            if val > best_w {
                best_i = i;
                best_w = val;
            }
        }
        (best_i, best_w)
    }

    /// Manually paint a circular brush into `layer_idx`, preserving exact `sum == 255` invariants
    /// and updating shared border vertices across adjacent tiles seamlessly.
    pub fn paint_circle(
        &mut self,
        world_x: f64,
        world_z: f64,
        radius_m: f32,
        layer_idx: usize,
        strength: f32,
        falloff: f32,
    ) {
        if layer_idx >= MAX_SPLAT_LAYERS || radius_m <= 0.0 || strength <= 0.0 {
            return;
        }
        let r = f64::from(radius_m);
        let s = strength.clamp(0.0, 1.0);
        let inner_r = r * f64::from(1.0 - falloff.clamp(0.0, 1.0));
        let spec = self.spec;

        for tile in self.tiles.values_mut() {
            let origin = spec.tile_origin_xz(tile.coord);
            let ts = f64::from(spec.tile_size_m);
            if world_x + r < origin[0]
                || world_x - r > origin[0] + ts
                || world_z + r < origin[1]
                || world_z - r > origin[1] + ts
            {
                continue;
            }
            for iz in 0..tile.resolution {
                for ix in 0..tile.resolution {
                    let [vx, vz] = spec.sample_world_xz(tile.coord, ix, iz);
                    let d = ((vx - world_x).powi(2) + (vz - world_z).powi(2)).sqrt();
                    if d > r {
                        continue;
                    }
                    let mask = if d <= inner_r || r <= inner_r {
                        1.0
                    } else {
                        let t = ((r - d) / (r - inner_r)).clamp(0.0, 1.0) as f32;
                        t * t * (3.0 - 2.0 * t)
                    };
                    let blend = (s * mask).clamp(0.0, 1.0);
                    let idx = tile.idx(ix, iz);
                    let cur = tile.weights[idx];
                    let mut wf = [0.0f32; MAX_SPLAT_LAYERS];
                    for c in 0..MAX_SPLAT_LAYERS {
                        wf[c] = f32::from(cur[c]) / 255.0 * (1.0 - blend);
                    }
                    wf[layer_idx] += blend;
                    tile.weights[idx] = quantize_weights_u8(wf);
                }
            }
        }
    }
}

/// Smoothstep band filter returning `1.0` inside `[min_v, max_v]` and feathering smoothly over `falloff`.
#[inline]
fn band_weight(value: f32, min_v: f32, max_v: f32, falloff: f32) -> f32 {
    if value >= min_v && value <= max_v {
        return 1.0;
    }
    if falloff <= 1e-6 {
        return 0.0;
    }
    let dist = if value < min_v {
        min_v - value
    } else {
        value - max_v
    };
    let t = (1.0 - dist / falloff).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Quantize normalized float weights into `u8` values guaranteed to sum strictly to `255`
/// using deterministic largest-remainder apportionment.
pub fn quantize_weights_u8(weights: [f32; MAX_SPLAT_LAYERS]) -> [u8; MAX_SPLAT_LAYERS] {
    let mut sum = 0.0f32;
    let mut clamped = [0.0f32; MAX_SPLAT_LAYERS];
    for i in 0..MAX_SPLAT_LAYERS {
        let v = if weights[i].is_finite() && weights[i] > 0.0 {
            weights[i]
        } else {
            0.0
        };
        clamped[i] = v;
        sum += v;
    }
    if sum <= 1e-8 {
        let mut out = [0u8; MAX_SPLAT_LAYERS];
        out[0] = 255;
        return out;
    }

    let mut out = [0u8; MAX_SPLAT_LAYERS];
    let mut rems = [(0usize, 0.0f32); MAX_SPLAT_LAYERS];
    let mut used = 0u32;
    for i in 0..MAX_SPLAT_LAYERS {
        let scaled = (clamped[i] / sum) * 255.0;
        let floor = scaled.floor().clamp(0.0, 255.0) as u8;
        out[i] = floor;
        used += u32::from(floor);
        rems[i] = (i, scaled - f32::from(floor));
    }

    // Distribute remaining units to largest fractional parts (deterministic index tie-break).
    rems.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut rem_units = 255u32.saturating_sub(used) as usize;
    let mut k = 0;
    while rem_units > 0 && k < MAX_SPLAT_LAYERS {
        let idx = rems[k].0;
        if out[idx] < 255 {
            out[idx] += 1;
            rem_units -= 1;
        }
        k += 1;
    }
    out
}
