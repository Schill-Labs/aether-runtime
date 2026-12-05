//! Automatic multi-level LOD chain generation via [`aether_render::simplify_mesh_lod`].
//!
//! Generates an N-level chain (default 4 levels: `1.0 / 0.5 / 0.25 / 0.125`) with:
//! - Deterministic symmetric Hausdorff-style geometric error (`max_error` and `rms_error`)
//!   accelerated by `parry3d::shape::TriMesh` BVH queries.
//! - Perspective screen-size transition thresholds derived from geometric error and bounding sphere.
//! - Strictly monotonic triangle counts, stopping early when a level cannot reduce further.
//! - Open-border and UV-seam inspection reporting limitations of the underlying simplifier API.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use aether_core::lod::{LodBoundingSphere, LodGroup, LodLevelDesc};
use aether_render::simplify_mesh_lod;
use parry3d::math::Vector;
use parry3d::query::PointQuery;
use parry3d::shape::TriMesh;
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::auto_lod::LodMesh;
use super::mesh::{lod_path, round6, GameAsset};

/// Default number of levels in a generated LOD chain.
pub const DEFAULT_LOD_LEVELS: usize = 4;
/// Default target triangle ratios for a 4-level chain.
pub const DEFAULT_LOD_RATIOS: &[f32] = &[1.0, 0.5, 0.25, 0.125];
/// Default maximum projected pixel error tolerated at the reference viewport height.
pub const DEFAULT_PIXEL_ERROR_TOLERANCE: f32 = 1.5;
/// Default reference viewport height in pixels used to convert pixel error to normalized screen size.
pub const DEFAULT_REFERENCE_VIEWPORT_HEIGHT: f32 = 1080.0;
/// Default deterministic sample budget per direction for surface error measurement.
pub const DEFAULT_ERROR_SAMPLES: usize = 1024;
/// Wire schema for `.lods.json` chain manifests.
pub const LOD_CHAIN_SCHEMA: &str = "aether.lod_chain.v1";

const POS_QUANT_SCALE: f64 = 100_000.0;
const UV_QUANT_SCALE: f64 = 10_000.0;

/// Configuration for [`generate_lod_chain`].
#[derive(Clone, Debug, PartialEq)]
pub struct LodChainConfig {
    /// Target triangle ratios relative to LOD0, sorted descending internally and clamped to `[0.05, 1.0]`.
    pub ratios: Vec<f32>,
    /// Maximum projected geometric error in pixels tolerated when switching to a coarser LOD.
    pub pixel_error_tolerance: f32,
    /// Reference viewport height in pixels matching `pixel_error_tolerance`.
    pub reference_viewport_height: f32,
    /// Deterministic sample count per surface direction (`LOD -> source` and `source -> LOD`).
    pub error_samples: usize,
    /// Minimum triangle count allowed for any simplified level (default `1`).
    pub min_triangles: usize,
}

impl Default for LodChainConfig {
    fn default() -> Self {
        Self {
            ratios: DEFAULT_LOD_RATIOS.to_vec(),
            pixel_error_tolerance: DEFAULT_PIXEL_ERROR_TOLERANCE,
            reference_viewport_height: DEFAULT_REFERENCE_VIEWPORT_HEIGHT,
            error_samples: DEFAULT_ERROR_SAMPLES,
            min_triangles: 1,
        }
    }
}

impl LodChainConfig {
    /// Build a geometric `levels`-deep ratio schedule (`1.0, 0.5, 0.25, ...`, floored at `0.05`).
    pub fn with_level_count(levels: usize) -> Self {
        let count = levels.max(1);
        let ratios = if count == 1 {
            vec![1.0]
        } else if count <= 5 {
            (0..count)
                .map(|i| 0.5_f32.powi(i as i32).max(0.05))
                .collect()
        } else {
            // Even geometric spacing from 1.0 down to simplify_mesh_lod's 0.05 floor.
            let step = 0.05_f32.powf(1.0 / (count - 1) as f32);
            (0..count).map(|i| step.powi(i as i32).max(0.05)).collect()
        };
        Self {
            ratios,
            ..Self::default()
        }
    }
}

/// Deterministic symmetric Hausdorff-style surface error metrics against LOD0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LodErrorMetrics {
    /// Symmetric max point-to-surface distance (`max(LOD -> source, source -> LOD)`).
    pub max_error: f32,
    /// Root-mean-square point-to-surface distance across both sample directions.
    pub rms_error: f32,
    /// Max distance from sampled points on this LOD to the source surface.
    pub forward_max_error: f32,
    /// Max distance from sampled points on the source surface to this LOD.
    pub reverse_max_error: f32,
    /// Total deterministic surface samples evaluated across both directions.
    pub sample_count: usize,
}

/// Per-level open-border and UV-seam preservation measurements.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct LevelSeamStatus {
    /// Number of geometric open-border edges (incident to 1 triangle) in this LOD.
    pub border_edges: usize,
    /// Number of interior 3D edges carrying split UVs in this LOD.
    pub uv_seam_edges: usize,
    /// Max distance from source open-border samples to this LOD's open borders (`0.0` if no borders).
    pub border_max_drift: f32,
    /// Max distance from source UV-seam samples to this LOD's UV seams (`0.0` if no UV seams).
    pub uv_seam_max_drift: f32,
    /// True when open borders disappeared or drifted measurably from the source.
    pub borders_altered: bool,
    /// True when UV seams collapsed or drifted measurably from the source.
    pub uv_seams_altered: bool,
}

/// Chain-wide report of open-border and UV-seam preservation.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SeamBorderReport {
    /// Honest capability flag: `aether_render::simplify_mesh_lod` uses `SimplifyOptions::Permissive`
    /// without `LockBorder` or UV attribute weights, so it cannot guarantee seam/border locking.
    pub api_supports_seam_lock: bool,
    /// Open-border edge count on the source mesh.
    pub source_border_edges: usize,
    /// Interior UV-seam edge count on the source mesh.
    pub source_uv_seam_edges: usize,
    /// True if any simplified level altered open borders.
    pub any_border_altered: bool,
    /// True if any simplified level altered UV seams.
    pub any_uv_seam_altered: bool,
    /// Human-readable warnings/notes describing seam/border findings and API limits.
    pub notes: Vec<String>,
}

/// One generated LOD level inside a [`LodChain`].
#[derive(Clone, Debug)]
pub struct LodChainLevel {
    /// Zero-based LOD index (`0` = finest).
    pub level: u32,
    /// Configured target ratio (`(0.05..=1.0]`).
    pub target_ratio: f32,
    /// Actual `triangle_count / source_triangle_count`.
    pub achieved_ratio: f32,
    /// Optimized mesh buffers returned by [`simplify_mesh_lod`].
    pub mesh: LodMesh,
    /// Measured symmetric geometric error relative to the source mesh.
    pub error: LodErrorMetrics,
    /// Normalized screen-height threshold in `(0.0, 1.0]` derived from `error` and bounding sphere.
    pub screen_size_threshold: f32,
    /// Open-border and UV-seam measurements for this level.
    pub seam_status: LevelSeamStatus,
}

/// Complete multi-level LOD chain generated from one [`GameAsset`].
#[derive(Clone, Debug)]
pub struct LodChain {
    /// Asset name copied from the source [`GameAsset`].
    pub asset_name: String,
    /// Triangle count of the valid source mesh before simplification.
    pub source_triangles: usize,
    /// Local-space bounding sphere of the source mesh.
    pub bounds: LodBoundingSphere,
    /// Monotonically decreasing LOD levels (`0..n`).
    pub levels: Vec<LodChainLevel>,
    /// True when generation stopped before completing all requested ratios.
    pub stopped_early: bool,
    /// Explanation when `stopped_early` is true or the input mesh was empty.
    pub stop_reason: Option<String>,
    /// Chain-wide UV-seam and open-border preservation report.
    pub seam_report: SeamBorderReport,
    /// Deterministic SHA-256 hex digest over bounds, geometry, errors, and thresholds.
    pub content_hash: String,
}

impl LodChain {
    /// Convert this offline chain into a runtime [`LodGroup`] component for `aether_core::lod`.
    ///
    /// When `source_path` is provided, level `0` gets `source_path` and level `k >= 1` gets
    /// `lod_path(source_path, k)` formatted with forward slashes.
    pub fn to_lod_group(&self, source_path: Option<&Path>) -> LodGroup {
        let levels = self
            .levels
            .iter()
            .map(|lvl| {
                let asset_path = source_path.map(|p| {
                    let target = if lvl.level == 0 {
                        p.to_path_buf()
                    } else {
                        lod_path(p, lvl.level)
                    };
                    target.to_string_lossy().replace('\\', "/")
                });
                LodLevelDesc {
                    level: lvl.level,
                    asset_path,
                    screen_size_threshold: lvl.screen_size_threshold,
                    geometric_error: lvl.error.max_error,
                    triangle_count: lvl.mesh.triangle_count as u32,
                }
            })
            .collect();
        LodGroup::new(self.bounds, levels)
    }

    /// Convert a level's [`LodMesh`] into a standalone [`GameAsset`] suitable for OBJ export.
    pub fn level_to_asset(&self, level_index: usize) -> Option<GameAsset> {
        let lvl = self.levels.get(level_index)?;
        let mut out = GameAsset::new(&self.asset_name);
        out.positions = lvl.mesh.positions.clone();
        out.normals = lvl.mesh.normals.clone();
        out.uvs = lvl.mesh.uvs.clone();
        out.indices = lvl.mesh.indices.clone();
        Some(out)
    }
}

/// `Name.obj` -> `Name.obj.lods.json`.
pub fn lod_manifest_path(path: &Path) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    name.push(".lods.json");
    path.with_file_name(name)
}

/// Serialize a [`LodChain`] manifest (runtime [`LodGroup`], measured errors, seam report, hash)
/// as deterministic pretty JSON.
pub fn lod_chain_json(chain: &LodChain, source_path: Option<&Path>) -> Vec<u8> {
    let lod_group = chain.to_lod_group(source_path);
    let doc = LodChainManifest {
        schema: LOD_CHAIN_SCHEMA,
        asset_name: &chain.asset_name,
        source_triangles: chain.source_triangles,
        stopped_early: chain.stopped_early,
        stop_reason: chain.stop_reason.as_deref(),
        content_hash: &chain.content_hash,
        seam_report: &chain.seam_report,
        lod_group,
        levels: chain
            .levels
            .iter()
            .map(|l| LodManifestLevel {
                level: l.level,
                target_ratio: round6(f64::from(l.target_ratio)),
                achieved_ratio: round6(f64::from(l.achieved_ratio)),
                triangles: l.mesh.triangle_count,
                vertices: l.mesh.positions.len(),
                screen_size_threshold: round6(f64::from(l.screen_size_threshold)),
                max_error: round6(f64::from(l.error.max_error)),
                rms_error: round6(f64::from(l.error.rms_error)),
                sample_count: l.error.sample_count,
                seam_status: l.seam_status,
            })
            .collect(),
    };
    let mut text = serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into());
    text.push('\n');
    text.into_bytes()
}

/// Generate a multi-level LOD chain from `asset` using [`simplify_mesh_lod`].
pub fn generate_lod_chain(asset: &GameAsset, config: &LodChainConfig) -> LodChain {
    let ratios = sanitize_ratios(&config.ratios);
    let bounds = LodBoundingSphere::from_positions(&asset.positions);
    let source_tris = collect_valid_triangles(&asset.positions, &asset.indices);

    if asset.positions.is_empty() || source_tris.is_empty() {
        let seam_report = SeamBorderReport {
            api_supports_seam_lock: false,
            source_border_edges: 0,
            source_uv_seam_edges: 0,
            any_border_altered: false,
            any_uv_seam_altered: false,
            notes: Vec::new(),
        };
        let mut chain = LodChain {
            asset_name: asset.name.clone(),
            source_triangles: 0,
            bounds,
            levels: Vec::new(),
            stopped_early: false,
            stop_reason: Some("mesh has no valid triangles".into()),
            seam_report,
            content_hash: String::new(),
        };
        chain.content_hash = compute_chain_hash(&chain);
        return chain;
    }

    let source_tri_count = source_tris.len();
    let sample_budget = config.error_samples.max(64);
    let min_tris = config.min_triangles.max(1);
    let source_tm = build_trimesh(&asset.positions, &source_tris);
    let source_samples = sample_surface_points(&asset.positions, &source_tris, sample_budget);
    let source_topo = analyze_topology(&asset.positions, &asset.uvs, &source_tris);
    let source_border_pts = sample_edge_points(&source_topo.border_segments, 256);
    let source_seam_pts = sample_edge_points(&source_topo.uv_seam_segments, 256);

    let tol_px = if config.pixel_error_tolerance.is_finite() && config.pixel_error_tolerance > 0.0 {
        config.pixel_error_tolerance
    } else {
        DEFAULT_PIXEL_ERROR_TOLERANCE
    };
    let ref_h =
        if config.reference_viewport_height.is_finite() && config.reference_viewport_height > 0.0 {
            config.reference_viewport_height
        } else {
            DEFAULT_REFERENCE_VIEWPORT_HEIGHT
        };

    let mut levels: Vec<LodChainLevel> = Vec::with_capacity(ratios.len());
    let mut stopped_early = false;
    let mut stop_reason = None;
    let mut prev_effective_error = 0.0f32;
    let mut prev_threshold = 1.0f32;
    let mut prev_ratio = 1.0f32;
    let mut any_border_altered = false;
    let mut any_uv_seam_altered = false;

    for (idx, &target_ratio) in ratios.iter().enumerate() {
        let mut cooked = simplify_mesh_lod(
            &asset.positions,
            &asset.normals,
            &asset.uvs,
            &asset.indices,
            target_ratio,
        );

        if let Some(prev) = levels.last() {
            if prev.mesh.triangle_count <= min_tris {
                stopped_early = true;
                stop_reason = Some(format!(
                    "stopped at LOD{idx}: previous level already at {min_tris}-triangle floor"
                ));
                break;
            }
            if cooked.triangle_count == 0 || cooked.triangle_count >= prev.mesh.triangle_count {
                let sub_ratio = (target_ratio / prev.target_ratio.max(0.05)).clamp(0.05, 0.9);
                let chained = simplify_mesh_lod(
                    &prev.mesh.positions,
                    &prev.mesh.normals,
                    &prev.mesh.uvs,
                    &prev.mesh.indices,
                    sub_ratio,
                );
                if chained.triangle_count >= min_tris
                    && chained.triangle_count < prev.mesh.triangle_count
                {
                    cooked = chained;
                } else {
                    stopped_early = true;
                    stop_reason = Some(format!(
                        "stopped at LOD{idx} (target ratio {target_ratio:.3}): simplifier could not reduce below {} triangles",
                        prev.mesh.triangle_count
                    ));
                    break;
                }
            }
            if cooked.triangle_count < min_tris {
                stopped_early = true;
                stop_reason = Some(format!(
                    "stopped at LOD{idx}: simplified count {} fell below min_triangles ({min_tris})",
                    cooked.triangle_count
                ));
                break;
            }
        } else if cooked.triangle_count == 0 {
            stopped_early = true;
            stop_reason = Some("LOD0 simplification produced zero triangles".into());
            break;
        }

        let lod_mesh = LodMesh {
            triangle_count: cooked.triangle_count,
            positions: cooked.positions,
            normals: cooked.normals,
            uvs: if asset.uvs.is_empty() {
                Vec::new()
            } else {
                cooked.uvs
            },
            indices: cooked.indices,
        };

        let lod_tris = collect_valid_triangles(&lod_mesh.positions, &lod_mesh.indices);
        let error = if idx == 0 && target_ratio >= 0.995 {
            LodErrorMetrics {
                max_error: 0.0,
                rms_error: 0.0,
                forward_max_error: 0.0,
                reverse_max_error: 0.0,
                sample_count: 0,
            }
        } else {
            measure_geometric_error(
                source_tm.as_ref(),
                &source_samples,
                &lod_mesh.positions,
                &lod_tris,
                bounds.radius,
                sample_budget,
            )
        };

        let effective_error = error.max_error.max(prev_effective_error);
        let screen_size_threshold = derive_screen_size_threshold(
            idx,
            target_ratio,
            prev_ratio,
            effective_error,
            bounds.radius,
            prev_threshold,
            tol_px,
            ref_h,
        );

        let seam_status = if idx == 0 && target_ratio >= 0.995 {
            LevelSeamStatus {
                border_edges: source_topo.border_segments.len(),
                uv_seam_edges: source_topo.uv_seam_segments.len(),
                border_max_drift: 0.0,
                uv_seam_max_drift: 0.0,
                borders_altered: false,
                uv_seams_altered: false,
            }
        } else {
            evaluate_seam_status(
                &source_topo,
                &source_border_pts,
                &source_seam_pts,
                &lod_mesh.positions,
                &lod_mesh.uvs,
                &lod_tris,
                bounds.radius,
            )
        };

        any_border_altered |= seam_status.borders_altered;
        any_uv_seam_altered |= seam_status.uv_seams_altered;

        let achieved_ratio = lod_mesh.triangle_count as f32 / source_tri_count as f32;
        levels.push(LodChainLevel {
            level: idx as u32,
            target_ratio,
            achieved_ratio,
            mesh: lod_mesh,
            error,
            screen_size_threshold,
            seam_status,
        });

        prev_effective_error = effective_error;
        prev_threshold = screen_size_threshold;
        prev_ratio = target_ratio;
    }

    let mut notes = Vec::new();
    if !source_topo.uv_seam_segments.is_empty() || !source_topo.border_segments.is_empty() {
        notes.push(
            "aether_render::simplify_mesh_lod uses meshopt SimplifyOptions::Permissive without LockBorder or UV attribute weights; UV seams and open borders cannot be locked through the current cook API"
                .into(),
        );
    }
    if any_uv_seam_altered {
        notes.push(format!(
            "source had {} UV seam edges; one or more simplified LODs collapsed or drifted UV seams",
            source_topo.uv_seam_segments.len()
        ));
    }
    if any_border_altered {
        notes.push(format!(
            "source had {} open border edges; one or more simplified LODs altered open borders",
            source_topo.border_segments.len()
        ));
    }

    let seam_report = SeamBorderReport {
        api_supports_seam_lock: false,
        source_border_edges: source_topo.border_segments.len(),
        source_uv_seam_edges: source_topo.uv_seam_segments.len(),
        any_border_altered,
        any_uv_seam_altered,
        notes,
    };

    let mut chain = LodChain {
        asset_name: asset.name.clone(),
        source_triangles: source_tri_count,
        bounds,
        levels,
        stopped_early,
        stop_reason,
        seam_report,
        content_hash: String::new(),
    };
    chain.content_hash = compute_chain_hash(&chain);
    chain
}

fn sanitize_ratios(raw: &[f32]) -> Vec<f32> {
    let mut ratios: Vec<f32> = raw
        .iter()
        .copied()
        .filter(|r| r.is_finite() && *r > 0.0)
        .map(|r| r.clamp(0.05, 1.0))
        .collect();
    if ratios.is_empty() {
        return vec![1.0];
    }
    ratios.sort_by(|a, b| b.total_cmp(a));
    let mut deduped = Vec::with_capacity(ratios.len());
    for r in ratios {
        if deduped
            .last()
            .is_none_or(|prev: &f32| (prev - r).abs() > 1e-4)
        {
            deduped.push(r);
        }
    }
    deduped
}

fn collect_valid_triangles(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[u32; 3]> {
    let mut tris = Vec::with_capacity(indices.len() / 3);
    for tri in indices.as_chunks::<3>().0 {
        let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
        if a == b || b == c || c == a {
            continue;
        }
        let (Some(pa), Some(pb), Some(pc)) = (positions.get(a), positions.get(b), positions.get(c))
        else {
            continue;
        };
        if !pa.iter().all(|v| v.is_finite())
            || !pb.iter().all(|v| v.is_finite())
            || !pc.iter().all(|v| v.is_finite())
        {
            continue;
        }
        if triangle_area2(*pa, *pb, *pc) > 1e-12 {
            tris.push(*tri);
        }
    }
    tris
}

fn triangle_area2(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f64 {
    let ux = f64::from(b[0] - a[0]);
    let uy = f64::from(b[1] - a[1]);
    let uz = f64::from(b[2] - a[2]);
    let vx = f64::from(c[0] - a[0]);
    let vy = f64::from(c[1] - a[1]);
    let vz = f64::from(c[2] - a[2]);
    let cx = uy * vz - uz * vy;
    let cy = uz * vx - ux * vz;
    let cz = ux * vy - uy * vx;
    (cx * cx + cy * cy + cz * cz).sqrt()
}

fn build_trimesh(positions: &[[f32; 3]], tris: &[[u32; 3]]) -> Option<TriMesh> {
    if positions.is_empty() || tris.is_empty() {
        return None;
    }
    let verts: Vec<Vector> = positions
        .iter()
        .map(|p| Vector::new(p[0], p[1], p[2]))
        .collect();
    TriMesh::new(verts, tris.to_vec()).ok()
}

/// Deterministic surface sampling combining strided vertices with area-weighted R2 low-discrepancy
/// interior barycentric samples. Zero RNG, independent of hash iteration order.
fn sample_surface_points(
    positions: &[[f32; 3]],
    tris: &[[u32; 3]],
    budget: usize,
) -> Vec<[f32; 3]> {
    if positions.is_empty() || tris.is_empty() || budget == 0 {
        return Vec::new();
    }
    let mut used = vec![false; positions.len()];
    let mut cdf = Vec::with_capacity(tris.len());
    let mut total_area = 0.0f64;
    for tri in tris {
        used[tri[0] as usize] = true;
        used[tri[1] as usize] = true;
        used[tri[2] as usize] = true;
        let area = 0.5
            * triangle_area2(
                positions[tri[0] as usize],
                positions[tri[1] as usize],
                positions[tri[2] as usize],
            );
        total_area += area;
        cdf.push(total_area);
    }
    let used_verts: Vec<usize> = used
        .iter()
        .enumerate()
        .filter_map(|(i, &u)| u.then_some(i))
        .collect();

    let mut samples = Vec::with_capacity(budget);
    let vert_budget = (budget / 4).min(used_verts.len()).max(1);
    for k in 0..vert_budget {
        let vi = used_verts[(k * used_verts.len()) / vert_budget];
        samples.push(positions[vi]);
    }

    let area_budget = budget.saturating_sub(samples.len());
    if area_budget == 0 || total_area <= 1e-12 {
        return samples;
    }

    // R2 quasi-random sequence constants (1/g and 1/g^2 for plastic constant g ≈ 1.3247179572).
    const ALPHA1: f64 = 0.754_877_666_246_692_7;
    const ALPHA2: f64 = 0.569_840_290_998_053_2;

    for k in 0..area_budget {
        let target = ((k as f64) + 0.5) * total_area / (area_budget as f64);
        let tri_idx = cdf.partition_point(|&c| c < target).min(tris.len() - 1);
        let tri = tris[tri_idx];
        let pa = positions[tri[0] as usize];
        let pb = positions[tri[1] as usize];
        let pc = positions[tri[2] as usize];

        let mut r1 = ((k as f64 + 1.0) * ALPHA1).fract();
        let mut r2 = ((k as f64 + 1.0) * ALPHA2).fract();
        if r1 + r2 > 1.0 {
            r1 = 1.0 - r1;
            r2 = 1.0 - r2;
        }
        let w0 = 1.0 - r1 - r2;
        samples.push([
            (w0 * f64::from(pa[0]) + r1 * f64::from(pb[0]) + r2 * f64::from(pc[0])) as f32,
            (w0 * f64::from(pa[1]) + r1 * f64::from(pb[1]) + r2 * f64::from(pc[1])) as f32,
            (w0 * f64::from(pa[2]) + r1 * f64::from(pb[2]) + r2 * f64::from(pc[2])) as f32,
        ]);
    }
    samples
}

fn measure_geometric_error(
    source_tm: Option<&TriMesh>,
    source_samples: &[[f32; 3]],
    lod_positions: &[[f32; 3]],
    lod_tris: &[[u32; 3]],
    bounding_radius: f32,
    sample_budget: usize,
) -> LodErrorMetrics {
    let Some(source_tm) = source_tm else {
        return LodErrorMetrics::default();
    };
    let Some(lod_tm) = build_trimesh(lod_positions, lod_tris) else {
        return LodErrorMetrics::default();
    };
    let lod_samples = sample_surface_points(lod_positions, lod_tris, sample_budget);
    // Snap f32 ULP dust on flat planes to exact 0.0 without masking real geometric error.
    let noise_floor = 1e-6 * bounding_radius.max(1.0);

    let (fwd_max, fwd_sum_sq, fwd_n) = query_distances(source_tm, &lod_samples, noise_floor);
    let (rev_max, rev_sum_sq, rev_n) = query_distances(&lod_tm, source_samples, noise_floor);
    let total_n = fwd_n + rev_n;
    let rms = if total_n > 0 {
        ((fwd_sum_sq + rev_sum_sq) / total_n as f64).sqrt() as f32
    } else {
        0.0
    };
    LodErrorMetrics {
        max_error: fwd_max.max(rev_max),
        rms_error: if rms < noise_floor { 0.0 } else { rms },
        forward_max_error: fwd_max,
        reverse_max_error: rev_max,
        sample_count: total_n,
    }
}

fn query_distances(tm: &TriMesh, points: &[[f32; 3]], noise_floor: f32) -> (f32, f64, usize) {
    let mut max_d = 0.0f32;
    let mut sum_sq = 0.0f64;
    for p in points {
        let raw = tm.distance_to_local_point(Vector::new(p[0], p[1], p[2]), false);
        let d = if raw.is_finite() && raw >= noise_floor {
            raw
        } else {
            0.0
        };
        max_d = max_d.max(d);
        sum_sq += f64::from(d) * f64::from(d);
    }
    (max_d, sum_sq, points.len())
}

/// Derive a strictly decreasing screen-size threshold from geometric error and bounding sphere.
///
/// Algebraically: at distance `d`, `err_px = 0.5 * H * (e / R) * screen_size`, so
/// `err_px <= tol_px` holds for `screen_size <= (2 * tol_px / H) * (R / e)`.
#[allow(clippy::too_many_arguments)]
fn derive_screen_size_threshold(
    level_index: usize,
    target_ratio: f32,
    prev_ratio: f32,
    effective_error: f32,
    bounding_radius: f32,
    prev_threshold: f32,
    tol_px: f32,
    ref_h: f32,
) -> f32 {
    if level_index == 0 {
        return 1.0;
    }
    let ratio_step = (target_ratio / prev_ratio.max(0.05)).clamp(0.1, 0.85);
    let raw = if bounding_radius > 1e-8 && effective_error > 1e-6 * bounding_radius {
        (2.0 * tol_px / ref_h) * (bounding_radius / effective_error)
    } else {
        prev_threshold * ratio_step
    };
    let upper = prev_threshold * 0.95;
    if prev_threshold > 1e-5 {
        raw.clamp(1e-5, upper.max(1e-5))
    } else {
        prev_threshold * 0.5
    }
}

type QPos = [i64; 3];
type QUv = [i64; 2];
type Segment = ([f32; 3], [f32; 3]);

struct MeshTopology {
    border_segments: Vec<Segment>,
    uv_seam_segments: Vec<Segment>,
}

fn quant_pos(p: [f32; 3]) -> QPos {
    [
        (f64::from(p[0]) * POS_QUANT_SCALE).round() as i64,
        (f64::from(p[1]) * POS_QUANT_SCALE).round() as i64,
        (f64::from(p[2]) * POS_QUANT_SCALE).round() as i64,
    ]
}

fn quant_uv(uv: [f32; 2]) -> QUv {
    [
        (f64::from(uv[0]) * UV_QUANT_SCALE).round() as i64,
        (f64::from(uv[1]) * UV_QUANT_SCALE).round() as i64,
    ]
}

struct EdgeRecord {
    count: u32,
    segment: Segment,
    uv_pairs: BTreeSet<(QUv, QUv)>,
}

fn analyze_topology(positions: &[[f32; 3]], uvs: &[[f32; 2]], tris: &[[u32; 3]]) -> MeshTopology {
    let has_uvs = uvs.len() == positions.len() && !uvs.is_empty();
    let mut edges: BTreeMap<(QPos, QPos), EdgeRecord> = BTreeMap::new();

    for tri in tris {
        for &(i0, i1) in &[(tri[0], tri[1]), (tri[1], tri[2]), (tri[2], tri[0])] {
            let p0 = positions[i0 as usize];
            let p1 = positions[i1 as usize];
            let q0 = quant_pos(p0);
            let q1 = quant_pos(p1);
            if q0 == q1 {
                continue;
            }
            let (key, seg, uv_pair) = if q0 < q1 {
                let uvp = has_uvs.then(|| (quant_uv(uvs[i0 as usize]), quant_uv(uvs[i1 as usize])));
                ((q0, q1), (p0, p1), uvp)
            } else {
                let uvp = has_uvs.then(|| (quant_uv(uvs[i1 as usize]), quant_uv(uvs[i0 as usize])));
                ((q1, q0), (p1, p0), uvp)
            };
            let rec = edges.entry(key).or_insert_with(|| EdgeRecord {
                count: 0,
                segment: seg,
                uv_pairs: BTreeSet::new(),
            });
            rec.count += 1;
            if let Some(pair) = uv_pair {
                rec.uv_pairs.insert(pair);
            }
        }
    }

    let mut border_segments = Vec::new();
    let mut uv_seam_segments = Vec::new();
    for rec in edges.values() {
        if rec.count == 1 {
            border_segments.push(rec.segment);
        } else if rec.uv_pairs.len() >= 2 {
            uv_seam_segments.push(rec.segment);
        }
    }

    MeshTopology {
        border_segments,
        uv_seam_segments,
    }
}

fn sample_edge_points(segments: &[Segment], budget: usize) -> Vec<[f32; 3]> {
    if segments.is_empty() || budget == 0 {
        return Vec::new();
    }
    let step = (segments.len() * 3).div_ceil(budget).max(1);
    let mut out = Vec::with_capacity(budget.min(segments.len() * 3));
    let mut idx = 0usize;
    for &(a, b) in segments {
        let mid = [
            0.5 * (a[0] + b[0]),
            0.5 * (a[1] + b[1]),
            0.5 * (a[2] + b[2]),
        ];
        for pt in [a, mid, b] {
            if idx.is_multiple_of(step) {
                out.push(pt);
            }
            idx += 1;
        }
    }
    out
}

fn max_point_to_segments_dist(points: &[[f32; 3]], segments: &[Segment]) -> f32 {
    if points.is_empty() {
        return 0.0;
    }
    if segments.is_empty() {
        return f32::INFINITY;
    }
    let mut max_sq = 0.0f64;
    for &p in points {
        let mut best_sq = f64::INFINITY;
        for &(a, b) in segments {
            let d2 = point_segment_dist_sq(p, a, b);
            if d2 < best_sq {
                best_sq = d2;
            }
        }
        if best_sq > max_sq {
            max_sq = best_sq;
        }
    }
    max_sq.sqrt() as f32
}

fn point_segment_dist_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3]) -> f64 {
    let abx = f64::from(b[0] - a[0]);
    let aby = f64::from(b[1] - a[1]);
    let abz = f64::from(b[2] - a[2]);
    let apx = f64::from(p[0] - a[0]);
    let apy = f64::from(p[1] - a[1]);
    let apz = f64::from(p[2] - a[2]);
    let denom = abx * abx + aby * aby + abz * abz;
    let t = if denom > 1e-18 {
        ((apx * abx + apy * aby + apz * abz) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = apx - t * abx;
    let dy = apy - t * aby;
    let dz = apz - t * abz;
    dx * dx + dy * dy + dz * dz
}

fn evaluate_seam_status(
    source_topo: &MeshTopology,
    source_border_pts: &[[f32; 3]],
    source_seam_pts: &[[f32; 3]],
    lod_positions: &[[f32; 3]],
    lod_uvs: &[[f32; 2]],
    lod_tris: &[[u32; 3]],
    bounding_radius: f32,
) -> LevelSeamStatus {
    let lod_topo = analyze_topology(lod_positions, lod_uvs, lod_tris);
    let drift_tol = 1e-4 * bounding_radius.max(1.0);

    let border_drift = if source_topo.border_segments.is_empty() {
        0.0
    } else if lod_topo.border_segments.is_empty() {
        bounding_radius.max(1.0)
    } else {
        max_point_to_segments_dist(source_border_pts, &lod_topo.border_segments)
    };
    let borders_altered = !source_topo.border_segments.is_empty()
        && (lod_topo.border_segments.is_empty() || border_drift > drift_tol);

    let uv_seam_drift = if source_topo.uv_seam_segments.is_empty() {
        0.0
    } else if lod_topo.uv_seam_segments.is_empty() {
        bounding_radius.max(1.0)
    } else {
        max_point_to_segments_dist(source_seam_pts, &lod_topo.uv_seam_segments)
    };
    let uv_seams_altered = !source_topo.uv_seam_segments.is_empty()
        && (lod_topo.uv_seam_segments.is_empty() || uv_seam_drift > drift_tol);

    LevelSeamStatus {
        border_edges: lod_topo.border_segments.len(),
        uv_seam_edges: lod_topo.uv_seam_segments.len(),
        border_max_drift: if border_drift < 1e-6 {
            0.0
        } else {
            border_drift
        },
        uv_seam_max_drift: if uv_seam_drift < 1e-6 {
            0.0
        } else {
            uv_seam_drift
        },
        borders_altered,
        uv_seams_altered,
    }
}

fn canonical_f32_bytes(v: f32) -> [u8; 4] {
    let clean = if v == 0.0 { 0.0f32 } else { v };
    clean.to_le_bytes()
}

fn compute_chain_hash(chain: &LodChain) -> String {
    let mut h = Sha256::new();
    h.update((chain.source_triangles as u64).to_le_bytes());
    for c in chain.bounds.center {
        h.update(canonical_f32_bytes(c));
    }
    h.update(canonical_f32_bytes(chain.bounds.radius));
    h.update([u8::from(chain.stopped_early)]);
    h.update((chain.levels.len() as u32).to_le_bytes());
    for lvl in &chain.levels {
        h.update(lvl.level.to_le_bytes());
        h.update(canonical_f32_bytes(lvl.target_ratio));
        h.update(canonical_f32_bytes(lvl.screen_size_threshold));
        h.update(canonical_f32_bytes(lvl.error.max_error));
        h.update(canonical_f32_bytes(lvl.error.rms_error));
        h.update((lvl.mesh.positions.len() as u64).to_le_bytes());
        for p in &lvl.mesh.positions {
            for c in p {
                h.update(canonical_f32_bytes(*c));
            }
        }
        h.update((lvl.mesh.normals.len() as u64).to_le_bytes());
        for n in &lvl.mesh.normals {
            for c in n {
                h.update(canonical_f32_bytes(*c));
            }
        }
        h.update((lvl.mesh.uvs.len() as u64).to_le_bytes());
        for uv in &lvl.mesh.uvs {
            for c in uv {
                h.update(canonical_f32_bytes(*c));
            }
        }
        h.update((lvl.mesh.indices.len() as u64).to_le_bytes());
        for idx in &lvl.mesh.indices {
            h.update(idx.to_le_bytes());
        }
    }
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[derive(Serialize)]
struct LodChainManifest<'a> {
    schema: &'static str,
    asset_name: &'a str,
    source_triangles: usize,
    stopped_early: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop_reason: Option<&'a str>,
    content_hash: &'a str,
    seam_report: &'a SeamBorderReport,
    lod_group: LodGroup,
    levels: Vec<LodManifestLevel>,
}

#[derive(Serialize)]
struct LodManifestLevel {
    level: u32,
    target_ratio: f64,
    achieved_ratio: f64,
    triangles: usize,
    vertices: usize,
    screen_size_threshold: f64,
    max_error: f64,
    rms_error: f64,
    sample_count: usize,
    seam_status: LevelSeamStatus,
}
