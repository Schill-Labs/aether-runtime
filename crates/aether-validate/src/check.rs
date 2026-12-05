//! Apply [`crate::Rules`] to measured assets. Output order is path, then code.

use crate::project::{AssetKind, ProjectAsset, TextureRole};
use crate::rules::{
    asset_scope, best_folder, resolve_class, resolve_u32, resolve_u64, Axis, Gate, Rules,
};
use aether_diag::{codes, Diagnostic, Report};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// Run every enabled rule. Assets are not re-read from disk.
pub fn evaluate(rules: &Rules, assets: &[ProjectAsset]) -> Report {
    let mut referenced = BTreeSet::new();
    for asset in assets {
        for reference in &asset.refs {
            referenced.insert(reference.clone());
        }
    }
    let mut diagnostics = Vec::new();
    let mut ordered: Vec<&ProjectAsset> = assets.iter().collect();
    ordered.sort_by(|a, b| a.path.cmp(&b.path));
    for asset in ordered {
        check_one(rules, asset, &referenced, &mut diagnostics);
    }
    diagnostics.sort_by(|a, b| {
        a.asset
            .cmp(&b.asset)
            .then(a.code.cmp(b.code))
            .then(a.span.cmp(&b.span))
            .then(a.message.cmp(&b.message))
    });
    Report::from_diagnostics(diagnostics)
}

fn check_one(
    rules: &Rules,
    asset: &ProjectAsset,
    referenced: &BTreeSet<String>,
    out: &mut Vec<Diagnostic>,
) {
    if let Some(pattern) = &rules.naming {
        if !pattern.matches(&asset.stem) {
            emit(
                out,
                &codes::VAL_NAMING,
                format!("name '{}' does not match {}", asset.stem, pattern.raw()),
                &asset.path,
                "name",
                json!({ "pattern": pattern.raw(), "stem": asset.stem }),
            );
        }
    }
    if let Some(err) = &asset.parse_error {
        emit(
            out,
            &codes::VAL_PARSE,
            err.clone(),
            &asset.path,
            "parse",
            json!({}),
        );
    } else {
        check_measured(rules, asset, out);
    }
    if rules.missing_refs == Gate::On {
        for missing in &asset.missing_refs {
            emit(
                out,
                &codes::REF_MISSING,
                format!("missing reference {missing}"),
                &asset.path,
                missing,
                json!({ "path": missing }),
            );
        }
    }
    if rules.unused_refs == Gate::On
        && matches!(asset.kind, AssetKind::Texture | AssetKind::Material)
        && !referenced.contains(&asset.path)
    {
        emit(
            out,
            &codes::VAL_UNUSED,
            "texture or material is not referenced".into(),
            &asset.path,
            "refs",
            json!({}),
        );
    }
}

fn check_measured(rules: &Rules, asset: &ProjectAsset, out: &mut Vec<Diagnostic>) {
    let mesh = asset.kind == AssetKind::Mesh;
    let class = resolve_class(rules, &asset.path, asset.meta_class.as_deref(), mesh);
    let asset_ov = asset_scope(rules, &asset.path);
    let folder = best_folder(rules, &asset.path);
    let tris_max = resolve_u64(
        asset_ov.and_then(|s| s.tris),
        folder.and_then(|s| s.tris),
        &rules.tris_max,
        &class,
        20_000,
    );
    let px_max = resolve_u32(
        asset_ov.and_then(|s| s.texture_px),
        folder.and_then(|s| s.texture_px),
        &rules.texture_px,
        &class,
        2048,
    );
    let lod_min = asset_ov
        .and_then(|s| s.lod_min)
        .or_else(|| folder.and_then(|s| s.lod_min))
        .unwrap_or(rules.lod_min);
    let mat_max = asset_ov
        .and_then(|s| s.materials_max)
        .or_else(|| folder.and_then(|s| s.materials_max))
        .unwrap_or(rules.materials_max);

    if mesh {
        if let Some(tris) = asset.triangles {
            if tris > tris_max {
                emit(
                    out,
                    &codes::VAL_TRI_BUDGET,
                    format!("{tris} triangles exceeds the {tris_max} triangle budget"),
                    &asset.path,
                    "triangles",
                    json!({ "max_tris": tris_max, "triangles": tris }),
                );
            }
        }
        if let Some(materials) = asset.materials {
            if u64::from(materials) > u64::from(mat_max) {
                emit(
                    out,
                    &codes::VAL_MAT_BUDGET,
                    format!("{materials} materials exceeds the budget of {mat_max}"),
                    &asset.path,
                    "materials",
                    json!({ "count": materials, "max": mat_max }),
                );
            }
        }
        if rules.manifold == Gate::On {
            if let Some(edges) = asset.nonmanifold_edges {
                if edges > 0 {
                    emit(
                        out,
                        &codes::VAL_MANIFOLD,
                        format!("{edges} non-manifold edges"),
                        &asset.path,
                        "edges",
                        json!({ "edges": edges }),
                    );
                }
            }
        }
        if rules.degenerate_tris == Gate::On {
            if let Some(count) = asset.degenerate_tris {
                if count > 0 {
                    emit(
                        out,
                        &codes::VAL_DEGENERATE,
                        format!("{count} degenerate triangles"),
                        &asset.path,
                        "triangles",
                        json!({ "triangles": count }),
                    );
                }
            }
        }
        if let Some(extent) = asset.extent_m {
            let largest = extent[0].max(extent[1]).max(extent[2]);
            if largest > 0.0 && (largest < rules.scale_m[0] || largest > rules.scale_m[1]) {
                emit(
                    out,
                    &codes::VAL_SCALE,
                    format!(
                        "largest extent {} m is outside {}..={}",
                        num(largest),
                        num(rules.scale_m[0]),
                        num(rules.scale_m[1])
                    ),
                    &asset.path,
                    "bounds",
                    json!({
                        "extent_m": jnum(largest),
                        "max_m": jnum(rules.scale_m[1]),
                        "min_m": jnum(rules.scale_m[0]),
                    }),
                );
            }
            if let Some(dominant) = dominant_axis(extent) {
                if dominant != rules.up_axis {
                    emit(
                        out,
                        &codes::VAL_UP_AXIS,
                        format!(
                            "dominant axis {} is not up axis {}",
                            dominant.label(),
                            rules.up_axis.label()
                        ),
                        &asset.path,
                        "up",
                        json!({
                            "dominant": dominant.label(),
                            "up": rules.up_axis.label(),
                        }),
                    );
                }
            }
        }
        if !asset.is_lod {
            if let Some(levels) = asset.lod_levels {
                if levels < lod_min {
                    emit(
                        out,
                        &codes::VAL_LODS,
                        format!("{levels} LOD levels; minimum is {lod_min}"),
                        &asset.path,
                        "lod",
                        json!({ "levels": levels, "min": lod_min }),
                    );
                }
            }
        }
        if let Some(r) = asset.baked_r {
            if r.abs() >= 0.85 {
                emit(
                    out,
                    &codes::VAL_BAKED,
                    format!("albedo luminance tracks the up normal (r={r:.2})"),
                    &asset.path,
                    "lighting",
                    json!({ "r": jnum(r) }),
                );
            }
        }
    }

    if asset.kind == AssetKind::Texture {
        if let (Some(w), Some(h)) = (asset.width, asset.height) {
            let long = w.max(h);
            if long > px_max {
                emit(
                    out,
                    &codes::VAL_TEX_BUDGET,
                    format!("{w}x{h} exceeds the {px_max} px budget"),
                    &asset.path,
                    "size",
                    json!({ "height": h, "max_px": px_max, "width": w }),
                );
            }
        }
        if asset.role == TextureRole::Albedo {
            if let Some(mean) = asset.albedo_mean {
                if mean < rules.albedo_range[0] {
                    emit(
                        out,
                        &codes::VAL_ALBEDO_DARK,
                        format!(
                            "albedo mean {} is below {}",
                            num(mean),
                            num(rules.albedo_range[0])
                        ),
                        &asset.path,
                        "albedo",
                        json!({ "max": jnum(rules.albedo_range[1]), "mean": jnum(mean), "min": jnum(rules.albedo_range[0]) }),
                    );
                } else if mean > rules.albedo_range[1] {
                    emit(
                        out,
                        &codes::VAL_ALBEDO_BRIGHT,
                        format!(
                            "albedo mean {} is above {}",
                            num(mean),
                            num(rules.albedo_range[1])
                        ),
                        &asset.path,
                        "albedo",
                        json!({ "max": jnum(rules.albedo_range[1]), "mean": jnum(mean), "min": jnum(rules.albedo_range[0]) }),
                    );
                }
            }
        }
        if matches!(asset.role, TextureRole::Metal | TextureRole::Orm) {
            if let (Some(outside), Some(total)) = (asset.metal_outside, asset.metal_texels) {
                if total > 0 && outside > 0 {
                    emit(
                        out,
                        &codes::VAL_METAL,
                        format!(
                            "{outside} of {total} metal texels are outside 0±{} and 1±{}",
                            num(rules.metal_tolerance),
                            num(rules.metal_tolerance)
                        ),
                        &asset.path,
                        "metal",
                        json!({ "outside": outside, "tolerance": jnum(rules.metal_tolerance), "total": total }),
                    );
                }
            }
        }
        if rules.roughness_nonflat
            && matches!(asset.role, TextureRole::Roughness | TextureRole::Orm)
        {
            if let Some(variance) = asset.roughness_variance {
                if variance < 1e-6 {
                    emit(
                        out,
                        &codes::VAL_ROUGHNESS,
                        format!("roughness variance {} is flat", num(variance)),
                        &asset.path,
                        "roughness",
                        json!({ "variance": jnum(variance) }),
                    );
                }
            }
        }
    }
}

fn dominant_axis(extent: [f64; 3]) -> Option<Axis> {
    let axes = [Axis::X, Axis::Y, Axis::Z];
    for i in 0..3 {
        let value = extent[i];
        let dominates = (0..3).all(|j| j == i || value >= extent[j] * 1.5);
        if dominates && value > 0.0 {
            return Some(axes[i]);
        }
    }
    None
}

fn emit(
    out: &mut Vec<Diagnostic>,
    info: &codes::CodeInfo,
    message: String,
    asset: &str,
    span: &str,
    args: Value,
) {
    out.push(
        Diagnostic::new(info, message)
            .with_asset(asset)
            .with_span(span)
            .with_fix_args(args),
    );
}

fn num(value: f64) -> String {
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.').to_string();
    if text.is_empty() || text == "-" || text == "-0" {
        "0".into()
    } else {
        text
    }
}

fn jnum(value: f64) -> Value {
    serde_json::from_str(&num(value)).unwrap_or(json!(0))
}
