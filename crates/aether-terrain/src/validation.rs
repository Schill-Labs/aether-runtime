//! JSON serialization and `aether-diag` coded rule validation (`AE-TER-*`) for terrain configs,
//! splat rules, and scatter rule sets.

use crate::erosion::{HydraulicErosionConfig, ThermalErosionConfig};
use crate::heightmap::TerrainSpec;
use crate::noise::ProceduralTerrainConfig;
use crate::scatter::{ExclusionMask, PlacementMode, ScatterRuleSet, SCATTER_SCHEMA};
use crate::splat::{SplatRuleSet, MAX_SPLAT_LAYERS};
use aether_diag::{codes, Diagnostic, Report};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Wire schema identifier for combined JSON terrain project documents.
pub const TERRAIN_CONFIG_SCHEMA: &str = "aether.terrain.config.v1";

/// Complete JSON-authored terrain configuration document bundling spec, synthesis, erosion,
/// splat auto-layering, and scatter rules.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TerrainProjectDoc {
    /// Must equal [`TERRAIN_CONFIG_SCHEMA`] (`"aether.terrain.config.v1"`).
    pub schema: String,
    /// Shared heightfield tile specification.
    pub spec: TerrainSpec,
    /// Optional procedural terrain noise configuration.
    #[serde(default)]
    pub procedural: Option<ProceduralTerrainConfig>,
    /// Optional hydraulic erosion pass.
    #[serde(default)]
    pub hydraulic_erosion: Option<HydraulicErosionConfig>,
    /// Optional thermal erosion pass.
    #[serde(default)]
    pub thermal_erosion: Option<ThermalErosionConfig>,
    /// Optional auto-layering splat rule set.
    #[serde(default)]
    pub splat_rules: Option<SplatRuleSet>,
    /// Optional procedural foliage & prop scatter rule set.
    #[serde(default)]
    pub scatter_rules: Option<ScatterRuleSet>,
}

impl TerrainProjectDoc {
    /// Parse and validate a [`TerrainProjectDoc`] from JSON text.
    pub fn from_json(text: &str) -> Result<Self, Report> {
        let doc: Self = serde_json::from_str(text).map_err(|e| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_PARSE,
                    format!("failed to parse terrain project JSON: {e}"),
                )
                .with_span("project"),
            )
        })?;
        let report = doc.validate();
        if !report.ok {
            return Err(report);
        }
        Ok(doc)
    }

    /// Serialize to pretty JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Validate all sections and cross-references, collecting all `AE-TER-*` diagnostics.
    pub fn validate(&self) -> Report {
        let mut diags = Vec::new();
        if self.schema != TERRAIN_CONFIG_SCHEMA {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCHEMA,
                    format!(
                        "unsupported terrain project schema '{}' (expected '{TERRAIN_CONFIG_SCHEMA}')",
                        self.schema
                    ),
                )
                .with_span("schema"),
            );
        }
        diags.extend(self.spec.validate().diagnostics);
        if let Some(ref splat) = self.splat_rules {
            diags.extend(splat.validate().diagnostics);
        }
        if let Some(ref scatter) = self.scatter_rules {
            diags.extend(validate_scatter_rules(scatter).diagnostics);
            if let Some(ref splat) = self.splat_rules {
                diags.extend(validate_scatter_against_splat(scatter, splat).diagnostics);
            }
        }
        Report::from_diagnostics(diags)
    }
}

impl ScatterRuleSet {
    /// Parse and validate a [`ScatterRuleSet`] from JSON text.
    pub fn from_json(text: &str) -> Result<Self, Report> {
        let doc: Self = serde_json::from_str(text).map_err(|e| {
            Report::single(
                Diagnostic::new(
                    &codes::TER_PARSE,
                    format!("failed to parse scatter rule JSON: {e}"),
                )
                .with_span("scatter"),
            )
        })?;
        let report = validate_scatter_rules(&doc);
        if !report.ok {
            return Err(report);
        }
        Ok(doc)
    }

    /// Serialize to formatted JSON.
    pub fn to_json_pretty(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Validate this scatter rule set and return an `aether-diag` [`Report`].
    pub fn validate(&self) -> Report {
        validate_scatter_rules(self)
    }
}

/// Validate a [`ScatterRuleSet`] and return all coded `AE-TER-*` errors and warnings.
pub fn validate_scatter_rules(rules: &ScatterRuleSet) -> Report {
    let mut diags = Vec::new();

    if rules.schema != SCATTER_SCHEMA {
        diags.push(
            Diagnostic::new(
                &codes::TER_SCHEMA,
                format!(
                    "unsupported scatter schema '{}' (expected '{SCATTER_SCHEMA}')",
                    rules.schema
                ),
            )
            .with_span("schema"),
        );
    }

    if !rules.scatter_tile_size_m.is_finite()
        || rules.scatter_tile_size_m < 4.0
        || rules.scatter_tile_size_m > 4_096.0
    {
        diags.push(
            Diagnostic::new(
                &codes::TER_SCATTER_RULE,
                format!(
                    "scatter_tile_size_m must be finite and in 4..=4096 (got {})",
                    rules.scatter_tile_size_m
                ),
            )
            .with_span("scatter_tile_size_m"),
        );
    }

    if rules.max_instances_per_tile == 0 {
        diags.push(
            Diagnostic::new(
                &codes::TER_SCATTER_RULE,
                "max_instances_per_tile must be >= 1",
            )
            .with_span("max_instances_per_tile"),
        );
    }

    // Validate exclusion masks.
    for (i, mask) in rules.exclusion_masks.iter().enumerate() {
        let span = format!("exclusion_masks[{i}]");
        if mask.id().trim().is_empty() {
            diags.push(
                Diagnostic::new(
                    &codes::TER_EXCLUSION_INVALID,
                    "exclusion mask id must not be empty",
                )
                .with_span(format!("{span}.id")),
            );
        }
        match mask {
            ExclusionMask::Circle {
                center_xz,
                radius_m,
                ..
            } => {
                if !center_xz[0].is_finite() || !center_xz[1].is_finite() {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            "circle exclusion center_xz must be finite",
                        )
                        .with_span(format!("{span}.center_xz")),
                    );
                }
                if !radius_m.is_finite() || *radius_m <= 0.0 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            format!(
                                "circle exclusion radius_m must be finite and > 0 (got {radius_m})"
                            ),
                        )
                        .with_span(format!("{span}.radius_m")),
                    );
                }
            }
            ExclusionMask::Rect { min_xz, max_xz, .. } => {
                if !min_xz[0].is_finite()
                    || !min_xz[1].is_finite()
                    || !max_xz[0].is_finite()
                    || !max_xz[1].is_finite()
                    || min_xz[0] >= max_xz[0]
                    || min_xz[1] >= max_xz[1]
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            "rect exclusion requires finite bounds with min_xz < max_xz",
                        )
                        .with_span(span),
                    );
                }
            }
            ExclusionMask::Polygon { vertices_xz, .. } => {
                if vertices_xz.len() < 3
                    || vertices_xz
                        .iter()
                        .any(|p| !p[0].is_finite() || !p[1].is_finite())
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            "polygon exclusion requires at least 3 finite vertices",
                        )
                        .with_span(format!("{span}.vertices_xz")),
                    );
                }
            }
            ExclusionMask::SplineCorridor {
                points_xz,
                half_width_m,
                ..
            } => {
                if points_xz.len() < 2
                    || points_xz
                        .iter()
                        .any(|p| !p[0].is_finite() || !p[1].is_finite())
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            "spline_corridor exclusion requires at least 2 finite control points",
                        )
                        .with_span(format!("{span}.points_xz")),
                    );
                }
                if !half_width_m.is_finite() || *half_width_m <= 0.0 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            format!(
                                "spline_corridor half_width_m must be finite and > 0 (got {half_width_m})"
                            ),
                        )
                        .with_span(format!("{span}.half_width_m")),
                    );
                }
            }
            ExclusionMask::LayerExclusion {
                layer_index,
                min_weight,
                ..
            } => {
                if *layer_index >= MAX_SPLAT_LAYERS {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            format!(
                                "layer_exclusion layer_index {layer_index} exceeds MAX_SPLAT_LAYERS ({MAX_SPLAT_LAYERS})"
                            ),
                        )
                        .with_span(format!("{span}.layer_index")),
                    );
                }
                if !min_weight.is_finite() || *min_weight <= 0.0 || *min_weight > 1.0 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_EXCLUSION_INVALID,
                            format!(
                                "layer_exclusion min_weight must be finite and in (0, 1] (got {min_weight})"
                            ),
                        )
                        .with_span(format!("{span}.min_weight")),
                    );
                }
            }
        }
    }

    // Validate species rules.
    let mut seen_species = HashSet::new();
    for (i, sp) in rules.species.iter().enumerate() {
        let prefix = format!("species[{i}]");

        if sp.id.trim().is_empty() {
            diags.push(
                Diagnostic::new(&codes::TER_SCATTER_RULE, "species id must not be empty")
                    .with_span(format!("{prefix}.id")),
            );
        } else if !seen_species.insert(sp.id.as_str()) {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_DUPLICATE,
                    format!("duplicate species id '{}'", sp.id),
                )
                .with_span(format!("{prefix}.id")),
            );
        }

        if sp.asset_id.trim().is_empty() {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!("species '{}' asset_id must not be empty", sp.id),
                )
                .with_span(format!("{prefix}.asset_id")),
            );
        }

        if !sp.density_per_m2.is_finite() || sp.density_per_m2 < 0.0 {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' density_per_m2 must be finite and >= 0 (got {})",
                        sp.id, sp.density_per_m2
                    ),
                )
                .with_span(format!("{prefix}.density_per_m2")),
            );
        }

        if !sp.min_slope_deg.is_finite()
            || !sp.max_slope_deg.is_finite()
            || sp.min_slope_deg < 0.0
            || sp.max_slope_deg > 90.0
            || sp.min_slope_deg > sp.max_slope_deg
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' slope band must be within 0..=90 with min <= max (got {}..{})",
                        sp.id, sp.min_slope_deg, sp.max_slope_deg
                    ),
                )
                .with_span(format!("{prefix}.slope")),
            );
        }

        if !sp.min_altitude_m.is_finite()
            || !sp.max_altitude_m.is_finite()
            || sp.min_altitude_m > sp.max_altitude_m
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' altitude band must be finite with min <= max (got {}..{})",
                        sp.id, sp.min_altitude_m, sp.max_altitude_m
                    ),
                )
                .with_span(format!("{prefix}.altitude")),
            );
        }

        if let Some([cmin, cmax]) = sp.curvature_range {
            if !cmin.is_finite() || !cmax.is_finite() || cmin < -1.0 || cmax > 1.0 || cmin > cmax {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_SCATTER_RULE,
                        format!(
                            "species '{}' curvature_range must be in -1..=1 with min <= max",
                            sp.id
                        ),
                    )
                    .with_span(format!("{prefix}.curvature_range")),
                );
            }
        }

        for (li, lf) in sp.allowed_layers.iter().enumerate() {
            if lf.layer_index >= MAX_SPLAT_LAYERS
                || !lf.min_weight.is_finite()
                || !(0.0..=1.0).contains(&lf.min_weight)
            {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_SCATTER_RULE,
                        format!(
                            "species '{}' allowed_layers[{li}] has invalid index or min_weight",
                            sp.id
                        ),
                    )
                    .with_span(format!("{prefix}.allowed_layers[{li}]")),
                );
            }
        }

        if !sp.avoid_higher_priority_radius_m.is_finite() || sp.avoid_higher_priority_radius_m < 0.0
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' avoid_higher_priority_radius_m must be finite and >= 0",
                        sp.id
                    ),
                )
                .with_span(format!("{prefix}.avoid_higher_priority_radius_m")),
            );
        }

        if !sp.scale_range[0].is_finite()
            || !sp.scale_range[1].is_finite()
            || sp.scale_range[0] <= 0.0
            || sp.scale_range[0] > sp.scale_range[1]
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' scale_range must be positive with min <= max (got {:?})",
                        sp.id, sp.scale_range
                    ),
                )
                .with_span(format!("{prefix}.scale_range")),
            );
        }

        if !sp.non_uniform_scale_jitter.is_finite()
            || !(0.0..=0.5).contains(&sp.non_uniform_scale_jitter)
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' non_uniform_scale_jitter must be in 0..=0.5",
                        sp.id
                    ),
                )
                .with_span(format!("{prefix}.non_uniform_scale_jitter")),
            );
        }

        if !sp.yaw_range_deg[0].is_finite()
            || !sp.yaw_range_deg[1].is_finite()
            || sp.yaw_range_deg[0] > sp.yaw_range_deg[1]
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' yaw_range_deg must be finite with min <= max",
                        sp.id
                    ),
                )
                .with_span(format!("{prefix}.yaw_range_deg")),
            );
        }

        if !sp.pitch_roll_jitter_deg.is_finite()
            || !(0.0..=90.0).contains(&sp.pitch_roll_jitter_deg)
        {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!(
                        "species '{}' pitch_roll_jitter_deg must be in 0..=90",
                        sp.id
                    ),
                )
                .with_span(format!("{prefix}.pitch_roll_jitter_deg")),
            );
        }

        if !sp.align_to_normal.is_finite() || !(0.0..=1.0).contains(&sp.align_to_normal) {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!("species '{}' align_to_normal must be in 0..=1", sp.id),
                )
                .with_span(format!("{prefix}.align_to_normal")),
            );
        }

        if !sp.sink_offset_m.is_finite() {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_RULE,
                    format!("species '{}' sink_offset_m must be finite", sp.id),
                )
                .with_span(format!("{prefix}.sink_offset_m")),
            );
        }

        // Placement mode checks + packing feasibility warning.
        match sp.placement {
            PlacementMode::PoissonDisk {
                min_distance_m,
                attempts,
            } => {
                if !min_distance_m.is_finite() || min_distance_m <= 0.05 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' Poisson min_distance_m must be finite and > 0.05 (got {min_distance_m})",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.min_distance_m")),
                    );
                } else {
                    let hex_limit = 1.154_700_5 / (min_distance_m * min_distance_m);
                    if sp.density_per_m2.is_finite() && sp.density_per_m2 > hex_limit {
                        diags.push(
                            Diagnostic::new(
                                &codes::TER_SCATTER_DENSE_WARN,
                                format!(
                                    "species '{}' density_per_m2 ({:.3}) exceeds hexagonal packing limit ({:.3}) for min_distance_m={min_distance_m}",
                                    sp.id, sp.density_per_m2, hex_limit
                                ),
                            )
                            .with_span(format!("{prefix}.density_per_m2")),
                        );
                    }
                }
                if attempts == 0 || attempts > 32 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!("species '{}' Poisson attempts must be in 1..=32", sp.id),
                        )
                        .with_span(format!("{prefix}.placement.attempts")),
                    );
                }
            }
            PlacementMode::ClumpedPoisson {
                min_distance_m,
                cluster_radius_m,
                cluster_density_scale,
                background_density_scale,
                cluster_threshold,
                attempts,
            } => {
                if !min_distance_m.is_finite() || min_distance_m <= 0.05 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' ClumpedPoisson min_distance_m must be > 0.05",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.min_distance_m")),
                    );
                } else {
                    let hex_limit = 1.154_700_5 / (min_distance_m * min_distance_m);
                    if sp.density_per_m2.is_finite() && sp.density_per_m2 > hex_limit {
                        diags.push(
                            Diagnostic::new(
                                &codes::TER_SCATTER_DENSE_WARN,
                                format!(
                                    "species '{}' density_per_m2 ({:.3}) exceeds packing limit ({:.3}) for min_distance_m={min_distance_m}",
                                    sp.id, sp.density_per_m2, hex_limit
                                ),
                            )
                            .with_span(format!("{prefix}.density_per_m2")),
                        );
                    }
                }
                if !cluster_radius_m.is_finite() || cluster_radius_m < min_distance_m.max(0.5) {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' cluster_radius_m must be finite and >= max(0.5, min_distance_m)",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.cluster_radius_m")),
                    );
                }
                if !cluster_density_scale.is_finite() || cluster_density_scale < 1.0 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!("species '{}' cluster_density_scale must be >= 1.0", sp.id),
                        )
                        .with_span(format!("{prefix}.placement.cluster_density_scale")),
                    );
                }
                if !background_density_scale.is_finite()
                    || !(0.0..=1.0).contains(&background_density_scale)
                {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' background_density_scale must be in 0..=1",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.background_density_scale")),
                    );
                }
                if !cluster_threshold.is_finite() || !(0.05..=0.95).contains(&cluster_threshold) {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' cluster_threshold must be in 0.05..=0.95",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.cluster_threshold")),
                    );
                }
                if attempts == 0 || attempts > 32 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' ClumpedPoisson attempts must be in 1..=32",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.attempts")),
                    );
                }
            }
            PlacementMode::JitteredGrid {
                cell_size_m,
                jitter,
            } => {
                if !cell_size_m.is_finite() || cell_size_m <= 0.05 {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!(
                                "species '{}' JitteredGrid cell_size_m must be > 0.05",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.placement.cell_size_m")),
                    );
                }
                if !jitter.is_finite() || !(0.0..=1.0).contains(&jitter) {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_RULE,
                            format!("species '{}' JitteredGrid jitter must be in 0..=1", sp.id),
                        )
                        .with_span(format!("{prefix}.placement.jitter")),
                    );
                }
            }
        }

        // LOD & impostor validation.
        if !sp.lod.cull_distance_m.is_finite() || sp.lod.cull_distance_m <= 0.0 {
            diags.push(
                Diagnostic::new(
                    &codes::TER_SCATTER_LOD,
                    format!(
                        "species '{}' cull_distance_m must be finite and > 0 (got {})",
                        sp.id, sp.lod.cull_distance_m
                    ),
                )
                .with_span(format!("{prefix}.lod.cull_distance_m")),
            );
        }
        let mut prev_d = 0.0f32;
        for (li, &d) in sp.lod.lod_distances_m.iter().enumerate() {
            if !d.is_finite() || d <= prev_d || d > sp.lod.cull_distance_m {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_SCATTER_LOD,
                        format!(
                            "species '{}' lod_distances_m[{li}] ({d}) must be strictly increasing and <= cull_distance_m",
                            sp.id
                        ),
                    )
                    .with_span(format!("{prefix}.lod.lod_distances_m[{li}]")),
                );
            }
            prev_d = d;
        }
        if sp.lod.use_impostor {
            match sp.lod.impostor_distance_m {
                Some(imp_d)
                    if imp_d.is_finite()
                        && imp_d > 0.0
                        && imp_d >= prev_d
                        && imp_d <= sp.lod.cull_distance_m => {}
                Some(imp_d) => {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_LOD,
                            format!(
                                "species '{}' impostor_distance_m ({imp_d}) must be in [last_lod ({prev_d}), cull_distance_m ({})]",
                                sp.id, sp.lod.cull_distance_m
                            ),
                        )
                        .with_span(format!("{prefix}.lod.impostor_distance_m")),
                    );
                }
                None => {
                    diags.push(
                        Diagnostic::new(
                            &codes::TER_SCATTER_LOD,
                            format!(
                                "species '{}' has use_impostor=true but impostor_distance_m is missing",
                                sp.id
                            ),
                        )
                        .with_span(format!("{prefix}.lod.impostor_distance_m")),
                    );
                }
            }
        }

        // Wind validation.
        sp.wind.validate(&prefix, &mut diags);
    }

    Report::from_diagnostics(diags)
}

/// Cross-validate layer indices referenced in `scatter` against the active layers in `splat`.
pub fn validate_scatter_against_splat(scatter: &ScatterRuleSet, splat: &SplatRuleSet) -> Report {
    let mut diags = Vec::new();
    let count = splat.layers.len();

    for (mi, mask) in scatter.exclusion_masks.iter().enumerate() {
        if let ExclusionMask::LayerExclusion { layer_index, .. } = mask {
            if *layer_index >= count {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_REF_WARN,
                        format!(
                            "exclusion_masks[{mi}] references layer_index {layer_index} but splat rules define only {count} layers"
                        ),
                    )
                    .with_span(format!("exclusion_masks[{mi}].layer_index")),
                );
            }
        }
    }

    for (si, sp) in scatter.species.iter().enumerate() {
        for (li, lf) in sp.allowed_layers.iter().enumerate() {
            if lf.layer_index >= count {
                diags.push(
                    Diagnostic::new(
                        &codes::TER_LAYER_REF_WARN,
                        format!(
                            "species '{}' allowed_layers[{li}] references layer_index {} but splat rules define only {count} layers",
                            sp.id, lf.layer_index
                        ),
                    )
                    .with_span(format!("species[{si}].allowed_layers[{li}]")),
                );
            }
        }
    }

    Report::from_diagnostics(diags)
}
