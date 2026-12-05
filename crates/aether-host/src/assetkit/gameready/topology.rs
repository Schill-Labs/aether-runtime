//! Non-manifold edges, degenerate triangles, flipped normals, class triangle budget.

use std::collections::HashMap;

use aether_diag::codes;
use aether_diag::Diagnostic;
use aether_validate::Rules;
use serde_json::json;

use super::mesh::{round6, GameAsset};

/// Fraction of non-degenerate triangles whose vertex normal faces the other way.
const FLIPPED_MAX: f64 = 0.05;

/// Triangle cap for `class` from [`Rules::standard`]. Unknown classes use `default`.
pub fn class_budget(class: &str) -> u64 {
    let rules = Rules::standard();
    rules
        .tris_max
        .get(class)
        .copied()
        .or_else(|| rules.tris_max.get("default").copied())
        .unwrap_or(20_000)
}

/// Topology findings for the mesh as it stands. Does not mutate.
pub fn topology_report(asset: &GameAsset, class: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let name = asset.name.as_str();
    let budget = class_budget(class);
    let tris = asset.triangle_count();
    if tris as u64 > budget {
        out.push(
            Diagnostic::new(
                &codes::GEN_TRI_BUDGET,
                format!("{tris} triangles exceeds the {budget} triangle budget ({class})"),
            )
            .with_asset(name)
            .with_span("lod")
            .with_fix_args(json!({ "budget": budget, "class": class, "triangles": tris })),
        );
    }
    let mut degenerate = 0u64;
    let mut flipped = 0u64;
    let mut checked = 0u64;
    let mut edges: HashMap<(u32, u32), u32> = HashMap::with_capacity(tris.max(1) * 2);
    let normals_ok = asset.normals.len() == asset.positions.len();
    for tri in asset.indices.as_chunks::<3>().0.iter() {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        let (Some(pa), Some(pb), Some(pc)) = (
            asset.positions.get(a),
            asset.positions.get(b),
            asset.positions.get(c),
        ) else {
            degenerate += 1;
            continue;
        };
        if a == b || b == c || c == a {
            degenerate += 1;
            continue;
        }
        let ux = pb[0] - pa[0];
        let uy = pb[1] - pa[1];
        let uz = pb[2] - pa[2];
        let vx = pc[0] - pa[0];
        let vy = pc[1] - pa[1];
        let vz = pc[2] - pa[2];
        let cx = uy * vz - uz * vy;
        let cy = uz * vx - ux * vz;
        let cz = ux * vy - uy * vx;
        let area = f64::from(cx * cx + cy * cy + cz * cz).sqrt() * 0.5;
        if area < 1e-12 {
            degenerate += 1;
            continue;
        }
        for edge in [(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let key = if edge.0 < edge.1 {
                (edge.0, edge.1)
            } else {
                (edge.1, edge.0)
            };
            *edges.entry(key).or_default() += 1;
        }
        if normals_ok {
            checked += 1;
            let na = asset.normals[a];
            let nb = asset.normals[b];
            let nc = asset.normals[c];
            let nx = na[0] + nb[0] + nc[0];
            let ny = na[1] + nb[1] + nc[1];
            let nz = na[2] + nb[2] + nc[2];
            if nx * cx + ny * cy + nz * cz < 0.0 {
                flipped += 1;
            }
        }
    }
    if degenerate > 0 {
        out.push(
            Diagnostic::new(
                &codes::GEN_DEGENERATE,
                format!("{degenerate} degenerate triangles"),
            )
            .with_asset(name)
            .with_span("triangles")
            .with_fix_args(json!({ "triangles": degenerate })),
        );
    }
    let nonmanifold = edges.values().filter(|count| **count != 2).count() as u64;
    if nonmanifold > 0 {
        out.push(
            Diagnostic::new(
                &codes::GEN_NONMANIFOLD,
                format!("{nonmanifold} non-manifold edges"),
            )
            .with_asset(name)
            .with_span("edges")
            .with_fix_args(json!({ "edges": nonmanifold })),
        );
    }
    if checked > 0 {
        let ratio = flipped as f64 / checked as f64;
        if ratio > FLIPPED_MAX {
            out.push(
                Diagnostic::new(
                    &codes::GEN_FLIPPED,
                    format!("flipped-normal ratio {}", round6(ratio)),
                )
                .with_asset(name)
                .with_span("normals")
                .with_fix_args(json!({ "flipped": flipped, "ratio": round6(ratio) })),
            );
        }
    }
    out
}

/// Drop zero-area and repeated-index triangles. Vertices stay put.
pub fn drop_degenerates(asset: &mut GameAsset) {
    let mut kept = Vec::with_capacity(asset.indices.len());
    for tri in asset.indices.as_chunks::<3>().0.iter() {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a == b || b == c || c == a {
            continue;
        }
        let (Some(pa), Some(pb), Some(pc)) = (
            asset.positions.get(a),
            asset.positions.get(b),
            asset.positions.get(c),
        ) else {
            continue;
        };
        let ux = pb[0] - pa[0];
        let uy = pb[1] - pa[1];
        let uz = pb[2] - pa[2];
        let vx = pc[0] - pa[0];
        let vy = pc[1] - pa[1];
        let vz = pc[2] - pa[2];
        let cross =
            (uy * vz - uz * vy).powi(2) + (uz * vx - ux * vz).powi(2) + (ux * vy - uy * vx).powi(2);
        if f64::from(cross).sqrt() * 0.5 < 1e-12 {
            continue;
        }
        kept.extend_from_slice(tri);
    }
    asset.indices = kept;
}
