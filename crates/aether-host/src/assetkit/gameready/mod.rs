//! Game-ready gate for AI-generated and DCC meshes.
//!
//! [`gameready`] runs normalize, topology, auto LOD, collision, lightmap UVs,
//! a baked-light check, and a rig check. Each step adds [`aether_diag::Diagnostic`]
//! values. The prepared LOD, hulls, and coverage land in `report.stats`.
//! `apply` copies the prepared mesh back onto `asset`.

mod auto_lod;
mod collision;
mod delight;
mod mesh;
mod normalize;
mod rig;
mod topology;
mod uv2;

use std::fs;
use std::path::Path;

use aether_diag::Report;
use crate::asset_import::{import_asset, ImportOptions};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub use auto_lod::{auto_lod, lod_at_ratio, LodMesh};
pub use collision::{collision, to_json as collision_json, Collision, MAX_HULLS};
pub use delight::delight_check;
pub use mesh::{collision_path, is_lod_file, lod_path, read_obj, write_obj, Axis, GameAsset};
pub use normalize::{class_size_m, normalize};
pub use rig::{humanoid_coverage, rig_check};
pub use topology::{class_budget, drop_degenerates, topology_report};
pub use uv2::{uv2, MIN_QUALITY as UV2_MIN_QUALITY};

use crate::assetkit::{rel_json, code_for, ext_of, pretty, Output, UsageError, SCHEMA};

/// `gameready(asset, class, apply) -> report`.
///
/// Diagnostics describe the mesh as it arrived (scale, degenerates, budget, UVs, rig).
/// `stats` describes the prepared output: budget LOD, hull count, extent after normalize,
/// humanoid coverage, and a hash of that output. `apply` writes the prepared mesh,
/// its lightmap UVs when they cleared the threshold, and the collision back onto `asset`.
pub fn gameready(asset: &mut GameAsset, class: &str, apply: bool) -> Report {
    let class = if class.is_empty() { "prop" } else { class };
    let mut work = asset.clone();
    let mut diagnostics = topology_report(&work, class);
    diagnostics.extend(normalize(&mut work, class));
    let extent = mesh::largest_extent(&work.positions);
    drop_degenerates(&mut work);
    let lod = auto_lod(&work, class);
    let mut lod_asset = GameAsset::new(&work.name);
    lod_asset.positions = lod.positions.clone();
    lod_asset.normals = lod.normals.clone();
    lod_asset.uvs = lod.uvs.clone();
    lod_asset.indices = lod.indices.clone();
    let (built, collision_diags) = collision(&lod_asset);
    diagnostics.extend(collision_diags);
    let (light, uv_diags) = uv2(&lod_asset);
    diagnostics.extend(uv_diags);
    diagnostics.extend(delight_check(&work));
    let (rig_diags, coverage) = rig_check(&work, class);
    diagnostics.extend(rig_diags);
    diagnostics.sort_by(|a, b| {
        a.code
            .cmp(b.code)
            .then(a.span.cmp(&b.span))
            .then(a.message.cmp(&b.message))
    });
    let hash = output_hash(
        &diagnostics,
        lod.triangle_count,
        extent,
        &built,
        coverage,
        light.shipped,
    );
    if apply {
        if light.shipped {
            asset.positions = light.positions;
            asset.normals = light.normals;
            asset.uvs = light.uvs;
            asset.uv2 = light.uv2;
            asset.indices = light.indices;
        } else {
            auto_lod::apply_lod(asset, &lod);
        }
        asset.source_up = Axis::Y;
    }
    let mut report = Report::from_diagnostics(diagnostics);
    if let Some(stats) = report.stats.as_object_mut() {
        stats.insert("budget".into(), serde_json::json!(class_budget(class)));
        stats.insert("extent_m".into(), serde_json::json!(mesh::round6(extent)));
        stats.insert("hash".into(), serde_json::json!(hash));
        stats.insert("hulls".into(), serde_json::json!(built.hulls.len()));
        stats.insert(
            "humanoid_coverage".into(),
            match coverage {
                Some(value) => serde_json::json!(mesh::round6(value)),
                None => serde_json::Value::Null,
            },
        );
        stats.insert(
            "lod_triangles".into(),
            serde_json::json!(lod.triangle_count),
        );
        stats.insert(
            "uv2_quality".into(),
            serde_json::json!((light.quality as f64 * 1000.0).round() / 1000.0),
        );
        stats.insert("uv2_shipped".into(), serde_json::json!(light.shipped));
    }
    report
}

/// What a gate run hands back: the report, the collision to register, and the prepared mesh.
pub struct Gate {
    /// Diagnostics as the mesh arrived, plus the stats of the prepared output.
    pub report: Report,
    /// Primitive fit and convex hulls of the prepared mesh.
    pub collision: Collision,
    /// The mesh after normalize, drop of degenerates, budget LOD, and lightmap UVs.
    pub prepared: GameAsset,
}

/// Load a mesh file and run [`gameready`] on it, without writing anything.
///
/// This is the entry the orchestrator and the `asset_gameready` tool share with the CLI.
pub fn gate_file(path: &Path, class: &str) -> Result<Gate, String> {
    let class = if class.is_empty() { "prop" } else { class };
    if !aether_validate::Rules::standard()
        .tris_max
        .contains_key(class)
    {
        return Err(format!("unknown class {class}"));
    }
    let mut asset = load_asset(path)?;
    asset.name = rel_json(path);
    let report = gameready(&mut asset, class, true);
    let (collision, _) = collision(&asset);
    Ok(Gate {
        report,
        collision,
        prepared: asset,
    })
}

fn output_hash(
    diagnostics: &[aether_diag::Diagnostic],
    lod_tris: usize,
    extent: f64,
    collision: &Collision,
    coverage: Option<f64>,
    uv2_shipped: bool,
) -> String {
    let mut hasher = Sha256::new();
    for diagnostic in diagnostics {
        hasher.update(diagnostic.code.as_bytes());
        hasher.update(b"\n");
        hasher.update(diagnostic.message.as_bytes());
        hasher.update(b"\n");
    }
    hasher.update(lod_tris.to_le_bytes());
    hasher.update(mesh::round6(extent).to_le_bytes());
    hasher.update(collision.fit.as_bytes());
    hasher.update((collision.hulls.len() as u32).to_le_bytes());
    for hull in &collision.hulls {
        hasher.update((hull.len() as u32).to_le_bytes());
        for v in hull {
            for c in v {
                hasher.update(c.to_le_bytes());
            }
        }
    }
    match coverage {
        Some(value) => hasher.update(mesh::round6(value).to_le_bytes()),
        None => hasher.update([0xff]),
    }
    hasher.update([u8::from(uv2_shipped)]);
    let digest = hasher.finalize();
    let mut text = String::with_capacity(64);
    for byte in digest {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// `aether-asset gameready`.
pub fn run(
    path: &Path,
    class: Option<&str>,
    apply: bool,
    json: bool,
) -> Result<Output, UsageError> {
    if !path.is_file() {
        return Err(UsageError::new(format!(
            "asset path does not exist: {}",
            rel_json(&path)
        )));
    }
    let class = class.unwrap_or("prop");
    if !aether_validate::Rules::standard()
        .tris_max
        .contains_key(class)
    {
        return Err(UsageError::new(format!("unknown class {class}")));
    }
    let mut asset = load_asset(path).map_err(UsageError::new)?;
    asset.name = rel_json(&path);
    let report = gameready(&mut asset, class, apply);
    if apply {
        write_apply(path, &asset).map_err(UsageError::new)?;
    }
    let doc = GameReadyDoc {
        schema: SCHEMA,
        command: "gameready",
        ok: report.ok,
        asset: rel_json(&path),
        class,
        apply,
        report: report.clone(),
    };
    let text = format!(
        "gameready {} class={class} ok={} lod={} hulls={}\n",
        rel_json(&path),
        doc.ok,
        doc.report.stats["lod_triangles"],
        doc.report.stats["hulls"],
    );
    Ok(Output {
        json,
        body: if json { pretty(&doc) } else { text },
        code: code_for(&report),
    })
}

fn load_asset(path: &Path) -> Result<GameAsset, String> {
    if ext_of(path) == "obj" {
        let bytes = fs::read(path).map_err(|err| format!("read {}: {err}", path.display()))?;
        return read_obj(&rel_json(&path), &bytes);
    }
    let scene = import_asset(path, &ImportOptions::default())?;
    let mut asset = GameAsset::new(rel_json(&path));
    for joint in &scene.skeleton_joints {
        asset.bones.push(joint.name.clone());
    }
    for part in &scene.parts {
        let base = asset.positions.len() as u32;
        for vertex in &part.mesh.vertices {
            asset.positions.push(vertex.position);
            asset.normals.push(vertex.normal);
        }
        if part.texcoords.len() == part.mesh.vertices.len() {
            asset.uvs.extend_from_slice(&part.texcoords);
        } else {
            asset.uvs.resize(asset.positions.len(), [0.0, 0.0]);
        }
        for index in &part.mesh.indices {
            asset.indices.push(base + index);
        }
        if part.skin_weights.len() == part.mesh.vertices.len() {
            asset.weights.extend_from_slice(&part.skin_weights);
        }
    }
    if asset.uvs.len() != asset.positions.len() {
        asset.uvs.clear();
    }
    if asset.normals.len() != asset.positions.len() {
        asset.normals.clear();
    }
    if asset.weights.len() != asset.positions.len() {
        asset.weights.clear();
    }
    Ok(asset)
}

fn write_apply(path: &Path, asset: &GameAsset) -> Result<(), String> {
    let obj_path = if ext_of(path) == "obj" {
        path.to_path_buf()
    } else {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mesh");
        path.with_file_name(format!("{stem}.gameready.obj"))
    };
    fs::write(&obj_path, write_obj(asset))
        .map_err(|err| format!("write {}: {err}", obj_path.display()))?;
    let collision = collision(asset).0;
    fs::write(collision_path(path), collision_json(&collision))
        .map_err(|err| format!("write collision for {}: {err}", path.display()))?;
    if !asset.uv2.is_empty() {
        let mut name = path
            .file_name()
            .map(|s| s.to_os_string())
            .unwrap_or_default();
        name.push(".uv2.json");
        let uv_path = path.with_file_name(name);
        let body = serde_json::to_vec(&asset.uv2).unwrap_or_default();
        fs::write(&uv_path, body).map_err(|err| format!("write {}: {err}", uv_path.display()))?;
    }
    Ok(())
}

#[derive(Serialize)]
struct GameReadyDoc<'a> {
    schema: &'static str,
    command: &'static str,
    ok: bool,
    asset: String,
    class: &'a str,
    apply: bool,
    report: Report,
}
