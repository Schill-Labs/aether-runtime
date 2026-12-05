//! Generic morph target (blend shape) data model, deterministic CPU evaluator,
//! GPU-ready packed buffer/active-target layout, FACS/ARKit name mapping bridge,
//! and glTF 2.0-compatible morph weight animation tracks.

use crate::animation::Interpolation;
use crate::character_ai::{MorphTarget, MorphTargetRig, FACS_CHANNELS};
use crate::skinned_primitives::SkinnedMeshBlueprint;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Weights with absolute magnitude at or below this threshold are skipped on the fast path.
pub const MORPH_WEIGHT_EPSILON: f32 = 1.0e-7;

/// Squared-magnitude threshold below which a delta vector is treated as zero when packing/compacting.
pub const MORPH_DELTA_EPSILON_SQ: f32 = 1.0e-12;

/// Flag bit on [`PackedMorphDelta::flags`] indicating a non-zero normal delta.
pub const PACKED_MORPH_FLAG_HAS_NORMAL: u32 = 1 << 0;

/// Flag bit on [`PackedMorphDelta::flags`] indicating a non-zero tangent delta.
pub const PACKED_MORPH_FLAG_HAS_TANGENT: u32 = 1 << 1;

#[inline]
fn sanitize_f32(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

#[inline]
fn sanitize_vec3_arr(v: [f32; 3]) -> [f32; 3] {
    [sanitize_f32(v[0]), sanitize_f32(v[1]), sanitize_f32(v[2])]
}

#[inline]
fn vec3_len_sq(v: [f32; 3]) -> f32 {
    v[0] * v[0] + v[1] * v[1] + v[2] * v[2]
}

// ============================================================================
// 1. Generic Morph Target Data Model
// ============================================================================

/// Sparse per-vertex displacement for a single morph target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SparseMorphDelta {
    pub vertex_index: u32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 3],
}

impl SparseMorphDelta {
    pub fn new(vertex_index: u32, position: [f32; 3], normal: [f32; 3], tangent: [f32; 3]) -> Self {
        Self {
            vertex_index,
            position: sanitize_vec3_arr(position),
            normal: sanitize_vec3_arr(normal),
            tangent: sanitize_vec3_arr(tangent),
        }
    }

    #[inline]
    pub fn has_position(&self) -> bool {
        vec3_len_sq(self.position) > MORPH_DELTA_EPSILON_SQ
    }

    #[inline]
    pub fn has_normal(&self) -> bool {
        vec3_len_sq(self.normal) > MORPH_DELTA_EPSILON_SQ
    }

    #[inline]
    pub fn has_tangent(&self) -> bool {
        vec3_len_sq(self.tangent) > MORPH_DELTA_EPSILON_SQ
    }

    #[inline]
    pub fn is_zero(&self) -> bool {
        !self.has_position() && !self.has_normal() && !self.has_tangent()
    }
}

/// Dense per-vertex delta arrays for a morph target.
/// Any attribute vector may be empty if the target does not displace that attribute;
/// when non-empty, its length matches the mesh's `vertex_count`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DenseMorphDeltas {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 3]>,
}

impl DenseMorphDeltas {
    pub fn is_empty(&self) -> bool {
        self.positions.is_empty() && self.normals.is_empty() && self.tangents.is_empty()
    }

    pub fn has_normals(&self) -> bool {
        !self.normals.is_empty()
    }

    pub fn has_tangents(&self) -> bool {
        !self.tangents.is_empty()
    }
}

/// Storage format for a single morph target's vertex displacements.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum MorphDeltaStorage {
    /// Only vertices with non-zero displacement, sorted ascending by `vertex_index`.
    Sparse(Vec<SparseMorphDelta>),
    /// Full per-vertex arrays aligned to mesh vertex order.
    Dense(DenseMorphDeltas),
}

impl MorphDeltaStorage {
    pub fn is_sparse(&self) -> bool {
        matches!(self, Self::Sparse(_))
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Self::Sparse(deltas) => deltas.is_empty(),
            Self::Dense(dense) => dense.is_empty(),
        }
    }

    pub fn has_normals(&self) -> bool {
        match self {
            Self::Sparse(deltas) => deltas.iter().any(SparseMorphDelta::has_normal),
            Self::Dense(dense) => dense.has_normals(),
        }
    }

    pub fn has_tangents(&self) -> bool {
        match self {
            Self::Sparse(deltas) => deltas.iter().any(SparseMorphDelta::has_tangent),
            Self::Dense(dense) => dense.has_tangents(),
        }
    }

    /// Return all non-zero deltas in ascending `vertex_index` order.
    pub fn to_sparse(&self) -> Vec<SparseMorphDelta> {
        match self {
            Self::Sparse(deltas) => canonicalize_sparse_deltas(deltas.iter().copied()),
            Self::Dense(dense) => {
                let count = dense
                    .positions
                    .len()
                    .max(dense.normals.len())
                    .max(dense.tangents.len());
                let mut out = Vec::new();
                for vi in 0..count {
                    let p = dense.positions.get(vi).copied().unwrap_or([0.0; 3]);
                    let n = dense.normals.get(vi).copied().unwrap_or([0.0; 3]);
                    let t = dense.tangents.get(vi).copied().unwrap_or([0.0; 3]);
                    let entry = SparseMorphDelta::new(vi as u32, p, n, t);
                    if !entry.is_zero() {
                        out.push(entry);
                    }
                }
                out
            }
        }
    }

    /// Expand storage to dense arrays of length `vertex_count` (empty for unused attributes).
    pub fn to_dense(&self, vertex_count: usize) -> DenseMorphDeltas {
        match self {
            Self::Dense(dense) => {
                let resize_channel = |src: &[[f32; 3]]| -> Vec<[f32; 3]> {
                    if src.is_empty() {
                        return Vec::new();
                    }
                    let mut out = vec![[0.0; 3]; vertex_count];
                    let n = vertex_count.min(src.len());
                    for i in 0..n {
                        out[i] = sanitize_vec3_arr(src[i]);
                    }
                    out
                };
                DenseMorphDeltas {
                    positions: resize_channel(&dense.positions),
                    normals: resize_channel(&dense.normals),
                    tangents: resize_channel(&dense.tangents),
                }
            }
            Self::Sparse(deltas) => {
                let has_p = deltas.iter().any(SparseMorphDelta::has_position);
                let has_n = deltas.iter().any(SparseMorphDelta::has_normal);
                let has_t = deltas.iter().any(SparseMorphDelta::has_tangent);
                let mut positions = if has_p {
                    vec![[0.0; 3]; vertex_count]
                } else {
                    Vec::new()
                };
                let mut normals = if has_n {
                    vec![[0.0; 3]; vertex_count]
                } else {
                    Vec::new()
                };
                let mut tangents = if has_t {
                    vec![[0.0; 3]; vertex_count]
                } else {
                    Vec::new()
                };
                for d in deltas {
                    let vi = d.vertex_index as usize;
                    if vi >= vertex_count {
                        continue;
                    }
                    if has_p {
                        positions[vi][0] += d.position[0];
                        positions[vi][1] += d.position[1];
                        positions[vi][2] += d.position[2];
                    }
                    if has_n {
                        normals[vi][0] += d.normal[0];
                        normals[vi][1] += d.normal[1];
                        normals[vi][2] += d.normal[2];
                    }
                    if has_t {
                        tangents[vi][0] += d.tangent[0];
                        tangents[vi][1] += d.tangent[1];
                        tangents[vi][2] += d.tangent[2];
                    }
                }
                DenseMorphDeltas {
                    positions,
                    normals,
                    tangents,
                }
            }
        }
    }
}

type DeltaTriple = ([f32; 3], [f32; 3], [f32; 3]);

/// Sort sparse deltas deterministically by `vertex_index`, coalescing duplicate indices and dropping zeros.
fn canonicalize_sparse_deltas(
    iter: impl IntoIterator<Item = SparseMorphDelta>,
) -> Vec<SparseMorphDelta> {
    let mut by_vert: BTreeMap<u32, DeltaTriple> = BTreeMap::new();
    for raw in iter {
        let p = sanitize_vec3_arr(raw.position);
        let n = sanitize_vec3_arr(raw.normal);
        let t = sanitize_vec3_arr(raw.tangent);
        let entry = by_vert
            .entry(raw.vertex_index)
            .or_insert(([0.0; 3], [0.0; 3], [0.0; 3]));
        for k in 0..3 {
            entry.0[k] += p[k];
            entry.1[k] += n[k];
            entry.2[k] += t[k];
        }
    }
    by_vert
        .into_iter()
        .filter_map(|(vi, (p, n, t))| {
            let d = SparseMorphDelta::new(vi, p, n, t);
            (!d.is_zero()).then_some(d)
        })
        .collect()
}

/// A single named morph target (blend shape) on a mesh.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NamedMorphTarget {
    pub name: String,
    pub default_weight: f32,
    pub deltas: MorphDeltaStorage,
}

impl NamedMorphTarget {
    /// Construct a sparse named morph target (canonicalized into ascending `vertex_index` order).
    pub fn sparse(
        name: impl Into<String>,
        default_weight: f32,
        deltas: Vec<SparseMorphDelta>,
    ) -> Self {
        Self {
            name: name.into(),
            default_weight: sanitize_f32(default_weight),
            deltas: MorphDeltaStorage::Sparse(canonicalize_sparse_deltas(deltas)),
        }
    }

    /// Construct a dense named morph target from per-vertex delta arrays.
    pub fn dense(
        name: impl Into<String>,
        default_weight: f32,
        positions: Vec<[f32; 3]>,
        normals: Vec<[f32; 3]>,
        tangents: Vec<[f32; 3]>,
    ) -> Self {
        Self {
            name: name.into(),
            default_weight: sanitize_f32(default_weight),
            deltas: MorphDeltaStorage::Dense(DenseMorphDeltas {
                positions: positions.into_iter().map(sanitize_vec3_arr).collect(),
                normals: normals.into_iter().map(sanitize_vec3_arr).collect(),
                tangents: tangents.into_iter().map(sanitize_vec3_arr).collect(),
            }),
        }
    }
}

/// Per-mesh collection of named morph targets (blend shapes) with default weights.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MorphTargetSet {
    pub vertex_count: usize,
    pub targets: Vec<NamedMorphTarget>,
}

impl MorphTargetSet {
    pub fn new(vertex_count: usize) -> Self {
        Self {
            vertex_count,
            targets: Vec::new(),
        }
    }

    pub fn with_targets(vertex_count: usize, targets: Vec<NamedMorphTarget>) -> Self {
        Self {
            vertex_count,
            targets,
        }
    }

    pub fn push(&mut self, target: NamedMorphTarget) -> usize {
        let idx = self.targets.len();
        self.targets.push(target);
        idx
    }

    pub fn len(&self) -> usize {
        self.targets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }

    pub fn target_names(&self) -> Vec<&str> {
        self.targets.iter().map(|t| t.name.as_str()).collect()
    }

    pub fn default_weights(&self) -> Vec<f32> {
        self.targets.iter().map(|t| t.default_weight).collect()
    }

    pub fn set_default_weights(&mut self, weights: &[f32]) {
        for (target, &w) in self.targets.iter_mut().zip(weights.iter()) {
            target.default_weight = sanitize_f32(w);
        }
    }

    /// Find target index by exact name match.
    pub fn find_target_exact(&self, name: &str) -> Option<usize> {
        self.targets.iter().position(|t| t.name == name)
    }

    /// Find target index by exact name match first, then ASCII case-insensitive match.
    pub fn find_target(&self, name: &str) -> Option<usize> {
        self.find_target_exact(name).or_else(|| {
            self.targets
                .iter()
                .position(|t| t.name.eq_ignore_ascii_case(name))
        })
    }

    /// Build a weight vector starting from `default_weights()` and applying `(name, weight)` overrides.
    pub fn resolve_weights(&self, named_weights: &[(&str, f32)]) -> Vec<f32> {
        let mut weights = self.default_weights();
        for &(name, w) in named_weights {
            if let Some(idx) = self.find_target(name) {
                weights[idx] = sanitize_f32(w);
            }
        }
        weights
    }

    /// Precompute name-based mapping between ARKit/FACS channels (`FACS_CHANNELS`) and this target set.
    pub fn facs_mapping(&self) -> FacsMorphMapping {
        FacsMorphMapping::from_target_set(self)
    }

    /// Convert an existing 52-channel ARKit/FACS [`MorphTargetRig`] into a generic [`MorphTargetSet`].
    ///
    /// Preserves all targets and maps each FACS channel index to its canonical name in [`FACS_CHANNELS`].
    pub fn from_morph_target_rig(rig: &MorphTargetRig, vertex_count: usize) -> Self {
        let mut grouped: BTreeMap<usize, Vec<SparseMorphDelta>> = BTreeMap::new();
        for target in &rig.targets {
            if target.channel >= FACS_CHANNELS.len() {
                continue;
            }
            let entry = grouped.entry(target.channel).or_default();
            for &(vi, dp, dn) in &target.deltas {
                if vi < vertex_count {
                    entry.push(SparseMorphDelta::new(
                        vi as u32,
                        dp.to_array(),
                        dn.to_array(),
                        [0.0; 3],
                    ));
                }
            }
        }
        let targets = grouped
            .into_iter()
            .map(|(ch, deltas)| NamedMorphTarget::sparse(FACS_CHANNELS[ch], 0.0, deltas))
            .collect();
        Self {
            vertex_count,
            targets,
        }
    }

    /// Convert a procedural [`SkinnedMeshBlueprint`]'s sparse FACS morph deltas into a [`MorphTargetSet`].
    pub fn from_skinned_blueprint(bp: &SkinnedMeshBlueprint) -> Self {
        let vertex_count = bp.positions.len();
        let mut grouped: BTreeMap<usize, Vec<SparseMorphDelta>> = BTreeMap::new();
        for d in &bp.morph_deltas {
            let ch = usize::from(d.channel);
            if ch >= FACS_CHANNELS.len() || (d.vertex_index as usize) >= vertex_count {
                continue;
            }
            grouped.entry(ch).or_default().push(SparseMorphDelta::new(
                d.vertex_index,
                d.pos_delta,
                d.normal_delta,
                [0.0; 3],
            ));
        }
        let targets = grouped
            .into_iter()
            .map(|(ch, deltas)| NamedMorphTarget::sparse(FACS_CHANNELS[ch], 0.0, deltas))
            .collect();
        Self {
            vertex_count,
            targets,
        }
    }

    /// Evaluate morph targets deterministically on the CPU, returning morphed positions,
    /// renormalized normals, and (if provided) re-orthogonalized tangents.
    pub fn evaluate_cpu(
        &self,
        base_positions: &[[f32; 3]],
        base_normals: &[[f32; 3]],
        base_tangents: Option<&[[f32; 4]]>,
        weights: &[f32],
    ) -> MorphEvalOutput {
        let mut out = MorphEvalOutput::default();
        self.evaluate_cpu_into(
            base_positions,
            base_normals,
            base_tangents,
            weights,
            &mut out,
        );
        out
    }

    /// Deterministic CPU morph evaluation reusing `out` buffers.
    ///
    /// - Arbitrary finite weights are supported (including negative weights and overdrive `> 1.0`).
    /// - Fast path when all weights are zero (copies base geometry without iterating deltas).
    /// - Fast path for sparse targets (only visits displaced vertices and renormalizes dirty normals).
    pub fn evaluate_cpu_into(
        &self,
        base_positions: &[[f32; 3]],
        base_normals: &[[f32; 3]],
        base_tangents: Option<&[[f32; 4]]>,
        weights: &[f32],
        out: &mut MorphEvalOutput,
    ) {
        out.positions.clear();
        out.positions.extend_from_slice(base_positions);
        out.normals.clear();
        out.normals.extend_from_slice(base_normals);
        out.tangents.clear();
        if let Some(tans) = base_tangents {
            out.tangents.extend_from_slice(tans);
        }

        let n = base_positions.len();
        if n == 0 || self.targets.is_empty() || weights.is_empty() {
            return;
        }

        // Collect active targets in ascending target index order for deterministic accumulation.
        let active: Vec<(usize, f32)> = weights
            .iter()
            .enumerate()
            .take(self.targets.len())
            .filter_map(|(idx, &w)| {
                (w.is_finite() && w.abs() > MORPH_WEIGHT_EPSILON).then_some((idx, w))
            })
            .collect();

        if active.is_empty() {
            return;
        }

        let mut all_normals_dirty = false;
        let mut all_tangents_dirty = false;
        let mut dirty_normals: Vec<usize> = Vec::new();
        let mut dirty_tangents: Vec<usize> = Vec::new();

        for &(ti, w) in &active {
            match &self.targets[ti].deltas {
                MorphDeltaStorage::Sparse(deltas) => {
                    for d in deltas {
                        let vi = d.vertex_index as usize;
                        if vi >= n {
                            continue;
                        }
                        if d.position != [0.0; 3] {
                            out.positions[vi][0] += d.position[0] * w;
                            out.positions[vi][1] += d.position[1] * w;
                            out.positions[vi][2] += d.position[2] * w;
                        }
                        if d.normal != [0.0; 3] && vi < out.normals.len() {
                            out.normals[vi][0] += d.normal[0] * w;
                            out.normals[vi][1] += d.normal[1] * w;
                            out.normals[vi][2] += d.normal[2] * w;
                            if !all_normals_dirty {
                                dirty_normals.push(vi);
                            }
                        }
                        if d.tangent != [0.0; 3] && vi < out.tangents.len() {
                            out.tangents[vi][0] += d.tangent[0] * w;
                            out.tangents[vi][1] += d.tangent[1] * w;
                            out.tangents[vi][2] += d.tangent[2] * w;
                            if !all_tangents_dirty {
                                dirty_tangents.push(vi);
                            }
                        }
                    }
                }
                MorphDeltaStorage::Dense(dense) => {
                    if !dense.positions.is_empty() {
                        let count = n.min(dense.positions.len());
                        for vi in 0..count {
                            let dp = dense.positions[vi];
                            out.positions[vi][0] += dp[0] * w;
                            out.positions[vi][1] += dp[1] * w;
                            out.positions[vi][2] += dp[2] * w;
                        }
                    }
                    if !dense.normals.is_empty() && !out.normals.is_empty() {
                        let count = out.normals.len().min(dense.normals.len());
                        for vi in 0..count {
                            let dn = dense.normals[vi];
                            out.normals[vi][0] += dn[0] * w;
                            out.normals[vi][1] += dn[1] * w;
                            out.normals[vi][2] += dn[2] * w;
                        }
                        all_normals_dirty = true;
                    }
                    if !dense.tangents.is_empty() && !out.tangents.is_empty() {
                        let count = out.tangents.len().min(dense.tangents.len());
                        for vi in 0..count {
                            let dt = dense.tangents[vi];
                            out.tangents[vi][0] += dt[0] * w;
                            out.tangents[vi][1] += dt[1] * w;
                            out.tangents[vi][2] += dt[2] * w;
                        }
                        all_tangents_dirty = true;
                    }
                }
            }
        }

        // Renormalize touched normals.
        if all_normals_dirty {
            for (dst, &base) in out.normals.iter_mut().zip(base_normals.iter()) {
                renormalize_normal(dst, base);
            }
        } else if !dirty_normals.is_empty() {
            dirty_normals.sort_unstable();
            dirty_normals.dedup();
            for &vi in &dirty_normals {
                renormalize_normal(&mut out.normals[vi], base_normals[vi]);
            }
        }

        // Re-orthogonalize & renormalize touched tangents (preserving handedness w).
        if let Some(base_tans) = base_tangents {
            if all_tangents_dirty || all_normals_dirty {
                for (vi, (dst, &base)) in out.tangents.iter_mut().zip(base_tans.iter()).enumerate()
                {
                    let n_opt = out.normals.get(vi).copied();
                    renormalize_tangent(dst, n_opt, base);
                }
            } else if !dirty_tangents.is_empty() || !dirty_normals.is_empty() {
                dirty_tangents.extend_from_slice(&dirty_normals);
                dirty_tangents.sort_unstable();
                dirty_tangents.dedup();
                for &vi in &dirty_tangents {
                    if vi < out.tangents.len() {
                        let n_opt = out.normals.get(vi).copied();
                        renormalize_tangent(&mut out.tangents[vi], n_opt, base_tans[vi]);
                    }
                }
            }
        }
    }

    /// Pack this target set into a GPU-ready vertex-major CSR storage buffer layout.
    pub fn pack_for_gpu(&self) -> PackedMorphMeshGpu {
        PackedMorphMeshGpu::from_target_set(self)
    }
}

#[inline]
fn renormalize_normal(cur: &mut [f32; 3], base: [f32; 3]) {
    let v = Vec3::from_array(*cur);
    if let Some(unit) = v.try_normalize() {
        *cur = unit.to_array();
    } else {
        let fallback = Vec3::from_array(base).try_normalize().unwrap_or(Vec3::Y);
        *cur = fallback.to_array();
    }
}

#[inline]
fn renormalize_tangent(cur: &mut [f32; 4], normal: Option<[f32; 3]>, base: [f32; 4]) {
    let w_sign = if base[3] < 0.0 { -1.0 } else { 1.0 };
    let raw_t = Vec3::new(cur[0], cur[1], cur[2]);
    let ortho = if let Some(n_arr) = normal {
        let n = Vec3::from_array(n_arr);
        raw_t - n * n.dot(raw_t)
    } else {
        raw_t
    };
    let unit = ortho
        .try_normalize()
        .or_else(|| raw_t.try_normalize())
        .or_else(|| Vec3::new(base[0], base[1], base[2]).try_normalize())
        .unwrap_or(Vec3::X);
    *cur = [unit.x, unit.y, unit.z, w_sign];
}

/// Output buffers produced by CPU morph evaluation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MorphEvalOutput {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tangents: Vec<[f32; 4]>,
}

/// Convenience free function for deterministic CPU morph evaluation.
pub fn evaluate_morph_targets(
    base_positions: &[[f32; 3]],
    base_normals: &[[f32; 3]],
    base_tangents: Option<&[[f32; 4]]>,
    targets: &MorphTargetSet,
    weights: &[f32],
) -> MorphEvalOutput {
    targets.evaluate_cpu(base_positions, base_normals, base_tangents, weights)
}

// ============================================================================
// 2. GPU-Ready Packed Layout (Plain Data Structs, Zero GPU Dependency)
// ============================================================================

/// Per-vertex CSR range into [`PackedMorphMeshGpu::deltas`] (8 bytes, std430-compatible).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackedMorphVertexRange {
    pub offset: u32,
    pub count: u32,
}

/// Packed sparse vertex delta for a GPU storage buffer (48 bytes, 16-byte std430/WGSL aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PackedMorphDelta {
    pub pos_delta: [f32; 3],
    pub vertex_index: u32,
    pub normal_delta: [f32; 3],
    pub target_index: u32,
    pub tangent_delta: [f32; 3],
    pub flags: u32,
}

/// Single active morph target entry for per-frame GPU upload (16 bytes, std430/uniform aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ActiveMorphTarget {
    pub target_index: u32,
    pub weight: f32,
    pub _pad: [u32; 2],
}

/// Static per-mesh CSR delta buffer layout ready for renderer upload (vertex or compute shader).
///
/// Generalizes the 52-channel ARKit CSR buffer in `aether-render` to arbitrary `N` named targets
/// with position, normal, and tangent deltas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PackedMorphMeshGpu {
    pub vertex_count: u32,
    pub target_count: u32,
    pub has_normals: bool,
    pub has_tangents: bool,
    /// Length `== vertex_count`. `vertex_ranges[v]` spans `deltas[offset .. offset + count]`.
    pub vertex_ranges: Vec<PackedMorphVertexRange>,
    /// Sparse deltas grouped by `vertex_index`, then ascending `target_index`.
    pub deltas: Vec<PackedMorphDelta>,
    /// Non-zero delta count per target (`len == target_count`).
    pub target_delta_counts: Vec<u32>,
}

impl PackedMorphMeshGpu {
    /// Pack a [`MorphTargetSet`] into a deterministic vertex-major CSR layout.
    pub fn from_target_set(set: &MorphTargetSet) -> Self {
        let vertex_count = set.vertex_count;
        let target_count = set.targets.len();
        let mut per_vertex: Vec<Vec<PackedMorphDelta>> = vec![Vec::new(); vertex_count];
        let mut target_delta_counts = vec![0u32; target_count];
        let mut has_normals = false;
        let mut has_tangents = false;

        for (ti, target) in set.targets.iter().enumerate() {
            let sparse = target.deltas.to_sparse();
            for d in sparse {
                let vi = d.vertex_index as usize;
                if vi >= vertex_count {
                    continue;
                }
                let mut flags = 0u32;
                if d.has_normal() {
                    flags |= PACKED_MORPH_FLAG_HAS_NORMAL;
                    has_normals = true;
                }
                if d.has_tangent() {
                    flags |= PACKED_MORPH_FLAG_HAS_TANGENT;
                    has_tangents = true;
                }
                per_vertex[vi].push(PackedMorphDelta {
                    pos_delta: d.position,
                    vertex_index: d.vertex_index,
                    normal_delta: d.normal,
                    target_index: ti as u32,
                    tangent_delta: d.tangent,
                    flags,
                });
                target_delta_counts[ti] += 1;
            }
        }

        let mut vertex_ranges = Vec::with_capacity(vertex_count);
        let total_deltas: usize = per_vertex.iter().map(Vec::len).sum();
        let mut deltas = Vec::with_capacity(total_deltas);
        for mut list in per_vertex {
            // Targets are inserted in ascending `ti`, keeping deterministic target order per vertex.
            let offset = deltas.len() as u32;
            let count = list.len() as u32;
            vertex_ranges.push(PackedMorphVertexRange { offset, count });
            deltas.append(&mut list);
        }

        Self {
            vertex_count: vertex_count as u32,
            target_count: target_count as u32,
            has_normals,
            has_tangents,
            vertex_ranges,
            deltas,
            target_delta_counts,
        }
    }

    /// Total byte size of the static GPU buffers (`vertex_ranges` + `deltas`).
    pub fn gpu_buffer_bytes(&self) -> usize {
        self.vertex_ranges.len() * std::mem::size_of::<PackedMorphVertexRange>()
            + self.deltas.len() * std::mem::size_of::<PackedMorphDelta>()
    }

    /// Reference CPU evaluation over the packed GPU layout (matches the intended GPU compute kernel).
    pub fn evaluate_cpu(
        &self,
        base_positions: &[[f32; 3]],
        base_normals: &[[f32; 3]],
        base_tangents: Option<&[[f32; 4]]>,
        frame: &PackedMorphFrameGpu,
    ) -> MorphEvalOutput {
        let mut out = MorphEvalOutput {
            positions: base_positions.to_vec(),
            normals: base_normals.to_vec(),
            tangents: base_tangents.map_or_else(Vec::new, |t| t.to_vec()),
        };
        if frame.active_targets.is_empty() || base_positions.is_empty() {
            return out;
        }
        let n = base_positions.len().min(self.vertex_ranges.len());
        for vi in 0..n {
            let range = self.vertex_ranges[vi];
            if range.count == 0 {
                continue;
            }
            let start = range.offset as usize;
            let end = start
                .saturating_add(range.count as usize)
                .min(self.deltas.len());
            let mut n_dirty = false;
            let mut t_dirty = false;
            for delta in &self.deltas[start..end] {
                let w = frame
                    .weights
                    .get(delta.target_index as usize)
                    .copied()
                    .unwrap_or(0.0);
                if !w.is_finite() || w.abs() <= MORPH_WEIGHT_EPSILON {
                    continue;
                }
                out.positions[vi][0] += delta.pos_delta[0] * w;
                out.positions[vi][1] += delta.pos_delta[1] * w;
                out.positions[vi][2] += delta.pos_delta[2] * w;
                if (delta.flags & PACKED_MORPH_FLAG_HAS_NORMAL) != 0 && vi < out.normals.len() {
                    out.normals[vi][0] += delta.normal_delta[0] * w;
                    out.normals[vi][1] += delta.normal_delta[1] * w;
                    out.normals[vi][2] += delta.normal_delta[2] * w;
                    n_dirty = true;
                }
                if (delta.flags & PACKED_MORPH_FLAG_HAS_TANGENT) != 0 && vi < out.tangents.len() {
                    out.tangents[vi][0] += delta.tangent_delta[0] * w;
                    out.tangents[vi][1] += delta.tangent_delta[1] * w;
                    out.tangents[vi][2] += delta.tangent_delta[2] * w;
                    t_dirty = true;
                }
            }
            if n_dirty {
                renormalize_normal(&mut out.normals[vi], base_normals[vi]);
            }
            if (t_dirty || n_dirty) && vi < out.tangents.len() {
                if let Some(base_tans) = base_tangents {
                    let n_opt = out.normals.get(vi).copied();
                    renormalize_tangent(&mut out.tangents[vi], n_opt, base_tans[vi]);
                }
            }
        }
        out
    }
}

/// Per-frame GPU upload payload carrying active morph targets and the dense weight array.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PackedMorphFrameGpu {
    /// Non-zero active targets sorted by ascending `target_index`.
    pub active_targets: Vec<ActiveMorphTarget>,
    /// Dense sanitized weight array (`len == target_count`) for O(1) lookup by `target_index`.
    pub weights: Vec<f32>,
}

impl PackedMorphFrameGpu {
    pub fn from_weights(target_count: usize, weights: &[f32]) -> Self {
        let mut dense = vec![0.0f32; target_count];
        let mut active_targets = Vec::new();
        for (idx, &raw) in weights.iter().enumerate().take(target_count) {
            let w = sanitize_f32(raw);
            dense[idx] = w;
            if w.abs() > MORPH_WEIGHT_EPSILON {
                active_targets.push(ActiveMorphTarget {
                    target_index: idx as u32,
                    weight: w,
                    _pad: [0; 2],
                });
            }
        }
        Self {
            active_targets,
            weights: dense,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.active_targets.is_empty()
    }

    /// Return up to `max_active` strongest active targets ordered by `|weight|` descending
    /// (with deterministic ascending `target_index` tie-break).
    pub fn top_k_active(&self, max_active: usize) -> Vec<ActiveMorphTarget> {
        let mut sorted = self.active_targets.clone();
        sorted.sort_by(|a, b| {
            b.weight
                .abs()
                .total_cmp(&a.weight.abs())
                .then_with(|| a.target_index.cmp(&b.target_index))
        });
        sorted.truncate(max_active);
        sorted
    }
}

// ============================================================================
// 3. ARKit / FACS Bridge Adapter
// ============================================================================

/// Normalize a blend shape name to a canonical lowercase alphanumeric key for fuzzy FACS matching.
fn normalize_facs_key(name: &str) -> String {
    let trimmed = name.trim();
    // Strip DCC node/blendshape prefixes like "Head.jawOpen" or "blendShape1:eyeBlinkLeft".
    let bare = trimmed
        .rsplit_once('.')
        .or_else(|| trimmed.rsplit_once(':'))
        .map_or(trimmed, |(_, rhs)| rhs);

    // Handle trailing `_L` / `_R` side conventions (e.g. `eyeBlink_L` -> `eyeblinkleft`).
    let lower = bare.to_ascii_lowercase();
    let expanded = if let Some(stem) = lower.strip_suffix("_l") {
        format!("{stem}left")
    } else if let Some(stem) = lower.strip_suffix("_r") {
        format!("{stem}right")
    } else {
        lower
    };

    expanded
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Match an arbitrary morph target name against the 52 canonical ARKit/FACS channels.
///
/// Resolution order: exact match -> ASCII case-insensitive -> prefix-stripped / normalized
/// alphanumeric (supporting `jaw_open`, `ARKit.jawOpen`, `eyeBlink_L`, etc.).
pub fn match_facs_channel(name: &str) -> Option<usize> {
    if let Some(exact) = FACS_CHANNELS.iter().position(|&c| c == name) {
        return Some(exact);
    }
    if let Some(ci) = FACS_CHANNELS
        .iter()
        .position(|&c| c.eq_ignore_ascii_case(name))
    {
        return Some(ci);
    }
    let key = normalize_facs_key(name);
    if key.is_empty() {
        return None;
    }
    FACS_CHANNELS
        .iter()
        .position(|&c| c.to_ascii_lowercase() == key)
}

/// Precomputed name-based bridge between the 52 ARKit/FACS channels and a [`MorphTargetSet`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FacsMorphMapping {
    /// Indexed by FACS channel (`0..52`); holds matched target index in the `MorphTargetSet`.
    pub facs_to_target: Vec<Option<usize>>,
    /// Deterministic sorted list of `(facs_channel, target_index)` pairs.
    pub mapped_pairs: Vec<(usize, usize)>,
}

impl FacsMorphMapping {
    pub fn from_target_set(targets: &MorphTargetSet) -> Self {
        let names: Vec<&str> = targets.target_names();
        Self::from_target_names(&names)
    }

    pub fn from_target_names<S: AsRef<str>>(names: &[S]) -> Self {
        let mut facs_to_target = vec![None; FACS_CHANNELS.len()];
        // First pass: exact matches take precedence.
        for (ti, name) in names.iter().enumerate() {
            if let Some(ch) = FACS_CHANNELS.iter().position(|&c| c == name.as_ref()) {
                if facs_to_target[ch].is_none() {
                    facs_to_target[ch] = Some(ti);
                }
            }
        }
        // Second pass: case-insensitive / normalized matches for any remaining FACS channels.
        for (ti, name) in names.iter().enumerate() {
            if let Some(ch) = match_facs_channel(name.as_ref()) {
                if facs_to_target[ch].is_none() {
                    facs_to_target[ch] = Some(ti);
                }
            }
        }
        let mapped_pairs = facs_to_target
            .iter()
            .enumerate()
            .filter_map(|(ch, slot)| slot.map(|ti| (ch, ti)))
            .collect();
        Self {
            facs_to_target,
            mapped_pairs,
        }
    }

    pub fn mapped_count(&self) -> usize {
        self.mapped_pairs.len()
    }

    pub fn target_for_facs(&self, facs_channel: usize) -> Option<usize> {
        self.facs_to_target.get(facs_channel).copied().flatten()
    }

    pub fn target_for_facs_name(&self, facs_name: &str) -> Option<usize> {
        let ch = match_facs_channel(facs_name)?;
        self.target_for_facs(ch)
    }

    /// Write FACS channel weights onto the matched slots of `out_target_weights`,
    /// leaving unmapped custom targets untouched.
    pub fn apply_facs_weights(&self, facs_weights: &[f32; 52], out_target_weights: &mut [f32]) {
        for &(ch, ti) in &self.mapped_pairs {
            if ti < out_target_weights.len() {
                out_target_weights[ti] = sanitize_f32(facs_weights[ch]);
            }
        }
    }

    /// Build a full target weight vector starting from `defaults` and overlaying 52 FACS weights.
    pub fn map_facs_weights(&self, facs_weights: &[f32; 52], defaults: &[f32]) -> Vec<f32> {
        let mut out = defaults.to_vec();
        self.apply_facs_weights(facs_weights, &mut out);
        out
    }

    /// Map a [`MorphTargetRig`]'s current weights onto `targets`'s default weight vector.
    pub fn weights_from_rig(&self, rig: &MorphTargetRig, defaults: &[f32]) -> Vec<f32> {
        self.map_facs_weights(&rig.weights, defaults)
    }

    /// Project generic target weights back into a 52-channel FACS weight array.
    pub fn extract_facs_weights(&self, target_weights: &[f32]) -> [f32; 52] {
        let mut out = [0.0f32; 52];
        for &(ch, ti) in &self.mapped_pairs {
            if let Some(&w) = target_weights.get(ti) {
                out[ch] = sanitize_f32(w);
            }
        }
        out
    }

    /// Apply generic target weights onto a [`MorphTargetRig`] (using its `[0.0, 1.0]` clamping rules).
    pub fn apply_to_rig(&self, target_weights: &[f32], rig: &mut MorphTargetRig) {
        for &(ch, ti) in &self.mapped_pairs {
            if let Some(&w) = target_weights.get(ti) {
                rig.set_weight(ch, sanitize_f32(w));
            }
        }
    }
}

/// Convert any FACS-named targets in a [`MorphTargetSet`] into a [`MorphTargetRig`].
/// Non-FACS targets are skipped without error.
pub fn morph_target_rig_from_set(set: &MorphTargetSet) -> MorphTargetRig {
    let mapping = set.facs_mapping();
    let mut rig = MorphTargetRig::new();
    for &(ch, ti) in &mapping.mapped_pairs {
        let target = &set.targets[ti];
        rig.set_weight(ch, target.default_weight);
        let deltas = target
            .deltas
            .to_sparse()
            .into_iter()
            .map(|d| {
                (
                    d.vertex_index as usize,
                    Vec3::from_array(d.position),
                    Vec3::from_array(d.normal),
                )
            })
            .collect();
        rig.add_target(MorphTarget {
            channel: ch,
            deltas,
        });
    }
    rig
}

// ============================================================================
// 4. Morph Weight Animation Track (STEP / LINEAR / glTF 2.0 CUBICSPLINE)
// ============================================================================

/// Keyframed animation track driving morph target weights over time.
///
/// Follows the glTF 2.0 animation `weights` layout:
/// - `Step` / `Linear`: `values` contains `times.len() * target_count` floats
///   (keyframe `k` spans `[k * M .. (k + 1) * M]`).
/// - `CubicSpline`: `values` contains `times.len() * 3 * target_count` floats
///   (keyframe `k` stores `[in_tangent (M), value (M), out_tangent (M)]` per glTF 2.0 Appendix C).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MorphWeightTrack {
    /// Target mesh or node name (empty if unnamed).
    pub target_name: String,
    /// Optional glTF node index that this track animates.
    pub target_node_index: Option<usize>,
    /// Optional ordered morph target names aligned with slots `0..target_count`.
    pub target_names: Vec<String>,
    /// Number of morph targets (`M`) driven per keyframe.
    pub target_count: usize,
    /// Keyframe interpolation mode.
    pub interpolation: Interpolation,
    /// Sorted keyframe timestamps in seconds (`K` entries).
    pub times: Vec<f32>,
    /// Flat keyframe weight payload (`K * M` for Step/Linear, `K * 3 * M` for CubicSpline).
    pub values: Vec<f32>,
}

impl MorphWeightTrack {
    pub fn new_step(
        target_name: impl Into<String>,
        target_count: usize,
        times: Vec<f32>,
        values: Vec<f32>,
    ) -> Self {
        Self {
            target_name: target_name.into(),
            target_node_index: None,
            target_names: Vec::new(),
            target_count,
            interpolation: Interpolation::Step,
            times,
            values,
        }
    }

    pub fn new_linear(
        target_name: impl Into<String>,
        target_count: usize,
        times: Vec<f32>,
        values: Vec<f32>,
    ) -> Self {
        Self {
            target_name: target_name.into(),
            target_node_index: None,
            target_names: Vec::new(),
            target_count,
            interpolation: Interpolation::Linear,
            times,
            values,
        }
    }

    /// Construct a glTF 2.0 `CUBICSPLINE` track from a flat `[a_0, v_0, b_0, a_1, v_1, b_1, ...]` payload.
    pub fn new_cubic_spline(
        target_name: impl Into<String>,
        target_count: usize,
        times: Vec<f32>,
        values: Vec<f32>,
    ) -> Self {
        Self {
            target_name: target_name.into(),
            target_node_index: None,
            target_names: Vec::new(),
            target_count,
            interpolation: Interpolation::CubicSpline,
            times,
            values,
        }
    }

    /// Construct a glTF 2.0 `CUBICSPLINE` track from separate per-keyframe `(in_tangent, value, out_tangent)` slices.
    pub fn from_cubic_spline_parts(
        target_name: impl Into<String>,
        target_count: usize,
        times: Vec<f32>,
        in_tangents: &[f32],
        key_values: &[f32],
        out_tangents: &[f32],
    ) -> Self {
        let k = times.len();
        let m = target_count;
        let mut values = Vec::with_capacity(k * 3 * m);
        for f in 0..k {
            let base = f * m;
            for src in [in_tangents, key_values, out_tangents] {
                for j in 0..m {
                    values.push(src.get(base + j).copied().unwrap_or(0.0));
                }
            }
        }
        Self::new_cubic_spline(target_name, target_count, times, values)
    }

    pub fn with_target_names(mut self, names: Vec<String>) -> Self {
        self.target_names = names;
        self
    }

    pub fn with_target_node_index(mut self, node_index: usize) -> Self {
        self.target_node_index = Some(node_index);
        self
    }

    pub fn duration(&self) -> f32 {
        self.times.last().copied().unwrap_or(0.0).max(0.0)
    }

    #[inline]
    fn has_cubic_tangents(&self) -> bool {
        self.interpolation == Interpolation::CubicSpline
            && self.target_count > 0
            && self
                .times
                .len()
                .checked_mul(3)
                .and_then(|v| v.checked_mul(self.target_count))
                .is_some_and(|need| self.values.len() >= need)
    }

    fn copy_frame_values(&self, frame_idx: usize, out: &mut Vec<f32>) {
        let m = self.target_count;
        out.clear();
        out.resize(m, 0.0);
        let offset = if self.has_cubic_tangents() {
            frame_idx * 3 * m + m
        } else {
            frame_idx * m
        };
        for (j, slot) in out.iter_mut().enumerate() {
            *slot = sanitize_f32(self.values.get(offset + j).copied().unwrap_or(0.0));
        }
    }

    /// Sample all `target_count` morph weights at `time` (clamped to `[times[0], times[last]]`).
    pub fn sample_at(&self, time: f32) -> Vec<f32> {
        let mut out = Vec::with_capacity(self.target_count);
        self.sample_into(time, &mut out);
        out
    }

    /// Sample all `target_count` morph weights into `out` without reallocating when capacity suffices.
    pub fn sample_into(&self, time: f32, out: &mut Vec<f32>) {
        out.clear();
        let k = self.times.len();
        let m = self.target_count;
        if k == 0 || m == 0 {
            return;
        }
        let t = sanitize_f32(time);
        if k == 1 || t <= self.times[0] {
            self.copy_frame_values(0, out);
            return;
        }
        let last = k - 1;
        if t >= self.times[last] {
            self.copy_frame_values(last, out);
            return;
        }

        // First keyframe strictly greater than `t` -> interval `[lo, hi]` with `times[lo] <= t < times[hi]`.
        let hi = self.times.partition_point(|&tk| tk <= t).clamp(1, last);
        let lo = hi - 1;

        match self.interpolation {
            Interpolation::Step => {
                self.copy_frame_values(lo, out);
            }
            Interpolation::Linear => {
                let dt = self.times[hi] - self.times[lo];
                let u = if dt > 1.0e-7 {
                    ((t - self.times[lo]) / dt).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                out.resize(m, 0.0);
                let off0 = lo * m;
                let off1 = hi * m;
                for (j, slot) in out.iter_mut().enumerate() {
                    let v0 = sanitize_f32(self.values.get(off0 + j).copied().unwrap_or(0.0));
                    let v1 = sanitize_f32(self.values.get(off1 + j).copied().unwrap_or(0.0));
                    *slot = sanitize_f32(v0 + (v1 - v0) * u);
                }
            }
            Interpolation::CubicSpline => {
                let dt = self.times[hi] - self.times[lo];
                let s = if dt > 1.0e-7 {
                    ((t - self.times[lo]) / dt).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let s2 = s * s;
                let s3 = s2 * s;
                out.resize(m, 0.0);
                if self.has_cubic_tangents() {
                    // Exact glTF 2.0 Appendix C Hermite cubic spline:
                    // p(t) = (2s^3 - 3s^2 + 1) v_k + dt(s^3 - 2s^2 + s) b_k
                    //      + (-2s^3 + 3s^2) v_{k+1} + dt(s^3 - s^2) a_{k+1}
                    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
                    let h10 = dt * (s3 - 2.0 * s2 + s);
                    let h01 = -2.0 * s3 + 3.0 * s2;
                    let h11 = dt * (s3 - s2);
                    let v0_off = lo * 3 * m + m;
                    let b0_off = lo * 3 * m + 2 * m;
                    let a1_off = hi * 3 * m;
                    let v1_off = hi * 3 * m + m;
                    for (j, slot) in out.iter_mut().enumerate() {
                        let v0 = sanitize_f32(self.values[v0_off + j]);
                        let b0 = sanitize_f32(self.values[b0_off + j]);
                        let a1 = sanitize_f32(self.values[a1_off + j]);
                        let v1 = sanitize_f32(self.values[v1_off + j]);
                        *slot = sanitize_f32(h00 * v0 + h10 * b0 + h01 * v1 + h11 * a1);
                    }
                } else {
                    // Fallback smoothstep when caller constructed CubicSpline without tangent triples.
                    let alpha = 3.0 * s2 - 2.0 * s3;
                    let off0 = lo * m;
                    let off1 = hi * m;
                    for (j, slot) in out.iter_mut().enumerate() {
                        let v0 = sanitize_f32(self.values.get(off0 + j).copied().unwrap_or(0.0));
                        let v1 = sanitize_f32(self.values.get(off1 + j).copied().unwrap_or(0.0));
                        *slot = sanitize_f32(v0 + (v1 - v0) * alpha);
                    }
                }
            }
        }
    }

    /// Sample this track and apply its weights onto `out` aligned with `target_set`.
    ///
    /// Maps by target name when `self.target_names` is non-empty, otherwise maps by slot index.
    pub fn sample_into_target_set(&self, time: f32, target_set: &MorphTargetSet, out: &mut [f32]) {
        let sampled = self.sample_at(time);
        if sampled.is_empty() {
            return;
        }
        if !self.target_names.is_empty() {
            for (slot, &w) in sampled.iter().enumerate() {
                if let Some(name) = self.target_names.get(slot) {
                    if let Some(ti) = target_set.find_target(name) {
                        if ti < out.len() {
                            out[ti] = w;
                        }
                    }
                }
            }
        } else {
            for (ti, &w) in sampled.iter().enumerate().take(out.len()) {
                out[ti] = w;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::animation::{Joint, Skeleton};
    use crate::skinned_primitives::build_skinned_humanoid_mesh;
    use glam::Quat;

    fn assert_vec3_approx(actual: [f32; 3], expected: [f32; 3], eps: f32) {
        for i in 0..3 {
            assert!(
                (actual[i] - expected[i]).abs() <= eps,
                "vec3 mismatch at [{i}]: actual={actual:?} expected={expected:?} (eps={eps})"
            );
        }
    }

    #[test]
    fn cpu_blend_math_zero_one_mixed_negative_and_normal_renormalization() {
        let base_pos = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let base_nrm = vec![
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let base_tan = vec![
            [1.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, -1.0],
            [1.0, 0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0, 1.0],
        ];

        let mut set = MorphTargetSet::new(4);
        // Target 0 (dense): moves all vertices along +Y, tilts normal toward +X, tilts tangent toward +Z.
        set.push(NamedMorphTarget::dense(
            "LiftAndTilt",
            0.0,
            vec![
                [0.0, 1.0, 0.0],
                [0.0, 2.0, 0.0],
                [0.0, 0.5, 0.0],
                [0.0, -0.5, 0.0],
            ],
            vec![
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, -1.0, 0.0], // cancels base_nrm at weight 1.0 to test degenerate normal fallback
                [0.0, 0.0, 0.0],
            ],
            vec![
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0],
            ],
        ));
        // Target 1 (sparse): affects only vertex 1 and vertex 3.
        set.push(NamedMorphTarget::sparse(
            "SparsePush",
            0.25,
            vec![
                SparseMorphDelta::new(3, [0.0, 0.0, 2.0], [0.0, 0.0, 1.0], [0.0; 3]),
                SparseMorphDelta::new(1, [2.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]),
            ],
        ));

        // 1) Zero weights -> exact bit-for-bit fast path.
        let out0 = set.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &[0.0, 0.0]);
        assert_eq!(out0.positions, base_pos);
        assert_eq!(out0.normals, base_nrm);
        assert_eq!(out0.tangents, base_tan);

        // 2) Weight = 1.0 on target 0 only.
        let out1 = set.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &[1.0, 0.0]);
        assert_vec3_approx(out1.positions[0], [0.0, 1.0, 0.0], 1e-6);
        assert_vec3_approx(out1.positions[1], [1.0, 2.0, 0.0], 1e-6);
        // Normal (0,1,0) + (1,0,0) normalized = (1/sqrt2, 1/sqrt2, 0).
        let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
        assert_vec3_approx(out1.normals[0], [inv_s2, inv_s2, 0.0], 1e-5);
        // Degenerate zero normal at vertex 2 falls back cleanly to finite unit normal (no NaN).
        let n2 = Vec3::from_array(out1.normals[2]);
        assert!(n2.is_finite() && (n2.length() - 1.0).abs() < 1e-5);
        // Tangent handedness `w` preserved and re-orthogonalized against morphed normal.
        assert_eq!(out1.tangents[0][3], 1.0);
        assert_eq!(out1.tangents[1][3], -1.0);
        let t0 = Vec3::new(
            out1.tangents[0][0],
            out1.tangents[0][1],
            out1.tangents[0][2],
        );
        let n0 = Vec3::from_array(out1.normals[0]);
        assert!((t0.length() - 1.0).abs() < 1e-5);
        assert!(t0.dot(n0).abs() < 1e-5);

        // 3) Mixed weights (0.5, 0.5).
        let out_mix = set.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &[0.5, 0.5]);
        assert_vec3_approx(out_mix.positions[1], [2.0, 1.0, 0.0], 1e-6);
        assert_vec3_approx(out_mix.positions[3], [0.0, -0.25, 2.0], 1e-6);
        let expected_n1 = Vec3::new(0.5, 1.0, 0.5).normalize().to_array();
        assert_vec3_approx(out_mix.normals[1], expected_n1, 1e-5);

        // 4) Negative weight + overdrive (> 1.0).
        let out_neg = set.evaluate_cpu(&base_pos, &base_nrm, None, &[-0.5, 1.5]);
        assert_vec3_approx(out_neg.positions[0], [0.0, -0.5, 0.0], 1e-6);
        assert_vec3_approx(out_neg.positions[1], [4.0, -1.0, 0.0], 1e-6);
        let expected_neg_n1 = Vec3::new(-0.5, 1.0, 1.5).normalize().to_array();
        assert_vec3_approx(out_neg.normals[1], expected_neg_n1, 1e-5);

        // 5) Non-finite weights are safely ignored.
        let out_nan = set.evaluate_cpu(&base_pos, &base_nrm, None, &[f32::NAN, f32::INFINITY]);
        assert_eq!(out_nan.positions, base_pos);
        assert_eq!(out_nan.normals, base_nrm);
    }

    #[test]
    fn sparse_dense_and_gpu_packed_layout_match_exactly() {
        assert_eq!(std::mem::size_of::<PackedMorphVertexRange>(), 8);
        assert_eq!(std::mem::size_of::<PackedMorphDelta>(), 48);
        assert_eq!(std::mem::size_of::<ActiveMorphTarget>(), 16);

        let base_pos = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let base_nrm = vec![[0.0, 0.0, 1.0]; 3];
        let base_tan = vec![[1.0, 0.0, 0.0, 1.0]; 3];

        let sparse_target = NamedMorphTarget::sparse(
            "CornerLift",
            0.0,
            vec![
                SparseMorphDelta::new(2, [0.2, 0.4, -0.1], [0.3, 0.1, 0.0], [0.0, 0.2, 0.0]),
                SparseMorphDelta::new(0, [-0.1, 0.3, 0.5], [-0.2, 0.0, 0.1], [0.0, 0.0, 0.3]),
            ],
        );
        let dense_equiv = NamedMorphTarget {
            name: "CornerLift".into(),
            default_weight: 0.0,
            deltas: MorphDeltaStorage::Dense(sparse_target.deltas.to_dense(3)),
        };

        let sparse_set = MorphTargetSet::with_targets(3, vec![sparse_target]);
        let dense_set = MorphTargetSet::with_targets(3, vec![dense_equiv]);

        for w in [0.0f32, 0.35, 1.0, -0.6] {
            let a = sparse_set.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &[w]);
            let b = dense_set.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &[w]);
            assert_eq!(a, b);

            let packed = sparse_set.pack_for_gpu();
            let frame = PackedMorphFrameGpu::from_weights(sparse_set.len(), &[w]);
            if w == 0.0 {
                assert!(frame.is_idle());
            } else {
                assert_eq!(frame.active_targets.len(), 1);
                assert_eq!(frame.active_targets[0].target_index, 0);
                assert_eq!(frame.active_targets[0].weight, w);
            }
            let gpu_ref = packed.evaluate_cpu(&base_pos, &base_nrm, Some(&base_tan), &frame);
            assert_eq!(a, gpu_ref);
        }

        // Verify top_k_active orders by |weight| descending with ascending index tie-break.
        let frame = PackedMorphFrameGpu::from_weights(4, &[0.2, -0.9, 0.9, 0.0]);
        let top2 = frame.top_k_active(2);
        assert_eq!(top2.len(), 2);
        assert_eq!(top2[0].target_index, 1);
        assert_eq!(top2[1].target_index, 2);
    }

    #[test]
    fn facs_name_mapping_and_rig_bridge_preserve_custom_targets() {
        let mut set = MorphTargetSet::new(2);
        set.push(NamedMorphTarget::sparse(
            "HornGrow",
            0.3,
            vec![SparseMorphDelta::new(
                0,
                [0.0, 0.2, 0.0],
                [0.0; 3],
                [0.0; 3],
            )],
        ));
        set.push(NamedMorphTarget::sparse(
            "jawOpen",
            0.0,
            vec![SparseMorphDelta::new(
                1,
                [0.0, -0.1, 0.0],
                [0.0; 3],
                [0.0; 3],
            )],
        ));
        set.push(NamedMorphTarget::sparse(
            "ARKit.eyeBlink_L",
            0.0,
            vec![SparseMorphDelta::new(
                0,
                [0.0, -0.02, 0.0],
                [0.0; 3],
                [0.0; 3],
            )],
        ));
        set.push(NamedMorphTarget::sparse(
            "mouth_smile_right",
            0.0,
            vec![SparseMorphDelta::new(
                1,
                [0.05, 0.02, 0.0],
                [0.0; 3],
                [0.0; 3],
            )],
        ));

        let mapping = set.facs_mapping();
        assert_eq!(mapping.mapped_count(), 3);
        assert_eq!(mapping.target_for_facs_name("jawOpen"), Some(1));
        assert_eq!(mapping.target_for_facs_name("eyeBlinkLeft"), Some(2));
        assert_eq!(mapping.target_for_facs_name("mouthSmileRight"), Some(3));
        assert_eq!(match_facs_channel("HornGrow"), None);

        let mut rig = MorphTargetRig::new();
        rig.set_weight_by_name("jawOpen", 0.8);
        rig.set_weight_by_name("eyeBlinkLeft", 0.5);
        rig.set_weight_by_name("mouthSmileRight", 0.4);

        let weights = rig.weights_for_target_set(&set);
        assert_eq!(weights.len(), 4);
        assert!(
            (weights[0] - 0.3).abs() < 1e-6,
            "unmapped custom target keeps default weight"
        );
        assert!((weights[1] - 0.8).abs() < 1e-6);
        assert!((weights[2] - 0.5).abs() < 1e-6);
        assert!((weights[3] - 0.4).abs() < 1e-6);

        // Round-trip MorphTargetSet -> MorphTargetRig extracts FACS targets and ignores custom ones.
        let extracted_rig = MorphTargetRig::from_morph_target_set(&set);
        assert_eq!(extracted_rig.targets.len(), 3);

        // Existing MorphTargetRig -> MorphTargetSet parity check.
        let mut legacy = MorphTargetRig::new();
        let jaw = MorphTargetRig::channel_index("jawOpen").unwrap();
        legacy.add_target(MorphTarget {
            channel: jaw,
            deltas: vec![(0, Vec3::new(0.0, -0.08, 0.02), Vec3::new(0.0, -0.2, 0.1))],
        });
        legacy.set_weight(jaw, 0.75);
        let (legacy_pos, legacy_nrm) = legacy.apply_morphs(&[Vec3::ZERO], &[Vec3::Z]);
        let generic_set = legacy.to_morph_target_set(1);
        let generic_w = legacy.weights_for_target_set(&generic_set);
        let generic_out =
            generic_set.evaluate_cpu(&[[0.0, 0.0, 0.0]], &[[0.0, 0.0, 1.0]], None, &generic_w);
        assert_vec3_approx(generic_out.positions[0], legacy_pos[0].to_array(), 1e-6);
        assert_vec3_approx(generic_out.normals[0], legacy_nrm[0].to_array(), 1e-6);

        // Procedural SkinnedMeshBlueprint bridge check.
        let skel = Skeleton {
            joints: vec![
                Joint {
                    name: "Hips".into(),
                    parent: None,
                    rest_translation: Vec3::new(0.0, 0.95, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "Head".into(),
                    parent: Some(0),
                    rest_translation: Vec3::new(0.0, 0.65, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
            inverse_bind_matrices: vec![glam::Mat4::IDENTITY; 2],
        };
        let bp = build_skinned_humanoid_mesh(&skel, None);
        let bp_set = bp.to_morph_target_set();
        assert!(!bp_set.is_empty());
        assert!(bp_set.find_target("jawOpen").is_some());
    }

    #[test]
    fn morph_weight_track_step_linear_and_cubicspline() {
        let step = MorphWeightTrack::new_step(
            "Face",
            2,
            vec![0.0, 0.5, 1.0],
            vec![0.1, 0.9, 0.6, 0.2, 1.0, 0.0],
        );
        assert_eq!(step.sample_at(-0.2), vec![0.1, 0.9]);
        assert_eq!(step.sample_at(0.49), vec![0.1, 0.9]);
        assert_eq!(step.sample_at(0.5), vec![0.6, 0.2]);
        assert_eq!(step.sample_at(1.5), vec![1.0, 0.0]);

        let linear =
            MorphWeightTrack::new_linear("Face", 2, vec![0.0, 2.0], vec![-0.5, 1.0, 0.5, 0.0]);
        let mid = linear.sample_at(1.0);
        assert!((mid[0] - 0.0).abs() < 1e-6);
        assert!((mid[1] - 0.5).abs() < 1e-6);

        // Exact glTF 2.0 Appendix C Hermite cubic spline check:
        // t in [0, 2], dt = 2, v0 = 0.0, b0 = 1.5, a1 = -0.5, v1 = 1.0.
        // At t = 0.5 -> s = 0.25:
        // h00 = 2*(1/64) - 3*(1/16) + 1 = 0.84375
        // h10 = 2*(1/64 - 2/16 + 1/4)   = 2*(9/64)  = 0.28125
        // h01 = -2*(1/64) + 3*(1/16)    = 0.15625
        // h11 = 2*(1/64 - 1/16)         = 2*(-3/64) = -0.09375
        // expected = 0.84375*0 + 0.28125*1.5 + 0.15625*1.0 + (-0.09375)*(-0.5)
        //          = 0.421875 + 0.15625 + 0.046875 = 0.625
        let cubic = MorphWeightTrack::from_cubic_spline_parts(
            "Face",
            1,
            vec![0.0, 2.0],
            &[99.0, -0.5], // a0=99 (unused at t<=0!), a1=-0.5
            &[0.0, 1.0],   // v0=0.0, v1=1.0
            &[1.5, -99.0], // b0=1.5, b1=-99 (unused at t>=2!)
        );
        assert_eq!(cubic.sample_at(-1.0), vec![0.0]);
        assert_eq!(cubic.sample_at(0.0), vec![0.0]);
        assert!((cubic.sample_at(0.5)[0] - 0.625).abs() < 1e-6);
        assert_eq!(cubic.sample_at(2.0), vec![1.0]);
        assert_eq!(cubic.sample_at(5.0), vec![1.0]);
    }

    #[test]
    fn morph_evaluation_and_gpu_packing_are_strictly_deterministic() {
        let base_pos = vec![[0.0, 0.0, 0.0], [1.0, 2.0, 3.0], [-1.0, 0.5, 0.25]];
        let base_nrm = vec![[0.0, 1.0, 0.0]; 3];

        // Construct sparse target in two opposite insertion orders; canonicalization must match bit-for-bit.
        let t_a = NamedMorphTarget::sparse(
            "A",
            0.0,
            vec![
                SparseMorphDelta::new(2, [0.1, 0.2, 0.3], [0.1, 0.0, 0.0], [0.0; 3]),
                SparseMorphDelta::new(0, [0.4, -0.1, 0.2], [0.0, 0.0, 0.2], [0.0; 3]),
            ],
        );
        let t_b = NamedMorphTarget::sparse(
            "A",
            0.0,
            vec![
                SparseMorphDelta::new(0, [0.4, -0.1, 0.2], [0.0, 0.0, 0.2], [0.0; 3]),
                SparseMorphDelta::new(2, [0.1, 0.2, 0.3], [0.1, 0.0, 0.0], [0.0; 3]),
            ],
        );
        let set_a = MorphTargetSet::with_targets(3, vec![t_a]);
        let set_b = MorphTargetSet::with_targets(3, vec![t_b]);
        assert_eq!(set_a.pack_for_gpu(), set_b.pack_for_gpu());

        let out_a = set_a.evaluate_cpu(&base_pos, &base_nrm, None, &[0.63]);
        let out_b = set_b.evaluate_cpu(&base_pos, &base_nrm, None, &[0.63]);
        for i in 0..3 {
            for k in 0..3 {
                assert_eq!(
                    out_a.positions[i][k].to_bits(),
                    out_b.positions[i][k].to_bits()
                );
                assert_eq!(out_a.normals[i][k].to_bits(), out_b.normals[i][k].to_bits());
            }
        }
    }
}
